use super::*;

fn copy_activation_test_dir(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create activation recovery directory");
    for entry in std::fs::read_dir(source).expect("read activation seed directory") {
        let entry = entry.expect("read activation seed entry");
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if entry
            .file_type()
            .expect("read activation seed entry type")
            .is_dir()
        {
            copy_activation_test_dir(&source_path, &destination_path);
        } else {
            std::fs::copy(&source_path, &destination_path).expect("copy activation seed entry");
        }
    }
}

fn snapshot_activation_test_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, directory: &Path, output: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries = std::fs::read_dir(directory)
            .expect("read mutation-sentinel directory")
            .collect::<Result<Vec<_>, _>>()
            .expect("read mutation-sentinel entries");
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("derive mutation-sentinel relative path")
                .to_string_lossy()
                .into_owned();
            let file_type = entry.file_type().expect("read mutation-sentinel file type");
            if file_type.is_dir() {
                output.insert(format!("{relative}/"), Vec::new());
                visit(root, &path, output);
            } else if file_type.is_file() {
                output.insert(
                    relative,
                    std::fs::read(&path).expect("read mutation-sentinel file"),
                );
            } else {
                panic!("unexpected mutation-sentinel entry `{}`", path.display());
            }
        }
    }

    let mut output = BTreeMap::new();
    if root.is_dir() {
        visit(root, root, &mut output);
    }
    output
}

fn assert_transactional_logical_equivalence(
    expected: &postfiat_storage::TransactionalStore,
    observed: &postfiat_storage::TransactionalStore,
) {
    let expected_meta = expected
        .meta()
        .expect("read expected transactional metadata");
    let observed_meta = observed
        .meta()
        .expect("read observed transactional metadata");
    assert_eq!(
        expected_meta.chain_tip(CHAIN_TIP_SCHEMA.to_owned()),
        observed_meta.chain_tip(CHAIN_TIP_SCHEMA.to_owned()),
        "transactional tips differ"
    );
    assert_eq!(
        expected
            .blocks_in_height_order()
            .expect("export expected blocks"),
        observed
            .blocks_in_height_order()
            .expect("export observed blocks"),
        "canonical blocks differ"
    );
    assert_eq!(
        expected
            .receipts_in_block_order()
            .expect("export expected receipts"),
        observed
            .receipts_in_block_order()
            .expect("export observed receipts"),
        "canonical receipts differ"
    );
    assert_eq!(
        expected
            .archived_batches_in_block_order()
            .expect("export expected archives"),
        observed
            .archived_batches_in_block_order()
            .expect("export observed archives"),
        "canonical batch archives differ"
    );
    assert_eq!(
        expected
            .ordered_batches()
            .expect("export expected ordering"),
        observed
            .ordered_batches()
            .expect("export observed ordering"),
        "canonical ordered-batch entries differ"
    );
    assert_eq!(
        expected
            .canonical_history_index_entries()
            .expect("export expected history indexes"),
        observed
            .canonical_history_index_entries()
            .expect("export observed history indexes"),
        "canonical rebuildable history indexes differ"
    );
    for domain in [
        "ledger",
        "governance",
        "shielded",
        "bridge",
        "validator_registry",
        "storage_activation",
        "retained_history_checkpoint",
    ] {
        assert_eq!(
            expected
                .current_state_raw(domain)
                .expect("export expected current state"),
            observed
                .current_state_raw(domain)
                .expect("export observed current state"),
            "canonical current state differs for {domain}"
        );
    }
    assert_eq!(
        expected
            .verify_logical_integrity()
            .expect("verify expected transactional store"),
        observed
            .verify_logical_integrity()
            .expect("verify observed transactional store"),
        "logical integrity reports differ"
    );
}

pub(super) fn activation_test_journal<T: serde::Serialize>(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    batch_kind: &str,
    batch_id: &str,
    payload: &T,
    receipts: &[Receipt],
    write_governance: bool,
) -> OrderedCommitDeltaJournal {
    let shielded = store
        .read_shielded()
        .expect("read activation shielded state");
    let bridge = store.read_bridge().expect("read activation bridge state");
    let tip = store.read_chain_tip().expect("read activation chain tip");
    let block_height = tip
        .height
        .checked_add(1)
        .expect("activation height overflow");
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(store, genesis, governance, batch_id, block_height)
            .expect("build activation ordered history");
    let mut ordered_batches = proposed_ordered_batches;
    if ordered_history.is_none() {
        ordered_batches.pop();
    } else {
        ordered_batches.clear();
    }
    // The block boundary of fastpay_pruning_v1 (height 1 on a new chain) is part of the post-state.
    let mut ledger = ledger.clone();
    postfiat_execution::begin_fastpay_pruning_block(
        &mut ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        block_height,
        &[],
    );
    let ledger = &ledger;
    let certificate_validators =
        active_validator_ids(governance).expect("read activation validator ids");
    let certificate = genesis.validator_profile.as_ref().map(|_| {
        let dir = store.data_dir();
        let batch = dir.join(format!("activation-{block_height}.batch.json"));
        fs::write(&batch, serde_json::to_vec(payload).unwrap()).unwrap();
        super::genesis_external_lane_tests::release_path::signed_batch_certificate(
            dir,
            &batch,
            &format!("activation-{block_height}"),
            batch_kind,
            &dir.join(VALIDATOR_KEYS_FILE),
        )
    });
    let material = read_commit_certificate_material(
        store,
        &certificate_validators,
        certificate.as_deref(),
        None,
    )
    .expect("read activation certificate material");
    let commit = prepare_ordered_commit(OrderedCommitPlan {
        genesis,
        governance,
        ledger,
        ordered_batches: &ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash: tip.block_hash,
        batch_kind,
        batch_id,
        payload,
        batch_receipts: receipts,
        archived_payload_json: None,
        validator_keys: material.validator_keys.as_ref(),
        external_certificate: material.external_certificate.as_ref(),
        external_validator_registry: material.external_validator_registry.as_ref(),
        external_certificate_preverified: false,
        historical_replay: None,
        certificate_validators: &certificate_validators,
        fastpay_pre_state_effects: &[],
    })
    .expect("prepare activation ordered commit");
    ordered_commit_delta_journal(OrderedCommitWrite {
        ledger: Some(ledger.clone()),
        governance: write_governance.then(|| governance.clone()),
        shielded: None,
        bridge: None,
        commit,
        validator_registry: None,
    })
    .expect("build activation ordered commit journal")
}

fn assert_activation_journal_recovers_every_prefix(
    seed_dir: &Path,
    label: &str,
    journal: &OrderedCommitDeltaJournal,
) {
    let seed_store = NodeStore::new(seed_dir);
    let pre_receipts = seed_store.read_receipts().expect("read seed receipts");
    let pre_ordered = seed_store
        .read_ordered_batches()
        .expect("read seed ordered batches");
    let pre_archive = seed_store.read_batch_archive().expect("read seed archive");
    let pre_blocks = seed_store.read_blocks().expect("read seed blocks");
    let pre_tip = seed_store.read_chain_tip().expect("read seed chain tip");

    let mut expected_receipts = pre_receipts;
    expected_receipts.extend(journal.receipt_delta.clone());
    let mut expected_ordered = pre_ordered;
    expected_ordered.push(journal.ordered_batch_id.clone());
    let mut expected_archive = pre_archive;
    expected_archive.batches.push(journal.archive_entry.clone());
    let mut expected_blocks = pre_blocks;
    expected_blocks.blocks.push(journal.block.clone());
    let expected_tip = chain_tip_after_delta(&pre_tip, journal).expect("activation expected tip");

    for write_prefix in 0..=9 {
        let data_dir = unique_test_dir(&format!(
            "postfiat-replicated-state-v2-{label}-recovery-{write_prefix}"
        ));
        copy_activation_test_dir(seed_dir, &data_dir);
        let store = NodeStore::new(&data_dir);
        store
            .write_ordered_commit_journal(journal)
            .expect("write activation recovery journal");
        if write_prefix >= 1 {
            if let Some(ledger) = &journal.ledger {
                store.write_ledger(ledger).expect("write activation ledger");
            }
        }
        if write_prefix >= 2 {
            if let Some(governance) = &journal.governance {
                store
                    .write_governance(governance)
                    .expect("write activation governance");
            }
        }
        if write_prefix >= 3 {
            if let Some(shielded) = &journal.shielded {
                store
                    .write_shielded(shielded)
                    .expect("write activation shielded state");
            }
        }
        if write_prefix >= 4 {
            if let Some(bridge) = &journal.bridge {
                store.write_bridge(bridge).expect("write activation bridge");
            }
        }
        if write_prefix >= 5 {
            for receipt in &journal.receipt_delta {
                store
                    .append_receipt_record(receipt)
                    .expect("write activation receipt");
            }
        }
        if write_prefix >= 6 {
            store
                .append_ordered_batch_record(&journal.ordered_batch_id)
                .expect("write activation ordered batch");
        }
        if write_prefix >= 7 {
            store
                .append_batch_archive_entry(journal.archive_entry.clone())
                .expect("write activation archive entry");
        }
        if write_prefix >= 8 {
            store
                .append_block_record(&journal.block)
                .expect("write activation block");
        }
        if write_prefix >= 9 {
            store
                .write_chain_tip(&expected_tip)
                .expect("write activation chain tip");
        }

        status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("recover activation journal");
        status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("repeat activation recovery idempotently");
        assert_eq!(
            store.read_ledger().expect("read recovered ledger"),
            journal.ledger.clone().expect("activation journal ledger")
        );
        if let Some(governance) = &journal.governance {
            assert_eq!(
                store.read_governance().expect("read recovered governance"),
                *governance
            );
        }
        assert_eq!(
            store.read_receipts().expect("read recovered receipts"),
            expected_receipts
        );
        assert_eq!(
            store
                .read_ordered_batches()
                .expect("read recovered ordered batches"),
            expected_ordered
        );
        assert_eq!(
            store.read_batch_archive().expect("read recovered archive"),
            expected_archive
        );
        assert_eq!(
            store.read_blocks().expect("read recovered blocks"),
            expected_blocks
        );
        assert_eq!(
            store.read_chain_tip().expect("read recovered tip"),
            expected_tip
        );
        assert!(
            store
                .read_ordered_commit_journal_raw()
                .expect("read recovered activation journal")
                .is_none(),
            "recovery must remove the activation journal"
        );
        let verified = verify_state(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("verify recovered activation state");
        assert!(verified.verified);
        verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("verify recovered activation blocks");
        std::fs::remove_dir_all(data_dir).expect("remove activation recovery directory");
    }
}

pub(super) fn apply_activation_journal(store: &NodeStore, journal: &OrderedCommitDeltaJournal) {
    store
        .write_ordered_commit_journal(journal)
        .expect("write complete activation journal");
    status(NodeOptions {
        data_dir: store.data_dir().to_path_buf(),
    })
    .expect("apply complete activation journal");
}

fn backend_equivalence_transfer_journal(
    store: &NodeStore,
    genesis: &Genesis,
) -> OrderedCommitDeltaJournal {
    let governance = store
        .read_governance()
        .expect("read backend-equivalence governance");
    let mut ledger = store
        .read_ledger()
        .expect("read backend-equivalence ledger");
    let legacy_batch = || {
        let faucet = read_transfer_key_file(store.data_dir(), None).unwrap();
        let transfer =
            build_signed_transfer(genesis, &ledger, store.data_dir(), None, faucet.address, 1)
                .expect("build backend-equivalence transfer");
        postfiat_mempool_dag::build_transaction_batch(
            &mempool_batch_domain(genesis),
            vec![transfer],
        )
        .expect("build canonical backend-equivalence batch")
        .batch
    };
    #[cfg(feature = "new-devnet-accounts")]
    let batch = if genesis.root_account_hash.is_some() {
        engine_transfer_batch(store, genesis, &ledger)
    } else {
        legacy_batch()
    };
    #[cfg(not(feature = "new-devnet-accounts"))]
    let batch = legacy_batch();
    let height = store
        .read_chain_tip()
        .expect("read backend-equivalence tip")
        .height
        .checked_add(1)
        .expect("backend-equivalence height overflow");
    let receipts = execute_transparent_batch(
        genesis,
        &governance,
        &mut ledger,
        &batch,
        height,
        AssetExecutionCompatibility::strict().with_account_profile(genesis),
    );
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
    activation_test_journal(
        store,
        genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &receipts,
        false,
    )
}

#[test]
fn crash_injection_journal_recovery_preserves_physical_history_and_parity() {
    use postfiat_storage::{
        BATCH_ARCHIVE_APPEND_FILE, BLOCKS_APPEND_FILE, ORDERED_BATCHES_APPEND_FILE,
        RECEIPTS_APPEND_FILE,
    };
    for block_written in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("node");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-journal-history".into(),
            node_id: "validator-0".into(),
            validator_count: 1,
        })
        .unwrap();
        let store = NodeStore::new(&data_dir);
        let journal = backend_equivalence_transfer_journal(&store, &store.read_genesis().unwrap());
        let r = journal.receipt_delta.len();
        assert!(r > 0);
        store.write_ordered_commit_journal(&journal).unwrap();
        store
            .write_ledger(journal.ledger.as_ref().unwrap())
            .unwrap();
        for receipt in &journal.receipt_delta {
            store.append_receipt_record(receipt).unwrap();
        }
        store
            .append_ordered_batch_record(&journal.ordered_batch_id)
            .unwrap();
        store
            .append_batch_archive_entry(journal.archive_entry.clone())
            .unwrap();
        if block_written {
            store.append_block_record(&journal.block).unwrap();
        }
        let rows = || {
            [
                RECEIPTS_APPEND_FILE,
                ORDERED_BATCHES_APPEND_FILE,
                BATCH_ARCHIVE_APPEND_FILE,
                BLOCKS_APPEND_FILE,
            ]
            .map(|name| {
                let path = data_dir.join(name);
                if !path.exists() {
                    return 0;
                }
                let bytes = std::fs::read(path).unwrap();
                assert!(bytes.ends_with(b"\n"));
                bytes.iter().filter(|&&b| b == b'\n').count()
            })
        };
        assert_eq!(rows(), [r, 1, 1, usize::from(block_written)]);
        assert_eq!(store.read_chain_tip().unwrap().height, journal.height - 1);
        let options = || NodeOptions {
            data_dir: data_dir.clone(),
        };
        for _ in 0..2 {
            status(options()).unwrap();
            assert_eq!(rows(), [r, 1, 1, 1]);
            assert!(store.read_ordered_commit_journal_raw().unwrap().is_none());
        }
        let blocks = verify_blocks(options()).unwrap();
        let state = verify_state(options()).unwrap();
        assert!(blocks.verified && state.verified);
        assert_eq!(blocks, state.block_log);
        assert_eq!(blocks.tip_hash, journal.block.header.block_hash);
        assert_eq!(blocks.state_root, journal.block.header.state_root);
    }
}

#[test]
fn crash_injection_journal_recovery_repairs_mid_append_head_lag_and_torn_tail() {
    use postfiat_storage::{
        BATCH_ARCHIVE_APPEND_FILE, BLOCKS_APPEND_FILE, ORDERED_BATCHES_APPEND_FILE,
        RECEIPTS_APPEND_FILE,
    };
    use std::io::Write;
    for torn_tail in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("node");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-journal-tail-repair".into(),
            node_id: "validator-0".into(),
            validator_count: 1,
        })
        .unwrap();
        let store = NodeStore::new(&data_dir);
        let journal = backend_equivalence_transfer_journal(&store, &store.read_genesis().unwrap());
        let r = journal.receipt_delta.len();
        assert!(r > 0);
        // First append a baseline height or simulate crash right inside height 1's append:
        // Commit height 1 cleanly so receipts.append.jsonl + .head exist, then simulate a
        // crash during height 2's append!
        store.write_ordered_commit_journal(&journal).unwrap();
        status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .unwrap();
        assert_eq!(store.read_chain_tip().unwrap().height, 1);

        let journal2 = backend_equivalence_transfer_journal(&store, &store.read_genesis().unwrap());
        let r2 = journal2.receipt_delta.len();
        assert!(r2 > 0);
        let receipts_path = data_dir.join(RECEIPTS_APPEND_FILE);
        let head_path = data_dir.join(format!("{RECEIPTS_APPEND_FILE}.head"));
        let prior_head = std::fs::read(&head_path).unwrap();
        let prior_rows = std::fs::read(&receipts_path)
            .unwrap()
            .iter()
            .filter(|&&b| b == b'\n')
            .count();

        store.write_ordered_commit_journal(&journal2).unwrap();
        store
            .write_ledger(journal2.ledger.as_ref().unwrap())
            .unwrap();
        if torn_tail {
            // Simulate power/process loss mid-write: partial unterminated JSON beyond .head.
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&receipts_path)
                .unwrap();
            file.write_all(b"{\"schema\":\"truncated-partial-envelope")
                .unwrap();
            file.sync_all().unwrap();
        } else {
            // Simulate SIGKILL right after appending & syncing the first receipt envelope,
            // BEFORE write_jsonl_head advanced `.head`!
            store
                .append_receipt_record(&journal2.receipt_delta[0])
                .unwrap();
            std::fs::write(&head_path, &prior_head).unwrap();
        }

        // Recovery must repair the tail first, then replay with zero duplicate rows!
        let options = || NodeOptions {
            data_dir: data_dir.clone(),
        };
        status(options()).unwrap();
        assert!(store.read_ordered_commit_journal_raw().unwrap().is_none());
        let final_rows = [
            RECEIPTS_APPEND_FILE,
            ORDERED_BATCHES_APPEND_FILE,
            BATCH_ARCHIVE_APPEND_FILE,
            BLOCKS_APPEND_FILE,
        ]
        .map(|name| {
            let bytes = std::fs::read(data_dir.join(name)).unwrap();
            assert!(bytes.ends_with(b"\n"));
            bytes.iter().filter(|&&b| b == b'\n').count()
        });
        assert_eq!(final_rows[0], prior_rows + r2);
        assert_eq!(final_rows[1], 2);
        assert_eq!(final_rows[2], 2);
        assert_eq!(final_rows[3], 2);

        let blocks = verify_blocks(options()).unwrap();
        let state = verify_state(options()).unwrap();
        assert!(blocks.verified && state.verified);
        assert_eq!(blocks, state.block_log);
        assert_eq!(blocks.block_count, 2);
        assert_eq!(blocks.tip_hash, journal2.block.header.block_hash);
    }
}

