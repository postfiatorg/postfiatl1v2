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
                genesis: witness.genesis.clone(),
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

    /// Signs every block of `input` and of `extra` again under the hash of the
    /// witness genesis by `validator-0` (seed `[1; 32]`), keeping each block's
    /// height, parent, batch, state root and receipt root. A block at or above
    /// the genesis's compact vote activation height is signed in the compact
    /// form, every other one in the legacy form. Returns `extra` re-signed.
    fn resign_export(input: &mut ExportProofInput, extra: &[BlockRecord]) -> Vec<BlockRecord> {
        use postfiat_pfusdc_proofs::test_support::{
            committee_records, seeded_committee, signed_archived_block, signing_form,
        };
        let ExportProofInput::Receipt {
            witness,
            target_payload_json,
            ..
        } = input
        else {
            unreachable!()
        };
        let (validators, keys) = seeded_committee(1);
        assert_eq!(committee_records(&validators), witness.committee);
        witness.genesis_hash = witness.genesis.validated_hash().unwrap();
        let (chain_id, genesis_hash, protocol, compact_from) = (
            witness.chain_id.clone(),
            witness.genesis_hash.clone(),
            witness.protocol_version,
            witness.genesis.compact_vote_activation_height,
        );
        // Each template's old block ID gives way to its new one.
        let mut renamed = std::collections::BTreeMap::new();
        renamed.insert(
            witness.prior_checkpoint_block_id.clone(),
            witness.prior_checkpoint_block_id.clone(),
        );
        let mut sign = |template: &BlockRecord, epoch: u64, payload: &str| {
            let header = &template.header;
            let compact = compact_from.is_some_and(|from| header.height >= from);
            let block = signed_archived_block(
                &chain_id,
                &genesis_hash,
                protocol,
                epoch,
                &signing_form(&validators, header.height, compact),
                &keys,
                header.height,
                renamed[&header.parent_hash].clone(),
                header.state_root.clone(),
                header.pftl_uniswap_receipt_root.clone(),
                &header.batch_kind,
                header.batch_id.clone(),
                payload,
            );
            renamed.insert(header.block_hash.clone(), block.header.block_hash.clone());
            block
        };
        for step in &mut witness.finality_ancestry {
            step.block = sign(
                &step.block,
                step.committee_epoch,
                &step.governance_payload_json,
            );
        }
        witness.block = sign(&witness.block, witness.committee_epoch, target_payload_json);
        extra
            .iter()
            .map(|block| sign(block, witness.committee_epoch, target_payload_json))
            .collect()
    }

    /// `export.json`, `later-block.json` and `gap-block.json` are a hand-built
    /// synthetic export: one validator, `validator-0` with the ML-DSA-65 key of
    /// seed `[1; 32]`, on the chain of the genesis in `export.json`. With
    /// `PFTL_EXPORT_V2_SYNTHETIC_FIXTURE_DIR` set, this test signs every block
    /// of the committed files again ([`resign_export`]) and writes the three
    /// files and the guest's public values (`navcoin-export-values.bin`) into
    /// that directory. Signatures are hedged, so the JSON differs per run. The
    /// public values do not.
    #[test]
    fn writes_the_synthetic_export_fixtures_when_requested() {
        let Ok(dir) = std::env::var("PFTL_EXPORT_V2_SYNTHETIC_FIXTURE_DIR") else {
            return;
        };
        let dir = std::path::Path::new(&dir);
        let later: BlockRecord = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/later-block.json"
        ))
        .unwrap();
        let gap: BlockRecord = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/gap-block.json"
        ))
        .unwrap();
        let mut input = receipt();
        let [later, gap] =
            <[BlockRecord; 2]>::try_from(resign_export(&mut input, &[later, gap])).unwrap();
        let values = input.verify().expect("the re-signed export");
        let pretty =
            |value: serde_json::Value| serde_json::to_string_pretty(&value).unwrap() + "\n";
        std::fs::create_dir_all(dir).unwrap();
        for (name, json) in [
            ("export.json", pretty(serde_json::to_value(&input).unwrap())),
            (
                "later-block.json",
                pretty(serde_json::to_value(&later).unwrap()),
            ),
            (
                "gap-block.json",
                pretty(serde_json::to_value(&gap).unwrap()),
            ),
        ] {
            std::fs::write(dir.join(name), json).unwrap();
        }
        std::fs::write(dir.join("navcoin-export-values.bin"), values).unwrap();
    }

    /// `export.json` on a chain whose genesis activates compact votes at the
    /// first block of the segment, every block signed again in the compact
    /// form: each receipt entry point accepts it through to the export values.
    #[test]
    fn compact_vote_export_verifies_in_full() {
        let mut input = receipt();
        let ExportProofInput::Receipt { witness, .. } = &mut input else {
            unreachable!()
        };
        let first = witness.finality_ancestry[0].block.header.height;
        assert!(witness.genesis.compact_vote_activation_height.is_none());
        witness.genesis.compact_vote_activation_height = Some(first);
        resign_export(&mut input, &[]);
        let ExportProofInput::Receipt { witness, .. } = &input else {
            unreachable!()
        };
        for block in witness
            .finality_ancestry
            .iter()
            .map(|step| &step.block)
            .chain([&witness.block])
        {
            let commit = block.header.consensus_v2_commit.as_ref().unwrap();
            assert!(
                matches!(
                    commit.proposal.signature,
                    postfiat_types::ProposalSignature::Compact { .. }
                ),
                "block {} is signed in the compact form",
                block.header.height
            );
        }
        let values = input.verify().expect("the compact-vote export");
        // Another genesis hash and other block IDs: the same layout, other values.
        assert_eq!(
            values.len(),
            include_bytes!("../../ethereum-contracts/test/fixtures/navcoin-export-values.bin")
                .len()
        );
        verify_pftl_uniswap_receipt_witness_v2(witness).expect("receipt witness v2");
        verify_pftl_uniswap_receipt_witness_v1(witness).expect("receipt witness v1");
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
        // The witness carries the signed genesis, so the refusal is the ancestry's.
        assert_eq!(
            witness.genesis.validated_hash().unwrap(),
            witness.genesis_hash
        );
        assert_eq!(
            input.verify().unwrap_err(),
            "invalid consensus-v2 ancestry finality: consensus v2 QC schema or domain mismatch"
        );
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

    /// `rotation.json`, `rotation-child.json`, `delayed-update.json` and
    /// `delayed-update-after.json` were not written by hand. The node exported
    /// each one from a run of a six-validator network, and every signature in
    /// that run was made by the chain's own code
    /// (`crates/node/src/main_parts/tests/pftl_uniswap_export_rotation_tests.rs`,
    /// which also checks a fresh run against this guest).
    fn rotation() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/rotation.json"
        ))
        .unwrap()
    }

    fn rotation_child() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/rotation-child.json"
        ))
        .unwrap()
    }

    fn delayed_update() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/delayed-update.json"
        ))
        .unwrap()
    }

    fn delayed_update_after() -> ExportProofInput {
        serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/delayed-update-after.json"
        ))
        .unwrap()
    }

    fn checkpoint(input: &ExportProofInput) -> &PftlUniswapCheckpointProofWitnessV1 {
        let ExportProofInput::Checkpoint { witness, .. } = input else {
            unreachable!()
        };
        witness
    }

    fn checkpoint_mut(input: &mut ExportProofInput) -> &mut PftlUniswapCheckpointProofWitnessV1 {
        let ExportProofInput::Checkpoint { witness, .. } = input else {
            unreachable!()
        };
        witness
    }

    /// The one governance block of a chain-produced checkpoint, with its batch.
    fn governance(
        input: &ExportProofInput,
    ) -> (
        &PfUsdcEgressFinalityStepV1,
        postfiat_types::GovernanceActionBatch,
    ) {
        let step = checkpoint(input)
            .finality_ancestry
            .iter()
            .find(|step| step.block.header.batch_kind == "governance")
            .expect("a governance block");
        (
            step,
            serde_json::from_str(&step.governance_payload_json).unwrap(),
        )
    }

    #[test]
    fn chain_signed_rotation_and_its_child_verify() {
        let input = rotation();
        let witness = checkpoint(&input);
        let (transfer, rotation) = (&witness.finality_ancestry[0], &witness.finality_ancestry[1]);
        for (block, members) in [
            (&transfer.block, &transfer.committee),
            (&rotation.block, &rotation.committee),
            (&witness.block, &witness.committee),
        ] {
            let qc = &block
                .header
                .consensus_v2_commit
                .as_ref()
                .unwrap()
                .precommit_qc;
            assert_eq!(
                (members.len(), qc.quorum, qc.votes.len()),
                (6, 5, 6),
                "a chain round collects every validator's vote"
            );
        }
        assert_eq!(transfer.block.header.batch_kind, "transparent");
        assert!(transfer.next_committee.is_empty());
        assert_eq!(
            (rotation.committee_epoch, rotation.next_committee_epoch),
            (7, 8)
        );
        assert_eq!(witness.committee_epoch, 8);
        let output = input.verify().unwrap();
        assert_eq!(
            output.as_slice(),
            include_bytes!("../../ethereum-contracts/test/fixtures/navcoin-rotation-values.bin")
        );
        assert_ne!(&output[9 * 32..10 * 32], &output[10 * 32..11 * 32]);
        let next = rotation_child().verify().unwrap();
        assert_eq!(
            next.as_slice(),
            include_bytes!(
                "../../ethereum-contracts/test/fixtures/navcoin-rotation-child-values.bin"
            )
        );
        assert_eq!(&next[9 * 32..10 * 32], &output[10 * 32..11 * 32]);
        assert_eq!(&next[10 * 32..11 * 32], &output[10 * 32..11 * 32]);
    }

    /// The chain numbers a block's committee domain one above the committee
    /// epoch of the governance authorizations inside that block. Both numbers
    /// are signed. A change to either one in the chain fails the network test
    /// that records these files, and a change to the guest's rule fails here.
    #[test]
    fn authorization_epoch_is_one_below_the_signed_block_epoch() {
        for (input, block_epoch) in [(rotation(), 7), (delayed_update(), 8)] {
            let (step, batch) = governance(&input);
            let signed_epoch = step
                .block
                .header
                .consensus_v2_commit
                .as_ref()
                .unwrap()
                .precommit_qc
                .domain
                .committee_epoch;
            assert_eq!(signed_epoch, block_epoch);
            assert_eq!(step.committee_epoch, block_epoch);
            let update = &batch.validator_registry_updates[0];
            assert_eq!(update.signed_authorizations.len(), 6);
            for authorization in &update.signed_authorizations {
                assert_eq!(authorization.committee_epoch + 1, signed_epoch);
                assert_eq!(authorization.proposal_slot, step.block.header.height);
            }
        }
    }

    /// The V1 entry points keep the rule they were built with, under which the
    /// authorization carries the block's own epoch. They refuse the rotation
    /// the chain signed. Only the V2 entry points follow the chain, on the
    /// checkpoint path and on the receipt path.
    #[test]
    fn v1_entry_points_keep_their_rule_and_v2_entry_points_follow_the_chain() {
        let ExportProofInput::Checkpoint { witness, .. } = rotation() else {
            unreachable!()
        };
        assert_eq!(
            verify_pftl_uniswap_checkpoint_witness_v1(&witness).unwrap_err(),
            "committee transition authorization binding mismatch"
        );
        // The V2 checkpoint path is the guest's own `verify`.
        rotation().verify().expect("the chain's rule");

        // The receipt entry points on the same chain-signed rotation. These
        // blocks hold no export, so the V2 check passes the segment and stops
        // at the receipt root, while the V1 check stops inside the segment.
        let ExportProofInput::Checkpoint {
            target_payload_json,
            witness: crossing,
        } = rotation()
        else {
            unreachable!()
        };
        let ExportProofInput::Receipt {
            witness: export, ..
        } = receipt()
        else {
            unreachable!()
        };
        let witness = PftlUniswapReceiptProofWitnessV1 {
            schema: export.schema.clone(),
            chain_id: crossing.chain_id.clone(),
            genesis_hash: crossing.genesis_hash.clone(),
            genesis: crossing.genesis.clone(),
            protocol_version: crossing.protocol_version,
            prior_checkpoint_block_id: crossing.prior_checkpoint_block_id.clone(),
            finality_ancestry: crossing.finality_ancestry.clone(),
            block: crossing.block.clone(),
            committee_epoch: crossing.committee_epoch,
            committee: crossing.committee.clone(),
            receipt: export.receipt.clone(),
            receipt_merkle_proof: export.receipt_merkle_proof.clone(),
            route_state_after: export.route_state_after.clone(),
            mint_packet: export.mint_packet.clone(),
        };
        assert_eq!(
            verify_pftl_uniswap_receipt_witness_v1(&witness).unwrap_err(),
            "committee transition authorization binding mismatch"
        );
        assert_eq!(
            verify_pftl_uniswap_receipt_witness_v2(&witness).unwrap_err(),
            "finalized block has no PFTL-Uniswap receipt root"
        );
        let input = ExportProofInput::Receipt {
            target_payload_json,
            witness: Box::new(witness),
            base_route_config_digest: "ab".repeat(48),
        };
        assert_eq!(
            input.verify().unwrap_err(),
            "finalized block has no PFTL-Uniswap receipt root"
        );
    }

    /// An interior block without a transition still has to open its signed
    /// payload hash, with its own archived text and its own batch kind.
    #[test]
    fn interior_block_text_and_batch_kind_are_bound_by_its_quorum() {
        let other = match rotation() {
            ExportProofInput::Checkpoint {
                target_payload_json,
                ..
            } => target_payload_json,
            _ => unreachable!(),
        };
        for text in [other.as_str(), "[]", ""] {
            let mut input = rotation();
            let step = &mut checkpoint_mut(&mut input).finality_ancestry[0];
            assert_ne!(step.governance_payload_json, text);
            step.governance_payload_json = text.to_string();
            assert_eq!(
                input.verify().unwrap_err(),
                "archive payload differs from signed block",
                "interior text {text:?}"
            );
        }
        let mut input = rotation();
        checkpoint_mut(&mut input).finality_ancestry[0]
            .block
            .header
            .batch_kind = "governance".into();
        assert_eq!(
            input.verify().unwrap_err(),
            "archive payload differs from signed block"
        );
    }

    #[test]
    fn governance_endpoint_requires_an_authenticated_non_governance_child() {
        let mut input = rotation();
        let payload = {
            let ExportProofInput::Checkpoint { witness, .. } = &mut input else {
                unreachable!()
            };
            let step = witness.finality_ancestry.pop().unwrap();
            witness.block = step.block;
            witness.committee = step.committee;
            witness.committee_epoch = step.committee_epoch;
            step.governance_payload_json
        };
        if let ExportProofInput::Checkpoint {
            target_payload_json,
            ..
        } = &mut input
        {
            *target_payload_json = payload;
        }
        assert_eq!(
            input.verify().unwrap_err(),
            "governance must be interior to a checkpoint segment"
        );
        checkpoint_mut(&mut input).block.header.batch_kind = "transparent".into();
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

    /// The rotation block's certificate holds all six votes, as a chain round
    /// collects them. Fewer votes than the certificate ID covers, a repeated
    /// vote, a reordered vote and a vote from outside the committee are each
    /// refused.
    #[test]
    fn invalid_rotation_votes_rejected() {
        for (case, expected) in [
            "QC ID mismatch",
            "duplicate or noncanonical",
            "duplicate or noncanonical",
            "not in the committee",
        ]
        .iter()
        .enumerate()
        {
            let mut input = rotation();
            let votes = checkpoint_mut(&mut input).finality_ancestry[1]
                .block
                .header
                .consensus_v2_commit
                .as_mut()
                .unwrap()
                .precommit_qc
                .votes
                .legacy_mut()
                .unwrap();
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
            assert!(reason.contains(expected), "case {case}: {reason}");
        }
    }

    #[test]
    fn delayed_update_cannot_be_applied_early_or_skipped() {
        let input = delayed_update();
        let (step, batch) = governance(&input);
        assert_eq!(step.block.header.height, 13);
        assert!(step.next_committee.is_empty());
        let update = &batch.validator_registry_updates[0];
        assert_eq!(update.activation_height, 14);
        // The chain signed this update. It is due one block after this one.
        assert_eq!(
            input.verify().unwrap_err(),
            "registry update requires a verified committee transition"
        );

        // Presenting it as the transition applies it one block early.
        let activated = delayed_update_after();
        let after = checkpoint(&activated);
        assert_eq!((after.block.header.height, after.committee_epoch), (15, 9));
        let mut input = delayed_update();
        let step = &mut checkpoint_mut(&mut input).finality_ancestry[0];
        step.next_committee = after.committee.clone();
        step.next_committee_epoch = after.committee_epoch;
        assert_eq!(
            input.verify().unwrap_err(),
            "committee registry update does not bind old/new committees"
        );

        // From the activation block, the new committee's first block verifies.
        let values = delayed_update_after().verify().unwrap();
        assert_eq!(values.len(), 12 * 32);
    }
}

