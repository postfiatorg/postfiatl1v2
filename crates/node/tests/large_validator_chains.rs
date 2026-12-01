//! Release test: a chain of more than ten validators is created and
//! finalizes blocks. Chains above ten validators could not be created until
//! #353 (`validator-10` sorted before `validator-2` in one check and after it
//! in another). This test creates chains of 11, 12, 16 and 25 validators,
//! starts one transport validator process per validator on loopback, and
//! finalizes three transfer blocks on each through the proposer's `rpc-serve`,
//! the way the live chain makes blocks. Every validator must hold the same
//! tip after each block, and the proposers must take turns in the validator
//! set's text order.
//!
//! It starts up to 28 processes, so it is ignored by default:
//!
//! ```text
//! cargo test --locked --release -p postfiat-node --test large_validator_chains -- --ignored --nocapture
//! ```
//!
//! `POSTFIAT_LOCAL_CHAIN_NODE=<binary>` runs a given release candidate;
//! `POSTFIAT_LARGE_CHAIN_SIZES=11,25` and `POSTFIAT_LARGE_CHAIN_BLOCKS=N`
//! narrow or widen the run.

mod local_chain;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use local_chain::{unique_root, LocalChain};

fn sizes() -> Vec<u32> {
    std::env::var("POSTFIAT_LARGE_CHAIN_SIZES")
        .map(|value| {
            value
                .split(',')
                .map(|size| size.trim().parse().expect("POSTFIAT_LARGE_CHAIN_SIZES"))
                .collect()
        })
        .unwrap_or_else(|_| vec![11, 12, 16, 25])
}

fn blocks() -> u64 {
    std::env::var("POSTFIAT_LARGE_CHAIN_BLOCKS")
        .map(|value| value.parse().expect("POSTFIAT_LARGE_CHAIN_BLOCKS"))
        .unwrap_or(3)
}

fn run_chain(count: u32, blocks: u64) {
    let started = Instant::now();
    let root = unique_root(&format!("large-chain-{count}"));
    let mut chain = LocalChain::create(&root, &format!("postfiat-large-chain-{count}"), count);
    let all = (0..count as usize).collect::<Vec<_>>();

    // The validator set in text order: validator-0, validator-1,
    // validator-10, validator-11, ..., validator-2, ...
    let mut text_order = chain.validators.clone();
    text_order.sort();
    let active = local_chain::command_json(&[
        "status",
        "--data-dir",
        &local_chain::path(&chain.data_dir(0)),
    ]);
    assert_eq!(active["validator_count"], count, "{active}");

    // The node's own proposer answer takes turns over the text order:
    // height h is proposed by text_order[h mod n].
    let proposers = (1..=blocks)
        .map(|height| chain.proposer(height))
        .collect::<Vec<_>>();
    for (height, proposer) in (1..=blocks).zip(&proposers) {
        assert_eq!(
            chain.validators[*proposer],
            text_order[(height % u64::from(count)) as usize],
            "proposer of height {height} at {count} validators"
        );
    }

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
        Duration::from_secs(600),
        || ready.iter().all(|file| file.is_file()),
    );
    for proposer in proposers.iter().collect::<BTreeSet<_>>() {
        let args = chain.rpc_args_with_key_file(*proposer);
        chain.spawn(&format!("rpc-{proposer}"), &args, &[]);
    }
    let rpc_ready = proposers
        .iter()
        .map(|index| chain.rpc_ready_file(*index))
        .collect::<Vec<_>>();
    chain.wait_for("the proposers' rpc-serve", Duration::from_secs(300), || {
        rpc_ready.iter().all(|file| file.is_file())
    });
    let ready_after = started.elapsed();

    let quorum = (2 * count as usize) / 3 + 1;
    for height in 1..=blocks {
        let block_started = Instant::now();
        let (finality, tip) = chain.finalize_transfer(&format!("n{count}-h{height}"), 1_000);
        let signers = finality_signers(&finality);
        assert!(
            signers.len() >= quorum,
            "height {height} at {count} validators: {} signers, quorum {quorum}: {signers:?}",
            signers.len()
        );
        assert!(
            signers.iter().all(|signer| text_order.contains(signer)),
            "{signers:?}"
        );
        chain.wait_tips(&all, &tip, Duration::from_secs(300));
        eprintln!(
            "large_chain validators={count} quorum={quorum} height={height} proposer={} signers={} block_ms={} all_validators_at_tip=true",
            chain.validators[proposers[(height - 1) as usize]],
            signers.len(),
            block_started.elapsed().as_millis()
        );
    }
    eprintln!(
        "large_chain validators={count} blocks={blocks} startup_ms={} total_ms={}",
        ready_after.as_millis(),
        started.elapsed().as_millis()
    );
}

/// The validators whose votes the block's certificate carries.
fn finality_signers(finality: &serde_json::Value) -> BTreeSet<String> {
    let mut signers = BTreeSet::new();
    let mut stack = vec![finality];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(serde_json::Value::Array(votes)) = map.get("votes") {
                    for vote in votes {
                        for field in ["validator", "signer", "validator_id"] {
                            if let Some(id) = vote.get(field).and_then(|id| id.as_str()) {
                                signers.insert(id.to_string());
                            }
                        }
                    }
                }
                stack.extend(map.values());
            }
            serde_json::Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    signers
}

#[test]
#[ignore = "release test: starts up to 28 validator processes; run with --ignored"]
fn chains_of_11_12_16_and_25_validators_finalize_blocks() {
    let blocks = blocks();
    for count in sizes() {
        assert!(count > 10, "this test is for chains above ten validators");
        run_chain(count, blocks);
    }
}
