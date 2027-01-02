//! Six validators in one process, each running the transport service and the
//! validator block loop, with no proxy or outside coordinator:
//! (a) transactions submitted to random validators finalise in few blocks,
//! (b) an idle network makes empty heartbeat blocks on its own,
//! (c) a dead proposer is skipped by the validators' own timers,
//! (d) in each, no two validators hold different blocks at one height.

use super::*;

#[cfg(all(feature = "new-devnet-accounts", debug_assertions, target_os = "linux"))]
pub(crate) fn start_heartbeat_policy(dir: &Path) {
    register_inbox(dir, 60_000, 0).unwrap();
}
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use postfiat_node::DevKeyFile;
use postfiat_types::SignedTransfer;

const VALIDATORS: usize = 6;
const CHAIN_ID: &str = "postfiat-validator-loop-test";

/// One six-validator network at a time: the rounds are CPU-bound.
static VALIDATOR_LOOP_TEST_LOCK: Mutex<()> = Mutex::new(());

struct RunningValidator {
    shutdown: Arc<AtomicBool>,
    serve: thread::JoinHandle<Result<TransportValidatorServeReport, String>>,
    looper: thread::JoinHandle<Result<ValidatorLoopReport, String>>,
}

struct LoopTestNet {
    root: PathBuf,
    data_dirs: Vec<PathBuf>,
    topology_file: PathBuf,
    rpc_base_port: u16,
    listeners: Vec<Option<TcpListener>>,
    rpc_listeners: Vec<Option<TcpListener>>,
    running: Vec<Option<RunningValidator>>,
    validator_ids: Vec<String>,
}

fn reserve_ports(count: usize) -> (u16, Vec<TcpListener>, Vec<TcpListener>) {
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .subsec_nanos() as u16;
    for offset in 0..512u16 {
        let base = 30_000u16 + (seed.wrapping_add(offset.wrapping_mul(7)) % 20_000);
        let rpc_base = base.saturating_add(100);
        let listeners = (0..count)
            .map(|index| TcpListener::bind(("127.0.0.1", base + index as u16 * 2)))
            .collect::<io::Result<Vec<_>>>();
        let Ok(listeners) = listeners else { continue };
        let rpc_listeners = (0..count)
            .map(|index| TcpListener::bind(("127.0.0.1", rpc_base + index as u16)))
            .collect::<io::Result<Vec<_>>>();
        if let Ok(rpc_listeners) = rpc_listeners {
            return (base, listeners, rpc_listeners);
        }
    }
    panic!("could not reserve {count} local transport ports");
}

impl LoopTestNet {
    fn create(label: &str) -> Self {
        Self::with_compact_activation(label, None)
    }

    fn with_compact_activation(label: &str, compact_height: Option<u64>) -> Self {
        Self::sized(label, compact_height, VALIDATORS)
    }

    fn sized(label: &str, compact_height: Option<u64>, count: usize) -> Self {
        let root = std::env::temp_dir().join(format!(
            "postfiat-validator-loop-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let genesis_file = root.join("test-genesis.json");
        let mut genesis = postfiat_types::Genesis::new_with_validator_count(CHAIN_ID, count as u32);
        genesis.consensus_v2_activation_height = Some(1);
        genesis.heartbeat_block_activation_height = Some(1);
        genesis.compact_vote_activation_height = compact_height;
        std::fs::write(&genesis_file, genesis.to_json().unwrap()).unwrap();
        let data_dirs = (0..count)
            .map(|index| {
                let data_dir = root.join(format!("validator-{index}"));
                postfiat_node::init_from_genesis_file(postfiat_node::InitFromGenesisFileOptions {
                    data_dir: data_dir.clone(),
                    node_id: format!("validator-{index}"),
                    genesis_file: genesis_file.clone(),
                })
                .expect("init validator");
                data_dir
            })
            .collect::<Vec<_>>();
        let shared_keys =
            std::fs::read(data_dirs[0].join(VALIDATOR_KEYS_FILE)).expect("shared validator keys");
        let key_file: ValidatorKeyFile =
            serde_json::from_slice(&shared_keys).expect("parse shared validator keys");
        let shared_registry = std::fs::read(data_dirs[0].join(VALIDATOR_REGISTRY_FILE))
            .expect("shared validator registry");
        for data_dir in data_dirs.iter().skip(1) {
            std::fs::write(data_dir.join(VALIDATOR_KEYS_FILE), &shared_keys).expect("stage keys");
            std::fs::write(data_dir.join(VALIDATOR_REGISTRY_FILE), &shared_registry)
                .expect("stage registry");
        }
        let bootstrap_snapshot = root.join("bootstrap-snapshot");
        export_snapshot(SnapshotExportOptions {
            data_dir: data_dirs[0].clone(),
            snapshot_dir: bootstrap_snapshot.clone(),
        })
        .expect("export common initial state");
        for (index, data_dir) in data_dirs.iter().enumerate().skip(1) {
            std::fs::remove_dir_all(data_dir).expect("clear replica before restore");
            import_snapshot(SnapshotImportOptions {
                data_dir: data_dir.clone(),
                snapshot_dir: bootstrap_snapshot.clone(),
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import common initial state");
        }
        // Each validator holds only its own key.
        for (index, data_dir) in data_dirs.iter().enumerate() {
            let node_id = format!("validator-{index}");
            let record = key_file
                .validators
                .iter()
                .find(|record| record.node_id == node_id)
                .expect("local validator key")
                .clone();
            let isolated = serde_json::to_vec_pretty(&ValidatorKeyFile {
                validators: vec![record],
            })
            .expect("serialize isolated key");
            let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
            std::fs::write(&key_path, isolated).expect("write isolated key");
            #[cfg(unix)]
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
                .expect("protect isolated key");
        }
        let topology_file = root.join("topology.json");
        let (base_port, listeners, rpc_listeners) = reserve_ports(count);
        postfiat_node::write_topology_from_genesis_file(
            postfiat_node::TopologyFromGenesisFileOptions {
                genesis_file,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); count]),
                output_file: topology_file.clone(),
            },
        )
        .expect("write topology");
        let (_, validators) = live_consensus_v2_context(&data_dirs[0]).expect("consensus context");
        Self {
            root,
            data_dirs,
            topology_file,
            rpc_base_port: base_port.saturating_add(100),
            listeners: listeners.into_iter().map(Some).collect(),
            rpc_listeners: rpc_listeners.into_iter().map(Some).collect(),
            running: (0..count).map(|_| None).collect(),
            validator_ids: validators.validator_ids(),
        }
    }

    fn index_of(&self, node_id: &str) -> usize {
        self.data_dirs
            .iter()
            .position(|dir| dir.ends_with(node_id))
            .expect("validator index")
    }

    fn start(&mut self, index: usize, config: &dyn Fn(&Path) -> ValidatorLoopConfig) {
        let data_dir = self.data_dirs[index].clone();
        let topology_file = self.topology_file.clone();
        // The listener moves into the service: once the service stops, peers
        // get "connection refused", as with a validator that is switched off.
        let listener = self.listeners[index].take().expect("validator listener");
        let shutdown = Arc::new(AtomicBool::new(false));
        let serve_shutdown = Arc::clone(&shutdown);
        let serve_dir = data_dir.clone();
        // All seats start from one identical genesis snapshot. Avoid
        // 25 simultaneous catch-up scans there. On restart do the normal
        // catch-up scan, including when the stopped validator missed a block.
        let catch_up_on_start =
            !serve_dir.join("compact-loopback").is_file() || self.tip(index) > 0;
        let serve = thread::spawn(move || {
            crate::transport_runtime::transport_validator_serve_inner(
                serve_dir.clone(),
                topology_file,
                serve_dir.join(VALIDATOR_KEYS_FILE),
                serve_dir.join("transport-votes"),
                Some("127.0.0.1".to_string()),
                100_000,
                15_000,
                None,
                true,
                Some(TransportShieldedVerifierPrewarmReport {
                    schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                    requested: true,
                    total_ms: 0.0,
                    asset_orchard_swap_verifier_warm: true,
                    asset_orchard_swap_verifier_ms: Some(0.0),
                    asset_orchard_private_egress_verifier_warm: true,
                    asset_orchard_private_egress_verifier_ms: Some(0.0),
                    asset_orchard_private_egress_verifier_breakdown: None,
                }),
                catch_up_on_start,
                &mut Some(listener),
                &serve_shutdown,
            )
        });
        let loop_config = config(&data_dir);
        let loop_shutdown = Arc::clone(&shutdown);
        let looper = thread::spawn(move || run_validator_loop(loop_config, &loop_shutdown));
        self.running[index] = Some(RunningValidator {
            shutdown,
            serve,
            looper,
        });
    }

    fn start_all(&mut self, config: &dyn Fn(&Path) -> ValidatorLoopConfig) {
        for index in 0..VALIDATORS {
            self.start(index, config);
        }
    }

    /// Switches a validator off: its service and its loop stop and its port
    /// closes.
    fn stop(&mut self, index: usize) -> Option<ValidatorLoopReport> {
        let running = self.running[index].take()?;
        running.shutdown.store(true, Ordering::Release);
        let _ = running.serve.join().expect("validator service thread");
        Some(
            running
                .looper
                .join()
                .expect("validator loop thread")
                .expect("validator loop"),
        )
    }

    fn stop_all(&mut self) -> Vec<ValidatorLoopReport> {
        for running in self.running.iter().flatten() {
            running.shutdown.store(true, Ordering::Release);
        }
        let reports = (0..self.running.len())
            .filter_map(|index| self.stop(index))
            .collect();
        let _ = crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
            &self.topology_file,
        );
        reports
    }

    fn live(&self) -> Vec<usize> {
        (0..VALIDATORS)
            .filter(|index| self.running[*index].is_some())
            .collect()
    }

    fn tip(&self, index: usize) -> u64 {
        NodeStore::new(&self.data_dirs[index])
            .read_chain_tip()
            .map(|tip| tip.height)
            .unwrap_or(0)
    }

    fn wait_all_at_least(&self, nodes: &[usize], height: u64, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if nodes.iter().all(|index| self.tip(*index) >= height) {
                return true;
            }
            thread::sleep(Duration::from_millis(25));
        }
        false
    }

    fn blocks(&self, index: usize) -> Vec<postfiat_types::BlockRecord> {
        NodeStore::new(&self.data_dirs[index])
            .read_blocks()
            .expect("read blocks")
            .blocks
    }

    /// Check (d): every height two validators both hold carries the same
    /// block hash (and so the same view, proposer, certificate and state).
    fn assert_no_fork(&self, nodes: &[usize]) -> (u64, usize) {
        let mut by_height = BTreeMap::<u64, BTreeMap<String, Vec<usize>>>::new();
        for index in nodes {
            for block in self.blocks(*index) {
                by_height
                    .entry(block.header.height)
                    .or_default()
                    .entry(block.header.block_hash.clone())
                    .or_default()
                    .push(*index);
            }
        }
        for (height, hashes) in &by_height {
            assert_eq!(
                hashes.len(),
                1,
                "validators hold different blocks at height {height}: {hashes:?}"
            );
        }
        let max_height = by_height.keys().copied().max().unwrap_or(0);
        println!(
            "check (d): {} heights compared across validators {:?}; 0 heights with two different blocks",
            by_height.len(),
            nodes
        );
        (max_height, by_height.len())
    }

    fn tx_height(&self, index: usize, tx_id: &str) -> Option<(u64, u64)> {
        tx_finality(TxFinalityQueryOptions {
            data_dir: self.data_dirs[index].clone(),
            tx_id: tx_id.to_string(),
            audit_block_log: false,
        })
        .ok()
        .filter(|finality| finality.confirmed && finality.receipt.accepted)
        .map(|finality| (finality.block.header.height, finality.block.header.view))
    }

    fn wait_tx_everywhere(
        &self,
        nodes: &[usize],
        tx_id: &str,
        limit: Duration,
    ) -> Option<(u64, u64)> {
        let start = Instant::now();
        while start.elapsed() < limit {
            let found = nodes
                .iter()
                .map(|index| self.tx_height(*index, tx_id))
                .collect::<Vec<_>>();
            if found.iter().all(Option::is_some) {
                return found[0];
            }
            thread::sleep(Duration::from_millis(250));
        }
        None
    }

    fn events(&self, index: usize) -> Vec<serde_json::Value> {
        let path = self.data_dirs[index]
            .join(VALIDATOR_LOOP_DIR)
            .join(VALIDATOR_LOOP_EVENTS_FILE);
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn print_events(&self, index: usize, filter: &[&str]) {
        let path = self.data_dirs[index]
            .join(VALIDATOR_LOOP_DIR)
            .join(VALIDATOR_LOOP_EVENTS_FILE);
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        for line in raw.lines() {
            if filter
                .iter()
                .any(|event| line.contains(&format!("\"event\":\"{event}\"")))
            {
                println!("  {line}");
            }
        }
    }
}

impl Drop for LoopTestNet {
    fn drop(&mut self) {
        for running in self.running.iter().flatten() {
            running.shutdown.store(true, Ordering::Release);
        }
        for index in 0..self.running.len() {
            if let Some(running) = self.running[index].take() {
                let _ = running.serve.join();
                let _ = running.looper.join();
            }
        }
        if std::env::var_os("POSTFIAT_VALIDATOR_LOOP_KEEP_TEST_DIRS").is_none() {
            let _ = std::fs::remove_dir_all(&self.root);
        } else {
            println!("kept test network at {}", self.root.display());
        }
    }
}

fn loop_config(
    topology_file: PathBuf,
    heartbeat_ms: u64,
    view_timeout_ms: u64,
) -> impl Fn(&Path) -> ValidatorLoopConfig {
    move |data_dir: &Path| ValidatorLoopConfig {
        data_dir: data_dir.to_path_buf(),
        topology_file: topology_file.clone(),
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("transport-votes"),
        heartbeat_interval_ms: heartbeat_ms,
        view_timeout_ms,
        max_view_timeout_ms: view_timeout_ms * 4,
        poll_ms: 25,
        max_block_transactions: postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 15_000,
        send_retries: 1,
        retry_backoff_ms: 50,
        quorum_early_full_propagation: true,
    }
}

/// Faucet transfers signed offline, in sequence order, against a copy of the
/// initial state (the validators never see the signer).
fn sign_faucet_transfers(
    net: &LoopTestNet,
    recipients: &[String],
    amount: u64,
) -> Vec<SignedTransfer> {
    let signer_dir = net.root.join("offline-signer");
    import_snapshot(SnapshotImportOptions {
        data_dir: signer_dir.clone(),
        snapshot_dir: net.root.join("bootstrap-snapshot"),
        node_id: Some("offline-signer".to_string()),
    })
    .expect("offline signer state");
    let faucet = net.data_dirs[0].join("faucet_key.json");
    for to in recipients {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: signer_dir.clone(),
            key_file: Some(faucet.clone()),
            to: to.clone(),
            amount,
        })
        .expect("sign faucet transfer");
    }
    NodeStore::new(&signer_dir)
        .read_mempool()
        .expect("offline signer mempool")
        .pending
        .into_iter()
        .map(|entry| entry.transfer)
        .collect()
}

fn new_account() -> DevKeyFile {
    let key_pair = postfiat_crypto_provider::ml_dsa_65_keygen().expect("test key pair");
    DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: postfiat_crypto_provider::address_from_public_key(&key_pair.public_key),
        public_key_hex: bytes_to_hex(&key_pair.public_key),
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    }
}

/// A transfer signed by `key` with its first sequence and a fee above the
/// minimum, built from the chain domain alone.
fn sign_first_transfer(
    net: &LoopTestNet,
    key: &DevKeyFile,
    to: &str,
    amount: u64,
) -> SignedTransfer {
    let genesis = NodeStore::new(&net.data_dirs[0])
        .read_genesis()
        .expect("genesis");
    let unsigned = postfiat_types::UnsignedTransfer {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: key.address.clone(),
        to: to.to_string(),
        amount,
        fee: 100,
        sequence: 1,
        orchard_deposit_binding: None,
    };
    let private_key = hex_to_bytes(&key.private_key_hex).expect("private key hex");
    let signature =
        postfiat_crypto_provider::ml_dsa_65_sign(&private_key, &unsigned.signing_bytes())
            .expect("sign transfer");
    SignedTransfer {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

/// Admits a signed transfer on one validator, as `mempool_submit_signed_transfer`
/// does. Between a block landing and the loop pruning it, admission can see a
/// committed entry as stale; prune and admit again, as the loop's RPC path does.
fn submit_locally(net: &LoopTestNet, index: usize, signed: &SignedTransfer) -> String {
    let json = serde_json::to_string(signed).expect("transfer json");
    let mut last_error = None;
    for _ in 0..20 {
        match submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: net.data_dirs[index].clone(),
            signed_transfer_json: json.clone(),
        }) {
            Ok(entry) => return entry.tx_id,
            Err(error) if error.to_string().contains("stale pending") => {
                postfiat_node::prune_unexecutable_mempool_entries(&net.data_dirs[index])
                    .expect("prune");
                last_error = Some(error);
                thread::sleep(Duration::from_millis(100));
            }
            // Another admission won the race and the node asks the sender to try again.
            Err(error) if error.to_string().contains("retry submission") => {
                last_error = Some(error);
                thread::sleep(Duration::from_millis(100));
            }
            Err(error) => panic!("admit transfer on validator-{index}: {error}"),
        }
    }
    panic!("admit transfer on validator-{index}: {last_error:?}");
}

/// A small deterministic generator so a failing run can be repeated.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % bound as u64) as usize
    }
}

fn rpc_options(net: &LoopTestNet, index: usize, max_requests: usize) -> RpcServeOptions {
    let data_dir = net.data_dirs[index].clone();
    RpcServeOptions {
        data_dir: data_dir.clone(),
        spool_dir: data_dir.join("runtime/rpc-spool"),
        ready_file: data_dir.join("runtime/rpc-ready.json"),
        bind_host: "127.0.0.1".to_string(),
        port: net.rpc_base_port + index as u16,
        max_requests,
        timeout_ms: 960_000,
        child_timeout_ms: 30_000,
        event_log: None,
        allow_mempool_submit: true,
        allow_mempool_submit_finality: true,
        allow_orchard_batch_create: false,
        allow_private_action_admission: false,
        owned_lane_enabled: true,
        finality_topology_file: net.topology_file.clone(),
        finality_key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        finality_proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        finality_signer_socket: None,
        finality_artifact_root: data_dir.join("finality-artifacts"),
        finality_timeout_ms: 15_000,
        finality_send_retries: 1,
        finality_retry_backoff_ms: 50,
        finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
        finality_quorum_early_full_propagation: true,
        max_mempool_submit_per_peer: 1_000,
        max_mempool_submit_total: 1_000,
        max_orchard_batch_create_per_peer: 1,
        max_orchard_batch_create_total: 1,
        max_orchard_batch_create_concurrent: 1,
        max_child_dispatch_concurrent: 8,
        max_child_dispatch_per_peer: 4,
        keep_alive: false,
        rpc_profile: RpcServeProfile::Standard,
        max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
    }
}

fn send_rpc(port: u16, request: &RpcRequest) -> RpcResponse {
    let mut stream = (0..500)
        .find_map(|_| match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => Some(stream),
            Err(_) => {
                thread::sleep(Duration::from_millis(10));
                None
            }
        })
        .expect("connect to test RPC");
    stream
        .set_read_timeout(Some(Duration::from_secs(960)))
        .expect("RPC read timeout");
    let mut line = serde_json::to_vec(request).expect("serialize RPC request");
    line.push(b'\n');
    stream.write_all(&line).expect("write RPC request");
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .expect("read RPC response");
    serde_json::from_str(&response).expect("parse RPC response")
}

#[test]
fn view_timeout_doubles_per_view_and_is_capped() {
    assert_eq!(validator_loop_view_timeout_ms(30_000, 300_000, 0), 30_000);
    assert_eq!(validator_loop_view_timeout_ms(30_000, 300_000, 1), 60_000);
    assert_eq!(validator_loop_view_timeout_ms(30_000, 300_000, 3), 240_000);
    assert_eq!(validator_loop_view_timeout_ms(30_000, 300_000, 4), 300_000);
    assert_eq!(
        validator_loop_view_timeout_ms(30_000, 300_000, u64::MAX),
        300_000
    );
}

/// (a) 50 transactions from 50 senders, each sent through the finality RPC of
/// a randomly chosen validator, all final, in far fewer than 50 blocks.
#[test]
#[ignore = "six-validator network; CI runs it alone (rust-ci.yml test-node-validator-loop)"]
fn validator_loop_six_validators_finalise_fifty_rpc_transactions_in_few_blocks() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut net = LoopTestNet::create("fifty");
    let config = loop_config(net.topology_file.clone(), 600_000, 30_000);
    net.start_all(&config);
    let all = (0..VALIDATORS).collect::<Vec<_>>();

    // Fund 50 senders: 50 faucet transfers submitted, in order, to validator 0.
    let senders = (0..50).map(|_| new_account()).collect::<Vec<_>>();
    let funding = sign_faucet_transfers(
        &net,
        &senders
            .iter()
            .map(|key| key.address.clone())
            .collect::<Vec<_>>(),
        10_000,
    );
    assert_eq!(funding.len(), 50);
    let funding_start = Instant::now();
    let funding_ids = funding
        .iter()
        .map(|signed| submit_locally(&net, 0, signed))
        .collect::<Vec<_>>();
    // The last transfer is final only after all earlier ones (one sender).
    net.wait_tx_everywhere(
        &[0],
        funding_ids.last().expect("a transfer"),
        Duration::from_secs(300),
    )
    .expect("funding transfers final");
    let funded_tip = net.tip(0);
    assert!(net.wait_all_at_least(&all, funded_tip, Duration::from_secs(120)));
    // Each transaction is checked on validator-0; check (d) below shows the
    // other five hold the same blocks.
    let mut funding_heights = BTreeSet::new();
    for tx_id in &funding_ids {
        let (height, _) = net
            .tx_height(0, tx_id)
            .unwrap_or_else(|| panic!("funding transaction {tx_id} not final on validator-0"));
        funding_heights.insert(height);
    }
    println!(
        "funding: 50 faucet transfers submitted to validator-0 final on all 6 validators in {} block(s) {:?}, {} ms",
        funding_heights.len(),
        funding_heights,
        funding_start.elapsed().as_millis()
    );

    // 50 transfers, one per sender, each to a random validator's finality RPC.
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos() as u64;
    let mut random = Lcg(seed);
    let faucet = faucet_key(NodeOptions {
        data_dir: net.data_dirs[0].clone(),
    })
    .expect("faucet key")
    .address;
    let targets = (0..50).map(|_| random.next(VALIDATORS)).collect::<Vec<_>>();
    let mut per_validator = vec![0usize; VALIDATORS];
    for target in &targets {
        per_validator[*target] += 1;
    }
    println!("rpc submissions: seed {seed}, per validator {per_validator:?}");
    // Rounds on a loaded shared machine can take tens of seconds; the RPC
    // waits for finality instead of answering "not final yet".
    std::env::set_var("POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS", "900000");
    let rpc_servers = (0..VALIDATORS)
        .filter(|index| per_validator[*index] > 0)
        .map(|index| {
            let options = rpc_options(&net, index, per_validator[index]);
            let listener = net.rpc_listeners[index].take().expect("rpc listener");
            thread::spawn(move || rpc_serve_inner(options, Some(listener)))
        })
        .collect::<Vec<_>>();
    let start = Instant::now();
    let clients = senders
        .iter()
        .zip(&targets)
        .enumerate()
        .map(|(index, (sender, target))| {
            let signed = sign_first_transfer(&net, sender, &faucet, 1);
            let port = net.rpc_base_port + *target as u16;
            let target = *target;
            thread::spawn(move || {
                let request = RpcRequest::empty(
                    format!("loop-{index}"),
                    "mempool_submit_signed_transfer_finality",
                )
                .with_param(
                    "signed_transfer_json",
                    serde_json::to_string(&signed).expect("transfer json"),
                )
                .expect("request param");
                (target, send_rpc(port, &request))
            })
        })
        .collect::<Vec<_>>();
    let mut heights = BTreeMap::<u64, usize>::new();
    for client in clients {
        let (target, response) = client.join().expect("rpc client");
        assert!(
            response.ok,
            "finality RPC on validator-{target} failed: {:?}",
            response.error
        );
        let result = response.result.expect("finality result");
        assert_eq!(
            result["finality"]["confirmed"],
            serde_json::Value::Bool(true)
        );
        assert_eq!(
            result["finality"]["receipt"]["accepted"],
            serde_json::Value::Bool(true)
        );
        let height = result["finality"]["block"]["header"]["height"]
            .as_u64()
            .expect("final block height");
        *heights.entry(height).or_default() += 1;
    }
    for server in rpc_servers {
        server.join().expect("rpc thread").expect("rpc serve");
    }
    println!(
        "check (a): 50/50 finality RPCs answered confirmed+accepted in {} ms; transactions per block height {:?}; {} block(s) for 50 transactions",
        start.elapsed().as_millis(),
        heights,
        heights.len()
    );
    assert!(
        heights.len() <= 10,
        "50 transactions used {} blocks",
        heights.len()
    );
    let top = *heights.keys().max().expect("a block");
    assert!(net.wait_all_at_least(&all, top, Duration::from_secs(60)));
    let reports = net.stop_all();
    let (_, compared) = net.assert_no_fork(&all);
    assert!(compared as u64 >= top);
    for report in &reports {
        println!(
            "  {}: proposed {} blocks ({} heartbeat), {} failed proposals, {} timeout votes, final height {}",
            report.node_id,
            report.blocks_proposed,
            report.heartbeat_blocks_proposed,
            report.proposals_failed,
            report.timeout_votes_signed,
            report.final_height
        );
    }
}

