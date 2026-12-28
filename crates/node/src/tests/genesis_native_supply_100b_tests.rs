use super::*;
use postfiat_types::{
    GenesisExternalLane, GenesisExternalLanePolicy, GENESIS_NATIVE_SUPPLY_ATOMS,
    MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
};

const FIFTY_BILLION_PFT_ATOMS: u64 = 50_000_000_000_000_000;
const THIRTY_BILLION_PFT_ATOMS: u64 = 30_000_000_000_000_000;
const TWENTY_FIVE_BILLION_PFT_ATOMS: u64 = 25_000_000_000_000_000;

fn sample_mainnet_lane(reserved_atoms: u64) -> GenesisExternalLane {
    GenesisExternalLane {
        id: "base-erc20".to_string(),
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

fn apply_transfer_amount(data_dir: &Path, label: &str, to: &str, amount: u64) -> Receipt {
    let batch_file = data_dir.join(format!("{label}.batch.json"));
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.to_path_buf(),
        key_file: None,
        to: to.to_string(),
        amount,
        batch_file: batch_file.clone(),
    })
    .expect("create transfer batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply transfer batch");
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert!(receipts[0].accepted, "{receipts:?}");
    receipts.into_iter().next().expect("one receipt")
}

#[test]
fn genesis_100b_supply_supports_multi_billion_transfers_and_conservation() {
    let data_dir = unique_test_dir("postfiat-100b-supply-e2e");
    let status = init_with_native_supply(
        InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-mainnet-100b".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
    )
    .expect("init 100B PFT chain");

    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read genesis");
    assert_eq!(
        genesis.native_supply_atoms,
        Some(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS)
    );
    assert_eq!(
        genesis.expected_native_supply_atoms(),
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS
    );
    assert_eq!(status.genesis_hash, genesis_hash(&genesis));

    let faucet = read_faucet_account_file(&data_dir.join(FAUCET_ACCOUNT_FILE)).expect("faucet");
    assert_eq!(faucet.balance, MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);

    let ledger_zero = store.read_ledger().expect("ledger at height 0");
    let shielded = store.read_shielded().expect("shielded");
    assert_eq!(
        native_pft_live_total(&ledger_zero, &shielded).expect("live total at height 0"),
        u128::from(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS)
    );
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("height-zero 100B chain verifies");

    // 50B PFT transfer to a new recipient.
    let recipient = "pf100bsupply000000000000000000000000000001";
    let receipt1 = apply_transfer_amount(
        &data_dir,
        "transfer-50b",
        recipient,
        FIFTY_BILLION_PFT_ATOMS,
    );
    let ledger1 = store.read_ledger().expect("ledger after 50B transfer");
    assert_eq!(
        ledger1
            .account(recipient)
            .expect("recipient account")
            .balance,
        FIFTY_BILLION_PFT_ATOMS
    );
    let faucet_after_1 = ledger1
        .account(&faucet.address)
        .expect("faucet account")
        .balance;
    assert_eq!(
        faucet_after_1,
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - FIFTY_BILLION_PFT_ATOMS - receipt1.fee_burned
    );

    // Near-full-supply transfer draining the faucet down to exact ACCOUNT_RESERVE.
    let probe_amount = faucet_after_1
        .checked_sub(ACCOUNT_RESERVE)
        .expect("remaining above reserve");
    let quote = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: faucet.address.clone(),
        to: recipient.to_string(),
        amount: probe_amount,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .expect("quote near-full-supply transfer");
    assert_eq!(quote.sender_balance, faucet_after_1);
    let drain_amount = faucet_after_1
        .checked_sub(ACCOUNT_RESERVE)
        .and_then(|v| v.checked_sub(quote.minimum_fee))
        .expect("drain amount fits");
    let receipt2 = apply_transfer_amount(&data_dir, "transfer-drain", recipient, drain_amount);
    assert_eq!(receipt2.fee_burned, quote.minimum_fee);

    let ledger2 = store.read_ledger().expect("ledger after drain");
    assert_eq!(
        ledger2.account(&faucet.address).expect("faucet").balance,
        ACCOUNT_RESERVE
    );
    assert_eq!(
        ledger2.account(recipient).expect("recipient").balance,
        FIFTY_BILLION_PFT_ATOMS + drain_amount
    );

    let cumulative_fee_burn = u128::from(receipt1.fee_burned) + u128::from(receipt2.fee_burned);
    let live_total = native_pft_live_total(&ledger2, &shielded).expect("live total after drain");
    assert_eq!(
        live_total + cumulative_fee_burn,
        u128::from(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS)
    );
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify_blocks passes after multi-billion transfers");

    // Tampered faucet balance (1 atom short or legacy 1,000 PFT placeholder) is refused.
    let faucet_path = data_dir.join(FAUCET_ACCOUNT_FILE);
    for bad_balance in [
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - 1,
        GENESIS_NATIVE_SUPPLY_ATOMS,
    ] {
        let mut tampered = faucet.clone();
        tampered.balance = bad_balance;
        write_faucet_account_file(&faucet_path, &tampered).expect("write tampered faucet");
        let error = verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect_err("tampered faucet balance must fail genesis replay");
        assert!(
            error.to_string().contains("genesis native supply"),
            "unexpected error for balance {bad_balance}: {error}"
        );
    }

    fs::remove_dir_all(data_dir).expect("cleanup");
}

