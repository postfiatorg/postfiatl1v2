use super::*;

fn wrong_checksum_v1(canonical: &str) -> String {
    let checksummed = postfiat_crypto_provider::checksum_address(canonical).expect("v1 checksum");
    let mut bytes = checksummed.into_bytes();
    let idx = bytes
        .iter()
        .skip(2)
        .position(u8::is_ascii_alphabetic)
        .expect("v1 letter")
        + 2;
    bytes[idx] ^= 0x20;
    String::from_utf8(bytes).expect("ascii")
}

fn wrong_checksum_v2(root: postfiat_types::root_accounts::RootAddress) -> String {
    let checksummed = root.checksummed();
    let mut bytes = checksummed.into_bytes();
    let idx = bytes
        .iter()
        .skip(2)
        .position(u8::is_ascii_alphabetic)
        .expect("v2 letter")
        + 2;
    bytes[idx] ^= 0x20;
    String::from_utf8(bytes).expect("ascii")
}

fn assert_bad_checksum(err: io::Error, context: &str) {
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{context}: {err}");
    let msg = err.to_string();
    assert_eq!(
        reader_address_error_code(&msg),
        Some(INVALID_READER_ADDRESS_CHECKSUM_CODE),
        "{context}: {msg}"
    );
}

fn assert_invalid_address(err: io::Error, context: &str) {
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{context}: {err}");
    let msg = err.to_string();
    assert_eq!(
        reader_address_error_code(&msg),
        Some(INVALID_READER_ADDRESS_CODE),
        "{context}: {msg}"
    );
}

#[test]
fn reader_address_normalizes_v1_v2_checksums_and_refuses_wrong_checksums() {
    let v1_lower = "pfb385030ad80e5f7a59ec93b71f11055e9ccb9230";
    let v1_checksum = postfiat_crypto_provider::checksum_address(v1_lower).expect("v1 checksum");
    assert_ne!(v1_lower, v1_checksum);
    let v1_bad = wrong_checksum_v1(v1_lower);
    let v1_all_upper = format!("pf{}", v1_lower[2..].to_ascii_uppercase());
    let v1_upper_prefix = format!("PF{}", &v1_lower[2..]);
    let v1_truncated_mixed = &v1_checksum[..v1_checksum.len() - 1];
    let v1_truncated_lower = &v1_lower[..v1_lower.len() - 1];
    let v1_overlong_lower = format!("{v1_lower}0");

    let v2_root = postfiat_types::root_accounts::RootAddress::derive(
        postfiat_types::root_accounts::ChainHash::Sha3_384,
        &[0x42; 64],
    );
    let v2_lower = v2_root.to_string();
    let v2_checksum = v2_root.checksummed();
    assert_ne!(v2_lower, v2_checksum);
    let v2_bad = wrong_checksum_v2(v2_root);
    let v2_all_upper = format!("pf{}", v2_lower[2..].to_ascii_uppercase());
    let v2_upper_prefix = format!("PF{}", &v2_lower[2..]);
    let v2_truncated_mixed = &v2_checksum[..v2_checksum.len() - 1];
    let v2_truncated_lower = &v2_lower[..v2_lower.len() - 1];

    // Both general and strict helpers accept lowercase and exact checksummed v1 & v2.
    for input in [v1_lower, v1_checksum.as_str()] {
        assert_eq!(
            normalize_reader_address("address", input).expect("v1 general"),
            v1_lower
        );
        assert_eq!(
            normalize_strict_reader_address("address", input).expect("v1 strict"),
            v1_lower
        );
    }
    for input in [v2_lower.as_str(), v2_checksum.as_str()] {
        assert_eq!(
            normalize_reader_address("address", input).expect("v2 general"),
            v2_lower
        );
        assert_eq!(
            normalize_strict_reader_address("address", input).expect("v2 strict"),
            v2_lower
        );
    }

    // Wrong checksums are refused with `invalid_address_checksum`.
    for bad in [
        v1_bad.as_str(),
        v1_all_upper.as_str(),
        v2_bad.as_str(),
        v2_all_upper.as_str(),
    ] {
        assert_bad_checksum(
            normalize_reader_address("address", bad).expect_err("general bad checksum"),
            bad,
        );
        assert_bad_checksum(
            normalize_strict_reader_address("address", bad).expect_err("strict bad checksum"),
            bad,
        );
    }

    // Uppercase prefixes, truncated lowercase/mixed-case pastes, overlong hex,
    // whitespace, and non-ASCII are refused.
    for bad in [
        v1_upper_prefix.as_str(),
        v2_upper_prefix.as_str(),
        v1_truncated_mixed,
        v1_truncated_lower,
        v1_overlong_lower.as_str(),
        v2_truncated_mixed,
        v2_truncated_lower,
        "pf",
        "",
        "   ",
        &format!(" {v1_lower}"),
        &format!("{v1_lower}\n"),
        &format!("{v1_lower}\u{200b}"),
    ] {
        assert_invalid_address(
            normalize_reader_address("address", bad).expect_err("general invalid"),
            bad,
        );
        assert_invalid_address(
            normalize_strict_reader_address("address", bad).expect_err("strict invalid"),
            bad,
        );
    }

    // Legacy / special system identifiers pass through general readers (for `account_tx`
    // shielded pools and fee collector) while strict private-pool readers still reject them.
    for special in [
        FEE_COLLECTOR_ADDRESS,
        ORCHARD_DEFAULT_POOL_ID,
        ASSET_ORCHARD_POOL_ID_V1,
    ] {
        assert_eq!(
            normalize_reader_address("address", special).expect("special general"),
            special
        );
        assert_invalid_address(
            normalize_strict_reader_address("address", special).expect_err("special strict"),
            special,
        );
    }

    // Display checksum helper supports both v1 and v2 canonical addresses.
    assert_eq!(checksummed_display_address(v1_lower), Some(v1_checksum));
    assert_eq!(checksummed_display_address(&v2_lower), Some(v2_checksum));
    assert_eq!(checksummed_display_address(FEE_COLLECTOR_ADDRESS), None);

    // Prefix-anchored error code extraction cannot be spoofed by echoed text later in an error.
    assert_eq!(
        reader_address_error_code(
            "rpc account failed: invalid_address_checksum: address: bad checksum"
        ),
        Some(INVALID_READER_ADDRESS_CHECKSUM_CODE)
    );
    assert_eq!(
        reader_address_error_code("invalid_address: address: bad prefix"),
        Some(INVALID_READER_ADDRESS_CODE)
    );
    assert_eq!(
        reader_address_error_code(
            "rpc transfer_fee_quote failed: bad memo: invalid_address: spoof"
        ),
        None
    );
}

