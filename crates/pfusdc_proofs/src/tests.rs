use postfiat_consensus_cobalt::{
    certify_validator_registry_update, CobaltDomain, EssentialSubsetConfig,
    ValidatorRegistryUpdateRequest, VALIDATOR_REGISTRY_OP_ROTATE_KEY,
};
use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
};
use postfiat_ordering_fast::{
    certify_consensus_v2_votes, consensus_v2_block_ref_with_bridge_exit_root, consensus_v2_domain,
    ConsensusV2Validator, ConsensusV2ValidatorSet,
};
use postfiat_types::*;

use super::test_support::*;
use super::{
    registry_root, registry_update_authorization_signing_bytes, verify_checkpoint_witness_v1,
    verify_egress_witness_v1, verify_pftl_finality_segment, RegistryAuthorizationEpoch,
    VerifiedPftlFinalityV1,
};
use RegistryAuthorizationEpoch::{ActivatedBelowProposal, BlockDomainEpoch};

fn route_profile() -> VaultBridgeRouteProfileRecordV1 {
    let profile = VaultBridgeRouteProfileV1 {
        solana: None,
        schema: VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.to_string(),
        route_id: "arbitrum-pfusdc-tier4".to_string(),
        asset_id: "21".repeat(48),
        source_chain_id: 42_161,
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        vault_runtime_code_hash: format!("0x{}", "22".repeat(32)),
        token_address: "0x3333333333333333333333333333333333333333".to_string(),
        token_runtime_code_hash: format!("0x{}", "44".repeat(32)),
        route_epoch: 7,
        verifier_kind: NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1.to_string(),
        evidence_tier: VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.to_string(),
        verifier_policy_hash: "55".repeat(32),
        verifier_program_vkey: format!("0x{}", "66".repeat(32)),
        verifier_proof_encoding: NAV_SP1_PROOF_ENCODING_GROTH16.to_string(),
        max_proof_bytes: 1_000_000,
        max_public_values_bytes: 32_768,
        max_snapshot_age_blocks: 100,
        challenge_window_blocks: 6,
        max_epoch_gap_blocks: 1_000,
        settle_deadline_blocks: 1_000,
        min_challenge_bond: 1,
        min_attestations: 0,
        minimum_confirmations: 0,
        activation_height: 1,
        expires_at_height: 10_000,
    };
    VaultBridgeRouteProfileRecordV1 {
        schema: VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1.to_string(),
        profile_hash: profile.profile_hash().expect("profile hash"),
        profile,
        governance_amendment_id: "tier4-route-amendment".to_string(),
        authorized_height: 1,
        arc_bootstrap_hash: None,
    }
}

fn fixture() -> PfUsdcEgressProofWitnessV1 {
    fixture_at(10)
}

/// The fixture's withdrawal, finalized and exported in a block at `height`.
fn fixture_at(height: u64) -> PfUsdcEgressProofWitnessV1 {
    let chain_id = "postfiat-tier4-test".to_string();
    let protocol_version = 2;
    let genesis = test_genesis(&chain_id, protocol_version, None);
    let genesis_hash = genesis.validated_hash().expect("genesis hash");
    let committee_epoch = 7;
    let (validators, keys) = committee();
    let domain = consensus_v2_domain(
        chain_id.clone(),
        genesis_hash.clone(),
        protocol_version,
        committee_epoch,
        &validators,
    );
    let packet = VaultBridgeWithdrawalPacket {
        pftl_chain_id: 1,
        source_chain_id: 42_161,
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        token_address: "0x3333333333333333333333333333333333333333".to_string(),
        vault_bridge_asset_id: "21".repeat(48),
        burn_tx_id: "11".repeat(48),
        withdrawal_id: "12".repeat(48),
        recipient: "0x7777777777777777777777777777777777777777".to_string(),
        amount_atoms: 1_000_000,
        source_bucket_id: "13".repeat(48),
        destination_hash: "14".repeat(48),
        finalized_height: height,
        evidence_root: "15".repeat(48),
    };
    let packet_hash = vault_bridge_withdrawal_packet_hash(&packet).expect("packet hash");
    let packet_digest = vault_bridge_withdrawal_packet_evm_digest(&packet).expect("packet digest");
    let leaf = BridgeExitLeafV1 {
        schema: BRIDGE_EXIT_LEAF_SCHEMA_V1.to_string(),
        route_epoch: 7,
        asset_id: packet.vault_bridge_asset_id.clone(),
        burn_tx_id: packet.burn_tx_id.clone(),
        withdrawal_id: packet.withdrawal_id.clone(),
        source_bucket_id: packet.source_bucket_id.clone(),
        amount_atoms: packet.amount_atoms,
        recipient: packet.recipient.clone(),
        destination_hash: packet.destination_hash.clone(),
        evidence_root: packet.evidence_root.clone(),
        finalized_height: packet.finalized_height,
        accepted_receipt_id: packet.burn_tx_id.clone(),
        accepted_receipt_code: BRIDGE_EXIT_ACCEPTED_RECEIPT_CODE.to_string(),
        withdrawal_packet_hash: packet_hash.clone(),
        withdrawal_packet_evm_digest: packet_digest.clone(),
    };
    let leaves = vec![leaf];
    let exit_root = bridge_exit_merkle_root_v1(&leaves).expect("exit root");
    let merkle_proof = bridge_exit_merkle_proof_v1(&leaves, 0).expect("Merkle proof");
    let block_ref = consensus_v2_block_ref_with_bridge_exit_root(
        &domain,
        height,
        "aa".repeat(48),
        "bb".repeat(48),
        "cc".repeat(48),
        exit_root.clone(),
    )
    .expect("block ref");
    let round = ConsensusV2Round { height, view: 0 };
    let proposal = signed_proposal(&domain, &validators, &keys, round, block_ref.clone());
    let prepare_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block_ref.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Prepare,
            &block_ref,
        ),
    )
    .expect("prepare QC");
    let precommit_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        Some(block_ref.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Precommit,
            &block_ref,
        ),
    )
    .expect("precommit QC");
    let commit = ConsensusV2Commit {
        schema: CONSENSUS_V2_COMMIT_SCHEMA.to_string(),
        proposal,
        prior_qcs: Vec::new(),
        timeout_certificate: None,
        prepare_qc,
        precommit_qc,
    };
    let block = BlockRecord {
        header: BlockHeader {
            height: block_ref.height,
            view: round.view,
            parent_hash: block_ref.parent_block_id.clone(),
            proposer: commit.proposal.proposer.clone(),
            batch_kind: "transactions".to_string(),
            batch_id: "bb".repeat(48),
            state_root: block_ref.state_root.clone(),
            bridge_exit_root: Some(exit_root),
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 1,
            certificate_id: "dd".repeat(48),
            certificate: BlockCertificate {
                validators: Vec::new(),
                quorum: 0,
                registry_root: String::new(),
                votes: Vec::new().into(),
            },
            consensus_v2_commit: Some(commit),
            block_hash: block_ref.block_id.clone(),
        },
        receipt_ids: vec![packet.burn_tx_id.clone()],
        fastpay_pre_state_effects: Vec::new(),
    };
    let committee = validators
        .validators
        .iter()
        .map(|validator| ValidatorRegistryEntry {
            node_id: validator.validator_id.clone(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: validator.public_key_hex.clone(),
            active: true,
        })
        .collect();
    PfUsdcEgressProofWitnessV1 {
        schema: PFUSDC_EGRESS_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id,
        genesis_hash,
        genesis,
        protocol_version,
        bridge_exit_root_activation_height: 1,
        prior_checkpoint_block_id: block_ref.parent_block_id,
        finality_ancestry: Vec::new(),
        route_profile: route_profile(),
        block,
        receipt: Receipt::accepted(packet.burn_tx_id.clone(), "accepted burn"),
        merkle_proof,
        withdrawal_packet: packet,
        withdrawal_packet_hash: packet_hash,
        withdrawal_packet_evm_digest: packet_digest,
        committee_epoch,
        committee,
    }
}

