use super::*;
use crate::resources::StoreFile;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};
use tree::{Row, Tree};
pub(crate) const FIXED: usize = 6 + 48 + 8 + 48 + 4 + 48 + 48 + 8 + 8 + 32 + 32 + 1;
pub(crate) type Sum = [u8; 32];
pub(crate) fn sync_dir(dir: &Path, c: &Config) -> Result<()> {
    File::open(dir)?.sync_all()?;
    c.event("directory sync")
}
/// Report each successful system write, including a short write.
pub(crate) fn write_all(
    mut f: &File,
    mut bytes: &[u8],
    c: &Config,
    name: &'static str,
) -> Result<()> {
    while !bytes.is_empty() {
        let n = match f.write(bytes) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        c.event(name)?;
        bytes = &bytes[n..];
    }
    Ok(())
}
pub(crate) fn write_file(path: &Path, bytes: &[u8], c: &Config) -> Result<()> {
    let f = File::create_new(path)?;
    write_all(&f, bytes, c, "file write")?;
    f.sync_all()?;
    c.event("file sync")
}
pub(crate) fn pointer(dir: &Path, name: &str) -> Result<Sum> {
    let mut f = File::open(dir.join(name))?;
    let mut s = [0; 32];
    f.read_exact(&mut s)?;
    eof(&mut f)?;
    Ok(s)
}
pub(crate) fn eof(f: &mut impl Read) -> Result<()> {
    if f.read(&mut [0])? != 0 {
        return Err(bad("trailing bytes"));
    }
    Ok(())
}
fn blob_length(f: &mut impl Read, remaining: &mut u64, limit: usize) -> Result<usize> {
    let mut len = [0; 4];
    f.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    *remaining = remaining
        .checked_sub(4 + n as u64)
        .ok_or_else(|| bad("blob exceeds file"))?;
    if n > limit {
        return Err(bad("blob exceeds budget"));
    }
    Ok(n)
}
pub(crate) fn read_blob(f: &mut impl Read, remaining: &mut u64, limit: usize) -> Result<Vec<u8>> {
    let n = blob_length(f, remaining, limit)?;
    let mut v = vec![0; n];
    f.read_exact(&mut v)?;
    Ok(v)
}
/// A shared directory lock survives engine reopen while any pinned view is alive.
pub(crate) struct Generation {
    _lease: StoreFile,
}
impl Generation {
    pub fn new(path: &Path) -> Result<Self> {
        let lease = File::open(path)?;
        Ok(Self {
            _lease: StoreFile::shared(lease)?,
        })
    }
}
struct HashReader {
    input: File,
    hash: Sha256,
}
impl Read for HashReader {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = self.input.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}
pub(crate) struct Pack {
    pub view: View,
    pub commitment: Sum,
    pub tip_evidence: Option<Vec<u8>>,
}
impl Pack {
    pub fn open(dir: &Path, sum: Sum, c: Arc<Config>) -> Result<Self> {
        let path = Arc::new(dir.join("gen").join(hex::encode(sum)));
        let generation = Arc::new(Generation::new(&path)?);
        let mut m = Vec::new();
        let mut f = File::open(path.join("manifest"))?;
        let n = usize::try_from(f.metadata()?.len()).map_err(|_| bad("manifest size"))?;
        if n < FIXED || n - FIXED > c.record_budget.saturating_add(4) {
            return Err(bad("manifest size"));
        }
        let _buffers = c.memory(n.saturating_mul(2))?;
        m.resize(n, 0);
        f.read_exact(&mut m)?;
        eof(&mut f)?;
        if Sha256::digest(&m).as_slice() != sum {
            return Err(bad("manifest digest"));
        }
        let mut s = m.as_slice();
        if codec::take(&mut s, 6)? != b"PFCHK3" || codec::take(&mut s, 48)? != c.genesis {
            return Err(bad("manifest domain"));
        }
        fn field<const N: usize>(s: &mut &[u8]) -> Result<[u8; N]> {
            codec::take_array(s)
        }
        let height = u64::from_be_bytes(field(&mut s)?);
        let id = field(&mut s)?;
        let version = u32::from_be_bytes(field(&mut s)?);
        let root: Hash = field(&mut s)?;
        let wrapped: Hash = field(&mut s)?;
        let rows = u64::from_be_bytes(field(&mut s)?);
        let rows_len = u64::from_be_bytes(field(&mut s)?);
        let rows_sum: Sum = field(&mut s)?;
        let commitment: Sum = field(&mut s)?;
        let tip_evidence = match field::<1>(&mut s)? {
            [0] if height == 0 && commitment == [0; 32] => None,
            [1] if height > 0 => Some(codec::get_blob(&mut s)?.to_vec()),
            _ => return Err(bad("cut evidence option")),
        };
        if !s.is_empty() {
            return Err(bad("manifest trailer"));
        }
        let file = Arc::new(StoreFile::Plain(File::open(path.join("rows"))?));
        if file.metadata()?.len() != rows_len || rows > rows_len / 57 {
            return Err(bad("pack file bounds or digest"));
        }
        // The reader hashes contiguous buffers while workers authenticate the
        // preceding batch. Switch the same inode to random advice after the scan.
        let input = file.try_clone()?;
        rustix::fs::fadvise(&input, 0, None, rustix::fs::Advice::Sequential)?;
        let mut index = tree::PackIndex::new(rows, &c)?;
        let _pipeline = c.memory(10 << 20)?;
        std::thread::scope(|scope| -> Result<()> {
            let (send, recv) = std::sync::mpsc::sync_channel(0);
            let config = &*c;
            let producer = scope.spawn(move || -> Result<()> {
                let mut input = BufReader::with_capacity(
                    2 << 20,
                    HashReader {
                        input,
                        hash: Sha256::new(),
                    },
                );
                let mut count = 0;
                let mut left = rows_len;
                while count < rows {
                    let mut batch = Vec::new();
                    let mut oversized = Vec::new();
                    let mut data = Vec::with_capacity(
                        (1 << 20).min(usize::try_from(left).unwrap_or(usize::MAX)),
                    );
                    let start = left;
                    while count < rows && start - left < (1 << 20) && batch.len() < 4096 {
                        let mut read = || -> Result<std::ops::Range<usize>> {
                            let n = blob_length(&mut input, &mut left, config.record_budget)?;
                            let at = data.len();
                            let end = codec::checked(at, n)?;
                            if end > 2 << 20 && end > data.capacity() {
                                oversized.push(config.memory(end.saturating_mul(3))?);
                                data.reserve_exact(end - at);
                            }
                            data.resize(end, 0);
                            input.read_exact(&mut data[at..])?;
                            Ok(at..data.len())
                        };
                        let k = read()?;
                        let v = read()?;
                        let pos = rows_len - left - v.len() as u64;
                        batch.push((k, pos, v));
                        count += 1;
                    }
                    if send.send((batch, data, oversized)).is_err() {
                        return Ok(());
                    }
                }
                if left != 0 || input.into_inner().hash.finalize().as_slice() != rows_sum {
                    return Err(bad("rows checksum or length"));
                }
                Ok(())
            });
            for (batch, data, _oversized) in recv {
                let decoded = batch
                    .into_par_iter()
                    .map(|(k, pos, v)| {
                        let (k, v) = (&data[k], &data[v]);
                        codec::verify_seal(&c, k, v)?;
                        Ok(Arc::new(Row::new(
                            k.to_vec(),
                            digest::hash(2, &[&v[49..]]),
                            file.clone(),
                            pos,
                            v.len() as u32,
                        )))
                    })
                    .collect::<Result<Vec<_>>>()?;
                for r in decoded {
                    index.push(r, &c)?;
                }
            }
            producer.join().map_err(|_| bad("pack reader panicked"))?
        })?;
        rustix::fs::fadvise(&**file, 0, None, rustix::fs::Advice::Random)?;
        let tree = index.finish(rows, &c)?;
        if tree.digest() != root || wrap(&c.chain, &c.genesis, version, &root)? != wrapped {
            return Err(bad("pack root"));
        }
        if height == 0 && (id != c.parent || version != c.version || wrapped != c.expected) {
            return Err(bad("pinned origin"));
        }
        Ok(Self {
            view: View {
                lease: None,
                cache: None,
                bare: root,
                tree,
                rows,
                packed_bytes: rows_len,
                height,
                id,
                version,
                prior: (height, wrapped),
                config: c,
                generation,
            },
            commitment,
            tip_evidence,
        })
    }
}
/// Streaming writer. The checksum covers exactly the flushed bytes.
pub(crate) struct Output<'a> {
    out: BufWriter<ObservedFile<'a>>,
    sum: Sha256,
    len: u64,
    c: &'a Config,
}
// Backpressure only the producer. At most two windows of new pack data
// await kernel writeback. The final fsync still supplies S11 durability.
const WRITEBACK_WINDOW: u64 = 8 << 20;
struct ObservedFile<'a> {
    file: File,
    written: u64,
    c: &'a Config,
}
impl ObservedFile<'_> {
    fn writeback(&self, offset: u64, flags: u32) -> Result<()> {
        use std::os::fd::AsRawFd;
        let offset = i64::try_from(offset).map_err(|_| bad("writeback offset"))?;
        loop {
            // SAFETY: sync_file_range takes a live file descriptor and scalar offsets.
            if unsafe {
                libc::sync_file_range(
                    self.file.as_raw_fd(),
                    offset,
                    WRITEBACK_WINDOW as i64,
                    flags,
                )
            } == 0
            {
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOSYS | libc::EOPNOTSUPP | libc::EINVAL) => {
                    return self.file.sync_data()
                }
                _ => return Err(error),
            }
        }
    }
}
impl Write for ObservedFile<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let remaining = (WRITEBACK_WINDOW - self.written % WRITEBACK_WINDOW) as usize;
        let n = self.file.write(&bytes[..remaining.min(bytes.len())])?;
        self.written += n as u64;
        if n == remaining {
            self.writeback(self.written - WRITEBACK_WINDOW, libc::SYNC_FILE_RANGE_WRITE)?;
            if self.written >= 2 * WRITEBACK_WINDOW {
                self.writeback(
                    self.written - 2 * WRITEBACK_WINDOW,
                    libc::SYNC_FILE_RANGE_WAIT_BEFORE
                        | libc::SYNC_FILE_RANGE_WRITE
                        | libc::SYNC_FILE_RANGE_WAIT_AFTER,
                )?;
            }
        }
        self.c.event("buffered file write")?;
        Ok(n)
    }
    fn flush(&mut self) -> Result<()> {
        self.file.flush()
    }
}
impl<'a> Output<'a> {
    pub fn new(path: &Path, c: &'a Config) -> Result<Self> {
        Ok(Self {
            out: BufWriter::with_capacity(
                1 << 20,
                ObservedFile {
                    file: File::create_new(path)?,
                    written: 0,
                    c,
                },
            ),
            sum: Sha256::new(),
            len: 0,
            c,
        })
    }
    pub fn reserve(&self, bytes: u64) -> Result<()> {
        allocate(&self.out.get_ref().file, bytes, self.c)
    }
    pub fn blob(&mut self, bytes: &[u8]) -> Result<()> {
        self.write(&codec::length(bytes.len())?)?;
        self.write(bytes)
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.len = self
            .len
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| bad("file length"))?;
        self.out.write_all(bytes)?;
        self.sum.update(bytes);
        self.c.event("pack write")
    }
    pub fn finish(mut self) -> Result<(u64, Sum)> {
        self.out.flush()?;
        self.c.event("pack flush")?;
        self.out.get_ref().file.sync_all()?;
        self.c.event("pack sync")?;
        Ok((self.len, self.sum.finalize().into()))
    }
}
pub(crate) fn allocate(file: &File, bytes: u64, c: &Config) -> Result<()> {
    if bytes != 0 {
        rustix::fs::fallocate(file, rustix::fs::FallocateFlags::KEEP_SIZE, 0, bytes)?;
        c.event("reserve file space")?
    }
    Ok(())
}
pub(crate) fn finish(
    dir: &Path,
    tmp: tempfile::TempDir,
    v: &View,
    rows: (u64, Sum),
    commitment: Sum,
    evidence: Option<&[u8]>,
) -> Result<(Sum, bool)> {
    let c = &v.config;
    let mut m = Vec::new();
    m.extend(b"PFCHK3");
    m.extend(c.genesis);
    m.extend(v.height.to_be_bytes());
    m.extend(v.id);
    m.extend(v.version.to_be_bytes());
    m.extend(v.root());
    m.extend(v.wrapped());
    m.extend(v.rows.to_be_bytes());
    m.extend(rows.0.to_be_bytes());
    m.extend(rows.1);
    m.extend(commitment);
    m.push(u8::from(evidence.is_some()));
    if let Some(e) = evidence {
        codec::blob(&mut m, e)?;
    }
    let sum: Sum = Sha256::digest(&m).into();
    write_file(&tmp.path().join("manifest"), &m, c)?;
    sync_dir(tmp.path(), c)?;
    let path = dir.join("gen").join(hex::encode(sum));
    let installed = match rustix::fs::renameat_with(
        rustix::fs::CWD,
        tmp.path(),
        rustix::fs::CWD,
        &path,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => {
            c.event("generation rename")?;
            true
        }
        Err(rustix::io::Errno::EXIST) => false, // Caller fully reopens and replays before installing CURRENT.
        Err(e) => return Err(e.into()),
    };
    sync_dir(&dir.join("gen"), c)?;
    Ok((sum, installed))
}
pub(crate) fn install(dir: &Path, sum: Sum, c: &Config) -> Result<()> {
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    c.event("pointer temp create")?;
    write_all(tmp.as_file(), &sum, c, "pointer write")?;
    tmp.as_file().sync_all()?;
    c.event("pointer sync")?;
    let (file, path) = tmp.into_parts();
    drop(file);
    c.event("pointer close")?;
    path.persist(dir.join("CURRENT"))?;
    c.event("pointer rename")?;
    sync_dir(dir, c)
}

