//! Regression cases for recovery space and staging under a concurrent writer.
use postfiat_state_engine::*;
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
mod support;
use support::*;

fn limited() -> Config {
    Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            parent_id: [0; 48],
            version: 1,
            wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
        },
        Limits {
            record: 1 << 20,
            stage: 8 << 20,
            resident: 256 << 20,
            leases: 4,
            disk_reserve: 0,
        },
        &(0..32).collect::<Vec<_>>(),
    )
    .unwrap()
}

#[test]
fn checkpoint_installs_with_five_thousand_post_cut_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("store");
    let verify = |p: &View, e: &[u8]| {
        let mut b = tape(p, e)?;
        if e != b"X" {
            let first = u32::from(e[0]) * 500;
            b.changes = (first..first + 500)
                .map(|i| Change::Put(i.to_be_bytes().to_vec(), i.to_be_bytes().to_vec()))
                .collect();
        }
        Ok(b)
    };
    let mut db = Engine::create(&d, limited(), std::iter::empty(), verify, None).unwrap();
    db.apply(b"X").unwrap();
    let cut = db.begin_checkpoint(0).unwrap();
    for i in 0..10 {
        db.apply(&[i]).unwrap();
    }
    let cut = cut.build().unwrap();
    for i in 10..20 {
        db.apply(&[i]).unwrap();
    }
    let root = db.view().unwrap().root();
    let mut expected: Rows = (0..10000u32)
        .map(|i| (i.to_be_bytes().to_vec(), i.to_be_bytes().to_vec()))
        .collect();
    expected.insert(b"a".to_vec(), vec![]);
    assert_eq!(root, independent(&expected));
    db.finish_checkpoint(cut).unwrap();
    assert_eq!(db.view().unwrap().rows(), 10001);
    assert_eq!(root, db.view().unwrap().root());
    drop(db);
    assert_eq!(
        root,
        Engine::open(&d, limited(), verify, None)
            .unwrap()
            .view()
            .unwrap()
            .root()
    );
}

#[test]
fn replay_compacts_overwritten_values_inside_a_single_archive_segment() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("store");
    let high = Arc::new(AtomicUsize::new(0));
    let copies = Arc::new(AtomicUsize::new(0));
    let (peak, rotations, folder) = (high.clone(), copies.clone(), dir.clone());
    let cfg = limited().with_io_hook(move |event| {
        if event == "archive live row copy" {
            rotations.fetch_add(1, Ordering::Relaxed);
        }
        if event == "archive replay scratch write" {
            let mut size = 0;
            for fd in fs::read_dir("/proc/self/fd")? {
                let path = fd?.path();
                if fs::read_link(&path).is_ok_and(|target| {
                    target.starts_with(&folder)
                        && target
                            .as_os_str()
                            .as_encoded_bytes()
                            .ends_with(b" (deleted)")
                }) {
                    size += fs::metadata(path)?.len() as usize;
                }
            }
            peak.fetch_max(size, Ordering::Relaxed);
        }
        Ok(())
    });
    let verify = |parent: &View, e: &[u8]| {
        let k = b"k".to_vec();
        let root = bare_root([(&k, e)])?;
        Ok(Block {
            height: parent.height() + 1,
            id: hash(7, &[&parent.id(), e]),
            parent: parent.id(),
            prior: parent.checkpoint(),
            version: 1,
            due: true,
            signed_root: Some(wrap(b"T", &[0; 48], 1, &root)?),
            receipts: vec![],
            changes: vec![Change::Put(k, e.to_vec())],
        })
    };
    let mut db = Engine::create(&dir, cfg.clone(), std::iter::empty(), verify, None).unwrap();
    for round in 0..90 {
        db.apply(&vec![round; 4096]).unwrap();
    }
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(cut).unwrap();
    db.collect().unwrap();
    drop(db);
    let db = Engine::open(&dir, cfg, verify, None).unwrap();
    db.scrub_archive().unwrap();
    assert!(copies.load(Ordering::Relaxed) > 2);
    assert!(
        (8192..90 * 1024).contains(&high.load(Ordering::Relaxed)),
        "scratch peak {}",
        high.load(Ordering::Relaxed)
    );
    assert_eq!(db.view().unwrap().get(b"k").unwrap(), Some(vec![89; 4096]));
}

