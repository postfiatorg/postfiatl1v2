//! Exclusive component clocks and the logical mutations from the measured redb path.
use std::{
    cell::{Cell, RefCell},
    io::Write,
    path::Path,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

thread_local! {
    static READ_IO: Cell<(u64,u64)> = const { Cell::new((0,0)) };
    static ON: Cell<bool> = const { Cell::new(false) };
    static NS: Cell<[u64; 4]> = const { Cell::new([0; 4]) };
    static OPS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static READS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static UNDO: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub const READ: usize = 0;
pub const VALUE_GET: usize = 3;
pub const HASH: usize = 1;
pub const WRITE: usize = 2;

pub fn timed<T>(bucket: usize, f: impl FnOnce() -> T) -> T {
    if !ON.get() {
        return f();
    }
    let start = Instant::now();
    let out = f();
    NS.set({
        let mut ns = NS.get();
        ns[bucket] += start.elapsed().as_nanos() as u64;
        ns
    });
    out
}

pub fn frame(out: &mut Vec<u8>, table: u8, key: &[u8], value: Option<&[u8]>) {
    out.push(table);
    out.extend_from_slice(&(key.len() as u32).to_le_bytes());
    out.extend_from_slice(&value.map_or(u32::MAX, |v| v.len() as u32).to_le_bytes());
    out.extend_from_slice(key);
    if let Some(value) = value {
        out.extend_from_slice(value);
    }
}

pub fn record(table: u8, key: &[u8], value: Option<&[u8]>, old: Option<&[u8]>) {
    if ON.get() {
        OPS.with_borrow_mut(|v| frame(v, table, key, value));
        UNDO.with_borrow_mut(|v| frame(v, table, key, old));
    }
}

/// Length and two samples confirm the read trace without hashing a second time.
pub fn signature(row: &[u8]) -> [u8; 20] {
    let mut sig = [0; 20];
    sig[..4].copy_from_slice(&(row.len() as u32).to_le_bytes());
    let n = row.len().min(8);
    sig[4..4 + n].copy_from_slice(&row[..n]);
    sig[12..12 + n].copy_from_slice(&row[row.len() - n..]);
    sig
}
pub fn lookup(table: u8, key: &[u8], row: Option<&[u8]>) {
    if ON.get() {
        let sig = row.map(signature);
        READS.with_borrow_mut(|v| frame(v, table, key, sig.as_ref().map(|s| s.as_slice())));
    }
}
pub fn epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}
pub fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .unwrap()
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(",")
}
pub fn written() -> u64 {
    let io = std::fs::read_to_string("/proc/self/io").unwrap();
    io.lines()
        .find_map(|s| s.strip_prefix("write_bytes: "))
        .unwrap()
        .parse()
        .unwrap()
}
fn read_io() -> (u64, u64) {
    let text = std::fs::read_to_string("/proc/self/io").unwrap();
    let get = |prefix: &str| {
        text.lines()
            .find_map(|s| s.strip_prefix(prefix))
            .unwrap()
            .parse()
            .unwrap()
    };
    (get("read_bytes: "), get("syscr: "))
}
pub fn start() {
    READ_IO.set(read_io());
    WRITES.with_borrow_mut(|v| v.clear());
    READ_TIMES.set([0; 2]);
    IN_COMMIT.set(false);
    NS.set([0; 4]);
    READS.with_borrow_mut(|v| v.clear());
    OPS.with_borrow_mut(|v| v.clear());
    UNDO.with_borrow_mut(|v| v.clear());
    ON.set(true);
}
pub fn finish(
    dir: &Path,
    block: u64,
    begin: f64,
    end: f64,
    bytes: u64,
    total_ms: f64,
    commit_ms: f64,
) -> std::io::Result<()> {
    ON.set(false);
    io_row(block);
    let [read, hash, write, value_get] = NS.get().map(|v| v as f64 / 1e6);
    let size = OPS.with_borrow(|v| v.len());
    let (a, b) = READ_IO.get();
    let (x, y) = read_io();
    let read_bytes = x - a;
    let read_syscalls = y - b;
    eprintln!("PROFILE\t{block}\t{begin:.6}\t{end:.6}\t{}\t{read:.3}\t{value_get:.3}\t{hash:.3}\t{write:.3}\t{commit_ms:.3}\t{total_ms:.3}\t{bytes}\t{size}\t{read_bytes}\t{read_syscalls}",load());
    for (name, data) in [("ops", &OPS), ("undo", &UNDO), ("reads", &READS)] {
        let mut f = std::fs::File::create(dir.join(format!("{name}-{block:03}.bin")))?;
        data.with_borrow(|v| f.write_all(v))?;
    }
    Ok(())
}

/// Same redb FileBackend and locks as Builder::create. Keep offset spans in RAM and
/// merge them after timing, so page counts do not change the write pattern.
#[derive(Debug)]
pub struct FileIo(redb::backends::FileBackend);
impl FileIo {
    pub fn open(path: &Path) -> crate::Result<Self> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        Ok(Self(redb::backends::FileBackend::new(f)?))
    }
}
thread_local! {
    static IN_COMMIT: Cell<bool> = const {Cell::new(false)};
    static READ_TIMES: Cell<[u64;2]> = const {Cell::new([0;2])};
    static WRITES: RefCell<Vec<(u64,usize,bool,u64)>> = const {RefCell::new(Vec::new())};
}
pub fn in_commit(flag: bool) {
    IN_COMMIT.set(flag);
}
impl redb::StorageBackend for FileIo {
    fn len(&self) -> std::io::Result<u64> {
        self.0.len()
    }
    fn set_len(&self, len: u64) -> std::io::Result<()> {
        self.0.set_len(len)
    }
    fn sync_data(&self) -> std::io::Result<()> {
        self.0.sync_data()
    }
    fn close(&self) -> std::io::Result<()> {
        self.0.close()
    }
    fn read(&self, offset: u64, bytes: &mut [u8]) -> std::io::Result<()> {
        if !ON.get() {
            return self.0.read(offset, bytes);
        }
        let t = Instant::now();
        let result = self.0.read(offset, bytes);
        let mut times = READ_TIMES.get();
        times[usize::from(IN_COMMIT.get())] += t.elapsed().as_nanos() as u64;
        READ_TIMES.set(times);
        result
    }
    fn write(&self, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
        if !ON.get() {
            return self.0.write(offset, bytes);
        }
        let t = Instant::now();
        let result = self.0.write(offset, bytes);
        let ns = t.elapsed().as_nanos() as u64;
        WRITES.with_borrow_mut(|v| v.push((offset, bytes.len(), IN_COMMIT.get(), ns)));
        result
    }
}
fn io_row(block: u64) {
    let mut bytes = 0;
    let mut in_commit_ns = 0;
    let mut pages = Vec::new();
    let mut requests = 0;
    WRITES.with_borrow(|spans| {
        for &(offset, len, commit, ns) in spans {
            bytes += len;
            requests += 1;
            if commit {
                in_commit_ns += ns;
            }
            pages.extend(offset / 4096..(offset + len as u64).div_ceil(4096));
        }
    });
    pages.sort_unstable();
    pages.dedup();
    let [read_before, read_in] = READ_TIMES.get().map(|t| t as f64 / 1e6);
    eprintln!(
        "IO\t{block}\t{}\t{requests}\t{bytes}\t{}\t{:.3}\t{read_before:.3}\t{read_in:.3}",
        load(),
        pages.len(),
        in_commit_ns as f64 / 1e6
    );
}
