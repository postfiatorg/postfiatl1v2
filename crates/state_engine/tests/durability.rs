//! Filesystem fault model and process exits. Physical power interruption is a separate qualification.
use postfiat_state_engine::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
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
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn background_checkpoint() {
    const CHILD: &str = "POSTFIAT_TEST_CHECKPOINT_RESIDENT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "background_checkpoint", "--nocapture"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    fn resident_kib() -> usize {
        let status = fs::read_to_string("/proc/self/status").unwrap();
        let row = status
            .lines()
            .find_map(|s| s.strip_prefix("VmRSS:"))
            .unwrap();
        row.split_whitespace().next().unwrap().parse().unwrap()
    }

    let dir = tempfile::tempdir().unwrap();
    let mut db = make(&dir.path().join("store"), config());
    db.apply(b"X").unwrap();
    let built = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(built).unwrap();
    let before = resident_kib();
    let mut freed = Vec::with_capacity(2048);
    let mut retained = Vec::with_capacity(2048);
    for _ in 0..2048 {
        freed.push(vec![0x7e_u8; 32 * 1024]);
        retained.push(vec![0x45_u8; 64]);
    }
    std::hint::black_box(&freed);
    drop(freed);
    db.take_index_retirement()().unwrap();
    let after = resident_kib();
    std::hint::black_box(retained);
    eprintln!("background checkpoint: {before} -> {after} KiB");
    assert!(
        after <= before + 16 * 1024,
        "background checkpoint: {before} -> {after} KiB"
    );
}

fn write_ack(path: &Path, tip: Tip) -> Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(&tip.0.to_be_bytes())?;
    f.write_all(&tip.1)?;
    f.sync_all()
}
fn crash_origin() -> Config {
    let rows = [(b"seed-row".to_vec(), vec![0])].into_iter().collect();
    Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(b"T", &[0; 48], 1, &independent(&rows)).unwrap(),
        },
        Limits {
            record: 1024 * 1024,
            stage: 8 << 20,
            resident: 1 << 30,
            leases: 16,
            disk_reserve: 0,
        },
        &(0..32).collect::<Vec<_>>(),
    )
    .unwrap()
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
    let uncertain = Arc::new(AtomicBool::new(false));
    let fault = uncertain.clone();
    let events = Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
    let trace = events.clone();
    let c = crash_origin().with_io_hook(move |name| {
        trace.lock().unwrap().insert(name);
        if n.fetch_add(1, Ordering::Relaxed) + 1 == step {
            std::process::exit(88)
        }
        if name == "journal sync" && fault.swap(false, Ordering::Relaxed) {
            return Err(std::io::Error::other("uncertain sync response"));
        }
        Ok(())
    });
    let ack = PathBuf::from(std::env::var_os("STATE_ENGINE_ACK").unwrap());
    let w = Arc::new(Remote(ack.with_extension("w")));
    let mut db = Engine::create(
        &d,
        c.clone(),
        [(b"seed-row".to_vec(), vec![0])].into_iter(),
        roster,
        Some(w.clone()),
    )
    .unwrap();
    for e in [b"ABx", b"BAy"] {
        write_ack(&ack, db.apply(e).unwrap()).unwrap();
        let cut = db.begin_checkpoint(0).unwrap();
        let mut built = cut.build().unwrap();
        if e == b"ABx" {
            drop(built);
            built = db.begin_checkpoint(0).unwrap().build().unwrap();
        }
        db.finish_checkpoint(built).unwrap();
        db.collect().unwrap();
    }
    uncertain.store(true, Ordering::Relaxed);
    assert!(db.apply(b"AAz").is_err());
    drop(db);
    // A complete unacknowledged third record and a partial fourth record.
    let mut last = OpenOptions::new()
        .append(true)
        .open(d.join("wal/0000000000000003"))
        .unwrap();
    last.write_all(&[0]).unwrap();
    last.sync_all().unwrap();
    drop(last);
    drop(Engine::open(&d, c, roster, Some(w)).unwrap());
    for name in [
        "ancestry spool write",
        "archive replay scratch write",
        "reused archive sync",
        "orphan comparison temp unlink",
        "reused successor sync",
        "recovery witness advance",
        "tail truncate",
        "truncate sync",
    ] {
        assert!(events.lock().unwrap().contains(name), "{name}");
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
            eprintln!("Store crash boundaries exercised: {total}");
            assert!(total < 512);
        } else {
            assert_eq!(status.status.code(), Some(88))
        }
        let acknowledgments = fs::read(&ack).unwrap_or_default();
        if !d.exists() {
            assert!(acknowledgments.is_empty());
            continue;
        }
        let db = Engine::open(&d, crash_origin(), roster, Some(w)).unwrap();
        for parent in [&d, &d.join("gen")] {
            assert!(
                fs::read_dir(parent).unwrap().all(|e| !e
                    .unwrap()
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b".tmp")),
                "leaked temporary at kill {step}"
            );
        }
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
            3 => Some(vec![b'z']),
            _ => panic!("bad height"),
        };
        assert_eq!(view.get(b"row").unwrap(), expected);
        let mut rows = Rows::from([(b"seed-row".to_vec(), vec![0])]);
        let mut id = [0; 48];
        for e in [b"ABx", b"BAy", b"AAz"]
            .into_iter()
            .take(view.height() as usize)
        {
            rows.insert(b"row".to_vec(), vec![e[2]]);
            rows.insert(b"roster".to_vec(), vec![e[1]]);
            id = hash(7, &[&id, e]);
        }
        assert_eq!(view.id(), id);
        assert_eq!(view.rows(), rows.len() as u64);
        assert_eq!(view.root(), independent(&rows));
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
    // collect skips a segment while another file description still holds the
    // reader lock. A concurrently spawned test child can inherit it until exec.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        db.collect().unwrap();
        if !wal(&d).exists() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "unpinned WAL was not collected"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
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

