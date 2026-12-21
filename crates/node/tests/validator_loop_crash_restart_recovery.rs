#![cfg(target_os = "linux")]
//! Real-process validator-loop crash-and-restart recovery verification.
//!
//! Spawns real `postfiat-node` OS processes (`validator-signer-serve`,
//! `transport-validator-node`, and `rpc-serve`) on isolated temporary roots with
//! free loopback ports below the kernel's ephemeral range, exercising deterministic `SIGKILL`
//! cutpoints across all eight fault families (`C1`–`C8`, including `C6b-history`
//! physical JSONL history recovery, `C3` locked-block reproposal, `C5`
//! `lanes.wal` torn-line resilience, `C7` fault-budget & quorum-loss recovery,
//! and `C8` post-poison fail-closed refusal + queued-waiter race + corruption
//! controls), followed by offline `verify-blocks` and `verify-state` parity.

mod local_chain;
#[path = "common/nft.rs"]
mod nft;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use local_chain::{node_bin, path, rpc_call, signer_safe_temp_dir};
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, ml_dsa_65_sign, ML_DSA_65_ALGORITHM};
use postfiat_node::{
    describe_validator_signer, faucet_key_from_file, DevKeyFile, SocketSigner, ValidatorSigner,
    VALIDATOR_KEYS_FILE,
};
use postfiat_ordering_fast::{
    consensus_v2_vote_signing_bytes, leader_for_view, CONSENSUS_V2_VOTE_CONTEXT,
};
use postfiat_rpc_sdk::{decode_transfer_fee_quote_summary, transfer_fee_quote_request, RpcRequest};
use postfiat_storage::{
    NodeStore, BATCH_ARCHIVE_APPEND_FILE, BLOCKS_APPEND_FILE, ORDERED_BATCHES_APPEND_FILE,
    RECEIPTS_APPEND_FILE,
};
use postfiat_types::{
    ConsensusV2BlockRef, ConsensusV2Domain, ConsensusV2Phase, ConsensusV2Round,
    ConsensusV2Signature, ConsensusV2Vote, FastPayOrderRecoveryV1, OwnedCertificateDomain,
    OwnedObjectRef, OwnedOutputSpec, OwnedTransferOrderV3, SignedTransfer, UnsignedTransfer,
    ADDRESS_NAMESPACE, CONSENSUS_V2_DOMAIN_SCHEMA, CONSENSUS_V2_VOTE_SCHEMA,
    FASTPAY_ORDER_RECOVERY_SCHEMA_V1, OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3,
    TRANSFER_TRANSACTION_KIND,
};
use serde_json::{json, Value};

const VALIDATORS: usize = 4;
const WAIT_TIMEOUT: Duration = Duration::from_secs(60);

static ROOT_SEQ: AtomicU64 = AtomicU64::new(0);
// Hold the lock across every phase, including cluster restarts and signer-only
// recovery, so the real processes don't compete for CPU on small CI runners.
static CRASH_RECOVERY_TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_crash_recovery_test() -> std::sync::MutexGuard<'static, ()> {
    CRASH_RECOVERY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn short_unique_root(tag: &str) -> PathBuf {
    let seq = ROOT_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
        % 1_000_000;
    signer_safe_temp_dir().join(format!("pf-{tag}-{}-{seq}-{nanos}", std::process::id()))
}