#[test]
fn ordinary_batch_proves_each_exit_against_the_same_signed_block() {
    let first = fixture();
    let mut second = first.clone();
    let packet = &mut second.withdrawal_packet;
    packet.burn_tx_id = "31".repeat(48);
    packet.withdrawal_id = "32".repeat(48);
    packet.amount_atoms = 77;
    second.withdrawal_packet_hash = vault_bridge_withdrawal_packet_hash(packet).unwrap();
    second.withdrawal_packet_evm_digest =
        vault_bridge_withdrawal_packet_evm_digest(packet).unwrap();
    second.receipt = Receipt::accepted(packet.burn_tx_id.clone(), "second burn");
    let leaf = &mut second.merkle_proof.leaf;
    leaf.burn_tx_id = packet.burn_tx_id.clone();
    leaf.accepted_receipt_id = packet.burn_tx_id.clone();
    leaf.withdrawal_id = packet.withdrawal_id.clone();
    leaf.amount_atoms = packet.amount_atoms;
    leaf.withdrawal_packet_hash = second.withdrawal_packet_hash.clone();
    leaf.withdrawal_packet_evm_digest = second.withdrawal_packet_evm_digest.clone();
    let (validators, keys) = committee();
    let domain = first
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .unwrap()
        .proposal
        .domain
        .clone();

    for mut burns in [vec![first.clone()], vec![first.clone(), second]] {
        let leaves: Vec<_> = burns
            .iter()
            .rev()
            .map(|w| w.merkle_proof.leaf.clone())
            .collect();
        let root = bridge_exit_merkle_root_v1(&leaves).unwrap();
        let mut receipts = vec!["ff".repeat(48)]; // Ordinary transfer has no exit leaf.
        receipts.extend(burns.iter().rev().map(|w| w.receipt.tx_id.clone()));
        let block = signed_block_record(
            &domain,
            &validators,
            &keys,
            10,
            first.prior_checkpoint_block_id.clone(),
            "bb".repeat(48),
            "cc".repeat(48),
            Some(root.clone()),
            "transactions",
            "bb".repeat(48),
            receipts,
        );
        let mut nullifiers = std::collections::BTreeSet::new();
        for witness in &mut burns {
            let index = leaves
                .iter()
                .position(|leaf| leaf.withdrawal_id == witness.withdrawal_packet.withdrawal_id)
                .unwrap();
            witness.block = block.clone();
            witness.merkle_proof = bridge_exit_merkle_proof_v1(&leaves, index).unwrap();
            let values = verify_egress_witness_v1(witness).expect("batched egress statement");
            assert_eq!(values.bridge_exit_root, root);
            assert_eq!(values.finalized_block_id, block.header.block_hash);
            assert_eq!(
                values.withdrawal_id,
                witness.withdrawal_packet.withdrawal_id
            );
            assert!(nullifiers.insert(values.proof_nullifier));
        }
    }
}

