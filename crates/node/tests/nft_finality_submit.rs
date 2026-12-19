//! `mempool_submit_signed_nft_transaction_finality` on a chain whose blocks
//! are made by the proposer's `rpc-serve` (no validator block loop): four
//! validator processes on loopback, started the way the other local-chain
//! tests start them, with `--allow-mempool-submit-finality` and without
//! `--allow-mempool-submit`.
//!
//! An NFT is minted through the method, read back from every validator, and
//! the plain NFT submit is shown to be refused under the same flags. The same
//! method on a validator running the block loop is covered by
//! `nft_mint_is_finalized_through_the_finality_submit_method` in
//! `validator_loop_crash_restart_recovery`.

mod local_chain;

use std::time::Duration;

use local_chain::{rpc_call, rpc_call_raw, unique_root, LocalChain};
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, ml_dsa_65_sign, ML_DSA_65_ALGORITHM};
use postfiat_rpc_sdk::RpcRequest;
use postfiat_types::{
    NftMintOperation, NftTransactionOperation, SignedNftTransaction, UnsignedNftTransaction,
    ADDRESS_NAMESPACE,
};
use serde_json::{json, Value};

const VALIDATORS: u32 = 4;

fn signed_mint(
    chain: &LocalChain,
    port: u16,
    owner: &str,
    collection_id: &str,
    serial: u64,
) -> SignedNftTransaction {
    let operation = NftTransactionOperation::NftMint(NftMintOperation {
        issuer: chain.faucet.address.clone(),
        collection_id: collection_id.to_string(),
        serial,
        owner: owner.to_string(),
        metadata_hash: "ab".repeat(48),
        metadata_uri: "ipfs://bafkreitestmetadata".to_string(),
        flags: 1,
        collection_flags: 0,
        issuer_transfer_fee: 0,
    });
    let quote = rpc_call(
        port,
        &RpcRequest::new(
            "nft-quote",
            "nft_fee_quote",
            json!({
                "source": chain.faucet.address,
                "operation_json": serde_json::to_string(&operation).unwrap(),
            }),
        ),
    )
    .result
    .expect("nft fee quote");
    let unsigned = UnsignedNftTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: quote["chain_id"].as_str().unwrap().to_string(),
        genesis_hash: quote["genesis_hash"].as_str().unwrap().to_string(),
        protocol_version: u32::try_from(quote["protocol_version"].as_u64().unwrap()).unwrap(),
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: operation.transaction_kind().to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: chain.faucet.address.clone(),
        fee: quote["minimum_fee"].as_u64().unwrap(),
        sequence: quote["sequence"].as_u64().unwrap(),
        operation,
    };
    let private_key = hex_to_bytes(&chain.faucet.private_key_hex).expect("faucet key");
    let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
    SignedNftTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: chain.faucet.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