/// (b) An idle network makes empty heartbeat blocks at the configured
/// interval, with nobody submitting anything.
#[test]
#[ignore = "six-validator network; CI runs it alone (rust-ci.yml test-node-validator-loop)"]
fn validator_loop_idle_network_makes_heartbeat_blocks() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut net = LoopTestNet::create("heartbeat");
    let heartbeat_ms = 1_500;
    let config = loop_config(net.topology_file.clone(), heartbeat_ms, 20_000);
    net.start_all(&config);
    let all = (0..VALIDATORS).collect::<Vec<_>>();
    let start = Instant::now();
    let mut seen = Vec::<(u64, u128)>::new();
    let mut last = net.tip(0);
    while seen.len() < 4 && start.elapsed() < Duration::from_secs(90) {
        let tip = net.tip(0);
        if tip > last {
            seen.push((tip, start.elapsed().as_millis()));
            last = tip;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(seen.len(), 4, "heartbeat blocks seen: {seen:?}");
    assert!(net.wait_all_at_least(&all, last, Duration::from_secs(30)));
    let reports = net.stop_all();
    let gaps = seen
        .windows(2)
        .map(|pair| pair[1].1 - pair[0].1)
        .collect::<Vec<_>>();
    println!(
        "check (b): heartbeat interval {heartbeat_ms} ms; block heights and ms since start {seen:?}; gaps between blocks {gaps:?} ms"
    );
    for block in net.blocks(0) {
        println!(
            "  height {} view {} proposer {} receipts {}",
            block.header.height,
            block.header.view,
            block.header.proposer,
            block.header.receipt_count
        );
        assert_eq!(block.header.receipt_count, 0, "a heartbeat block is empty");
        assert_eq!(block.header.view, 0, "heartbeat blocks need no view change");
    }
    for gap in &gaps {
        assert!(
            *gap >= u128::from(heartbeat_ms) - 100,
            "heartbeat block came {gap} ms after the previous one"
        );
    }
    // The timer itself, apart from how long a round takes on this machine:
    // each proposer starts its heartbeat round one interval after it saw the
    // previous block.
    for block in net.blocks(0) {
        let proposer = net.index_of(&block.header.proposer);
        let events = net.events(proposer);
        let entered = events
            .iter()
            .find(|event| event["event"] == "height" && event["height"] == block.header.height)
            .and_then(|event| event["unix_ms"].as_u64())
            .expect("proposer entered the height");
        let built = events
            .iter()
            .find(|event| event["event"] == "block" && event["height"] == block.header.height)
            .expect("proposer block event");
        assert_eq!(built["kind"], "heartbeat");
        let round_started = built["unix_ms"].as_u64().expect("block time")
            - built["round_ms"].as_u64().expect("round time");
        let waited = round_started.saturating_sub(entered);
        println!(
            "  height {}: {} started the heartbeat round {waited} ms after it saw height {}; the round took {} ms",
            block.header.height,
            block.header.proposer,
            block.header.height - 1,
            built["round_ms"]
        );
        // Height 1 counts from loop start, a few ms before the height event.
        assert!(
            waited + 100 >= heartbeat_ms && waited <= heartbeat_ms + 1_000,
            "heartbeat round at height {} started {waited} ms after the previous block",
            block.header.height
        );
    }
    net.assert_no_fork(&all);
    for report in &reports {
        assert_eq!(
            report.timeout_votes_signed, 0,
            "idle heartbeat chain must not sign timeout votes on {}",
            report.node_id
        );
        assert_eq!(
            report.view_changes, 0,
            "idle heartbeat chain must not change views on {}",
            report.node_id
        );
    }
}

/// (c) The proposer of the next height is switched off. The other five time
/// out on their own, form a timeout certificate between themselves, and the
/// proposer of the next view finalises the block.
#[test]
#[ignore = "six-validator network; CI runs it alone (rust-ci.yml test-node-validator-loop)"]
fn validator_loop_skips_a_dead_proposer_on_its_own_timers() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut net = LoopTestNet::create("dead-proposer");
    let view_timeout_ms = 10_000;
    let config = loop_config(net.topology_file.clone(), 600_000, view_timeout_ms);
    net.start_all(&config);
    let all = (0..VALIDATORS).collect::<Vec<_>>();
    let recipients = (0..12)
        .map(|index| {
            format!(
                "pf{}",
                format!("{:x}", index + 10)
                    .repeat(40)
                    .chars()
                    .take(40)
                    .collect::<String>()
            )
        })
        .collect::<Vec<_>>();
    let transfers = sign_faucet_transfers(&net, &recipients, 1_000);

    // Height 1 with everyone up.
    let first = submit_locally(&net, 0, &transfers[0]);
    let (h1, v1) = net
        .wait_tx_everywhere(&all, &first, Duration::from_secs(60))
        .expect("first block");
    println!("height {h1} final at view {v1} with all six validators up");
    assert_eq!(h1, 1);

    // Switch off the proposer of height 2, view 0.
    let victim_id =
        postfiat_ordering_fast::leader_for_view(&net.validator_ids, 2, 0).expect("leader");
    let victim = net.index_of(&victim_id);
    let view_one_proposer =
        postfiat_ordering_fast::leader_for_view(&net.validator_ids, 2, 1).expect("leader");
    net.stop(victim);
    let live = net.live();
    println!("switched off {victim_id} (proposer of height 2 view 0); view 1 proposer is {view_one_proposer}");

    // Each further transfer goes to a live validator that is not the next
    // proposer. Record how far the chain gets without the dead validator.
    let mut after = Vec::new();
    for (step, signed) in transfers.iter().enumerate().skip(1) {
        let height = net.tip(live[0]) + 1;
        let leader =
            postfiat_ordering_fast::leader_for_view(&net.validator_ids, height, 0).expect("leader");
        let entry = *live
            .iter()
            .find(|index| net.validator_ids[**index] != leader)
            .expect("entry validator");
        let started = Instant::now();
        let tx_id = submit_locally(&net, entry, signed);
        match net.wait_tx_everywhere(&live, &tx_id, Duration::from_secs(120)) {
            Some((height, view)) => {
                let block = net
                    .blocks(live[0])
                    .into_iter()
                    .find(|block| block.header.height == height)
                    .expect("final block");
                println!(
                    "transfer {step} (sent to validator-{entry}): final at height {height} view {view} proposer {} after {} ms",
                    block.header.proposer,
                    started.elapsed().as_millis()
                );
                after.push((height, view, block.header.proposer));
            }
            None => {
                println!(
                    "transfer {step} (sent to validator-{entry}): not final within 120 s; chain stopped at height {} with {victim_id} off",
                    net.tip(live[0])
                );
                break;
            }
        }
    }
    println!("check (c): blocks finalised with {victim_id} switched off: {after:?}");
    assert_eq!(
        after.len(),
        transfers.len() - 1,
        "the live quorum must finalize every submitted transfer"
    );
    let (height, view, proposer) = &after[0];
    assert_eq!(*height, 2);
    assert_eq!(
        *view, 1,
        "one view change is enough with one validator down"
    );
    assert_eq!(proposer, &view_one_proposer);
    for (height, view, proposer) in &after {
        let scheduled = postfiat_ordering_fast::leader_for_view(&net.validator_ids, *height, *view)
            .expect("scheduled proposer");
        assert_eq!(proposer, &scheduled);
        assert_ne!(proposer, &victim_id);
    }
    assert!(
        after.iter().any(|(_, view, _)| *view == 0),
        "a live scheduled proposer must be able to finalize on a quorum in view zero"
    );
    net.stop_all();
    println!("timer events on the live validators:");
    for index in &live {
        net.print_events(
            *index,
            &["timeout_vote", "view_change", "block", "proposal_failed"],
        );
    }
    net.assert_no_fork(&live);
    // The switched-off validator's chain is a prefix of the live chain.
    let mut with_victim = live.clone();
    with_victim.push(victim);
    net.assert_no_fork(&with_victim);
}

// ---------------------------------------------------------------------------
// Focused unit and local integration tests covering review items 1 through 9.
// ---------------------------------------------------------------------------

fn fresh_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "postfiat-vloop-unit-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn init_single_validator_chain(
    root: &Path,
    validator_count: u32,
    heartbeat_activation_height: Option<u64>,
) -> PathBuf {
    let data_dir = root.join("validator-0");
    postfiat_node::init_consensus_v2_with_heartbeat_activation(
        InitConsensusV2Options {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-vloop-unit".to_string(),
            node_id: "validator-0".to_string(),
            validator_count,
            activation_height: 1,
            storage_activation_height: None,
        },
        heartbeat_activation_height,
    )
    .expect("init validator chain");
    data_dir
}

fn write_single_validator_topology(root: &Path, data_dir: &Path, port: u16) -> PathBuf {
    let local = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .expect("status");
    let topology = NetworkTopology {
        topology_id: "validator-loop-unit-topology".to_string(),
        chain_id: local.chain_id,
        genesis_hash: local.genesis_hash,
        protocol_version: local.protocol_version,
        peers: vec![postfiat_network::PeerInfo {
            node_id: local.node_id,
            host: "127.0.0.1".to_string(),
            p2p_port: port,
            rpc_port: port.saturating_add(1),
            p2p_address: format!("127.0.0.1:{port}"),
        }],
    };
    let path = root.join("topology.json");
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&topology).expect("topology json"),
    )
    .expect("write topology");
    path
}

fn dummy_recipient(index: usize) -> String {
    format!(
        "pf{}",
        format!("{:x}", index + 1)
            .repeat(40)
            .chars()
            .take(40)
            .collect::<String>()
    )
}

#[test]
fn byte_capped_mempool_batch_keeps_remaining_entries_and_chunks_by_bytes() {
    let root = fresh_temp_dir("byte-cap");
    let data_dir = init_single_validator_chain(&root, 4, Some(1));
    let faucet = data_dir.join("faucet_key.json");
    for i in 0..5 {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(i),
            amount: 100,
        })
        .expect("submit transfer");
    }
    let full_mempool = NodeStore::new(&data_dir).read_mempool().expect("mempool");
    assert_eq!(full_mempool.len(), 5);

    // Chunking by serialized byte cap splits into multiple ordered chunks.
    let single_entry_bytes = escaped_share_entry_bytes(&full_mempool.pending[0]);
    let chunks = chunk_mempool_bounded(&full_mempool, 256, 256 + single_entry_bytes * 2);
    assert!(
        chunks.len() >= 2,
        "expected multiple chunks when byte cap is below total size, got {}",
        chunks.len()
    );
    let chunked_ids = chunks.iter().flat_map(mempool_tx_ids).collect::<Vec<_>>();
    assert_eq!(chunked_ids, mempool_tx_ids(&full_mempool));

    // A tiny byte limit still allows one transaction and keeps the other four.
    let batch_file_one = root.join("batch-one.json");
    let batch_one = postfiat_node::create_mempool_batch_with_max_bytes(
        MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_file_one,
            max_transactions: 10,
        },
        Some(1),
    )
    .expect("single-tx byte-capped batch");
    assert_eq!(batch_one.transaction_count(), 1);
    let remaining_after_one = NodeStore::new(&data_dir).read_mempool().expect("mempool");
    assert_eq!(
        remaining_after_one.len(),
        4,
        "remaining transactions must stay in mempool"
    );

    // Restore the 5 pending faucet transfers (seq 1..=5) and verify a byte
    // limit fitting two pretty-printed escaped transactions takes two, keeps
    // three, and writes a batch whose actual pretty-printed escaped JSON fits
    // strictly inside the cap and well below the 4 MB transport frame limit.
    NodeStore::new(&data_dir)
        .write_mempool(&full_mempool)
        .expect("restore mempool");
    let pretty_one =
        serde_json::to_string_pretty(&full_mempool.pending[0].transfer).expect("pretty");
    let newlines = pretty_one.bytes().filter(|&b| b == b'\n').count();
    let tx_escaped =
        serde_json::to_string(&pretty_one).expect("escaped").len() + (newlines + 1) * 4 + 3;
    let two_tx_limit = 1024 + tx_escaped * 2;
    let batch_file_two = root.join("batch-two.json");
    let batch_two = postfiat_node::create_mempool_batch_with_max_bytes(
        MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_file_two.clone(),
            max_transactions: 10,
        },
        Some(two_tx_limit),
    )
    .expect("two-tx byte-capped batch");
    assert_eq!(batch_two.transaction_count(), 2);
    let written_batch_json = std::fs::read_to_string(&batch_file_two).expect("read written batch");
    let embedded_escaped_bytes = serde_json::to_string(&written_batch_json)
        .expect("escape batch_json")
        .len();
    assert!(
        embedded_escaped_bytes <= two_tx_limit,
        "pretty-printed escaped batch_json ({embedded_escaped_bytes} B) exceeded cap ({two_tx_limit} B)"
    );
    assert!(
        (embedded_escaped_bytes as u64) < postfiat_node::MAX_NODE_TRANSPORT_FRAME_BYTES,
        "embedded batch_json must stay well below 4 MB transport frame limit"
    );
    let remaining_after_two = NodeStore::new(&data_dir).read_mempool().expect("mempool");
    assert_eq!(
        remaining_after_two.len(),
        3,
        "remaining transactions must stay in mempool after byte cap"
    );

    // Config validation enforces headroom below the 4 MB transport frame limit.
    let mut cfg = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file: root.join("topology.json"),
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 1_000,
        view_timeout_ms: 1_000,
        max_view_timeout_ms: 4_000,
        poll_ms: 50,
        max_block_transactions: 64,
        max_block_bytes: MAX_VALIDATOR_LOOP_BLOCK_BYTES,
        round_timeout_ms: 1_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    assert!(cfg.validate().is_ok());
    cfg.max_block_bytes = MAX_VALIDATOR_LOOP_BLOCK_BYTES + 1;
    assert!(
        cfg.validate().is_err(),
        "max_block_bytes above headroom cap must be rejected"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_chain_without_heartbeat_activation_never_changes_round() {
    let root = fresh_temp_dir("idle-no-hb");
    let data_dir = init_single_validator_chain(&root, 4, None);
    let local = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    let topology = NetworkTopology {
        topology_id: "validator-loop-idle-topology".to_string(),
        chain_id: local.chain_id,
        genesis_hash: local.genesis_hash,
        protocol_version: local.protocol_version,
        peers: (0..4u16)
            .map(|index| postfiat_network::PeerInfo {
                node_id: format!("validator-{index}"),
                host: "127.0.0.1".to_string(),
                p2p_port: 45_100 + index * 2,
                rpc_port: 45_200 + index,
                p2p_address: format!("127.0.0.1:{}", 45_100 + index * 2),
            })
            .collect(),
    };
    let topology_file = root.join("topology.json");
    std::fs::write(
        &topology_file,
        serde_json::to_vec_pretty(&topology).expect("topology json"),
    )
    .expect("write topology");
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 80,
        view_timeout_ms: 100,
        max_view_timeout_ms: 400,
        poll_ms: 20,
        max_block_transactions: 64,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 1_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let shutdown = Arc::new(AtomicBool::new(false));
    let loop_shutdown = Arc::clone(&shutdown);
    let handle = thread::spawn(move || run_validator_loop(config, &loop_shutdown));
    thread::sleep(Duration::from_millis(500));
    shutdown.store(true, Ordering::Release);
    let report = handle.join().expect("loop thread").expect("loop report");
    assert_eq!(report.timeout_votes_signed, 0);
    assert_eq!(report.view_changes, 0);
    assert_eq!(report.blocks_proposed, 0);
    assert_eq!(report.heartbeat_blocks_proposed, 0);
    assert_eq!(report.final_height, 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prune_unexecutable_mempool_entries_drops_conflicting_and_keeps_valid_next_sequence() {
    let root = fresh_temp_dir("prune-conflict");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let faucet = data_dir.join("faucet_key.json");

    // Sign sequence 1 (A1) and sequence 2 (A2) from one clone, and a
    // conflicting sequence 1 (B1) from another clone.
    let snap = root.join("snap");
    export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snap.clone(),
    })
    .expect("export snapshot");

    let signer_a = root.join("signer-a");
    import_snapshot(SnapshotImportOptions {
        data_dir: signer_a.clone(),
        snapshot_dir: snap.clone(),
        node_id: Some("validator-0".to_string()),
    })
    .expect("import a");
    submit_transfer_to_mempool(TransferOptions {
        data_dir: signer_a.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(1),
        amount: 100,
    })
    .expect("a1");
    submit_transfer_to_mempool(TransferOptions {
        data_dir: signer_a.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(2),
        amount: 200,
    })
    .expect("a2");
    submit_transfer_to_mempool(TransferOptions {
        data_dir: signer_a.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(3),
        amount: 300,
    })
    .expect("a3");
    let a_entries = NodeStore::new(&signer_a)
        .read_mempool()
        .expect("a mempool")
        .pending;

    let signer_b = root.join("signer-b");
    import_snapshot(SnapshotImportOptions {
        data_dir: signer_b.clone(),
        snapshot_dir: snap,
        node_id: Some("validator-0".to_string()),
    })
    .expect("import b");
    submit_transfer_to_mempool(TransferOptions {
        data_dir: signer_b.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(9),
        amount: 999,
    })
    .expect("b1");
    let b1 = NodeStore::new(&signer_b)
        .read_mempool()
        .expect("b mempool")
        .pending
        .remove(0);

    // Commit A1 in block 1 on data_dir (single validator committee).
    postfiat_node::submit_signed_transfer_json_to_mempool(
        postfiat_node::SignedTransferJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_transfer_json: serde_json::to_string(&a_entries[0].transfer).expect("a1 json"),
        },
    )
    .expect("admit a1");
    let batch_file = root.join("b1.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .expect("batch a1");
    let proposal_file = root.join("p1.json");
    let proposal_val = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: batch_file.clone(),
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: proposal_file.clone(),
    })
    .expect("propose a1");
    let vote_file = root.join("v1.json");
    create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        validator_id: Some("validator-0".to_string()),
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(1),
        vote_file: vote_file.clone(),
    })
    .expect("vote a1");
    let consensus_v2_proposal = create_consensus_v2_proposal_for_block(
        &data_dir,
        &proposal_val,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("v2 proposal");
    let prepare_vote = create_consensus_v2_prepare_vote(
        &data_dir,
        &consensus_v2_proposal,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
        "validator-0",
    )
    .expect("prepare vote");
    let prepare_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        consensus_v2_proposal.round,
        postfiat_types::ConsensusV2Phase::Prepare,
        Some(consensus_v2_proposal.block.clone()),
        vec![prepare_vote],
    )
    .expect("prepare qc");
    let precommit_vote = create_consensus_v2_precommit_vote(
        &data_dir,
        &prepare_qc,
        &data_dir.join(VALIDATOR_KEYS_FILE),
        "validator-0",
    )
    .expect("precommit vote");
    let precommit_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        consensus_v2_proposal.round,
        postfiat_types::ConsensusV2Phase::Precommit,
        Some(consensus_v2_proposal.block.clone()),
        vec![precommit_vote],
    )
    .expect("precommit qc");
    let v2_commit = assemble_consensus_v2_commit(
        &data_dir,
        &proposal_val,
        consensus_v2_proposal,
        None,
        prepare_qc,
        precommit_qc,
    )
    .expect("v2 commit");
    let cert_file = root.join("c1.json");
    let mut cert = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(1),
        vote_files: vec![vote_file],
        certificate_file: cert_file.clone(),
    })
    .expect("cert a1");
    cert.consensus_v2_commit = Some(v2_commit);
    cert.block_hash = Some(
        cert.consensus_v2_commit
            .as_ref()
            .expect("commit")
            .proposal
            .block
            .block_id
            .clone(),
    );
    write_consensus_v2_block_certificate_file(&cert_file, &cert).expect("write cert");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: Some(cert_file),
    })
    .expect("apply block 1");

    // Stage conflicting B1 (seq 1) alongside valid A2 (seq 2) in mempool.
    let store = NodeStore::new(&data_dir);
    let mut polluted = postfiat_types::MempoolState::empty();
    polluted.pending.push(b1.clone());
    polluted.pending.push(a_entries[1].clone());
    store
        .write_mempool(&polluted)
        .expect("write polluted mempool");

    // Before pruning, admitting A3 fails due to stale conflicting B1.
    let blocked = postfiat_node::submit_signed_transfer_json_to_mempool(
        postfiat_node::SignedTransferJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_transfer_json: serde_json::to_string(&a_entries[2].transfer).expect("a3 json"),
        },
    );
    assert!(
        blocked
            .as_ref()
            .is_err_and(|e| e.to_string().contains("stale pending")),
        "expected stale pending refusal before prune, got {blocked:?}"
    );

    // Locked dry-run pruner removes B1 and keeps valid A2.
    let removed =
        postfiat_node::prune_unexecutable_mempool_entries(&data_dir).expect("prune unexecutable");
    assert_eq!(removed, 1);
    let after = store.read_mempool().expect("mempool after prune");
    assert_eq!(after.pending.len(), 1);
    assert_eq!(after.pending[0].tx_id, a_entries[1].tx_id);

    // Admitting A3 now succeeds on top of kept A2.
    postfiat_node::submit_signed_transfer_json_to_mempool(
        postfiat_node::SignedTransferJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_transfer_json: serde_json::to_string(&a_entries[2].transfer).expect("a3 json"),
        },
    )
    .expect("admit a3 after prune");
    let final_mempool = store.read_mempool().expect("final mempool");
    assert_eq!(final_mempool.pending.len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn consensus_v2_proof_id_excludes_view_proposer_and_certificate_and_heartbeat_ack_zero_receipts() {
    let root = fresh_temp_dir("proof-id-and-hb-ack");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let local = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_110);
    let topology = read_topology_file(&topology_file).expect("topology");

    // 1. Apply one heartbeat block (0 receipts) at height 1 in view 0, then
    //    verify transport_already_applied_ack and validate_transport_batch_ack
    //    allow receipt_count == 0 for a valid heartbeat batch, and reject 0
    //    receipts for a non-heartbeat batch.
    let hb_batch_file = root.join("hb-batch.json");
    assert!(write_heartbeat_batch(&data_dir, 1, &hb_batch_file).expect("write heartbeat"));
    let hb_payload_json = std::fs::read_to_string(&hb_batch_file).expect("read hb");

    let build_signed_cert = |view: u64,
                             tc_file: Option<&Path>,
                             v2_tc: Option<&postfiat_types::ConsensusV2TimeoutCertificate>|
     -> BlockCertificateFile {
        let p_file = root.join(format!("p-v{view}.json"));
        let proposal = propose_batch(BatchProposalOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_kind: Some("transparent".to_string()),
            batch_file: hb_batch_file.clone(),
            key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
            validator_id: Some("validator-0".to_string()),
            view: Some(view),
            timeout_certificate_file: tc_file.map(Path::to_path_buf),
            proposal_file: p_file.clone(),
        })
        .expect("propose hb");
        let v_file = root.join(format!("v-v{view}.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some("validator-0".to_string()),
            batch_file: Some(hb_batch_file.clone()),
            proposal_file: Some(p_file.clone()),
            timeout_certificate_file: tc_file.map(Path::to_path_buf),
            block_height: Some(1),
            vote_file: v_file.clone(),
        })
        .expect("vote hb");
        let v2_prop = create_consensus_v2_proposal_for_block(
            &data_dir,
            &proposal,
            v2_tc,
            &data_dir.join(VALIDATOR_KEYS_FILE),
        )
        .expect("v2 prop");
        let prep_vote = create_consensus_v2_prepare_vote(
            &data_dir,
            &v2_prop,
            v2_tc,
            &data_dir.join(VALIDATOR_KEYS_FILE),
            "validator-0",
        )
        .expect("prep vote");
        let prep_qc = certify_and_persist_consensus_v2_votes(
            &data_dir,
            v2_prop.round,
            postfiat_types::ConsensusV2Phase::Prepare,
            Some(v2_prop.block.clone()),
            vec![prep_vote],
        )
        .expect("prep qc");
        let precommit_vote = create_consensus_v2_precommit_vote(
            &data_dir,
            &prep_qc,
            &data_dir.join(VALIDATOR_KEYS_FILE),
            "validator-0",
        )
        .expect("precommit vote");
        let precommit_qc = certify_and_persist_consensus_v2_votes(
            &data_dir,
            v2_prop.round,
            postfiat_types::ConsensusV2Phase::Precommit,
            Some(v2_prop.block.clone()),
            vec![precommit_vote],
        )
        .expect("precommit qc");
        let v2_commit = assemble_consensus_v2_commit(
            &data_dir,
            &proposal,
            v2_prop,
            v2_tc.cloned(),
            prep_qc,
            precommit_qc,
        )
        .expect("v2 commit");
        let c_file = root.join(format!("c-v{view}.json"));
        let mut cert = aggregate_block_certificate(BlockCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_file: Some(hb_batch_file.clone()),
            proposal_file: Some(p_file),
            timeout_certificate_file: tc_file.map(Path::to_path_buf),
            block_height: Some(1),
            vote_files: vec![v_file],
            certificate_file: c_file,
        })
        .expect("cert");
        cert.consensus_v2_commit = Some(v2_commit);
        cert.block_hash = Some(
            cert.consensus_v2_commit
                .as_ref()
                .expect("commit")
                .proposal
                .block
                .block_id
                .clone(),
        );
        cert
    };

    // Build view 0 certificate and a real view 1 certificate for the same block
    // before applying view 0 (since view 1 signing needs height 1 pre-apply state).
    let cert_v0 = build_signed_cert(0, None, None);
    let tv0_file = root.join("tv0.json");
    create_block_timeout_vote(BlockTimeoutVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        validator_id: Some("validator-0".to_string()),
        block_height: 1,
        view: 0,
        high_qc_id: RPC_FINALITY_TIMEOUT_HIGH_QC_COMPAT.to_string(),
        vote_file: tv0_file.clone(),
    })
    .expect("timeout vote v0");
    let tc0_file = root.join("tc0.json");
    let tc0 = aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        block_height: 1,
        view: 0,
        vote_files: vec![tv0_file],
        certificate_file: tc0_file.clone(),
    })
    .expect("tc0");
    let cert_v1 = build_signed_cert(1, Some(&tc0_file), tc0.consensus_v2_certificate.as_ref());

    // Apply view 0 block locally.
    let cert_v0_file = root.join("apply-c0.json");
    write_consensus_v2_block_certificate_file(&cert_v0_file, &cert_v0).expect("write c0");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: hb_batch_file.clone(),
        certificate_file: Some(cert_v0_file),
    })
    .expect("apply hb v0");
    let state_after = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status after");

    // Same block delivered with valid view-1 certificate is accepted as already applied!
    let cert_v1_json = serde_json::to_string(&cert_v1).expect("c1 json");
    let frame = frame_message(
        &network_domain_from_topology(&topology),
        "validator-0".to_string(),
        Some("validator-0".to_string()),
        "batch",
        hb_payload_json.as_bytes(),
    )
    .expect("frame");
    let env_v1 = TransportBatchEnvelope {
        schema: TRANSPORT_BATCH_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        batch_kind: "transparent".to_string(),
        frame: frame.clone(),
        auth: None,
        payload_json: hb_payload_json.clone(),
        certificate_json: Some(cert_v1_json),
    };
    let ack =
        transport_already_applied_ack(&data_dir, &topology, "validator-0", &env_v1, &state_after)
            .expect("valid view-1 cert for same block must be already-applied");
    assert!(ack.already_applied);
    assert_eq!(ack.receipt_count, 0);
    validate_transport_batch_ack(&ack, &topology, &local, "validator-0", &env_v1)
        .expect("heartbeat zero-receipt ACK must validate");

    // Non-heartbeat payload with 0 receipts is still rejected by validate_transport_batch_ack.
    let mut non_hb_env = env_v1.clone();
    non_hb_env.payload_json = "{}".to_string();
    assert!(
        validate_transport_batch_ack(&ack, &topology, &local, "validator-0", &non_hb_env).is_err(),
        "non-heartbeat zero-receipt ACK must be rejected"
    );

    // Forged alternate view-1 certificate must be rejected.
    let mut forged = cert_v1.clone();
    forged.certificate.votes.legacy_mut().unwrap()[0].signature_hex = "00".repeat(32);
    let mut forged_env = env_v1.clone();
    forged_env.certificate_json = Some(serde_json::to_string(&forged).expect("forged json"));
    assert!(
        transport_already_applied_ack(
            &data_dir,
            &topology,
            "validator-0",
            &forged_env,
            &state_after,
        )
        .is_err(),
        "forged alternate certificate must be rejected"
    );

    // Proof id for consensus-v2 blocks ignores view, proposer, certificate_id,
    // certificate, and consensus_v2_commit, and matches hot-path proof id.
    let stored_block = NodeStore::new(&data_dir)
        .read_blocks()
        .expect("block log")
        .blocks
        .remove(0);
    let receipt = Receipt {
        tx_id: "a".repeat(96),
        accepted: true,
        code: "ok".to_string(),
        message: "ok".to_string(),
        fee_charged: 0,
        fee_burned: 0,
        minimum_fee: 0,
        account_reserve: 0,
        state_expansion_fee: 0,
        nft_issuer_transfer_fee: 0,
        nft_issuer_transfer_fee_recipient: None,
        nft_collection_flags: 0,
        offer_id: None,
        offer_fills: Vec::new(),
        atomic_swap_legs: None,
        bridge_hold_events: Vec::new(),
    };
    let mut alt_block = stored_block.clone();
    alt_block.header.view = cert_v1.view;
    alt_block.header.proposer = "validator-other".to_string();
    alt_block.header.certificate_id = cert_v1.certificate_id.clone();
    alt_block.header.certificate = cert_v1.certificate.clone();
    alt_block.header.consensus_v2_commit = cert_v1.consensus_v2_commit.clone();

    let id_v0 = postfiat_node::tx_finality_proof_id_for_domain(
        &topology.chain_id,
        &topology.genesis_hash,
        topology.protocol_version,
        &receipt,
        0,
        &stored_block,
    )
    .expect("proof v0");
    let id_v1 = postfiat_node::tx_finality_proof_id_for_domain(
        &topology.chain_id,
        &topology.genesis_hash,
        topology.protocol_version,
        &receipt,
        0,
        &alt_block,
    )
    .expect("proof v1");
    let hot_v1 = transport_hot_tx_finality_proof_id(&topology, &receipt, 0, &alt_block)
        .expect("hot proof v1");
    assert_eq!(id_v0, id_v1);
    assert_eq!(id_v0, hot_v1);

    // Pre-v2 blocks keep legacy behavior (changing view changes proof_id).
    let mut pre_v2_a = stored_block.clone();
    pre_v2_a.header.consensus_v2_commit = None;
    let mut pre_v2_b = pre_v2_a.clone();
    pre_v2_b.header.view = 9;
    let pre_a = postfiat_node::tx_finality_proof_id_for_domain(
        &topology.chain_id,
        &topology.genesis_hash,
        topology.protocol_version,
        &receipt,
        0,
        &pre_v2_a,
    )
    .expect("pre a");
    let pre_b = postfiat_node::tx_finality_proof_id_for_domain(
        &topology.chain_id,
        &topology.genesis_hash,
        topology.protocol_version,
        &receipt,
        0,
        &pre_v2_b,
    )
    .expect("pre b");
    assert_ne!(pre_a, pre_b);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn round_deadlines_scale_with_view_and_batch_limits_shrink_with_failures() {
    assert_eq!(
        scaled_round_deadlines_ms(15_000, 20_000, 300_000, 0),
        (15_000, 20_000)
    );
    assert_eq!(
        scaled_round_deadlines_ms(15_000, 20_000, 300_000, 1),
        (30_000, 40_000)
    );
    assert_eq!(
        scaled_round_deadlines_ms(15_000, 20_000, 300_000, 5),
        (300_000, 300_000)
    );

    assert_eq!(
        effective_batch_limits(1024, 2_000_000, 0, 0),
        (1024, 2_000_000)
    );
    assert_eq!(
        effective_batch_limits(1024, 2_000_000, 1, 0),
        (512, 1_000_000)
    );
    assert_eq!(
        effective_batch_limits(1024, 2_000_000, 0, 2),
        (256, 500_000)
    );
    assert_eq!(effective_batch_limits(1024, 2_000_000, 20, 0), (1, 30));
    assert_eq!(effective_batch_limits(1024, 100, 16, 16), (1, 1));
}

