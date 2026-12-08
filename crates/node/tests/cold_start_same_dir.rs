//! Zero-wait cold starts of a keyed root-key profile: `transport-validator-serve`
//! and `rpc-serve` start on the same data directory at the same moment.
//!
//! - `transport_and_rpc_start_together_on_one_keyed_data_dir` and the
//!   six-validator test guard the lock order of `recover_before_service`
//!   (redb writer lease before `.ordered-commit.lock`). With the order
//!   reversed, one service waited on the other until the writer lease
//!   deadline and exited with `storage_writer_busy` (20 of 20 six-validator
//!   cold starts at 911b06d22). A fresh data directory has no ordered-commit
//!   journal, so these tests do not reach the journal replay.
//! - `pending_ordered_commit_journal_recovers_on_a_zero_wait_start` (debug
//!   builds) starts on a pending ordered-commit journal and guards the same
//!   order in `recover_ordered_commit_journal`.
//! - `certified_block_survives_a_busy_local_apply_at_height_one` (debug
//!   builds) guards the delivery of a certified block whose local apply
//!   failed, and its recovery by catch-up.
#![cfg(all(unix, feature = "new-devnet-accounts"))]

mod local_chain;
mod registrations {
    include!("../../types/test_support/validator_registrations.rs");
}

use local_chain::{free_base_port, node_bin, path, rpc_status};
use postfiat_crypto_provider::{bytes_to_hex, signature::keygen};
use postfiat_types::{root_accounts, Genesis};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const READY_TIMEOUT: Duration = Duration::from_secs(90);

/// One network at a time: parallel tests could pick the same free ports
/// between probing and binding them.
static ONE_NETWORK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Service {
    label: String,
    child: Child,
    ready: PathBuf,
    log: PathBuf,
}

struct Net {
    _one_network: std::sync::MutexGuard<'static, ()>,
    _root: tempfile::TempDir,
    dir: PathBuf,
    genesis: Genesis,
    topology: PathBuf,
    rpc_base: u16,
    count: usize,
    services: Vec<Service>,
}

impl Drop for Net {
    fn drop(&mut self) {
        self.stop();
        if std::thread::panicking() {
            for log in fs::read_dir(self.dir.join("logs"))
                .into_iter()
                .flatten()
                .flatten()
            {
                eprintln!("== {}: {}", log.path().display(), tail(&log.path()));
            }
        }
    }
}