/// The finality check of every entry point takes the certificate form from
/// the genesis whose hash the chain signed.
mod compact_votes {
    use super::*;
    use crate::v2::ExportProofInput;
    use postfiat_pfusdc_proofs::test_support::*;

    const CHAIN: &str = "postfiat-pftl-uniswap-compact-test";
    const PROTOCOL: u32 = 1;
    const REFUSED: &str = "witness genesis is not the genesis the finality check proved";
    /// The receipt paths stop after finality: these blocks hold no export.
    const PAST_FINALITY: &str = "finalized block has no PFTL-Uniswap receipt root";

    fn checkpoint(
        activation: Option<u64>,
        target: u64,
        compact: &dyn Fn(u64) -> bool,
    ) -> PftlUniswapCheckpointProofWitnessV1 {
        let genesis = test_genesis(CHAIN, PROTOCOL, activation);
        let genesis_hash = genesis.validated_hash().expect("genesis hash");
        let segment = signed_segment(CHAIN, &genesis_hash, PROTOCOL, 2..=target, compact);
        PftlUniswapCheckpointProofWitnessV1 {
            schema: PFTL_UNISWAP_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.into(),
            chain_id: CHAIN.into(),
            genesis_hash,
            genesis,
            protocol_version: PROTOCOL,
            prior_checkpoint_block_id: segment.prior_checkpoint_block_id,
            finality_ancestry: segment.ancestry,
            block: segment.target,
            committee_epoch: segment.committee_epoch,
            committee: segment.committee,
        }
    }

