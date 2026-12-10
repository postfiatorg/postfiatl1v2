use super::b23_signing::{
    offer_envelope_for_browser, sign_asset_fields_for_browser, sign_asset_quote_for_browser,
    sign_escrow_fields_for_browser, sign_escrow_quote_for_browser, sign_offer_fields_for_browser,
    sign_offer_quote_for_browser,
};
use postfiat_crypto_provider::{hex_to_bytes, ml_dsa_65_verify};
use postfiat_execution::{execute_offer_transaction, genesis_hash};
use postfiat_node::{
    init, submit_signed_offer_transaction_json_to_mempool, InitOptions,
    SignedOfferTransactionJsonSubmitOptions,
};
use postfiat_rpc_sdk::*;
use postfiat_storage::NodeStore;
use postfiat_types::*;
use serde_json::{json, Value};

fn assert_reviewed_fields(envelope: &Value, operation: &Value) {
    for (field, value) in operation.as_object().unwrap() {
        assert_eq!(
            &envelope["unsigned"][field], value,
            "reviewed field {field}"
        );
    }
}

fn wallet() -> (WalletBackupFile, WalletIdentity) {
    let mut seed = zeroize::Zeroizing::new([0u8; 32]);
    getrandom::getrandom(seed.as_mut()).unwrap();
    let backup = wallet_backup_from_master_seed(
        "b23-wallet-test",
        postfiat_crypto_provider::bytes_to_hex(seed.as_ref()),
        0,
    )
    .unwrap();
    let identity = wallet_identity_from_backup(&backup).unwrap();
    (backup, identity)
}

#[test]
fn browser_offers_round_trip_and_pass_node_admission_and_execution() {
    for expiration in [None, Some(0), Some(100)] {
        let dir = tempfile::tempdir().unwrap();
        init(InitOptions {
            data_dir: dir.path().to_owned(),
            chain_id: "b23-wallet-test".into(),
            node_id: "validator-0".into(),
            validator_count: 2,
        })
        .unwrap();
        let store = NodeStore::new(dir.path());
        let genesis = store.read_genesis().unwrap();
        let mut ledger = store.read_ledger().unwrap();
        let (backup, identity) = wallet();
        ledger.accounts.push(Account::new(
            identity.address.clone(),
            10_000_000,
            Some(identity.public_key_hex.clone()),
        ));
        let issuer = ledger.accounts[0].address.clone();
        let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "B23TEST", 1, 6).unwrap();
        ledger.trustlines.push(
            TrustLine::new(
                identity.address.clone(),
                issuer,
                asset.asset_id.clone(),
                100_000,
                0,
            )
            .unwrap(),
        );
        ledger.asset_definitions.push(asset.clone());
        store.write_ledger(&ledger).unwrap();
        let tip = dir.path().join("chain_tip.json");
        if tip.exists() {
            std::fs::remove_file(tip).unwrap();
        }
        let mut create = json!({"operation":"offer_create", "owner":identity.address,
            "taker_gets_asset_id":"PFT", "taker_gets_amount":100,
            "taker_pays_asset_id":asset.asset_id, "taker_pays_amount":10});
        if let Some(height) = expiration {
            create["expiration_height"] = json!(height);
        }
        let fields = json!({"chain_id":genesis.chain_id, "genesis_hash":genesis_hash(&genesis),
            "protocol_version":genesis.protocol_version, "source":identity.address,
            "fee":100_000, "sequence":1, "operation":create});
        let envelope = sign_offer_fields_for_browser(&backup, &fields.to_string()).unwrap();
        assert_reviewed_fields(&envelope, &create);
        assert_eq!(
            envelope["unsigned"].get("expiration_height"),
            expiration.map(Value::from).as_ref()
        );
        let signed: SignedOfferTransaction = serde_json::from_value(envelope.clone()).unwrap();
        // A browser-only presentation change must never alter the node's signed bytes.
        let sdk = wallet_sign_offer_transaction_from_fields(
            &backup,
            serde_json::from_value(fields).unwrap(),
        )
        .unwrap();
        assert_eq!(
            signed.unsigned.signing_bytes(),
            sdk.unsigned.signing_bytes()
        );
        let entry = submit_signed_offer_transaction_json_to_mempool(
            SignedOfferTransactionJsonSubmitOptions {
                data_dir: dir.path().to_owned(),
                signed_offer_transaction_json: envelope.to_string(),
            },
        )
        .unwrap();
        assert_eq!(entry.transaction, signed);
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &signed, 1);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.offers.len(), 1);
        let cancel = json!({"operation":"offer_cancel", "owner":identity.address, "offer_id":ledger.offers[0].offer_id});
        let cancel_fields = json!({"chain_id":genesis.chain_id, "genesis_hash":genesis_hash(&genesis),
            "protocol_version":genesis.protocol_version, "source":identity.address,
            "fee":100_000, "sequence":2, "operation":cancel});
        let cancel_envelope =
            sign_offer_fields_for_browser(&backup, &cancel_fields.to_string()).unwrap();
        assert_reviewed_fields(&cancel_envelope, &cancel);
        submit_signed_offer_transaction_json_to_mempool(SignedOfferTransactionJsonSubmitOptions {
            data_dir: dir.path().to_owned(),
            signed_offer_transaction_json: cancel_envelope.to_string(),
        })
        .unwrap(); // Admission replays the pending create before the cancel.
        let signed: SignedOfferTransaction = serde_json::from_value(cancel_envelope).unwrap();
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &signed, 1);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.offers[0].state, OFFER_STATE_CANCELED);
        println!("offer_create expiration={expiration:?}: node admission + execution accepted; offer_cancel accepted");
    }
}