fn run_cli_json(args: &[&str]) -> Value {
    let output = Command::new(node_bin())
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run postfiat-node {args:?}: {e}"));
    assert!(
        output.status.success(),
        "postfiat-node {args:?} failed ({}):\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "parse JSON from postfiat-node {args:?}: {e}\nstdout: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create copied dir");
    for entry in fs::read_dir(src).expect("read copied dir") {
        let entry = entry.expect("entry");
        let target = dst.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

struct ManagedProc {
    child: Child,
    stderr: PathBuf,
}

impl ManagedProc {
    fn pid(&self) -> u32 {
        self.child.id()
    }
}

struct CrashCluster {
    root: PathBuf,
    barrier_dir: PathBuf,
    chain_id: String,
    genesis_hash: String,
    validators: Vec<String>,
    topology: PathBuf,
    p2p_ports: Vec<u16>,
    rpc_ports: Vec<u16>,
    faucet: DevKeyFile,
    unsafe_devnet_json_storage: bool,
    view_timeout_ms: u64,
    signers: BTreeMap<usize, ManagedProc>,
    nodes: BTreeMap<usize, ManagedProc>,
    rpcs: BTreeMap<usize, ManagedProc>,
    next_transfer_seq: u64,
    /// Start `rpc-serve` as the live chain does: `--allow-mempool-submit-finality`
    /// without `--allow-mempool-submit`.
    rpc_finality_only: bool,
    keep: bool,
}

impl Drop for CrashCluster {
    fn drop(&mut self) {
        for map in [&mut self.nodes, &mut self.rpcs, &mut self.signers] {
            for (_, mut proc) in std::mem::take(map) {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
        }
        if self.keep || std::thread::panicking() {
            eprintln!("kept crash cluster root at {}", self.root.display());
        } else {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

impl CrashCluster {
    fn create(
        tag: &str,
        chain_id: &str,
        storage_activation_height: u64,
        view_timeout_ms: u64,
    ) -> Self {
        let root = short_unique_root(tag);
        fs::create_dir_all(&root).expect("create root");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("chmod root");
        let barrier_dir = root.join("barriers");
        fs::create_dir_all(&barrier_dir).expect("create barriers");
        let logs_dir = root.join("logs");
        fs::create_dir_all(&logs_dir).expect("create logs");

        let seed = root.join("seed");
        let faucet_key_path = root.join("faucet_key.json");
        let storage_act = storage_activation_height.to_string();
        let init_out = run_cli_json(&[
            "init-consensus-v2",
            "--data-dir",
            &path(&seed),
            "--chain-id",
            chain_id,
            "--node-id",
            "validator-0",
            "--validators",
            &VALIDATORS.to_string(),
            "--activation-height",
            "1",
            "--storage-activation-height",
            &storage_act,
            "--faucet-key-output",
            &path(&faucet_key_path),
        ]);
        let genesis_hash = init_out["genesis_hash"]
            .as_str()
            .expect("genesis_hash")
            .to_string();
        let faucet = faucet_key_from_file(&faucet_key_path).expect("faucet key");

        let keys_json: Value =
            serde_json::from_slice(&fs::read(seed.join(VALIDATOR_KEYS_FILE)).expect("keys"))
                .expect("keys json");
        let key_dir = root.join("keys");
        fs::create_dir_all(&key_dir).expect("key dir");
        fs::set_permissions(&key_dir, fs::Permissions::from_mode(0o700)).expect("chmod keys");

        let validators: Vec<String> = (0..VALIDATORS).map(|i| format!("validator-{i}")).collect();
        for validator in &validators {
            let record = keys_json["validators"]
                .as_array()
                .expect("validators array")
                .iter()
                .find(|r| r["node_id"] == validator.as_str())
                .expect("validator key record")
                .clone();
            let file = key_dir.join(format!("{validator}.json"));
            fs::write(
                &file,
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&json!({ "validators": [record] })).unwrap()
                ),
            )
            .expect("write validator key");
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("chmod key");
        }

        for validator in &validators {
            let data_dir = root.join(validator);
            copy_dir_recursive(&seed, &data_dir);
            fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE)).expect("remove shared keys");
            let store = NodeStore::new(&data_dir);
            let mut state = store.read_node_state().expect("node state");
            state.node_id = validator.clone();
            store.write_node_state(&state).expect("write node state");
            for sub in ["readiness", "finality-artifacts", "vote-dir"] {
                fs::create_dir_all(data_dir.join(sub)).expect("subdir");
            }
        }
        fs::remove_dir_all(&seed).expect("remove seed");

        let signer_root = root.join("sgn");
        fs::create_dir_all(&signer_root).expect("signer root");
        fs::set_permissions(&signer_root, fs::Permissions::from_mode(0o700))
            .expect("chmod signer root");
        for i in 0..VALIDATORS {
            let dir = signer_root.join(format!("v{i}"));
            fs::create_dir_all(&dir).expect("signer parent");
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("chmod signer");
        }

        let base_port = local_chain::free_base_port(VALIDATORS as u32);
        let topology = root.join("topology.json");
        let topo_out = run_cli_json(&[
            "topology-consensus-v2",
            "--chain-id",
            chain_id,
            "--validators",
            &VALIDATORS.to_string(),
            "--base-port",
            &base_port.to_string(),
            "--activation-height",
            "1",
            "--storage-activation-height",
            &storage_act,
            "--output",
            &path(&topology),
        ]);
        assert_eq!(topo_out["genesis_hash"], genesis_hash.as_str());
        let peers = topo_out["peers"].as_array().expect("peers");
        let mut p2p_ports = Vec::with_capacity(VALIDATORS);
        let mut rpc_ports = Vec::with_capacity(VALIDATORS);
        for validator in &validators {
            let peer = peers
                .iter()
                .find(|p| p["node_id"] == validator.as_str())
                .expect("peer");
            p2p_ports.push(u16::try_from(peer["p2p_port"].as_u64().unwrap()).unwrap());
            rpc_ports.push(u16::try_from(peer["rpc_port"].as_u64().unwrap()).unwrap());
        }

        Self {
            root,
            barrier_dir,
            chain_id: chain_id.to_string(),
            genesis_hash,
            validators,
            topology,
            p2p_ports,
            rpc_ports,
            faucet,
            unsafe_devnet_json_storage: storage_activation_height > 1,
            view_timeout_ms,
            signers: BTreeMap::new(),
            nodes: BTreeMap::new(),
            rpcs: BTreeMap::new(),
            next_transfer_seq: 1,
            rpc_finality_only: false,
            keep: std::env::var_os("POSTFIAT_KEEP_CRASH_CLUSTER").is_some(),
        }
    }

    fn data_dir(&self, index: usize) -> PathBuf {
        self.root.join(&self.validators[index])
    }

    fn key_file(&self, index: usize) -> PathBuf {
        self.root
            .join("keys")
            .join(format!("{}.json", self.validators[index]))
    }

    fn signer_guard_dir(&self, index: usize) -> PathBuf {
        self.root.join("sgn").join(format!("v{index}")).join("g")
    }

    fn signer_socket(&self, index: usize) -> PathBuf {
        self.root
            .join("sgn")
            .join(format!("v{index}"))
            .join("s.sock")
    }

    fn transport_ready_file(&self, index: usize) -> PathBuf {
        self.data_dir(index)
            .join("readiness/transport-validator.ready.json")
    }

    fn rpc_ready_file(&self, index: usize) -> PathBuf {
        self.data_dir(index).join("readiness/rpc.ready.json")
    }

    fn loop_heartbeat_file(&self, index: usize) -> PathBuf {
        self.data_dir(index).join("validator-loop/heartbeat.json")
    }

    fn loop_events_file(&self, index: usize) -> PathBuf {
        self.data_dir(index).join("validator-loop/events.jsonl")
    }

    fn leader(&self, height: u64, view: u64) -> usize {
        let id = leader_for_view(&self.validators, height, view).expect("leader");
        self.validators.iter().position(|v| v == &id).unwrap()
    }

    fn non_leader(&self, height: u64, view: u64) -> usize {
        let leader = self.leader(height, view);
        (0..VALIDATORS).find(|&i| i != leader).unwrap()
    }

    fn spawn_proc(
        &self,
        log_name: &str,
        args: &[String],
        extra_env: &[(&str, &str)],
    ) -> ManagedProc {
        let stderr = self.root.join("logs").join(format!("{log_name}.stderr"));
        let mut cmd = Command::new(node_bin());
        cmd.args(args)
            .env("POSTFIAT_CRASH_BARRIER_DIR", &self.barrier_dir)
            .env("POSTFIAT_VALIDATOR_LOOP_QUIET", "1")
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).expect("create stderr"));
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let child = cmd
            .spawn()
            .unwrap_or_else(|e| panic!("spawn {log_name}: {e}"));
        ManagedProc { child, stderr }
    }

    fn start_signer(&mut self, index: usize, initialize: bool, extra_env: &[(&str, &str)]) {
        // SAFETY: geteuid has no preconditions.
        let euid = unsafe { libc::geteuid() };
        let mut args = vec![
            "validator-signer-serve".to_string(),
            "--key-file".to_string(),
            path(&self.key_file(index)),
            "--state-dir".to_string(),
            path(&self.signer_guard_dir(index)),
            "--chain-id".to_string(),
            self.chain_id.clone(),
            "--genesis-hash".to_string(),
            self.genesis_hash.clone(),
            "--socket".to_string(),
            path(&self.signer_socket(index)),
            "--allow-peer-uid".to_string(),
            euid.to_string(),
        ];
        if initialize {
            args.push("--initialize-state".to_string());
        }
        let proc = self.spawn_proc(
            &format!(
                "signer-{index}-{}",
                ROOT_SEQ.fetch_add(1, Ordering::Relaxed)
            ),
            &args,
            extra_env,
        );
        self.signers.insert(index, proc);
        let sock = self.signer_socket(index);
        let deadline = Instant::now() + WAIT_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self
                .signers
                .get_mut(&index)
                .unwrap()
                .child
                .try_wait()
                .unwrap()
            {
                let log = fs::read_to_string(&self.signers[&index].stderr).unwrap_or_default();
                panic!("signer-{index} exited early ({status}):\n{log}");
            }
            if let Ok((desc, _)) = describe_validator_signer(&sock, Duration::from_millis(200)) {
                if desc.durable_double_sign_protection {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("signer-{index} did not become ready");
    }

    fn spawn_node_only(&mut self, index: usize, extra_env: &[(&str, &str)]) -> u32 {
        let data_dir = self.data_dir(index);
        let ready = self.transport_ready_file(index);
        let _ = fs::remove_file(&ready);
        let ready_str = path(&ready);
        let mut args = vec![
            "transport-validator-node".to_string(),
            "--data-dir".to_string(),
            path(&data_dir),
            "--topology".to_string(),
            path(&self.topology),
            "--vote-dir".to_string(),
            path(&data_dir.join("vote-dir")),
            "--finality-signer-socket".to_string(),
            path(&self.signer_socket(index)),
            "--bind-host".to_string(),
            "127.0.0.1".to_string(),
            "--view-timeout-ms".to_string(),
            self.view_timeout_ms.to_string(),
            "--max-view-timeout-ms".to_string(),
            (self.view_timeout_ms * 8).to_string(),
            "--round-timeout-ms".to_string(),
            "5000".to_string(),
            "--send-retries".to_string(),
            "1".to_string(),
            "--poll-ms".to_string(),
            "40".to_string(),
            "--heartbeat-ms".to_string(),
            "15000".to_string(),
            "--event-log".to_string(),
            path(
                &self
                    .root
                    .join(format!("logs/transport-{index}.events.ndjson")),
            ),
        ];
        if self.unsafe_devnet_json_storage {
            args.push("--unsafe-devnet-json-storage".to_string());
        }
        let mut envs: Vec<(&str, &str)> = vec![
            ("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1"),
            ("POSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER", "1"),
            (
                "POSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER",
                "1",
            ),
            ("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", &ready_str),
        ];
        envs.extend_from_slice(extra_env);
        let proc = self.spawn_proc(
            &format!("node-{index}-{}", ROOT_SEQ.fetch_add(1, Ordering::Relaxed)),
            &args,
            &envs,
        );
        let expected_pid = proc.pid();
        self.nodes.insert(index, proc);
        expected_pid
    }

    fn wait_nodes_ready(&mut self, expected: &[(usize, u32)]) {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        while Instant::now() < deadline {
            let mut all_ready = true;
            for &(index, expected_pid) in expected {
                if let Some(status) = self
                    .nodes
                    .get_mut(&index)
                    .unwrap()
                    .child
                    .try_wait()
                    .unwrap()
                {
                    let log = fs::read_to_string(&self.nodes[&index].stderr).unwrap_or_default();
                    panic!("node-{index} exited early ({status}):\n{log}");
                }
                let hb_path = self.loop_heartbeat_file(index);
                let ready_path = self.transport_ready_file(index);
                let hb_matches = fs::read(&hb_path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .and_then(|v| v["pid"].as_u64())
                    == Some(u64::from(expected_pid));
                if !(hb_matches
                    && ready_path.is_file()
                    && TcpStream::connect(("127.0.0.1", self.p2p_ports[index])).is_ok())
                {
                    all_ready = false;
                }
            }
            if all_ready {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("nodes {expected:?} did not become ready within {WAIT_TIMEOUT:?}");
    }

    fn start_node(&mut self, index: usize, extra_env: &[(&str, &str)]) {
        let pid = self.spawn_node_only(index, extra_env);
        self.wait_nodes_ready(&[(index, pid)]);
    }

    fn start_rpc(&mut self, index: usize) {
        self.start_rpc_with_env(index, &[]);
    }

    fn start_rpc_with_env(&mut self, index: usize, env: &[(&str, &str)]) {
        let ready = self.rpc_ready_file(index);
        let _ = fs::remove_file(&ready);
        let data_dir = self.data_dir(index);
        let mut args = vec![
            "rpc-serve".to_string(),
            "--data-dir".to_string(),
            path(&data_dir),
            "--spool-dir".to_string(),
            path(&data_dir.join("runtime/rpc-spool")),
            "--ready-file".to_string(),
            path(&ready),
            "--bind-host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            self.rpc_ports[index].to_string(),
            "--finality-topology".to_string(),
            path(&self.topology),
            "--finality-signer-socket".to_string(),
            path(&self.signer_socket(index)),
            "--allow-mempool-submit-finality".to_string(),
            "--max-requests".to_string(),
            "100000".to_string(),
            "--max-mempool-submit-per-peer".to_string(),
            "10000".to_string(),
            "--max-mempool-submit-total".to_string(),
            "10000".to_string(),
            "--timeout-ms".to_string(),
            "60000".to_string(),
            "--child-timeout-ms".to_string(),
            "60000".to_string(),
        ];
        if !self.rpc_finality_only {
            args.push("--allow-mempool-submit".to_string());
        }
        if self.unsafe_devnet_json_storage {
            args.push("--unsafe-devnet-json-storage".to_string());
        }
        let proc = self.spawn_proc(
            &format!("rpc-{index}-{}", ROOT_SEQ.fetch_add(1, Ordering::Relaxed)),
            &args,
            env,
        );
        self.rpcs.insert(index, proc);
        let deadline = Instant::now() + WAIT_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.rpcs.get_mut(&index).unwrap().child.try_wait().unwrap() {
                let log = fs::read_to_string(&self.rpcs[&index].stderr).unwrap_or_default();
                panic!("rpc-{index} exited early ({status}):\n{log}");
            }
            if ready.is_file() {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("rpc-{index} did not become ready");
    }

    fn start_all(&mut self) {
        for i in 0..VALIDATORS {
            self.start_signer(i, true, &[]);
        }
        let spawned: Vec<(usize, u32)> = (0..VALIDATORS)
            .map(|i| (i, self.spawn_node_only(i, &[])))
            .collect();
        self.wait_nodes_ready(&spawned);
        for i in 0..VALIDATORS {
            self.start_rpc(i);
        }
    }

    fn stop_node_sigterm(&mut self, index: usize) {
        if let Some(mut proc) = self.nodes.remove(&index) {
            // SAFETY: sending SIGTERM to our own managed child PID.
            unsafe {
                libc::kill(proc.pid() as libc::pid_t, libc::SIGTERM);
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                if proc.child.try_wait().unwrap().is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
    }

    fn kill_node_sigkill(&mut self, index: usize) -> ExitStatus {
        let mut proc = self.nodes.remove(&index).expect("running node");
        proc.child.kill().expect("sigkill node");
        proc.child.wait().expect("wait node")
    }

    fn kill_signer_sigkill(&mut self, index: usize) -> ExitStatus {
        let mut proc = self.signers.remove(&index).expect("running signer");
        proc.child.kill().expect("sigkill signer");
        proc.child.wait().expect("wait signer")
    }

    fn stop_rpc(&mut self, index: usize) {
        if let Some(mut proc) = self.rpcs.remove(&index) {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
    }

    fn stop_all_cleanly(&mut self) {
        for i in 0..VALIDATORS {
            self.stop_node_sigterm(i);
        }
        for i in 0..VALIDATORS {
            self.stop_rpc(i);
        }
        for i in 0..VALIDATORS {
            if let Some(mut proc) = self.signers.remove(&i) {
                unsafe {
                    libc::kill(proc.pid() as libc::pid_t, libc::SIGTERM);
                }
                let deadline = Instant::now() + Duration::from_secs(10);
                while Instant::now() < deadline {
                    if proc.child.try_wait().unwrap().is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
        }
    }

    fn wait_node_sigkill(&mut self, index: usize, cutpoint_id: &str, timeout: Duration) -> Value {
        let deadline = Instant::now() + timeout;
        let marker = self
            .data_dir(index)
            .join(format!(".crash-fired-{cutpoint_id}"));
        while Instant::now() < deadline {
            if let Some(status) = self
                .nodes
                .get_mut(&index)
                .expect("node tracked")
                .child
                .try_wait()
                .unwrap()
            {
                let proc = self.nodes.remove(&index).unwrap();
                let log = fs::read_to_string(&proc.stderr).unwrap_or_default();
                assert_eq!(
                    status.signal(),
                    Some(libc::SIGKILL),
                    "expected SIGKILL on node-{index} for {cutpoint_id}, got {status}:\n{log}"
                );
                assert!(
                    marker.is_file(),
                    "missing crash marker {} after SIGKILL on node-{index}",
                    marker.display()
                );
                let json: Value =
                    serde_json::from_slice(&fs::read(&marker).expect("read marker")).unwrap();
                return json;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("node-{index} did not hit SIGKILL cutpoint {cutpoint_id} within {timeout:?}");
    }

    fn wait_signer_sigkill(&mut self, index: usize, cutpoint_id: &str, timeout: Duration) -> Value {
        let deadline = Instant::now() + timeout;
        let marker = self
            .signer_guard_dir(index)
            .join(format!(".crash-fired-{cutpoint_id}"));
        while Instant::now() < deadline {
            if let Some(status) = self
                .signers
                .get_mut(&index)
                .expect("signer tracked")
                .child
                .try_wait()
                .unwrap()
            {
                let proc = self.signers.remove(&index).unwrap();
                let log = fs::read_to_string(&proc.stderr).unwrap_or_default();
                assert_eq!(
                    status.signal(),
                    Some(libc::SIGKILL),
                    "expected SIGKILL on signer-{index} for {cutpoint_id}, got {status}:\n{log}"
                );
                assert!(
                    marker.is_file(),
                    "missing crash marker {} after SIGKILL on signer-{index}",
                    marker.display()
                );
                let json: Value =
                    serde_json::from_slice(&fs::read(&marker).expect("read marker")).unwrap();
                return json;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("signer-{index} did not hit SIGKILL cutpoint {cutpoint_id} within {timeout:?}");
    }

    fn clear_marker_node(&self, index: usize, cutpoint_id: &str) {
        let _ = fs::remove_file(
            self.data_dir(index)
                .join(format!(".crash-fired-{cutpoint_id}")),
        );
    }

    fn clear_marker_signer(&self, index: usize, cutpoint_id: &str) {
        let _ = fs::remove_file(
            self.signer_guard_dir(index)
                .join(format!(".crash-fired-{cutpoint_id}")),
        );
    }

    fn hold_barrier(&self, key: &str) {
        let _ = fs::remove_file(self.barrier_dir.join(format!("release-{key}")));
        let _ = fs::remove_file(self.barrier_dir.join(format!("drop-{key}")));
        fs::write(self.barrier_dir.join(format!("hold-{key}")), b"1").expect("hold barrier");
    }

    fn drop_barrier(&self, key: &str) {
        let _ = fs::remove_file(self.barrier_dir.join(format!("release-{key}")));
        let _ = fs::remove_file(self.barrier_dir.join(format!("hold-{key}")));
        fs::write(self.barrier_dir.join(format!("drop-{key}")), b"1").expect("drop barrier");
    }

    fn release_barrier(&self, key: &str) {
        fs::write(self.barrier_dir.join(format!("release-{key}")), b"1").expect("release barrier");
        let _ = fs::remove_file(self.barrier_dir.join(format!("hold-{key}")));
    }

    fn clear_barriers(&self) {
        if let Ok(entries) = fs::read_dir(&self.barrier_dir) {
            let mut expired = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("expired-") {
                    expired.push(name);
                }
                let _ = fs::remove_file(entry.path());
            }
            assert!(
                expired.is_empty(),
                "crash barriers expired unexpectedly before release: {expired:?}"
            );
        }
    }

    fn rpc_status_tip(&self, index: usize) -> (u64, String, String) {
        let resp = rpc_call(
            self.rpc_ports[index],
            &RpcRequest::new("status", "status", json!({})),
        );
        let result = resp.result.expect("rpc status result");
        (
            result["block_height"].as_u64().expect("height"),
            result["block_tip_hash"].as_str().expect("hash").to_string(),
            result["state_root"].as_str().expect("root").to_string(),
        )
    }

    fn wait_height(
        &self,
        indexes: &[usize],
        target_height: u64,
        timeout: Duration,
    ) -> (u64, String, String) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let tips: Vec<_> = indexes
                .iter()
                .map(|&i| (i, self.rpc_status_tip(i)))
                .collect();
            if tips.iter().all(|(_, (h, _, _))| *h >= target_height) {
                let first = &tips[0].1;
                // RPC sees the committed tip before a follower's next loop tick.
                // enter_height(H+1) emits "height" only after pruning the H
                // mempool. A heartbeat is earlier, and SIGTERM can skip that
                // tick altogether. Wait before resubmitting or stopping peers.
                if tips.iter().all(|(_, t)| t == first)
                    && indexes
                        .iter()
                        .all(|&i| self.last_pruned_height(i) == Some(first.0))
                {
                    return first.clone();
                }
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        let observed: Vec<_> = indexes
            .iter()
            .map(|&i| (i, self.rpc_status_tip(i), self.last_pruned_height(i)))
            .collect();
        panic!(
            "validators did not converge to height >= {target_height} (index, tip, pruned height): {observed:?}"
        );
    }

    fn last_pruned_height(&self, index: usize) -> Option<u64> {
        read_loop_events(&self.loop_events_file(index))
            .iter()
            .rev()
            .find(|event| event["event"] == "height")?["height"]
            .as_u64()?
            .checked_sub(1)
    }

    /// Submits a real signed transfer asynchronously via `mempool_submit_signed_transfer`
    /// to `rpc_index`, so the live `transport-validator-node` loop picks it up and
    /// drives consensus without blocking the test thread.
    fn submit_transfer_async(&mut self, rpc_index: usize, label: &str) -> String {
        let recipient = format!("pf{}", "2".repeat(40));
        self.submit_transfer_to(
            rpc_index,
            label,
            &recipient,
            "mempool_submit_signed_transfer",
        )
    }

    /// One faucet transfer to `recipient` through `method`: the plain submit
    /// (returns once admitted) or `mempool_submit_signed_transfer_finality`
    /// (returns once final). Returns the transaction id.
    fn submit_transfer_to(
        &mut self,
        rpc_index: usize,
        label: &str,
        recipient: &str,
        method: &str,
    ) -> String {
        let request = self.transfer_request(rpc_index, label, recipient, method);
        let resp = rpc_call(self.rpc_ports[rpc_index], &request);
        let result = resp
            .result
            .unwrap_or_else(|| panic!("{method} failed for {label}: {:?}", resp.error));
        result["tx_id"].as_str().expect("tx_id").to_string()
    }

    fn transfer_request(
        &mut self,
        rpc_index: usize,
        label: &str,
        recipient: &str,
        method: &str,
    ) -> RpcRequest {
        let port = self.rpc_ports[rpc_index];
        let recipient = recipient.to_string();
        let quote = decode_transfer_fee_quote_summary(&rpc_call(
            port,
            &transfer_fee_quote_request(
                format!("{label}-quote"),
                self.faucet.address.clone(),
                recipient,
                1_000,
                None,
            ),
        ))
        .expect("transfer quote");
        let seq = quote.sequence.max(self.next_transfer_seq);
        self.next_transfer_seq = seq + 1;
        let unsigned = UnsignedTransfer {
            everyday_intent: None,
            chain_id: quote.chain_id,
            genesis_hash: quote.genesis_hash,
            protocol_version: quote.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.to_string(),
            transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: quote.from,
            to: quote.to,
            amount: quote.amount,
            fee: quote.minimum_fee,
            sequence: seq,
            orchard_deposit_binding: None,
        };
        let private_key = hex_to_bytes(&self.faucet.private_key_hex).expect("faucet key");
        let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
        let signed = SignedTransfer {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: self.faucet.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        };
        RpcRequest::new(
            format!("{label}-submit"),
            method,
            json!({ "signed_transfer_json": serde_json::to_string(&signed).unwrap() }),
        )
    }

    fn verify_offline_parity_all(&mut self, expected_height: u64) {
        self.stop_all_cleanly();
        let mut expected: Option<(u64, String, String)> = None;
        for i in 0..VALIDATORS {
            let dir = self.data_dir(i);
            assert!(
                !dir.join("ordered_commit_journal.json").exists(),
                "validator-{i} still has leftover ordered_commit_journal.json"
            );
            let st = run_cli_json(&["status", "--data-dir", &path(&dir)]);
            let vb = run_cli_json(&["verify-blocks", "--data-dir", &path(&dir)]);
            let vs = run_cli_json(&["verify-state", "--data-dir", &path(&dir)]);
            assert_eq!(vb["verified"], true, "validator-{i} verify-blocks: {vb}");
            assert_eq!(vs["verified"], true, "validator-{i} verify-state: {vs}");
            assert_eq!(
                vs["block_log"]["verified"], true,
                "validator-{i} verify-state block_log: {vs}"
            );
            let st_tuple = (
                st["block_height"].as_u64().unwrap(),
                st["block_tip_hash"].as_str().unwrap().to_string(),
                st["state_root"].as_str().unwrap().to_string(),
            );
            let vb_tuple = (
                vb["block_count"].as_u64().unwrap(),
                vb["tip_hash"].as_str().unwrap().to_string(),
                vb["state_root"].as_str().unwrap().to_string(),
            );
            let vs_tuple = (
                vs["block_log"]["block_count"].as_u64().unwrap(),
                vs["block_log"]["tip_hash"].as_str().unwrap().to_string(),
                vs["block_log"]["state_root"].as_str().unwrap().to_string(),
            );
            assert_eq!(st_tuple.0, expected_height, "validator-{i} height");
            assert_eq!(st_tuple, vb_tuple, "validator-{i} status vs verify-blocks");
            assert_eq!(st_tuple, vs_tuple, "validator-{i} status vs verify-state");
            if let Some(ref exp) = expected {
                assert_eq!(
                    exp, &st_tuple,
                    "validator-{i} parity mismatch vs validator-0"
                );
            } else {
                expected = Some(st_tuple);
            }
        }
    }
}

fn signer_raw_request(socket: &Path, request: &Value) -> Value {
    let mut stream = UnixStream::connect(socket).expect("connect signer socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(15)))
        .expect("write timeout");
    let body = serde_json::to_vec(request).expect("encode request");
    let len = u32::try_from(body.len()).expect("frame len");
    stream
        .write_all(&len.to_be_bytes())
        .expect("write frame len");
    stream.write_all(&body).expect("write frame body");
    stream.flush().expect("flush request");
    let mut resp_len_buf = [0u8; 4];
    stream
        .read_exact(&mut resp_len_buf)
        .expect("read response len");
    let resp_len = u32::from_be_bytes(resp_len_buf) as usize;
    let mut resp_body = vec![0u8; resp_len];
    stream
        .read_exact(&mut resp_body)
        .expect("read response body");
    serde_json::from_slice(&resp_body).expect("parse signer response")
}

fn build_consensus_v2_vote_bytes(
    data_dir: &Path,
    validator_id: &str,
    public_key_hex: &str,
    height: u64,
    view: u64,
    phase: ConsensusV2Phase,
    block_id: &str,
) -> Vec<u8> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let status_out = run_cli_json(&["status", "--data-dir", &path(data_dir)]);
    let genesis_hash = status_out["genesis_hash"]
        .as_str()
        .expect("status genesis_hash")
        .to_string();
    let domain = ConsensusV2Domain {
        schema: CONSENSUS_V2_DOMAIN_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash,
        protocol_version: genesis.protocol_version,
        committee_epoch: 0,
        committee_root: "0".repeat(96),
    };
    let vote = ConsensusV2Vote {
        schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
        domain,
        round: ConsensusV2Round { height, view },
        phase,
        block: Some(ConsensusV2BlockRef {
            height,
            parent_block_id: "parent-0".to_string(),
            block_id: block_id.to_string(),
            payload_hash: format!("payload-{block_id}"),
            state_root: format!("state-{block_id}"),
            bridge_exit_root: None,
            external_lane_export_root: None,
            pftl_uniswap_receipt_root: None,
            time_and_late_votes_root: None,
        }),
        validator: validator_id.to_string(),
        signature: ConsensusV2Signature {
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            signer: validator_id.to_string(),
            public_key_hex: public_key_hex.to_string(),
            signature_hex: "00".to_string(),
        },
    };
    consensus_v2_vote_signing_bytes(&vote).expect("vote signing bytes")
}

fn sample_fastpay_order(
    chain_id: &str,
    genesis_hash: &str,
    input_id: &str,
    version: u64,
    recipient: &str,
) -> OwnedTransferOrderV3 {
    let mut order = OwnedTransferOrderV3 {
        domain: OwnedCertificateDomain {
            schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: chain_id.to_string(),
            genesis_hash: genesis_hash.to_string(),
            protocol_version: 1,
            registry_id: "r".repeat(96),
        },
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: 1,
            expires_at_height: 100,
            recovery_closes_at_height: 200,
        },
        inputs: vec![OwnedObjectRef {
            id: input_id.to_string(),
            version,
        }],
        outputs: vec![OwnedOutputSpec {
            owner_pubkey_hex: recipient.to_string(),
            value: 99,
            asset: "PFT".to_string(),
        }],
        fee: 1,
        nonce: 1,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    order
}

fn physical_jsonl_counts(data_dir: &Path) -> [usize; 4] {
    [
        RECEIPTS_APPEND_FILE,
        ORDERED_BATCHES_APPEND_FILE,
        BATCH_ARCHIVE_APPEND_FILE,
        BLOCKS_APPEND_FILE,
    ]
    .map(|name| {
        let file = data_dir.join(name);
        if !file.exists() {
            return 0;
        }
        let bytes = fs::read(&file).expect("read append jsonl");
        assert!(
            bytes.ends_with(b"\n"),
            "torn JSONL line in {}",
            file.display()
        );
        bytes.iter().filter(|&&b| b == b'\n').count()
    })
}

fn read_loop_events(path: &Path) -> Vec<Value> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn find_safety_files_for_height(data_dir: &Path, height: u64) -> Vec<Value> {
    let dir = data_dir.join("consensus-v2-safety");
    let suffix = format!("-height-{height}.json");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.ends_with(&suffix) || name == format!("height-{height}.json")
        })
        .filter_map(|e| fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice::<Value>(&b).ok())
        .collect()
}

// ============================================================================
// TEST 1: C1 (C1a, C1b) & C2 (C2a, C2b, C2c) — Durable auth & signed-pre-send
// ============================================================================
#[test]
fn c1_c2_wal_synced_and_signed_pre_send_sigkill_recovery() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("c12", "postfiat-crash-c12", 1, 3500);
    cluster.start_all();
    let all = [0, 1, 2, 3];

    // H=1 baseline unarmed commit
    let l1 = cluster.leader(1, 0);
    cluster.submit_transfer_async(l1, "h1-base");
    cluster.wait_height(&all, 1, WAIT_TIMEOUT);

    // --- C1a: Kill non-leader P_node after safety write, before signing callback ---
    let c1a_target = cluster.non_leader(2, 0);
    cluster.stop_node_sigterm(c1a_target);
    cluster.start_node(
        c1a_target,
        &[
            (
                "POSTFIAT_CRASH_CUTPOINT",
                "wal_synced_pre_sign:height=2:view=0",
            ),
            ("POSTFIAT_CRASH_CASE", "C1a"),
        ],
    );
    let l2 = cluster.leader(2, 0);
    cluster.submit_transfer_async(l2, "h2-c1a");
    let marker = cluster.wait_node_sigkill(c1a_target, "wal_synced_pre_sign", WAIT_TIMEOUT);
    assert_eq!(marker["case"], "C1a");
    assert_eq!(marker["height"], 2);
    // Verify safety file on disk already recorded prepare round (2, 0).
    let safety_h2 = find_safety_files_for_height(&cluster.data_dir(c1a_target), 2);
    assert!(
        safety_h2.iter().any(|s| {
            s["highest_prepare_round"]["height"] == 2 && s["highest_prepare_round"]["view"] == 0
        }),
        "C1a target missing durable prepare round (2,0): {safety_h2:?}"
    );
    let survivors: Vec<_> = all.into_iter().filter(|&i| i != c1a_target).collect();
    let tip2 = cluster.wait_height(&survivors, 2, WAIT_TIMEOUT);
    cluster.clear_marker_node(c1a_target, "wal_synced_pre_sign");
    cluster.start_node(c1a_target, &[]);
    assert_eq!(cluster.wait_height(&all, 2, WAIT_TIMEOUT), tip2);

    // --- C1b: Kill non-leader P_signer after persist(&next), before *state = next ---
    let c1b_target = cluster.non_leader(3, 0);
    let _ = cluster.kill_signer_sigkill(c1b_target);
    cluster.start_signer(
        c1b_target,
        false,
        &[
            (
                "POSTFIAT_CRASH_CUTPOINT",
                "wal_synced_pre_sign:height=3:view=0",
            ),
            ("POSTFIAT_CRASH_CASE", "C1b"),
        ],
    );
    let l3 = cluster.leader(3, 0);
    cluster.submit_transfer_async(l3, "h3-c1b");
    let marker = cluster.wait_signer_sigkill(c1b_target, "wal_synced_pre_sign", WAIT_TIMEOUT);
    assert_eq!(marker["case"], "C1b");
    assert_eq!(marker["height"], 3);
    let survivors: Vec<_> = all.into_iter().filter(|&i| i != c1b_target).collect();
    let tip3 = cluster.wait_height(&survivors, 3, WAIT_TIMEOUT);
    cluster.clear_marker_signer(c1b_target, "wal_synced_pre_sign");
    cluster.start_signer(c1b_target, false, &[]);
    // Probe reopened signer: durable protection true, mark >= 3, and conflicting
    // prepare vote at (3, 0) MUST be refused as double_sign!
    let (desc, _) =
        describe_validator_signer(&cluster.signer_socket(c1b_target), Duration::from_secs(5))
            .expect("describe c1b signer");
    assert!(desc.durable_double_sign_protection);
    assert!(desc.highest_signed_height >= Some(3));
    let signer = SocketSigner::connect(&cluster.signer_socket(c1b_target), Duration::from_secs(5))
        .expect("connect c1b signer");
    let conflict_vote = build_consensus_v2_vote_bytes(
        &cluster.data_dir(c1b_target),
        &cluster.validators[c1b_target],
        &desc.vote_keys[0].public_key_hex,
        3,
        0,
        ConsensusV2Phase::Prepare,
        "conflicting-c1b-block",
    );
    let err = signer
        .sign(
            &cluster.validators[c1b_target],
            CONSENSUS_V2_VOTE_CONTEXT,
            &conflict_vote,
        )
        .expect_err("conflicting C1b slot must be refused");
    assert!(
        err.to_string().contains("validator_signer_double_sign"),
        "expected validator_signer_double_sign, got: {err}"
    );
    assert_eq!(cluster.wait_height(&all, 3, WAIT_TIMEOUT), tip3);

    // --- C2a: Kill non-leader P_signer after signer.sign, before returning response ---
    let c2a_target = cluster.non_leader(4, 0);
    let _ = cluster.kill_signer_sigkill(c2a_target);
    cluster.start_signer(
        c2a_target,
        false,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "signed_pre_send:height=4:view=0"),
            ("POSTFIAT_CRASH_CASE", "C2a"),
        ],
    );
    let l4 = cluster.leader(4, 0);
    cluster.submit_transfer_async(l4, "h4-c2a");
    let marker = cluster.wait_signer_sigkill(c2a_target, "signed_pre_send", WAIT_TIMEOUT);
    assert_eq!(marker["case"], "C2a");
    let survivors: Vec<_> = all.into_iter().filter(|&i| i != c2a_target).collect();
    let tip4 = cluster.wait_height(&survivors, 4, WAIT_TIMEOUT);
    cluster.clear_marker_signer(c2a_target, "signed_pre_send");
    cluster.start_signer(c2a_target, false, &[]);
    let (desc, _) =
        describe_validator_signer(&cluster.signer_socket(c2a_target), Duration::from_secs(5))
            .expect("describe c2a signer");
    let signer = SocketSigner::connect(&cluster.signer_socket(c2a_target), Duration::from_secs(5))
        .expect("connect c2a signer");
    let conflict_vote = build_consensus_v2_vote_bytes(
        &cluster.data_dir(c2a_target),
        &cluster.validators[c2a_target],
        &desc.vote_keys[0].public_key_hex,
        4,
        0,
        ConsensusV2Phase::Prepare,
        "conflicting-c2a-block",
    );
    let err = signer
        .sign(
            &cluster.validators[c2a_target],
            CONSENSUS_V2_VOTE_CONTEXT,
            &conflict_vote,
        )
        .expect_err("conflicting C2a slot must be refused");
    assert!(
        err.to_string().contains("validator_signer_double_sign"),
        "expected validator_signer_double_sign, got: {err}"
    );
    assert_eq!(cluster.wait_height(&all, 4, WAIT_TIMEOUT), tip4);

    // --- C2b: Kill non-leader P_node after signer.sign, before returning vote ---
    let c2b_target = cluster.non_leader(5, 0);
    cluster.stop_node_sigterm(c2b_target);
    cluster.start_node(
        c2b_target,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "signed_pre_send:height=5:view=0"),
            ("POSTFIAT_CRASH_CASE", "C2b"),
        ],
    );
    let l5 = cluster.leader(5, 0);
    cluster.submit_transfer_async(l5, "h5-c2b");
    let marker = cluster.wait_node_sigkill(c2b_target, "signed_pre_send", WAIT_TIMEOUT);
    assert_eq!(marker["case"], "C2b");
    let survivors: Vec<_> = all.into_iter().filter(|&i| i != c2b_target).collect();
    let tip5 = cluster.wait_height(&survivors, 5, WAIT_TIMEOUT);
    cluster.clear_marker_node(c2b_target, "signed_pre_send");
    cluster.start_node(c2b_target, &[]);
    assert_eq!(cluster.wait_height(&all, 5, WAIT_TIMEOUT), tip5);

    // --- C2c: Kill H=6 V=0 proposer P_node right after proposal signature, before send ---
    let l6 = cluster.leader(6, 0);
    let submitter = cluster.non_leader(6, 0);
    cluster.stop_node_sigterm(l6);
    cluster.start_node(
        l6,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "signed_pre_send:height=6:view=0"),
            ("POSTFIAT_CRASH_CASE", "C2c"),
        ],
    );
    cluster.submit_transfer_async(submitter, "h6-c2c");
    let marker = cluster.wait_node_sigkill(l6, "signed_pre_send", WAIT_TIMEOUT);
    assert_eq!(marker["case"], "C2c");
    // Wait for surviving quorum to time out view 0, form a TC, and commit H=6 in v>=1,
    // then restart the killed proposer and verify catch-up convergence.
    let survivors: Vec<_> = all.into_iter().filter(|&i| i != l6).collect();
    let tip6 = cluster.wait_height(&survivors, 6, WAIT_TIMEOUT);
    cluster.clear_marker_node(l6, "signed_pre_send");
    cluster.start_node(l6, &[]);
    assert_eq!(cluster.wait_height(&all, 6, WAIT_TIMEOUT), tip6);
    let blocks = run_cli_json(&["blocks", "--data-dir", &path(&cluster.data_dir(0))]);
    let b6 = blocks
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["header"]["height"] == 6)
        .expect("block 6");
    let commit_view = b6["header"]["consensus_v2_commit"]["proposal"]["round"]["view"]
        .as_u64()
        .expect("view");
    assert!(
        commit_view >= 1,
        "C2c H=6 should commit after view change, got view {commit_view}"
    );
    assert_eq!(tip6.0, 6);

    cluster.verify_offline_parity_all(6);
}

// ============================================================================
// TEST 2: C3 (C3a + C3b locked-block reproposal) & C4 (C4a, C4b-local,
//         C4b-received, C4c timeout QC formation & adoption)
// ============================================================================
#[test]
fn c3_locked_pre_reproposal_and_c4_timeout_qc_recovery() {
    let _guard = lock_crash_recovery_test();
    // Part A: C3a + C3b locked-block reproposal across double crash (view_timeout=7000ms
    // so D(1)=14s comfortably covers debug-mode Halo2 prewarm on leader_v1 restart).
    {
        let mut cluster = CrashCluster::create("c3", "postfiat-crash-c3", 1, 7000);
        cluster.start_all();
        let all = [0, 1, 2, 3];

        // H=1 baseline
        let l1 = cluster.leader(1, 0);
        cluster.submit_transfer_async(l1, "h1-base");
        cluster.wait_height(&all, 1, WAIT_TIMEOUT);

        // --- C3a + C3b on H=2: lock at v=0, kill v=0 leader, TC adopts at v=1 leader,
        //     kill v=1 leader before propose, restart v=1 leader -> exact locked-block reproposal! ---
        let leader_v0 = cluster.leader(2, 0);
        let leader_v1 = cluster.leader(2, 1);
        assert_ne!(leader_v0, leader_v1);
        let other_peers: Vec<_> = all
            .into_iter()
            .filter(|&i| i != leader_v0 && i != leader_v1)
            .collect();

        // Hold precommit_request to the two non-leader_v1 peers so < q=3 precommits exist in v=0,
        // while leader_v1 DOES receive prepare & precommit (persisting prepare_qc + batch/proposal pair).
        for &p in &other_peers {
            cluster.hold_barrier(&format!(
                "precommit_request-h2-v0-peer-{}",
                cluster.validators[p]
            ));
        }
        let local_precommit_key = format!(
            "local_precommit-h2-v0-peer-{}",
            cluster.validators[leader_v0]
        );
        cluster.hold_barrier(&local_precommit_key);

        // Arm C3a on leader_v0 and C3b on leader_v1 in parallel!
        cluster.stop_node_sigterm(leader_v0);
        cluster.stop_node_sigterm(leader_v1);
        let pid_v0 = cluster.spawn_node_only(
            leader_v0,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "locked_pre_reproposal:height=2:view=0",
                ),
                ("POSTFIAT_CRASH_CASE", "C3a"),
            ],
        );
        let pid_v1 = cluster.spawn_node_only(
            leader_v1,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "locked_pre_reproposal:height=2:view=1",
                ),
                ("POSTFIAT_CRASH_CASE", "C3b"),
            ],
        );
        cluster.wait_nodes_ready(&[(leader_v0, pid_v0), (leader_v1, pid_v1)]);

        cluster.submit_transfer_async(leader_v0, "h2-c3");
        // Wait until leader_v1 has persisted its locked_qc at (2, 0)!
        let deadline = Instant::now() + WAIT_TIMEOUT;
        let locked_block_id = loop {
            let safety = find_safety_files_for_height(&cluster.data_dir(leader_v1), 2);
            if let Some(id) = safety.iter().find_map(|s| {
                s["locked_qc"]["block"]["block_id"]
                    .as_str()
                    .map(str::to_string)
            }) {
                break id;
            }
            assert!(
                Instant::now() < deadline,
                "leader_v1 did not persist locked_qc at (2, 0): {safety:?}"
            );
            std::thread::sleep(Duration::from_millis(30));
        };

        // Release leader_v0's local_precommit -> leader_v0 persists its lock and hits C3a SIGKILL!
        cluster.release_barrier(&local_precommit_key);
        let m_c3a = cluster.wait_node_sigkill(leader_v0, "locked_pre_reproposal", WAIT_TIMEOUT);
        assert_eq!(m_c3a["case"], "C3a");
        assert_eq!(m_c3a["height"], 2);
        assert_eq!(m_c3a["view"], 0);
        // Verify no validator committed H=2 in v=0.
        for &i in &all {
            if i != leader_v0 {
                assert_eq!(cluster.rpc_status_tip(i).0, 1, "H=2 must not commit in v=0");
            }
        }
        // Restart leader_v0 unarmed so quorum forms TC(2,0) carrying high_qc!
        cluster.clear_marker_node(leader_v0, "locked_pre_reproposal");
        cluster.start_node(leader_v0, &[]);

        // leader_v1 adopts TC(2, 0) -> enters view 1 -> hits C3b SIGKILL before propose!
        let m_c3b = cluster.wait_node_sigkill(leader_v1, "locked_pre_reproposal", WAIT_TIMEOUT);
        assert_eq!(m_c3b["case"], "C3b");
        assert_eq!(m_c3b["height"], 2);
        assert_eq!(m_c3b["view"], 1);

        // Release v=0 barriers and restart leader_v1 unarmed -> must adopt saved TC from disk and
        // repropose the EXACT locked block at (2, 1)!
        cluster.clear_barriers();
        cluster.clear_marker_node(leader_v1, "locked_pre_reproposal");
        cluster.start_node(leader_v1, &[]);
        let tip2 = cluster.wait_height(&all, 2, WAIT_TIMEOUT);
        assert_eq!(tip2.0, 2);

        // Poll events.jsonl briefly so the proposer's post-round `block` event flushes.
        let ev_deadline = Instant::now() + Duration::from_secs(5);
        let events_v1 = loop {
            let ev = read_loop_events(&cluster.loop_events_file(leader_v1));
            if ev.iter().any(|e| {
                e["event"] == "block"
                    && e["kind"] == "reproposal"
                    && e["height"] == 2
                    && e["view"] == 1
            }) || Instant::now() >= ev_deadline
            {
                break ev;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(
            events_v1.iter().any(|e| {
                e["event"] == "view_change"
                    && e["height"] == 2
                    && e["to_view"] == 1
                    && e["certificate"] == "saved"
            }),
            "C3b leader_v1 must adopt saved TC on restart: {events_v1:?}"
        );
        assert!(
            events_v1.iter().any(|e| {
                e["event"] == "block"
                    && e["kind"] == "reproposal"
                    && e["height"] == 2
                    && e["view"] == 1
            }),
            "C3b leader_v1 must emit block reproposal event at (2,1): {events_v1:?}"
        );
        let blocks = run_cli_json(&["blocks", "--data-dir", &path(&cluster.data_dir(0))]);
        let b2 = blocks
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["header"]["height"] == 2)
            .expect("block 2");
        let commit = &b2["header"]["consensus_v2_commit"];
        assert_eq!(commit["proposal"]["round"]["view"], 1);
        assert_eq!(commit["proposal"]["block"]["block_id"], locked_block_id);
        assert_eq!(commit["prepare_qc"]["block"]["block_id"], locked_block_id);
        assert_eq!(commit["precommit_qc"]["block"]["block_id"], locked_block_id);
        cluster.verify_offline_parity_all(2);
    }

    // Part B: C4 (C4a, C4b-local, C4b-received, C4c) with crisp 3000ms view timeout.
    {
        let mut cluster = CrashCluster::create("c4", "postfiat-crash-c4", 1, 3000);
        cluster.start_all();
        let all = [0, 1, 2, 3];

        cluster.submit_transfer_async(cluster.leader(1, 0), "h1-base");
        cluster.wait_height(&all, 1, WAIT_TIMEOUT);

        // --- C4a (H=2): Kill validator after own timeout vote saved, before broadcast_timeout ---
        let c4a_target = cluster.non_leader(2, 0);
        cluster.hold_barrier("proposal_entry-h2-v0");
        cluster.stop_node_sigterm(c4a_target);
        cluster.start_node(
            c4a_target,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "mid_timeout_qc_formation:height=2:view=0",
                ),
                ("POSTFIAT_CRASH_CASE", "C4a"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(2, 0), "h2-c4a");
        let m_c4a = cluster.wait_node_sigkill(c4a_target, "mid_timeout_qc_formation", WAIT_TIMEOUT);
        assert_eq!(m_c4a["case"], "C4a");
        let survivors: Vec<_> = all.into_iter().filter(|&i| i != c4a_target).collect();
        let tip2 = cluster.wait_height(&survivors, 2, WAIT_TIMEOUT);
        cluster.clear_marker_node(c4a_target, "mid_timeout_qc_formation");
        cluster.start_node(c4a_target, &[]);
        assert_eq!(cluster.wait_height(&all, 2, WAIT_TIMEOUT), tip2);
        cluster.clear_barriers();

        // --- C4b-local (H=3): Split half-write temp file for certificate.json -> SIGKILL ---
        let c4b_local_target = cluster.non_leader(3, 0);
        cluster.hold_barrier("proposal_entry-h3-v0");
        cluster.stop_node_sigterm(c4b_local_target);
        cluster.start_node(
            c4b_local_target,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "mid_timeout_qc_formation:height=3:view=0",
                ),
                ("POSTFIAT_CRASH_CASE", "C4b-local"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(3, 0), "h3-c4b-local");
        let m_c4b_local =
            cluster.wait_node_sigkill(c4b_local_target, "mid_timeout_qc_formation", WAIT_TIMEOUT);
        assert_eq!(m_c4b_local["case"], "C4b-local");
        let cert_dir_h3 = cluster
            .data_dir(c4b_local_target)
            .join("validator-loop/timeouts/h3/v0");
        assert!(
            !cert_dir_h3.join("certificate.json").exists(),
            "C4b-local canonical certificate.json must remain absent after split temp kill"
        );
        let has_tmp = fs::read_dir(&cert_dir_h3)
            .expect("cert dir")
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".tmp."));
        assert!(has_tmp, "C4b-local must leave a partial temp file");
        let survivors: Vec<_> = all.into_iter().filter(|&i| i != c4b_local_target).collect();
        let tip3 = cluster.wait_height(&survivors, 3, WAIT_TIMEOUT);
        cluster.clear_marker_node(c4b_local_target, "mid_timeout_qc_formation");
        cluster.start_node(c4b_local_target, &[]);
        assert_eq!(cluster.wait_height(&all, 3, WAIT_TIMEOUT), tip3);
        cluster.clear_barriers();

        // --- C4b-received (H=4): Split half-write received-certificate.json -> SIGKILL ->
        //     restart refuses torn bytes (`saved_certificate_refused`) and recovers from peers ---
        let c4b_recv_target = cluster.non_leader(4, 0);
        // Arm before the crash so even a fast view change cannot commit H=4
        // before the restarted target inspects its torn certificate.
        cluster.hold_barrier("proposal_entry-any");
        // Drop peer timeout_votes to c4b_recv_target (without blocking each peer's FIFO worker)
        // so target cannot form its own local TC and receives the peer-formed TC via `absorb_inbox`.
        cluster.drop_barrier(&format!(
            "timeout_vote-h4-v0-peer-{}",
            cluster.validators[c4b_recv_target]
        ));
        cluster.stop_node_sigterm(c4b_recv_target);
        cluster.start_node(
            c4b_recv_target,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "mid_timeout_qc_formation:height=4:view=0",
                ),
                ("POSTFIAT_CRASH_CASE", "C4b-received"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(4, 0), "h4-c4b-recv");
        let m_c4b_recv =
            cluster.wait_node_sigkill(c4b_recv_target, "mid_timeout_qc_formation", WAIT_TIMEOUT);
        assert_eq!(m_c4b_recv["case"], "C4b-received");
        let recv_cert_path = cluster
            .data_dir(c4b_recv_target)
            .join("validator-loop/timeouts/h4/v0/received-certificate.json");
        let torn_bytes = fs::read(&recv_cert_path).expect("torn received-certificate.json");
        assert!(
            !torn_bytes.is_empty() && serde_json::from_slice::<Value>(&torn_bytes).is_err(),
            "C4b-received must leave a truncated invalid JSON prefix"
        );
        cluster.release_barrier(&format!(
            "timeout_vote-h4-v0-peer-{}",
            cluster.validators[c4b_recv_target]
        ));
        cluster.clear_marker_node(c4b_recv_target, "mid_timeout_qc_formation");
        cluster.start_node(c4b_recv_target, &[]);
        // Wait for saved_certificate_refused to be logged, then release proposals!
        let ref_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let ev = read_loop_events(&cluster.loop_events_file(c4b_recv_target));
            if ev.iter().any(|e| {
                e["event"] == "saved_certificate_refused" && e["height"] == 4 && e["view"] == 0
            }) {
                break;
            }
            assert!(Instant::now() < ref_deadline, "missing C4b refusal: {ev:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        cluster.clear_barriers();
        cluster.wait_height(&all, 4, WAIT_TIMEOUT);
        let events_recv = read_loop_events(&cluster.loop_events_file(c4b_recv_target));
        assert!(
            events_recv.iter().any(|e| {
                e["event"] == "saved_certificate_refused" && e["height"] == 4 && e["view"] == 0
            }),
            "C4b-received restart must emit saved_certificate_refused: {events_recv:?}"
        );

        // --- C4c (H=5): Kill after atomic certificate.json publication, before adopt_certificate ---
        let c4c_target = cluster.non_leader(5, 0);
        cluster.hold_barrier("proposal_entry-any");
        cluster.stop_node_sigterm(c4c_target);
        cluster.start_node(
            c4c_target,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    "mid_timeout_qc_formation:height=5:view=0",
                ),
                ("POSTFIAT_CRASH_CASE", "C4c"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(5, 0), "h5-c4c");
        let m_c4c = cluster.wait_node_sigkill(c4c_target, "mid_timeout_qc_formation", WAIT_TIMEOUT);
        assert_eq!(m_c4c["case"], "C4c");
        let saved_cert_h5 = cluster
            .data_dir(c4c_target)
            .join("validator-loop/timeouts/h5/v0/certificate.json");
        assert!(
            saved_cert_h5.is_file(),
            "C4c must publish canonical certificate.json"
        );
        cluster.clear_marker_node(c4c_target, "mid_timeout_qc_formation");
        cluster.start_node(c4c_target, &[]);
        // Wait for saved TC adoption before releasing v1 proposal!
        let adopt_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let ev = read_loop_events(&cluster.loop_events_file(c4c_target));
            if ev.iter().any(|e| {
                e["event"] == "view_change"
                    && e["height"] == 5
                    && e["to_view"] == 1
                    && e["certificate"] == "saved"
            }) {
                break;
            }
            assert!(
                Instant::now() < adopt_deadline,
                "missing C4c adoption: {ev:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        cluster.clear_barriers();
        cluster.wait_height(&all, 5, WAIT_TIMEOUT);
        let events_c4c = read_loop_events(&cluster.loop_events_file(c4c_target));
        assert!(
            events_c4c.iter().any(|e| {
                e["event"] == "view_change"
                    && e["height"] == 5
                    && e["to_view"] == 1
                    && e["certificate"] == "saved"
            }),
            "C4c restart must adopt saved TC from disk: {events_c4c:?}"
        );

        cluster.verify_offline_parity_all(5);
    }
}

// ============================================================================
// TEST 3: C5 (mid_lanes_wal_append torn line) & C8 (post_poison_restart_refusal
//         consensus + lanes + queued waiter race + stopped-copy controls)
// ============================================================================
struct SignerTestGuard {
    root: PathBuf,
    child: Option<Child>,
}

impl SignerTestGuard {
    fn new(root: PathBuf) -> Self {
        Self { root, child: None }
    }

    fn set_child(&mut self, child: Child) {
        self.stop_child();
        self.child = Some(child);
    }

    fn stop_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn take_child(&mut self) -> Child {
        self.child.take().expect("active signer child")
    }

    fn child_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("active signer child")
    }
}

impl Drop for SignerTestGuard {
    fn drop(&mut self) {
        self.stop_child();
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn c5_mid_lanes_wal_append_and_c8_post_poison_refusal_recovery() {
    let _guard = lock_crash_recovery_test();
    let root = short_unique_root("c58");
    fs::create_dir_all(&root).expect("root");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("chmod root");
    let mut env_guard = SignerTestGuard::new(root.clone());
    let barrier_dir = root.join("barriers");
    fs::create_dir_all(&barrier_dir).expect("barriers");
    let data_dir = root.join("node");
    let faucet_path = root.join("faucet.json");
    let init = run_cli_json(&[
        "init-consensus-v2",
        "--data-dir",
        &path(&data_dir),
        "--chain-id",
        "postfiat-crash-c58",
        "--node-id",
        "validator-0",
        "--validators",
        "1",
        "--activation-height",
        "1",
        "--storage-activation-height",
        "1",
        "--faucet-key-output",
        &path(&faucet_path),
    ]);
    let genesis_hash = init["genesis_hash"].as_str().unwrap().to_string();
    let key_file = root.join("validator-0.json");
    fs::copy(data_dir.join(VALIDATOR_KEYS_FILE), &key_file).expect("copy key");
    fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600)).expect("chmod key");

    let signer_parent = root.join("sgn");
    fs::create_dir_all(&signer_parent).expect("signer parent");
    fs::set_permissions(&signer_parent, fs::Permissions::from_mode(0o700)).expect("chmod sgn");
    let guard_dir = signer_parent.join("g");
    let socket = signer_parent.join("s.sock");
    // SAFETY: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };

    let spawn_signer = |init_flag: bool, extra_env: &[(&str, &str)]| -> Child {
        let mut args = vec![
            "validator-signer-serve".to_string(),
            "--key-file".to_string(),
            path(&key_file),
            "--state-dir".to_string(),
            path(&guard_dir),
            "--chain-id".to_string(),
            "postfiat-crash-c58".to_string(),
            "--genesis-hash".to_string(),
            genesis_hash.clone(),
            "--socket".to_string(),
            path(&socket),
            "--allow-peer-uid".to_string(),
            euid.to_string(),
        ];
        if init_flag {
            args.push("--initialize-state".to_string());
        }
        let mut cmd = Command::new(node_bin());
        cmd.args(&args)
            .env("POSTFIAT_CRASH_BARRIER_DIR", &barrier_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.spawn().expect("spawn signer")
    };

    let wait_signer_ready = |child: &mut Child, sock: &Path| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("signer exited before ready: {status}");
            }
            if let Ok((desc, _)) = describe_validator_signer(sock, Duration::from_millis(200)) {
                if desc.durable_double_sign_protection {
                    return desc;
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("signer did not become ready");
    };

    // 1. Initialize signer and persist one complete FastPay v3 order reservation.
    env_guard.set_child(spawn_signer(true, &[]));
    let desc = wait_signer_ready(env_guard.child_mut(), &socket);
    let pubkey_hex = desc.vote_keys[0].public_key_hex.clone();

    let order1 = sample_fastpay_order("postfiat-crash-c58", &genesis_hash, "obj-1", 1, "alice");
    let order1_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order1);
    let order1_json = serde_json::to_string(&order1).unwrap();
    let client = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
    let sig1 = client
        .sign_with_payload(
            "validator-0",
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &order1_bytes,
            Some(&order1_json),
        )
        .expect("order1 sign");
    assert!(!sig1.is_empty());

    // Stop cleanly and snapshot exact lanes.wal prefix.
    env_guard.stop_child();
    let wal_path = guard_dir.join("lanes.wal");
    let saved_prefix = fs::read(&wal_path).expect("read lanes.wal prefix");
    assert!(!saved_prefix.is_empty() && saved_prefix.ends_with(b"\n"));

    // --- C5a: Kill signer mid-lanes.wal append (half line, no LF, no sync_data) ---
    env_guard.set_child(spawn_signer(
        false,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "mid_lanes_wal_append"),
            ("POSTFIAT_CRASH_CASE", "C5a"),
        ],
    ));
    wait_signer_ready(env_guard.child_mut(), &socket);

    let order2 = sample_fastpay_order("postfiat-crash-c58", &genesis_hash, "obj-2", 1, "bob");
    let order2_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order2);
    let order2_json = serde_json::to_string(&order2).unwrap();
    let client = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect c5");
    let res = client.sign_with_payload(
        "validator-0",
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        &order2_bytes,
        Some(&order2_json),
    );
    assert!(res.is_err(), "C5a request must fail due to SIGKILL");
    let status = env_guard.take_child().wait().expect("wait c5");
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert!(guard_dir
        .join(".crash-fired-mid_lanes_wal_append")
        .is_file());

    // Inspect stopped lanes.wal: exact previous prefix + nonempty unterminated fragment!
    let torn_wal = fs::read(&wal_path).expect("read torn lanes.wal");
    assert!(torn_wal.starts_with(&saved_prefix));
    assert!(torn_wal.len() > saved_prefix.len());
    assert!(
        !torn_wal.ends_with(b"\n"),
        "C5a torn lanes.wal must be unterminated"
    );

    // Restart signer unarmed: must truncate back to exact saved_prefix!
    let _ = fs::remove_file(guard_dir.join(".crash-fired-mid_lanes_wal_append"));
    env_guard.set_child(spawn_signer(false, &[]));
    wait_signer_ready(env_guard.child_mut(), &socket);
    let recovered_wal = fs::read(&wal_path).expect("read recovered lanes.wal");
    assert_eq!(
        recovered_wal, saved_prefix,
        "reopen must truncate torn tail back to exact prior prefix"
    );

    // Prior reservation (obj-1) must STILL be enforced; conflicting order refused!
    let client = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect post-c5");
    let conflict_order1 =
        sample_fastpay_order("postfiat-crash-c58", &genesis_hash, "obj-1", 1, "mallory");
    let conflict_err = client
        .sign_with_payload(
            "validator-0",
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&conflict_order1),
            Some(&serde_json::to_string(&conflict_order1).unwrap()),
        )
        .expect_err("conflicting obj-1 must be refused after C5a recovery");
    assert!(
        conflict_err
            .to_string()
            .contains("validator_signer_double_sign"),
        "{conflict_err}"
    );
    // Interrupted order2 retries cleanly and appends one complete line.
    let sig2 = client
        .sign_with_payload(
            "validator-0",
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &order2_bytes,
            Some(&order2_json),
        )
        .expect("order2 retry succeeds");
    assert!(!sig2.is_empty());

    env_guard.stop_child();

    // --- C8c + C8c-waiter: One-shot EIO on consensus write_state sync ---
    env_guard.set_child(spawn_signer(
        false,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "post_poison_restart_refusal"),
            ("POSTFIAT_CRASH_CASE", "C8c"),
        ],
    ));
    wait_signer_ready(env_guard.child_mut(), &socket);

    // Park a concurrent waiter thread right past the pre-lock poison check!
    let hold_waiter = barrier_dir.join("hold-poison_waiter-any");
    let release_waiter = barrier_dir.join("release-poison_waiter-any");
    fs::write(&hold_waiter, b"1").expect("hold poison_waiter");

    let vote_waiter = build_consensus_v2_vote_bytes(
        &data_dir,
        "validator-0",
        &pubkey_hex,
        2,
        0,
        ConsensusV2Phase::Prepare,
        "c8-waiter-block",
    );
    let sock_for_waiter = socket.clone();
    let waiter_handle = std::thread::spawn(move || {
        signer_raw_request(
            &sock_for_waiter,
            &json!({
                "schema": "postfiat.validator_signer.request.v1",
                "method": "sign",
                "validator_id": "validator-0",
                "context": String::from_utf8_lossy(CONSENSUS_V2_VOTE_CONTEXT),
                "message_hex": bytes_to_hex(&vote_waiter),
            }),
        )
    });

    // Wait until waiter is parked between the pre-lock check and mutex acquisition.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut parked_waiter_observed = false;
    while Instant::now() < deadline {
        if fs::read_dir(&barrier_dir).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("parked-poison_waiter")
        }) {
            parked_waiter_observed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        parked_waiter_observed,
        "C8c queued waiter must park between pre-lock poison check and mutex lock"
    );

    // Remove hold so the poisoning writer proceeds directly into write_state EIO!
    let _ = fs::remove_file(&hold_waiter);
    let vote_poison = build_consensus_v2_vote_bytes(
        &data_dir,
        "validator-0",
        &pubkey_hex,
        1,
        0,
        ConsensusV2Phase::Prepare,
        "c8-poison-block",
    );
    let poison_resp = signer_raw_request(
        &socket,
        &json!({
            "schema": "postfiat.validator_signer.request.v1",
            "method": "sign",
            "validator_id": "validator-0",
            "context": String::from_utf8_lossy(CONSENSUS_V2_VOTE_CONTEXT),
            "message_hex": bytes_to_hex(&vote_poison),
        }),
    );
    assert_eq!(
        poison_resp["ok"], false,
        "C8c writer must fail: {poison_resp}"
    );
    assert!(poison_resp["signature_hex"].is_null());
    assert_eq!(poison_resp["error"]["code"], "validator_signer_sign_failed");
    assert!(
        poison_resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("validator_signer_state_unavailable"),
        "{poison_resp}"
    );
    assert!(guard_dir
        .join(".crash-fired-post_poison_restart_refusal")
        .is_file());

    // Release the queued waiter: it MUST recheck poison under mutex and refuse!
    fs::write(&release_waiter, b"1").expect("release poison_waiter");
    let waiter_resp = waiter_handle.join().expect("waiter join");
    assert_eq!(
        waiter_resp["ok"], false,
        "C8c queued waiter MUST fail closed after poison: {waiter_resp}"
    );
    assert!(waiter_resp["signature_hex"].is_null());
    assert!(
        waiter_resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("validator_signer_state_unavailable"),
        "{waiter_resp}"
    );
    let _ = fs::remove_file(&release_waiter);

    // describe MUST report durable_double_sign_protection == false.
    let (desc_poisoned, _) =
        describe_validator_signer(&socket, Duration::from_secs(5)).expect("describe poisoned");
    assert!(!desc_poisoned.durable_double_sign_protection);

    // Three subsequent consensus requests MUST all fail closed with zero signatures.
    for h in 1..=3 {
        let v = build_consensus_v2_vote_bytes(
            &data_dir,
            "validator-0",
            &pubkey_hex,
            h,
            0,
            ConsensusV2Phase::Prepare,
            &format!("after-poison-{h}"),
        );
        let resp = signer_raw_request(
            &socket,
            &json!({
                "schema": "postfiat.validator_signer.request.v1",
                "method": "sign",
                "validator_id": "validator-0",
                "context": String::from_utf8_lossy(CONSENSUS_V2_VOTE_CONTEXT),
                "message_hex": bytes_to_hex(&v),
            }),
        );
        assert_eq!(resp["ok"], false);
        assert!(resp["signature_hex"].is_null());
        assert!(resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("validator_signer_state_unavailable"));
    }

    // Independent lane record MUST still succeed while consensus is poisoned!
    let order3 = sample_fastpay_order("postfiat-crash-c58", &genesis_hash, "obj-3", 1, "carol");
    let lane_resp = signer_raw_request(
        &socket,
        &json!({
            "schema": "postfiat.validator_signer.request.v1",
            "method": "sign",
            "validator_id": "validator-0",
            "context": String::from_utf8_lossy(postfiat_execution::OWNED_TRANSFER_CONTEXT_V3),
            "message_hex": bytes_to_hex(&postfiat_execution::owned_transfer_v3_signing_bytes(&order3)),
            "payload_json": serde_json::to_string(&order3).unwrap(),
        }),
    );
    assert_eq!(
        lane_resp["ok"], true,
        "independent lane mutex must remain usable when consensus is poisoned: {lane_resp}"
    );
    assert!(lane_resp["signature_hex"].is_string());

    env_guard.stop_child();
    let _ = fs::remove_file(guard_dir.join(".crash-fired-post_poison_restart_refusal"));

    // --- C8l: One-shot EIO on lanes.wal sync ---
    env_guard.set_child(spawn_signer(
        false,
        &[
            ("POSTFIAT_CRASH_CUTPOINT", "post_poison_restart_refusal"),
            ("POSTFIAT_CRASH_CASE", "C8l"),
        ],
    ));
    wait_signer_ready(env_guard.child_mut(), &socket);
    let order4 = sample_fastpay_order("postfiat-crash-c58", &genesis_hash, "obj-4", 1, "dave");
    let c8l_resp = signer_raw_request(
        &socket,
        &json!({
            "schema": "postfiat.validator_signer.request.v1",
            "method": "sign",
            "validator_id": "validator-0",
            "context": String::from_utf8_lossy(postfiat_execution::OWNED_TRANSFER_CONTEXT_V3),
            "message_hex": bytes_to_hex(&postfiat_execution::owned_transfer_v3_signing_bytes(&order4)),
            "payload_json": serde_json::to_string(&order4).unwrap(),
        }),
    );
    assert_eq!(c8l_resp["ok"], false, "C8l must fail: {c8l_resp}");
    assert!(c8l_resp["signature_hex"].is_null());
    assert!(c8l_resp["error"]["message"]
        .as_str()
        .unwrap()
        .contains("validator_signer_state_unavailable"));
    let (desc_c8l, _) =
        describe_validator_signer(&socket, Duration::from_secs(5)).expect("describe c8l");
    assert!(!desc_c8l.durable_double_sign_protection);
    // Independent consensus record MUST still succeed!
    let ok_vote = build_consensus_v2_vote_bytes(
        &data_dir,
        "validator-0",
        &pubkey_hex,
        1,
        0,
        ConsensusV2Phase::Prepare,
        "c8l-independent-consensus",
    );
    let cons_resp = signer_raw_request(
        &socket,
        &json!({
            "schema": "postfiat.validator_signer.request.v1",
            "method": "sign",
            "validator_id": "validator-0",
            "context": String::from_utf8_lossy(CONSENSUS_V2_VOTE_CONTEXT),
            "message_hex": bytes_to_hex(&ok_vote),
        }),
    );
    assert_eq!(
        cons_resp["ok"], true,
        "independent consensus mutex must stay usable when lanes is poisoned: {cons_resp}"
    );

    env_guard.stop_child();
    let _ = fs::remove_file(guard_dir.join(".crash-fired-post_poison_restart_refusal"));

    // --- Stopped-copy corruption controls (Section 3.10) ---
    let expect_startup_refusal = |name: &str, mutate: fn(&Path), expected_code: &str| {
        let copy_parent = root.join(format!("ctrl-{name}"));
        fs::create_dir_all(&copy_parent).unwrap();
        fs::set_permissions(&copy_parent, fs::Permissions::from_mode(0o700)).unwrap();
        let copy_guard = copy_parent.join("g");
        copy_dir_recursive(&guard_dir, &copy_guard);
        fs::set_permissions(&copy_guard, fs::Permissions::from_mode(0o700)).unwrap();
        for f in ["state.json", "lanes.wal", "lock"] {
            let p = copy_guard.join(f);
            if p.exists() {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        mutate(&copy_guard);
        let ctrl_sock = copy_parent.join("c.sock");
        let output = Command::new(node_bin())
            .args([
                "validator-signer-serve",
                "--key-file",
                &path(&key_file),
                "--state-dir",
                &path(&copy_guard),
                "--chain-id",
                "postfiat-crash-c58",
                "--genesis-hash",
                &genesis_hash,
                "--socket",
                &path(&ctrl_sock),
                "--allow-peer-uid",
                &euid.to_string(),
            ])
            .output()
            .expect("run corrupted control signer");
        assert!(
            !output.status.success(),
            "control `{name}` MUST refuse startup"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(expected_code),
            "control `{name}` expected `{expected_code}`, got:\n{stderr}"
        );
    };

    expect_startup_refusal(
        "bad-state-digest",
        |dir| {
            let p = dir.join("state.json");
            let mut val: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
            let d = val["digest"].as_str().unwrap().to_string();
            let flipped = if let Some(rest) = d.strip_prefix('0') {
                format!("1{rest}")
            } else {
                format!("0{}", &d[1..])
            };
            val["digest"] = Value::String(flipped);
            fs::write(&p, serde_json::to_vec(&val).unwrap()).unwrap();
        },
        "validator_signer_state_invalid",
    );
    expect_startup_refusal(
        "bad-wal-digest",
        |dir| {
            let p = dir.join("lanes.wal");
            let raw = fs::read_to_string(&p).unwrap();
            let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
            let mut rec: Value = serde_json::from_str(&lines[0]).unwrap();
            let d = rec["digest"].as_str().unwrap().to_string();
            let flipped = if let Some(rest) = d.strip_prefix('0') {
                format!("1{rest}")
            } else {
                format!("0{}", &d[1..])
            };
            rec["digest"] = Value::String(flipped);
            lines[0] = serde_json::to_string(&rec).unwrap();
            fs::write(&p, format!("{}\n", lines.join("\n"))).unwrap();
        },
        "validator_signer_state_invalid",
    );
    expect_startup_refusal(
        "missing-wal",
        |dir| {
            fs::remove_file(dir.join("lanes.wal")).unwrap();
        },
        "validator_signer_state_invalid",
    );
    expect_startup_refusal(
        "state-perm-0644",
        |dir| {
            fs::set_permissions(dir.join("state.json"), fs::Permissions::from_mode(0o644)).unwrap();
        },
        "validator_signer_state_permissions",
    );
    expect_startup_refusal(
        "wal-perm-0644",
        |dir| {
            fs::set_permissions(dir.join("lanes.wal"), fs::Permissions::from_mode(0o644)).unwrap();
        },
        "validator_signer_state_permissions",
    );

    // Untouched original restarts cleanly, clears volatile poison, enforces prior marks!
    env_guard.set_child(spawn_signer(false, &[]));
    let desc_clean = wait_signer_ready(env_guard.child_mut(), &socket);
    assert!(desc_clean.durable_double_sign_protection);
    let client = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect clean");
    // Conflicting H=1 vote (already signed during C8l) MUST be refused!
    let conflict_h1 = build_consensus_v2_vote_bytes(
        &data_dir,
        "validator-0",
        &pubkey_hex,
        1,
        0,
        ConsensusV2Phase::Prepare,
        "conflicting-after-clean-restart",
    );
    assert!(client
        .sign("validator-0", CONSENSUS_V2_VOTE_CONTEXT, &conflict_h1)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_double_sign"));
    // Next height H=2 succeeds!
    let ok_h2 = build_consensus_v2_vote_bytes(
        &data_dir,
        "validator-0",
        &pubkey_hex,
        2,
        0,
        ConsensusV2Phase::Prepare,
        "clean-h2",
    );
    assert!(!client
        .sign("validator-0", CONSENSUS_V2_VOTE_CONTEXT, &ok_h2)
        .expect("h2 succeeds after clean restart")
        .is_empty());

    drop(env_guard);
}

// ============================================================================
// TEST 4: C6 (C6a-pre, C6a-post, C6a-post-missing transactional + C6b-journal,
//         C6b-state, C6b-history exact physical JSONL rows, C6b-tip)
// ============================================================================
#[test]
fn c6_mid_storage_commit_transactional_and_c6b_history_recovery() {
    let _guard = lock_crash_recovery_test();
    // Part A: Transactional active from height 1 (C6a-pre, C6a-post, C6a-post-missing)
    {
        let mut cluster = CrashCluster::create("c6a", "postfiat-crash-c6a", 1, 4000);
        cluster.start_all();
        let all = [0, 1, 2, 3];

        cluster.submit_transfer_async(cluster.leader(1, 0), "h1-base");
        cluster.wait_height(&all, 1, WAIT_TIMEOUT);

        // C6a-pre on non-leader at H=2
        let target = cluster.non_leader(2, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=2"),
                ("POSTFIAT_CRASH_CASE", "C6a-pre"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(2, 0), "h2-c6a-pre");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6a-pre");
        // Verify tip on stopped target is still H=1 (before redb commit).
        let st_stopped = run_cli_json(&["status", "--data-dir", &path(&cluster.data_dir(target))]);
        assert_eq!(st_stopped["block_height"], 1);
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 2, WAIT_TIMEOUT);

        // C6a-post on non-leader at H=3 (stale sidecar reconciliation)
        let target = cluster.non_leader(3, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=3"),
                ("POSTFIAT_CRASH_CASE", "C6a-post"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(3, 0), "h3-c6a-post");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6a-post");
        // Verify redb committed H=3 while sidecar is still at H=2!
        let sidecar_path = cluster.data_dir(target).join("chain_tip_generation.v1");
        assert!(
            sidecar_path.is_file(),
            "C6a-post expects chain_tip_generation.v1 sidecar to exist"
        );
        let raw_sidecar = fs::read_to_string(&sidecar_path).unwrap();
        let sidecar_json: Value = serde_json::from_str(&raw_sidecar).unwrap();
        assert_eq!(
            sidecar_json["finalized_height"], 2,
            "C6a-post sidecar must still show stale height 2 before reconcile: {sidecar_json}"
        );
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 3, WAIT_TIMEOUT);
        assert!(
            sidecar_path.is_file(),
            "C6a-post sidecar must exist after reconcile"
        );
        let sidecar_json: Value =
            serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
        assert_eq!(
            sidecar_json["finalized_height"], 3,
            "C6a-post sidecar must reconcile to height 3: {sidecar_json}"
        );

        // C6a-post-missing at H=4 (delete sidecar while stopped, restart reconciles)
        let target = cluster.non_leader(4, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=4"),
                ("POSTFIAT_CRASH_CASE", "C6a-post-missing"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(4, 0), "h4-c6a-post-missing");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6a-post-missing");
        let _ = fs::remove_file(cluster.data_dir(target).join("chain_tip_generation.v1"));
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 4, WAIT_TIMEOUT);

        // H=5 unarmed commit proves target still votes cleanly after recovery.
        cluster.submit_transfer_async(cluster.leader(5, 0), "h5-after-c6a");
        cluster.wait_height(&all, 5, WAIT_TIMEOUT);
        cluster.verify_offline_parity_all(5);
    }

    // Part B: Pre-activation dual-write journal fixture (activation=10):
    //         C6b-journal (H=1), C6b-state (H=2), C6b-history (H=3), C6b-tip (H=4), unarmed (H=5)
    {
        let mut cluster = CrashCluster::create("c6b", "postfiat-crash-c6b", 10, 4000);
        cluster.start_all();
        let all = [0, 1, 2, 3];

        // H=1: C6b-journal
        let target = cluster.non_leader(1, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=1"),
                ("POSTFIAT_CRASH_CASE", "C6b-journal"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(1, 0), "h1-c6b-journal");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6b-journal");
        assert!(cluster
            .data_dir(target)
            .join("ordered_commit_journal.json")
            .is_file());
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 1, WAIT_TIMEOUT);
        assert!(!cluster
            .data_dir(target)
            .join("ordered_commit_journal.json")
            .exists());

        // H=2: C6b-state
        let target = cluster.non_leader(2, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=2"),
                ("POSTFIAT_CRASH_CASE", "C6b-state"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(2, 0), "h2-c6b-state");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6b-state");
        assert!(cluster
            .data_dir(target)
            .join("ordered_commit_journal.json")
            .is_file());
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 2, WAIT_TIMEOUT);

        // H=3: C6b-history (CRITICAL: stopped deltas == (r,1,1,0), replayed == (r,1,1,1)!)
        let target = cluster.non_leader(3, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        let parent_counts = physical_jsonl_counts(&cluster.data_dir(target));
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=3"),
                ("POSTFIAT_CRASH_CASE", "C6b-history"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(3, 0), "h3-c6b-history");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6b-history");
        // Inspect raw stopped files BEFORE any recovering reader runs!
        let journal_path = cluster.data_dir(target).join("ordered_commit_journal.json");
        assert!(
            journal_path.is_file(),
            "C6b-history must leave journal on disk"
        );
        let target_store = NodeStore::new(cluster.data_dir(target));
        let journal_raw = target_store
            .read_ordered_commit_journal_raw()
            .expect("read authenticated journal")
            .expect("journal present");
        let journal_val: Value = serde_json::from_str(&journal_raw).expect("parse journal json");
        assert_eq!(journal_val["height"], 3);
        let r = journal_val["receipt_delta"]
            .as_array()
            .expect("receipt_delta")
            .len();
        assert!(r > 0, "C6b-history requires r > 0 receipts");
        let stopped_tip = target_store
            .read_chain_tip()
            .expect("read stopped chain tip");
        assert_eq!(
            stopped_tip.height, 2,
            "C6b-history stopped chain_tip.json must remain at H-1=2"
        );
        let stopped_counts = physical_jsonl_counts(&cluster.data_dir(target));
        let stopped_delta = [
            stopped_counts[0] - parent_counts[0],
            stopped_counts[1] - parent_counts[1],
            stopped_counts[2] - parent_counts[2],
            stopped_counts[3] - parent_counts[3],
        ];
        assert_eq!(
            stopped_delta,
            [r, 1, 1, 0],
            "C6b-history stopped physical JSONL delta must be (r,1,1,0)"
        );

        // Restart target alone -> journal replay MUST produce EXACTLY (r,1,1,1) physical rows!
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 3, WAIT_TIMEOUT);
        // Read status twice per Section 3.8
        let st1 = cluster.rpc_status_tip(target);
        let st2 = cluster.rpc_status_tip(target);
        assert_eq!(st1, st2);
        assert_eq!(st1.0, 3);
        assert!(
            !journal_path.exists(),
            "journal must be removed after replay"
        );
        let replayed_counts = physical_jsonl_counts(&cluster.data_dir(target));
        let replayed_delta = [
            replayed_counts[0] - parent_counts[0],
            replayed_counts[1] - parent_counts[1],
            replayed_counts[2] - parent_counts[2],
            replayed_counts[3] - parent_counts[3],
        ];
        assert_eq!(
            replayed_delta,
            [r, 1, 1, 1],
            "C6b-history replay MUST append exactly once (zero duplicate physical JSONL rows!)"
        );

        // H=4: C6b-tip (already_committed branch rebinds checkpoints & finishes transactional copy)
        let target = cluster.non_leader(4, 0);
        cluster.stop_rpc(target);
        cluster.stop_node_sigterm(target);
        let parent_counts_h4 = physical_jsonl_counts(&cluster.data_dir(target));
        cluster.start_node(
            target,
            &[
                ("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit:height=4"),
                ("POSTFIAT_CRASH_CASE", "C6b-tip"),
            ],
        );
        cluster.submit_transfer_async(cluster.leader(4, 0), "h4-c6b-tip");
        let m = cluster.wait_node_sigkill(target, "mid_storage_commit", WAIT_TIMEOUT);
        assert_eq!(m["case"], "C6b-tip");
        let journal_h4 = cluster.data_dir(target).join("ordered_commit_journal.json");
        assert!(journal_h4.is_file());
        let target_store_h4 = NodeStore::new(cluster.data_dir(target));
        let journal_h4_raw = target_store_h4
            .read_ordered_commit_journal_raw()
            .expect("read authenticated h4 journal")
            .expect("h4 journal present");
        let journal_h4_val: Value = serde_json::from_str(&journal_h4_raw).unwrap();
        let r4 = journal_h4_val["receipt_delta"].as_array().unwrap().len();
        let stopped_tip_h4 = target_store_h4.read_chain_tip().expect("read h4 tip");
        assert_eq!(
            stopped_tip_h4.height, 4,
            "C6b-tip must have written tip H=4"
        );
        cluster.clear_marker_node(target, "mid_storage_commit");
        cluster.start_node(target, &[]);
        cluster.start_rpc(target);
        cluster.wait_height(&all, 4, WAIT_TIMEOUT);
        let replayed_h4 = physical_jsonl_counts(&cluster.data_dir(target));
        assert_eq!(
            [
                replayed_h4[0] - parent_counts_h4[0],
                replayed_h4[1] - parent_counts_h4[1],
                replayed_h4[2] - parent_counts_h4[2],
                replayed_h4[3] - parent_counts_h4[3],
            ],
            [r4, 1, 1, 1],
            "C6b-tip replay must not duplicate history rows"
        );

        // H=5 unarmed commit before offline parity verification
        cluster.submit_transfer_async(cluster.leader(5, 0), "h5-after-c6b");
        cluster.wait_height(&all, 5, WAIT_TIMEOUT);
        cluster.verify_offline_parity_all(5);
    }
}

// ============================================================================
// TEST 5: C7 — Simultaneous f=1 kills (progress), f+1=2 kills (quorum halt),
//         and full restore (catch-up + both killed validators proposing again)
// ============================================================================
#[test]
fn c7_simultaneous_f_kills_quorum_loss_and_full_restore() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("c7", "postfiat-crash-c7", 1, 3500);
    cluster.start_all();
    let all = [0, 1, 2, 3];

    // H=1 baseline
    cluster.submit_transfer_async(cluster.leader(1, 0), "h1-base");
    cluster.wait_height(&all, 1, WAIT_TIMEOUT);

    // --- C7f: Kill f=1 validator (the H=2 v=0 leader!) and its signer simultaneously ---
    let victim1 = cluster.leader(2, 0);
    let st_n1 = cluster.kill_node_sigkill(victim1);
    let st_s1 = cluster.kill_signer_sigkill(victim1);
    assert_eq!(st_n1.signal(), Some(libc::SIGKILL));
    assert_eq!(st_s1.signal(), Some(libc::SIGKILL));

    let survivors_f: Vec<_> = all.into_iter().filter(|&i| i != victim1).collect();
    // Remaining 3/4 quorum must advance H=2 (via view change!), H=3, and H=4!
    for h in 2..=4 {
        let submitter = survivors_f[0];
        cluster.submit_transfer_async(submitter, &format!("h{h}-c7f"));
        cluster.wait_height(&survivors_f, h, WAIT_TIMEOUT);
    }

    // --- C7plus: Kill a 2nd validator + its signer (f+1=2 down, below quorum q=3) ---
    let victim2 = survivors_f[0];
    let st_n2 = cluster.kill_node_sigkill(victim2);
    let st_s2 = cluster.kill_signer_sigkill(victim2);
    assert_eq!(st_n2.signal(), Some(libc::SIGKILL));
    assert_eq!(st_s2.signal(), Some(libc::SIGKILL));
    let survivors_2: Vec<_> = survivors_f.into_iter().filter(|&i| i != victim2).collect();
    assert_eq!(survivors_2.len(), 2);

    // Submit a transfer to a live survivor -> MUST NOT commit across >2 view timeouts!
    cluster.submit_transfer_async(survivors_2[0], "h5-during-quorum-loss");
    let halt_end = Instant::now() + Duration::from_millis(7500);
    while Instant::now() < halt_end {
        for &s in &survivors_2 {
            let (h, _, _) = cluster.rpc_status_tip(s);
            assert_eq!(
                h, 4,
                "validator-{s} committed height {h} while f+1=2 validators were dead!"
            );
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    // --- Restore both signers (NO --initialize-state) then both nodes in parallel ---
    cluster.start_signer(victim1, false, &[]);
    cluster.start_signer(victim2, false, &[]);
    let p1 = cluster.spawn_node_only(victim1, &[]);
    let p2 = cluster.spawn_node_only(victim2, &[]);
    cluster.wait_nodes_ready(&[(victim1, p1), (victim2, p2)]);

    // Committee must catch up, commit H=5, and converge across all 4 validators!
    let tip5 = cluster.wait_height(&all, 5, WAIT_TIMEOUT);
    assert_eq!(tip5.0, 5);

    // Continue committing blocks (up to 2*n = 8 more heights) until BOTH killed validators
    // successfully propose and commit a new block!
    let mut proposed_by_victims = BTreeSet::new();
    let mut current_h = 5u64;
    for step in 1..=(2 * VALIDATORS as u64) {
        current_h += 1;
        cluster.submit_transfer_async(0, &format!("h{current_h}-post-restore-{step}"));
        cluster.wait_height(&all, current_h, WAIT_TIMEOUT);
        let blocks = run_cli_json(&["blocks", "--data-dir", &path(&cluster.data_dir(0))]);
        if let Some(b) = blocks
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["header"]["height"] == current_h)
        {
            if let Some(proposer) = b["header"]["proposer"].as_str() {
                if proposer == cluster.validators[victim1] {
                    proposed_by_victims.insert(victim1);
                }
                if proposer == cluster.validators[victim2] {
                    proposed_by_victims.insert(victim2);
                }
            }
        }
        if proposed_by_victims.len() == 2 {
            break;
        }
    }
    assert_eq!(
        proposed_by_victims.len(),
        2,
        "both killed validators ({victim1}, {victim2}) must propose again within 2*n heights; got {proposed_by_victims:?}"
    );

    cluster.verify_offline_parity_all(current_h);
}

// ============================================================================
// NFT finality
// ============================================================================
#[test]
fn nft_loop_concurrent_issuers_receive_their_own_receipts() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("nftrace", "postfiat-loop-nft-race", 1, 3500);
    cluster.rpc_finality_only = true;
    cluster.start_all();
    let other = nft::new_issuer();
    cluster.submit_transfer_to(
        0,
        "fund-issuer",
        &other.address,
        "mempool_submit_signed_transfer_finality",
    );
    cluster.wait_height(&[0, 1, 2, 3], 1, WAIT_TIMEOUT);
    let port = cluster.rpc_ports[0];
    let mints = [&cluster.faucet, &other]
        .map(|issuer| nft::signed_mint(issuer, port, &other.address, "RACE", 1));
    let replies = nft::submit_concurrently(port, &mints);
    for (mint, reply) in mints.iter().zip(replies) {
        let id = postfiat_execution::nft_transaction_tx_id(mint);
        let result = reply
            .result
            .unwrap_or_else(|| panic!("mint failed: {:?}", reply.error));
        assert_eq!(result["tx_id"], id);
        assert_eq!(result["finality"]["receipt"]["tx_id"], id);
        assert_eq!(result["finality"]["receipt"]["accepted"], true);
    }
}

#[test]
fn nft_loop_only_reports_admitted_ids_pending_without_quorum() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("nftwait", "postfiat-loop-nft-wait", 1, 3500);
    cluster.rpc_finality_only = true;
    // A real loop, but no quorum. A short RPC deadline leaves the queue intact.
    let node = cluster.non_leader(1, 0);
    cluster.start_signer(node, true, &[]);
    cluster.start_node(node, &[]);
    cluster.start_rpc_with_env(
        node,
        &[("POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS", "100")],
    );
    let port = cluster.rpc_ports[node];
    let issuer = &cluster.faucet;
    let first = nft::signed_mint(issuer, port, &issuer.address, "WAIT", 1);
    let conflict = nft::signed_mint(issuer, port, &issuer.address, "WAIT", 2);
    nft::assert_pending(&nft::submit(port, &first), &first);
    nft::assert_pending(&nft::submit(port, &first), &first);
    nft::assert_rejected(&nft::submit(port, &conflict));
    let mut next = conflict.unsigned;
    next.sequence = first.unsigned.sequence + 1;
    let next = nft::sign(issuer, next);
    nft::assert_pending(&nft::submit(port, &next), &next);
    assert_eq!(cluster.rpc_status_tip(node).0, 0);
    let pool = NodeStore::new(cluster.data_dir(node))
        .read_mempool()
        .unwrap();
    let ids: Vec<_> = pool
        .pending_nft_transactions
        .into_iter()
        .map(|entry| entry.tx_id)
        .collect();
    assert_eq!(
        ids,
        [&first, &next].map(postfiat_execution::nft_transaction_tx_id)
    );
}

