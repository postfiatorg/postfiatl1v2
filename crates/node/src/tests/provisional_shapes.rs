//! Verification and application only. Build proofs and parent states before timing.
use super::*;

#[test]
#[ignore = "opt-in fee sizing, builds native Halo2 proofs"]
fn native_sizes() {
    use orchard::{
        builder::{Builder, BundleType},
        circuit::ProvingKey,
        keys::{FullViewingKey, Scope, SpendingKey},
        value::NoteValue,
        Anchor,
    };
    use postfiat_privacy_orchard::{
        orchard_action_from_authorized_bundle, orchard_authorizing_sighash,
    };
    use rand::rngs::OsRng;

    native_orchard(); // Original two-action control, including its padding.
    let genesis = Genesis::new("fee-sizing");
    let domain = orchard_authorizing_domain(&genesis, "orchard-v1").unwrap();
    let key = SpendingKey::from_bytes([7; 32]).unwrap();
    let recipient = FullViewingKey::from(&key).address_at(0u32, Scope::External);
    let proving_key = ProvingKey::build();
    // DEFAULT pads even a single output to two actions. Coinbase disables spends
    // and allows exactly one output. The measured action has zero value.
    for (count, kind) in [(1, BundleType::Coinbase), (8, BundleType::DEFAULT)] {
        let mut builder = Builder::new(kind, Anchor::empty_tree());
        for _ in 0..count {
            builder
                .add_output(None, recipient, NoteValue::from_raw(0), [0; 512])
                .unwrap();
        }
        let (bundle, _) = builder.build::<i64>(OsRng).unwrap().unwrap();
        let digest = orchard_authorizing_sighash(&domain, 0, &bundle).unwrap();
        let signed = bundle
            .create_proof(&proving_key, OsRng)
            .unwrap()
            .apply_signatures(OsRng, digest, &[])
            .unwrap();
        let action = orchard_action_from_authorized_bundle("orchard-v1", 0, &signed).unwrap();
        assert_eq!(action.nullifiers.len(), count);
        assert_eq!(action.output_commitments.len(), count);
        assert_eq!(action.value_balance, 0);
        measure_native(&format!("orchard_{count}"), &genesis, &action);
    }
}

#[test]
#[ignore = "opt-in fee sizing, uncached rehearsal Binius verification"]
fn pq_internal_payment() {
    use crate::pq_payment_actions as pq;
    use crate::tests::pq_payment_activation::{amendment, payment, rehearsal_genesis};
    use postfiat_types::pq_payment::{Chain, Mode, PqPool};

    let dir = unique_test_dir("fee-pq");
    let genesis = rehearsal_genesis(&dir);
    fs::remove_dir_all(dir).unwrap();
    let hash = genesis_hash(&genesis);
    assert_eq!(hash, pq_payment_fixture::GENESIS_HASH);
    let chain = Chain {
        id: &genesis.chain_id,
        genesis: hex_to_bytes(&hash).unwrap().try_into().unwrap(),
        protocol: genesis.protocol_version,
    };
    let mut gov = genesis.initial_governance();
    gov.apply(amendment(&genesis, 1));
    let rules = asset_execution_compatibility_for_genesis_and_governance(&genesis, &gov);
    let policies = gov.asset_orchard_egress_policy_registry();
    let (mut pool, _) =
        crate::pq_pool_state::prepare_pair(&PqPool::default(), &payment("pft-shield"), chain, 1)
            .unwrap();
    // Simulate a committed parent. PqPool skips pending pages during serialization,
    // but storage::pq_pool::persist writes each new pair as a separate JSON file.
    pool.pending.clear();
    let mut parent = ShieldedState::empty();
    parent.pq_pool_v1 = Some(pool);
    let pay = payment("pft-pay");
    assert_eq!(pay.parts().unwrap().0.mode, Mode::Internal);
    let page_size = std::cell::OnceCell::new();
    let floor = postfiat_execution::MIN_TRANSFER_FEE.max(postfiat_types::PQ_REHEARSAL_MIN_FEE);
    measure(
        "pq_binius_payment",
        serde_json::to_vec(&pay).unwrap().len(),
        floor,
        |_| {
            pq::clear_verified();
            (LedgerState::empty(), parent.clone())
        },
        |(ledger, shielded)| {
            let before = pq::proof_verifications();
            let receipt = pq::apply(
                &genesis, &hash, ledger, shielded, &pay, 2, rules, &gov, &policies,
            )
            .unwrap();
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(receipt.minimum_fee, floor);
            assert_eq!(pq::proof_verifications(), before + 1);
        },
        |state| {
            let pages = &state.1.pq_pool_v1.as_ref().unwrap().pending;
            let extra = match pages.len() {
                0 => 0,
                1 => {
                    let bytes = serde_json::to_vec(pages[0].as_ref()).unwrap().len();
                    assert_eq!(*page_size.get_or_init(|| bytes), bytes);
                    bytes
                }
                _ => panic!("expected one page per payment"),
            };
            serde_json::to_vec(state).unwrap().len() + extra
        },
    );
    eprintln!(
        "PQ payment: {} binary bytes, {} B retained page",
        pay.bytes().len(),
        page_size.get().unwrap()
    );
}

