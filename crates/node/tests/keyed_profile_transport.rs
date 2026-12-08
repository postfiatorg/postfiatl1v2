#![cfg(all(unix, feature = "new-devnet-accounts"))]

mod local_chain;
mod registrations {
    include!("../../types/test_support/validator_registrations.rs");
}

use local_chain::{command_json, free_base_port, node_bin, path};
use postfiat_crypto_provider::{bytes_to_hex, signature::keygen};
use postfiat_types::{root_accounts, Genesis};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Services(Vec<Child>);

impl Drop for Services {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn resident_profile_round_certifies_and_delivers_on_keyed_stores() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let count = 3;
    let mut genesis = Genesis::new_with_validator_count("keyed-profile-transport", count);
    genesis.root_account_hash = Some(root_accounts::ChainHash::Sha3_384);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.heartbeat_block_activation_height = Some(1);
    let (_, members) = registrations::register(&mut genesis).unwrap();
    let genesis_file = dir.join("genesis.json");
    fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
    let faucet = dir.join("faucet-public.json");
    let public = keygen(root_accounts::ROOT).unwrap().public_key;
    fs::write(
        &faucet,
        serde_json::json!({"public_key_hex": bytes_to_hex(&public)}).to_string(),
    )
    .unwrap();
    let topology = dir.join("topology.json");
    let base = free_base_port(count);
    postfiat_node::write_topology_from_genesis_file(
        postfiat_node::TopologyFromGenesisFileOptions {
            genesis_file: genesis_file.clone(),
            base_port: base,
            rpc_base_port: Some(base + 100),
            hosts: Some(vec!["127.0.0.1".into(); count as usize]),
            output_file: topology.clone(),
        },
    )
    .unwrap();

    let mut services = Services(vec![]);
    for (i, (active, _, link)) in members.into_iter().enumerate() {
        let id = format!("validator-{i}");
        let data = dir.join(&id);
        postfiat_node::init_chain_from_genesis_file(
            postfiat_node::InitFromGenesisFileOptions {
                data_dir: data.clone(),
                node_id: id.clone(),
                genesis_file: genesis_file.clone(),
            },
            postfiat_node::GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
        )
        .unwrap();
        for (file, key) in [
            (postfiat_node::VALIDATOR_KEYS_FILE, active),
            ("validator_link_keys.json", link),
        ] {
            let writer = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(data.join(file))
                .unwrap();
            serde_json::to_writer(
                writer,
                &postfiat_node::ValidatorKeyFile {
                    validators: vec![postfiat_node::ValidatorKeyRecord {
                        node_id: id.clone(),
                        algorithm_id: key.scheme.algorithm_id().into(),
                        public_key_hex: bytes_to_hex(&key.public_key),
                        private_key_hex: bytes_to_hex(&key.private_key),
                    }],
                },
            )
            .unwrap();
        }
        let ready = data.join("ready");
        services.0.push(
            Command::new(node_bin())
                .args([
                    "transport-validator-serve",
                    "--unsafe-devnet-file-signer",
                    "--data-dir",
                    &path(&data),
                    "--key-file",
                    &path(&data.join(postfiat_node::VALIDATOR_KEYS_FILE)),
                    "--topology",
                    &path(&topology),
                    "--vote-dir",
                    &path(&data.join("votes")),
                    "--event-log",
                    &path(&data.join("events.jsonl")),
                    "--bind-host",
                    "127.0.0.1",
                    "--max-connections",
                    "100",
                    "--timeout-ms",
                    "120000",
                ])
                .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
                .env("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", &ready)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let started = Instant::now();
        while !ready.exists() {
            assert!(
                services.0.last_mut().unwrap().try_wait().unwrap().is_none(),
                "{id} exited"
            );
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "{id} readiness"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        root_accounts: true,
        account_verification_units: genesis.account_verification_units,
        fastpay_compact_filings: false,
    };
    let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, 1)
        .unwrap()
        .batch;
    let file = dir.join("heartbeat.json");
    fs::write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let proposer = dir.join("validator-1");
    let result = command_json(&[
        "transport-peer-certified-batch-round",
        "--data-dir",
        &path(&proposer),
        "--key-file",
        &path(&proposer.join(postfiat_node::VALIDATOR_KEYS_FILE)),
        "--require-local-proposer",
        "--local-apply-before-certified-send",
        "--topology",
        &path(&topology),
        "--batch-file",
        &path(&file),
        "--artifact-dir",
        &path(&dir.join("round")),
        "--height",
        "1",
        "--timeout-ms",
        "60000",
    ]);
    assert_eq!(result["round_ok"], true);
    let tip = postfiat_storage::NodeStore::new(&proposer)
        .read_chain_tip()
        .unwrap();
    assert_eq!(tip.height, 1);
    for i in 0..count {
        let data = dir.join(format!("validator-{i}"));
        if data != proposer {
            let events: Vec<serde_json::Value> = fs::read_to_string(data.join("events.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let voted_in_session = events.iter().any(|hello| {
                hello["kind"] == "postfiat-validator-session-mlkem1024-v1"
                    && hello["outcome"] == "accepted"
                    && events.iter().any(|vote| {
                        vote["connection_index"] == hello["connection_index"]
                            && vote["kind"] == "block_vote_request"
                            && vote["outcome"] == "accepted"
                    })
            });
            assert!(
                voted_in_session,
                "validator-{i} did not vote on an authenticated session"
            );
        }
        assert_eq!(
            postfiat_storage::NodeStore::new(data)
                .read_chain_tip()
                .unwrap(),
            tip
        );
    }
}