#[test]
fn rpc_refuses_legacy_finality_and_proxy_skip_while_validator_loop_is_live() {
    let root = fresh_temp_dir("rpc-refuse-live");
    let data_dir = init_single_validator_chain(&root, 4, Some(1));
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_120);
    std::fs::create_dir_all(validator_loop_dir(&data_dir)).expect("loop dir");
    write_heartbeat(
        &data_dir,
        &ValidatorLoopHeartbeat {
            schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
            node_id: "validator-0".to_string(),
            pid: std::process::id(),
            unix_ms: unix_ms(),
            height: 1,
            view: 0,
        },
    );
    assert!(validator_loop_is_live(&data_dir));

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind rpc");
    let port = listener.local_addr().expect("addr").port();
    let options = RpcServeOptions {
        data_dir: data_dir.clone(),
        spool_dir: data_dir.join("runtime/rpc-spool"),
        ready_file: data_dir.join("runtime/rpc-ready.json"),
        bind_host: "127.0.0.1".to_string(),
        port,
        max_requests: 5,
        timeout_ms: 15_000,
        child_timeout_ms: 15_000,
        event_log: None,
        allow_mempool_submit: true,
        allow_mempool_submit_finality: true,
        allow_orchard_batch_create: false,
        allow_private_action_admission: false,
        owned_lane_enabled: true,
        finality_topology_file: topology_file,
        finality_key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        finality_proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        finality_signer_socket: None,
        finality_artifact_root: data_dir.join("finality-artifacts"),
        finality_timeout_ms: 5_000,
        finality_send_retries: 0,
        finality_retry_backoff_ms: 10,
        finality_vote_phase_deadline_ms: 5_000,
        finality_quorum_early_full_propagation: true,
        max_mempool_submit_per_peer: 100,
        max_mempool_submit_total: 100,
        max_orchard_batch_create_per_peer: 1,
        max_orchard_batch_create_total: 1,
        max_orchard_batch_create_concurrent: 1,
        max_child_dispatch_concurrent: 4,
        max_child_dispatch_per_peer: 4,
        keep_alive: false,
        rpc_profile: RpcServeProfile::Standard,
        max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
    };
    let server = thread::spawn(move || rpc_serve_inner(options, Some(listener)));

    let r1 = send_rpc(
        port,
        &RpcRequest::new(
            "tv-1",
            "consensus_v2_timeout_vote",
            serde_json::json!({ "block_height": 1, "view": 0 }),
        ),
    );
    assert!(!r1.ok);
    assert_eq!(
        r1.error.as_ref().map(|e| e.code.as_str()),
        Some("rpc_validator_loop_active")
    );

    let r2 = send_rpc(
        port,
        &RpcRequest::new(
            "shield-1",
            "shield_batch_finality",
            serde_json::json!({ "batch_json": "{}" }),
        ),
    );
    assert!(!r2.ok);
    assert_eq!(
        r2.error.as_ref().map(|e| e.code.as_str()),
        Some("rpc_validator_loop_active")
    );

    let r3 = send_rpc(
        port,
        &RpcRequest::new(
            "skip-view",
            "mempool_submit_signed_transfer_finality",
            serde_json::json!({ "signed_transfer_json": "{}", "view": 1 }),
        ),
    );
    assert!(!r3.ok);
    assert_eq!(
        r3.error.as_ref().map(|e| e.code.as_str()),
        Some("rpc_validator_loop_active")
    );

    let r3b = send_rpc(
        port,
        &RpcRequest::new(
            "skip-proxy-view",
            "mempool_submit_signed_transfer_finality",
            serde_json::json!({ "signed_transfer_json": "{}", "proxy_consensus_view": 1 }),
        ),
    );
    assert!(!r3b.ok);
    assert_eq!(
        r3b.error.as_ref().map(|e| e.code.as_str()),
        Some("rpc_validator_loop_active")
    );

    let r4 = send_rpc(
        port,
        &RpcRequest::new(
            "skip-votes",
            "mempool_submit_signed_transfer_finality",
            serde_json::json!({
                "signed_transfer_json": "{}",
                "proxy_timeout_votes_encoding": "json"
            }),
        ),
    );
    assert!(!r4.ok);
    assert_eq!(
        r4.error.as_ref().map(|e| e.code.as_str()),
        Some("rpc_validator_loop_active")
    );

    server.join().expect("rpc thread").expect("rpc serve");
    clear_heartbeat(&data_dir);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn dos_hardening_unverified_cert_fair_queue_vote_eviction_and_artifact_pruning() {
    let root = fresh_temp_dir("dos-hardening");
    let data_dir = init_single_validator_chain(&root, 4, Some(1));
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_130);
    let loop_dir = validator_loop_dir(&data_dir);
    std::fs::create_dir_all(loop_dir.join("rounds")).expect("rounds");

    // 1. Unverified timeout certificate must never touch disk.
    let inbox = register_inbox(&data_dir, 300_000, 0).expect("register inbox");
    let forged_cert = BlockTimeoutCertificateFile {
        schema: "postfiat.block_timeout_certificate.v1".to_string(),
        chain_id: "postfiat-vloop-unit".to_string(),
        genesis_hash: "00".repeat(32),
        protocol_version: 1,
        block_height: 1,
        view: 5,
        hotstuff_certificate_id: "bad-hs".to_string(),
        certificate_id: "bad".to_string(),
        certificate: postfiat_node::BlockTimeoutCertificate {
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            registry_root: "00".repeat(32),
            high_qc_id: String::new(),
            votes: Vec::new(),
        },
        consensus_v2_certificate: None,
        consensus_v2_high_qcs: Vec::new(),
    };
    inbox
        .certificates
        .lock()
        .expect("lock")
        .entry("validator-1".to_string())
        .or_default()
        .push_back(forged_cert);
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 300_000,
        view_timeout_ms: 30_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 50,
        max_block_transactions: 64,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 5_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: "validator-0".to_string(),
        loop_dir: loop_dir.clone(),
        events: Arc::new(Mutex::new(None)),
        workers: PeerWorkers::default(),
        inbox: Arc::clone(&inbox),
        heartbeat_height: Arc::new(AtomicU64::new(1)),
        heartbeat_view: Arc::new(AtomicU64::new(0)),
        report: ValidatorLoopReport::default(),
    };
    let now = Instant::now();
    let mut state = LoopState {
        height: 1,
        view: 0,
        consecutive_failures: 0,
        timeout_certificate: None,
        view_entered: now,
        expected_since: None,
        last_block_at: now,
        proposed: BTreeSet::new(),
        timeout_sent_at: BTreeMap::new(),
        leader_reshared: BTreeSet::new(),
        timer_extended: BTreeSet::new(),
        verified_votes: BTreeMap::new(),
        failed_aggregations: BTreeSet::new(),
        shared_tx_ids: BTreeSet::new(),
        context: None,
    };
    absorb_inbox(&mut runtime, &mut state).expect("absorb inbox");
    assert!(
        !loop_dir.join("timeouts").join("h1").join("v5").exists(),
        "forged certificate must not create timeout directory on disk"
    );
    assert_eq!(state.view, 0);
    unregister_inbox(&data_dir);

    // 2. Per-peer shared entry queue dequeues round-robin across peers.
    let mut queues: BTreeMap<String, VecDeque<postfiat_types::MempoolState>> = BTreeMap::new();
    for _ in 0..4 {
        queues
            .entry("validator-1".to_string())
            .or_default()
            .push_back(postfiat_types::MempoolState::empty());
    }
    for _ in 0..2 {
        queues
            .entry("validator-2".to_string())
            .or_default()
            .push_back(postfiat_types::MempoolState::empty());
    }
    let mut last = None;
    let mut order = Vec::new();
    while pop_shared_entry_round_robin(&mut queues, &mut last).is_some() {
        order.push(last.clone().expect("last peer"));
    }
    assert_eq!(
        order,
        vec![
            "validator-1",
            "validator-2",
            "validator-1",
            "validator-2",
            "validator-1",
            "validator-1",
        ]
    );

    // 3. Far-future timeout votes are evicted when a nearer view arrives.
    let dummy_vote = |view: u64| BlockTimeoutVoteFile {
        schema: "postfiat.block_timeout_vote.v1".to_string(),
        chain_id: "c".to_string(),
        genesis_hash: "00".repeat(32),
        protocol_version: 1,
        block_height: 1,
        view,
        vote: postfiat_node::BlockTimeoutVote {
            vote_id: format!("v-{view}"),
            validator: "validator-1".to_string(),
            high_qc_id: String::new(),
            algorithm_id: "ml-dsa-65".to_string(),
            registry_root: "00".repeat(32),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        },
        consensus_v2_vote: None,
        consensus_v2_high_qc: None,
    };
    let mut verified_votes = BTreeMap::new();
    for view in 10..(10 + MAX_TIMEOUT_VIEWS_HELD as u64) {
        assert!(insert_verified_timeout_vote_bounded(
            &mut verified_votes,
            dummy_vote(view)
        ));
    }
    assert_eq!(verified_votes.len(), MAX_TIMEOUT_VIEWS_HELD);
    // An even farther view is rejected at capacity.
    assert!(!insert_verified_timeout_vote_bounded(
        &mut verified_votes,
        dummy_vote(10 + MAX_TIMEOUT_VIEWS_HELD as u64 + 5)
    ));
    // A nearer view evicts the farthest view and is retained.
    assert!(insert_verified_timeout_vote_bounded(
        &mut verified_votes,
        dummy_vote(1)
    ));
    assert!(verified_votes.contains_key(&(1, 1)));
    assert!(!verified_votes.contains_key(&(1, 10 + MAX_TIMEOUT_VIEWS_HELD as u64 - 1)));

    // 4. Advancing past 64 views at one height prunes older verified_votes and
    //    failed_aggregations so view 64 votes are still admitted.
    state.height = 1;
    state.view = 0;
    state.verified_votes.clear();
    state.failed_aggregations.clear();
    for view in 0..(MAX_TIMEOUT_VIEWS_HELD as u64) {
        assert!(insert_verified_timeout_vote_bounded(
            &mut state.verified_votes,
            dummy_vote(view)
        ));
        state.failed_aggregations.insert((1, view, 1));
    }
    assert_eq!(state.verified_votes.len(), MAX_TIMEOUT_VIEWS_HELD);
    let cert_view_63 = BlockTimeoutCertificateFile {
        schema: "postfiat.block_timeout_certificate.v1".to_string(),
        chain_id: "postfiat-vloop-unit".to_string(),
        genesis_hash: "00".repeat(32),
        protocol_version: 1,
        block_height: 1,
        view: (MAX_TIMEOUT_VIEWS_HELD as u64) - 1,
        hotstuff_certificate_id: "hs-63".to_string(),
        certificate_id: "tc-63".to_string(),
        certificate: postfiat_node::BlockTimeoutCertificate {
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            registry_root: "00".repeat(32),
            high_qc_id: String::new(),
            votes: Vec::new(),
        },
        consensus_v2_certificate: None,
        consensus_v2_high_qcs: Vec::new(),
    };
    adopt_certificate(
        &mut runtime,
        &mut state,
        cert_view_63,
        loop_dir.join("tc-63.json"),
        "test",
    );
    assert_eq!(state.view, MAX_TIMEOUT_VIEWS_HELD as u64);
    assert!(
        state.verified_votes.is_empty(),
        "adopt_certificate must prune votes from views below next_view"
    );
    assert!(
        state.failed_aggregations.is_empty(),
        "adopt_certificate must prune failed aggregations from views below next_view"
    );
    assert!(
        insert_verified_timeout_vote_bounded(
            &mut state.verified_votes,
            dummy_vote(MAX_TIMEOUT_VIEWS_HELD as u64)
        ),
        "view 64 vote must be admitted after advancing past 64 views"
    );
    assert!(state
        .verified_votes
        .contains_key(&(1, MAX_TIMEOUT_VIEWS_HELD as u64)));

    // 5. Old timeout and round directories beyond retention window are cleaned up.
    let old_to = loop_dir.join("timeouts").join("h1").join("v0");
    let keep_to = loop_dir.join("timeouts").join("h20").join("v0");
    let old_rd = loop_dir.join("rounds").join("h2-v0-123");
    let keep_rd = loop_dir.join("rounds").join("h22-v0-456");
    for dir in [&old_to, &keep_to, &old_rd, &keep_rd] {
        std::fs::create_dir_all(dir).expect("create artifact dir");
    }
    prune_old_loop_artifacts(&loop_dir, 25);
    assert!(!loop_dir.join("timeouts").join("h1").exists());
    assert!(keep_to.exists());
    assert!(!old_rd.exists());
    assert!(keep_rd.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn loop_lifecycle_guard_clears_heartbeat_and_inbox_on_panic_unwind() {
    let root = fresh_temp_dir("lifecycle-panic");
    let data_dir = init_single_validator_chain(&root, 4, Some(1));
    std::fs::create_dir_all(validator_loop_dir(&data_dir)).expect("loop dir");
    let inbox = register_inbox(&data_dir, 300_000, 0).expect("register inbox");
    let heartbeat_height = Arc::new(AtomicU64::new(1));
    let heartbeat_view = Arc::new(AtomicU64::new(0));
    write_heartbeat(
        &data_dir,
        &ValidatorLoopHeartbeat {
            schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
            node_id: "validator-0".to_string(),
            pid: std::process::id(),
            unix_ms: unix_ms(),
            height: 1,
            view: 0,
        },
    );
    assert!(validator_loop_is_live(&data_dir));
    assert!(lookup_inbox(&data_dir).is_some());

    let shutdown = AtomicBool::new(false);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        thread::scope(|scope| {
            let admission_stop = Arc::new(AtomicBool::new(false));
            let admission = {
                let inbox = Arc::clone(&inbox);
                let stop = Arc::clone(&admission_stop);
                let dir = data_dir.clone();
                scope.spawn(move || run_shared_entry_admission(&dir, &inbox, &stop))
            };
            let heartbeat_stop = Arc::new(AtomicBool::new(false));
            let heartbeat_refresher = {
                let dir = data_dir.clone();
                let height = Arc::clone(&heartbeat_height);
                let view = Arc::clone(&heartbeat_view);
                let stop = Arc::clone(&heartbeat_stop);
                let shutdown_ref = &shutdown;
                scope.spawn(move || {
                    run_heartbeat_refresher(
                        &dir,
                        "validator-0",
                        &height,
                        &view,
                        &stop,
                        shutdown_ref,
                    )
                })
            };
            let _guard = LoopLifecycleGuard {
                data_dir: data_dir.clone(),
                inbox: Arc::clone(&inbox),
                heartbeat_stop,
                heartbeat_refresher: Some(heartbeat_refresher),
                admission_stop,
                admission: Some(admission),
            };
            panic!("simulated loop_tick panic");
        });
    }));
    assert!(panicked.is_err());
    assert!(
        !validator_loop_is_live(&data_dir),
        "heartbeat.json must be cleared after loop panic unwind"
    );
    assert!(
        lookup_inbox(&data_dir).is_none(),
        "inbox must be unregistered after loop panic unwind"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval() {
    let root = fresh_temp_dir("voter-hb-policy");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind transport");
    let port = listener.local_addr().expect("addr").port();
    let topology_file = write_single_validator_topology(&root, &data_dir, port);
    let vote_dir = data_dir.join("votes");

    // Build an empty heartbeat proposal for height 1 view 0 before starting
    // the heartbeat policy timer so slow debug-build signing cannot exhaust
    // the minimum voter interval before the early vote request arrives.
    let hb_batch = root.join("hb.json");
    assert!(write_heartbeat_batch(&data_dir, 1, &hb_batch).expect("hb batch"));
    let hb_proposal = root.join("hb-prop.json");
    let proposal_file = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: hb_batch.clone(),
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: hb_proposal.clone(),
    })
    .expect("propose hb");
    let v2_prop = create_consensus_v2_proposal_for_block(
        &data_dir,
        &proposal_file,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("v2 prop");

    let _inbox = register_inbox(&data_dir, 2_500, 0).expect("register inbox");

    // Start the real transport validator service so we exercise
    // handle_transport_block_vote_line end to end.
    let shutdown = Arc::new(AtomicBool::new(false));
    let serve_shutdown = Arc::clone(&shutdown);
    let serve_data = data_dir.clone();
    let serve_topo = topology_file.clone();
    let serve_votes = vote_dir.clone();
    let serve = thread::spawn(move || {
        crate::transport_runtime::transport_validator_serve_inner(
            serve_data.clone(),
            serve_topo,
            serve_data.join(VALIDATOR_KEYS_FILE),
            serve_votes,
            Some("127.0.0.1".to_string()),
            10,
            5_000,
            None,
            true,
            Some(TransportShieldedVerifierPrewarmReport {
                schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                requested: true,
                total_ms: 0.0,
                asset_orchard_swap_verifier_warm: true,
                asset_orchard_swap_verifier_ms: Some(0.0),
                asset_orchard_private_egress_verifier_warm: true,
                asset_orchard_private_egress_verifier_ms: Some(0.0),
                asset_orchard_private_egress_verifier_breakdown: None,
            }),
            false,
            &mut Some(listener),
            &serve_shutdown,
        )
    });

    // Immediately requesting a prepare vote must be refused before signing/locking.
    let early = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: hb_batch.clone(),
        proposal_file: hb_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: v2_prop.clone(),
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("early-vote.json"),
        timeout_ms: 5_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        early
            .as_ref()
            .is_err_and(|e| e.contains("before minimum voter interval")),
        "expected voter to refuse too-early heartbeat prepare vote, got {early:?}"
    );
    assert!(
        !vote_dir.join("1.0.validator-0.block_vote.json").exists(),
        "refused early heartbeat must not write a signed vote"
    );

    // Wait past the minimum interval (2,250 ms for heartbeat_interval_ms=2,500) and retry.
    thread::sleep(Duration::from_millis(2_350));
    let allowed = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file,
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: hb_batch,
        proposal_file: hb_proposal,
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: v2_prop,
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("allowed-vote.json"),
        timeout_ms: 5_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        allowed.is_ok(),
        "heartbeat prepare vote after minimum interval must succeed: {allowed:?}"
    );

    // Observing tip height 1 resets the timer; re-observing 1 does not.
    note_tip_height_observed(&data_dir, 1);
    assert!(check_heartbeat_prepare_vote_allowed(&data_dir, 2).is_err());
    thread::sleep(Duration::from_millis(2_350));
    note_tip_height_observed(&data_dir, 1);
    assert!(check_heartbeat_prepare_vote_allowed(&data_dir, 2).is_ok());

    shutdown.store(true, Ordering::Release);
    let _ = serve.join();
    unregister_inbox(&data_dir);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn signer_registration_stays_active_across_multiple_serve_passes() {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::geteuid() };
    let tmp = std::env::temp_dir()
        .canonicalize()
        .expect("canonical temp dir");
    let safe_tmp = tmp.ancestors().all(|path| {
        std::fs::metadata(path).is_ok_and(|m| {
            (m.uid() == uid || m.uid() == 0)
                && (m.mode() & 0o022 == 0 || (m.uid() == 0 && m.mode() & 0o1000 != 0))
        })
    });
    if !safe_tmp {
        return;
    }
    let root = tmp.join(format!(
        "pf-vloop-signer-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("root");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("root mode");
    let data_dir = init_single_validator_chain(&root, 4, Some(1));
    let signer_dir = root.join("signer");
    std::fs::create_dir_all(&signer_dir).expect("signer dir");
    std::fs::set_permissions(&signer_dir, std::fs::Permissions::from_mode(0o700))
        .expect("signer mode");
    let key_file = signer_dir.join(VALIDATOR_KEYS_FILE);
    std::fs::rename(data_dir.join(VALIDATOR_KEYS_FILE), &key_file).expect("move key out");
    let socket = signer_dir.join("validator.sock");
    let local = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let signer_options = postfiat_node::ValidatorSignerServeOptions {
        state_dir: signer_dir.join("guard"),
        initialize_state: true,
        chain_id: Some(local.chain_id.clone()),
        genesis_hash: Some(local.genesis_hash.clone()),
        min_height: None,
        import_owned_locks: None,
        import_fastswap_state: None,
        import_consensus_marks: None,
        key_file,
        proposal_key_file: None,
        socket: socket.clone(),
        allowed_peer_uids: vec![uid],
        socket_group: None,
        deadline_ms: 5_000,
        max_connections: None,
    };
    let _signer_thread = thread::spawn(move || {
        postfiat_node::validator_signer_serve(signer_options, |_| {
            let _ = ready_tx.send(());
        })
    });
    ready_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("signer ready");

    // Register once before serve passes.
    let guards =
        transport_runtime::prepare_transport_validator_serve_process(&data_dir, Some(&socket))
            .expect("prepare serve process");

    let run_one_pass = |port_holder: TcpListener| {
        let port = port_holder.local_addr().expect("addr").port();
        let topo_file = write_single_validator_topology(&root, &data_dir, port);
        let pass_shutdown = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&pass_shutdown);
        let serve_data = data_dir.clone();
        let serve_sock = socket.clone();
        let handle = thread::spawn(move || {
            crate::transport_runtime::transport_validator_serve_inner(
                serve_data.clone(),
                topo_file,
                serve_sock,
                serve_data.join("votes"),
                Some("127.0.0.1".to_string()),
                10,
                5_000,
                None,
                true,
                Some(TransportShieldedVerifierPrewarmReport {
                    schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                    requested: true,
                    total_ms: 0.0,
                    asset_orchard_swap_verifier_warm: true,
                    asset_orchard_swap_verifier_ms: Some(0.0),
                    asset_orchard_private_egress_verifier_warm: true,
                    asset_orchard_private_egress_verifier_ms: Some(0.0),
                    asset_orchard_private_egress_verifier_breakdown: None,
                }),
                false,
                &mut Some(port_holder),
                &stop,
            )
        });
        thread::sleep(Duration::from_millis(80));
        pass_shutdown.store(true, Ordering::Release);
        handle.join().expect("serve thread").expect("serve pass");
    };

    // Pass 1 completes, signer stays registered between passes!
    run_one_pass(TcpListener::bind(("127.0.0.1", 0)).expect("bind 1"));
    let topo_between =
        read_topology_file(&write_single_validator_topology(&root, &data_dir, 45_140))
            .expect("topology");
    let frame = frame_message(
        &network_domain_from_topology(&topo_between),
        "validator-0".to_string(),
        Some("validator-0".to_string()),
        "batch",
        b"between-passes",
    )
    .expect("frame");
    sign_transport_envelope_auth(&data_dir, &topo_between, "validator-0", &frame)
        .expect("signer must remain registered between serve passes");

    // Pass 2 completes, signer is still registered until guards drop!
    run_one_pass(TcpListener::bind(("127.0.0.1", 0)).expect("bind 2"));
    sign_transport_envelope_auth(&data_dir, &topo_between, "validator-0", &frame)
        .expect("signer must remain registered after second serve pass");

    drop(guards);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn heartbeat_blocks_compose_with_block_clock_pre_and_post_activation_and_reject_tampered_clock() {
    let root = fresh_temp_dir("heartbeat-block-clock");
    let data_dir = root.join("v0");
    let topology_file = root.join("topology.json");
    let chain_id = "postfiat-heartbeat-block-clock-test";
    let status0 = postfiat_node::init_consensus_v2_with_native_supply_and_activations(
        InitConsensusV2Options {
            data_dir: data_dir.clone(),
            chain_id: chain_id.to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1,
            storage_activation_height: None,
        },
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        Some(1),
        Some(2),
    )
    .expect("init with both heartbeat and block_clock activations");
    let topology = postfiat_node::write_consensus_v2_topology_with_native_supply_and_activations(
        TopologyConsensusV2Options {
            chain_id: chain_id.to_string(),
            validators: 1,
            base_port: 45_150,
            rpc_base_port: None,
            hosts: None,
            output_file: topology_file.clone(),
            activation_height: 1,
            storage_activation_height: None,
        },
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        Some(1),
        Some(2),
    )
    .expect("write topology with both activations");
    assert_eq!(status0.genesis_hash, topology.genesis_hash);
    validator_keys(ValidatorKeysOptions {
        data_dir: data_dir.clone(),
        validators: 1,
        local_only: false,
    })
    .expect("validator keys");

    let apply_heartbeat_at = |height: u64| -> (PathBuf, BlockCertificateFile) {
        let hb_batch = root.join(format!("hb-{height}.json"));
        assert!(write_heartbeat_batch(&data_dir, height, &hb_batch).expect("write heartbeat"));
        let p_file = root.join(format!("p-{height}.json"));
        let proposal = propose_batch(BatchProposalOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_kind: Some("transparent".to_string()),
            batch_file: hb_batch.clone(),
            key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
            validator_id: Some("validator-0".to_string()),
            view: Some(0),
            timeout_certificate_file: None,
            proposal_file: p_file.clone(),
        })
        .expect("propose heartbeat");
        let v_file = root.join(format!("v-{height}.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some("validator-0".to_string()),
            batch_file: Some(hb_batch.clone()),
            proposal_file: Some(p_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(height),
            vote_file: v_file.clone(),
        })
        .expect("vote heartbeat");
        let v2_prop = create_consensus_v2_proposal_for_block(
            &data_dir,
            &proposal,
            None,
            &data_dir.join(VALIDATOR_KEYS_FILE),
        )
        .expect("v2 prop");
        let prep_vote = create_consensus_v2_prepare_vote(
            &data_dir,
            &v2_prop,
            None,
            &data_dir.join(VALIDATOR_KEYS_FILE),
            "validator-0",
        )
        .expect("prep vote");
        let prep_qc = certify_and_persist_consensus_v2_votes(
            &data_dir,
            v2_prop.round,
            postfiat_types::ConsensusV2Phase::Prepare,
            Some(v2_prop.block.clone()),
            vec![prep_vote],
        )
        .expect("prep qc");
        let precommit_vote = create_consensus_v2_precommit_vote(
            &data_dir,
            &prep_qc,
            &data_dir.join(VALIDATOR_KEYS_FILE),
            "validator-0",
        )
        .expect("precommit vote");
        let precommit_qc = certify_and_persist_consensus_v2_votes(
            &data_dir,
            v2_prop.round,
            postfiat_types::ConsensusV2Phase::Precommit,
            Some(v2_prop.block.clone()),
            vec![precommit_vote],
        )
        .expect("precommit qc");
        let v2_commit = assemble_consensus_v2_commit(
            &data_dir,
            &proposal,
            v2_prop,
            None,
            prep_qc,
            precommit_qc,
        )
        .expect("v2 commit");
        let c_file = root.join(format!("c-{height}.json"));
        let mut cert = aggregate_block_certificate(BlockCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_file: Some(hb_batch.clone()),
            proposal_file: Some(p_file),
            timeout_certificate_file: None,
            block_height: Some(height),
            vote_files: vec![v_file],
            certificate_file: c_file.clone(),
        })
        .expect("cert");
        cert.consensus_v2_commit = Some(v2_commit);
        cert.block_hash = Some(
            cert.consensus_v2_commit
                .as_ref()
                .expect("commit")
                .proposal
                .block
                .block_id
                .clone(),
        );
        write_consensus_v2_block_certificate_file(&c_file, &cert).expect("write cert");
        apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: hb_batch.clone(),
            certificate_file: Some(c_file),
        })
        .expect("apply heartbeat");
        (hb_batch, cert)
    };

    // Height 1: heartbeat active, block clock not yet active.
    let (_hb1, cert1) = apply_heartbeat_at(1);
    assert_eq!(cert1.block_time_ms, None);
    assert!(cert1.late_votes.is_empty());

    // Height 2: both heartbeat and block clock active.
    let (hb2, cert2) = apply_heartbeat_at(2);
    let block2_time = cert2
        .block_time_ms
        .expect("height 2 must carry block_time_ms");
    assert!(block2_time > 0);
    assert!(cert2.late_votes.is_empty());

    let store = NodeStore::new(&data_dir);
    let blocks = store.read_blocks().expect("read blocks");
    assert_eq!(blocks.blocks.len(), 2);
    assert_eq!(blocks.blocks[0].header.block_time_ms, None);
    assert_eq!(blocks.blocks[1].header.block_time_ms, Some(block2_time));

    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify_blocks succeeds across heartbeat + block_clock activation boundary");

    // A tampered block_time_ms on an already-applied certificate must be rejected.
    let mut tampered = cert2.clone();
    tampered.block_time_ms = Some(block2_time.saturating_add(1));
    let err = postfiat_node::verify_consensus_v2_already_applied_certificate(
        &data_dir,
        &blocks.blocks[1],
        &tampered,
    )
    .expect_err("tampered block_time_ms must be rejected");
    assert!(
        err.to_string().contains("block clock fields differ"),
        "unexpected error: {err}"
    );
    let hb2_json = std::fs::read_to_string(&hb2).expect("read hb2");
    let frame = frame_message(
        &network_domain_from_topology(&topology),
        "validator-0".to_string(),
        Some("validator-0".to_string()),
        "batch",
        hb2_json.as_bytes(),
    )
    .expect("frame");
    let state_after = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    let env_tampered = TransportBatchEnvelope {
        schema: TRANSPORT_BATCH_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        batch_kind: "transparent".to_string(),
        frame,
        auth: None,
        payload_json: hb2_json,
        certificate_json: Some(serde_json::to_string(&tampered).expect("tampered json")),
    };
    assert!(
        transport_already_applied_ack(
            &data_dir,
            &topology,
            "validator-0",
            &env_tampered,
            &state_after,
        )
        .is_err(),
        "transport_already_applied_ack must reject tampered block_time_ms"
    );

    let _ = std::fs::remove_dir_all(&root);
}

