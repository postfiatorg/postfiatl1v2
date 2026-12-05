use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read,
    os::unix::fs::FileExt,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};
type Pos = (u8, u64, usize);
const PAGE: u64 = 4096;
fn io_count(k: &str) -> u64 {
    fs::read_to_string("/proc/self/io")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix(k))
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}
pub(super) fn rss() -> String {
    fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|s| s.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .into()
}
fn resident_kib() -> u64 {
    fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}
fn evict(f: &File) -> Result<()> {
    rustix::fs::fadvise(f, 0, None, rustix::fs::Advice::DontNeed)?;
    Ok(())
}
fn pages((f, pos, len): Pos) -> impl Iterator<Item = (u8, u64)> {
    (pos / PAGE..(pos + len as u64).div_ceil(PAGE)).map(move |i| (f, i))
}
/// Inspect only the selected offsets, without faulting them in.
fn resident(files: &[File; 2], pages: &HashSet<(u8, u64)>) -> Result<usize> {
    use std::os::fd::AsRawFd;
    let mut count = 0;
    for (i, file) in files.iter().enumerate() {
        let len = file.metadata()?.len() as usize;
        if len == 0 {
            continue;
        }
        // SAFETY: read-only private mapping, no dereference. Each queried page belongs to this file.
        unsafe {
            let addr = libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_NONE,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            );
            if addr == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            let result = (|| {
                for &(f, p) in pages {
                    if f as usize == i {
                        if p * PAGE >= len as u64 {
                            return Err(std::io::Error::other("page outside file"));
                        }
                        let mut byte = 0;
                        if libc::mincore(
                            addr.cast::<u8>().add((p * PAGE) as usize).cast(),
                            1,
                            &mut byte,
                        ) != 0
                        {
                            return Err(std::io::Error::last_os_error());
                        }
                        count += usize::from(byte & 1);
                    }
                }
                Ok(())
            })();
            libc::munmap(addr, len);
            result?;
        }
    }
    Ok(count)
}
struct Trace {
    seed: u64,
    limit: u64,
    next: u64,
    positions: Vec<u64>,
    changed: HashMap<u64, Option<Pos>>,
}
impl Trace {
    fn location(&self, id: u64) -> Option<Pos> {
        self.changed.get(&id).copied().unwrap_or_else(|| {
            self.positions
                .get(id as usize)
                .map(|p| (0, *p, 49 + size(id)))
        })
    }
    fn block(&mut self, count: usize, exact: bool, rev: u64) -> Vec<(u8, u64, usize)> {
        let old = self.next;
        let mut seen = HashSet::new();
        let mut locations = HashSet::new();
        let mut ops = Vec::new();
        for j in 0..count {
            let insert = if exact {
                (500..750).contains(&j)
            } else {
                j % 4 == 3
            };
            let op = if exact && j >= 750 { 2 } else { 1 };
            let id = if insert {
                let id = self.next;
                self.next += 1;
                id
            } else {
                loop {
                    let id = if exact {
                        mix(&mut self.seed) % self.limit
                    } else {
                        match j % 4 {
                            0 | 1 => (mix(&mut self.seed) % old.div_ceil(11)) * 11,
                            _ => {
                                let i = mix(&mut self.seed) % old;
                                if i.is_multiple_of(11) {
                                    continue;
                                }
                                i
                            }
                        }
                    };
                    let Some(pos) = self.location(id) else {
                        continue;
                    };
                    if exact && size(id) != if j % 2 == 0 { 2000 } else { 840 } {
                        continue;
                    }
                    if ((exact || count == 10) && pages(pos).count() != 1)
                        || ((exact || count != 1000) && pages(pos).any(|p| locations.contains(&p)))
                    {
                        continue;
                    }
                    if exact
                        && (self.changed.contains_key(&id)
                            || pages(pos).any(|p| locations.contains(&p)))
                    {
                        continue;
                    }
                    if (count != 1000 || exact) && !seen.insert(id) {
                        continue;
                    }
                    locations.extend(pages(pos));
                    break id;
                }
            };
            let n = if exact {
                if j % 2 == 0 {
                    2000
                } else {
                    840
                }
            } else {
                size(id)
            };
            ops.push((op, id, n));
        }
        if exact {
            for j in 0..100 {
                ops.push((3, u64::MAX - rev * 100 - j, 0))
            }
        }
        ops
    }
}
#[cfg(feature = "work-counts")]
pub fn run(dir: &Path, n: u64, mode: &str) -> Result<()> {
    assert_eq!(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }, PAGE as i64);
    let mut pos = Vec::new();
    File::open(dir.join("positions"))?.read_to_end(&mut pos)?;
    let positions = pos
        .chunks_exact(8)
        .map(|x| u64::from_be_bytes(x.try_into().unwrap()))
        .collect();
    drop(pos);
    let folder = dir.join(mode);
    let current = hex::encode(fs::read(folder.join("CURRENT"))?);
    let files = [
        File::open(folder.join("gen").join(current).join("rows"))?,
        File::open(folder.join("wal/0000000000000001"))?,
    ];
    let syncs = Arc::new(AtomicU64::new(0));
    let ctr = syncs.clone();
    let phases = Arc::new(std::sync::Mutex::new(Vec::with_capacity(8)));
    let log = phases.clone();
    let queued = Arc::new(AtomicU64::new(0));
    let backend = queued.clone();
    let read_phase = Arc::new(AtomicU64::new(0));
    let io_phase = read_phase.clone();
    let config = config(n)
        .with_read_threads(32.try_into().unwrap())?
        .with_io_hook(move |s| {
            if matches!(
                s,
                "interpreter finished"
                    | "parent paths checked"
                    | "parent values checked"
                    | "record encoded"
                    | "tree staged"
                    | "journal append"
                    | "journal sync"
            ) {
                log.lock().unwrap().push(Instant::now());
            }
            if s == "queued value reads" {
                backend.fetch_add(1, Ordering::Relaxed);
            }
            if s == "parent paths checked" {
                io_phase.store(io_count("read_bytes:"), Ordering::Relaxed);
            } else if s == "parent values checked" {
                let start = io_phase.load(Ordering::Relaxed);
                io_phase.store(io_count("read_bytes:") - start, Ordering::Relaxed);
            }
            if s == "journal sync" {
                ctr.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        });
    for f in &files {
        evict(f)?
    }
    let startup_reads = io_count("read_bytes:");
    let baseline_rss = resident_kib();
    let start = Instant::now();
    let control = mode == "controls";
    let mut engine = Engine::open(
        &folder,
        config.clone(),
        move |v, e| {
            if control {
                if v.height() == 0 {
                    work::scan_index(v)?
                } else {
                    v.visit(|_, value| {
                        std::hint::black_box(value);
                        Ok(())
                    })?
                }
            }
            execute(v, e)
        },
        None,
    )?;
    eprintln!(
        "startup {n} {mode} {:.3}s peak_kib {} read_bytes {} open_rss_delta_kib {}",
        start.elapsed().as_secs_f64(),
        rss(),
        io_count("read_bytes:") - startup_reads,
        resident_kib().saturating_sub(baseline_rss)
    );
    let mut trace = Trace {
        seed: SEED,
        limit: n,
        next: n,
        positions,
        changed: HashMap::new(),
    };
    let mut groups = vec![("mixed", 1000, 30), ("exact", 1000, 30), ("small", 10, 30)];
    if n == 21000000 || std::env::var_os("STATE_ENGINE_SMOKE").is_some() {
        groups.push(("distinct", 4100, 30));
    }
    if n == 21000000 {
        groups.push(("stress", 10000, 1));
    }
    if mode == "controls" {
        groups = vec![("scan-index", 1000, 1), ("scan-values", 1000, 1)];
    }
    println!("entries,mode,cohort,block,requested,distinct,net,ms,physical_read,physical_write,pages,cached_before,cached_after,journal_bytes,expected_bytes,root,hashes,nodes,walked,syncs,logical_read,peak_kib,live_rows,interpret_ms,paths_ms,values_ms,encode_ms,tree_ms,append_ms,sync_ms,value_worker_read,overlapping_pages,queued_batches,value_phase_read");
    for (group, count, rounds) in groups {
        for round in 0..rounds {
            let height = engine.view()?.height() + 1;
            let rev = n.div_ceil(200000) + 1 + height;
            let ops = trace.block(count, group == "exact", rev);
            let mut tape = rev.to_be_bytes().to_vec();
            tape.push(0);
            let mut sorted = BTreeMap::new();
            for &(op, id, len) in &ops {
                tape.push(op);
                tape.extend(id.to_be_bytes());
                tape.extend((len as u16).to_be_bytes());
                if op != 3 {
                    sorted.insert(key(id), (op, id, len));
                }
            }
            let touched: Vec<_> = sorted
                .values()
                .filter_map(|(_, id, _)| trace.location(*id))
                .collect();
            let needed: HashSet<_> = touched.iter().copied().flat_map(pages).collect();
            if mode == "warm" {
                for &(f, pos, len) in &touched {
                    files[f as usize].read_exact_at(&mut vec![0; len], pos)?
                }
            } else {
                for f in &files {
                    evict(f)?
                }
            }
            let cached_before = resident(&files, &needed)?;
            let queued_before = queued.load(Ordering::Relaxed);
            let worker_before = work::value_worker_read_bytes(&config)?;
            let read = io_count("read_bytes:");
            let written = io_count("write_bytes:");
            let length0 = files[1].metadata()?.len();
            let clocks = work::counters();
            let sync0 = syncs.load(Ordering::Relaxed);
            phases.lock().unwrap().clear();
            let start = Instant::now();
            submit(&mut engine, &tape)?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            let [hashes, nodes, walked] = std::array::from_fn(|i| work::counters()[i] - clocks[i]);
            let read = io_count("read_bytes:") - read;
            let written = io_count("write_bytes:") - written;
            let worker_read = work::value_worker_read_bytes(&config)? - worker_before;
            let overlap = touched
                .iter()
                .copied()
                .map(|p| pages(p).count())
                .sum::<usize>()
                - needed.len();
            let cached_after = resident(&files, &needed)?;
            // Independently account for the grammar and retain offsets of each new sealed value.
            let mut cursor = length0 + 188 + tape.len() as u64;
            let distinct = sorted.len();
            let mut net_bytes = [0; 4];
            files[1].read_exact_at(&mut net_bytes, cursor - 4)?;
            let net = u32::from_be_bytes(net_bytes);
            for (k, (op, id, len)) in sorted {
                cursor += 6 + k.len() as u64 + 48 * u64::from(trace.location(id).is_some());
                if op == 1 {
                    cursor += 4;
                    trace.changed.insert(id, Some((1, cursor, len + 49)));
                    cursor += 49 + len as u64;
                } else {
                    trace.changed.insert(id, None);
                }
            }
            let expected = cursor + 32 - length0;
            let journal = files[1].metadata()?.len() - length0;
            let view = engine.view()?;
            let mut prev = start;
            let times: Vec<_> = phases
                .lock()
                .unwrap()
                .iter()
                .map(|&end| {
                    let ms = end.duration_since(prev).as_secs_f64() * 1000.;
                    prev = end;
                    format!("{ms:.3}")
                })
                .collect();
            assert_eq!(times.len(), 7);
            let phases_csv = times.join(",");
            let nsync = syncs.load(Ordering::Relaxed) - sync0;
            let logical: usize = touched.iter().map(|p| p.2).sum();
            let queued_batches = queued.load(Ordering::Relaxed) - queued_before;
            let phase_reads = read_phase.load(Ordering::Relaxed);
            println!("{n},{mode},{group},{round},{count},{distinct},{net},{ms:.3},{read},{written},{},{cached_before},{cached_after},{journal},{expected},{},{hashes},{nodes},{walked},{nsync},{logical},{},{},{phases_csv},{worker_read},{overlap},{queued_batches},{phase_reads}",needed.len(),hex::encode(view.root()),rss(),view.rows());
        }
    }
    Ok(())
}
