use super::*;
use postfiat_state_engine::{wrap, Block, Config, Engine, Limits, Origin};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn transition(view: &View, evidence: &[u8]) -> io::Result<Block> {
    let [height] = evidence else {
        return Err(io::Error::other("invalid height fixture"));
    };
    let h = u64::from(*height);
    if h != view.height() + 1 {
        return Err(io::Error::other("wrong next height"));
    }
    let mut expected = LedgerState::empty();
    expected.fastswap_activation_height = Some(h);
    let rows = entries(&expected)?;
    let wrapped = wrap(b"T", &[0; 48], 1, &bare_root(rows.clone())?)?;
    Ok(Block {
        height: h,
        parent: view.id(),
        id: [*height; 48],
        version: 1,
        prior: view.checkpoint(),
        due: true,
        signed_root: Some(wrapped),
        receipts: vec![],
        changes: rows.into_iter().map(|(k, v)| Change::Put(k, v)).collect(),
    })
}

fn config() -> io::Result<Config> {
    Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48])?,
        },
        Limits {
            record: 4096,
            stage: 65536,
            resident: 1 << 30,
            leases: 8,
            disk_reserve: 0,
        },
        &[0; 32],
    )
}

#[test]
fn another_writer_invalidates_parked_handles() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("engine");
    let mut first = Engine::create(&dir, config()?, std::iter::empty(), transition, None)?;
    first.park_writer()?;
    assert!(first.view().is_err());
    assert!(first.resume_writer()?);
    first.park_writer()?;
    let mut second = Engine::open_wait(&dir, config()?, transition, None)?;
    second.submit(1, [1; 48], &[1])?;
    second.park_writer()?;
    assert!(!first.resume_writer()?);
    assert!(first.view().is_err());
    std::fs::File::open(&dir)?.try_lock()?;
    drop(first);
    assert!(second.resume_writer()?);
    assert_eq!(second.verify_durable_tip()?.0, 1);
    Ok(())
}

#[test]
fn read_only_sibling_leaves_parked_writer_resumable() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("engine");
    let mut first = Engine::create(&dir, config()?, std::iter::empty(), transition, None)?;
    first.submit(1, [1; 48], &[1])?;
    first.park_writer()?;

    // A sibling opens, reads and parks without writing. The first handle
    // keeps its verified state and takes the lease back.
    let mut reader = Engine::open_wait(&dir, config()?, transition, None)?;
    assert_eq!(reader.view()?.height(), 1);
    reader.park_writer()?;
    assert!(first.resume_writer()?);
    assert_eq!(first.verify_durable_tip()?.0, 1);
    first.park_writer()?;
    // Neither handle has written, so the reader may resume as well.
    assert!(reader.resume_writer()?);
    reader.park_writer()?;
    assert!(first.resume_writer()?);

    // Once the first handle writes, the reader's parked state is stale.
    first.submit(2, [2; 48], &[2])?;
    first.park_writer()?;
    assert!(!reader.resume_writer()?);
    drop(reader);

    // A sibling that exits after reading leaves its `PARKED` file behind.
    let mut exited = Engine::open_wait(&dir, config()?, transition, None)?;
    exited.park_writer()?;
    drop(exited);
    assert!(first.resume_writer()?);
    assert_eq!(first.verify_durable_tip()?.0, 2);
    first.park_writer()?;

    // A sibling that advances the store still forces a full open.
    let mut writer = Engine::open_wait(&dir, config()?, transition, None)?;
    writer.submit(3, [3; 48], &[3])?;
    writer.park_writer()?;
    assert!(!first.resume_writer()?);
    assert!(first.view().is_err());
    Ok(())
}

