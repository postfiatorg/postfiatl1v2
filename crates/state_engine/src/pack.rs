use super::*;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};
use tree::{Row, Tree};
const FIXED: usize = 6 + 48 + 8 + 48 + 4 + 48 + 48 + 8 + 8 + 32 + 32 + 1;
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
pub(crate) fn read_blob(f: &mut impl Read, remaining: &mut u64, limit: usize) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    f.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    *remaining = remaining
        .checked_sub(4 + n as u64)
        .ok_or_else(|| bad("blob exceeds file"))?;
    if n > limit {
        return Err(bad("blob exceeds budget"));
    }
    let mut v = vec![0; n];
    f.read_exact(&mut v)?;
    Ok(v)
}
/// A shared directory lock survives engine reopen while any pinned view is alive.
pub(crate) struct Generation {
    _lease: File,
}
impl Generation {
    pub fn new(path: &Path) -> Result<Self> {
        let lease = File::open(path)?;
        lease.lock_shared()?;
        Ok(Self { _lease: lease })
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
        let _buffers = c.memory(
            n.saturating_mul(2)
                .saturating_add(c.record_budget.saturating_mul(2))
                .saturating_add(6 << 20),
        )?;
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
            Ok(codec::take(s, N)?.try_into().unwrap())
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
        let file = Arc::new(File::open(path.join("rows"))?);
        if file.metadata()?.len() != rows_len || rows > rows_len / 57 {
            return Err(bad("pack file bounds or digest"));
        }
        let mut input = BufReader::with_capacity(1 << 20, &*file);
        let mut left = rows_len;
        let capacity = usize::try_from(rows).map_err(|_| bad("row count"))?;
        let _pointers = c.memory(capacity.saturating_mul(16))?;
        let mut leaves = Vec::with_capacity(capacity);
        let mut last = None;
        let mut h = Sha256::new();
        while (leaves.len() as u64) < rows {
            let _batch = c.memory(4 << 20)?;
            let mut batch = Vec::new();
            let start = left;
            while (leaves.len() as u64) + (batch.len() as u64) < rows
                && start - left < (1 << 20)
                && batch.len() < 4096
            {
                let k = read_blob(&mut input, &mut left, c.record_budget)?;
                let pos = rows_len
                    .checked_sub(left)
                    .and_then(|p| p.checked_add(4))
                    .ok_or_else(|| bad("row offset"))?;
                let v = read_blob(&mut input, &mut left, c.record_budget)?;
                h.update(codec::length(k.len())?);
                h.update(&k);
                h.update(codec::length(v.len())?);
                h.update(&v);
                batch.push((k, pos, v));
            }
            let decoded = batch
                .into_par_iter()
                .map(|(k, pos, v)| {
                    codec::verify_seal(&c, &k, &v)?;
                    Ok(Arc::new(Row::new(
                        k,
                        digest::hash(2, &[&v[49..]]),
                        file.clone(),
                        pos,
                        v.len() as u32,
                    )))
                })
                .collect::<Result<Vec<_>>>()?;
            for r in decoded {
                if last.is_some_and(|p| p >= r.path) {
                    return Err(bad("pack row order"));
                }
                last = Some(r.path);
                leaves.push(r);
            }
        }
        if left != 0 || h.finalize().as_slice() != rows_sum {
            return Err(bad("rows checksum or length"));
        }
        let tree = Tree::build_budgeted(&leaves, &c)?;
        if tree.digest() != root || wrap(&c.chain, &c.genesis, version, &root)? != wrapped {
            return Err(bad("pack root"));
        }
        if height == 0 && (id != c.parent || version != c.version || wrapped != c.expected) {
            return Err(bad("pinned origin"));
        }
        Ok(Self {
            view: View {
                lease: None,
                tree,
                rows,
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
struct ObservedFile<'a> {
    file: File,
    c: &'a Config,
}
impl Write for ObservedFile<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let n = self.file.write(bytes)?;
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
) -> Result<Sum> {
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
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        tmp.path(),
        rustix::fs::CWD,
        &path,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => c.event("generation rename")?,
        Err(rustix::io::Errno::EXIST) => (), // Caller fully reopens and replays before installing CURRENT.
        Err(e) => return Err(e.into()),
    }
    sync_dir(&dir.join("gen"), c)?;
    Ok(sum)
}
pub(crate) fn install(dir: &Path, sum: Sum, c: &Config) -> Result<()> {
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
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