fn legacy_fixture(tmp: &Path) -> (PathBuf, Hash) {
    let old = tmp.join("old");
    fs::create_dir(&old).unwrap();
    let d = tmp.join("source");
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
    (old, expected)
}
#[test]
fn old_pack_requires_verified_rebuild_in_fresh_directory() {
    let t = tempfile::tempdir().unwrap();
    let (old, expected) = legacy_fixture(t.path());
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

#[test]
fn quotas_hold_across_readers_reopen_and_a_concurrent_cut() {
    fn cfg(resident: usize, disk_reserve: u64) -> Config {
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
                resident,
                leases: 1,
                disk_reserve,
            },
            &(0..32).collect::<Vec<_>>(),
        )
        .unwrap()
    }
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("s");
    let mut db = make(&d, cfg(1 << 30, 0));
    let view = db.view().unwrap();
    assert!(db.view().is_err());
    db.submit(1, [17; 48], b"X").unwrap();
    let job = db.begin_checkpoint(0).unwrap();
    drop(db);
    assert!(Engine::open(&d, cfg(1 << 20, 0), tape, None).is_err());
    let mut reopened = Engine::open(&d, cfg(1 << 30, u64::MAX), tape, None).unwrap();
    assert!(reopened.view().is_err());
    drop(view);
    assert!(reopened.view().is_ok());
    assert!(reopened.begin_checkpoint(0).is_err());
    drop(job);
    assert!(reopened
        .submit(2, hash(7, &[&[17; 48], b"by"]), b"by")
        .is_err());
    assert_eq!(reopened.view().unwrap().height(), 1);
}

