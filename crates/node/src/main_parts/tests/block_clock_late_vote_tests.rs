    // Decision 4 of 30 November 2026 on a six-validator local network: blocks
    // carry a time, and the signed votes that reach a round after its
    // certificate closed are carried by a later block.

    fn block_clock_round(
        fleet: &ConsensusV2TransportFleet,
        height: u64,
    ) -> TransportPeerCertifiedBatchRoundReport {
        let ids = fleet.validators.validator_ids();
        let proposer = postfiat_ordering_fast::leader_for_view(&ids, height, 0).expect("leader");
        let proposer_index = ids
            .iter()
            .position(|validator| validator == &proposer)
            .expect("proposer index");
        let proposer_dir = fleet.data_dirs[proposer_index].clone();
        let batch = block_clock_batch(fleet, height);
        transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
            data_dir: proposer_dir.clone(),
            topology_file: fleet.topology_file.clone(),
            batch_kind: Some("transparent".to_string()),
            batch_file: batch,
            key_file: proposer_dir.join(VALIDATOR_KEYS_FILE),
            proposal_key_file: Some(proposer_dir.join(VALIDATOR_KEYS_FILE)),
            require_local_proposer: true,
            require_signed_proposal: true,
            allow_peer_failures: true,
            quorum_early_full_propagation: true,
            artifact_dir: fleet.root.join(format!("height-{height}-artifacts")),
            block_height: Some(height),
            view: Some(0),
            timeout_certificate_file: None,
            timeout_ms: 15_000,
            send_retries: 1,
            retry_backoff_ms: 50,
            vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
            local_apply_before_certified_send: false,
            defer_certified_sends: false,
            commit_processed_dir: None,
            required_parent: None,
        })
        .unwrap_or_else(|error| panic!("round at height {height}: {error}"))
    }

    fn block_clock_batch(fleet: &ConsensusV2TransportFleet, height: u64) -> PathBuf {
        let batch = fleet.root.join(format!("height-{height}.batch.json"));
        if !batch.exists() {
            create_transfer_batch(BatchTransferOptions {
                data_dir: fleet.data_dirs[1].clone(),
                key_file: Some(fleet.data_dirs[0].join("faucet_key.json")),
                to: format!("pf{}", "d".repeat(40)),
                amount: 1_000 + height,
                batch_file: batch.clone(),
            })
            .expect("transfer batch");
        }
        batch
    }

    fn point_validator_at(fleet: &ConsensusV2TransportFleet, validator: &str, port: u16) {
        let mut topology_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&fleet.topology_file).expect("read topology"),
        )
        .expect("parse topology");
        for peer in topology_json["peers"]
            .as_array_mut()
            .expect("topology peers")
            .iter_mut()
        {
            if peer["node_id"] == validator {
                peer["p2p_port"] = serde_json::json!(port);
            }
        }
        std::fs::write(
            &fleet.topology_file,
            serde_json::to_vec_pretty(&topology_json).expect("serialize topology"),
        )
        .expect("write topology");
    }

    /// A voter's answer to a proposal for `height` built from `proposal`.
    fn block_clock_vote_on(
        fleet: &ConsensusV2TransportFleet,
        voter_index: usize,
        height: u64,
        proposal: &BlockProposalFile,
        label: &str,
    ) -> io::Result<BlockVoteFile> {
        let voter_dir = fleet.data_dirs[voter_index].clone();
        let proposal_file = fleet.root.join(format!("refused-{label}.proposal.json"));
        std::fs::write(
            &proposal_file,
            serde_json::to_vec_pretty(proposal).expect("serialize proposal"),
        )
        .expect("write proposal");
        create_block_vote(BlockVoteOptions {
            data_dir: voter_dir.clone(),
            verify_block_log: false,
            key_file: voter_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some(format!("validator-{voter_index}")),
            batch_file: Some(block_clock_batch(fleet, height)),
            proposal_file: Some(proposal_file),
            timeout_certificate_file: None,
            block_height: Some(height),
            vote_file: fleet.root.join(format!("refused-{label}.vote.json")),
        })
    }

    #[test]
    fn six_validators_carry_a_slow_validators_late_votes_on_chain() {
        let _guard = CONSENSUS_V2_TRANSPORT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        prewarm_shielded_verifier_cache("block clock late vote test").expect("prewarm");
        // Consensus v2 from block 2 in this fleet; the block clock with it.
        let fleet =
            consensus_v2_transport_fleet_with_block_clock("block-clock-late-votes", 6, None, Some(2));
        let ids = fleet.validators.validator_ids();
        // validator-0 proposes height 6; validator-2 proposes height 2 only.
        let slow = "validator-0";
        let off = "validator-2";
        for height in 1..=5 {
            assert_ne!(
                postfiat_ordering_fast::leader_for_view(&ids, height, 0).expect("leader"),
                slow
            );
        }
        let slow_index = 0;
        let off_index = 2;

        // Every reply from the slow validator reaches the others 1.5 s late,
        // so a quorum of five always forms without it. What it sends itself
        // (its attendance votes) goes straight out.
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let slow_port = fleet.listeners[slow_index]
            .local_addr()
            .expect("slow validator port")
            .port();
        let proxy_port =
            spawn_delayed_transport_proxy(slow_port, Duration::from_millis(1_500), stop.clone());
        point_validator_at(&fleet, slow, proxy_port);

        let mut handles = Vec::new();
        for (index, data_dir) in fleet.data_dirs.iter().enumerate() {
            let data_dir = data_dir.clone();
            let topology_file = fleet.topology_file.clone();
            let listener = fleet.listeners[index]
                .try_clone()
                .expect("clone reserved listener");
            let stop = stop.clone();
            handles.push(std::thread::spawn(move || {
                crate::transport_runtime::transport_validator_serve_inner(
                    data_dir.clone(),
                    topology_file,
                    data_dir.join(VALIDATOR_KEYS_FILE),
                    data_dir.join("block-clock-transport-votes"),
                    Some("127.0.0.1".to_string()),
                    10_000,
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
                    false,
                    &mut Some(listener),
                    &stop,
                )
            }));
        }
        let settle = || {
            crate::transport_runtime::wait_for_pending_block_vote_records();
            crate::transport_runtime::wait_for_pending_attendance_broadcasts();
        };

        // Heights 1 to 3, every validator up. The slow validator applies each
        // block from the round's delivery, finds its vote in no certificate,
        // and sends its own attendance vote to every validator.
        for height in 1..=3 {
            let _ = block_clock_round(&fleet, height);
            settle();
        }

        // Finding 2: the pool keeps only real votes, each from its own signer.
        let voter_index = 1;
        let voter_dir = fleet.data_dirs[voter_index].clone();
        let pool = postfiat_node::block_clock::read_late_vote_pool(&voter_dir).expect("pool");
        let real = pool
            .iter()
            .find(|vote| vote.block_height == 3 && vote.validator == slow)
            .expect("the slow validator's vote for block 3 reached validator-1")
            .clone();
        std::fs::remove_file(
            voter_dir
                .join(postfiat_node::block_clock::LATE_VOTE_POOL_DIR)
                .join(format!("h{:020}-{slow}.json", 3)),
        )
        .expect("clear the pool entry");
        let mut forged = real.clone();
        let flipped = if forged.signature_hex.starts_with('0') { "1" } else { "0" };
        forged.signature_hex.replace_range(0..1, flipped);
        assert_eq!(
            postfiat_node::block_clock::admit_late_votes_to_pool(&voter_dir, Some(slow), &[forged])
                .expect("admit forged"),
            0,
            "a forged vote is not kept"
        );
        let mut above_tip = real.clone();
        above_tip.block_height = 4;
        assert_eq!(
            postfiat_node::block_clock::admit_late_votes_to_pool(&voter_dir, Some(slow), &[above_tip])
                .expect("admit above the tip"),
            0
        );
        assert!(
            postfiat_node::block_clock::admit_late_votes_to_pool(
                &voter_dir,
                Some("validator-3"),
                std::slice::from_ref(&real)
            )
            .is_err(),
            "a validator relays only its own votes"
        );
        assert_eq!(
            postfiat_node::block_clock::admit_late_votes_to_pool(
                &voter_dir,
                Some(slow),
                std::slice::from_ref(&real)
            )
            .expect("admit the real vote"),
            1,
            "the forged vote did not take the real one's place"
        );

        // Voters refuse a block whose time or late votes break a rule
        // (validator-1 votes; validator-4 proposes height 4).
        let baseline = propose_batch(BatchProposalOptions {
            data_dir: voter_dir.clone(),
            verify_block_log: false,
            batch_kind: Some("transparent".to_string()),
            batch_file: block_clock_batch(&fleet, 4),
            proposal_file: fleet.root.join("baseline-height-4.proposal.json"),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
        .expect("baseline proposal for height 4");
        assert_eq!(baseline.late_votes, vec![real.clone()]);
        let parent_time = NodeStore::new(&voter_dir)
            .read_blocks_window(Some(3), 1)
            .expect("read block 3")[0]
            .header
            .block_time_ms
            .expect("block 3 has a time");
        let mut cases: Vec<(&str, BlockProposalFile, &str)> = Vec::new();
        let mut bad = baseline.clone();
        let signature = &mut bad.late_votes[0].signature_hex;
        let flipped = if signature.starts_with('0') { "1" } else { "0" };
        signature.replace_range(0..1, flipped);
        cases.push(("forged", bad, "does not verify"));
        let mut bad = baseline.clone();
        bad.late_votes.push(real.clone());
        cases.push(("duplicated", bad, "duplicated or not in height and validator order"));
        let mut bad = baseline.clone();
        bad.late_votes[0].block_height = 4;
        cases.push(("wrong-height-current", bad, "outside the 64-block span of block 4"));
        let mut bad = baseline.clone();
        bad.late_votes[0].block_height = 2;
        cases.push(("wrong-height-earlier", bad, "already carried by block 3"));
        let mut bad = baseline.clone();
        bad.late_votes[0].validator = "validator-9".to_string();
        cases.push(("non-member", bad, "not in the validator set of block 3"));
        let mut bad = baseline.clone();
        bad.block_time_ms = Some(parent_time);
        cases.push(("time-not-after-parent", bad, "is not after its parent's time"));
        let mut bad = baseline.clone();
        bad.block_time_ms = Some(postfiat_node::block_clock::unix_now_ms() + 60_000);
        cases.push(("time-too-far-ahead", bad, "ms ahead of this validator's clock"));
        let mut bad = baseline.clone();
        bad.block_time_ms = None;
        bad.late_votes.clear();
        cases.push(("time-missing", bad, "omits its block time"));
        for (label, proposal, expected) in &cases {
            let error = block_clock_vote_on(&fleet, voter_index, 4, proposal, label)
                .expect_err("a voter must refuse this block");
            eprintln!("REFUSED {label}: {error}");
            assert!(error.to_string().contains(expected), "{label}: {error}");
        }

        // Height 4 with everyone up; height 5 with validator-2 switched off,
        // so the quorum of five now needs the slow validator.
        let _ = block_clock_round(&fleet, 4);
        settle();
        let closed_port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .expect("pick a closed port")
            .port();
        point_validator_at(&fleet, off, closed_port);
        clear_transport_vote_stream_pool_for_test(&fleet.topology_file)
            .expect("close persistent streams");
        let _ = block_clock_round(&fleet, 5);
        settle();
        // Height 6 (proposed by the slow validator itself) more than 30 s
        // later, and height 7: with six validators f + 1 = 2, so height 5's
        // window closes once both 30 s and two more blocks have passed.
        std::thread::sleep(Duration::from_millis(postfiat_types::DEFAULT_LATE_VOTE_WINDOW_MS + 1_000));
        let _ = block_clock_round(&fleet, 6);
        settle();
        let _ = block_clock_round(&fleet, 7);
        settle();

        clear_transport_vote_stream_pool_for_test(&fleet.topology_file)
            .expect("close persistent streams");
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        for handle in handles {
            let _ = handle.join();
        }

        // The chain, as validator-1 holds it.
        let blocks = NodeStore::new(&fleet.data_dirs[1])
            .read_blocks()
            .expect("read blocks")
            .blocks;
        assert_eq!(blocks.len(), 7);
        let mut previous_time = 0;
        for block in &blocks {
            let header = &block.header;
            let carried = header
                .late_votes
                .iter()
                .map(|vote| (vote.block_height, vote.validator.clone()))
                .collect::<Vec<_>>();
            eprintln!(
                "BLOCK {} time_ms={:?} certificate={:?} late_votes={:?}",
                header.height,
                header.block_time_ms,
                header
                    .certificate
                    .votes.legacy().unwrap()
                    .iter()
                    .map(|vote| vote.validator.as_str())
                    .collect::<Vec<_>>(),
                carried
            );
            if header.height == 1 {
                assert_eq!(header.block_time_ms, None, "before the block clock");
                continue;
            }
            let time = header.block_time_ms.expect("every block from 2 carries a time");
            assert!(time > previous_time, "block {} time {time}", header.height);
            previous_time = time;
            let expected = match header.height {
                // Block 1 has no time: nothing for it can be carried.
                2 => vec![],
                3..=5 => vec![(header.height - 1, slow.to_string())],
                // The slow validator was in block 5's certificate.
                _ => vec![],
            };
            assert_eq!(carried, expected, "block {}", header.height);
        }

        // The attendance read, from blocks alone, on two validators.
        let attendance =
            postfiat_node::block_clock::block_attendance(&fleet.data_dirs[1], 2, Some(4))
                .expect("attendance 2..=4");
        eprintln!(
            "ATTENDANCE 2..=4 {}",
            serde_json::to_string(&attendance.validators).expect("json")
        );
        for row in &attendance.validators {
            assert_eq!(row.member_blocks, 3, "{row:?}");
            assert_eq!(row.present_bps, 10_000, "{row:?}");
            if row.validator == slow {
                assert_eq!((row.in_certificate, row.late_on_chain, row.absent), (0, 3, 0));
                assert_eq!(row.on_time_bps, 0);
            } else {
                assert_eq!((row.in_certificate, row.late_on_chain, row.absent), (3, 0, 0));
                assert_eq!(row.on_time_bps, 10_000);
            }
        }
        let all = postfiat_node::block_clock::block_attendance(&fleet.data_dirs[1], 2, Some(6))
            .expect("attendance 2..=6");
        eprintln!(
            "ATTENDANCE 2..=6 {}",
            serde_json::to_string(&all.validators).expect("json")
        );
        let row = |validator: &str| {
            all.validators
                .iter()
                .find(|row| row.validator == validator)
                .expect("validator row")
                .clone()
        };
        let slow_row = row(slow);
        assert_eq!(
            (slow_row.in_certificate, slow_row.late_on_chain, slow_row.pending, slow_row.absent),
            (2, 3, 0, 0)
        );
        assert_eq!(slow_row.present_bps, 10_000);
        assert_eq!(slow_row.on_time_bps, 4_000);
        // Off at heights 5 to 7: absent at 5 (31 s and two blocks later),
        // pending at 6 (one block later only).
        let off_row = row(off);
        assert_eq!(
            (off_row.in_certificate, off_row.late_on_chain, off_row.pending, off_row.absent),
            (3, 0, 1, 1)
        );
        assert_eq!(off_row.present_bps, 7_500);
        let height_5 = &all.heights[3];
        assert!(height_5.window_closed);
        assert_eq!(height_5.absent, vec![off.to_string()]);
        let height_6 = &all.heights[4];
        assert!(!height_6.window_closed);
        assert_eq!(height_6.pending, vec![off.to_string()]);
        let elsewhere =
            postfiat_node::block_clock::block_attendance(&fleet.data_dirs[4], 2, Some(6))
                .expect("attendance on validator-4");
        assert_eq!(elsewhere.validators, all.validators);

        // Every stored block replays: hashes, certificates, times, late votes.
        for (index, data_dir) in fleet.data_dirs.iter().enumerate() {
            if index == off_index {
                continue;
            }
            verify_blocks(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .unwrap_or_else(|error| panic!("verify-blocks on validator-{index}: {error}"));
        }
        std::fs::remove_dir_all(&fleet.root).expect("cleanup block clock fleet");
    }

    /// Finding 8: view 0 forms a prepare QC for block A (with its time and
    /// late-votes root inside the block id) and then fails. View 1 must carry
    /// A with the very same fields. Its leader lost its own copy of them, so
    /// it fetches them from a peer, checked against the root the timeout
    /// certificate names.
    #[test]
    fn a_view_change_on_a_block_clock_chain_re_proposes_the_locked_block_with_its_fields() {
        let _guard = CONSENSUS_V2_TRANSPORT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        VOTE_PHASE_FIXTURE_BLOCK_CLOCK.with(|cell| cell.set(Some(1)));
        let late = ProxyVote::Forward(Duration::from_secs(5));
        let forward = ProxyVote::Forward(Duration::ZERO);
        let fixture = vote_phase_round_fixture(
            "view-1-block-clock",
            &[(2, forward, late), (3, forward, late)],
        );
        VOTE_PHASE_FIXTURE_BLOCK_CLOCK.with(|cell| cell.set(None));
        let (result, _, _) = run_vote_phase_round_with_sends(
            &fixture,
            UNIT_TIMEOUT_MS,
            UNIT_SEND_RETRIES,
            UNIT_RETRY_BACKOFF_MS,
            true,
            false,
            3_000,
            Duration::from_secs(30),
        );
        result
            .expect("view-0 round still running")
            .expect_err("view 0 misses its precommit quorum");
        let view_0: BlockProposalFile = read_transport_json_file(
            &fixture.artifact_dir.join("block-proposal.json"),
            "view-0 proposal",
        )
        .expect("view-0 proposal");
        let view_0_time = view_0.block_time_ms.expect("view 0 carries a time");
        let block_a = fixture.artifact_dir.with_extension("batch.json");
        spawn_vote_phase_validator(
            fixture.data_dirs[fixture.proposer_index].clone(),
            fixture.topology_file.clone(),
            fixture
                .proposer_listener
                .try_clone()
                .expect("clone proposer listener"),
        );
        let dir = fixture.artifact_dir.with_extension("view-1");
        let (votes, refused) = timeout_votes(&fixture, &[0, 1, 2, 3, 4, 5], 0, &dir);
        assert_eq!(votes.len(), 6, "{refused:?}");
        let certificate = timeout_certificate(&fixture, 0, votes, &dir).expect("certificate");
        let leader = height_1_leader(&fixture, 1);
        let leader_dir = fixture.data_dirs[leader].clone();
        // The view-1 leader lost what it kept; a peer still has it.
        let _ = std::fs::remove_dir_all(
            leader_dir.join(postfiat_node::block_clock::BLOCK_CLOCK_FIELDS_DIR),
        );
        // Wait out the time a fresh proposal would have used, so a re-proposal
        // with a new time could not pass for the old one.
        std::thread::sleep(Duration::from_millis(20));
        let (result, _, _) = run_vote_phase_round_at(
            &fixture,
            &RoundSlot {
                proposer_index: leader,
                view: 1,
                timeout_certificate_file: Some(certificate),
                artifact_dir: dir.join("with-a"),
                batch_file: Some(block_a),
            },
            UNIT_TIMEOUT_MS,
            UNIT_SEND_RETRIES,
            UNIT_RETRY_BACKOFF_MS,
            true,
            false,
            PEER_VOTE_PHASE_DEADLINE_MS,
            Duration::from_secs(40),
        );
        let report = result
            .expect("view-1 round still running")
            .expect("view 1 certifies block A");
        assert!(report.round_ok, "{:?}", report.send_failures);
        assert_height_1_final_everywhere(&fixture);
        let block = NodeStore::new(&fixture.data_dirs[0])
            .read_blocks_window(Some(1), 1)
            .expect("read block 1")
            .remove(0);
        eprintln!(
            "VIEW CHANGE: view-0 time {view_0_time}, committed block 1 at view {} time {:?}",
            block.header.view, block.header.block_time_ms
        );
        assert_eq!(block.header.view, 1);
        assert_eq!(block.header.block_time_ms, Some(view_0_time));
        assert_eq!(block.header.late_votes, view_0.late_votes);
        assert!(
            leader_dir
                .join(postfiat_node::block_clock::BLOCK_CLOCK_FIELDS_DIR)
                .exists(),
            "the leader fetched the fields from a peer"
        );
        clear_transport_vote_stream_pool_for_test(&fixture.topology_file)
            .expect("close persistent streams");
    }

    /// Re-check item 3: a later view's proposer asks every peer at once for
    /// the locked block's fields, with one deadline. Four of five peers hang
    /// (accept and never answer, ahead of the good one in topology order);
    /// one by one with 2 s + 2 s each would take 16 s.
    #[test]
    fn fetching_block_clock_fields_asks_all_peers_at_once_with_one_deadline() {
        let _guard = CONSENSUS_V2_TRANSPORT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fleet =
            consensus_v2_transport_fleet_with_block_clock("block-clock-fields-fetch", 6, None, Some(2));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        for index in 1..=4 {
            let port = spawn_hanging_transport_peer(stop.clone());
            point_validator_at(&fleet, &format!("validator-{index}"), port);
        }
        let holder = fleet.data_dirs[5].clone();
        let fields = postfiat_node::block_clock::BlockClockFields {
            block_height: 3,
            block_time_ms: 1_796_000_000_000,
            late_votes: Vec::new(),
        };
        let root = postfiat_node::block_clock::keep_block_clock_fields(&holder, &fields)
            .expect("the holder keeps the fields");
        let listener = fleet.listeners[5].try_clone().expect("listener");
        let topology_file = fleet.topology_file.clone();
        let serve_stop = stop.clone();
        let server = std::thread::spawn(move || {
            let _ = crate::transport_runtime::transport_validator_serve_inner(
                holder.clone(),
                topology_file,
                holder.join(VALIDATOR_KEYS_FILE),
                holder.join("fetch-votes"),
                Some("127.0.0.1".to_string()),
                100,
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
                false,
                &mut Some(listener),
                &serve_stop,
            );
        });
        let asker = fleet.data_dirs[0].clone();
        let topology = read_topology_file(&fleet.topology_file).expect("topology");
        let local_status = status(NodeOptions {
            data_dir: asker.clone(),
        })
        .expect("status");
        let started = Instant::now();
        crate::transport_runtime::fetch_block_clock_fields_by_root(
            &asker,
            &topology,
            &local_status,
            3,
            &root,
            3_000,
        )
        .expect("the good peer answers");
        let elapsed = started.elapsed();
        eprintln!("FETCH with 4 hanging peers of 5: {} ms", elapsed.as_millis());
        assert!(elapsed < Duration::from_millis(3_000), "{elapsed:?}");
        assert_eq!(
            postfiat_node::block_clock::remembered_block_clock_fields(&asker, 3, &root)
                .expect("read")
                .expect("kept"),
            fields
        );
        // Nobody holds another root: the whole ask ends at the deadline.
        let started = Instant::now();
        let error = crate::transport_runtime::fetch_block_clock_fields_by_root(
            &asker,
            &topology,
            &local_status,
            3,
            &"c".repeat(96),
            3_000,
        )
        .expect_err("no peer has it");
        let elapsed = started.elapsed();
        eprintln!("FETCH nobody holds it: {} ms ({error})", elapsed.as_millis());
        assert!(elapsed < Duration::from_millis(4_000), "{elapsed:?}");
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = server.join();
        std::fs::remove_dir_all(&fleet.root).expect("cleanup");
    }