#[test]
fn exact_finalized_egress_witness_accepts_and_binds_every_boundary() {
    let witness = fixture();
    let values = verify_egress_witness_v1(&witness).expect("valid egress witness");
    assert_eq!(
        values.accepted_receipt_code,
        BRIDGE_EXIT_ACCEPTED_RECEIPT_CODE
    );
    assert_eq!(values.finalized_block_id, witness.block.header.block_hash);
    assert_eq!(values.amount_atoms, witness.withdrawal_packet.amount_atoms);

    let mut wrong_header_id = witness.clone();
    wrong_header_id.block.header.block_hash = "ee".repeat(48);
    assert!(verify_egress_witness_v1(&wrong_header_id).is_err());

    let mut rejected = witness.clone();
    rejected.receipt =
        Receipt::rejected(witness.receipt.tx_id.clone(), "rejected", "rejected burn");
    assert!(verify_egress_witness_v1(&rejected).is_err());

    let mut bad_path = witness.clone();
    bad_path.merkle_proof.leaf.amount_atoms += 1;
    assert!(verify_egress_witness_v1(&bad_path).is_err());

    // The foreign chain's own genesis passes the genesis check; the signed
    // domain still names this chain.
    let mut wrong_chain = witness.clone();
    wrong_chain.chain_id = "foreign-chain".to_string();
    wrong_chain.genesis.chain_id = wrong_chain.chain_id.clone();
    wrong_chain.genesis_hash = wrong_chain.genesis.validated_hash().expect("genesis hash");
    assert_eq!(
        verify_egress_witness_v1(&wrong_chain).unwrap_err(),
        "invalid consensus-v2 finality: consensus v2 proposal domain mismatch"
    );

    let mut duplicate_validator = witness.clone();
    duplicate_validator
        .committee
        .push(witness.committee[0].clone());
    assert!(verify_egress_witness_v1(&duplicate_validator).is_err());

    let mut under_quorum = witness;
    under_quorum
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("commit")
        .precommit_qc
        .votes
        .legacy_mut()
        .unwrap()
        .pop();
    assert!(verify_egress_witness_v1(&under_quorum).is_err());
}

#[test]
fn checkpoint_only_proof_advances_without_a_withdrawal() {
    let egress = fixture();
    let witness = PfUsdcCheckpointProofWitnessV1 {
        schema: PFUSDC_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id: egress.chain_id,
        genesis_hash: egress.genesis_hash,
        genesis: egress.genesis,
        protocol_version: egress.protocol_version,
        prior_checkpoint_block_id: egress.prior_checkpoint_block_id,
        finality_ancestry: egress.finality_ancestry,
        block: egress.block,
        committee_epoch: egress.committee_epoch,
        committee: egress.committee,
    };
    if let Ok(path) = std::env::var("PFUSDC_CHECKPOINT_FIXTURE_OUT") {
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&witness).expect("checkpoint fixture JSON"),
        )
        .expect("write checkpoint fixture");
    }
    let values = verify_checkpoint_witness_v1(&witness).expect("valid checkpoint-only proof");
    assert_eq!(
        values.resulting_checkpoint_block_id,
        witness.block.header.block_hash
    );
    assert_eq!(
        values.prior_checkpoint_block_id,
        witness.block.header.parent_hash
    );

    let mut wrong_parent = witness.clone();
    wrong_parent.prior_checkpoint_block_id = "ef".repeat(48);
    assert!(verify_checkpoint_witness_v1(&wrong_parent).is_err());

    let mut under_quorum = witness;
    under_quorum
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("commit")
        .precommit_qc
        .votes
        .legacy_mut()
        .unwrap()
        .pop();
    assert!(verify_checkpoint_witness_v1(&under_quorum).is_err());
}

#[test]
fn bounded_finality_ancestry_advances_over_unrelated_blocks() {
    let mut witness = fixture();
    let (validators, keys) = committee();
    let domain = consensus_v2_domain(
        witness.chain_id.clone(),
        witness.genesis_hash.clone(),
        witness.protocol_version,
        witness.committee_epoch,
        &validators,
    );
    let prior = "99".repeat(48);
    let intermediate = signed_block_record(
        &domain,
        &validators,
        &keys,
        9,
        prior.clone(),
        "91".repeat(48),
        "92".repeat(48),
        None,
        "transactions",
        "93".repeat(48),
        Vec::new(),
    );
    let old_commit = witness
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .expect("target commit");
    let target = signed_block_record(
        &domain,
        &validators,
        &keys,
        10,
        intermediate.header.block_hash.clone(),
        old_commit.proposal.block.payload_hash.clone(),
        witness.block.header.state_root.clone(),
        witness.block.header.bridge_exit_root.clone(),
        &witness.block.header.batch_kind,
        witness.block.header.batch_id.clone(),
        witness.block.receipt_ids.clone(),
    );
    witness.prior_checkpoint_block_id = prior;
    witness.finality_ancestry = vec![PfUsdcEgressFinalityStepV1 {
        block: intermediate,
        committee_epoch: witness.committee_epoch,
        committee: witness.committee.clone(),
        governance_payload_json: String::new(),
        next_committee: Vec::new(),
        next_committee_epoch: 0,
    }];
    witness.block = target;
    verify_egress_witness_v1(&witness).expect("contiguous ancestry");

    let valid = witness;

    let mut broken_parent = valid.clone();
    broken_parent.finality_ancestry[0].block.header.parent_hash = "98".repeat(48);
    assert!(verify_egress_witness_v1(&broken_parent).is_err());

    let mut under_quorum_ancestry = valid.clone();
    under_quorum_ancestry.finality_ancestry[0]
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("ancestry commit")
        .precommit_qc
        .votes
        .legacy_mut()
        .unwrap()
        .pop();
    assert!(verify_egress_witness_v1(&under_quorum_ancestry).is_err());

    let mut duplicate_ancestry_vote = valid.clone();
    let ancestry_qc = &mut duplicate_ancestry_vote.finality_ancestry[0]
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("ancestry commit")
        .precommit_qc;
    ancestry_qc.votes.legacy_mut().unwrap()[1] = ancestry_qc.votes.legacy().unwrap()[0].clone();
    assert!(verify_egress_witness_v1(&duplicate_ancestry_vote).is_err());

    let mut wrong_ancestry_committee = valid.clone();
    wrong_ancestry_committee.finality_ancestry[0].committee[0] =
        wrong_ancestry_committee.finality_ancestry[0].committee[1].clone();
    assert!(verify_egress_witness_v1(&wrong_ancestry_committee).is_err());

    let mut target_prepare_only = valid.clone();
    target_prepare_only
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("target commit")
        .precommit_qc
        .votes
        .legacy_mut()
        .unwrap()
        .clear();
    assert!(verify_egress_witness_v1(&target_prepare_only).is_err());

    let mut target_proposal_only = valid;
    let target_commit = target_proposal_only
        .block
        .header
        .consensus_v2_commit
        .as_mut()
        .expect("target commit");
    target_commit.prepare_qc.votes.legacy_mut().unwrap().clear();
    target_commit
        .precommit_qc
        .votes
        .legacy_mut()
        .unwrap()
        .clear();
    assert!(verify_egress_witness_v1(&target_proposal_only).is_err());
}