#[test]
fn browser_offer_quote_presentation_and_unknown_fields() {
    let (backup, identity) = wallet();
    for expiration in [None, Some(0), Some(100)] {
        let mut operation = json!({"operation":"offer_create", "owner":identity.address,
            "taker_gets_asset_id":"PFT", "taker_gets_amount":100,
            "taker_pays_asset_id":"12".repeat(48), "taker_pays_amount":10});
        if let Some(height) = expiration {
            operation["expiration_height"] = json!(height);
        }
        let fields = json!({"chain_id":backup.chain_id, "genesis_hash":"22".repeat(48),
            "protocol_version":1, "source":identity.address, "fee":100_000, "sequence":1, "operation":operation});
        let signed = wallet_sign_offer_transaction_from_fields(
            &backup,
            serde_json::from_value(fields.clone()).unwrap(),
        )
        .unwrap();
        assert_reviewed_fields(
            &offer_envelope_for_browser(&signed, &operation).unwrap(),
            &operation,
        );
        let mut unknown = fields;
        unknown["operation"]["unsupported_review_field"] = json!(true);
        assert!(sign_offer_fields_for_browser(&backup, &unknown.to_string()).is_err());
    }
}

/// The raw `offer_fee_quote` response the browser export takes, for
/// `operation` as a node echoes it.
fn offer_quote_json(
    wallet: &WalletIdentity,
    id: &str,
    operation: &Value,
    genesis_hash: &str,
    protocol_version: u32,
) -> String {
    serde_json::to_string(
        &postfiat_rpc_sdk::success_response(
            id,
            &json!({
                "schema": postfiat_rpc_sdk::OFFER_FEE_QUOTE_SCHEMA,
                "transaction_kind": operation["operation"],
                "chain_id": wallet.chain_id,
                "genesis_hash": genesis_hash,
                "protocol_version": protocol_version,
                "source": wallet.address,
                "sequence": 1,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 0,
                "mempool_pending_for_sender": 0,
                "base_offer_fee": 22,
                "match_fee": 0,
                "state_expansion_fee": 10,
                "estimated_cross_count": 0,
                "max_dex_crosses_per_transaction": 64,
                "will_create_residual_offer": true,
                "offer_object_reserve": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "offer_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_balance_after_fee_and_reserve": 58,
                "sender_meets_reserve_after_fee": true,
                "sender_meets_reserve_after_fee_and_reserve": true,
                "operation": operation
            }),
            Vec::new(),
        )
        .expect("offer fee quote response"),
    )
    .expect("quote JSON")
}

/// The raw `offer_fee_quote` request the browser export takes: the request
/// for `operation`, plus `extra_params` (the proxy parent pins).
fn offer_request_json(
    wallet: &WalletIdentity,
    id: &str,
    operation: &Value,
    extra_params: Value,
) -> String {
    let mut request = postfiat_rpc_sdk::offer_fee_quote_request(
        id,
        &wallet.address,
        operation.to_string(),
        Some(1),
    );
    request
        .params
        .as_object_mut()
        .expect("request params")
        .extend(extra_params.as_object().expect("object").clone());
    serde_json::to_string(&request).expect("request JSON")
}

/// The `offer_create` the browser tests ask for: it sells 25 PFT for 10 of an
/// issued asset and expires at `expiration_height`.
fn browser_offer_create(owner: &str, expiration_height: u64) -> Value {
    json!({"operation":"offer_create", "owner":owner,
        "taker_gets_asset_id":"PFT", "taker_gets_amount":25,
        "taker_pays_asset_id":"12".repeat(48), "taker_pays_amount":10,
        "expiration_height":expiration_height})
}

/// The quote of the second review of the offer signer: the caller asked to
/// sell 25 PFT for 10 of an issued asset through height 500, and the node
/// quotes 25 for 1 through height 501.
fn browser_reviewers_quote(owner: &str) -> Value {
    let mut quoted = browser_offer_create(owner, 501);
    quoted["taker_pays_amount"] = json!(1);
    quoted
}

#[test]
fn browser_offer_quote_signs_nothing_for_text_that_is_not_the_request() {
    // The export's third argument is required in the binding, so a call that
    // leaves it out fails in the generated JavaScript before anything reaches
    // the signer. Text that is not the request fails here, before anything is
    // signed: for a create that has an expiry, and for a cancellation.
    let (backup, identity) = wallet();
    let backup_json = serde_json::to_string(&backup).expect("backup JSON");
    let hash = "22".repeat(48);
    let cancel =
        json!({"operation":"offer_cancel", "owner":identity.address, "offer_id":"cd".repeat(48)});
    let quotes = [
        (
            "create with an expiry",
            browser_reviewers_quote(&identity.address),
        ),
        ("cancel", cancel),
    ];
    for (shape, quoted) in quotes {
        let quote_json = offer_quote_json(&identity, "offer-quote", &quoted, &hash, 1);
        for text in ["", "{}", "null", "undefined"] {
            let error = sign_offer_quote_for_browser(&backup_json, &quote_json, text)
                .expect_err("text that is not the request signs nothing");
            assert!(
                error.starts_with("request parse:"),
                "{shape}, {text:?}: {error}"
            );
        }
    }
    // `wallet_sign_offer_transaction` only forwards to that function. The export
    // itself cannot be called off wasm32; it is run on the built bundle in Node
    // by wallet-web/src/lib/wasm-offer-quote.test.js.
}