fn init_single_validator_redb_chain(root: &Path) -> PathBuf {
    let data_dir = root.join("validator-0");
    postfiat_node::init_consensus_v2_with_heartbeat_activation(
        InitConsensusV2Options {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-vloop-redb".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1,
            storage_activation_height: Some(1),
        },
        Some(1),
    )
    .expect("init single validator redb chain");
    data_dir
}

fn commit_single_validator_mempool_block(
    work_dir: &Path,
    data_dir: &Path,
    height: u64,
    max_transactions: usize,
) -> Result<(), String> {
    std::fs::create_dir_all(work_dir)
        .map_err(|error| format!("create block work dir failed: {error}"))?;
    let batch_file = work_dir.join(format!("b{height}.json"));
    create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file: batch_file.clone(),
        max_transactions,
    })
    .map_err(|error| format!("create mempool batch failed at height {height}: {error}"))?;
    let proposal_file = work_dir.join(format!("p{height}.json"));
    let proposal_val = propose_batch(BatchProposalOptions {
        data_dir: data_dir.to_path_buf(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: batch_file.clone(),
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: proposal_file.clone(),
    })
    .map_err(|error| format!("propose batch failed at height {height}: {error}"))?;
    let vote_file = work_dir.join(format!("v{height}.json"));
    create_block_vote(BlockVoteOptions {
        data_dir: data_dir.to_path_buf(),
        verify_block_log: false,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        validator_id: Some("validator-0".to_string()),
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(height),
        vote_file: vote_file.clone(),
    })
    .map_err(|error| format!("create block vote failed at height {height}: {error}"))?;
    let consensus_v2_proposal = create_consensus_v2_proposal_for_block(
        data_dir,
        &proposal_val,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .map_err(|error| format!("create consensus v2 proposal failed at height {height}: {error}"))?;
    let prepare_vote = create_consensus_v2_prepare_vote(
        data_dir,
        &consensus_v2_proposal,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
        "validator-0",
    )
    .map_err(|error| format!("create prepare vote failed at height {height}: {error}"))?;
    let prepare_qc = certify_and_persist_consensus_v2_votes(
        data_dir,
        consensus_v2_proposal.round,
        postfiat_types::ConsensusV2Phase::Prepare,
        Some(consensus_v2_proposal.block.clone()),
        vec![prepare_vote],
    )
    .map_err(|error| format!("certify prepare qc failed at height {height}: {error}"))?;
    let precommit_vote = create_consensus_v2_precommit_vote(
        data_dir,
        &prepare_qc,
        &data_dir.join(VALIDATOR_KEYS_FILE),
        "validator-0",
    )
    .map_err(|error| format!("create precommit vote failed at height {height}: {error}"))?;
    let precommit_qc = certify_and_persist_consensus_v2_votes(
        data_dir,
        consensus_v2_proposal.round,
        postfiat_types::ConsensusV2Phase::Precommit,
        Some(consensus_v2_proposal.block.clone()),
        vec![precommit_vote],
    )
    .map_err(|error| format!("certify precommit qc failed at height {height}: {error}"))?;
    let v2_commit = assemble_consensus_v2_commit(
        data_dir,
        &proposal_val,
        consensus_v2_proposal,
        None,
        prepare_qc,
        precommit_qc,
    )
    .map_err(|error| format!("assemble consensus v2 commit failed at height {height}: {error}"))?;
    let cert_file = work_dir.join(format!("c{height}.json"));
    let mut cert = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.to_path_buf(),
        verify_block_log: false,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(height),
        vote_files: vec![vote_file],
        certificate_file: cert_file.clone(),
    })
    .map_err(|error| format!("aggregate block cert failed at height {height}: {error}"))?;
    cert.consensus_v2_commit = Some(v2_commit);
    cert.block_hash = Some(
        cert.consensus_v2_commit
            .as_ref()
            .expect("commit")
            .proposal
            .block
            .block_id
            .clone(),
    );
    write_consensus_v2_block_certificate_file(&cert_file, &cert)
        .map_err(|error| format!("write block cert failed at height {height}: {error}"))?;
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file: Some(cert_file),
    })
    .map_err(|error| format!("apply batch failed at height {height}: {error}"))?;
    Ok(())
}

fn sign_transfer_from_data_dir(
    data_dir: &Path,
    key: &DevKeyFile,
    to: &str,
    amount: u64,
    sequence: u64,
) -> SignedTransfer {
    let genesis = NodeStore::new(data_dir).read_genesis().expect("genesis");
    let unsigned = postfiat_types::UnsignedTransfer {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: key.address.clone(),
        to: to.to_string(),
        amount,
        fee: 100,
        sequence,
        orchard_deposit_binding: None,
    };
    let private_key = hex_to_bytes(&key.private_key_hex).expect("private key hex");
    let signature =
        postfiat_crypto_provider::ml_dsa_65_sign(&private_key, &unsigned.signing_bytes())
            .expect("sign transfer");
    SignedTransfer {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

#[test]
fn tx_finality_miss_on_redb_does_not_scan_blocks() {
    let root = fresh_temp_dir("tx-finality-miss-no-scan");
    let data_dir = init_single_validator_redb_chain(&root);
    let faucet = data_dir.join("faucet_key.json");
    let work_dir = root.join("blocks");

    for height in 1..=10u64 {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(height as usize),
            amount: 100,
        })
        .expect("admit transfer");
        commit_single_validator_mempool_block(&work_dir, &data_dir, height, 1)
            .expect("commit block");
    }

    let store = NodeStore::new(&data_dir);
    assert!(
        store.transactional_storage_active().expect("active"),
        "transactional storage must be active"
    );
    let transactional = store.transactional_store().expect("transactional store");
    transactional.reset_work_counters();

    let missing_tx_id = "a".repeat(96);
    let err = tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.clone(),
        tx_id: missing_tx_id,
        audit_block_log: false,
    })
    .expect_err("missing tx_id must return not found");

    assert!(
        postfiat_node::tx_finality_error_is_transaction_not_found(&err),
        "expected transaction not found error, got: {err}"
    );
    let work = transactional.work_counters();
    assert!(
        work.records_read < 10,
        "tx_finality miss on redb must not scan block history (records_read={}, full_history_scans={})",
        work.records_read,
        work.full_history_scans
    );

    drop(transactional);
    let _ = std::fs::remove_dir_all(&root);
}

const TWO_PROCESS_FINALITY_CHILD_ENV: &str = "POSTFIAT_TWO_PROCESS_FINALITY_CHILD";

#[derive(serde::Serialize, serde::Deserialize)]
struct TwoProcessFinalityChildSpec {
    work_dir: PathBuf,
    data_dir: PathBuf,
    height: u64,
    max_transactions: usize,
}

#[test]
#[ignore = "started as a child process by the two-process redb starvation test"]
fn two_process_child_commits_mempool_block() {
    let Ok(raw) = std::env::var(TWO_PROCESS_FINALITY_CHILD_ENV) else {
        return;
    };
    let spec: TwoProcessFinalityChildSpec = serde_json::from_str(&raw).expect("child spec");
    let started = Instant::now();
    match postfiat_node::hold_transactional_store(&spec.data_dir) {
        Ok(Some(lease)) => {
            println!("CHILD store opened in {} ms", started.elapsed().as_millis());
            drop(lease);
        }
        Ok(None) => panic!("CHILD transactional store is not active"),
        Err(error) => panic!("CHILD failed to open transactional store: {error}"),
    }
    commit_single_validator_mempool_block(
        &spec.work_dir,
        &spec.data_dir,
        spec.height,
        spec.max_transactions,
    )
    .expect("CHILD commit mempool block");
    println!(
        "CHILD committed height {} in {} ms",
        spec.height,
        started.elapsed().as_millis()
    );
}

