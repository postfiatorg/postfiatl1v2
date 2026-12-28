fn sample_external_lane(id: &str, reserved_atoms: u64) -> GenesisExternalLane {
    GenesisExternalLane {
        id: id.to_string(),
        reserved_atoms,
        release_window_blocks: 86_400,
        release_cap_bps: 200,
        policy: GenesisExternalLanePolicy {
            settlement: None,
            chain_id: 8453,
            lock_contract_address: format!("0x{}", "1a".repeat(20)),
            token_address: format!("0x{}", "2b".repeat(20)),
            token_runtime_code_hash: format!("0x{}", "3c".repeat(32)),
            lock_runtime_code_hash: format!("0x{}", "4d".repeat(32)),
            committee_epoch: 2,
            committee_root: format!("0x{}", "5e".repeat(48)),
            confirmation_depth: 64,
            exports_enabled: false,
        },
    }
}

/// A lane on its own Base source: genesis allows one lane per lock contract.
fn sample_external_lane_on(id: &str, reserved_atoms: u64, lock_byte: &str) -> GenesisExternalLane {
    let mut lane = sample_external_lane(id, reserved_atoms);
    lane.policy.lock_contract_address = format!("0x{}", lock_byte.repeat(20));
    lane
}

fn genesis_with_lanes(lanes: Vec<GenesisExternalLane>) -> Genesis {
    let mut genesis = Genesis::new("postfiat-local");
    genesis.external_lanes = Some(lanes);
    genesis
}