#[test]
fn one_verified_read_feeds_interpreter_and_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let cfg = limited().with_io_hook(move |e| {
        if e == "parent value batch" {
            counter.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    });
    let verify = |p: &View, e: &[u8]| {
        if p.height() > 0 && e != b"ax" {
            assert_eq!(p.get(b"a")?, Some(vec![b'x']));
            assert_eq!(p.get(b"a")?, Some(vec![b'x']));
        }
        tape(p, e)
    };
    let mut db = Engine::create(
        &tmp.path().join("store"),
        cfg,
        std::iter::empty(),
        verify,
        None,
    )
    .unwrap();
    db.apply(b"ax").unwrap();
    db.apply(b"ay").unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    db.apply(b"ax").unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn failed_witness_validation_keeps_new_path_available_for_retry() {
    struct Down;
    impl Witness for Down {
        fn current(&self) -> Result<Tip> {
            Err(std::io::Error::other("offline"))
        }
        fn advance(&self, _: Tip, _: Tip) -> Result<()> {
            unreachable!()
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("store");
    assert!(Engine::create(
        &d,
        limited(),
        std::iter::empty(),
        tape,
        Some(Arc::new(Down))
    )
    .is_err());
    assert!(!Path::exists(&d));
    let _db = Engine::create(&d, config(), std::iter::empty(), tape, None).unwrap();
    use std::os::unix::fs::MetadataExt;
    let st = fs::metadata(d.join("wal/0000000000000001")).unwrap();
    assert_eq!(st.len(), 0);
    assert!(st.blocks() > 0);
}

#[test]
fn submit_uses_one_stage_reservation() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            parent_id: [0; 48],
            version: 1,
            wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
        },
        Limits {
            record: 1 << 20,
            stage: 160 << 20,
            resident: 290 << 20,
            leases: 4,
            disk_reserve: 0,
        },
        &(0..32).collect::<Vec<_>>(),
    )
    .unwrap();
    let mut db = Engine::create(&tmp.path().join("s"), c, std::iter::empty(), tape, None).unwrap();
    db.apply(b"X").unwrap();
}

#[test]
fn compact_root_reads_match_rows_across_relative_offset_widths() {
    for value_len in [16, 8192, 65536] {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("s");
        let mut rows: Vec<_> = (0..16u8).map(|k| (vec![k], vec![k; value_len])).collect();
        rows.sort_by_key(|(k, _)| hash(3, &[k]));
        let root = bare_root(rows.iter().map(|(k, v)| (k, v))).unwrap();
        let c = Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                parent_id: [0; 48],
                version: 1,
                wrapped_root: wrap(b"T", &[0; 48], 1, &root).unwrap(),
            },
            Limits {
                record: 1 << 20,
                stage: 8 << 20,
                resident: 256 << 20,
                leases: 4,
                disk_reserve: 0,
            },
            &(0..32).collect::<Vec<_>>(),
        )
        .unwrap();
        let db =
            Engine::create_sorted(&folder, c.clone(), rows.iter().cloned(), tape, None).unwrap();
        drop(db);
        let db = Engine::open(&folder, c, tape, None).unwrap();
        let snapshot = db.view().unwrap();
        assert_eq!(snapshot.root(), root);
        for (k, v) in rows {
            assert_eq!(snapshot.get(&k).unwrap(), Some(v));
        }
        assert_eq!(snapshot.get(b"absent").unwrap(), None);
    }
}