    /// The checkpoint's segment with the export fields of `export.json`.
    fn receipt(
        checkpoint: PftlUniswapCheckpointProofWitnessV1,
    ) -> PftlUniswapReceiptProofWitnessV1 {
        let ExportProofInput::Receipt {
            witness: export, ..
        } = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/export.json"
        ))
        .unwrap()
        else {
            unreachable!()
        };
        PftlUniswapReceiptProofWitnessV1 {
            schema: PFTL_UNISWAP_RECEIPT_PROOF_WITNESS_SCHEMA_V1.into(),
            chain_id: checkpoint.chain_id,
            genesis_hash: checkpoint.genesis_hash,
            genesis: checkpoint.genesis,
            protocol_version: checkpoint.protocol_version,
            prior_checkpoint_block_id: checkpoint.prior_checkpoint_block_id,
            finality_ancestry: checkpoint.finality_ancestry,
            block: checkpoint.block,
            committee_epoch: checkpoint.committee_epoch,
            committee: checkpoint.committee,
            receipt: export.receipt,
            receipt_merkle_proof: export.receipt_merkle_proof,
            route_state_after: export.route_state_after,
            mint_packet: export.mint_packet,
        }
    }

    fn past_finality<T>(result: Result<T, String>) -> Result<(), String> {
        match result {
            Err(error) if error == PAST_FINALITY => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err("a receipt without a receipt root verified".into()),
        }
    }

    fn v2_checkpoint(witness: PftlUniswapCheckpointProofWitnessV1) -> ExportProofInput {
        ExportProofInput::Checkpoint {
            target_payload_json: "[]".into(),
            witness: Box::new(witness),
        }
    }

    fn v2_receipt(witness: PftlUniswapReceiptProofWitnessV1) -> ExportProofInput {
        ExportProofInput::Receipt {
            target_payload_json: "[]".into(),
            witness: Box::new(witness),
            base_route_config_digest: "ab".repeat(48),
        }
    }

    /// One entry point on the segment up to a target height, in the given forms.
    type Verify = dyn Fn(u64, &dyn Fn(u64) -> bool) -> Result<(), String>;

    /// Each entry point on segments built by `checkpoint(activation, ..)`.
    fn each_entry_point(activation: Option<u64>, assert: fn(&Verify)) {
        assert(&move |target, compact| {
            verify_pftl_uniswap_checkpoint_witness_v1(&checkpoint(activation, target, compact))
                .map(|_| ())
        });
        assert(&move |target, compact| {
            v2_checkpoint(checkpoint(activation, target, compact))
                .verify()
                .map(|_| ())
        });
        assert(&move |target, compact| {
            past_finality(verify_pftl_uniswap_receipt_witness_v1(&receipt(
                checkpoint(activation, target, compact),
            )))
        });
        assert(&move |target, compact| {
            past_finality(verify_pftl_uniswap_receipt_witness_v2(&receipt(
                checkpoint(activation, target, compact),
            )))
        });
        assert(&move |target, compact| {
            past_finality(v2_receipt(receipt(checkpoint(activation, target, compact))).verify())
        });
    }

    #[test]
    fn every_entry_point_takes_the_certificate_form_from_the_genesis_activation_height() {
        each_entry_point(Some(COMPACT_FROM), |verify| {
            assert_compact_boundary(verify, TARGET_FORM_REFUSAL, ANCESTRY_FORM_REFUSAL)
        });
    }

    #[test]
    fn chain_without_an_activation_height_keeps_legacy_certificates() {
        each_entry_point(None, |verify| {
            assert_legacy_only(verify, TARGET_FORM_REFUSAL, ANCESTRY_FORM_REFUSAL)
        });
    }

    /// A different genesis, or the signed one with another activation height,
    /// is refused by the genesis hash check before any certificate is read.
    #[test]
    fn a_genesis_other_than_the_signed_one_is_refused() {
        let real = checkpoint(Some(COMPACT_FROM), COMPACT_FROM + 1, &chain_forms);
        verify_pftl_uniswap_checkpoint_witness_v1(&real).expect("the signed genesis");
        let mut other = real.clone();
        other.genesis.validator_count += 1;
        let mut moved = real.clone();
        moved.genesis.compact_vote_activation_height = Some(COMPACT_FROM + 1);
        let mut absent = real.clone();
        absent.genesis.compact_vote_activation_height = None;
        for witness in [other, moved, absent] {
            assert_eq!(
                verify_pftl_uniswap_checkpoint_witness_v1(&witness).unwrap_err(),
                REFUSED
            );
            assert_eq!(
                v2_checkpoint(witness.clone()).verify().unwrap_err(),
                REFUSED
            );
            let receipt = receipt(witness);
            assert_eq!(
                verify_pftl_uniswap_receipt_witness_v1(&receipt).unwrap_err(),
                REFUSED
            );
            assert_eq!(
                verify_pftl_uniswap_receipt_witness_v2(&receipt).unwrap_err(),
                REFUSED
            );
            assert_eq!(v2_receipt(receipt).verify().unwrap_err(), REFUSED);
        }
    }
}