#[test]
fn sixteen_waiting_finality_submits_do_not_starve_sibling_redb_writer() {
    const CLIENTS: usize = 16;
    const PREFIX_BLOCKS: u64 = 12;

    let root = fresh_temp_dir("sixteen-finality-no-starve");
    let data_dir = init_single_validator_redb_chain(&root);
    let faucet = data_dir.join("faucet_key.json");
    let work_dir = root.join("blocks");

    // Fund 16 distinct senders in block 1 so transactional redb + sidecar activate.
    let senders = (0..CLIENTS).map(|_| new_account()).collect::<Vec<_>>();
    for sender in &senders {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet.clone()),
            to: sender.address.clone(),
            amount: 10_000,
        })
        .expect("admit funding transfer");
    }
    commit_single_validator_mempool_block(&work_dir, &data_dir, 1, CLIENTS)
        .expect("commit funding block");

    // Commit additional blocks so redb has a non-trivial block log.
    for height in 2..=PREFIX_BLOCKS {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(height as usize),
            amount: 100,
        })
        .expect("admit prefix transfer");
        commit_single_validator_mempool_block(&work_dir, &data_dir, height, 1)
            .expect("commit prefix block");
    }

    let store = NodeStore::new(&data_dir);
    assert!(
        store.transactional_storage_active().expect("active"),
        "transactional storage must be active"
    );
    assert!(
        data_dir.join("chain_tip_generation.v1").is_file(),
        "chain_tip_generation.v1 sidecar must be present after transactional commits"
    );

    // Pre-sign 16 independent sender transfers before starting rpc-serve.
    let transfers = senders
        .iter()
        .enumerate()
        .map(|(index, key)| {
            sign_transfer_from_data_dir(&data_dir, key, &dummy_recipient(100 + index), 250, 1)
        })
        .collect::<Vec<_>>();

    // Mark the validator loop live via a fresh heartbeat file.
    let loop_dir = validator_loop_dir(&data_dir);
    std::fs::create_dir_all(&loop_dir).expect("create validator-loop dir");
    write_heartbeat(
        &data_dir,
        &ValidatorLoopHeartbeat {
            schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
            node_id: "validator-0".to_string(),
            pid: std::process::id(),
            unix_ms: unix_ms(),
            height: PREFIX_BLOCKS + 1,
            view: 0,
        },
    );
    assert!(validator_loop_is_live(&data_dir));

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind rpc");
    let port = listener.local_addr().expect("addr").port();
    let topology_file = write_single_validator_topology(&root, &data_dir, port);
    let options = RpcServeOptions {
        data_dir: data_dir.clone(),
        spool_dir: data_dir.join("runtime/rpc-spool"),
        ready_file: data_dir.join("runtime/rpc-ready.json"),
        bind_host: "127.0.0.1".to_string(),
        port,
        max_requests: CLIENTS,
        timeout_ms: 30_000,
        child_timeout_ms: 30_000,
        event_log: None,
        allow_mempool_submit: true,
        allow_mempool_submit_finality: true,
        allow_orchard_batch_create: false,
        allow_private_action_admission: false,
        owned_lane_enabled: true,
        finality_topology_file: topology_file,
        finality_key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        finality_proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        finality_signer_socket: None,
        finality_artifact_root: data_dir.join("finality-artifacts"),
        finality_timeout_ms: 15_000,
        finality_send_retries: 0,
        finality_retry_backoff_ms: 10,
        finality_vote_phase_deadline_ms: 15_000,
        finality_quorum_early_full_propagation: true,
        max_mempool_submit_per_peer: 100,
        max_mempool_submit_total: 100,
        max_orchard_batch_create_per_peer: 1,
        max_orchard_batch_create_total: 1,
        max_orchard_batch_create_concurrent: 1,
        max_child_dispatch_concurrent: 32,
        max_child_dispatch_per_peer: 32,
        keep_alive: false,
        rpc_profile: RpcServeProfile::Standard,
        max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
    };
    let server = thread::spawn(move || rpc_serve_inner(options, Some(listener)));

    // Spawn 16 concurrent RPC finality submit clients.
    let client_handles = transfers
        .into_iter()
        .enumerate()
        .map(|(index, signed)| {
            let tx_json = serde_json::to_string(&signed).expect("transfer json");
            thread::spawn(move || {
                send_rpc(
                    port,
                    &RpcRequest::new(
                        format!("submit-{index}"),
                        "mempool_submit_signed_transfer_finality",
                        serde_json::json!({ "signed_transfer_json": tx_json }),
                    ),
                )
            })
        })
        .collect::<Vec<_>>();

    // Wait until all 16 transfers are admitted to mempool.json (does not open redb).
    let admit_deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let pending = store
            .read_mempool()
            .map(|mempool| mempool.pending.len())
            .unwrap_or(0);
        if pending >= CLIENTS {
            break;
        }
        assert!(
            Instant::now() < admit_deadline,
            "timed out waiting for all {CLIENTS} transfers to be admitted (only {pending} pending)"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // Give all 16 RPC threads a moment to settle into their finality wait loop.
    thread::sleep(Duration::from_millis(250));

    // Spawn a separate OS child process with a tight 2s redb writer-lease deadline
    // that opens redb and commits the block containing all 16 pending transfers.
    let spec = TwoProcessFinalityChildSpec {
        work_dir: root.join("child-blocks"),
        data_dir: data_dir.clone(),
        height: PREFIX_BLOCKS + 1,
        max_transactions: CLIENTS,
    };
    let child_output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "validator_loop::tests::two_process_child_commits_mempool_block",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(
            TWO_PROCESS_FINALITY_CHILD_ENV,
            serde_json::to_string(&spec).expect("child spec"),
        )
        .env("POSTFIAT_STORAGE_WRITER_LEASE_DEADLINE_MS", "2000")
        .output()
        .expect("spawn child redb writer");

    let child_stdout = String::from_utf8_lossy(&child_output.stdout);
    let child_stderr = String::from_utf8_lossy(&child_output.stderr);
    assert!(
        child_output.status.success(),
        "sibling redb writer process was starved or failed:\nstdout:\n{child_stdout}\nstderr:\n{child_stderr}"
    );
    assert!(
        !child_stdout.contains("storage_writer_busy")
            && !child_stderr.contains("storage_writer_busy"),
        "sibling redb writer hit storage_writer_busy:\nstdout:\n{child_stdout}\nstderr:\n{child_stderr}"
    );

    // All 16 waiting RPC clients must wake up and return confirmed finality.
    for (index, handle) in client_handles.into_iter().enumerate() {
        let response = handle.join().expect("client thread");
        assert!(
            response.ok,
            "client {index} returned error: {:?}",
            response.error
        );
        let result = response.result.expect("client result");
        assert_eq!(
            result["finality"]["confirmed"],
            serde_json::json!(true),
            "client {index} finality not confirmed: {result}"
        );
    }

    server
        .join()
        .expect("rpc server thread")
        .expect("rpc server");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stale_retry_returns_storage_busy_on_first_attempt() {
    let root = fresh_temp_dir("storage-busy");
    for message in [
        "storage_writer_busy",
        "storage_legacy_jsonl_head_busy: `stale pending/receipts.append.jsonl` stayed locked",
        "pending file changed during admission; retry submission",
    ] {
        let mut attempts = 0;
        let result = admit_with_stale_retry_with_lease(&root, &mut None, || {
            attempts += 1;
            Err(io::Error::new(io::ErrorKind::WouldBlock, message))
        });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), message);
        assert_eq!(attempts, 1, "{message}");
    }
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn admit_retries_a_changed_pending_version_without_pruning() {
    let root = std::env::temp_dir().join(format!("pending-retry-{}", std::process::id()));
    let mut attempts = 0;
    admit_with_stale_retry_with_lease(&root, &mut None, || {
        attempts += 1;
        if attempts == 1 {
            Err(postfiat_storage::admission_version_conflict(
                "pending file changed during admission; retry submission",
            ))
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(attempts, 2);
}

#[test]
fn admit_with_stale_retry_drops_store_lease_before_sleeping() {
    let root = fresh_temp_dir("stale-retry-drops-lease");
    let data_dir = init_single_validator_redb_chain(&root);
    let faucet = data_dir.join("faucet_key.json");
    let work_dir = root.join("blocks");

    submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet),
        to: dummy_recipient(1),
        amount: 100,
    })
    .expect("admit transfer");
    commit_single_validator_mempool_block(&work_dir, &data_dir, 1, 1).expect("commit block 1");

    let store = NodeStore::new(&data_dir);
    let mut lease = store
        .transactional_store_lease()
        .expect("acquire store lease");
    assert!(lease.is_some(), "transactional store lease must be active");
    let weak = Arc::downgrade(lease.as_ref().expect("lease"));

    let mut attempts = 0usize;
    let mut lease_alive_on_second_attempt = true;
    admit_with_stale_retry_with_lease(&data_dir, &mut lease, || {
        attempts += 1;
        if attempts == 1 {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stale pending entry blocks sequence",
            ))
        } else {
            lease_alive_on_second_attempt = weak.upgrade().is_some();
            Ok(())
        }
    })
    .expect("retry succeeds on second attempt");

    assert_eq!(attempts, 2);
    assert!(
        !lease_alive_on_second_attempt,
        "redb store lease must be dropped before stale-retry sleep"
    );
    assert!(
        lease.is_none(),
        "store_lease slot must remain empty after release"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stale_tip_sidecar_is_reconciled_on_startup_and_post_round_tip_read() {
    let root = fresh_temp_dir("stale-sidecar-reconcile");
    let data_dir = init_single_validator_redb_chain(&root);
    let faucet = data_dir.join("faucet_key.json");
    let work_dir = root.join("blocks");
    let sidecar_path = data_dir.join("chain_tip_generation.v1");

    // Commit block 1 and capture the valid height-1 sidecar (same db_path and db_ino).
    submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(1),
        amount: 100,
    })
    .expect("admit block 1 transfer");
    commit_single_validator_mempool_block(&work_dir, &data_dir, 1, 1).expect("commit block 1");
    let stale_sidecar_bytes = std::fs::read(&sidecar_path).expect("read height-1 sidecar");

    // Commit block 2 so redb advances to height 2.
    submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet),
        to: dummy_recipient(2),
        amount: 100,
    })
    .expect("admit block 2 transfer");
    commit_single_validator_mempool_block(&work_dir, &data_dir, 2, 1).expect("commit block 2");
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(h, _)| h),
        Some(2)
    );

    // Simulate a crash between commit_finalized_block(2) and write_chain_tip_generation_sidecar:
    // sidecar lags redb by 1 block while keeping the exact same db_path and db_ino.
    std::fs::write(&sidecar_path, &stale_sidecar_bytes).expect("write stale height-1 sidecar");
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(h, _)| h),
        Some(1),
        "stale sidecar must still pass path/inode validation so the test exercises reconciliation"
    );

    // Non-polling post-round / shutdown authoritative tip read must return 2 and refresh sidecar.
    assert_eq!(
        read_tip_height_authoritative(&data_dir).expect("authoritative tip"),
        2
    );
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(h, _)| h),
        Some(2),
        "authoritative tip read must refresh stale sidecar to height 2"
    );
    assert_eq!(read_tip_height(&data_dir).expect("lock-free tip"), 2);

    // Re-introduce the stale height-1 sidecar and verify run_validator_loop startup reconciles it
    // before entering the loop (even on a 1-validator test topology that exits during peer check).
    std::fs::write(&sidecar_path, &stale_sidecar_bytes).expect("rewrite stale height-1 sidecar");
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(h, _)| h),
        Some(1)
    );
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_260);
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 600_000,
        view_timeout_ms: 60_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 20,
        max_block_transactions: 64,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 5_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let shutdown = AtomicBool::new(true);
    let _ = run_validator_loop(config, &shutdown);
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(h, _)| h),
        Some(2),
        "validator loop startup must reconcile stale sidecar to height 2"
    );
    assert_eq!(read_tip_height(&data_dir).expect("lock-free tip"), 2);

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(feature = "new-devnet-accounts")]
use postfiat_node as node;
#[cfg(feature = "new-devnet-accounts")]
include!("validator_loop_tests/engine.rs");

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn keyed_ledger_commit_updates_transactional_tip_sidecar() {
    let root = fresh_temp_dir("keyed-sidecar-update");
    let data_dir = root.join("validator-0");
    let genesis_file = root.join("genesis.json");
    let mut genesis = postfiat_types::Genesis::new_with_validator_count("keyed-sidecar-test", 1);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    genesis.heartbeat_block_activation_height = Some(1);
    let (_, keys) = fastpay_root_fixture::registrations::register(&mut genesis).unwrap();
    std::fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
    postfiat_node::init_from_genesis_file(postfiat_node::InitFromGenesisFileOptions {
        data_dir: data_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file,
    })
    .expect("init keyed-ledger single validator");

    fastpay_root_fixture::write_fixture_keys(&data_dir, &genesis, keys);
    let prior = commit_engine_mempool_transfers(
        &data_dir,
        &genesis,
        fastpay_root_fixture::batch_certificate,
        |height| assert_eq!(read_tip_height(&data_dir).unwrap(), height),
    );

    // Simulate a crash after the second transfer commits but before its sidecar update.
    std::fs::write(data_dir.join("chain_tip_generation.v1"), prior).unwrap();
    assert_eq!(read_tip_height(&data_dir).expect("stale tip height"), 2);
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_270);
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 600_000,
        view_timeout_ms: 60_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 20,
        max_block_transactions: 64,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 5_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: "validator-0".to_string(),
        loop_dir: root.join("loop"),
        events: Arc::new(Mutex::new(None)),
        workers: PeerWorkers::default(),
        inbox: Arc::new(ValidatorLoopInbox::new(600_000, 1)),
        heartbeat_height: Arc::new(AtomicU64::new(3)),
        heartbeat_view: Arc::new(AtomicU64::new(0)),
        report: ValidatorLoopReport::default(),
    };
    let now = Instant::now();
    let mut state = LoopState {
        height: 3,
        view: 0,
        consecutive_failures: 0,
        timeout_certificate: None,
        view_entered: now,
        expected_since: None,
        last_block_at: now,
        proposed: BTreeSet::new(),
        timeout_sent_at: BTreeMap::new(),
        leader_reshared: BTreeSet::new(),
        timer_extended: BTreeSet::new(),
        verified_votes: BTreeMap::new(),
        failed_aggregations: BTreeSet::new(),
        shared_tx_ids: BTreeSet::new(),
        context: None,
    };
    send_timeout_vote(&mut runtime, &mut state).expect("timeout vote error branch returns Ok");
    assert_eq!(
        runtime.report.timeout_votes_signed, 0,
        "stale timeout vote must remain blocked"
    );
    assert_eq!(
        read_tip_height(&data_dir).expect("reconciled tip height"),
        3,
        "timeout vote ambiguity failure must reconcile stale sidecar back to height 3"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn coordinated_loop_early_error_stops_serve_and_returns_loop_error() {
    let root = fresh_temp_dir("coord-early-err");
    let shutdown = Arc::new(AtomicBool::new(false));
    let (serve_started_tx, serve_started_rx) = mpsc::channel();
    let invalid_config = ValidatorLoopConfig {
        data_dir: root.join("data"),
        topology_file: root.join("topology.json"),
        key_file: root.join("keys.json"),
        vote_dir: root.join("votes"),
        heartbeat_interval_ms: 1_000,
        view_timeout_ms: 1_000,
        max_view_timeout_ms: 2_000,
        poll_ms: 0,
        max_block_transactions: 16,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 1_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };

    let mut serve_passes = 0usize;
    let outcome = run_coordinated_loop_and_serve(
        shutdown.as_ref(),
        move |stop| {
            serve_started_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("serve pass started");
            run_validator_loop(invalid_config, stop)
        },
        |_catch_up_on_start, stop| {
            serve_passes += 1;
            let _ = serve_started_tx.send(());
            let deadline = Instant::now() + Duration::from_secs(2);
            while !stop.load(Ordering::Acquire) {
                if Instant::now() >= deadline {
                    return Err("serve pass timed out waiting for shutdown".to_string());
                }
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        },
    );

    assert!(
        shutdown.load(Ordering::Acquire),
        "early loop error must flip shutdown flag"
    );
    assert_eq!(
        serve_passes, 1,
        "serve must not start another pass after loop error"
    );
    assert!(
        outcome
            .as_ref()
            .is_err_and(|error| error.contains("--poll-ms must be positive")),
        "expected invalid config error from loop, got {outcome:?}"
    );

    // Top-of-pass check: if shutdown is already set before serve starts, zero passes run.
    let pre_stopped = Arc::new(AtomicBool::new(true));
    let mut extra_passes = 0usize;
    let skipped = run_coordinated_loop_and_serve(
        pre_stopped.as_ref(),
        |_| Err::<(), String>("early stop".to_string()),
        |_, _| {
            extra_passes += 1;
            Ok(())
        },
    );
    assert_eq!(
        extra_passes, 0,
        "serve loop must check shutdown before first pass"
    );
    assert_eq!(skipped, Err("early stop".to_string()));

    // Serve error first must flip shutdown and stop the loop cleanly without hanging.
    let serve_err_shutdown = Arc::new(AtomicBool::new(false));
    let (loop_started_tx, loop_started_rx) = mpsc::channel();
    let serve_err_outcome = run_coordinated_loop_and_serve(
        serve_err_shutdown.as_ref(),
        move |stop| -> Result<(), String> {
            let _ = loop_started_tx.send(());
            let deadline = Instant::now() + Duration::from_secs(2);
            while !stop.load(Ordering::Acquire) {
                if Instant::now() >= deadline {
                    return Err(
                        "loop thread timed out waiting for serve-error shutdown".to_string()
                    );
                }
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        },
        |_catch_up_on_start, _stop| {
            loop_started_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("loop thread started");
            Err("serve bind failed".to_string())
        },
    );
    assert!(
        serve_err_shutdown.load(Ordering::Acquire),
        "serve error must flip shutdown flag"
    );
    assert_eq!(serve_err_outcome, Err("serve bind failed".to_string()));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn coordinated_loop_panic_stops_serve_and_returns_panic_error() {
    let shutdown = Arc::new(AtomicBool::new(false));
    let (serve_started_tx, serve_started_rx) = mpsc::channel();
    let mut serve_passes = 0usize;

    let outcome = run_coordinated_loop_and_serve(
        shutdown.as_ref(),
        move |_stop| -> Result<(), String> {
            serve_started_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("serve pass started");
            panic!("simulated validator loop panic");
        },
        |_catch_up_on_start, stop| {
            serve_passes += 1;
            let _ = serve_started_tx.send(());
            let deadline = Instant::now() + Duration::from_secs(2);
            while !stop.load(Ordering::Acquire) {
                if Instant::now() >= deadline {
                    return Err("serve pass timed out waiting for panic shutdown".to_string());
                }
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        },
    );

    assert!(
        shutdown.load(Ordering::Acquire),
        "loop panic unwind must flip shutdown flag"
    );
    assert_eq!(serve_passes, 1);
    assert_eq!(
        outcome,
        Err("validator loop thread panicked".to_string()),
        "expected panic error, got {outcome:?}"
    );
}

#[test]
fn proposal_request_staging_dirs_are_released_and_never_reach_the_cap() {
    use crate::transport_runtime::{
        prune_stale_transport_proposal_request_dirs, reserve_transport_proposal_request_dir,
    };
    let cap = crate::MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS;
    let vote_dir = fresh_temp_dir("proposal-request-dirs").join("votes");
    let request_root = vote_dir.join("proposal-requests");
    let dir_count = || std::fs::read_dir(&request_root).expect("read root").count();

    // Far more sequential requests than the cap: each one releases its slot.
    for index in 0..cap * 2 + 1 {
        let staged = reserve_transport_proposal_request_dir(&vote_dir, &format!("msg-{index}"))
            .unwrap_or_else(|error| panic!("request {index} hit the cap: {error}"));
        std::fs::write(staged.path().join("batch.json"), "{}").expect("write staged batch");
        assert_eq!(dir_count(), 1);
    }
    assert_eq!(
        dir_count(),
        0,
        "finished requests must leave nothing behind"
    );

    // An error or panic while the request is in flight releases it too.
    let failed: Result<(), String> = (|| {
        let _staged = reserve_transport_proposal_request_dir(&vote_dir, "failing")?;
        Err("reconstruction failed".to_string())
    })();
    assert!(failed.is_err());
    let panicked = std::panic::catch_unwind(|| {
        let _staged = reserve_transport_proposal_request_dir(&vote_dir, "panicking").unwrap();
        panic!("handler panic");
    });
    assert!(panicked.is_err());
    assert_eq!(dir_count(), 0);

    // The cap still bounds requests in flight, and a replayed message id gets
    // its own directory rather than sharing one that is still in use.
    let mut in_flight = (0..cap)
        .map(|_| reserve_transport_proposal_request_dir(&vote_dir, "replayed").expect("in flight"))
        .collect::<Vec<_>>();
    assert_eq!(dir_count(), cap);
    let refused = reserve_transport_proposal_request_dir(&vote_dir, "over-cap")
        .expect_err("cap must refuse while every slot is in flight");
    assert!(refused.contains("reached cap"), "{refused}");
    in_flight.pop();
    let admitted = reserve_transport_proposal_request_dir(&vote_dir, "after-release")
        .expect("a released slot admits the next request");
    drop(admitted);
    drop(in_flight);
    assert_eq!(dir_count(), 0);

    // Leftovers of a killed process: young ones are kept, stale ones swept,
    // and anything that is not a real directory is left alone.
    for index in 0..3 {
        std::fs::create_dir_all(request_root.join(format!("leftover-{index}"))).expect("leftover");
        std::fs::write(
            request_root.join(format!("leftover-{index}/batch.json")),
            "{}",
        )
        .expect("leftover batch");
    }
    std::fs::write(request_root.join("stray-file"), "keep").expect("stray file");
    prune_stale_transport_proposal_request_dirs(&vote_dir, Duration::from_secs(3_600));
    assert_eq!(dir_count(), 4);
    prune_stale_transport_proposal_request_dirs(&vote_dir, Duration::ZERO);
    assert_eq!(dir_count(), 1);
    assert!(request_root.join("stray-file").exists());

    // The validator loop sweep covers proposal-requests/ as well.
    let old_leftover = request_root.join("old-leftover");
    std::fs::create_dir_all(&old_leftover).expect("old leftover");
    let two_hours_ago = SystemTime::now() - Duration::from_secs(7_200);
    std::fs::File::open(&old_leftover)
        .and_then(|dir| dir.set_modified(two_hours_ago))
        .expect("age leftover");
    let young_leftover = request_root.join("young-leftover");
    std::fs::create_dir_all(&young_leftover).expect("young leftover");
    prune_old_vote_request_artifacts(&vote_dir, 1, false);
    assert!(!old_leftover.exists(), "stale staging dir must be swept");
    assert!(
        young_leftover.exists(),
        "in-flight staging dir must be kept"
    );
}

#[test]
fn proposal_request_staging_dirs_held_by_a_live_guard_survive_stale_pruning() {
    use crate::transport_runtime::{
        prune_stale_transport_proposal_request_dirs, reserve_transport_proposal_request_dir,
        STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE,
    };
    let vote_dir = fresh_temp_dir("proposal-request-dirs-live-guard").join("votes");
    let request_root = vote_dir.join("proposal-requests");
    let two_hours_ago = SystemTime::now() - Duration::from_secs(7_200);
    let age = |path: &Path| {
        std::fs::File::open(path)
            .and_then(|dir| dir.set_modified(two_hours_ago))
            .expect("age staging dir");
    };

    // A stalled handler: its guard is alive but the directory looks ancient.
    let stalled = reserve_transport_proposal_request_dir(&vote_dir, "stalled").expect("reserve");
    let staged_batch = stalled.path().join("batch.json");
    std::fs::write(&staged_batch, "{}").expect("write staged batch");
    age(stalled.path());
    // A leftover of a killed process: just as old, owned by nobody.
    let unowned = request_root.join("unowned-leftover");
    std::fs::create_dir_all(&unowned).expect("unowned leftover");
    std::fs::write(unowned.join("batch.json"), "{}").expect("unowned batch");
    age(&unowned);

    // Both sweep paths: the direct prune and the validator loop sweep.
    prune_stale_transport_proposal_request_dirs(
        &vote_dir,
        STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE,
    );
    assert!(
        !unowned.exists(),
        "unowned stale staging dir must be pruned"
    );
    assert!(
        staged_batch.exists(),
        "live guard's staged files must survive the prune"
    );
    prune_old_vote_request_artifacts(&vote_dir, 1, false);
    assert!(
        staged_batch.exists(),
        "live guard's staged files must survive the loop sweep"
    );
    // Even a zero age threshold does not override live ownership.
    prune_stale_transport_proposal_request_dirs(&vote_dir, Duration::ZERO);
    assert!(staged_batch.exists());

    // Dropping the guard releases the directory and its ownership.
    let stalled_path = stalled.path().to_path_buf();
    drop(stalled);
    assert!(!stalled_path.exists());
    std::fs::create_dir_all(&stalled_path).expect("recreate as unowned");
    age(&stalled_path);
    prune_stale_transport_proposal_request_dirs(
        &vote_dir,
        STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE,
    );
    assert!(
        !stalled_path.exists(),
        "ownership must end when the guard drops"
    );
}

#[test]
fn proposal_request_staging_dirs_cap_ignores_stray_files() {
    use crate::transport_runtime::reserve_transport_proposal_request_dir;
    let cap = crate::MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS;
    let vote_dir = fresh_temp_dir("proposal-request-dirs-stray-files").join("votes");
    let request_root = vote_dir.join("proposal-requests");
    std::fs::create_dir_all(&request_root).expect("request root");
    for index in 0..cap + 8 {
        std::fs::write(request_root.join(format!("stray-{index}")), "x").expect("stray file");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&vote_dir, request_root.join("stray-symlink")).expect("symlink");

    // Stray non-directories consume no slot...
    let mut in_flight = (0..cap)
        .map(|index| {
            reserve_transport_proposal_request_dir(&vote_dir, "msg")
                .unwrap_or_else(|error| panic!("request {index} refused by stray files: {error}"))
        })
        .collect::<Vec<_>>();
    // ...and real in-flight directories still hit the cap.
    let refused = reserve_transport_proposal_request_dir(&vote_dir, "over-cap")
        .expect_err("cap must still bound real directories");
    assert!(refused.contains("reached cap"), "{refused}");
    in_flight.clear();
    assert!(
        request_root.join("stray-0").exists(),
        "stray files are left alone"
    );
}

#[test]
fn prune_old_vote_request_artifacts_and_enter_height_keep_recent_and_inflight_files() {
    let root = fresh_temp_dir("prune-vote-requests");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let topology_file = write_single_validator_topology(&root, &data_dir, 45_220);
    let vote_dir = data_dir.join("votes");
    let requests_dir = vote_dir.join("requests");
    std::fs::create_dir_all(&requests_dir).expect("create requests dir");

    let hb_batch = root.join("hb.json");
    assert!(write_heartbeat_batch(&data_dir, 1, &hb_batch).expect("hb batch"));
    let hb_proposal_path = root.join("hb-prop.json");
    let mut h25_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: hb_batch.clone(),
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: hb_proposal_path,
    })
    .expect("propose hb");
    h25_proposal.block_height = 25;
    let h25_payload_hash = postfiat_node::proposal_payload_commitment(&data_dir, &h25_proposal)
        .expect("h25 payload commitment");
    let h25_proposal_json = serde_json::to_string_pretty(&h25_proposal).expect("serialize h25");
    let hb_batch_raw = std::fs::read_to_string(&hb_batch).expect("read hb batch");

    let write_triplet = |stem: &str, height: u64| {
        std::fs::write(
            requests_dir.join(format!("{stem}.proposal.json")),
            format!(r#"{{"block_height":{height}}}"#),
        )
        .expect("write proposal");
        std::fs::write(requests_dir.join(format!("{stem}.batch.json")), "{}").expect("write batch");
        std::fs::write(
            requests_dir.join(format!("{stem}.timeout-certificate.json")),
            "{}",
        )
        .expect("write tc");
    };

    write_triplet("h1", 1);
    write_triplet("h8", 8);
    write_triplet("h9", 9);
    std::fs::write(requests_dir.join("h25.proposal.json"), &h25_proposal_json)
        .expect("write h25 proposal");
    std::fs::write(requests_dir.join("h25.batch.json"), &hb_batch_raw).expect("write h25 batch");
    std::fs::write(requests_dir.join("inflight.batch.json"), "{}").expect("write inflight batch");
    std::fs::write(requests_dir.join("inflight-partial.proposal.json"), "{")
        .expect("write partial proposal");
    std::fs::write(requests_dir.join("inflight-partial.batch.json"), "{}")
        .expect("write partial batch");
    std::fs::write(requests_dir.join(".proposal.json"), r#"{"block_height":1}"#)
        .expect("write empty stem proposal");
    std::fs::write(requests_dir.join("unrelated.txt"), "keep").expect("write unrelated");
    #[cfg(unix)]
    let symlink_target = {
        let target = root.join("external-old-proposal.json");
        std::fs::write(&target, r#"{"block_height":1}"#).expect("write symlink target");
        std::os::unix::fs::symlink(&target, requests_dir.join("symlink.proposal.json"))
            .expect("create proposal symlink");
        target
    };

    if cfg!(feature = "new-devnet-accounts") {
        let path = requests_dir.join("large-qc.proposal.json");
        let batch_path = requests_dir.join("large-qc.batch.json");
        let tc_path = requests_dir.join("large-qc.timeout-certificate.json");
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "block_height": 1, "valid_qc": "x".repeat(3 * 1024 * 1024),
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(&batch_path, "{}").unwrap();
        std::fs::write(&tc_path, "{}").unwrap();
        // Non-profile sweep leaves >1 MiB proposal and its siblings untouched.
        prune_old_vote_request_artifacts(&vote_dir, 25, false);
        assert!(path.exists());
        assert!(batch_path.exists());
        assert!(tc_path.exists());
        // Profile sweep aligns with the 64 MiB proposal cap and prunes >2 MiB proposals and siblings.
        prune_old_vote_request_artifacts(&vote_dir, 25, true);
        assert!(!path.exists());
        assert!(!batch_path.exists());
        assert!(!tc_path.exists());
        // Recent >2 MiB profile proposals within retention window are preserved.
        let recent_path = requests_dir.join("recent-large-qc.proposal.json");
        std::fs::write(
            &recent_path,
            serde_json::to_vec(&serde_json::json!({
                "block_height": 20, "valid_qc": "x".repeat(3 * 1024 * 1024),
            }))
            .unwrap(),
        )
        .unwrap();
        prune_old_vote_request_artifacts(&vote_dir, 25, true);
        assert!(recent_path.exists());
        let _ = std::fs::remove_file(&recent_path);
        write_triplet("h1", 1);
        write_triplet("h8", 8);
    }

    // Below retention horizon (keep_from == 0): nothing pruned.
    prune_old_vote_request_artifacts(&vote_dir, VALIDATOR_LOOP_ARTIFACT_RETENTION_HEIGHTS, false);
    assert!(requests_dir.join("h1.proposal.json").exists());
    assert!(requests_dir.join("h8.proposal.json").exists());

    // At height 25 (keep_from = 9): heights 1 and 8 pruned; 9, 25, fresh orphans, symlink, empty stem, and unrelated kept.
    prune_old_vote_request_artifacts(&vote_dir, 25, false);
    for stem in ["h1", "h8"] {
        assert!(!requests_dir.join(format!("{stem}.proposal.json")).exists());
        assert!(!requests_dir.join(format!("{stem}.batch.json")).exists());
        assert!(!requests_dir
            .join(format!("{stem}.timeout-certificate.json"))
            .exists());
    }
    assert!(requests_dir.join("h9.proposal.json").exists());
    assert!(requests_dir.join("h9.batch.json").exists());
    assert!(requests_dir.join("h9.timeout-certificate.json").exists());
    assert!(requests_dir.join("h25.proposal.json").exists());
    assert!(requests_dir.join("h25.batch.json").exists());
    assert!(requests_dir.join("inflight.batch.json").exists());
    assert!(requests_dir.join("inflight-partial.proposal.json").exists());
    assert!(requests_dir.join("inflight-partial.batch.json").exists());
    assert!(requests_dir.join(".proposal.json").exists());
    assert!(requests_dir.join("unrelated.txt").exists());
    #[cfg(unix)]
    {
        assert!(
            std::fs::symlink_metadata(requests_dir.join("symlink.proposal.json")).is_ok(),
            "symlink inside requests/ must be skipped without removing it"
        );
        assert!(
            symlink_target.exists(),
            "symlink target outside requests/ must not be deleted"
        );
    }

    // Re-seed old heights and verify enter_height triggers pruning while preserving reproposal lookup.
    write_triplet("h1", 1);
    write_triplet("h8", 8);
    let loop_dir = validator_loop_dir(&data_dir);
    std::fs::create_dir_all(loop_dir.join("rounds")).expect("loop rounds");
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: vote_dir.clone(),
        heartbeat_interval_ms: 300_000,
        view_timeout_ms: 30_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 100,
        max_block_transactions: 16,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 15_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let inbox = register_inbox(&data_dir, 300_000, 0).expect("register inbox");
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: "validator-0".to_string(),
        loop_dir,
        events: Arc::new(Mutex::new(None)),
        workers: PeerWorkers::default(),
        inbox,
        heartbeat_height: Arc::new(AtomicU64::new(1)),
        heartbeat_view: Arc::new(AtomicU64::new(0)),
        report: ValidatorLoopReport {
            node_id: "validator-0".to_string(),
            ..ValidatorLoopReport::default()
        },
    };
    let now = Instant::now();
    let mut state = LoopState {
        height: 0,
        view: 0,
        consecutive_failures: 0,
        timeout_certificate: None,
        view_entered: now,
        expected_since: None,
        last_block_at: now,
        proposed: BTreeSet::new(),
        timeout_sent_at: BTreeMap::new(),
        leader_reshared: BTreeSet::new(),
        timer_extended: BTreeSet::new(),
        verified_votes: BTreeMap::new(),
        failed_aggregations: BTreeSet::new(),
        shared_tx_ids: BTreeSet::new(),
        context: None,
    };

    enter_height(&mut runtime, &mut state, 25).expect("enter height 25");
    for stem in ["h1", "h8"] {
        assert!(!requests_dir.join(format!("{stem}.proposal.json")).exists());
        assert!(!requests_dir.join(format!("{stem}.batch.json")).exists());
        assert!(!requests_dir
            .join(format!("{stem}.timeout-certificate.json"))
            .exists());
    }
    assert!(requests_dir.join("h9.proposal.json").exists());
    assert!(requests_dir.join("h25.proposal.json").exists());
    assert!(requests_dir.join("inflight.batch.json").exists());
    assert!(requests_dir.join("unrelated.txt").exists());
    assert_eq!(
        find_reproposal_batch(&runtime, 25, &h25_payload_hash),
        Some((
            requests_dir.join("h25.batch.json"),
            "transparent".to_string()
        ))
    );

    std::fs::write(requests_dir.join("h25.batch.json"), "{}").unwrap();
    assert!(find_reproposal_batch(&runtime, 25, &h25_payload_hash).is_none());

    unregister_inbox(&data_dir);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn json_escaped_string_len_matches_serde_json_across_ascii_and_utf8() {
    for byte in 0x00u8..=0x7Fu8 {
        let s = String::from(byte as char);
        let expected = serde_json::to_string(&s).expect("serde_json").len();
        assert_eq!(
            crate::transport_runtime::json_escaped_string_len(&s),
            expected,
            "mismatch for ASCII byte 0x{byte:02x}"
        );
    }

    let all_ascii: String = (0x00u8..=0x7Fu8).map(|b| b as char).collect();
    let samples = [
        "",
        "plain ascii 123",
        "\"quotes\" and \\backslashes\\",
        "\x00\x01\x08\x09\x0a\x0b\x0c\x0d\x1f\x7f",
        "multi-byte UTF-8: café 日本語 🦀 \u{2028}\u{2029}",
        all_ascii.as_str(),
    ];
    for sample in samples {
        let expected = serde_json::to_string(sample).expect("serde_json").len();
        assert_eq!(
            crate::transport_runtime::json_escaped_string_len(sample),
            expected,
            "mismatch for sample {sample:?}"
        );
    }
}

#[test]
fn voter_refuses_oversized_fresh_batch_and_exempts_precommit_and_high_qc_reproposal() {
    let root = fresh_temp_dir("voter-batch-cap");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind transport");
    let port = listener.local_addr().expect("addr").port();
    let topology_file = write_single_validator_topology(&root, &data_dir, port);
    let vote_dir = data_dir.join("votes");

    // Build a valid heartbeat batch and signed proposal for height 1 view 0.
    let normal_batch = root.join("normal-batch.json");
    assert!(write_heartbeat_batch(&data_dir, 1, &normal_batch).expect("hb batch"));
    let normal_batch_text = std::fs::read_to_string(&normal_batch).expect("read normal batch");
    let normal_proposal = root.join("normal-prop.json");
    let proposal_file = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: normal_batch.clone(),
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: normal_proposal.clone(),
    })
    .expect("propose normal");
    let v2_prop = create_consensus_v2_proposal_for_block(
        &data_dir,
        &proposal_file,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("v2 prop");

    // 1) Raw-padded valid TransactionBatch JSON (~3,050,000 bytes: fits 4 MiB frame, exceeds 3,000,000).
    let padded_text = format!("{normal_batch_text}{}", " ".repeat(3_050_000));
    assert!(
        crate::transport_runtime::json_escaped_string_len(&padded_text)
            > MAX_VALIDATOR_LOOP_BLOCK_BYTES
    );
    let padded_batch = root.join("padded-batch.json");
    std::fs::write(&padded_batch, &padded_text).expect("write padded batch");

    // 2) Escaped-inflation valid TransactionBatch JSON (~1,550,000 raw '\n' -> ~3,100,000 escaped bytes).
    let escaped_text = format!("{normal_batch_text}{}", "\n".repeat(1_550_000));
    assert!(escaped_text.len() < MAX_VALIDATOR_LOOP_BLOCK_BYTES);
    assert!(
        crate::transport_runtime::json_escaped_string_len(&escaped_text)
            > MAX_VALIDATOR_LOOP_BLOCK_BYTES
    );
    let escaped_batch = root.join("escaped-batch.json");
    std::fs::write(&escaped_batch, &escaped_text).expect("write escaped batch");

    let shutdown = Arc::new(AtomicBool::new(false));
    let serve_shutdown = Arc::clone(&shutdown);
    let serve_data = data_dir.clone();
    let serve_topo = topology_file.clone();
    let serve_votes = vote_dir.clone();
    let serve = thread::spawn(move || {
        crate::transport_runtime::transport_validator_serve_inner(
            serve_data.clone(),
            serve_topo,
            serve_data.join(VALIDATOR_KEYS_FILE),
            serve_votes,
            Some("127.0.0.1".to_string()),
            32,
            10_000,
            None,
            true,
            Some(TransportShieldedVerifierPrewarmReport {
                schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                requested: true,
                total_ms: 0.0,
                asset_orchard_swap_verifier_warm: true,
                asset_orchard_swap_verifier_ms: Some(0.0),
                asset_orchard_private_egress_verifier_warm: true,
                asset_orchard_private_egress_verifier_ms: Some(0.0),
                asset_orchard_private_egress_verifier_breakdown: None,
            }),
            false,
            &mut Some(listener),
            &serve_shutdown,
        )
    });

    let assert_no_vote_artifacts = |label: &str| {
        let requests_empty = match std::fs::read_dir(vote_dir.join("requests")) {
            Ok(mut entries) => entries.next().is_none(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => true,
            Err(error) => panic!("read requests dir failed: {error}"),
        };
        assert!(
            requests_empty,
            "{label}: refused request must write nothing under <vote-dir>/requests/"
        );
        assert!(
            !vote_dir.join("1.0.validator-0.block_vote.json").exists(),
            "{label}: refused request must not write a block vote"
        );
        assert!(
            !prepared_in_round(&data_dir, (1, 0)),
            "{label}: refused request must not write a consensus safety prepare mark"
        );
    };

    // Case 1: Fresh Prepare vote with raw-padded oversized batch is refused before writing or locking.
    let padded_prepare = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch.clone(),
        proposal_file: normal_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: v2_prop.clone(),
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("padded-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        padded_prepare
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "expected raw-padded oversized fresh batch to be refused, got {padded_prepare:?}"
    );
    assert_no_vote_artifacts("raw-padded prepare");

    // Case 1b: Remote proposal request with fresh oversized batch is refused before creating proposal-requests/.
    let topology = read_topology_file(&topology_file).expect("read topology");
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    let mut unsigned_expected = proposal_file.clone();
    unsigned_expected.signature = None;
    let required_parent = RequiredBlockParent {
        height: local_status.block_height,
        block_hash: local_status.block_tip_hash.clone(),
        state_root: local_status.state_root.clone(),
    };
    let oversized_proposal_req = crate::transport_runtime::transport_block_proposal_request(
        &data_dir,
        &topology,
        &local_status,
        "validator-0",
        "transparent",
        &padded_text,
        &unsigned_expected,
        &required_parent,
        None,
        10_000,
    );
    assert!(
        oversized_proposal_req
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "expected oversized fresh proposal request to be refused, got {oversized_proposal_req:?}"
    );
    assert!(
        !vote_dir.join("proposal-requests").exists(),
        "refused fresh proposal request must not create proposal-requests/"
    );

    // Case 2: Escaped-inflation oversized fresh batch is also refused before writing or locking.
    let escaped_prepare = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: escaped_batch,
        proposal_file: normal_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: v2_prop.clone(),
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("escaped-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        escaped_prepare
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "expected escaped-inflation oversized fresh batch to be refused, got {escaped_prepare:?}"
    );
    assert_no_vote_artifacts("escaped-inflation prepare");

    // Case 2b: Forged exemption claims (forged valid_qc at view 0, forged timeout certificate on
    // vote and proposal endpoints at view 1, forged Precommit prepare_qc) must all be refused
    // before writing any files to disk.
    let forged_qc_ref = postfiat_types::ConsensusV2QcRef {
        certificate_id: "00".repeat(32),
        round: v2_prop.round,
        phase: postfiat_types::ConsensusV2Phase::Prepare,
        block: v2_prop.block.clone(),
    };
    let mut forged_valid_qc_v2 = v2_prop.clone();
    forged_valid_qc_v2.valid_qc = Some(forged_qc_ref.clone());
    let forged_valid_qc_vote = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch.clone(),
        proposal_file: normal_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: forged_valid_qc_v2,
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("forged-valid-qc-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        forged_valid_qc_vote
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "forged valid_qc at view 0 must be refused, got {forged_valid_qc_vote:?}"
    );
    assert_no_vote_artifacts("forged valid_qc prepare");

    let forged_v2_tc = postfiat_types::ConsensusV2TimeoutCertificate {
        schema: "postfiat-consensus-v2-timeout-certificate-v1".to_string(),
        domain: v2_prop.domain.clone(),
        round: v2_prop.round,
        phase: postfiat_types::ConsensusV2Phase::Prepare,
        high_qc: Some(forged_qc_ref.clone()),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        votes: Vec::new().into(),
        certificate_id: "11".repeat(32),
    };
    let forged_tc_file_value = BlockTimeoutCertificateFile {
        schema: "postfiat-block-timeout-certificate-v1".to_string(),
        chain_id: local_status.chain_id.clone(),
        genesis_hash: local_status.genesis_hash.clone(),
        protocol_version: local_status.protocol_version,
        block_height: 1,
        view: 0,
        hotstuff_certificate_id: "22".repeat(32),
        certificate_id: "33".repeat(32),
        certificate: postfiat_node::BlockTimeoutCertificate {
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            registry_root: String::new(),
            high_qc_id: "00".repeat(32),
            votes: Vec::new(),
        },
        consensus_v2_certificate: Some(forged_v2_tc.clone()),
        consensus_v2_high_qcs: Vec::new(),
    };
    let forged_tc_json =
        serde_json::to_string_pretty(&forged_tc_file_value).expect("serialize forged tc");
    let forged_tc_path = root.join("forged-tc.json");
    std::fs::write(&forged_tc_path, &forged_tc_json).expect("write forged tc");

    let mut forged_v1_proposal = proposal_file.clone();
    forged_v1_proposal.view = 1;
    let forged_v1_proposal_path = root.join("forged-v1-prop.json");
    std::fs::write(
        &forged_v1_proposal_path,
        serde_json::to_string_pretty(&forged_v1_proposal).expect("serialize forged v1 prop"),
    )
    .expect("write forged v1 prop");
    let mut forged_v1_v2 = v2_prop.clone();
    forged_v1_v2.round.view = 1;
    forged_v1_v2.valid_qc = Some(forged_qc_ref);

    let forged_tc_vote = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch.clone(),
        proposal_file: forged_v1_proposal_path,
        timeout_certificate_file: Some(forged_tc_path),
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: forged_v1_v2,
            timeout_certificate: Some(forged_v2_tc),
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("forged-tc-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        forged_tc_vote
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "forged timeout certificate on vote endpoint must be refused, got {forged_tc_vote:?}"
    );
    assert_no_vote_artifacts("forged tc prepare");

    let mut forged_v1_unsigned = unsigned_expected;
    forged_v1_unsigned.view = 1;
    let forged_tc_proposal = crate::transport_runtime::transport_block_proposal_request(
        &data_dir,
        &topology,
        &local_status,
        "validator-0",
        "transparent",
        &padded_text,
        &forged_v1_unsigned,
        &required_parent,
        Some(&forged_tc_json),
        10_000,
    );
    assert!(
        forged_tc_proposal
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "forged timeout certificate on proposal endpoint must be refused, got {forged_tc_proposal:?}"
    );
    assert!(
        !vote_dir.join("proposal-requests").exists(),
        "forged timeout certificate proposal request must not create proposal-requests/"
    );

    let forged_prepare_qc = postfiat_types::ConsensusV2QuorumCertificate {
        schema: "postfiat-consensus-v2-qc-v1".to_string(),
        domain: v2_prop.domain.clone(),
        round: v2_prop.round,
        phase: postfiat_types::ConsensusV2Phase::Prepare,
        block: Some(v2_prop.block.clone()),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        votes: Vec::new().into(),
        certificate_id: "44".repeat(32),
    };
    let forged_precommit = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch.clone(),
        proposal_file: normal_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Precommit,
            proposal: v2_prop.clone(),
            timeout_certificate: None,
            prepare_qc: Some(forged_prepare_qc),
        }),
        block_height: Some(1),
        vote_file: root.join("forged-precommit-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        forged_precommit
            .as_ref()
            .is_err_and(|error| error.contains("exceeds maximum 3000000 bytes")),
        "forged Precommit prepare_qc must be refused, got {forged_precommit:?}"
    );
    assert_no_vote_artifacts("forged precommit");

    // Case 3: Normal-size control receives a valid Prepare vote.
    let normal_prepare = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: normal_batch.clone(),
        proposal_file: normal_proposal.clone(),
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: v2_prop.clone(),
            timeout_certificate: None,
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("normal-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    })
    .expect("normal-size prepare vote must succeed");
    let prepare_vote = normal_prepare
        .response
        .consensus_v2_vote
        .expect("consensus v2 prepare vote");
    let prepare_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        v2_prop.round,
        postfiat_types::ConsensusV2Phase::Prepare,
        Some(v2_prop.block.clone()),
        vec![prepare_vote],
    )
    .expect("certify prepare qc");

    // Case 4a: Genuine verified Precommit carrying an oversized batch is exempt.
    let precommit = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch.clone(),
        proposal_file: normal_proposal,
        timeout_certificate_file: None,
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Precommit,
            proposal: v2_prop,
            timeout_certificate: None,
            prepare_qc: Some(prepare_qc),
        }),
        block_height: Some(1),
        vote_file: root.join("precommit-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        precommit.is_ok(),
        "verified precommit must remain exempt from fresh-batch size cap: {precommit:?}"
    );

    // Case 4b: Genuine verified view-1 high_qc re-proposal carrying an oversized batch is exempt
    // on both the proposal endpoint and the vote endpoint.
    let real_timeout_vote_file = root.join("real-v0-timeout-vote.json");
    create_block_timeout_vote(BlockTimeoutVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        validator_id: Some("validator-0".to_string()),
        block_height: 1,
        view: 0,
        high_qc_id: RPC_FINALITY_TIMEOUT_HIGH_QC_COMPAT.to_string(),
        vote_file: real_timeout_vote_file.clone(),
    })
    .expect("create real v0 timeout vote");
    let real_tc_file = root.join("real-v0-tc.json");
    let real_tc = aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        block_height: 1,
        view: 0,
        vote_files: vec![real_timeout_vote_file],
        certificate_file: real_tc_file.clone(),
    })
    .expect("aggregate real v0 timeout cert");
    let real_v2_tc = real_tc
        .consensus_v2_certificate
        .clone()
        .expect("real consensus v2 timeout cert");
    assert!(
        real_v2_tc.high_qc.is_some(),
        "real timeout cert must carry prepare_qc as high_qc"
    );
    let real_tc_json = std::fs::read_to_string(&real_tc_file).expect("read real tc json");

    let real_v1_proposal_path = root.join("real-v1-prop.json");
    let real_v1_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".to_string()),
        batch_file: normal_batch,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
        view: Some(1),
        timeout_certificate_file: Some(real_tc_file.clone()),
        proposal_file: real_v1_proposal_path.clone(),
    })
    .expect("propose real v1 reproposal");
    let real_v1_v2_prop = create_consensus_v2_proposal_for_block(
        &data_dir,
        &real_v1_proposal,
        Some(&real_v2_tc),
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("v2 real v1 reproposal");
    assert_eq!(real_v1_v2_prop.valid_qc, real_v2_tc.high_qc);

    let mut real_v1_unsigned = real_v1_proposal;
    real_v1_unsigned.signature = None;
    let verified_reproposal_req = crate::transport_runtime::transport_block_proposal_request(
        &data_dir,
        &topology,
        &local_status,
        "validator-0",
        "transparent",
        &padded_text,
        &real_v1_unsigned,
        &required_parent,
        Some(&real_tc_json),
        10_000,
    );
    assert!(
        verified_reproposal_req.is_ok(),
        "verified high_qc re-proposal on proposal endpoint must be exempt: {verified_reproposal_req:?}"
    );
    let leftover_proposal_request_dirs = std::fs::read_dir(vote_dir.join("proposal-requests"))
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(
        leftover_proposal_request_dirs, 0,
        "a handled proposal request must remove its proposal-requests/ staging directory"
    );

    let verified_reproposal_vote = transport_block_vote_request(TransportBlockVoteRequestOptions {
        data_dir: data_dir.clone(),
        topology_file,
        to: "validator-0".to_string(),
        batch_kind: Some("transparent".to_string()),
        batch_file: padded_batch,
        proposal_file: real_v1_proposal_path,
        timeout_certificate_file: Some(real_tc_file),
        consensus_v2: Some(TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            proposal: real_v1_v2_prop,
            timeout_certificate: Some(real_v2_tc),
            prepare_qc: None,
        }),
        block_height: Some(1),
        vote_file: root.join("reproposal-vote.json"),
        timeout_ms: 10_000,
        deadline: None,
        local_status: None,
    });
    assert!(
        verified_reproposal_vote.is_ok(),
        "verified high_qc re-proposal on vote endpoint must be exempt: {verified_reproposal_vote:?}"
    );

    shutdown.store(true, Ordering::Release);
    let _ = serve.join();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn propose_retains_inflight_entries_and_prunes_after_commit() {
    const COUNT: usize = 4;
    let validator_ids = (0..COUNT)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    let leader_h1 =
        postfiat_ordering_fast::leader_for_view(&validator_ids, 1, 0).expect("height 1 leader");
    let leader_idx = validator_ids
        .iter()
        .position(|id| id == &leader_h1)
        .expect("leader index");

    let build_fixture = |label: &str| {
        let root = fresh_temp_dir(label);
        let data_dirs = (0..COUNT)
            .map(|index| {
                let data_dir = root.join(format!("validator-{index}"));
                postfiat_node::init_consensus_v2_with_heartbeat_activation(
                    InitConsensusV2Options {
                        data_dir: data_dir.clone(),
                        chain_id: "postfiat-vloop-propose-retain".to_string(),
                        node_id: format!("validator-{index}"),
                        validator_count: COUNT as u32,
                        activation_height: 1,
                        storage_activation_height: None,
                    },
                    Some(1),
                )
                .expect("init validator");
                data_dir
            })
            .collect::<Vec<_>>();
        let shared_keys =
            std::fs::read(data_dirs[0].join(VALIDATOR_KEYS_FILE)).expect("shared validator keys");
        let shared_registry = std::fs::read(data_dirs[0].join(VALIDATOR_REGISTRY_FILE))
            .expect("shared validator registry");
        for data_dir in data_dirs.iter().skip(1) {
            std::fs::write(data_dir.join(VALIDATOR_KEYS_FILE), &shared_keys).expect("stage keys");
            std::fs::write(data_dir.join(VALIDATOR_REGISTRY_FILE), &shared_registry)
                .expect("stage registry");
        }
        let bootstrap_snapshot = root.join("bootstrap-snapshot");
        export_snapshot(SnapshotExportOptions {
            data_dir: data_dirs[0].clone(),
            snapshot_dir: bootstrap_snapshot.clone(),
        })
        .expect("export bootstrap snapshot");
        for (index, data_dir) in data_dirs.iter().enumerate().skip(1) {
            std::fs::remove_dir_all(data_dir).expect("clear replica");
            import_snapshot(SnapshotImportOptions {
                data_dir: data_dir.clone(),
                snapshot_dir: bootstrap_snapshot.clone(),
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import bootstrap snapshot");
        }
        let key_file: ValidatorKeyFile =
            serde_json::from_slice(&shared_keys).expect("parse shared validator keys");
        for (index, data_dir) in data_dirs.iter().enumerate() {
            let node_id = format!("validator-{index}");
            let record = key_file
                .validators
                .iter()
                .find(|record| record.node_id == node_id)
                .expect("local validator key")
                .clone();
            let isolated = serde_json::to_vec_pretty(&ValidatorKeyFile {
                validators: vec![record],
            })
            .expect("serialize isolated key");
            let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
            std::fs::write(&key_path, isolated).expect("write isolated key");
            #[cfg(unix)]
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
                .expect("protect isolated key");
        }
        let (base_port, listeners, _rpc_listeners) = reserve_ports(COUNT);
        let topology_file = root.join("topology.json");
        postfiat_node::write_consensus_v2_topology_with_heartbeat_activation(
            TopologyConsensusV2Options {
                chain_id: "postfiat-vloop-propose-retain".to_string(),
                validators: COUNT as u32,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); COUNT]),
                output_file: topology_file.clone(),
                activation_height: 1,
                storage_activation_height: None,
            },
            Some(1),
        )
        .expect("write topology");
        (root, data_dirs, topology_file, listeners)
    };

    // Part A: Failed proposal (no peer servers running) retains in-flight tx1
    // in mempool so seq 2 can be admitted immediately without readmit_batch.
    {
        let (root, data_dirs, topology_file, listeners) = build_fixture("propose-retain-fail");
        drop(listeners);
        let leader_dir = data_dirs[leader_idx].clone();
        let faucet = data_dirs[0].join("faucet_key.json");
        let tx1 = submit_transfer_to_mempool(TransferOptions {
            data_dir: leader_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(1),
            amount: 100,
        })
        .expect("admit tx1");
        assert_eq!(tx1.transfer.unsigned.sequence, 1);

        let loop_dir = validator_loop_dir(&leader_dir);
        std::fs::create_dir_all(loop_dir.join("rounds")).expect("rounds dir");
        let config = ValidatorLoopConfig {
            data_dir: leader_dir.clone(),
            topology_file: topology_file.clone(),
            key_file: leader_dir.join(VALIDATOR_KEYS_FILE),
            vote_dir: leader_dir.join("votes"),
            heartbeat_interval_ms: 300_000,
            view_timeout_ms: 30_000,
            max_view_timeout_ms: 300_000,
            poll_ms: 50,
            max_block_transactions: 1,
            max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
            round_timeout_ms: 500,
            send_retries: 0,
            retry_backoff_ms: 10,
            quorum_early_full_propagation: true,
        };
        let inbox = register_inbox(&leader_dir, 300_000, 0).expect("register inbox");
        let mut runtime = LoopRuntime {
            config: &config,
            node_id: leader_h1.clone(),
            loop_dir,
            events: Arc::new(Mutex::new(None)),
            workers: PeerWorkers::default(),
            inbox,
            heartbeat_height: Arc::new(AtomicU64::new(1)),
            heartbeat_view: Arc::new(AtomicU64::new(0)),
            report: ValidatorLoopReport::default(),
        };
        let now = Instant::now();
        let mut state = LoopState {
            height: 1,
            view: 0,
            consecutive_failures: 0,
            timeout_certificate: None,
            view_entered: now,
            expected_since: Some(now),
            last_block_at: now,
            proposed: BTreeSet::new(),
            timeout_sent_at: BTreeMap::new(),
            leader_reshared: BTreeSet::new(),
            timer_extended: BTreeSet::new(),
            verified_votes: BTreeMap::new(),
            failed_aggregations: BTreeSet::new(),
            shared_tx_ids: BTreeSet::new(),
            context: Some(height_context(&leader_dir, 1).expect("height 1 context")),
        };

        assert!(propose(&mut runtime, &mut state, false).expect("propose attempted"));
        assert_eq!(runtime.report.proposals_failed, 1);
        assert_eq!(runtime.report.blocks_proposed, 0);
        let mempool_after_fail = NodeStore::new(&leader_dir)
            .read_mempool()
            .expect("mempool after failed propose");
        assert_eq!(mempool_after_fail.pending.len(), 1);
        assert_eq!(mempool_after_fail.pending[0].tx_id, tx1.tx_id);

        let tx2 = submit_transfer_to_mempool(TransferOptions {
            data_dir: leader_dir.clone(),
            key_file: Some(faucet),
            to: dummy_recipient(2),
            amount: 100,
        })
        .expect("admit tx2 on top of retained tx1");
        assert_eq!(tx2.transfer.unsigned.sequence, 2);

        let _ = crate::transport_runtime::clear_transport_vote_stream_pool_for_test(&topology_file);
        unregister_inbox(&leader_dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    // Part B: Finalized proposal (with two live peers giving 3/4 quorum)
    // immediately prunes committed tx1 while keeping deferred tx2 pending.
    {
        let (root, data_dirs, topology_file, mut listeners) = build_fixture("propose-retain-ok");
        let peer_indices = (0..COUNT)
            .filter(|index| *index != leader_idx)
            .collect::<Vec<_>>();
        let mut all_listeners: Vec<Option<TcpListener>> = listeners.drain(..).map(Some).collect();
        let peer_shutdown = Arc::new(AtomicBool::new(false));
        let mut peer_handles = Vec::new();
        for &peer_idx in peer_indices.iter().take(2) {
            let listener = all_listeners[peer_idx].take().expect("peer listener");
            let serve_dir = data_dirs[peer_idx].clone();
            let topo = topology_file.clone();
            let stop = Arc::clone(&peer_shutdown);
            peer_handles.push(thread::spawn(move || {
                crate::transport_runtime::transport_validator_serve_inner(
                    serve_dir.clone(),
                    topo,
                    serve_dir.join(VALIDATOR_KEYS_FILE),
                    serve_dir.join("transport-votes"),
                    Some("127.0.0.1".to_string()),
                    100_000,
                    10_000,
                    None,
                    true,
                    Some(TransportShieldedVerifierPrewarmReport {
                        schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                        requested: true,
                        total_ms: 0.0,
                        asset_orchard_swap_verifier_warm: true,
                        asset_orchard_swap_verifier_ms: Some(0.0),
                        asset_orchard_private_egress_verifier_warm: true,
                        asset_orchard_private_egress_verifier_ms: Some(0.0),
                        asset_orchard_private_egress_verifier_breakdown: None,
                    }),
                    false,
                    &mut Some(listener),
                    &stop,
                )
            }));
        }
        drop(all_listeners);

        let leader_dir = data_dirs[leader_idx].clone();
        let faucet = data_dirs[0].join("faucet_key.json");
        let tx1 = submit_transfer_to_mempool(TransferOptions {
            data_dir: leader_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(1),
            amount: 100,
        })
        .expect("admit tx1");
        let tx2 = submit_transfer_to_mempool(TransferOptions {
            data_dir: leader_dir.clone(),
            key_file: Some(faucet),
            to: dummy_recipient(2),
            amount: 100,
        })
        .expect("admit tx2");
        assert_eq!(tx1.transfer.unsigned.sequence, 1);
        assert_eq!(tx2.transfer.unsigned.sequence, 2);

        let loop_dir = validator_loop_dir(&leader_dir);
        std::fs::create_dir_all(loop_dir.join("rounds")).expect("rounds dir");
        let config = ValidatorLoopConfig {
            data_dir: leader_dir.clone(),
            topology_file: topology_file.clone(),
            key_file: leader_dir.join(VALIDATOR_KEYS_FILE),
            vote_dir: leader_dir.join("votes"),
            heartbeat_interval_ms: 300_000,
            view_timeout_ms: 30_000,
            max_view_timeout_ms: 300_000,
            poll_ms: 50,
            max_block_transactions: 1,
            max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
            round_timeout_ms: 10_000,
            send_retries: 1,
            retry_backoff_ms: 25,
            quorum_early_full_propagation: true,
        };
        let inbox = register_inbox(&leader_dir, 300_000, 0).expect("register inbox");
        let mut runtime = LoopRuntime {
            config: &config,
            node_id: leader_h1,
            loop_dir,
            events: Arc::new(Mutex::new(None)),
            workers: PeerWorkers::default(),
            inbox,
            heartbeat_height: Arc::new(AtomicU64::new(1)),
            heartbeat_view: Arc::new(AtomicU64::new(0)),
            report: ValidatorLoopReport::default(),
        };
        let now = Instant::now();
        let mut state = LoopState {
            height: 1,
            view: 0,
            consecutive_failures: 0,
            timeout_certificate: None,
            view_entered: now,
            expected_since: Some(now),
            last_block_at: now,
            proposed: BTreeSet::new(),
            timeout_sent_at: BTreeMap::new(),
            leader_reshared: BTreeSet::new(),
            timer_extended: BTreeSet::new(),
            verified_votes: BTreeMap::new(),
            failed_aggregations: BTreeSet::new(),
            shared_tx_ids: BTreeSet::new(),
            context: Some(height_context(&leader_dir, 1).expect("height 1 context")),
        };

        assert!(propose(&mut runtime, &mut state, false).expect("propose succeeds"));
        assert_eq!(runtime.report.blocks_proposed, 1);
        assert_eq!(
            read_tip_height_authoritative(&leader_dir).expect("tip after commit"),
            1
        );
        let mempool_after_commit = NodeStore::new(&leader_dir)
            .read_mempool()
            .expect("mempool after commit");
        assert_eq!(
            mempool_after_commit.pending.len(),
            1,
            "committed tx1 must be pruned after commit while deferred tx2 remains"
        );
        assert_eq!(mempool_after_commit.pending[0].tx_id, tx2.tx_id);

        peer_shutdown.store(true, Ordering::Release);
        for handle in peer_handles {
            let _ = handle.join();
        }
        let _ = crate::transport_runtime::clear_transport_vote_stream_pool_for_test(&topology_file);
        unregister_inbox(&leader_dir);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn enter_height_refreshes_carryover_pending_entries_to_next_height_leader() {
    let root = fresh_temp_dir("carryover-leader-refresh");
    let validator_ids = (0..4)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    let leader_h1 =
        postfiat_ordering_fast::leader_for_view(&validator_ids, 1, 0).expect("height 1 leader");
    let local_node_id = validator_ids
        .iter()
        .find(|id| **id != leader_h1)
        .expect("non-leader validator")
        .clone();
    let data_dir = root.join(&local_node_id);
    postfiat_node::init_consensus_v2_with_heartbeat_activation(
        InitConsensusV2Options {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-vloop-carryover".to_string(),
            node_id: local_node_id.clone(),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        },
        Some(1),
    )
    .expect("init 4-validator node");
    let topology_file = root.join("topology.json");
    let faucet = data_dir.join("faucet_key.json");
    let carryover_tx = submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet),
        to: dummy_recipient(1),
        amount: 100,
    })
    .expect("admit carryover transfer");

    let loop_dir = validator_loop_dir(&data_dir);
    std::fs::create_dir_all(loop_dir.join("rounds")).expect("rounds dir");
    let events_path = loop_dir.join(VALIDATOR_LOOP_EVENTS_FILE);
    let events_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&events_path)
        .expect("open events file");

    let mut senders = BTreeMap::new();
    let mut receivers = BTreeMap::new();
    for peer in &validator_ids {
        if peer == &local_node_id {
            continue;
        }
        let (tx, rx) = mpsc::sync_channel::<PeerJob>(16);
        senders.insert(peer.clone(), tx);
        receivers.insert(peer.clone(), rx);
    }

    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file,
        key_file: data_dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: data_dir.join("votes"),
        heartbeat_interval_ms: 300_000,
        view_timeout_ms: 30_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 50,
        max_block_transactions: 16,
        max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
        round_timeout_ms: 5_000,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let inbox = register_inbox(&data_dir, 300_000, 0).expect("register inbox");
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: local_node_id,
        loop_dir,
        events: Arc::new(Mutex::new(Some(events_file))),
        workers: PeerWorkers {
            senders,
            ..Default::default()
        },
        inbox,
        heartbeat_height: Arc::new(AtomicU64::new(1)),
        heartbeat_view: Arc::new(AtomicU64::new(0)),
        report: ValidatorLoopReport::default(),
    };
    let now = Instant::now();
    let mut shared_tx_ids = BTreeSet::new();
    shared_tx_ids.insert(carryover_tx.tx_id.clone());
    let mut state = LoopState {
        height: 0,
        view: 0,
        consecutive_failures: 0,
        timeout_certificate: None,
        view_entered: now,
        expected_since: None,
        last_block_at: now,
        proposed: BTreeSet::new(),
        timeout_sent_at: BTreeMap::new(),
        leader_reshared: BTreeSet::new(),
        timer_extended: BTreeSet::new(),
        verified_votes: BTreeMap::new(),
        failed_aggregations: BTreeSet::new(),
        shared_tx_ids,
        context: None,
    };

    // First tick enters height 1 and must refresh carryover_tx ONLY to leader_h1.
    loop_tick(&mut runtime, &mut state).expect("first loop tick");
    assert_eq!(state.height, 1);
    for (peer, rx) in &receivers {
        if peer == &leader_h1 {
            match rx.try_recv() {
                Ok(PeerJob::Share(entries, _)) => {
                    assert_eq!(mempool_tx_ids(&entries), vec![carryover_tx.tx_id.clone()]);
                }
                Ok(PeerJob::Timeout(_)) => {
                    panic!("expected carryover share for leader {leader_h1}, got timeout job")
                }
                Err(error) => {
                    panic!("expected carryover share for leader {leader_h1}, got recv err: {error}")
                }
            }
            assert!(
                rx.try_recv().is_err(),
                "leader must receive exactly one carryover share"
            );
        } else {
            assert!(
                rx.try_recv().is_err(),
                "non-leader peer {peer} must not receive carryover refresh"
            );
        }
    }

    let read_refresh_events = || -> Vec<serde_json::Value> {
        std::fs::read_to_string(&events_path)
            .expect("read events")
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == "leader_tx_refreshed")
            .collect()
    };
    let events_after_first = read_refresh_events();
    assert_eq!(events_after_first.len(), 1);
    assert_eq!(events_after_first[0]["height"], serde_json::json!(1));
    assert_eq!(
        events_after_first[0]["leader"],
        serde_json::json!(leader_h1)
    );
    assert_eq!(events_after_first[0]["entries"], serde_json::json!(1));

    // Second tick at the same height must NOT re-send carryover_tx.
    loop_tick(&mut runtime, &mut state).expect("second loop tick");
    for (peer, rx) in &receivers {
        assert!(
            rx.try_recv().is_err(),
            "same-height tick must not re-send carryover to {peer}"
        );
    }
    assert_eq!(read_refresh_events().len(), 1);

    unregister_inbox(&data_dir);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn admit_shared_entries_skips_already_pending_tx_ids_as_already_known() {
    let root = fresh_temp_dir("admit-shared-fastpath");
    let data_dir = init_single_validator_chain(&root, 1, Some(1));
    let faucet = data_dir.join("faucet_key.json");

    // Admit tx1 and tx2 to obtain valid signed transfers, then remove tx2 from
    // local mempool so tx1 is already pending and tx2 is new.
    let tx1 = submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet.clone()),
        to: dummy_recipient(1),
        amount: 100,
    })
    .expect("admit tx1");
    let tx2 = submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(faucet),
        to: dummy_recipient(2),
        amount: 100,
    })
    .expect("admit tx2");
    let mut only_tx1 = postfiat_types::MempoolState::empty();
    only_tx1.pending.push(tx1.clone());
    NodeStore::new(&data_dir)
        .write_mempool(&only_tx1)
        .expect("reset mempool to tx1");

    // Corrupt the signature on the already-pending tx1 copy and on the
    // duplicate tx2 copy: both must hit the O(1) existing_ids fast path as
    // already_known instead of running signature verification (which would
    // refuse them).
    let mut tx1_tampered = tx1.clone();
    tx1_tampered.transfer.signature_hex = "00".repeat(16);
    let mut tx2_duplicate_tampered = tx2.clone();
    tx2_duplicate_tampered.transfer.signature_hex = "00".repeat(16);

    let mut shared = postfiat_types::MempoolState::empty();
    shared.pending.push(tx1_tampered);
    shared.pending.push(tx2.clone());
    shared.pending.push(tx2_duplicate_tampered);

    let mut ack = ValidatorLoopAck::default();
    admit_shared_entries(&data_dir, &shared, &mut ack);
    assert_eq!(ack.admitted, 1, "new tx2 must be admitted");
    assert_eq!(
        ack.already_known, 2,
        "already-pending tx1 and in-batch duplicate tx2 must both fast-path as already_known"
    );
    assert_eq!(ack.refused, 0, "unexpected refusals: {:?}", ack.detail);

    let final_mempool = NodeStore::new(&data_dir).read_mempool().expect("mempool");
    assert_eq!(mempool_tx_ids(&final_mempool), vec![tx1.tx_id, tx2.tx_id]);
    assert_eq!(
        final_mempool.pending[0].transfer.signature_hex,
        tx1.transfer.signature_hex
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// The redb directory of `data_dir`: the generation pointer's, or the data
/// directory itself.
fn redb_directory(data_dir: &Path) -> PathBuf {
    NodeStore::new(data_dir)
        .transactional_generation_pointer()
        .expect("generation pointer")
        .map(|pointer| pointer.database_directory)
        .unwrap_or_else(|| data_dir.to_path_buf())
}

/// N1 (2 December): the wallet proxy asks every rpc-serve for `status` and
/// `fastpay_recovery_committee` every 5 s, and each answer opened redb under
/// the cross-process writer lease, so the proposer's commit waited behind it.
/// These reads, and the finality waiter's tip read, must answer from the
/// commit's read summary without opening the database.
#[test]
fn rpc_serve_status_server_info_committee_and_parent_wait_open_no_redb() {
    let root = fresh_temp_dir("rpc-read-summary-no-redb");
    let data_dir = init_single_validator_redb_chain(&root);
    let faucet = data_dir.join("faucet_key.json");
    let work_dir = root.join("blocks");
    for height in 1..=2u64 {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet.clone()),
            to: dummy_recipient(height as usize),
            amount: 100,
        })
        .expect("admit transfer");
        commit_single_validator_mempool_block(&work_dir, &data_dir, height, 1)
            .expect("commit block");
    }
    let database_directory = redb_directory(&data_dir);
    let opens = || {
        postfiat_storage::transactional::transactional_open_counts_for(&database_directory)
            .database_opens
    };
    let mut context = crate::child_dispatch_limit_tests::child_dispatch_test_context(8, 2);
    context.data_dir = data_dir.clone();
    let fresh_cache = || {
        Mutex::new(crate::RpcServeHealthCache {
            status: None,
            registry_update_count: None,
            mempool: None,
            status_started_at: None,
            status_checked_at: None,
            mempool_checked_at: None,
        })
    };
    let mut observed = Vec::new();

    let before = opens();
    let (status, _) =
        crate::rpc_serve_cached_status(&data_dir, &fresh_cache()).expect("rpc-serve status");
    observed.push(("status", opens() - before));
    assert_eq!(status.block_height, 2);

    let before = opens();
    let (server_info, _) =
        crate::rpc_serve_server_info(&data_dir, &fresh_cache()).expect("rpc-serve server_info");
    observed.push(("server_info", opens() - before));
    assert_eq!(server_info["ledger"]["height"], 2);

    let before = opens();
    let _ = postfiat_node::fastpay_recovery_committee(&data_dir, None);
    observed.push(("fastpay_recovery_committee", opens() - before));

    let before = opens();
    let params = serde_json::json!({ "proxy_required_current_height": 2 });
    let (_, parent) = crate::wait_for_rpc_finality_required_parent_status(
        &context,
        params.as_object().expect("params"),
    )
    .expect("parent wait");
    observed.push(("finality parent wait", opens() - before));
    assert_eq!(parent.expect("parent status").block_height, 2);

    println!("redb opens per read: {observed:?}");
    assert!(
        observed.iter().all(|(_, opens)| *opens == 0),
        "reads opened redb (and took the writer lease): {observed:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn commit_transfer_block(data_dir: &Path, work_dir: &Path, height: u64) {
    submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.to_path_buf(),
        key_file: Some(data_dir.join("faucet_key.json")),
        to: dummy_recipient(height as usize),
        amount: 100,
    })
    .expect("admit transfer");
    commit_single_validator_mempool_block(work_dir, data_dir, height, 1).expect("commit block");
}