#[test]
fn browser_offer_quote_signs_only_the_requested_operation() {
    let (backup, identity) = wallet();
    let backup_json = serde_json::to_string(&backup).expect("backup JSON");
    let hash = "22".repeat(48);
    let requested = browser_offer_create(&identity.address, 500);
    let request_json = offer_request_json(&identity, "offer-quote", &requested, json!({}));
    let matching = offer_quote_json(&identity, "offer-quote", &requested, &hash, 1);

    // The quote is for the request.
    let envelope = sign_offer_quote_for_browser(&backup_json, &matching, &request_json)
        .expect("the quote is for the request");
    assert_reviewed_fields(&envelope, &requested);
    let signed: SignedOfferTransaction = serde_json::from_value(envelope).expect("signed offer");
    assert!(signed
        .unsigned
        .signing_bytes()
        .ends_with(b"expiration_height=500\n"));
    assert!(ml_dsa_65_verify(
        &hex_to_bytes(&signed.public_key_hex).unwrap(),
        &signed.unsigned.signing_bytes(),
        &hex_to_bytes(&signed.signature_hex).unwrap()
    ));

    // The second review's example: another expiry and another price. The
    // first field that differs is reported, in the order the Python wallet
    // reports fields.
    let reviewers = browser_reviewers_quote(&identity.address);
    let error = sign_offer_quote_for_browser(
        &backup_json,
        &offer_quote_json(&identity, "offer-quote", &reviewers, &hash, 1),
        &request_json,
    )
    .expect_err("a quote with another expiry and price is refused");
    assert!(
        error.contains("operation.expiration_height")
            && error.contains("the request asks for 500 and the quote has 501"),
        "{error}"
    );
    // The price alone.
    let mut another_price = browser_offer_create(&identity.address, 500);
    another_price["taker_pays_amount"] = json!(1);
    let error = sign_offer_quote_for_browser(
        &backup_json,
        &offer_quote_json(&identity, "offer-quote", &another_price, &hash, 1),
        &request_json,
    )
    .expect_err("a quote with another price is refused");
    assert!(
        error.contains("operation.taker_pays_amount")
            && error.contains("the request asks for 10 and the quote has 1"),
        "{error}"
    );

    // The response is for another request.
    let other_request = offer_request_json(&identity, "another-request", &requested, json!({}));
    assert!(
        sign_offer_quote_for_browser(&backup_json, &matching, &other_request).is_err(),
        "a response for another request is refused"
    );
    // The request is for another method.
    let transfer = postfiat_rpc_sdk::transfer_fee_quote_request(
        "offer-quote",
        &identity.address,
        "pf0000000000000000000000000000000000000001",
        25,
        Some(1),
    );
    assert!(
        sign_offer_quote_for_browser(
            &backup_json,
            &matching,
            &serde_json::to_string(&transfer).expect("request JSON"),
        )
        .is_err(),
        "a request for another method is refused"
    );

    // An offer with no expiry. The node's quote leaves the key out; the
    // request asks for it, with a 0 or by leaving the key out too.
    let mut node_quote_without_the_key = browser_offer_create(&identity.address, 0);
    node_quote_without_the_key
        .as_object_mut()
        .expect("operation")
        .remove("expiration_height");
    let quote_without_the_key = offer_quote_json(
        &identity,
        "offer-quote",
        &node_quote_without_the_key,
        &hash,
        1,
    );
    for (shape, requested_no_expiry) in [
        (
            "asked for with a 0",
            browser_offer_create(&identity.address, 0),
        ),
        (
            "asked for without the key",
            node_quote_without_the_key.clone(),
        ),
    ] {
        let request_json =
            offer_request_json(&identity, "offer-quote", &requested_no_expiry, json!({}));
        let envelope =
            sign_offer_quote_for_browser(&backup_json, &quote_without_the_key, &request_json)
                .unwrap_or_else(|error| panic!("an offer with no expiry, {shape}: {error}"));
        assert_reviewed_fields(&envelope, &requested_no_expiry);
        let signed: SignedOfferTransaction =
            serde_json::from_value(envelope).expect("signed offer");
        let OfferTransactionOperation::OfferCreate(create) = &signed.unsigned.operation else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 0, "{shape}");
    }
    // A request for an offer with an expiry is not signed for that quote.
    let request_json = offer_request_json(&identity, "offer-quote", &requested, json!({}));
    let error = sign_offer_quote_for_browser(&backup_json, &quote_without_the_key, &request_json)
        .expect_err("a dropped expiry is refused");
    assert!(error.contains("operation.expiration_height"), "{error}");

    // A cancellation names the offer the caller named, not another one.
    let requested_cancel =
        json!({"operation":"offer_cancel", "owner":identity.address, "offer_id":"ab".repeat(48)});
    let request_json = offer_request_json(&identity, "offer-cancel", &requested_cancel, json!({}));
    let envelope = sign_offer_quote_for_browser(
        &backup_json,
        &offer_quote_json(&identity, "offer-cancel", &requested_cancel, &hash, 1),
        &request_json,
    )
    .expect("the requested cancellation is signed");
    assert_reviewed_fields(&envelope, &requested_cancel);
    let mut other_cancel = requested_cancel.clone();
    other_cancel["offer_id"] = json!("cd".repeat(48));
    let error = sign_offer_quote_for_browser(
        &backup_json,
        &offer_quote_json(&identity, "offer-cancel", &other_cancel, &hash, 1),
        &request_json,
    )
    .expect_err("a cancellation of another offer is refused");
    assert!(error.contains("operation.offer_id"), "{error}");

    // With the proxy parent pins a wallet proxy adds, the request is given as
    // it was sent.
    let pins = json!({
        "proxy_required_current_height": 20,
        "proxy_required_state_root": "22".repeat(48),
        "proxy_required_parent_hash": "11".repeat(48)
    });
    let request_json = offer_request_json(&identity, "offer-quote", &requested, pins);
    sign_offer_quote_for_browser(&backup_json, &matching, &request_json)
        .expect("a pinned request is given to the signer as it was sent");
}