#[test]
fn account_and_account_tx_accept_checksum_and_refuse_bad_checksum() {
    let data_dir = unique_test_dir("postfiat-reader-addr-account-tx");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let faucet = read_transfer_key_file(&data_dir, None).expect("faucet");
    let recipient_kp = ml_dsa_65_keygen_from_seed(&[71u8; 32]);
    let recipient_lower = address_from_public_key(&recipient_kp.public_key);
    let recipient_checksum =
        postfiat_crypto_provider::checksum_address(&recipient_lower).expect("recipient checksum");
    let recipient_bad = wrong_checksum_v1(&recipient_lower);
    let faucet_checksum =
        postfiat_crypto_provider::checksum_address(&faucet.address).expect("faucet checksum");
    let faucet_bad = wrong_checksum_v1(&faucet.address);

    // Apply one real transfer so both faucet and recipient have non-zero balances,
    // faucet has sequence 1, and both appear in `account_tx`.
    let batch_file = data_dir.join("transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: recipient_lower.clone(),
        amount: ACCOUNT_RESERVE + 5_000,
        batch_file: batch_file.clone(),
    })
    .expect("transfer batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply transfer");
    assert!(receipts[0].accepted);

    // Also store a funded v2 RootAddress account directly on the ledger.
    let v2_root = postfiat_types::root_accounts::RootAddress::derive(
        postfiat_types::root_accounts::ChainHash::Sha3_384,
        &[0x99; 64],
    );
    let v2_lower = v2_root.to_string();
    let v2_checksum = v2_root.checksummed();
    let v2_bad = wrong_checksum_v2(v2_root);
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().expect("ledger");
    let mut v2_acct = Account::new(&v2_lower, 123_456, None);
    v2_acct.sequence = 7;
    ledger.accounts.push(v2_acct);
    store.write_ledger(&ledger).expect("write v2 account");

    let node = NodeOptions {
        data_dir: data_dir.clone(),
    };
    // v1 `account`: checksummed returns exact non-zero balance & sequence, NOT 0.
    let lower_faucet = account(node.clone(), &faucet.address).expect("lower faucet");
    let check_faucet = account(node.clone(), &faucet_checksum).expect("checksum faucet");
    assert_eq!(check_faucet, lower_faucet);
    assert!(check_faucet.balance > 0);
    assert_eq!(check_faucet.sequence, 1);
    assert_eq!(check_faucet.address, faucet.address);

    let lower_recip = account(node.clone(), &recipient_lower).expect("lower recipient");
    let check_recip = account(node.clone(), &recipient_checksum).expect("checksum recipient");
    assert_eq!(check_recip, lower_recip);
    assert_eq!(check_recip.balance, ACCOUNT_RESERVE + 5_000);

    // v2 `account`: checksummed returns exact non-zero balance & sequence, NOT 0.
    let lower_v2 = account(node.clone(), &v2_lower).expect("lower v2");
    let check_v2 = account(node.clone(), &v2_checksum).expect("checksum v2");
    assert_eq!(check_v2, lower_v2);
    assert_eq!(check_v2.balance, 123_456);
    assert_eq!(check_v2.sequence, 7);

    // Wrong checksum and uppercase prefix refuse clearly instead of returning balance 0.
    assert_bad_checksum(
        account(node.clone(), &faucet_bad).expect_err("bad faucet checksum"),
        "account bad v1",
    );
    assert_bad_checksum(
        account(node.clone(), &v2_bad).expect_err("bad v2 checksum"),
        "account bad v2",
    );
    assert_invalid_address(
        account(node.clone(), &format!("PF{}", &faucet.address[2..]))
            .expect_err("uppercase prefix"),
        "account uppercase prefix",
    );
    assert_invalid_address(
        account(node.clone(), &faucet.address[..faucet.address.len() - 1])
            .expect_err("truncated lowercase v1"),
        "account truncated lowercase v1",
    );
    assert_invalid_address(
        account(node.clone(), &v2_lower[..v2_lower.len() - 1])
            .expect_err("truncated lowercase v2"),
        "account truncated lowercase v2",
    );

    // `account_tx` scan path (before index build).
    let scan_lower = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: recipient_lower.clone(),
        from_height: None,
        to_height: None,
        limit: Some(10),
    })
    .expect("scan lower");
    let scan_check = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: recipient_checksum.clone(),
        from_height: None,
        to_height: None,
        limit: Some(10),
    })
    .expect("scan checksum");
    assert!(!scan_lower.index_used);
    assert_eq!(scan_check, scan_lower);
    assert_eq!(scan_check.rows.len(), 1);
    assert_eq!(scan_check.address, recipient_lower);
    assert_bad_checksum(
        account_tx(AccountTxQueryOptions {
            data_dir: data_dir.clone(),
            address: recipient_bad.clone(),
            from_height: None,
            to_height: None,
            limit: Some(10),
        })
        .expect_err("scan bad checksum"),
        "account_tx scan bad",
    );

    // `account_tx` disk-shard index path (after index build).
    let built = rebuild_account_tx_index(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("rebuild index");
    assert!(built.disk_index_usable);
    let idx_lower = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: recipient_lower.clone(),
        from_height: None,
        to_height: None,
        limit: Some(10),
    })
    .expect("index lower");
    let idx_check = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: recipient_checksum.clone(),
        from_height: None,
        to_height: None,
        limit: Some(10),
    })
    .expect("index checksum");
    assert!(idx_lower.index_used);
    assert_eq!(idx_check, idx_lower);
    assert_eq!(idx_check.rows.len(), 1);
    assert_bad_checksum(
        account_tx(AccountTxQueryOptions {
            data_dir: data_dir.clone(),
            address: recipient_bad,
            from_height: None,
            to_height: None,
            limit: Some(10),
        })
        .expect_err("index bad checksum"),
        "account_tx index bad",
    );

    let _ = fs::remove_dir_all(data_dir);
}

