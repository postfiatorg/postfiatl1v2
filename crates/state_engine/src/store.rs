use super::*;
use pack::{Output, Pack, Sum};
use rayon::prelude::*;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{BufReader, Seek, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};
use tree::{Row, Tree};
type Verify = dyn Fn(&View, &[u8]) -> Result<Block> + Send + Sync;
#[derive(Clone)]
struct Evidence {
    file: Arc<File>,
    offset: u64,
    len: u32,
}
impl Evidence {
    fn read(&self) -> Result<Vec<u8>> {
        let mut b = vec![0; self.len as usize];
        self.file.read_exact_at(&mut b, self.offset)?;
        Ok(b)
    }
}
struct Segment {
    start: u64,
    file: Arc<File>,
}
fn segment_path(dir: &Path, h: u64) -> PathBuf {
    dir.join(format!("segment-{h:020}"))
}
fn new_segment(dir: &Path, h: u64, c: &Config) -> Result<Segment> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(segment_path(dir, h))?;
    c.event("segment create")?;
    file.sync_all()?;
    c.event("segment create sync")?;
    pack::sync_dir(dir, c)?;
    Ok(Segment {
        start: h,
        file: Arc::new(file),
    })
}
/// Exclusive writer. Readers can be sent independent snapshots on other threads.
pub struct Engine {
    dir: PathBuf,
    _lock: File,
    view: View,
    genesis: Sum,
    verify: Arc<Verify>,
    witness: Option<Arc<dyn Witness>>,
    stopped: bool,
    segments: Vec<Segment>,
    offset: u64,
    history: Vec<(Hash, Evidence)>,
    retired: Vec<Retired>,
}
enum Retired {
    Segment(Weak<File>, PathBuf),
    Pack(Weak<PathBuf>, PathBuf),
}
impl Drop for Engine {
    fn drop(&mut self) {
        // Release explicitly even when a concurrent fork briefly inherits our FD.
        let _ = self._lock.unlock();
    }
}
impl Engine {
    /// Initialize a fresh directory atomically from canonical rows in any order.
    pub fn create(
        dir: &Path,
        c: Config,
        rows: impl Iterator<Item = (Vec<u8>, Vec<u8>)>,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        Self::initialize(dir, c, rows, false, verify, witness)
    }
    /// Streaming variant for rows already in strict key-hash order.
    pub fn create_sorted(
        dir: &Path,
        c: Config,
        rows: impl Iterator<Item = (Vec<u8>, Vec<u8>)>,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        Self::initialize(dir, c, rows, true, verify, witness)
    }
    fn initialize(
        dir: &Path,
        c: Config,
        rows: impl Iterator<Item = (Vec<u8>, Vec<u8>)>,
        sorted: bool,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        let parent = dir.parent().ok_or_else(|| bad("store directory parent"))?;
        if dir.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let build = tempfile::tempdir_in(parent)?;
        let tmp = tempfile::tempdir_in(build.path())?;
        let c = Arc::new(c);
        let mut output = Output::new(&tmp.path().join("rows"), &c)?;
        let mut leaves = Vec::new();
        let mut scratch = tempfile::tempfile_in(build.path())?;
        let source = Arc::new(scratch.try_clone()?);
        let mut pos = 0u64;
        for (k, v) in rows {
            if codec::checked(codec::checked(k.len(), v.len())?, 57)? > c.record_budget {
                return Err(bad("genesis row budget"));
            }
            let sealed = codec::seal(&c, &k, &v)?;
            let len = u32::try_from(sealed.len()).map_err(|_| bad("sealed length"))?;
            if sorted {
                output.blob(&k)?;
                output.blob(&sealed)?
            } else {
                scratch.write_all(&sealed)?;
            }
            let row = Row::new(k, tree::hash(2, &[&v]), source.clone(), pos, len);
            pos = pos
                .checked_add(u64::from(len))
                .ok_or_else(|| bad("origin size"))?;
            leaves.push(Arc::new(row));
        }
        if !sorted {
            leaves.par_sort_unstable_by_key(|r| r.path);
            for r in &leaves {
                let mut bytes = vec![0; r.len as usize];
                source.read_exact_at(&mut bytes, r.offset)?;
                output.blob(&r.key)?;
                output.blob(&bytes)?
            }
        }
        if leaves.windows(2).any(|p| p[0].path >= p[1].path) {
            return Err(bad("genesis order or collision"));
        }
        let view = View {
            tree: Tree::build(&leaves, 0)?,
            rows: leaves.len() as u64,
            height: 0,
            id: c.parent,
            version: c.version,
            prior: (0, c.expected),
            config: c.clone(),
            generation: Arc::default(),
        };
        if view.wrapped() != c.expected {
            return Err(bad("genesis root"));
        }
        let archive = Output::new(&tmp.path().join("archive"), &c)?.finish()?;
        let sum = pack::finish(build.path(), tmp, &view, output.finish()?, archive)?;
        drop(view);
        drop(leaves);
        drop(scratch);
        drop(source);
        pack::write_file(&build.path().join("GENESIS"), &sum, &c)?;
        new_segment(build.path(), 1, &c)?;
        pack::install(build.path(), sum, &c)?;
        // No-replace prevents concurrent initialization from replacing a store.
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            build.path(),
            rustix::fs::CWD,
            dir,
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        c.event("origin rename")?;
        pack::sync_dir(parent, &c)?;
        Self::open(dir, Arc::unwrap_or_clone(c), verify, witness)
    }
    pub fn open(
        dir: &Path,
        c: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        let lock = File::open(dir)?;
        lock.try_lock()?;
        let c = Arc::new(c);
        let genesis = pack::pointer(dir, "GENESIS")?;
        let current = pack::pointer(dir, "CURRENT")?;
        let origin = Pack::open(dir, genesis, c.clone())?;
        if origin.view.height != 0 {
            return Err(bad("genesis height"));
        }
        let verify = Arc::new(verify);
        let (view, history) = if current == genesis {
            (origin.view, Vec::new())
        } else {
            Self::verify_pack(dir, current, origin.view, &*verify)?
        };
        let first = view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("cut height overflow"))?;
        let mut names = BTreeMap::new();
        for e in fs::read_dir(dir)? {
            let name = e?.file_name();
            if let Some(n) = name.to_str().and_then(|s| s.strip_prefix("segment-")) {
                let h: u64 = n.parse().map_err(|_| bad("segment name"))?;
                if n != format!("{h:020}") || h == 0 {
                    return Err(bad("segment name"));
                }
                if h >= first {
                    names.insert(h, segment_path(dir, h));
                }
            }
        }
        if names.first_key_value().map(|(h, _)| *h) != Some(first) {
            return Err(bad("missing cut successor"));
        }
        let last = *names.last_key_value().unwrap().0;
        let mut db = Self {
            dir: dir.into(),
            _lock: lock,
            view,
            genesis,
            verify,
            witness,
            stopped: false,
            segments: vec![],
            offset: 0,
            history,
            retired: vec![],
        };
        for (h, p) in names {
            if db.view.height.checked_add(1) != Some(h) {
                return Err(bad("interior segment gap"));
            }
            let file = Arc::new(OpenOptions::new().read(true).write(true).open(p)?);
            db.scan(file.clone(), h == last)?;
            db.segments.push(Segment { start: h, file });
        }
        db.reconcile()?;
        Ok(db)
    }
    fn verify_pack(
        dir: &Path,
        sum: Sum,
        mut replay: View,
        verify: &Verify,
    ) -> Result<(View, Vec<(Hash, Evidence)>)> {
        let pack = Pack::open(dir, sum, replay.config.clone())?;
        let mut archive = BufReader::new(pack.archive);
        archive.rewind()?;
        let source = Arc::new(archive.get_ref().try_clone()?);
        let mut tmp = tempfile::tempfile_in(dir)?;
        let file = Arc::new(tmp.try_clone()?);
        let mut offset = 0u64;
        let mut left = pack.archive_len;
        let mut history = vec![];
        for _ in 0..pack.view.height {
            let pos = pack.archive_len - left + 4;
            let evidence = pack::read_blob(&mut archive, &mut left, replay.config.record_budget)?;
            let b = verify(&replay, &evidence)?;
            let (next, record) = codec::stage(&replay, &evidence, b, file.clone(), offset)?;
            tmp.write_all(&record)?;
            offset = offset
                .checked_add(record.len() as u64)
                .ok_or_else(|| bad("archive replay length"))?;
            history.push((
                next.id,
                Evidence {
                    file: source.clone(),
                    offset: pos,
                    len: evidence.len() as u32,
                },
            ));
            replay = next;
        }
        if left != 0
            || replay.prior.0 != replay.height
            || replay.id != pack.view.id
            || replay.root() != pack.view.root()
            || replay.version != pack.view.version
            || replay.rows != pack.view.rows
        {
            return Err(bad("archive and pack disagree"));
        }
        pack.view.visit(|k, v| {
            if replay.get(k)?.as_deref() == Some(v) {
                Ok(())
            } else {
                Err(bad("archive row mismatch"))
            }
        })?;
        Ok((pack.view, history))
    }
    fn scan(&mut self, file: Arc<File>, last: bool) -> Result<()> {
        let end = file.metadata()?.len();
        let mut pos = 0;
        while pos < end {
            let remain = end - pos;
            let mut length = [0; 8];
            let n = if remain < 8 {
                None
            } else {
                file.read_exact_at(&mut length, pos)?;
                Some(u64::from_be_bytes(length))
            };
            if n.is_some_and(|n| n < 220 || n > self.view.config.record_budget as u64) {
                return Err(bad("invalid WAL length"));
            }
            if n.is_none_or(|n| n > remain) {
                if !last {
                    return Err(bad("short interior segment"));
                }
                // A witness must be reconciled with the verified prefix before discarding any bytes.
                self.check_witness()?;
                file.set_len(pos)?;
                self.view.config.event("tail truncate")?;
                file.sync_all()?;
                self.view.config.event("truncate sync")?;
                break;
            }
            let n = n.unwrap() as usize;
            let mut record = vec![0; n];
            file.read_exact_at(&mut record, pos)?;
            self.replay_record(&record, file.clone(), pos)?;
            pos += n as u64;
        }
        self.offset = pos;
        Ok(())
    }
    fn replay_record(&mut self, record: &[u8], file: Arc<File>, pos: u64) -> Result<()> {
        let e = codec::evidence(record)?;
        let block = (self.verify)(&self.view, e)?;
        let (next, expected) = codec::stage(&self.view, e, block, file.clone(), pos)?;
        if expected != record {
            return Err(bad("record differs from verified execution"));
        }
        let at = pos + (e.as_ptr() as usize - record.as_ptr() as usize) as u64;
        self.history.push((
            next.id,
            Evidence {
                file,
                offset: at,
                len: e.len() as u32,
            },
        ));
        self.view = next;
        Ok(())
    }
    fn id_at(&self, h: u64) -> Option<Hash> {
        if h == 0 {
            Some(self.view.config.parent)
        } else {
            self.history.get(usize::try_from(h - 1).ok()?).map(|p| p.0)
        }
    }
    fn check_witness(&self) -> Result<Option<Tip>> {
        let Some(w) = &self.witness else {
            return Ok(None);
        };
        let tip = w.current()?;
        if self.id_at(tip.0) != Some(tip.1) {
            return Err(bad("witness requires certified repair"));
        }
        Ok(Some(tip))
    }
    fn reconcile(&self) -> Result<()> {
        if let (Some(w), Some(mut tip)) = (&self.witness, self.check_witness()?) {
            while tip.0 < self.view.height {
                let h = tip.0 + 1;
                let next = (h, self.id_at(h).unwrap());
                w.advance(tip, next)?;
                tip = next;
            }
        }
        Ok(())
    }
    fn ready(&self) -> Result<()> {
        if self.stopped {
            return Err(bad("writer stopped; reopen and reconcile"));
        }
        if let Some(w) = &self.witness {
            if w.current()? != (self.view.height, self.view.id) {
                return Err(bad("witness tip mismatch"));
            }
        }
        Ok(())
    }
    pub fn view(&self) -> Result<View> {
        self.ready()?;
        Ok(self.view.clone())
    }
    /// Verify, stage and durably publish the next evidence item.
    pub fn apply(&mut self, evidence: &[u8]) -> Result<Tip> {
        self.commit_inner(None, evidence)
    }
    /// Submit with a claimed identity. A byte-identical previously verified submission is idempotent.
    pub fn commit(&mut self, height: u64, id: Hash, evidence: &[u8]) -> Result<Tip> {
        self.commit_inner(Some((height, id)), evidence)
    }
    fn commit_inner(&mut self, target: Option<Tip>, e: &[u8]) -> Result<Tip> {
        self.ready()?;
        if e.len() > self.view.config.record_budget {
            return Err(bad("evidence budget"));
        }
        if let Some((h, id)) = target {
            if h <= self.view.height {
                if h == 0
                    || self.id_at(h) != Some(id)
                    || self.history[(h - 1) as usize].1.read()? != e
                {
                    return Err(bad("existing height identity or evidence mismatch"));
                }
                return Ok((h, id));
            }
        }
        let b = (self.verify)(&self.view, e)?;
        let tip = (b.height, b.id);
        if target.is_some_and(|t| t != tip) {
            return Err(bad("claimed identity"));
        }
        let file = self.segments.last().unwrap().file.clone();
        let (next, record) = codec::stage(&self.view, e, b, file.clone(), self.offset)?;
        let body = codec::evidence(&record)?;
        let offset = self.offset + (body.as_ptr() as usize - record.as_ptr() as usize) as u64;
        let end = self
            .offset
            .checked_add(record.len() as u64)
            .ok_or_else(|| bad("journal length"))?;
        self.stopped = true;
        file.write_all_at(&record, self.offset)?;
        self.view.config.event("journal append")?;
        file.sync_all()?;
        self.view.config.event("journal sync")?;
        if let Some(w) = &self.witness {
            w.advance((self.view.height, self.view.id), tip)?;
            self.view.config.event("witness advance")?
        }
        self.history.push((
            tip.1,
            Evidence {
                file,
                offset,
                len: e.len() as u32,
            },
        ));
        self.view = next;
        self.offset = end;
        self.stopped = false;
        Ok(tip)
    }
    /// Pin a due cut and switch the journal under the exclusive writer barrier.
    pub fn begin_checkpoint(&mut self, reserve: u64) -> Result<Checkpoint> {
        self.ready()?;
        if self.view.prior.0 != self.view.height {
            return Err(bad("checkpoint requires certified cut"));
        }
        let h = self
            .view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("segment height"))?;
        if self.segments.last().unwrap().start != h {
            self.stopped = true;
            let s = new_segment(&self.dir, h, &self.view.config)?;
            self.segments.push(s);
            self.offset = 0;
            self.view.config.event("segment switch")?;
            self.stopped = false;
        }
        let origin = pack::pointer(&self.dir, "CURRENT")?;
        Ok(Checkpoint {
            dir: self.dir.clone(),
            cut: self.view.clone(),
            archive: self.history.iter().map(|(_, e)| e.clone()).collect(),
            reserve,
            genesis: self.genesis,
            verify: self.verify.clone(),
            origin,
        })
    }
    /// Install a built generation, rebase the verified suffix and retire unleased files.
    pub fn finish_checkpoint(&mut self, packed: BuiltCheckpoint) -> Result<()> {
        self.ready()?;
        if packed.dir != self.dir
            || pack::pointer(&self.dir, "CURRENT")? != packed.origin
            || self.id_at(packed.height) != Some(packed.id)
        {
            return Err(bad("stale checkpoint"));
        }
        let (view, history) = (packed.view, packed.history);
        let expected = (self.view.height, self.view.id, self.view.root());
        let old_gen = Arc::downgrade(&self.view.generation);
        self.stopped = true;
        self.view = view;
        self.history = history;
        let suffix: Vec<_> = self
            .segments
            .iter()
            .filter(|s| s.start > packed.height)
            .map(|s| s.file.clone())
            .collect();
        for f in suffix {
            self.scan(f, false)?
        }
        if (self.view.height, self.view.id, self.view.root()) != expected {
            return Err(bad("rebased suffix diverged"));
        }
        pack::install(&self.dir, packed.sum, &self.view.config)?;
        if packed.origin != self.genesis && packed.origin != packed.sum {
            self.retired.push(Retired::Pack(
                old_gen,
                self.dir.join(hex::encode(packed.origin)),
            ))
        }
        self.segments.retain(|s| {
            if s.start <= packed.height {
                self.retired.push(Retired::Segment(
                    Arc::downgrade(&s.file),
                    segment_path(&self.dir, s.start),
                ));
                false
            } else {
                true
            }
        });
        self.stopped = false;
        self.collect()
    }
    pub fn collect(&mut self) -> Result<()> {
        let c = &self.view.config;
        let mut i = 0;
        while i < self.retired.len() {
            match &self.retired[i] {
                Retired::Segment(w, p) if w.strong_count() == 0 => fs::remove_file(p)?,
                Retired::Pack(w, p) if w.strong_count() == 0 => fs::remove_dir_all(p)?,
                _ => {
                    i += 1;
                    continue;
                }
            }
            c.event("retired unlink")?;
            pack::sync_dir(&self.dir, c)?;
            self.retired.swap_remove(i);
        }
        Ok(())
    }
}
/// A cut can be written on a background thread while the writer accepts later blocks.
pub struct Checkpoint {
    dir: PathBuf,
    cut: View,
    archive: Vec<Evidence>,
    genesis: Sum,
    verify: Arc<Verify>,
    reserve: u64,
    origin: Sum,
}
pub struct BuiltCheckpoint {
    view: View,
    history: Vec<(Hash, Evidence)>,
    dir: PathBuf,
    origin: Sum,
    sum: Sum,
    height: u64,
    id: Hash,
}
impl Checkpoint {
    pub fn build(self) -> Result<BuiltCheckpoint> {
        let c = &self.cut.config;
        let tmp = tempfile::tempdir_in(&self.dir)?;
        let space = || -> Result<()> {
            let s = rustix::fs::statvfs(&self.dir)?;
            if s.f_bavail.saturating_mul(s.f_frsize) < self.reserve.saturating_add(2 << 20) {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        space()?;
        let mut rows = Output::new(&tmp.path().join("rows"), c)?;
        let mut count = 0u64;
        self.cut.tree.visit(&mut |r| {
            if count.is_multiple_of(256) {
                space()?
            }
            let v = r.read(c)?;
            rows.blob(&r.key)?;
            rows.blob(&codec::seal(c, &r.key, &v)?)?;
            count += 1;
            Ok(())
        })?;
        if count != self.cut.rows {
            return Err(bad("cut row count"));
        }
        let mut archive = Output::new(&tmp.path().join("archive"), c)?;
        for e in self.archive {
            space()?;
            archive.blob(&e.read()?)?
        }
        let sum = pack::finish(&self.dir, tmp, &self.cut, rows.finish()?, archive.finish()?)?;
        let origin = Pack::open(&self.dir, self.genesis, c.clone())?;
        let (view, history) = Engine::verify_pack(&self.dir, sum, origin.view, &*self.verify)?;
        Ok(BuiltCheckpoint {
            view,
            history,
            dir: self.dir,
            origin: self.origin,
            sum,
            height: self.cut.height,
            id: self.cut.id,
        })
    }
}
