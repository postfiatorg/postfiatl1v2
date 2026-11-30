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
        // A new chain: the block clock is on from block 1.
        let fleet =
            consensus_v2_transport_fleet_with_block_clock("block-clock-late-votes", 6, None, Some(1));
        let ids = fleet.validators.validator_ids();
        // validator-0 proposes no block below height 6, so it never puts its
        // own vote in a certificate here; validator-2 proposes height 2 only.
        let slow = "validator-0";
        let off = "validator-2";
        for height in 1..=5 {
            assert_ne!(
                postfiat_ordering_fast::leader_for_view(&ids, height, 0).expect("leader"),
                slow
            );
        }
        assert_ne!(
            postfiat_ordering_fast::leader_for_view(&ids, 5, 0).expect("leader"),
            off
        );
        let slow_index = 0;
        let off_index = 2;

        // Every reply from the slow validator reaches the others 1.5 s late,
        // so a quorum of five always forms without it.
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
                    Some(listener),
                    &stop,
                )
            }));
        }

        // Heights 1 to 3, every validator up. Each round returns at quorum;
        // the slow vote arrives afterwards and is relayed before the next
        // round, as on an idle chain between heartbeat blocks.
        for height in 1..=3 {
            let report = block_clock_round(&fleet, height);
            assert!(
                !report
                    .certification
                    .validators
                    .is_empty(),
                "height {height}"
            );
            crate::transport_runtime::wait_for_pending_block_vote_records();
        }

        // Voters refuse a block whose time or late votes break a rule
        // (validator-1 votes; validator-4 proposes height 4).
        let voter_index = 1;
        let baseline = propose_batch(BatchProposalOptions {
            data_dir: fleet.data_dirs[voter_index].clone(),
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
        assert_eq!(baseline.late_votes.len(), 1, "{:?}", baseline.late_votes);
        let slow_late_vote = baseline.late_votes[0].clone();
        assert_eq!(
            (slow_late_vote.block_height, slow_late_vote.vote.validator.as_str()),
            (3, slow)
        );
        let parent_time = NodeStore::new(&fleet.data_dirs[voter_index])
            .read_blocks_window(Some(3), 1)
            .expect("read block 3")[0]
            .header
            .block_time_ms
            .expect("block 3 has a time");
        let counted_vote = NodeStore::new(&fleet.data_dirs[voter_index])
            .read_blocks_window(Some(3), 1)
            .expect("read block 3")[0]
            .header
            .certificate
            .votes[0]
            .clone();
        let mut cases: Vec<(&str, BlockProposalFile, &str)> = Vec::new();
        let mut forged = baseline.clone();
        let signature = &mut forged.late_votes[0].vote.signature_hex;
        let flipped = if signature.starts_with('0') { "1" } else { "0" };
        signature.replace_range(0..1, flipped);
        cases.push(("forged", forged, "does not verify"));
        let mut duplicated = baseline.clone();
        duplicated.late_votes.push(slow_late_vote.clone());
        cases.push(("duplicated", duplicated, "duplicated or not in height and validator order"));
        let mut same_height = baseline.clone();
        same_height.late_votes[0].block_height = 4;
        cases.push(("wrong-height-current", same_height, "outside the 16-block window"));
        let mut earlier_height = baseline.clone();
        earlier_height.late_votes[0].block_height = 2;
        cases.push(("wrong-height-earlier", earlier_height, "already carried by block 3"));
        let mut non_member = baseline.clone();
        non_member.late_votes[0].vote.validator = "validator-9".to_string();
        cases.push(("non-member", non_member, "not in the validator set of block 3"));
        let mut already_counted = baseline.clone();
        already_counted.late_votes[0].vote = counted_vote;
        cases.push(("already-counted", already_counted, "already in that block's certificate"));
        let mut not_after_parent = baseline.clone();
        not_after_parent.block_time_ms = Some(parent_time);
        cases.push(("time-not-after-parent", not_after_parent, "is not after its parent's time"));
        let mut far_future = baseline.clone();
        far_future.block_time_ms = Some(postfiat_node::block_clock::unix_now_ms() + 60_000);
        cases.push(("time-too-far-ahead", far_future, "ms ahead of this validator's clock"));
        let mut no_time = baseline.clone();
        no_time.block_time_ms = None;
        no_time.late_votes.clear();
        cases.push(("time-missing", no_time, "omits its block time"));
        for (label, proposal, expected) in &cases {
            let error = block_clock_vote_on(&fleet, voter_index, 4, proposal, label)
                .expect_err("a voter must refuse this block");
            eprintln!("REFUSED {label}: {error}");
            assert!(error.to_string().contains(expected), "{label}: {error}");
        }

        // Height 4 with everyone up; height 5 with validator-2 switched off,
        // so the quorum of five now needs the slow validator.
        let _ = block_clock_round(&fleet, 4);
        crate::transport_runtime::wait_for_pending_block_vote_records();
        let closed_port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .expect("pick a closed port")
            .port();
        point_validator_at(&fleet, off, closed_port);
        clear_transport_vote_stream_pool_for_test(&fleet.topology_file)
            .expect("close persistent streams");
        let _ = block_clock_round(&fleet, 5);
        crate::transport_runtime::wait_for_pending_block_vote_records();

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
        assert_eq!(blocks.len(), 5);
        let mut previous_time = 0;
        for block in &blocks {
            let header = &block.header;
            let time = header.block_time_ms.expect("every block carries a time");
            assert!(time > previous_time, "block {} time {time}", header.height);
            previous_time = time;
            let carried = header
                .late_votes
                .iter()
                .map(|late_vote| (late_vote.block_height, late_vote.vote.validator.clone()))
                .collect::<Vec<_>>();
            eprintln!(
                "BLOCK {} time_ms={} certificate={:?} late_votes={:?}",
                header.height,
                time,
                header
                    .certificate
                    .votes
                    .iter()
                    .map(|vote| vote.validator.as_str())
                    .collect::<Vec<_>>(),
                carried
            );
            if header.height == 1 {
                assert!(carried.is_empty());
            } else {
                assert_eq!(carried, vec![(header.height - 1, slow.to_string())]);
            }
            assert_eq!(
                postfiat_node::block_clock::counted_in_certificate(block, slow),
                header.height == 5,
                "the slow validator is in the certificate only once its vote is needed"
            );
        }

        // The attendance read, from blocks alone, on two validators.
        let attendance =
            postfiat_node::block_clock::block_attendance(&fleet.data_dirs[1], 1, Some(4))
                .expect("attendance 1..=4");
        eprintln!(
            "ATTENDANCE 1..=4 {}",
            serde_json::to_string(&attendance.validators).expect("json")
        );
        for row in &attendance.validators {
            assert_eq!(row.member_blocks, 4, "{row:?}");
            assert_eq!(row.present_bps, 10_000, "{row:?}");
            if row.validator == slow {
                assert_eq!((row.in_certificate, row.late_on_chain, row.absent), (0, 4, 0));
            } else {
                assert_eq!((row.in_certificate, row.late_on_chain, row.absent), (4, 0, 0));
            }
        }
        let with_outage =
            postfiat_node::block_clock::block_attendance(&fleet.data_dirs[1], 1, Some(5))
                .expect("attendance 1..=5");
        eprintln!(
            "ATTENDANCE 1..=5 {}",
            serde_json::to_string(&with_outage.validators).expect("json")
        );
        let row = |validator: &str| {
            with_outage
                .validators
                .iter()
                .find(|row| row.validator == validator)
                .expect("validator row")
                .clone()
        };
        let slow_row = row(slow);
        assert_eq!((slow_row.in_certificate, slow_row.late_on_chain, slow_row.absent), (1, 4, 0));
        assert_eq!(slow_row.present_bps, 10_000);
        let off_row = row(off);
        assert_eq!((off_row.in_certificate, off_row.late_on_chain, off_row.absent), (4, 0, 1));
        assert_eq!(off_row.present_bps, 8_000);
        assert_eq!(with_outage.heights[4].absent, vec![off.to_string()]);
        let elsewhere =
            postfiat_node::block_clock::block_attendance(&fleet.data_dirs[4], 1, Some(5))
                .expect("attendance on validator-4");
        assert_eq!(elsewhere.validators, with_outage.validators);
        assert_eq!(elsewhere.heights, with_outage.heights);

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