#[test]
fn ordered_commit_journal_disagreement_rejects_without_durable_mutation() {
    let data_dir = unique_test_dir("postfiat-ordered-journal-disagreement");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-ordered-journal-disagreement".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize journal-disagreement store");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read journal genesis");
    let governance = store.read_governance().expect("read journal governance");
    let ledger = store.read_ledger().expect("read journal ledger");
    let batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build journal-disagreement batch")
            .batch;
    let mut journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &[],
        false,
    );
    journal.ordered_batch_id = "authenticated-but-conflicting-batch".to_owned();
    store
        .write_ordered_commit_journal(&journal)
        .expect("write authenticated conflicting journal");
    let tip_before = store.read_chain_tip().expect("read tip before rejection");
    let blocks_before = store.read_blocks().expect("read blocks before rejection");
    let ledger_before = store.read_ledger().expect("read ledger before rejection");
    let journal_before = store
        .read_ordered_commit_journal_raw()
        .expect("read journal before rejection");

    let error = recover_ordered_commit_journal(&store)
        .expect_err("journal/block disagreement must fail closed");
    assert!(
        error
            .to_string()
            .contains("ordered commit delta journal batch `authenticated-but-conflicting-batch` does not match block batch"),
        "{error}"
    );
    assert_eq!(
        store.read_chain_tip().expect("read rejected tip"),
        tip_before
    );
    assert_eq!(
        store.read_blocks().expect("read rejected blocks"),
        blocks_before
    );
    assert_eq!(
        store.read_ledger().expect("read rejected ledger"),
        ledger_before
    );
    assert_eq!(
        store
            .read_ordered_commit_journal_raw()
            .expect("read rejected journal"),
        journal_before
    );

    std::fs::remove_dir_all(data_dir).expect("remove journal-disagreement store");
}

#[test]
fn replicated_state_v2_activation_journal_recovers_every_persist_prefix() {
    let seed_dir = unique_test_dir("postfiat-replicated-state-v2-activation-seed");
    init(InitOptions {
        data_dir: seed_dir.clone(),
        chain_id: "postfiat-replicated-state-v2-activation".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize activation seed");
    let store = NodeStore::new(&seed_dir);
    let mut genesis = store.read_genesis().expect("read activation genesis");
    genesis.replicated_state_v2_activation_height = None;
    store
        .write_genesis(&genesis)
        .expect("write legacy activation genesis");

    let mut ledger = store.read_ledger().expect("read activation ledger");
    let mut genesis_tip = store.read_chain_tip().expect("read activation genesis tip");
    genesis_tip.genesis_hash = genesis_hash(&genesis);
    genesis_tip.state_root =
        current_replicated_state_root(&store, &genesis).expect("legacy activation genesis root");
    store
        .write_chain_tip(&genesis_tip)
        .expect("write legacy activation genesis tip");

    let mut governance = store.read_governance().expect("read activation governance");
    let amendment = ratify_governance(RatifyGovernanceOptions {
        data_dir: seed_dir.clone(),
        validators: vec!["validator-0".to_string()],
        support: vec!["validator-0".to_string()],
        kind: GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT.to_string(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: seed_dir.join("replicated-state-v2-amendment.json"),
    })
    .expect("ratify activation amendment fixture");
    let amendment_batch = build_governance_action_batch(&genesis, vec![amendment], Vec::new())
        .expect("build activation amendment batch");
    let amendment_receipts = execute_governance_batch(
        &mut governance,
        Some(&mut ledger),
        None,
        &amendment_batch,
        1,
    );
    assert_eq!(amendment_receipts.len(), 1);
    assert!(amendment_receipts[0].accepted, "{amendment_receipts:?}");
    postfiat_execution::begin_fastpay_pruning_block(
        &mut ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(&genesis, &governance),
        1,
        &[],
    );
    let amendment_journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &amendment_batch.batch_id,
        &amendment_batch,
        &amendment_receipts,
        true,
    );
    assert_eq!(amendment_journal.block.header.height, 1);
    assert_activation_journal_recovers_every_prefix(&seed_dir, "amendment", &amendment_journal);
    apply_activation_journal(&store, &amendment_journal);

    let ordered_before_activation = store
        .read_ordered_batches()
        .expect("read pre-activation ordered batches");
    assert_eq!(
        replicated_state_root(
            &genesis,
            &governance,
            &ledger,
            &ordered_before_activation,
            &store.read_shielded().expect("read pre-activation shielded"),
            &store.read_bridge().expect("read pre-activation bridge"),
        )
        .expect("pre-activation state root"),
        amendment_journal.block.header.state_root,
        "height 1 must replay the historical omitted-field root"
    );

    let activation_batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build activation-height empty batch")
            .batch;
    let activation_journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &activation_batch.batch_id,
        &activation_batch,
        &[],
        false,
    );
    assert_eq!(activation_journal.block.header.height, 2);
    let mut ordered_at_activation = ordered_before_activation;
    ordered_at_activation.push(activation_batch.batch_id.clone());
    let shielded = store.read_shielded().expect("read activation shielded");
    let bridge = store.read_bridge().expect("read activation bridge");
    assert_eq!(
        replicated_state_root(
            &genesis,
            &governance,
            &ledger,
            &ordered_at_activation,
            &shielded,
            &bridge,
        )
        .expect("activation state root"),
        activation_journal.block.header.state_root,
        "height 2 must use the scheduled v2 commitment"
    );
    assert_activation_journal_recovers_every_prefix(
        &seed_dir,
        "first-v2-block",
        &activation_journal,
    );
    apply_activation_journal(&store, &activation_journal);
    assert_eq!(
        store
            .read_chain_tip()
            .expect("read activated chain tip")
            .state_root,
        activation_journal.block.header.state_root
    );
    verify_blocks(NodeOptions {
        data_dir: seed_dir.clone(),
    })
    .expect("replay activation boundary");
    std::fs::remove_dir_all(seed_dir).expect("remove activation seed directory");
}

#[test]
fn ordered_history_v2_activation_journal_recovers_every_persist_prefix() {
    let seed_dir = unique_test_dir("postfiat-ordered-history-v2-activation-seed");
    let mut genesis =
        Genesis::try_new_with_validator_count("postfiat-ordered-history-v2-activation", 1)
            .expect("create ordered-history v2 genesis");
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis
        .validate()
        .expect("validate ordered-history v2 genesis");
    lifecycle_queries::init_with_genesis(
        seed_dir.clone(),
        "validator-0".to_string(),
        genesis.clone(),
    )
    .expect("initialize ordered-history v2 seed");
    let store = NodeStore::new(&seed_dir);
    assert_eq!(
        store
            .transactional_store()
            .expect("open transactional store")
            .meta()
            .expect("read genesis ordered-history commitment")
            .ordered_history_commitment()
            .count,
        0
    );
    let governance = store.read_governance().expect("read governance");
    let ledger = store.read_ledger().expect("read ledger");
    let batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build ordered-history activation batch")
            .batch;
    let journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &[],
        false,
    );
    assert_eq!(journal.block.header.height, 1);
    let (proposal_ordered_batches, proposal_ordered_history) =
        proposed_ordered_state(&store, &genesis, &governance, &batch.batch_id, 1)
            .expect("build ordered-history v2 proposal state");
    assert!(proposal_ordered_batches.is_empty());
    let proposal = build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposal_ordered_batches,
        ordered_history: proposal_ordered_history.as_ref(),
        shielded: &store.read_shielded().expect("read shielded state"),
        bridge: &store.read_bridge().expect("read bridge state"),
        block_height: 1,
        parent_hash: store.read_chain_tip().expect("read genesis tip").block_hash,
        view: 0,
        batch_kind: BATCH_KIND_TRANSPARENT,
        batch_id: &batch.batch_id,
        payload: &batch,
        receipts: &[],
        fastpay_pre_state_effects: Vec::new(),
    })
    .expect("build ordered-history v2 proposal");
    assert_eq!(proposal.state_root, journal.block.header.state_root);
    assert_activation_journal_recovers_every_prefix(
        &seed_dir,
        "ordered-history-v2-first-block",
        &journal,
    );
    apply_activation_journal(&store, &journal);
    assert_eq!(
        store
            .transactional_store()
            .expect("open transactional store")
            .meta()
            .expect("read activated ordered-history commitment")
            .ordered_history_commitment()
            .count,
        1
    );
    assert_eq!(
        current_replicated_state_root(&store, &genesis).expect("read activated current state root"),
        journal.block.header.state_root
    );
    verify_blocks(NodeOptions {
        data_dir: seed_dir.clone(),
    })
    .expect("replay ordered-history v2 activation boundary");
    std::fs::remove_dir_all(seed_dir).expect("remove ordered-history v2 activation seed");
}

#[test]
fn ordered_history_v2_active_commit_uses_one_database_transaction_without_jsonl() {
    let data_dir = unique_test_dir("postfiat-ordered-history-v2-transactional-commit");
    let mut genesis = Genesis::try_new_with_validator_count(
        "postfiat-ordered-history-v2-transactional-commit",
        1,
    )
    .expect("create ordered-history v2 genesis");
    genesis.ordered_history_v2_activation_height = Some(1);
    lifecycle_queries::init_with_genesis(
        data_dir.clone(),
        "validator-0".to_owned(),
        genesis.clone(),
    )
    .expect("initialize transactional seed");
    let store = NodeStore::new(&data_dir);
    let governance = store.read_governance().expect("read governance");
    let ledger = store.read_ledger().expect("read ledger");
    let batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build activation batch")
            .batch;
    let journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &[],
        false,
    );
    let legacy_blocks_before =
        std::fs::read(data_dir.join(BLOCKS_FILE)).expect("read legacy blocks");
    let legacy_ordered_before =
        std::fs::read(data_dir.join(ORDERED_BATCHES_FILE)).expect("read legacy ordered batches");
    let transactional = store
        .transactional_store()
        .expect("open transactional store");
    transactional.reset_work_counters();
    let commit_lock = store.lock_ordered_commit().expect("lock ordered commit");
    write_ordered_commit_with_journal_locked(
        &store,
        &commit_lock,
        OrderedCommitWrite {
            ledger: journal.ledger.clone(),
            governance: journal.governance.clone(),
            shielded: journal.shielded.clone(),
            bridge: journal.bridge.clone(),
            commit: OrderedCommitArtifacts {
                height: journal.height,
                receipt_delta: journal.receipt_delta.clone(),
                ordered_batch_id: journal.ordered_batch_id.clone(),
                archive_entry: journal.archive_entry.clone(),
                block: journal.block.clone(),
            },
            validator_registry: journal.validator_registry.clone(),
        },
    )
    .expect("commit one transactional height");
    drop(commit_lock);

    assert_eq!(
        std::fs::read(data_dir.join(BLOCKS_FILE)).expect("reread legacy blocks"),
        legacy_blocks_before,
        "active commits must not rewrite the legacy block store"
    );
    assert_eq!(
        std::fs::read(data_dir.join(ORDERED_BATCHES_FILE)).expect("reread legacy ordered batches"),
        legacy_ordered_before,
        "active commits must not rewrite the legacy ordered list"
    );
    assert!(!data_dir.join(BLOCKS_APPEND_FILE).exists());
    assert!(!data_dir
        .join(postfiat_storage::ORDERED_COMMIT_JOURNAL_FILE)
        .exists());
    let commit_work = transactional.work_counters();
    assert_eq!(
        commit_work.committed_write_transactions, 1,
        "one active height must use one durable database commit"
    );
    assert_eq!(commit_work.full_history_scans, 0);
    assert_eq!(commit_work.full_history_records_read, 0);
    assert_eq!(commit_work.full_history_bytes_read, 0);
    assert!(
        commit_work.page_reads <= 24,
        "unexpected active read work: {commit_work:?}"
    );
    assert!(
        commit_work.page_writes <= 16,
        "unexpected active write work: {commit_work:?}"
    );

    assert_eq!(store.read_chain_tip().expect("read active tip").height, 1);
    assert_eq!(
        store
            .read_blocks()
            .expect("read active blocks")
            .blocks
            .len(),
        1
    );
    assert_eq!(
        transactional
            .verify_logical_integrity()
            .expect("verify transactional store")
            .finalized_height,
        1
    );

    let snapshot_dir = unique_test_dir("postfiat-new-chain-storage-snapshot");
    let restored_dir = unique_test_dir("postfiat-new-chain-storage-snapshot-restore");
    let snapshot = export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export new-chain transactional snapshot");
    let restored = import_snapshot(SnapshotImportOptions {
        data_dir: restored_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("validator-restored".to_owned()),
    })
    .expect("import new-chain transactional snapshot");
    assert_eq!(restored.block_height, snapshot.block_height);
    assert_eq!(restored.block_tip_hash, snapshot.block_tip_hash);
    assert_eq!(restored.state_root, snapshot.state_root);
    let restored_store = NodeStore::new(&restored_dir);
    assert!(restored_store
        .transactional_storage_active()
        .expect("restored new-chain snapshot activation status"));
    let restored_transactional = restored_store
        .transactional_store()
        .expect("open restored new-chain transactional store");
    assert_eq!(
        restored_transactional
            .verify_logical_integrity()
            .expect("verify restored new-chain transactional store")
            .finalized_height,
        1
    );
    assert_transactional_logical_equivalence(&transactional, &restored_transactional);

    std::fs::remove_dir_all(data_dir).expect("remove transactional test directory");
    std::fs::remove_dir_all(snapshot_dir).expect("remove transactional snapshot");
    std::fs::remove_dir_all(restored_dir).expect("remove transactional snapshot restore");
}

