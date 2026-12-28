use super::fastpay_payment_safety::{
    active_fastpay_certify, active_fastpay_fixture_with_accounts, active_fastpay_transfer,
};
use super::*;
use postfiat_storage::transactional::test_ledger_faults::LedgerFault;

// The voter batch-service ack reads full status. The local proposer returns
// the read summary published by the commit.
fn postcommit_status(role: &str, dir: PathBuf) -> StatusReport {
    let options = NodeOptions { data_dir: dir };
    if role == "voter" {
        crate::status(options)
    } else {
        crate::read_status(options)
    }
    .unwrap()
}

// Populate the scratch mempool without admitting a transaction inside the
// measured interval. The profile starts with a transaction ready for a block.
fn seed_transfer(dir: &Path, batch: &Path, receipt_ids: &[String]) {
    let batch = read_batch_file(batch).unwrap();
    assert_eq!(batch.transactions.len(), 1);
    assert_eq!(receipt_ids.len(), 1);
    let mut mempool = MempoolState::empty();
    mempool.pending.push(MempoolEntry::new(
        &receipt_ids[0],
        batch.transactions[0].clone(),
    ));
    NodeStore::new(dir).write_mempool(&mempool).unwrap();
}

fn select_transfer(dir: &Path, expected: &Path) {
    let selected = create_mempool_batch_with_max_bytes_retaining_pending(
        MempoolBatchOptions {
            data_dir: dir.to_owned(),
            batch_file: dir.join("profile-selected-batch.json"),
            max_transactions: 1,
        },
        None,
    )
    .unwrap();
    assert_eq!(selected, read_batch_file(expected).unwrap());
}

// The measured child hands its reads from one request to the next only while
// no other file of its database is closed after writing. This process keeps
// the database it closed last open for its own next request, and any test
// running beside this one closes it at an unknown moment by opening a store,
// which costs the child one cold read. Opening a scratch store here closes it
// before the child starts.
fn release_idle_reads(store: &NodeStore, root: &Path) {
    drop(
        store
            .open_transactional_store_at(root.join("idle-reads-release"))
            .unwrap(),
    );
}

