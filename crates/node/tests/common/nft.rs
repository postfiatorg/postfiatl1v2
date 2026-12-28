use crate::local_chain::{rpc_call, rpc_call_raw};
use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen, ml_dsa_65_sign,
    ML_DSA_65_ALGORITHM,
};
use postfiat_execution::nft_transaction_tx_id;
use postfiat_node::DevKeyFile;
use postfiat_rpc_sdk::{RpcRequest, RpcResponse};
use postfiat_types::{
    NftMintOperation, NftTransactionOperation, SignedNftTransaction, UnsignedNftTransaction,
    ADDRESS_NAMESPACE,
};
use serde_json::json;

const METHOD: &str = "mempool_submit_signed_nft_transaction_finality";

pub fn signed_mint(
    issuer: &DevKeyFile,
    port: u16,
    owner: &str,
    collection_id: &str,
    serial: u64,
) -> SignedNftTransaction {
    let operation = NftTransactionOperation::NftMint(NftMintOperation {
        issuer: issuer.address.clone(),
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
                "source": issuer.address,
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
        source: issuer.address.clone(),
        fee: quote["minimum_fee"].as_u64().unwrap(),
        sequence: quote["sequence"].as_u64().unwrap(),
        operation,
    };
    sign(issuer, unsigned)
}

pub fn sign(issuer: &DevKeyFile, unsigned: UnsignedNftTransaction) -> SignedNftTransaction {
    let private_key = hex_to_bytes(&issuer.private_key_hex).expect("issuer key");
    let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
    SignedNftTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: issuer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

pub fn submit(port: u16, signed: &SignedNftTransaction) -> RpcResponse {
    let response = rpc_call_raw(
        port,
        &RpcRequest::new(
            "mint",
            METHOD,
            json!({"signed_nft_transaction_json":serde_json::to_string(signed).unwrap()}),
        ),
    );
    response.validate_protocol().expect("valid RPC envelope");
    response
}

pub fn assert_pending(response: &RpcResponse, signed: &SignedNftTransaction) {
    let tx_id = nft_transaction_tx_id(signed);
    assert!(!response.ok && response.result.is_none(), "{response:?}");
    let error = response.error.as_ref().unwrap();
    assert_eq!(error.code, "rpc_finality_timeout", "{response:?}");
    // Task Node #568 takes the first backtick-delimited ID.
    assert_eq!(error.message.split('`').nth(1), Some(tx_id.as_str()));
    let event = &response.events[0];
    assert_eq!(event.event_type, "rpc_finality_pending");
    assert_eq!(event.subject, tx_id);
    assert!(event.message.contains("receipts"));
}

pub fn assert_rejected(response: &RpcResponse) {
    assert!(!response.ok && response.result.is_none(), "{response:?}");
    assert_eq!(
        response.error.as_ref().unwrap().code,
        "rpc_finality_submit_failed",
        "{response:?}"
    );
    assert!(response
        .events
        .iter()
        .all(|e| e.event_type != "rpc_finality_pending"));
}

pub fn new_issuer() -> DevKeyFile {
    let key = ml_dsa_65_keygen().unwrap();
    DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: address_from_public_key(&key.public_key),
        public_key_hex: bytes_to_hex(&key.public_key),
        private_key_hex: bytes_to_hex(&key.private_key),
    }
}

pub fn submit_concurrently(port: u16, mints: &[SignedNftTransaction; 2]) -> [RpcResponse; 2] {
    let barrier = std::sync::Barrier::new(2);
    let race = |tx: &_| {
        barrier.wait();
        submit(port, tx)
    };
    std::thread::scope(|scope| {
        let one = scope.spawn(|| race(&mints[0]));
        let two = race(&mints[1]);
        [one.join().unwrap(), two]
    })
}
