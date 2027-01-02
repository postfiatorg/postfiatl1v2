#[cfg(all(feature = "new-devnet-accounts", debug_assertions, target_os = "linux"))]
mod kept_votes {
    use super::*;
    use postfiat_types::{ConsensusV2Phase as Phase, ConsensusV2Vote as Vote};
    use std::process::{Child, Command, Stdio};

    use postfiat_ordering_fast as order;
    use std::fs;

    fn fixture() -> VotePhaseRoundFixture {
        configured(true, false)
    }

    fn configured(engine: bool, compact: bool) -> VotePhaseRoundFixture {
        let root = tempfile::tempdir().unwrap().keep();
        let mut g = postfiat_types::Genesis::new_with_validator_count("kept-votes", 6);
        g.heartbeat_block_activation_height = Some(1);
        if engine {
            g.ordered_history_v2_activation_height = Some(1);
            g.replicated_state_v2_activation_height = Some(0);
            g.ledger_engine_activation_height = Some(1);
            g.ledger_engine_row_version = Some(1);
        }
        if compact {
            g.compact_vote_activation_height = Some(1);
        }
        crate::transport_runtime::validator_session_fixture::init_profile_validators(&root, &mut g);
        let (port, listeners, _rpc) = reserve_consensus_v2_test_ports(6);
        let topology = postfiat_network::local_topology(
            postfiat_network::NetworkDomain {
                chain_id: g.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&g),
                protocol_version: g.protocol_version,
            },
            6,
            port,
        )
        .unwrap();
        let topology_file = root.join("topology.json");
        fs::write(&topology_file, serde_json::to_vec(&topology).unwrap()).unwrap();
        let data_dirs: Vec<_> = (0..6)
            .map(|i| root.join(format!("validator-{i}")))
            .collect();
        for (i, d) in data_dirs.iter().enumerate() {
            if i != 1 {
                spawn_vote_phase_validator(
                    d.clone(),
                    topology_file.clone(),
                    listeners[i].try_clone().unwrap(),
                );
            }
        }
        VotePhaseRoundFixture {
            data_dirs,
            topology_file,
            proposer_index: 1,
            quorum: 5,
            artifact_dir: root.join("height-1-artifacts"),
            proxied: vec![],
            proposer_listener: listeners[1].try_clone().unwrap(),
        }
    }

    fn heartbeat(dir: &Path, height: u64, file: &Path) {
        let g = postfiat_storage::NodeStore::new(dir)
            .read_genesis()
            .unwrap();
        let batch = postfiat_mempool_dag::build_heartbeat_batch(
            &postfiat_mempool_dag::MempoolBatchDomain {
                chain_id: g.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&g),
                protocol_version: g.protocol_version,
                root_accounts: true,
                account_verification_units: g.account_verification_units,
                fastpay_compact_filings: false,
            },
            height,
        )
        .unwrap()
        .batch;
        fs::write(file, serde_json::to_vec(&batch).unwrap()).unwrap();
    }

    struct Round {
        f: VotePhaseRoundFixture,
        prepare: TransportBlockVoteRequestOptions,
        target: usize,
    }

    impl Round {
        fn new() -> Self {
            let f = fixture();
            let target = (f.proposer_index + 1) % 6;
            let prepare = Self::question(&f, 1, target);
            Self { f, prepare, target }
        }

        fn question(
            f: &VotePhaseRoundFixture,
            height: u64,
            target: usize,
        ) -> TransportBlockVoteRequestOptions {
            let leader = height as usize % 6;
            let artifacts = f.artifact_dir.with_file_name(format!("question-{height}"));
            let data_dir = f.data_dirs[leader].clone();
            let key = data_dir.join(VALIDATOR_KEYS_FILE);
            let batch_file = artifacts.with_extension("batch");
            let proposal_file = artifacts.with_extension("proposal");
            heartbeat(&data_dir, height, &batch_file);
            let proposal = propose_batch(BatchProposalOptions {
                data_dir: data_dir.clone(),
                verify_block_log: false,
                batch_kind: Some("transparent".into()),
                batch_file: batch_file.clone(),
                proposal_file: proposal_file.clone(),
                view: Some(0),
                timeout_certificate_file: None,
                key_file: Some(key.clone()),
                validator_id: Some(format!("validator-{}", leader)),
            })
            .unwrap();
            let signed = proposal;
            let proposal =
                create_consensus_v2_proposal_for_block(&data_dir, &signed, None, &key).unwrap();
            TransportBlockVoteRequestOptions {
                data_dir,
                topology_file: f.topology_file.clone(),
                to: format!("validator-{target}"),
                batch_kind: Some("transparent".into()),
                batch_file,
                proposal_file,
                timeout_certificate_file: None,
                vote_file: artifacts.with_extension("answer"),
                block_height: Some(height),
                timeout_ms: 30_000,
                deadline: None,
                local_status: None,
                consensus_v2: Some(TransportConsensusV2VoteRequest {
                    prior_qcs: vec![],
                    phase: Phase::Prepare,
                    proposal,
                    timeout_certificate: None,
                    prepare_qc: None,
                }),
            }
        }

        fn votes(&self) -> Vec<Vote> {
            let mut votes = Vec::new();
            for i in 0..6 {
                if i != self.f.proposer_index {
                    let mut question = self.prepare.clone();
                    question.to = format!("validator-{i}");
                    votes.push(ask(&question).unwrap());
                }
            }
            votes
        }

        fn precommit(&self, votes: &[Vote]) -> TransportBlockVoteRequestOptions {
            let mut question = self.prepare.clone();
            let v2 = question.consensus_v2.as_mut().unwrap();
            let (domain, committee) = live_consensus_v2_context(&question.data_dir).unwrap();
            v2.prepare_qc = Some(
                postfiat_ordering_fast::certify_consensus_v2_votes(
                    &domain,
                    &committee,
                    v2.proposal.round,
                    Phase::Prepare,
                    Some(v2.proposal.block.clone()),
                    votes.to_vec(),
                )
                .unwrap(),
            );
            v2.phase = Phase::Precommit;
            question
        }

        fn dir(&self) -> &Path {
            &self.f.data_dirs[self.target]
        }

        fn file(&self, phase: Phase) -> PathBuf {
            std::fs::read_dir(self.dir().join("consensus-v2-kept-votes"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|p| p.to_string_lossy().ends_with(&format!(".0.{phase:?}.vote")))
                .expect("kept signature")
        }

        // A separate process owns this test port. The fixture service is idle
        // for this seat. A new process uses the very same durable directory.
        fn server(&mut self, cut: &str, case: &str) -> Child {
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            cmd.args(["--ignored", "--nocapture", "kept_votes::serve_one_seat"])
                .env("KEPT_VOTE_SEAT", self.dir())
                .env("POSTFIAT_CRASH_BARRIER_DIR", self.dir())
                .stdout(Stdio::piped())
                .stdin(Stdio::piped());
            if !cut.is_empty() {
                cmd.env("POSTFIAT_CRASH_CUTPOINT", cut)
                    .env("POSTFIAT_CRASH_CASE", case);
            }
            let mut child = cmd.spawn().unwrap();
            let port = BufReader::new(child.stdout.as_mut().unwrap())
                .lines()
                .find_map(|line| {
                    line.unwrap()
                        .split_once("seat-port=")
                        .map(|(_, port)| port.parse::<u16>().unwrap())
                })
                .unwrap();
            let mut topology = read_topology_file(&self.f.topology_file).unwrap();
            topology.peers[self.target].p2p_port = port;
            self.prepare.topology_file = self.f.artifact_dir.with_extension("routed");
            std::fs::write(
                &self.prepare.topology_file,
                serde_json::to_vec(&topology).unwrap(),
            )
            .unwrap();
            child
        }
    }

    #[test]
    #[ignore = "started as a child by the crash and concurrent request tests"]
    fn serve_one_seat() {
        let Some(dir) = std::env::var_os("KEPT_VOTE_SEAT").map(PathBuf::from) else {
            return;
        };
        postfiat_node::crash_initialize().unwrap();
        if dir.join("restart-policy").exists() {
            crate::validator_loop::tests::start_heartbeat_policy(&dir);
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        spawn_vote_phase_validator(
            dir.clone(),
            dir.parent().unwrap().join("topology.json"),
            listener,
        );
        println!("seat-port={port}");
        std::io::stdout().flush().unwrap();
        for command in std::io::stdin().lock().lines() {
            let height = command.unwrap().parse::<u64>().unwrap();
            run_height(&dir, height);
            println!("proposed={height}");
            std::io::stdout().flush().unwrap();
        }
    }

    fn ask(question: &TransportBlockVoteRequestOptions) -> Result<Vote, String> {
        transport_block_vote_request(question.clone())
            .map(|r| r.response.consensus_v2_vote.unwrap())
    }

    fn stop(mut child: Child) {
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
    }

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        CONSENSUS_V2_TRANSPORT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn capture(name: &str) -> Option<String> {
        if std::env::var_os("KEPT_CAPTURE").is_some() {
            return None;
        }
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--include-ignored",
                "--nocapture",
                &format!("kept_votes::{name}"),
            ])
            .env("KEPT_CAPTURE", "1")
            .output()
            .unwrap();
        let log = String::from_utf8(child.stderr).unwrap();
        fs::write(std::env::temp_dir().join(format!("{name}.log")), &log).unwrap();
        assert!(
            child.status.success(),
            "{}",
            log.lines()
                .filter(|l| l.len() < 400)
                .rev()
                .take(14)
                .collect::<Vec<_>>()
                .join("\n")
        );
        Some(log)
    }

    #[test]
    fn heartbeat_replay_after_restart() {
        let _guard = serial();
        let mut r = Round::new();
        let child = r.server("", "");
        let first = ask(&r.prepare).unwrap();
        stop(child);
        fs::write(r.dir().join("restart-policy"), []).unwrap();
        let restarted = r.server("", "");
        let replay = ask(&r.prepare);
        stop(restarted);
        assert_eq!(
            serde_json::to_vec(&replay.unwrap()).unwrap(),
            serde_json::to_vec(&first).unwrap()
        );

        let mut fresh = Round::new();
        fs::write(fresh.dir().join("restart-policy"), []).unwrap();
        let child = fresh.server("", "");
        let error = ask(&fresh.prepare).unwrap_err();
        stop(child);
        assert!(error.contains("before minimum voter interval"), "{error}");
        assert!(!fresh.dir().join("consensus-v2-kept-votes").exists());
    }

    #[test]
    fn vote_is_kept_before_it_is_sent() {
        if let Some(log) = capture("vote_is_kept_before_it_is_sent") {
            assert!(log.lines().any(|l| l.contains("could not keep vote")
                && l.contains("consensus-v2-kept-votes")
                && l.contains("os error")));
            return;
        }
        let _guard = serial();
        let mut r = Round::new();
        for phase in [Phase::Prepare, Phase::Precommit] {
            let mut q = if phase == Phase::Prepare {
                r.prepare.clone()
            } else {
                // Form a QC without a second request to this seat.
                let mut votes = vec![own_prepare(&r)];
                for i in [0, 3, 4, 5] {
                    let mut other = r.prepare.clone();
                    other.to = format!("validator-{i}");
                    votes.push(ask(&other).unwrap());
                }
                r.precommit(&votes)
            };
            let child = r.server(
                "signed_pre_send:height=1:view=0:occurrence=2",
                if phase == Phase::Prepare {
                    "C2b"
                } else {
                    "C2d"
                },
            );
            q.topology_file = r.prepare.topology_file.clone();
            fault(&r.f, r.target, 1, &format!("{phase:?}"), "drop");
            let err = ask(&q).unwrap_err();
            assert!(
                !err.starts_with("transport block vote rejected by"),
                "{err}"
            );
            let kept = fs::read(r.file(phase)).unwrap();
            assert_eq!(serde_json::to_vec(&ask(&q).unwrap()).unwrap(), kept);
            stop(child);
        }
        let mut unwritable = r.prepare.clone();
        unwritable.to = "validator-3".into();
        // A regular file at the cache directory blocks creation even as root.
        let d = &r.f.data_dirs[3];
        let cache = d.join("consensus-v2-kept-votes");
        fs::rename(&cache, d.join("earlier-prepare")).unwrap();
        fs::write(&cache, []).unwrap();
        let mut votes = Vec::new();
        for i in [0, 2, 4, 5] {
            let mut q = r.prepare.clone();
            q.topology_file = r.f.topology_file.clone();
            q.to = format!("validator-{i}");
            votes.push(ask(&q).unwrap());
        }
        let prior = fs::read_dir(d.join("earlier-prepare"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        votes.push(serde_json::from_slice(&fs::read(prior.path()).unwrap()).unwrap());
        let mut q = r.precommit(&votes);
        q.to = unwritable.to;
        assert_eq!(ask(&q).unwrap().phase, Phase::Precommit);
        refused(&q);
    }

    fn own_prepare(r: &Round) -> Vote {
        let dir = &r.prepare.data_dir;
        create_consensus_v2_prepare_vote(
            dir,
            &r.prepare.consensus_v2.as_ref().unwrap().proposal,
            None,
            &dir.join(VALIDATOR_KEYS_FILE),
            &format!("validator-{}", r.f.proposer_index),
        )
        .unwrap()
    }

    #[test]
    fn no_second_signature_after_a_crash() {
        use std::os::unix::process::ExitStatusExt;
        let _guard = serial();
        for phase in [Phase::Prepare, Phase::Precommit] {
            let (note, signed, barrier) = match phase {
                Phase::Prepare => (("wal_synced_pre_sign", "C1a"), "C2b", "prepare_reply"),
                Phase::Precommit => (("locked_pre_reproposal", "C3a"), "C2d", "precommit_reply"),
            };
            for (cut, case) in [note, ("signed_pre_send", signed), ("", "")] {
                let mut r = Round::new();
                let mut q = if phase == Phase::Prepare {
                    r.prepare.clone()
                } else {
                    r.precommit(&r.votes())
                };
                let mut child = r.server(cut, case);
                q.topology_file = r.prepare.topology_file.clone();
                if cut.is_empty() {
                    fs::write(r.dir().join(format!("hold-{barrier}-any")), []).unwrap();
                    std::thread::scope(|scope| {
                        let call = scope.spawn(|| ask(&q));
                        let until = Instant::now() + Duration::from_secs(15);
                        let prefix = format!("parked-{barrier}-any.{}.", child.id());
                        while !fs::read_dir(r.dir()).unwrap().any(|entry| {
                            entry
                                .unwrap()
                                .file_name()
                                .to_string_lossy()
                                .starts_with(&prefix)
                        }) {
                            assert!(Instant::now() < until);
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        child.kill().unwrap();
                        call.join().unwrap().unwrap_err();
                    });
                    fs::write(r.dir().join(format!("release-{barrier}-any")), []).unwrap();
                } else {
                    ask(&q).unwrap_err();
                }
                assert_eq!(child.wait().unwrap().signal(), Some(9));
                if case == signed {
                    fs::rename(
                        r.dir().join(".crash-fired-signed_pre_send"),
                        r.dir().join("first-sign"),
                    )
                    .unwrap();
                }
                let restart = r.server("signed_pre_send", signed);
                q.topology_file = r.prepare.topology_file.clone();
                if cut.is_empty() {
                    assert_eq!(
                        serde_json::to_vec(&ask(&q).unwrap()).unwrap(),
                        fs::read(r.file(phase)).unwrap()
                    );
                } else {
                    assert!(!r
                        .dir()
                        .join("consensus-v2-kept-votes")
                        .read_dir()
                        .into_iter()
                        .flatten()
                        .any(|p| p
                            .unwrap()
                            .path()
                            .to_string_lossy()
                            .ends_with(&format!(".{phase:?}.vote"))));
                    refused(&q);
                }
                stop(restart);
                eprintln!("restart {phase:?} after {case:?} checked");
            }
        }
    }

    fn refused(q: &TransportBlockVoteRequestOptions) {
        let error = ask(q).expect_err("server must refuse");
        assert!(
            error.starts_with("transport block vote rejected by"),
            "expected server refusal, got {error}"
        );
    }

    fn count(d: &Path, h: u64, label: &str) -> u64 {
        fs::metadata(d.join(format!("{h}-{label}")))
            .map(|m| m.len())
            .unwrap_or(0)
    }

    fn start_leader(f: &VotePhaseRoundFixture) {
        spawn_vote_phase_validator(
            f.data_dirs[1].clone(),
            f.topology_file.clone(),
            f.proposer_listener.try_clone().unwrap(),
        );
    }

    fn wait_until(ready: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(
                Instant::now() < end,
                "validator did not reach the expected stage"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn filled_round() -> Round {
        let f = fixture();
        start_leader(&f);
        for h in 1..=12 {
            run_height(&f.data_dirs[h as usize % 6], h);
        }
        same_books(&f, 12);
        let prepare = Round::question(&f, 13, 2);
        Round {
            f,
            prepare,
            target: 2,
        }
    }

    #[test]
    #[ignore = "count writer opens on a populated chain"]
    fn vote_refusal_does_not_reopen_store() {
        let _guard = serial();
        let r = filled_round();
        let d = r.dir();
        let directories = [transactional_database_directory(d)];
        fault(&r.f, r.target, 13, "Prepare", "fail-first");
        std::thread::scope(|scope| {
            let first = scope.spawn(|| refused(&r.prepare));
            wait_until(|| d.join("13-Prepare.entered").exists());
            let before = database_opens(&directories);
            fs::write(d.join("13-Prepare.release"), []).unwrap();
            first.join().unwrap();
            assert_eq!(database_opens(&directories), before, "reopened for refusal");
        });
    }

    #[test]
    #[ignore = "a sibling owns the writer as the waiter wakes"]
    fn busy_waiter_answers_before_deadline() {
        let _guard = serial();
        let mut r = filled_round();
        let child = r.server("", "");
        let d = r.dir();
        fault(&r.f, r.target, 13, "Prepare", "fail-first");
        std::thread::scope(|scope| {
            let first = scope.spawn(|| refused(&r.prepare));
            wait_until(|| d.join("13-Prepare.entered").exists());
            fs::write(d.join("short-wait"), "2000").unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let client = Instant::now();
            let question = &r.prepare;
            scope.spawn(move || tx.send(ask(question)).unwrap());
            wait_until(|| count(d, 13, "ask-Prepare") == 2);
            // The server budget starts on receipt, after the client builds its request.
            let start = Instant::now();
            std::thread::sleep(Duration::from_millis(1100));
            fs::write(d.join("13-Prepare.release"), []).unwrap();
            first.join().unwrap();
            let held = postfiat_node::hold_transactional_store(d).unwrap().unwrap();
            let answer = rx.recv_timeout(Duration::from_secs(3));
            let elapsed = start.elapsed();
            let total = client.elapsed();
            drop(held);
            let error = answer.expect("no prompt refusal").unwrap_err();
            eprintln!(
                "busy after {elapsed:?} on server, {total:?} including client, load {}",
                fs::read_to_string("/proc/loadavg").unwrap()
            );
            assert!(
                error.starts_with("transport vote request connection refused by")
                    && error.contains("storage_writer_busy"),
                "{error}"
            );
            assert!(elapsed < Duration::from_secs(2));
            assert_eq!(count(d, 13, "execute"), 1);
        });
        stop(child);
    }

    #[test]
    #[ignore = "wallet RPC and two overlapping eleven-second questions"]
    fn waiting_question_releases_store() {
        let _guard = serial();
        let mut r = filled_round();
        let child = r.server("", "");
        let d = r.dir();
        let port = ports::free_base_port(1);
        let mut options = rpc_serve_request_tests::node_serving_read_only_options(d, port, false);
        options.timeout_ms = 30_000;
        let ready = options.ready_file.clone();
        let wallet = std::thread::spawn(move || rpc_serve(options));
        wait_until(|| ready.is_file());
        fault(&r.f, r.target, 13, "Prepare", "eleven");
        std::thread::scope(|scope| {
            let first = scope.spawn(|| refused(&r.prepare));
            wait_until(|| d.join("13-Prepare.entered").exists());
            let second = scope.spawn(|| ask(&r.prepare));
            wait_until(|| count(d, 13, "ask-Prepare") == 2);
            let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            writeln!(
                socket,
                "{}",
                serde_json::to_string(&RpcRequest::empty("wallet", "status")).unwrap()
            )
            .unwrap();
            let mut line = String::new();
            BufReader::new(socket).read_line(&mut line).unwrap();
            let response: RpcResponse = serde_json::from_str(&line).unwrap();
            assert!(response.ok, "{:?}", response.error);
            assert!(!second.is_finished());
            first.join().unwrap();
            second.join().unwrap().unwrap();
        });
        assert_eq!(wallet.join().unwrap().unwrap().ok_count, 1);
        assert_eq!(count(d, 13, "execute"), 2);
        assert_eq!(count(d, 13, "signed-Prepare"), 1);
        stop(child);
    }

    fn concurrent_replay() {
        use std::os::unix::fs::MetadataExt;
        let f = configured(true, true);
        start_leader(&f);
        let d = &f.data_dirs[3];
        fs::write(d.join("probe"), []).unwrap();
        let q = Round::question(&f, 1, 3);
        let first = ask(&q).unwrap();
        let hash = &q.consensus_v2.as_ref().unwrap().proposal.block.payload_hash;
        let prepared = d
            .join("validator-loop/rounds")
            .join(format!("h1-retained-{hash}"))
            .join("prepared.json");
        let before = fs::File::open(&prepared).unwrap();
        let checks = count(d, 1, "checked");
        let guard = fs::File::open(
            d.join(postfiat_node::CONSENSUS_V2_SAFETY_DIR)
                .join("height-1.guard"),
        )
        .unwrap();
        guard.lock().unwrap();
        let file = fs::read_dir(d.join("consensus-v2-kept-votes"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let staging = file.with_extension("vote.tmp");
        fs::rename(&file, &staging).unwrap();
        std::thread::scope(|scope| {
            let replay = scope.spawn(|| ask(&q));
            wait_until(|| count(d, 1, "checked") > checks);
            std::thread::sleep(Duration::from_millis(300));
            assert!(!replay.is_finished(), "read past unfinished publication");
            fs::rename(staging, file).unwrap();
            guard.unlock().unwrap();
            assert_eq!(first, replay.join().unwrap().unwrap());
        });
        assert_eq!(
            count(d, 1, "checked") - checks,
            1,
            "signed question checked twice"
        );
        assert_eq!(
            before.metadata().unwrap().ino(),
            fs::metadata(prepared).unwrap().ino(),
            "prepared payload replaced"
        );
        run_height(&f.data_dirs[1], 1);
        let next = Round::question(&f, 2, 3);
        fault(&f, 3, 2, "Prepare", "fail-first");
        std::thread::scope(|scope| {
            let stalled = scope.spawn(|| refused(&next));
            wait_until(|| d.join("2-Prepare.entered").exists());
            fs::write(d.join("short-wait"), "100").unwrap();
            let error = ask(&next).expect_err("waiter must time out");
            assert!(
                error.starts_with("transport block vote rejected by")
                    && error.contains("vote request timed out"),
                "{error}"
            );
            fs::remove_file(d.join("short-wait")).unwrap();
            let follower = scope.spawn(|| ask(&next));
            wait_until(|| count(d, 2, "ask-Prepare") == 3);
            assert_eq!(ask(&q).unwrap(), first);
            assert!(!stalled.is_finished() && !follower.is_finished());
            fs::write(d.join("2-Prepare.release"), []).unwrap();
            stalled.join().unwrap();
            assert_eq!(follower.join().unwrap().unwrap().round.height, 2);
        });
        assert_eq!(count(d, 2, "execute"), 2);
        assert_eq!(count(d, 2, "signed-Prepare"), 1);
    }

    #[test]
    #[ignore = "isolated concurrent replay checks"]
    fn replay_in_progress() {
        let _guard = serial();
        concurrent_replay();
    }

    #[test]
    #[ignore = "50 six-validator rounds"]
    fn two_questions_at_once() {
        let _guard = serial();
        concurrent_replay();
        let f = fixture();
        start_leader(&f);
        for d in &f.data_dirs {
            fs::write(d.join("twins"), []).unwrap();
            fs::write(d.join("probe"), []).unwrap();
        }
        for h in 1..=50 {
            run_height(&f.data_dirs[h as usize % 6], h);
            let d = &f.data_dirs[(h as usize + 1) % 6];
            assert_eq!(count(d, h, "execute"), 1, "executions at {h}");
            for phase in ["Prepare", "Precommit"] {
                assert_eq!(count(d, h, &format!("ask-{phase}")), 2);
                assert_eq!(count(d, h, &format!("signed-{phase}")), 1);
            }
        }
        same_books(&f, 50);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let _guard = serial();
        let r = Round::new();
        fs::write(r.dir().join("probe"), []).unwrap();
        let precommit = r.precommit(&r.votes());
        ask(&precommit).unwrap();
        let key = r.dir().join(VALIDATOR_KEYS_FILE);
        fs::rename(&key, r.dir().join("original-test-key")).unwrap();
        fs::write(&key, b"changed").unwrap();
        for q in [&r.prepare, &precommit] {
            let phase = q.consensus_v2.as_ref().unwrap().phase;
            let path = r.file(phase);
            let original = fs::read(&path).unwrap();
            let mut changed = original.clone();
            changed.push(b' ');
            for bytes in [&original[..original.len() / 2], &changed[..], &[]] {
                fs::write(&path, bytes).unwrap();
                refused(q);
                assert_eq!(fs::read(&path).unwrap(), bytes);
            }
            fs::write(&path, &original).unwrap();
            assert_eq!(serde_json::to_vec(&ask(q).unwrap()).unwrap(), original);
            assert_eq!(count(r.dir(), 1, &format!("signed-{phase:?}")), 1);
        }
    }

    // Create signed fixtures outside the validator's authorization path. They
    // exercise receiver checks even when an ordinary client would stop early.
    fn alternate_qc(
        r: &Round,
        votes: &[Vote],
        field: &str,
    ) -> postfiat_types::ConsensusV2QuorumCertificate {
        let (_, mut committee) = live_consensus_v2_context(r.dir()).unwrap();
        let changed: Vec<_> = votes
            .iter()
            .map(|v| {
                let dir = r.dir().parent().unwrap().join(&v.validator);
                crate::transport_runtime::vote_probe::variant(&dir, v, field)
            })
            .collect();
        let first = &changed[0];
        committee
            .committee_root
            .clone_from(&first.domain.committee_root);
        order::certify_consensus_v2_votes(
            &first.domain,
            &committee,
            first.round,
            first.phase,
            first.block.clone(),
            changed.clone(),
        )
        .unwrap()
    }

    fn other_question(
        r: &Round,
        q: &TransportBlockVoteRequestOptions,
        votes: &[Vote],
        field: &str,
    ) -> TransportBlockVoteRequestOptions {
        let mut other = q.clone();
        let request = other.consensus_v2.as_mut().unwrap();
        let qc = alternate_qc(r, votes, field);
        let p = &mut request.proposal;
        p.round = qc.round;
        p.domain = qc.domain.clone();
        p.block = qc.block.clone().unwrap();
        let (_, mut committee) = live_consensus_v2_context(r.dir()).unwrap();
        committee
            .committee_root
            .clone_from(&p.domain.committee_root);
        let signer =
            postfiat_node::validator_signer_for(&q.data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();
        let ctx = order::CONSENSUS_V2_PROPOSAL_CONTEXT;
        let key = signer.validator_key(ctx, Some(&p.proposer)).unwrap();
        let sig = postfiat_types::ConsensusV2Signature {
            algorithm_id: key.algorithm_id,
            signer: key.node_id,
            public_key_hex: key.public_key_hex,
            signature_hex: postfiat_crypto_provider::bytes_to_hex(
                &signer
                    .sign(
                        &p.proposer,
                        ctx,
                        &order::consensus_v2_proposal_signing_bytes(p).unwrap(),
                    )
                    .unwrap(),
            ),
        };
        committee.set_proposal_signature(p, sig).unwrap();
        if request.phase == Phase::Precommit {
            request.prepare_qc = Some(qc);
        }
        other
    }

    #[test]
    fn other_prepare_votes_same_block() {
        let _guard = serial();
        let r = Round::new();
        let mut votes = r.votes();
        let first = ask(&r.precommit(&votes)).unwrap();
        votes[0] = own_prepare(&r);
        let second = r.precommit(&votes);
        assert_eq!(first, ask(&second).unwrap());
        fs::write(r.prepare.data_dir.join("test-invalid-vote-request"), []).unwrap();
        for field in ["phase", "block"] {
            let mut bad = second.clone();
            bad.consensus_v2.as_mut().unwrap().prepare_qc = Some(alternate_qc(&r, &votes, field));
            refused(&bad);
        }
        let mut invalid = second;
        invalid
            .consensus_v2
            .as_mut()
            .unwrap()
            .prepare_qc
            .as_mut()
            .unwrap()
            .certificate_id
            .clear();
        refused(&invalid);
        invalid.consensus_v2.as_mut().unwrap().prepare_qc = None;
        refused(&invalid);
    }

    #[test]
    fn another_block_is_refused() {
        let _guard = serial();
        let r = Round::new();
        let votes = r.votes();
        let precommit = r.precommit(&votes);
        fs::write(r.prepare.data_dir.join("test-invalid-vote-request"), []).unwrap();
        ask(&precommit).unwrap();
        for q in [&r.prepare, &precommit] {
            let phase = q.consensus_v2.as_ref().unwrap().phase;
            for field in ["block", "chain", "group", "epoch", "attempt"] {
                refused(&other_question(&r, q, &votes, field));
                eprintln!("server refused signed {phase:?} question {field}");
            }
            let file = r.file(phase);
            let original = fs::read(&file).unwrap();
            let vote: Vote = serde_json::from_slice(&original).unwrap();
            let mut alternate = q.clone();
            alternate.to = "validator-3".into();
            let other = ask(&alternate).unwrap();
            for field in [
                "block",
                "chain",
                "group",
                "epoch",
                "attempt",
                "name",
                "phase",
                "signature",
            ] {
                let changed = match field {
                    "name" => other.clone(),
                    "signature" => {
                        let mut v = vote.clone();
                        v.signature.signature_hex.clear();
                        v
                    }
                    _ => crate::transport_runtime::vote_probe::variant(r.dir(), &vote, field),
                };
                fs::write(&file, serde_json::to_vec(&changed).unwrap()).unwrap();
                refused(q);
                eprintln!("server refused {phase:?} {field}");
            }
            fs::write(&file, &original).unwrap();
            assert_eq!(original, serde_json::to_vec(&ask(q).unwrap()).unwrap());
        }
    }

    #[test]
    fn kept_precommit_after_giving_up_is_safe() {
        if let Some(log) = capture("kept_precommit_after_giving_up_is_safe") {
            for i in [0, 2, 3, 4, 5] {
                assert!(log
                    .lines()
                    .any(|line| line.starts_with("vote_time event=timeout unix_ms=")
                        && line.contains("height=1 view=0 ")
                        && line.ends_with(&format!("validator=validator-{i}"))));
            }
            return;
        }
        let _guard = serial();
        let mut r = Round::new();
        let mut q = r.precommit(&r.votes());
        let mut precommits = vec![];
        for i in 0..6 {
            if i == r.target || i == r.f.proposer_index {
                continue;
            }
            q.to = format!("validator-{i}");
            precommits.push(ask(&q).unwrap());
        }
        let child = r.server("", "");
        q.to = r.prepare.to.clone();
        q.topology_file = r.prepare.topology_file.clone();
        std::fs::write(r.dir().join("drop-precommit_reply-any"), []).unwrap();
        ask(&q).unwrap_err();
        let saved = std::fs::read(r.file(Phase::Precommit)).unwrap();
        let dir = r.f.artifact_dir.with_extension("view1");
        let voters: Vec<_> = (0..6).filter(|i| *i != r.f.proposer_index).collect();
        fs::create_dir_all(&dir).unwrap();
        let round = q.consensus_v2.as_ref().unwrap().proposal.round;
        let votes = voters
            .iter()
            .map(|i| {
                let d = &r.f.data_dirs[*i];
                postfiat_node::create_consensus_v2_timeout_vote(
                    d,
                    round,
                    &d.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{i}"),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(votes.len(), 5);
        std::fs::write(r.dir().join("release-precommit_reply-any"), []).unwrap();
        let late = ask(&q).unwrap();
        assert_eq!(saved, serde_json::to_vec(&late).unwrap());
        precommits.push(late);
        stop(child);
        let proposal = &q.consensus_v2.as_ref().unwrap().proposal;
        let (domain, committee) = live_consensus_v2_context(&q.data_dir).unwrap();
        postfiat_ordering_fast::certify_consensus_v2_votes(
            &domain,
            &committee,
            proposal.round,
            Phase::Precommit,
            Some(proposal.block.clone()),
            precommits,
        )
        .unwrap();
        let mut graph = order::ConsensusV2QcGraph::default();
        let qc = q.consensus_v2.as_ref().unwrap().prepare_qc.clone().unwrap();
        graph
            .insert_verified(&domain, &committee, qc.clone())
            .unwrap();
        let timeout = order::certify_consensus_v2_timeouts(
            &domain,
            &committee,
            round,
            Phase::Precommit,
            votes,
            &graph,
            None,
        )
        .unwrap();
        assert_eq!(timeout.high_qc.as_ref().unwrap().block, proposal.block);
        let tc = dir.join("timeout.json");
        fs::write(
            &tc,
            serde_json::to_vec(&BlockTimeoutCertificateFile::from_profile_timeout(
                timeout,
                vec![qc],
            ))
            .unwrap(),
        )
        .unwrap();
        spawn_vote_phase_validator(
            q.data_dir,
            r.f.topology_file.clone(),
            r.f.proposer_listener.try_clone().unwrap(),
        );
        let (result, _, _) = run_vote_phase_round_at(
            &r.f,
            &RoundSlot {
                proposer_index: height_1_leader(&r.f, 1),
                view: 1,
                timeout_certificate_file: Some(tc),
                artifact_dir: dir.join("reproposal"),
                batch_file: Some(q.batch_file),
            },
            UNIT_TIMEOUT_MS,
            UNIT_SEND_RETRIES,
            UNIT_RETRY_BACKOFF_MS,
            true,
            false,
            PEER_VOTE_PHASE_DEADLINE_MS,
            Duration::from_secs(40),
        );
        let report = result.unwrap().unwrap();
        assert!(report.round_ok);
        let commit = read_commit(&report);
        assert_eq!(commit.proposal.round.view, 1);
        assert_eq!(commit.proposal.block, proposal.block);
        assert_height_1_final_everywhere(&r.f);
    }

    fn journal_cleanup() {
        use std::os::unix::process::ExitStatusExt;
        let f = configured(false, false);
        start_leader(&f);
        let stale = |d: &Path| d.join("consensus-v2-kept-votes/0.stale.vote");
        for d in &f.data_dirs {
            fs::create_dir_all(stale(d).parent().unwrap()).unwrap();
            fs::write(stale(d), []).unwrap();
        }
        let report = collect(&f.data_dirs[1], 1).unwrap();
        assert!(report.certification.round_ok);
        same_books(&f, 1);
        assert!(
            f.data_dirs.iter().all(|d| !stale(d).exists()),
            "ordinary commit"
        );

        let dir = &f.data_dirs[3];
        let store = postfiat_storage::NodeStore::new(dir);
        let full = serde_json::json!({
            "schema":"postfiat-ordered-commit-journal-v1","height":1,
            "ledger":null,"governance":null,"bridge":null,"shielded":null,
            "receipts":store.read_receipts().unwrap(),"ordered_batches":store.read_ordered_batches().unwrap(),
            "archive":store.read_batch_archive().unwrap(),"blocks":store.read_blocks().unwrap(),"validator_registry":null
        });
        fs::write(stale(dir), []).unwrap();
        store.write_ordered_commit_journal(&full).unwrap();
        assert_eq!(
            status(NodeOptions {
                data_dir: dir.clone()
            })
            .unwrap()
            .block_height,
            1
        );
        assert!(!stale(dir).exists(), "full journal recovery");

        let dir = &f.data_dirs[2];
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--nocapture", "kept_votes::serve_one_seat"])
            .env("KEPT_VOTE_SEAT", dir)
            .env("POSTFIAT_CRASH_BARRIER_DIR", dir)
            .env("POSTFIAT_CRASH_CUTPOINT", "mid_storage_commit")
            .env("POSTFIAT_CRASH_CASE", "C6b-journal")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "2").unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        let previous = || {
            fs::read_dir(dir.join("consensus-v2-kept-votes"))
                .unwrap()
                .flatten()
                .any(|p| p.file_name().to_string_lossy().starts_with("1."))
        };
        assert!(previous());
        assert_eq!(
            status(NodeOptions {
                data_dir: dir.clone()
            })
            .unwrap()
            .block_height,
            2
        );
        assert!(!previous(), "delta journal recovery");
    }
    #[test]
    #[ignore = "isolated commit path checks"]
    fn cleanup_after_recovery() {
        let _guard = serial();
        journal_cleanup();
    }

    #[test]
    #[ignore = "six validators, 1,000 real blocks"]
    fn kept_votes_do_not_grow() {
        journal_cleanup();
        assert!(postfiat_node::release_upgrade::DEFAULT_BACKUP_EXCLUDES
            .contains(&"consensus-v2-kept-votes"));
        let _guard = serial();
        let f = fixture();
        spawn_vote_phase_validator(
            f.data_dirs[f.proposer_index].clone(),
            f.topology_file.clone(),
            f.proposer_listener.try_clone().unwrap(),
        );
        let (domain, validators) = live_consensus_v2_context(&f.data_dirs[0]).unwrap();
        let ids = validators.validator_ids();
        for height in 1..=1_000 {
            if height == 2 {
                for d in &f.data_dirs {
                    fs::write(d.join("consensus-v2-kept-votes/1.interrupted.vote.tmp"), [])
                        .unwrap();
                }
            }
            let proposer = postfiat_ordering_fast::leader_for_view(&ids, height, 0).unwrap();
            let index = ids.iter().position(|id| id == &proposer).unwrap();
            let dir = &f.data_dirs[index];
            run_height(dir, height);
            for dir in &f.data_dirs {
                let files: Vec<_> = std::fs::read_dir(dir.join("consensus-v2-kept-votes"))
                    .unwrap()
                    .map(|f| f.unwrap().file_name())
                    .collect();
                assert_eq!(files.len(), 2, "{files:?}");
                assert!(files
                    .iter()
                    .all(|n| n.to_string_lossy().starts_with(&format!("{height}."))));
            }
        }
        let mut books = None;
        for dir in &f.data_dirs {
            let state = status(NodeOptions {
                data_dir: dir.clone(),
            })
            .unwrap();
            assert_eq!(state.block_height, 1_000);
            let tip = (state.block_tip_hash, state.state_root);
            eprintln!("{} at 1000, tip and state root {tip:?}", dir.display());
            assert_eq!(&tip, books.get_or_insert_with(|| tip.clone()));
            for height in 1..=1_000 {
                let state =
                    postfiat_node::read_consensus_v2_safety_state(dir, &domain, height).unwrap();
                assert_eq!(state.highest_prepare_round.unwrap().height, height);
                assert_eq!(state.highest_precommit_round.unwrap().height, height);
            }
        }
    }

    fn run_height(dir: &Path, height: u64) -> TransportPeerCertifiedBatchRoundReport {
        let report = collect(dir, height).unwrap();
        assert!(
            report.round_ok,
            "height {height} verification failed: local={} votes={} sends={} errors={:?}",
            report.local_apply_verified,
            report.all_vote_requests_verified,
            report.all_sends_verified,
            report.send_failures
        );
        assert_eq!(report.certification.view, 0);
        report
    }

    fn collect(dir: &Path, height: u64) -> Result<TransportPeerCertifiedBatchRoundReport, String> {
        collect_at(dir, height, 0, 2, None)
    }
    fn collect_at(
        dir: &Path,
        height: u64,
        view: u64,
        retries: usize,
        timeout_certificate_file: Option<PathBuf>,
    ) -> Result<TransportPeerCertifiedBatchRoundReport, String> {
        let (timeout_ms, phase_ms) = crate::validator_loop::scaled_round_deadlines_ms(
            UNIT_TIMEOUT_MS,
            PEER_VOTE_PHASE_DEADLINE_MS,
            120_000,
            view,
        );
        let root = dir.parent().unwrap();
        let artifacts = root.join("height-1-artifacts");
        let mixed = root.join("early").exists() || (root.join("mixed").exists() && height > 100);
        let batch_file = artifacts.with_extension(format!("{height}.batch"));
        heartbeat(dir, height, &batch_file);
        transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
            data_dir: dir.to_owned(),
            topology_file: root.join("topology.json"),
            batch_kind: Some("transparent".into()),
            batch_file,
            key_file: dir.join(VALIDATOR_KEYS_FILE),
            proposal_key_file: Some(dir.join(VALIDATOR_KEYS_FILE)),
            require_local_proposer: true,
            require_signed_proposal: true,
            allow_peer_failures: false,
            quorum_early_full_propagation: mixed,
            artifact_dir: artifacts.with_extension(format!("{height}")),
            block_height: Some(height),
            view: Some(view),
            timeout_certificate_file,
            timeout_ms,
            send_retries: retries,
            retry_backoff_ms: 50,
            vote_phase_deadline_ms: phase_ms,
            local_apply_before_certified_send: true,
            defer_certified_sends: false,
            commit_processed_dir: None,
            required_parent: None,
        })
    }

    fn read_commit(
        report: &TransportPeerCertifiedBatchRoundReport,
    ) -> postfiat_types::ConsensusV2Commit {
        let cert: serde_json::Value =
            serde_json::from_slice(&fs::read(&report.certification.certificate_file).unwrap())
                .unwrap();
        serde_json::from_value(cert["consensus_v2_commit"].clone()).unwrap()
    }

    fn same_books(f: &VotePhaseRoundFixture, h: u64) {
        let mut tip = None;
        for d in &f.data_dirs {
            let state = status(NodeOptions {
                data_dir: d.clone(),
            })
            .unwrap();
            assert_eq!(state.block_height, h);
            let book = (state.block_tip_hash, state.state_root);
            assert_eq!(&book, tip.get_or_insert_with(|| book.clone()));
        }
        eprintln!("six equal at {h} {tip:?}");
    }

    fn fault(f: &VotePhaseRoundFixture, seat: usize, h: u64, phase: &str, action: &str) {
        let d = &f.data_dirs[seat];
        fs::write(d.join("probe"), []).unwrap();
        fs::write(d.join(format!("{h}-{phase}")), action).unwrap();
    }

    #[test]
    #[ignore = "timed six-validator cases"]
    fn two_lost_answers_make_a_block() {
        if let Some(log) = capture("two_lost_answers_make_a_block") {
            for line in log.lines().filter(|l| l.contains(", load ")) {
                eprintln!("{line}");
            }
            for h in 1..=4 {
                for i in 0..6 {
                    for phase in ["Prepare", "Precommit"] {
                        let suffix =
                            format!("height={h} view=0 phase={phase} validator=validator-{i}");
                        let mut stamps = std::collections::BTreeMap::new();
                        for line in log
                            .lines()
                            .filter(|l| l.starts_with("vote_time") && l.ends_with(&suffix))
                        {
                            let mut fields = line.split_whitespace().skip(1);
                            let event = fields.next().unwrap();
                            let ms = fields
                                .next()
                                .unwrap()
                                .strip_prefix("unix_ms=")
                                .unwrap()
                                .parse::<u64>()
                                .unwrap();
                            stamps.entry(event).or_insert(ms);
                        }
                        if stamps.contains_key("event=sent") {
                            assert!(
                                stamps["event=arrived"] <= stamps["event=signed"]
                                    && stamps["event=signed"] <= stamps["event=sent"]
                            );
                        }
                        if (1..=4).contains(&i) {
                            assert_eq!(stamps.len(), 3, "{suffix}");
                        }
                    }
                }
                assert!(log
                    .lines()
                    .any(|l| l.starts_with("vote_time event=stopped unix_ms=")
                        && l.contains(&format!("height={h} view=0"))));
            }
            assert!(!log.contains("WARN conflicting signed votes"));
            return;
        }
        let _guard = serial();
        let f = fixture();
        start_leader(&f);
        fs::write(f.artifact_dir.with_file_name("early"), []).unwrap();
        for (idx, (phase, action)) in [
            ("Prepare", "drop"),
            ("Precommit", "drop"),
            ("Prepare", "silent"),
            ("Precommit", "silent"),
        ]
        .iter()
        .enumerate()
        {
            let h = idx as u64 + 1;
            for i in [0, 5] {
                fault(&f, i, h, phase, action);
            }
            let begin = Instant::now();
            run_height(&f.data_dirs[h as usize], h);
            let elapsed = begin.elapsed();
            eprintln!(
                "{phase} {action}: {elapsed:?}, load {}",
                fs::read_to_string("/proc/loadavg").unwrap()
            );
            assert!(elapsed < Duration::from_secs(10));
            assert!([0, 5]
                .iter()
                .any(|i| count(&f.data_dirs[*i], h, &format!("ask-{phase}")) >= 2));
            for i in [0, 5] {
                assert!(f.data_dirs[i]
                    .join(format!("{h}-{phase}.answered"))
                    .exists());
            }
            for i in [0, 5] {
                assert!(count(&f.data_dirs[i], h, &format!("ask-{phase}")) <= 2);
            }
            same_books(&f, h);
        }
        // One silent prepare is redundant. After the block, no new request
        // can go out at five seconds and the late packet cannot be counted.
        fault(&f, 0, 5, "Prepare", "silent");
        run_height(&f.data_dirs[5], 5);
        std::thread::sleep(Duration::from_secs(6));
        assert_eq!(count(&f.data_dirs[0], 5, "ask-Prepare"), 1);
    }

    #[test]
    fn other_ways_are_unchanged() {
        let _guard = serial();
        let f = vote_phase_round_fixture("legacy-no-cache", &[]);
        let (result, _, _) = run_vote_phase_round_at(
            &f,
            &RoundSlot {
                proposer_index: f.proposer_index,
                view: 0,
                timeout_certificate_file: None,
                artifact_dir: f.artifact_dir.clone(),
                batch_file: None,
            },
            UNIT_TIMEOUT_MS,
            2,
            50,
            false,
            false,
            PEER_VOTE_PHASE_DEADLINE_MS,
            Duration::from_secs(40),
        );
        assert!(result.unwrap().unwrap().round_ok);
        assert_height_1_final_everywhere(&f);
        let r = Round::new();
        let mut q = r.prepare.clone();
        q.data_dir = r.f.data_dirs[0].clone();
        let mut votes = vec![ask(&q).unwrap()];
        refused(&q);
        for i in [0, 3, 4, 5] {
            let mut delegated = q.clone();
            delegated.data_dir = r.f.data_dirs[if i == 0 { 3 } else { 0 }].clone();
            delegated.to = format!("validator-{i}");
            votes.push(ask(&delegated).unwrap());
        }
        let mut precommit = r.precommit(&votes);
        precommit.data_dir = q.data_dir;
        assert_eq!(ask(&precommit).unwrap().phase, Phase::Precommit);
        refused(&precommit);

        let early = vote_phase_round_fixture("legacy-early", &[]);
        let proposer = &early.data_dirs[early.proposer_index];
        fs::write(proposer.join("probe"), []).unwrap();
        let (result, _, _) = run_vote_phase_round_with_sends(
            &early,
            UNIT_TIMEOUT_MS,
            2,
            50,
            true,
            false,
            PEER_VOTE_PHASE_DEADLINE_MS,
            Duration::from_secs(40),
        );
        assert!(result.unwrap().unwrap().round_ok);
        assert_height_1_final_everywhere(&early);
        assert_eq!(count(proposer, 1, "second-lane"), 0);
        assert_eq!(count(proposer, 1, "observe-conflicts"), 0);
        for d in f
            .data_dirs
            .iter()
            .chain(&early.data_dirs)
            .chain(&r.f.data_dirs)
        {
            assert!(!d.join("consensus-v2-kept-votes").exists());
        }
    }

    fn old_seats(f: &VotePhaseRoundFixture, indices: &[usize]) -> BTreeMap<usize, Child> {
        let old = std::env::var_os("KEPT_OLD_TEST_BIN").expect("old test executable");
        let mut topology = read_topology_file(&f.topology_file).unwrap();
        let mut children = BTreeMap::new();
        // Only the child ports are advertised for these three seats during
        // the run. They also run the proposing code on their own turns.
        for &i in indices {
            let mut child = Command::new(&old)
                .args(["--ignored", "--nocapture", "kept_votes::serve_one_seat"])
                .env("KEPT_VOTE_SEAT", &f.data_dirs[i])
                .stdout(Stdio::piped())
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let port = BufReader::new(child.stdout.as_mut().unwrap())
                .lines()
                .find_map(|line| {
                    line.unwrap()
                        .split_once("seat-port=")
                        .map(|(_, port)| port.parse::<u16>().unwrap())
                })
                .unwrap();
            topology.peers[i].p2p_port = port;
            children.insert(i, child);
        }
        // A child may still be opening the topology during its startup.
        let routed = f.topology_file.with_extension("routed");
        std::fs::write(&routed, serde_json::to_vec(&topology).unwrap()).unwrap();
        std::fs::rename(routed, &f.topology_file).unwrap();
        let source = &f.data_dirs[f.proposer_index];
        let local = status(NodeOptions {
            data_dir: source.clone(),
        })
        .unwrap();
        transport_authenticated_peer_health(source, &topology, &local, 15_000).unwrap();
        children
    }

    fn included(report: &TransportPeerCertifiedBatchRoundReport, indices: &[usize]) {
        let qc = read_commit(report).precommit_qc;
        let voters = qc.votes.voters(&qc.validators).collect::<BTreeSet<_>>();
        for i in indices {
            assert!(
                voters.contains(format!("validator-{i}").as_str()),
                "{voters:?} missed {i}"
            );
        }
    }

    #[test]
    #[ignore = "needs the original validator test binary and both locks"]
    fn a_slow_vote_still_counts() {
        let _guard = serial();
        for (view, retries, phase, delay) in [
            (0, 2, "Precommit", "slow"),
            (0, 2, "Prepare", "execute14"),
            (0, 0, "Precommit", "slow"),
            (0, 0, "Prepare", "execute14"),
            (1, 0, "Precommit", "slow"),
            (1, 0, "Prepare", "execute14"),
            (1, 0, "Prepare", "execute23"),
        ] {
            let f = fixture();
            start_leader(&f);
            let children = old_seats(&f, &[3]);
            fs::write(f.artifact_dir.with_file_name("early"), []).unwrap();
            let dir = &f.data_dirs[1 + view as usize];
            let tc = (view == 1).then(|| empty_timeout(&f));
            if phase == "Precommit" {
                fault(&f, 3, 1, phase, "slow");
            }
            fault(&f, 4, 1, phase, delay);
            fault(&f, 5, 1, phase, "omit");
            let start = Instant::now();
            let report = collect_at(dir, 1, view, retries, tc).unwrap();
            let elapsed = start.elapsed();
            eprintln!(
                "view {view} retries {retries} {phase} {delay} {elapsed:?}, load {}",
                fs::read_to_string("/proc/loadavg").unwrap()
            );
            assert!(elapsed >= Duration::from_secs(if delay == "execute23" { 23 } else { 14 }));
            assert!(report.round_ok);
            assert_eq!(report.certification.view, view);
            let qc = read_commit(&report);
            let votes = if phase == "Prepare" {
                qc.prepare_qc
            } else {
                qc.precommit_qc
            };
            let needed: &[usize] = if phase == "Prepare" { &[4] } else { &[3, 4] };
            for &i in needed {
                assert!(votes
                    .votes
                    .voters(&votes.validators)
                    .any(|id| id == format!("validator-{i}")));
                let d = &f.data_dirs[i];
                assert_eq!(count(d, 1, "execute"), 1);
                assert_eq!(count(d, 1, &format!("ask-{phase}")), 2);
            }
            assert!(!f.data_dirs[3].join("consensus-v2-kept-votes").exists());
            same_books(&f, 1);
            for child in children.into_values() {
                stop(child);
            }
        }
    }

    fn empty_timeout(f: &VotePhaseRoundFixture) -> PathBuf {
        let round = postfiat_types::ConsensusV2Round { height: 1, view: 0 };
        let (domain, committee) = live_consensus_v2_context(&f.data_dirs[2]).unwrap();
        let votes = f
            .data_dirs
            .iter()
            .enumerate()
            .take(5)
            .map(|(i, d)| {
                postfiat_node::create_consensus_v2_timeout_vote(
                    d,
                    round,
                    &d.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{i}"),
                )
                .unwrap()
            })
            .collect();
        let timeout = order::certify_consensus_v2_timeouts(
            &domain,
            &committee,
            round,
            Phase::Precommit,
            votes,
            &order::ConsensusV2QcGraph::default(),
            None,
        )
        .unwrap();
        let path = f.artifact_dir.with_extension("timeout");
        fs::write(
            &path,
            serde_json::to_vec(&BlockTimeoutCertificateFile::from_profile_timeout(
                timeout,
                vec![],
            ))
            .unwrap(),
        )
        .unwrap();
        path
    }

    #[test]
    #[ignore = "three original validators and three current validators"]
    fn old_and_new_together() {
        let _guard = serial();
        let f = fixture();
        start_leader(&f);
        fs::write(f.artifact_dir.with_file_name("mixed"), []).unwrap();
        let mut children = old_seats(&f, &[2, 3, 4]);
        let (_, validators) = live_consensus_v2_context(&f.data_dirs[0]).unwrap();
        let ids = validators.validator_ids();
        for height in 1..=100 {
            let proposer = postfiat_ordering_fast::leader_for_view(&ids, height, 0).unwrap();
            let index = ids.iter().position(|id| id == &proposer).unwrap();
            if let Some(child) = children.get_mut(&index) {
                writeln!(child.stdin.as_mut().unwrap(), "{height}").unwrap();
                // The Rust test runner also prints a message after 60 seconds.
                let reader = BufReader::new(child.stdout.as_mut().unwrap());
                let result = reader
                    .lines()
                    .map(Result::unwrap)
                    .find(|line| line.starts_with("proposed="));
                assert_eq!(result, Some(format!("proposed={height}")));
            } else {
                run_height(&f.data_dirs[index], height);
            }
        }
        same_books(&f, 100);
        for (i, d) in f.data_dirs.iter().enumerate() {
            assert_eq!(
                d.join("consensus-v2-kept-votes").exists(),
                !children.contains_key(&i)
            );
        }
        for i in [0, 1] {
            fault(&f, i, 101, "Prepare", "drop");
        }
        run_height(&f.data_dirs[5], 101);
        for i in [0, 1] {
            assert!(count(&f.data_dirs[i], 101, "ask-Prepare") >= 2);
        }
        same_books(&f, 101);
        fault(&f, 2, 102, "Precommit", "slow");
        fault(&f, 3, 102, "Precommit", "omit");
        included(&run_height(&f.data_dirs[0], 102), &[2]);
        same_books(&f, 102);
        for child in children.into_values() {
            stop(child);
        }
    }

    #[test]
    #[ignore = "profile vote record after both quorums"]
    fn late_profile_prepare_is_recorded() {
        use postfiat_node::block_vote_records::BlockVoteOutcome::{Accepted, Refused};
        let _guard = serial();
        if let Some(log) = capture("late_profile_prepare_is_recorded") {
            let (_, after) = log.split_once("vote_time event=stopped").unwrap();
            assert!(after
                .split("vote_time event=stopped")
                .next()
                .unwrap()
                .lines()
                .any(|l| l.contains("event=sent")
                    && l.contains("phase=Prepare validator=validator-2")));
            assert!(!log.contains("WARN conflicting signed votes"));
            return;
        }
        for (action, outcome) in [("late-prepare", Accepted), ("late-refusal", Refused)] {
            let f = fixture();
            fs::write(f.artifact_dir.with_file_name("early"), []).unwrap();
            fault(&f, 2, 1, "Prepare", action);
            assert!(collect(&f.data_dirs[1], 1).unwrap().certification.round_ok);
            let record = v2_round_vote_record(&f);
            let entry = record
                .entries
                .iter()
                .find(|v| v.validator == "validator-2")
                .unwrap();
            assert_eq!(entry.outcome, outcome, "{entry:?}");
            assert!(entry.answered_after_quorum, "{entry:?}");
            assert_eq!(entry.vote_id.is_some(), outcome == Accepted);
        }
        let f = fixture();
        fs::write(f.artifact_dir.with_file_name("early"), []).unwrap();
        fault(&f, 2, 1, "Prepare", "late");
        fault(&f, 3, 1, "Prepare", "omit");
        assert!(collect(&f.data_dirs[1], 1).unwrap().certification.round_ok);
        assert!(f.data_dirs[2].join("1-Prepare.conflict").exists());
        std::thread::sleep(Duration::from_secs(5));
    }

    #[test]
    #[ignore = "waits for a phase deadline and a late signed reply"]
    fn one_validator_counts_once() {
        let _guard = serial();
        let cases = ["conflict", "reverse", "nil"];
        if let Some(log) = capture("one_validator_counts_once") {
            let mut pairs = log
                .lines()
                .filter_map(|l| l.strip_prefix("WARN conflicting signed votes "));
            for phase in ["Prepare", "Precommit"] {
                for kind in cases {
                    let bytes =
                        fs::read(std::env::temp_dir().join(format!("expected-{phase}-{kind}")))
                            .unwrap();
                    assert_eq!(
                        pairs.next().expect("missing signed evidence").as_bytes(),
                        bytes
                    );
                }
            }
            assert!(pairs.next().is_none(), "duplicate evidence");
            return;
        }
        // A signed conflict after collection closes must not appear in the log.
        let late = fixture();
        fs::write(late.artifact_dir.with_file_name("early"), []).unwrap();
        fault(&late, 2, 1, "Precommit", "late");
        fault(&late, 3, 1, "Precommit", "omit");
        included(&run_height(&late.data_dirs[1], 1), &[2]);
        std::thread::sleep(Duration::from_secs(5));
        assert!(late.data_dirs[2].join("1-Precommit.conflict").exists());

        for phase in ["Prepare", "Precommit"] {
            for kind in ["double", "conflict", "reverse", "nil"] {
                let f = fixture();
                fs::write(f.artifact_dir.with_file_name("early"), []).unwrap();
                fault(&f, 2, 1, phase, kind);
                fault(&f, 3, 1, phase, "omit");
                if kind == "double" {
                    fault(&f, 4, 1, phase, "omit");
                }
                if kind == "conflict" {
                    fault(&f, 4, 1, phase, "gate");
                }
                let result = collect(&f.data_dirs[1], 1);
                if kind == "conflict" {
                    let report = result.unwrap();
                    assert!(report.round_ok);
                    let commit = read_commit(&report);
                    let qc = if phase == "Prepare" {
                        commit.prepare_qc
                    } else {
                        commit.precommit_qc
                    };
                    assert!(qc
                        .votes
                        .voters(&qc.validators)
                        .any(|id| id == "validator-2"));
                } else {
                    let err = result.expect_err("later vote cannot rescue quorum");
                    assert!(err.contains(&phase.to_lowercase()), "{err}");
                    assert!(!f
                        .artifact_dir
                        .with_extension("1")
                        .join("block-certificate.json")
                        .exists());
                }
                let d = &f.data_dirs[2];
                assert!(count(d, 1, &format!("ask-{phase}")) >= 2);
                if kind == "double" {
                    continue;
                }
                let regular = fs::read_dir(d.join("consensus-v2-kept-votes"))
                    .unwrap()
                    .flatten()
                    .map(|p| p.path())
                    .find(|p| p.to_string_lossy().ends_with(&format!(".{phase}.vote")))
                    .unwrap();
                let conflict = d.join(format!("1-{phase}.conflict"));
                let paths = if kind == "conflict" {
                    [regular, conflict]
                } else {
                    [conflict, regular]
                };
                let (domain, committee) = live_consensus_v2_context(d).unwrap();
                let pair = paths.map(|path| {
                    let v: Vote = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                    order::verify_consensus_v2_vote(&domain, &committee, &v).unwrap();
                    v
                });
                fs::write(
                    std::env::temp_dir().join(format!("expected-{phase}-{kind}")),
                    serde_json::to_vec(&pair).unwrap(),
                )
                .unwrap();
            }
        }
    }
}
