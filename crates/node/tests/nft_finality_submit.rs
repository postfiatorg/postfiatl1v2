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
#[path = "common/nft.rs"]
mod nft;

use std::time::Duration;

use local_chain::{rpc_call, rpc_call_raw, unique_root, LocalChain};
use nft::{assert_pending, assert_rejected, sign, signed_mint, submit};
use postfiat_execution::nft_transaction_tx_id;
use postfiat_rpc_sdk::{receipts_request, RpcRequest};
use serde_json::{json, Value};

const VALIDATORS: u32 = 4;
const ALL: [usize; 4] = [0, 1, 2, 3];

fn start_chain() -> LocalChain {
    let root = unique_root("nft-finality");
    let mut chain = LocalChain::create(&root, "postfiat-nft-finality-rpc", VALIDATORS);
    for index in &ALL {
        chain.place_key_in_data_dir(*index);
        let args = chain.transport_args_with_key_file(*index);
        let envs = chain.transport_env(*index);
        chain.spawn(&format!("transport-{index}"), &args, &envs);
    }
    let ready = ALL
        .iter()
        .map(|index| chain.transport_ready_file(*index))
        .collect::<Vec<_>>();
    chain.wait_for(
        "every transport validator",
        Duration::from_secs(300),
        || ready.iter().all(|file| file.is_file()),
    );
    for index in &ALL {
        let args = chain.rpc_args_with_key_file(*index);
        assert!(args
            .iter()
            .any(|arg| arg == "--allow-mempool-submit-finality"));
        assert!(!args.iter().any(|arg| arg == "--allow-mempool-submit"));
        chain.spawn(&format!("rpc-{index}"), &args, &[]);
    }
    let rpc_ready = ALL
        .iter()
        .map(|index| chain.rpc_ready_file(*index))
        .collect::<Vec<_>>();
    chain.wait_for("every rpc-serve", Duration::from_secs(300), || {
        rpc_ready.iter().all(|file| file.is_file())
    });

    chain
}