#[test]
fn browser_offer_quote_signs_no_operation_with_a_field_the_wallet_would_drop() {
    // The third review: the request and the quote carry the same field that no
    // offer operation of the wallet has, as a node on a later protocol quotes
    // it. The two agree, so the quote is the requested operation. The typed
    // operation the wallet signs has no such field. The browser's own check
    // saw that, but only after the SDK had signed. The SDK now refuses first.
    let (backup, identity) = wallet();
    let backup_json = serde_json::to_string(&backup).expect("backup JSON");
    let hash = "22".repeat(48);
    let create = browser_offer_create(&identity.address, 500);
    let cancel = json!({
        "operation": "offer_cancel",
        "owner": identity.address,
        "offer_id": "cd".repeat(48)
    });
    let dropped: Vec<(&str, Value, Value)> = vec![
        ("create", create, json!({ "a": [1, 2] })),
        ("cancel", cancel, json!("only_if_still_open")),
    ];
    for (shape, mut requested, extra) in dropped {
        requested["extra"] = extra;
        let request_json = offer_request_json(&identity, "offer-quote", &requested, json!({}));
        let quote_json = offer_quote_json(&identity, "offer-quote", &requested, &hash, 1);

        // The shared SDK signer refuses. Before the fix it returned a
        // signature over an operation without the field.
        let sdk_error = postfiat_rpc_sdk::wallet_sign_offer_transaction_for_request(
            &backup,
            &serde_json::from_str(&request_json).expect("request"),
            &serde_json::from_str(&quote_json).expect("quote"),
        )
        .expect_err(format!("the SDK signs no {shape} with a field it would drop").as_str());
        assert!(
            sdk_error
                .message()
                .contains("the operation the wallet would sign has no extra"),
            "{shape}: {}",
            sdk_error.message()
        );

        // So does the export the browser calls, with the same reason.
        let error = sign_offer_quote_for_browser(&backup_json, &quote_json, &request_json)
            .expect_err(shape);
        assert_eq!(error, sdk_error.message(), "{shape}");
    }
}

#[test]
fn browser_offer_quote_envelope_passes_node_admission_and_execution() {
    // The same temporary node as the round-trip test above, so that the
    // quote's chain id, genesis hash and protocol version are the node's own.
    let dir = tempfile::tempdir().unwrap();
    init(InitOptions {
        data_dir: dir.path().to_owned(),
        chain_id: "b23-wallet-test".into(),
        node_id: "validator-0".into(),
        validator_count: 2,
    })
    .unwrap();
    let store = NodeStore::new(dir.path());
    let genesis = store.read_genesis().unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let (backup, identity) = wallet();
    ledger.accounts.push(Account::new(
        identity.address.clone(),
        10_000_000,
        Some(identity.public_key_hex.clone()),
    ));
    let issuer = ledger.accounts[0].address.clone();
    let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "B23TEST", 1, 6).unwrap();
    ledger.trustlines.push(
        TrustLine::new(
            identity.address.clone(),
            issuer,
            asset.asset_id.clone(),
            100_000,
            0,
        )
        .unwrap(),
    );
    ledger.asset_definitions.push(asset.clone());
    store.write_ledger(&ledger).unwrap();
    let tip = dir.path().join("chain_tip.json");
    if tip.exists() {
        std::fs::remove_file(tip).unwrap();
    }

    let requested = json!({"operation":"offer_create", "owner":identity.address,
        "taker_gets_asset_id":"PFT", "taker_gets_amount":100,
        "taker_pays_asset_id":asset.asset_id, "taker_pays_amount":10});
    let quote_json = offer_quote_json(
        &identity,
        "offer-quote",
        &requested,
        &genesis_hash(&genesis),
        genesis.protocol_version,
    );
    let request_json = offer_request_json(&identity, "offer-quote", &requested, json!({}));
    let envelope = sign_offer_quote_for_browser(
        &serde_json::to_string(&backup).expect("backup JSON"),
        &quote_json,
        &request_json,
    )
    .expect("the quote is for the request");
    assert_reviewed_fields(&envelope, &requested);
    // A browser-only presentation change must never alter the node's signed bytes.
    let signed: SignedOfferTransaction =
        serde_json::from_value(envelope.clone()).expect("signed offer");
    let sdk = postfiat_rpc_sdk::wallet_sign_offer_transaction_for_request(
        &backup,
        &serde_json::from_str(&request_json).expect("request"),
        &serde_json::from_str(&quote_json).expect("quote"),
    )
    .expect("the SDK signs the same quote for the request");
    assert_eq!(
        signed.unsigned.signing_bytes(),
        sdk.unsigned.signing_bytes()
    );
    let entry =
        submit_signed_offer_transaction_json_to_mempool(SignedOfferTransactionJsonSubmitOptions {
            data_dir: dir.path().to_owned(),
            signed_offer_transaction_json: envelope.to_string(),
        })
        .unwrap();
    assert_eq!(entry.transaction, signed);
    let receipt = execute_offer_transaction(&genesis, &mut ledger, &signed, 1);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(ledger.offers.len(), 1);
}