#[test]
fn active_storage_backends_apply_identical_commits_from_one_snapshot() {
    let seed_dir = unique_test_dir("postfiat-storage-backend-equivalence-seed");
    let snapshot_dir = unique_test_dir("postfiat-storage-backend-equivalence-snapshot");
    let mut genesis =
        Genesis::try_new_with_validator_count("postfiat-storage-backend-equivalence", 1)
            .expect("create backend-equivalence genesis");
    genesis.ordered_history_v2_activation_height = Some(1);
    lifecycle_queries::init_with_genesis(
        seed_dir.clone(),
        "validator-0".to_owned(),
        genesis.clone(),
    )
    .expect("initialize backend-equivalence seed");
    let seed = NodeStore::new(&seed_dir);

    let first = backend_equivalence_transfer_journal(&seed, &genesis);
    apply_activation_journal(&seed, &first);

    let second = backend_equivalence_transfer_journal(&seed, &genesis);
    let source_manifest = export_snapshot(SnapshotExportOptions {
        data_dir: seed_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export shared backend snapshot");
    assert_eq!(source_manifest.block_height, 1);

    apply_activation_journal(&seed, &second);
    let third = backend_equivalence_transfer_journal(&seed, &genesis);

    let modes = [
        postfiat_storage::StorageBackendMode::LegacyJsonl,
        postfiat_storage::StorageBackendMode::BoundedJsonl,
        postfiat_storage::StorageBackendMode::Transactional,
    ];
    let mut proposed_commitments = Vec::new();
    let mut final_identities = Vec::new();
    let mut portable_file_hashes = Vec::new();
    for mode in modes {
        let data_dir = unique_test_dir(&format!(
            "postfiat-storage-backend-equivalence-{}",
            mode.as_str()
        ));
        import_snapshot(SnapshotImportOptions {
            data_dir: data_dir.clone(),
            snapshot_dir: snapshot_dir.clone(),
            node_id: None,
        })
        .expect("import shared backend snapshot");
        let configured = configure_storage_backend(StorageBackendConfigureOptions {
            data_dir: data_dir.clone(),
            mode,
        })
        .expect("configure comparison backend");
        assert_eq!(configured.mode, mode.as_str());
        assert_eq!(configured.finalized_height, 1);

        let store = NodeStore::new(&data_dir);
        let (_, proposed_second) = proposed_ordered_state(
            &store,
            &genesis,
            &store.read_governance().unwrap(),
            &second.ordered_batch_id,
            2,
        )
        .expect("propose second comparison commitment");
        proposed_commitments.push(proposed_second.expect("active commitment"));
        apply_activation_journal(&store, &second);
        let (_, proposed_third) = proposed_ordered_state(
            &store,
            &genesis,
            &store.read_governance().unwrap(),
            &third.ordered_batch_id,
            3,
        )
        .expect("propose third comparison commitment");
        assert_eq!(
            proposed_third.as_ref().expect("active third commitment"),
            &store
                .backend_ordered_history_commitment()
                .expect("read committed second commitment")
                .append(&third.ordered_batch_id)
                .expect("append expected third commitment")
        );
        apply_activation_journal(&store, &third);
        verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("verify backend-equivalent blocks");

        let status = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("read backend-equivalent status");
        let storage = status.storage.expect("storage status");
        assert_eq!(status.block_height, 3);
        assert_eq!(storage.ordered_batch_count, 3);
        final_identities.push((
            status.block_height,
            status.block_tip_hash,
            status.state_root,
            storage.ordered_history_accumulator,
        ));

        let portable = unique_test_dir(&format!(
            "postfiat-storage-backend-equivalence-export-{}",
            mode.as_str()
        ));
        let manifest = export_snapshot(SnapshotExportOptions {
            data_dir: data_dir.clone(),
            snapshot_dir: portable.clone(),
        })
        .expect("export backend-equivalent snapshot");
        portable_file_hashes.push(
            manifest
                .files
                .iter()
                .map(|file| (file.name.clone(), file.hash_hex.clone()))
                .collect::<Vec<_>>(),
        );
        std::fs::remove_dir_all(portable).expect("remove backend export");
        std::fs::remove_dir_all(data_dir).expect("remove backend clone");
    }

    assert!(proposed_commitments
        .windows(2)
        .all(|pair| pair[0] == pair[1]));
    assert!(final_identities.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(portable_file_hashes
        .windows(2)
        .all(|pair| pair[0] == pair[1]));

    std::fs::remove_dir_all(seed_dir).expect("remove backend seed");
    std::fs::remove_dir_all(snapshot_dir).expect("remove shared backend snapshot");
}

#[test]
fn ordered_history_v2_shadow_stays_exact_then_activation_stops_legacy_appends() {
    let data_dir = unique_test_dir("postfiat-ordered-history-v2-shadow-activation");
    let mut genesis =
        Genesis::try_new_with_validator_count("postfiat-ordered-history-v2-shadow", 1)
            .expect("create ordered-history v2 genesis");
    genesis.ordered_history_v2_activation_height = Some(2);
    lifecycle_queries::init_with_genesis(
        data_dir.clone(),
        "validator-0".to_owned(),
        genesis.clone(),
    )
    .expect("initialize shadow seed");
    let store = NodeStore::new(&data_dir);
    let governance = store.read_governance().expect("read governance");
    let ledger = store.read_ledger().expect("read ledger");

    let first = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        "shadow-batch-1",
        &serde_json::json!({"height": 1}),
        &[],
        false,
    );
    let _lease = store.transactional_store_lease().expect("writer lease");
    let commit_lock = store.lock_ordered_commit().expect("lock first commit");
    write_ordered_commit_with_journal_locked(
        &store,
        &commit_lock,
        OrderedCommitWrite {
            ledger: first.ledger.clone(),
            governance: first.governance.clone(),
            shielded: first.shielded.clone(),
            bridge: first.bridge.clone(),
            commit: OrderedCommitArtifacts {
                height: first.height,
                receipt_delta: first.receipt_delta.clone(),
                ordered_batch_id: first.ordered_batch_id.clone(),
                archive_entry: first.archive_entry.clone(),
                block: first.block.clone(),
            },
            validator_registry: None,
        },
    )
    .expect("commit shadow height");
    drop(commit_lock);
    assert_eq!(store.read_chain_tip().expect("legacy tip").height, 1);
    assert_eq!(
        store
            .transactional_store()
            .expect("open transactional store")
            .meta()
            .expect("shadow metadata")
            .finalized_height,
        1
    );
    assert!(data_dir.join(BLOCKS_APPEND_FILE).exists());
    let legacy_append_after_shadow =
        std::fs::read(data_dir.join(BLOCKS_APPEND_FILE)).expect("read legacy append");

    let second = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        "active-batch-2",
        &serde_json::json!({"height": 2}),
        &[],
        false,
    );
    let _lease = store.transactional_store_lease().expect("writer lease");
    let commit_lock = store.lock_ordered_commit().expect("lock active commit");
    write_ordered_commit_with_journal_locked(
        &store,
        &commit_lock,
        OrderedCommitWrite {
            ledger: second.ledger.clone(),
            governance: second.governance.clone(),
            shielded: second.shielded.clone(),
            bridge: second.bridge.clone(),
            commit: OrderedCommitArtifacts {
                height: second.height,
                receipt_delta: second.receipt_delta.clone(),
                ordered_batch_id: second.ordered_batch_id.clone(),
                archive_entry: second.archive_entry.clone(),
                block: second.block.clone(),
            },
            validator_registry: None,
        },
    )
    .expect("commit activation height");
    drop(commit_lock);

    assert_eq!(store.read_chain_tip().expect("active tip").height, 2);
    assert_eq!(
        store
            .read_ordered_batches()
            .expect("active ordered batches"),
        vec!["shadow-batch-1".to_owned(), "active-batch-2".to_owned()]
    );
    assert_eq!(
        std::fs::read(data_dir.join(BLOCKS_APPEND_FILE)).expect("reread legacy append"),
        legacy_append_after_shadow,
        "activation height must not append to the legacy block log"
    );
    assert_eq!(
        store
            .transactional_store()
            .expect("open transactional store")
            .verify_logical_integrity()
            .expect("verify activated store")
            .finalized_height,
        2
    );
    std::fs::remove_dir_all(data_dir).expect("remove shadow activation directory");
}

#[test]
fn ordered_history_v2_state_root_is_domain_bound_and_activation_gated() {
    let data_dir = unique_test_dir("postfiat-ordered-history-v2-state-root");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-ordered-history-v2-state-root".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize ordered-history v2 fixture");
    let store = NodeStore::new(&data_dir);
    let mut genesis = store.read_genesis().expect("read genesis");
    genesis.ordered_history_v2_activation_height = Some(1);
    let genesis_hash_hex = genesis_hash(&genesis);
    let empty = postfiat_storage::OrderedHistoryCommitment::genesis(
        &genesis.chain_id,
        &genesis_hash_hex,
        genesis.protocol_version,
    )
    .expect("create empty ordered-history commitment");
    let first = empty.append("batch-1").expect("append first batch");
    let second = first.append("batch-2").expect("append second batch");
    let governance = store.read_governance().expect("read governance");
    let ledger = store.read_ledger().expect("read ledger");
    let shielded = store.read_shielded().expect("read shielded state");
    let bridge = store.read_bridge().expect("read bridge state");

    let first_root =
        replicated_state_root_v2(&genesis, &governance, &ledger, &first, &shielded, &bridge)
            .expect("compute first ordered-history v2 root");
    assert_eq!(
        first_root,
        replicated_state_root_v2(&genesis, &governance, &ledger, &first, &shielded, &bridge,)
            .expect("recompute first ordered-history v2 root")
    );
    assert_ne!(
        first_root,
        replicated_state_root_v2(&genesis, &governance, &ledger, &second, &shielded, &bridge,)
            .expect("compute second ordered-history v2 root")
    );
    assert!(
        replicated_state_root_v2(&genesis, &governance, &ledger, &empty, &shielded, &bridge,)
            .is_err()
    );

    let wrong_domain = postfiat_storage::OrderedHistoryCommitment::genesis(
        "postfiat-wrong-domain",
        &genesis_hash_hex,
        genesis.protocol_version,
    )
    .expect("create wrong-domain commitment")
    .append("batch-1")
    .expect("append wrong-domain batch");
    assert!(replicated_state_root_v2(
        &genesis,
        &governance,
        &ledger,
        &wrong_domain,
        &shielded,
        &bridge,
    )
    .is_err());
    std::fs::remove_dir_all(data_dir).expect("remove ordered-history v2 fixture");
}

#[test]
fn transactional_verify_only_does_not_create_missing_source_or_target() {
    let data_dir = unique_test_dir("postfiat-transactional-verify-missing-source");
    let output_dir = unique_test_dir("postfiat-transactional-verify-missing-output");
    assert!(!data_dir.exists());
    assert!(!output_dir.exists());

    let error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: "00".repeat(48),
        expected_state_root: "11".repeat(48),
        verify_only: true,
    })
    .expect_err("verify-only must not create a missing source or target");
    assert!(
        error.to_string().contains("storage_integrity_key_missing"),
        "{error}"
    );
    assert!(
        !data_dir.exists(),
        "verify-only created the source directory"
    );
    assert!(
        !output_dir.exists(),
        "verify-only created the target directory"
    );
}

#[test]
fn transactional_rebuild_replays_publishes_and_verifies_a_legacy_generation() {
    let data_dir = unique_test_dir("postfiat-transactional-rebuild-source");
    let output_dir = unique_test_dir("postfiat-transactional-rebuild-output");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-transactional-rebuild-test".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize rebuild source");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read rebuild genesis");
    let governance = store.read_governance().expect("read rebuild governance");
    let ledger = store.read_ledger().expect("read rebuild ledger");
    let batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build rebuild source batch")
            .batch;
    let journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &[],
        false,
    );
    apply_activation_journal(&store, &journal);
    let source_tip = store.read_chain_tip().expect("read rebuild source tip");

    let source_before_missing_target = snapshot_activation_test_tree(&data_dir);
    let missing_target_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("verify-only must refuse a missing target without creating it");
    assert!(
        missing_target_error
            .to_string()
            .contains("storage_migration_verify_output_missing"),
        "{missing_target_error}"
    );
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before_missing_target,
        "missing-target refusal mutated the source directory"
    );
    assert!(
        !output_dir.exists(),
        "verify-only created the missing target"
    );

    let report = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("rebuild transactional generation");
    assert!(report.published);
    assert_eq!(report.source_tip, source_tip);
    assert_eq!(report.logical_store_report.finalized_height, 1);
    assert!(data_dir
        .join(postfiat_storage::transactional::TRANSACTIONAL_GENERATION_POINTER_FILE)
        .is_file());

    let source_before_verify = snapshot_activation_test_tree(&data_dir);
    let output_before_verify = snapshot_activation_test_tree(&output_dir);
    let verified = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect("verify rebuilt transactional generation");
    assert!(verified.verify_only);
    assert!(!verified.published);
    assert_eq!(verified.migration_packet_root, report.migration_packet_root);
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before_verify,
        "successful --verify-only mutated the source directory"
    );
    assert_eq!(
        snapshot_activation_test_tree(&output_dir),
        output_before_verify,
        "successful --verify-only mutated the target directory"
    );

    let chain_tip_path = data_dir.join(postfiat_storage::CHAIN_TIP_FILE);
    let chain_tip_bytes = std::fs::read(&chain_tip_path).expect("read chain tip before removal");
    std::fs::remove_file(&chain_tip_path).expect("remove chain tip for read-only reconstruction");
    let source_before_tip_reconstruction = snapshot_activation_test_tree(&data_dir);
    let reconstructed = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect("verify-only should reconstruct a missing chain tip in memory");
    assert_eq!(reconstructed.source_tip, source_tip);
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before_tip_reconstruction,
        "read-only chain-tip reconstruction persisted a repair"
    );
    assert!(
        !chain_tip_path.exists(),
        "read-only verification recreated the chain-tip file"
    );
    std::fs::write(&chain_tip_path, chain_tip_bytes)
        .expect("restore chain tip after read-only test");

    store
        .write_ordered_commit_journal(&journal)
        .expect("write pending source journal for verify-only refusal");
    let source_before_pending_refusal = snapshot_activation_test_tree(&data_dir);
    let output_before_pending_refusal = snapshot_activation_test_tree(&output_dir);
    let read_only_source =
        NodeStore::try_new_read_only(&data_dir).expect("open pending source read-only");
    let recovery_error = recover_ordered_commit_journal(&read_only_source)
        .expect_err("read-only source must reject journal recovery before creating a lock");
    assert!(
        recovery_error
            .to_string()
            .contains("storage_read_only_write_refused"),
        "{recovery_error}"
    );
    drop(read_only_source);
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before_pending_refusal,
        "read-only journal recovery refusal mutated the source directory"
    );
    let pending_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("verify-only must refuse rather than recover a pending source journal");
    assert!(
        pending_error
            .to_string()
            .contains("storage_migration_verify_source_recovery_required"),
        "{pending_error}"
    );
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before_pending_refusal,
        "pending-journal refusal mutated the source directory"
    );
    assert_eq!(
        snapshot_activation_test_tree(&output_dir),
        output_before_pending_refusal,
        "pending-journal refusal mutated the target directory"
    );
    store
        .remove_ordered_commit_journal()
        .expect("remove pending source journal after refusal test");

    let manifest_path = output_dir.join(STORAGE_MIGRATION_MANIFEST_FILE);
    let original_manifest = std::fs::read(&manifest_path).expect("read migration manifest");
    let mut tampered_manifest: StorageMigrationManifestV2 =
        serde_json::from_slice(&original_manifest).expect("decode migration manifest");
    tampered_manifest.block_count = tampered_manifest.block_count.saturating_add(1);
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&tampered_manifest).expect("encode tampered migration manifest"),
    )
    .expect("write tampered migration manifest");
    let manifest_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("tampered migration manifest must reject");
    assert!(manifest_error
        .to_string()
        .contains("storage_migration_manifest_invalid"));
    std::fs::write(&manifest_path, &original_manifest).expect("restore migration manifest");

    let pointer_path =
        data_dir.join(postfiat_storage::transactional::TRANSACTIONAL_GENERATION_POINTER_FILE);
    let database_path =
        output_dir.join(postfiat_storage::transactional::TRANSACTIONAL_DATABASE_FILE);
    let pointer_before = std::fs::read(&pointer_path).expect("read pointer before export tests");
    let database_before = std::fs::read(&database_path).expect("read database before export tests");

    std::fs::remove_file(&manifest_path).expect("remove migration manifest");
    let missing_manifest_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("missing migration manifest must reject");
    assert!(
        missing_manifest_error
            .to_string()
            .contains("storage_migration_manifest_missing"),
        "{missing_manifest_error}"
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after missing manifest"),
        pointer_before
    );
    assert_eq!(
        std::fs::read(&database_path).expect("read database after missing manifest"),
        database_before
    );
    std::fs::write(&manifest_path, &original_manifest).expect("restore missing manifest");

    let checksum_path = output_dir.join(STORAGE_MIGRATION_MANIFEST_CHECKSUM_FILE);
    let original_checksum =
        std::fs::read(&checksum_path).expect("read migration manifest checksum");
    std::fs::remove_file(&checksum_path).expect("remove migration manifest checksum");
    let missing_checksum_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("missing migration checksum must reject");
    assert!(
        missing_checksum_error
            .to_string()
            .contains("storage_migration_manifest_checksum_missing"),
        "{missing_checksum_error}"
    );
    std::fs::write(&checksum_path, &original_checksum).expect("restore missing checksum");

    let mut substituted_checksum = original_checksum.clone();
    let checksum_byte = substituted_checksum
        .first_mut()
        .expect("migration checksum is nonempty");
    *checksum_byte = if *checksum_byte == b'0' { b'1' } else { b'0' };
    std::fs::write(&checksum_path, substituted_checksum).expect("substitute migration checksum");
    let substituted_checksum_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("substituted migration checksum must reject");
    assert!(
        substituted_checksum_error
            .to_string()
            .contains("storage_migration_manifest_checksum_mismatch"),
        "{substituted_checksum_error}"
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after export rejection"),
        pointer_before
    );
    assert_eq!(
        std::fs::read(&database_path).expect("read database after export rejection"),
        database_before
    );
    std::fs::write(&checksum_path, original_checksum).expect("restore migration checksum");

    let canonical_export_path = output_dir.join(STORAGE_CANONICAL_EXPORT_FILE);
    let canonical_export =
        std::fs::read(&canonical_export_path).expect("read migration canonical export");
    assert_eq!(
        report.canonical_export_file, canonical_export_path,
        "rebuild report did not identify the canonical export"
    );
    assert_eq!(
        verified.canonical_export_receipt, report.canonical_export_receipt,
        "verify-only did not reproduce the canonical export receipt"
    );

    std::fs::remove_file(&canonical_export_path).expect("remove migration canonical export");
    let missing_export_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("missing canonical export must reject verify-only");
    assert!(
        missing_export_error
            .to_string()
            .contains("storage_canonical_export_missing"),
        "{missing_export_error}"
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after missing canonical export"),
        pointer_before
    );
    assert_eq!(
        std::fs::read(&database_path).expect("read database after missing canonical export"),
        database_before
    );
    std::fs::write(&canonical_export_path, &canonical_export)
        .expect("restore missing canonical export");

    let mut corrupted_export = canonical_export.clone();
    corrupted_export.pop();
    std::fs::write(&canonical_export_path, corrupted_export)
        .expect("truncate migration canonical export");
    let corrupted_export_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("corrupted canonical export must reject verify-only");
    assert!(
        corrupted_export_error
            .to_string()
            .contains("storage_canonical_export_integrity_failure"),
        "{corrupted_export_error}"
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after corrupted canonical export"),
        pointer_before
    );
    assert_eq!(
        std::fs::read(&database_path).expect("read database after corrupted canonical export"),
        database_before
    );
    std::fs::write(&canonical_export_path, &canonical_export)
        .expect("restore corrupted canonical export");

    let donor_dir = unique_test_dir("postfiat-transactional-rebuild-export-donor");
    let donor_store = store
        .open_transactional_store_at(&donor_dir)
        .expect("open canonical export donor store");
    let donor_tip = ChainTipState {
        schema: source_tip.schema.clone(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        height: 0,
        block_hash: "donor-genesis".to_owned(),
        state_root: "donor-state".to_owned(),
        ordered_batch_count: 0,
        receipt_count: 0,
        history_base_height: 0,
    };
    let donor_commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
        &donor_tip.chain_id,
        &donor_tip.genesis_hash,
        donor_tip.protocol_version,
    )
    .expect("build canonical export donor commitment");
    donor_store
        .initialize(
            &donor_tip,
            &donor_commitment,
            postfiat_storage::CurrentStateUpdate::default(),
        )
        .expect("initialize canonical export donor store");
    let donor_export_path = donor_dir.join("donor-canonical-history.jsonl");
    donor_store
        .write_canonical_jsonl_export(&donor_export_path)
        .expect("write valid canonical export donor");
    std::fs::copy(&donor_export_path, &canonical_export_path)
        .expect("substitute valid foreign canonical export");
    let substituted_export_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("substituted canonical export must reject verify-only");
    assert!(
        substituted_export_error
            .to_string()
            .contains("storage_canonical_export_substituted"),
        "{substituted_export_error}"
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after substituted canonical export"),
        pointer_before
    );
    assert_eq!(
        std::fs::read(&database_path).expect("read database after substituted canonical export"),
        database_before
    );
    std::fs::write(&canonical_export_path, canonical_export)
        .expect("restore substituted canonical export");

    let mut pointer_bytes = std::fs::read(&pointer_path).expect("read generation pointer");
    let pointer_byte = pointer_bytes
        .iter_mut()
        .find(|byte| **byte == b'g')
        .expect("find pointer byte to tamper");
    *pointer_byte = b'G';
    std::fs::write(&pointer_path, pointer_bytes).expect("write tampered generation pointer");
    let pointer_error = NodeStore::new(&data_dir)
        .transactional_generation_pointer()
        .expect_err("tampered generation pointer must reject");
    assert_eq!(
        pointer_error.kind(),
        io::ErrorKind::InvalidData,
        "{pointer_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("remove rebuild source");
    std::fs::remove_dir_all(output_dir).expect("remove rebuild output");
}