#[test]
fn restore_tip_after_uncertain_append_and_checkpoint() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("engine");
    for event in [
        "tree staged",
        "journal write",
        "journal append",
        "journal sync",
    ] {
        let path = dir.with_file_name(event);
        let armed = Arc::new(AtomicBool::new(false));
        let fail = armed.clone();
        let config = config()?.with_io_hook(move |name| {
            if name == event && fail.swap(false, Ordering::SeqCst) {
                return Err(io::Error::other("simulated interruption"));
            }
            Ok(())
        });
        let mut engine =
            Engine::create(&path, config.clone(), std::iter::empty(), transition, None)?;
        engine.submit(1, [1; 48], &[1])?;
        let cut = engine.begin_checkpoint(0)?.build()?;
        engine.finish_checkpoint(cut)?;
        engine.collect()?;
        armed.store(true, Ordering::SeqCst);
        assert!(engine.submit(2, [2; 48], &[2]).is_err());
        drop(engine);
        let mut engine = Engine::open(&path, config, transition, None)?;
        let view = engine.view()?;
        let h = if event == "tree staged" { 1 } else { 2 };
        assert_eq!(view.height(), h);
        let (restored, _) = restore_ledger(&view)?;
        assert_eq!(restored.fastswap_activation_height, Some(h));
        assert_eq!(full_root(&restored)?, view.root());
        engine.submit(2, [2; 48], &[2])?;
        assert_eq!(
            restore_ledger(&engine.view()?)?
                .0
                .fastswap_activation_height,
            Some(2)
        );
    }
    Ok(())
}

#[test]
fn interrupted_writer_child() -> io::Result<()> {
    let Some(dir) = std::env::var_os("POSTFIAT_ENGINE_CRASH_TEST_DIR") else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    let kill: usize = std::env::var("POSTFIAT_ENGINE_CRASH_STEP")
        .unwrap()
        .parse()
        .unwrap();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = calls.clone();
    let c = config()?.with_io_hook(move |_| {
        if counter.fetch_add(1, Ordering::SeqCst) + 1 == kill {
            std::process::exit(88);
        }
        Ok(())
    });
    let mut engine = Engine::create(&dir.join("store"), c, std::iter::empty(), transition, None)?;
    for height in 1..=2u8 {
        engine.submit(u64::from(height), [height; 48], &[height])?;
        std::fs::write(dir.join("ack"), [height])?;
        let checkpoint = engine.begin_checkpoint(0)?.build()?;
        engine.finish_checkpoint(checkpoint)?;
        engine.collect()?;
    }
    engine.export_checkpoint(&dir.join("backup"))?;
    std::fs::write(dir.join("steps"), calls.load(Ordering::SeqCst).to_string())?;
    Ok(())
}

#[test]
fn typed_ledger_reopens_after_each_engine_io_boundary() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut total = 0;
    for step in 0..512 {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let child = std::process::Command::new(&exe)
            .args([
                "--exact",
                "keyed_ledger::engine_reload_tests::interrupted_writer_child",
            ])
            .env("POSTFIAT_ENGINE_CRASH_TEST_DIR", root)
            .env("POSTFIAT_ENGINE_CRASH_STEP", step.to_string())
            .env("RAYON_NUM_THREADS", "2")
            .output()?;
        if step == 0 {
            assert!(child.status.success(), "{child:?}");
            total = std::fs::read_to_string(root.join("steps"))?
                .parse()
                .unwrap();
            assert!((1..512).contains(&total));
        } else {
            assert_eq!(child.status.code(), Some(88), "{child:?}");
        }
        let ack = match std::fs::read(root.join("ack")) {
            Ok(bytes) => u64::from(bytes[0]),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        for name in ["store", "backup"] {
            let path = root.join(name);
            if !path.try_exists()? {
                if name == "store" {
                    assert_eq!(ack, 0);
                }
                continue;
            }
            let db = Engine::open(&path, config()?, transition, None)?;
            let (height, id, wrapped) = db.verify_durable_tip()?;
            assert!((ack..=2).contains(&height));
            if name == "backup" {
                assert_eq!(height, 2);
            }
            assert_eq!(id, [height as u8; 48]);
            let (ledger, mirror) = restore_ledger(&db.view()?)?;
            assert_eq!(
                ledger.fastswap_activation_height,
                (height > 0).then_some(height)
            );
            assert!(mirror.pending(&ledger)?.is_empty());
            assert_eq!(wrap(b"T", &[0; 48], 1, &full_root(&ledger)?)?, wrapped);
        }
        if step == total {
            println!("Restored typed ledger across {total} process-exit boundaries");
            return Ok(());
        }
    }
    unreachable!()
}