/// Start each measured role in a fresh validator process. In particular the
/// voter cannot inherit the proposer's execution result or a redb handle.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "cross-request read reuse requires a local Linux inode watch"
)]
fn block_work_is_constant_as_the_ledger_grows() {
    for accounts in [0, 128, 2048] {
        // A Linux tmpfs supports the inode watch even on container overlay roots.
        let unique = unique_test_dir("postfiat-block-work");
        let root = Path::new("/dev/shm").join(unique.file_name().unwrap());
        let (root, dirs, owner) = active_fastpay_fixture_with_accounts(root, accounts);
        let source = &dirs[0];
        let cert = active_fastpay_transfer(&dirs, &owner);
        owned_apply_v3(
            NodeOptions {
                data_dir: source.clone(),
            },
            &serde_json::to_string(&cert).unwrap(),
            "validator-0",
        )
        .unwrap();
        let batch = root.join("anchor-batch.json");
        let make_batch = |file: &Path, amount| {
            create_transfer_batch(BatchTransferOptions {
                data_dir: source.clone(),
                key_file: None,
                to: "pf0123456789abcdef0123456789abcdef01234567".into(),
                amount,
                batch_file: file.to_owned(),
            })
            .unwrap();
        };
        make_batch(&batch, postfiat_execution::ACCOUNT_RESERVE + 10);
        let (certificate, proposal) = active_fastpay_certify(source, &root, batch.clone());
        assert_eq!(proposal.fastpay_pre_state_effects.len(), 1);
        for dir in &dirs[..2] {
            apply_batch(ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: batch.clone(),
                certificate_file: Some(certificate.clone()),
            })
            .unwrap();
        }
        let batch = root.join("measured-batch.json");
        make_batch(&batch, postfiat_execution::ACCOUNT_RESERVE + 11);
        let (_, honest) = active_fastpay_certify(source, &root, batch.clone());
        let voter_store = NodeStore::new(&dirs[1]);
        let genesis = voter_store.read_genesis().unwrap();
        let mut wrong_root = honest.clone();
        wrong_root.signature = None;
        wrong_root.state_root = "00".repeat(48);
        let wrong_file = root.join("wrong-root.json");
        write_block_proposal_file(&wrong_file, &wrong_root).unwrap();
        assert!(crate::block_vote_target(
            &voter_store,
            &genesis,
            Some(&batch),
            Some(&wrong_file),
            None,
            Some(honest.block_height)
        )
        .is_err());
        // A rejected peer root cannot enter the cache. Rebuilding the real
        // proposal immediately afterwards must still validate.
        crate::block_vote_target(
            &voter_store,
            &genesis,
            Some(&batch),
            Some(&root.join("proposal.json")),
            None,
            Some(honest.block_height),
        )
        .unwrap();
        let mut passed = true;
        for (role, dir) in [("voter", &dirs[1]), ("proposer", source)] {
            let parent = NodeStore::new(dir);
            let before = parent.read_block_ledger().unwrap();
            release_idle_reads(&parent, &root);
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "tests::block_ledger_work::measure_role",
                    "--nocapture",
                ])
                .env("POSTFIAT_BLOCK_WORK_FIXTURE", &root)
                .env("POSTFIAT_BLOCK_WORK_STORE", dir)
                .env("POSTFIAT_BLOCK_WORK_ROLE", role)
                .output()
                .unwrap();
            let details = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            println!("{accounts} extra accounts, {role}: {details}");
            passed &= output.status.success();
            if output.status.success() {
                let after = parent.read_block_ledger().unwrap();
                assert_ne!(*before, *after, "child committed a transfer");
                assert_eq!(*after, parent.read_ledger().unwrap());
                let stored = parent
                    .transactional_store()
                    .unwrap()
                    .current_state_raw("ledger")
                    .unwrap()
                    .unwrap();
                assert_eq!(stored, serde_json::to_vec(after.as_ref()).unwrap());
                crate::fastpay_recovery_node::assert_fastpay_sidecar_matches_ledger(dir, &after);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
        assert!(
            passed,
            "role counters differed at {accounts} extra accounts"
        );
    }
}