#[test]
fn transactional_migration_packet_root_is_shared_across_node_local_state() {
    let source_dir = unique_test_dir("postfiat-shared-migration-root-source");
    let snapshot_dir = unique_test_dir("postfiat-shared-migration-root-snapshot");
    let peer_dir = unique_test_dir("postfiat-shared-migration-root-peer");
    let source_generation = unique_test_dir("postfiat-shared-migration-root-source-generation");
    let peer_generation = unique_test_dir("postfiat-shared-migration-root-peer-generation");
    init(InitOptions {
        data_dir: source_dir.clone(),
        chain_id: "postfiat-shared-migration-root-test".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize shared migration root source");
    let source_store = NodeStore::new(&source_dir);
    let genesis = source_store
        .read_genesis()
        .expect("read shared migration root genesis");
    let governance = source_store
        .read_governance()
        .expect("read shared migration root governance");
    let ledger = source_store
        .read_ledger()
        .expect("read shared migration root ledger");
    let batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build shared migration root batch")
            .batch;
    let journal = activation_test_journal(
        &source_store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &batch.batch_id,
        &batch,
        &[],
        false,
    );
    apply_activation_journal(&source_store, &journal);
    export_snapshot(SnapshotExportOptions {
        data_dir: source_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export shared migration root snapshot");
    import_snapshot(SnapshotImportOptions {
        data_dir: peer_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("validator-peer".to_owned()),
    })
    .expect("import shared migration root peer");

    let source_tip = source_store
        .read_chain_tip()
        .expect("read shared migration root source tip");
    let peer_tip = NodeStore::new(&peer_dir)
        .read_chain_tip()
        .expect("read shared migration root peer tip");
    assert_eq!(
        peer_tip, source_tip,
        "peer did not preserve the certified tip"
    );
    let source_report = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: source_dir.clone(),
        output_dir: source_generation.clone(),
        expected_tip: source_tip.block_hash.clone(),
        expected_state_root: source_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("rebuild shared migration root source");
    let peer_report = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: peer_dir.clone(),
        output_dir: peer_generation.clone(),
        expected_tip: peer_tip.block_hash.clone(),
        expected_state_root: peer_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("rebuild shared migration root peer");
    assert_eq!(
        peer_report.migration_packet_root, source_report.migration_packet_root,
        "activation-bound migration packet root must exclude node-local state"
    );

    let source_manifest: StorageMigrationManifestV2 = serde_json::from_slice(
        &std::fs::read(source_generation.join(STORAGE_MIGRATION_MANIFEST_FILE))
            .expect("read shared source manifest"),
    )
    .expect("decode shared source manifest");
    let peer_manifest: StorageMigrationManifestV2 = serde_json::from_slice(
        &std::fs::read(peer_generation.join(STORAGE_MIGRATION_MANIFEST_FILE))
            .expect("read shared peer manifest"),
    )
    .expect("decode shared peer manifest");
    assert_eq!(
        peer_manifest.current_state_root, source_manifest.current_state_root,
        "consensus current-state migration root must be node independent"
    );
    assert_ne!(
        peer_manifest.node_state_root, source_manifest.node_state_root,
        "local node state must remain independently integrity-bound"
    );
    let source_activation = create_storage_activation_template(StorageActivationTemplateOptions {
        data_dir: source_dir.clone(),
        activation_height: 3,
        record_file: source_dir.join("shared-root-activation.json"),
    })
    .expect("create source activation from shared migration root");
    let peer_activation = create_storage_activation_template(StorageActivationTemplateOptions {
        data_dir: peer_dir.clone(),
        activation_height: 3,
        record_file: peer_dir.join("shared-root-activation.json"),
    })
    .expect("create peer activation from shared migration root");
    assert_eq!(
        peer_activation.record, source_activation.record,
        "all validators must derive one consensus-orderable activation record"
    );
    let mut tampered_local_manifest = peer_manifest;
    tampered_local_manifest.node_state_root = "ab".repeat(48);
    std::fs::write(
        peer_generation.join(STORAGE_MIGRATION_MANIFEST_FILE),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&tampered_local_manifest)
                .expect("encode locally tampered migration manifest")
        ),
    )
    .expect("write locally tampered migration manifest");
    let local_tamper_error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: peer_dir.clone(),
        output_dir: peer_generation.clone(),
        expected_tip: peer_tip.block_hash,
        expected_state_root: peer_tip.state_root,
        verify_only: true,
    })
    .expect_err("node-local manifest tamper must fail the exact-file checksum");
    assert!(
        local_tamper_error
            .to_string()
            .contains("storage_migration_manifest_checksum_mismatch"),
        "{local_tamper_error}"
    );

    std::fs::remove_dir_all(source_dir).expect("remove shared migration source");
    std::fs::remove_dir_all(snapshot_dir).expect("remove shared migration snapshot");
    std::fs::remove_dir_all(peer_dir).expect("remove shared migration peer");
    std::fs::remove_dir_all(source_generation).expect("remove shared source generation");
    std::fs::remove_dir_all(peer_generation).expect("remove shared peer generation");
}

#[test]
fn transactional_verify_only_rejects_a_valid_but_stale_generation_without_mutation() {
    let data_dir = unique_test_dir("postfiat-stale-generation-source");
    let output_dir = unique_test_dir("postfiat-stale-generation-output");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-stale-generation-test".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize stale-generation source");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read stale-generation genesis");
    let mut governance = store
        .read_governance()
        .expect("read stale-generation governance");
    let mut ledger = store.read_ledger().expect("read stale-generation ledger");
    let first_amendment = ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_owned(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: data_dir.join("stale-generation-amendment.json"),
    })
    .expect("ratify first stale-generation amendment");
    let first_batch = build_governance_action_batch(&genesis, vec![first_amendment], Vec::new())
        .expect("build first stale-generation batch");
    let first_receipts =
        execute_governance_batch(&mut governance, Some(&mut ledger), None, &first_batch, 1);
    assert!(first_receipts[0].accepted, "{first_receipts:?}");
    let first = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &first_batch.batch_id,
        &first_batch,
        &first_receipts,
        true,
    );
    apply_activation_journal(&store, &first);
    let frozen_tip = store
        .read_chain_tip()
        .expect("read stale-generation frozen tip");
    rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: frozen_tip.block_hash.clone(),
        expected_state_root: frozen_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("build generation at first tip");

    let pointer_path =
        data_dir.join(postfiat_storage::transactional::TRANSACTIONAL_GENERATION_POINTER_FILE);
    let stale_pointer = std::fs::read(&pointer_path).expect("read valid stale pointer");
    std::fs::remove_file(&pointer_path).expect("temporarily detach transactional generation");
    let legacy_only = NodeStore::new(&data_dir);
    let second_batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build second stale-generation batch")
            .batch;
    let second = activation_test_journal(
        &legacy_only,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &second_batch.batch_id,
        &second_batch,
        &[],
        false,
    );
    assert_eq!(second.height, 2);
    apply_activation_journal(&legacy_only, &second);
    std::fs::write(&pointer_path, &stale_pointer).expect("restore valid stale pointer");
    drop(legacy_only);
    drop(store);

    let current = NodeStore::try_new_read_only(&data_dir)
        .expect("open current legacy source read-only before verification");
    let current_tip = current
        .read_chain_tip()
        .expect("read current legacy source tip");
    assert_eq!(current_tip.height, 2);
    let blocks_before = current
        .read_blocks()
        .expect("read blocks before stale rejection");
    drop(current);
    let source_before = snapshot_activation_test_tree(&data_dir);
    let target_before = snapshot_activation_test_tree(&output_dir);
    let error = rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: current_tip.block_hash.clone(),
        expected_state_root: current_tip.state_root.clone(),
        verify_only: true,
    })
    .expect_err("valid generation at an older certified tip must reject");
    assert!(
        error
            .to_string()
            .contains("storage_migration_manifest_domain_mismatch"),
        "{error}"
    );
    assert_eq!(
        snapshot_activation_test_tree(&data_dir),
        source_before,
        "stale-generation rejection mutated the authenticated source"
    );
    assert_eq!(
        snapshot_activation_test_tree(&output_dir),
        target_before,
        "stale-generation rejection mutated the verification target"
    );
    let current = NodeStore::try_new_read_only(&data_dir)
        .expect("reopen current legacy source read-only after verification");
    assert_eq!(
        current
            .read_blocks()
            .expect("read blocks after stale rejection"),
        blocks_before
    );
    assert_eq!(
        std::fs::read(&pointer_path).expect("read pointer after stale rejection"),
        stale_pointer
    );
    let stale_store = current
        .transactional_store()
        .expect("open still-bound stale generation");
    assert_eq!(
        stale_store
            .meta()
            .expect("read stale generation metadata")
            .finalized_height,
        1
    );

    std::fs::remove_dir_all(data_dir).expect("remove stale-generation source");
    std::fs::remove_dir_all(output_dir).expect("remove stale-generation output");
}

fn scheduled_storage_at_three() -> (PathBuf, PathBuf, String) {
    let data_dir = unique_test_dir("postfiat-existing-chain-storage-activation");
    let output_dir = unique_test_dir("postfiat-existing-chain-storage-generation");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-existing-chain-storage-activation".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize existing-chain activation source");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read existing-chain genesis");
    let mut governance = store
        .read_governance()
        .expect("read existing-chain governance");
    let mut ledger = store.read_ledger().expect("read existing-chain ledger");
    let seed_amendment = ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_owned(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: data_dir.join("seed-amendment.json"),
    })
    .expect("ratify existing-chain seed amendment");
    let seed_batch = build_governance_action_batch(&genesis, vec![seed_amendment], Vec::new())
        .expect("build existing-chain seed batch");
    let seed_receipts =
        execute_governance_batch(&mut governance, Some(&mut ledger), None, &seed_batch, 1);
    assert!(seed_receipts[0].accepted, "{seed_receipts:?}");
    let seed = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &seed_batch.batch_id,
        &seed_batch,
        &seed_receipts,
        true,
    );
    apply_activation_journal(&store, &seed);
    let frozen_tip = store.read_chain_tip().expect("read frozen legacy tip");
    rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        output_dir: output_dir.clone(),
        expected_tip: frozen_tip.block_hash.clone(),
        expected_state_root: frozen_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("build activation migration generation");
    let activation_record_file = data_dir.join("storage-activation-record.json");
    let activation_template =
        create_storage_activation_template(StorageActivationTemplateOptions {
            data_dir: data_dir.clone(),
            activation_height: 3,
            record_file: activation_record_file.clone(),
        })
        .expect("create storage activation template");
    let activated_record_id = activation_template.record.activation_id.clone();
    let activation_amendment_file = data_dir.join("storage-activation-amendment.json");
    ratify_storage_activation(StorageActivationRatificationOptions {
        data_dir: data_dir.clone(),
        record_file: activation_record_file.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        amendment_file: activation_amendment_file.clone(),
    })
    .expect("authorize storage activation");
    let activation_batch = create_storage_activation_batch(StorageActivationBatchOptions {
        data_dir: data_dir.clone(),
        record_file: activation_record_file,
        authorization_amendment_file: activation_amendment_file,
        batch_file: data_dir.join("storage-activation-batch.json"),
    })
    .expect("create authorized storage activation batch");
    let receipts = execute_governance_batch(
        &mut governance,
        Some(&mut ledger),
        None,
        &activation_batch,
        2,
    );
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
    let scheduling = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &activation_batch.batch_id,
        &activation_batch,
        &receipts,
        true,
    );
    apply_activation_journal(&store, &scheduling);
    assert_eq!(
        store
            .read_chain_tip()
            .expect("legacy scheduling tip")
            .height,
        2
    );
    assert_eq!(
        store
            .transactional_store()
            .expect("open scheduled generation")
            .meta()
            .expect("read scheduled metadata")
            .scheduled_activation_height,
        Some(3)
    );
    (data_dir, output_dir, activated_record_id)
}

#[test]
fn switch_regression_storage_parent() {
    let (dir, generation, _) = scheduled_storage_at_three();
    let store = NodeStore::new(&dir);
    let g = store.read_genesis().unwrap();
    let batch = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&g), vec![])
        .unwrap()
        .batch;
    let file = dir.join("next.json");
    std::fs::write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let build = |effects| {
        crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
            &store,
            BATCH_KIND_TRANSPARENT,
            &file,
            None,
            effects,
        )
        .unwrap()
        .0
    };
    let original = build(None);
    let old_tip = store.read_chain_tip().unwrap();
    crate::cobalt_authority::TEST_RELEASE.set(Some(3));
    verify_blocks(NodeOptions {
        data_dir: dir.clone(),
    })
    .unwrap();
    assert_eq!(old_tip, store.read_chain_tip().unwrap());
    let projected = build(None);
    assert_eq!(projected, build(Some(&[])));
    assert_ne!(original, projected);
    apply_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file: file,
        certificate_file: None,
    })
    .unwrap();
    assert_eq!(
        store.read_chain_tip().unwrap().state_root,
        projected.state_root
    );
    assert_eq!(
        store
            .transactional_store()
            .unwrap()
            .meta()
            .unwrap()
            .scheduled_activation_height,
        None
    );
    verify_blocks(NodeOptions {
        data_dir: dir.clone(),
    })
    .unwrap();
    crate::cobalt_authority::TEST_RELEASE.set(None);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(generation).unwrap();
}

#[test]
fn existing_chain_governance_schedule_switches_only_at_the_recorded_height() {
    let (data_dir, output_dir, activated_record_id) = scheduled_storage_at_three();
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().unwrap();
    let mut governance = store.read_governance().unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let legacy_blocks_before_activation =
        std::fs::read(data_dir.join(BLOCKS_APPEND_FILE)).expect("read legacy blocks before switch");

    let active_batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build first active batch")
            .batch;
    let active = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &active_batch.batch_id,
        &active_batch,
        &[],
        false,
    );
    assert_eq!(active.height, 3);
    apply_activation_journal(&store, &active);
    assert_eq!(
        store
            .read_chain_tip()
            .expect("active transactional tip")
            .height,
        3
    );
    assert_eq!(
        std::fs::read(data_dir.join(BLOCKS_APPEND_FILE)).expect("read legacy blocks after switch"),
        legacy_blocks_before_activation,
        "activation height must not append to legacy history"
    );
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay existing-chain activation boundary");

    let archive_handoff_file = data_dir.join("active-storage-archive-handoff.json");
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: data_dir.clone(),
        from_height: 1,
        to_height: 1,
        archive_uri: Some("archive://postfiat/active-storage-test".to_owned()),
        output_file: archive_handoff_file.clone(),
        overwrite: false,
    })
    .expect("create active transactional archive handoff");
    let mut prune_options = HistoryOptions::with_defaults(data_dir.clone());
    prune_options.retain_recent_blocks = 2;
    prune_options.minimum_replay_window_blocks = 0;
    prune_options.prune_up_to_height = Some(1);
    prune_options.archive_handoff_file = Some(archive_handoff_file);
    // The read summary block 3 wrote carries the meta the prune changes.
    let summary_path = data_dir.join(crate::rpc_read_summary::RPC_READ_SUMMARY_FILE);
    assert!(summary_path.is_file(), "no read summary before the prune");
    let prune = history_prune(prune_options).expect("prune active transactional history");
    assert_eq!(prune.checkpoint.pruned_up_to_height, 1);
    assert!(
        !summary_path.exists(),
        "history-prune left the read summary"
    );
    super::rpc_read_summary_commit_tests::assert_reads_fall_back_to_the_store(
        &data_dir,
        "after history-prune",
    );
    let pruned_store = store
        .transactional_store()
        .expect("open pruned transactional generation");
    assert!(pruned_store.block(1).expect("read pruned height").is_none());
    assert!(pruned_store
        .block(2)
        .expect("read retained height")
        .is_some());
    assert_eq!(
        pruned_store
            .meta()
            .expect("read pruned transactional metadata")
            .history_base_height,
        1
    );
    assert!(pruned_store
        .current_state_raw("retained_history_checkpoint")
        .expect("read pruned transactional checkpoint")
        .is_some());
    assert!(
        !data_dir.join(HISTORY_CHECKPOINT_FILE).exists(),
        "active prune must not publish a parallel legacy checkpoint"
    );

    let snapshot_dir = unique_test_dir("postfiat-active-storage-snapshot");
    let restored_dir = unique_test_dir("postfiat-active-storage-snapshot-restore");
    let snapshot = export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export active transactional snapshot");
    let restored = import_snapshot(SnapshotImportOptions {
        data_dir: restored_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("validator-restored".to_owned()),
    })
    .expect("import active transactional snapshot");
    assert_eq!(restored.block_height, snapshot.block_height);
    assert_eq!(restored.block_tip_hash, snapshot.block_tip_hash);
    assert_eq!(restored.state_root, snapshot.state_root);
    let restored_store = NodeStore::new(&restored_dir);
    assert!(restored_store
        .transactional_storage_active()
        .expect("restored snapshot transactional activation status"));
    let restored_transactional = restored_store
        .transactional_store()
        .expect("open restored snapshot transactional store");
    let restored_meta = restored_transactional
        .meta()
        .expect("read restored snapshot transactional metadata");
    assert_eq!(restored_meta.finalized_height, 3);
    assert_eq!(restored_meta.history_base_height, 1);
    assert!(restored_transactional
        .current_state_raw("retained_history_checkpoint")
        .expect("read restored retained checkpoint")
        .is_some());
    assert_transactional_logical_equivalence(&pruned_store, &restored_transactional);
    verify_blocks(NodeOptions {
        data_dir: restored_dir.clone(),
    })
    .expect("replay restored active transactional snapshot");

    let mut late_cancellation = postfiat_types::StorageCommitmentCancellationRecordV1 {
        schema: postfiat_types::STORAGE_COMMITMENT_CANCELLATION_SCHEMA_V1.to_owned(),
        cancellation_id: "0".repeat(96),
        activation_id: activated_record_id,
        authorization_amendment_id: "0".repeat(96),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        cancellation_height: 4,
        reason: "late rollback attempt".to_owned(),
    };
    late_cancellation.cancellation_id = late_cancellation
        .expected_cancellation_id()
        .expect("derive late cancellation id");
    let late_authorization = ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        kind: late_cancellation.authorization_kind(),
        value: 4,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: data_dir.join("late-storage-cancellation-amendment.json"),
    })
    .expect("ratify late cancellation authorization");
    late_cancellation.authorization_amendment_id = late_authorization.amendment_id.clone();
    let late_batch = build_storage_commitment_cancellation_batch(
        &genesis,
        late_authorization,
        late_cancellation,
    )
    .expect("build late cancellation batch");
    let late_receipts =
        execute_governance_batch(&mut governance, Some(&mut ledger), None, &late_batch, 4);
    assert_eq!(late_receipts.len(), 1);
    assert!(!late_receipts[0].accepted, "{late_receipts:?}");
    assert_eq!(
        late_receipts[0].code,
        "storage_commitment_cancellation_rejected"
    );
    assert!(late_receipts[0]
        .message
        .contains("cannot be cancelled at or after activation"));

    std::fs::remove_dir_all(data_dir).expect("remove existing-chain activation source");
    std::fs::remove_dir_all(output_dir).expect("remove existing-chain activation generation");
    std::fs::remove_dir_all(snapshot_dir).expect("remove active snapshot");
    std::fs::remove_dir_all(restored_dir).expect("remove active snapshot restore");
}