#[test]
fn recover_before_service_lock_order_child() -> io::Result<()> {
    let Ok(dir) = std::env::var("POSTFIAT_LOCK_ORDER_TEST_DIR") else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    let mode = std::env::var("POSTFIAT_LOCK_ORDER_MODE").unwrap_or_else(|_| "recover".into());
    let iters: usize = std::env::var("POSTFIAT_LOCK_ORDER_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let deadline = std::time::Duration::from_secs(5);
    for _ in 0..iters {
        postfiat_storage::transactional::with_writer_lease_deadline(deadline, || {
            match mode.as_str() {
                "recover" => crate::keyed_ledger::recover_before_service(&dir),
                "status" => crate::status(crate::NodeOptions {
                    data_dir: dir.clone(),
                })
                .map(|_| ()),
                other => Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown test mode `{other}`"),
                )),
            }
        })?;
    }
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn recover_before_service_obeys_redb_before_commit_lock_order() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let data_dir = dir.path().join("node");
    let genesis_file = dir.path().join("genesis.json");
    let mut genesis = crate::Genesis::new_with_validator_count("lock-order-test", 4);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    crate::tests::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    std::fs::write(&genesis_file, serde_json::to_vec(&genesis)?)?;
    crate::init_from_genesis_file(crate::InitFromGenesisFileOptions {
        data_dir: data_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file,
    })?;

    let exe = std::env::current_exe()?;
    let store = postfiat_storage::NodeStore::try_new(&data_dir)?;

    // Part 1: deterministic, scheduler-independent lock-order proof.
    // Parent holds ONLY `.ordered-commit.lock` (Lock 2) and spawns a child
    // running `recover_before_service`. Because canonical lock order acquires
    // the transactional redb lease (Lock 1) BEFORE `.ordered-commit.lock`
    // (Lock 2), the child MUST acquire redb first and then wait on the parent's
    // commit lock. Probing `transactional_store_lease()` with a short deadline
    // must therefore observe `storage_writer_busy` while the parent still holds
    // `.ordered-commit.lock` — a condition that is impossible under the old
    // inverted order (`commit_lock` -> `redb`).
    let commit_lock = store.lock_ordered_commit()?;
    let child = std::process::Command::new(&exe)
        .args([
            "--exact",
            "keyed_ledger::engine_reload_tests::recover_before_service_lock_order_child",
        ])
        .env("POSTFIAT_LOCK_ORDER_TEST_DIR", &data_dir)
        .env("POSTFIAT_LOCK_ORDER_MODE", "recover")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    // The probe stands in for another process, so it runs on a thread that
    // does not hold the commit lock (debug builds refuse opening the lease
    // on the holding thread).
    let child_held_redb_before_commit_lock = std::thread::scope(|scope| {
        scope
            .spawn(|| -> io::Result<bool> {
                let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while std::time::Instant::now() < wait_deadline {
                    match postfiat_storage::transactional::with_writer_lease_deadline(
                        std::time::Duration::from_millis(25),
                        || store.transactional_store_lease(),
                    ) {
                        Err(err)
                            if err.kind() == io::ErrorKind::WouldBlock
                                && err.to_string().contains("storage_writer_busy") =>
                        {
                            return Ok(true);
                        }
                        Ok(lease) => {
                            drop(lease);
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Err(err) => return Err(err),
                    }
                }
                Ok(false)
            })
            .join()
            .expect("lease probe thread")
    })?;
    drop(commit_lock);
    let out = child.wait_with_output()?;
    assert!(
        child_held_redb_before_commit_lock,
        "recover_before_service did not acquire the redb lease before `.ordered-commit.lock`"
    );
    assert!(
        out.status.success(),
        "recover_before_service child failed after parent released commit lock:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );

    // Part 2: simultaneous `recover_before_service` and `status` across two
    // sibling processes (mirrors `transport-validator-node` + `rpc-serve`
    // cold start on a keyed-ledger data directory).
    let recover_child = std::process::Command::new(&exe)
        .args([
            "--exact",
            "keyed_ledger::engine_reload_tests::recover_before_service_lock_order_child",
        ])
        .env("POSTFIAT_LOCK_ORDER_TEST_DIR", &data_dir)
        .env("POSTFIAT_LOCK_ORDER_MODE", "recover")
        .env("POSTFIAT_LOCK_ORDER_ITERS", "6")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let status_child = std::process::Command::new(&exe)
        .args([
            "--exact",
            "keyed_ledger::engine_reload_tests::recover_before_service_lock_order_child",
        ])
        .env("POSTFIAT_LOCK_ORDER_TEST_DIR", &data_dir)
        .env("POSTFIAT_LOCK_ORDER_MODE", "status")
        .env("POSTFIAT_LOCK_ORDER_ITERS", "6")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let recover_out = recover_child.wait_with_output()?;
    let status_out = status_child.wait_with_output()?;
    assert!(
        recover_out.status.success(),
        "concurrent recover_before_service failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&recover_out.stdout),
        String::from_utf8_lossy(&recover_out.stderr),
    );
    assert!(
        status_out.status.success(),
        "concurrent status failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&status_out.stdout),
        String::from_utf8_lossy(&status_out.stderr),
    );
    Ok(())
}

/// The engine's budget follows the bytes the engine owns. Unrelated process
/// memory cannot halt it, and runaway engine state still does.
#[test]
fn engine_reload_memory_budget_counts_engine_state_not_process_memory() -> io::Result<()> {
    const BUDGET: usize = 32 << 20;
    let limited = || {
        Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48])?,
            },
            Limits {
                record: 4096,
                stage: 65536,
                resident: BUDGET,
                leases: 8,
                disk_reserve: 0,
            },
            &[0; 32],
        )
    };
    // Resident memory the engine does not own, four times its whole
    // budget, as a verifying key or a cache would be. Sampling `VmRSS`
    // refused every reservation below from here on.
    let mut unrelated = vec![0u8; 4 * BUDGET];
    for page in unrelated.chunks_mut(4096) {
        page[0] = 1;
    }
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("engine");
    let mut db = Engine::create(&dir, limited()?, std::iter::empty(), transition, None)?;
    db.submit(1, [1; 48], &[1])?;

    // The mirror's byte count is exact after decode, growth, replacement and
    // deletion, with no rescan, and a snapshot shares the rows.
    let exact =
        |mirror: &Mirror| -> usize { mirror.rows().iter().map(|(k, v)| k.len() + v.len()).sum() };
    let (mut ledger, mut mirror) = restore_ledger(&db.view()?)?;
    let decoded = mirror.row_bytes();
    assert!(decoded > 0);
    assert_eq!(decoded, exact(&mirror));
    let snapshot = mirror.clone();
    ledger.collected_private_fees.insert("fee".into(), 7);
    mirror.advance(&mut ledger)?;
    assert_eq!(mirror.row_bytes(), exact(&mirror));
    assert_eq!(mirror.row_bytes(), decoded + "fee".len() + 1 + 1);
    ledger
        .collected_private_fees
        .insert("fee".into(), 1_000_000);
    mirror.advance(&mut ledger)?;
    assert_eq!(mirror.row_bytes(), decoded + "fee".len() + 1 + 7);
    ledger.collected_private_fees.remove("fee");
    mirror.advance(&mut ledger)?;
    assert_eq!(mirror.row_bytes(), decoded);
    assert_eq!(snapshot.row_bytes(), decoded);
    assert_eq!(mirror.rows(), snapshot.rows());

    // What the runtime reports for this state is what the engine charges.
    let records = crate::create_validator_key_record("validator-0".into())?;
    let registry = crate::ValidatorRegistry {
        validators: vec![crate::ValidatorRegistryRecord {
            node_id: records.node_id,
            public_key_hex: records.public_key_hex,
            algorithm_id: records.algorithm_id,
        }],
    };
    let domains = certified::Domains::genesis(&crate::Genesis::new("memory-budget"), registry)?;
    assert_eq!(
        domains.encoded_bytes()?,
        serde_json::to_vec(&domains)?.len() + r#","applied_updates":[]"#.len()
    );
    let host = runtime::host_state_bytes(&mirror, &domains)?;
    assert_eq!(host, 2 * decoded + domains.encoded_bytes()?);
    db.set_host_state_bytes(host);
    let usage = db.memory_usage();
    assert_eq!((usage.host, usage.reserved, usage.limit), (host, 0, BUDGET));
    assert_eq!(usage.index, db.view()?.rows() as usize * 160);
    assert!(usage.total() < BUDGET);

    // Submit, park, resume and reopen all work under that process memory.
    db.submit(2, [2; 48], &[2])?;
    db.park_writer()?;
    assert!(db.resume_writer()?);
    drop(db);
    let mut db = Engine::open(&dir, limited()?, transition, None)?;
    assert_eq!(
        db.memory_usage().host,
        0,
        "a reopened engine starts unreported"
    );
    db.set_host_state_bytes(host);
    db.submit(3, [3; 48], &[3])?;
    assert_eq!(std::hint::black_box(&unrelated)[4096], 1);

    // Runaway engine state is refused: the 64 KiB stage no longer fits.
    db.set_host_state_bytes(BUDGET - 4096);
    let error = db.submit(4, [4; 48], &[4]).unwrap_err();
    assert_eq!(error.to_string(), "engine memory budget");
    assert_eq!(db.view()?.height(), 3);
    // The refusal ends when the state shrinks. Nothing was written.
    db.set_host_state_bytes(host);
    db.submit(4, [4; 48], &[4])?;
    assert_eq!(db.view()?.height(), 4);
    Ok(())
}