#[test]
fn all_object_private_pool_and_quote_readers_accept_checksum_and_refuse_bad_checksum() {
    let data_dir = unique_test_dir("postfiat-reader-addr-all-methods");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let issuer_key = read_transfer_key_file(&data_dir, None).expect("issuer");
    let holder_kp = ml_dsa_65_keygen_from_seed(&[83u8; 32]);
    let holder_lower = address_from_public_key(&holder_kp.public_key);
    let issuer_lower = issuer_key.address.clone();

    let issuer_check =
        postfiat_crypto_provider::checksum_address(&issuer_lower).expect("issuer checksum");
    let issuer_bad = wrong_checksum_v1(&issuer_lower);
    let holder_check =
        postfiat_crypto_provider::checksum_address(&holder_lower).expect("holder checksum");
    let holder_bad = wrong_checksum_v1(&holder_lower);

    // Populate real asset, trustline, escrow, NFT, offer, and bridge hold on the ledger.
    let asset = AssetDefinition::new(&genesis.chain_id, &issuer_lower, "USDX", 1, 6)
        .expect("asset def");
    let mut line = TrustLine::new(
        holder_lower.clone(),
        issuer_lower.clone(),
        asset.asset_id.clone(),
        1_000_000,
        0,
    )
    .expect("trustline");
    line.balance = 50_000;
    let escrow = Escrow {
        creation_intent: None,
        escrow_id: "11".repeat(48),
        owner: issuer_lower.clone(),
        owner_sequence: 1,
        recipient: holder_lower.clone(),
        asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
        amount: 5_000,
        fee: MIN_TRANSFER_FEE,
        condition: "22".repeat(48),
        finish_after: 0,
        cancel_after: 100,
        state: ESCROW_STATE_OPEN.to_string(),
        created_height: 1,
    };
    let nft = NftDefinition {
        offers: Vec::new(),
        nft_id: "33".repeat(48),
        issuer: issuer_lower.clone(),
        collection_id: "col-1".to_string(),
        serial: 1,
        owner: holder_lower.clone(),
        metadata_hash: "44".repeat(48),
        metadata_uri: String::new(),
        flags: NFT_FLAG_TRANSFERABLE,
        collection_flags: 0,
        issuer_transfer_fee: 0,
        burned: false,
    };
    let offer = Offer {
        creation_intent: None,
        offer_id: "55".repeat(48),
        owner: holder_lower.clone(),
        owner_sequence: 1,
        taker_gets_asset_id: asset.asset_id.clone(),
        taker_gets_amount_remaining: 1_000,
        taker_pays_asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
        taker_pays_amount_remaining: 1_000,
        original_taker_gets_amount: 1_000,
        original_taker_pays_amount: 1_000,
        created_height: 1,
        expiration_height: 100,
        reserve_paid: OFFER_OBJECT_RESERVE,
        state: OFFER_STATE_OPEN.to_string(),
    };
    let hold_key = "66".repeat(48);
    let hold = postfiat_types::AssetBridgeHoldV1 {
        hold_key: hold_key.clone(),
        asset_id: asset.asset_id.clone(),
        issuer: issuer_lower.clone(),
        recipient: holder_lower.clone(),
        amount: 2_500,
        credit_count: 1,
        created_at_height: 1,
        last_updated_height: 1,
        last_reason_code: "trustline_missing".to_string(),
    };

    let mut ledger = store.read_ledger().expect("ledger");
    ledger
        .accounts
        .push(Account::new(&holder_lower, ACCOUNT_RESERVE * 10, None));
    ledger.asset_definitions.push(asset.clone());
    ledger.trustlines.push(line);
    ledger.escrows.push(escrow);
    ledger.nfts.push(nft);
    ledger.offers.push(offer);
    ledger.asset_bridge_holds.insert(hold_key, hold);
    store.write_ledger(&ledger).expect("write ledger");
    let mut tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)
        .expect("read tip");
    tip.state_root = current_replicated_state_root(&store, &genesis).expect("state root");
    store.write_chain_tip(&tip).expect("write tip");

    // 1. account_lines (both `account` and optional `issuer`)
    let lines_lower = account_lines(AccountLinesOptions {
        data_dir: data_dir.clone(),
        account: holder_lower.clone(),
        issuer: Some(issuer_lower.clone()),
        asset_id: None,
        limit: Some(10),
    })
    .expect("lines lower");
    let lines_check = account_lines(AccountLinesOptions {
        data_dir: data_dir.clone(),
        account: holder_check.clone(),
        issuer: Some(issuer_check.clone()),
        asset_id: None,
        limit: Some(10),
    })
    .expect("lines check");
    assert_eq!(lines_check, lines_lower);
    assert_eq!(lines_check.line_count, 1);
    assert_bad_checksum(
        account_lines(AccountLinesOptions {
            data_dir: data_dir.clone(),
            account: holder_bad.clone(),
            issuer: None,
            asset_id: None,
            limit: Some(10),
        })
        .expect_err("lines bad account"),
        "account_lines bad account",
    );
    assert_bad_checksum(
        account_lines(AccountLinesOptions {
            data_dir: data_dir.clone(),
            account: holder_lower.clone(),
            issuer: Some(issuer_bad.clone()),
            asset_id: None,
            limit: Some(10),
        })
        .expect_err("lines bad issuer"),
        "account_lines bad issuer",
    );

    // 2. account_assets
    let assets_lower = account_assets(AccountAssetsOptions {
        data_dir: data_dir.clone(),
        account: holder_lower.clone(),
        asset_id: None,
        limit: Some(10),
    })
    .expect("assets lower");
    let assets_check = account_assets(AccountAssetsOptions {
        data_dir: data_dir.clone(),
        account: holder_check.clone(),
        asset_id: None,
        limit: Some(10),
    })
    .expect("assets check");
    assert_eq!(assets_check, assets_lower);
    assert_eq!(assets_check.asset_count, 1);
    assert_bad_checksum(
        account_assets(AccountAssetsOptions {
            data_dir: data_dir.clone(),
            account: holder_bad.clone(),
            asset_id: None,
            limit: Some(10),
        })
        .expect_err("assets bad"),
        "account_assets bad",
    );

    // 3. issuer_assets
    let iassets_lower = issuer_assets(IssuerAssetsOptions {
        data_dir: data_dir.clone(),
        issuer: issuer_lower.clone(),
        limit: Some(10),
    })
    .expect("issuer_assets lower");
    let iassets_check = issuer_assets(IssuerAssetsOptions {
        data_dir: data_dir.clone(),
        issuer: issuer_check.clone(),
        limit: Some(10),
    })
    .expect("issuer_assets check");
    assert_eq!(iassets_check, iassets_lower);
    assert_eq!(iassets_check.asset_count, 1);
    assert_bad_checksum(
        issuer_assets(IssuerAssetsOptions {
            data_dir: data_dir.clone(),
            issuer: issuer_bad.clone(),
            limit: Some(10),
        })
        .expect_err("issuer_assets bad"),
        "issuer_assets bad",
    );

    // 4. account_escrows
    let esc_lower = account_escrows(AccountEscrowsOptions {
        data_dir: data_dir.clone(),
        account: holder_lower.clone(),
        role: Some("recipient".to_string()),
        state: None,
        limit: Some(10),
    })
    .expect("escrows lower");
    let esc_check = account_escrows(AccountEscrowsOptions {
        data_dir: data_dir.clone(),
        account: holder_check.clone(),
        role: Some("recipient".to_string()),
        state: None,
        limit: Some(10),
    })
    .expect("escrows check");
    assert_eq!(esc_check, esc_lower);
    assert_eq!(esc_check.escrow_count, 1);
    assert_bad_checksum(
        account_escrows(AccountEscrowsOptions {
            data_dir: data_dir.clone(),
            account: holder_bad.clone(),
            role: None,
            state: None,
            limit: Some(10),
        })
        .expect_err("escrows bad"),
        "account_escrows bad",
    );

    // 5. account_nfts & issuer_nfts
    let nfts_lower = account_nfts(AccountNftsOptions {
        data_dir: data_dir.clone(),
        account: holder_lower.clone(),
        include_burned: false,
        cursor: None,
        limit: Some(10),
    })
    .expect("nfts lower");
    let nfts_check = account_nfts(AccountNftsOptions {
        data_dir: data_dir.clone(),
        account: holder_check.clone(),
        include_burned: false,
        cursor: None,
        limit: Some(10),
    })
    .expect("nfts check");
    assert_eq!(nfts_check, nfts_lower);
    assert_eq!(nfts_check.nft_count, 1);
    assert_bad_checksum(
        account_nfts(AccountNftsOptions {
            data_dir: data_dir.clone(),
            account: holder_bad.clone(),
            include_burned: false,
            cursor: None,
            limit: Some(10),
        })
        .expect_err("nfts bad"),
        "account_nfts bad",
    );

    let infts_lower = issuer_nfts(IssuerNftsOptions {
        data_dir: data_dir.clone(),
        issuer: issuer_lower.clone(),
        collection_id: None,
        include_burned: false,
        cursor: None,
        limit: Some(10),
    })
    .expect("issuer_nfts lower");
    let infts_check = issuer_nfts(IssuerNftsOptions {
        data_dir: data_dir.clone(),
        issuer: issuer_check.clone(),
        collection_id: None,
        include_burned: false,
        cursor: None,
        limit: Some(10),
    })
    .expect("issuer_nfts check");
    assert_eq!(infts_check, infts_lower);
    assert_eq!(infts_check.nft_count, 1);
    assert_bad_checksum(
        issuer_nfts(IssuerNftsOptions {
            data_dir: data_dir.clone(),
            issuer: issuer_bad.clone(),
            collection_id: None,
            include_burned: false,
            cursor: None,
            limit: Some(10),
        })
        .expect_err("issuer_nfts bad"),
        "issuer_nfts bad",
    );

    // 6. account_offers
    let off_lower = account_offers(AccountOffersOptions {
        data_dir: data_dir.clone(),
        account: holder_lower.clone(),
        state: None,
        limit: Some(10),
    })
    .expect("offers lower");
    let off_check = account_offers(AccountOffersOptions {
        data_dir: data_dir.clone(),
        account: holder_check.clone(),
        state: None,
        limit: Some(10),
    })
    .expect("offers check");
    assert_eq!(off_check, off_lower);
    assert_eq!(off_check.offer_count, 1);
    assert_bad_checksum(
        account_offers(AccountOffersOptions {
            data_dir: data_dir.clone(),
            account: holder_bad.clone(),
            state: None,
            limit: Some(10),
        })
        .expect_err("offers bad"),
        "account_offers bad",
    );

    // 7. account_bridge_holds
    let hold_lower = account_bridge_holds(AccountBridgeHoldsOptions {
        data_dir: data_dir.clone(),
        recipient: holder_lower.clone(),
        asset_id: None,
        limit: Some(10),
    })
    .expect("bridge holds lower");
    let hold_check = account_bridge_holds(AccountBridgeHoldsOptions {
        data_dir: data_dir.clone(),
        recipient: holder_check.clone(),
        asset_id: None,
        limit: Some(10),
    })
    .expect("bridge holds check");
    assert_eq!(hold_check, hold_lower);
    assert_eq!(hold_check.hold_count, 1);
    assert_bad_checksum(
        account_bridge_holds(AccountBridgeHoldsOptions {
            data_dir: data_dir.clone(),
            recipient: holder_bad.clone(),
            asset_id: None,
            limit: Some(10),
        })
        .expect_err("bridge holds bad"),
        "account_bridge_holds bad",
    );

    // 8. Private pool reads (`private_pool_snapshot`, `private_account_lines`, `private_pool_receipts`)
    let snap_lower = private_pool_snapshot(PrivatePoolSnapshotOptions {
        data_dir: data_dir.clone(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        address: Some(holder_lower.clone()),
        base_asset_id: None,
        quote_asset_id: None,
        inclusion_height: None,
    })
    .expect("snap lower");
    let snap_check = private_pool_snapshot(PrivatePoolSnapshotOptions {
        data_dir: data_dir.clone(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        address: Some(holder_check.clone()),
        base_asset_id: None,
        quote_asset_id: None,
        inclusion_height: None,
    })
    .expect("snap check");
    assert_eq!(snap_check, snap_lower);
    assert_eq!(snap_check.address.as_deref(), Some(holder_lower.as_str()));
    assert_bad_checksum(
        private_pool_snapshot(PrivatePoolSnapshotOptions {
            data_dir: data_dir.clone(),
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            address: Some(holder_bad.clone()),
            base_asset_id: None,
            quote_asset_id: None,
            inclusion_height: None,
        })
        .expect_err("snap bad"),
        "private_pool_snapshot bad",
    );

    let plines_lower = private_account_lines(PrivateAccountLinesOptions {
        data_dir: data_dir.clone(),
        snapshot_token: snap_lower.snapshot_token.clone(),
        address: holder_lower.clone(),
    })
    .expect("private_account_lines lower");
    let plines_check = private_account_lines(PrivateAccountLinesOptions {
        data_dir: data_dir.clone(),
        snapshot_token: snap_lower.snapshot_token.clone(),
        address: holder_check.clone(),
    })
    .expect("private_account_lines check");
    assert_eq!(plines_check, plines_lower);
    assert_eq!(plines_check.line_count, 1);
    assert_bad_checksum(
        private_account_lines(PrivateAccountLinesOptions {
            data_dir: data_dir.clone(),
            snapshot_token: snap_lower.snapshot_token.clone(),
            address: holder_bad.clone(),
        })
        .expect_err("private_account_lines bad"),
        "private_account_lines bad",
    );

    let preceipts_lower = private_pool_receipts(PrivatePoolReceiptsOptions {
        data_dir: data_dir.clone(),
        snapshot_token: snap_lower.snapshot_token.clone(),
        address: Some(holder_lower.clone()),
        session_scope: None,
        cursor: None,
        limit: Some(10),
    })
    .expect("private_pool_receipts lower");
    let preceipts_check = private_pool_receipts(PrivatePoolReceiptsOptions {
        data_dir: data_dir.clone(),
        snapshot_token: snap_lower.snapshot_token.clone(),
        address: Some(holder_check.clone()),
        session_scope: None,
        cursor: None,
        limit: Some(10),
    })
    .expect("private_pool_receipts check");
    assert_eq!(preceipts_check, preceipts_lower);
    assert_eq!(
        preceipts_check.address.as_deref(),
        Some(holder_lower.as_str())
    );
    assert_bad_checksum(
        private_pool_receipts(PrivatePoolReceiptsOptions {
            data_dir: data_dir.clone(),
            snapshot_token: snap_lower.snapshot_token,
            address: Some(holder_bad.clone()),
            session_scope: None,
            cursor: None,
            limit: Some(10),
        })
        .expect_err("private_pool_receipts bad"),
        "private_pool_receipts bad",
    );

    // 9. transfer_fee_quote (`from` and `to`, proving checksummed existing `to` does not
    // misprice as a new account creation!)
    let tq_lower = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: issuer_lower.clone(),
        to: holder_lower.clone(),
        amount: 100,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .expect("transfer_fee_quote lower");
    let tq_check = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: issuer_check.clone(),
        to: holder_check.clone(),
        amount: 100,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .expect("transfer_fee_quote check");
    assert_eq!(tq_check, tq_lower);
    assert_eq!(tq_check.state_expansion_fee, 0);
    assert_bad_checksum(
        transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: data_dir.clone(),
            from: issuer_bad.clone(),
            to: holder_lower.clone(),
            amount: 100,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .expect_err("transfer_fee_quote bad from"),
        "transfer_fee_quote bad from",
    );
    assert_bad_checksum(
        transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: data_dir.clone(),
            from: issuer_lower.clone(),
            to: holder_bad.clone(),
            amount: 100,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .expect_err("transfer_fee_quote bad to"),
        "transfer_fee_quote bad to",
    );

    // 10. Read-only fee quotes (`asset_fee_quote`, `escrow_fee_quote`, `nft_fee_quote`,
    // `offer_fee_quote`, `atomic_swap_fee_quote`, `atomic_settlement_template`,
    // `pfusdc_ingress_preflight`) reject bad checksums clearly.
    let trust_op = serde_json::to_string(&AssetTransactionOperation::TrustSet(TrustSetOperation {
        account: holder_lower.clone(),
        issuer: issuer_lower.clone(),
        asset_id: asset.asset_id.clone(),
        limit: 2_000_000,
        authorized: false,
        frozen: false,
        reserve_paid: 0,
    }))
    .expect("trust_op");
    let aq_lower = asset_fee_quote(AssetFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: holder_lower.clone(),
        operation_json: trust_op.clone(),
        sequence: None,
    })
    .expect("asset_fee_quote lower");
    let aq_check = asset_fee_quote(AssetFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: holder_check.clone(),
        operation_json: trust_op.clone(),
        sequence: None,
    })
    .expect("asset_fee_quote check");
    assert_eq!(aq_check, aq_lower);
    assert_bad_checksum(
        asset_fee_quote(AssetFeeQuoteOptions {
            data_dir: data_dir.clone(),
            source: holder_bad.clone(),
            operation_json: trust_op,
            sequence: None,
        })
        .expect_err("asset_fee_quote bad"),
        "asset_fee_quote bad",
    );

    let escrow_op = serde_json::to_string(&EscrowTransactionOperation::EscrowCreate(
        postfiat_types::EscrowCreateOperation {
            owner: issuer_lower.clone(),
            recipient: holder_lower.clone(),
            asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            amount: 100,
            condition: "77".repeat(48),
            finish_after: 0,
            cancel_after: 100,
        },
    ))
    .expect("escrow_op");
    let eq_lower = escrow_fee_quote(EscrowFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: issuer_lower.clone(),
        operation_json: escrow_op.clone(),
        sequence: None,
    })
    .expect("escrow_fee_quote lower");
    let eq_check = escrow_fee_quote(EscrowFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: issuer_check.clone(),
        operation_json: escrow_op.clone(),
        sequence: None,
    })
    .expect("escrow_fee_quote check");
    assert_eq!(eq_check, eq_lower);
    assert_bad_checksum(
        escrow_fee_quote(EscrowFeeQuoteOptions {
            data_dir: data_dir.clone(),
            source: issuer_bad.clone(),
            operation_json: escrow_op,
            sequence: None,
        })
        .expect_err("escrow_fee_quote bad"),
        "escrow_fee_quote bad",
    );

    assert_bad_checksum(
        nft_fee_quote(NftFeeQuoteOptions {
            data_dir: data_dir.clone(),
            source: holder_bad.clone(),
            operation_json: "{}".to_string(),
            sequence: None,
        })
        .expect_err("nft_fee_quote bad"),
        "nft_fee_quote bad",
    );
    assert_bad_checksum(
        offer_fee_quote(OfferFeeQuoteOptions {
            data_dir: data_dir.clone(),
            source: holder_bad.clone(),
            operation_json: "{}".to_string(),
            sequence: None,
        })
        .expect_err("offer_fee_quote bad"),
        "offer_fee_quote bad",
    );
    assert_bad_checksum(
        atomic_swap_fee_quote(AtomicSwapFeeQuoteOptions {
            data_dir: data_dir.clone(),
            rfq_hash: "11".repeat(48),
            market_envelope_hash: "22".repeat(48),
            nav_epoch: 1,
            expires_at_height: 50,
            swap_nonce: "33".repeat(16),
            leg_0: AtomicSwapQuoteLegInput {
                owner: holder_bad.clone(),
                recipient: issuer_lower.clone(),
                issuer: issuer_lower.clone(),
                asset_id: asset.asset_id.clone(),
                amount: 10,
            },
            leg_1: AtomicSwapQuoteLegInput {
                owner: issuer_lower.clone(),
                recipient: holder_lower.clone(),
                issuer: String::new(),
                asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                amount: 10,
            },
        })
        .expect_err("atomic_swap_fee_quote bad"),
        "atomic_swap_fee_quote bad",
    );
    assert_bad_checksum(
        atomic_settlement_template(AtomicSettlementTemplateOptions {
            data_dir: data_dir.clone(),
            left_owner: issuer_bad,
            left_recipient: holder_lower.clone(),
            left_asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            left_amount: 10,
            left_sequence: None,
            right_owner: holder_lower.clone(),
            right_recipient: issuer_lower.clone(),
            right_asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            right_amount: 10,
            right_sequence: None,
            condition: "88".repeat(48),
            finish_after: 0,
            cancel_after: 100,
        })
        .expect_err("atomic_settlement_template bad"),
        "atomic_settlement_template bad",
    );
    assert_bad_checksum(
        pfusdc_ingress_preflight(PfusdcIngressPreflightOptions {
            data_dir: data_dir.clone(),
            asset_id: asset.asset_id,
            pftl_recipient: holder_bad,
            ethereum_depositor: "0x5555555555555555555555555555555555555555".to_string(),
            amount_atoms: 1_000,
        })
        .expect_err("pfusdc_ingress_preflight bad"),
        "pfusdc_ingress_preflight bad",
    );

    let _ = fs::remove_dir_all(data_dir);
}