#[test]
fn existing_chain_storage_activation_can_cancel_only_before_cutover() {
    let data_dir = unique_test_dir("postfiat-existing-chain-storage-cancellation");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-existing-chain-storage-cancellation".to_owned(),
        node_id: "validator-0".to_owned(),
        validator_count: 1,
    })
    .expect("initialize existing-chain cancellation source");
    check_storage_cancellation(data_dir.clone(), |_, _, _, _, _| {});
    fs::remove_dir_all(data_dir).expect("remove cancellation source");
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn guarded_storage_schedule_and_cancellation_replay() {
    use postfiat_rpc_sdk::root_accounts::{Domain, GovernanceBackup};
    use postfiat_types::root_accounts::{account_policy_batch_id, ChainHash, GovernanceRoster};

    let data_dir = unique_test_dir("postfiat-guarded-storage-cancellation");
    let signer = GovernanceBackup::generate().unwrap();
    let mut genesis = Genesis::new_with_validator_count("guarded-storage-cancellation", 1);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.account_governance = Some(GovernanceRoster {
        members: vec![signer.member("member".into())],
        threshold: 1,
    });
    let council = super::fastpay_account_epoch::init_single_validator_profile(&data_dir, &mut genesis);
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    check_storage_cancellation(data_dir.clone(), |genesis, governance, ledger, batch, height| {
        let mut guarded = batch.clone();
        guarded.root_approval = Some(
            serde_json::from_value(serde_json::json!({
                "nonce": governance.account_governance_nonce + 1, "inclusion_height": height
            }))
            .unwrap(),
        );
        assert!(crate::execution_actions::verify_account_governance(
            genesis, governance, &guarded, height
        )
        .is_err());
        let mut trial = ledger.clone();
        let mut trial_governance = governance.clone();
        let refused = execute_governance_batch(
            &mut trial_governance,
            Some(&mut trial),
            Some(genesis),
            &guarded,
            height,
        );
        assert_eq!(refused[0].code, "account_governance_refused");
        assert_eq!(refused[0].fee_charged, 0);
        assert_eq!(trial, *ledger);
        assert_eq!(trial_governance, *governance);
        signer.approve(&domain, &mut guarded, "member", 0).unwrap();
        crate::execution_actions::verify_account_governance(genesis, governance, &guarded, height)
            .unwrap();
        let accepted = execute_governance_batch(
            &mut trial_governance,
            Some(&mut trial),
            Some(genesis),
            &guarded,
            height,
        );
        assert_eq!(accepted.len(), 1);
        assert!(accepted[0].accepted, "{accepted:?}");
        assert_eq!(trial_governance.account_governance_nonce, governance.account_governance_nonce + 1);
        let mut replay = governance.clone();
        let mut replay_ledger = ledger.clone();
        let replayed = crate::execution_actions::execute_archived_governance_batch(
            &mut replay,
            Some(&mut replay_ledger),
            Some(genesis),
            &guarded,
            height,
        );
        assert_eq!(replayed, accepted);
        assert_eq!(replay, trial_governance);
        assert_eq!(replay_ledger, trial);

        // A proposed block on this profile needs the validator council's
        // independent approval of the same amendment.
        super::fastpay_account_epoch::approve_profile_batch(
            genesis,
            &council,
            batch,
            governance.profile_governance_nonce + 1,
            height,
        );
    });

    // Storage amendments require council approval. Commit account policy on
    // the same chain so replay must also advance the independent root nonce.
    let store = NodeStore::new(&data_dir);
    for (height, nonce, retirement) in [(5, 1, 12), (6, 2, 11), (7, 3, 10)] {
        let approval = serde_json::from_value(serde_json::json!({
            "nonce": nonce, "inclusion_height": height, "retire_everyday_at": retirement,
        }))
        .unwrap();
        let id = account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
        let mut batch = GovernanceActionBatch::new(id, vec![]);
        batch.root_approval = Some(approval);
        signer.approve(&domain, &mut batch, "member", 0).unwrap();
        let batch_file = data_dir.join(format!("policy-{height}.json"));
        fs::write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
        let certificate = super::genesis_external_lane_tests::release_path::signed_batch_certificate(
            &data_dir,
            &batch_file,
            &format!("policy-{height}"),
            BATCH_KIND_GOVERNANCE,
            &data_dir.join(VALIDATOR_KEYS_FILE),
        );
        let receipts = apply_governance_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: Some(certificate),
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        let persisted = store.read_governance().unwrap();
        assert_eq!(persisted.account_governance_nonce, nonce);
        assert_eq!(persisted.everyday_retirement_height, Some(retirement));
        let archive = store.read_batch_archive().unwrap();
        let entry = archive.find(BATCH_KIND_GOVERNANCE, &batch.batch_id).unwrap();
        let saved: GovernanceActionBatch = serde_json::from_str(&entry.payload_json).unwrap();
        assert_eq!(saved, batch);
    }
    let report = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay storage cancellation and account policy");
    assert!(report.verified);
    assert_eq!(report.block_count, 7);
    fs::remove_dir_all(data_dir).expect("remove guarded cancellation source");
}

fn check_storage_cancellation(
    data_dir: PathBuf,
    sign: impl Fn(&Genesis, &GovernanceState, &LedgerState, &mut GovernanceActionBatch, u64),
) {
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("read cancellation genesis");
    let mut governance = store
        .read_governance()
        .expect("read cancellation governance");
    let mut ledger = store.read_ledger().expect("read cancellation ledger");

    let seed_amendment = ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_owned(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: data_dir.join("cancellation-seed-amendment.json"),
    })
    .expect("ratify cancellation seed amendment");
    let mut seed_batch = build_governance_action_batch(&genesis, vec![seed_amendment], Vec::new())
        .expect("build cancellation seed batch");
    sign(&genesis, &governance, &ledger, &mut seed_batch, 1);
    let seed_receipts = execute_governance_batch(
        &mut governance,
        Some(&mut ledger),
        Some(&genesis),
        &seed_batch,
        1,
    );
    assert!(seed_receipts[0].accepted, "{seed_receipts:?}");
    let seed = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &seed_batch.batch_id,
        &seed_batch,
        &seed_receipts,
        true,
    );
    apply_activation_journal(&store, &seed);

    let frozen_tip = store
        .read_chain_tip()
        .expect("read cancellation frozen tip");
    rebuild_transactional_storage(StorageMigrationOptions {
        data_dir: data_dir.clone(),
        // Cancellation leaves the generation pointer in place. Keep its
        // database until the caller finishes committing and replaying blocks.
        output_dir: data_dir.join("transactional-generation-v1"),
        expected_tip: frozen_tip.block_hash.clone(),
        expected_state_root: frozen_tip.state_root.clone(),
        verify_only: false,
    })
    .expect("build cancellation migration generation");
    let activation_record_file = data_dir.join("cancellable-storage-activation-record.json");
    let activation_template =
        create_storage_activation_template(StorageActivationTemplateOptions {
            data_dir: data_dir.clone(),
            activation_height: 4,
            record_file: activation_record_file.clone(),
        })
        .expect("create cancellable storage activation template");
    let activation_id = activation_template.record.activation_id.clone();
    let activation_amendment_file = data_dir.join("cancellable-storage-activation-amendment.json");
    ratify_storage_activation(StorageActivationRatificationOptions {
        data_dir: data_dir.clone(),
        record_file: activation_record_file.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        amendment_file: activation_amendment_file.clone(),
    })
    .expect("authorize cancellable storage activation");
    let mut activation_batch = create_storage_activation_batch(StorageActivationBatchOptions {
        data_dir: data_dir.clone(),
        record_file: activation_record_file,
        authorization_amendment_file: activation_amendment_file,
        batch_file: data_dir.join("cancellable-storage-activation-batch.json"),
    })
    .expect("create cancellable storage activation batch");
    sign(&genesis, &governance, &ledger, &mut activation_batch, 2);
    let activation_receipts = execute_governance_batch(
        &mut governance,
        Some(&mut ledger),
        Some(&genesis),
        &activation_batch,
        2,
    );
    assert!(activation_receipts[0].accepted, "{activation_receipts:?}");
    let scheduling = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &activation_batch.batch_id,
        &activation_batch,
        &activation_receipts,
        true,
    );
    apply_activation_journal(&store, &scheduling);
    assert_eq!(
        store
            .transactional_store()
            .expect("open scheduled cancellation generation")
            .meta()
            .expect("read scheduled cancellation metadata")
            .scheduled_activation_height,
        Some(4)
    );

    let cancellation_record_file = data_dir.join("storage-cancellation-record.json");
    create_storage_cancellation_template(StorageCancellationTemplateOptions {
        data_dir: data_dir.clone(),
        activation_id,
        reason: "pre-activation operator rollback rehearsal".to_owned(),
        record_file: cancellation_record_file.clone(),
    })
    .expect("create storage cancellation template");
    let cancellation_amendment_file = data_dir.join("storage-cancellation-amendment.json");
    ratify_storage_cancellation(StorageCancellationRatificationOptions {
        data_dir: data_dir.clone(),
        record_file: cancellation_record_file.clone(),
        validators: vec!["validator-0".to_owned()],
        support: vec!["validator-0".to_owned()],
        amendment_file: cancellation_amendment_file.clone(),
    })
    .expect("authorize storage cancellation");
    let mut cancellation_batch =
        create_storage_cancellation_batch(StorageCancellationBatchOptions {
            data_dir: data_dir.clone(),
            record_file: cancellation_record_file,
            authorization_amendment_file: cancellation_amendment_file,
            batch_file: data_dir.join("storage-cancellation-batch.json"),
        })
        .expect("create authorized storage cancellation batch");
    sign(&genesis, &governance, &ledger, &mut cancellation_batch, 3);
    let cancellation_receipts = execute_governance_batch(
        &mut governance,
        Some(&mut ledger),
        Some(&genesis),
        &cancellation_batch,
        3,
    );
    assert_eq!(cancellation_receipts.len(), 1);
    assert!(
        cancellation_receipts[0].accepted,
        "{cancellation_receipts:?}"
    );
    assert_eq!(
        cancellation_receipts[0].code,
        "storage_commitment_activation_cancelled"
    );
    let cancellation_journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_GOVERNANCE,
        &cancellation_batch.batch_id,
        &cancellation_batch,
        &cancellation_receipts,
        true,
    );
    apply_activation_journal(&store, &cancellation_journal);
    assert_eq!(
        store
            .transactional_store()
            .expect("open cancelled generation")
            .meta()
            .expect("read cancelled metadata")
            .scheduled_activation_height,
        None
    );
    assert!(!store
        .transactional_storage_active()
        .expect("read cancelled activation status"));

    let legacy_bytes_before_height_four = std::fs::metadata(data_dir.join(BLOCKS_APPEND_FILE))
        .expect("read pre-height-four legacy block metadata")
        .len();
    let former_activation_batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build former activation-height batch")
            .batch;
    let former_activation_journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &former_activation_batch.batch_id,
        &former_activation_batch,
        &[],
        false,
    );
    assert_eq!(former_activation_journal.height, 4);
    apply_activation_journal(&store, &former_activation_journal);
    assert!(
        std::fs::metadata(data_dir.join(BLOCKS_APPEND_FILE))
            .expect("read post-height-four legacy block metadata")
            .len()
            > legacy_bytes_before_height_four,
        "a cancelled activation must keep the former cutover height on legacy storage"
    );
    assert!(!store
        .transactional_storage_active()
        .expect("read former activation status"));
    let report = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay cancelled storage activation");
    assert!(report.verified);
}