#[test]
fn browser_b23_asset_fields_and_payments_preserve_review_and_verify() {
    let (backup, identity) = wallet();
    let mut policy = PftlUniswapPrimaryMarketPolicyV2 {
        policy_hash: String::new(),
        policy_epoch: 2,
        spread_recipient: Some("management".into()),
        issue_multiplier_bps: 10_000,
        redeem_multiplier_bps: 9980,
        issue_capacity_atoms: 100_000_000,
        redeem_capacity_atoms: 100_000_000,
        min_order_atoms: 1_000_000,
        max_order_atoms: 50_000_000,
        valid_from_height: 1,
        expires_at_height: 100,
        max_nav_age_blocks: 100,
        pricing_nav_epoch: 1,
        pricing_reserve_packet_hash: "33".repeat(48),
    };
    policy.policy_hash = policy.computed_hash();
    let operations = [
        json!({"operation":"pftl_uniswap_primary_redeem", "owner":identity.address,
            "settlement_recipient":format!("pf{}", "a1".repeat(20)), "settlement_source_asset_id":"12".repeat(48),
            "route_id":"b23-route", "redemption_nonce":"44".repeat(32), "nav_amount_atoms":1_000_000,
            "min_settlement_value_atoms":998_000, "route_epoch":1,"policy_epoch":2,
            "policy_hash":policy.policy_hash,"pricing_nav_epoch":1,"pricing_reserve_packet_hash":"33".repeat(48),"expires_at_height":100}),
        json!({"operation":"pftl_uniswap_redemption_fund", "funder":identity.address,
            "route_id":"b23-route", "settlement_asset_id":"12".repeat(48),
            "funding_nonce":"44".repeat(32), "funding_sequence":1,"amount_atoms":1_000_000}),
        json!({"operation":"pftl_uniswap_route_epoch_advance", "operator":identity.address,
            "route_id":"b23-route", "prior_route_epoch":1, "next_route_epoch":2,
            "next_route_config_digest":"55".repeat(48),"live_value_enabled":true,
            "settlement_source_asset_ids":["12".repeat(48)], "next_primary_market_policy":policy}),
        json!({"operation":"issued_payment", "from":identity.address,"to":format!("pf{}", "b2".repeat(20)),
            "asset_id":"12".repeat(48),"issuer":"issuer", "amount":1_000_000}),
    ];
    for operation in operations {
        let fields = json!({"chain_id":backup.chain_id,"genesis_hash":"22".repeat(48),
            "protocol_version":1,"source":identity.address,"fee":100_000,"sequence":1,"operation":operation});
        // Same JSON -> SDK -> JSON path as wallet_sign_asset_transaction_fields.
        let signed = wallet_sign_asset_transaction_from_fields(
            &backup,
            serde_json::from_str(&fields.to_string()).unwrap(),
        )
        .unwrap();
        let envelope = serde_json::to_value(&signed).unwrap();
        assert_reviewed_fields(&envelope, &operation);
        assert!(ml_dsa_65_verify(
            &hex_to_bytes(&signed.public_key_hex).unwrap(),
            &signed.unsigned.signing_bytes(),
            &hex_to_bytes(&signed.signature_hex).unwrap()
        ));
    }
    let transfer = json!({"chain_id":backup.chain_id,"genesis_hash":"22".repeat(48),"protocol_version":1,
        "to":format!("pf{}", "b2".repeat(20)), "amount":1_000_000,"fee":100,"sequence":1});
    let signed = wallet_sign_transfer_from_fields(
        &backup,
        serde_json::from_str(&transfer.to_string()).unwrap(),
    )
    .unwrap();
    assert!(ml_dsa_65_verify(
        &hex_to_bytes(&signed.public_key_hex).unwrap(),
        &signed.unsigned.signing_bytes(),
        &hex_to_bytes(&signed.signature_hex).unwrap()
    ));
    let envelope = serde_json::to_value(&signed).unwrap();
    for (key, value) in transfer.as_object().unwrap() {
        assert_eq!(&envelope["unsigned"][key], value);
    }
    let mut payment = transfer;
    payment["memos"] =
        json!([{ "memo_type":"623233", "memo_format":"74657874", "memo_data":"6f6b" }]);
    let signed = wallet_sign_payment_v2_from_fields(
        &backup,
        serde_json::from_str(&payment.to_string()).unwrap(),
    )
    .unwrap();
    assert!(ml_dsa_65_verify(
        &hex_to_bytes(&signed.public_key_hex).unwrap(),
        &signed.unsigned.signing_bytes(),
        &hex_to_bytes(&signed.signature_hex).unwrap()
    ));
    let envelope = serde_json::to_value(&signed).unwrap();
    for (key, value) in payment.as_object().unwrap() {
        assert_eq!(&envelope["unsigned"][key], value);
    }
}

