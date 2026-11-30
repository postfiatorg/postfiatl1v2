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

    struct Fleet {
        root: PathBuf,
        data_dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        validator_ids: Vec<String>,
        ports: Vec<u16>,
        /// A validator's reserved port while its service is not running.
        reserved: Vec<Option<TcpListener>>,
        services: Vec<Option<Service>>,
        /// Where a validator's service listens when a proxy holds its port.
        upstream: Vec<Option<TcpListener>>,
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
            let base = 30_000u16 + (seed.wrapping_add(offset.wrapping_mul(16)) % 20_000);
            let listeners = (0..VALIDATORS)
                .map(|index| TcpListener::bind(("127.0.0.1", base + index as u16 * 2)))
                .collect::<io::Result<Vec<_>>>();
            if let Ok(listeners) = listeners {
                return (base, listeners);
            }
        }
        panic!("could not reserve local transport ports");
    }

    impl Fleet {
        fn new(tag: &str) -> Self {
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
                        storage_activation_height: None,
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
                storage_activation_height: None,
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
                root,
                data_dirs,
                topology_file,
                validator_ids,
                ports,
                reserved: listeners.into_iter().map(Some).collect(),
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
            assert!(
                self.services[index].is_none(),
                "validator-{index} already runs"
            );
            let listener = match self.upstream[index].as_ref() {
                Some(upstream) => upstream.try_clone().expect("clone upstream listener"),
                None => match self.reserved[index].take() {
                    Some(listener) => listener,
                    None => TcpListener::bind(("127.0.0.1", self.ports[index]))
                        .expect("bind the validator's port again"),
                },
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
                    100_000,
                    60_000,
                    None,
                    true,
                    Some(prewarmed()),
                    Some(listener),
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
            crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
                &self.topology_file,
            )
            .expect("close pooled streams");
            assert!(
                TcpStream::connect(("127.0.0.1", self.ports[index])).is_err(),
                "validator-{index}'s port still accepts connections"
            );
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
                amount: 1_000_000,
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
            let _ = std::fs::remove_dir_all(&self.root);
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
    /// peers, then votes again: a round that needs all six votes certifies.
    #[test]
    fn a_validator_back_after_a_long_absence_pulls_what_it_missed_and_votes_again() {
        let _guard = QUORUM_DELIVERY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        const PUSH_LAG: u64 = 2;
        // The smallest bound with room for a healthy round at six validators:
        // the previous round's five jobs wait for compaction while five new
        // ones are added.
        const OUTBOX_BOUND: usize = 12;
        set_certified_delivery_bounds_for_test(Some(PUSH_LAG), Some(OUTBOX_BOUND));
        let mut fleet = Fleet::new("quorum-delivery-long-absence");
        let off = 5;
        let (proposer, view, round) = fleet.finalise(1);
        assert_certified(1, proposer, view, &round);
        fleet.wait_for_height(
            &(0..VALIDATORS).collect::<Vec<_>>(),
            1,
            Duration::from_secs(60),
        );
        fleet.switch_off(off);

        let missed = 2 * OUTBOX_BOUND as u64;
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
                    owed as u64 <= PUSH_LAG + 2,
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
            oldest_owed > last - (VALIDATORS as u64 + PUSH_LAG + 2),
            "a block as old as {oldest_owed} is still owed"
        );
        assert_eq!(fleet.height(off), 1);

        // Back on. The service pulls on start, as `transport-validator-serve` does.
        request_validator_catch_up(&fleet.data_dirs[off]);
        fleet.start(off);
        fleet.wait_for_height(&[off], last, Duration::from_secs(300));
        // The pass reports what it applied once its fetch returns.
        let expected = missed - VALIDATORS as u64 * (PUSH_LAG + 1);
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
        fleet.assert_live_validators_agree(last);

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
            .any(|request| request.response.vote.vote.validator == "validator-5"));
        set_certified_delivery_bounds_for_test(None, None);
    }

    /// A line proxy in front of a validator that forwards everything except
    /// certified block deliveries while `drop_deliveries` is set: the
    /// validator votes but never acknowledges a delivered block.
    fn spawn_delivery_dropping_proxy(
        listener: TcpListener,
        upstream: std::net::SocketAddr,
        drop_deliveries: Arc<AtomicBool>,
    ) {
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { return };
                let drop_deliveries = Arc::clone(&drop_deliveries);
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
                        let delivery = transport_envelope_schema(&line)
                            .is_ok_and(|schema| schema == TRANSPORT_BATCH_SCHEMA);
                        if delivery && drop_deliveries.load(Ordering::Acquire) {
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
        fleet.switch_off(silent_target);
        let proxy_listener =
            TcpListener::bind(("127.0.0.1", fleet.ports[silent_target])).expect("proxy port");
        let upstream = TcpListener::bind(("127.0.0.1", 0)).expect("upstream port");
        let upstream_addr = upstream.local_addr().expect("upstream address");
        fleet.upstream[silent_target] = Some(upstream);
        let drop_deliveries = Arc::new(AtomicBool::new(true));
        spawn_delivery_dropping_proxy(proxy_listener, upstream_addr, Arc::clone(&drop_deliveries));
        fleet.start(silent_target);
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
}
