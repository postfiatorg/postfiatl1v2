// Decision 1 of 30 November 2026 on a six-validator consensus v2 chain run in
// this process: one validator off does not stop the chain, a returning
// validator pulls what it missed and votes again, and a delivery set aside as
// bad stops blocking proposals once a quorum holds its block.
#[cfg(test)]
mod quorum_delivery_six_validator_tests {
    use super::*;
    use std::io;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    const VALIDATORS: usize = 6;
    /// Rounds run one at a time; the fleets share the process-wide stream pool.
    static QUORUM_DELIVERY_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct Service {
        shutdown: Arc<AtomicBool>,
        handle: std::thread::JoinHandle<Result<TransportValidatorServeReport, String>>,
    }

    type Frames = Arc<Mutex<std::collections::BTreeMap<(u64,bool),String>>>;

    struct Fleet {
        frames: Frames,
        payment_amount: u64,
        root: PathBuf,
        data_dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        validator_ids: Vec<String>,
        ports: Vec<u16>,
        /// A validator's reserved port while its service is not running.
        reserved: Vec<Option<TcpListener>>,
        /// A bound non-listening socket held while a validator is switched off
        /// so connections are refused while no parallel test can steal the port.
        held_off: Vec<Option<socket2::Socket>>,
        services: Vec<Option<Service>>,
        /// Where a validator's service listens when a proxy holds its port.
        upstream: Vec<Option<TcpListener>>,
    }

    /// The transactional-store initialisation `init_with_genesis` does, for a
    /// replica made by snapshot import (taken from the independent review).
    fn initialize_transactional_store(data_dir: &Path) {
        let store = postfiat_storage::NodeStore::new(data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let tip = store.read_chain_tip().expect("tip");
        let commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
            &genesis.chain_id,
            &postfiat_execution::genesis_hash(&genesis),
            genesis.protocol_version,
        )
        .expect("commitment");
        let ledger = store.read_ledger().expect("ledger");
        let governance = store.read_governance().expect("governance");
        let shielded = store.read_shielded().expect("shielded");
        let bridge = store.read_bridge().expect("bridge");
        let node_state = store.read_node_state().expect("node state");
        let registry_bytes =
            std::fs::read(data_dir.join(VALIDATOR_REGISTRY_FILE)).expect("registry");
        let registry: serde_json::Value =
            serde_json::from_slice(&registry_bytes).expect("registry json");
        let additional = [postfiat_storage::transactional::NamedStateValue {
            domain: "validator_registry".to_owned(),
            canonical_bytes: serde_json::to_vec(&registry).expect("registry bytes"),
        }];
        let transactional = store.transactional_store().expect("open store");
        transactional
            .initialize_with_activation(
                &tip,
                &commitment,
                postfiat_storage::CurrentStateUpdate {
                    ledger: Some(&ledger),
                    governance: Some(&governance),
                    shielded: Some(&shielded),
                    bridge: Some(&bridge),
                    node_state: Some(&node_state),
                    additional: &additional,
                },
                genesis.ordered_history_v2_activation_height,
            )
            .expect("initialize transactional store");
        transactional
            .verify_and_mark_full_integrity()
            .expect("verify transactional store");
    }

