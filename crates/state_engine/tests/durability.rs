//! Filesystem fault model and process exits. Physical power interruption is a separate qualification.
use postfiat_state_engine::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
mod support;
use support::*;
fn wal(p: &Path) -> PathBuf {
    p.join("wal/0000000000000001")
}
fn make(d: &Path, c: Config) -> Engine {
    Engine::create(d, c, std::iter::empty(), tape, None).unwrap()
}
#[test]
fn every_byte_cut_of_uncertain_last_record() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    drop(make(&d, config()));
    let bytes = include_bytes!("fixtures/height-one.wal");
    for n in 0..=bytes.len() {
        fs::write(wal(&d), &bytes[..n]).unwrap();
        let db = Engine::open(&d, config(), tape, None).unwrap();
        assert_eq!(db.view().unwrap().height(), u64::from(n == bytes.len()));
        assert_eq!(
            fs::metadata(wal(&d)).unwrap().len(),
            if n == bytes.len() { 377 } else { 0 }
        );
    }
}
struct Remote(PathBuf);
impl Witness for Remote {
    fn current(&self) -> Result<Tip> {
        let v = fs::read(&self.0)?;
        if v.len() != 56 {
            return Err(std::io::Error::other("witness bytes"));
        }
        Ok((
            u64::from_be_bytes(v[..8].try_into().unwrap()),
            v[8..].try_into().unwrap(),
        ))
    }
    fn advance(&self, parent: Tip, child: Tip) -> Result<()> {
        let here = self.current()?;
        if here == child {
            return Ok(());
        }
        if here != parent {
            return Err(std::io::Error::other("witness fork"));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(self.0.parent().unwrap())?;
        tmp.write_all(&child.0.to_be_bytes())?;
        tmp.write_all(&child.1)?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.0)?;
        File::open(self.0.parent().unwrap())?.sync_all()
    }
}
#[test]
fn witnessed_rollback_disagreement_unavailable_and_reconciliation() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    let w = Arc::new(Remote(tmp.path().join("w")));
    fs::write(&w.0, [0; 56]).unwrap();
    let mut db = Engine::create(&d, config(), std::iter::empty(), tape, Some(w.clone())).unwrap();
    db.apply(b"X").unwrap();
    drop(db);
    let full = fs::read(wal(&d)).unwrap();
    fs::write(wal(&d), &full[..200]).unwrap();
    assert!(Engine::open(&d, config(), tape, Some(w.clone())).is_err());
    assert_eq!(fs::metadata(wal(&d)).unwrap().len(), 200);
    fs::write(wal(&d), []).unwrap();
    assert!(Engine::open(&d, config(), tape, Some(w.clone())).is_err());
    fs::write(wal(&d), full).unwrap();
    fs::write(&w.0, [1u64.to_be_bytes().as_slice(), &[1; 48]].concat()).unwrap();
    assert!(Engine::open(&d, config(), tape, Some(w.clone())).is_err());
    fs::write(&w.0, [0; 56]).unwrap();
    let db = Engine::open(&d, config(), tape, Some(w.clone())).unwrap();
    assert_eq!(w.current().unwrap(), (1, [17; 48]));
    fs::remove_file(&w.0).unwrap();
    assert!(db.view().is_err());
}
#[test]
fn record_limits_old_seal_and_surplus_changes() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("exact");
    let cfg = |budget| {
        Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
            },
            Limits {
                resident: 48usize << 30,
                leases: 16,
                disk_reserve: 16 << 20,
                record: budget,
                stage: 1 << 20,
            },
            &[1; 32],
        )
        .unwrap()
    };
    let mut engine = make(&d, cfg(377));
    engine.apply(b"X").unwrap();
    assert!(engine.submit(1, [18; 48], b"X").is_err());
    engine.submit(1, [17; 48], b"X").unwrap();
    drop(engine);
    let mut small = make(&dir.path().join("small"), cfg(376));
    assert!(small.apply(b"X").is_err());
    assert_eq!(small.view().unwrap().height(), 0);
    let mut db = make(&dir.path().join("stale"), config());
    db.apply(b"az").unwrap();
    db.apply(b"ay").unwrap();
    drop(db);
    let f = wal(&dir.path().join("stale"));
    let bytes = fs::read(&f).unwrap();
    let n = u64::from_be_bytes(bytes[..8].try_into().unwrap()) as usize;
    let mut stale = bytes.clone();
    let end = stale.len() - 32;
    stale[end - 50..end].copy_from_slice(&bytes[n - 82..n - 32]);
    let sum = Sha256::digest(&stale[n..end]);
    stale[end..].copy_from_slice(&sum);
    fs::write(&f, stale).unwrap();
    assert!(Engine::open(&dir.path().join("stale"), config(), tape, None).is_err());
    // Add a checksummed surplus byte in the second (non-due) record.
    let mut extra = bytes[..end].to_vec();
    extra.push(2);
    extra[n..n + 8].copy_from_slice(&((bytes.len() - n + 1) as u64).to_be_bytes());
    extra.extend(Sha256::digest(&extra[n..]));
    fs::write(f, extra).unwrap();
    assert!(Engine::open(&dir.path().join("stale"), config(), tape, None).is_err());
}
fn roster(view: &View, e: &[u8]) -> Result<Block> {
    let mut rows = Rows::new();
    view.visit(|k, v| {
        rows.insert(k.to_vec(), v.to_vec());
        Ok(())
    })?;
    let active = rows
        .get(b"roster".as_slice())
        .map(Vec::as_slice)
        .unwrap_or(b"A");
    if e.first().copied() != active.first().copied() || e.len() != 3 {
        return Err(std::io::Error::other("test roster"));
    }
    let mut changes = vec![];
    for (k, v) in [(b"roster".as_slice(), e[1]), (b"row".as_slice(), e[2])] {
        if v == 0 {
            rows.remove(k);
            changes.push(Change::Delete(k.into()));
        } else {
            rows.insert(k.into(), vec![v]);
            changes.push(Change::Put(k.into(), vec![v]));
        }
    }
    Ok(Block {
        height: view.height() + 1,
        parent: view.id(),
        id: hash(7, &[&view.id(), e]),
        version: u32::from(e[1]),
        prior: view.checkpoint(),
        due: true,
        signed_root: Some(wrap(b"T", &[0; 48], u32::from(e[1]), &independent(&rows))?),
        receipts: vec![e.to_vec()],
        changes,
    })
}
#[test]
fn two_compactions_with_live_writer_pinned_delete_recreate_and_old_current() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    let mut db = Engine::create(&d, config(), std::iter::empty(), roster, None).unwrap();
    db.apply(b"ABx").unwrap();
    let old = db.view().unwrap();
    let original = fs::read(d.join("CURRENT")).unwrap();
    let build = db.begin_checkpoint(0).unwrap();
    let work = std::thread::spawn(|| build.build());
    db.apply(b"BA\0").unwrap();
    db.finish_checkpoint(work.join().unwrap().unwrap()).unwrap();
    assert_eq!(db.view().unwrap().get(b"row").unwrap(), None);
    let installed = fs::read(d.join("CURRENT")).unwrap();
    let installed_reader = db.view().unwrap();
    drop(db);
    // Retained segments and the original immutable archive can still replay the published tip.
    fs::write(d.join("CURRENT"), original).unwrap();
    let recovered = Engine::open(&d, config(), roster, None).unwrap();
    assert_eq!(recovered.view().unwrap().height(), 2);
    drop(recovered);
    fs::write(d.join("CURRENT"), installed).unwrap();
    drop(installed_reader);
    let mut db = Engine::open(&d, config(), roster, None).unwrap();
    let work = db.begin_checkpoint(0).unwrap();
    db.apply(b"AAz").unwrap();
    db.finish_checkpoint(work.build().unwrap()).unwrap();
    assert_eq!(old.get(b"row").unwrap(), Some(b"x".to_vec()));
    drop(old);
    db.collect().unwrap();
    drop(db);
    let db = Engine::open(&d, config(), roster, None).unwrap();
    let view = db.view().unwrap();
    assert_eq!(view.get(b"row").unwrap(), Some(b"z".to_vec()));
    assert_eq!(view.height(), 3);
}
fn write_ack(path: &Path, tip: Tip) -> Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(&tip.0.to_be_bytes())?;
    f.write_all(&tip.1)?;
    f.sync_all()
}
#[test]
fn crash_child() {
    let Some(dir) = std::env::var_os("STATE_ENGINE_CHILD") else {
        return;
    };
    let d = PathBuf::from(dir);
    let step: usize = std::env::var("STATE_ENGINE_CRASH")
        .unwrap()
        .parse()
        .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    let c = config().with_io_hook(move |_| {
        if n.fetch_add(1, Ordering::Relaxed) + 1 == step {
            std::process::exit(88)
        }
        Ok(())
    });
    let ack = PathBuf::from(std::env::var_os("STATE_ENGINE_ACK").unwrap());
    let w = Arc::new(Remote(ack.with_extension("w")));
    let mut db = Engine::create(&d, c, std::iter::empty(), roster, Some(w)).unwrap();
    for e in [b"ABx", b"BAy"] {
        write_ack(&ack, db.apply(e).unwrap()).unwrap();
        let cut = db.begin_checkpoint(0).unwrap();
        db.finish_checkpoint(cut.build().unwrap()).unwrap();
        db.collect().unwrap();
    }
    fs::write(
        d.parent().unwrap().join("steps"),
        calls.load(Ordering::Relaxed).to_string(),
    )
    .unwrap();
}
#[test]
fn process_exits_at_every_storage_transition() {
    let exe = std::env::current_exe().unwrap();
    let mut total = usize::MAX;
    for step in 0..512 {
        if step > total {
            break;
        }
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("s");
        // A separate Linux filesystem keeps the acknowledgment oracle outside the tested store.
        let remote = tempfile::tempdir_in(
            std::env::var_os("STATE_ENGINE_ACK_DIR").unwrap_or_else(|| "/dev/shm".into()),
        )
        .unwrap();
        let ack = remote.path().join("ack");
        let w = Arc::new(Remote(ack.with_extension("w")));
        fs::write(&w.0, [0; 56]).unwrap();
        let status = std::process::Command::new(&exe)
            .args(["--exact", "crash_child"])
            .env("STATE_ENGINE_CHILD", &d)
            .env("STATE_ENGINE_CRASH", step.to_string())
            .env("STATE_ENGINE_ACK", &ack)
            .env("RAYON_NUM_THREADS", "2")
            .output()
            .unwrap();
        if step == 0 {
            assert!(status.status.success(), "{:?}", status);
            total = fs::read_to_string(tmp.path().join("steps"))
                .unwrap()
                .parse()
                .unwrap();
            assert!(total < 512);
        } else {
            assert_eq!(status.status.code(), Some(88))
        }
        let acknowledgments = fs::read(&ack).unwrap_or_default();
        if !d.exists() {
            assert!(acknowledgments.is_empty());
            continue;
        }
        let db = Engine::open(&d, config(), roster, Some(w)).unwrap();
        let view = db.view().unwrap();
        assert!(view.height() >= acknowledgments.len() as u64 / 56);
        for rec in acknowledgments.chunks_exact(56) {
            let h = u64::from_be_bytes(rec[..8].try_into().unwrap());
            let mut expected = [0; 48];
            for e in [b"ABx", b"BAy"].into_iter().take(h as usize) {
                expected = hash(7, &[&expected, e])
            }
            assert_eq!(rec[8..], expected);
        }
        let expected = match view.height() {
            0 => None,
            1 => Some(vec![b'x']),
            2 => Some(vec![b'y']),
            _ => panic!("bad height"),
        };
        assert_eq!(view.get(b"row").unwrap(), expected);
    }
}
#[test]
fn malformed_complete_length_cannot_hide_a_record() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    let mut db = make(&d, config());
    db.apply(b"X").unwrap();
    drop(db);
    let mut bytes = fs::read(wal(&d)).unwrap();
    bytes[..8].copy_from_slice(&400u64.to_be_bytes());
    fs::write(wal(&d), bytes).unwrap();
    assert!(Engine::open(&d, config(), tape, None).is_err());
    assert_eq!(fs::metadata(wal(&d)).unwrap().len(), 377);
}
#[test]
fn reject_stale_retry_with_alternate_verified_envelope() {
    fn verifier(p: &View, e: &[u8]) -> Result<Block> {
        match e {
            b"X" | b"alternate" => tape(p, b"X"),
            _ => tape(p, e),
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    let mut db = Engine::create(&d, config(), std::iter::empty(), verifier, None).unwrap();
    db.apply(b"X").unwrap();
    db.apply(b"by").unwrap();
    let size = fs::metadata(wal(&d)).unwrap().len();
    assert!(db.submit(1, [17; 48], b"alternate").is_err());
    assert!(db.submit(1, [17; 48], b"no").is_err());
    assert_eq!(fs::metadata(wal(&d)).unwrap().len(), size);
    assert_eq!(db.view().unwrap().height(), 2);
}
#[test]
fn invalid_genesis_lengths_and_space_reserve() {
    assert!(wrap(&vec![0; 65536], &[0; 48], 1, &[0; 48]).is_err());
    assert!(wrap(&[0; 64], &[0; 48], 1, &[0; 48]).is_ok());
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    assert!(Engine::create(
        &d,
        config(),
        [(vec![1], vec![]), (vec![1], vec![2])].into_iter(),
        tape,
        None
    )
    .is_err());
    assert!(Engine::create(&d, config(), [(vec![1], vec![])].into_iter(), tape, None).is_err());
    let mut db = make(&d, config());
    db.apply(b"X").unwrap();
    let before = fs::read(d.join("CURRENT")).unwrap();
    assert!(db.begin_checkpoint(u64::MAX).unwrap().build().is_err());
    assert_eq!(fs::read(d.join("CURRENT")).unwrap(), before);
    db.apply(b"by").unwrap();
}

#[test]
fn six_spec_recovery_cases() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path().join("store");
    let limited = || {
        Config::new(
            Origin {
                chain_id: b"T".to_vec(),
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
            },
            Limits {
                record: 1024,
                stage: 1 << 20,
                resident: 1 << 30,
                leases: 2,
                disk_reserve: 0,
            },
            &(0..32).collect::<Vec<_>>(),
        )
        .unwrap()
    };
    drop(make(&d, limited()));
    let open = || Engine::open(&d, limited(), tape, None);
    let record = include_bytes!("fixtures/height-one.wal");
    fs::write(wal(&d), &record[..376]).unwrap();
    assert_eq!(open().unwrap().view().unwrap().height(), 0);
    assert_eq!(fs::metadata(wal(&d)).unwrap().len(), 0);
    let mut wrong = record[..376].to_vec();
    wrong[..8].copy_from_slice(&378u64.to_be_bytes());
    let mut magic = record[..9].to_vec();
    magic[8] ^= 1;
    for defect in [
        wrong,
        magic,
        0u64.to_be_bytes().to_vec(),
        219u64.to_be_bytes().to_vec(),
        1025u64.to_be_bytes().to_vec(),
    ] {
        fs::write(wal(&d), &defect).unwrap();
        assert!(open().is_err());
        assert_eq!(fs::read(wal(&d)).unwrap(), defect);
    }
    fs::write(wal(&d), record).unwrap();
    let mut db = open().unwrap();
    assert_eq!(db.submit(1, [17; 48], b"X").unwrap(), (1, [17; 48]));
    assert_eq!(fs::read(wal(&d)).unwrap(), record);
    drop(db);
    let two = d.join("wal/0000000000000002");
    let three = d.join("wal/0000000000000003");
    fs::write(&three, []).unwrap();
    assert!(open().is_err());
    fs::rename(&three, &two).unwrap();
    let mut db = open().unwrap();
    let pin = db.view().unwrap();
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(cut).unwrap();
    drop(db);
    assert!(wal(&d).exists());
    assert!(two.exists());
    let mut db = open().unwrap();
    assert_eq!(db.view().unwrap().height(), 1);
    db.apply(b"bx").unwrap();
    assert!(fs::metadata(two).unwrap().len() > 0);
    drop(pin);
    db.collect().unwrap();
    assert!(!wal(&d).exists());
}

#[test]
fn prior_fields_options_and_partial_evidence_framing() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("d");
    drop(make(&d, config()));
    let rec = include_bytes!("fixtures/height-one.wal");
    for (at, byte) in [
        (20, 99),
        (30, 1),
        (118, 1),
        (126, 123),
        (174, 9),
        (223, 0),
        (272, 255),
        (273, 255),
    ] {
        let mut tail = rec[..=at].to_vec();
        tail[at] = byte;
        fs::write(wal(&d), &tail).unwrap();
        assert!(Engine::open(&d, config(), tape, None).is_err(), "{at}");
        assert_eq!(fs::read(wal(&d)).unwrap(), tail);
    }
}