impl Net {
    fn new(count: usize) -> Self {
        let one_network = ONE_NETWORK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().to_path_buf();
        let mut genesis = Genesis::new_with_validator_count("cold-start-same-dir", count as u32);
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
        // Transport ports are `base + 2i`; the read servers take the ports
        // above them. `free_base_port(2 * count)` found 4 * count free ports.
        let base = free_base_port(2 * count as u32);
        let rpc_base = base + 2 * count as u16;
        let topology = dir.join("topology.json");
        postfiat_node::write_topology_from_genesis_file(
            postfiat_node::TopologyFromGenesisFileOptions {
                genesis_file: genesis_file.clone(),
                base_port: base,
                rpc_base_port: Some(rpc_base),
                hosts: Some(vec!["127.0.0.1".into(); count]),
                output_file: topology.clone(),
            },
        )
        .unwrap();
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
        }
        fs::create_dir_all(dir.join("logs")).unwrap();
        Self {
            _one_network: one_network,
            _root: root,
            dir,
            genesis,
            topology,
            rpc_base,
            count,
            services: vec![],
        }
    }

    fn data(&self, i: usize) -> PathBuf {
        self.dir.join(format!("validator-{i}"))
    }

    fn spawn(&mut self, label: String, args: Vec<String>, ready: PathBuf, envs: &[(&str, &str)]) {
        let _ = fs::remove_file(&ready);
        let log = self.dir.join("logs").join(format!("{label}.log"));
        let child = Command::new(node_bin())
            .args(&args)
            .envs(envs.iter().copied())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        self.services.push(Service {
            label,
            child,
            ready,
            log,
        });
    }

    /// Spawns the transport service and the read server of every validator
    /// back to back, without waiting for anything in between.
    fn start(&mut self, boot: usize, validators: &[usize]) {
        for &i in validators {
            let data = self.data(i);
            let ready = data.join("transport.ready");
            let ready_env = path(&ready);
            let args = [
                "transport-validator-serve",
                "--unsafe-devnet-file-signer",
                "--data-dir",
                &path(&data),
                "--key-file",
                &path(&data.join(postfiat_node::VALIDATOR_KEYS_FILE)),
                "--topology",
                &path(&self.topology),
                "--vote-dir",
                &path(&data.join("votes")),
                "--bind-host",
                "127.0.0.1",
                "--max-connections",
                "1000",
                "--timeout-ms",
                "120000",
            ]
            .map(String::from)
            .to_vec();
            self.spawn(
                format!("transport-{i}.boot{boot}"),
                args,
                ready,
                &[
                    ("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1"),
                    ("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", &ready_env),
                ],
            );
            let ready = data.join("rpc.ready.json");
            let args = [
                "rpc-serve",
                "--data-dir",
                &path(&data),
                "--ready-file",
                &path(&ready),
                "--bind-host",
                "127.0.0.1",
                "--port",
                &(self.rpc_base + i as u16).to_string(),
                "--max-requests",
                "1000",
                "--keep-alive",
            ]
            .map(String::from)
            .to_vec();
            self.spawn(format!("rpc-{i}.boot{boot}"), args, ready, &[]);
        }
    }

    /// Every service writes its ready file; none exits first.
    fn wait_ready(&mut self) -> Duration {
        let started = Instant::now();
        loop {
            let mut all = true;
            for service in &mut self.services {
                if service.ready.exists() {
                    continue;
                }
                all = false;
                if let Some(status) = service.child.try_wait().unwrap() {
                    panic!(
                        "{} exited ({status}) before it was ready: {}",
                        service.label,
                        tail(&service.log)
                    );
                }
            }
            if all {
                return started.elapsed();
            }
            assert!(
                started.elapsed() < READY_TIMEOUT,
                "services not ready in {READY_TIMEOUT:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn status_height(&self, i: usize) -> (u64, String) {
        let status = rpc_status(self.rpc_base + i as u16);
        (
            status["block_height"].as_u64().expect("status height"),
            status["block_tip_hash"]
                .as_str()
                .expect("status tip")
                .to_string(),
        )
    }

    fn assert_alive(&mut self) {
        for service in &mut self.services {
            if let Some(status) = service.child.try_wait().unwrap() {
                panic!(
                    "{} exited ({status}): {}",
                    service.label,
                    tail(&service.log)
                );
            }
        }
    }

    fn stop(&mut self) {
        for service in &self.services {
            // SAFETY: plain signal to a child this test spawned.
            unsafe { libc::kill(service.child.id() as i32, libc::SIGTERM) };
        }
        for mut service in self.services.drain(..) {
            let deadline = Instant::now() + Duration::from_secs(15);
            while service.child.try_wait().unwrap().is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = service.child.kill();
            let _ = service.child.wait();
        }
    }

    #[cfg_attr(debug_assertions, allow(dead_code))]
    fn certify(&self, height: u64) {
        let output = self.round(height).output().unwrap();
        assert!(
            output.status.success(),
            "round {height}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["round_ok"], true, "round {height}: {result}");
    }

    /// The certified round for `height` from its view-0 proposer, applied
    /// locally before it is sent, as `rpc-serve` finality and the scripts run it.
    fn round(&self, height: u64) -> Command {
        let domain = postfiat_mempool_dag::MempoolBatchDomain {
            chain_id: self.genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(&self.genesis),
            protocol_version: self.genesis.protocol_version,
            root_accounts: true,
            account_verification_units: self.genesis.account_verification_units,
        };
        let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)
            .unwrap()
            .batch;
        let file = self.dir.join(format!("heartbeat-{height}.json"));
        fs::write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
        let proposer = self.data(height as usize % self.count);
        let mut command = Command::new(node_bin());
        command.args([
            "transport-peer-certified-batch-round",
            "--data-dir",
            &path(&proposer),
            "--key-file",
            &path(&proposer.join(postfiat_node::VALIDATOR_KEYS_FILE)),
            "--require-local-proposer",
            "--local-apply-before-certified-send",
            "--topology",
            &path(&self.topology),
            "--batch-file",
            &path(&file),
            "--artifact-dir",
            &path(&self.dir.join(format!("round-{height}"))),
            "--height",
            &height.to_string(),
            "--timeout-ms",
            "60000",
        ]);
        command
    }

    /// Waits until every validator's read server reports `height` with one
    /// tip hash.
    fn wait_equal_tips(&self, height: u64, timeout: Duration) -> Vec<(u64, String)> {
        let started = Instant::now();
        loop {
            let tips = (0..self.count)
                .map(|i| self.status_height(i))
                .collect::<Vec<_>>();
            if tips.iter().all(|tip| tip == &tips[0] && tip.0 == height)
                || started.elapsed() > timeout
            {
                return tips;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn tail(log: &Path) -> String {
    let text = fs::read_to_string(log).unwrap_or_default();
    text.lines()
        .filter(|line| {
            !line.starts_with("  postfiat-node") && !line.is_empty() && !line.starts_with("INFO")
        })
        .take(3)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// One data directory, three zero-wait starts: both services must become
/// ready and answer `status`.
#[test]
fn transport_and_rpc_start_together_on_one_keyed_data_dir() {
    let mut net = Net::new(3);
    for boot in 1..=3 {
        net.start(boot, &[0]);
        let ready = net.wait_ready();
        assert_eq!(net.status_height(0).0, 0, "boot {boot}");
        net.assert_alive();
        eprintln!("boot {boot}: both services ready after {ready:?}");
        net.stop();
    }
}

/// Six validators and six read servers start at once with no settle wait;
/// the chain certifies heights 1..=3 and every validator holds the same tip.
/// Release builds only: in a debug build its rounds fail with a broken pipe.
#[cfg(not(debug_assertions))]
#[test]
fn six_validators_cold_start_with_zero_wait_reach_height_three() {
    let mut net = Net::new(6);
    net.start(1, &[0, 1, 2, 3, 4, 5]);
    let ready = net.wait_ready();
    eprintln!("twelve services ready after {ready:?}");
    for height in 1..=3 {
        net.certify(height);
    }
    let tips = net.wait_equal_tips(3, Duration::from_secs(90));
    assert!(
        tips.iter().all(|tip| tip == &tips[0] && tip.0 == 3),
        "tips differ: {tips:?}"
    );
    net.assert_alive();
    net.stop();
    let stored = (0..6)
        .map(|i| {
            postfiat_storage::NodeStore::new(net.data(i))
                .read_chain_tip()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert!(stored
        .iter()
        .all(|tip| tip == &stored[0] && tip.height == 3));
}

/// The proposer's local apply of the certified block at height 1 fails with
/// `storage_writer_busy` (debug-build fault hook in the round). The round
/// still delivers the certified block to its peers; after a restart of every
/// service the proposer has taken it back by catch-up and all three
/// validators hold the same tip at height 1.
#[cfg(debug_assertions)]
#[test]
fn certified_block_survives_a_busy_local_apply_at_height_one() {
    let mut net = Net::new(3);
    net.start(1, &[0, 1, 2]);
    net.wait_ready();
    let output = net
        .round(1)
        .env("POSTFIAT_TEST_LOCAL_APPLY_BUSY_AT_HEIGHT", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "the injected fault must fail the round"
    );
    assert!(
        stderr.contains("storage_writer_busy: injected local apply fault at height 1")
            && stderr.contains("certified block 1 delivered to 2 of 2 peers"),
        "{stderr}"
    );
    net.stop();
    net.start(2, &[0, 1, 2]);
    net.wait_ready();
    let tips = net.wait_equal_tips(1, Duration::from_secs(90));
    assert!(
        tips.iter().all(|tip| tip == &tips[0] && tip.0 == 1),
        "height 1 not on every validator after the restart: {tips:?}"
    );
    net.assert_alive();
    net.stop();
}

/// The proposer exits right after writing the ordered-commit journal of
/// height 1 (debug-build hook), so its data directory holds a pending
/// journal. Its transport service and read server then start together with
/// zero wait: both replay paths reach `recover_ordered_commit_journal`, which
/// must take the redb writer lease before `.ordered-commit.lock`. Both become
/// ready, the journal is gone and every validator ends at height 1.
#[cfg(debug_assertions)]
#[test]
fn pending_ordered_commit_journal_recovers_on_a_zero_wait_start() {
    let mut net = Net::new(3);
    net.start(1, &[0, 1, 2]);
    net.wait_ready();
    let output = net
        .round(1)
        .env(
            "POSTFIAT_TEST_EXIT_AFTER_ORDERED_COMMIT_JOURNAL_AT_HEIGHT",
            "1",
        )
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(86),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    net.stop();
    let proposer = 1;
    let journal = net
        .data(proposer)
        .join(postfiat_storage::ORDERED_COMMIT_JOURNAL_FILE);
    assert!(journal.exists(), "no pending journal after the exit");
    net.start(2, &[proposer]);
    let ready = net.wait_ready();
    eprintln!("both services ready on a pending journal after {ready:?}");
    assert!(!journal.exists(), "journal not recovered");
    assert_eq!(net.status_height(proposer).0, 1);
    net.assert_alive();
    net.stop();
    net.start(3, &[0, 1, 2]);
    net.wait_ready();
    let tips = net.wait_equal_tips(1, Duration::from_secs(90));
    assert!(
        tips.iter().all(|tip| tip == &tips[0] && tip.0 == 1),
        "height 1 not on every validator: {tips:?}"
    );
    net.assert_alive();
    net.stop();
}
