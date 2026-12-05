use super::*;

#[test]
fn receipt_public_values_use_exact_static_solidity_abi_layout() {
    let values = PftlUniswapReceiptPublicValuesV1 {
        proof_program_version: 1,
        pftl_chain_id_hash: [1; 32],
        pftl_genesis_hash_commitment: [2; 32],
        pftl_protocol_version: 3,
        committee_root_commitment: [18; 32],
        committee_transition_commitment: [19; 32],
        finalized_block_commitment: [20; 32],
        finalized_state_root_commitment: [21; 32],
        route_epoch: 4,
        policy_hash_commitment: [5; 32],
        route_id_commitment: [22; 32],
        route_trust_class: [23; 32],
        route_config_digest_commitment: [6; 32],
        native_nav_asset_id_commitment: [24; 32],
        settlement_asset_id_commitment: [25; 32],
        pricing_nav_epoch: 26,
        pricing_reserve_packet_hash_commitment: [27; 32],
        source_wallet_commitment: [28; 32],
        source_receipt_root_commitment: [7; 32],
        source_receipt_hash_commitment: [8; 32],
        accepted_receipt_code: [29; 32],
        packet_digest: [9; 32],
        destination_chain_id: 1,
        controller: [10; 20],
        wrapped_token: [11; 20],
        recipient: [12; 20],
        mint_amount_atoms: 250_000_000_000,
        settlement_value_atoms: 251_250_000_000,
        packet_nonce: [30; 32],
        deadline: 1_800_000_000,
        source_height: 13,
        prior_checkpoint_commitment: [14; 32],
        resulting_checkpoint_commitment: [15; 32],
        finalized_height: 16,
        proof_nullifier: [17; 32],
    };
    let encoded = values.abi_encode();
    assert_eq!(encoded.len(), 35 * 32);
    assert_eq!(&encoded[23 * 32..23 * 32 + 12], &[0; 12]);
    assert_eq!(&encoded[23 * 32 + 12..24 * 32], &[10; 20]);
    assert_eq!(&encoded[34 * 32..35 * 32], &[17; 32]);
}

#[test]
fn domain_nullifier_changes_with_any_finality_binding() {
    let base = keccak_domain(b"postfiat.pftl_uniswap.receipt_proof_nullifier.v1", b"a");
    assert_ne!(
        base,
        keccak_domain(b"postfiat.pftl_uniswap.receipt_proof_nullifier.v1", b"b")
    );
    assert_ne!(base, keccak_domain(b"other", b"a"));
}

#[test]
fn checkpoint_public_values_use_exact_static_solidity_abi_layout() {
    let values = PftlUniswapCheckpointPublicValuesV1 {
        proof_program_version: 1,
        pftl_chain_id_hash: [1; 32],
        pftl_genesis_hash_commitment: [2; 32],
        pftl_protocol_version: 3,
        prior_checkpoint_commitment: [4; 32],
        resulting_checkpoint_commitment: [5; 32],
        finalized_height: 6,
        proof_nullifier: [7; 32],
    };
    let encoded = values.abi_encode();
    assert_eq!(encoded.len(), 8 * 32);
    assert_eq!(&encoded[4 * 32..5 * 32], &[4; 32]);
    assert_eq!(&encoded[7 * 32..8 * 32], &[7; 32]);
}

mod export_v2 {
    use super::*;
    use crate::v2::ExportProofInput;