/// An NFT mint sent to `mempool_submit_signed_nft_transaction_finality` is
/// finalized by the validator block loop and readable on every validator.
///
/// The RPC servers run as the live chain's do: `--allow-mempool-submit-finality`
/// without `--allow-mempool-submit`. Under those flags the plain
/// `mempool_submit_signed_nft_transaction` is refused, which before this method
/// existed left no way to submit an NFT transaction from outside.
#[test]
fn nft_mint_is_finalized_through_the_finality_submit_method() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("nftfin", "postfiat-nft-finality", 1, 3500);
    cluster.rpc_finality_only = true;
    cluster.start_all();
    let all = [0, 1, 2, 3];
    // Not the proposer of the block the mint lands in: the loop shares the transaction.
    let submitter = cluster.non_leader(2, 0);
    let port = cluster.rpc_ports[submitter];
    let raw = |method: &str, params: Value| {
        local_chain::rpc_call_raw(port, &RpcRequest::new(method, method, params))
    };

    // The plain method stays closed under these flags.
    let plain = raw("mempool_submit_signed_nft_transaction", json!({}));
    assert_eq!(
        plain.error.as_ref().map(|error| error.code.as_str()),
        Some("rpc_method_not_allowed"),
        "{plain:?}"
    );
    // The finality method is served: with no transaction it says exactly what is missing.
    // A client can ask this to learn, without submitting anything, that NFT submits are on.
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

    // The chain mints only to an account that exists, so the owner is created first, by a
    // transfer through the finality method of its own family.
    let issuer = cluster.faucet.address.clone();
    let owner = format!("pf{}", "4".repeat(40));
    cluster.submit_transfer_to(
        submitter,
        "create-owner",
        &owner,
        "mempool_submit_signed_transfer_finality",
    );
    cluster.wait_height(&all, 1, WAIT_TIMEOUT);
    let collection_id = "FINALITY-SUBMIT-TEST";
    // A migrated serial has bit 63 set; it must survive the JSON round trip.
    let serial = (1u64 << 63) | 0x1234_5678;
    let signed = nft::signed_mint(&cluster.faucet, port, &owner, collection_id, serial);
    let signed_json = serde_json::to_string(&signed).unwrap();

    let response = raw(
        "mempool_submit_signed_nft_transaction_finality",
        json!({ "signed_nft_transaction_json": signed_json }),
    );
    let result = response
        .result
        .unwrap_or_else(|| panic!("nft finality submit failed: {:?}", response.error));
    assert_eq!(
        result["schema"],
        "postfiat-rpc-mempool-submit-signed-nft-transaction-finality-v1"
    );
    assert_eq!(result["finality"]["confirmed"], true, "{result}");
    assert_eq!(result["finality"]["receipt"]["accepted"], true, "{result}");
    // The id is the transaction's own, derived here, not only consistent inside the answer.
    let tx_id = postfiat_execution::nft_transaction_tx_id(&signed);
    assert_eq!(result["tx_id"], tx_id.as_str());
    assert_eq!(result["finality"]["receipt"]["tx_id"], tx_id.as_str());
    // The block was proposed by another validator than the one that took the request: the
    // transaction reached it through the loop's sharing.
    let block_proposer = result["finality"]["block"]["header"]["proposer"]
        .as_str()
        .expect("block proposer");
    assert_ne!(block_proposer, cluster.validators[submitter], "{result}");
    let height = result["finality"]["block"]["header"]["height"]
        .as_u64()
        .expect("block height");
    assert_eq!(height, 2);
    cluster.wait_height(&all, height, WAIT_TIMEOUT);

    // Every validator holds the NFT with the owner, serial and metadata that were signed.
    let nft_id = postfiat_types::nft_id(&cluster.chain_id, &issuer, collection_id, serial).unwrap();
    for index in all {
        let info = rpc_call(
            cluster.rpc_ports[index],
            &RpcRequest::new("nft-info", "nft_info", json!({ "nft_id": nft_id })),
        )
        .result
        .unwrap_or_else(|| panic!("nft_info on validator {index}"));
        assert_eq!(info["found"], true, "validator {index}: {info}");
        let nft = &info["nft"];
        assert_eq!(nft["nft_id"], nft_id.as_str(), "validator {index}");
        assert_eq!(nft["owner"], owner.as_str(), "validator {index}");
        assert_eq!(nft["issuer"], issuer.as_str(), "validator {index}");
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

    // Sending the same transaction again answers with the same finality and mints nothing new.
    let again = raw(
        "mempool_submit_signed_nft_transaction_finality",
        json!({ "signed_nft_transaction_json": signed_json }),
    )
    .result
    .expect("a repeat is answered from the committed block");
    assert_eq!(again["tx_id"], tx_id.as_str());
    assert_eq!(again["idempotent_replay"], true, "{again}");
    assert_eq!(again["finality"]["receipt"], result["finality"]["receipt"]);
    assert_eq!(
        again["finality"]["block"]["header"]["block_hash"],
        result["finality"]["block"]["header"]["block_hash"]
    );
    assert_eq!(cluster.rpc_status_tip(submitter).0, height);

    cluster.verify_offline_parity_all(height);
}