#[test]
fn memory_budget_counts_engine_state_and_ignores_process_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let mut db = Engine::create(
        &tmp.path().join("s"),
        limited(),
        std::iter::empty(),
        tape,
        None,
    )
    .unwrap();
    db.apply(b"ax").unwrap();
    let idle = db.memory_usage();
    assert_eq!(idle.limit, 256 << 20);
    assert_eq!(idle.reserved, 0, "reservations end with their work");
    assert_eq!(idle.host, 0);
    assert_eq!(idle.index, db.view().unwrap().rows() as usize * 160);

    // Unrelated process memory far above the whole budget. Touch every page
    // so that it is resident, as a verifying key or a cache would be.
    let mut unrelated = vec![0u8; 320 << 20];
    for page in unrelated.chunks_mut(4096) {
        page[0] = 1;
    }
    db.apply(b"bx").unwrap();
    assert_eq!(db.view().unwrap().get(b"b").unwrap(), Some(vec![b'x']));
    assert_eq!(db.memory_usage().total(), db.memory_usage().index);
    assert_eq!(std::hint::black_box(&unrelated)[4096], 1);
    drop(unrelated);

    // Host state is engine-owned. Leaving less than the 8 MiB stage
    // reservation halts the next block. Readers still fit.
    db.set_host_state_bytes((256 << 20) - (64 << 20));
    db.apply(b"cx").unwrap();
    db.set_host_state_bytes((256 << 20) - (4 << 20));
    assert_eq!(db.memory_usage().host, (256 << 20) - (4 << 20));
    let error = db.apply(b"dx").unwrap_err();
    assert_eq!(error.to_string(), "engine memory budget");
    assert_eq!(db.view().unwrap().get(b"d").unwrap(), None);

    // The halt is not sticky. It ends when the engine state shrinks.
    db.set_host_state_bytes((256 << 20) - (64 << 20));
    db.apply(b"dx").unwrap();
    assert_eq!(db.view().unwrap().get(b"d").unwrap(), Some(vec![b'x']));
}

/// While a checkpoint is in flight every edit is retained, a delete as much
/// as an insert. Inserting and deleting distinct keys keeps the live row
/// count flat, so the retained entries carry their own charge.
#[test]
fn memory_budget_charges_overlay_entries_retained_for_a_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let mut db = Engine::create(
        &tmp.path().join("s"),
        limited(),
        std::iter::empty(),
        tape,
        None,
    )
    .unwrap();
    db.apply(b"X").unwrap();
    assert_eq!(db.memory_usage().overlay, 0, "nothing is retained at rest");
    db.apply(&[1, 1]).unwrap();
    db.apply(&[1, 0]).unwrap();
    assert_eq!(db.memory_usage().overlay, 0, "nothing is retained at rest");
    db.apply(b"X").unwrap();

    let rows = db.view().unwrap().rows();
    let index = db.memory_usage().index;
    let cut = db.begin_checkpoint(0).unwrap();
    assert_eq!(db.memory_usage().overlay, 0);
    db.apply(&[1, 1]).unwrap();
    let entry = db.memory_usage().overlay;
    assert!(entry > 160, "an entry costs its map slot and its leaf");
    db.apply(&[1, 0]).unwrap();
    assert_eq!(
        db.memory_usage().overlay,
        entry,
        "the tombstone replaces it"
    );
    for key in 2..=20u8 {
        db.apply(&[key, 1]).unwrap();
        db.apply(&[key, 0]).unwrap();
        assert_eq!(db.memory_usage().overlay, entry * usize::from(key));
    }
    let usage = db.memory_usage();
    assert_eq!(
        db.view().unwrap().rows(),
        rows,
        "the live row count is flat"
    );
    assert_eq!(usage.index, index);
    assert_eq!(usage.overlay, 20 * entry);
    assert_eq!(usage.total(), index + 20 * entry);

    // The retained entries count against the budget before a block is
    // written. With exactly one stage reservation left, a block that retains
    // one more entry is refused and a block that retains none is published.
    db.apply(&[30, 1]).unwrap();
    let usage = db.memory_usage();
    assert_eq!(usage.overlay, 21 * entry);
    db.set_host_state_bytes(usage.limit - (8 << 20) - usage.index - usage.overlay);
    let height = db.view().unwrap().height();
    let error = db.apply(&[31, 1]).unwrap_err();
    assert_eq!(error.to_string(), "engine memory budget");
    assert_eq!(db.view().unwrap().height(), height, "nothing was published");
    assert_eq!(db.memory_usage().overlay, 21 * entry);
    db.apply(&[30, 2]).unwrap();
    assert_eq!(db.memory_usage().overlay, 21 * entry);
    db.set_host_state_bytes(0);

    // Building the checkpoint drains the entries and releases their charge.
    // Later edits are retained and charged again until it is installed.
    let built = cut.build().unwrap();
    assert_eq!(db.memory_usage().overlay, 0);
    db.apply(&[40, 1]).unwrap();
    db.apply(&[41, 1]).unwrap();
    assert_eq!(db.memory_usage().overlay, 2 * entry);
    let root = db.view().unwrap().root();
    db.finish_checkpoint(built).unwrap();
    let usage = db.memory_usage();
    assert_eq!((usage.overlay, usage.reserved), (0, 0));
    assert_eq!(usage.index, db.view().unwrap().rows() as usize * 160);
    assert_eq!(db.view().unwrap().root(), root);
    db.apply(&[42, 1]).unwrap();
    assert_eq!(db.memory_usage().overlay, 0, "nothing is retained at rest");
}