#[test]
fn signed_transactions_remain_strictly_canonical_lowercase() {
    let data_dir = unique_test_dir("postfiat-reader-addr-signed-tx-unchanged");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let key_file = read_transfer_key_file(&data_dir, None).expect("faucet");
    let recip_kp = ml_dsa_65_keygen_from_seed(&[91u8; 32]);
    let recip_lower = address_from_public_key(&recip_kp.public_key);
    let recip_checksum =
        postfiat_crypto_provider::checksum_address(&recip_lower).expect("checksum");
    let recip_bad = wrong_checksum_v1(&recip_lower);
    let quote = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: key_file.address.clone(),
        to: recip_checksum.clone(),
        amount: ACCOUNT_RESERVE * 2,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .expect("quote accepts checksummed recipient");
    let fee = quote.minimum_fee + 4;
    let private_key = hex_to_bytes(&key_file.private_key_hex).expect("private key");

    for (to, expected_code) in [
        (
            recip_checksum.as_str(),
            postfiat_crypto_provider::NONCANONICAL_RECIPIENT_ADDRESS_CODE,
        ),
        (
            recip_bad.as_str(),
            postfiat_crypto_provider::INVALID_RECIPIENT_CHECKSUM_CODE,
        ),
    ] {
        let unsigned = UnsignedTransfer {
            everyday_intent: None,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.to_string(),
            transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: key_file.address.clone(),
            to: to.to_string(),
            amount: ACCOUNT_RESERVE * 2,
            fee,
            sequence: quote.sequence,
            orchard_deposit_binding: None,
        };
        let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
        let signed = SignedTransfer {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: key_file.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        };
        let err = submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_transfer_json: serde_json::to_string(&signed).expect("json"),
        })
        .expect_err("signed tx must still reject noncanonical/bad checksum");
        assert_eq!(
            recipient_address_error_code(&err.to_string()),
            Some(expected_code),
            "{to}: {err}"
        );
    }

    let _ = fs::remove_dir_all(data_dir);
}