#[test]
#[ignore]
fn validator_loop_crash_restart_extended_soak() {
    let cycles: usize = std::env::var("POSTFIAT_CRASH_SOAK_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    for cycle in 0..cycles {
        eprintln!(
            "=== crash-restart extended soak cycle {}/{cycles} ===",
            cycle + 1
        );
        c1_c2_wal_synced_and_signed_pre_send_sigkill_recovery();
        c3_locked_pre_reproposal_and_c4_timeout_qc_recovery();
        c5_mid_lanes_wal_append_and_c8_post_poison_refusal_recovery();
        c6_mid_storage_commit_transactional_and_c6b_history_recovery();
        c7_simultaneous_f_kills_quorum_loss_and_full_restore();
    }
}

const FINALITY_SUBMIT: &str = "mempool_submit_signed_transfer_finality";

#[test]
#[ignore = "local timing run with POSTFIAT_VALIDATOR_SEND_TIMERS=1"]
fn receipt_wait_four_validator_benchmark() {
    let _guard = lock_crash_recovery_test();
    assert_eq!(
        std::env::var("POSTFIAT_VALIDATOR_SEND_TIMERS").as_deref(),
        Ok("1")
    );
    let mut cluster = CrashCluster::create("wait", "postfiat-receipt-wait", 1, 8000);
    cluster.start_all();
    let recipient = format!("pf{}", "2".repeat(40));
    let all = [0, 1, 2, 3];
    cluster.submit_transfer_async(cluster.leader(1, 0), "warmup");
    cluster.wait_height(&all, 1, WAIT_TIMEOUT);
    for height in 2..=19 {
        let leader = cluster.leader(height, 0);
        let held = height >= 14;
        cluster.clear_barriers();
        let release = held.then(|| {
            cluster.hold_barrier("receipt_lease");
            let dir = cluster.barrier_dir.clone();
            std::thread::spawn(move || {
                let deadline = Instant::now() + WAIT_TIMEOUT;
                while !fs::read_dir(&dir).unwrap().flatten().any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("parked-receipt_lease.")
                }) {
                    assert!(Instant::now() < deadline, "no writer at barrier");
                    std::thread::sleep(Duration::from_millis(2));
                }
                std::thread::sleep(Duration::from_millis(850));
                fs::write(dir.join("release-receipt_lease"), b"1").unwrap();
            })
        });
        let request = cluster.transfer_request(leader, "timing", &recipient, FINALITY_SUBMIT);
        let result = rpc_call(cluster.rpc_ports[leader], &request)
            .result
            .unwrap();
        let client_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        assert_eq!(result["finality"]["receipt"]["accepted"], true);
        if let Some(release) = release {
            release.join().unwrap();
        }
        assert_eq!(cluster.wait_height(&all, height, WAIT_TIMEOUT).0, height);
        let events = read_loop_events(&cluster.loop_events_file(leader));
        let find = |name: &str| {
            events
                .iter()
                .find(|e| e["event"] == name && e["height"] == height)
                .unwrap()
        };
        let receipt = find("receipt_confirmed");
        assert_eq!(receipt["tx_id"], result["tx_id"]);
        let certified = find("certified")["certified_ms"].as_u64().unwrap();
        let timings = &find("block")["round_timings_ms"];
        assert_eq!(timings["durable_delivery_jobs"], 3);
        assert_eq!(timings["durable_delivery_jobs_failed"], 0);
        println!(
            "A2 {}",
            json!({
                "height":height, "held":held, "certified_ms":certified,
                "certificate_to_confirm_ms": receipt["receipt_confirmed_ms"].as_u64().unwrap() - certified,
                "certificate_to_client_ms": client_ms - u128::from(certified),
                "jobs_ms": timings["durable_delivery_jobs_ms"], "receipt_wait": receipt["receipt_wait"]
            })
        );
    }
}

