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
}
