//! A local chain of N validator processes on loopback, shared by the
//! process tests that finalize real blocks: `validator_signer_six_chain`
//! (six validators, each signing through its own signer process) and
//! `large_validator_chains` (11, 12, 16 and 25 validators).
//!
//! The chain starts on the transactional store from height 1, so no service
//! needs `--unsafe-devnet-json-storage`. Each validator's data directory holds
//! no validator key: the key of validator `i` is written to
//! `<root>/keys/validator-i.json`, and the caller decides who reads it.
//! Blocks are made the way the live chain makes them: a signed transfer is
//! sent to the height's proposer's `rpc-serve`
//! (`mempool_submit_signed_transfer_finality`), which certifies the block with
//! the other validators' transport services and sends it to all of them.

#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, ml_dsa_65_sign, ML_DSA_65_ALGORITHM};
use postfiat_node::{faucet_key_from_file, DevKeyFile, VALIDATOR_KEYS_FILE};
use postfiat_rpc_sdk::{
    decode_transfer_fee_quote_summary, status_request, transfer_fee_quote_request, RpcRequest,
    RpcResponse,
};
use postfiat_storage::NodeStore;
use postfiat_types::{
    SignedTransfer, UnsignedTransfer, ADDRESS_NAMESPACE, TRANSFER_TRANSACTION_KIND,
};
use serde_json::{json, Value};

/// The binary under test: `POSTFIAT_LOCAL_CHAIN_NODE` (the release workflow
/// passes the release candidate), else the one cargo built for this test.
pub fn node_bin() -> String {
    std::env::var("POSTFIAT_LOCAL_CHAIN_NODE")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_postfiat-node").to_string())
}

pub fn path(p: &Path) -> String {
    p.to_str().expect("UTF-8 path").to_string()
}

/// A temporary directory the validator signer accepts for its guard state:
/// `TMPDIR` when it and every parent can be written only by this user or by
/// root (sticky), otherwise `/tmp`. The signer refuses state under a
/// directory another user could rename, so a group-writable `TMPDIR` would
/// fail the test for the wrong reason.
pub fn signer_safe_temp_dir() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let safe = |dir: &Path| {
        dir.canonicalize().is_ok_and(|dir| {
            dir.ancestors().all(|path| {
                std::fs::metadata(path).is_ok_and(|m| {
                    (m.uid() == uid || m.uid() == 0)
                        && (m.mode() & 0o022 == 0 || (m.uid() == 0 && m.mode() & 0o1000 != 0))
                })
            })
        })
    };
    [std::env::temp_dir(), PathBuf::from("/tmp")]
        .into_iter()
        .find(|dir| safe(dir))
        .expect("neither TMPDIR nor /tmp is safe for signer state")
}