fn synthetic_segment_witness(block_count: usize) -> PfUsdcEgressProofWitnessV1 {
    assert!((1..=65).contains(&block_count));
    let mut witness = fixture();
    let (validators, keys) = committee();
    let domain = consensus_v2_domain(
        witness.chain_id.clone(),
        witness.genesis_hash.clone(),
        witness.protocol_version,
        witness.committee_epoch,
        &validators,
    );
    let prior_checkpoint = "99".repeat(48);
    let mut parent = prior_checkpoint.clone();
    let mut ancestry = Vec::with_capacity(block_count.saturating_sub(1));
    for index in 0..block_count.saturating_sub(1) {
        let height = 100 + index as u64;
        let block = signed_block_record(
            &domain,
            &validators,
            &keys,
            height,
            parent,
            format!("{:096x}", 10_000 + height),
            format!("{:096x}", 20_000 + height),
            None,
            "transactions",
            format!("{:096x}", 30_000 + height),
            Vec::new(),
        );
        parent = block.header.block_hash.clone();
        ancestry.push(PfUsdcEgressFinalityStepV1 {
            block,
            committee_epoch: witness.committee_epoch,
            committee: witness.committee.clone(),
            governance_payload_json: String::new(),
            next_committee: Vec::new(),
            next_committee_epoch: 0,
        });
    }
    let original_commit = witness
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .expect("target commit");
    witness.block = signed_block_record(
        &domain,
        &validators,
        &keys,
        100 + block_count as u64 - 1,
        parent,
        original_commit.proposal.block.payload_hash.clone(),
        witness.block.header.state_root.clone(),
        witness.block.header.bridge_exit_root.clone(),
        &witness.block.header.batch_kind,
        witness.block.header.batch_id.clone(),
        witness.block.receipt_ids.clone(),
    );
    witness.prior_checkpoint_block_id = prior_checkpoint;
    witness.finality_ancestry = ancestry;
    witness
}

#[test]
fn writes_synthetic_segment_benchmark_witnesses_when_requested() {
    let Ok(output_dir) = std::env::var("PFUSDC_SEGMENT_FIXTURE_DIR") else {
        return;
    };
    std::fs::create_dir_all(&output_dir).expect("create segment fixture directory");
    for block_count in [1usize, 2, 8, 64] {
        let witness = synthetic_segment_witness(block_count);
        verify_egress_witness_v1(&witness).expect("synthetic segment verifies");
        let path =
            std::path::Path::new(&output_dir).join(format!("segment-{block_count}-blocks.json"));
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&witness).expect("serialize synthetic segment"),
        )
        .expect("write synthetic segment fixture");
    }
}

/// A hand-signed rotation. The old committee of six finalizes a governance
/// block at consensus-v2 domain epoch 7 and authorizes the update with
/// `authorization_epoch`; the new committee certifies the next block. With
/// `damaged` set, that authorization's signature is zeroed.
///
/// This witness is built by hand. It serves the cases the chain cannot sign: a
/// wrong number on the authorizations, another action beside the update, or a
/// damaged signature under a payload the committee did finalize. The chain's
/// own numbers and signatures are exercised by the node's
/// `pftl_uniswap_export_rotation_tests` on a running network.
fn hand_signed_rotation(
    authorization_epoch: u64,
    damaged: Option<usize>,
    extra_action: bool,
) -> PfUsdcEgressProofWitnessV1 {
    hand_signed_rotation_with_key(authorization_epoch, damaged, extra_action, None)
}