#[test]
fn nft_mint_is_finalized_by_the_proposers_rpc_serve() {
    let root = unique_root("nft-finality");
    let mut chain = LocalChain::create(&root, "postfiat-nft-finality-rpc", VALIDATORS);
    let all = (0..VALIDATORS as usize).collect::<Vec<_>>();
    for index in &all {
        chain.place_key_in_data_dir(*index);
        let args = chain.transport_args_with_key_file(*index);
        let envs = chain.transport_env(*index);
        chain.spawn(&format!("transport-{index}"), &args, &envs);
    }
    let ready = all
        .iter()
        .map(|index| chain.transport_ready_file(*index))
        .collect::<Vec<_>>();
    chain.wait_for(
        "every transport validator",
        Duration::from_secs(300),
        || ready.iter().all(|file| file.is_file()),
    );
    for index in &all {
        let args = chain.rpc_args_with_key_file(*index);
        assert!(args
            .iter()
            .any(|arg| arg == "--allow-mempool-submit-finality"));
        assert!(!args.iter().any(|arg| arg == "--allow-mempool-submit"));
        chain.spawn(&format!("rpc-{index}"), &args, &[]);
    }
    let rpc_ready = all
        .iter()
        .map(|index| chain.rpc_ready_file(*index))
        .collect::<Vec<_>>();
    chain.wait_for("every rpc-serve", Duration::from_secs(300), || {
        rpc_ready.iter().all(|file| file.is_file())
    });

    // Height 1: a transfer creates the account that will own the NFT. The chain
    // mints only to an account that exists.
    let owner = format!("pf{}", "1".repeat(40));
    let (_, tip) = chain.finalize_transfer("create-owner", 1_000);
    chain.wait_tips(&all, &tip, Duration::from_secs(120));

    // Height 2: the mint, sent to that height's proposer.
    let proposer = chain.proposer(2);
    let port = chain.rpc_ports[proposer];
    let raw =
        |method: &str, params: Value| rpc_call_raw(port, &RpcRequest::new(method, method, params));

    let plain = raw("mempool_submit_signed_nft_transaction", json!({}));
    assert_eq!(
        plain.error.as_ref().map(|error| error.code.as_str()),
        Some("rpc_method_not_allowed"),
        "{plain:?}"
    );
    let empty = raw("mempool_submit_signed_nft_transaction_finality", json!({}));
    let empty_error = empty
        .error
        .as_ref()
        .expect("an error for a missing transaction");
    assert_eq!(empty_error.code, "rpc_protocol_error", "{empty:?}");
    assert_eq!(
        empty_error.message, "missing or empty signed_nft_transaction_json",
        "{empty:?}"
    );
    assert_eq!(chain.tip(proposer), tip, "an empty request makes no block");

    let collection_id = "FINALITY-SUBMIT-TEST";
    // A migrated serial has bit 63 set; it must survive the JSON round trip.
    let serial = (1u64 << 63) | 0x1234_5678;
    let signed = signed_mint(&chain, port, &owner, collection_id, serial);
    let response = raw(
        "mempool_submit_signed_nft_transaction_finality",
        json!({ "signed_nft_transaction_json": serde_json::to_string(&signed).unwrap() }),
    );
    let result = response
        .result
        .unwrap_or_else(|| panic!("nft finality submit failed: {:?}", response.error));
    assert_eq!(
        result["schema"],
        "postfiat-rpc-mempool-submit-signed-nft-transaction-finality-v1"
    );
    let finality = &result["finality"];
    assert_eq!(finality["confirmed"], true, "{finality}");
    assert_eq!(finality["receipt"]["accepted"], true, "{finality}");
    // The id is the transaction's own, derived here, not only consistent inside the answer.
    let tx_id = postfiat_execution::nft_transaction_tx_id(&signed);
    assert_eq!(result["tx_id"], tx_id.as_str());
    assert_eq!(finality["receipt"]["tx_id"], tx_id.as_str());
    assert_eq!(finality["block"]["header"]["height"], 2, "{finality}");
    let minted_tip = (
        2,
        finality["block"]["header"]["block_hash"]
            .as_str()
            .unwrap()
            .to_string(),
        finality["tip_state_root"].as_str().unwrap().to_string(),
    );
    chain.wait_tips(&all, &minted_tip, Duration::from_secs(120));

    let nft_id = postfiat_types::nft_id(
        &chain.chain_id,
        &chain.faucet.address,
        collection_id,
        serial,
    )
    .unwrap();
    for index in &all {
        let info = rpc_call(
            chain.rpc_ports[*index],
            &RpcRequest::new("nft-info", "nft_info", json!({ "nft_id": nft_id })),
        )
        .result
        .expect("nft_info");
        assert_eq!(info["found"], true, "validator {index}: {info}");
        let nft = &info["nft"];
        assert_eq!(nft["owner"], owner.as_str(), "validator {index}");
        assert_eq!(
            nft["issuer"],
            chain.faucet.address.as_str(),
            "validator {index}"
        );
        assert_eq!(nft["serial"].as_u64(), Some(serial), "validator {index}");
        assert_eq!(
            nft["metadata_hash"],
            "ab".repeat(48).as_str(),
            "validator {index}"
        );
        assert_eq!(
            nft["metadata_uri"], "ipfs://bafkreitestmetadata",
            "validator {index}"
        );
    }

    // A second, freshly signed mint of the same serial is refused for that reason, by name, before
    // any block: the tip does not move and the NFT is as it was.
    let proposer3 = chain.proposer(3);
    let again = signed_mint(
        &chain,
        chain.rpc_ports[proposer3],
        &owner,
        collection_id,
        serial,
    );
    assert_ne!(postfiat_execution::nft_transaction_tx_id(&again), tx_id);
    let refused = rpc_call_raw(
        chain.rpc_ports[proposer3],
        &RpcRequest::new(
            "nft-again",
            "mempool_submit_signed_nft_transaction_finality",
            json!({ "signed_nft_transaction_json": serde_json::to_string(&again).unwrap() }),
        ),
    );
    let refusal = refused
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("a second mint of one serial must be refused: {refused:?}"));
    assert_eq!(refusal.code, "rpc_finality_submit_failed", "{refused:?}");
    assert!(
        refusal.message.contains("nft_serial_already_used")
            || refusal.message.contains("duplicate_nft"),
        "{refused:?}"
    );
    assert_eq!(
        chain.tip(proposer3),
        minted_tip,
        "a refused mint makes no block"
    );
    let info = rpc_call(
        chain.rpc_ports[proposer3],
        &RpcRequest::new("nft-info", "nft_info", json!({ "nft_id": nft_id })),
    )
    .result
    .expect("nft_info");
    assert_eq!(info["found"], true);
    assert_eq!(info["nft"]["owner"], owner.as_str());
    assert_eq!(info["nft"]["metadata_hash"], "ab".repeat(48).as_str());
}