#[test]
fn commitment_work_stops_before_publication_and_compaction_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bounded");
    let limits = WorkLimits {
        raw_changes: 2,
        patch_bytes: 4096,
        final_paths: 1,
        compaction_slice_bytes: 1,
    };
    let slices = Arc::new(AtomicUsize::new(0));
    let seen = slices.clone();
    let c = limited()
        .with_work_limits(limits)
        .unwrap()
        .with_io_hook(move |event| {
            if event == "compaction slice" {
                seen.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        });
    let mut db = Engine::create(&path, c, std::iter::empty(), tape, None).unwrap();
    let before = db.verify_durable_tip().unwrap();
    assert!(db
        .apply(b"a1a2a3")
        .unwrap_err()
        .to_string()
        .contains("change budget"));
    assert_eq!(db.verify_durable_tip().unwrap(), before);
    db.apply(b"X").unwrap();
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    assert!(slices.load(Ordering::Relaxed) > 0);
    db.apply(b"b1c2").unwrap();
    let tip = db.verify_durable_tip().unwrap();
    assert_eq!(
        db.finish_checkpoint(cut).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(db.installed_height(), 0);
    assert_eq!(db.verify_durable_tip().unwrap(), tip);
    // Return to the fixture's certified state (only "a") for the next cut.
    db.apply(b"b\0c\0").unwrap();
    db.apply(b"X").unwrap();
    let tip = db.verify_durable_tip().unwrap();
    let retry = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(retry).unwrap();
    assert_eq!(db.installed_height(), db.view().unwrap().height());
    assert_eq!(db.verify_durable_tip().unwrap(), tip);
    drop(db);
    let db = Engine::open(&path, limited(), tape, None).unwrap();
    assert_eq!(db.verify_durable_tip().unwrap(), tip);
    drop(db);
    let strict = limited()
        .with_work_limits(WorkLimits {
            patch_bytes: 1,
            ..limits
        })
        .unwrap();
    let mut db = Engine::create(
        &dir.path().join("branch"),
        strict,
        std::iter::empty(),
        tape,
        None,
    )
    .unwrap();
    assert!(db
        .apply(b"a1b2")
        .unwrap_err()
        .to_string()
        .contains("patch budget"));
    assert_eq!(db.view().unwrap().height(), 0);
}

#[cfg(feature = "work-counts")]
#[test]
#[ignore = "uses process-wide counters, run separately with --ignored"]
fn incremental_commitment_work_sample() {
    // Run in isolation so process-wide counters measure only this submission.
    for n in [16, 2048, 16384] {
        let dir = tempfile::tempdir().unwrap();
        let rows: Rows = (0..n as u32)
            .map(|i| (i.to_be_bytes().to_vec(), vec![1]))
            .collect();
        let root = independent(&rows);
        let c = Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: wrap(b"T", &[0; 48], 1, &root).unwrap(),
            },
            Limits {
                record: 1 << 20,
                stage: 8 << 20,
                resident: 256 << 20,
                leases: 4,
                disk_reserve: 0,
            },
            &[0; 32],
        )
        .unwrap();
        let mut db =
            Engine::create(&dir.path().join("sample"), c, rows.into_iter(), tape, None).unwrap();
        let start = work::counters();
        let clock = std::time::Instant::now();
        db.apply(b"k2").unwrap();
        let end = work::counters();
        assert_eq!(end[2], start[2], "no full traversal");
        assert!(end[0] - start[0] <= 384 * 2 + 4, "bounded path hashes");
        println!(
            "rows={n} hashes={} nodes={} visits={} time={:?}",
            end[0] - start[0],
            end[1] - start[1],
            end[2] - start[2],
            clock.elapsed()
        );
    }
}
