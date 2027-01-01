//! Failure tests of the two settings in docs/specs/tx-share-over-session-v1.md:
//! `POSTFIAT_VALIDATOR_TX_SHARE=session` and
//! `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session`, on a chain with registered
//! validator profiles.
//!
//! Every validator here is a thread of the test process on a loopback port
//! the test owns. No test reaches another machine or a running service.

use super::*;

/// Send timers on, session copies accepted, and sending on sessions as given.
fn settings_with(tx_share_session: bool) -> send_path::SendPathSettings {
    send_path::SendPathSettings {
        timers: true,
        tx_share_session,
        tx_share_accept: true,
        ..send_path::SendPathSettings::default()
    }
}

/// Send timers on and nothing else: every real-network setting unset, as a
/// validator that was not configured, or the program before the settings.
#[cfg(all(unix, feature = "new-devnet-accounts"))]
fn settings_unset() -> send_path::SendPathSettings {
    send_path::SendPathSettings {
        timers: true,
        ..send_path::SendPathSettings::default()
    }
}

/// Runs a validator loop on its own thread with the settings given, in place
/// of the process environment.
fn spawn_loop_with(
    config: ValidatorLoopConfig,
    shutdown: Arc<AtomicBool>,
    settings: send_path::SendPathSettings,
) -> thread::JoinHandle<Result<ValidatorLoopReport, String>> {
    thread::spawn(move || {
        send_path::TEST_SETTINGS.with(|resolved| resolved.set(Some(settings)));
        run_validator_loop(config, &shutdown)
    })
}

/// The service's readiness needs warm proof verifiers; no test here uses them.
fn warm_verifiers() -> TransportShieldedVerifierPrewarmReport {
    TransportShieldedVerifierPrewarmReport {
        schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
        requested: true,
        total_ms: 0.0,
        asset_orchard_swap_verifier_warm: true,
        asset_orchard_swap_verifier_ms: Some(0.0),
        asset_orchard_private_egress_verifier_warm: true,
        asset_orchard_private_egress_verifier_ms: Some(0.0),
        asset_orchard_private_egress_verifier_breakdown: None,
    }
}

fn events_of(data_dir: &Path, name: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(
        data_dir
            .join(VALIDATOR_LOOP_DIR)
            .join(VALIDATOR_LOOP_EVENTS_FILE),
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    .filter(|event| event["event"] == name)
    .collect()
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while !done() {
        if started.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(25));
    }
    true
}

fn pending_ids(data_dir: &Path) -> Vec<String> {
    NodeStore::new(data_dir)
        .read_mempool()
        .map(|mempool| mempool_tx_ids(&mempool))
        .unwrap_or_default()
}

#[cfg(all(unix, feature = "new-devnet-accounts"))]
mod session {
    use super::*;
    use fastpay_root_fixture::registrations;
    use postfiat_rpc_sdk::root_accounts::{
        sign_control, sign_spending_guard, Domain, EverydayBackup, Operation, RootBackup,
    };
    use postfiat_types::root_accounts::ChainHash;
    use std::os::unix::fs::OpenOptionsExt;

    const CHILD: &str = "POSTFIAT_TEST_TX_SHARE_SESSION_CHILD";

    /// The hello setting is read from the process environment by every
    /// thread that opens or accepts a session. A test that needs `v2` runs
    /// itself again as a child process with the setting, and nothing else in
    /// this test process sees it. Returns true inside the child.
    fn in_v2_child() -> bool {
        if std::env::var_os(CHILD).is_some() {
            return true;
        }
        let name = thread::current().name().expect("test name").to_string();
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", &name, "--include-ignored", "--nocapture"])
            .env(CHILD, "1")
            .env("POSTFIAT_VALIDATOR_SESSION_HELLO", "v2")
            .status()
            .expect("child test process");
        assert!(status.success(), "{name} failed in its child process");
        false
    }

