//! Separate qualification of archive growth, leased readers and post-cut rebasing.
use super::*;
use sha3::{Digest, Sha3_384};
use std::{
    fs,
    time::{Duration, Instant},
};
struct Entry {
    path: Hash,
    id: u64,
    leaf: Hash,
}
fn pair(tag: u8, left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha3_384::new();
    h.update([tag]);
    h.update(left);
    h.update(right);
    h.finalize().into()
}
fn fold(rows: &[Entry], d: usize) -> Hash {
    match rows {
        [] => [0; 48],
        [row] => row.leaf,
        _ => {
            let n = rows.partition_point(|r| r.path[d / 8] & (128 >> (d % 8)) == 0);
            let (l, r) = if rows.len() > 8192 {
                rayon::join(|| fold(&rows[..n], d + 1), || fold(&rows[n..], d + 1))
            } else {
                (fold(&rows[..n], d + 1), fold(&rows[n..], d + 1))
            };
            pair(1, &l, &r)
        }
    }
}
/// Independent fixture authority for the writer trace.
struct Oracle {
    order: Vec<Entry>,
    zero: usize,
    revision: Option<u64>,
    revisions: std::collections::HashMap<u64, u64>,
}
impl Oracle {
    fn new(n: u64) -> Self {
        let mut order: Vec<_> = (0..n)
            .into_par_iter()
            .map(|id| {
                let path = digest(3, &key(id));
                let leaf = pair(0, &path, &digest(2, &value(id, 0, size(id))));
                Entry { path, id, leaf }
            })
            .collect();
        order.par_sort_unstable_by_key(|e| e.path);
        let zero = order.iter().position(|e| e.id == 0).unwrap();
        Self {
            order,
            zero,
            revision: Some(0),
            revisions: Default::default(),
        }
    }
    fn update(&mut self, id: u64, rev: u64) {
        let path = digest(3, &key(id));
        let i = self.order.binary_search_by_key(&path, |r| r.path).unwrap();
        self.order[i].leaf = pair(0, &path, &digest(2, &value(id, rev, size(id))));
        self.revisions.insert(id, rev);
    }
    fn root(&mut self) -> Hash {
        let entry = Entry {
            path: digest(3, &key(0)),
            id: 0,
            leaf: [0; 48],
        };
        let present = self.order.get(self.zero).is_some_and(|e| e.id == 0);
        match self.revision {
            Some(rev) => {
                if !present {
                    self.order.insert(self.zero, entry)
                }
                let row = &mut self.order[self.zero];
                row.leaf = pair(0, &row.path, &digest(2, &value(0, rev, size(0))));
            }
            None if present => {
                self.order.remove(self.zero);
            }
            _ => (),
        }
        fold(&self.order, 0)
    }
    fn check(&mut self, view: &View) -> Result<()> {
        let root = self.root();
        if view.root() != root || view.rows() != self.order.len() as u64 {
            return Err(std::io::Error::other("independent fold/count mismatch"));
        }
        let mut iter = self.order.iter();
        view.visit(|k, v| {
            let e = iter
                .next()
                .ok_or_else(|| std::io::Error::other("surplus engine row"))?;
            let rev = if e.id == 0 {
                self.revision.unwrap()
            } else {
                *self.revisions.get(&e.id).unwrap_or(&0)
            };
            if key(e.id) != k || value(e.id, rev, size(e.id)) != v {
                return Err(std::io::Error::other("canonical row mismatch"));
            }
            Ok(())
        })?;
        if iter.next().is_some() {
            return Err(std::io::Error::other("missing engine row"));
        }
        Ok(())
    }
}
// Watch each installed inode, including opens for rehash or copy during orphan reuse.
fn watch_prefix(dir: &Path) -> Result<File> {
    use std::os::fd::FromRawFd;
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let events = unsafe { File::from_raw_fd(fd) };
    for entry in fs::read_dir(dir)? {
        let path = std::ffi::CString::new(entry?.path().as_os_str().as_encoded_bytes())?;
        if unsafe {
            libc::inotify_add_watch(
                fd,
                path.as_ptr(),
                libc::IN_OPEN
                    | libc::IN_ACCESS
                    | libc::IN_MODIFY
                    | libc::IN_DELETE_SELF
                    | libc::IN_MOVE_SELF,
            )
        } < 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(events)
}
pub fn run(dir: &Path, n: u64) -> Result<()> {
    let folder = dir.join("compaction");
    let writer = std::thread::current().id();
    let phases = std::sync::Arc::new(std::sync::Mutex::new([None; 4]));
    let clock = phases.clone();
    let cfg = config(n)
        .with_read_threads(32.try_into().unwrap())?
        .with_io_hook(move |name| {
            if std::thread::current().id() == writer {
                let slot = match name {
                    "parent paths checked" => 0,
                    "parent values checked" => 1,
                    "journal append" => 2,
                    "journal sync" => 3,
                    _ => return Ok(()),
                };
                clock.lock().unwrap()[slot] = Some(Instant::now());
            }
            Ok(())
        });
    let mut db = Engine::open(&folder, cfg.clone(), execute, None)?;
    let mut reference = Oracle::new(n);
    reference.check(&db.view()?)?;
    println!(
        "entries,round,cut,archive_bytes,leased_readers,suffix_blocks,peak_queue,elapsed_s,root,peak_kib,archive_prefix_events,worst_commit_ms,install_ms,worst_commit_values_ms,worst_commit_sync_ms"
    );
    for round in 0..2 {
        let mut mark = 0u64.to_be_bytes().to_vec();
        mark.push(1);
        mark.extend(wrap(b"T", &[0; 48], 1, &reference.root())?);
        let (cut, _) = submit(&mut db, &mark)?;
        let reader = db.view()?;
        let old = reader.get(&key(0))?;
        let mut events = watch_prefix(&folder.join("archive"))?;
        let cut_job = db.begin_checkpoint(128 << 20)?;
        let start = Instant::now();
        let build = std::thread::spawn(move || cut_job.build());
        let mut suffix = 0;
        let mut worst = Duration::ZERO;
        let mut slow_phases = [0.; 2];
        let mut peak = 0;
        loop {
            let offered = 1 + start.elapsed().as_millis() as u64 / 250;
            peak = peak.max(offered.saturating_sub(suffix));
            let rev = db.view()?.height() + 1;
            let mut tape = rev.to_be_bytes().to_vec();
            tape.push(0);
            let delete = suffix % 2 == 0;
            tape.push(if delete { 2 } else { 1 });
            tape.extend(0u64.to_be_bytes());
            tape.extend((size(0) as u16).to_be_bytes());
            for i in 0..999 {
                let id = 1 + (suffix * 999 + i) % (n - 1);
                tape.push(1);
                tape.extend(id.to_be_bytes());
                tape.extend((size(id) as u16).to_be_bytes());
                reference.update(id, rev);
            }
            let commit = Instant::now();
            submit(&mut db, &tape)?;
            let duration = commit.elapsed();
            if duration > worst {
                worst = duration;
                let [paths, values, append, sync] = phases.lock().unwrap().map(Option::unwrap);
                slow_phases = [
                    (values - paths).as_secs_f64() * 1000.,
                    (sync - append).as_secs_f64() * 1000.,
                ];
            }
            reference.revision = (!delete).then_some(rev);
            suffix += 1;
            if build.is_finished() && suffix >= 2 {
                break;
            }
            let next = Duration::from_millis(suffix * 250);
            std::thread::sleep(next.saturating_sub(start.elapsed()));
        }
        let install = Instant::now();
        db.finish_checkpoint(
            build
                .join()
                .map_err(|_| std::io::Error::other("checkpoint worker panicked"))??,
        )?;
        let install_ms = install.elapsed().as_secs_f64() * 1000.;
        use std::io::Read;
        let prefix_events = match events.read(&mut [0; 4096]) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => 0,
            other => other?,
        };
        let leases = cfg.reader_leases();
        let elapsed = start.elapsed();
        if reader.get(&key(0))? != old {
            return Err(std::io::Error::other("pinned reader changed"));
        }
        let mut archive = 0;
        for entry in fs::read_dir(folder.join("archive"))? {
            archive += entry?.metadata()?.len();
        }
        drop(reader);
        db.collect()?;
        reference.check(&db.view()?)?;
        drop(db);
        db = Engine::open(&folder, cfg.clone(), execute, None)?;
        reference.check(&db.view()?)?;
        println!(
            "{n},{round},{cut},{archive},{leases},{suffix},{peak},{:.3},{},{},{prefix_events},{:.3},{install_ms:.3},{:.3},{:.3}",
            elapsed.as_secs_f64(),
            hex::encode(db.view()?.root()),
            super::measure::rss(), worst.as_secs_f64()*1000., slow_phases[0], slow_phases[1]
        );
    }
    Ok(())
}