/// Rebuild the replacement index from the bytes actually streamed to the new
/// file. The input tree is in path order; each bounded batch preserves it.
pub(crate) fn copy_rows(
    view: &View,
    file: Arc<StoreFile>,
    mut write: impl FnMut(&Row, &[u8], u64) -> Result<u64>,
) -> Result<Tree> {
    let c = &view.config;
    let mut index = tree::PackIndex::new(view.rows, c)?;
    let mut pos = 0u64;
    visit_verified(view, |r, sealed| {
        let offset = write(&r, sealed, pos)?;
        pos = offset
            .checked_add(u64::from(r.len))
            .ok_or_else(|| bad("pack overflow"))?;
        index.push(
            Arc::new(Row {
                file: file.clone(),
                offset,
                ..r
            }),
            c,
        )
    })?;
    let tree = index.finish(view.rows, c)?;
    if tree.digest() != view.root() {
        return Err(bad("streamed pack root"));
    }
    Ok(tree)
}

/// Read adjacent records with one positioned read and authenticate the bounded
/// batch in parallel. Preserve path order for both checkpoint and visitor.
pub(crate) fn visit_verified(
    view: &View,
    mut consume: impl FnMut(Row, &[u8]) -> Result<()>,
) -> Result<()> {
    use std::os::unix::fs::FileExt;
    let mut batch = Vec::new();
    let mut bytes = 0usize;
    let _buffers = view.config.memory(
        (2usize << 20).saturating_add(
            view.config
                .record_budget
                .min(usize::try_from(view.packed_bytes).unwrap_or(usize::MAX)),
        ),
    )?;
    let mut flush = |batch: &mut Vec<Row>| -> Result<()> {
        let runs = batch
            .chunk_by(|a, b| {
                let end = a.offset + u64::from(a.len);
                Arc::ptr_eq(&a.file, &b.file)
                    && (b.offset == end
                        || b.offset.checked_sub(end) == Some(8 + b.key.len() as u64))
            })
            .collect::<Vec<_>>();
        let buffers = runs
            .par_iter()
            .map(|rows| {
                let Some((first, last)) = rows.first().zip(rows.last()) else {
                    return Err(bad("empty row batch"));
                };
                let len = usize::try_from(last.offset + u64::from(last.len) - first.offset)
                    .map_err(|_| bad("row batch length"))?;
                let mut buf = vec![0; len];
                first.file.read_exact_at(&mut buf, first.offset)?;
                Ok(buf)
            })
            .collect::<Result<Vec<_>>>()?;
        let seals = runs
            .into_iter()
            .zip(&buffers)
            .flat_map(|(rows, buf)| {
                let base = rows[0].offset;
                rows.iter().map(move |r| {
                    let pos = (r.offset - base) as usize;
                    &buf[pos..pos + r.len as usize]
                })
            })
            .collect::<Vec<_>>();
        batch
            .par_iter()
            .zip(&seals)
            .try_for_each(|(r, sealed)| -> Result<()> {
                r.authenticate(&view.config, sealed)?;
                let path = digest::hash(3, &[&r.key]);
                if path != r.path || digest::hash(0, &[&path, &r.value]) != r.digest {
                    return Err(bad("streamed leaf digest"));
                }
                Ok(())
            })?;
        for (r, sealed) in batch.drain(..).zip(seals) {
            consume(r, sealed)?;
        }
        Ok(())
    };
    view.tree.visit(&mut |r| {
        let size = r.key.len() + 8 + r.len as usize;
        if bytes.saturating_add(size) > 1 << 20 || batch.len() == 4096 {
            flush(&mut batch)?;
            bytes = 0;
        }
        bytes += size;
        batch.push(r.clone());
        Ok(())
    })?;
    flush(&mut batch)
}