/// One test per refusal clause of the witness bounds checks, the receipt hash check and the route
/// state hash check. Each starts from the witness in `export.json`, which verifies, and breaks
/// only what its clause reads.
mod refusals {
    use super::*;
    use crate::v2::ExportProofInput;

    const RECEIPT_BOUNDS: &str = "PFTL-Uniswap receipt witness bounds are invalid";
    const CHECKPOINT_BOUNDS: &str = "PFTL-Uniswap checkpoint witness bounds are invalid";
    const ANCESTRY_BOUNDS: &str = "PFTL-Uniswap finality ancestry bounds are invalid";

    fn receipt() -> PftlUniswapReceiptProofWitnessV1 {
        let ExportProofInput::Receipt { witness, .. } = serde_json::from_str(include_str!(
            "../../../programs/pftl-uniswap-receipt-v2/fixtures/export.json"
        ))
        .unwrap() else {
            unreachable!()
        };
        *witness
    }

    fn checkpoint() -> PftlUniswapCheckpointProofWitnessV1 {
        let w = receipt();
        PftlUniswapCheckpointProofWitnessV1 {
            schema: PFTL_UNISWAP_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.into(),
            chain_id: w.chain_id,
            genesis_hash: w.genesis_hash,
            genesis: w.genesis,
            protocol_version: w.protocol_version,
            prior_checkpoint_block_id: w.prior_checkpoint_block_id,
            finality_ancestry: w.finality_ancestry,
            block: w.block,
            committee_epoch: w.committee_epoch,
            committee: w.committee,
        }
    }

