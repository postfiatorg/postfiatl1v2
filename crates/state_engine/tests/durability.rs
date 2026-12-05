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
    drop(db);
    // Retained segments and the original immutable archive can still replay the published tip.
    fs::write(d.join("CURRENT"), original).unwrap();
    let recovered = Engine::open(&d, config(), roster, None).unwrap();
    assert_eq!(recovered.view().unwrap().height(), 2);
    drop(recovered);
    fs::write(d.join("CURRENT"), installed).unwrap();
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
