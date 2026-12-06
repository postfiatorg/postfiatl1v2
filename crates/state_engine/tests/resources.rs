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