#[test]
fn nft_mint_is_finalized_by_the_proposers_rpc_serve() {
    let chain = start_chain();
    // Height 1: a transfer creates the account that will own the NFT. The chain
    // mints only to an account that exists.
    let owner = format!("pf{}", "1".repeat(40));
    let (_, tip) = chain.finalize_transfer("create-owner", 1_000);
    chain.wait_tips(&ALL, &tip, Duration::from_secs(120));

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
    let signed = signed_mint(&chain.faucet, port, &owner, collection_id, serial);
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
    assert_eq!(result["report_status"], "written");
    assert!(std::path::Path::new(result["round_report_file"].as_str().unwrap()).is_file());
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
    chain.wait_tips(&ALL, &minted_tip, Duration::from_secs(120));

    let nft_id = postfiat_types::nft_id(
        &chain.chain_id,
        &chain.faucet.address,
        collection_id,
        serial,
    )
    .unwrap();
    for index in &ALL {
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
        &chain.faucet,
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

fn receipts(port: u16, tx_id: &str) -> Value {
    rpc_call(port, &receipts_request("receipts", Some(tx_id), Some(2)))
        .result
        .unwrap()
}

#[test]
fn queued_predecessor_commits_and_only_the_requested_id_is_pending() {
    let chain = start_chain();
    let (_, tip) = chain.finalize_transfer("create-owner", 1_000);
    chain.wait_tips(&ALL, &tip, Duration::from_secs(120));
    let proposer = chain.proposer(2);
    let port = chain.rpc_ports[proposer];
    let owner = format!("pf{}", "1".repeat(40));
    let first = signed_mint(&chain.faucet, port, &owner, "QUEUE", 1);
    let second = signed_mint(&chain.faucet, port, &owner, "QUEUE", 2);
    let entry = postfiat_node::submit_signed_nft_transaction_json_to_mempool(
        postfiat_node::SignedNftTransactionJsonSubmitOptions {
            data_dir: chain.data_dir(proposer),
            signed_nft_transaction_json: serde_json::to_string(&first).unwrap(),
        },
    )
    .unwrap();

    // Occupied sequence, different ID. This candidate was never admitted.
    assert_rejected(&submit(port, &second));
    assert_eq!(chain.tip(proposer), tip);
    let mut unsigned = second.unsigned;
    unsigned.sequence = first.unsigned.sequence + 1;
    let requested = sign(&chain.faucet, unsigned);
    let tx_id = nft_transaction_tx_id(&requested);
    assert_pending(&submit(port, &requested), &requested);
    let committed = chain.tip(proposer);
    assert_eq!(committed.0, 2);
    chain.wait_tips(&ALL, &committed, Duration::from_secs(120));
    for index in ALL {
        let port = chain.rpc_ports[index];
        assert_eq!(receipts(port, &entry.tx_id)[0]["accepted"], true);
        assert_eq!(receipts(port, &tx_id), json!([]));
    }
    assert_pending(&submit(port, &requested), &requested);
    let pool = postfiat_storage::NodeStore::new(chain.data_dir(proposer))
        .read_mempool()
        .unwrap();
    assert_eq!(pool.pending_nft_transactions.len(), 1);
    assert_eq!(pool.pending_nft_transactions[0].tx_id, tx_id);
    assert_eq!(chain.tip(proposer), committed);
}

#[test]
fn invalid_signature_is_rejected_without_admission() {
    let chain = start_chain();
    let proposer = chain.proposer(1);
    let port = chain.rpc_ports[proposer];
    let mut signed = signed_mint(&chain.faucet, port, &chain.faucet.address, "INVALID", 1);
    signed.signature_hex = "00".repeat(signed.signature_hex.len() / 2);
    let response = submit(port, &signed);
    assert_rejected(&response);
    assert!(response.error.unwrap().message.contains("signature"));
    assert_eq!(chain.tip(proposer).0, 0);
    assert!(postfiat_storage::NodeStore::new(chain.data_dir(proposer))
        .read_mempool()
        .unwrap()
        .is_empty());
}

#[test]
fn report_write_failure_preserves_the_receipt_and_exact_replay_is_idempotent() {
    let chain = start_chain();
    let proposer = chain.proposer(1);
    let port = chain.rpc_ports[proposer];
    let signed = signed_mint(&chain.faucet, port, &chain.faucet.address, "WRITE", 1);
    let tx_id = nft_transaction_tx_id(&signed);
    // Quote is connection 1, submit is 2. Obstruct only the post-commit file,
    // leaving the directory available for batch and consensus artifacts.
    let path = chain
        .data_dir(proposer)
        .join("finality-artifacts/rpc-finality-2-mint/rpc-finality-round.json");
    std::fs::create_dir_all(&path).unwrap();
    let response = submit(port, &signed);
    assert!(response.ok, "{:?}", response.error);
    let result = response.result.unwrap();
    assert_eq!(result["report_status"], "write_failed");
    assert_eq!(result["round_report_file"], path.to_str().unwrap());
    assert_eq!(result["idempotent_replay"], false);
    assert_eq!(result["tx_id"], tx_id);
    assert_eq!(result["finality"]["confirmed"], true);
    let receipt = &result["finality"]["receipt"];
    assert_eq!(receipt["accepted"], true);
    assert_eq!(receipt["tx_id"], tx_id);
    let committed = chain.tip(proposer);
    assert_eq!(committed.0, 1);
    chain.wait_tips(&ALL, &committed, Duration::from_secs(120));
    for index in ALL {
        assert_eq!(receipts(chain.rpc_ports[index], &tx_id), json!([receipt]));
    }
    for index in [proposer, chain.proposer(2)] {
        let replay = submit(chain.rpc_ports[index], &signed)
            .result
            .expect("committed replay");
        assert_eq!(replay["idempotent_replay"], true);
        assert_eq!(replay["report_status"], "not_applicable");
        assert_eq!(replay["tx_id"], tx_id);
        assert_eq!(replay["finality"]["receipt"], *receipt);
        assert_eq!(
            replay["finality"]["block"]["header"]["block_hash"],
            committed.1
        );
        assert_eq!(chain.tip(index), committed);
    }
}

#[test]
fn concurrent_unrelated_issuers_never_receive_each_others_receipt() {
    let chain = start_chain();
    let other = nft::new_issuer();
    let (_, tip) = chain.finalize_transfer_to("fund", 1_000_000, other.address.clone());
    chain.wait_tips(&ALL, &tip, Duration::from_secs(120));
    let port = chain.rpc_ports[chain.proposer(2)];
    let mints =
        [&chain.faucet, &other].map(|issuer| signed_mint(issuer, port, &other.address, "RACE", 1));
    let replies = nft::submit_concurrently(port, &mints);
    assert_eq!(replies.iter().filter(|reply| reply.ok).count(), 1);
    let tip = chain.tip(chain.proposer(2));
    assert_eq!(tip.0, 2);
    chain.wait_tips(&ALL, &tip, Duration::from_secs(120));
    for (mint, reply) in mints.iter().zip(replies) {
        let id = nft_transaction_tx_id(mint);
        let result = if let Some(error) = reply.error {
            // Standalone RPC serializes mutations. Only an unadmitted caller
            // can retry at the next proposer.
            assert!(
                matches!(
                    error.code.as_str(),
                    "rpc_mempool_mutation_busy" | "rpc_finality_wrong_proposer"
                ),
                "{error:?}"
            );
            assert_eq!(receipts(port, &id), json!([]));
            submit(chain.rpc_ports[chain.proposer(3)], mint)
                .result
                .expect("second issuer")
        } else {
            reply.result.unwrap()
        };
        assert_eq!(result["tx_id"], id);
        assert_eq!(result["finality"]["receipt"]["tx_id"], id);
        assert_eq!(result["finality"]["receipt"]["accepted"], true);
    }
}