fn asset_quote_json(
    wallet: &WalletIdentity,
    id: &str,
    operation: &Value,
    genesis_hash: &str,
    sequence: u64,
    minimum_fee: u64,
) -> String {
    serde_json::to_string(
        &postfiat_rpc_sdk::success_response(
            id,
            &json!({
                "schema": postfiat_rpc_sdk::ASSET_FEE_QUOTE_SCHEMA,
                "transaction_kind": operation["operation"],
                "chain_id": wallet.chain_id,
                "genesis_hash": genesis_hash,
                "protocol_version": 1,
                "source": wallet.address,
                "sequence": sequence,
                "sequence_source": "explicit",
                "sender_balance": 1000,
                "sender_sequence": sequence - 1,
                "mempool_pending_for_sender": 0,
                "base_asset_fee": 22,
                "state_expansion_fee": 20,
                "minimum_fee": minimum_fee,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "asset_weight_bytes": 11000,
                "sender_balance_after_fee": 1000u64.saturating_sub(minimum_fee),
                "sender_meets_reserve_after_fee": true,
                "operation": operation,
            }),
            Vec::new(),
        )
        .expect("asset fee quote response"),
    )
    .expect("asset quote JSON")
}

fn escrow_quote_json(
    wallet: &WalletIdentity,
    id: &str,
    operation: &Value,
    genesis_hash: &str,
    sequence: u64,
    minimum_fee: u64,
) -> String {
    serde_json::to_string(
        &postfiat_rpc_sdk::success_response(
            id,
            &json!({
                "schema": postfiat_rpc_sdk::ESCROW_FEE_QUOTE_SCHEMA,
                "transaction_kind": operation["operation"],
                "chain_id": wallet.chain_id,
                "genesis_hash": genesis_hash,
                "protocol_version": 1,
                "source": wallet.address,
                "sequence": sequence,
                "sequence_source": "explicit",
                "sender_balance": 1000,
                "sender_sequence": sequence - 1,
                "mempool_pending_for_sender": 0,
                "base_escrow_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": minimum_fee,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "escrow_weight_bytes": 11000,
                "sender_balance_after_fee": 1000u64.saturating_sub(minimum_fee),
                "sender_meets_reserve_after_fee": true,
                "operation": operation,
            }),
            Vec::new(),
        )
        .expect("escrow fee quote response"),
    )
    .expect("escrow quote JSON")
}

#[test]
fn browser_asset_quote_binds_request_and_rejects_substitution() {
    let (backup, identity) = wallet();
    let backup_json = serde_json::to_string(&backup).unwrap();
    let genesis = "22".repeat(48);
    let asset_id = "12".repeat(48);
    let recipient = format!("pf{}", "a1".repeat(20));
    let attacker = format!("pf{}", "ff".repeat(20));
    let issuer = format!("pf{}", "b2".repeat(20));

    let requested_op = json!({
        "operation": "issued_payment",
        "from": identity.address,
        "to": recipient,
        "issuer": issuer,
        "asset_id": asset_id,
        "amount": 500,
    });
    let request_json = serde_json::to_string(&postfiat_rpc_sdk::asset_fee_quote_request(
        "asset-q-1",
        &identity.address,
        requested_op.to_string(),
        Some(1),
    ))
    .unwrap();
    let matching_quote = asset_quote_json(&identity, "asset-q-1", &requested_op, &genesis, 1, 42);

    // Matching request + quote signs cleanly and verifies with ML-DSA-65.
    let signed = sign_asset_quote_for_browser(&backup_json, &matching_quote, &request_json)
        .expect("matching asset quote signs");
    assert_eq!(signed.unsigned.fee, 42);
    assert_eq!(signed.unsigned.sequence, 1);
    assert!(ml_dsa_65_verify(
        &hex_to_bytes(&signed.public_key_hex).unwrap(),
        &signed.unsigned.signing_bytes(),
        &hex_to_bytes(&signed.signature_hex).unwrap()
    ));

    // Rogue RPC substitutes recipient in quote_json -> REJECTED.
    let mut sub_recipient = requested_op.clone();
    sub_recipient["to"] = json!(attacker);
    let rogue_quote = asset_quote_json(&identity, "asset-q-1", &sub_recipient, &genesis, 1, 42);
    let err = sign_asset_quote_for_browser(&backup_json, &rogue_quote, &request_json)
        .expect_err("substituted recipient must be rejected");
    assert!(
        err.contains("does not match the requested operation"),
        "{err}"
    );

    // Rogue RPC substitutes amount -> REJECTED.
    let mut sub_amount = requested_op.clone();
    sub_amount["amount"] = json!(999_999);
    let rogue_amount_quote = asset_quote_json(&identity, "asset-q-1", &sub_amount, &genesis, 1, 42);
    assert!(
        sign_asset_quote_for_browser(&backup_json, &rogue_amount_quote, &request_json).is_err()
    );

    // Rogue RPC swaps operation variant entirely (issued_payment -> asset_burn) -> REJECTED.
    let burn_op = json!({
        "operation": "asset_burn",
        "owner": identity.address,
        "issuer": issuer,
        "asset_id": asset_id,
        "amount": 500,
    });
    let burn_quote = asset_quote_json(&identity, "asset-q-1", &burn_op, &genesis, 1, 42);
    assert!(sign_asset_quote_for_browser(&backup_json, &burn_quote, &request_json).is_err());

    // Mismatched request id, sequence, or non-request text -> REJECTED.
    let wrong_id_quote = asset_quote_json(&identity, "other-id", &requested_op, &genesis, 1, 42);
    assert!(sign_asset_quote_for_browser(&backup_json, &wrong_id_quote, &request_json).is_err());
    let wrong_seq_quote = asset_quote_json(&identity, "asset-q-1", &requested_op, &genesis, 2, 42);
    assert!(sign_asset_quote_for_browser(&backup_json, &wrong_seq_quote, &request_json).is_err());
    assert!(sign_asset_quote_for_browser(&backup_json, &matching_quote, "{}").is_err());

    // Unknown field injected into requested or quoted operation (including null/0/false/""/[]) -> REJECTED.
    for injected in [
        json!(true),
        json!(null),
        json!(0),
        json!(false),
        json!(""),
        json!([]),
    ] {
        let mut with_unknown = requested_op.clone();
        with_unknown["rogue_extra_field"] = injected;
        let unknown_req = serde_json::to_string(&postfiat_rpc_sdk::asset_fee_quote_request(
            "asset-q-1",
            &identity.address,
            with_unknown.to_string(),
            Some(1),
        ))
        .unwrap();
        let unknown_quote =
            asset_quote_json(&identity, "asset-q-1", &with_unknown, &genesis, 1, 42);
        assert!(
            sign_asset_quote_for_browser(&backup_json, &unknown_quote, &unknown_req).is_err(),
            "unknown field must be rejected"
        );
    }
}