#[test]
fn retry_and_rejection_do_no_second_execution_or_journal_io() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("s");
    let calls = Arc::new(AtomicUsize::new(0));
    let ops = Arc::new(AtomicUsize::new(0));
    let ci = calls.clone();
    let io = ops.clone();
    let cfg = config().with_io_hook(move |_| {
        io.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let verify = move |p: &View, e: &[u8]| {
        ci.fetch_add(1, Ordering::Relaxed);
        tape(p, e)
    };
    let mut db = Engine::create(&d, cfg, std::iter::empty(), verify, None).unwrap();
    assert!(db.submit(0, [0; 48], b"").is_err());
    assert!(db.submit(2, [17; 48], b"X").is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    db.submit(1, [17; 48], b"X").unwrap();
    let before = ops.load(Ordering::Relaxed);
    assert!(db.submit(1, [17; 48], b"other").is_err());
    assert_eq!(db.submit(1, [17; 48], b"X").unwrap(), (1, [17; 48]));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(ops.load(Ordering::Relaxed), before);
}

#[test]
fn witnessed_corrupt_final_requires_bound_external_reconciliation() {
    struct Repair(Remote, bool);
    impl Witness for Repair {
        fn current(&self) -> Result<Tip> {
            self.0.current()
        }
        fn advance(&self, p: Tip, c: Tip) -> Result<()> {
            self.0.advance(p, c)
        }
        fn confirm_damaged_append(&self, d: &DamagedAppend) -> Result<bool> {
            Ok(self.1
                && d.verified_tip == (1, [17; 48])
                && d.offset == 377
                && d.length == 8
                && d.segment_first == 1
                && d.sha256[..] == Sha256::digest([0; 8])[..])
        }
    }
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("s");
    let witness = t.path().join("w");
    fs::write(&witness, [0; 56]).unwrap();
    let w = Arc::new(Repair(Remote(witness.clone()), false));
    let mut db = Engine::create(&d, config(), std::iter::empty(), tape, Some(w.clone())).unwrap();
    db.submit(1, [17; 48], b"X").unwrap();
    drop(db);
    OpenOptions::new()
        .append(true)
        .open(wal(&d))
        .unwrap()
        .write_all(&[0; 8])
        .unwrap();
    assert!(Engine::open(&d, config(), tape, Some(w)).is_err());
    let w = Arc::new(Repair(Remote(witness.clone()), true));
    let mut db = Engine::open(&d, config(), tape, Some(w)).unwrap();
    let pinned = db.view().unwrap();
    assert_eq!(fs::metadata(wal(&d)).unwrap().len(), 377);
    fs::remove_file(witness).unwrap();
    assert!(db.submit(1, [17; 48], b"X").is_err());
    assert!(pinned.get(b"a").is_err());
}

#[test]
fn due_cut_preserves_present_empty_evidence_and_empty_key() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("s");
    let verify = |p: &View, e: &[u8]| {
        if !e.is_empty() {
            return Err(std::io::Error::other("expected empty tape"));
        }
        let root = independent(&Rows::from([(vec![], vec![])]));
        Ok(Block {
            height: 1,
            parent: p.id(),
            id: [9; 48],
            version: 1,
            prior: p.checkpoint(),
            due: true,
            signed_root: Some(wrap(b"T", &[0; 48], 1, &root)?),
            changes: vec![Change::Put(vec![], vec![])],
            receipts: vec![],
        })
    };
    let mut db = Engine::create(&d, config(), std::iter::empty(), verify, None).unwrap();
    db.submit(1, [9; 48], &[]).unwrap();
    let job = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(job).unwrap();
    drop(db);
    let gen = d
        .join("gen")
        .join(hex::encode(fs::read(d.join("CURRENT")).unwrap()));
    assert!(fs::read(gen.join("manifest"))
        .unwrap()
        .ends_with(&[1, 0, 0, 0, 0]));
    let mut db = Engine::open(&d, config(), verify, None).unwrap();
    assert_eq!(db.submit(1, [9; 48], &[]).unwrap(), (1, [9; 48]));
    assert_eq!(db.view().unwrap().get(&[]).unwrap(), Some(vec![]));
}

#[test]
fn migration_crash_child() {
    let Some(source) = std::env::var_os("PFCHK2_SOURCE") else {
        return;
    };
    let destination = PathBuf::from(std::env::var_os("PFCHK2_DEST").unwrap());
    let stop = std::env::var("PFCHK2_STOP")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let ctr = count.clone();
    let c = config().with_io_hook(move |_| {
        if ctr.fetch_add(1, Ordering::Relaxed) + 1 == stop {
            std::process::exit(88);
        }
        Ok(())
    });
    Engine::rebuild_pfchk2(Path::new(&source), &destination, c, tape, None).unwrap();
    fs::write(
        destination.parent().unwrap().join("steps"),
        count.load(Ordering::Relaxed).to_string(),
    )
    .unwrap();
}
#[test]
fn migration_interruptions_preserve_the_source_and_only_publish_a_verified_destination() {
    let t = tempfile::tempdir().unwrap();
    let (old, root) = legacy_fixture(t.path());
    let exe = std::env::current_exe().unwrap();
    let mut total = usize::MAX;
    for stop in 0..512 {
        if stop > total {
            break;
        }
        let trial = tempfile::tempdir_in(t.path()).unwrap();
        let dest = trial.path().join("db");
        let result = std::process::Command::new(&exe)
            .args(["--exact", "migration_crash_child"])
            .env("PFCHK2_SOURCE", &old)
            .env("PFCHK2_DEST", &dest)
            .env("PFCHK2_STOP", stop.to_string())
            .env("RAYON_NUM_THREADS", "2")
            .output()
            .unwrap();
        if stop == 0 {
            assert!(result.status.success(), "{result:?}");
            total = fs::read_to_string(trial.path().join("steps"))
                .unwrap()
                .parse()
                .unwrap();
            eprintln!("Migration crash boundaries exercised: {total}");
            assert!(total < 512);
        } else {
            assert_eq!(result.status.code(), Some(88), "{result:?}");
        }
        if dest.exists() {
            let view = Engine::open(&dest, config(), tape, None)
                .unwrap()
                .view()
                .unwrap();
            assert_eq!(view.height(), 2);
            assert_eq!(view.root(), root);
        }
    }
    let rebuilt =
        Engine::rebuild_pfchk2(&old, &t.path().join("after"), config(), tape, None).unwrap();
    assert_eq!(rebuilt.view().unwrap().root(), root);
}

#[test]
fn durable_tip_reads_the_published_record_after_reopen_and_at_a_cut() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("store");
    let mut db = make(&dir, config());
    db.apply(b"X")?;
    drop(db);
    let mut db = Engine::open(&dir, config(), tape, None)?;
    let check = |db: &Engine| -> Result<()> {
        let (height, id, wrapped) = db.verify_durable_tip()?;
        assert_eq!((height, id, wrapped), (1, [17; 48], db.view()?.wrapped()));
        Ok(())
    };
    check(&db)?;
    let bytes = fs::read(wal(&dir))?;
    let mut wrong = bytes.clone();
    wrong[12] ^= 1;
    fs::write(wal(&dir), &wrong)?;
    assert!(db.verify_durable_tip().is_err());
    fs::write(wal(&dir), bytes)?;
    let job = db.begin_checkpoint(0)?;
    check(&db)?;
    db.finish_checkpoint(job.build()?)?;
    db.collect()?;
    check(&db)?;
    let pointer = fs::read(dir.join("CURRENT"))?;
    fs::write(dir.join("CURRENT"), fs::read(dir.join("GENESIS"))?)?;
    assert!(db.verify_durable_tip().is_err());
    fs::write(dir.join("CURRENT"), &pointer)?;
    let manifest = dir.join("gen").join(hex::encode(pointer)).join("manifest");
    let mut bytes = fs::read(&manifest)?;
    bytes[6] ^= 1;
    fs::write(manifest, bytes)?;
    assert!(db.verify_durable_tip().is_err());
    Ok(())
}

