mod checkpoint_copy;
mod publication;
use super::*;
use crate::resources::StoreFile;
use pack::{Output, Pack, Sum};
pub use publication::Publication;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Seek},
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, Weak},
};
use tree::{Row, Tree};
pub(crate) type Verify = dyn Fn(&View, &[u8]) -> Result<Block> + Send + Sync;
#[derive(Clone)]
struct Segment {
    start: u64,
    file: Arc<StoreFile>,
}
fn segment_path(dir: &Path, h: u64) -> PathBuf {
    dir.join("wal").join(format!("{h:016x}"))
}
fn wal_extent(c: &Config) -> u64 {
    (c.record_budget as u64).min(16 << 20)
}
// Reserve contiguous extents without extending logical EOF. If the free-space
// margin cannot cover slack, admit just the actual append. Filesystems without
// KEEP_SIZE still retain the original write/fsync path.
fn reserve_wal(dir: &Path, file: &File, c: &Config, allocated: u64, required: u64) -> Result<u64> {
    let extent = wal_extent(c);
    let target = required.max(1).div_ceil(extent).saturating_mul(extent);
    let target = match disk_space(dir, c.disk_reserve.saturating_add(target - allocated)) {
        Ok(()) => target,
        Err(e) if e.kind() == io::ErrorKind::StorageFull => {
            disk_space(dir, c.disk_reserve.saturating_add(required - allocated))?;
            required
        }
        Err(e) => return Err(e),
    };
    if target == allocated {
        return Ok(allocated);
    }
    match rustix::fs::fallocate(
        file,
        rustix::fs::FallocateFlags::KEEP_SIZE,
        allocated,
        target - allocated,
    ) {
        Ok(()) => {
            c.event("WAL extent reserve")?;
            Ok(target)
        }
        Err(rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS) => Ok(required),
        Err(e) => Err(e.into()),
    }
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
    reserve_wal(dir, &file, c, 0, 0)?;
    let file = StoreFile::shared(file)?;
    file.sync_all()?;
    c.event("segment create sync")?;
    pack::sync_dir(&dir.join("wal"), c)?;
    Ok(Segment {
        start: h,
        file: Arc::new(file),
    })
}
fn unsorted_origin(
    rows: impl Iterator<Item = (Vec<u8>, Vec<u8>)>,
    output: &mut Output<'_>,
    dir: &Path,
    c: &Config,
) -> Result<(Tree, u64, u64)> {
    let mut leaves = Vec::new();
    let scratch = tempfile::tempfile_in(dir)?;
    let source = Arc::new(StoreFile::Plain(scratch.try_clone()?));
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
            disk_space(dir, c.disk_reserve.saturating_add(available as u64 * 2))?;
        }
        available -= need;
        rows_bytes = rows_bytes
            .checked_add(57 + k.len() as u64 + v.len() as u64)
            .ok_or_else(|| bad("genesis size"))?;
        let sealed = codec::seal(c, &k, &v)?;
        let len = u32::try_from(sealed.len()).map_err(|_| bad("sealed length"))?;
        pack::write_all(&scratch, &sealed, c, "origin scratch write")?;
        let row = Row::new(k, digest::hash(2, &[&v]), source.clone(), pos, len);
        pos = pos
            .checked_add(u64::from(len))
            .ok_or_else(|| bad("origin size"))?;
        leaves.push(Arc::new(row));
    }
    drop(growth);
    disk_space(dir, c.disk_reserve.saturating_add(rows_bytes))?;
    output.reserve(rows_bytes)?;
    leaves.par_sort_unstable_by_key(|r| r.path);
    for r in &leaves {
        let mut bytes = vec![0; r.len as usize];
        source.read_exact_at(&mut bytes, r.offset)?;
        output.blob(&r.key)?;
        output.blob(&bytes)?
    }
    if leaves.windows(2).any(|p| p[0].path >= p[1].path) {
        return Err(bad("genesis order or collision"));
    }
    Ok((
        Tree::build_budgeted(&leaves, c)?,
        leaves.len() as u64,
        rows_bytes,
    ))
}
fn sorted_origin(
    mut rows: impl Iterator<Item = (Vec<u8>, Vec<u8>)>,
    output: &mut Output<'_>,
    path: &Path,
    c: &Config,
) -> Result<(Tree, u64, u64)> {
    let file = Arc::new(StoreFile::Plain(File::open(path)?));
    let mut index = tree::PackIndex::new(rows.size_hint().0 as u64, c)?;
    let mut count = 0;
    let mut pos = 0u64;
    let _input = c.memory(2 << 20)?;
    loop {
        let mut input = Vec::new();
        let mut bytes = 0usize;
        let mut _large_row = None;
        for (k, v) in rows.by_ref() {
            let n = codec::checked(codec::checked(k.len(), v.len())?, 57)?;
            if n > c.record_budget {
                return Err(bad("genesis row budget"));
            }
            bytes = codec::checked(bytes, n)?;
            if bytes > 1 << 20 {
                _large_row = Some(c.memory(n)?);
            }
            input.push((k, v));
            if bytes >= 1 << 20 || input.len() == 4096 {
                break;
            }
        }
        if input.is_empty() {
            break;
        }
        let _batch = c.memory(
            bytes
                .saturating_mul(2)
                .saturating_add(input.len().saturating_mul(512)),
        )?;
        disk_space(path, c.disk_reserve.saturating_add(bytes as u64))?;
        let sealed = input
            .into_par_iter()
            .map(|(k, v)| {
                let sealed = codec::seal(c, &k, &v)?;
                let row = Row::new(
                    k,
                    digest::hash(2, &[&v]),
                    file.clone(),
                    0,
                    sealed.len() as u32,
                );
                Ok((row, sealed))
            })
            .collect::<Result<Vec<_>>>()?;
        for (mut row, seal) in sealed {
            row.offset = pos
                .checked_add(8 + row.key.len() as u64)
                .ok_or_else(|| bad("genesis size"))?;
            pos = row
                .offset
                .checked_add(u64::from(row.len))
                .ok_or_else(|| bad("genesis size"))?;
            output.blob(&row.key)?;
            output.blob(&seal)?;
            index.push(Arc::new(row), c)?;
            count += 1;
        }
    }
    Ok((index.finish(count, c)?, count, pos))
}
/// Exclusive writer. Readers can be sent independent snapshots on other threads.
pub struct Engine {
    dir: PathBuf,
    _lock: StoreFile,
    parked: bool,
    // A held inode prevents reuse while a parked process can still reference it.
    writer_generation: Option<File>,
    // Length of every live WAL segment when this handle last parked.
    parked_wal: Option<Vec<(u64, i64, i64)>>,
    session: Arc<()>,
    view: View,
    genesis: Sum,
    verify: Arc<Verify>,
    witness: Option<Arc<dyn Witness>>,
    stopped: bool,
    segments: Vec<Segment>,
    offset: u64,
    reserved_end: u64,
    // The expected checksum comes from independently verified or locally staged bytes.
    tip_record: Option<TipRecord>,
    segment_sums: BTreeMap<u64, Sha256>,
    installed: Sum,
    installed_height: u64,
    base: View,
    commitment: Sum,
    tip_evidence: Option<Vec<u8>>,
    compacting: Weak<()>,
    overlay: Overlay,
    reclaim: Vec<std::thread::JoinHandle<()>>,
    retired: Vec<Retired>,
}
struct TipRecord {
    segment: u64,
    offset: u64,
    length: u64,
    checksum: Sum,
}
impl TipRecord {
    fn new(segment: u64, offset: u64, record: &[u8]) -> Result<Self> {
        let checksum: Sum = record
            .len()
            .checked_sub(32)
            .and_then(|start| record.get(start..))
            .and_then(|tail| tail.try_into().ok())
            .ok_or_else(|| bad("short WAL record checksum"))?;
        Ok(Self {
            segment,
            offset,
            length: record.len() as u64,
            checksum,
        })
    }
    fn verify(&self, dir: &Path) -> Result<()> {
        let mut f = File::open(segment_path(dir, self.segment))?;
        if f.metadata()?.len() != self.offset + self.length {
            return Err(bad("durable tip segment length"));
        }
        f.seek(io::SeekFrom::Start(self.offset))?;
        let mut digest = Sha256::new();
        let len = self.length - 32;
        if io::copy(&mut (&mut f).take(len), &mut digest)? != len
            || digest.finalize().as_slice() != self.checksum
        {
            return Err(bad("durable tip record checksum"));
        }
        let mut trailer = [0; 32];
        f.read_exact(&mut trailer)?;
        if trailer != self.checksum {
            return Err(bad("durable tip checksum trailer"));
        }
        pack::eof(&mut f)
    }
}
enum Retired {
    Segment(Weak<StoreFile>, PathBuf),
    Pack(Weak<pack::Generation>, PathBuf),
}
impl Drop for Engine {
    fn drop(&mut self) {
        // A reopened writer can collect old segments immediately. Finish releasing
        // our own background cut leases before handing the writer lock to it.
        for worker in self.reclaim.drain(..) {
            let _ = worker.join();
        }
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
        let (tree, count, rows_bytes) = if sorted {
            sorted_origin(rows, &mut output, &tmp.path().join("rows"), &c)?
        } else {
            unsorted_origin(rows, &mut output, build.path(), &c)?
        };
        let view = View {
            lease: None,
            cache: None,
            bare: tree.digest(),
            tree,
            rows: count,
            packed_bytes: rows_bytes,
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
        let (sum, _) = pack::finish(build.path(), tmp, &view, output.finish()?, [0; 32], None)?;
        drop(view);
        pack::write_file(&build.path().join("GENESIS"), &sum, &c)?;
        new_segment(build.path(), 1, &c)?;
        pack::install(build.path(), sum, &c)?;
        Self::open(build.path(), Arc::unwrap_or_clone(c), verify, witness)?
            .publish_new(dir, "origin rename")
    }
    /// The fully verified writer keeps its lock and all authenticated file
    /// descriptions across the no-replace rename. Only retirement paths move.
    pub(crate) fn publish_new(mut self, dest: &Path, event: &'static str) -> Result<Self> {
        let parent = dest.parent().ok_or_else(|| bad("destination parent"))?;
        for retired in &mut self.retired {
            let path = match retired {
                Retired::Segment(_, p) | Retired::Pack(_, p) => p,
            };
            *path = dest.join(
                path.strip_prefix(&self.dir)
                    .map_err(|_| bad("retired path outside store"))?,
            );
        }
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            &self.dir,
            rustix::fs::CWD,
            dest,
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        self.dir = dest.into();
        self.view.config.event(event)?;
        pack::sync_dir(parent, &self.view.config)?;
        Ok(self)
    }
    pub fn open(
        dir: &Path,
        c: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        Self::open_locked(dir, File::open(dir)?, c, verify, witness, false)
    }

    /// Wait for a cooperating node process to finish its engine operation.
    pub fn open_wait(
        dir: &Path,
        c: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        Self::open_locked(dir, File::open(dir)?, c, verify, witness, true)
    }

    fn open_locked(
        dir: &Path,
        lock: File,
        c: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
        wait: bool,
    ) -> Result<Self> {
        let lock = if wait {
            StoreFile::exclusive_wait(lock)?
        } else {
            StoreFile::exclusive(lock)?
        };
        // Invalidate any other process's parked writer before opening WAL files.
        match fs::remove_file(dir.join("PARKED")) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        for name in ["gen", "wal", "archive"] {
            if !fs::symlink_metadata(dir.join(name))?.is_dir() {
                return Err(bad("invalid store directory"));
            }
        }
        let c = Arc::new(c);
        let genesis = pack::pointer(dir, "GENESIS")?;
        let current = pack::pointer(dir, "CURRENT")?;
        // Abort leftovers can fill the volume needed by archive recovery.
        // CURRENT can only name a digest. Neither type of temp is selectable.
        remove_temps(dir, false, &c)?;
        let guard = File::open(dir.join("archive"))?;
        let staging = match StoreFile::exclusive(guard) {
            Ok(guard) => Some(guard),
            Err(fs::TryLockError::WouldBlock) => None, // a previous writer's build is still alive
            Err(fs::TryLockError::Error(error)) => return Err(error),
        };
        if staging.is_some() {
            remove_temps(&dir.join("gen"), true, &c)?;
        }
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
        let Some((&last, _)) = names.last_key_value() else {
            return Err(bad("missing cut successor"));
        };
        let mut db = Self {
            dir: dir.into(),
            _lock: lock,
            parked: false,
            writer_generation: None,
            parked_wal: None,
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
            reserved_end: 0,
            tip_record: None,
            segment_sums: BTreeMap::new(),
            installed: current,
            installed_height,
            tip_evidence: pack.tip_evidence,
            compacting: Weak::new(),
            overlay: Overlay::default(),
            reclaim: vec![],
            retired,
        };
        db.track_index();
        for (h, p) in names {
            if db.view.height.checked_add(1) != Some(h) {
                return Err(bad("interior segment gap"));
            }
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(p)?;
            let file = Arc::new(StoreFile::shared(file)?);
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
        if staging.is_some() {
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
    fn track_index(&self) {
        self.view.config.set_index_rows(self.view.rows);
    }
    /// Engine-owned memory currently charged against [`Limits::resident`].
    pub fn memory_usage(&self) -> MemoryUsage {
        self.view.config.memory_usage()
    }
    /// Report the bytes of decoded state the host keeps resident for this
    /// engine. They count against [`Limits::resident`] until replaced, so a
    /// host whose state outgrows the budget fails its next reservation.
    pub fn set_host_state_bytes(&self, bytes: usize) {
        self.view.config.set_host_state_bytes(bytes);
    }
    /// The engine's configuration. Its clones share this engine's memory
    /// accounting.
    pub fn config(&self) -> &Config {
        &self.view.config
    }
    /// Height of the installed checkpoint generation.
    pub fn installed_manifest(&self) -> [u8; 32] {
        self.installed
    }

    pub fn installed_height(&self) -> u64 {
        self.installed_height
    }

    /// Evidence of the published view. A checked but torn WAL suffix never advances this value.
    pub fn tip_evidence(&self) -> Option<&[u8]> {
        self.tip_evidence.as_deref()
    }

    /// Stream the installed archive against the commitment of the already verified pack.
    /// The caller publishes its staged output only after this method returns successfully.
    pub fn copy_checkpoint_evidence(
        &self,
        mut copy: impl FnMut(u64, &[u8]) -> Result<()>,
    ) -> Result<()> {
        self.verify_durable_tip()?;
        let mut height = 0;
        let mut commitment = [0; 32];
        while height < self.installed_height {
            let first = height + 1;
            let path = self.dir.join("archive").join(format!("{first:016x}"));
            let mut input = BufReader::new(File::open(path)?);
            let len = input.get_ref().metadata()?.len();
            if len == 0 {
                return Err(bad("empty checkpoint archive"));
            }
            let mut remaining = len;
            let mut digest = Sha256::new();
            while remaining > 0 {
                if height == self.installed_height {
                    return Err(bad("archive exceeds cut"));
                }
                let bytes =
                    pack::read_blob(&mut input, &mut remaining, self.view.config.record_budget)?;
                digest.update(codec::length(bytes.len())?);
                digest.update(&bytes);
                height += 1;
                copy(height, &bytes)?;
            }
            pack::eof(&mut input)?;
            commitment = extend_archive(commitment, first, height, len, digest.finalize().into());
        }
        if commitment != self.commitment {
            return Err(bad("checkpoint archive commitment mismatch"));
        }
        Ok(())
    }

    /// Fully replay the installed archive, including when open used a trusted anchor.
    pub fn scrub_archive(&self) -> Result<()> {
        self.visit_checkpoint_evidence(|_, _| Ok(()))
    }

    /// Stream the evidence for an installed cut during independent archive replay.
    /// Publish the destination only after the entire replay succeeds.
    pub fn visit_checkpoint_evidence(
        &self,
        visit: impl Fn(u64, &[u8]) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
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
        let verifier = self.verify.clone();
        verify_archive(
            &self.dir,
            origin.view,
            &pack,
            &move |parent, bytes| {
                let block = verifier(parent, bytes)?;
                visit(block.height, bytes)?;
                Ok(block)
            },
            &mut ancestry,
        )
    }
    fn scan(
        &mut self,
        file: Arc<StoreFile>,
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
                    let tip_record = TipRecord::new(first, pos, &record)?;
                    self.segment_sums.entry(first).or_default().update(&record);
                    self.tip_record = Some(tip_record);
                    self.view = view;
                    self.track_index();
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
                    let Some(watched) = ancestry.watched else {
                        return Err(error);
                    };
                    let damage = DamagedAppend {
                        verified_tip: (self.view.height, self.view.id),
                        segment_first: first,
                        offset: pos,
                        length: bytes,
                        sha256: Sha256::digest(&record).into(),
                    };
                    if !w.confirm_damaged_append(&damage)? || w.current()? != watched {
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
    fn check_partial(&self, tail: &[u8], file: Arc<StoreFile>, pos: u64) -> Result<()> {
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
        let total = u64::from_be_bytes(
            tail[..8]
                .try_into()
                .map_err(|_| bad("short partial WAL header"))?,
        );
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
            let expected = codec::stage(&self.view, e, &*self.verify, None, file, pos)?;
            if !expected.record.starts_with(tail) {
                return Err(bad("malformed complete length or damaged tail"));
            }
        }
        Ok(())
    }
    /// Retain the verified in-memory state, but yield the writer lock between
    /// node operations so the RPC and validator processes can share a store.
    pub fn park_writer(&mut self) -> Result<()> {
        let result = (|| {
            self.ready()?;
            for worker in self.reclaim.drain(..) {
                worker.join().map_err(|_| bad("index retirement failed"))?;
            }
            use std::os::unix::fs::MetadataExt;
            if self.writer_generation.is_none() {
                self.writer_generation = Some(File::create_new(self.dir.join("PARKED"))?);
            }
            self.parked_wal = Some(
                self.segments
                    .iter()
                    .map(|segment| {
                        let meta = segment.file.metadata()?;
                        Ok((meta.len(), meta.mtime(), meta.mtime_nsec()))
                    })
                    .collect::<Result<_>>()?,
            );
            Ok(())
        })();
        if result.is_err() {
            self.parked_wal = None;
        }
        // Even a stopped writer must release the lease so recovery can open it.
        self.stopped |= result.is_err();
        self._lock.unlock()?;
        self.parked = true;
        result
    }

    /// Return false with the lease released if the cached state needs a reopen.
    ///
    /// Another handle that opens the store removes `PARKED`. If that handle
    /// wrote nothing, so the installed generation, every live WAL segment and
    /// the tip record are exactly what this handle parked, this handle claims
    /// the lease again and keeps its verified state. Any difference on disk
    /// still stops this handle and requires a full open.
    pub fn resume_writer(&mut self) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        if !self.parked {
            return Err(bad("writer was not parked"));
        }
        if self.stopped {
            return Ok(false);
        }
        self._lock.lock()?;
        let generation_matches = (|| {
            let held = self
                .writer_generation
                .as_ref()
                .ok_or_else(|| bad("missing writer generation"))?
                .metadata()?;
            match fs::symlink_metadata(self.dir.join("PARKED")) {
                Ok(m) => Ok(m.is_file() && (m.dev(), m.ino()) == (held.dev(), held.ino())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        })();
        let resumed = match generation_matches {
            // Any failed check means the store may have changed: reopen.
            Ok(false) => Ok(self.reclaim_unchanged().unwrap_or(false)),
            other => other,
        };
        if matches!(resumed, Ok(true)) {
            self.parked = false;
        } else {
            self._lock.unlock()?;
            self.stopped = matches!(resumed, Ok(false));
        }
        resumed
    }

    /// With the writer lock held, take the lease back from a handle that left
    /// the durable state untouched. Removing its `PARKED` invalidates it, as open does.
    fn reclaim_unchanged(&mut self) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let Some(parked) = &self.parked_wal else {
            return Ok(false);
        };
        self.check_durable_tip()?;
        let mut live = 0;
        for entry in fs::read_dir(self.dir.join("wal"))? {
            let name = entry?.file_name();
            let Some(h) = name.to_str().and_then(|n| u64::from_str_radix(n, 16).ok()) else {
                return Ok(false);
            };
            live += usize::from(h > self.installed_height);
        }
        if live != self.segments.len() || parked.len() != self.segments.len() {
            return Ok(false);
        }
        for (segment, (len, mtime, mtime_nsec)) in self.segments.iter().zip(parked) {
            let held = segment.file.metadata()?;
            let named = fs::symlink_metadata(segment_path(&self.dir, segment.start))?;
            if !named.is_file()
                || (named.dev(), named.ino()) != (held.dev(), held.ino())
                || named.len() != *len
                || (named.mtime(), named.mtime_nsec()) != (*mtime, *mtime_nsec)
            {
                return Ok(false);
            }
        }
        match fs::remove_file(self.dir.join("PARKED")) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        // The next park publishes a fresh generation for this handle.
        self.writer_generation = None;
        Ok(true)
    }

    fn active_segment(&self) -> Result<&Segment> {
        self.segments
            .last()
            .ok_or_else(|| bad("missing open WAL segment"))
    }
    fn ready(&self) -> Result<()> {
        if self.parked {
            return Err(bad("writer is parked"));
        }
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
    /// Freshly authenticate the installed manifest and the published tip record
    /// against the verified writer state. Return height, block ID and wrapped
    /// root. An open view alone does not re-read either durable artifact.
    /// Historical records and packed row contents are verified at open and
    /// individually authenticated when read. This is not an archive scrub.
    pub fn verify_durable_tip(&self) -> Result<(u64, Hash, Hash)> {
        self.ready()?;
        self.check_durable_tip()?;
        Ok((self.view.height, self.view.id, self.view.wrapped()))
    }
    fn check_durable_tip(&self) -> Result<()> {
        if pack::pointer(&self.dir, "GENESIS")? != self.genesis
            || pack::pointer(&self.dir, "CURRENT")? != self.installed
        {
            return Err(bad("durable generation pointer changed"));
        }
        let path = self.dir.join("gen").join(hex::encode(self.installed));
        let manifest = File::open(path.join("manifest"))?;
        let limit = pack::FIXED
            .saturating_add(4)
            .saturating_add(self.view.config.record_budget) as u64;
        let mut digest = Sha256::new();
        let bytes = io::copy(&mut manifest.take(limit.saturating_add(1)), &mut digest)?;
        if bytes > limit || digest.finalize().as_slice() != self.installed {
            return Err(bad("durable generation manifest changed"));
        }
        if fs::metadata(path.join("rows"))?.len() != self.base.packed_bytes {
            return Err(bad("durable generation rows length"));
        }
        let segment = self.active_segment()?;
        if fs::metadata(segment_path(&self.dir, segment.start))?.len() != self.offset {
            return Err(bad("durable active WAL length"));
        }
        if self.view.height > self.installed_height {
            self.tip_record
                .as_ref()
                .ok_or_else(|| bad("missing durable tip location"))?
                .verify(&self.dir)?;
        }
        Ok(())
    }
    /// Compute an unsigned candidate's wrapped root by staging only its changed
    /// paths. No WAL, witness, published view or retry evidence is modified.
    /// Only submit can publish, after independently verifying block evidence.
    pub fn preview_wrapped_root(&self, version: u32, changes: Vec<Change>) -> Result<Hash> {
        self.ready()?;
        let height = self
            .view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("height overflow"))?;
        // No block ID exists yet. This private stage is dropped before return,
        // so its temporary locations and unsigned envelope never reach disk.
        let candidate = |parent: &View, _: &[u8]| {
            Ok(Block {
                height,
                parent: parent.id(),
                id: [0; 48],
                version,
                prior: parent.checkpoint(),
                due: false,
                signed_root: None,
                receipts: vec![],
                changes,
            })
        };
        let wal = self.active_segment()?;
        Ok(codec::stage(
            &self.view,
            &[],
            candidate,
            None,
            wal.file.clone(),
            self.offset,
        )?
        .view
        .wrapped())
    }

    /// Stage the complete envelope before another store commits its half.
    pub fn preflight(&self, evidence: &[u8], block: Block) -> Result<usize> {
        self.ready()?;
        let wal = self.active_segment()?;
        let staged = codec::stage(
            &self.view,
            evidence,
            |_, _| Ok(block),
            None,
            wal.file.clone(),
            self.offset,
        )?;
        Ok(staged.record.len())
    }

    /// Verify, stage and durably publish the next evidence item.
    pub fn submit(&mut self, h: u64, id: Hash, e: &[u8]) -> Result<Tip> {
        self.publish(h, id, e, None)
    }
    /// [`Engine::submit`] for a host that holds decoded state for the engine.
    /// `host_bytes` is what the host will hold once this block is published.
    /// The block is refused with nothing written when it grows engine-owned
    /// memory and would leave no room for the next stage reservation. An
    /// empty or shrinking block is never refused here. On success the report
    /// is replaced, as by [`Engine::set_host_state_bytes`].
    pub fn submit_with_host_state(
        &mut self,
        h: u64,
        id: Hash,
        e: &[u8],
        host_bytes: usize,
    ) -> Result<Tip> {
        self.publish(h, id, e, Some(host_bytes))
    }
    fn publish(&mut self, h: u64, id: Hash, e: &[u8], host: Option<usize>) -> Result<Tip> {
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
        let tip = (h, id);
        let active = self.active_segment()?;
        let active_start = active.start;
        let file = active.file.clone();
        let codec::Staged {
            view: next,
            record,
            patch,
        } = codec::stage(
            &self.view,
            e,
            &*self.verify,
            Some(tip),
            file.clone(),
            self.offset,
        )?;
        // Every edit of this block is retained while a checkpoint is in
        // flight, a delete as much as an insert. Check the memory this block
        // leaves charged before any byte of it is durable.
        let compacting = self.compacting.upgrade().is_some();
        let retained = if compacting {
            let overlay = self.overlay.lock().unwrap_or_else(PoisonError::into_inner);
            let added = patch
                .iter()
                .filter(|(path, _)| !overlay.contains_key(path))
                .count();
            overlay.len().saturating_add(added)
        } else {
            0
        };
        self.view
            .config
            .publication_fits(next.rows, retained, host)?;
        let tip_record = TipRecord::new(active_start, self.offset, &record)?;
        let end = self
            .offset
            .checked_add(record.len() as u64)
            .ok_or_else(|| bad("journal length"))?;
        if end > self.reserved_end {
            self.reserved_end = reserve_wal(
                &self.dir,
                &file,
                &self.view.config,
                self.offset.max(self.reserved_end),
                end,
            )?;
        } else {
            disk_space(&self.dir, self.view.config.disk_reserve)?;
        }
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
        {
            let mut overlay = self.overlay.lock().unwrap_or_else(PoisonError::into_inner);
            if compacting {
                overlay.extend(patch);
            } else {
                overlay.clear();
            }
            self.view.config.set_overlay_entries(overlay.len());
        }
        if let Some(host) = host {
            self.view.config.set_host_state_bytes(host);
        }
        self.segment_sums
            .entry(active_start)
            .or_default()
            .update(&record);
        self.tip_record = Some(tip_record);
        self.tip_evidence = Some(retained);
        self.view = next;
        self.track_index();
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
        let guard = StoreFile::exclusive(File::open(self.dir.join("archive"))?)?;
        let h = self
            .view
            .height
            .checked_add(1)
            .ok_or_else(|| bad("segment height"))?;
        let cut = self.view.snapshot();
        let job = Arc::new(());
        self.overlay = Overlay::default();
        self.view.config.set_overlay_entries(0);
        self.compacting = Arc::downgrade(&job);
        let _ = self.active_segment()?;
        self.stopped = true;
        let active = self.active_segment()?;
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
            self.reserved_end = 0;
        }
        self.view.config.event("segment switch")?;
        self.stopped = false;
        let origin = self.installed;
        Ok(Checkpoint {
            overlay: self.overlay.clone(),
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
        // Reject an over-budget late rebase before draining it or replacing
        // CURRENT. The live tip and journal remain authoritative for a fresh cut.
        if self
            .overlay
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
            > self.view.config.work.final_paths
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "checkpoint late path budget",
            ));
        }
        let old_gen = Arc::downgrade(&self.view.generation);
        let rebased = merge_overlay(&packed.rebased, &self.overlay, &self.view.config)?;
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
        self.segment_sums.retain(|&h, _| h > packed.cut.height);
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
    pub fn take_index_retirement(&mut self) -> impl FnOnce() -> Result<()> + use<> {
        let workers = std::mem::take(&mut self.reclaim);
        move || {
            if workers.is_empty() {
                return Ok(());
            }
            for worker in workers {
                worker.join().map_err(|_| bad("index retirement failed"))?;
            }
            // glibc can retain free pages in worker arenas. Return them after the
            // retired index is gone, outside the writer and publication barriers.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            // SAFETY: malloc_trim takes a padding size and accepts concurrent allocations.
            unsafe {
                libc::malloc_trim(0);
            }
            Ok(())
        }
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
                let lease = match StoreFile::exclusive(lease) {
                    Ok(lease) => lease,
                    Err(std::fs::TryLockError::WouldBlock) => {
                        i += 1;
                        continue;
                    }
                    Err(std::fs::TryLockError::Error(e)) => return Err(e),
                };
                if is_dir {
                    for name in ["rows", "manifest"] {
                        match rustix::fs::unlinkat(&*lease, name, rustix::fs::AtFlags::empty()) {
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
            let parent = path
                .parent()
                .ok_or_else(|| bad("retired path missing parent"))?;
            pack::sync_dir(parent, c)?;
            self.retired.swap_remove(i);
        }
        Ok(())
    }
}
/// A cut can be written on a background thread while the writer accepts later blocks.
pub struct Checkpoint {
    overlay: Overlay,
    session: Arc<()>,
    dir: PathBuf,
    cut: View,
    base: View,
    commitment: Sum,
    guard: StoreFile,
    closed: Vec<Segment>,
    tip_evidence: Vec<u8>,
    job: Arc<()>,
    verify: Arc<Verify>,
    reserve: u64,
    origin: Sum,
}
pub struct BuiltCheckpoint {
    rebased: Tree,
    session: Arc<()>,
    _job: Arc<()>,
    _guard: StoreFile,
    commitment: Sum,
    view: View,
    cut: View,
    dir: PathBuf,
    origin: Sum,
    sum: Sum,
}
impl BuiltCheckpoint {
    pub fn manifest_digest(&self) -> [u8; 32] {
        self.sum
    }
}

type Overlay = Arc<Mutex<BTreeMap<Hash, Tree>>>;
fn merge_overlay(tree: &Tree, overlay: &Overlay, c: &Config) -> Result<Tree> {
    // Only changed paths enter this merge. A delete carries Tree::Empty.
    // The drained entries leave the retained charge here and are covered by
    // the reservation below until they are merged.
    let changes = {
        let mut retained = overlay.lock().unwrap_or_else(PoisonError::into_inner);
        c.set_overlay_entries(0);
        std::mem::take(&mut *retained)
    };
    let _merge = c.memory(
        changes
            .len()
            .saturating_mul(std::mem::size_of::<(Hash, Tree)>()),
    )?;
    let changes = changes.into_iter().collect::<Vec<_>>();
    // Reserve in small slabs before allocating branches. Once a slab is
    // spent its resident branches are covered by the per-row index charge.
    let slabs = (0..=rayon::current_num_threads())
        .map(|_| std::sync::Mutex::new((0usize, None)))
        .collect::<Vec<_>>();
    tree.patch(&changes, 0, &|bytes| {
        let worker = rayon::current_thread_index().unwrap_or(slabs.len() - 1);
        let mut slab = slabs[worker].lock().unwrap_or_else(PoisonError::into_inner);
        if slab.0 < bytes {
            slab.1 = None;
            slab.0 = bytes.max(32 << 10);
            slab.1 = Some(c.memory(slab.0)?);
        }
        slab.0 -= bytes;
        Ok(())
    })
}
// Only recovery with a witness needs a list of descendants. Spool their IDs so
// a lagging witness never requires an in-memory entry per historical height.
struct Ancestry {
    watched: Option<Tip>,
    found: bool,
    later: Option<File>,
    last: Option<u64>,
    config: Config,
    dir: PathBuf,
}
impl Ancestry {
    fn new(dir: &Path, watched: Option<Tip>, c: &Config) -> Result<Self> {
        let mut a = Self {
            watched,
            found: false,
            later: watched.map(|_| tempfile::tempfile_in(dir)).transpose()?,
            last: None,
            config: c.clone(),
            dir: dir.into(),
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
                disk_space(&self.dir, self.config.disk_reserve.saturating_add(48))?;
                let later = self
                    .later
                    .as_ref()
                    .ok_or_else(|| bad("missing ancestry spool"))?;
                pack::write_all(later, &id, &self.config, "ancestry spool write")?;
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
            let ids = self
                .later
                .as_mut()
                .ok_or_else(|| bad("missing ancestry spool"))?;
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
fn remove_temps(parent: &Path, directories: bool, c: &Config) -> Result<()> {
    let mut removed = false;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(suffix) = name.as_encoded_bytes().strip_prefix(b".tmp") else {
            continue;
        };
        if suffix.len() != 6 || !suffix.iter().all(u8::is_ascii_alphanumeric) {
            continue;
        }
        let kind = entry.file_type()?;
        if directories && kind.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else if !directories && kind.is_file() {
            fs::remove_file(entry.path())?;
        } else {
            continue;
        }
        removed = true;
    }
    if removed {
        pack::sync_dir(parent, c)?;
    }
    Ok(())
}
fn verified_record(
    parent: &View,
    verify: &Verify,
    bytes: &[u8],
    e: &[u8],
    file: Arc<StoreFile>,
    pos: u64,
) -> Result<View> {
    let staged = codec::stage(parent, e, verify, None, file, pos)?;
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
    // At most 32 parallel comparisons, each with two 16-bit bucket spans.
    let _buckets = cut.config.memory(
        (4usize << 20)
            .min(usize::try_from(cut.packed_bytes.saturating_mul(2)).unwrap_or(usize::MAX)),
    )?;
    replay.tree.compare_rows(&cut.tree, &cut.config, 0)
}
fn verify_archive(
    dir: &Path,
    mut replay: View,
    pack: &Pack,
    verify: &Verify,
    ancestry: &mut Ancestry,
) -> Result<()> {
    let mut file = Arc::new(StoreFile::Plain(tempfile::tempfile_in(dir)?));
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
            } = codec::stage(&replay, &e, verify, None, file.clone(), offset)?;
            disk_space(
                dir,
                replay
                    .config
                    .disk_reserve
                    .saturating_add(record.len() as u64),
            )?;
            pack::write_all(
                &file,
                &record,
                &replay.config,
                "archive replay scratch write",
            )?;
            offset = offset
                .checked_add(record.len() as u64)
                .ok_or_else(|| bad("replay overflow"))?;
            ancestry.observe(next.height, next.id)?;
            replay = next;
            // Copy only reachable rows once dead records outweigh a live pack.
            // An unusually large record can exceed the threshold for one iteration.
            if offset
                > replay
                    .packed_bytes
                    .saturating_mul(2)
                    .saturating_add(64 << 10)
            {
                let _buffers = replay
                    .config
                    .memory(replay.config.record_budget.saturating_add(2 << 20))?;
                disk_space(
                    dir,
                    replay
                        .config
                        .disk_reserve
                        .saturating_add(replay.packed_bytes),
                )?;
                let fresh = Arc::new(StoreFile::Plain(tempfile::tempfile_in(dir)?));
                offset = 0;
                replay.tree = pack::copy_rows(&replay, fresh.clone(), |_, sealed, pos| {
                    pack::write_all(&fresh, sealed, &replay.config, "archive live row copy")?;
                    offset = pos + sealed.len() as u64;
                    Ok(pos)
                })?;
                file = fresh;
            }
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
    let parent = path
        .parent()
        .ok_or_else(|| bad("archive path missing parent"))?;
    pack::sync_dir(parent, c)
}
impl Checkpoint {
    pub fn with_verifier(
        mut self,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
    ) -> Self {
        self.verify = Arc::new(verify);
        self
    }
    pub fn build(self) -> Result<BuiltCheckpoint> {
        // Keep long background folds out of the foreground Rayon queue.
        rayon::ThreadPoolBuilder::new()
            .num_threads(rayon::current_num_threads().clamp(1, 4))
            .build()
            .map_err(io::Error::other)?
            .install(|| self.build_generation())
    }
    fn build_generation(self) -> Result<BuiltCheckpoint> {
        let c = &self.cut.config;
        let tmp = tempfile::tempdir_in(self.dir.join("gen"))?;
        c.event("checkpoint staging create")?;
        let _buffers = c.memory(c.record_budget.saturating_mul(3).saturating_add(4 << 20))?;
        let mut commitment = self.commitment;
        let mut replay = self.base;
        let mut used = 0u64;
        let mut charge = |bytes: u64| -> Result<()> {
            if used != 0 && used.saturating_add(bytes) > c.work.compaction_slice_bytes {
                c.event("compaction slice")?;
                std::thread::yield_now();
                used = 0;
            }
            used = used.saturating_add(bytes);
            Ok(())
        };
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
                charge(n)?;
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
        disk_space(
            &self.dir,
            self.reserve.saturating_add(self.cut.packed_bytes),
        )?;
        let path = tmp.path().join("rows");
        let mut rows = Output::new(&path, c)?;
        rows.reserve(self.cut.packed_bytes)?;
        let tree = pack::copy_rows(
            &self.cut,
            Arc::new(StoreFile::Plain(File::open(&path)?)),
            |r, sealed, pos| {
                charge(8 + r.key.len() as u64 + sealed.len() as u64)?;
                rows.blob(&r.key)?;
                rows.blob(sealed)?;
                Ok(pos + 8 + r.key.len() as u64)
            },
        )?;
        let receipt = rows.finish()?;
        if receipt.0 != self.cut.packed_bytes {
            return Err(bad("streamed pack length"));
        }
        let (sum, installed) = pack::finish(
            &self.dir,
            tmp,
            &self.cut,
            receipt,
            commitment,
            Some(&self.tip_evidence),
        )?;
        let view = if installed {
            View {
                tree,
                generation: Arc::new(pack::Generation::new(
                    &self.dir.join("gen").join(hex::encode(sum)),
                )?),
                ..self.cut.snapshot()
            }
        } else {
            drop(tree);
            let existing = Pack::open(&self.dir, sum, c.clone())?;
            compare_cut(&existing.view, &self.cut)?;
            existing.view
        };
        // Drain accumulated edits off the writer. New submissions immediately
        // start the next map. The writer verifies the complete rebased root.
        let rebased = merge_overlay(&view.tree, &self.overlay, c)?;
        Ok(BuiltCheckpoint {
            rebased,
            session: self.session,
            _job: self.job,
            _guard: self.guard,
            commitment,
            view,
            cut: self.cut,
            dir: self.dir,
            origin: self.origin,
            sum,
        })
    }
}

#[cfg(test)]
mod archive_lock_tests {
    use super::*;

    #[test]
    fn failed_open_releases_writer_lock_with_a_duplicated_descriptor() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = File::open(dir.path())?;
        let inherited = file.try_clone()?;
        let config = Config::new(
            Origin {
                chain_id: vec![1],
                genesis_digest: [0; 48],
                version: 1,
                parent_id: [0; 48],
                wrapped_root: [0; 48],
            },
            Limits {
                record: 1024,
                stage: 1024,
                resident: 1 << 30,
                leases: 1,
                disk_reserve: 0,
            },
            &[0; 32],
        )?;
        // The directory lacks gen/. Both public open modes take this error
        // after acquiring the writer lock on the supplied file description.
        for wait in [false, true] {
            let err = Engine::open_locked(
                dir.path(),
                file.try_clone()?,
                config.clone(),
                |_, _| unreachable!(),
                None,
                wait,
            )
            .err()
            .expect("missing gen directory");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
            let next = StoreFile::exclusive(File::open(dir.path())?)?;
            assert!(matches!(
                inherited.try_lock(),
                Err(fs::TryLockError::WouldBlock)
            ));
            drop(next);
        }
        Ok(())
    }

    #[test]
    fn checkpoint_lock_ends_with_its_owner_when_a_descriptor_is_duplicated() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = File::open(dir.path())?;
        let inherited = file.try_clone()?;
        let owner = StoreFile::exclusive(file)?;
        assert!(File::open(dir.path())?.try_lock().is_err());
        drop(owner);
        let next = StoreFile::exclusive(File::open(dir.path())?)?;
        drop(inherited);
        assert!(File::open(dir.path())?.try_lock().is_err());
        drop(next);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn replay_and_restart_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let acquire = || StoreFile::exclusive(File::open(dir.path()).unwrap());
    for shared in [false, true] {
        let lock = if shared {
            StoreFile::shared(File::open(dir.path()).unwrap()).unwrap()
        } else {
            acquire().unwrap()
        };
        let owner = Arc::new(lock);
        let pin = owner.clone();
        let inherited = owner.try_clone().unwrap();
        drop(owner);
        assert!(matches!(acquire(), Err(fs::TryLockError::WouldBlock)));
        drop(pin);
        let next = acquire().unwrap();
        drop(inherited);
        assert!(matches!(acquire(), Err(fs::TryLockError::WouldBlock)));
        drop(next);
        assert!(acquire().is_ok());
    }
}