#[test]
fn old_pack_requires_verified_rebuild_in_fresh_directory() {
    let t = tempfile::tempdir().unwrap();
    let old = t.path().join("old");
    fs::create_dir(&old).unwrap();
    let d = t.path().join("source");
    let mut db = make(&d, config());
    for (pointer, archive) in [
        ("GENESIS", b"".as_slice()),
        ("CURRENT", b"\0\0\0\x01X".as_slice()),
    ] {
        if pointer == "CURRENT" {
            db.apply(b"X").unwrap();
            let job = db.begin_checkpoint(0).unwrap().build().unwrap();
            db.finish_checkpoint(job).unwrap();
        }
        let from = d
            .join("gen")
            .join(hex::encode(fs::read(d.join(pointer)).unwrap()));
        let mut m = fs::read(from.join("manifest")).unwrap()[..258].to_vec();
        m[..6].copy_from_slice(b"PFCHK2");
        m.extend((archive.len() as u64).to_be_bytes());
        m.extend(Sha256::digest(archive));
        let sum = Sha256::digest(&m);
        let pack = old.join(hex::encode(sum));
        fs::create_dir(&pack).unwrap();
        fs::write(pack.join("manifest"), m).unwrap();
        fs::copy(from.join("rows"), pack.join("rows")).unwrap();
        fs::write(pack.join("archive"), archive).unwrap();
        fs::write(old.join(pointer), sum).unwrap();
    }
    db.apply(b"bx").unwrap();
    let expected = db.view().unwrap().root();
    fs::copy(
        d.join("wal/0000000000000002"),
        old.join("segment-00000000000000000002"),
    )
    .unwrap();
    assert!(Engine::open(&old, config(), tape, None).is_err());
    let new = t.path().join("new");
    let db = Engine::rebuild_pfchk2(&old, &new, config(), tape, None).unwrap();
    assert_eq!(db.view().unwrap().root(), expected);
    let pack = old.join(hex::encode(fs::read(old.join("CURRENT")).unwrap()));
    fs::write(pack.join("archive"), b"\0\0\0\x01Y").unwrap();
    let rejected = t.path().join("reject");
    assert!(Engine::rebuild_pfchk2(&old, &rejected, config(), tape, None).is_err());
    assert!(!rejected.exists());
}
#[test]
fn anchor_binds_all_fields_and_scrub_reads_the_history() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("s");
    let mut db = make(&d, config());
    db.apply(b"X").unwrap();
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(cut).unwrap();
    db.scrub_archive().unwrap();
    drop(db);
    let anchor = Anchor {
        chain_id: b"T".to_vec(),
        genesis_digest: [0; 48],
        height: 1,
        tip_id: [17; 48],
        manifest: fs::read(d.join("CURRENT")).unwrap().try_into().unwrap(),
    };
    fs::remove_file(d.join("archive/0000000000000001")).unwrap();
    let open = |a| Engine::open(&d, config().with_anchor(a), tape, None);
    let mut anchored = open(anchor.clone()).unwrap();
    assert_eq!(anchored.submit(1, [17; 48], b"X").unwrap(), (1, [17; 48]));
    assert!(anchored.scrub_archive().is_err());
    drop(anchored);
    for i in 0..5 {
        let mut wrong = anchor.clone();
        match i {
            0 => wrong.chain_id.push(0),
            1 => wrong.genesis_digest[2] ^= 3,
            2 => wrong.height = 2,
            3 => wrong.tip_id[0] ^= 1,
            _ => wrong.manifest[0] ^= 1,
        }
        assert!(open(wrong).is_err());
    }
    let w = Arc::new(Remote(t.path().join("w")));
    fs::write(&w.0, [0; 56]).unwrap();
    assert!(Engine::open(&d, config().with_anchor(anchor.clone()), tape, Some(w)).is_err());
    let path = d
        .join("gen")
        .join(hex::encode(anchor.manifest))
        .join("rows");
    fs::write(path, []).unwrap();
    assert!(open(anchor).is_err());
}
#[test]
fn orphan_archive_reuse_and_single_cut() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("s");
    let mut db = make(&d, config());
    assert!(db.begin_checkpoint(0).is_err());
    db.apply(b"X").unwrap();
    let first = db.begin_checkpoint(0).unwrap();
    assert!(db.begin_checkpoint(0).is_err());
    let stale = first.build().unwrap();
    let old = fs::read(d.join("CURRENT")).unwrap();
    drop(stale);
    let a = d.join("archive/0000000000000001");
    let bytes = fs::read(&a).unwrap();
    fs::write(&a, b"\0\0\0\x01Y").unwrap();
    assert!(db.begin_checkpoint(0).unwrap().build().is_err());
    assert_eq!(fs::read(d.join("CURRENT")).unwrap(), old);
    fs::write(&a, bytes).unwrap();
    let rebuilt = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(rebuilt).unwrap();
    assert!(db.begin_checkpoint(0).is_err());
}