/// [`hand_signed_rotation`] whose signed payload text also carries `extra_key`.
fn hand_signed_rotation_with_key(
    authorization_epoch: u64,
    damaged: Option<usize>,
    extra_action: bool,
    extra_key: Option<(&str, serde_json::Value)>,
) -> PfUsdcEgressProofWitnessV1 {
    let mut witness = fixture();
    let (old_set, old_keys) = committee();
    let mut new_keys = (0..6)
        .map(|index| ml_dsa_65_keygen_from_seed(&[index as u8 + 1; 32]))
        .collect::<Vec<_>>();
    new_keys[5] = ml_dsa_65_keygen_from_seed(&[99; 32]);
    let new_set = ConsensusV2ValidatorSet::try_new(
        new_keys
            .iter()
            .enumerate()
            .map(|(index, key)| ConsensusV2Validator {
                validator_id: format!("validator-{index}"),
                public_key_hex: bytes_to_hex(&key.public_key),
            })
            .collect(),
    )
    .expect("rotated committee");
    let old_committee = old_set
        .validators
        .iter()
        .map(|validator| ValidatorRegistryEntry {
            node_id: validator.validator_id.clone(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: validator.public_key_hex.clone(),
            active: true,
        })
        .collect::<Vec<_>>();
    let new_committee = new_set
        .validators
        .iter()
        .map(|validator| ValidatorRegistryEntry {
            node_id: validator.validator_id.clone(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: validator.public_key_hex.clone(),
            active: true,
        })
        .collect::<Vec<_>>();
    let old_ids = old_set.validator_ids();
    let new_ids = new_set.validator_ids();
    let previous_root = registry_root(&old_committee, &old_ids).expect("old registry root");
    let new_root = registry_root(&new_committee, &new_ids).expect("new registry root");
    let cobalt_domain = CobaltDomain {
        chain_id: witness.chain_id.clone(),
        genesis_hash: witness.genesis_hash.clone(),
        protocol_version: witness.protocol_version,
    };
    let mut update = certify_validator_registry_update(
        &cobalt_domain,
        &EssentialSubsetConfig {
            validators: old_ids.clone(),
            quorum: old_set.quorum,
        },
        ValidatorRegistryUpdateRequest {
            activation_height: 9,
            previous_registry_root: previous_root.clone(),
            new_registry_root: new_root,
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: old_ids.clone(),
            new_validators: new_ids,
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-5".to_string(),
            previous_record: Some(old_committee[5].clone()),
            new_record: Some(new_committee[5].clone()),
        },
        old_ids.clone(),
    )
    .expect("certified registry update");
    update.signed_authorizations = update
        .votes
        .iter()
        .enumerate()
        .map(|(position, vote)| {
            let index = old_set
                .validators
                .iter()
                .position(|validator| validator.validator_id == vote.validator)
                .expect("authorization signer");
            let mut authorization = SignedGovernanceAuthorizationV2 {
                schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.to_string(),
                validator: vote.validator.clone(),
                vote_id: vote.vote_id.clone(),
                old_registry_root: previous_root.clone(),
                committee_epoch: authorization_epoch,
                proposal_slot: 9,
                expires_at_height: 10,
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                signature_hex: String::new(),
            };
            let message = registry_update_authorization_signing_bytes(&update, &authorization)
                .expect("authorization bytes");
            let signature = ml_dsa_65_sign_with_context(
                &old_keys[index].private_key,
                &message,
                b"postfiat-l1-v2/governance-authorization/v2",
            )
            .expect("authorization signature");
            authorization.signature_hex = bytes_to_hex(&signature);
            if damaged == Some(position) {
                authorization.signature_hex = "00".repeat(signature.len());
            }
            authorization
        })
        .collect();
    let mut batch = GovernanceActionBatch::with_registry_updates(
        "tier4-committee-rotation",
        Vec::new(),
        vec![update],
    );
    if extra_action {
        batch.storage_commitment_cancellations = vec![StorageCommitmentCancellationRecordV1 {
            schema: "postfiat.storage_commitment_cancellation_record.v1".to_string(),
            cancellation_id: "tier4-committee-rotation-cancellation".to_string(),
            activation_id: "tier4-committee-rotation-activation".to_string(),
            authorization_amendment_id: "tier4-committee-rotation-amendment".to_string(),
            chain_id: witness.chain_id.clone(),
            genesis_hash: witness.genesis_hash.clone(),
            protocol_version: witness.protocol_version,
            cancellation_height: 9,
            reason: "hand-signed test".to_string(),
        }];
    }
    let payload_json = match extra_key {
        None => serde_json::to_string(&batch).expect("governance payload"),
        Some((key, value)) => {
            let mut payload = serde_json::to_value(&batch).expect("governance payload");
            payload
                .as_object_mut()
                .expect("payload object")
                .insert(key.to_string(), value);
            serde_json::to_string(&payload).expect("governance payload")
        }
    };
    let payload_preimage = serde_json::to_vec(&(
        witness.chain_id.as_str(),
        witness.genesis_hash.as_str(),
        witness.protocol_version,
        "governance",
        batch.batch_id.as_str(),
        payload_json.as_str(),
    ))
    .expect("payload preimage");
    let payload_hash =
        postfiat_crypto_provider::hash_hex("postfiat.batch_archive_payload.v1", &payload_preimage);
    let old_domain = consensus_v2_domain(
        witness.chain_id.clone(),
        witness.genesis_hash.clone(),
        witness.protocol_version,
        7,
        &old_set,
    );
    let prior = "99".repeat(48);
    let governance_block = signed_block_record(
        &old_domain,
        &old_set,
        &old_keys,
        9,
        prior.clone(),
        payload_hash,
        "92".repeat(48),
        None,
        "governance",
        batch.batch_id,
        Vec::new(),
    );
    let old_target_commit = witness
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .expect("target commit");
    let new_domain = consensus_v2_domain(
        witness.chain_id.clone(),
        witness.genesis_hash.clone(),
        witness.protocol_version,
        8,
        &new_set,
    );
    witness.block = signed_block_record(
        &new_domain,
        &new_set,
        &new_keys,
        10,
        governance_block.header.block_hash.clone(),
        old_target_commit.proposal.block.payload_hash.clone(),
        witness.block.header.state_root.clone(),
        witness.block.header.bridge_exit_root.clone(),
        &witness.block.header.batch_kind,
        witness.block.header.batch_id.clone(),
        witness.block.receipt_ids.clone(),
    );
    witness.prior_checkpoint_block_id = prior;
    witness.committee_epoch = 8;
    witness.committee = new_committee.clone();
    witness.finality_ancestry = vec![PfUsdcEgressFinalityStepV1 {
        block: governance_block,
        committee_epoch: 7,
        committee: old_committee,
        governance_payload_json: payload_json,
        next_committee: new_committee,
        next_committee_epoch: 8,
    }];
    witness
}

fn verify_segment(
    witness: &PfUsdcEgressProofWitnessV1,
    authorization_epoch: RegistryAuthorizationEpoch,
) -> Result<VerifiedPftlFinalityV1, String> {
    verify_pftl_finality_segment(
        &witness.chain_id,
        &witness.genesis_hash,
        witness.protocol_version,
        &witness.prior_checkpoint_block_id,
        &witness.finality_ancestry,
        &witness.block,
        witness.committee_epoch,
        &witness.committee,
        authorization_epoch,
    )
}

/// The segment verifier the V1 entry points use keeps its rule: the
/// authorization carries the block's own epoch, here 7 for a block at 7.
#[test]
fn finalized_governance_block_proves_committee_rotation() {
    let mut witness = hand_signed_rotation(7, None, false);
    let values = verify_egress_witness_v1(&witness).expect("proved committee rotation");
    let step = &witness.finality_ancestry[0];
    assert_eq!(values.committee_root, committee_root(&step.next_committee));
    assert_eq!(
        values.committee_transition_commitment,
        committee_root(&step.committee)
    );
    if let Ok(path) = std::env::var("PFUSDC_EGRESS_FIXTURE_OUT") {
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&witness).expect("serialize rotation fixture"),
        )
        .expect("write rotation fixture");
    }

    witness.finality_ancestry[0]
        .governance_payload_json
        .push(' ');
    assert!(verify_egress_witness_v1(&witness).is_err());
}