pub fn unique_root(label: &str) -> PathBuf {
    signer_safe_temp_dir().join(format!(
        "pf-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ))
}

/// One running process, its label and its stderr log.
pub struct Process {
    pub label: String,
    pub child: Child,
    pub stderr: PathBuf,
}

pub struct LocalChain {
    pub root: PathBuf,
    pub chain_id: String,
    pub genesis_hash: String,
    /// `validator-0` ... `validator-<n-1>`, in number order.
    pub validators: Vec<String>,
    pub topology: PathBuf,
    pub p2p_ports: Vec<u16>,
    pub rpc_ports: Vec<u16>,
    pub faucet: DevKeyFile,
    pub processes: Vec<Process>,
    pub keep: bool,
}

impl Drop for LocalChain {
    fn drop(&mut self) {
        for process in &mut self.processes {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
        if self.keep || std::thread::panicking() {
            eprintln!("kept the local chain at {}", self.root.display());
        } else {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn copy_dir(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("create copied directory");
    for entry in fs::read_dir(source).expect("read copied directory") {
        let entry = entry.expect("read copied entry");
        let target = destination.join(entry.file_name());
        if entry.file_type().expect("copied entry type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy node file");
        }
    }
}

/// The first of `2 * validators` contiguous loopback ports, all free when
/// probed: `topology-consensus-v2` gives validator `i` the ports
/// `base + 2i` (transport) and `base + 2i + 1` (RPC).
pub fn free_base_port(validators: u32) -> u16 {
    let span = u16::try_from(validators * 2).expect("port span");
    let start = 20_000 + (std::process::id() % 200) as u16 * 128;
    let mut base = start;
    for _ in 0..400 {
        if base.checked_add(span).is_none_or(|end| end > 60_000) {
            base = 20_000;
        }
        let held = (0..span)
            .map(|offset| TcpListener::bind(("127.0.0.1", base + offset)))
            .collect::<Result<Vec<_>, _>>();
        if held.is_ok() {
            return base;
        }
        base += span.max(64);
    }
    panic!("no free run of {span} loopback ports");
}

impl LocalChain {
    /// A chain of `count` validators on the transactional store from height
    /// 1, one data directory per validator under `root`. The binary under
    /// test creates the chain and its topology (`init-consensus-v2`,
    /// `topology-consensus-v2`), so a release candidate is checked by its own
    /// code, not by this test's build of the library.
    pub fn create(root: &Path, chain_id: &str, count: u32) -> Self {
        Self::create_with(root, chain_id, count, 1, |_, _| {})
    }

    /// `create`, with `prepare(seed, keys)` run on the seed data directory
    /// before it is copied to every validator (offline batches that every
    /// validator must hold); `keys` holds one key file per validator.
    /// Consensus v2 starts at `consensus_v2_activation`: offline batches on
    /// the seed need a finality certificate once it is active, so a chain
    /// that `prepare`s offline starts it above the heights `prepare` uses.
    pub fn create_with(
        root: &Path,
        chain_id: &str,
        count: u32,
        consensus_v2_activation: u64,
        prepare: impl FnOnce(&Path, &Path),
    ) -> Self {
        let activation = consensus_v2_activation.to_string();
        fs::create_dir_all(root).expect("chain root");
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root, fs::Permissions::from_mode(0o700)).expect("root mode");
        }
        let seed = root.join("seed");
        let faucet_key_path = root.join("faucet_key.json");
        let local = command_json(&[
            "init-consensus-v2",
            "--data-dir",
            &path(&seed),
            "--chain-id",
            chain_id,
            "--node-id",
            "validator-0",
            "--validators",
            &count.to_string(),
            "--activation-height",
            &activation,
            "--storage-activation-height",
            "1",
            "--faucet-key-output",
            &path(&faucet_key_path),
        ]);
        let genesis_hash = local["genesis_hash"]
            .as_str()
            .expect("genesis hash")
            .to_string();
        let faucet = faucet_key_from_file(&faucet_key_path).expect("faucet key");
        let keys: Value =
            serde_json::from_slice(&fs::read(seed.join(VALIDATOR_KEYS_FILE)).expect("keys"))
                .expect("keys json");
        let key_dir = root.join("keys");
        fs::create_dir_all(&key_dir).expect("key dir");
        let validators = (0..count)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        for validator in &validators {
            let record = keys["validators"]
                .as_array()
                .expect("key records")
                .iter()
                .find(|record| record["node_id"] == validator.as_str())
                .unwrap_or_else(|| panic!("no key for {validator}"))
                .clone();
            let file = key_dir.join(format!("{validator}.json"));
            fs::write(
                &file,
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&json!({ "validators": [record] }))
                        .expect("key json")
                ),
            )
            .expect("write key");
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("key mode");
        }
        prepare(&seed, &key_dir);
        for validator in &validators {
            let data_dir = root.join(validator);
            copy_dir(&seed, &data_dir);
            // No data directory keeps any validator key.
            fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE)).expect("drop shared keys");
            let store = NodeStore::new(&data_dir);
            let mut state = store.read_node_state().expect("node state");
            state.node_id = validator.clone();
            store.write_node_state(&state).expect("node identity");
            for directory in ["readiness", "finality-artifacts"] {
                fs::create_dir_all(data_dir.join(directory)).expect("service directory");
            }
        }
        fs::remove_dir_all(&seed).expect("drop seed");
        fs::create_dir_all(root.join("logs")).expect("log dir");

        let base_port = free_base_port(count);
        let topology = root.join("topology.json");
        let written = command_json(&[
            "topology-consensus-v2",
            "--chain-id",
            chain_id,
            "--validators",
            &count.to_string(),
            "--base-port",
            &base_port.to_string(),
            "--activation-height",
            &activation,
            "--storage-activation-height",
            "1",
            "--output",
            &path(&topology),
        ]);
        assert_eq!(written["genesis_hash"], genesis_hash.as_str(), "{written}");
        let peer = |validator: &String| {
            written["peers"]
                .as_array()
                .expect("peers")
                .iter()
                .find(|peer| peer["node_id"] == validator.as_str())
                .unwrap_or_else(|| panic!("no peer {validator}"))
                .clone()
        };
        let port = |peer: Value, field: &str| {
            u16::try_from(peer[field].as_u64().expect("port")).expect("u16 port")
        };
        let p2p_ports = validators
            .iter()
            .map(|v| port(peer(v), "p2p_port"))
            .collect();
        let rpc_ports = validators
            .iter()
            .map(|v| port(peer(v), "rpc_port"))
            .collect();
        Self {
            root: root.to_path_buf(),
            chain_id: chain_id.to_string(),
            genesis_hash,
            validators,
            topology,
            p2p_ports,
            rpc_ports,
            faucet,
            processes: Vec::new(),
            keep: std::env::var_os("POSTFIAT_KEEP_LOCAL_CHAIN").is_some(),
        }
    }

    pub fn index(&self, validator: &str) -> usize {
        self.validators
            .iter()
            .position(|id| id == validator)
            .unwrap_or_else(|| panic!("unknown validator {validator}"))
    }

    pub fn data_dir(&self, index: usize) -> PathBuf {
        self.root.join(&self.validators[index])
    }

    pub fn key_file(&self, index: usize) -> PathBuf {
        self.root
            .join("keys")
            .join(format!("{}.json", self.validators[index]))
    }

    /// Starts `args[0]` with `args[1..]`; stdout is dropped and stderr kept
    /// under `<root>/logs/<label>.stderr`.
    pub fn spawn(&mut self, label: &str, args: &[String], envs: &[(String, String)]) {
        let logs = self.root.join("logs");
        let stderr = logs.join(format!("{label}.stderr"));
        let child = Command::new(&args[0])
            .args(&args[1..])
            .envs(envs.iter().map(|(key, value)| (key, value)))
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).expect("stderr"))
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label}: {error}"));
        self.processes.push(Process {
            label: label.to_string(),
            child,
            stderr,
        });
    }

    /// Kills the process `label` and waits for it.
    pub fn kill(&mut self, label: &str) {
        let index = self
            .processes
            .iter()
            .position(|process| process.label == label)
            .unwrap_or_else(|| panic!("no process {label}"));
        let mut process = self.processes.remove(index);
        process.child.kill().expect("kill");
        process.child.wait().expect("wait");
    }

    /// Waits until `ready` holds, failing at once when a process exits.
    pub fn wait_for(&mut self, what: &str, timeout: Duration, ready: impl Fn() -> bool) {
        let started = Instant::now();
        while !ready() {
            for process in &mut self.processes {
                if let Some(exit) = process.child.try_wait().expect("child status") {
                    let log = fs::read_to_string(&process.stderr).unwrap_or_default();
                    let tail = log.lines().rev().take(5).collect::<Vec<_>>();
                    panic!(
                        "{} exited ({exit}) before {what} was ready: {tail:?}",
                        process.label
                    );
                }
            }
            assert!(started.elapsed() < timeout, "{what} not ready");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Key-file mode (local test networks only): puts validator `index`'s
    /// own key, and no other, at `<data-dir>/validator_keys.json`. rpc-serve
    /// signs the transport envelopes of its vote requests with the key there
    /// whatever `--finality-key-file` names; socket mode needs no file.
    pub fn place_key_in_data_dir(&self, index: usize) -> PathBuf {
        let file = self.data_dir(index).join(VALIDATOR_KEYS_FILE);
        fs::copy(self.key_file(index), &file).expect("place key");
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("key mode");
        file
    }

    /// `transport-validator-serve` arguments for validator `index` signing
    /// with the key file in its data directory (`place_key_in_data_dir`).
    pub fn transport_args_with_key_file(&self, index: usize) -> Vec<String> {
        self.transport_args_with_connection_limit(index, 1000)
    }

    pub fn transport_args_with_connection_limit(
        &self,
        index: usize,
        max_connections: usize,
    ) -> Vec<String> {
        let data_dir = self.data_dir(index);
        vec![
            node_bin(),
            "transport-validator-serve".to_string(),
            "--unsafe-devnet-file-signer".to_string(),
            "--data-dir".to_string(),
            path(&data_dir),
            "--topology".to_string(),
            path(&self.topology),
            "--key-file".to_string(),
            path(&data_dir.join(VALIDATOR_KEYS_FILE)),
            "--vote-dir".to_string(),
            path(&data_dir.join("transport_votes")),
            "--max-connections".to_string(),
            max_connections.to_string(),
            "--timeout-ms".to_string(),
            "120000".to_string(),
            "--event-log".to_string(),
            path(
                &self
                    .root
                    .join(format!("logs/transport-{index}.events.ndjson")),
            ),
        ]
    }

    /// `rpc-serve` arguments for validator `index` signing with the key file
    /// in its data directory (`place_key_in_data_dir`).
    pub fn rpc_args_with_key_file(&self, index: usize) -> Vec<String> {
        let data_dir = self.data_dir(index);
        let key = path(&data_dir.join(VALIDATOR_KEYS_FILE));
        vec![
            node_bin(),
            "rpc-serve".to_string(),
            "--data-dir".to_string(),
            path(&data_dir),
            "--spool-dir".to_string(),
            path(&data_dir.join("runtime/rpc-spool")),
            "--ready-file".to_string(),
            path(&self.rpc_ready_file(index)),
            "--bind-host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            self.rpc_ports[index].to_string(),
            "--max-requests".to_string(),
            "100000".to_string(),
            "--timeout-ms".to_string(),
            "120000".to_string(),
            "--child-timeout-ms".to_string(),
            "120000".to_string(),
            "--allow-mempool-submit-finality".to_string(),
            "--finality-topology".to_string(),
            path(&self.topology),
            "--finality-key-file".to_string(),
            key.clone(),
            "--finality-proposal-key-file".to_string(),
            key,
            "--finality-artifact-root".to_string(),
            path(&data_dir.join("finality-artifacts")),
            "--finality-timeout-ms".to_string(),
            "120000".to_string(),
            "--finality-send-retries".to_string(),
            "4".to_string(),
            "--finality-retry-backoff-ms".to_string(),
            "100".to_string(),
            // A slow runner with 25 validators on few cores can take longer
            // than the 20 s default for one vote phase.
            "--finality-vote-phase-deadline-ms".to_string(),
            "60000".to_string(),
            "--finality-quorum-early-full-propagation".to_string(),
            "--keep-alive".to_string(),
            "--event-log".to_string(),
            path(&self.root.join(format!("logs/rpc-{index}.events.ndjson"))),
        ]
    }

    pub fn rpc_ready_file(&self, index: usize) -> PathBuf {
        self.data_dir(index).join("readiness/rpc.ready.json")
    }

    /// The file the transport service writes once it listens.
    pub fn transport_ready_file(&self, index: usize) -> PathBuf {
        self.data_dir(index)
            .join("readiness/transport-validator.ready.json")
    }

    /// The transport service's environment, as the generated unit's: it
    /// starts only after the shielded verifiers are warm, then writes its
    /// ready file.
    pub fn transport_env(&self, index: usize) -> Vec<(String, String)> {
        let mut env = [
            "POSTFIAT_PREWARM_SHIELDED_VERIFIER",
            "POSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER",
            "POSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER",
        ]
        .map(|name| (name.to_string(), "1".to_string()))
        .to_vec();
        env.push((
            "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE".to_string(),
            path(&self.transport_ready_file(index)),
        ));
        env
    }

    /// The node's own answer for the proposer of `height` at view 0.
    pub fn proposer(&self, height: u64) -> usize {
        let report = command_json(&[
            "block-proposer",
            "--data-dir",
            &path(&self.data_dir(0)),
            "--height",
            &height.to_string(),
            "--view",
            "0",
        ]);
        self.index(report["proposer"].as_str().expect("proposer"))
    }

    /// The validator's tip, read with the `status` command from its data
    /// directory: (height, tip hash, state root).
    pub fn tip(&self, index: usize) -> (u64, String, String) {
        let report = command_json(&["status", "--data-dir", &path(&self.data_dir(index))]);
        (
            report["block_height"].as_u64().expect("height"),
            report["block_tip_hash"].as_str().expect("tip").to_string(),
            report["state_root"].as_str().expect("root").to_string(),
        )
    }

    /// Waits until every validator in `indexes` holds `expected`.
    pub fn wait_tips(
        &self,
        indexes: &[usize],
        expected: &(u64, String, String),
        timeout: Duration,
    ) {
        let started = Instant::now();
        loop {
            let observed = indexes
                .iter()
                .map(|index| (*index, self.tip(*index)))
                .collect::<Vec<_>>();
            if observed.iter().all(|(_, tip)| tip == expected) {
                return;
            }
            assert!(
                started.elapsed() < timeout,
                "validators did not reach {expected:?}: {observed:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sends one faucet transfer to the proposer of the next height through
    /// its `rpc-serve` and returns the finality result and the new tip.
    pub fn finalize_transfer(&self, label: &str, amount: u64) -> (Value, (u64, String, String)) {
        let (mut result, tip) = self.finalize_transfer_report(label, amount);
        (result["finality"].take(), tip)
    }

    /// Includes the RPC's round report path for callers measuring block apply.
    pub fn finalize_transfer_report(
        &self,
        label: &str,
        amount: u64,
    ) -> (Value, (u64, String, String)) {
        let parent = self.tip(0).0;
        let height = parent + 1;
        let proposer = self.proposer(height);
        let port = self.rpc_ports[proposer];
        let recipient = format!("pf{}", "1".repeat(40));
        let quote = decode_transfer_fee_quote_summary(&rpc_call(
            port,
            &transfer_fee_quote_request(
                format!("{label}-quote"),
                self.faucet.address.clone(),
                recipient,
                amount,
                None,
            ),
        ))
        .expect("transfer quote");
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
            sequence: quote.sequence,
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
        let response = rpc_call(
            port,
            &RpcRequest::new(
                format!("{label}-finality"),
                "mempool_submit_signed_transfer_finality",
                json!({ "signed_transfer_json": serde_json::to_string(&signed).expect("json") }),
            ),
        );
        let result = response.result.expect("finality result");
        let finality = &result["finality"];
        assert_eq!(finality["confirmed"], true, "{label}: {finality}");
        assert_eq!(finality["receipt"]["accepted"], true, "{label}: {finality}");
        let tip = (
            finality["block"]["header"]["height"]
                .as_u64()
                .expect("block height"),
            finality["block"]["header"]["block_hash"]
                .as_str()
                .expect("block hash")
                .to_string(),
            finality["tip_state_root"]
                .as_str()
                .expect("state root")
                .to_string(),
        );
        assert_eq!(tip.0, height, "{label}");
        (result, tip)
    }
}

pub fn command_json(args: &[&str]) -> Value {
    let output = Command::new(node_bin())
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("spawn postfiat-node {args:?}: {error}"));
    assert!(
        output.status.success(),
        "postfiat-node {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("command JSON")
}

pub fn rpc_call_raw(port: u16, request: &RpcRequest) -> RpcResponse {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stream = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => break stream,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => panic!("connect RPC port {port}: {error}"),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(300)))
        .expect("read timeout");
    let mut line = serde_json::to_vec(request).expect("request");
    line.push(b'\n');
    stream.write_all(&line).expect("write");
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .expect("read");
    serde_json::from_str(&response).expect("response json")
}

pub fn rpc_call(port: u16, request: &RpcRequest) -> RpcResponse {
    let response = rpc_call_raw(port, request);
    assert!(
        response.ok,
        "RPC {} failed: {:?}",
        request.method, response.error
    );
    response
}

/// `status`, asked again for up to 30 s while the node answers that its
/// store is busy (a sibling service holds the writer lease for a moment).
pub fn rpc_status(port: u16) -> Value {
    let started = std::time::Instant::now();
    loop {
        let request = status_request("status");
        let response = rpc_call_raw(port, &request);
        if response.ok {
            return response.result.expect("status result");
        }
        let error = format!("{:?}", response.error);
        assert!(
            error.contains("storage_writer_busy") && started.elapsed() < Duration::from_secs(30),
            "RPC status failed: {error}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn raw_rpc(port: u16, method: &str, params: Value) -> Value {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC");
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .expect("read timeout");
    let mut line = serde_json::to_vec(&json!({
        "version": "postfiat-local-rpc-v1",
        "id": method,
        "method": method,
        "params": params,
    }))
    .expect("request");
    line.push(b'\n');
    stream.write_all(&line).expect("write");
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .expect("read");
    serde_json::from_str(&response).expect("response json")
}
