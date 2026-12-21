// Exercise the signed transaction path on the qualification fixture, using
// fresh certificates (including fresh trie proofs) for every event mutation.
#[allow(clippy::too_many_arguments)]
fn check_cancel_guardrails(
    genesis: &Genesis,
    base: &LedgerState,
    operator: &MlDsa65KeyPair,
    subscriber: &MlDsa65KeyPair,
    committee: &FastSwapCommitteeV1,
    keys: &[MlDsa65KeyPair],
    init: &SignedAssetTransaction,
    subscription: &SignedAssetTransaction,
    export: &SignedAssetTransaction,
    checkpoint: &EthereumFinalizedCheckpointV1,
) {
    use postfiat_bridge::{
        ethereum_keccak256 as k, packet_cancelled_v1_topic, packet_cancelled_v2_topic,
    };
    use postfiat_types::{
        GovernanceAmendment, GovernanceAmendmentActivationRecord, GovernanceState,
    };
    let weights = [25; 4];
    let weighted =
        postfiat_bridge::BridgeAttestationCommittee::weighted_ethereum(committee, &weights)
            .unwrap()
            .committee_root;
    let mut gov = GovernanceState::new(1);
    let kind = format!(
        "bridge_quorum_v2:{}:{}",
        bytes_to_hex(&committee.domain.committee_root.0),
        bytes_to_hex(&weights)
    );
    let epoch = committee.domain.committee_epoch as u32;
    gov.amendments.push(GovernanceAmendment {
        amendment_id: "binding".into(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        instance_id: String::new(),
        proposal_id: String::new(),
        certificate_id: String::new(),
        proposer: String::new(),
        validators: vec![],
        quorum: 3,
        kind: kind.clone(),
        value: epoch,
        activation_height: 3,
        veto_until_height: 2,
        paused: false,
        support: vec![],
        votes: vec![],
        signed_authorizations: vec![],
    });
    gov.amendment_activation_records
        .push(GovernanceAmendmentActivationRecord {
            schema: String::new(),
            activation_record_id: String::new(),
            amendment_id: "binding".into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            batch_id: String::new(),
            kind,
            value: epoch,
            previous_value: 0,
            new_value: epoch,
            activation_height: 3,
            veto_until_height: 2,
            activated_height: 3,
        });
    for upgraded in [false, true] {
        let gate = if upgraded { 5 } else { 15 };
        let rules = AssetExecutionCompatibility::strict()
            .with_bridge_quorum_policy_v2_activation_height(Some(1))
            .with_bridge_cancel_v2_activation_height(Some(gate))
            .with_bridge_quorum_bindings(&gov);
        let mut ledger = base.clone();
        ledger.fastswap_committees.push(committee.clone());
        let AssetTransactionOperation::PftlUniswapRouteInit(mut deployment) =
            init.unsigned.operation.clone()
        else {
            unreachable!()
        };
        let id = deployment.route_id.clone();
        let mut cp = checkpoint.clone();
        cp.block_number = 140;
        cp.observed_head_number = 152;
        let created = if upgraded { 5 } else { 1 };
        if upgraded {
            assert_eq!(
                crate::execute_asset_transaction_with_compatibility(
                    genesis,
                    &mut ledger,
                    init,
                    created,
                    rules
                )
                .code,
                "pftl_uniswap_bridge_policy_committee_not_governed"
            );
            deployment
                .ethereum_verification_policy
                .as_mut()
                .unwrap()
                .committee_root = weighted;
            cp.committee_root = weighted;
        }
        let init = signed_asset_transaction_with_minimum_fee(
            genesis,
            &ledger,
            operator,
            PFTL_UNISWAP_ROUTE_INIT_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::PftlUniswapRouteInit(deployment.clone()),
        );
        let result = crate::execute_asset_transaction_with_compatibility(
            genesis,
            &mut ledger,
            &init,
            created,
            rules,
        );
        assert!(result.accepted, "{result:?}");
        let AssetTransactionOperation::PftlUniswapPrimarySubscribe(mut sub) =
            subscription.unsigned.operation.clone()
        else {
            unreachable!()
        };
        sub.settlement_value_atoms = 420;
        let sub = signed_asset_transaction_with_minimum_fee(
            genesis,
            &ledger,
            subscriber,
            PFTL_UNISWAP_PRIMARY_SUBSCRIBE_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::PftlUniswapPrimarySubscribe(sub),
        );
        let result = crate::execute_asset_transaction_with_compatibility(
            genesis,
            &mut ledger,
            &sub,
            9,
            rules,
        );
        assert!(result.accepted, "{result:?}");
        let AssetTransactionOperation::PftlUniswapExportDebit(mut debit) =
            export.unsigned.operation.clone()
        else {
            unreachable!()
        };
        debit.amount_atoms = 60;
        debit.destination_deadline_seconds = 500;
        debit.refund_delay_blocks = 10;
        if upgraded {
            assert_eq!(
                crate::execute_asset_transaction_with_compatibility(
                    genesis,
                    &mut ledger,
                    export,
                    10,
                    rules
                )
                .code,
                "pftl_uniswap_cancel_settlement_missing"
            );
            debit.settlement_value_atoms = Some(420);
        } else {
            let mut before = ledger.clone();
            assert!(
                crate::execute_asset_transaction_with_compatibility(
                    genesis,
                    &mut before,
                    export,
                    14,
                    rules
                )
                .accepted
            );
            assert_eq!(
                crate::execute_asset_transaction_with_compatibility(
                    genesis,
                    &mut ledger,
                    export,
                    15,
                    rules
                )
                .code,
                "pftl_uniswap_legacy_handoff_export_disabled"
            );
            let mut reused = deployment.clone();
            reused.route_id = "reused".into();
            let policy = reused.ethereum_verification_policy.as_mut().unwrap();
            policy.committee_root = weighted;
            for same_address in [true, false] {
                let mut bad = reused.clone();
                if same_address {
                    bad.ethereum_verification_policy
                        .as_mut()
                        .unwrap()
                        .handoff_controller_code_hash = [0xaa; 32];
                } else {
                    bad.handoff_controller = format!("0x{}", "aa".repeat(20));
                }
                assert_eq!(
                    crate::pftl_uniswap_ethereum_verification::verify_live_route_initialization(
                        genesis, &ledger, &rules, 15, &bad
                    )
                    .unwrap_err()
                    .0,
                    "pftl_uniswap_cancel_lineage_invalid"
                );
            }
        }
        let export = signed_asset_transaction_with_minimum_fee(
            genesis,
            &ledger,
            subscriber,
            PFTL_UNISWAP_EXPORT_DEBIT_TRANSACTION_KIND,
            4,
            AssetTransactionOperation::PftlUniswapExportDebit(debit.clone()),
        );
        let result = crate::execute_asset_transaction_with_compatibility(
            genesis,
            &mut ledger,
            &export,
            10,
            rules,
        );
        assert!(result.accepted, "{result:?}");
        let mut replay_parent = ledger.clone();
        let mut other = deployment.clone();
        other.route_id = "another-route".into();
        other.handoff_controller = format!("0x{}", "ab".repeat(20));
        other.ethereum_verification_policy = None;
        other.route_trust_class = "CONTROLLED".into();
        other.live_value_enabled = false;
        apply_pftl_uniswap_route_init(genesis, &mut ledger, &other, 12).unwrap();
        apply_pftl_uniswap_route_pause(
            &mut ledger,
            &postfiat_types::PftlUniswapRoutePauseOperation {
                operator: other.operator,
                route_id: other.route_id,
                paused: true,
            },
            13,
        )
        .unwrap();
        ledger.block_pftl_receipt_root().unwrap();
        let history = &ledger.pftl_uniswap_receipts;
        let route = ledger.pftl_uniswap_route(&id).unwrap();
        let packet = &route.export_packets[&debit.packet_hash];
        check_receipt_prefixes(&ledger, &id, &debit.packet_hash);
        check_refund_supply_trace(route, &debit.packet_hash);
        let hash = history.debit_hash(&id, packet).unwrap();
        let binding =
            postfiat_bridge::source_receipt_commitment(&history.root_at(12).unwrap(), &hash);
        assert_eq!(history.root_at(10), history.root_at(11));
        assert_ne!(history.root_at(10), history.root_at(12));
        assert_ne!(history.root_at(12), history.root_at(13));
        let topics = [
            if upgraded {
                packet_cancelled_v2_topic()
            } else {
                packet_cancelled_v1_topic()
            },
            [0x30; 32],
            k(&[0x16; 48]),
            if upgraded { k(id.as_bytes()) } else { binding },
        ];
        let data = if upgraded {
            let mut recipient = [0u8; 32];
            recipient[12..].fill(0x44);
            [
                binding,
                k(debit.owner.as_bytes()),
                recipient,
                k(&hex_to_bytes(&route.native_nav_asset_id).unwrap()),
                k(&hex_to_bytes(&route.settlement_asset_id).unwrap()),
                p0_ethereum_abi_u64(60),
                p0_ethereum_abi_u64(420),
                p0_ethereum_abi_u64(500),
                p0_ethereum_abi_u64(501),
                p0_ethereum_abi_u64(140),
            ]
            .concat()
        } else {
            [p0_ethereum_abi_u64(500), p0_ethereum_abi_u64(501)].concat()
        };
        let build = |topics: &[[u8; 32]], data: &[u8]| {
            let (root, receipt_proof) =
                p0_ethereum_receipt_proof(cp.handoff_controller, topics, data);
            let mut check = cp.clone();
            check.receipts_root = root;
            let certificate = p0_ethereum_checkpoint_certificate(committee, keys, check);
            PftlUniswapRefundSourceOperation {
                operator: deployment.operator.clone(),
                route_id: id.clone(),
                packet_hash: debit.packet_hash.clone(),
                non_consumption_proof_hash: pftl_uniswap_non_consumption_proof_hash(
                    &id,
                    &debit.packet_hash,
                    20,
                )
                .unwrap(),
                external_event_proof: Some(EthereumExternalEventProofV1 {
                    inbound: None,
                    checkpoint_certificate: certificate,
                    receipt_proof,
                    log_index: 0,
                }),
                cancelled_height: Some(140),
                finalized_height: Some(152),
                source_receipt_height: Some(12),
            }
        };
        let good = build(&topics, &data);
        let sign_refund = |on: &LedgerState, op: PftlUniswapRefundSourceOperation| {
            let seq = on.account(&deployment.operator).unwrap().sequence + 1;
            signed_asset_transaction_with_minimum_fee(
                genesis,
                on,
                operator,
                PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND,
                seq,
                AssetTransactionOperation::PftlUniswapRefundSource(op),
            )
        };
        let mut replay = rules;
        replay.allow_unverified_pftl_uniswap_bridge_replay = true;
        let execute = |on: &mut LedgerState, op: PftlUniswapRefundSourceOperation, height: u64| {
            let tx = sign_refund(on, op);
            crate::execute_asset_transaction_with_compatibility(genesis, on, &tx, height, replay)
        };
        // No block-root hook or reload on the replay branch between the debit
        // at 10 and refund at 20. Build the witness on an independent restore.
        let mut reload: LedgerState =
            serde_json::from_slice(&serde_json::to_vec(&replay_parent).unwrap()).unwrap();
        let at_debit = postfiat_bridge::source_receipt_commitment(
            &reload.pftl_uniswap_receipts.root_at(19).unwrap(),
            &hash,
        );
        let mut replay_topics = topics;
        let mut replay_data = data.clone();
        if upgraded {
            replay_data[..32].copy_from_slice(&at_debit);
        } else {
            replay_topics[3] = at_debit;
        }
        let mut refund = build(&replay_topics, &replay_data);
        refund.source_receipt_height = Some(19);
        let mut rejected = replay_parent.clone();
        assert!(!execute(&mut rejected, good.clone(), 20).accepted);
        assert_eq!(rejected, replay_parent);
        let tx = sign_refund(&replay_parent, refund);
        let replay_same_tx = |on: &mut LedgerState| {
            crate::execute_asset_transaction_with_compatibility(genesis, on, &tx, 20, replay)
        };
        let replayed = replay_same_tx(&mut replay_parent);
        assert!(replayed.accepted, "{replayed:?}");
        assert_eq!(replayed, replay_same_tx(&mut reload));
        assert_eq!(replay_parent, reload);
        let reject = |op, height, expected| {
            let mut before = ledger.clone();
            let receipt = execute(&mut before, op, height);
            assert_eq!(receipt.code, expected, "{receipt:?}");
            assert_eq!(before, ledger);
        };
        let mut shallow = good.clone();
        shallow
            .external_event_proof
            .as_mut()
            .unwrap()
            .checkpoint_certificate
            .checkpoint
            .observed_head_number = 151;
        reject(shallow, 20, "invalid_pftl_uniswap_ethereum_checkpoint");
        reject(good.clone(), 19, "pftl_uniswap_refund_before_window");
        if !upgraded {
            reject(good.clone(), 14, "pftl_uniswap_cancel_heights_invalid");
        }
        let mut missing = good.clone();
        missing.cancelled_height = None;
        missing.finalized_height = None;
        missing.source_receipt_height = None;
        reject(missing.clone(), 20, "pftl_uniswap_cancel_heights_invalid");
        let mut paused = ledger.clone();
        let paused_route = paused.pftl_uniswap_route_mut(&id).unwrap();
        paused_route.paused = true;
        paused_route.live_value_enabled = false;
        assert_eq!(
            execute(&mut paused, missing, 20).code,
            "pftl_uniswap_cancel_heights_invalid"
        );
        assert!(execute(&mut paused, good.clone(), 20).accepted);
        for (claims, supply, expected) in [
            (59, 0, "pftl_uniswap_claim_underflow"),
            (60, u64::MAX, "pftl_uniswap_supply_overflow"),
        ] {
            let mut invalid = ledger.clone();
            let route = invalid.pftl_uniswap_route_mut(&id).unwrap();
            route.outstanding_bridge_claims_atoms = claims;
            route.pftl_spendable_supply_atoms = supply;
            let original = invalid.clone();
            assert_eq!(execute(&mut invalid, good.clone(), 20).code, expected);
            assert_eq!(invalid, original);
        }
        let mismatch = "pftl_uniswap_ethereum_cancellation_binding_mismatch";
        for tree in [10, 13, 20] {
            let mut wrong = good.clone();
            wrong.source_receipt_height = Some(tree);
            reject(
                wrong,
                20,
                if tree == 20 {
                    "pftl_uniswap_export_receipt_invalid"
                } else {
                    mismatch
                },
            );
        }
        let mut wrong = topics;
        wrong[0] = if upgraded {
            packet_cancelled_v1_topic()
        } else {
            packet_cancelled_v2_topic()
        };
        reject(
            build(&wrong, &data),
            20,
            "pftl_uniswap_cancel_version_mismatch",
        );
        wrong[0] = [0x88; 32];
        reject(
            build(&wrong, &data),
            20,
            "invalid_pftl_uniswap_ethereum_receipt_proof",
        );
        for i in 1..4 {
            let mut bad = topics;
            bad[i] = [0x74; 32];
            reject(build(&bad, &data), 20, mismatch);
        }
        if upgraded {
            for word in 0..10 {
                let mut bad = data.clone();
                if word == 9 {
                    bad[319] = 139;
                } else {
                    bad[32 * word + 31] ^= 1;
                }
                reject(
                    build(&topics, &bad),
                    20,
                    if word == 9 {
                        "pftl_uniswap_ethereum_height_mismatch"
                    } else {
                        mismatch
                    },
                );
            }
            let mut bad = data.clone();
            bad[191] = 59;
            reject(build(&topics, &bad), 20, mismatch);
        }
        let mut restored: LedgerState =
            serde_json::from_slice(&serde_json::to_vec(&ledger).unwrap()).unwrap();
        restored.rebuild_pftl_receipt_index().unwrap();
        assert_eq!(
            restored.pftl_uniswap_receipts.root_at(12),
            history.root_at(12)
        );
        if upgraded {
            fill_refund_parent(&mut restored);
        }
        let before = restored.pftl_uniswap_receipts.len();
        let result = execute(&mut restored, good.clone(), 20);
        assert!(result.accepted, "{result:?}");
        assert_eq!(restored.pftl_uniswap_receipts.len(), before + 1);
        if upgraded {
            assert_eq!(before + 1, postfiat_types::MAX_PFTL_UNISWAP_RECEIPTS);
            let row = restored.pftl_uniswap_receipts.last().unwrap().clone();
            assert!(restored
                .append_pftl_receipt(row)
                .unwrap_err()
                .contains("collection limit"));
        }
        let credited = restored.pftl_uniswap_route(&id).unwrap();
        assert_eq!(credited.outstanding_bridge_claims_atoms, 0);
        assert_eq!(credited.native_spendable_balances_atoms[&debit.owner], 60);
        assert_eq!(
            execute(&mut restored, good, 21).code,
            "pftl_uniswap_packet_not_refundable"
        );
    }
}

fn check_primary_cancellation_bindings(ledger: &LedgerState, id: &str, packet_hash: &str) {
    use crate::pftl_uniswap_ethereum_verification::verify_cancellation_log;
    use postfiat_bridge::{
        ethereum_keccak256 as k, packet_cancelled_v1_topic, packet_cancelled_v2_topic,
        EthereumLogV1,
    };
    let route = ledger.pftl_uniswap_route(id).unwrap();
    let packet = &route.export_packets[packet_hash];
    let history = &ledger.pftl_uniswap_receipts;
    ledger.block_pftl_receipt_root().unwrap();
    let receipt = postfiat_bridge::source_receipt_commitment(
        &history.root_at(packet.source_height).unwrap(),
        &history.debit_hash(id, packet).unwrap(),
    );
    let raw = hex_to_bytes(packet_hash).unwrap();
    let primary = k(&[
        p0_ethereum_abi_u64(64).to_vec(),
        p0_ethereum_abi_u64(160).to_vec(),
        p0_ethereum_abi_dynamic(b"postfiat.pftl_uniswap.source_packet.v1"),
        p0_ethereum_abi_dynamic(&raw),
    ]
    .concat());
    for upgraded in [false, true] {
        let mut log = EthereumLogV1 {
            emitter: hex_to_bytes(&route.handoff_controller[2..])
                .unwrap()
                .try_into()
                .unwrap(),
            topics: vec![
                if upgraded {
                    packet_cancelled_v2_topic()
                } else {
                    packet_cancelled_v1_topic()
                },
                hex_to_bytes(packet.ethereum_packet_digest.as_ref().unwrap())
                    .unwrap()
                    .try_into()
                    .unwrap(),
                primary,
                if upgraded { k(id.as_bytes()) } else { receipt },
            ],
            data: if upgraded {
                [
                    receipt,
                    k(packet.source_wallet.as_bytes()),
                    p0_ethereum_abi_address([0x44; 20]),
                    k(&hex_to_bytes(&route.native_nav_asset_id).unwrap()),
                    k(&hex_to_bytes(&route.settlement_asset_id).unwrap()),
                    p0_ethereum_abi_u64(100),
                    p0_ethereum_abi_u64(704),
                    p0_ethereum_abi_u64(1800),
                    p0_ethereum_abi_u64(1801),
                    p0_ethereum_abi_u64(140),
                ]
                .concat()
            } else {
                [p0_ethereum_abi_u64(1800), p0_ethereum_abi_u64(1801)].concat()
            },
        };
        let verify = |log: &EthereumLogV1| {
            verify_cancellation_log(route, packet, log, receipt, 140, upgraded)
        };
        verify(&log).unwrap();
        let mismatch = "pftl_uniswap_ethereum_cancellation_binding_mismatch";
        for i in 1..4 {
            let mut bad = log.clone();
            bad.topics[i] = [0x99; 32];
            assert_eq!(verify(&bad).unwrap_err().0, mismatch);
        }
        for i in 0..log.data.len() / 32 {
            let mut bad = log.clone();
            bad.data[i * 32 + 31] ^= 1;
            assert_eq!(
                verify(&bad).unwrap_err().0,
                if i == 9 {
                    "pftl_uniswap_ethereum_height_mismatch"
                } else {
                    mismatch
                }
            );
        }
        log.topics[2] = k(&raw);
        assert_eq!(verify(&log).unwrap_err().0, mismatch);
    }
}

// Compare block-end and restored indexes with the offline all-route tree.
// The first three leaves belong to one route. The next two are independent.
fn check_receipt_prefixes(ledger: &LedgerState, id: &str, packet_hash: &str) {
    use postfiat_types::{
        pftl_uniswap_consensus_receipt_computed_hash as hash,
        pftl_uniswap_consensus_receipt_root as root,
    };
    let rows = &ledger.pftl_uniswap_receipts;
    let route = ledger.pftl_uniswap_route(id).unwrap();
    let packet = &route.export_packets[packet_hash];
    let debit = rows
        .iter()
        .find(|r| r.transition == "export_debit")
        .unwrap();
    let init = rows
        .iter()
        .find(|r| r.route_id == id && r.transition == "route_init")
        .unwrap();
    let mut changed = route.clone();
    changed
        .ethereum_verification_policy
        .as_mut()
        .unwrap()
        .handoff_controller_code_hash = [0x33; 32];
    assert_eq!(rows.lineage_height(&changed), None);
    let mut branch = ledger.clone();
    let mut enriched = rows.last().unwrap().clone();
    enriched.transition = "primary_redeemed".into();
    enriched.block_height = 16;
    enriched.redemption_settlement = Some(postfiat_types::PftlUniswapRedemptionSettlement {
        settlement_asset_id: route.settlement_asset_id.clone(),
        settlement_recipient: "holder".into(),
        settlement_value_atoms: 99,
        spread_recipient: "treasury".into(),
        spread_value_atoms: 1,
    });
    assert!(branch.append_pftl_receipt(enriched.clone()).is_err());
    enriched.receipt_hash = hash(&enriched);
    branch.append_pftl_receipt(enriched.clone()).unwrap();
    assert!(branch.append_pftl_receipt(enriched).is_err());
    branch.block_pftl_receipt_root().unwrap();
    let mut restored: LedgerState =
        serde_json::from_slice(&serde_json::to_vec(&branch).unwrap()).unwrap();
    restored.rebuild_pftl_receipt_index().unwrap();
    assert_eq!(
        restored.pftl_uniswap_receipts.debit_hash(id, packet),
        rows.debit_hash(id, packet)
    );
    for height in [init.block_height, 9, 10, 11, 12, 13, 14, 16, 17] {
        let prefix: Vec<_> = branch
            .pftl_uniswap_receipts
            .iter()
            .filter(|r| r.block_height <= height)
            .cloned()
            .collect();
        let expected = root(&prefix).unwrap();
        for index in [
            &branch.pftl_uniswap_receipts,
            &restored.pftl_uniswap_receipts,
        ] {
            assert_eq!(bytes_to_hex(&index.root_at(height).unwrap()), expected);
        }
    }
    assert_eq!(rows.len() + 1, branch.pftl_uniswap_receipts.len());
    assert_eq!(rows.root_at(16), rows.root_at(13));
    for invalid in 0..7 {
        let mut broken = ledger.clone();
        let mut row = debit.clone();
        match invalid {
            0 => (),
            1 => row.wallet = Some("another".into()),
            2 => row.route_id = "unknown".into(),
            3 => row.block_height += 1,
            4 => {
                row = init.clone();
                row.block_height += 1;
            }
            5 => row.amount_atoms = Some(59),
            _ => row.burn_event_hash = Some("dd".repeat(48)),
        }
        if invalid != 5 {
            row.receipt_hash = hash(&row);
        }
        broken.pftl_uniswap_receipts.push(row);
        assert_eq!(broken.pftl_uniswap_receipts.root_at(12), None);
        assert!(broken.rebuild_pftl_receipt_index().is_err());
        assert_eq!(broken.pftl_uniswap_receipts.debit_hash(id, packet), None);
    }
    let mut missing = ledger.clone();
    missing.pftl_uniswap_receipts.clear();
    for r in rows.iter().filter(|r| r.transition != "export_debit") {
        missing.pftl_uniswap_receipts.push(r.clone());
    }
    assert!(missing.rebuild_pftl_receipt_index().is_err());
}

fn check_refund_supply_trace(route: &postfiat_types::PftlUniswapConsensusRouteState, hash: &str) {
    let mut state = route.clone();
    let packet = state.export_packets[hash].clone();
    state.route_supply_cap_atoms = 1_000;
    state.authorized_valid_supply_atoms = 1_000;
    state.other_registered_venue_supply_atoms = 50;
    for (native, claims, wrapped, imports, amount, status) in [
        (800, 0, 150, 0, 0, ""),
        (740, 60, 150, 0, 60, "source_debited"),
        (800, 0, 150, 0, 60, "source_refunded"),
        (760, 0, 190, 0, 40, "destination_consumed"),
        (760, 0, 165, 25, 40, "destination_consumed"),
        (785, 0, 165, 0, 40, "destination_consumed"),
    ] {
        state.pftl_spendable_supply_atoms = native;
        state
            .native_spendable_balances_atoms
            .insert(packet.source_wallet.clone(), native);
        state.outstanding_bridge_claims_atoms = claims;
        state.ethereum_spendable_supply_atoms = wrapped;
        state.pending_return_import_claims_atoms = imports;
        if amount == 0 {
            state.export_packets.clear();
            state.export_nonces.clear();
        } else {
            let mut row = packet.clone();
            if amount == 40 {
                row.packet_hash = "aa".repeat(48);
            }
            row.amount_atoms = amount;
            row.status = status.into();
            state.export_packets.insert(row.packet_hash.clone(), row);
        }
        state.validate().unwrap();
        let mut invalid = state.clone();
        invalid.outstanding_bridge_claims_atoms += 1;
        invalid.other_registered_venue_supply_atoms -= 1;
        assert!(invalid.validate().unwrap_err().contains("claims differ"));
    }
}

// One open slot at the collection ceiling. Build and seal the parent
// separately so execution cannot silently reconstruct it during the refund.
fn fill_refund_parent(ledger: &mut LedgerState) {
    let mut row = ledger.pftl_uniswap_receipts.last().unwrap().clone();
    row.block_height = 17;
    for i in ledger.pftl_uniswap_receipts.len()..postfiat_types::MAX_PFTL_UNISWAP_RECEIPTS - 1 {
        row.state_before_hash = format!("{i:096x}");
        row.receipt_hash = postfiat_types::pftl_uniswap_consensus_receipt_computed_hash(&row);
        ledger.append_pftl_receipt(row.clone()).unwrap();
    }
    assert!(ledger.pftl_uniswap_receipts.has_parent_coverage(20));
    ledger.block_pftl_receipt_root().unwrap();
    assert!(ledger.pftl_uniswap_receipts.has_parent_coverage(20));
}