fn committee_root(records: &[ValidatorRegistryEntry]) -> String {
    ConsensusV2ValidatorSet::try_new(
        records
            .iter()
            .map(|record| ConsensusV2Validator {
                validator_id: record.node_id.clone(),
                public_key_hex: record.public_key_hex.clone(),
            })
            .collect(),
    )
    .expect("validator set")
    .committee_root
}

/// Under the chain's rule the authorizations of a block at domain epoch 7
/// carry 6. A 7 there is refused, and under the first guests' rule a 6 is.
#[test]
fn chain_rule_takes_the_authorization_epoch_one_below_the_block() {
    let chain_numbers = hand_signed_rotation(6, None, false);
    verify_segment(&chain_numbers, ActivatedBelowProposal).expect("the chain's numbers");
    let first_guest_numbers = hand_signed_rotation(7, None, false);
    assert_eq!(
        verify_segment(&first_guest_numbers, ActivatedBelowProposal).unwrap_err(),
        "committee transition authorization binding mismatch"
    );
    assert_eq!(
        verify_segment(&chain_numbers, BlockDomainEpoch).unwrap_err(),
        "committee transition authorization binding mismatch"
    );
    verify_segment(&first_guest_numbers, BlockDomainEpoch).expect("the first guests' numbers");
}

/// The old committee finalized a payload whose authorization signature is
/// damaged. Each rule refuses it on the authorization.
#[test]
fn damaged_authorization_signature_is_refused_under_a_final_payload() {
    for damaged in [0, 4] {
        assert_eq!(
            verify_segment(
                &hand_signed_rotation(6, Some(damaged), false),
                ActivatedBelowProposal
            )
            .unwrap_err(),
            "committee transition authorization signature is invalid"
        );
        assert_eq!(
            verify_segment(
                &hand_signed_rotation(7, Some(damaged), false),
                BlockDomainEpoch
            )
            .unwrap_err(),
            "committee transition authorization signature is invalid"
        );
    }
}

/// Under the chain's rule the transition block holds the one registry update
/// and nothing else, including the later action lists.
#[test]
fn chain_rule_refuses_a_transition_block_with_another_action() {
    let mixed = hand_signed_rotation(6, None, true);
    assert_eq!(
        verify_segment(&mixed, ActivatedBelowProposal).unwrap_err(),
        "committee transition block must contain exactly one registry update"
    );
    verify_segment(&hand_signed_rotation(7, None, true), BlockDomainEpoch)
        .expect("the first guests' rule does not read the later action lists");
}

/// A signed transition whose payload text carries `key` beside the one
/// registry update is refused under both rules, with or without the
/// `new-devnet-accounts` fields in the build.
fn assert_transition_refuses_extra_key(key: &str, value: serde_json::Value) {
    for (authorization_epoch, rule) in [(6, ActivatedBelowProposal), (7, BlockDomainEpoch)] {
        let witness = hand_signed_rotation_with_key(
            authorization_epoch,
            None,
            false,
            Some((key, value.clone())),
        );
        assert!(witness.finality_ancestry[0]
            .governance_payload_json
            .contains(&format!("\"{key}\"")));
        assert_eq!(
            verify_segment(&witness, rule).unwrap_err(),
            "committee transition block must contain exactly one registry update",
            "{key} under {rule:?}"
        );
    }
}

#[test]
fn transition_block_refuses_a_root_approval() {
    let approval = root_accounts::GovernanceApproval {
        lane_control: None,
        relay_fee: None,
        successor: None,
        cancel_parameter_nonce: None,
        nonce: 1,
        inclusion_height: 9,
        next_roster: None,
        roster_effective_height: None,
        cancel_roster_nonce: None,
        retire_everyday_at: Some(20),
        witnesses: Vec::new(),
    };
    assert_transition_refuses_extra_key(
        "root_approval",
        serde_json::to_value(approval).expect("root approval"),
    );
}