#[test]
fn receipt_wait_crash_recovery() {
    let _guard = lock_crash_recovery_test();
    let mut cluster = CrashCluster::create("a2", "postfiat-crash-receipt", 1, 6000);
    cluster.start_all();
    let all = [0, 1, 2, 3];
    cluster.submit_transfer_async(cluster.leader(1, 0), "warmup");
    cluster.wait_height(&all, 1, WAIT_TIMEOUT);
    let recipient = format!("pf{}", "2".repeat(40));
    let mut recovered = Vec::new();
    for case in [
        "A2-before",
        "A2-staging",
        "A2-certificate",
        "A2-job",
        "A2-directory",
        "A2-renamed",
        "A2-renamed-cli",
        "A2-synced",
        "C6a-pre",
        "A2-staged",
        "C6a-post",
        "A2-tip",
    ] {
        let manual_resume = case == "A2-renamed-cli";
        let case = case.strip_suffix("-cli").unwrap_or(case);
        let height = recovered.len() as u64 + 2;
        let leader = cluster.leader(height, 0);
        let cutpoint = if case.starts_with("A2") {
            "receipt_release"
        } else {
            "mid_storage_commit"
        };
        cluster.stop_node_sigterm(leader);
        cluster.start_node(
            leader,
            &[
                (
                    "POSTFIAT_CRASH_CUTPOINT",
                    &format!("{cutpoint}:height={height}"),
                ),
                ("POSTFIAT_CRASH_CASE", case),
            ],
        );
        let request = cluster.transfer_request(leader, case, &recipient, FINALITY_SUBMIT);
        let port = cluster.rpc_ports[leader];
        let first = std::thread::scope(|scope| {
            let waiting = scope.spawn(|| rpc_call(port, &request).result.unwrap());
            let marker = cluster.wait_node_sigkill(leader, cutpoint, WAIT_TIMEOUT);
            assert_eq!(marker["case"], case);
            let dir = cluster.data_dir(leader);
            let certificate = fs::read_dir(dir.join("validator-loop/rounds"))
                .unwrap()
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(&format!("h{height}-v0-"))
                })
                .find_map(|entry| fs::read(entry.path().join("round/block-certificate.json")).ok())
                .expect("certificate before outbox");
            let cert: Value = serde_json::from_slice(&certificate).unwrap();
            let block_id = &cert["consensus_v2_commit"]["proposal"]["block"]["block_id"];
            assert!(block_id.is_string());
            let mut published_ids = Vec::new();
            // Before local apply every peer must already have a complete
            // job for this exact certificate. Ignore staging directories.
            if matches!(
                case,
                "A2-renamed" | "A2-synced" | "C6a-pre" | "A2-staged" | "C6a-post" | "A2-tip"
            ) {
                let mut peers = BTreeSet::new();
                for entry in fs::read_dir(dir.join("certified-send-outbox"))
                    .unwrap()
                    .flatten()
                {
                    let job_dir = entry.path();
                    let Ok(bytes) = fs::read(job_dir.join("job.json")) else {
                        continue;
                    };
                    let job: Value = serde_json::from_slice(&bytes).unwrap();
                    if job["block_height"] == height {
                        assert_eq!(job["job_id"], entry.file_name().to_str().unwrap());
                        assert_eq!(
                            fs::read(job_dir.join("certificate.json")).unwrap(),
                            certificate
                        );
                        assert!(job_dir.join("batch.json").is_file());
                        // Force one missing rename in the pre-directory-sync
                        // case even on filesystems that keep all three.
                        if case == "A2-renamed" && peers.is_empty() {
                            fs::rename(&job_dir, cluster.root.join(format!("lost-{height}")))
                                .unwrap();
                        }
                        published_ids.push(entry.file_name());
                        assert!(peers.insert(job["target"].as_str().unwrap().to_owned()));
                    }
                }
                assert_eq!(
                    peers,
                    all.into_iter()
                        .filter(|&i| i != leader)
                        .map(|i| cluster.validators[i].clone())
                        .collect()
                );
            }
            let stopped = NodeStore::new(&dir).read_chain_tip().unwrap();
            assert_eq!(
                stopped.height,
                if matches!(case, "C6a-post" | "A2-tip") {
                    height
                } else {
                    height - 1
                }
            );
            if stopped.height < height {
                assert!(
                    !waiting.is_finished(),
                    "RPC returned before commit at {case}"
                );
            }
            cluster.clear_marker_node(leader, cutpoint);
            if manual_resume {
                // The standalone CLI has no signing key in this socket-only
                // fixture. It must still rebuild all jobs and apply locally,
                // leaving delivery to the restarted validator.
                let output = Command::new(node_bin())
                    .args([
                        "transport-certified-send-outbox-resume",
                        "--data-dir",
                        &path(&dir),
                        "--topology",
                        &path(&cluster.topology),
                        "--max-jobs",
                        "1",
                    ])
                    .output()
                    .unwrap();
                let report: Value = serde_json::from_slice(&output.stdout)
                    .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
                assert!(!output.status.success(), "{report}");
                assert_eq!(report["attempted"], 1, "{report}");
                assert_eq!(report["pending"], 3, "{report}");
                assert_eq!(
                    NodeStore::new(&dir).read_chain_tip().unwrap().height,
                    height
                );
            }
            cluster.start_node(leader, &[]);
            assert_eq!(cluster.wait_height(&all, height, WAIT_TIMEOUT).0, height);
            // Convergence alone can hide a dead outbox: another view can
            // certify the same payload. Check every original job, including
            // the removed one, for its own durable acknowledgement.
            let outbox = dir.join("certified-send-outbox");
            let deadline = Instant::now() + WAIT_TIMEOUT;
            for id in published_ids {
                loop {
                    let record = fs::read(outbox.join(&id).join("job.json"))
                        .or_else(|_| fs::read(outbox.join("completed").join(&id).join("job.json")))
                        .ok()
                        .map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap());
                    if let Some(job) = &record {
                        if job["completed"] == true {
                            assert_eq!(job["ack"]["block_height"], height);
                            assert_eq!(job["ack"]["block_tip_hash"], job["block_hash"]);
                            assert_eq!(job["ack"]["state_root"], job["expected_state_root"]);
                            break;
                        }
                    }
                    assert!(
                        Instant::now() < deadline,
                        "unacknowledged {case} {id:?}: {record:?}"
                    );
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let first = waiting.join().unwrap();
            assert_eq!(
                first["finality"]["block"]["header"]["consensus_v2_commit"]["proposal"]["block"]
                    ["block_id"],
                *block_id
            );
            first
        });
        let retry = rpc_call(port, &request).result.unwrap();
        assert_eq!(first["finality"]["receipt"]["accepted"], true);
        assert_eq!(first["finality"]["receipt"], retry["finality"]["receipt"]);
        assert_eq!(first["finality"]["proof_id"], retry["finality"]["proof_id"]);
        recovered.push((
            first["tx_id"].as_str().unwrap().to_owned(),
            first["finality"]["receipt"].clone(),
        ));
        println!("{case} SIGKILL height {height} manual_resume={manual_resume}: four tips agree, retry matches");
    }
    cluster.verify_offline_parity_all(1 + recovered.len() as u64);
    for i in all {
        let store = NodeStore::new(cluster.data_dir(i));
        let _lease = store.transactional_store_lease().unwrap();
        let blocks = store.read_blocks().unwrap().blocks;
        for (tx_id, receipt) in &recovered {
            let rows = store.read_receipts_for_tx_id(tx_id).unwrap().unwrap();
            assert_eq!(serde_json::to_value(rows).unwrap(), json!([receipt]));
            assert_eq!(
                blocks
                    .iter()
                    .flat_map(|b| &b.receipt_ids)
                    .filter(|id| *id == tx_id)
                    .count(),
                1
            );
        }
    }
}