#[test]
fn browser_escrow_quote_binds_request_and_rejects_substitution() {
    let (backup, identity) = wallet();
    let backup_json = serde_json::to_string(&backup).unwrap();
    let genesis = "22".repeat(48);
    let recipient = format!("pf{}", "a1".repeat(20));
    let attacker = format!("pf{}", "ff".repeat(20));

    // Caller explicitly includes default-valued `finish_after: 0`; node echoes
    // the canonical form omitting that skip_serializing_if default.
    let requested_op = json!({
        "operation": "escrow_create",
        "owner": identity.address,
        "recipient": recipient,
        "asset_id": "PFT",
        "amount": 250,
        "condition": "secret",
        "finish_after": 0,
        "cancel_after": 500,
    });
    let node_op = json!({
        "operation": "escrow_create",
        "owner": identity.address,
        "recipient": recipient,
        "asset_id": "PFT",
        "amount": 250,
        "condition": "secret",
        "cancel_after": 500,
    });
    let request_json = serde_json::to_string(&postfiat_rpc_sdk::escrow_fee_quote_request(
        "escrow-q-1",
        &identity.address,
        requested_op.to_string(),
        Some(1),
    ))
    .unwrap();
    let matching_quote = escrow_quote_json(&identity, "escrow-q-1", &node_op, &genesis, 1, 32);

    let signed = sign_escrow_quote_for_browser(&backup_json, &matching_quote, &request_json)
        .expect("matching escrow quote signs");
    assert_eq!(signed.unsigned.fee, 32);
    assert!(ml_dsa_65_verify(
        &hex_to_bytes(&signed.public_key_hex).unwrap(),
        &signed.unsigned.signing_bytes(),
        &hex_to_bytes(&signed.signature_hex).unwrap()
    ));

    // Rogue RPC substitutes recipient or cancel_after -> REJECTED.
    let mut sub_recipient = node_op.clone();
    sub_recipient["recipient"] = json!(attacker);
    let rogue_quote = escrow_quote_json(&identity, "escrow-q-1", &sub_recipient, &genesis, 1, 32);
    let err = sign_escrow_quote_for_browser(&backup_json, &rogue_quote, &request_json)
        .expect_err("substituted escrow recipient must be rejected");
    assert!(
        err.contains("does not match the requested operation"),
        "{err}"
    );

    let mut sub_cancel = node_op.clone();
    sub_cancel["cancel_after"] = json!(501);
    let rogue_cancel_quote =
        escrow_quote_json(&identity, "escrow-q-1", &sub_cancel, &genesis, 1, 32);
    assert!(
        sign_escrow_quote_for_browser(&backup_json, &rogue_cancel_quote, &request_json).is_err()
    );

    // Rogue RPC swaps operation variant (escrow_create -> escrow_cancel) -> REJECTED.
    let cancel_op = json!({
        "operation": "escrow_cancel",
        "escrow_id": "cd".repeat(48),
        "owner": identity.address,
    });
    let cancel_quote = escrow_quote_json(&identity, "escrow-q-1", &cancel_op, &genesis, 1, 32);
    assert!(sign_escrow_quote_for_browser(&backup_json, &cancel_quote, &request_json).is_err());

    // Wrong RPC method (asset_fee_quote request passed to escrow signer) -> REJECTED.
    let wrong_method_req = serde_json::to_string(&postfiat_rpc_sdk::asset_fee_quote_request(
        "escrow-q-1",
        &identity.address,
        requested_op.to_string(),
        Some(1),
    ))
    .unwrap();
    assert!(
        sign_escrow_quote_for_browser(&backup_json, &matching_quote, &wrong_method_req).is_err()
    );
}