#[test]
fn ambiguous_active_transactional_state_blocks_vote_without_mutation() {
    let data_dir = unique_test_dir("postfiat-active-storage-vote-block");
    let mut genesis =
        Genesis::try_new_with_validator_count("postfiat-active-storage-vote-block", 1)
            .expect("create active-storage vote-block genesis");
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.consensus_v2_activation_height = Some(2);
    lifecycle_queries::init_with_genesis(
        data_dir.clone(),
        "validator-0".to_owned(),
        genesis.clone(),
    )
    .expect("initialize active-storage vote-block fixture");
    let store = NodeStore::new(&data_dir);
    let governance = store.read_governance().expect("read vote-block governance");
    let ledger = store.read_ledger().expect("read vote-block ledger");
    let first_batch =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), Vec::new())
            .expect("build vote-block activation batch")
            .batch;
    let first_journal = activation_test_journal(
        &store,
        &genesis,
        &governance,
        &ledger,
        BATCH_KIND_TRANSPARENT,
        &first_batch.batch_id,
        &first_batch,
        &[],
        false,
    );
    apply_activation_journal(&store, &first_journal);
    assert!(store
        .transactional_storage_active()
        .expect("read active-storage status"));

    let second_batch_file = data_dir.join("vote-block-second-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfstoragevoteblock00000000000000000000".to_owned(),
        amount: 1,
        batch_file: second_batch_file.clone(),
    })
    .expect("create vote-block second batch");
    let proposal_file = data_dir.join("vote-block-second-proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_owned()),
        batch_file: second_batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: None,
    })
    .expect("build healthy proposal before storage ambiguity");
    let consensus_proposal = create_consensus_v2_proposal_for_block(
        &data_dir,
        &proposal,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("build healthy consensus-v2 proposal before storage ambiguity");
    let prepare_votes = ["validator-0"]
        .into_iter()
        .map(|validator_id| {
            create_consensus_v2_prepare_vote(
                &data_dir,
                &consensus_proposal,
                None,
                &data_dir.join(VALIDATOR_KEYS_FILE),
                validator_id,
            )
            .expect("build healthy prepare vote before storage ambiguity")
        })
        .collect::<Vec<_>>();
    let prepare_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        consensus_proposal.round,
        postfiat_types::ConsensusV2Phase::Prepare,
        Some(consensus_proposal.block.clone()),
        prepare_votes,
    )
    .expect("build healthy prepare QC before storage ambiguity");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("read validator keys");
    let validator = validator_keys
        .validators
        .iter()
        .find(|record| record.node_id == "validator-0")
        .expect("find validator-0 key")
        .clone();
    let split_key_file = data_dir.join("validator-0.vote-block.private.json");
    write_validator_key_file(
        &split_key_file,
        &ValidatorKeyFile {
            validators: vec![validator],
        },
    )
    .expect("write split vote-block key");
    drop(store);
    let sweep_dir = unique_test_dir("postfiat-active-storage-vote-block-sweep");
    let sweep_store = NodeStore::new(&sweep_dir);
    drop(
        sweep_store
            .transactional_store()
            .expect("sweep active database handle before raw corruption"),
    );
    drop(sweep_store);

    let database_path = data_dir.join(postfiat_storage::transactional::TRANSACTIONAL_DATABASE_FILE);
    let mut corrupted = std::fs::read(&database_path).expect("read active database");
    let positions = corrupted
        .windows(first_batch.batch_id.len())
        .enumerate()
        .filter_map(|(offset, candidate)| {
            (candidate == first_batch.batch_id.as_bytes()).then_some(offset)
        })
        .collect::<Vec<_>>();
    assert!(
        positions.len() >= 3,
        "expected active batch ID in multiple authenticated tables"
    );
    for position in &positions {
        corrupted[position + first_batch.batch_id.len() / 2] ^= 1;
    }
    std::fs::write(&database_path, &corrupted).expect("corrupt active transactional state");

    let vote_file = data_dir.join("ambiguous-storage.block-vote.json");
    let error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: split_key_file.clone(),
        validator_id: None,
        batch_file: Some(second_batch_file.clone()),
        proposal_file: Some(proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_file: vote_file.clone(),
    })
    .expect_err("ambiguous active storage must block voting");
    assert!(
        error.to_string().contains("storage_database_error")
            || error.to_string().contains("storage_integrity_failure")
            || error
                .to_string()
                .contains("storage_vote_blocked_ambiguous_local_state"),
        "{error}"
    );
    assert!(
        !vote_file.exists(),
        "a vote was durably emitted from ambiguous storage"
    );

    let verified_vote_file = data_dir.join("ambiguous-storage-verified.block-vote.json");
    let verified_error =
        create_block_vote_for_verified_proposal(BlockVoteForVerifiedProposalOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            key_file: split_key_file.clone(),
            validator_id: Some("validator-0".to_owned()),
            proposal: proposal.clone(),
            block_height: Some(proposal.block_height),
            vote_file: verified_vote_file.clone(),
        })
        .expect_err("preverified proposal must not bypass the storage vote guard");
    assert!(
        verified_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{verified_error}"
    );
    assert!(
        !verified_vote_file.exists(),
        "the preverified-proposal path emitted a vote from ambiguous storage"
    );

    let mut unsigned_proposal = proposal.clone();
    unsigned_proposal.signature = None;
    let proposal_sign_error =
        sign_verified_block_proposal(&data_dir, unsigned_proposal, &split_key_file, "validator-0")
            .expect_err("block proposal signing must not bypass the storage vote guard");
    assert!(
        proposal_sign_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{proposal_sign_error}"
    );

    let timeout_vote_file = data_dir.join("ambiguous-storage.timeout-vote.json");
    let timeout_error = create_block_timeout_vote(BlockTimeoutVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        key_file: split_key_file.clone(),
        validator_id: Some("validator-0".to_owned()),
        block_height: proposal.block_height,
        view: proposal.view,
        high_qc_id: "ambiguous-storage-high-qc".to_owned(),
        vote_file: timeout_vote_file.clone(),
    })
    .expect_err("timeout vote signing must not bypass the storage vote guard");
    assert!(
        timeout_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{timeout_error}"
    );
    assert!(
        !timeout_vote_file.exists(),
        "the timeout path emitted a vote from ambiguous storage"
    );

    let consensus_error =
        create_consensus_v2_proposal_for_block(&data_dir, &proposal, None, &split_key_file)
            .expect_err("consensus-v2 proposal signing must block on ambiguous storage");
    assert!(
        consensus_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{consensus_error}"
    );

    let prepare_error = create_consensus_v2_prepare_vote(
        &data_dir,
        &consensus_proposal,
        None,
        &split_key_file,
        "validator-0",
    )
    .expect_err("consensus-v2 prepare voting must block on ambiguous storage");
    assert!(
        prepare_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{prepare_error}"
    );

    let precommit_error =
        create_consensus_v2_precommit_vote(&data_dir, &prepare_qc, &split_key_file, "validator-0")
            .expect_err("consensus-v2 precommit voting must block on ambiguous storage");
    assert!(
        precommit_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{precommit_error}"
    );

    let consensus_timeout_error = create_consensus_v2_timeout_vote(
        &data_dir,
        consensus_proposal.round,
        &split_key_file,
        "validator-0",
    )
    .expect_err("consensus-v2 timeout voting must block on ambiguous storage");
    assert!(
        consensus_timeout_error
            .to_string()
            .contains("storage_vote_blocked_ambiguous_local_state"),
        "{consensus_timeout_error}"
    );

    // The bounded writer lease opens and closes the database around every
    // attempt, and redb rewrites shutdown and allocator bookkeeping on each
    // cycle, so whole-file byte identity no longer holds. The settled
    // recovery state is instead pinned directly: every deliberately
    // corrupted byte must remain corrupted (no repair, no healing, no
    // content mutation) across repeated blocked votes.
    let assert_corruption_settled = |label: &str| {
        let current = std::fs::read(&database_path).expect(label);
        for position in &positions {
            assert_eq!(
                current[position + first_batch.batch_id.len() / 2],
                corrupted[position + first_batch.batch_id.len() / 2],
                "blocked voting mutated the ambiguous corrupted state at byte {position}"
            );
        }
    };
    assert_corruption_settled("read database after first blocked vote");
    let second_vote_file = data_dir.join("ambiguous-storage-second.block-vote.json");
    let second_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: split_key_file,
        validator_id: None,
        batch_file: Some(second_batch_file),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_file: second_vote_file.clone(),
    })
    .expect_err("repeated vote attempt from ambiguous storage must remain blocked");
    assert!(
        second_error.to_string().contains("storage_database_error")
            || second_error
                .to_string()
                .contains("storage_integrity_failure")
            || second_error
                .to_string()
                .contains("storage_vote_blocked_ambiguous_local_state"),
        "{second_error}"
    );
    assert!(
        !second_vote_file.exists(),
        "a repeated attempt emitted a vote from ambiguous storage"
    );
    assert_corruption_settled("read database after repeated blocked vote");

    std::fs::remove_dir_all(data_dir).expect("remove active-storage vote-block fixture");
    std::fs::remove_dir_all(sweep_dir).expect("remove active-storage sweep fixture");
}

#[test]
fn carried_over_genesis_and_raw_ledger_component_are_domain_bound() -> io::Result<()> {
    use crate::state_commitment::ordered_history_state_root;
    use postfiat_storage::OrderedHistoryCommitment;

    let mut genesis = Genesis::new("carried-over-vector");
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = Some(1);
    let legacy_json = genesis.to_json().unwrap();
    assert!(!legacy_json.contains("ledger_engine"));
    genesis.ledger_engine_row_version = Some(1);
    assert!(genesis.validate().is_err());
    genesis.ledger_engine_activation_height = Some(1);
    // Keep the original raw state-root vector byte-for-byte, but refuse
    // this pre-profile engine configuration at the genesis boundary.
    assert!(Genesis::from_json(&genesis.to_json().unwrap()).is_err());

    let genesis_digest = genesis_hash(&genesis);
    let start = OrderedHistoryCommitment::genesis(
        &genesis.chain_id,
        &genesis_digest,
        genesis.protocol_version,
    )?;
    let first = start.append("first")?;
    let governance = GovernanceState::new(1);
    let ledger = LedgerState::empty();
    let shielded = ShieldedState::empty();
    let bridge = BridgeState::empty();
    let hash = |history: &OrderedHistoryCommitment, component| {
        ordered_history_state_root(
            &genesis,
            &governance,
            &ledger,
            history,
            &shielded,
            &bridge,
            component,
        )
    };
    let root = [0xa5; 48];
    assert!(hash(&first, None).is_err());
    assert!(hash(&start, Some(&root)).is_err());
    let mut wrong = first.clone();
    wrong.chain_id.push('x');
    assert!(hash(&wrong, Some(&root)).is_err());

    // Independent SHA3-384 vector with a raw binary component between
    // governance and the ordered-history fields.
    assert_eq!(
        hash(&first, Some(&root))?,
        "c015844f2155213bf795f7051ee6c92ddc882a54042a7ce937419bf2acc7ed29314223d796f2d0b286ff18080eaf4eb6"
    );
    assert_ne!(hash(&first, Some(&root))?, hash(&first, Some(&[0; 48]))?);

    let mut invalid_ledger = ledger;
    invalid_ledger
        .collected_private_fees
        .insert("unknown-issued-series".into(), 1);
    assert!(ordered_history_state_root(
        &genesis,
        &governance,
        &invalid_ledger,
        &first,
        &shielded,
        &bridge,
        Some(&root)
    )
    .is_err());
    let mut invalid_shielded = shielded;
    invalid_shielded.pq_fixture = Some(postfiat_types::PqFixtureState {
        commitments: vec![],
        spent_serials: vec![],
        root: String::new(),
        reserve: 0,
    });
    assert!(ordered_history_state_root(
        &genesis,
        &governance,
        &LedgerState::empty(),
        &first,
        &invalid_shielded,
        &bridge,
        Some(&root)
    )
    .is_err());
    Ok(())
}

#[cfg(not(feature = "keyed-ledger"))]
#[test]
fn validator_without_engine_rejects_engine_genesis_before_initialization_or_signing(
) -> io::Result<()> {
    let fixture = unique_test_dir("ledger-engine-profile-refusal");
    std::fs::create_dir(&fixture)?;
    let store = NodeStore::new(&fixture);
    let mut genesis = Genesis::new("carried-over-validator");
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    let unsupported = crate::state_commitment::require_validator_ledger_profile(&genesis).unwrap_err();
    assert_eq!(unsupported.kind(), io::ErrorKind::Unsupported);
    assert!(unsupported.to_string().contains("requires a keyed-ledger node"));
    genesis.root_account_hash = None;
    assert!(store.write_genesis(&genesis).is_err());
    let genesis_file = fixture.join("input.json");
    std::fs::write(&genesis_file, genesis.to_json().expect("serialize genesis"))?;
    let data_dir = fixture.join("validator");
    let init_error = init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: data_dir.clone(),
        node_id: "validator-0".into(),
        genesis_file,
    })
    .expect_err("refuse a validator without a signing-compatible row projection");
    assert!(
        init_error.to_string().contains("root_account_hash"),
        "{init_error}"
    );
    assert!(!data_dir.exists());
    std::fs::copy(fixture.join("input.json"), fixture.join(GENESIS_FILE))?;
    // Add the normal integrity tag before validation rejects the historical profile.
    let migration = NodeStore::try_new_for_legacy_migration(&fixture)?;
    assert!(migration.read_genesis().unwrap_err().to_string().contains("root_account_hash"));
    let guard_error = crate::storage_vote_guard::require_unambiguous_storage_for_vote(&fixture, 1, None)
        .expect_err("refuse to sign from an unsupported preexisting data directory");
    assert_eq!(guard_error.kind(), io::ErrorKind::InvalidData);
    assert!(guard_error.to_string().contains("root_account_hash"), "{guard_error}");
    std::fs::remove_dir_all(fixture)
}

#[cfg(feature = "new-devnet-accounts")]
fn init_test_engine(dir: &Path, chain_id: &str) -> io::Result<Genesis> {
    let mut genesis = Genesis::new(chain_id);
    super::fastpay_account_epoch::init_engine_profile(dir, &mut genesis)?;
    Ok(genesis)
}