#[test]
fn committing_first_of_two_valid_proposals_recomputes_its_root() {
    let (root, dirs, _) = super::fastpay_payment_safety::active_fastpay_fixture();
    let dir = &dirs[0];
    let store = NodeStore::new(dir);
    let genesis = store.read_genesis().unwrap();
    let batch_a = root.join("a.json");
    let batch_b = root.join("b.json");
    for (batch, extra) in [(&batch_a, 10), (&batch_b, 11)] {
        create_transfer_batch(BatchTransferOptions {
            data_dir: dir.clone(),
            key_file: None,
            to: "pf0123456789abcdef0123456789abcdef01234567".into(),
            amount: postfiat_execution::ACCOUNT_RESERVE + extra,
            batch_file: batch.clone(),
        })
        .unwrap();
    }
    let (certificate, a) = active_fastpay_certify(dir, &root, batch_a.clone());
    let b_file = root.join("competing-proposal.json");
    let b = propose_batch(BatchProposalOptions {
        data_dir: dir.clone(),
        verify_block_log: false,
        batch_kind: None,
        batch_file: batch_b.clone(),
        proposal_file: b_file.clone(),
        view: Some(a.view),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .unwrap();
    assert_eq!(a.parent_hash, b.parent_hash);
    assert_ne!(a.state_root, b.state_root);
    for (batch, proposal) in [(&batch_a, root.join("proposal.json")), (&batch_b, b_file)] {
        crate::block_vote_target(
            &store,
            &genesis,
            Some(batch),
            Some(&proposal),
            None,
            Some(a.block_height),
        )
        .unwrap();
    }
    // A read-only opener invalidates the idle read handoff. B displaced A
    // from the process root cache. Both misses must rebuild A for commit.
    let reader = NodeStore::try_new_read_only(dir).unwrap();
    drop(reader.transactional_store().unwrap());
    postfiat_storage::transactional::block_work_counts::take();
    crate::state_commitment::BLOCK_ROOT_HASHES.with(|c| c.set(0));
    let committed = apply_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file: batch_a,
        certificate_file: Some(certificate),
    })
    .unwrap();
    assert!(postfiat_storage::transactional::block_work_counts::take().decodes >= 1);
    assert!(crate::state_commitment::BLOCK_ROOT_HASHES.with(|c| c.get()) >= 1);
    assert_eq!(store.read_chain_tip().unwrap().state_root, a.state_root);
    assert_eq!(
        committed.iter().map(|r| &r.tx_id).collect::<Vec<_>>(),
        a.receipt_ids.iter().collect::<Vec<_>>()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "subprocess of block_work_is_constant_as_the_ledger_grows"]
fn measure_role() {
    let root = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_WORK_FIXTURE").unwrap());
    let dir = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_WORK_STORE").unwrap());
    let role = std::env::var("POSTFIAT_BLOCK_WORK_ROLE").unwrap();
    let batch = root.join("measured-batch.json");
    let proposal_file = root.join("proposal.json");
    let proposal = read_block_proposal_file(&proposal_file, false).unwrap();
    seed_transfer(&dir, &batch, &proposal.receipt_ids);
    let keys = dir.join(VALIDATOR_KEYS_FILE);
    let tip = NodeStore::new(&dir).read_chain_tip().unwrap();
    let _ = postfiat_storage::transactional::block_work_counts::take();
    super::super::state_commitment::BLOCK_ROOT_HASHES.with(|count| count.set(0));
    prune_unexecutable_mempool_entries(&dir).unwrap();
    if role == "proposer" {
        select_transfer(&dir, &batch);
        propose_batch_with_required_parent_with_timings(
            BatchProposalOptions {
                data_dir: dir.clone(),
                verify_block_log: false,
                batch_kind: None,
                batch_file: batch.clone(),
                proposal_file: proposal_file.clone(),
                view: Some(proposal.view),
                timeout_certificate_file: None,
                key_file: Some(keys.clone()),
                validator_id: Some(proposal.proposer.clone()),
            },
            &RequiredBlockParent {
                height: tip.height,
                block_hash: tip.block_hash,
                state_root: tip.state_root,
            },
        )
        .unwrap();
    }
    create_block_vote(BlockVoteOptions {
        data_dir: dir.clone(),
        verify_block_log: false,
        key_file: keys,
        validator_id: Some(if role == "proposer" {
            proposal.proposer
        } else {
            "validator-1".into()
        }),
        batch_file: Some(batch.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_file: root.join("measured-vote.json"),
    })
    .unwrap();
    apply_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file: batch,
        certificate_file: Some(root.join("certificate.json")),
    })
    .unwrap();
    postcommit_status(&role, dir);
    let counts = postfiat_storage::transactional::block_work_counts::take();
    let hashes = super::super::state_commitment::BLOCK_ROOT_HASHES.with(|count| count.get());
    println!("{role}: {counts:?}, roots={hashes}");
    // One execution read plus one durable read per local signature.
    let expected_reads = if role == "proposer" { 3 } else { 2 };
    assert_eq!(
        (
            counts.ledger_reads,
            counts.decodes,
            hashes,
            counts.anchor_reads,
            counts.encodes,
            counts.writes,
            counts.sidecar_writes
        ),
        (expected_reads, expected_reads, 1, 1, 1, 1, 1)
    );
}