/// The storage work counters count the reading call's own database work;
/// the summary read does none. Every other field must be equal.
fn without_work_counters(mut value: serde_json::Value) -> serde_json::Value {
    if let Some(storage) = value
        .get_mut("storage")
        .and_then(serde_json::Value::as_object_mut)
    {
        for key in [
            "read_transactions",
            "write_transactions",
            "committed_write_transactions",
            "records_read",
            "records_written",
            "bytes_read",
            "bytes_written",
            "pages_read",
            "pages_written",
            "full_history_scans",
            "full_history_records_read",
            "full_history_bytes_read",
            "fsync_count",
            "durable_commit_micros",
        ] {
            storage.remove(key);
        }
    }
    value
}

/// The summary's answers equal the store's on the same state, and a summary
/// that is missing, torn, older or newer than the tip sidecar is not answered:
/// the read falls back to the store and reports the current tip.
#[test]
fn rpc_read_summary_answers_equal_the_store_and_fall_back_when_not_current() {
    let root = fresh_temp_dir("rpc-read-summary-equal");
    let data_dir = init_single_validator_redb_chain(&root);
    let work_dir = root.join("blocks");
    for height in 1..=2 {
        commit_transfer_block(&data_dir, &work_dir, height);
    }
    let summary_path = data_dir.join("rpc_read_summary.v1");
    let sidecar_path = data_dir.join("chain_tip_generation.v1");
    let summary_two = std::fs::read(&summary_path).expect("commit wrote the read summary");
    println!("rpc_read_summary.v1: {} bytes", summary_two.len());
    assert!(
        summary_two.len() < 20 * 1024,
        "summary is {} bytes",
        summary_two.len()
    );
    let options = || NodeOptions {
        data_dir: data_dir.clone(),
    };

    // Same state, both paths: status, server_info, fastpay_recovery_committee.
    let (from_summary, registry_count) = postfiat_node::status_from_rpc_read_summary(&data_dir)
        .expect("summary read")
        .expect("summary names the tip");
    let from_store = status(options()).expect("store status");
    assert_eq!(from_summary.block_height, 2);
    let value = |report: &StatusReport| serde_json::to_value(report).expect("status json");
    assert_eq!(
        without_work_counters(value(&from_summary)),
        without_work_counters(value(&from_store))
    );
    assert_eq!(
        from_summary
            .storage
            .as_ref()
            .map(|storage| storage.read_transactions),
        Some(0)
    );
    let store_count = NodeStore::new(&data_dir)
        .read_governance()
        .expect("governance")
        .validator_registry_updates
        .len() as u64;
    assert_eq!(registry_count, store_count);
    assert_eq!(
        without_work_counters(crate::rpc_dispatch::rpc_server_info_response(
            &from_summary,
            Ok(registry_count)
        )),
        without_work_counters(crate::rpc_dispatch::rpc_server_info_response(
            &from_store,
            Ok(store_count)
        ))
    );
    let committee = |epoch| {
        postfiat_node::fastpay_recovery_committee(&data_dir, epoch)
            .map(|report| serde_json::to_value(report).expect("committee json"))
            .map_err(|error| (error.kind(), error.to_string()))
    };
    let committee_from_summary = [committee(None), committee(Some(1))];
    std::fs::remove_file(&summary_path).expect("remove summary");
    assert_eq!(
        committee_from_summary,
        [committee(None), committee(Some(1))]
    );

    let database_directory = redb_directory(&data_dir);
    let opens = || {
        postfiat_storage::transactional::transactional_open_counts_for(&database_directory)
            .database_opens
    };
    let assert_falls_back_to = |height: u64, case: &str| {
        assert!(
            postfiat_node::status_from_rpc_read_summary(&data_dir)
                .expect("summary read")
                .is_none(),
            "{case}: the summary must not answer"
        );
        let before = opens();
        let report = postfiat_node::read_status(options()).expect("fallback status");
        assert_eq!(report.block_height, height, "{case}");
        assert!(opens() > before, "{case}: the fallback reads the store");
    };
    assert_falls_back_to(2, "missing");
    std::fs::write(&summary_path, &summary_two[..summary_two.len() / 2]).expect("torn");
    assert_falls_back_to(2, "torn");

    std::fs::write(&summary_path, &summary_two).expect("restore");
    let sidecar_two = std::fs::read(&sidecar_path).expect("sidecar");
    commit_transfer_block(&data_dir, &work_dir, 3);
    let summary_three = std::fs::read(&summary_path).expect("summary 3");
    std::fs::write(&summary_path, &summary_two).expect("older summary");
    assert_falls_back_to(3, "older than the tip");
    let (served, _) =
        crate::rpc_serve_cached_status(&data_dir, &empty_health_cache()).expect("rpc-serve status");
    assert_eq!(served.block_height, 3, "rpc-serve answers the current tip");
    std::fs::write(&summary_path, &summary_three).expect("summary 3");
    std::fs::write(&sidecar_path, &sidecar_two).expect("sidecar behind");
    assert!(
        postfiat_node::status_from_rpc_read_summary(&data_dir)
            .expect("summary read")
            .is_none(),
        "a summary newer than the tip sidecar must not answer"
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn empty_health_cache() -> Mutex<crate::RpcServeHealthCache> {
    Mutex::new(crate::RpcServeHealthCache {
        status: None,
        registry_update_count: None,
        mempool: None,
        status_started_at: None,
        status_checked_at: None,
        mempool_checked_at: None,
    })
}

#[test]
#[ignore = "six-validator network; run with the other validator-loop tests"]
fn compact_certificates_cross_activation_and_restore_from_snapshot() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut net = LoopTestNet::with_compact_activation("compact-certificates", Some(2));
    let config = loop_config(net.topology_file.clone(), 1000, 30_000);
    net.start_all(&config);
    let all = (0..VALIDATORS).collect::<Vec<_>>();
    let reached = net.wait_all_at_least(&all, 3, Duration::from_secs(90));
    net.stop_all();
    assert!(
        reached,
        "all six validators must durably apply the mixed-height chain"
    );
    net.assert_no_fork(&all);
    for block in net.blocks(0) {
        let header = serde_json::to_value(&block.header).unwrap();
        let compact = block.header.height >= 2;
        for qc in [
            &header["certificate"],
            &header["consensus_v2_commit"]["prepare_qc"],
            &header["consensus_v2_commit"]["precommit_qc"],
        ] {
            assert_eq!(qc.get("vote_set").is_some(), compact);
            assert_eq!(qc.get("votes").is_none(), compact);
        }
        assert_eq!(
            header["consensus_v2_commit"]["proposal"]
                .get("signature_set")
                .is_some(),
            compact
        );
    }
    let block = net.blocks(0).remove(1);
    let h = &block.header;
    let genesis = NodeStore::new(&net.data_dirs[0]).read_genesis().unwrap();
    let mut file = BlockCertificateFile {
        schema: "postfiat.block_certificate.v1".into(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: h
            .consensus_v2_commit
            .as_ref()
            .unwrap()
            .proposal
            .domain
            .genesis_hash
            .clone(),
        protocol_version: genesis.protocol_version,
        block_height: h.height,
        view: h.view,
        proposer: h.proposer.clone(),
        block_hash: Some(h.block_hash.clone()),
        proposal_hash: None,
        certificate_id: h.certificate_id.clone(),
        certificate: h.certificate.clone(),
        fastpay_pre_state_effects: block.fastpay_pre_state_effects.clone(),
        consensus_v2_commit: h.consensus_v2_commit.clone(),
        block_time_ms: h.block_time_ms,
        late_votes: h.late_votes.clone(),
    };
    postfiat_node::verify_consensus_v2_already_applied_certificate(
        &net.data_dirs[0],
        &block,
        &file,
    )
    .unwrap();
    let mut wire = serde_json::to_value(&file).unwrap();
    postfiat_node::check_transport_certificate(&net.data_dirs[0], &wire.to_string()).unwrap();
    let mut undersized = postfiat_types::compact_vote::CompactVoteSet::from_base64(
        wire["certificate"]["vote_set"].as_str().unwrap(),
    )
    .unwrap();
    undersized.votes.truncate(file.certificate.quorum - 1);
    wire["certificate"]["vote_set"] = serde_json::json!(undersized.to_base64().unwrap());
    assert!(
        postfiat_node::check_transport_certificate(&net.data_dirs[0], &wire.to_string()).is_err()
    );
    let postfiat_types::CertificateVotes::Compact { vote_set } = &mut file.certificate.votes else {
        panic!("expected compact votes")
    };
    // Preserve the canonical positions but attach the second signer's signature to the first slot.
    vote_set.votes[0].signature = vote_set.votes[1].signature.clone();
    assert!(
        postfiat_node::verify_consensus_v2_already_applied_certificate(
            &net.data_dirs[0],
            &block,
            &file
        )
        .is_err()
    );
    let snapshot_dir = net.root.join("mixed-snapshot");
    let restored = net.root.join("mixed-restored");
    export_snapshot(SnapshotExportOptions {
        data_dir: net.data_dirs[0].clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .unwrap();
    import_snapshot(SnapshotImportOptions {
        data_dir: restored.clone(),
        snapshot_dir,
        node_id: None,
    })
    .unwrap();
    let report = verify_blocks(NodeOptions { data_dir: restored }).unwrap();
    assert!(report.verified);
    assert_eq!(report.block_count as usize, net.blocks(0).len());
}

#[cfg(feature = "new-devnet-accounts")]
#[allow(dead_code)]
#[path = "../tests/common/fastpay_root_fixture.rs"]
mod fastpay_root_fixture;

/// A text recovery reveal committed at A-1 and retried after the next block
/// switched to compact gets its finality; an uncommitted text reveal at A is
/// refused before admission.
#[cfg(feature = "new-devnet-accounts")]
#[test]
fn fastpay_text_filing_retried_after_the_switch_gets_its_finality() {
    use fastpay_root_fixture::*;
    let root = fresh_temp_dir("fastpay-text-retry");
    let activation = 8;
    let (dir, genesis, _, faucet, key, _, inputs, receiver) = setup_seeded_root_chain_with(
        &root,
        "chain",
        4,
        &make_committee_members(4),
        2,
        Some(activation),
    );
    let store = NodeStore::new(&dir);
    let members = registered_members_of(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
    store.write_ledger(&ledger).unwrap();
    let reveal = |input: &postfiat_types::OwnedObjectRef| {
        build_signed_reveal(
            &key,
            &committee,
            &members,
            vec![input.clone()],
            &[],
            "PFT",
            vec![],
            4,
            6,
            12,
            members.len(),
        )
    };
    let (committed, uncommitted) = (reveal(&inputs[0]), reveal(&inputs[1]));
    let commit_next = |dir: &Path| {
        let path = dir.join("retry-batch.json");
        postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
            data_dir: dir.to_path_buf(),
            batch_file: path.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
            data_dir: dir.to_path_buf(),
            certificate_file: Some(batch_certificate(dir, &path)),
            batch_file: path,
        })
        .unwrap();
        assert!(receipts[0].accepted, "{receipts:?}");
        receipts[0].clone()
    };
    submit_ordinary_transfer(&dir, &genesis, &faucet, &key, &receiver);
    commit_next(&dir);
    assert_eq!(store.read_chain_tip().unwrap().height + 1, activation - 1);
    postfiat_node::admit_fastlane_primary_to_mempool(&dir, committed.clone()).unwrap();
    let receipt = commit_next(&dir);
    let accepted_codes =
        postfiat_execution::fastlane_primary::fastlane_primary_accepted_receipt_codes(
            &committed.operation,
        );
    assert!(
        accepted_codes.contains(&receipt.code.as_str()),
        "{receipt:?}"
    );
    assert_eq!(store.read_chain_tip().unwrap().height + 1, activation);

    let submit = |filing: &postfiat_types::FastLanePrimaryTransactionV1| {
        let request = RpcRequest::new(
            "retry",
            "mempool_submit_fastlane_primary_finality",
            serde_json::json!({ "fastlane_primary_json": serde_json::to_string(filing).unwrap() }),
        );
        let submit = parse_loop_submit(&request, &dir)
            .expect("a loop submit")
            .expect("parsed");
        committed_finality_or_form_refusal(&dir, &submit)
    };
    match submit(&committed) {
        Ok(FinalityProbe::Confirmed(finality)) => {
            assert!(finality.receipt.accepted, "{finality:?}");
            assert_eq!(finality.block.header.height, activation - 1);
        }
        _ => panic!("the committed text reveal gets its finality"),
    }
    match submit(&uncommitted) {
        Err((code, message)) => {
            assert_eq!(code, "rpc_protocol_error");
            assert!(message.contains("must be compact"), "{message}");
        }
        Ok(_) => panic!("an uncommitted text reveal at A is refused"),
    }
    // A store that cannot answer is not a conclusive miss: neither the lookup
    // nor the form check turns its error into a form refusal.
    let broken = root.join("no-store");
    std::fs::create_dir_all(&broken).unwrap();
    let parse = |filing: &postfiat_types::FastLanePrimaryTransactionV1, data_dir: &Path| {
        let request = RpcRequest::new(
            "retry",
            "mempool_submit_fastlane_primary_finality",
            serde_json::json!({ "fastlane_primary_json": serde_json::to_string(filing).unwrap() }),
        );
        parse_loop_submit(&request, data_dir).expect("a loop submit")
    };
    let refused = parse(&uncommitted, &dir).expect("parsed");
    assert!(refused.form_refusal.is_some());
    match committed_finality_or_form_refusal(&broken, &refused) {
        Err((code, message)) => {
            assert_eq!(code, "rpc_finality_submit_failed", "{message}");
            assert!(message.contains("retry"), "{message}");
        }
        Ok(_) => panic!("a failed lookup of a form-refused filing is answered"),
    }
    match parse(&uncommitted, &broken) {
        Err((code, message)) => {
            assert_eq!(code, "rpc_finality_submit_failed", "{message}");
            assert!(message.contains("retry"), "{message}");
        }
        Ok(submit) => panic!("a store error became {:?}", submit.form_refusal),
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(feature = "new-devnet-accounts")]
fn registered_members_of(
    dir: &Path,
) -> Vec<(
    String,
    postfiat_crypto_provider::signature::SignatureKeyPair,
)> {
    let keys: postfiat_node::ValidatorKeyFile =
        serde_json::from_slice(&std::fs::read(dir.join(VALIDATOR_KEYS_FILE)).unwrap()).unwrap();
    keys.validators
        .into_iter()
        .map(|v| {
            (
                v.node_id,
                postfiat_crypto_provider::signature::SignatureKeyPair {
                    scheme: postfiat_types::root_accounts::EVERYDAY,
                    public_key: postfiat_crypto_provider::hex_to_bytes(&v.public_key_hex).unwrap(),
                    private_key: postfiat_crypto_provider::hex_to_bytes(&v.private_key_hex)
                        .unwrap()
                        .into(),
                },
            )
        })
        .collect()
}

#[test]
fn wc1_view_growth_and_isolated_timeout_queue() {
    for v in [4, 17, 28, 40] {
        assert_eq!(
            validator_loop_view_timeout_ms(30_000, DEFAULT_MAX_VIEW_TIMEOUT_MS, v),
            30_000 << v
        );
    }
    assert_eq!(
        validator_loop_view_timeout_ms(1, DEFAULT_MAX_VIEW_TIMEOUT_MS, 64),
        u64::MAX
    );
    assert_eq!(reconnect_delay(0), Duration::ZERO);
    assert_eq!(reconnect_delay(2), 2 * reconnect_delay(1));
    assert_eq!(reconnect_delay(u32::MAX), Duration::from_secs(30));
    let mut workers = PeerWorkers::default();
    let (bulk, _rx) = mpsc::sync_channel(1);
    let (priority, rx) = mpsc::sync_channel(1);
    workers.senders.insert("v".into(), bulk);
    workers.priority.insert("v".into(), priority);
    for _ in 0..2 {
        workers.send(
            "v",
            PeerJob::Share(postfiat_types::MempoolState::empty(), Instant::now()),
        );
    }
    workers.broadcast_timeout(&ValidatorLoopTimeoutBody {
        votes: vec![],
        certificate: None,
    });
    assert!(matches!(rx.try_recv(), Ok(PeerJob::Timeout(_))));
    assert_eq!(priority_lane(VALIDATOR_LOOP_TX_SHARE_SCHEMA), None);
    assert_eq!(priority_lane(VALIDATOR_LOOP_TIMEOUT_SCHEMA), Some(0));
    assert_eq!(priority_lane(PULL_SCHEMA), Some(1));
}

#[test]
fn wc1_signed_pull_survives_endpoint_change_and_rejects_tampering() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut net = LoopTestNet::create("authenticated-pull");
    let topology = read_topology_file(&net.topology_file).unwrap();
    let dir = &net.data_dirs[0];
    let receiver = &net.data_dirs[1];
    let batch = net.root.join("batch.json");
    assert!(write_heartbeat_batch(dir, 1, &batch).unwrap());
    let proposer = postfiat_ordering_fast::leader_for_view(&net.validator_ids, 1, 0).unwrap();
    let leader = &net.data_dirs[net.index_of(&proposer)];
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: leader.clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".into()),
        batch_file: batch.clone(),
        key_file: Some(leader.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some(proposer),
        view: Some(0),
        timeout_certificate_file: None,
        proposal_file: net.root.join("proposal.json"),
    })
    .unwrap();
    let payload = std::fs::read_to_string(batch).unwrap();
    let hash = postfiat_node::proposal_payload_commitment(dir, &proposal).unwrap();
    let json = serde_json::to_string(&proposal).unwrap();
    assert!(batch_pull::retain(dir, &hash, &json, "{}").is_err());
    batch_pull::retain(dir, &hash, &json, &payload).unwrap();
    let req = batch_pull::signed(
        receiver,
        &topology,
        "validator-1",
        "validator-0",
        PULL_SCHEMA,
        topic_for_schema(PULL_SCHEMA).unwrap(),
        serde_json::to_string(&(1, &hash)).unwrap(),
    )
    .unwrap();
    let local = status(NodeOptions {
        data_dir: dir.clone(),
    })
    .unwrap();
    let mut routes = topology.clone();
    routes.peers[1].host = "192.0.2.1".into();
    let mut out = Vec::new();
    let dispatch = |out: &mut Vec<u8>, r: &ValidatorLoopEnvelope| {
        handle_validator_loop_line(
            out,
            dir,
            &routes,
            &local,
            &serde_json::to_string(r).unwrap(),
            None,
        )
    };
    dispatch(&mut out, &req).unwrap();
    let line = String::from_utf8(out).unwrap();
    assert_eq!(
        batch_pull::receive(receiver, &topology, &req, &line)
            .unwrap()
            .batch,
        payload
    );
    let mut wire: serde_json::Value = serde_json::from_str(&line).unwrap();
    wire[1] = "{}".into();
    assert!(batch_pull::receive(receiver, &topology, &req, &wire.to_string()).is_err());
    let mut forged = req;
    forged.auth = None;
    assert!(dispatch(&mut vec![], &forged).is_err());
    // Exercise the production listener, framing, reply writer and client.
    let config = loop_config(net.topology_file.clone(), 300_000, 30_000);
    net.start(0, &config);
    let result = batch_pull::fetch(
        &net.data_dirs[1],
        &topology,
        "validator-1",
        "validator-0",
        serde_json::to_string(&(1, &hash)).unwrap(),
        5000,
    )
    .unwrap();
    assert_eq!(result.batch, payload);
    net.stop(0);
}

/// One local regression sample, not a live G8 percentile run. Include
/// receipt propagation, and subtract only the proposer's monotonic round.
#[test]
#[ignore = "disk latency benchmark, use POSTFIAT_VALIDATOR_FAST_FORWARD=1 CARGO_PROFILE_TEST_OPT_LEVEL=2"]
fn forced_non_proposer_latency_long_heartbeat() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut net = LoopTestNet::create("non-proposer-latency");
    let proposer = postfiat_ordering_fast::leader_for_view(&net.validator_ids, 1, 0).unwrap();
    let leader = net.index_of(&proposer);
    let receiver = (leader + 1) % VALIDATORS;
    let recipient = new_account().address;
    let transfer = sign_faucet_transfers(&net, std::slice::from_ref(&recipient), 1000)
        .pop()
        .unwrap();
    let tx_id = postfiat_execution::transfer_tx_id(&transfer);
    let make_config = loop_config(net.topology_file.clone(), 60_000, 120_000);
    net.start_all(&|dir| {
        let mut config = make_config(dir);
        config.poll_ms = 250;
        config
    });
    let ready = Instant::now();
    while !(0..VALIDATORS).all(|i| net.events(i).iter().any(|e| e["event"] == "height")) {
        assert!(ready.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(10));
    }
    let listener = net.rpc_listeners[receiver].take().unwrap();
    let options = rpc_options(&net, receiver, 1);
    let server = thread::spawn(move || rpc_serve_inner(options, Some(listener)));
    let request = RpcRequest::empty("non-proposer", "mempool_submit_signed_transfer_finality")
        .with_param(
            "signed_transfer_json",
            serde_json::to_string(&transfer).unwrap(),
        )
        .unwrap();
    let started = Instant::now();
    let response = send_rpc(net.rpc_base_port + receiver as u16, &request);
    let elapsed = started.elapsed().as_millis() as u64;
    assert!(response.ok, "{:?}", response.error);
    let result = response.result.unwrap();
    assert_eq!(result["tx_id"], tx_id);
    assert_eq!(result["finality"]["confirmed"], true);
    assert_eq!(result["finality"]["receipt"]["accepted"], true);
    assert_eq!(result["finality"]["block"]["header"]["height"], 1);
    server.join().unwrap().unwrap();
    let all = (0..VALIDATORS).collect::<Vec<_>>();
    assert!(net.wait_all_at_least(&all, 1, Duration::from_secs(60)));
    net.stop_all();
    net.assert_no_fork(&all);
    let ledger = NodeStore::new(&net.data_dirs[receiver])
        .read_ledger()
        .unwrap();
    assert_eq!(
        ledger
            .accounts
            .iter()
            .find(|a| a.address == recipient)
            .unwrap()
            .balance,
        1000
    );
    let events = net.events(leader);
    let block = events
        .iter()
        .find(|e| e["event"] == "block" && e["height"] == 1)
        .unwrap();
    let round = block["round_ms"].as_u64().unwrap();
    let outside = elapsed
        .checked_sub(round)
        .expect("the matching round must fit inside L1");
    println!("forced non-proposer validator-{receiver} -> {proposer}: L1={elapsed} round={round} outside={outside} ms");
    let origin = net.events(receiver);
    assert!(origin
        .iter()
        .any(|e| e["receipt_confirmed_ms"].is_number() && e["tx_id"] == tx_id));
    assert!(events
        .iter()
        .any(|e| e["forward_admitted_ms"].is_number() && e["tx_id"] == tx_id));
    assert!(origin
        .iter()
        .any(|e| e["admission_ms"].is_number() && e["tx_id"] == tx_id));
    let sent = origin
        .iter()
        .find(|e| e["forward_sent_ms"].is_number() && e["to"] == proposer)
        .unwrap();
    assert!(events.iter().any(|e| e["forward_received_ms"].is_number()
        && e["message_id"] == sent["message_id"]
        && e["tx_ids"][0] == tx_id));
    for field in ["round_start_ms", "proposal_built_ms", "certified_ms"] {
        assert!(events
            .iter()
            .any(|e| e[field].is_number() && e["height"] == 1));
    }
    if fast_forward_enabled() {
        assert!(outside <= 400, "{outside} ms outside the round");
    } else {
        assert!(outside < 15_000, "{outside} ms outside the round");
    }
}

#[test]
fn forwarded_transfer_admission_redb_opens() {
    if !fast_forward_enabled() {
        // Avoid racing other tests through process-wide environment changes.
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("forwarded_transfer_admission_redb_opens")
            .env("POSTFIAT_VALIDATOR_FAST_FORWARD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let root = fresh_temp_dir("forwarded-admission");
    let data_dir = init_single_validator_redb_chain(&root);
    commit_transfer_block(&data_dir, &root.join("blocks"), 1);
    let tx = submit_transfer_to_mempool(TransferOptions {
        data_dir: data_dir.clone(),
        key_file: Some(data_dir.join("faucet_key.json")),
        to: dummy_recipient(2),
        amount: 100,
    })
    .unwrap();
    let mut shared = postfiat_types::MempoolState::empty();
    shared.pending.push(tx);
    NodeStore::new(&data_dir)
        .write_mempool(&postfiat_types::MempoolState::empty())
        .unwrap();
    let db = redb_directory(&data_dir);
    let opens =
        || postfiat_storage::transactional::transactional_open_counts_for(&db).database_opens;
    let mut ack = ValidatorLoopAck::default();
    let before = opens();
    let started = Instant::now();
    admit_shared_entries(&data_dir, &shared, &mut ack);
    let elapsed = started.elapsed();
    let n = opens() - before;
    println!("forwarded admission opens={n} elapsed={elapsed:?}");
    assert_eq!(ack.admitted, 1, "{:?}", ack.detail);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(n, 1);
}

#[cfg(target_os = "linux")]
#[test]
fn mempool_wake_observes_atomic_replacement_before_poll() {
    let root = fresh_temp_dir("mempool-wake");
    let mut wake = FileWake::replacement(&root, postfiat_storage::MEMPOOL_FILE).unwrap();
    // Both events may precede wait, as when admission races the loop tick.
    for target in ["unrelated.json", postfiat_storage::MEMPOOL_FILE] {
        let tmp = root.join("stage");
        std::fs::write(&tmp, b"{}").unwrap();
        std::fs::rename(tmp, root.join(target)).unwrap();
    }
    let start = Instant::now();
    wake.wait(Duration::from_secs(5)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(1));
    std::fs::remove_dir_all(root).unwrap();
}

#[path = "validator_loop_receipt_path_tests.rs"]
mod receipt_path;

#[cfg(all(unix, feature = "new-devnet-accounts"))]
#[path = "validator_loop_session_share_tests.rs"]
mod session_share;

/// `mempool_submit_signed_nft_transaction_finality` is a loop submit: the
/// loop admits the NFT transaction and answers with its finality, as it does
/// for the other signed families. With no transaction in the request the
/// answer names the missing field, so a client can learn that the method is
/// served without submitting anything.
#[test]
fn nft_transaction_finality_is_a_validator_loop_submit() {
    const METHOD: &str = "mempool_submit_signed_nft_transaction_finality";
    let issuer = format!("pf{}", "1".repeat(40));
    let signed = postfiat_types::SignedNftTransaction {
        unsigned: postfiat_types::UnsignedNftTransaction {
            everyday_intent: None,
            root_business: None,
            chain_id: "postfiat-loop-nft".to_string(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: postfiat_types::NFT_MINT_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: "ML-DSA-65".to_string(),
            source: issuer.clone(),
            fee: 94,
            sequence: 1,
            operation: postfiat_types::NftTransactionOperation::NftMint(
                postfiat_types::NftMintOperation {
                    issuer,
                    collection_id: "LOOP-SUBMIT".to_string(),
                    // Bit 63 set, as on a migrated NFT: it must survive the JSON round trip.
                    serial: (1u64 << 63) | 7,
                    owner: format!("pf{}", "2".repeat(40)),
                    metadata_hash: "cd".repeat(48),
                    metadata_uri: "ipfs://bafkreitest".to_string(),
                    flags: 1,
                    collection_flags: 0,
                    issuer_transfer_fee: 0,
                },
            ),
        },
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "ab".repeat(8),
        signature_hex: "cd".repeat(8),
    };
    let dir = std::env::temp_dir();
    let request = RpcRequest::new(
        "nft",
        METHOD,
        serde_json::json!({ "signed_nft_transaction_json": serde_json::to_string(&signed).unwrap() }),
    );
    let submit = parse_loop_submit(&request, &dir)
        .expect("a loop submit")
        .expect("parsed");
    assert_eq!(
        submit.tx_id,
        postfiat_execution::nft_transaction_tx_id(&signed)
    );
    assert_eq!(
        submit.schema,
        "postfiat-rpc-mempool-submit-signed-nft-transaction-finality-v1"
    );
    assert_eq!(submit.event, METHOD);
    assert!(submit.form_refusal.is_none());

    for params in [
        serde_json::json!({}),
        serde_json::json!({ "signed_nft_transaction_json": "   " }),
        serde_json::json!({ "signed_nft_transaction_json": 7 }),
    ] {
        let request = RpcRequest::new("nft-empty", METHOD, params.clone());
        match parse_loop_submit(&request, &dir) {
            Some(Err((code, message))) => {
                assert_eq!(code, "rpc_protocol_error", "{params}");
                assert_eq!(
                    message, "missing or empty signed_nft_transaction_json",
                    "{params}"
                );
            }
            _ => panic!("{params}: a request without a transaction is refused by name"),
        }
    }
    let request = RpcRequest::new(
        "nft-bad",
        METHOD,
        serde_json::json!({ "signed_nft_transaction_json": "{\"not\":\"an nft transaction\"}" }),
    );
    assert!(matches!(parse_loop_submit(&request, &dir), Some(Err(_))));
    // The plain method is not a loop submit: it stays an ordinary admission.
    let plain = RpcRequest::new(
        "nft-plain",
        "mempool_submit_signed_nft_transaction",
        serde_json::json!({ "signed_nft_transaction_json": serde_json::to_string(&signed).unwrap() }),
    );
    assert!(parse_loop_submit(&plain, &dir).is_none());
}

#[path = "validator_loop_tests/race.rs"]
pub(crate) mod race;

/// Child of full_blocks::failed_round_is_as_before. No topology is installed,
/// so the real proposer writes its choice and stops before contacting peers.
#[cfg(feature = "new-devnet-accounts")]
#[test]
#[ignore = "requires the signed chain supplied by failed_round_is_as_before"]
fn full_blocks_propose() {
    let dir = PathBuf::from(std::env::var_os("PF_FILL_DIR").unwrap());
    let build = std::env::var("PF_FILL_BUILD").unwrap();
    assert_eq!(
        option_env!("PF_FILL_PEER"),
        (build == "PF_FILL_OLD_PROPOSE").then_some("reference")
    );
    let config = ValidatorLoopConfig {
        data_dir: dir.clone(),
        topology_file: dir.join("missing-topology"),
        key_file: dir.join(VALIDATOR_KEYS_FILE),
        vote_dir: dir.join("votes"),
        heartbeat_interval_ms: 300_000,
        view_timeout_ms: 30_000,
        max_view_timeout_ms: 300_000,
        poll_ms: 50,
        max_block_transactions: 1024,
        max_block_bytes: 2_000_000,
        round_timeout_ms: 500,
        send_retries: 0,
        retry_backoff_ms: 10,
        quorum_early_full_propagation: true,
    };
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: "validator-0".into(),
        loop_dir: dir.clone(),
        events: Arc::new(Mutex::new(None)),
        workers: PeerWorkers::default(),
        inbox: register_inbox(&dir, 300_000, 3).unwrap(),
        heartbeat_height: Arc::new(AtomicU64::new(4)),
        heartbeat_view: Arc::new(AtomicU64::new(0)),
        report: ValidatorLoopReport::default(),
    };
    let mut batches = Vec::<postfiat_types::TransactionBatch>::new();
    for (view, consecutive_failures) in std::iter::once((0, 0))
        .chain((1..=3).flat_map(|i| [(0, i), (u64::from(i), 0), (u64::from(i), i)]))
    {
        runtime.loop_dir = dir.join(format!("{build}-{view}-{consecutive_failures}"));
        let now = Instant::now();
        let mut state = LoopState {
            height: 4,
            view,
            consecutive_failures,
            timeout_certificate: None,
            view_entered: now,
            expected_since: Some(now),
            last_block_at: now,
            proposed: BTreeSet::new(),
            timeout_sent_at: BTreeMap::new(),
            leader_reshared: BTreeSet::new(),
            timer_extended: BTreeSet::new(),
            verified_votes: BTreeMap::new(),
            failed_aggregations: BTreeSet::new(),
            shared_tx_ids: BTreeSet::new(),
            context: None,
        };
        assert!(propose(&mut runtime, &mut state, false).unwrap());
        let round = std::fs::read_dir(runtime.loop_dir.join("rounds"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        batches.push(
            serde_json::from_slice(&std::fs::read(round.join("batch.json")).unwrap()).unwrap(),
        );
    }
    std::fs::write(dir.join(build), serde_json::to_vec(&batches).unwrap()).unwrap();
}
