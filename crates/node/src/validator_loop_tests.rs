//! Six validators in one process, each running the transport service and the
//! validator block loop, with no proxy or outside coordinator:
//! (a) transactions submitted to random validators finalise in few blocks,
//! (b) an idle network makes empty heartbeat blocks on its own,
//! (c) a dead proposer is skipped by the validators' own timers,
//! (d) in each, no two validators hold different blocks at one height.

use super::*;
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
        let root = std::env::temp_dir().join(format!(
            "postfiat-validator-loop-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let data_dirs = (0..VALIDATORS)
            .map(|index| {
                let data_dir = root.join(format!("validator-{index}"));
                postfiat_node::init_consensus_v2_with_heartbeat_activation(
                    InitConsensusV2Options {
                        data_dir: data_dir.clone(),
                        chain_id: CHAIN_ID.to_string(),
                        node_id: format!("validator-{index}"),
                        validator_count: VALIDATORS as u32,
                        // Consensus v2 (and so view changes) from the first block.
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
        let (base_port, listeners, rpc_listeners) = reserve_ports(VALIDATORS);
        postfiat_node::write_consensus_v2_topology_with_heartbeat_activation(
            TopologyConsensusV2Options {
                chain_id: CHAIN_ID.to_string(),
                validators: VALIDATORS as u32,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); VALIDATORS]),
                output_file: topology_file.clone(),
                activation_height: 1,
                storage_activation_height: None,
            },
            Some(1),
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
            running: (0..VALIDATORS).map(|_| None).collect(),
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
                true, // Use the catch-up worker that the validator service starts in production.
                Some(listener),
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
        let reports = (0..VALIDATORS)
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
        for index in 0..VALIDATORS {
            if let Some(running) = self.running[index].take() {
                running.shutdown.store(true, Ordering::Release);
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
                prune_committed_mempool_entries(&net.data_dirs[index]).expect("prune");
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
    let (_, compared) = net.assert_no_fork(&all);
    assert!(compared as u64 >= top);
    let reports = net.stop_all();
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
    net.stop_all();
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
    net.stop_all();
}