#[cfg(feature = "new-devnet-accounts")]
pub(super) fn engine_transfer_batch(
    store: &NodeStore,
    genesis: &Genesis,
    ledger: &LedgerState,
) -> TransactionBatch {
    use postfiat_rpc_sdk::root_accounts::{
        sign_control, Domain, EverydayBackup, Operation, RootBackup,
    };
    let root: RootBackup =
        serde_json::from_slice(&fs::read(store.data_dir().join(FAUCET_KEY_FILE)).unwrap()).unwrap();
    let domain = Domain {
        chain_hash: genesis.root_account_hash.unwrap(),
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let key = EverydayBackup::from_seed(&[17; 32]).unwrap();
    let account = ledger.account(&root.address.to_string()).unwrap();
    let epoch = account.root_authority.as_ref().unwrap().epoch;
    if epoch == 0 {
        let consent = key.consent(&domain, root.address, 0).unwrap();
        let tx = sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 1500).unwrap();
        return postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
            &mempool_batch_domain(genesis),
            vec![],
            vec![],
            vec![serde_json::from_slice(&tx).unwrap()],
        )
        .unwrap()
        .batch;
    }
    let transfer = postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
        postfiat_rpc_sdk::WalletAccount::Appointed {
            chain_hash: domain.chain_hash,
            backup: &key,
            owner: root.address,
            epoch,
            chain_id: &genesis.chain_id,
            genesis_hash: &genesis_hash(genesis),
            protocol_version: domain.protocol_version,
        },
        postfiat_rpc_sdk::WalletSignTransferFields {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: domain.protocol_version,
            to: root.address.to_string(),
            amount: 1,
            fee: 100,
            sequence: account.sequence + 1,
        },
    )
    .unwrap();
    postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(genesis), vec![transfer])
        .unwrap()
        .batch
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn keyed_root_profile_restart() -> io::Result<()> {
    use postfiat_rpc_sdk::root_accounts::{
        cosign_owned_deposit, sign_control, Domain, EverydayBackup, Operation, RootBackup,
    };
    use postfiat_types::root_accounts::{everyday_key_fingerprint, ChainHash};

    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let genesis = init_test_engine(data, "engine-activation-test")?;
    let key_file = data.join(VALIDATOR_KEYS_FILE);
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root: RootBackup =
        serde_json::from_reader(std::fs::File::open(data.join(FAUCET_KEY_FILE))?)?;
    let key = EverydayBackup::generate().unwrap();
    let public = key.restore().unwrap().public_key;
    let appointment = key.consent(&domain, root.address, 0).unwrap();
    let commit = || -> io::Result<()> {
        let batch_file = data.join("test-batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data.into(),
            batch_file: batch_file.clone(),
            max_transactions: 1,
        })?;
        let certificate =
            super::genesis_external_lane_tests::release_path::signed_batch_certificate(
                data,
                &batch_file,
                "keyed-root",
                BATCH_KIND_TRANSPARENT,
                &key_file,
            );
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data.into(),
            batch_file,
            certificate_file: Some(certificate),
        })?;
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        Ok(())
    };
    for signed in [
        sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500).unwrap(),
        postfiat_rpc_sdk::root_accounts::sign_spending_guard(
            &root,
            &domain,
            1,
            2,
            true,
            Some(100_000),
            0,
        )
        .unwrap(),
    ] {
        submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
            data_dir: data.into(),
            signed_asset_transaction_json: String::from_utf8(signed).unwrap(),
        })?;
        commit()?;
    }

    let store = NodeStore::new(data);
    let tip = store.read_chain_tip()?;
    assert_eq!(tip.height, 2);
    let before = store.read_ledger()?;
    assert!(store.transactional_store()?.ledger()?.is_none());
    assert!(!data.join("ledger.json").exists());
    drop(store);
    crate::keyed_ledger::forget_test_parent(data)?;

    // Release qualification also supplies the separately built default binary.
    if let Some(binary) = std::env::var_os("POSTFIAT_TEST_DEFAULT_NODE") {
        let output = std::process::Command::new(binary)
            .args(["status", "--data-dir"])
            .arg(data)
            .output()?;
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains("unknown field `root_account_hash`"),
            "{error}"
        );
        println!(
            "default binary refused root store: {}",
            error.lines().next().unwrap()
        );
    }
    if let Some(binary) = std::env::var_os("POSTFIAT_TEST_ROOT_NODE") {
        let output = std::process::Command::new(binary)
            .args(["verify-blocks", "--data-dir"])
            .arg(data)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let replay: BlockVerificationReport = serde_json::from_slice(&output.stdout)?;
        assert!(replay.verified);
        assert_eq!(replay.block_count as u64, tip.height);
        assert_eq!(replay.tip_hash, tip.block_hash);
        assert_eq!(replay.state_root, tip.state_root);
        println!(
            "root binary verified height {} at {}",
            tip.height, tip.state_root
        );
    }
    let store = NodeStore::new(data);
    let mut wrong = genesis.clone();
    wrong.root_account_hash = None;
    wrong.validator_profile = None;
    wrong.account_governance = None;
    wrong.replicated_state_v2_activation_height = Some(1);
    assert!(wrong.validate().is_err());
    let error = crate::keyed_ledger::runtime::parent(&store, &wrong).unwrap_err();
    assert!(
        error.to_string().contains("ledger engine requires root_account_hash"),
        "{error}"
    );
    let ledger = store.read_ledger()?;
    assert_eq!(ledger, before);
    assert_eq!(store.read_chain_tip()?.state_root, tip.state_root);
    assert_eq!(
        current_replicated_state_root(&store, &genesis)?,
        tip.state_root
    );
    let owner = root.address.to_string();
    let binding = &ledger.everyday_key_owners.as_ref().unwrap()[&everyday_key_fingerprint(&public)];
    assert_eq!(binding.owner, owner);
    assert_eq!(binding.epoch, 2);
    let account = ledger.account(&owner).unwrap();
    let auth = account.root_authority.as_ref().unwrap();
    assert_eq!(auth.epoch, 2);
    assert!(auth.epochs.last().unwrap().guard);

    let deposit = postfiat_types::OwnedDepositV1 {
        everyday_intent: None,
        domain: postfiat_types::FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_types::FastSwapOpaqueHashV1(domain.genesis),
            protocol_version: genesis.protocol_version,
        },
        source_address: owner.clone(),
        source_pubkey: public.clone(),
        sequence: account.sequence + 1,
        fee_pft: 1,
        destination_owner_pubkey: public,
        asset: "PFT".into(),
        amount_atoms: 50,
        valid_through_height: 20,
        nonce: [1; 32],
    };
    let mut wrap = postfiat_rpc_sdk::wallet_sign_owned_deposit(
        postfiat_rpc_sdk::WalletAccount::Appointed {
            chain_hash: domain.chain_hash,
            backup: &key,
            owner: root.address,
            epoch: auth.epoch,
            chain_id: &genesis.chain_id,
            genesis_hash: &genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
        },
        deposit,
    )
    .unwrap();
    let mut attempt = ledger.clone();
    let compat = AssetExecutionCompatibility::strict().with_account_profile(&genesis);
    let refusal =
        postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
            &mut attempt,
            &wrap,
            tip.height + 1,
            compat,
        );
    assert!(
        !refusal.accepted && refusal.code == "owned_deposit_rejected",
        "{refusal:?}"
    );
    assert_eq!(attempt, ledger);
    let postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut wrap.operation
    else {
        unreachable!()
    };
    cosign_owned_deposit(&root, &domain, auth.epoch, signed).unwrap();
    admit_fastlane_primary_to_mempool(data, wrap)?;
    commit()?;
    let after = store.read_ledger()?;
    assert_eq!(after.owned_objects.len(), 1);
    assert_eq!(
        after.owned_objects[0].owner_address.as_deref(),
        Some(owner.as_str())
    );
    assert_eq!(store.read_chain_tip()?.height, 3);

    // Moving live PFT into the protected fee reserve burns only the quoted fee.
    let operation = AssetTransactionOperation::FundProtection(postfiat_types::FundProtection {
        funder: owner.clone(),
        recipient: owner.clone(),
        amount: 10_000,
    });
    let quote = asset_fee_quote(AssetFeeQuoteOptions {
        data_dir: data.into(),
        source: owner.clone(),
        operation_json: serde_json::to_string(&operation)?,
        sequence: None,
    })?;
    let signed = postfiat_rpc_sdk::wallet_sign_asset_transaction_from_fields(
        postfiat_rpc_sdk::WalletAccount::Appointed {
            chain_hash: domain.chain_hash,
            backup: &key,
            owner: root.address,
            epoch: auth.epoch,
            chain_id: &genesis.chain_id,
            genesis_hash: &genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
        },
        postfiat_rpc_sdk::WalletSignAssetTransactionFields {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            source: owner.clone(),
            fee: quote.minimum_fee,
            sequence: quote.sequence,
            operation,
        },
    )
    .unwrap();
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: data.into(),
        signed_asset_transaction_json: serde_json::to_string(&signed)?,
    })?;
    commit()?;
    let mut funded = store.read_ledger()?;
    let account = funded.account(&owner).unwrap();
    let prior = after.account(&owner).unwrap();
    assert_eq!(account.balance, prior.balance - 10_000 - quote.minimum_fee);
    assert_eq!(
        account.root_authority.as_ref().unwrap().protection_fees,
        prior.root_authority.as_ref().unwrap().protection_fees + 10_000
    );
    let _mirror = postfiat_types::keyed_ledger::Mirror::new(&mut funded)?;
    crate::audit_engine_native_supply(&funded, &store.read_shielded()?)?;
    let replay = verify_blocks(NodeOptions {
        data_dir: data.into(),
    })?;
    assert!(replay.verified);
    assert_eq!(replay.block_count, 4);
    assert_eq!(replay.state_root, store.read_chain_tip()?.state_root);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn engine_genesis_and_certified_transfer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    for height in [None, Some(1), Some(2)] {
        let mut wrong = genesis.clone();
        wrong.replicated_state_v2_activation_height = height;
        assert!(wrong.validate().is_err());
    }
    for height in [None, Some(0), Some(2)] {
        let mut wrong = genesis.clone();
        wrong.ordered_history_v2_activation_height = height;
        assert!(wrong.validate().is_err());
    }
    let store = NodeStore::new(dir.path());
    let ledger = store.read_ledger()?;
    assert_eq!(ledger.accounts.len(), 1);
    assert!(store.transactional_store()?.ledger()?.is_none());
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        dir.path(),
        1,
        Some("genesis"),
    )?;
    // The first block appoints the everyday key. The second spends with it.
    for height in 1..=2 {
        let journal = backend_equivalence_transfer_journal(&store, &genesis);
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            &journal,
            Some(1),
        )?;
        let tip = store.read_chain_tip()?;
        assert_eq!(tip.height, height);
        assert_eq!(
            tip.state_root,
            current_replicated_state_root(&store, &genesis)?
        );
        crate::storage_vote_guard::require_unambiguous_storage_for_vote(
            dir.path(),
            height + 1,
            Some(&tip.block_hash),
        )?;
    }
    assert_eq!(store.read_ledger()?.accounts[0].sequence, 1);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn engine_commit_crash_child() -> io::Result<()> {
    let Some(dir) = std::env::var_os("POSTFIAT_TEST_ENGINE_CHILD_DIR") else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    let genesis = init_test_engine(&dir, "engine-activation-test")?;
    let store = NodeStore::new(&dir);
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    crate::keyed_ledger::forget_test_parent(&dir)?;
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    std::fs::write(
        dir.join("test-expectation.json"),
        serde_json::to_vec(&journal)?,
    )?;
    std::env::set_var(
        "POSTFIAT_TEST_ENGINE_COMMIT_CUT",
        std::env::var("POSTFIAT_TEST_ENGINE_TARGET").unwrap(),
    );
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn engine_commit_recovers_each_process_exit() -> io::Result<()> {
    crate::keyed_ledger::install_ledger_reader();
    // Cargo can replace a linked test binary while this parent is running.
    // Re-exec the kernel's reference to the running image when available.
    #[cfg(target_os = "linux")]
    let executable = PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let executable = std::env::current_exe()?;
    for cut in 1..256 {
        let dir = tempfile::tempdir()?;
        let status = std::process::Command::new(&executable)
            .args([
                "--exact",
                "tests::replicated_state_activation::engine_commit_crash_child",
                "--nocapture",
            ])
            .env("POSTFIAT_TEST_ENGINE_CHILD_DIR", dir.path())
            .env("POSTFIAT_TEST_ENGINE_TARGET", cut.to_string())
            .output()?;
        assert!(
            status.status.success()
                || std::os::unix::process::ExitStatusExt::signal(&status.status)
                    == Some(libc::SIGKILL),
            "child {cut}: {}",
            String::from_utf8_lossy(&status.stderr)
        );
        if status.status.success() {
            // Simulate a torn final sector with the entire signed evidence body present.
            // The interpreter can validate the evidence before the WAL publishes the view.
            let wal = dir.path().join("ledger-engine/wal/0000000000000002");
            let file = std::fs::OpenOptions::new().write(true).open(wal)?;
            file.set_len(file.metadata()?.len() - 1)?;
            file.sync_all()?;
        }
        let journal: OrderedCommitDeltaJournal = serde_json::from_reader(std::fs::File::open(
            dir.path().join("test-expectation.json"),
        )?)?;
        let store = NodeStore::new(dir.path());
        let genesis = store.read_genesis()?;
        // Redb repairs an interrupted write only on a writer handle.
        drop(store.transactional_store()?);
        let reader = NodeStore::try_new_read_only(dir.path())?;
        let pending = reader.transactional_store()?.engine_recovery_snapshot()?.1;
        if pending {
            assert!(reader.read_chain_tip().is_err());
            assert!(reader.read_governance().is_err());
            assert!(reader.read_blocks().is_err());
        }
        drop(reader);
        if pending {
            crate::keyed_ledger::runtime::verify_pending_redo_for_test(&store, &genesis)?;
        }
        crate::keyed_ledger::recover_before_service(dir.path())?;
        let tip = store.read_chain_tip()?;
        crate::storage_vote_guard::require_unambiguous_storage_for_vote(
            dir.path(),
            tip.height + 1,
            Some(&tip.block_hash),
        )?;
        if tip.height == 1 {
            crate::storage_commit::apply_transactional_ordered_commit_delta(
                &store,
                &genesis,
                &journal,
                Some(1),
            )?;
        }
        assert_eq!(store.read_ledger()?, journal.ledger.unwrap());
        assert_eq!(
            store.read_chain_tip()?.state_root,
            journal.block.header.state_root
        );
        assert_eq!(
            store.transactional_store()?.block(2)?.unwrap(),
            journal.block
        );
        assert_eq!(
            current_replicated_state_root(&store, &genesis)?,
            journal.block.header.state_root
        );
        if status.status.success() {
            assert!(cut > 3);
            println!(
                "Verified {} cross-store process-exit boundaries and a torn signed WAL record",
                cut - 1
            );
            return Ok(());
        }
    }
    panic!("cross-store commit exceeded crash-test budget")
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn engine_checkpoint_uses_pinned_committee_and_all_domains() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = tmp.path().join("source");
    let genesis = init_test_engine(&data, "engine-activation-test")?;
    let genesis_file = tmp.path().join("genesis.json");
    std::fs::write(&genesis_file, genesis.to_json().map_err(invalid_data)?)?;
    let store = NodeStore::new(&data);
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    let snapshot = tmp.path().join("cut");
    let cut = crate::keyed_ledger::export_checkpoint(&data, &snapshot)?;
    let registry = data.join(VALIDATOR_REGISTRY_GENESIS_FILE);
    let import = |dest: &Path, registry: &Path| {
        crate::keyed_ledger::import_checkpoint(
            dest,
            &snapshot,
            "receiver",
            &genesis_file,
            &data.join(FAUCET_ACCOUNT_FILE),
            registry,
            &cut.state_root,
        )
    };
    let dest = tmp.path().join("receiver");
    assert_eq!(import(&dest, &registry)?, cut);
    let receiver = NodeStore::new(&dest);
    assert_eq!(receiver.read_ledger()?, store.read_ledger()?);
    assert_eq!(receiver.read_receipts()?, store.read_receipts()?);
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        &dest,
        2,
        Some(&cut.block_hash),
    )?;
    let other = tmp.path().join("other");
    init_test_engine(&other, "other-profile")?;
    let reject = tmp.path().join("reject");
    assert!(import(&reject, &other.join(VALIDATOR_REGISTRY_GENESIS_FILE)).is_err());
    assert!(!reject.exists());
    let record = snapshot.join("0000000000000001.json");
    let mut bytes: serde_json::Value = serde_json::from_reader(std::fs::File::open(&record)?)?;
    bytes["wrapped"] = "00".repeat(48).into();
    std::fs::write(record, serde_json::to_vec(&bytes)?)?;
    assert!(import(&reject, &registry).is_err());
    assert!(!reject.exists());
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn restart_recovery_restores_registry_mirror() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    let path = dir.path().join(VALIDATOR_REGISTRY_FILE);
    let expected = read_validator_registry_file(&path)?;
    std::fs::remove_file(&path)?;
    crate::keyed_ledger::recover_before_service(dir.path())?;
    assert_eq!(read_validator_registry_file(&path)?, expected);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn live_and_replay_execution_parity_checks_candidate_before_publication() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let mut journal = backend_equivalence_transfer_journal(&store, &genesis);
    journal.ledger = Some(store.read_ledger()?);
    assert!(
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            &journal,
            Some(1)
        )
        .is_err()
    );
    assert_eq!(store.read_chain_tip()?.height, 0);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn live_and_replay_execution_parity_checks_domain_size_before_root() {
    let dir = tempfile::tempdir().unwrap();
    let genesis = init_test_engine(dir.path(), "engine-activation-test").unwrap();
    let governance = GovernanceState::new(genesis.validator_count);
    let ledger = LedgerState::empty();
    let shielded = ShieldedState::empty();
    let mut bridge = BridgeState::empty();
    // Each NUL occupies six JSON bytes. Exercise the estimator with typed state only.
    bridge
        .replay_cache
        .push("\0".repeat(postfiat_storage::MAX_STATE_FILE_BYTES as usize / 6 + 1));
    let proposal = BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &[],
        ordered_history: None,
        shielded: &shielded,
        bridge: &bridge,
        block_height: 1,
        parent_hash: "genesis".into(),
        view: 0,
        batch_kind: BATCH_KIND_TRANSPARENT,
        batch_id: "test",
        payload: &(),
        receipts: &[],
        fastpay_pre_state_effects: vec![],
    };
    let commit = OrderedCommitPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &[],
        ordered_history: None,
        shielded: &shielded,
        bridge: &bridge,
        block_height: 1,
        parent_hash: "genesis".into(),
        batch_kind: BATCH_KIND_TRANSPARENT,
        batch_id: "test",
        payload: &(),
        batch_receipts: &[],
        archived_payload_json: None,
        validator_keys: None,
        external_certificate: None,
        external_validator_registry: None,
        external_certificate_preverified: false,
        historical_replay: None,
        certificate_validators: &[],
        fastpay_pre_state_effects: &[],
    };
    for result in [
        crate::block_state_work::proposal_root(&proposal),
        crate::block_state_work::commit_root(&commit, &[]),
    ] {
        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("replicated bridge state"),
            "{error}"
        );
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn checkpoint_format_reopens_only_the_certified_suffix() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    for height in 1..=2 {
        let journal = backend_equivalence_transfer_journal(&store, &genesis);
        let heights = crate::keyed_ledger::trace_executions(|| {
            crate::storage_commit::apply_transactional_ordered_commit_delta(
                &store,
                &genesis,
                &journal,
                Some(1),
            )?;
            Ok(())
        })?;
        assert_eq!(heights, vec![height], "live and replay execution parity");
    }
    let heights = crate::keyed_ledger::trace_executions(|| {
        crate::keyed_ledger::forget_test_parent(dir.path())?;
        crate::keyed_ledger::recover_before_service(dir.path())
    })?;
    assert_eq!(heights, vec![2]);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn background_checkpoint() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let engine = dir.path().join("ledger-engine");
    let original = std::fs::read(engine.join("CURRENT"))?;
    let barrier = std::fs::File::open(engine.join("archive"))?;
    barrier.lock()?;
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    assert_eq!(store.read_chain_tip()?.height, 1);
    assert_eq!(std::fs::read(engine.join("CURRENT"))?, original);
    drop(barrier);
    crate::keyed_ledger::recover_before_service(dir.path())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read(engine.join("CURRENT"))? == original {
        assert!(
            std::time::Instant::now() < deadline,
            "background checkpoint"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        store.read_chain_tip()?.state_root,
        journal.block.header.state_root
    );
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn background_checkpoint_bg_race() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let archive = std::fs::File::open(dir.path().join("ledger-engine/archive"))?;
    archive.lock()?;
    let apply = |journal: &OrderedCommitDeltaJournal| {
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            journal,
            Some(1),
        )
    };
    apply(&backend_equivalence_transfer_journal(&store, &genesis))?;
    drop(archive);
    crate::keyed_ledger::runtime::checkpoint_race_test::capture(&store, &genesis)?;
    let second = backend_equivalence_transfer_journal(&store, &genesis);
    apply(&second)?;
    assert!(!store.transactional_store()?.engine_recovery_snapshot()?.1);
    let tip = store.read_chain_tip()?;
    assert_eq!(tip.height, 2);
    assert_eq!(tip.state_root, second.block.header.state_root);
    let replay_root = crate::block_replay_wallet::verify_replayed_blocks(
        &store,
        &genesis,
        &store.read_blocks()?,
        &store.read_batch_archive()?,
        &store.read_receipts()?,
        crate::block_replay_wallet::RegistryReplayPolicy::Historical,
    )?;
    assert_eq!(replay_root, tip.state_root);
    crate::keyed_ledger::forget_test_parent(dir.path())
}