#[test]
fn browser_asset_and_escrow_fields_reject_unknown_fields_and_preserve_defaults() {
    let (backup, identity) = wallet();
    let genesis = "22".repeat(48);
    let asset_id = "12".repeat(48);
    let recipient = format!("pf{}", "a1".repeat(20));
    let issuer = format!("pf{}", "b2".repeat(20));

    // Legitimate trust_set omitting #[serde(default)] booleans signs cleanly.
    let trust_set_fields = json!({
        "chain_id": backup.chain_id,
        "genesis_hash": genesis,
        "protocol_version": 1,
        "source": identity.address,
        "fee": 100,
        "sequence": 1,
        "operation": {
            "operation": "trust_set",
            "account": identity.address,
            "issuer": issuer,
            "asset_id": asset_id,
            "limit": 1000,
        }
    });
    assert!(sign_asset_fields_for_browser(&backup, &trust_set_fields.to_string()).is_ok());

    // Legitimate escrow_create with explicit default finish_after: 0 and condition: "" signs cleanly.
    let escrow_fields = json!({
        "chain_id": backup.chain_id,
        "genesis_hash": genesis,
        "protocol_version": 1,
        "source": identity.address,
        "fee": 100,
        "sequence": 1,
        "operation": {
            "operation": "escrow_create",
            "owner": identity.address,
            "recipient": recipient,
            "asset_id": "PFT",
            "amount": 50,
            "condition": "",
            "finish_after": 0,
            "cancel_after": 100,
        }
    });
    assert!(sign_escrow_fields_for_browser(&backup, &escrow_fields.to_string()).is_ok());

    // Unknown top-level field in fields_json -> REJECTED.
    let mut unknown_top_asset = trust_set_fields.clone();
    unknown_top_asset["rogue_top"] = json!("evil");
    assert!(sign_asset_fields_for_browser(&backup, &unknown_top_asset.to_string()).is_err());

    let mut unknown_top_escrow = escrow_fields.clone();
    unknown_top_escrow["rogue_top"] = json!(1);
    assert!(sign_escrow_fields_for_browser(&backup, &unknown_top_escrow.to_string()).is_err());

    // Unknown operation field (including default-shaped values) -> REJECTED.
    for injected in [
        json!(true),
        json!(null),
        json!(0),
        json!(false),
        json!(""),
        json!([]),
    ] {
        let mut bad_asset = trust_set_fields.clone();
        bad_asset["operation"]["unsupported_review_field"] = injected.clone();
        assert!(sign_asset_fields_for_browser(&backup, &bad_asset.to_string()).is_err());

        let mut bad_escrow = escrow_fields.clone();
        bad_escrow["operation"]["unsupported_review_field"] = injected;
        assert!(sign_escrow_fields_for_browser(&backup, &bad_escrow.to_string()).is_err());
    }

    // Unknown nested field inside issued_payment_v2.memos[0] -> REJECTED.
    let nested_unknown = json!({
        "chain_id": backup.chain_id,
        "genesis_hash": genesis,
        "protocol_version": 1,
        "source": identity.address,
        "fee": 100,
        "sequence": 1,
        "operation": {
            "operation": "issued_payment_v2",
            "from": identity.address,
            "to": recipient,
            "issuer": issuer,
            "asset_id": asset_id,
            "amount": 10,
            "memos": [{
                "memo_type": "623233",
                "memo_format": "74657874",
                "memo_data": "6f6b",
                "rogue_nested": null
            }]
        }
    });
    assert!(sign_asset_fields_for_browser(&backup, &nested_unknown.to_string()).is_err());

    // Duplicate JSON keys at top-level or nested inside operation -> REJECTED.
    let dup_top_fee = format!(
        r#"{{"chain_id":"{}","genesis_hash":"{}","protocol_version":1,"source":"{}","fee":100,"fee":50,"sequence":1,"operation":{{"operation":"issued_payment","from":"{}","to":"{}","issuer":"{}","asset_id":"{}","amount":10}}}}"#,
        backup.chain_id, genesis, identity.address, identity.address, recipient, issuer, asset_id
    );
    let err = sign_asset_fields_for_browser(&backup, &dup_top_fee)
        .expect_err("duplicate top-level fee key must be rejected");
    assert!(err.contains("duplicate JSON key"), "{err}");

    let dup_nested_op = format!(
        r#"{{"chain_id":"{}","genesis_hash":"{}","protocol_version":1,"source":"{}","fee":100,"sequence":1,"operation":{{"operation":"escrow_create","owner":"{}","recipient":"{}","recipient":"{}","asset_id":"PFT","amount":50,"cancel_after":100}}}}"#,
        backup.chain_id,
        genesis,
        identity.address,
        identity.address,
        recipient,
        format!("pf{}", "ff".repeat(20))
    );
    let err = sign_escrow_fields_for_browser(&backup, &dup_nested_op)
        .expect_err("duplicate operation recipient key must be rejected");
    assert!(err.contains("duplicate JSON key"), "{err}");
}