fn genesis_json_hash(genesis: &Genesis) -> String {
    let json = genesis.to_json().expect("serialize genesis");
    let mut hasher = Sha3_384::new();
    hasher.update(b"postfiat.genesis.v1");
    hasher.update([0_u8]);
    hasher.update(json.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn genesis_without_lanes_hashes_as_before() {
    let genesis = Genesis::new("postfiat-local");
    assert_eq!(genesis.external_lanes, None);
    let json = genesis.to_json().expect("serialize genesis");
    assert!(!json.contains("external_lanes"));
    assert_eq!(
        json,
        "{\n  \"chain_id\": \"postfiat-local\",\n  \"protocol_version\": 1,\n  \"validator_count\": 1,\n  \"native_supply_atoms\": 1000000000,\n  \"replicated_state_v2_activation_height\": 0\n}\n"
    );
    // The canonical vector of `genesis_hash_has_stable_canonical_test_vector`
    // (crates/execution/src/core_asset_execution_tests.rs), recomputed here.
    assert_eq!(
        genesis_json_hash(&genesis),
        "16843cd2ee2a22a98063f2269d1a06279d33598d07331e32cbf838ee9798c9219c61bc0f6509871ec74c5760277d889f"
    );
    // The WAN devnet genesis file parses and re-serialises byte for byte.
    let devnet =
        "{\n  \"chain_id\": \"postfiat-wan-devnet\",\n  \"protocol_version\": 1,\n  \"validator_count\": 6\n}\n";
    let parsed = Genesis::from_json(devnet).expect("parse devnet genesis");
    assert_eq!(parsed.to_json().expect("serialize devnet genesis"), devnet);
    assert_eq!(
        genesis_json_hash(&parsed),
        "231b1cfb63439c23bdcc3f7ea2f7f3ce7a53f9abffef8f720f47421b575f16e7f2d9ad5e61298207be2e9ce08743f870"
    );
}

#[test]
fn ledger_state_without_lanes_serializes_as_before() {
    let ledger = LedgerState::new(Vec::new());
    let json = serde_json::to_string(&ledger).expect("serialize ledger");
    assert_eq!(json, "{\"accounts\":[]}");
}

#[test]
fn genesis_rejects_lanes_at_or_above_native_supply() {
    let half = GENESIS_NATIVE_SUPPLY_ATOMS / 2;
    let at_or_above = [
        // One lane, sum == supply.
        vec![sample_external_lane("base-erc20", GENESIS_NATIVE_SUPPLY_ATOMS)],
        // Two lanes, sum == supply.
        vec![
            sample_external_lane("a", half),
            sample_external_lane_on("b", GENESIS_NATIVE_SUPPLY_ATOMS - half, "7b"),
        ],
        // Two lanes, ordinary sum == supply + 1 (far from u64 overflow).
        vec![
            sample_external_lane("a", half),
            sample_external_lane_on("b", GENESIS_NATIVE_SUPPLY_ATOMS - half + 1, "7b"),
        ],
    ];
    for lanes in at_or_above {
        let total: u64 = lanes.iter().map(|lane| lane.reserved_atoms).sum();
        assert!(total >= GENESIS_NATIVE_SUPPLY_ATOMS);
        let error = genesis_with_lanes(lanes).validate().unwrap_err();
        assert_eq!(
            error,
            format!(
                "genesis external lanes reserve {total} atoms, which must be below the native supply {GENESIS_NATIVE_SUPPLY_ATOMS}"
            )
        );
    }
    let overflow = genesis_with_lanes(vec![
        sample_external_lane("a", u64::MAX),
        sample_external_lane_on("b", 10_000, "7b"),
    ]);
    assert!(overflow.validate().unwrap_err().contains("overflows"));
    let just_below = genesis_with_lanes(vec![sample_external_lane(
        "base-erc20",
        GENESIS_NATIVE_SUPPLY_ATOMS - 1,
    )]);
    just_below.validate().expect("one atom left for the faucet");
}

#[test]
fn genesis_external_lanes_validate_against_100b_native_supply() {
    let twenty_billion_pft_atoms: u64 = 20_000_000_000_000_000;
    let lane = sample_external_lane("base-erc20", twenty_billion_pft_atoms);
    // 200 bps (2%) of 20B PFT = 400M PFT = 400_000_000_000_000 atoms; computed in u128 without overflow.
    assert_eq!(lane.window_cap_atoms(), 400_000_000_000_000);

    let mut genesis = Genesis::new("postfiat-mainnet")
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    genesis.external_lanes = Some(vec![lane]);
    genesis
        .validate()
        .expect("20B PFT lane validates under 100B PFT native supply");
    assert_eq!(
        genesis.external_lane_reserved_atoms(),
        Ok(twenty_billion_pft_atoms)
    );
    assert_eq!(
        genesis.genesis_faucet_balance_atoms(),
        Ok(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - twenty_billion_pft_atoms)
    );
    let parsed = Genesis::from_json(&genesis.to_json().expect("serialize 100B lane genesis"))
        .expect("parse 100B lane genesis");
    assert_eq!(parsed, genesis);

    let half = MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS / 2;
    let at_or_above = [
        vec![sample_external_lane(
            "base-erc20",
            MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
        )],
        vec![
            sample_external_lane("a", half),
            sample_external_lane_on("b", MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - half, "7b"),
        ],
        vec![
            sample_external_lane("a", half),
            sample_external_lane_on("b", MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - half + 1, "7b"),
        ],
    ];
    for lanes in at_or_above {
        let total: u64 = lanes.iter().map(|lane| lane.reserved_atoms).sum();
        assert!(total >= MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
        let mut rejected = Genesis::new("postfiat-mainnet")
            .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
        rejected.external_lanes = Some(lanes);
        let error = rejected.validate().unwrap_err();
        assert_eq!(
            error,
            format!(
                "genesis external lanes reserve {total} atoms, which must be below the native supply {MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS}"
            )
        );
    }

    let mut overflow = Genesis::new("postfiat-mainnet")
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    overflow.external_lanes = Some(vec![
        sample_external_lane("a", u64::MAX),
        sample_external_lane_on("b", 10_000, "7b"),
    ]);
    assert!(overflow.validate().unwrap_err().contains("overflows"));
}

#[test]
fn cap_amendment_for_a_lane_genesis_does_not_configure_is_refused() {
    let lanes = ["base-erc20"];
    let refusal = |kind: &str| external_lane_amendment_lane_refusal(kind, lanes.into_iter()).map(|(code, _)| code);
    assert_eq!(
        refusal(&external_lane_release_cap_amendment_kind("not-a-lane")),
        Some(EXTERNAL_LANE_RELEASE_CAP_LANE_NOT_CONFIGURED)
    );
    assert_eq!(refusal(&external_lane_release_cap_amendment_kind("base-erc20")), None);
    assert_eq!(refusal("orchard_pool_pause"), None);
}