#[test]
fn transition_block_refuses_a_validator_change() {
    let change = validator_profile::ValidatorChange {
        nonce: 1,
        first_effective: 12,
        previous_roster: "aa".repeat(48),
        change: validator_profile::Change::Remove {
            validator_id: "validator-5".to_string(),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![validator_profile::Approval {
            position: 0,
            signature: "bb".repeat(32),
        }],
    };
    assert_transition_refuses_extra_key(
        "validator_change",
        serde_json::to_value(change).expect("validator change"),
    );
}

#[test]
fn transition_block_refuses_a_profile_approval() {
    let approval = validator_profile::GovernanceBatchApproval {
        nonce: 1,
        inclusion_height: 9,
        signatures: vec![validator_profile::Approval {
            position: 0,
            signature: "cc".repeat(32),
        }],
    };
    assert_transition_refuses_extra_key(
        "profile_approval",
        serde_json::to_value(approval).expect("profile approval"),
    );
}

#[test]
fn transition_block_refuses_an_unknown_key() {
    assert_transition_refuses_extra_key(
        "future_action",
        serde_json::json!([{ "action_id": "tier4-future", "height": 9 }]),
    );
}

/// Verify the certified block exported by the normal L1 execution path.
#[test]
#[ignore = "requires the copied-state Solana burn rehearsal"]
fn certify_rehearsal_burn_for_local_solana() {
    let dir = std::path::PathBuf::from(std::env::var_os("SOL_EXIT_EVIDENCE").unwrap());
    let witness: PfUsdcEgressProofWitnessV1 =
        serde_json::from_slice(&std::fs::read(dir.join("local-witness.json")).unwrap()).unwrap();
    assert_eq!(witness.block.header.batch_kind, "transparent");
    verify_egress_witness_v1(&witness).unwrap();
}

/// The fixture's exit block at height `target` after an ancestry from height
/// 2, on a chain whose genesis activates compact votes at `activation`. Block
/// `h` is certified compact when `compact(h)`.
fn egress_across_activation(
    activation: Option<u64>,
    target: u64,
    compact: &dyn Fn(u64) -> bool,
) -> PfUsdcEgressProofWitnessV1 {
    egress_signed_for(None, activation, target, compact)
}

/// [`egress_across_activation`] with every block signed under the domain of
/// `signing_chain` when one is given, the witness's chain otherwise.
fn egress_signed_for(
    signing_chain: Option<&str>,
    activation: Option<u64>,
    target: u64,
    compact: &dyn Fn(u64) -> bool,
) -> PfUsdcEgressProofWitnessV1 {
    let mut witness = fixture_at(target);
    assert_eq!(witness.withdrawal_packet.finalized_height, target);
    witness.genesis.compact_vote_activation_height = activation;
    witness.genesis_hash = witness.genesis.validated_hash().expect("genesis hash");
    let signing_chain = signing_chain.unwrap_or(&witness.chain_id).to_string();
    let segment = signed_segment(
        &signing_chain,
        &witness.genesis_hash,
        witness.protocol_version,
        2..=target,
        compact,
    );
    let (validators, keys) = committee();
    let domain = consensus_v2_domain(
        signing_chain,
        witness.genesis_hash.clone(),
        witness.protocol_version,
        segment.committee_epoch,
        &validators,
    );
    let payload_hash = witness
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .expect("exit commit")
        .proposal
        .block
        .payload_hash
        .clone();
    witness.block = signed_block_record(
        &domain,
        &signing_form(&validators, target, compact(target)),
        &keys,
        target,
        segment.target.header.parent_hash.clone(),
        payload_hash,
        witness.block.header.state_root.clone(),
        witness.block.header.bridge_exit_root.clone(),
        &witness.block.header.batch_kind,
        witness.block.header.batch_id.clone(),
        witness.block.receipt_ids.clone(),
    );
    witness.prior_checkpoint_block_id = segment.prior_checkpoint_block_id;
    witness.finality_ancestry = segment.ancestry;
    witness.committee_epoch = segment.committee_epoch;
    witness.committee = segment.committee;
    witness
}

fn checkpoint_of(egress: PfUsdcEgressProofWitnessV1) -> PfUsdcCheckpointProofWitnessV1 {
    PfUsdcCheckpointProofWitnessV1 {
        schema: PFUSDC_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id: egress.chain_id,
        genesis_hash: egress.genesis_hash,
        genesis: egress.genesis,
        protocol_version: egress.protocol_version,
        prior_checkpoint_block_id: egress.prior_checkpoint_block_id,
        finality_ancestry: egress.finality_ancestry,
        block: egress.block,
        committee_epoch: egress.committee_epoch,
        committee: egress.committee,
    }
}

#[test]
fn egress_takes_the_certificate_form_from_the_genesis_activation_height() {
    assert_compact_boundary(
        |target, compact| {
            verify_egress_witness_v1(&egress_across_activation(
                Some(COMPACT_FROM),
                target,
                compact,
            ))
            .map(|_| ())
        },
        TARGET_FORM_REFUSAL,
        ANCESTRY_FORM_REFUSAL,
    );
}

#[test]
fn checkpoint_takes_the_certificate_form_from_the_genesis_activation_height() {
    assert_compact_boundary(
        |target, compact| {
            verify_checkpoint_witness_v1(&checkpoint_of(egress_across_activation(
                Some(COMPACT_FROM),
                target,
                compact,
            )))
            .map(|_| ())
        },
        TARGET_FORM_REFUSAL,
        ANCESTRY_FORM_REFUSAL,
    );
}

#[test]
fn chain_without_an_activation_height_keeps_legacy_certificates() {
    assert_legacy_only(
        |target, compact| {
            verify_egress_witness_v1(&egress_across_activation(None, target, compact)).map(|_| ())
        },
        TARGET_FORM_REFUSAL,
        ANCESTRY_FORM_REFUSAL,
    );
    assert_legacy_only(
        |target, compact| {
            verify_checkpoint_witness_v1(&checkpoint_of(egress_across_activation(
                None, target, compact,
            )))
            .map(|_| ())
        },
        TARGET_FORM_REFUSAL,
        ANCESTRY_FORM_REFUSAL,
    );
}

/// The genesis must hash to the signed genesis hash. A different genesis, or
/// the real one with another activation height, is refused by that check
/// before any certificate is read.
#[test]
fn a_genesis_other_than_the_signed_one_is_refused() {
    const REFUSED: &str = "witness genesis is not the genesis the finality check proved";
    let real = egress_across_activation(Some(COMPACT_FROM), COMPACT_FROM + 1, &chain_forms);
    verify_egress_witness_v1(&real).expect("the signed genesis");
    let mut other = real.clone();
    other.genesis.validator_count += 1;
    let mut moved = real.clone();
    moved.genesis.compact_vote_activation_height = Some(COMPACT_FROM + 1);
    let mut absent = real.clone();
    absent.genesis.compact_vote_activation_height = None;
    for witness in [other, moved, absent] {
        assert_eq!(verify_egress_witness_v1(&witness).unwrap_err(), REFUSED);
        assert_eq!(
            verify_checkpoint_witness_v1(&checkpoint_of(witness)).unwrap_err(),
            REFUSED
        );
    }
}

/// Each outer binding the genesis check compares is refused on its own, with
/// the signed genesis and hash kept; blocks signed for another chain are
/// refused by the finality domain, the ancestry's first.
#[test]
fn each_genesis_binding_and_the_signed_domain_are_checked_alone() {
    const REFUSED: &str = "witness genesis is not the genesis the finality check proved";
    let real = egress_across_activation(Some(COMPACT_FROM), COMPACT_FROM + 1, &chain_forms);
    verify_egress_witness_v1(&real).expect("the signed genesis");

    let mut outer_chain = real.clone();
    outer_chain.chain_id = "foreign-chain".to_string();
    let mut outer_version = real.clone();
    outer_version.protocol_version += 1;
    for witness in [outer_chain, outer_version] {
        assert_eq!(verify_egress_witness_v1(&witness).unwrap_err(), REFUSED);
        assert_eq!(
            verify_checkpoint_witness_v1(&checkpoint_of(witness)).unwrap_err(),
            REFUSED
        );
    }

    // The ancestry is checked before the target; a segment of the target
    // alone reaches the target's proposal.
    for (target, refused) in [
        (
            COMPACT_FROM + 1,
            "invalid consensus-v2 ancestry finality: consensus v2 QC schema or domain mismatch",
        ),
        (
            2,
            "invalid consensus-v2 finality: consensus v2 proposal domain mismatch",
        ),
    ] {
        let foreign_domain = egress_signed_for(
            Some("foreign-chain"),
            Some(COMPACT_FROM),
            target,
            &chain_forms,
        );
        assert_eq!(foreign_domain.genesis_hash, real.genesis_hash);
        assert_eq!(foreign_domain.finality_ancestry.len() as u64, target - 2);
        assert_eq!(
            verify_egress_witness_v1(&foreign_domain).unwrap_err(),
            refused
        );
        assert_eq!(
            verify_checkpoint_witness_v1(&checkpoint_of(foreign_domain)).unwrap_err(),
            refused
        );
    }
}

#[test]
fn arc_refund_binds_rejection_and_withdrawal_to_one_finalized_mixed_root() {
    use postfiat_types::{
        bridge_settlement_proof_v1, bridge_settlement_root_v1, ArcRefundWitnessV1,
        BridgeDepositRejectionLeafV1,
    };
    let mut exit = fixture();
    let (validators, keys) = committee();
    let domain = exit
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .unwrap()
        .proposal
        .domain
        .clone();
    let leaf = BridgeDepositRejectionLeafV1 {
        policy_hash: "42".repeat(48),
        route_binding: "24".repeat(32),
        deposit_id: "11".repeat(32),
    };
    let hashes = vec![
        exit.merkle_proof.leaf.commitment().unwrap(),
        leaf.commitment().unwrap(),
    ];
    let root = bridge_settlement_root_v1(&hashes).unwrap();
    exit.block = signed_block_record(
        &domain,
        &validators,
        &keys,
        10,
        exit.prior_checkpoint_block_id.clone(),
        "bb".repeat(48),
        "cc".repeat(48),
        Some(root),
        "transactions",
        "bb".repeat(48),
        vec![exit.receipt.tx_id.clone()],
    );
    exit.merkle_proof =
        bridge_settlement_proof_v1(&hashes, 0, exit.merkle_proof.leaf.clone()).unwrap();
    verify_egress_witness_v1(&exit).unwrap();
    let mut refund = ArcRefundWitnessV1 {
        checkpoint: checkpoint_of(exit),
        rejection: bridge_settlement_proof_v1(&hashes, 1, leaf.clone()).unwrap(),
    };
    assert!(super::verify_arc_refund_v1(&refund)
        .unwrap()
        .starts_with(&leaf.canonical_bytes().unwrap()));
    refund.rejection.leaf.deposit_id = "22".repeat(32);
    assert!(super::verify_arc_refund_v1(&refund).is_err());
    refund.rejection.leaf = leaf;
    refund.checkpoint.block.header.bridge_exit_root = Some("11".repeat(48));
    assert!(super::verify_arc_refund_v1(&refund).is_err());
}

#[test]
fn solana_refund_binds_expired_receipt_and_trusted_checkpoint_in_mixed_root() {
    let mut exit = fixture();
    let (validators, keys) = committee();
    let domain = exit
        .block
        .header
        .consensus_v2_commit
        .as_ref()
        .unwrap()
        .proposal
        .domain
        .clone();
    let mut receipt = [7; 144];
    receipt[..8].copy_from_slice(b"PFSOLRC2");
    receipt[80..88].copy_from_slice(b"PFEXP001");
    receipt[88..96].copy_from_slice(&10u64.to_le_bytes());
    let reconstruct = |data: &[u8]| {
        SolanaDepositExclusion::from_receipt(&"02".repeat(32), &"07".repeat(32), &[3; 32], data, 10)
            .unwrap()
    };
    let leaf = reconstruct(&receipt);
    let hashes = vec![
        exit.merkle_proof.leaf.commitment().unwrap(),
        leaf.commitment().unwrap(),
    ];
    exit.block = signed_block_record(
        &domain,
        &validators,
        &keys,
        10,
        exit.prior_checkpoint_block_id.clone(),
        "bb".repeat(48),
        "cc".repeat(48),
        Some(bridge_settlement_root_v1(&hashes).unwrap()),
        "transactions",
        "bb".repeat(48),
        vec![exit.receipt.tx_id.clone()],
    );
    let mut refund = SolanaRefundWitness {
        checkpoint: checkpoint_of(exit),
        exclusion: bridge_settlement_proof_v1(&hashes, 1, leaf.clone()).unwrap(),
    };
    let genesis = refund.checkpoint.genesis_hash.clone();
    let prior = refund.checkpoint.prior_checkpoint_block_id.clone();
    let verify = |w: &SolanaRefundWitness, expected: &SolanaDepositExclusion, root: &str| {
        super::verify_solana_refund_v1(w, expected, &genesis, &prior, root)
    };
    verify(&refund, &leaf, &validators.committee_root).unwrap();
    assert!(verify(&refund, &leaf, &"00".repeat(48)).is_err());
    receipt[112] ^= 1;
    assert!(verify(&refund, &reconstruct(&receipt), &validators.committee_root).is_err());
    refund.exclusion.siblings[0] = "21".repeat(48);
    assert!(verify(&refund, &leaf, &validators.committee_root).is_err());
    refund.exclusion.siblings[0] = hashes[0].clone();
    refund.checkpoint.block.header.bridge_exit_root = Some("11".repeat(48));
    assert!(verify(&refund, &leaf, &validators.committee_root).is_err());
}