#[test]
fn exported_installed_cut_restores_with_independent_identity_and_skips_suffix() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("source");
    let backup = tmp.path().join("backup");
    let dest = tmp.path().join("restored");
    let mut db = make(&src, config());
    let tip = db.apply(b"X")?;
    let cut = db.begin_checkpoint(0)?.build()?;
    db.finish_checkpoint(cut)?;
    db.apply(b"by")?;
    db.collect()?;
    let identity = db.export_checkpoint(&backup)?;
    assert_eq!((identity.height, identity.tip_id), tip);
    assert!(db.export_checkpoint(&backup).is_err());
    let mut wrong = identity.clone();
    wrong.tip_id[0] ^= 1;
    assert!(Engine::import_checkpoint(&backup, &dest, &wrong, config(), tape, None).is_err());
    assert!(!dest.exists());
    let mut restored = Engine::import_checkpoint(&backup, &dest, &identity, config(), tape, None)?;
    assert_eq!(restored.view()?.get(b"a")?, Some(vec![]));
    restored.apply(b"by")?;
    assert_eq!(restored.verify_durable_tip()?, db.verify_durable_tip()?);
    let damaged = tmp.path().join("damaged");
    fs::write(backup.join("archive/0000000000000001"), b"")?;
    assert!(Engine::import_checkpoint(&backup, &damaged, &identity, config(), tape, None).is_err());
    assert!(!damaged.exists());
    Ok(())
}

#[test]
fn unsigned_root_preview_uses_the_pinned_parent_without_publishing() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("s");
    let mut db = make(&dir, config());
    let origin = db.verify_durable_tip()?;
    let root = db.preview_wrapped_root(1, vec![Change::Put(b"a".to_vec(), vec![])])?;
    assert_eq!(fs::metadata(wal(&dir))?.len(), 0);
    assert_eq!(db.verify_durable_tip()?, origin);
    db.apply(b"X")?;
    let head = db.verify_durable_tip()?;
    assert_eq!(head.2, root);
    assert_eq!(
        db.preview_wrapped_root(1, vec![Change::Delete(b"a".to_vec())])?,
        origin.2
    );
    assert_eq!(db.verify_durable_tip()?, head);
    Ok(())
}