/// A block commit installs a fallen-behind checkpoint synchronously while a
/// fence read on the shared handle has started. Both must finish. The scenario
/// runs in a child process: a wait cycle there cannot hold this process's
/// keyed-ledger runtime lock and stall later tests.
#[cfg(feature = "new-devnet-accounts")]
#[test]
fn block_commit_checkpoint_install_and_fence_read_both_finish() -> io::Result<()> {
    use std::time::{Duration, Instant};
    const CHILD: &str = "POSTFIAT_TEST_LOCK_ORDER_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return block_commit_checkpoint_install_and_fence_read_child();
    }
    // Re-exec the running image: cargo can replace the linked binary meanwhile.
    #[cfg(target_os = "linux")]
    let executable = PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let executable = std::env::current_exe()?;
    let mut child = std::process::Command::new(&executable)
        .args([
            "--exact",
            "tests::replicated_state_activation::block_commit_checkpoint_install_and_fence_read_both_finish",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    // Drain both pipes while waiting, so long output cannot block the child.
    fn drain(mut pipe: impl io::Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    }
    let stdout = drain(child.stdout.take().expect("piped stdout"));
    let stderr = drain(child.stderr.take().expect("piped stderr"));
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            panic!("the block commit and the fence read wait on each other");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout.join().expect("stdout reader");
    let stderr = stderr.join().expect("stderr reader");
    let stdout = String::from_utf8_lossy(&stdout);
    assert!(
        status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&stderr)
    );
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
fn block_commit_checkpoint_install_and_fence_read_child() -> io::Result<()> {
    use postfiat_storage::transactional::test_ledger_faults::before_checkpoint_barrier_read;
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let genesis = init_test_engine(path, "engine-activation-test")?;
    let store = NodeStore::new(path);
    let apply = || {
        let journal = backend_equivalence_transfer_journal(&store, &genesis);
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            &journal,
            Some(1),
        )
    };
    // Hold the archive so no cut lands before the fallback height.
    let archive = std::fs::File::open(path.join("ledger-engine/archive"))?;
    archive.lock()?;
    for _ in 0..3 {
        apply()?;
    }
    drop(archive);
    let installed = crate::keyed_ledger::runtime::installed_height_for_test;
    assert_eq!(installed(&store, &genesis)?, 0);
    let (read_done, read) = channel();
    let (reads_free, free) = channel();
    let reader = store.clone();
    crate::keyed_ledger::runtime::checkpoint_race_test::during_install(move || {
        // The install holds the checkpoint barrier for writing here.
        let (paused, at_barrier) = channel();
        let (release, released) = channel::<()>();
        let db = reader.transactional_store().expect("shared handle");
        let reader_db = std::sync::Arc::clone(&db);
        std::thread::spawn(move || {
            before_checkpoint_barrier_read(move || {
                let _ = paused.send(());
                let _ = released.recv();
            });
            let _ = read_done.send(reader_db.unanchored_block_fences(&[]).is_ok());
        });
        at_barrier
            .recv_timeout(Duration::from_secs(10))
            .expect("the reader asks for the checkpoint barrier");
        // With the cache taken first, the install's commit would wait on the reader.
        let held = db.block_reads_held();
        let _ = reads_free.send(!held);
        assert!(
            !held,
            "the reader held block_reads before it asked for the checkpoint barrier"
        );
        drop(release);
    });
    apply()?;
    assert!(free.try_recv().expect("the install hook ran"));
    assert!(read
        .recv_timeout(Duration::from_secs(10))
        .expect("the reader finished"));
    assert_eq!(store.read_chain_tip()?.height, 4);
    // The committing install ran in this process: the cut is installed and
    // its publication is the durable one.
    assert_eq!(installed(&store, &genesis)?, 4);
    assert!(crate::keyed_ledger::runtime::publication_is_durable_for_test(&store, &genesis)?);
    crate::keyed_ledger::forget_test_parent(path)
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn background_checkpoint_after_restart_recovery() -> io::Result<()> {
    for reopen in [false, true] {
        let dir = tempfile::tempdir()?;
        let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
        let store = NodeStore::new(dir.path());
        let apply = || {
            let journal = backend_equivalence_transfer_journal(&store, &genesis);
            crate::storage_commit::apply_transactional_ordered_commit_delta(
                &store,
                &genesis,
                &journal,
                Some(1),
            )
        };
        apply()?;
        let base = crate::keyed_ledger::export_checkpoint(dir.path(), &dir.path().join("first"))?;
        let barrier = std::fs::File::open(dir.path().join("ledger-engine/archive"))?;
        barrier.lock()?;
        apply()?;
        if reopen {
            crate::keyed_ledger::forget_test_parent(dir.path())?;
            crate::keyed_ledger::recover_before_service(dir.path())?;
        }
        apply()?;
        apply()?;
        crate::keyed_ledger::FULL_RESTORES
            .lock()
            .unwrap()
            .insert(base.block_hash.clone(), 0);
        drop(barrier);
        let cut = crate::keyed_ledger::export_checkpoint(dir.path(), &dir.path().join("second"))?;
        assert_eq!(cut.height, 4);
        let restores = crate::keyed_ledger::FULL_RESTORES
            .lock()
            .unwrap()
            .remove(&base.block_hash);
        assert_eq!(restores, Some(0), "background checkpoint");
    }
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn background_checkpoint_restart_recovery() -> io::Result<()> {
    use std::os::unix::process::ExitStatusExt;
    for stage in [
        "segment switch",
        "checkpoint staging create",
        "archive rename",
        "pack sync",
        "generation rename",
        "anchor chunk",
        "anchor manifest",
        "pointer temp create",
        "pointer sync",
        "pointer close",
        "pointer rename",
        "retired unlink",
    ] {
        let dir = tempfile::tempdir()?;
        let output = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "tests::replicated_state_activation::background_checkpoint_child",
            ])
            .env("POSTFIAT_TEST_ENGINE_CHILD_DIR", dir.path())
            .env("POSTFIAT_TEST_CHECKPOINT_TARGET", stage)
            .output()?;
        assert_eq!(
            output.status.signal(),
            Some(libc::SIGKILL),
            "{stage}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let store = NodeStore::new(dir.path());
        crate::keyed_ledger::recover_before_service(dir.path())?;
        let tip = store.read_chain_tip()?;
        assert_eq!(tip.height, 1, "{stage}");
        assert_eq!(
            tip.state_root,
            std::fs::read_to_string(dir.path().join("expected-root"))?,
            "{stage}"
        );
        crate::storage_vote_guard::require_unambiguous_storage_for_vote(
            dir.path(),
            2,
            Some(&tip.block_hash),
        )?;
        crate::keyed_ledger::forget_test_parent(dir.path())?;
    }
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn background_checkpoint_child() -> io::Result<()> {
    let Some(dir) = std::env::var_os("POSTFIAT_TEST_ENGINE_CHILD_DIR") else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    let genesis = init_test_engine(&dir, "engine-activation-test")?;
    let store = NodeStore::new(&dir);
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    std::fs::write(dir.join("expected-root"), &journal.block.header.state_root)?;
    std::env::set_var(
        "POSTFIAT_TEST_CHECKPOINT_STAGE",
        std::env::var("POSTFIAT_TEST_CHECKPOINT_TARGET").unwrap(),
    );
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    crate::keyed_ledger::forget_test_parent(&dir)
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn checkpoint_format_publication() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    crate::keyed_ledger::forget_test_parent(dir.path())?;
    drop(store);
    let reader = NodeStore::try_new_read_only(dir.path())?;
    assert_eq!(reader.read_chain_tip()?.height, 1);
    let pointer = dir.path().join("ledger-engine/CURRENT");
    let original = std::fs::read(&pointer)?;
    std::fs::write(&pointer, &original[..1])?;
    let served = [
        (
            "service",
            crate::keyed_ledger::check_service_publication(dir.path()).is_ok(),
        ),
        ("tip", reader.read_chain_tip().is_ok()),
        ("blocks", reader.read_blocks().is_ok()),
        ("governance", reader.read_governance().is_ok()),
        ("bridge", reader.read_bridge().is_ok()),
        ("shielded", reader.read_shielded().is_ok()),
        ("ledger", reader.read_ledger().is_ok()),
    ];
    assert!(
        served.iter().all(|(_, ok)| !ok),
        "checkpoint format: {served:?}"
    );
    std::fs::write(&pointer, &original)?;
    assert_eq!(reader.read_chain_tip()?.height, 1);
    let engine = dir.path().join("ledger-engine");
    let rows = engine
        .join("gen")
        .join(bytes_to_hex(&original))
        .join("rows");
    let wal = engine.join("wal/0000000000000002");
    for component in [rows, wal] {
        let bytes = std::fs::read(&component)?;
        let mut incomplete = bytes.clone();
        if let Some(byte) = incomplete.last_mut() {
            *byte ^= 1;
        } else {
            incomplete.push(1);
        }
        std::fs::write(&component, incomplete)?;
        assert!(reader.read_chain_tip().is_err());
        assert!(reader.read_ledger().is_err());
        std::fs::write(&component, bytes)?;
        assert_eq!(reader.read_chain_tip()?.height, 1);
    }
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn keyed_ledger_read_parent_skips_cut_and_sync_fallback_advances_current() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-activation-test")?;
    let store = NodeStore::new(dir.path());
    let apply = || {
        let journal = backend_equivalence_transfer_journal(&store, &genesis);
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            &journal,
            Some(1),
        )
    };
    let initial_current = std::fs::read(dir.path().join("ledger-engine/CURRENT"))?;
    // Hold the archive lock across heights 1..=3 so background cuts cannot
    // install `CURRENT`, simulating sibling-process `PARKED` starvation.
    let barrier = std::fs::File::open(dir.path().join("ledger-engine/archive"))?;
    barrier.lock()?;
    apply()?;
    assert_eq!(
        crate::keyed_ledger::runtime::installed_height_for_test(&store, &genesis)?,
        0
    );
    drop(barrier);
    // Read-only `parent` must NOT spawn a background checkpoint thread.
    crate::keyed_ledger::runtime::parent(&store, &genesis)?;
    assert!(!crate::keyed_ledger::runtime::has_active_cut_for_test(
        dir.path()
    )?);
    assert_eq!(
        std::fs::read(dir.path().join("ledger-engine/CURRENT"))?,
        initial_current
    );

    let barrier = std::fs::File::open(dir.path().join("ledger-engine/archive"))?;
    barrier.lock()?;
    apply()?;
    apply()?;
    // Height 4 while `archive` is locked exercises `sync_fallback`'s
    // `WouldBlock` path: the ordered commit still succeeds and defers install.
    apply()?;
    assert_eq!(
        crate::keyed_ledger::runtime::installed_height_for_test(&store, &genesis)?,
        0
    );
    drop(barrier);

    // At height 5 with `installed == 0`, `commit_parent` takes the synchronous
    // fallback and installs `CURRENT` immediately under the commit lease.
    apply()?;
    assert!(!crate::keyed_ledger::runtime::has_active_cut_for_test(
        dir.path()
    )?);
    assert_eq!(
        crate::keyed_ledger::runtime::installed_height_for_test(&store, &genesis)?,
        5
    );
    assert_ne!(
        std::fs::read(dir.path().join("ledger-engine/CURRENT"))?,
        initial_current
    );
    crate::keyed_ledger::forget_test_parent(dir.path())
}

/// Regression for the live stall: a validator applying blocks while sibling
/// handles open the engine between blocks must keep its verified state (no
/// full reopen, no replay), keep the installed cut close to the tip, apply
/// each block in flat time, and never re-serialize genesis per block.
#[cfg(feature = "new-devnet-accounts")]
#[test]
fn keyed_ledger_apply_with_interleaved_reads_stays_bounded() -> io::Result<()> {
    use crate::keyed_ledger::runtime::{
        installed_height_for_test, parent, reopen_count_for_test, sibling_read_for_test,
        CUT_REPLAY_BOUND_BLOCKS,
    };
    use postfiat_execution::{genesis_hash_thread_serialization_count, genesis_hash_uncached};
    const BLOCKS: u64 = 48;
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-live-stall-regression")?;
    let store = NodeStore::new(dir.path());
    assert_eq!(genesis_hash(&genesis), genesis_hash_uncached(&genesis));

    // The live genesis is about 800 KB because of its root-account validator
    // profile. A genesis valid without that feature caps every field, so the
    // chain below runs on a small genesis and the hashing cost is measured on
    // a document of the live size: the 20 calls per block of 48 blocks.
    // Serializations are counted on this thread only, and a thread always
    // keeps the genesis it hashed last, so concurrent tests that hash other
    // geneses cannot change these counts.
    let mut large = genesis.clone();
    large.chain_id = format!("engine-live-stall-large-{}", "x".repeat(800_000));
    let genesis_json_bytes = large.to_json().map_err(io::Error::other)?.len();
    assert!(genesis_json_bytes >= 800_000);
    let uncached = std::time::Instant::now();
    let large_hash = genesis_hash_uncached(&large);
    let uncached = uncached.elapsed();
    let before = genesis_hash_thread_serialization_count();
    let cached = std::time::Instant::now();
    for _ in 0..20 * BLOCKS {
        assert_eq!(genesis_hash(&large), large_hash);
    }
    let cached = cached.elapsed() / (20 * BLOCKS as u32);
    let large_serializations = genesis_hash_thread_serialization_count() - before;
    assert!(
        large_serializations <= 1,
        "{large_serializations} serializations for {} calls",
        20 * BLOCKS
    );
    // A mutated large genesis must miss the memo and hash to its own value.
    let mut mutated = large.clone();
    mutated.chain_id.push('y');
    assert_ne!(genesis_hash(&mutated), large_hash);
    assert_eq!(genesis_hash(&mutated), genesis_hash_uncached(&mutated));
    assert_eq!(genesis_hash(&large), large_hash);

    // A sibling process reading the ledger: a separate engine handle that
    // opens the store, takes the writer lease from the parked validator,
    // catches up and parks. It runs on its own thread, as a process would.
    let sibling = |install_cut: bool| -> io::Result<u64> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| sibling_read_for_test(&store, &genesis, install_cut))
                .join()
                .expect("sibling reader panicked")
        })
    };

    // Prime this thread's memo with the chain genesis; the loop adds nothing.
    assert_eq!(genesis_hash(&genesis), genesis_hash_uncached(&genesis));
    let serializations = genesis_hash_thread_serialization_count();
    let reopens = reopen_count_for_test();
    let mut apply_ms = Vec::new();
    let mut max_lag = 0;
    let executed = crate::keyed_ledger::trace_executions(|| {
        for height in 1..=BLOCKS {
            // A status-style read and a sibling handle before and after each apply.
            assert_eq!(store.read_chain_tip()?.height, height - 1);
            assert_eq!(sibling(false)?, height - 1);
            parent(&store, &genesis)?;
            let journal = backend_equivalence_transfer_journal(&store, &genesis);
            assert_eq!(sibling(false)?, height - 1);
            let start = std::time::Instant::now();
            crate::storage_commit::apply_transactional_ordered_commit_delta(
                &store,
                &genesis,
                &journal,
                Some(1),
            )?;
            apply_ms.push(start.elapsed().as_secs_f64() * 1e3);
            assert_eq!(sibling(false)?, height);
            parent(&store, &genesis)?;
            assert_eq!(store.read_chain_tip()?.height, height);
            // Let a background cut land, as it does between live blocks.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while crate::keyed_ledger::runtime::has_active_cut_for_test(dir.path())? {
                assert!(
                    std::time::Instant::now() < deadline,
                    "cut stuck at {height}"
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let installed = installed_height_for_test(&store, &genesis)?;
            let lag = height - installed;
            max_lag = max_lag.max(lag);
            // (a) the installed cut leaves zero early and stays in the window.
            if height >= 5 {
                assert!(installed > 0, "installed cut still at genesis at {height}");
            }
            assert!(
                lag <= CUT_REPLAY_BOUND_BLOCKS,
                "height {height} would replay {lag} blocks on reopen"
            );
        }
        Ok(())
    })?;
    let serialized = genesis_hash_thread_serialization_count() - serializations;
    let reopened = reopen_count_for_test() - reopens;
    // (b) four sibling opens per block never cost the validator its verified
    // state: no full reopen, and each block executes once, never from block 1.
    assert_eq!(reopened, 0, "sibling reads forced {reopened} full reopens");
    assert_eq!(
        executed,
        (1..=BLOCKS).collect::<Vec<_>>(),
        "the validator re-executed blocks"
    );

    // A sibling that writes (here it installs a cut) must still force a full
    // reopen, and that reopen replays only the bounded suffix.
    let before_cut = std::fs::read(dir.path().join("ledger-engine/CURRENT"))?;
    assert_eq!(sibling(true)?, BLOCKS);
    assert_ne!(
        std::fs::read(dir.path().join("ledger-engine/CURRENT"))?,
        before_cut
    );
    let replayed = crate::keyed_ledger::trace_executions(|| parent(&store, &genesis).map(|_| ()))?;
    assert_eq!(reopen_count_for_test() - reopens, 1);
    assert!(
        replayed.is_empty(),
        "reopen at the cut replayed {replayed:?}"
    );
    assert_eq!(installed_height_for_test(&store, &genesis)?, BLOCKS);
    let journal = backend_equivalence_transfer_journal(&store, &genesis);
    crate::storage_commit::apply_transactional_ordered_commit_delta(
        &store,
        &genesis,
        &journal,
        Some(1),
    )?;
    assert_eq!(store.read_chain_tip()?.height, BLOCKS + 1);
    assert_eq!(reopen_count_for_test() - reopens, 1);

    // A cold reopen (a restart) replays only the bounded suffix.
    crate::keyed_ledger::forget_test_parent(dir.path())?;
    let reopen = std::time::Instant::now();
    let replayed = crate::keyed_ledger::trace_executions(|| parent(&store, &genesis).map(|_| ()))?;
    let reopen = reopen.elapsed();
    assert!(
        replayed.len() as u64 <= CUT_REPLAY_BOUND_BLOCKS,
        "cold reopen re-executed {replayed:?}"
    );
    assert!(!replayed.contains(&1), "cold reopen replayed from block 1");

    // (c) flat apply time: the late window is not slower than the early one
    // beyond noise. Medians of 12 blocks each; O(H) growth fails this.
    let median = |window: &[f64]| {
        let mut sorted = window.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    };
    let early = median(&apply_ms[4..16]);
    let late = median(&apply_ms[BLOCKS as usize - 12..]);
    eprintln!(
        "LIVE_STALL_BENCH blocks={BLOCKS} sibling_opens_per_block=3 genesis_json_bytes={genesis_json_bytes} \
         uncached_genesis_hash_us={} cached_genesis_hash_us={} \
         large_genesis_serializations_per_960_calls={large_serializations} early_median_apply_ms={early:.2} \
         late_median_apply_ms={late:.2} max_apply_ms={:.2} max_installed_lag={max_lag} \
         chain_genesis_serializations={serialized} validator_full_reopens={reopened} \
         validator_executions={} cold_reopen_ms={:.2} cold_reopen_replayed={}",
        uncached.as_micros(),
        cached.as_micros(),
        apply_ms.iter().copied().fold(0.0, f64::max),
        executed.len(),
        reopen.as_secs_f64() * 1e3,
        replayed.len(),
    );
    assert!(
        late <= early * 3.0 + 25.0,
        "apply time grew with height: early {early:.2} ms, late {late:.2} ms"
    );
    // (d) the validator thread never serializes genesis while applying blocks.
    assert_eq!(
        serialized, 0,
        "genesis serialized {serialized} times across {BLOCKS} blocks"
    );
    crate::keyed_ledger::forget_test_parent(dir.path())
}

/// An overdue installed cut must not wait behind a background cut that is slow
/// and then lost: the commit joins that cut and installs synchronously.
#[cfg(feature = "new-devnet-accounts")]
#[test]
fn keyed_ledger_overdue_cut_joins_active_background_cut() -> io::Result<()> {
    use crate::keyed_ledger::runtime::{
        abandon_slow_cut_for_test, has_active_cut_for_test, installed_height_for_test,
    };
    let dir = tempfile::tempdir()?;
    let genesis = init_test_engine(dir.path(), "engine-overdue-cut-join")?;
    let store = NodeStore::new(dir.path());
    let apply = || {
        let journal = backend_equivalence_transfer_journal(&store, &genesis);
        crate::storage_commit::apply_transactional_ordered_commit_delta(
            &store,
            &genesis,
            &journal,
            Some(1),
        )
    };
    let initial_current = std::fs::read(dir.path().join("ledger-engine/CURRENT"))?;
    // Keep height 1 from starting its own background cut.
    let barrier = std::fs::File::open(dir.path().join("ledger-engine/archive"))?;
    barrier.lock()?;
    apply()?;
    drop(barrier);
    // A background cut that stays active across the next blocks and never installs.
    abandon_slow_cut_for_test(&store, &genesis)?;
    apply()?;
    apply()?;
    assert!(has_active_cut_for_test(dir.path())?);
    assert_eq!(installed_height_for_test(&store, &genesis)?, 0);
    // Height 4 with nothing installed is overdue. The commit joins the active
    // cut, finds the installed cut still behind, and installs before returning.
    apply()?;
    assert!(!has_active_cut_for_test(dir.path())?);
    assert_eq!(installed_height_for_test(&store, &genesis)?, 4);
    assert_ne!(
        std::fs::read(dir.path().join("ledger-engine/CURRENT"))?,
        initial_current
    );
    crate::keyed_ledger::forget_test_parent(dir.path())
}