#[test]
#[ignore = "opt-in fee sizing, builds two v3 proofs per primary operation"]
fn private_primary() {
    use crate::tests::asset_orchard_sound_circuits_cutover_tests::primary_pricing_fixture;
    use postfiat_privacy_orchard::{
        build_asset_orchard_private_primary_issue_action_with_cutover as issue,
        build_asset_orchard_private_primary_redeem_action_with_cutover as redeem,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3 as V3,
    };

    let holder = "rCutoverHolder0000000000000000001";
    let fixture = primary_pricing_fixture(
        Account::new(holder, 100_000_000, None),
        init_pricing_read_fixture,
    );
    let store = NodeStore::new(&fixture.data_dir);
    let genesis = store.read_genesis().unwrap();
    let ledger = store.read_ledger().unwrap();
    drop(store);
    fs::remove_dir_all(&fixture.data_dir).unwrap();
    let chain = &genesis.chain_id;
    let hash = asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).unwrap();
    let version = genesis.protocol_version;
    let route = &ledger.pftl_uniswap_routes[0];
    let v2 = route.v2.as_ref().unwrap();
    let policy = &v2.primary_market_policy;
    let mut pool = OrchardPoolState::empty(ASSET_ORCHARD_POOL_ID_V1);
    ensure_orchard_root_history_for_apply(&mut pool).unwrap();
    let [base, quote] = [
        (&fixture.base_asset_id, "a1"),
        (&fixture.quote_asset_id, "a2"),
    ]
    .map(|(id, seed)| {
        let note = build_asset_orchard_wallet_note(chain, hash, version, id, 10, &seed.repeat(32))
            .unwrap();
        let output = encrypt_asset_orchard_wallet_note(chain, hash, version, &note).unwrap();
        let commitment = note.output_commitment.as_hex().to_string();
        pool.output_commitments.push(commitment.clone());
        pool.asset_orchard_outputs
            .push(AssetOrchardEncryptedOutputRecord {
                output_commitment: commitment,
                encrypted_output: bytes_to_hex(&output.to_bytes().unwrap()),
            });
        credit_asset_orchard_balance(&mut pool, id, 10).unwrap();
        note
    });
    append_orchard_root_for_genesis(&genesis, &mut pool).unwrap();
    let commitments = pool.output_commitments.clone();
    let mut parent = ShieldedState::empty();
    parent.orchard = Some(pool);
    verify_shielded_state(&parent).unwrap();
    verify_global_issued_asset_supply_caps(&ledger, &parent).unwrap();
    let rules = AssetExecutionCompatibility::strict()
        .with_asset_orchard_sound_circuits_v1_activation_height(Some(1));
    for (is_redeem, note, recipient) in [
        (false, quote, "0x1111111111111111111111111111111111111111"),
        (true, base, holder),
    ] {
        let build = if is_redeem { redeem } else { issue };
        let action = build(
            chain,
            hash,
            version,
            note,
            &"c3".repeat(32),
            &route.route_id,
            holder,
            recipient,
            &"d3".repeat(48),
            &"e3".repeat(32),
            v2.route_epoch,
            policy.policy_epoch,
            &policy.policy_hash,
            policy.pricing_nav_epoch,
            &policy.pricing_reserve_packet_hash,
            10,
            10,
            1500,
            &fixture.quote_asset_id,
            &fixture.base_asset_id,
            &commitments,
            true,
        )
        .unwrap()
        .action;
        assert_eq!(action.circuit_id, V3);
        assert_eq!(action.output_validity_action.circuit_id, V3);
        let payload = asset_orchard_private_primary_issue_payload_from_action(&action).unwrap();
        measure(
            if is_redeem {
                "asset_orchard_primary_redeem"
            } else {
                "asset_orchard_primary_issue"
            },
            serde_json::to_vec(&payload).unwrap().len(),
            0,
            |_| (ledger.clone(), parent.clone()),
            |(ledger, state)| {
                let mut proof_verified = false;
                let receipt = apply_asset_orchard_private_primary_action_to_state(
                    &mut proof_verified,
                    &genesis,
                    ledger,
                    state,
                    &payload,
                    701,
                    is_redeem,
                    false,
                    rules,
                )
                .unwrap();
                assert!(receipt.accepted && proof_verified, "{receipt:?}");
            },
            |state| serde_json::to_vec(state).unwrap().len(),
        );
    }
}