    fn receipt_refused(message: &str, change: fn(&mut PftlUniswapReceiptProofWitnessV1)) {
        let mut witness = receipt();
        verify_pftl_uniswap_receipt_witness_v2(&witness).expect("the unchanged witness");
        change(&mut witness);
        assert_eq!(
            verify_pftl_uniswap_receipt_witness_v2(&witness).unwrap_err(),
            message
        );
    }

    fn checkpoint_refused(message: &str, change: fn(&mut PftlUniswapCheckpointProofWitnessV1)) {
        let mut witness = checkpoint();
        verify_pftl_uniswap_checkpoint_witness_v1(&witness).expect("the unchanged witness");
        change(&mut witness);
        assert_eq!(
            verify_pftl_uniswap_checkpoint_witness_v1(&witness).unwrap_err(),
            message
        );
    }

    #[test]
    fn receipt_wrong_schema() {
        receipt_refused("wrong PFTL-Uniswap receipt witness schema", |w| {
            w.schema.push('x');
        });
    }

    #[test]
    fn receipt_empty_chain_id() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.chain_id.clear();
        });
    }

    #[test]
    fn receipt_empty_genesis_hash() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.genesis_hash.clear();
        });
    }

    #[test]
    fn receipt_zero_protocol_version() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.protocol_version = 0;
        });
    }

    #[test]
    fn receipt_empty_prior_checkpoint() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.prior_checkpoint_block_id.clear();
        });
    }

    #[test]
    fn receipt_zero_committee_epoch() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.committee_epoch = 0;
        });
    }

    #[test]
    fn receipt_empty_committee() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            w.committee.clear();
        });
    }

    #[test]
    fn receipt_oversized_committee() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            let member = w.committee[0].clone();
            w.committee = vec![member; MAX_COMMITTEE_MEMBERS + 1];
        });
    }

    #[test]
    fn receipt_too_many_ancestry_steps() {
        receipt_refused(RECEIPT_BOUNDS, |w| {
            let step = w.finality_ancestry[0].clone();
            w.finality_ancestry = vec![step; MAX_FINALITY_ANCESTRY_STEPS + 1];
        });
    }

    #[test]
    fn checkpoint_wrong_schema() {
        checkpoint_refused("wrong PFTL-Uniswap checkpoint witness schema", |w| {
            w.schema.push('x');
        });
    }

    #[test]
    fn checkpoint_empty_chain_id() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            w.chain_id.clear();
        });
    }

    #[test]
    fn checkpoint_zero_protocol_version() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            w.protocol_version = 0;
        });
    }

    #[test]
    fn checkpoint_zero_committee_epoch() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            w.committee_epoch = 0;
        });
    }

    #[test]
    fn checkpoint_empty_committee() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            w.committee.clear();
        });
    }

    #[test]
    fn checkpoint_oversized_committee() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            let member = w.committee[0].clone();
            w.committee = vec![member; MAX_COMMITTEE_MEMBERS + 1];
        });
    }

    #[test]
    fn checkpoint_too_many_ancestry_steps() {
        checkpoint_refused(CHECKPOINT_BOUNDS, |w| {
            let step = w.finality_ancestry[0].clone();
            w.finality_ancestry = vec![step; MAX_FINALITY_ANCESTRY_STEPS + 1];
        });
    }

    #[test]
    fn ancestry_zero_committee_epoch() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            w.finality_ancestry[0].committee_epoch = 0;
        });
    }

    #[test]
    fn ancestry_empty_committee() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            w.finality_ancestry[0].committee.clear();
        });
    }

    #[test]
    fn ancestry_oversized_committee() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            let step = &mut w.finality_ancestry[0];
            let member = step.committee[0].clone();
            step.committee = vec![member; MAX_COMMITTEE_MEMBERS + 1];
        });
    }

    #[test]
    fn ancestry_oversized_next_committee() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            let step = &mut w.finality_ancestry[0];
            let member = step.committee[0].clone();
            step.next_committee = vec![member; MAX_COMMITTEE_MEMBERS + 1];
            step.next_committee_epoch = 1;
            step.governance_payload_json = "[]".into();
        });
    }

    #[test]
    fn ancestry_oversized_governance_payload() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            w.finality_ancestry[0].governance_payload_json = "a".repeat(1_048_577);
        });
    }

    #[test]
    fn ancestry_next_epoch_without_next_committee() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            let step = &mut w.finality_ancestry[0];
            step.next_committee.clear();
            step.next_committee_epoch = 1;
        });
    }

    #[test]
    fn ancestry_next_committee_without_next_epoch() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            let step = &mut w.finality_ancestry[0];
            step.next_committee = step.committee.clone();
            step.next_committee_epoch = 0;
            step.governance_payload_json = "[]".into();
        });
    }

    /// The bounds checks accept the largest size they allow. Only the bounds are read here:
    /// a witness this large is refused by later checks.
    #[test]
    fn sizes_at_the_limit_are_within_bounds() {
        let receipt_within = |change: fn(&mut PftlUniswapReceiptProofWitnessV1)| {
            let mut witness = receipt();
            change(&mut witness);
            assert_eq!(crate::validate_witness_bounds(&witness), Ok(()));
        };
        let checkpoint_within = |change: fn(&mut PftlUniswapCheckpointProofWitnessV1)| {
            let mut witness = checkpoint();
            change(&mut witness);
            assert_eq!(crate::validate_checkpoint_witness_bounds(&witness), Ok(()));
        };
        receipt_within(|w| w.committee = vec![w.committee[0].clone(); MAX_COMMITTEE_MEMBERS]);
        receipt_within(|w| {
            w.finality_ancestry = vec![w.finality_ancestry[0].clone(); MAX_FINALITY_ANCESTRY_STEPS];
        });
        checkpoint_within(|w| w.committee = vec![w.committee[0].clone(); MAX_COMMITTEE_MEMBERS]);
        checkpoint_within(|w| {
            w.finality_ancestry = vec![w.finality_ancestry[0].clone(); MAX_FINALITY_ANCESTRY_STEPS];
        });
        receipt_within(|w| {
            let step = &mut w.finality_ancestry[0];
            step.committee = vec![step.committee[0].clone(); MAX_COMMITTEE_MEMBERS];
        });
        receipt_within(|w| {
            let step = &mut w.finality_ancestry[0];
            step.next_committee = vec![step.committee[0].clone(); MAX_COMMITTEE_MEMBERS];
            step.next_committee_epoch = 1;
            step.governance_payload_json = "[]".into();
        });
        receipt_within(|w| {
            w.finality_ancestry[0].governance_payload_json = "a".repeat(1_048_576);
        });
    }

    #[test]
    fn ancestry_next_committee_without_payload() {
        receipt_refused(ANCESTRY_BOUNDS, |w| {
            let step = &mut w.finality_ancestry[0];
            step.next_committee = step.committee.clone();
            step.next_committee_epoch = 1;
            step.governance_payload_json.clear();
        });
    }

    #[test]
    fn receipt_hash_not_recomputed() {
        receipt_refused("receipt hash does not match its canonical fields", |w| {
            let amount = w.receipt.amount_atoms.as_mut().unwrap();
            *amount += 1;
        });
    }

    #[test]
    fn route_state_changed_after_receipt() {
        receipt_refused(
            "export receipt does not bind the supplied route state",
            |w| {
                let packets = &mut w.route_state_after.export_packets;
                packets
                    .values_mut()
                    .next()
                    .unwrap()
                    .destination_deadline_seconds += 1;
            },
        );
    }
}