/// The host's state is checked before a block is durable, not reported after
/// it. A block that grows it past the budget is refused with nothing
/// written, a block that does not grow it is published, and a reopened
/// engine is charged for the state its replay rebuilds.
#[test]
fn host_state_budget_is_checked_before_publication_and_during_restore() -> io::Result<()> {
    const BUDGET: usize = 32 << 20;
    const STAGE: usize = 65536;
    let limited = || {
        Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48])?,
            },
            Limits {
                record: 4096,
                stage: STAGE,
                resident: BUDGET,
                leases: 8,
                disk_reserve: 0,
            },
            &[0; 32],
        )
    };
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("engine");
    let mut db = Engine::create(&dir, limited()?, std::iter::empty(), transition, None)?;
    db.submit_with_host_state(1, [1; 48], &[1], 4096)?;
    assert_eq!(db.memory_usage().host, 4096, "a published block reports");
    let index = db.memory_usage().index;
    assert!(index > 0);

    // Growth that leaves no room for the next stage reservation is refused
    // before the journal is written. The tip and the report do not move.
    let room = BUDGET - STAGE - index;
    let error = db
        .submit_with_host_state(2, [2; 48], &[2], room + 1)
        .unwrap_err();
    assert_eq!(error.to_string(), "engine memory budget");
    assert_eq!(db.view()?.height(), 1);
    assert_eq!(db.memory_usage().host, 4096);
    assert_eq!(db.memory_usage().reserved, 0);
    drop(db);
    let mut db = Engine::open(&dir, limited()?, transition, None)?;
    assert_eq!(db.view()?.height(), 1, "the refused block is not durable");

    // Growth that leaves that room is published, and the tip it publishes
    // can be followed: the next stage reservation still fits.
    db.submit_with_host_state(2, [2; 48], &[2], room)?;
    assert_eq!((db.view()?.height(), db.memory_usage().host), (2, room));
    assert!(db.memory_usage().total() + STAGE <= BUDGET);
    // At the limit a block that grows the state by one byte is refused,
    // while an empty block and a shrinking block are published, so the
    // capacity can be recovered.
    let error = db
        .submit_with_host_state(3, [3; 48], &[3], room + 1)
        .unwrap_err();
    assert_eq!(error.to_string(), "engine memory budget");
    db.submit_with_host_state(3, [3; 48], &[3], room)?;
    db.submit_with_host_state(4, [4; 48], &[4], room / 2)?;
    assert_eq!((db.view()?.height(), db.memory_usage().host), (4, room / 2));
    db.submit_with_host_state(5, [5; 48], &[5], room)?;
    assert_eq!((db.view()?.height(), db.memory_usage().host), (5, room));
    drop(db);

    // Restore: a clone of the configuration reports the state rebuilt for
    // each replayed block, as the runtime's verifier does, so the reopened
    // engine is charged before its host has the handle.
    let config = limited()?;
    let meter = config.clone();
    let replayed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = replayed.clone();
    let db = Engine::open(
        &dir,
        config,
        move |view: &View, evidence: &[u8]| {
            let block = transition(view, evidence)?;
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            meter.set_host_state_bytes(1000 * block.height as usize);
            Ok(block)
        },
        None,
    )?;
    let replayed = replayed.load(std::sync::atomic::Ordering::Relaxed);
    assert!(replayed > 0, "the journal was replayed");
    assert_eq!(db.view()?.height(), 5);
    assert_eq!(db.memory_usage().host, 5000);
    assert_eq!(db.config().memory_usage(), db.memory_usage());
    Ok(())
}
