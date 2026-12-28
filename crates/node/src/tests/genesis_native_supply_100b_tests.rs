use super::*;
use postfiat_types::{
    GENESIS_NATIVE_SUPPLY_ATOMS,
    MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS,
};

const FIFTY_BILLION_PFT_ATOMS: u64 = 50_000_000_000_000_000;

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
