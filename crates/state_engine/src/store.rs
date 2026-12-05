use super::*;
use pack::{Output, Pack, Sum};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Seek},
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};
use tree::{Row, Tree};
pub(crate) type Verify = dyn Fn(&View, &[u8]) -> Result<Block> + Send + Sync;
#[derive(Clone)]
struct Segment {
    start: u64,
    file: Arc<File>,
}
fn segment_path(dir: &Path, h: u64) -> PathBuf {
    dir.join("wal").join(format!("{h:016x}"))
}
fn new_segment(dir: &Path, h: u64, c: &Config) -> Result<Segment> {
    let path = segment_path(dir, h);
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(f) => {
            c.event("segment create")?;
            f
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            if !f.metadata()?.is_file() || f.metadata()?.len() != 0 {
                return Err(bad("invalid cut successor"));
            }
            f
        }
        Err(e) => return Err(e),
    };
    file.lock_shared()?;
    file.sync_all()?;
    c.event("segment create sync")?;
    pack::sync_dir(&dir.join("wal"), c)?;
    Ok(Segment {
        start: h,
        file: Arc::new(file),
    })
}
/// Exclusive writer. Readers can be sent independent snapshots on other threads.
pub struct Engine {
    dir: PathBuf,
    _lock: File,
    session: Arc<()>,
    view: View,
    genesis: Sum,
    verify: Arc<Verify>,
    witness: Option<Arc<dyn Witness>>,
    stopped: bool,
    segments: Vec<Segment>,
    offset: u64,
    installed: Sum,
    installed_height: u64,
    base: View,
    commitment: Sum,
    tip_evidence: Option<Vec<u8>>,
    compacting: Weak<()>,
    overlay: BTreeMap<Hash, Tree>,
    reclaim: Vec<std::thread::JoinHandle<()>>,
    retired: Vec<Retired>,
}
enum Retired {
    Segment(Weak<File>, PathBuf),
    Pack(Weak<pack::Generation>, PathBuf),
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
        for name in ["gen", "archive", "wal"] {
            fs::create_dir(build.path().join(name))?;
            c.event("store mkdir")?;
        }
        pack::sync_dir(build.path(), &c)?;
        let tmp = tempfile::tempdir_in(build.path().join("gen"))?;
        let c = Arc::new(c);
        let mut output = Output::new(&tmp.path().join("rows"), &c)?;
        let mut leaves = Vec::new();
        let scratch = tempfile::tempfile_in(build.path())?;
        let source = Arc::new(scratch.try_clone()?);
        let mut rows_bytes = 0u64;
        let mut pos = 0u64;
        let mut growth = None;
        let mut available = 0usize;
        for (k, v) in rows {
            if codec::checked(codec::checked(k.len(), v.len())?, 57)? > c.record_budget {
                return Err(bad("genesis row budget"));
            }
            let need = k.len().saturating_add(v.len()).saturating_add(1024);
            if need > available || leaves.len() == leaves.capacity() {
                available = need.max(4 << 20);
                growth =
                    Some(c.memory(available.saturating_add(leaves.capacity().saturating_mul(16)))?);
                disk_space(
                    build.path(),
                    c.disk_reserve.saturating_add(available as u64 * 2),
                )?;
            }
            available -= need;
            rows_bytes = rows_bytes
                .checked_add(57 + k.len() as u64 + v.len() as u64)
                .ok_or_else(|| bad("genesis size"))?;
            let sealed = codec::seal(&c, &k, &v)?;
            let len = u32::try_from(sealed.len()).map_err(|_| bad("sealed length"))?;
            if sorted {
                output.blob(&k)?;
                output.blob(&sealed)?
            } else {
                pack::write_all(&scratch, &sealed, &c, "origin scratch write")?;
            }
            let row = Row::new(k, digest::hash(2, &[&v]), source.clone(), pos, len);
            pos = pos
                .checked_add(u64::from(len))
                .ok_or_else(|| bad("origin size"))?;
            leaves.push(Arc::new(row));
        }
        drop(growth);
        if !sorted {
            disk_space(build.path(), c.disk_reserve.saturating_add(rows_bytes))?;
            output.reserve(rows_bytes)?;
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
            lease: None,
            tree: Tree::build_budgeted(&leaves, &c)?,
            rows: leaves.len() as u64,
            height: 0,
            id: c.parent,
            version: c.version,
            prior: (0, c.expected),
            config: c.clone(),
            generation: Arc::new(pack::Generation::new(build.path())?),
        };
        if view.wrapped() != c.expected {
            return Err(bad("genesis root"));
        }
        let sum = pack::finish(build.path(), tmp, &view, output.finish()?, [0; 32], None)?;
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
        for name in ["gen", "wal", "archive"] {
            if !fs::symlink_metadata(dir.join(name))?.is_dir() {
                return Err(bad("invalid store directory"));
            }
        }
        let c = Arc::new(c);
        let genesis = pack::pointer(dir, "GENESIS")?;
        let current = pack::pointer(dir, "CURRENT")?;
        let verify = Arc::new(verify);
        let watched = witness.as_ref().map(|w| w.current()).transpose()?;
        let mut ancestry = Ancestry::new(dir, watched, &c)?;
        let pack = Pack::open(dir, current, c.clone())?;
        let trusted = c.anchor.as_ref().is_some_and(|a| {
            a.chain_id == c.chain
                && a.genesis_digest == c.genesis
                && a.height == pack.view.height
                && a.tip_id == pack.view.id
                && a.manifest == current
        });
        if pack.view.height == 0 {
            if current != genesis {
                return Err(bad("genesis pointer mismatch"));
            }
        } else if !trusted || watched.is_some_and(|t| t.0 < pack.view.height) {
            let origin = Pack::open(dir, genesis, c.clone())?;
            if origin.view.height != 0 {
                return Err(bad("genesis height"));
            }
            verify_archive(dir, origin.view, &pack, &*verify, &mut ancestry)?;
        }
        ancestry.observe(pack.view.height, pack.view.id)?;
        let view = pack.view;
        let installed_height = view.height;
        let first = view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("cut height overflow"))?;
        let mut names = BTreeMap::new();
        let mut retired = Vec::new();
        for e in fs::read_dir(dir.join("wal"))? {
            let entry = e?;
            if !entry.file_type()?.is_file() {
                return Err(bad("invalid WAL entry type"));
            }
            let name = entry.file_name();
            let n = name.to_str().ok_or_else(|| bad("segment name"))?;
            let h = u64::from_str_radix(n, 16).map_err(|_| bad("segment name"))?;
            if n != format!("{h:016x}") || h == 0 {
                return Err(bad("segment name"));
            }
            if h >= first {
                names.insert(h, entry.path());
            } else {
                retired.push(Retired::Segment(Weak::new(), entry.path()));
            }
        }
        if names.first_key_value().map(|(h, _)| *h) != Some(first) {
            return Err(bad("missing cut successor"));
        }
        let last = *names.last_key_value().unwrap().0;
        let mut db = Self {
            dir: dir.into(),
            _lock: lock,
            session: Arc::new(()),
            base: view.snapshot(),
            commitment: pack.commitment,
            view,
            genesis,
            verify,
            witness,
            stopped: false,
            segments: vec![],
            offset: 0,
            installed: current,
            installed_height,
            tip_evidence: pack.tip_evidence,
            compacting: Weak::new(),
            overlay: BTreeMap::new(),
            reclaim: vec![],
            retired,
        };
        for (h, p) in names {
            if db.view.height.checked_add(1) != Some(h) {
                return Err(bad("interior segment gap"));
            }
            let file = Arc::new(
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(p)?,
            );
            file.lock_shared()?;
            db.scan(file.clone(), h, h == last, &mut ancestry)?;
            // A complete record can survive a process exit in the kernel page cache.
            // Make it durable before a witness or a reader can observe the recovered tip.
            file.sync_all()?;
            db.view.config.event("recovery segment sync")?;
            db.segments.push(Segment { start: h, file });
        }
        // Persist a CURRENT rename that may have survived an interrupted directory fsync.
        pack::sync_dir(dir, &db.view.config)?;
        pack::sync_dir(&dir.join("wal"), &db.view.config)?;
        ancestry.reconcile(db.witness.as_deref(), db.view.height)?;
        // Only the authenticated pointers select a generation. Inspect other
        // hash-named directories solely for lease-aware garbage collection.
        let guard = File::open(dir.join("archive"))?;
        if guard.try_lock().is_ok() {
            for entry in fs::read_dir(dir.join("gen"))? {
                let entry = entry?;
                if let Some(name) = entry.file_name().to_str() {
                    if entry.file_type()?.is_dir()
                        && name.len() == 64
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                        && name != hex::encode(genesis)
                        && name != hex::encode(current)
                    {
                        db.retired.push(Retired::Pack(Weak::new(), entry.path()));
                    }
                }
            }
        }
        db.collect()?;
        Ok(db)
    }
    /// Fully replay the installed archive, including when open used a trusted anchor.
    pub fn scrub_archive(&self) -> Result<()> {
        self.ready()?;
        let c = &self.view.config;
        let pack = Pack::open(&self.dir, self.installed, c.clone())?;
        if pack.view.height == 0 {
            return Ok(());
        }
        let origin = Pack::open(&self.dir, self.genesis, c.clone())?;
        if origin.view.height != 0 {
            return Err(bad("genesis height"));
        }
        let mut ancestry = Ancestry::new(&self.dir, None, c)?;
        verify_archive(&self.dir, origin.view, &pack, &*self.verify, &mut ancestry)
    }
    fn scan(
        &mut self,
        file: Arc<File>,
        first: u64,
        last: bool,
        ancestry: &mut Ancestry,
    ) -> Result<()> {
        let end = file.metadata()?.len();
        if end == 0 && !last {
            return Err(bad("empty interior WAL"));
        }
        let mut pos = 0;
        while pos < end {
            let remaining = end - pos;
            let mut head = [0; 8];
            let prefix = remaining.min(8) as usize;
            file.read_exact_at(&mut head[..prefix], pos)?;
            let total = u64::from_be_bytes(head);
            let valid_length =
                total <= self.view.config.record_budget as u64 && (prefix < 8 || total >= 220);
            let bytes = if valid_length && prefix == 8 {
                total.min(remaining)
            } else {
                remaining
            };
            if bytes > self.view.config.record_budget as u64 {
                return Err(bad("unbounded damaged WAL suffix"));
            }
            let _record = self
                .view
                .config
                .memory((bytes as usize).saturating_mul(2))?;
            let mut record = vec![0; bytes as usize];
            file.read_exact_at(&mut record, pos)?;
            let verify = || -> Result<Option<(View, Vec<u8>)>> {
                if !valid_length {
                    return Err(bad("invalid WAL length"));
                }
                if prefix < 8 || total > remaining {
                    self.check_partial(&record, file.clone(), pos)?;
                    return Ok(None);
                }
                let e = codec::evidence(&record)?;
                let next =
                    verified_record(&self.view, &*self.verify, &record, e, file.clone(), pos)?;
                Ok(Some((next, e.to_vec())))
            };
            match verify() {
                Ok(Some((view, e))) => {
                    self.view = view;
                    self.tip_evidence = Some(e);
                    ancestry.observe(self.view.height, self.view.id)?;
                    pos += total;
                    continue;
                }
                Ok(None) if last => ancestry.require_found()?,
                Ok(None) => return Err(bad("short interior WAL")),
                Err(error) => {
                    let Some(w) = &self.witness else {
                        return Err(error);
                    };
                    if !last || bytes != remaining || error.kind() != io::ErrorKind::InvalidData {
                        return Err(error);
                    }
                    ancestry.require_found()?;
                    let damage = DamagedAppend {
                        verified_tip: (self.view.height, self.view.id),
                        segment_first: first,
                        offset: pos,
                        length: bytes,
                        sha256: Sha256::digest(&record).into(),
                    };
                    if !w.confirm_damaged_append(&damage)?
                        || w.current()? != ancestry.watched.unwrap()
                    {
                        return Err(error);
                    }
                }
            }
            file.set_len(pos)?;
            self.view.config.event("tail truncate")?;
            file.sync_all()?;
            self.view.config.event("truncate sync")?;
            break;
        }
        self.offset = pos;
        Ok(())
    }
    fn check_partial(&self, tail: &[u8], file: Arc<File>, pos: u64) -> Result<()> {
        // Validate every known fixed field that has arrived. Once the evidence is
        // present its independent execution determines even the missing suffix bytes.
        if tail.len() < 8 {
            let mut min = [0; 8];
            min[..tail.len()].copy_from_slice(tail);
            if u64::from_be_bytes(min) > self.view.config.record_budget as u64 {
                return Err(bad("partial length exceeds budget"));
            }
            return Ok(());
        }
        let mut prefix = b"PFWAL2".to_vec();
        prefix.extend(
            self.view
                .height
                .checked_add(1)
                .ok_or_else(|| bad("height overflow"))?
                .to_be_bytes(),
        );
        prefix.extend(self.view.id);
        let known = (tail.len() - 8).min(prefix.len());
        if prefix[..known] != tail[8..8 + known] {
            return Err(bad("invalid partial record header"));
        }
        let known_field = |offset: usize, field: &[u8]| {
            let available = tail.len().saturating_sub(offset).min(field.len());
            available == 0 || tail[offset..offset + available] == field[..available]
        };
        if !known_field(118, &self.view.prior.0.to_be_bytes())
            || !known_field(126, &self.view.prior.1)
        {
            return Err(bad("partial prior checkpoint"));
        }
        let total = u64::from_be_bytes(tail[..8].try_into().unwrap());
        let Some(&tag) = tail.get(174) else {
            return Ok(());
        };
        if tag > 1 || total < 220 + 96 * u64::from(tag) {
            return Err(bad("partial root option"));
        }
        let second = 175 + 48 * usize::from(tag);
        if tail.get(second).is_some_and(|t| *t != tag) {
            return Err(bad("inconsistent root options"));
        }
        let at = second + 1 + 48 * usize::from(tag);
        let available = tail.len().saturating_sub(at).min(4);
        let mut raw = [0; 4];
        if available > 0 {
            raw[..available].copy_from_slice(&tail[at..at + available]);
        }
        let end = (at + 4)
            .checked_add(u32::from_be_bytes(raw) as usize)
            .ok_or_else(|| bad("partial evidence length"))?;
        if end as u64 + 40 > total {
            return Err(bad("partial evidence exceeds record"));
        }
        if available < 4 {
            return Ok(());
        }
        if let Some(e) = tail.get(at + 4..end) {
            let b = (self.verify)(&self.view, e)?;
            let expected = codec::stage(&self.view, e, b, file, pos)?;
            if !expected.record.starts_with(tail) {
                return Err(bad("malformed complete length or damaged tail"));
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
        let mut view = self.view.snapshot();
        view.lease = Some(view.config.lease(&self.dir, self.witness.clone())?);
        Ok(view)
    }
    /// Verify, stage and durably publish the next evidence item.
    pub fn submit(&mut self, h: u64, id: Hash, e: &[u8]) -> Result<Tip> {
        if self.stopped {
            return Err(bad("writer stopped; reopen and reconcile"));
        }
        if e.len() > self.view.config.record_budget {
            return Err(bad("evidence budget"));
        }
        if h != 0
            && h == self.view.height
            && id == self.view.id
            && self.tip_evidence.as_deref() == Some(e)
        {
            // S13 still fences an unavailable or divergent witness. A retry
            // never advances it or re-executes the block.
            self.ready()?;
            return Ok((h, id));
        }
        if self.view.height.checked_add(1) != Some(h) {
            return Err(bad("stale height or gap"));
        }
        self.ready()?;
        let _interpreter = self.view.config.memory(self.view.config.stage_budget)?;
        let b = (self.verify)(&self.view, e)?;
        self.view.config.event("interpreter finished")?;
        let tip = (h, id);
        if (b.height, b.id) != tip {
            return Err(bad("claimed identity"));
        }
        let file = self.segments.last().unwrap().file.clone();
        let codec::Staged {
            view: next,
            record,
            patch,
        } = codec::stage(&self.view, e, b, file.clone(), self.offset)?;
        let end = self
            .offset
            .checked_add(record.len() as u64)
            .ok_or_else(|| bad("journal length"))?;
        disk_space(
            &self.dir,
            self.view
                .config
                .disk_reserve
                .saturating_add(record.len() as u64),
        )?;
        let retained = e.to_vec();
        self.view.config.event("tree staged")?;
        self.stopped = true;
        let mut written = 0;
        while written < record.len() {
            let n = match file.write_at(&record[written..], self.offset + written as u64) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            written += n;
            self.view.config.event("journal write")?;
        }
        self.view.config.event("journal append")?;
        file.sync_all()?;
        self.view.config.event("journal sync")?;
        if let Some(w) = &self.witness {
            w.advance((self.view.height, self.view.id), tip)?;
            self.view.config.event("witness advance")?
        }
        if self.compacting.upgrade().is_some() {
            self.overlay.extend(patch);
        } else {
            self.overlay.clear();
        }
        self.tip_evidence = Some(retained);
        self.view = next;
        self.offset = end;
        self.stopped = false;
        Ok(tip)
    }
    /// Pin a due cut and switch the journal under the exclusive writer barrier.
    pub fn begin_checkpoint(&mut self, reserve: u64) -> Result<Checkpoint> {
        self.ready()?;
        if self.compacting.upgrade().is_some()
            || self.view.height <= self.installed_height
            || self.view.prior.0 != self.view.height
        {
            return Err(bad("checkpoint requires certified cut"));
        }
        let guard = File::open(self.dir.join("archive"))?;
        guard.try_lock()?;
        let h = self
            .view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("segment height"))?;
        let cut = self.view.snapshot();
        let job = Arc::new(());
        self.overlay.clear();
        self.compacting = Arc::downgrade(&job);
        self.stopped = true;
        let active = self.segments.last().unwrap();
        if active.start == h {
            if self.offset != 0 || active.file.metadata()?.len() != 0 {
                return Err(bad("nonempty cut successor"));
            }
            active.file.sync_all()?;
            self.view.config.event("reused successor sync")?;
            pack::sync_dir(&self.dir.join("wal"), &self.view.config)?;
        } else {
            let successor = new_segment(&self.dir, h, &self.view.config)?;
            self.segments.push(successor);
            self.offset = 0;
        }
        self.view.config.event("segment switch")?;
        self.stopped = false;
        let origin = self.installed;
        Ok(Checkpoint {
            dir: self.dir.clone(),
            cut,
            session: self.session.clone(),
            base: self.base.snapshot(),
            commitment: self.commitment,
            guard,
            closed: self.segments[..self.segments.len() - 1].to_vec(),
            tip_evidence: self
                .tip_evidence
                .clone()
                .ok_or_else(|| bad("missing cut evidence"))?,
            job,
            reserve: reserve.max(self.view.config.disk_reserve),
            verify: self.verify.clone(),
            origin,
        })
    }
    /// Install a built generation, rebase the verified suffix and retire unleased files.
    pub fn finish_checkpoint(&mut self, packed: BuiltCheckpoint) -> Result<()> {
        self.ready()?;
        if !Arc::ptr_eq(&packed.session, &self.session)
            || packed.dir != self.dir
            || pack::pointer(&self.dir, "CURRENT")? != packed.origin
            || packed.cut.height > self.view.height
        {
            return Err(bad("stale checkpoint"));
        }
        let old_gen = Arc::downgrade(&self.view.generation);
        // Only changed paths enter this merge. A delete carries Tree::Empty.
        let _merge = self
            .view
            .config
            .memory(self.overlay.len().saturating_mul(384 * 160 + 128))?;
        let changes: Vec<_> = self
            .overlay
            .iter()
            .map(|(path, node)| (*path, node.clone()))
            .collect();
        let rebased = packed.view.tree.patch(&changes, 0)?;
        if rebased.digest() != self.view.root() {
            return Err(bad("rebased tip root"));
        }
        self.stopped = true;
        pack::install(&self.dir, packed.sum, &self.view.config)?;
        let old_tree = std::mem::replace(&mut self.view.tree, rebased);
        self.view.generation = packed.view.generation.clone();
        let old_base = std::mem::replace(&mut self.base, packed.view.snapshot());
        self.commitment = packed.commitment;
        self.installed = packed.sum;
        self.installed_height = packed.cut.height;
        if packed.origin != self.genesis && packed.origin != packed.sum {
            self.retired.push(Retired::Pack(
                old_gen,
                self.dir.join("gen").join(hex::encode(packed.origin)),
            ))
        }
        self.segments.retain(|s| {
            if s.start <= packed.cut.height {
                self.retired.push(Retired::Segment(
                    Arc::downgrade(&s.file),
                    segment_path(&self.dir, s.start),
                ));
                false
            } else {
                true
            }
        });
        let old_overlay = std::mem::take(&mut self.overlay);
        self.reclaim.retain(|job| !job.is_finished());
        self.reclaim.push(
            std::thread::Builder::new()
                .name("state-index-retire".into())
                .spawn(move || drop((old_tree, old_base, old_overlay, packed.cut)))?,
        );
        self.stopped = false;
        Ok(())
    }
    pub fn collect(&mut self) -> Result<()> {
        self.ready()?;
        for done in self.reclaim.drain(..) {
            done.join().map_err(|_| bad("index retirement failed"))?;
        }
        let c = &self.view.config;
        let mut i = 0;
        while i < self.retired.len() {
            let (path, is_dir) = match &self.retired[i] {
                Retired::Segment(w, p) if w.strong_count() == 0 => (p, false),
                Retired::Pack(w, p) if w.strong_count() == 0 => (p, true),
                _ => {
                    i += 1;
                    continue;
                }
            };
            if path.try_exists()? {
                let flags = libc::O_NOFOLLOW | if is_dir { libc::O_DIRECTORY } else { 0 };
                let lease = OpenOptions::new()
                    .read(true)
                    .custom_flags(flags)
                    .open(path)?;
                match lease.try_lock() {
                    Ok(()) => (),
                    Err(std::fs::TryLockError::WouldBlock) => {
                        i += 1;
                        continue;
                    }
                    Err(std::fs::TryLockError::Error(e)) => return Err(e),
                }
                if is_dir {
                    for name in ["rows", "manifest"] {
                        match rustix::fs::unlinkat(&lease, name, rustix::fs::AtFlags::empty()) {
                            Ok(()) => c.event("retired file unlink")?,
                            Err(rustix::io::Errno::NOENT) => (),
                            Err(e) => return Err(e.into()),
                        }
                    }
                    pack::sync_dir(path, c)?;
                    fs::remove_dir(path)?
                } else {
                    fs::remove_file(path)?
                }
            }
            c.event("retired unlink")?;
            pack::sync_dir(path.parent().unwrap(), c)?;
            self.retired.swap_remove(i);
        }
        Ok(())
    }
}
/// A cut can be written on a background thread while the writer accepts later blocks.
pub struct Checkpoint {
    session: Arc<()>,
    dir: PathBuf,
    cut: View,
    base: View,
    commitment: Sum,
    guard: File,
    closed: Vec<Segment>,
    tip_evidence: Vec<u8>,
    job: Arc<()>,
    verify: Arc<Verify>,
    reserve: u64,
    origin: Sum,
}
pub struct BuiltCheckpoint {
    session: Arc<()>,
    _job: Arc<()>,
    _guard: File,
    commitment: Sum,
    view: View,
    cut: View,
    dir: PathBuf,
    origin: Sum,
    sum: Sum,
}
// Only recovery with a witness needs a list of descendants. Spool their IDs so
// a lagging witness never requires an in-memory entry per historical height.
struct Ancestry {
    watched: Option<Tip>,
    found: bool,
    later: Option<File>,
    last: Option<u64>,
    config: Config,
}
impl Ancestry {
    fn new(dir: &Path, watched: Option<Tip>, c: &Config) -> Result<Self> {
        let mut a = Self {
            watched,
            found: false,
            later: watched.map(|_| tempfile::tempfile_in(dir)).transpose()?,
            last: None,
            config: c.clone(),
        };
        a.observe(0, c.parent)?;
        Ok(a)
    }
    fn observe(&mut self, h: u64, id: Hash) -> Result<()> {
        if let Some((w, expected)) = self.watched {
            if h == w {
                if id != expected {
                    return Err(bad("conflicting witness"));
                }
                self.found = true;
            } else if h > w && self.last != Some(h) {
                pack::write_all(
                    self.later.as_ref().unwrap(),
                    &id,
                    &self.config,
                    "ancestry spool write",
                )?;
            }
            self.last = Some(h);
        }
        Ok(())
    }
    fn require_found(&self) -> Result<()> {
        if self.watched.is_some() && !self.found {
            return Err(bad("witness requires authenticated repair"));
        }
        Ok(())
    }
    fn reconcile(&mut self, w: Option<&dyn Witness>, height: u64) -> Result<()> {
        self.require_found()?;
        if let (Some(w), Some(mut tip)) = (w, self.watched) {
            let ids = self.later.as_mut().unwrap();
            ids.rewind()?;
            while tip.0 < height {
                let mut id = [0; 48];
                std::io::Read::read_exact(ids, &mut id)?;
                let next = (tip.0 + 1, id);
                w.advance(tip, next)?;
                self.config.event("recovery witness advance")?;
                tip = next;
            }
            if w.current()? != tip {
                return Err(bad("witness changed during recovery"));
            }
        }
        Ok(())
    }
}
fn verified_record(
    parent: &View,
    verify: &Verify,
    bytes: &[u8],
    e: &[u8],
    file: Arc<File>,
    pos: u64,
) -> Result<View> {
    let staged = codec::stage(parent, e, verify(parent, e)?, file, pos)?;
    if bytes != staged.record {
        return Err(bad("WAL disagrees with independent execution"));
    }
    Ok(staged.view)
}
fn extend_archive(prior: Sum, first: u64, last: u64, len: u64, sum: Sum) -> Sum {
    let mut h = Sha256::new();
    h.update(b"PFARC1");
    h.update(prior);
    h.update(first.to_be_bytes());
    h.update(last.to_be_bytes());
    h.update(len.to_be_bytes());
    h.update(sum);
    h.finalize().into()
}
fn compare_cut(replay: &View, cut: &View) -> Result<()> {
    if replay.height != cut.height
        || replay.id != cut.id
        || replay.prior != (cut.height, cut.wrapped())
        || replay.version != cut.version
        || replay.root() != cut.root()
        || replay.rows != cut.rows
    {
        return Err(bad("replayed cut mismatch"));
    }
    replay.tree.compare_rows(&cut.tree, &cut.config, 0)
}
fn verify_archive(
    dir: &Path,
    mut replay: View,
    pack: &Pack,
    verify: &Verify,
    ancestry: &mut Ancestry,
) -> Result<()> {
    let tmp = tempfile::tempfile_in(dir)?;
    let file = Arc::new(tmp.try_clone()?);
    let mut offset = 0u64;
    let mut commitment = [0; 32];
    let mut tip = None;
    while replay.height < pack.view.height {
        let first = replay.height + 1;
        let mut archive = BufReader::new(File::open(
            dir.join("archive").join(format!("{first:016x}")),
        )?);
        let len = archive.get_ref().metadata()?.len();
        if len == 0 {
            return Err(bad("empty archive segment"));
        }
        let mut left = len;
        let mut sum = Sha256::new();
        while left > 0 {
            if replay.height == pack.view.height {
                return Err(bad("archive exceeds cut"));
            }
            let e = pack::read_blob(&mut archive, &mut left, replay.config.record_budget)?;
            sum.update(codec::length(e.len())?);
            sum.update(&e);
            let codec::Staged {
                view: next, record, ..
            } = codec::stage(&replay, &e, verify(&replay, &e)?, file.clone(), offset)?;
            disk_space(
                dir,
                replay
                    .config
                    .disk_reserve
                    .saturating_add(record.len() as u64),
            )?;
            pack::write_all(
                &tmp,
                &record,
                &replay.config,
                "archive replay scratch write",
            )?;
            offset = offset
                .checked_add(record.len() as u64)
                .ok_or_else(|| bad("replay overflow"))?;
            ancestry.observe(next.height, next.id)?;
            replay = next;
            tip = Some(e);
        }
        pack::eof(&mut archive)?;
        commitment = extend_archive(commitment, first, replay.height, len, sum.finalize().into());
    }
    if commitment != pack.commitment || tip != pack.tip_evidence {
        return Err(bad("archive commitment or tip evidence"));
    }
    compare_cut(&replay, &pack.view)
}
pub(crate) fn disk_space(dir: &Path, required: u64) -> Result<()> {
    let s = rustix::fs::statvfs(dir)?;
    if s.f_bavail.saturating_mul(s.f_frsize) < required {
        return Err(io::ErrorKind::StorageFull.into());
    }
    Ok(())
}
fn install_archive(tmp: &Path, path: &Path, c: &Config) -> Result<()> {
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        tmp,
        rustix::fs::CWD,
        path,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => c.event("archive rename")?,
        Err(rustix::io::Errno::EXIST) => {
            use std::io::Read;
            let mut a = File::open(tmp)?;
            let mut b = File::open(path)?;
            let mut left = a.metadata()?.len();
            if left != b.metadata()?.len() {
                return Err(bad("orphan archive length"));
            }
            let mut x = [0; 8192];
            let mut y = [0; 8192];
            while left > 0 {
                let n = left.min(8192) as usize;
                a.read_exact(&mut x[..n])?;
                b.read_exact(&mut y[..n])?;
                if x[..n] != y[..n] {
                    return Err(bad("conflicting orphan archive"));
                }
                left -= n as u64;
            }
            b.sync_all()?;
            c.event("reused archive sync")?;
        }
        Err(e) => return Err(e.into()),
    }
    pack::sync_dir(path.parent().unwrap(), c)
}
impl Checkpoint {
    pub fn build(self) -> Result<BuiltCheckpoint> {
        let c = &self.cut.config;
        let tmp = tempfile::tempdir_in(self.dir.join("gen"))?;
        let _buffers = c.memory(c.record_budget.saturating_mul(3).saturating_add(4 << 20))?;
        let mut commitment = self.commitment;
        let mut replay = self.base;
        for segment in self.closed {
            if replay.height.checked_add(1) != Some(segment.start) {
                return Err(bad("closed segment gap"));
            }
            let end = segment.file.metadata()?.len();
            if end == 0 {
                return Err(bad("empty closed WAL"));
            }
            let archive_tmp = tmp.path().join("evidence.tmp");
            let mut archive = Output::new(&archive_tmp, c)?;
            let mut pos = 0;
            while pos < end {
                let mut head = [0; 8];
                segment.file.read_exact_at(&mut head, pos)?;
                let n = u64::from_be_bytes(head);
                if n < 220 || n > c.record_budget as u64 || n > end - pos {
                    return Err(bad("closed WAL framing"));
                }
                let mut record = vec![0; n as usize];
                segment.file.read_exact_at(&mut record, pos)?;
                let e = codec::evidence(&record)?;
                replay = verified_record(
                    &replay,
                    &*self.verify,
                    &record,
                    e,
                    segment.file.clone(),
                    pos,
                )?;
                disk_space(&self.dir, self.reserve.saturating_add(4 + e.len() as u64))?;
                archive.blob(e)?;
                if replay.height == self.cut.height && e != self.tip_evidence {
                    return Err(bad("cut evidence mismatch"));
                }
                pos += n;
            }
            let (len, sum) = archive.finish()?;
            let path = self
                .dir
                .join("archive")
                .join(format!("{:016x}", segment.start));
            install_archive(&archive_tmp, &path, c)?;
            if archive_tmp.try_exists()? {
                fs::remove_file(archive_tmp)?;
                c.event("orphan comparison temp unlink")?;
            }
            commitment = extend_archive(commitment, segment.start, replay.height, len, sum);
        }
        compare_cut(&replay, &self.cut)?;
        drop(replay);
        let mut rows_bytes = 0u64;
        self.cut.tree.visit(&mut |r| {
            rows_bytes = rows_bytes
                .checked_add(8 + r.key.len() as u64 + u64::from(r.len))
                .ok_or_else(|| bad("rows size"))?;
            Ok(())
        })?;
        disk_space(&self.dir, self.reserve.saturating_add(rows_bytes))?;
        let mut rows = Output::new(&tmp.path().join("rows"), c)?;
        rows.reserve(rows_bytes)?;
        self.cut.tree.visit(&mut |r| {
            let v = r.read(c)?;
            rows.blob(&r.key)?;
            rows.blob(&codec::seal(c, &r.key, &v)?)
        })?;
        let sum = pack::finish(
            &self.dir,
            tmp,
            &self.cut,
            rows.finish()?,
            commitment,
            Some(&self.tip_evidence),
        )?;
        let packed = Pack::open(&self.dir, sum, c.clone())?;
        compare_cut(&packed.view, &self.cut)?;
        Ok(BuiltCheckpoint {
            session: self.session,
            _job: self.job,
            _guard: self.guard,
            commitment,
            view: packed.view,
            cut: self.cut,
            dir: self.dir,
            origin: self.origin,
            sum,
        })
    }
}