    fn prewarmed() -> TransportShieldedVerifierPrewarmReport {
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

    fn reserve_ports() -> (u16, Vec<TcpListener>) {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .subsec_nanos() as u16;
        for offset in 0..512u16 {
            // Stay below Linux's default ephemeral range (32768..60999) so
            // unrelated sockets do not claim a validator's port while it is off.
            let base = 20_000u16 + (seed.wrapping_add(offset.wrapping_mul(16)) % 10_000);
            let listeners = (0..VALIDATORS)
                .map(|index| TcpListener::bind(("127.0.0.1", base + index as u16 * 2)))
                .collect::<io::Result<Vec<_>>>();
            if let Ok(listeners) = listeners {
                return (base, listeners);
            }
        }
        panic!("could not reserve local transport ports");
    }

    fn bind_validator_listener(port: u16, send_buffer_size: Option<usize>) -> TcpListener {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let bind_result = (|| -> io::Result<TcpListener> {
                let socket =
                    socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)?;
                socket.set_reuse_address(true)?;
                if let Some(size) = send_buffer_size {
                    socket.set_send_buffer_size(size)?;
                }
                socket.bind(&addr.into())?;
                socket.listen(128)?;
                Ok(socket.into())
            })();
            match bind_result {
                Ok(listener) => return listener,
                Err(error)
                    if error.kind() == io::ErrorKind::AddrInUse && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("bind the validator's port {port} again: {error}"),
            }
        }
    }

    fn reserve_refusing_port(port: u16) -> socket2::Socket {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let bind_result = (|| -> io::Result<socket2::Socket> {
                let socket =
                    socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)?;
                socket.set_reuse_address(true)?;
                socket.bind(&addr.into())?;
                // Clear SO_REUSEADDR after binding so another SO_REUSEADDR
                // TcpListener::bind on Linux cannot steal this port while off.
                socket.set_reuse_address(false)?;
                Ok(socket)
            })();
            match bind_result {
                Ok(socket) => return socket,
                Err(error)
                    if error.kind() == io::ErrorKind::AddrInUse && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("hold switched-off port {port}: {error}"),
            }
        }
    }

    impl Fleet {
        fn new(tag: &str) -> Self {
            Self::with_storage(tag, None)
        }

        /// `storage_activation_height: Some(1)` puts every validator on the
        /// transactional (redb) store, as devnet-2 runs.
        fn with_storage(tag: &str, storage_activation_height: Option<u64>) -> Self {
            let chain_id = format!("postfiat-{tag}-test");
            let root = std::env::temp_dir().join(format!(
                "postfiat-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            let data_dirs = (0..VALIDATORS)
                .map(|index| {
                    let data_dir = root.join(format!("validator-{index}"));
                    init_consensus_v2(InitConsensusV2Options {
                        data_dir: data_dir.clone(),
                        chain_id: chain_id.clone(),
                        node_id: format!("validator-{index}"),
                        validator_count: VALIDATORS as u32,
                        activation_height: 1,
                        storage_activation_height,
                    })
                    .expect("init validator");
                    data_dir
                })
                .collect::<Vec<_>>();
            std::fs::copy(
                data_dirs[0].join("faucet_key.json"),
                root.join("faucet_key.json"),
            )
            .expect("keep the faucet key");
            let shared_keys: ValidatorKeyFile = serde_json::from_slice(
                &std::fs::read(data_dirs[0].join(VALIDATOR_KEYS_FILE)).expect("read keys"),
            )
            .expect("parse keys");
            let bootstrap_snapshot = root.join("bootstrap-snapshot");
            export_snapshot(SnapshotExportOptions {
                data_dir: data_dirs[0].clone(),
                snapshot_dir: bootstrap_snapshot.clone(),
            })
            .expect("export common state");
            for (index, data_dir) in data_dirs.iter().enumerate().skip(1) {
                std::fs::remove_dir_all(data_dir).expect("clear initialized replica");
                import_snapshot(SnapshotImportOptions {
                    data_dir: data_dir.clone(),
                    snapshot_dir: bootstrap_snapshot.clone(),
                    node_id: Some(format!("validator-{index}")),
                })
                .expect("import common state");
                if storage_activation_height.is_some() {
                    initialize_transactional_store(data_dir);
                }
            }
            for (index, data_dir) in data_dirs.iter().enumerate() {
                let record = shared_keys
                    .validators
                    .iter()
                    .find(|record| record.node_id == format!("validator-{index}"))
                    .expect("local validator key")
                    .clone();
                let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
                std::fs::write(
                    &key_path,
                    serde_json::to_vec_pretty(&ValidatorKeyFile {
                        validators: vec![record],
                    })
                    .expect("serialize isolated key"),
                )
                .expect("write isolated key");
                #[cfg(unix)]
                std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
                    .expect("protect isolated key");
            }
            let topology_file = root.join("topology.json");
            let (base_port, listeners) = reserve_ports();
            write_consensus_v2_topology(TopologyConsensusV2Options {
                chain_id,
                validators: VALIDATORS as u32,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); VALIDATORS]),
                output_file: topology_file.clone(),
                activation_height: 1,
                storage_activation_height,
            })
            .expect("write topology");
            let topology = read_topology_file(&topology_file).expect("read topology");
            let ports = (0..VALIDATORS)
                .map(|index| {
                    topology
                        .peer(&format!("validator-{index}"))
                        .expect("peer")
                        .p2p_port
                })
                .collect::<Vec<_>>();
            let (_, validators) = live_consensus_v2_context(&data_dirs[0]).expect("context");
            let validator_ids = validators.validator_ids();
            assert_eq!(
                validator_ids,
                (0..VALIDATORS)
                    .map(|index| format!("validator-{index}"))
                    .collect::<Vec<_>>()
            );
            let mut fleet = Self {
                frames: Default::default(),
                payment_amount: 1_000_000,
                root,
                data_dirs,
                topology_file,
                validator_ids,
                ports,
                reserved: listeners.into_iter().map(Some).collect(),
                held_off: (0..VALIDATORS).map(|_| None).collect(),
                services: (0..VALIDATORS).map(|_| None).collect(),
                upstream: (0..VALIDATORS).map(|_| None).collect(),
            };
            for index in 0..VALIDATORS {
                fleet.start(index);
            }
            fleet
        }

        /// Starts validator `index`'s transport service, on its topology port
        /// or, when a proxy holds that port, on the proxy's upstream port.
        fn start(&mut self, index: usize) {
            self.start_with(index, false, 100_000);
        }

        /// `catch_up_on_start` as `transport-validator-serve` passes it;
        /// `max_connections` is the service's lifetime connection budget.
        fn start_with(&mut self, index: usize, catch_up_on_start: bool, max_connections: usize) {
            self.start_with_send_buffer(index, catch_up_on_start, max_connections, None);
        }

        fn start_with_send_buffer(
            &mut self,
            index: usize,
            catch_up_on_start: bool,
            max_connections: usize,
            send_buffer_size: Option<usize>,
        ) {
            assert!(
                self.services[index].is_none(),
                "validator-{index} already runs"
            );
            drop(self.held_off[index].take());
            let listener = match self.upstream[index].as_ref() {
                Some(upstream) => upstream.try_clone().expect("clone upstream listener"),
                None => {
                    let reserved = self.reserved[index].take();
                    if send_buffer_size.is_none() {
                        match reserved {
                            Some(listener) => listener,
                            None => bind_validator_listener(self.ports[index], None),
                        }
                    } else {
                        drop(reserved);
                        bind_validator_listener(self.ports[index], send_buffer_size)
                    }
                }
            };
            let shutdown = Arc::new(AtomicBool::new(false));
            let thread_shutdown = Arc::clone(&shutdown);
            let data_dir = self.data_dirs[index].clone();
            let topology_file = self.topology_file.clone();
            let handle = std::thread::spawn(move || {
                crate::transport_runtime::transport_validator_serve_inner(
                    data_dir.clone(),
                    topology_file,
                    data_dir.join(VALIDATOR_KEYS_FILE),
                    data_dir.join("quorum-delivery-transport-votes"),
                    Some("127.0.0.1".to_string()),
                    max_connections,
                    60_000,
                    None,
                    true,
                    Some(prewarmed()),
                    catch_up_on_start,
                    &mut Some(listener),
                    &thread_shutdown,
                )
            });
            self.services[index] = Some(Service { shutdown, handle });
        }

        /// Switches validator `index` off: its service stops and its port
        /// refuses connections, as after a SIGKILL.
        fn switch_off(&mut self, index: usize) {
            let service = self.services[index].take().expect("validator runs");
            service.shutdown.store(true, Ordering::Release);
            let _ = service.handle.join().expect("validator service thread");
            drop(self.reserved[index].take());
            self.held_off[index] = Some(reserve_refusing_port(self.ports[index]));
            crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
                &self.topology_file,
            )
            .expect("close pooled streams");
            assert!(
                TcpStream::connect(("127.0.0.1", self.ports[index])).is_err(),
                "validator-{index}'s port still accepts connections"
            );
        }

        /// The service thread is still serving (it has not used up its
        /// connection budget and exited).
        fn serving(&self, index: usize) -> bool {
            self.services[index]
                .as_ref()
                .is_some_and(|service| !service.handle.is_finished())
        }

        /// Puts validator `index` behind a line proxy on its topology port.
        /// Returns the switches that make the proxy drop certified block
        /// deliveries and vote requests.
        fn put_behind_proxy(&mut self, index: usize) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
            self.switch_off(index);
            drop(self.held_off[index].take());
            let proxy_listener = bind_validator_listener(self.ports[index], None);
            let upstream = TcpListener::bind(("127.0.0.1", 0)).expect("upstream port");
            let upstream_addr = upstream.local_addr().expect("upstream address");
            self.upstream[index] = Some(upstream);
            let drop_deliveries = Arc::new(AtomicBool::new(false));
            let drop_votes = Arc::new(AtomicBool::new(false));
            spawn_dropping_proxy(
                proxy_listener,
                upstream_addr,
                Arc::clone(&drop_deliveries),
                Arc::clone(&drop_votes),
                Arc::clone(&self.frames),
            );
            self.start(index);
            (drop_deliveries, drop_votes)
        }

        fn live(&self) -> Vec<usize> {
            (0..VALIDATORS)
                .filter(|index| self.services[*index].is_some())
                .collect()
        }

        fn status(&self, index: usize) -> StatusReport {
            status(NodeOptions {
                data_dir: self.data_dirs[index].clone(),
            })
            .expect("validator status")
        }

        fn height(&self, index: usize) -> u64 {
            postfiat_storage::NodeStore::new(&self.data_dirs[index])
                .read_chain_tip()
                .map(|tip| tip.height)
                .unwrap_or(0)
        }

        fn wait_for_height(&self, validators: &[usize], height: u64, limit: Duration) {
            let start = Instant::now();
            while validators.iter().any(|index| self.height(*index) < height) {
                assert!(
                    start.elapsed() < limit,
                    "validators {validators:?} did not reach height {height}: {:?}",
                    validators
                        .iter()
                        .map(|index| (index, self.height(*index)))
                        .collect::<Vec<_>>()
                );
                std::thread::sleep(Duration::from_millis(25));
            }
        }

        fn leader(&self, height: u64, view: u64) -> usize {
            let leader = postfiat_ordering_fast::leader_for_view(&self.validator_ids, height, view)
                .expect("leader");
            self.validator_ids
                .iter()
                .position(|validator| validator == &leader)
                .expect("leader index")
        }

        /// A timeout certificate for `height` at `view`, signed by the live
        /// validators and assembled by the next view's leader, as the wallet
        /// proxy's view recovery does.
        fn timeout_certificate(&self, height: u64, view: u64) -> PathBuf {
            let dir = self.root.join(format!("h{height}-v{view}-timeouts"));
            std::fs::create_dir_all(&dir).expect("timeout vote directory");
            let vote_files = self
                .live()
                .into_iter()
                .map(|index| {
                    let vote_file = dir.join(format!("validator-{index}.timeout.json"));
                    create_block_timeout_vote(BlockTimeoutVoteOptions {
                        data_dir: self.data_dirs[index].clone(),
                        verify_block_log: false,
                        key_file: self.data_dirs[index].join(VALIDATOR_KEYS_FILE),
                        validator_id: Some(format!("validator-{index}")),
                        block_height: height,
                        view,
                        high_qc_id: RPC_FINALITY_TIMEOUT_HIGH_QC_COMPAT.to_string(),
                        vote_file: vote_file.clone(),
                    })
                    .expect("timeout vote");
                    vote_file
                })
                .collect::<Vec<_>>();
            let certificate_file = dir.join("timeout-certificate.json");
            aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
                data_dir: self.data_dirs[self.leader(height, view + 1)].clone(),
                verify_block_log: false,
                block_height: height,
                view,
                vote_files,
                certificate_file: certificate_file.clone(),
            })
            .expect("timeout certificate");
            certificate_file
        }

        fn round_options(
            &self,
            runner: usize,
            height: u64,
            view: u64,
            timeout_certificate_file: Option<PathBuf>,
            all_votes: bool,
        ) -> TransportPeerCertifiedBatchRoundOptions {
            let data_dir = self.data_dirs[runner].clone();
            let artifact_dir = self.root.join(format!("h{height}-v{view}-r{runner}"));
            let batch_file = artifact_dir.with_extension("batch.json");
            create_transfer_batch(BatchTransferOptions {
                data_dir: data_dir.clone(),
                key_file: Some(self.root.join("faucet_key.json")),
                to: format!("pf{}", "d".repeat(40)),
                amount: self.payment_amount,
                batch_file: batch_file.clone(),
            })
            .expect("create transfer batch");
            TransportPeerCertifiedBatchRoundOptions {
                data_dir: data_dir.clone(),
                topology_file: self.topology_file.clone(),
                batch_kind: Some("transparent".to_string()),
                batch_file,
                key_file: data_dir.join(VALIDATOR_KEYS_FILE),
                proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
                require_local_proposer: self.leader(height, view) == runner,
                require_signed_proposal: true,
                allow_peer_failures: false,
                // As the live RPC finality path: --finality-quorum-early-full-propagation.
                quorum_early_full_propagation: !all_votes,
                artifact_dir,
                block_height: Some(height),
                view: Some(view),
                timeout_certificate_file,
                // Generous for a debug build of six validators on one loaded host.
                timeout_ms: 60_000,
                send_retries: 1,
                retry_backoff_ms: 50,
                vote_phase_deadline_ms: 60_000,
                local_apply_before_certified_send: true,
                defer_certified_sends: true,
                commit_processed_dir: None,
                required_parent: None,
            }
        }

        /// Finalises `height` on the live validators. When the view-0 leader
        /// is off, the live validators time it out and the next live leader
        /// proposes at view 1, as on devnet-2. Returns the proposer and view.
        fn finalise(
            &self,
            height: u64,
        ) -> (
            usize,
            u64,
            Result<TransportPeerCertifiedBatchRoundReport, String>,
        ) {
            let live = self.live();
            self.wait_for_height(&live, height - 1, Duration::from_secs(120));
            let mut view = 0;
            let mut timeout_certificate = None;
            while !live.contains(&self.leader(height, view)) {
                timeout_certificate = Some(self.timeout_certificate(height, view));
                view += 1;
            }
            let proposer = self.leader(height, view);
            let options = self.round_options(proposer, height, view, timeout_certificate, false);
            (
                proposer,
                view,
                transport_peer_certified_batch_round(options),
            )
        }

        /// Heights of the active delivery jobs `index` still owes `target`.
        fn owed_heights_to(&self, index: usize, target: &str) -> Vec<u64> {
            let outbox = self.data_dirs[index].join(CERTIFIED_SEND_OUTBOX_DIR);
            let Ok(entries) = std::fs::read_dir(outbox) else {
                return Vec::new();
            };
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path().join("job.json"))
                .filter(|job_file| job_file.is_file())
                .filter_map(|job_file| read_durable_certified_send_job(&job_file).ok())
                .filter(|job| job.target == target && !job.completed)
                .map(|job| job.block_height)
                .collect()
        }

        fn pending_jobs_to(&self, index: usize, target: &str) -> usize {
            self.owed_heights_to(index, target).len()
        }

        fn assert_live_validators_agree(&self, height: u64) {
            let tips = self
                .live()
                .into_iter()
                .map(|index| {
                    let status = self.status(index);
                    (
                        status.block_height,
                        status.block_tip_hash,
                        status.state_root,
                    )
                })
                .collect::<Vec<_>>();
            assert!(
                tips.iter().all(|tip| tip == &tips[0]) && tips[0].0 == height,
                "{tips:?}"
            );
        }
    }

    impl Drop for Fleet {
        fn drop(&mut self) {
            for service in self.services.iter_mut().filter_map(Option::take) {
                service.shutdown.store(true, Ordering::Release);
                let _ = service.handle.join();
            }
            let _ = crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
                &self.topology_file,
            );
            if std::env::var_os("POSTFIAT_TEST_KEEP_STORES").is_none() {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }
    }

    fn assert_certified(
        height: u64,
        proposer: usize,
        view: u64,
        round: &Result<TransportPeerCertifiedBatchRoundReport, String>,
    ) {
        let report = round.as_ref().unwrap_or_else(|error| {
            panic!("height {height} (validator-{proposer}, view {view}): {error}")
        });
        assert_eq!(report.certification.block_height, height);
        assert!(
            report.local_apply_verified,
            "height {height} not applied locally: {} receipts, {} rejected",
            report.local_receipt_count, report.local_rejected_count
        );
        assert!(
            report.certification.vote_count >= 5,
            "height {height} below quorum"
        );
        eprintln!(
            "height {height}: proposer validator-{proposer} view {view} votes {} total_ms {:.0} (delivery gate {:.0}, votes {:.0}, certificate {:.0}, local apply {:.0}, finality {:.0})",
            report.certification.vote_count,
            report.timings.total_ms,
            report.timings.outbox_resume_ms,
            report.timings.vote_requests_ms,
            report.timings.certificate_ms,
            report.timings.local_apply_ms,
            report.timings.client_visible_finality_ms,
        );
    }

    /// (a) One of six validators switched off. Before decision 1 the second
    /// block from any proposer was refused ("certified delivery outbox still
    /// has 1 pending job(s); refusing a new proposal"), as in #357. Now the
    /// chain keeps finalising, including at the heights whose view-0 proposer
    /// is the switched-off validator (heights 3 and 9: view 1 after a timeout
    /// certificate), and the view-1 proposer also proposes the next height.
    #[test]
    fn one_validator_off_the_chain_keeps_finalising_across_its_turns() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-one-off");
        for height in 1..=2 {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
        }
        let off = 3;
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            2,
            Duration::from_secs(60),
        );
        fleet.switch_off(off);

        let last = 14;
        let mut view_changes = Vec::new();
        for height in 3..=last {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
            if view > 0 {
                view_changes.push(height);
            }
            // The proposer keeps owing the switched-off validator its blocks
            // and still proposes again.
            assert!(fleet.pending_jobs_to(proposer, "validator-3") >= 1);
        }
        assert_eq!(
            view_changes,
            vec![3, 9],
            "the switched-off validator's turns"
        );
        fleet.wait_for_height(&fleet.live(), last, Duration::from_secs(120));
        fleet.assert_live_validators_agree(last);
        assert_eq!(
            fleet.height(off),
            2,
            "the switched-off validator stays where it stopped"
        );
    }

    /// (b) The switched-off validator misses twice as many blocks as one
    /// outbox may hold (test bound: 12 jobs; the push window is 2 blocks).
    /// No proposer ever owes it more than the window, nothing hits the bound,
    /// and when it is switched back on it pulls the blocks it missed from its
    /// peers on start, then votes again: a round that needs all six votes
    /// certifies. Before it returns, every live service is restarted with a
    /// lifetime budget of 12 connections: the pull must not use them up (it
    /// reuses one connection per peer and spreads its windows over the peers).
    #[test]
    fn a_validator_back_after_a_long_absence_pulls_what_it_missed_and_votes_again() {
        long_absence_scenario("quorum-delivery-long-absence", None, 24);
    }

    /// (b) on the transactional (redb) store, as devnet-2 runs (from the
    /// independent review).
    #[test]
    fn on_the_redb_store_a_validator_back_after_a_long_absence_pulls_and_votes_again() {
        long_absence_scenario("quorum-delivery-long-absence-redb", Some(1), 24);
    }

    #[test]
    #[ignore = "six validators, 202 certified rounds at production delivery bounds"]
    fn returning_validator_pulls_all_200_blocks() {
        long_absence_scenario("delivery-200", Some(1), 200);
    }

    fn long_absence_scenario(tag: &str, storage_activation_height: Option<u64>, missed: u64) {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let push_lag = if missed >= 200 {
            CERTIFIED_SEND_MAX_PUSH_LAG_BLOCKS
        } else {
            2
        };
        // The smallest bound with room for a healthy round at six validators:
        // the previous round's five jobs wait for compaction while five new
        // ones are added.
        let outbox_bound = if missed >= 200 {
            CERTIFIED_SEND_OUTBOX_MAX_JOBS
        } else {
            12
        };
        let peer_connection_budget = if missed >= 200 { 100_000 } else { 12 };
        set_certified_delivery_bounds_for_test(Some(push_lag), Some(outbox_bound));
        let mut fleet = Fleet::with_storage(tag, storage_activation_height);
        if missed == 1000 {
            // Leave funds for fees and the final all-six-vote round.
            fleet.payment_amount = 500_000;
        }
        let off = 5;
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            1,
            Duration::from_secs(60),
        );
        if storage_activation_height.is_some() {
            for index in 0..VALIDATORS {
                assert!(
                    postfiat_storage::NodeStore::new(&fleet.data_dirs[index])
                        .transactional_storage_active()
                        .expect("storage mode"),
                    "validator-{index} is not on the transactional store"
                );
            }
            // The serving side's keyed archive read on redb.
            let answer = serve_transport_catch_up_read_for_review(
                &fleet.data_dirs[0],
                "certified_blocks",
                &serde_json::json!({ "from_height": 1, "limit": 1 }).to_string(),
            )
            .expect("certified blocks on redb");
            assert!(
                answer["blocks"][0]["archive"].is_object(),
                "block 1's archived batch is missing: {answer}"
            );
        }
        fleet.switch_off(off);

        let last = 1 + missed;
        let mut most_owed = 0;
        for height in 2..=last {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
            for index in fleet.live() {
                let owed = fleet.pending_jobs_to(index, "validator-5");
                most_owed = most_owed.max(owed);
                // The window, plus the block the round just made.
                assert!(
                    owed as u64 <= push_lag + 2,
                    "validator-{index} owes validator-5 {owed} blocks at height {height}"
                );
            }
        }
        eprintln!(
            "validator-5 missed {missed} blocks; the most any proposer owed it was {most_owed}"
        );
        // Nobody owes it the early blocks any more: it can only pull them.
        let oldest_owed = fleet
            .live()
            .into_iter()
            .flat_map(|index| fleet.owed_heights_to(index, "validator-5"))
            .min()
            .expect("the latest blocks are still owed");
        eprintln!("the oldest block any proposer still owes validator-5 is {oldest_owed}");
        assert!(
            oldest_owed > last - (VALIDATORS as u64 + push_lag + 2),
            "a block as old as {oldest_owed} is still owed"
        );
        assert_eq!(fleet.height(off), 1);

        // Every live service starts again with a small connection budget.
        for index in fleet.live() {
            fleet.switch_off(index);
            fleet.start_with(index, false, peer_connection_budget);
        }
        // Back on, pulling on start as `transport-validator-serve` does. No
        // round runs meanwhile, so nothing else could make it pull.
        let recovery_start = Instant::now();
        fleet.start_with(off, true, 100_000);
        fleet.wait_for_height(&[off], last, Duration::from_secs(300));
        if missed == 1000 {
            check_recovery_time(recovery_start, 110);
        }
        // The pass reports what it applied once its fetch returns.
        let expected = missed;
        let counted = Instant::now();
        while validator_catch_up_applied_blocks_for_test(&fleet.data_dirs[off]) < expected
            && counted.elapsed() < Duration::from_secs(60)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let pulled = validator_catch_up_applied_blocks_for_test(&fleet.data_dirs[off]);
        eprintln!("validator-5 pulled {pulled} of the {missed} blocks it missed");
        assert!(
            pulled >= expected,
            "validator-5 pulled only {pulled} blocks"
        );
        for index in 0..VALIDATORS {
            assert!(
                fleet.serving(index),
                "validator-{index}'s service exited (connection budget used up?)"
            );
        }
        let state = validator_catch_up_state(&fleet.data_dirs[off]);
        eprintln!("validator-5 catch-up state after the pull: {state:?}");
        assert_eq!(state.local_height, last);
        fleet.assert_live_validators_agree(last);

        for from in (2..=last).step_by(32) {
            let window = |seat| {
                postfiat_storage::NodeStore::new(&fleet.data_dirs[seat])
                    .read_blocks_window(Some(from), 32)
                    .expect("read caught-up history")
                    .into_iter()
                    .map(|b| (b.header.height, b.header.block_hash, b.header.state_root))
                    .collect::<Vec<_>>()
            };
            let blocks = window(off);
            assert_eq!(blocks.len() as u64, (last - from + 1).min(32));
            assert_eq!(blocks, window(0));
        }

        // It votes again: every vote is required in this round.
        let height = last + 1;
        let proposer = fleet.leader(height, 0);
        let options = fleet.round_options(proposer, height, 0, None, true);
        let report = transport_peer_certified_batch_round(options)
            .unwrap_or_else(|error| panic!("all-votes round at height {height}: {error}"));
        assert_eq!(report.certification.vote_count, VALIDATORS);
        assert!(report
            .vote_requests
            .iter()
            .any(|request| request.response.voter() == Some("validator-5")));
        for index in 0..VALIDATORS {
            assert!(fleet.serving(index), "validator-{index}'s service exited");
        }
        set_certified_delivery_bounds_for_test(None, None);
    }

    /// A line proxy in front of a validator. While `drop_deliveries` is set
    /// it drops certified block deliveries (the validator never acknowledges a
    /// pushed block); while `drop_votes` is set it drops vote requests (the
    /// validator is never asked to vote). Everything else is forwarded.
    fn spawn_dropping_proxy(
        listener: TcpListener,
        upstream: std::net::SocketAddr,
        drop_deliveries: Arc<AtomicBool>,
        drop_votes: Arc<AtomicBool>,
        frames: Frames,
    ) {
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { return };
                let drop_deliveries = Arc::clone(&drop_deliveries);
                let drop_votes = Arc::clone(&drop_votes);
                let frames = Arc::clone(&frames);
                std::thread::spawn(move || {
                    let mut client_writer = client.try_clone().expect("clone proxy client");
                    let mut client_reader = BufReader::new(client);
                    let Ok(upstream_stream) = TcpStream::connect(upstream) else {
                        return;
                    };
                    let mut upstream_writer = upstream_stream.try_clone().expect("clone upstream");
                    let mut upstream_reader = BufReader::new(upstream_stream);
                    loop {
                        let mut line = String::new();
                        if client_reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let schema = transport_envelope_schema(&line).unwrap_or_default();
                        if (schema == TRANSPORT_BATCH_SCHEMA
                            && drop_deliveries.load(Ordering::Acquire))
                            || (schema == TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA
                                && drop_votes.load(Ordering::Acquire))
                        {
                            let vote = schema == TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA;
                            let h = if vote {
                                parse_transport_block_vote_request(&line).unwrap().block_height
                            } else {
                                let block = parse_transport_batch_envelope(&line).unwrap();
                                serde_json::from_str::<serde_json::Value>(block.certificate_json.as_deref().unwrap())
                                    .unwrap()["block_height"].as_u64().unwrap()
                            };
                            frames.lock().unwrap().entry((h,vote)).or_insert(line);
                            return;
                        }
                        if upstream_writer.write_all(line.as_bytes()).is_err() {
                            return;
                        }
                        let mut response = String::new();
                        if upstream_reader.read_line(&mut response).unwrap_or(0) == 0 {
                            return;
                        }
                        if client_writer.write_all(response.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
    }

    /// (c) A delivery set aside as bad (quarantined) no longer blocks the next
    /// proposal once a quorum holds its block. Height 1 is certified while
    /// validator-T is off, so its delivery stays owed and is then quarantined.
    /// While validator-U votes but does not acknowledge, only 4 of 6 hold the
    /// block and the next proposal is refused. Once U acknowledges, 5 of 6
    /// hold it and the next round certifies with T's job still quarantined.
    /// Before decision 1 every one of these refused.
    #[test]
    fn a_quarantined_delivery_stops_blocking_once_a_quorum_holds_the_block() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-quarantine");
        let runner = fleet.leader(1, 0);
        // Neither is the proposer of height 2, which this node routes to.
        let quarantined_target = (runner + 3) % VALIDATORS;
        let silent_target = (runner + 4) % VALIDATORS;

        // U behind a proxy that drops deliveries but forwards votes.
        let (drop_deliveries, _) = fleet.put_behind_proxy(silent_target);
        drop_deliveries.store(true, Ordering::Release);
        fleet.switch_off(quarantined_target);

        let (proposer, view, round) = fleet.finalise(1);
        assert_eq!(proposer, runner);
        assert_certified(1, proposer, view, &round);
        let others = fleet
            .live()
            .into_iter()
            .filter(|index| *index != runner && *index != silent_target)
            .collect::<Vec<_>>();
        fleet.wait_for_height(&others, 1, Duration::from_secs(60));

        // Set T's owed delivery aside as bad, as a conflicting ack would.
        let runner_dir = fleet.data_dirs[runner].clone();
        let t_job = std::fs::read_dir(runner_dir.join(CERTIFIED_SEND_OUTBOX_DIR))
            .expect("outbox")
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("job.json"))
            .filter(|job_file| job_file.is_file())
            .find(|job_file| {
                read_durable_certified_send_job(job_file)
                    .is_ok_and(|job| job.target == format!("validator-{quarantined_target}"))
            })
            .expect("T's owed delivery");
        let t_job_id = read_durable_certified_send_job(&t_job)
            .expect("T's job")
            .job_id;
        quarantine_durable_certified_send_job(
            &runner_dir,
            &t_job_id,
            &t_job,
            "test: delivery set aside as bad",
        )
        .expect("quarantine T's delivery");

        // The old rule refuses on the quarantined job alone.
        let old_rule = resume_durable_certified_send_outbox_pending_only(
            &runner_dir,
            &fleet.topology_file,
            CERTIFIED_SEND_OUTBOX_MAX_JOBS,
        )
        .expect("old outbox scan");
        assert!(!old_rule.all_completed);
        assert!(old_rule.quarantined >= 1);

        // 4 of 6 hold block 1: the gate still refuses.
        let refused = certified_delivery_quorum_gate(&runner_dir, &fleet.topology_file, 1_500)
            .expect_err("4 of 6 is below the quorum");
        eprintln!("gate with 4 of 6 holding block 1: {refused}");
        assert!(refused.contains("held by 4 of 6"), "{refused}");
        assert!(refused.contains("refusing a new proposal"), "{refused}");

        // U acknowledges: the background worker delivers block 1 to it.
        drop_deliveries.store(false, Ordering::Release);
        let gate = certified_delivery_quorum_gate(&runner_dir, &fleet.topology_file, 30_000)
            .expect("5 of 6 hold block 1");
        assert_eq!(gate.tip_holders, Some(5));
        assert_eq!(gate.quarantined, 1);

        // And a real next round from the same node certifies, T still set aside.
        fleet.wait_for_height(&fleet.live(), 1, Duration::from_secs(60));
        let leader = fleet.leader(2, 0);
        assert!(fleet.live().contains(&leader));
        let options = fleet.round_options(runner, 2, 0, None, false);
        let report = transport_peer_certified_batch_round(options)
            .unwrap_or_else(|error| panic!("round at height 2 from validator-{runner}: {error}"));
        assert_eq!(report.certification.block_height, 2);
        assert!(certified_send_quarantine_dir(&runner_dir)
            .join(&t_job_id)
            .is_dir());
    }

    fn outbox_job_files(data_dir: &Path) -> Vec<(PathBuf, DurableCertifiedSendJob)> {
        let Ok(entries) = std::fs::read_dir(data_dir.join(CERTIFIED_SEND_OUTBOX_DIR)) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("job.json"))
            .filter(|job_file| job_file.is_file())
            .filter_map(|job_file| {
                read_durable_certified_send_job(&job_file)
                    .ok()
                    .map(|job| (job_file, job))
            })
            .collect()
    }

    /// The pass reports what it applied once its fetch returns, a moment
    /// after the blocks are visible; wait for the count.
    fn wait_for_pulled(data_dir: &Path, at_least: u64, limit: Duration) -> u64 {
        let started = Instant::now();
        loop {
            let pulled = validator_catch_up_applied_blocks_for_test(data_dir);
            if pulled >= at_least || started.elapsed() >= limit {
                return pulled;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn vote_from(report: &TransportPeerCertifiedBatchRoundReport, validator: &str) -> bool {
        report
            .vote_requests
            .iter()
            .any(|request| request.response.voter() == Some(validator))
    }

    /// Two of six off (from the independent review): no block without a
    /// quorum, nothing applied; one returns and the chain resumes; the second
    /// returns later and catches up on start.
    #[test]
    fn two_validators_off_stop_the_chain_then_it_resumes_and_both_catch_up() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-two-off");
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            1,
            Duration::from_secs(60),
        );
        fleet.switch_off(3);
        fleet.switch_off(4);
        let leader = fleet.leader(2, 0);
        assert!(fleet.live().contains(&leader));
        let mut options = fleet.round_options(leader, 2, 0, None, false);
        options.vote_phase_deadline_ms = 8_000;
        options.timeout_ms = 8_000;
        let refused = transport_peer_certified_batch_round(options);
        assert!(refused.is_err(), "4 of 6 must not certify");
        for index in 0..VALIDATORS {
            assert_eq!(
                fleet.height(index),
                1,
                "validator-{index} moved without a quorum"
            );
        }
        fleet.start_with(3, true, 100_000);
        std::thread::sleep(Duration::from_secs(2));
        let certificate = fleet.timeout_certificate(2, 0);
        let leader1 = fleet.leader(2, 1);
        assert!(fleet.live().contains(&leader1));
        let options = fleet.round_options(leader1, 2, 1, Some(certificate), false);
        let round = transport_peer_certified_batch_round(options);
        assert_certified(2, leader1, 1, &round);
        for height in 3..=7 {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
        }
        fleet.wait_for_height(&fleet.live(), 7, Duration::from_secs(120));
        fleet.assert_live_validators_agree(7);
        assert_eq!(fleet.height(4), 1);
        fleet.start_with(4, true, 100_000);
        fleet.wait_for_height(&[4], 7, Duration::from_secs(300));
        fleet.assert_live_validators_agree(7);
        let options = fleet.round_options(fleet.leader(8, 0), 8, 0, None, true);
        let report = transport_peer_certified_batch_round(options).expect("all six at height 8");
        assert_eq!(report.certification.vote_count, VALIDATORS);
    }

    // Make one real certified block and give the lagging validator a peer
    // whose reply can be changed or overtaken by normal delivery.
    fn missed_first_block(tag: &str) -> Fleet {
        let mut fleet = Fleet::new(tag);
        fleet.switch_off(5);
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        fleet.wait_for_height(&fleet.live(), 1, Duration::from_secs(60));
        assert_eq!(fleet.height(5), 0);
        fleet
    }

    fn follow_first_block(
        fleet: &Fleet,
        change: fn(&mut serde_json::Value, &Path),
    ) -> Result<serde_json::Value, String> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut topology = read_topology_file(&fleet.topology_file).unwrap();
        let peer = "validator-0";
        topology
            .peers
            .iter_mut()
            .find(|p| p.node_id == peer)
            .unwrap()
            .p2p_port = port;
        let dir = fleet.data_dirs[5].clone();
        let receiver = dir.clone();
        let sender = fleet.data_dirs[0].clone();
        let service = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            for method in ["tip", "certified_blocks"] {
                let line = read_transport_line(&stream, "pull").unwrap();
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["method"], method);
                let mut result = serve_transport_catch_up_read_for_review(
                    &sender,
                    method,
                    request["params_json"].as_str().unwrap(),
                )
                .unwrap();
                if method == "tip" {
                    result["node_id"] = serde_json::json!(peer);
                } else {
                    change(&mut result["blocks"][0], &receiver);
                }
                writeln!(
                    stream,
                    "{}",
                    serde_json::json!({
                        "schema":"postfiat-transport-catch-up-read-response-v1",
                        "topology_id":request["topology_id"],"from":peer,
                        "request_message_id":request["frame"]["message_id"],"result":result
                    })
                )
                .unwrap();
            }
        });
        let source = TransportCatchUpSession::new(
            topology,
            "validator-5".into(),
            peer.into(),
            fleet.status(5),
            Default::default(),
        );
        let result = rpc_catch_up_follow(RpcCatchUpOptions {
            data_dir: dir,
            source_host: "127.0.0.1".into(),
            source_rpc_port: port,
            work_dir: fleet.root.join("pull"),
            max_blocks: 1,
            timeout_ms: 5000,
            transport_source: Some(Arc::clone(&source)),
        });
        service.join().unwrap();
        assert_eq!(source.requests_sent.load(Ordering::Acquire), 2);
        result
    }

    // Hold a single real transition on one validator. Dropping the release
    // channel on a test failure also unblocks the service.
    struct Step {
        entered: std::sync::mpsc::Receiver<Instant>,
        resume: std::sync::mpsc::Sender<()>,
    }

    impl Step {
        fn pause(dir: &Path, name: &'static str) -> Self {
            let (send, entered) = std::sync::mpsc::channel();
            let (resume, wait) = std::sync::mpsc::channel();
            on_catch_up_step(
                dir,
                name,
                Box::new(move || {
                    let _ = send.send(Instant::now());
                    let _ = wait.recv_timeout(Duration::from_secs(120));
                }),
            );
            Self { entered, resume }
        }
        fn reached(&self) -> Instant {
            self.entered
                .recv_timeout(Duration::from_secs(60))
                .expect("step not reached")
        }
        fn release(self) {
            self.resume.send(()).unwrap();
        }
    }

    impl Fleet {
        // All peers except seat 5 receive the chain. The proxy keeps the
        // original signed frames so tests can control their arrival order.
        fn with_gap(tag: &str, blocks: u64) -> Self {
            let mut fleet = Self::with_storage(tag, Some(1));
            let (blocks_off, votes_off) = fleet.put_behind_proxy(5);
            blocks_off.store(true, Ordering::Release);
            votes_off.store(true, Ordering::Release);
            for h in 1..=blocks {
                let leader = fleet.leader(h, 0);
                assert_ne!(leader, 5);
                let round = transport_peer_certified_batch_round(
                    fleet.round_options(leader, h, 0, None, false),
                );
                assert_certified(h, leader, 0, &round);
                fleet.wait_for_height(&[0, 1, 2, 3, 4], h, Duration::from_secs(60));
                fleet.frame(h, false);
            }
            assert_eq!(fleet.height(5), 0);
            fleet
        }

        fn frame(&self, height: u64, vote: bool) -> String {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if let Some(line) = self.frames.lock().unwrap().get(&(height, vote)) {
                    return line.clone();
                }
                assert!(
                    Instant::now() < deadline,
                    "missing frame {height}, vote={vote}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn deliver(&self, height: u64, vote: bool) -> std::thread::JoinHandle<()> {
            let addr = self.upstream[5].as_ref().unwrap().local_addr().unwrap();
            let line = self.frame(height, vote);
            std::thread::spawn(move || {
                let mut socket = TcpStream::connect(addr).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(120)))
                    .unwrap();
                socket.write_all(line.as_bytes()).unwrap();
                let mut answer = String::new();
                assert!(BufReader::new(socket).read_line(&mut answer).unwrap() > 0);
            })
        }

        fn vote_on_two(&self) -> Instant {
            self.frame(2, true);
            let start = Instant::now();
            self.deliver(2, true).join().unwrap();
            assert!(validator_catch_up_state(&self.data_dirs[5]).in_progress);
            start
        }

        fn idle_at(&self, h: u64) {
            let dir = &self.data_dirs[5];
            let deadline = Instant::now() + Duration::from_secs(90);
            while validator_catch_up_state(dir).in_progress {
                assert!(Instant::now() < deadline, "worker never stopped");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(self.height(5), h);
            assert_eq!(search_counts(dir).2, 0, "worker reported peer errors");
        }
    }

    #[test]
    fn one_read_only_open_per_active_tip() {
        use postfiat_storage::transactional::transactional_open_counts_for;
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("read-only-tip", 1);
        fleet.deliver(1, false).join().unwrap();
        let dir = &fleet.data_dirs[5];
        let before = transactional_open_counts_for(dir);
        assert_eq!(validator_catch_up::local_tip(dir).unwrap(), 1);
        let delta = transactional_open_counts_for(dir).saturating_delta(before);
        assert_eq!(delta.database_opens, 1);
        assert_eq!(delta.database_closes, 1);
    }

    #[test]
    fn a_busy_store_costs_one_lease_before_retry() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("busy-store", 2);
        let dir = &fleet.data_dirs[5];
        let finishing = Step::pause(dir, "finishing");
        let start = fleet.vote_on_two();
        // Bypass the shared registry, as an independent rpc-serve writer does.
        let writer = postfiat_storage::NodeStore::new(dir)
            .open_transactional_store()
            .unwrap();
        let failed = finishing.reached();
        drop(writer);
        let elapsed = failed - start;
        eprintln!("first busy failure after {elapsed:?}");
        assert!((Duration::from_secs(20)..Duration::from_secs(30)).contains(&elapsed));
        assert_eq!(signature_count(dir), 0);
        let retry = Step::pause(dir, "dispatched");
        finishing.release();
        let delay = retry.reached() - failed;
        eprintln!("retry after {delay:?}");
        assert!((Duration::from_millis(1900)..Duration::from_secs(4)).contains(&delay));
        retry.release();
        fleet.idle_at(1);
        assert_eq!(search_counts(dir).0, 2);
    }

    #[test]
    fn late_block_causes_no_request() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for slow in [false, true] {
            let fleet = Fleet::with_gap("late", 2);
            let dir = &fleet.data_dirs[5];
            let writing = Step::pause(dir, "writing");
            let start = fleet.vote_on_two();
            if !slow {
                std::thread::sleep(Duration::from_millis(1400).saturating_sub(start.elapsed()));
            }
            let push = fleet.deliver(1, false);
            let began = writing.reached();
            if slow {
                std::thread::sleep(Duration::from_secs(3));
            }
            eprintln!(
                "write began {:?}, held {:?}",
                began - start,
                began.elapsed()
            );
            writing.release();
            push.join().unwrap();
            fleet.idle_at(1);
            assert_eq!(signature_count(dir), 0);
            assert_eq!(search_counts(dir), (0, 0, 0));
        }
    }

    #[test]
    fn stuck_writing_does_not_stop_the_search() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Only the writer's completion may wake the worker. Hold back the
        // refusal's own hint until after observing dispatch.
        {
            let fleet = Fleet::with_gap("failed-write", 2);
            let dir = &fleet.data_dirs[5];
            let writing = Step::pause(dir, "writing");
            let refused = Step::pause(dir, "refused");
            let dispatched = Step::pause(dir, "dispatched");
            let start = fleet.vote_on_two();
            let push = fleet.deliver(2, false);
            writing.reached();
            std::thread::sleep(Duration::from_secs(2));
            let released = Instant::now();
            writing.release();
            refused.reached();
            let search = dispatched.reached();
            refused.release();
            push.join().unwrap();
            dispatched.release();
            eprintln!("failed write dispatched after {:?}", search - start);
            assert!(search >= released && search - released < Duration::from_secs(1));
            fleet.idle_at(2);
        }
        for successive in [false, true] {
            let fleet = Fleet::with_gap("stuck", 2);
            let dir = &fleet.data_dirs[5];
            let dispatched = Step::pause(dir, "dispatched");
            let start = fleet.vote_on_two();
            // These real attempts to apply 2 lack parent 1. Keep at least
            // one apply active, even between successive refusals.
            let begin = || {
                let writing = Step::pause(dir, "writing");
                let push = fleet.deliver(2, false);
                writing.reached();
                (writing, push)
            };
            let mut held = begin();
            if successive {
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(900));
                    let next = begin();
                    held.0.release();
                    held.1.join().unwrap();
                    held = next;
                }
            }
            let elapsed = dispatched.reached() - start;
            eprintln!("successive={successive}, dispatched at {elapsed:?}");
            assert!((Duration::from_millis(11500)..Duration::from_secs(13)).contains(&elapsed));
            held.0.release();
            held.1.join().unwrap();
            dispatched.release();
            fleet.idle_at(2);
        }
    }

    #[test]
    fn height_during_wait_and_search() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for arrives in [false, true] {
            let fleet = Fleet::with_gap("raised", 3);
            let dir = &fleet.data_dirs[5];
            let signed = Step::pause(dir, "tip");
            let finishing = Step::pause(dir, "finishing");
            fleet.vote_on_two();
            fleet.deliver(2, false).join().unwrap();
            signed.reached();
            fleet.deliver(3, false).join().unwrap();
            signed.release();
            finishing.reached();
            assert_eq!(fleet.height(5), 2);
            if arrives {
                fleet.deliver(3, false).join().unwrap();
            }
            let end = Instant::now();
            finishing.release();
            fleet.idle_at(3);
            if arrives {
                assert_eq!(search_counts(dir), (1, 2, 0));
            } else {
                assert!(end.elapsed() >= Duration::from_millis(1500));
                assert_eq!(search_counts(dir), (2, 4, 0));
            }
        }
    }

    #[test]
    fn refused_height_already_delivered_starts_no_wait() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("refused-delivered", 2);
        let dir = &fleet.data_dirs[5];
        let refused = Step::pause(dir, "refused");
        let push = fleet.deliver(2, false);
        refused.reached();
        fleet.deliver(1, false).join().unwrap();
        fleet.deliver(2, false).join().unwrap();
        assert_eq!(fleet.height(5), 2);
        refused.release();
        push.join().unwrap();
        assert!(!validator_catch_up_state(dir).in_progress);
        assert_eq!(search_counts(dir), (0, 0, 0));
    }

    #[test]
    fn refused_height_survives_parent_arrival() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("refused", 2);
        let dir = &fleet.data_dirs[5];
        let signed = Step::pause(dir, "tip");
        let refused = Step::pause(dir, "refused");
        let finishing = Step::pause(dir, "finishing");
        fleet.vote_on_two();
        signed.reached();
        let push = fleet.deliver(2, false);
        refused.reached();
        signed.release();
        finishing.reached();
        assert_eq!(fleet.height(5), 1);
        refused.release();
        push.join().unwrap();
        finishing.release();
        fleet.idle_at(2);
        assert_eq!(search_counts(dir), (2, 4, 0));
        assert_eq!(validator_catch_up_applied_blocks_for_test(dir), 2);
    }

    #[test]
    fn block_during_the_signature() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (point, signatures, sent) in [
            ("before_sign", 0, 0),
            ("tip", 1, 0),
            ("certified_blocks", 2, 1),
        ] {
            let fleet = Fleet::with_gap("signature", 2);
            let dir = &fleet.data_dirs[5];
            let step = Step::pause(dir, point);
            fleet.vote_on_two();
            step.reached();
            fleet.deliver(1, false).join().unwrap();
            step.release();
            fleet.idle_at(1);
            assert_eq!(signature_count(dir), signatures);
            assert_eq!(sent_count(dir), sent);
            assert_eq!(search_counts(dir).0, 1);
        }
        let fleet = Fleet::with_gap("partial", 2);
        let dir = &fleet.data_dirs[5];
        let signed = Step::pause(dir, "certified_blocks");
        fleet.deliver(2, false).join().unwrap();
        signed.reached();
        fleet.deliver(1, false).join().unwrap();
        signed.release();
        fleet.idle_at(2);
        assert_eq!(signature_count(dir), sent_count(dir), "discarded a useful signature");
        assert_eq!(search_counts(dir), (1, 2, 0));
        assert_eq!(validator_catch_up_applied_blocks_for_test(dir), 1);
    }

    #[test]
    fn second_copy_is_no_error() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (point, h) in [("before_apply", 1), ("applied", 2)] {
            let fleet = Fleet::with_gap("second-copy", 2);
            let dir = &fleet.data_dirs[5];
            let step = Step::pause(dir, point);
            fleet.vote_on_two();
            step.reached();
            let signed = signature_count(dir);
            let sent = sent_count(dir);
            fleet.deliver(h, false).join().unwrap();
            step.release();
            fleet.idle_at(h);
            assert_eq!(search_counts(dir), (1, 2, 0));
            assert_eq!(signature_count(dir), signed);
            assert_eq!(sent_count(dir), sent);
            assert_eq!(validator_catch_up_applied_blocks_for_test(dir), h - 1);
        }
    }

    #[test]
    fn a_forged_block_is_refused() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = missed_first_block("forged-block");
        let initial = fleet.status(5);
        type Change = fn(&mut serde_json::Value, &Path);
        for change in [
            (|entry: &mut serde_json::Value, _: &Path| {
                entry["block"]["header"]["block_hash"] = serde_json::json!("aa".repeat(32))
            }) as Change,
            |entry, _| entry["block"]["header"]["certificate"]["quorum"] = serde_json::json!(0),
            |entry, _| entry["block"]["header"]["state_root"] = serde_json::json!("bb".repeat(32)),
        ] {
            let error = follow_first_block(&fleet, change).expect_err("changed block");
            eprintln!("refusal {error}");
            assert!(
                error.contains("certificate")
                    || error.contains("block")
                    || error.contains("state root"),
                "{error}"
            );
            let after = fleet.status(5);
            assert_eq!(after.block_height, 0);
            assert_eq!(after.block_tip_hash, initial.block_tip_hash);
            assert_eq!(after.state_root, initial.state_root);
        }
        let report = follow_first_block(&fleet, |_, _| {}).unwrap();
        assert_eq!(report["applied_count"], 1);
        assert_eq!(fleet.status(5).state_root, fleet.status(0).state_root);
    }

    #[test]
    #[ignore = "timed six-validator trial against the unchanged binary"]
    fn lost_block_is_still_found() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("missing-delivery", 2);
        let start = fleet.vote_on_two();
        fleet.wait_for_height(&[5], 1, Duration::from_secs(30));
        let elapsed = start.elapsed().as_micros();
        eprintln!("MISS_RECOVERY_US {elapsed}");
        // Each measurement holds its own network lock. Supply the other
        // 39 samples on the final run of the 20 alternating pairs.
        if std::env::var("POSTFIAT_TEST_MEASURE_BASELINE").as_deref() != Ok("1") {
            let samples = |name| {
                std::env::var(name)
                    .expect("supply comma-separated recovery times in microseconds")
                    .split(',')
                    .map(|s| s.parse::<u128>().unwrap())
                    .collect::<Vec<_>>()
            };
            let median = |mut times: Vec<u128>| {
                assert_eq!(times.len(), 20);
                times.sort_unstable();
                times[9].midpoint(times[10])
            };
            let unchanged = median(samples("POSTFIAT_TEST_BASELINE_US"));
            let mut changed = samples("POSTFIAT_TEST_PREVIOUS_US");
            changed.push(elapsed);
            let current = median(changed);
            eprintln!("MISS_MEDIANS_US {unchanged} {current}");
            assert!(current <= unchanged + 50_000, "lost block median exceeded 50 ms margin");
        }
        assert!(wait_for_pulled(&fleet.data_dirs[5], 1, Duration::from_secs(10)) >= 1);
    }

    fn check_recovery_time(start: Instant, percent: u128) {
        let elapsed = start.elapsed().as_micros();
        eprintln!("MISS_RECOVERY_US {elapsed}");
        if let Ok(limit) = std::env::var("POSTFIAT_TEST_BASELINE_US") {
            assert!(
                elapsed * 100 <= limit.parse::<u128>().unwrap() * percent,
                "recovery {elapsed} us exceeds {percent}% of {limit} us"
            );
        } else {
            assert_eq!(
                std::env::var("POSTFIAT_TEST_MEASURE_BASELINE").as_deref(),
                Ok("1"),
                "supply the unchanged run time"
            );
        }
    }

    #[test]
    #[ignore = "timed six-validator trial, 1000 missed certified payments"]
    fn a_validator_that_was_away_returns() {
        long_absence_scenario("delivery-1000", Some(1), 1000);
    }

    #[test]
    #[ignore = "six validators, 200 certified payments"]
    fn healthy_validators_do_not_ask() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_storage("healthy-pulls", Some(1));
        let dir = &fleet.data_dirs[5];
        let writing = Step::pause(dir, "writing");
        let counts = || {
            fleet
                .data_dirs
                .iter()
                .map(|dir| signature_count(dir))
                .collect::<Vec<_>>()
        };
        let mut before = counts();
        for height in 1..=200 {
            let proposer = fleet.leader(height, 0);
            fleet.wait_for_height(&[proposer], height - 1, Duration::from_secs(60));
            let options = fleet.round_options(proposer, height, 0, None, false);
            let round = transport_peer_certified_batch_round(options);
            assert_certified(height, proposer, 0, &round);
            if height == 1 {
                writing.reached();
            }
            if height == 2 {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !validator_catch_up_state(dir).in_progress {
                    assert!(Instant::now() < deadline, "no parent gap observed");
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(fleet.height(5), 0);
                writing.resume.send(()).unwrap();
            }
            if height % 50 == 0 {
                fleet.wait_for_height(&fleet.live(), height, Duration::from_secs(60));
                fleet.assert_live_validators_agree(height);
                let until = Instant::now() + Duration::from_secs(30);
                while fleet
                    .data_dirs
                    .iter()
                    .any(|d| validator_catch_up_state(d).in_progress)
                {
                    assert!(Instant::now() < until, "search still active");
                    std::thread::sleep(Duration::from_millis(25));
                }
                let after = counts();
                eprintln!("height {height}, signed reads {after:?}");
                for (seat, (&a, &b)) in after.iter().zip(&before).enumerate() {
                    assert!(
                        a - b <= 1,
                        "seat {seat} signed {} reads over 50 blocks",
                        a - b
                    );
                }
                before = after;
            }
        }
    }

    /// Trigger: asked to vote on a block whose parent it lacks. T is off; U
    /// votes on block 1 but never receives it (its deliveries are dropped).
    /// Block 2 needs U's vote. U refuses (no parent), pulls block 1 after the
    /// grace period, and votes when the proposer asks again; nothing else
    /// would bring U the block.
    #[test]
    fn a_validator_asked_to_vote_without_the_parent_pulls_it_and_votes() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-vote-trigger");
        let (t, u) = (4, 5);
        assert!(![t, u].contains(&fleet.leader(1, 0)) && ![t, u].contains(&fleet.leader(2, 0)));
        fleet.switch_off(t);
        let (drop_deliveries, _) = fleet.put_behind_proxy(u);
        drop_deliveries.store(true, Ordering::Release);
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        assert!(vote_from(round.as_ref().expect("round 1"), "validator-5"));
        fleet.wait_for_height(&[0, 1, 2, 3], 1, Duration::from_secs(60));
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(fleet.height(u), 0, "U must lack block 1");

        let leader = fleet.leader(2, 0);
        let started = Instant::now();
        let options = fleet.round_options(leader, 2, 0, None, false);
        let report = transport_peer_certified_batch_round(options)
            .unwrap_or_else(|error| panic!("height 2 with U one block behind: {error}"));
        eprintln!(
            "height 2 certified with {} votes in {:.1}s; U pulled {} block(s)",
            report.certification.vote_count,
            started.elapsed().as_secs_f64(),
            validator_catch_up_applied_blocks_for_test(&fleet.data_dirs[u])
        );
        assert_eq!(report.certification.vote_count, 5);
        assert!(
            vote_from(&report, "validator-5"),
            "U did not vote on block 2"
        );
        assert!(validator_catch_up_applied_blocks_for_test(&fleet.data_dirs[u]) >= 1);
    }

    #[test]
    fn finished_block_is_fetched_too() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("finished", 3);
        let dir = &fleet.data_dirs[5];
        remember_supported_height(dir, 100);
        fleet.deliver(2, false).join().unwrap();
        fleet.idle_at(2);
        assert_eq!(validator_catch_up_applied_blocks_for_test(dir), 2);
        assert_eq!(search_counts(dir), (1, 2, 0));
        assert_eq!(validator_catch_up_state(dir).highest_seen_height, 100);
        assert!(!validator_catch_up_state(dir).current);
    }

    #[test]
    fn unreachable_height_ends_the_search() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_gap("unreachable-height", 1);
        let dir = &fleet.data_dirs[5];
        nudge_validator_catch_up(dir, 1_000_001);
        assert!(validator_catch_up_state(dir).in_progress);
        let deadline = Instant::now() + Duration::from_secs(20);
        while validator_catch_up_state(dir).in_progress {
            assert!(Instant::now() < deadline, "search did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
        let state = validator_catch_up_state(dir);
        assert!(state.current);
        assert_eq!(state.highest_seen_height, 1);
        assert_eq!(validator_catch_up_applied_blocks_for_test(dir), 1);
        assert_eq!(search_counts(dir), (1, 2 * (VALIDATORS - 1) as u64 + 1, 0));
    }

    /// Trigger: pushed a block above its tip + 1. U is neither asked to vote
    /// (vote requests dropped) nor sent block 1; it is then sent block 2,
    /// pulls block 1 after the grace period and applies to block 2.
    #[test]
    fn a_validator_sent_a_block_above_its_tip_pulls_the_missing_parent() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-push-trigger");
        let u = 5;
        assert!(fleet.leader(1, 0) != u && fleet.leader(2, 0) != u);
        let (drop_deliveries, drop_votes) = fleet.put_behind_proxy(u);
        drop_deliveries.store(true, Ordering::Release);
        drop_votes.store(true, Ordering::Release);
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        fleet.wait_for_height(&[0, 1, 2, 3, 4], 1, Duration::from_secs(60));
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(fleet.height(u), 0);

        drop_deliveries.store(false, Ordering::Release);
        let leader = fleet.leader(2, 0);
        let options = fleet.round_options(leader, 2, 0, None, false);
        let report = transport_peer_certified_batch_round(options).expect("height 2");
        assert!(!vote_from(&report, "validator-5"));
        fleet.wait_for_height(&[u], 2, Duration::from_secs(120));
        let pulled = wait_for_pulled(&fleet.data_dirs[u], 1, Duration::from_secs(60));
        eprintln!("U pulled {pulled} block(s) after being sent block 2");
        assert!(pulled >= 1);
        fleet.assert_live_validators_agree(2);
    }

    #[test]
    #[cfg(unix)]
    fn acknowledged_deliveries_free_capacity_after_directory_metadata_change() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet = Fleet::with_storage("delivery-capacity", Some(1));
        let runner = fleet.leader(1, 0);
        let dir = &fleet.data_dirs[runner];
        let run = |height| {
            fleet.wait_for_height(&fleet.live(), height - 1, Duration::from_secs(60));
            let mut options = fleet.round_options(runner, height, 0, None, true);
            options.defer_certified_sends = false;
            transport_peer_certified_batch_round(options)
        };
        assert_certified(1, runner, 0, &run(1));
        let completed = certified_send_completed_dir(dir);
        assert_eq!(std::fs::read_dir(&completed).unwrap().count(), 5);
        // A permission refresh changes ctime without altering any delivery.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::set_permissions(&completed, std::fs::Permissions::from_mode(0o700)).unwrap();
        set_certified_delivery_bounds_for_test(None, Some(5));
        let second = run(2);
        let third = run(3);
        set_certified_delivery_bounds_for_test(None, None);
        fleet.wait_for_height(&fleet.live(), 3, Duration::from_secs(60));
        fleet.assert_live_validators_agree(3);
        let active = outbox_job_files(dir);
        eprintln!(
            "height 3 finalized, active={}, acknowledged={}, errors={:?} {:?}",
            active.len(),
            active.iter().filter(|(_, j)| j.completed).count(),
            second.as_ref().err(),
            third.as_ref().err()
        );
        assert_certified(2, runner, 0, &second);
        assert_certified(3, runner, 0, &third);
        assert!(active.is_empty());
        assert_eq!(std::fs::read_dir(completed).unwrap().count(), 15);
    }

    /// A full outbox does not lose a certified block: with a test bound of 2
    /// jobs, three of five peers are not queued; the round still applies the
    /// block, reports the three, and those peers pull it when asked to vote on
    /// the next block.
    #[test]
    fn a_full_outbox_does_not_stop_a_certified_block_being_applied() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        set_certified_delivery_bounds_for_test(None, Some(2));
        let fleet = Fleet::new("quorum-delivery-full-outbox");
        let (proposer, view, round) = fleet.finalise(1);
        set_certified_delivery_bounds_for_test(None, None);
        assert_certified(1, proposer, view, &round);
        let report = round.expect("round 1");
        let not_queued = report
            .send_failures
            .iter()
            .filter(|failure| failure.error.contains("not queued"))
            .map(|failure| failure.to.clone())
            .collect::<Vec<_>>();
        eprintln!("not queued: {not_queued:?}");
        assert_eq!(not_queued.len(), 3, "{:?}", report.send_failures);
        assert_eq!(fleet.height(proposer), 1);
        let leader = fleet.leader(2, 0);
        assert!(!not_queued.contains(&format!("validator-{leader}")));
        fleet.wait_for_height(&[leader], 1, Duration::from_secs(60));
        let options = fleet.round_options(leader, 2, 0, None, false);
        let report = transport_peer_certified_batch_round(options)
            .unwrap_or_else(|error| panic!("height 2: {error}"));
        assert!(report.certification.vote_count >= 5);
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            2,
            Duration::from_secs(120),
        );
        fleet.assert_live_validators_agree(2);
    }

    /// The batch loop's crash recovery uses the same quorum rule. A crash left
    /// block 1's published batch in the loop's batch directory, and a peer is
    /// off, so block 1 is still owed to it. The loop removes the published
    /// source and proposes the next batch; before, it waited for every
    /// delivery and slept forever (and its health check needed every peer).
    #[test]
    fn the_batch_loop_recovers_from_a_crash_while_a_peer_is_off() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-batch-loop");
        let off = 4;
        let runner = fleet.leader(1, 0);
        assert!(runner != off && fleet.leader(2, 0) != off);
        fleet.switch_off(off);
        let batch_dir = fleet.root.join("loop-batches");
        let processed_dir = fleet.root.join("loop-processed");
        std::fs::create_dir_all(&batch_dir).expect("batch dir");
        let mut options = fleet.round_options(runner, 1, 0, None, false);
        let published = batch_dir.join("000001.batch.json");
        std::fs::rename(&options.batch_file, &published).expect("move batch");
        options.batch_file = published.clone();
        options.commit_processed_dir = Some(processed_dir.clone());
        let round = transport_peer_certified_batch_round(options);
        assert_certified(1, runner, 0, &round);
        // The crash: the commit is published, the source is still there.
        assert!(published.is_file() && processed_dir.join("000001.batch.json").is_file());
        assert!(fleet.pending_jobs_to(runner, &format!("validator-{off}")) >= 1);
        fleet.wait_for_height(&fleet.live(), 1, Duration::from_secs(60));
        create_transfer_batch(BatchTransferOptions {
            data_dir: fleet.data_dirs[runner].clone(),
            key_file: Some(fleet.root.join("faucet_key.json")),
            to: format!("pf{}", "d".repeat(40)),
            amount: 1_000_000,
            batch_file: batch_dir.join("000002.batch.json"),
        })
        .expect("next batch");
        let data_dir = fleet.data_dirs[runner].clone();
        let loop_options = TransportPeerCertifiedBatchLoopOptions {
            data_dir: data_dir.clone(),
            topology_file: fleet.topology_file.clone(),
            batch_kind: Some("transparent".to_string()),
            batch_dir: batch_dir.clone(),
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
            require_local_proposer: false,
            require_signed_proposal: true,
            allow_peer_failures: false,
            quorum_early_full_propagation: true,
            artifact_root: fleet.root.join("loop-artifacts"),
            processed_dir: Some(processed_dir.clone()),
            max_rounds: 1,
            start_height: 2,
            poll_ms: 100,
            timeout_ms: 60_000,
            idle_timeout_ms: 0,
            send_retries: 1,
            retry_backoff_ms: 50,
            local_apply_before_certified_send: true,
            defer_certified_sends: true,
        };
        let handle = std::thread::spawn(move || transport_peer_certified_batch_loop(loop_options));
        let started = Instant::now();
        while !handle.is_finished() && started.elapsed() < Duration::from_secs(240) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            handle.is_finished(),
            "the batch loop did not recover within 240 s"
        );
        let report = handle.join().expect("loop thread").expect("batch loop");
        assert_eq!(report.processed_round_count, 1);
        assert!(!published.exists(), "the published source was not removed");
        assert_eq!(fleet.height(runner), 2);
    }

    fn write_quarantine_marker(data_dir: &Path, job_id: &str, job_file: &Path) {
        let dir = certified_send_quarantine_dir(data_dir).join(job_id);
        std::fs::create_dir_all(&dir).expect("quarantine marker dir");
        let record = DurableCertifiedSendQuarantineRecord {
            schema: CERTIFIED_SEND_QUARANTINE_SCHEMA.to_string(),
            job_id: job_id.to_string(),
            job_file: job_file.display().to_string(),
            reason: "test: record whose job is gone".to_string(),
        };
        std::fs::write(
            dir.join("quarantine.json"),
            serde_json::to_vec_pretty(&record).expect("record json"),
        )
        .expect("write record");
    }

    /// Set-aside and stale deliveries never stop a node proposing:
    /// - a lagging job whose directory holds a file the outbox does not know
    ///   is left in place (no staging directory that would stop every later
    ///   enqueue), and the node still proposes;
    /// - a quarantined job too old to push is retired with its marker;
    /// - a marker whose job cannot be read never blocks and is retired;
    /// - more than 1,024 such markers drain over a few rounds;
    /// - a staging directory is not counted as a job.
    #[test]
    fn set_aside_and_stale_deliveries_never_stop_a_node_proposing() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        set_certified_delivery_bounds_for_test(Some(0), None);
        let mut fleet = Fleet::new("quorum-delivery-stale-jobs");
        let (runner, t) = (fleet.leader(1, 0), 4);
        assert!(runner != t && (2..=5).all(|height| fleet.leader(height, 0) != runner));
        fleet.switch_off(t);
        let target = format!("validator-{t}");
        let dir = fleet.data_dirs[runner].clone();
        let gate = |label: &str| {
            let report = certified_delivery_quorum_check(&dir, &fleet.topology_file, 5_000)
                .unwrap_or_else(|error| panic!("{label}: gate fault: {error}"))
                .unwrap_or_else(|refusal| panic!("{label}: gate refused: {refusal}"));
            eprintln!("{label}: {report:?}");
            report
        };
        let run = |fleet: &Fleet, height: u64| {
            fleet.wait_for_height(&fleet.live(), height - 1, Duration::from_secs(60));
            let options = fleet.round_options(runner, height, 0, None, false);
            let round = transport_peer_certified_batch_round(options);
            assert_certified(height, fleet.leader(height, 0), 0, &round);
        };
        run(&fleet, 1);
        run(&fleet, 2);
        let jobs = outbox_job_files(&dir);
        let (job1_file, _) = jobs
            .iter()
            .find(|(_, job)| job.target == target && job.block_height == 1)
            .expect("block 1 owed to T");
        // An operator's repair note in the old job's directory.
        let note = job1_file.with_file_name("six-way-witness.json");
        std::fs::write(&note, b"{}").expect("repair note");
        let report = gate("lagging job with an unknown file");
        assert_eq!(report.unretirable_jobs, 1);
        assert!(
            note.is_file(),
            "the job with the note must be left in place"
        );
        let staging = std::fs::read_dir(dir.join(CERTIFIED_SEND_OUTBOX_DIR))
            .expect("outbox")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
            .count();
        assert_eq!(staging, 0, "no staging directory may be left behind");
        run(&fleet, 3);

        // Block 2's job to T, quarantined: too old to push at tip 3.
        let (job2_file, job2) = outbox_job_files(&dir)
            .into_iter()
            .find(|(_, job)| job.target == target && job.block_height == 2)
            .expect("block 2 owed to T");
        quarantine_durable_certified_send_job(&dir, &job2.job_id, &job2_file, "test")
            .expect("quarantine");
        // A marker whose job cannot be read, as after a tombstone is pruned.
        let missing = dir.join("no-such-job").join("job.json");
        write_quarantine_marker(&dir, &"a".repeat(96), &missing);
        // A staging copy of a live job is not a job.
        let (job3_file, job3) = outbox_job_files(&dir)
            .into_iter()
            .find(|(_, job)| job.target == target && job.block_height == 3)
            .expect("block 3 owed to T");
        let staging_copy = dir.join(CERTIFIED_SEND_OUTBOX_DIR).join(format!(
            ".certified-send-stage-v1-{}-{}",
            job3.job_id,
            "b".repeat(96)
        ));
        std::fs::create_dir_all(&staging_copy).expect("staging copy");
        for name in ["job.json", "batch.json", "certificate.json"] {
            std::fs::copy(job3_file.with_file_name(name), staging_copy.join(name))
                .expect("copy job file");
        }
        // Let the deliveries of block 3 to the live peers finish, so the only
        // jobs still owed are T's.
        let settled = Instant::now();
        while outbox_job_files(&dir)
            .iter()
            .any(|(_, job)| job.target != target && !job.completed)
            && settled.elapsed() < Duration::from_secs(60)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let owed_to_t = outbox_job_files(&dir)
            .iter()
            .filter(|(file, job)| {
                job.target == target
                    && !job.completed
                    && job.job_id != job2.job_id
                    && !file.to_string_lossy().contains("/.certified-send-stage")
            })
            .count();
        let report = gate("quarantined, unreadable and staging");
        assert_eq!(report.retired_quarantine_markers, 2, "{report:?}");
        assert_eq!(report.quarantined, 0);
        assert!(certified_send_resolved_quarantine_dir(&dir)
            .join(&job2.job_id)
            .is_dir());
        assert!(
            !job2_file.exists(),
            "the quarantined job's directory is retired"
        );
        assert_eq!(
            report.pending, owed_to_t,
            "the staging copy must not count: {report:?}"
        );

        // More markers than the bound: they drain.
        for index in 0..1_030u32 {
            let job_id = format!("{:0>96x}", index + 1);
            write_quarantine_marker(&dir, &job_id, &missing);
        }
        let first = gate("1,030 unreadable markers");
        let second = gate("the rest");
        assert_eq!(
            first.retired_quarantine_markers + second.retired_quarantine_markers,
            1_030
        );
        let left = std::fs::read_dir(certified_send_quarantine_dir(&dir))
            .expect("quarantine dir")
            .count();
        assert_eq!(left, 0);
        set_certified_delivery_bounds_for_test(None, None);
    }

    /// No peer still holds the blocks a returning validator needs (history
    /// pruned everywhere): its pull says so, names the signed snapshot, and
    /// the catch-up state reports the first missing height.
    #[test]
    fn a_validator_whose_missing_blocks_were_pruned_everywhere_is_told_to_restore() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-pruned");
        let off = 5;
        fleet.switch_off(off);
        for height in 1..=4 {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
        }
        fleet.wait_for_height(&fleet.live(), 4, Duration::from_secs(60));
        for index in fleet.live() {
            fleet.switch_off(index);
            let data_dir = fleet.data_dirs[index].clone();
            let handoff_file = data_dir.join("archive-handoff.json");
            create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
                data_dir: data_dir.clone(),
                from_height: 1,
                to_height: 2,
                archive_uri: Some("archive://test/pruned".into()),
                output_file: handoff_file.clone(),
                overwrite: false,
            })
            .expect("archive handoff");
            let mut options = HistoryOptions::with_defaults(data_dir.clone());
            options.prune_up_to_height = Some(2);
            options.retain_recent_blocks = 0;
            options.minimum_replay_window_blocks = 0;
            options.archive_handoff_file = Some(handoff_file);
            assert!(history_prune(options).expect("history prune").pruned);
            fleet.start(index);
        }
        fleet.start_with(off, true, 100_000);
        let started = Instant::now();
        let state = loop {
            let state = validator_catch_up_state(&fleet.data_dirs[off]);
            if state.history_unavailable_from.is_some()
                || started.elapsed() > Duration::from_secs(120)
            {
                break state;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        eprintln!("catch-up state with history pruned on every peer: {state:?}");
        assert_eq!(state.history_unavailable_from, Some(1));
        assert!(!state.current, "stranded validator must not report current");
        assert!(state.highest_seen_height >= 2, "{state:?}");
        assert_eq!(fleet.height(off), 0);
    }

    const TWO_PROCESS_CHILD_ENV: &str = "POSTFIAT_QUORUM_DELIVERY_TWO_PROCESS_CHILD";
    /// Blocks made before the stalled reader starts: its answers must be
    /// far larger than the locked socket buffers.
    #[cfg(target_os = "linux")]
    const TWO_PROCESS_PREFIX_HEIGHTS: u64 = 4;
    #[cfg(target_os = "linux")]
    const TWO_PROCESS_CHILD_HEIGHTS: u64 = 6;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct TwoProcessChild {
        root: PathBuf,
        data_dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        runner: usize,
        first_height: u64,
        heights: u64,
    }

    /// The second process of the test below: it opens the runner's store and
    /// then makes blocks on it, as `rpc-serve` does on a live validator, while
    /// the first process serves catch-up reads from the same store. Runs only
    /// when started by that test.
    #[test]
    #[ignore = "started as a child process by the two-process redb test"]
    fn two_process_child_makes_blocks() {
        let Ok(spec) = std::env::var(TWO_PROCESS_CHILD_ENV) else {
            return;
        };
        let spec: TwoProcessChild = serde_json::from_str(&spec).expect("child spec");
        let validator_ids = (0..VALIDATORS)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        let data_dir = spec.data_dirs[spec.runner].clone();
        // The direct check: the store opens while the other process's write
        // to the stalled reader is blocked.
        let opening = Instant::now();
        match postfiat_node::hold_transactional_store(&data_dir) {
            Ok(Some(lease)) => {
                drop(lease);
                println!("CHILD store opened in {} ms", opening.elapsed().as_millis());
            }
            Ok(None) => panic!("CHILD the runner is not on the transactional store"),
            Err(error) => {
                println!(
                    "CHILD store NOT opened after {} ms: {error}",
                    opening.elapsed().as_millis()
                );
                panic!("the store is held by the other process");
            }
        }
        let mut failures = 0;
        for height in spec.first_height..spec.first_height + spec.heights {
            let artifact_dir = spec.root.join(format!("child-h{height}"));
            let batch_file = artifact_dir.with_extension("batch.json");
            create_transfer_batch(BatchTransferOptions {
                data_dir: data_dir.clone(),
                key_file: Some(spec.root.join("faucet_key.json")),
                to: format!("pf{}", "d".repeat(40)),
                amount: 1_000_000,
                batch_file: batch_file.clone(),
            })
            .expect("create transfer batch");
            let leader =
                postfiat_ordering_fast::leader_for_view(&validator_ids, height, 0).expect("leader");
            let started = Instant::now();
            let round =
                transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                    data_dir: data_dir.clone(),
                    topology_file: spec.topology_file.clone(),
                    batch_kind: Some("transparent".to_string()),
                    batch_file,
                    key_file: data_dir.join(VALIDATOR_KEYS_FILE),
                    proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
                    require_local_proposer: leader == validator_ids[spec.runner],
                    require_signed_proposal: true,
                    allow_peer_failures: false,
                    quorum_early_full_propagation: true,
                    artifact_dir,
                    block_height: Some(height),
                    view: Some(0),
                    timeout_certificate_file: None,
                    timeout_ms: 60_000,
                    send_retries: 1,
                    retry_backoff_ms: 50,
                    vote_phase_deadline_ms: 60_000,
                    local_apply_before_certified_send: true,
                    defer_certified_sends: true,
                    commit_processed_dir: None,
                    required_parent: None,
                });
            match round {
                Ok(report) => println!(
                    "CHILD height {height} certified votes {} total_ms {:.0} wall_ms {}",
                    report.certification.vote_count,
                    report.timings.total_ms,
                    started.elapsed().as_millis()
                ),
                Err(error) => {
                    failures += 1;
                    println!("CHILD height {height} FAILED: {error}");
                }
            }
        }
        assert_eq!(failures, 0, "{failures} round(s) failed");
    }

    /// Exercise the catch-up write deadline alongside a separate block-making process.
    #[cfg(target_os = "linux")]
    #[test]
    fn catch_up_reads_never_hold_the_store_from_a_second_process_making_blocks() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::with_storage("quorum-delivery-two-process", Some(1));
        let runner = 1;
        for height in 1..=TWO_PROCESS_PREFIX_HEIGHTS {
            let (proposer, view, round) = fleet.finalise(height);
            assert_certified(height, proposer, view, &round);
        }
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            TWO_PROCESS_PREFIX_HEIGHTS,
            Duration::from_secs(60),
        );
        // Restart validator-1 with a small locked SO_SNDBUF so Linux loopback
        // send-buffer autotuning (4 MB) cannot absorb the full catch-up answer.
        fleet.switch_off(runner);
        fleet.start_with_send_buffer(runner, false, 100_000, Some(4_096));
        let answer_bytes = serde_json::to_vec(
            &serve_transport_catch_up_read_for_review(
                &fleet.data_dirs[runner],
                "certified_blocks",
                &serde_json::json!({ "from_height": 1, "limit": 64 }).to_string(),
            )
            .expect("an answer"),
        )
        .expect("answer bytes")
        .len();
        eprintln!("one catch-up answer from validator-{runner}: {answer_bytes} bytes");
        assert!(
            answer_bytes > 500_000,
            "answers too small to fill the buffers"
        );
        let topology = read_topology_file(&fleet.topology_file).expect("topology");
        let runner_id = format!("validator-{runner}");
        let session_for = |peer: usize| {
            TransportCatchUpSession::new(
                topology.clone(),
                format!("validator-{peer}"),
                runner_id.clone(),
                status(NodeOptions {
                    data_dir: fleet.data_dirs[peer].clone(),
                })
                .expect("peer status"),
                Default::default(),
            )
        };
        let stop = Arc::new(AtomicBool::new(false));
        // Exercise the normal write deadline on a certified-block response.
        let stalled_session = session_for(4);
        let mut stalled_stream: TcpStream = {
            let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
                .expect("socket");
            socket
                .set_recv_buffer_size(2_048)
                .expect("small receive buffer");
            socket
                .connect(&std::net::SocketAddr::from(([127, 0, 0, 1], fleet.ports[runner])).into())
                .expect("stalled reader connect");
            let mut stream: TcpStream = socket.into();
            let line = signed_catch_up_request_line_for_test(
                &stalled_session,
                &fleet.data_dirs[4],
                "certified_blocks",
                serde_json::json!({ "from_height": 1, "limit": 64 }),
            )
            .expect("signed request");
            stream
                .write_all(format!("{line}\n").as_bytes())
                .expect("send the request");
            stream
        };
        // Wait until the server has started writing a real certified_blocks
        // result (not a rate-limit error) and filled the locked socket buffers.
        // The envelope header before "result"/"error" is ~311 bytes.
        let prefix_deadline = Instant::now() + Duration::from_secs(10);
        let mut prefix = [0u8; 512];
        let prefix_len = loop {
            stalled_stream
                .set_nonblocking(true)
                .expect("nonblocking peek");
            match stalled_stream.peek(&mut prefix) {
                Ok(n) if n >= 384 => break n,
                Ok(n) => {
                    let preview = String::from_utf8_lossy(&prefix[..n]);
                    if preview.contains("\"result\"") || preview.contains("\"error\"") {
                        break n;
                    }
                    if Instant::now() < prefix_deadline {
                        std::thread::sleep(Duration::from_millis(50));
                    } else {
                        panic!("stalled reader only saw {n} bytes before deadline: {preview}");
                    }
                }
                Err(_) if Instant::now() < prefix_deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) => panic!("stalled reader never received response prefix: {error}"),
            }
        };
        let prefix_text = String::from_utf8_lossy(&prefix[..prefix_len]);
        assert!(
            prefix_text.contains("\"result\""),
            "stalled reader got an error instead of certified_blocks: {prefix_text}"
        );
        // A peer that keeps pulling meanwhile (validator-5's identity).
        let answered = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let refused = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let puller = {
            let stop = Arc::clone(&stop);
            let answered = Arc::clone(&answered);
            let refused = Arc::clone(&refused);
            let session = session_for(5);
            let dir = fleet.data_dirs[5].clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match transport_catch_up_call(
                        &dir,
                        &session,
                        "status",
                        serde_json::json!({}),
                        30_000,
                    ) {
                        Ok(_) => answered.fetch_add(1, Ordering::Relaxed),
                        Err(_) => refused.fetch_add(1, Ordering::Relaxed),
                    };
                }
            })
        };
        let spec = TwoProcessChild {
            root: fleet.root.clone(),
            data_dirs: fleet.data_dirs.clone(),
            topology_file: fleet.topology_file.clone(),
            runner,
            first_height: TWO_PROCESS_PREFIX_HEIGHTS + 1,
            heights: TWO_PROCESS_CHILD_HEIGHTS,
        };
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "quorum_delivery_six_validator_tests::two_process_child_makes_blocks",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(
                TWO_PROCESS_CHILD_ENV,
                serde_json::to_string(&spec).expect("spec"),
            )
            // The store must open within 5 s, not the 20 s default.
            .env("POSTFIAT_STORAGE_WRITER_LEASE_DEADLINE_MS", "5000")
            .output()
            .expect("run the block-making process");
        stop.store(true, Ordering::Release);
        puller.join().expect("puller");
        // Check the response boundary after the independent store operation.
        stalled_stream
            .set_nonblocking(false)
            .expect("blocking drain");
        stalled_stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("drain timeout");
        let mut drained = Vec::new();
        let mut buf = [0u8; 16_384];
        loop {
            match std::io::Read::read(&mut stalled_stream, &mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    drained.extend_from_slice(&buf[..n]);
                    if drained.ends_with(b"\n") {
                        break;
                    }
                }
                Err(error) => panic!(
                    "draining stalled response failed after {} bytes: {error}",
                    drained.len()
                ),
            }
        }
        drop(stalled_stream);
        assert!(!drained.is_empty());
        assert!(drained.len() < answer_bytes && !drained.ends_with(b"\n"));
        let child_stdout = String::from_utf8_lossy(&output.stdout);
        let child_stderr = String::from_utf8_lossy(&output.stderr);
        // libtest prints the test's name on the same line as the first.
        let lines = child_stdout
            .lines()
            .filter_map(|line| line.find("CHILD ").map(|at| &line[at..]))
            .collect::<Vec<_>>();
        for line in &lines {
            eprintln!("{line}");
        }
        assert!(answered.load(Ordering::Relaxed) > 0);
        assert!(
            output.status.success(),
            "the second process failed:\nstdout:\n{child_stdout}\nstderr:\n{child_stderr}"
        );
        assert!(lines
            .iter()
            .any(|line| line.starts_with("CHILD store opened")));
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("certified"))
                .count() as u64,
            TWO_PROCESS_CHILD_HEIGHTS
        );
        assert!(fleet.serving(runner), "validator-{runner}'s service exited");
    }

    /// One peer that claims to be far ahead with its history pruned does not
    /// make an up-to-date validator stranded: four peers at the same tip
    /// outweigh it, as in the height reconciliation (f + 1 must agree).
    #[test]
    fn one_peer_claiming_pruned_history_does_not_strand_a_current_validator() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fleet = Fleet::new("quorum-delivery-false-pruning");
        let mut tip = serde_json::to_value(fleet.status(5)).expect("status JSON");
        tip["block_height"] = serde_json::json!(100);
        fleet.switch_off(5);
        drop(fleet.held_off[5].take());
        let listener = bind_validator_listener(fleet.ports[5], None);
        // validator-5 now answers: tip 100, history from 101 only.
        let liar = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept catch-up");
            for _ in 0..2 {
                let line = read_transport_line(&stream, "catch-up request").expect("request");
                let request: serde_json::Value = serde_json::from_str(&line).expect("JSON");
                let result = match request["method"].as_str().expect("method") {
                    "tip" => tip.clone(),
                    "certified_blocks" => serde_json::json!({
                        "blocks": [],
                        "tip_height": 100,
                        "history_starts_at": 101,
                    }),
                    method => panic!("unexpected method {method}"),
                };
                let response = serde_json::json!({
                    "schema": "postfiat-transport-catch-up-read-response-v1",
                    "topology_id": request["topology_id"],
                    "from": "validator-5",
                    "request_message_id": request["frame"]["message_id"],
                    "result": result,
                });
                writeln!(stream, "{response}").expect("response");
            }
        });
        request_validator_catch_up(&fleet.data_dirs[0]);
        let started = Instant::now();
        let state = loop {
            let state = validator_catch_up_state(&fleet.data_dirs[0]);
            if !state.in_progress || started.elapsed() > Duration::from_secs(30) {
                break state;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        liar.join().expect("liar");
        assert!(!state.in_progress, "the pull did not finish: {state:?}");
        assert_eq!(state.local_height, 0);
        assert_eq!(state.highest_seen_height, 0, "{state:?}");
        assert_eq!(state.history_unavailable_from, None, "{state:?}");
        assert!(state.current, "{state:?}");
    }
}