/// Offline profile. The fixture contains a verified parent generation and
/// the next archived block, payload and certificate. Each run copies the
/// parent before applying the block. No validator signing keys are needed.
#[test]
#[ignore = "requires an offline archive fixture; run once per role and sample"]
fn archived_block_role_profile() {
    let input = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_PROFILE_INPUT").unwrap());
    let source =
        std::fs::canonicalize(std::env::var_os("POSTFIAT_BLOCK_PROFILE_PARENT").unwrap()).unwrap();
    let role = std::env::var("POSTFIAT_BLOCK_PROFILE_ROLE").unwrap();
    assert!(matches!(role.as_str(), "voter" | "proposer"));
    let pointer = NodeStore::try_new_read_only(&source)
        .unwrap()
        .transactional_generation_pointer()
        .unwrap()
        .unwrap();
    let relative_db = pointer.database_directory.strip_prefix(&source).unwrap();
    let dir = unique_test_dir("postfiat-archive-block-profile");
    assert!(!dir.exists());
    assert!(std::process::Command::new("cp")
        .args(["-a", "--reflink=auto", "--"])
        .arg(&source)
        .arg(&dir)
        .status()
        .unwrap()
        .success());
    let store = NodeStore::new(&dir);
    store
        .publish_transactional_generation(dir.join(relative_db), &pointer.migration_packet_root)
        .unwrap();
    let block: BlockRecord =
        read_json_file(&input.join("archived-block.json"), "archived block").unwrap();
    let header = &block.header;
    let batch = input.join("archived-batch.json");
    let cert = input.join("certificate.json");
    let proposal_file = dir.join("measured-proposal.json");
    let genesis = store.read_genesis().unwrap();
    let tip = store.read_chain_tip().unwrap();
    assert_eq!(tip.block_hash, header.parent_hash);
    let proposal = BlockProposalFile {
        schema: BLOCK_PROPOSAL_FILE_SCHEMA.into(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_height: header.height,
        view: header.view,
        parent_hash: header.parent_hash.clone(),
        proposer: header.proposer.clone(),
        batch_kind: header.batch_kind.clone(),
        batch_id: header.batch_id.clone(),
        payload_hash: batch_archive_payload_hash(
            &genesis,
            &header.batch_kind,
            &header.batch_id,
            &std::fs::read_to_string(&batch).unwrap(),
        )
        .unwrap(),
        state_root: header.state_root.clone(),
        bridge_exit_root: header.bridge_exit_root.clone(),
        pftl_uniswap_receipt_root: header.pftl_uniswap_receipt_root.clone(),
        external_lane_export_root: header.external_lane_export_root.clone(),
        block_time_ms: header.block_time_ms,
        late_votes: header.late_votes.clone(),
        receipt_count: header.receipt_count,
        receipt_ids: block.receipt_ids.clone(),
        fastpay_pre_state_effects: block.fastpay_pre_state_effects.clone(),
        signature: None,
    };
    write_block_proposal_file(&proposal_file, &proposal).unwrap();
    seed_transfer(&dir, &batch, &proposal.receipt_ids);
    let _ = postfiat_storage::transactional::block_work_counts::take();
    crate::state_commitment::BLOCK_ROOT_HASHES.with(|c| c.set(0));
    let started = std::time::Instant::now();
    let round_lease = (role == "proposer").then(|| store.transactional_store().unwrap());
    prune_unexecutable_mempool_entries(&dir).unwrap();
    if role == "voter" {
        let _request_lease = store.transactional_store().unwrap();
        crate::block_vote_target(
            &store,
            &genesis,
            Some(&batch),
            Some(&proposal_file),
            None,
            Some(header.height),
        )
        .unwrap();
        crate::storage_vote_guard::require_unambiguous_storage_for_vote(
            &dir,
            header.height,
            Some(&header.parent_hash),
        )
        .unwrap();
    } else {
        select_transfer(&dir, &batch);
        let built = propose_batch_with_required_parent_with_timings(
            BatchProposalOptions {
                data_dir: dir.clone(),
                verify_block_log: false,
                batch_kind: Some(header.batch_kind.clone()),
                batch_file: batch.clone(),
                proposal_file,
                view: Some(header.view),
                timeout_certificate_file: None,
                key_file: None,
                validator_id: None,
            },
            &RequiredBlockParent {
                height: tip.height,
                block_hash: tip.block_hash,
                state_root: tip.state_root,
            },
        )
        .unwrap();
        assert_eq!(built.proposal, proposal);
        // Signing the proposal and issuing the local verified-proposal vote
        // independently check the canonical parent and its current records.
        for _ in 0..2 {
            crate::storage_vote_guard::require_unambiguous_storage_for_vote(
                &dir,
                header.height,
                Some(&header.parent_hash),
            )
            .unwrap();
        }
    }
    let prepare_ms = started.elapsed().as_secs_f64() * 1000.0;
    let applied = apply_batch_with_expected_commit_identity(
        ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch,
            certificate_file: Some(cert),
        },
        &ExpectedBatchCommitIdentity {
            block_height: header.height,
            block_hash: header.block_hash.clone(),
            state_root: header.state_root.clone(),
            certificate_id: header.certificate_id.clone(),
        },
    )
    .unwrap();
    let report = postcommit_status(&role, dir.clone());
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let counts = postfiat_storage::transactional::block_work_counts::take();
    let hashes = crate::state_commitment::BLOCK_ROOT_HASHES.with(|c| c.get());
    assert_eq!(report.block_tip_hash, header.block_hash);
    assert_eq!(report.state_root, header.state_root);
    assert_eq!(
        applied
            .receipts
            .iter()
            .map(|r| &r.tx_id)
            .collect::<Vec<_>>(),
        block.receipt_ids.iter().collect::<Vec<_>>()
    );
    println!("ARCHIVE_PROFILE role={role} elapsed_ms={elapsed_ms:.3} prepare_ms={prepare_ms:.3} ledger_reads={} decodes={} root_hashes={hashes} anchor_reads={} encodes={} writes={} sidecars={}", counts.ledger_reads, counts.decodes, counts.anchor_reads, counts.encodes, counts.writes, counts.sidecar_writes);
    drop(round_lease);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Print locally recomputed roots and receipt IDs before the historical root
/// exceptions. Compare the output from two revisions of the same archive.
#[test]
#[ignore = "requires an imported public archive"]
fn archived_replay_rows() {
    assert!(std::env::var_os("POSTFIAT_BLOCK_PROFILE_TRACE").is_some());
    let data_dir = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_PROFILE_STORE").unwrap());
    let verified = if std::env::var_os("POSTFIAT_BLOCK_PROFILE_READ_ONLY").is_some() {
        let store = NodeStore::try_new_read_only(data_dir).unwrap();
        assert!(store.read_ordered_commit_journal_raw().unwrap().is_none());
        crate::block_replay_wallet::verify_blocks_read_only(&store)
    } else {
        verify_blocks(NodeOptions { data_dir })
    };
    assert!(verified.unwrap().verified);
}

/// Seal a fresh offline copy before the normal transactional rebuild checks
/// its predecessor root and publishes the benchmark generation.
#[test]
#[ignore = "used by benchmarks/ledger-once/prepare-parent.py"]
fn seal_profile_parent() {
    let dir = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_PROFILE_PARENT").unwrap());
    NodeStore::try_new_for_legacy_migration(dir)
        .unwrap()
        .migrate_legacy_state()
        .unwrap();
}

/// The fixture must be a disposable, freshly prepared height-2059 generation.
/// Each apply rebuilds the proposal, verifies its certificate, and commits it.
#[test]
#[ignore = "requires benchmarks/ledger-once/replay-tail.py"]
fn archived_transactional_tail() {
    let work = PathBuf::from(std::env::var_os("POSTFIAT_BLOCK_PROFILE_TAIL").unwrap());
    let dir = work.join("parent");
    let store = NodeStore::new(&dir);
    assert_eq!(
        store
            .transactional_store()
            .unwrap()
            .meta()
            .unwrap()
            .finalized_height,
        2059
    );
    for height in 2060..=2259 {
        let input = work.join(height.to_string());
        let block: BlockRecord =
            read_json_file(&input.join("block.json"), "archived block").unwrap();
        let expected: Vec<Receipt> =
            read_json_file(&input.join("receipts.json"), "archived receipts").unwrap();
        let h = block.header;
        assert_eq!(h.height, height);
        let applied = apply_batch_with_expected_commit_identity(
            ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: input.join("batch.json"),
                certificate_file: Some(input.join("certificate.json")),
            },
            &ExpectedBatchCommitIdentity {
                block_height: height,
                block_hash: h.block_hash.clone(),
                state_root: h.state_root.clone(),
                certificate_id: h.certificate_id,
            },
        )
        .unwrap();
        let db = store.transactional_store().unwrap();
        let tip = db.meta().unwrap();
        assert_eq!(tip.finalized_block_hash, h.block_hash);
        assert_eq!(tip.finalized_state_root, h.state_root);
        assert_eq!(applied.receipts, expected);
        for receipt in &expected {
            assert_eq!(db.receipt(&receipt.tx_id).unwrap().as_ref(), Some(receipt));
        }
        let ids = applied
            .receipts
            .into_iter()
            .map(|r| r.tx_id)
            .collect::<Vec<_>>();
        println!(
            "TRANSACTIONAL_ROW {height} {} {}",
            tip.finalized_state_root,
            ids.join(",")
        );
    }
}