    fn receipt() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/export.json"
        ))
        .unwrap()
    }

    #[test]
    fn signed_20_bps_export_and_valid_ancestry_accepted() {
        let input = receipt();
        let ExportProofInput::Receipt { witness, .. } = &input else {
            unreachable!()
        };
        let policy = &witness
            .route_state_after
            .v2
            .as_ref()
            .unwrap()
            .primary_market_policy;
        assert_eq!(
            (policy.issue_multiplier_bps, policy.redeem_multiplier_bps),
            (10020, 9980)
        );
        let encoded = input.verify().unwrap();
        assert_eq!(
            encoded.as_slice(),
            include_bytes!("../../ethereum-contracts/test/fixtures/navcoin-export-values.bin")
        );
        let checkpoint = ExportProofInput::Checkpoint {
            target_payload_json: "[]".into(),
            witness: Box::new(PftlUniswapCheckpointProofWitnessV1 {
                schema: PFTL_UNISWAP_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.into(),
                chain_id: witness.chain_id.clone(),
                genesis_hash: witness.genesis_hash.clone(),
                protocol_version: witness.protocol_version,
                prior_checkpoint_block_id: witness.prior_checkpoint_block_id.clone(),
                finality_ancestry: witness.finality_ancestry.clone(),
                block: witness.block.clone(),
                committee_epoch: witness.committee_epoch,
                committee: witness.committee.clone(),
            }),
        };
        let cp = checkpoint.verify().unwrap();
        assert_eq!(cp.len(), 12 * 32);
        assert_eq!(&cp[9 * 32..], &encoded[37 * 32..40 * 32]);
    }

    #[test]
    fn disagreeing_route_rejected() {
        let mut input = receipt();
        let ExportProofInput::Receipt {
            base_route_config_digest,
            ..
        } = &mut input
        else {
            unreachable!()
        };
        *base_route_config_digest = "ee".repeat(48);
        assert_eq!(
            input.verify().unwrap_err(),
            "export multipliers disagree with route configuration"
        );
    }

    #[test]
    fn either_multiplier_changes_committed_route() {
        let ExportProofInput::Receipt {
            witness,
            base_route_config_digest,
            ..
        } = receipt()
        else {
            unreachable!()
        };
        let route = &witness.route_state_after;
        for (issue, redeem) in [(10021, 9980), (10020, 9979)] {
            let mut policy = route.v2.as_ref().unwrap().primary_market_policy.clone();
            policy.issue_multiplier_bps = issue;
            policy.redeem_multiplier_bps = redeem;
            policy.policy_hash = policy.computed_hash();
            assert_eq!(
                super::super::v2::verify_fees(
                    &base_route_config_digest,
                    &policy,
                    &route.route_config_digest
                )
                .unwrap_err(),
                "export multipliers disagree with route configuration"
            );
        }
    }

    #[test]
    fn forged_committee_rejected_by_signed_ancestry() {
        let mut input = receipt();
        let ExportProofInput::Receipt { witness, .. } = &mut input else {
            unreachable!()
        };
        witness.finality_ancestry[0].committee[0].node_id = "untrusted-member".into();
        assert!(input.verify().is_err());
    }

    #[test]
    fn later_signed_checkpoint_preserves_source_identity() {
        let mut input = receipt();
        let first = input.verify().unwrap();
        let ExportProofInput::Receipt { witness, .. } = &mut input else {
            unreachable!()
        };
        witness.prior_checkpoint_block_id = witness.block.header.block_hash.clone();
        witness.finality_ancestry.clear();
        witness.block = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/later-block.json"
        ))
        .unwrap();
        let next = input.verify().unwrap();
        assert_ne!(
            &first[34 * 32..35 * 32],
            &next[34 * 32..35 * 32],
            "fresh proof nullifier"
        );
        assert_eq!(
            &first[36 * 32..37 * 32],
            &next[36 * 32..37 * 32],
            "same export ID"
        );
    }

    fn rotation() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/rotation.json"
        ))
        .unwrap()
    }

    #[test]
    fn five_of_six_authorize_rotation_and_next_child() {
        let input = rotation();
        let ExportProofInput::Checkpoint { witness, .. } = &input else {
            unreachable!()
        };
        let step = &witness.finality_ancestry[0];
        for (block, members) in [
            (&step.block, &step.committee),
            (&witness.block, &witness.committee),
        ] {
            let qc = &block
                .header
                .consensus_v2_commit
                .as_ref()
                .unwrap()
                .precommit_qc;
            assert_eq!((members.len(), qc.quorum, qc.votes.len()), (6, 5, 5));
        }
        assert_eq!((step.committee_epoch, witness.committee_epoch), (7, 8));
        let output = input.verify().unwrap();
        assert_eq!(
            output.as_slice(),
            include_bytes!("../../ethereum-contracts/test/fixtures/navcoin-rotation-values.bin")
        );
        assert_ne!(&output[9 * 32..10 * 32], &output[10 * 32..11 * 32]);
        let child: ExportProofInput = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/rotation-child.json"
        ))
        .unwrap();
        let next = child.verify().unwrap();
        assert_eq!(
            next.as_slice(),
            include_bytes!(
                "../../ethereum-contracts/test/fixtures/navcoin-rotation-child-values.bin"
            )
        );
        assert_eq!(&next[4 * 32..5 * 32], &output[5 * 32..6 * 32]);
        assert_eq!(&next[9 * 32..10 * 32], &output[10 * 32..11 * 32]);
    }

    #[test]
    fn governance_endpoint_requires_an_authenticated_non_governance_child() {
        let mut input = rotation();
        let ExportProofInput::Checkpoint {
            witness,
            target_payload_json,
        } = &mut input
        else {
            unreachable!()
        };
        let step = witness.finality_ancestry.pop().unwrap();
        witness.block = step.block;
        witness.committee = step.committee;
        witness.committee_epoch = step.committee_epoch;
        *target_payload_json = step.governance_payload_json;
        assert_eq!(
            input.verify().unwrap_err(),
            "governance must be interior to a checkpoint segment"
        );
        let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
            unreachable!()
        };
        witness.block.header.batch_kind = "transactions".into();
        assert_eq!(
            input.verify().unwrap_err(),
            "archive payload differs from signed block"
        );
    }

    #[test]
    fn non_contiguous_signed_heights_rejected() {
        let mut input = receipt();
        let ExportProofInput::Receipt { witness, .. } = &mut input else {
            unreachable!()
        };
        witness.block = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/gap-block.json"
        ))
        .unwrap();
        assert_eq!(
            input.verify().unwrap_err(),
            "non-contiguous segment heights"
        );
    }

    #[test]
    fn invalid_rotation_votes_rejected() {
        for (case, expected) in [
            "QC committee mismatch",
            "duplicate or noncanonical",
            "duplicate or noncanonical",
            "not in the committee",
        ]
        .iter()
        .enumerate()
        {
            let mut input = rotation();
            let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
                unreachable!()
            };
            let votes = &mut witness.finality_ancestry[0]
                .block
                .header
                .consensus_v2_commit
                .as_mut()
                .unwrap()
                .precommit_qc
                .votes;
            match case {
                0 => {
                    votes.pop();
                }
                1 => votes[1] = votes[0].clone(),
                2 => votes.swap(1, 2),
                _ => {
                    votes[0].validator = "outsider".into();
                    votes[0].signature.signer = "outsider".into();
                }
            }
            let reason = input.verify().unwrap_err();
            assert!(reason.contains(expected), "{reason}");
        }
    }

    #[test]
    fn finalized_payload_requires_valid_governance_authorization() {
        let mut input = rotation();
        let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
            unreachable!()
        };
        let step = &mut witness.finality_ancestry[0];
        let mut batch: postfiat_types::GovernanceActionBatch =
            serde_json::from_str(&step.governance_payload_json).unwrap();
        let signature =
            &mut batch.validator_registry_updates[0].signed_authorizations[0].signature_hex;
        *signature = "00".repeat(signature.len() / 2);
        step.governance_payload_json = serde_json::to_string(&batch).unwrap();
        // The old committee signed this changed payload. Fail on its embedded authorization.
        let qc: postfiat_types::ConsensusV2QuorumCertificate = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/invalid-authorization-qc.json"
        ))
        .unwrap();
        step.block.header.block_hash = qc.block.as_ref().unwrap().block_id.clone();
        step.block
            .header
            .consensus_v2_commit
            .as_mut()
            .unwrap()
            .precommit_qc = qc;
        assert_eq!(
            input.verify().unwrap_err(),
            "committee transition authorization signature is invalid"
        );
    }

    #[test]
    fn delayed_update_cannot_be_applied_early_or_skipped() {
        #[derive(Deserialize)]
        struct DelayedUpdate {
            payload: String,
            precommit: postfiat_types::ConsensusV2QuorumCertificate,
            old_committee_child: BlockRecord,
        }
        let control: DelayedUpdate = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/delayed-update.json"
        ))
        .unwrap();
        let batch: postfiat_types::GovernanceActionBatch =
            serde_json::from_str(&control.payload).unwrap();
        assert_eq!(batch.validator_registry_updates[0].activation_height, 12);
        let mut input = rotation();
        let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
            unreachable!()
        };
        let step = &mut witness.finality_ancestry[0];
        assert_eq!(step.block.header.height, 9);
        step.governance_payload_json = control.payload;
        step.block.header.block_hash = control.precommit.block.as_ref().unwrap().block_id.clone();
        step.block
            .header
            .consensus_v2_commit
            .as_mut()
            .unwrap()
            .precommit_qc = control.precommit;
        assert_eq!(
            input.verify().unwrap_err(),
            "committee registry update does not bind old/new committees"
        );

        let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
            unreachable!()
        };
        let step = &mut witness.finality_ancestry[0];
        step.next_committee.clear();
        step.next_committee_epoch = 0;
        witness.committee = step.committee.clone();
        witness.committee_epoch = step.committee_epoch;
        witness.block = control.old_committee_child;
        // Old-authority QCs really do verify for both blocks prior to activation.
        assert_eq!(
            input.verify().unwrap_err(),
            "registry update requires a verified committee transition"
        );
    }
}