#[test]
fn genesis_file_and_topology_support_100b_supply_with_30b_external_lane() {
    let root = unique_test_dir("postfiat-100b-genesis-file");
    fs::create_dir_all(&root).expect("create root dir");

    // Plain 100B genesis file (no external lanes).
    let plain_genesis = Genesis::for_new_chain("postfiat-mainnet-plain", 4)
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    let plain_genesis_path = root.join("plain-genesis.json");
    fs::write(
        &plain_genesis_path,
        plain_genesis.to_json().expect("serialize plain genesis"),
    )
    .expect("write plain genesis");
    let plain_dir = root.join("plain-node");
    let plain_status = init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: plain_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file: plain_genesis_path.clone(),
    })
    .expect("init from plain 100B genesis file");
    assert_eq!(plain_status.genesis_hash, genesis_hash(&plain_genesis));
    assert_eq!(
        read_faucet_account_file(&plain_dir.join(FAUCET_ACCOUNT_FILE))
            .expect("plain faucet")
            .balance,
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS
    );

    // 100B genesis file with a 30B PFT external lane.
    let mut lane_genesis = Genesis::new_with_validator_count("postfiat-mainnet-lane", 4)
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    lane_genesis.external_lanes = Some(vec![sample_mainnet_lane(THIRTY_BILLION_PFT_ATOMS)]);
    lane_genesis.validate().expect("valid 100B lane genesis");
    let lane_genesis_path = root.join("lane-genesis.json");
    fs::write(
        &lane_genesis_path,
        lane_genesis.to_json().expect("serialize lane genesis"),
    )
    .expect("write lane genesis");

    let lane_dir = root.join("lane-node");
    let lane_status = init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: lane_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file: lane_genesis_path.clone(),
    })
    .expect("init from 100B lane genesis file");
    assert_eq!(lane_status.genesis_hash, genesis_hash(&lane_genesis));

    let store = NodeStore::new(&lane_dir);
    let faucet = read_faucet_account_file(&lane_dir.join(FAUCET_ACCOUNT_FILE)).expect("faucet");
    assert_eq!(
        faucet.balance,
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - THIRTY_BILLION_PFT_ATOMS
    );
    let ledger = store.read_ledger().expect("lane ledger");
    let shielded = store.read_shielded().expect("lane shielded");
    assert_eq!(
        native_pft_supply_breakdown(&ledger, &shielded).expect("supply breakdown"),
        NativePftSupplyBreakdown {
            circulating_atoms: u128::from(
                MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS - THIRTY_BILLION_PFT_ATOMS
            ),
            external_lane_remainder_atoms: u128::from(THIRTY_BILLION_PFT_ATOMS),
            live_total_atoms: u128::from(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS),
        }
    );

    // Single-validator transfer on a 100B + 30B-lane genesis verifies conservation.
    let single_lane_dir = root.join("single-lane-node");
    let mut single_lane_genesis = Genesis::new("postfiat-mainnet-lane-single")
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    single_lane_genesis.external_lanes = Some(vec![sample_mainnet_lane(THIRTY_BILLION_PFT_ATOMS)]);
    let single_lane_path = root.join("single-lane-genesis.json");
    fs::write(
        &single_lane_path,
        single_lane_genesis
            .to_json()
            .expect("serialize single lane genesis"),
    )
    .expect("write single lane genesis");
    init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: single_lane_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file: single_lane_path,
    })
    .expect("init single lane node");
    let receipt = apply_transfer_amount(
        &single_lane_dir,
        "transfer-25b",
        "pf100bsupply000000000000000000000000000002",
        TWENTY_FIVE_BILLION_PFT_ATOMS,
    );
    let single_store = NodeStore::new(&single_lane_dir);
    let single_after = single_store.read_ledger().expect("ledger after 25B");
    let single_shielded = single_store.read_shielded().expect("shielded");
    assert_eq!(
        native_pft_live_total(&single_after, &single_shielded).expect("live total")
            + u128::from(receipt.fee_burned),
        u128::from(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS)
    );
    verify_blocks(NodeOptions {
        data_dir: single_lane_dir,
    })
    .expect("100B chain with 30B external lane verifies after 25B transfer");

    // Topology from genesis file matches genesis_hash and validator_count.
    let lane_topology = write_topology_from_genesis_file(TopologyFromGenesisFileOptions {
        genesis_file: lane_genesis_path,
        base_port: 19_000,
        rpc_base_port: None,
        hosts: None,
        output_file: root.join("lane-topology.json"),
    })
    .expect("write topology from lane genesis file");
    assert_eq!(lane_topology.chain_id, "postfiat-mainnet-lane");
    assert_eq!(lane_topology.genesis_hash, genesis_hash(&lane_genesis));
    assert_eq!(lane_topology.peers.len(), 4);

    // Topology via --native-supply-atoms matches init_with_native_supply genesis_hash.
    let plain_topology = write_local_topology_with_native_supply(
        TopologyOptions {
            chain_id: "postfiat-mainnet-plain".to_string(),
            validators: 4,
            base_port: 19_100,
            rpc_base_port: None,
            hosts: None,
            output_file: root.join("plain-topology.json"),
        },
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
    )
    .expect("write local topology with 100B supply");
    assert_eq!(plain_topology.genesis_hash, plain_status.genesis_hash);
    assert_eq!(plain_topology.peers.len(), 4);

    // Consensus v2 init and topology with 100B supply produce matching genesis hashes.
    let v2_dir = root.join("v2-node");
    let v2_status = init_consensus_v2_with_native_supply(
        InitConsensusV2Options {
            data_dir: v2_dir.clone(),
            chain_id: "postfiat-mainnet-v2".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        },
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
    )
    .expect("init consensus v2 with 100B supply");
    let v2_topology = write_consensus_v2_topology_with_native_supply(
        TopologyConsensusV2Options {
            chain_id: "postfiat-mainnet-v2".to_string(),
            validators: 4,
            base_port: 19_200,
            rpc_base_port: None,
            hosts: None,
            output_file: root.join("v2-topology.json"),
            activation_height: 1,
            storage_activation_height: None,
        },
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
    )
    .expect("write consensus v2 topology with 100B supply");
    assert_eq!(v2_topology.genesis_hash, v2_status.genesis_hash);
    assert_eq!(
        read_faucet_account_file(&v2_dir.join(FAUCET_ACCOUNT_FILE))
            .expect("v2 faucet")
            .balance,
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS
    );

    // Zero native supply is rejected by init and topology helpers.
    assert!(init_with_native_supply(
        InitOptions {
            data_dir: root.join("zero-node"),
            chain_id: "postfiat-zero".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        0,
    )
    .is_err());
    assert!(write_local_topology_with_native_supply(
        TopologyOptions {
            chain_id: "postfiat-zero".to_string(),
            validators: 4,
            base_port: 19_300,
            rpc_base_port: None,
            hosts: None,
            output_file: root.join("zero-topology.json"),
        },
        0,
    )
    .is_err());

    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn deployed_wan_devnet_2_genesis_hash_is_unchanged() {
    let deployed = include_str!("../../testdata/pfeth-reserve-replay/genesis.json");
    let genesis = Genesis::from_json(deployed).expect("parse postfiat-wan-devnet-2 genesis");
    assert_eq!(genesis.chain_id, "postfiat-wan-devnet-2");
    assert_eq!(
        genesis.expected_native_supply_atoms(),
        GENESIS_NATIVE_SUPPLY_ATOMS
    );
    genesis
        .validate()
        .expect("deployed devnet genesis validates");
    assert_eq!(genesis.to_json().expect("serialize"), deployed);
    assert_eq!(
        genesis_hash(&genesis),
        "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9"
    );
}