#[test]
fn signing_guard_refuses_one_damaged_ledger_byte_behind_warm_cache() {
    assert_signing_guard_refuses_ledger_fault(LedgerFault::OneDamagedByte);
}

#[test]
fn signing_guard_refuses_replaced_ledger_behind_warm_cache() {
    assert_signing_guard_refuses_ledger_fault(LedgerFault::DifferentBalance);
}

fn assert_signing_guard_refuses_ledger_fault(fault: LedgerFault) {
    let (root, dirs, _) = super::fastpay_payment_safety::active_fastpay_fixture();
    let dir = &dirs[0];
    let store = NodeStore::new(dir);
    assert!(store.transactional_storage_active().unwrap());
    let db = store.transactional_store().unwrap();
    let meta = db.meta().unwrap();
    let batch = root.join("transfer.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: dir.clone(),
        key_file: None,
        to: "pf0123456789abcdef0123456789abcdef01234567".into(),
        amount: postfiat_execution::ACCOUNT_RESERVE + 10,
        batch_file: batch.clone(),
    })
    .unwrap();
    let proposal_file = root.join("unsigned-proposal.json");
    let options = BatchProposalOptions {
        data_dir: dir.clone(),
        verify_block_log: false,
        batch_kind: None,
        batch_file: batch.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    };
    let unsigned = propose_batch(options.clone()).unwrap();
    let cached = db.shared_ledger().unwrap().unwrap();
    db.inject_fixture_ledger_fault(fault);
    assert_eq!(db.meta().unwrap(), meta);
    assert!(std::sync::Arc::ptr_eq(
        &cached,
        &db.shared_ledger().unwrap().unwrap()
    ));
    let reason = match fault {
        LedgerFault::OneDamagedByte => {
            assert_eq!(
                db.ledger().unwrap_err().reason_code(),
                "storage_integrity_failure"
            );
            "storage_integrity_failure"
        }
        LedgerFault::DifferentBalance => {
            assert_eq!(
                db.ledger().unwrap().unwrap().accounts[0].balance,
                cached.accounts[0].balance + 1
            );
            "cached ledger differs"
        }
    };
    let keys = dir.join(VALIDATOR_KEYS_FILE);
    let signed_file = root.join("signed-proposal.json");
    let proposed = propose_batch(BatchProposalOptions {
        proposal_file: signed_file.clone(),
        key_file: Some(keys.clone()),
        validator_id: Some(unsigned.proposer.clone()),
        ..options
    });
    let vote_file = root.join("signed-vote.json");
    let voted = create_block_vote(BlockVoteOptions {
        data_dir: dir.clone(),
        verify_block_log: false,
        key_file: keys,
        validator_id: Some("validator-0".into()),
        batch_file: Some(batch),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(unsigned.block_height),
        vote_file: vote_file.clone(),
    });
    let proposal_error = proposed.err().map(|e| e.to_string());
    let vote_error = voted.err().map(|e| e.to_string());
    for error in [&proposal_error, &vote_error] {
        assert!(
            error
                .as_ref()
                .is_some_and(|e| e.contains("storage_vote_blocked_ambiguous_local_state")
                    && e.contains(reason)),
            "proposal error {proposal_error:?}, vote error {vote_error:?}"
        );
    }
    assert!(!signed_file.exists());
    assert!(!vote_file.exists());
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
