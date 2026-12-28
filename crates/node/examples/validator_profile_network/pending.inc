{
    use postfiat_types::{
        solana_exit::TESTNET as route, VaultBridgeAllocation, VaultBridgeBucketState,
        VaultBridgeRedemption, VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
    };
    let ids = active_validator_ids(s).unwrap();
    let profile = route.descriptor();
    let a = ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(g),
        &EssentialSubsetConfig::all_of(ids.clone()),
        &postfiat_types::vault_bridge_route_amendment_kind(&profile).unwrap(),
        1,
        ids,
        GovernanceAmendmentLifecycle {
            activation_height: 9,
            veto_until_height: 0,
            paused: false,
        },
    )
    .unwrap();
    let row = postfiat_types::VaultBridgeRouteProfileActivationV1 {
        schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.into(),
        profile,
        amendment: a.clone(),
        tier4_finality_bootstrap: None,
        arc_finality_bootstrap: None,
        beacon_finality_bootstrap: None,
    };
    let rec = postfiat_types::VaultBridgeRouteProfileRecordV1::new(&row, 9).unwrap();
    s.vault_bridge_route_profiles.push(rec);
    crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
        s,
        a,
        &"ef".repeat(48),
        9,
    );
    assert!(postfiat_types::solana_exit::registered(s).is_some());
    let mut b = VaultBridgeBucketState::new(route.family, route.domain, route.policy, 10).unwrap();
    assert_eq!(b.bucket_id, route.bucket);
    b.gross_receipt_atoms = 3000000;
    b.counted_value_atoms = 3000000;
    b.redemption_queue_atoms = 3000000;
    b.last_packet_epoch = 1;
    b.validate().unwrap();
    l.vault_bridge_bucket_states.push(b);
    let owner = l.accounts[0].address.clone();
    l.vault_bridge_allocations.push(
        VaultBridgeAllocation::new(
            &g.chain_id,
            "df".repeat(48),
            route.family,
            route.bucket,
            3000000,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
            "ab".repeat(48),
            9,
        )
        .unwrap(),
    );
    for i in 1..=2 {
        let dest = format!(
            "solana-spl:{}:{}",
            route.domain.split(':').nth(1).unwrap(),
            if i == 1 {
                "58".to_owned() + &"66".repeat(31)
            } else {
                "c9a3f86aae465f0e56513864510f3997561fa2c9e85ea21dc2292309f3cd6022".to_owned()
            }
        );
        let red = VaultBridgeRedemption::new_for_exit(
            true,
            &g.chain_id,
            owner.clone(),
            owner.clone(),
            route.family,
            route.bucket,
            route.domain,
            i,
            1000000 * i,
            1,
            "af".repeat(48),
            dest,
            format!("{i:02x}").repeat(48),
            10,
        )
        .unwrap();
        l.vault_bridge_redemptions.push(red);
    }
}
