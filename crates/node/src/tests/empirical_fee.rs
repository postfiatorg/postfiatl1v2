use super::*;
use fee_measure::measure;
use postfiat_privacy_orchard::{
    build_asset_orchard_private_egress_action, build_asset_orchard_swap_action,
    verify_serialized_asset_orchard_swap_action_for_execution,
};
use postfiat_types::{AssetDefinition, TrustLine};

#[path = "provisional_shapes.rs"]
mod provisional_shapes;

#[test]
#[ignore = "opt-in fee sizing, builds an Orchard proof"]
fn native_orchard() {
    let genesis = Genesis::new("fee-sizing");
    let action = test_orchard_action_for_genesis(&genesis);
    assert_eq!(action.nullifiers.len(), 2);
    measure_native("orchard", &genesis, &action);
}

fn measure_native(family: &str, genesis: &Genesis, action: &OrchardShieldedAction) {
    let domain = orchard_authorizing_domain(genesis, &action.pool_id).unwrap();
    let verified = verify_serialized_orchard_action_with_built_key(action, &domain).unwrap();
    measure(
        family,
        serde_json::to_vec(action).unwrap().len(),
        orchard_minimum_fee_for_action(action, &verified),
        |_| ShieldedState::empty(),
        |state| {
            let proof = verify_serialized_orchard_action_with_built_key(action, &domain).unwrap();
            let r = apply_verified_orchard_action_to_shielded_state(genesis, state, action, &proof)
                .unwrap();
            assert!(r.accepted, "{r:?}");
        },
        |state| serde_json::to_vec(state).unwrap().len(),
    );
}

#[test]
#[ignore = "opt-in fee sizing, builds two AssetOrchard proofs"]
fn asset_orchard() {
    let genesis = Genesis::new("fee-sizing");
    let chain = &genesis.chain_id;
    let hash = asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).unwrap();
    let version = genesis.protocol_version;
    let domain = orchard_authorizing_domain(&genesis, ASSET_ORCHARD_POOL_ID_V1).unwrap();
    let issuer = format!("pf{}", "11".repeat(20));
    let to = format!("pf{}", "22".repeat(20));
    let mut ledger = LedgerState::new(vec![
        Account::new(&issuer, 100_000, None),
        Account::new(&to, 100_000, None),
    ]);
    let mut pool = OrchardPoolState::empty(ASSET_ORCHARD_POOL_ID_V1);
    ensure_orchard_root_history_for_apply(&mut pool).unwrap();
    let [base, quote] = [("AAA", 10, "1a"), ("BBB", 20, "1b")].map(|(code, amount, seed)| {
        let asset = AssetDefinition::new(chain, &issuer, code, 1, 6).unwrap();
        let id = &asset.asset_id;
        let note =
            build_asset_orchard_wallet_note(chain, hash, version, id, amount, &seed.repeat(32))
                .unwrap();
        let output = encrypt_asset_orchard_wallet_note(chain, hash, version, &note).unwrap();
        let commitment = note.output_commitment.as_hex().to_string();
        pool.output_commitments.push(commitment.clone());
        pool.asset_orchard_outputs
            .push(AssetOrchardEncryptedOutputRecord {
                output_commitment: commitment,
                encrypted_output: bytes_to_hex(&output.to_bytes().unwrap()),
            });
        credit_asset_orchard_balance(&mut pool, id, amount).unwrap();
        ledger.trustlines.push(
            TrustLine::new(
                &to,
                &issuer,
                id,
                100,
                postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
            )
            .unwrap(),
        );
        ledger.asset_definitions.push(asset);
        note
    });
    append_orchard_root_for_genesis(&genesis, &mut pool).unwrap();
    let commitments = pool.output_commitments.clone();
    let mut shielded = ShieldedState::empty();
    shielded.orchard = Some(pool);
    verify_shielded_state(&shielded).unwrap();

    let a = AssetTag::derive(&base.asset_id).unwrap();
    let b = AssetTag::derive(&quote.asset_id).unwrap();
    let claim = AssetOrchardPricingClaim {
        nav_epoch: 1,
        reserve_packet_hash: "aa".repeat(48),
        ratio_numerator: 2,
        ratio_denominator: 1,
        mode: "at_nav_with_band".into(),
        band_bps: 50,
        base_asset_tag_lo: a.lo,
        base_asset_tag_hi: a.hi,
        quote_asset_tag_lo: b.lo,
        quote_asset_tag_hi: b.hi,
    };
    let swap = build_asset_orchard_swap_action(
        chain,
        hash,
        version,
        [base.clone(), quote],
        [&"2a".repeat(32), &"2b".repeat(32)],
        &commitments,
        claim,
    )
    .unwrap()
    .action;
    assert_eq!(swap.fee, 0);
    measure(
        "asset_orchard_swap",
        serde_json::to_vec(&swap).unwrap().len(),
        0,
        |_| shielded.clone(),
        |state| {
            let verified = verify_serialized_asset_orchard_swap_action_for_execution(
                &swap, &domain, true, false,
            )
            .unwrap();
            let r = apply_verified_asset_orchard_swap_action_to_state(
                &genesis, state, &swap, &verified,
            )
            .unwrap();
            assert!(r.accepted, "{r:?}");
        },
        |state| serde_json::to_vec(state).unwrap().len(),
    );

    let asset = base.asset_id.clone();
    let policy = "fee-sizing";
    let disclosure = "bb".repeat(32);
    let exit = build_asset_orchard_private_egress_action(
        chain,
        hash,
        version,
        base,
        &to,
        &asset,
        10,
        0,
        policy,
        &disclosure,
        &commitments,
    )
    .unwrap()
    .action;
    let payload = asset_orchard_private_egress_payload_from_action(
        &exit,
        to,
        asset,
        policy.into(),
        disclosure,
    );
    let rules = AssetExecutionCompatibility::strict()
        .with_asset_orchard_sound_circuits_v1_activation_height(Some(1));
    measure(
        "asset_orchard_egress",
        serde_json::to_vec(&payload).unwrap().len(),
        0,
        |_| (ledger.clone(), shielded.clone()),
        |(ledger, pool)| {
            let r = apply_asset_orchard_private_egress_action_to_state(
                &mut false,
                &genesis, ledger, pool, &payload, false, false, 1, rules,
            )
            .unwrap();
            assert!(r.accepted, "{r:?}");
        },
        |state| serde_json::to_vec(state).unwrap().len(),
    );
}
