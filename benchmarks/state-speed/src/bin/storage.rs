//! Replay exactly the redb mutations against a logical dump of the same pre-block state.
use postfiat_state_tree_prototype::{perf, Result};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Clone)]
struct Op {
    key: Vec<u8>,
    value: Option<Vec<u8>>,
}
type State = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

fn next(input: &mut impl BufRead) -> io::Result<Option<Op>> {
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut header = [0; 9];
    input.read_exact(&mut header)?;
    let kl = u32::from_le_bytes(header[1..5].try_into().unwrap()) as usize;
    let vl = u32::from_le_bytes(header[5..9].try_into().unwrap());
    assert!(kl < 1024 && (vl == u32::MAX || vl < 65536) && header[0] < 4);
    let mut key = vec![0; kl + 1];
    key[0] = header[0];
    input.read_exact(&mut key[1..])?;
    let value = if vl == u32::MAX {
        None
    } else {
        let mut v = vec![0; vl as usize];
        input.read_exact(&mut v)?;
        Some(v)
    };
    Ok(Some(Op { key, value }))
}
fn files(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut result: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
        .collect();
    result.sort();
    assert!(!result.is_empty());
    result
}
fn visit(path: &Path, mut apply: impl FnMut(Op) -> Result<()>) -> Result<()> {
    let mut input = BufReader::with_capacity(1 << 20, File::open(path)?);
    while let Some(op) = next(&mut input)? {
        apply(op)?;
    }
    Ok(())
}
fn emit(out: &mut impl Write, table: u8, key: &[u8], value: &[u8]) -> io::Result<()> {
    out.write_all(&[table])?;
    out.write_all(&(key.len() as u32).to_le_bytes())?;
    out.write_all(&(value.len() as u32).to_le_bytes())?;
    out.write_all(key)?;
    out.write_all(value)
}
fn dump(dir: &Path, image: &Path) -> Result<()> {
    let mut undo = State::new();
    for p in files(dir, "undo-") {
        visit(&p, |op| {
            undo.entry(op.key).or_insert(op.value);
            Ok(())
        })?;
    }
    let db = Database::open(image)?;
    let rx = db.begin_read()?;
    let mut out = BufWriter::with_capacity(4 << 20, io::stdout().lock());
    let mut counts = [0u64; 4];
    let mut before = undo.into_iter().peekable();
    for (id, name) in ["state_v0", "tree_nodes_v0", "tree_stale_v0", "meta_v0"]
        .into_iter()
        .enumerate()
    {
        let id = id as u8;
        let tab = rx.open_table(TableDefinition::<&[u8], &[u8]>::new(name))?;
        for item in tab.iter()? {
            let (k, v) = item?;
            let k = k.value();
            while before
                .peek()
                .is_some_and(|(key, _)| key[0] == id && &key[1..] < k)
            {
                let (key, old) = before.next().unwrap();
                if let Some(old) = old {
                    emit(&mut out, id, &key[1..], &old)?;
                    counts[id as usize] += 1;
                }
            }
            if before
                .peek()
                .is_some_and(|(key, _)| key[0] == id && &key[1..] == k)
            {
                let (_, old) = before.next().unwrap();
                if let Some(old) = old {
                    emit(&mut out, id, k, &old)?;
                    counts[id as usize] += 1;
                }
            } else {
                emit(&mut out, id, k, v.value())?;
                counts[id as usize] += 1;
            }
        }
        while before.peek().is_some_and(|(key, _)| key[0] == id) {
            let (key, old) = before.next().unwrap();
            if let Some(old) = old {
                emit(&mut out, id, &key[1..], &old)?;
                counts[id as usize] += 1;
            }
        }
    }
    assert!(before.next().is_none());
    out.flush()?;
    eprintln!("baseline rows {counts:?}");
    Ok(())
}
fn evict_fixture(path: &Path) -> Result<()> {
    use std::os::fd::AsRawFd;
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            evict_fixture(&entry?.path())?;
        }
    } else if path.is_file() {
        let file = File::open(path)?;
        let rc = unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc).into());
        }
    }
    Ok(())
}
fn physical_reads() -> u64 {
    fs::read_to_string("/proc/self/io")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("read_bytes: "))
        .unwrap()
        .parse()
        .unwrap()
}
fn snap() -> (Instant, f64, u64) {
    (Instant::now(), perf::epoch(), perf::written())
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn row(
    engine: &str,
    block: usize,
    start: (Instant, f64, u64),
    build: f64,
    commit: f64,
    n: usize,
    bytes: usize,
    lookup: f64,
    read_bytes: u64,
) {
    let total = ms(start.0);
    let end = perf::epoch();
    if engine != "wal" {
        eprintln!("LOOKUP_IO\t{block}\t{}\t{read_bytes}", perf::load());
    }
    println!("{engine}\t{block}\t{:.6}\t{end:.6}\t{}\t{build:.3}\t{commit:.3}\t{total:.3}\t{n}\t{bytes}\t{}\t{lookup:.3}",start.1,perf::load(),perf::written()-start.2);
}
struct Block {
    raw: Vec<u8>,
    ops: Vec<Op>,
    reads: Vec<Op>,
}
fn sqlite(path: &Path, baseline: &Path, blocks: &[Block], expected: &State) -> Result<()> {
    use rusqlite::{params, Connection, OptionalExtension};
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA page_size=16384; PRAGMA cache_size=-1048576; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
        CREATE TABLE kv(k BLOB PRIMARY KEY,v BLOB NOT NULL) WITHOUT ROWID;")?;
    {
        let tx = db.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT INTO kv VALUES (?,?)")?;
            visit(baseline, |op| {
                stmt.execute(params![op.key, op.value.unwrap()])?;
                Ok(())
            })?;
        }
        tx.commit()?;
    }
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;",
    )?;
    db.close().map_err(|(_, e)| e)?;
    File::open(path)?.sync_all()?;
    evict_fixture(path)?;
    let mut db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA cache_size=-1048576; PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;",
    )?;
    eprintln!(
        "sqlite baseline file_bytes {} load {}",
        fs::metadata(path)?.len(),
        perf::load()
    );
    let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    assert_eq!(mode, "wal");
    // Allocate and sync the WAL header before timing steady-state block barriers.
    db.execute_batch("INSERT INTO kv VALUES (X'FF', X'00'); DELETE FROM kv WHERE k=X'FF';")?;
    for (i, b) in blocks.iter().enumerate() {
        let prior = physical_reads();
        let t = Instant::now();
        {
            let read = db.transaction()?;
            {
                let mut get = read.prepare_cached("SELECT v FROM kv WHERE k=?")?;
                for op in &b.reads {
                    let sig: Option<[u8; 20]> = get
                        .query_row([&op.key], |r| Ok(perf::signature(r.get_ref(0)?.as_blob()?)))
                        .optional()?;
                    assert_eq!(sig.as_ref().map(|s| s.as_slice()), op.value.as_deref());
                }
            }
            read.commit()?;
        }
        let lookup = ms(t);
        let read_bytes = physical_reads() - prior;
        let s = snap();
        let tx = db.transaction()?;
        {
            let mut put = tx.prepare_cached("INSERT OR REPLACE INTO kv VALUES (?,?)")?;
            let mut del = tx.prepare_cached("DELETE FROM kv WHERE k=?")?;
            for op in &b.ops {
                if let Some(v) = &op.value {
                    put.execute(params![op.key, v])?;
                } else {
                    del.execute([&op.key])?;
                }
            }
        }
        let build = ms(s.0);
        let c = Instant::now();
        tx.commit()?;
        row(
            "sqlite",
            i,
            s,
            build,
            ms(c),
            b.ops.len(),
            b.raw.len(),
            lookup,
            read_bytes,
        );
    }
    let t = Instant::now();
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    eprintln!("sqlite checkpoint_ms {:.3} load {}", ms(t), perf::load());
    drop(db);
    let db = Connection::open(path)?;
    let mut get = db.prepare("SELECT v FROM kv WHERE k=?")?;
    for (k, v) in expected {
        let r: Option<Vec<u8>> = get.query_row([k], |r| r.get(0)).optional()?;
        assert_eq!(&r, v);
    }
    Ok(())
}
fn fjall(path: &Path, baseline: &Path, blocks: &[Block], expected: &State) -> Result<()> {
    use fjall::{Database, KeyspaceCreateOptions, PersistMode};
    let open = || {
        Database::builder(path)
            .cache_size(1 << 30)
            .worker_threads(2)
            .open()
    };
    let db = open()?;
    let kv = db.keyspace("kv", || {
        KeyspaceCreateOptions::default().max_memtable_size(512 << 20)
    })?;
    let mut loader = kv.start_ingestion()?;
    visit(baseline, |op| {
        loader.write(op.key, op.value.unwrap())?;
        Ok(())
    })?;
    loader.finish()?;
    eprintln!(
        "fjall baseline engine_bytes {} load {}",
        db.disk_space()?,
        perf::load()
    );
    db.persist(PersistMode::SyncAll)?;
    drop(kv);
    drop(db);
    evict_fixture(path)?;
    let db = open()?;
    let kv = db.keyspace("kv", || {
        KeyspaceCreateOptions::default().max_memtable_size(512 << 20)
    })?;
    for (i, b) in blocks.iter().enumerate() {
        use fjall::Readable;
        let prior = physical_reads();
        let t = Instant::now();
        {
            let read = db.snapshot();
            for op in &b.reads {
                let v = read.get(&kv, &op.key)?;
                let sig = v.as_deref().map(perf::signature);
                assert_eq!(sig.as_ref().map(|s| s.as_slice()), op.value.as_deref());
            }
        }
        let lookup = ms(t);
        let read_bytes = physical_reads() - prior;
        let s = snap();
        let mut batch = db.batch().durability(Some(PersistMode::SyncAll));
        for op in &b.ops {
            if let Some(v) = &op.value {
                batch.insert(&kv, op.key.as_slice(), v.as_slice());
            } else {
                batch.remove(&kv, op.key.as_slice());
            }
        }
        let build = ms(s.0);
        let c = Instant::now();
        batch.commit()?;
        row(
            "fjall",
            i,
            s,
            build,
            ms(c),
            b.ops.len(),
            b.raw.len(),
            lookup,
            read_bytes,
        );
    }
    let t = Instant::now();
    kv.rotate_memtable_and_wait()?;
    eprintln!("fjall rotate_ms {:.3} load {}", ms(t), perf::load());
    drop(kv);
    drop(db);
    let db = open()?;
    let kv = db.keyspace("kv", || {
        KeyspaceCreateOptions::default().max_memtable_size(512 << 20)
    })?;
    for (k, v) in expected {
        assert_eq!(kv.get(k)?.as_deref(), v.as_deref());
    }
    Ok(())
}
fn wal(path: &Path, blocks: &[Block]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.sync_all()?;
    File::open(path.parent().unwrap())?.sync_all()?;
    for (i, b) in blocks.iter().enumerate() {
        let s = snap();
        let mut record = Vec::with_capacity(40 + b.raw.len());
        record.extend_from_slice(&(b.raw.len() as u64).to_le_bytes());
        record.extend_from_slice(&Sha256::digest(&b.raw));
        record.extend_from_slice(&b.raw);
        let build = ms(s.0);
        let c = Instant::now();
        f.write_all(&record)?;
        f.sync_all()?;
        row("wal", i, s, build, ms(c), b.ops.len(), b.raw.len(), 0.0, 0);
    }
    drop(f);
    let mut f = BufReader::new(File::open(path)?);
    for b in blocks {
        let mut len = [0; 8];
        f.read_exact(&mut len)?;
        assert_eq!(u64::from_le_bytes(len) as usize, b.raw.len());
        let mut check = [0; 32];
        f.read_exact(&mut check)?;
        let mut body = vec![0; b.raw.len()];
        f.read_exact(&mut body)?;
        assert_eq!(check, Sha256::digest(&body)[..]);
        assert_eq!(body, b.raw);
    }
    assert!(f.fill_buf()?.is_empty());
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let dir = Path::new(&args[2]);
    if args[1] == "compact-fixture" {
        let mut db = Database::builder().set_cache_size(1 << 30).open(dir)?;
        eprintln!(
            "native fixture compacted {} load {}",
            db.compact()?,
            perf::load()
        );
        return Ok(());
    }
    if args[1] == "dump" {
        return dump(dir, Path::new(&args[3]));
    }
    let mut blocks = Vec::new();
    let mut expected = State::new();
    for path in files(dir, "ops-") {
        let name = path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .replacen("ops-", "reads-", 1);
        let mut reads = Vec::new();
        visit(&dir.join(name), |op| {
            reads.push(op);
            Ok(())
        })?;
        let raw = fs::read(path)?;
        let mut input = raw.as_slice();
        let mut ops = Vec::new();
        while let Some(op) = next(&mut input)? {
            expected.insert(op.key.clone(), op.value.clone());
            ops.push(op);
        }
        blocks.push(Block { raw, ops, reads });
    }
    let path = Path::new(&args[3]);
    match args[1].as_str() {
        "wal" => wal(path, &blocks)?,
        "sqlite" => sqlite(path, Path::new(&args[4]), &blocks, &expected)?,
        "fjall" => fjall(path, Path::new(&args[4]), &blocks, &expected)?,
        _ => panic!("expected wal, sqlite, fjall or dump"),
    }
    eprintln!(
        "verified {} blocks, {} final touched keys",
        blocks.len(),
        expected.len()
    );
    Ok(())
}