    fn write_key(
        path: &Path,
        node_id: &str,
        key: &postfiat_crypto_provider::signature::SignatureKeyPair,
    ) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .expect("key file");
        serde_json::to_writer(
            file,
            &ValidatorKeyFile {
                validators: vec![ValidatorKeyRecord {
                    node_id: node_id.to_string(),
                    algorithm_id: key.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                    private_key_hex: bytes_to_hex(&key.private_key),
                }],
            },
        )
        .expect("write key");
    }

    struct Running {
        shutdown: Arc<AtomicBool>,
        serve: thread::JoinHandle<Result<TransportValidatorServeReport, String>>,
        looper: Option<thread::JoinHandle<Result<ValidatorLoopReport, String>>>,
    }

    /// Validators with registered profiles (ML-DSA-87 vote keys, SLH-DSA
    /// link keys) and one funded account, each with its own data directory.
    struct ProfileNet {
        root: PathBuf,
        data_dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        topology: NetworkTopology,
        genesis: postfiat_types::Genesis,
        payer: (RootBackup, EverydayBackup),
        receiver: String,
        listeners: Vec<Option<TcpListener>>,
        running: Vec<Option<Running>>,
        validator_ids: Vec<String>,
        next_sequence: Option<u64>,
    }

    impl ProfileNet {
        fn create(label: &str, validators: usize) -> Self {
            let root = fresh_temp_dir(label);
            let mut genesis = postfiat_types::Genesis::new_with_validator_count(
                &format!("local-{label}"),
                validators as u32,
            );
            genesis.root_account_hash = Some(ChainHash::Sha3_384);
            genesis.heartbeat_block_activation_height = Some(1);
            let (_, members) = registrations::register(&mut genesis).expect("register");
            let domain = Domain {
                chain_id: genesis.chain_id.clone(),
                chain_hash: ChainHash::Sha3_384,
                genesis: hex_to_bytes(&postfiat_execution::genesis_hash(&genesis))
                    .expect("genesis hash")
                    .try_into()
                    .expect("48 bytes"),
                protocol_version: genesis.protocol_version,
            };
            let genesis_file = root.join("genesis.json");
            std::fs::write(&genesis_file, serde_json::to_vec(&genesis).expect("json"))
                .expect("genesis file");
            let payer = RootBackup::generate(&domain).expect("payer");
            let faucet = root.join("faucet-public.json");
            std::fs::write(
                &faucet,
                serde_json::json!({
                    "public_key_hex": bytes_to_hex(&payer.public_key(&domain).expect("public key")),
                })
                .to_string(),
            )
            .expect("faucet file");
            let everyday = EverydayBackup::generate().expect("everyday key");
            // The payer appoints its everyday key and sets its spending guard.
            // Both are signed once and applied to every validator's ledger, so
            // all start from one state.
            let appointment = everyday
                .consent(&domain, payer.address, 0)
                .expect("consent");
            let controls = [
                (
                    1,
                    sign_control(&payer, &domain, Operation::Appoint(appointment), 1, 0, 1500),
                ),
                (
                    2,
                    sign_spending_guard(&payer, &domain, 1, 2, true, Some(100_000), 0),
                ),
            ]
            .map(|(height, control)| {
                let transaction: postfiat_types::SignedAssetTransaction =
                    serde_json::from_slice(&control.expect("control")).expect("transaction");
                (height, transaction)
            });
            let mut data_dirs = Vec::new();
            for (index, (active, _, link)) in members.iter().enumerate() {
                let node_id = format!("validator-{index}");
                let data_dir = root.join(&node_id);
                postfiat_node::init_chain_from_genesis_file(
                    postfiat_node::InitFromGenesisFileOptions {
                        data_dir: data_dir.clone(),
                        node_id: node_id.clone(),
                        genesis_file: genesis_file.clone(),
                    },
                    postfiat_node::GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
                )
                .expect("init chain");
                let store = NodeStore::new(&data_dir);
                let mut ledger = store.read_ledger().expect("ledger");
                for (height, transaction) in &controls {
                    let receipt = postfiat_execution::execute_asset_transaction(
                        &genesis,
                        &mut ledger,
                        transaction,
                        *height,
                    );
                    assert!(receipt.accepted, "{receipt:?}");
                }
                store.write_ledger(&ledger).expect("write ledger");
                write_key(&data_dir.join(VALIDATOR_KEYS_FILE), &node_id, active);
                write_key(&data_dir.join("validator_link_keys.json"), &node_id, link);
                data_dirs.push(data_dir);
            }
            let (base_port, listeners, _rpc) = reserve_ports(validators);
            let topology_file = root.join("topology.json");
            let topology = postfiat_node::write_topology_from_genesis_file(
                postfiat_node::TopologyFromGenesisFileOptions {
                    genesis_file,
                    base_port,
                    rpc_base_port: Some(base_port.saturating_add(100)),
                    hosts: Some(vec!["127.0.0.1".to_string(); validators]),
                    output_file: topology_file.clone(),
                },
            )
            .expect("write topology");
            let (_, registry) = live_consensus_v2_context(&data_dirs[0]).expect("consensus");
            let receiver = RootBackup::generate(&domain)
                .expect("receiver")
                .address
                .to_string();
            Self {
                root,
                data_dirs,
                topology_file,
                topology,
                genesis,
                payer: (payer, everyday),
                receiver,
                listeners: listeners.into_iter().map(Some).collect(),
                running: (0..validators).map(|_| None).collect(),
                validator_ids: registry.validator_ids(),
                next_sequence: None,
            }
        }

        fn id(index: usize) -> String {
            format!("validator-{index}")
        }

        fn address(&self, index: usize) -> String {
            let peer = self.topology.peer(&Self::id(index)).expect("peer");
            socket_address(&peer.host, peer.p2p_port)
        }

        fn config(&self, index: usize, view_timeout_ms: u64) -> ValidatorLoopConfig {
            loop_config(self.topology_file.clone(), 600_000, view_timeout_ms)(
                &self.data_dirs[index],
            )
        }

        /// Starts the validator's transport service and, with `settings`,
        /// its loop with those settings.
        fn start(&mut self, index: usize, settings: Option<send_path::SendPathSettings>) {
            let data_dir = self.data_dirs[index].clone();
            let topology_file = self.topology_file.clone();
            let listener = self.listeners[index].take().unwrap_or_else(|| {
                // A validator started again binds the port it had.
                let port = self.topology.peer(&Self::id(index)).expect("peer").p2p_port;
                let mut bound = None;
                wait_until(Duration::from_secs(30), || {
                    bound = TcpListener::bind(("127.0.0.1", port)).ok();
                    bound.is_some()
                });
                bound.expect("the validator's port is free again")
            });
            let started_before = events_of(&self.data_dirs[index], "started").len();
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
                    Some(warm_verifiers()),
                    true,
                    &mut Some(listener),
                    &serve_shutdown,
                )
            });
            let looper = settings.map(|settings| {
                spawn_loop_with(self.config(index, 20_000), Arc::clone(&shutdown), settings)
            });
            self.running[index] = Some(Running {
                shutdown,
                serve,
                looper,
            });
            if looper_started(&self.running[index]) {
                assert!(
                    wait_until(Duration::from_secs(60), || {
                        events_of(&self.data_dirs[index], "started").len() > started_before
                    }),
                    "validator-{index} loop started"
                );
            }
        }

        fn stop(&mut self, index: usize) {
            let Some(running) = self.running[index].take() else {
                return;
            };
            running.shutdown.store(true, Ordering::Release);
            if let Ok(Err(error)) = running.serve.join() {
                println!("validator-{index} service ended with: {error}");
            }
            if let Some(Ok(Err(error))) = running.looper.map(thread::JoinHandle::join) {
                println!("validator-{index} loop ended with: {error}");
            }
        }

        /// The next payment of the funded account, signed against
        /// validator 0's state.
        fn payment(&mut self) -> (String, postfiat_types::SignedTransfer) {
            let (payer, everyday) = &self.payer;
            let signed = fastpay_root_fixture::sign_ordinary_transfer(
                &self.data_dirs[0],
                &self.genesis,
                payer,
                everyday,
                &self.receiver,
                self.next_sequence,
            );
            self.next_sequence = Some(signed.unsigned.sequence + 1);
            (postfiat_execution::transfer_tx_id(&signed), signed)
        }

        fn admit(&self, index: usize, signed: &postfiat_types::SignedTransfer) {
            submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
                data_dir: self.data_dirs[index].clone(),
                signed_transfer_json: serde_json::to_string(signed).expect("json"),
            })
            .expect("admit payment");
        }

        fn final_height(&self, index: usize, tx_id: &str) -> Option<u64> {
            tx_finality(TxFinalityQueryOptions {
                data_dir: self.data_dirs[index].clone(),
                tx_id: tx_id.to_string(),
                audit_block_log: false,
            })
            .ok()
            .filter(|finality| finality.confirmed && finality.receipt.accepted)
            .map(|finality| finality.block.header.height)
        }

        fn workers(
            &self,
            from: usize,
            to: &[usize],
            settings: send_path::SendPathSettings,
        ) -> (PeerWorkers, PathBuf) {
            let path = self.root.join(format!("worker-events-{from}.jsonl"));
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .expect("events file");
            let workers = PeerWorkers::start(
                &self.data_dirs[from],
                &self.topology,
                &Self::id(from),
                &to.iter().map(|index| Self::id(*index)).collect::<Vec<_>>(),
                15_000,
                Arc::new(Mutex::new(Some(file))),
                settings,
            );
            (workers, path)
        }
    }

    fn looper_started(running: &Option<Running>) -> bool {
        running
            .as_ref()
            .is_some_and(|running| running.looper.is_some())
    }

    impl Drop for ProfileNet {
        fn drop(&mut self) {
            for index in 0..self.running.len() {
                if let Some(running) = &self.running[index] {
                    running.shutdown.store(true, Ordering::Release);
                }
            }
            for index in 0..self.running.len() {
                self.stop(index);
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn too_large_is_refused() {
        if std::env::var_os("FIT_PEER_CHILD").is_none() {
            let name = thread::current().name().unwrap().to_owned();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env("FIT_PEER_CHILD", "1")
                .output()
                .unwrap();
            let log = String::from_utf8(out.stderr).unwrap();
            eprintln!("{log}");
            assert!(out.status.success());
            let id = log
                .lines()
                .find_map(|line| line.strip_prefix("expected peer "))
                .unwrap();
            assert_eq!(
                log.matches(&format!("mempool refused {id}: exceeds_block_limits"))
                    .count(),
                1
            );
            return;
        }
        use postfiat_types::{MempoolAssetTransactionEntry, SignedAssetTransaction};
        let mut net = ProfileNet::create("fits-peer", 2);
        let day = EverydayBackup::generate().unwrap();
        let domain = Domain {
            chain_id: net.genesis.chain_id.clone(),
            chain_hash: ChainHash::Sha3_384,
            genesis: hex_to_bytes(&postfiat_execution::genesis_hash(&net.genesis))
                .unwrap()
                .try_into()
                .unwrap(),
            protocol_version: net.genesis.protocol_version,
        };
        let consent = day.consent(&domain, net.payer.0.address, 2).unwrap();
        let raw = sign_control(
            &net.payer.0,
            &domain,
            Operation::Replace(consent),
            3,
            2,
            5000,
        )
        .unwrap();
        let valid: SignedAssetTransaction = serde_json::from_slice(&raw).unwrap();
        let mut large = valid.clone();
        large.signature_hex = "a".repeat(postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES);
        let id = postfiat_execution::asset_transaction_tx_id(&large);
        let mut shared = entries_of(&[net.payment()]);
        for tx in [large, valid] {
            shared
                .pending_asset_transactions
                .push(MempoolAssetTransactionEntry::new(
                    postfiat_execution::asset_transaction_tx_id(&tx),
                    tx,
                ));
        }
        let store = NodeStore::new(&net.data_dirs[1]);
        let mut tip = store.read_chain_tip().unwrap();
        tip.height = 2;
        store.write_chain_tip(&tip).unwrap();
        let mut ack = ValidatorLoopAck::default();
        admit_shared_entries(&net.data_dirs[1], &shared, &mut ack);
        assert_eq!(ack.refused, 1, "{:?}", ack.detail);
        assert_eq!(ack.detail, [format!("{id}: exceeds_block_limits")]);
        assert_eq!(ack.admitted, 2);
        eprintln!("expected peer {id}");
        admit_shared_entries(&net.data_dirs[1], &shared, &mut ack);
        assert_eq!(ack.refused, 2);
    }

    fn entries_of(
        payments: &[(String, postfiat_types::SignedTransfer)],
    ) -> postfiat_types::MempoolState {
        let mut entries = postfiat_types::MempoolState::empty();
        for (tx_id, signed) in payments {
            entries.pending.push(postfiat_types::MempoolEntry::new(
                tx_id.clone(),
                signed.clone(),
            ));
        }
        entries
    }

    /// The timing events of one sender, as (peer, path, ok, the sum of
    /// `sign_ms` and `key_lookup_ms`).
    fn sends(path: &Path) -> Vec<(String, String, bool, f64)> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == send_path::SEND_TIMINGS_EVENT)
            .map(|event| {
                (
                    event["to"].as_str().unwrap_or_default().to_string(),
                    event["path"].as_str().unwrap_or_default().to_string(),
                    event["ok"] == true,
                    event["send_timings_ms"]["sign_ms"].as_f64().unwrap_or(-1.0)
                        + event["send_timings_ms"]["key_lookup_ms"]
                            .as_f64()
                            .unwrap_or(-1.0),
                )
            })
            .collect()
    }

    /// The timing events of one sender once it has written at least
    /// `count` of them. A receiver can admit a copy before the sender has
    /// read the acknowledgement and written its event, so a test waits for
    /// the events it is about to read.
    fn sends_when(path: &Path, count: usize) -> Vec<(String, String, bool, f64)> {
        let arrived = wait_until(WAIT, || sends(path).len() >= count);
        let sent = sends(path);
        assert!(
            arrived,
            "the sender wrote {} timing events in {WAIT:?}, fewer than the {count} expected: {sent:?}",
            sent.len()
        );
        sent
    }

    fn worker_events(path: &Path, name: &str) -> Vec<serde_json::Value> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == name)
            .collect()
    }

    fn stop_workers(workers: PeerWorkers) {
        let (done, stopped) = mpsc::channel();
        thread::spawn(move || {
            workers.stop();
            let _ = done.send(());
        });
        stopped
            .recv_timeout(Duration::from_secs(30))
            .expect("the sending threads stopped");
    }

    const WAIT: Duration = Duration::from_secs(120);

    /// One sender with the setting on and one accept-only receiver, which
    /// takes session copies and does not send them: the copy travels on a
    /// session, no link-key signature is
    /// made, no connection is opened for the second copy, and the receiver's
    /// unchanged admission decides what it holds.
    #[test]
    fn a_session_copy_is_admitted_by_the_receiver_without_a_link_signature() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-copy", 2);
        net.start(1, Some(settings_with(false)));
        let (sender, receiver) = (net.data_dirs[0].clone(), net.data_dirs[1].clone());
        let good = net.payment();
        // The payer's next payment, as its owner signed it and with a
        // signature its owner did not make. The identifier of the forged
        // one is computed from the changed payment.
        let genuine = net.payment();
        let mut forged = genuine.1.clone();
        let flipped = if forged.signature_hex.starts_with('0') {
            "1"
        } else {
            "0"
        };
        forged.signature_hex.replace_range(0..1, flipped);
        let forged = (postfiat_execution::transfer_tx_id(&forged), forged);
        let (workers, events) = net.workers(0, &[1], settings_with(true));

        workers.share_all(&entries_of(std::slice::from_ref(&good)));
        assert!(
            wait_until(WAIT, || pending_ids(&receiver).contains(&good.0)),
            "the receiver admitted the payment"
        );
        // What the receiver's admission says about the forged payment, by
        // the same call the admission thread makes: it is refused, and the
        // reason is the owner's signature. The good payment before it is
        // waiting, so its sequence number is the one expected next.
        let refusal = submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: receiver.clone(),
            signed_transfer_json: serde_json::to_string(&forged.1).expect("json"),
        })
        .expect_err("a payment with a changed owner signature was admitted")
        .to_string();
        println!("admission of the forged payment: {refusal}");
        assert!(
            refusal.contains("mempool admission rejected `bad_signature`"),
            "refused for another reason: {refusal}"
        );
        // The same forged payment on the authenticated session, and after
        // it the genuine one. One thread admits copies in the order they
        // arrived, so once the genuine payment is waiting the forged one
        // has been through admission before it.
        workers.share_all(&entries_of(std::slice::from_ref(&forged)));
        workers.share_all(&entries_of(std::slice::from_ref(&genuine)));
        assert!(
            wait_until(WAIT, || pending_ids(&receiver).contains(&genuine.0)),
            "the receiver admitted the genuine payment after the forged one"
        );
        assert_eq!(events_of(&receiver, "forward_received").len(), 3);
        let mut pending = pending_ids(&receiver);
        pending.sort();
        let mut expected = vec![good.0.clone(), genuine.0.clone()];
        expected.sort();
        assert_eq!(pending, expected);
        // What waits under the genuine identifier carries the owner's
        // signature, not the changed one.
        let waiting = NodeStore::new(&receiver).read_mempool().expect("mempool");
        assert!(waiting
            .pending
            .iter()
            .all(|entry| entry.transfer.signature_hex != forged.1.signature_hex));
        assert_eq!(events_of(&receiver, "forward_admitted").len(), 2);

        // No link-key signature, and the timers say so.
        assert_eq!(send_path::share_signatures(&sender), 0);
        let sent = sends_when(&events, 3);
        assert_eq!(sent.len(), 3, "{sent:?}");
        for (to, path, ok, sign_and_lookup_ms) in &sent {
            assert_eq!(
                (to.as_str(), path.as_str(), *ok),
                ("validator-1", "session", true)
            );
            assert_eq!(*sign_and_lookup_ms, 0.0);
        }
        // One session carried the three copies: a hello and three requests.
        assert_eq!(
            crate::transport_runtime::tx_share_sessions_for_test(&sender),
            [("validator-1".to_string(), 4)]
        );

        // The same copy again is harmless: it is taken, on the same session,
        // and once the admission thread has been through it nothing new
        // waits and nothing new was admitted.
        workers.share_all(&entries_of(std::slice::from_ref(&good)));
        assert!(wait_until(WAIT, || {
            events_of(&receiver, "forward_received").len() == 4
        }));
        assert!(wait_until(WAIT, || {
            crate::transport_runtime::tx_share_sessions_for_test(&sender)
                == [("validator-1".to_string(), 5)]
        }));
        let inbox = lookup_inbox(&receiver).expect("the receiver's loop runs");
        assert!(wait_until(WAIT, || {
            inbox.shared_entries.lock().expect("inbox").is_empty()
        }));
        let mut pending = pending_ids(&receiver);
        pending.sort();
        assert_eq!(pending, expected);
        assert_eq!(events_of(&receiver, "forward_admitted").len(), 2);
        assert_eq!(send_path::share_signatures(&sender), 0);
        assert!(worker_events(&events, "peer_send_failed").is_empty());
        stop_workers(workers);
    }

    /// The connection breaks at set-up, and later after a copy was written
    /// and before its answer. Each copy is sent again on a fresh session and
    /// is admitted once. No link-key signature is made.
    #[test]
    fn a_session_that_drops_mid_send_is_retried_and_the_copy_is_admitted_once() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-drop", 2);
        net.start(1, Some(settings_with(false)));
        let (sender, receiver) = (net.data_dirs[0].clone(), net.data_dirs[1].clone());
        let (first, second) = (net.payment(), net.payment());
        let (workers, events) = net.workers(0, &[1], settings_with(true));

        // The receiver's next answer cannot be written: the hello's reply.
        crate::transport_runtime::fail_next_reply_for_test(&receiver);
        workers.share_all(&entries_of(std::slice::from_ref(&first)));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&first.0)));
        let sent = sends_when(&events, 2);
        assert_eq!(
            sent.iter()
                .map(|send| (send.1.as_str(), send.2))
                .collect::<Vec<_>>(),
            [("session", false), ("session", true)],
            "one failed try, then the copy on a fresh session"
        );

        // A kept session now exists. The next answer cannot be written: the
        // receiver takes the copy and the connection breaks before its ack.
        assert_eq!(
            crate::transport_runtime::tx_share_sessions_for_test(&sender).len(),
            1
        );
        crate::transport_runtime::fail_next_reply_for_test(&receiver);
        workers.share_all(&entries_of(std::slice::from_ref(&second)));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&second.0)));
        // The copy reached the receiver twice and is admitted once.
        assert!(wait_until(WAIT, || {
            events_of(&receiver, "forward_received").len() == 3
        }));
        thread::sleep(Duration::from_millis(500));
        let mut pending = pending_ids(&receiver);
        pending.sort();
        let mut expected = vec![first.0.clone(), second.0.clone()];
        expected.sort();
        assert_eq!(pending, expected);
        assert_eq!(events_of(&receiver, "forward_admitted").len(), 2);

        // No burst of link-key signatures: there was none at all, the peer
        // was never judged old, and no copy was given up.
        assert_eq!(send_path::share_signatures(&sender), 0);
        let sent = sends_when(&events, 3);
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert!(sent.iter().all(|send| send.1 == "session"));
        assert!(worker_events(&events, "tx_share_session_unsupported").is_empty());
        assert!(worker_events(&events, "peer_send_failed").is_empty());
        stop_workers(workers);
    }

    /// A peer that runs the program before this change closes a session that
    /// carries a copy. It gets the copy the old way, with one link-key
    /// signature, and is remembered so the next copy does not ask again.
    #[test]
    fn a_peer_that_closes_session_copies_gets_one_signed_copy_and_is_remembered() {
        if !in_v2_child() {
            return;
        }
        // The peer is asked again after four seconds here, not ten minutes.
        send_path::TEST_RECHECK_MS.store(4_000, Ordering::Release);
        let mut net = ProfileNet::create("share-session-old-peer", 2);
        // Every setting unset: the peer refuses a session copy exactly as
        // the program before the setting did.
        net.start(1, Some(settings_unset()));
        let (sender, receiver) = (net.data_dirs[0].clone(), net.data_dirs[1].clone());
        let (first, second) = (net.payment(), net.payment());
        let (workers, events) = net.workers(0, &[1], settings_with(true));

        workers.share_all(&entries_of(std::slice::from_ref(&first)));
        assert!(
            wait_until(WAIT, || pending_ids(&receiver).contains(&first.0)),
            "the old peer received the payment"
        );
        let sent = sends_when(&events, 3);
        assert_eq!(
            sent.iter()
                .map(|send| (send.1.as_str(), send.2))
                .collect::<Vec<_>>(),
            [
                ("session", false),
                ("session", false),
                ("signed_fallback", true)
            ]
        );
        assert!(sent[2].3 > 0.0, "the fallback copy is signed: {sent:?}");
        assert_eq!(send_path::share_signatures(&sender), 1);
        let judged = worker_events(&events, "tx_share_session_unsupported");
        assert_eq!(judged.len(), 1, "{judged:?}");
        assert_eq!(judged[0]["to"], "validator-1");

        // The next copy goes the signed way at once: one more signature and
        // no further session try.
        workers.share_all(&entries_of(std::slice::from_ref(&second)));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&second.0)));
        let sent = sends_when(&events, 4);
        assert_eq!(sent.len(), 4, "{sent:?}");
        assert_eq!((sent[3].1.as_str(), sent[3].2), ("signed_fallback", true));
        assert_eq!(send_path::share_signatures(&sender), 2);
        assert_eq!(
            worker_events(&events, "tx_share_session_unsupported").len(),
            1
        );
        assert!(worker_events(&events, "peer_send_failed").is_empty());

        // Restart of the sender: fresh sending threads know nothing of the
        // peer and ask it on a session again before they sign.
        stop_workers(workers);
        let third = net.payment();
        let (workers, restarted) = net.workers(0, &[1], settings_with(true));
        workers.share_all(&entries_of(std::slice::from_ref(&third)));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&third.0)));
        assert_eq!(
            sends_when(&restarted, 7)
                .iter()
                .skip(4)
                .map(|send| (send.1.as_str(), send.2))
                .collect::<Vec<_>>(),
            [
                ("session", false),
                ("session", false),
                ("signed_fallback", true)
            ]
        );

        // Recovery: the peer starts again with the accept setting. Once the
        // recheck time has passed, the next copy goes on a session and no
        // further signature is made.
        net.stop(1);
        net.start(1, Some(settings_with(false)));
        thread::sleep(Duration::from_millis(4_500));
        let signed_so_far = send_path::share_signatures(&sender);
        let fourth = net.payment();
        workers.share_all(&entries_of(std::slice::from_ref(&fourth)));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&fourth.0)));
        let last = sends_when(&restarted, 8).pop().expect("a send");
        assert_eq!((last.1.as_str(), last.2), ("session", true));
        assert_eq!(send_path::share_signatures(&sender), signed_so_far);
        stop_workers(workers);
    }

    /// A peer that cannot be reached is not treated as an old program: no
    /// link-key signature is made for it, and the copy is given up after its
    /// tries as a failed copy is given up today.
    #[test]
    fn a_peer_that_is_down_costs_no_link_signature() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-down", 2);
        // Nothing listens on the peer's port.
        drop(net.listeners[1].take());
        let sender = net.data_dirs[0].clone();
        let payment = net.payment();
        let (workers, events) = net.workers(0, &[1], settings_with(true));
        workers.share_all(&entries_of(std::slice::from_ref(&payment)));
        assert!(wait_until(WAIT, || {
            !worker_events(&events, "peer_send_failed").is_empty()
        }));
        let sent = sends(&events);
        assert_eq!(
            sent.iter()
                .map(|send| (send.1.as_str(), send.2))
                .collect::<Vec<_>>(),
            vec![("session", false); send_path::SESSION_SHARE_ATTEMPTS as usize]
        );
        assert_eq!(send_path::share_signatures(&sender), 0);
        assert!(worker_events(&events, "tx_share_session_unsupported").is_empty());
        assert_eq!(worker_events(&events, "peer_send_failed").len(), 1);
        stop_workers(workers);
    }

    /// Every peer is judged old at the same moment. Each gets its signed
    /// copy, and the signatures are made one after another, never together.
    #[test]
    fn fallback_signatures_are_made_one_at_a_time() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-gate", 4);
        for index in 1..4 {
            net.start(index, Some(settings_unset()));
        }
        let sender = net.data_dirs[0].clone();
        let payment = net.payment();
        let (workers, events) = net.workers(0, &[1, 2, 3], settings_with(true));
        workers.share_all(&entries_of(std::slice::from_ref(&payment)));
        // The three receivers can make a block between themselves as soon as
        // their proposer has the payment, so each is checked for the copy it
        // received, not for what it still has waiting.
        assert!(
            wait_until(WAIT, || {
                (1..4).all(|index| {
                    events_of(&net.data_dirs[index], "forward_received")
                        .iter()
                        .any(|event| event["from"] == "validator-0")
                })
            }),
            "every old peer received the payment"
        );
        assert!(wait_until(WAIT, || {
            sends(&events)
                .iter()
                .filter(|send| send.1 == "signed_fallback" && send.2)
                .count()
                == 3
        }));
        assert_eq!(send_path::share_signatures(&sender), 3);
        assert_eq!(
            worker_events(&events, "tx_share_session_unsupported").len(),
            3
        );
        // This child process runs this test alone, so the peak is its own.
        assert_eq!(
            send_path::FALLBACK_PEAK.load(Ordering::SeqCst),
            1,
            "fallback signatures overlapped"
        );
        stop_workers(workers);
    }

    /// Writes one line and reads the answer; `None` when the peer closed.
    fn exchange(stream: &mut TcpStream, line: &str) -> Option<String> {
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("read timeout");
        writeln!(stream, "{line}").ok()?;
        let mut answer = String::new();
        match BufReader::new(&*stream).read_line(&mut answer) {
            Ok(read) if read > 0 => Some(answer.trim_end().to_string()),
            _ => None,
        }
    }

    /// Opens a session from validator `from` to validator `to` as the
    /// sending code does, and returns it with the hello that was sent.
    fn open_session(
        net: &ProfileNet,
        from: usize,
        to: usize,
    ) -> (TcpStream, crate::transport_session::Session, String) {
        open_session_as(net, from, to, crate::transport_session::HelloMode::V2)
    }

    /// As `open_session`, with the hello of `mode`.
    fn open_session_as(
        net: &ProfileNet,
        from: usize,
        to: usize,
        mode: crate::transport_session::HelloMode,
    ) -> (TcpStream, crate::transport_session::Session, String) {
        let address = net.address(to);
        let mut opened = None;
        let mut sent_hello = String::new();
        let channel = crate::transport_session::initiate(
            &net.data_dirs[from],
            &net.topology,
            &ProfileNet::id(from),
            &ProfileNet::id(to),
            mode,
            |hello| {
                sent_hello = hello.to_string();
                let stream =
                    opened.insert(TcpStream::connect(&address).map_err(|e| e.to_string())?);
                exchange(stream, hello).ok_or_else(|| "closed at the hello".to_string())
            },
        )
        .expect("session");
        (opened.expect("stream"), channel, sent_hello)
    }

    /// The unsigned copy envelope the sending code puts on a session.
    fn copy_envelope(
        net: &ProfileNet,
        from: &str,
        to: usize,
        payment: &(String, postfiat_types::SignedTransfer),
    ) -> String {
        let body = serde_json::to_string(&ValidatorLoopTxShareBody {
            entries: entries_of(std::slice::from_ref(payment)),
        })
        .expect("body");
        let frame = frame_message(
            &network_domain_from_topology(&net.topology),
            from.to_string(),
            Some(ProfileNet::id(to)),
            VALIDATOR_LOOP_TX_SHARE_TOPIC,
            body.as_bytes(),
        )
        .expect("frame");
        serde_json::to_string(&ValidatorLoopEnvelope {
            schema: VALIDATOR_LOOP_TX_SHARE_SCHEMA.to_string(),
            topology_id: net.topology.topology_id.clone(),
            frame,
            auth: None,
            body_json: body,
        })
        .expect("envelope")
    }

    const LIMIT_BYTES: u64 = 1 << 20;

    /// A captured session frame sent again, on the same session or on a new
    /// one opened with the captured hello, is refused: the receiver closes
    /// the connection and takes nothing from the frame. So is a frame with
    /// one character changed.
    #[test]
    fn a_replayed_or_altered_session_frame_is_refused() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-replay", 2);
        net.start(1, Some(settings_with(false)));
        let receiver = net.data_dirs[1].clone();
        let (first, second) = (net.payment(), net.payment());
        let received = || events_of(&receiver, "forward_received").len();

        // The honest exchange, captured: the hello and the sealed copy.
        let (mut stream, mut channel, hello) = open_session(&net, 0, 1);
        let sealed = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &first).as_bytes(),
                LIMIT_BYTES,
            )
            .expect("seal");
        let answer = exchange(&mut stream, &sealed).expect("the copy is answered");
        let ack: ValidatorLoopAck =
            serde_json::from_str(&channel.open(&answer, LIMIT_BYTES).expect("open")).expect("ack");
        assert_eq!((ack.admitted, ack.refused), (1, 0));
        assert!(wait_until(WAIT, || pending_ids(&receiver).contains(&first.0)));
        assert_eq!(received(), 1);

        // Replay inside the session: the receiver's counter has moved on.
        assert_eq!(
            exchange(&mut stream, &sealed),
            None,
            "the receiver answered a replayed frame"
        );
        assert_eq!(received(), 1);

        // Replay across sessions: the captured hello opens a session whose
        // keys the replaying party cannot derive, and the captured frame
        // does not verify under them.
        let mut replayed = TcpStream::connect(net.address(1)).expect("connect");
        let reply = exchange(&mut replayed, &hello).expect("a hello is answered");
        assert!(
            reply.contains("postfiat-validator-session-accept-v2"),
            "{reply}"
        );
        assert_eq!(
            exchange(&mut replayed, &sealed),
            None,
            "the receiver answered a frame from another session"
        );
        assert_eq!(received(), 1);

        // A frame with a bad tag, on a session that is otherwise in order.
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        let mut altered = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &second).as_bytes(),
                LIMIT_BYTES,
            )
            .expect("seal")
            .into_bytes();
        let last = altered.len() - 3;
        altered[last] = if altered[last] == b'A' { b'B' } else { b'A' };
        let altered = String::from_utf8(altered).expect("base64");
        assert_eq!(
            exchange(&mut stream, &altered),
            None,
            "the receiver answered a frame with a bad tag"
        );
        thread::sleep(Duration::from_millis(500));
        assert_eq!(received(), 1);
        assert_eq!(pending_ids(&receiver), std::slice::from_ref(&first.0));
    }

    /// Nobody outside the validator set can put a copy in a validator's
    /// queue: not with a hello signed by a key that is not registered, not
    /// under a name that is not a validator, not without a session, not on
    /// another validator's session, and not on a session opened before the
    /// validator was removed from the set.
    #[test]
    fn a_peer_outside_the_validator_set_cannot_inject_a_copy() {
        use crate::transport_session::{hello_signed_by, Version};
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-outsider", 3);
        net.start(1, Some(settings_with(false)));
        let receiver = net.data_dirs[1].clone();
        let address = net.address(1);
        let payment = net.payment();
        let received = || events_of(&receiver, "forward_received").len();
        let outsider =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .expect("key");
        let hello_as = |name: &str| {
            hello_signed_by(&net.topology, name, "validator-1", Version::V2, |frame| {
                TransportEnvelopeAuth {
                    schema: TRANSPORT_AUTH_SCHEMA.into(),
                    signer: name.into(),
                    algorithm_id: outsider.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&outsider.public_key),
                    signature_hex: bytes_to_hex(
                        &postfiat_crypto_provider::signature::sign(
                            outsider.scheme,
                            &outsider.private_key,
                            postfiat_node::TRANSPORT_AUTH_CONTEXT,
                            &transport_auth_message(&net.topology, frame).expect("message"),
                        )
                        .expect("sign"),
                    ),
                }
            })
        };
        // A validator's name with a key that is not its registered key, and
        // a name that is not a validator: no session opens.
        for name in ["validator-0", "validator-9"] {
            let mut stream = TcpStream::connect(&address).expect("connect");
            assert_eq!(
                exchange(&mut stream, &hello_as(name)),
                None,
                "a hello from `{name}` with an unregistered key was answered"
            );
        }
        // With no session an unsigned copy is refused, as today.
        let mut stream = TcpStream::connect(&address).expect("connect");
        let refusal = exchange(
            &mut stream,
            &copy_envelope(&net, "validator-0", 1, &payment),
        )
        .expect("a refusal line");
        assert!(
            refusal.contains("transport envelope is missing authentication"),
            "{refusal}"
        );
        assert_eq!(received(), 0);

        // A validator on its own session cannot send under another name.
        let (mut stream, mut channel, _) = open_session(&net, 2, 1);
        let sealed = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &payment).as_bytes(),
                LIMIT_BYTES,
            )
            .expect("seal");
        let answer = exchange(&mut stream, &sealed).expect("a sealed refusal");
        let refusal = channel.open(&answer, LIMIT_BYTES).expect("open");
        assert!(
            refusal.contains("validator loop tx share sender is not the session peer"),
            "{refusal}"
        );
        assert_eq!(received(), 0);

        // A session opened while validator-0 was a validator. It is then
        // removed from the set; the next copy on its session is refused.
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        let store = NodeStore::new(&receiver);
        let mut governance = store.read_governance().expect("governance");
        governance
            .validator_changes
            .push(postfiat_types::validator_profile::ValidatorChange {
                nonce: governance.validator_changes.len() as u64 + 1,
                first_effective: 1,
                previous_roster: "00".repeat(48),
                change: postfiat_types::validator_profile::Change::Remove {
                    validator_id: "validator-0".into(),
                },
                replacement_proof: None,
                fallback_approval: None,
                governance: vec![],
            });
        store
            .write_governance(&governance)
            .expect("write governance");
        let sealed = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &payment).as_bytes(),
                LIMIT_BYTES,
            )
            .expect("seal");
        // Either the receiver refuses on the session, before the handler,
        // or it closes the connection with no answer.
        if let Some(answer) = exchange(&mut stream, &sealed) {
            let refusal = channel.open(&answer, LIMIT_BYTES).expect("open");
            assert!(
                refusal.contains("postfiat-transport-validator-serve-rejection-v1"),
                "{refusal}"
            );
            println!("copy from the removed validator refused: {refusal}");
        } else {
            println!("copy from the removed validator: connection closed");
        }
        thread::sleep(Duration::from_millis(500));
        assert_eq!(received(), 0);
        assert!(pending_ids(&receiver).is_empty());
    }

    /// Writes a validator change into a validator's governance journal,
    /// effective from block 1, as the session tests of the transport do.
    fn commit_change(data_dir: &Path, change: postfiat_types::validator_profile::Change) {
        let store = NodeStore::new(data_dir);
        let mut governance = store.read_governance().expect("governance");
        governance
            .validator_changes
            .push(postfiat_types::validator_profile::ValidatorChange {
                nonce: governance.validator_changes.len() as u64 + 1,
                first_effective: 1,
                previous_roster: "00".repeat(48),
                change,
                replacement_proof: None,
                fallback_approval: None,
                governance: vec![],
            });
        store
            .write_governance(&governance)
            .expect("write governance");
    }

    /// Sends one copy on an open session. `Ok` is the ack; `Err` is the
    /// sealed refusal, or `None` when the receiver closed the connection.
    fn copy_on(
        net: &ProfileNet,
        stream: &mut TcpStream,
        channel: &mut crate::transport_session::Session,
        payment: &(String, postfiat_types::SignedTransfer),
    ) -> Result<ValidatorLoopAck, Option<String>> {
        let limit = transport_frame_limit(&net.data_dirs[1]);
        let sealed = channel
            .seal(
                copy_envelope(net, "validator-0", 1, payment).as_bytes(),
                limit,
            )
            .expect("seal");
        let answer = exchange(stream, &sealed).ok_or(None)?;
        let opened = channel.open(&answer, limit).expect("open");
        serde_json::from_str::<ValidatorLoopAck>(&opened)
            .ok()
            .filter(|ack| ack.schema == VALIDATOR_LOOP_ACK_SCHEMA)
            .ok_or(Some(opened))
    }

    /// A validator is removed from the set by a change in the receiver's
    /// journal. The session it opened while it was a validator carried a
    /// copy before the change and cannot carry one after it.
    #[test]
    fn a_removed_validators_open_session_can_no_longer_deliver_a_copy() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-removed", 3);
        net.start(1, Some(settings_with(false)));
        let receiver = net.data_dirs[1].clone();
        let (before, after) = (net.payment(), net.payment());
        let received = || events_of(&receiver, "forward_received").len();
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        copy_on(&net, &mut stream, &mut channel, &before).expect("a validator's copy is taken");
        assert_eq!(received(), 1);

        commit_change(
            &receiver,
            postfiat_types::validator_profile::Change::Remove {
                validator_id: "validator-0".into(),
            },
        );
        let refused = copy_on(&net, &mut stream, &mut channel, &after)
            .expect_err("a removed validator's copy was taken");
        println!("copy on the removed validator's session: {refused:?}");
        if let Some(refusal) = &refused {
            assert!(
                refusal.contains("postfiat-transport-validator-serve-rejection-v1"),
                "{refusal}"
            );
        }
        // The session is closed as well: nothing more is read from it.
        assert_eq!(exchange(&mut stream, "anything"), None);
        // And it cannot open a new one.
        let mut opened = TcpStream::connect(net.address(1)).expect("connect");
        let hello = {
            let mut line = String::new();
            let _ = crate::transport_session::initiate(
                &net.data_dirs[0],
                &net.topology,
                "validator-0",
                "validator-1",
                crate::transport_session::HelloMode::V2,
                |hello| {
                    line = hello.to_string();
                    Err("captured".to_string())
                },
            );
            line
        };
        assert_eq!(exchange(&mut opened, &hello), None);
        thread::sleep(Duration::from_millis(500));
        assert_eq!(received(), 1);
        assert!(!pending_ids(&receiver).contains(&after.0));
    }

    /// A validator's registered vote key is replaced. The session it opened
    /// under the old key carried a copy before and cannot carry one after.
    #[test]
    fn a_session_opened_under_a_replaced_key_can_no_longer_deliver_a_copy() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-rekeyed", 3);
        net.start(1, Some(settings_with(false)));
        let receiver = net.data_dirs[1].clone();
        let (before, after) = (net.payment(), net.payment());
        let received = || events_of(&receiver, "forward_received").len();
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        copy_on(&net, &mut stream, &mut channel, &before).expect("the copy is taken");
        assert_eq!(received(), 1);

        let next =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .expect("key");
        commit_change(
            &receiver,
            postfiat_types::validator_profile::Change::Rotate {
                validator_id: "validator-0".into(),
                new_vote_key: bytes_to_hex(&next.public_key),
            },
        );
        let refused = copy_on(&net, &mut stream, &mut channel, &after)
            .expect_err("a copy on a session under the old key was taken");
        println!("copy on the session under the replaced key: {refused:?}");
        if let Some(refusal) = &refused {
            assert!(
                refusal.contains("peer link changed since session establishment"),
                "{refusal}"
            );
        }
        assert_eq!(exchange(&mut stream, "anything"), None);
        // A new hello signed with the old key, which is all the sender
        // holds, is refused: no session opens under the replaced key.
        let mut opened = TcpStream::connect(net.address(1)).expect("connect");
        let hello = {
            let mut line = String::new();
            let _ = crate::transport_session::initiate(
                &net.data_dirs[0],
                &net.topology,
                "validator-0",
                "validator-1",
                crate::transport_session::HelloMode::V2,
                |hello| {
                    line = hello.to_string();
                    Err("captured".to_string())
                },
            );
            line
        };
        assert!(
            hello.contains("postfiat-validator-session-mldsa-v2"),
            "{hello}"
        );
        assert_eq!(
            exchange(&mut opened, &hello),
            None,
            "a hello signed with the replaced key was answered"
        );
        thread::sleep(Duration::from_millis(500));
        assert_eq!(received(), 1);
        assert!(!pending_ids(&receiver).contains(&after.0));
    }

    /// Frames of a session are taken in the order they were sealed. The
    /// second frame sent first does not open, and the receiver closes the
    /// connection.
    #[test]
    fn an_out_of_order_session_frame_is_refused() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-order", 2);
        net.start(1, Some(settings_with(false)));
        let receiver = net.data_dirs[1].clone();
        let (first, second) = (net.payment(), net.payment());
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        let limit = transport_frame_limit(&receiver);
        let sealed_first = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &first).as_bytes(),
                limit,
            )
            .expect("seal");
        let sealed_second = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &second).as_bytes(),
                limit,
            )
            .expect("seal");
        assert_eq!(
            exchange(&mut stream, &sealed_second),
            None,
            "the receiver answered a frame sent ahead of its turn"
        );
        // The connection is closed: the first frame cannot follow either.
        assert_eq!(exchange(&mut stream, &sealed_first), None);
        thread::sleep(Duration::from_millis(500));
        assert!(events_of(&receiver, "forward_received").is_empty());
        assert!(pending_ids(&receiver).is_empty());
    }

    /// A session set up with a v1 hello cannot carry a copy, even to a
    /// validator that accepts copies. A validator with every setting unset
    /// takes no copy on any session. Both close the connection with no
    /// answer, as the program before the settings does.
    #[test]
    fn a_v1_session_or_a_validator_without_the_setting_takes_no_copy() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-v1", 3);
        net.start(1, Some(settings_with(false)));
        net.start(2, Some(settings_unset()));
        let payment = net.payment();
        let limit = transport_frame_limit(&net.data_dirs[1]);

        // v1 session to the validator that accepts copies.
        let (mut stream, mut channel, hello) =
            open_session_as(&net, 0, 1, crate::transport_session::HelloMode::V1);
        assert!(
            hello.contains("postfiat-validator-session-mlkem1024-v1"),
            "{hello}"
        );
        let sealed = channel
            .seal(
                copy_envelope(&net, "validator-0", 1, &payment).as_bytes(),
                limit,
            )
            .expect("seal");
        assert_eq!(
            exchange(&mut stream, &sealed),
            None,
            "a copy on a v1 session was answered"
        );
        // The same copy on a v2 session to the same validator is taken, so
        // it was the hello that made the difference.
        let (mut stream, mut channel, _) = open_session(&net, 0, 1);
        copy_on(&net, &mut stream, &mut channel, &payment).expect("taken on a v2 session");

        // v2 session to the validator with nothing set.
        let (mut stream, mut channel, _) = open_session(&net, 0, 2);
        let sealed = channel
            .seal(
                copy_envelope(&net, "validator-0", 2, &payment).as_bytes(),
                limit,
            )
            .expect("seal");
        assert_eq!(
            exchange(&mut stream, &sealed),
            None,
            "a validator with the setting unset answered a session copy"
        );
        thread::sleep(Duration::from_millis(500));
        assert_eq!(events_of(&net.data_dirs[1], "forward_received").len(), 1);
        assert!(events_of(&net.data_dirs[2], "forward_received").is_empty());
        assert!(pending_ids(&net.data_dirs[2]).is_empty());
    }

    /// The largest copy the signed path takes is the largest the session
    /// path takes, and one byte more is refused on both. The size is found
    /// by trying, not computed, so the test does not repeat the code's own
    /// arithmetic.
    #[test]
    #[ignore = "about two dozen link signatures over megabytes; run alone"]
    fn the_largest_copy_on_the_signed_path_is_the_largest_on_a_session() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-session-size", 2);
        net.start(1, Some(settings_with(false)));
        let limit = transport_frame_limit(&net.data_dirs[1]);
        // A body of exactly `len` bytes: an empty copy and spaces.
        let envelope = |len: usize, signed: bool| -> Option<String> {
            let mut body = r#"{"entries":{"pending":[]}}"#.to_string();
            body.push_str(&" ".repeat(len.checked_sub(body.len())?));
            let frame = frame_message(
                &network_domain_from_topology(&net.topology),
                "validator-0".to_string(),
                Some("validator-1".to_string()),
                VALIDATOR_LOOP_TX_SHARE_TOPIC,
                body.as_bytes(),
            )
            .ok()?;
            let auth = signed.then(|| {
                sign_transport_envelope_auth(
                    &net.data_dirs[0],
                    &net.topology,
                    "validator-0",
                    &frame,
                )
                .expect("sign")
            });
            serde_json::to_string(&ValidatorLoopEnvelope {
                schema: VALIDATOR_LOOP_TX_SHARE_SCHEMA.to_string(),
                topology_id: net.topology.topology_id.clone(),
                frame,
                auth,
                body_json: body,
            })
            .ok()
        };
        let is_ack = |line: &str| {
            serde_json::from_str::<ValidatorLoopAck>(line)
                .is_ok_and(|ack| ack.schema == VALIDATOR_LOOP_ACK_SCHEMA)
        };
        let signed_takes = |len: usize| {
            let Some(line) = envelope(len, true) else {
                return false;
            };
            let mut stream = TcpStream::connect(net.address(1)).expect("connect");
            exchange(&mut stream, &line).is_some_and(|answer| is_ack(&answer))
        };
        let session_takes = |len: usize| {
            let Some(line) = envelope(len, false) else {
                return false;
            };
            let (mut stream, mut channel, _) = open_session(&net, 0, 1);
            let Ok(sealed) = channel.seal(line.as_bytes(), limit) else {
                return false;
            };
            exchange(&mut stream, &sealed)
                .and_then(|answer| channel.open(&answer, limit).ok())
                .is_some_and(|answer| is_ack(&answer))
        };
        let (mut taken, mut refused) = (26usize, limit as usize + 1);
        assert!(signed_takes(taken), "the smallest copy is taken");
        assert!(
            !signed_takes(refused),
            "a copy above the frame limit was taken"
        );
        while refused - taken > 1 {
            let middle = taken + (refused - taken) / 2;
            if signed_takes(middle) {
                taken = middle;
            } else {
                refused = middle;
            }
        }
        println!(
            "largest body the signed path takes: {taken} bytes (frame limit {limit}, \
             signature object {} bytes)",
            send_path::signed_copy_auth_len("validator-0")
        );
        assert!(
            session_takes(taken),
            "the session path refused {taken} bytes"
        );
        assert!(
            !session_takes(taken + 1),
            "the session path took {} bytes, one more than the signed path",
            taken + 1
        );
        assert!(session_takes(26));
    }

    /// Sessions for copies have places of their own in the session pool and
    /// leave the 128 places of rounds and relays as they were.
    #[test]
    fn copy_sessions_do_not_take_pool_places_from_rounds() {
        use crate::transport_runtime::{session_pool_has_room, SHARE_SESSION_POOL_LIMIT};
        assert_eq!(SHARE_SESSION_POOL_LIMIT, 64);
        // Copies: their own limit, whatever else is kept.
        assert!(session_pool_has_room(true, 0, 0));
        assert!(session_pool_has_room(true, 63, 63 + 128));
        assert!(!session_pool_has_room(true, 64, 64));
        // Rounds and relays: 128 places, however many copy sessions exist.
        assert!(session_pool_has_room(false, 0, 127));
        assert!(!session_pool_has_room(false, 0, 128));
        assert!(session_pool_has_room(false, 64, 64 + 127));
        assert!(!session_pool_has_room(false, 64, 64 + 128));
    }

    /// The setting does not start with a v1 hello, or on a chain with no
    /// registered validator profiles.
    #[test]
    fn the_session_setting_needs_a_v2_hello_and_registered_profiles() {
        use crate::transport_session::{HelloMode, TEST_HELLO_MODE};
        let net = ProfileNet::create("share-session-start", 2);
        let check = || {
            crate::transport_runtime::check_tx_share_session_fits_chain(
                "POSTFIAT_VALIDATOR_TX_SHARE=session",
                &net.data_dirs[0],
                &net.topology,
                "validator-0",
            )
        };
        TEST_HELLO_MODE.with(|mode| mode.set(Some(HelloMode::V1)));
        let error = check().expect_err("v1 hello");
        assert!(
            error.contains("POSTFIAT_VALIDATOR_TX_SHARE=session")
                && error.contains(crate::transport_session::HELLO_ENV),
            "{error}"
        );
        // The loop itself refuses to start, and so stops the node.
        let stop = Arc::new(AtomicBool::new(false));
        let config = net.config(0, 20_000);
        let refused = thread::spawn(move || {
            TEST_HELLO_MODE.with(|mode| mode.set(Some(HelloMode::V1)));
            send_path::TEST_SETTINGS.with(|resolved| resolved.set(Some(settings_with(true))));
            run_validator_loop(config, &stop)
        })
        .join()
        .expect("loop thread");
        assert!(
            refused.is_err_and(|error| error.contains("POSTFIAT_VALIDATOR_TX_SHARE=session")),
            "the loop started with a v1 hello"
        );
        for mode in [HelloMode::V2, HelloMode::V2Only] {
            TEST_HELLO_MODE.with(|hello| hello.set(Some(mode)));
            check().expect("v2 hello on a profile chain");
        }
        // A chain without validator profiles: no session can open.
        let legacy = fresh_temp_dir("share-session-legacy");
        postfiat_node::init_consensus_v2(InitConsensusV2Options {
            data_dir: legacy.clone(),
            chain_id: "local-share-legacy".into(),
            node_id: "validator-0".into(),
            validator_count: 1,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("legacy chain");
        let status = status(NodeOptions {
            data_dir: legacy.clone(),
        })
        .expect("status");
        let topology = NetworkTopology {
            chain_id: status.chain_id,
            genesis_hash: status.genesis_hash,
            protocol_version: status.protocol_version,
            ..net.topology.clone()
        };
        let error = crate::transport_runtime::check_tx_share_session_fits_chain(
            "POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session",
            &legacy,
            &topology,
            "validator-0",
        )
        .expect_err("legacy chain");
        assert!(error.contains("cannot be used on this chain"), "{error}");
        let _ = std::fs::remove_dir_all(legacy);
    }

    /// Old and new validators in one network. Two send copies on sessions,
    /// one is accept-only (it takes session copies and sends signed ones),
    /// and one has every setting unset, as the program before this change. A payment given to each kind reaches a
    /// block on all four.
    #[test]
    #[ignore = "validator network; run alone"]
    fn payments_reach_a_block_with_old_and_new_validators_in_one_network() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-mixed", 4);
        // Validators 0 and 1 send on sessions. Validator 2 has the accept
        // setting alone. Validator 3 has nothing set, as an old program.
        for index in 0..3 {
            net.start(index, Some(settings_with(index < 2)));
        }
        net.start(3, Some(settings_unset()));
        // One payment at a time, each given to a validator that is not the
        // proposer of the next block, so a copy has to travel.
        for entry in [0, 3, 2, 1] {
            let height = NodeStore::new(&net.data_dirs[0])
                .read_chain_tip()
                .map(|tip| tip.height)
                .unwrap_or(0)
                + 1;
            let leader =
                postfiat_ordering_fast::leader_for_view(&net.validator_ids, height, 0).unwrap();
            let entry = if ProfileNet::id(entry) == leader {
                (entry + 1) % 4
            } else {
                entry
            };
            let (tx_id, signed) = net.payment();
            net.admit(entry, &signed);
            assert!(
                wait_until(Duration::from_secs(240), || {
                    (0..4).all(|index| net.final_height(index, &tx_id).is_some())
                }),
                "the payment given to validator-{entry} reached a block everywhere"
            );
            println!(
                "payment given to validator-{entry} final at height {:?}",
                net.final_height(0, &tx_id)
            );
        }
        // Validators on the setting signed only for the old peer, one copy
        // at a time; the other two signed their copies as today.
        for index in 0..2 {
            let dir = &net.data_dirs[index];
            let paths = events_of(dir, send_path::SEND_TIMINGS_EVENT)
                .into_iter()
                .map(|event| {
                    (
                        event["to"].as_str().unwrap_or_default().to_string(),
                        event["path"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect::<Vec<_>>();
            assert!(
                paths.iter().all(|(to, path)| path == "session"
                    || (path == "signed_fallback" && to == "validator-3")),
                "validator-{index}: {paths:?}"
            );
            // Every link-key signature of this validator belongs to a
            // fallback copy for the old peer. The count is read once the
            // sends in flight have written their event.
            let fallbacks = || {
                events_of(dir, send_path::SEND_TIMINGS_EVENT)
                    .iter()
                    .filter(|event| event["path"] == "signed_fallback")
                    .count()
            };
            assert!(
                wait_until(Duration::from_secs(60), || {
                    send_path::share_signatures(dir) == fallbacks()
                }),
                "validator-{index}: {} signatures, {} fallback copies",
                send_path::share_signatures(dir),
                fallbacks()
            );
            assert!(
                fallbacks() >= 1,
                "validator-{index} never reached the old peer"
            );
            let judged = events_of(dir, "tx_share_session_unsupported");
            assert!(
                judged.iter().all(|event| event["to"] == "validator-3"),
                "{judged:?}"
            );
        }
        assert!(send_path::FALLBACK_PEAK.load(Ordering::SeqCst) <= 1);
        for index in 2..4 {
            assert!(
                events_of(&net.data_dirs[index], send_path::SEND_TIMINGS_EVENT)
                    .iter()
                    .all(|event| event["path"] == "signed"),
                "validator-{index} sends as today"
            );
        }
        let tips = (0..4)
            .map(|index| {
                NodeStore::new(&net.data_dirs[index])
                    .read_chain_tip()
                    .map(|tip| (tip.height, tip.block_hash))
                    .expect("tip")
            })
            .collect::<Vec<_>>();
        println!("tips: {tips:?}");
    }

    #[test]
    #[ignore = "validator network; run alone"]
    fn payments_reach_a_block_with_every_validator_on_session_copies() {
        if !in_v2_child() {
            return;
        }
        let mut net = ProfileNet::create("share-all-session", 4);
        for index in 0..4 {
            net.start(index, Some(settings_with(true)));
        }
        let (tx_id, signed) = net.payment();
        let leader = postfiat_ordering_fast::leader_for_view(&net.validator_ids, 1, 0).unwrap();
        let entry = (0..4)
            .find(|index| ProfileNet::id(*index) != leader)
            .unwrap();
        net.admit(entry, &signed);
        assert!(
            wait_until(Duration::from_secs(180), || {
                (0..4).all(|index| net.final_height(index, &tx_id).is_some())
            }),
            "the payment reached a block on every validator"
        );
        for index in 0..4 {
            assert_eq!(
                send_path::share_signatures(&net.data_dirs[index]),
                0,
                "validator-{index} signed a payment copy with its link key"
            );
        }
    }
}
