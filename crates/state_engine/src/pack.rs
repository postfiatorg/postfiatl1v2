use super::*;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};
use tree::{Row, Tree};
pub(crate) const MANIFEST_SIZE: usize = 6 + 48 + 8 + 48 + 4 + 48 + 48 + 8 + 8 + 32 + 8 + 32;
pub(crate) type Sum = [u8; 32];
pub(crate) fn sync_dir(dir: &Path, c: &Config) -> Result<()> {
    File::open(dir)?.sync_all()?;
    c.event("directory sync")
}
pub(crate) fn write_file(path: &Path, bytes: &[u8], c: &Config) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    c.event("file write")?;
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
pub(crate) fn file_sum(file: &File) -> Result<Sum> {
    let mut h = Sha256::new();
    let mut f = file.try_clone()?;
    use std::io::Seek;
    f.rewind()?;
    io::copy(&mut f, &mut h)?;
    Ok(h.finalize().into())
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
    pub archive: File,
    pub archive_len: u64,
}
impl Pack {
    pub fn open(dir: &Path, sum: Sum, c: Arc<Config>) -> Result<Self> {
        let path = Arc::new(dir.join(hex::encode(sum)));
        let generation = Arc::new(Generation::new(&path)?);
        let mut m = [0; MANIFEST_SIZE];
        let mut f = File::open(path.join("manifest"))?;
        f.read_exact(&mut m)?;
        eof(&mut f)?;
        if Sha256::digest(m).as_slice() != sum {
            return Err(bad("manifest digest"));
        }
        let mut s = m.as_slice();
        if codec::take(&mut s, 6)? != b"PFCHK2" || codec::take(&mut s, 48)? != c.genesis {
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
        let archive_len = u64::from_be_bytes(field(&mut s)?);
        let archive_sum: Sum = field(&mut s)?;
        let file = Arc::new(File::open(path.join("rows"))?);
        let archive = File::open(path.join("archive"))?;
        if file.metadata()?.len() != rows_len
            || archive.metadata()?.len() != archive_len
            || file_sum(&archive)? != archive_sum
            || rows > rows_len / 57
        {
            return Err(bad("pack file bounds or digest"));
        }
        let mut input = BufReader::with_capacity(1 << 20, &*file);
        let mut left = rows_len;
        let mut leaves = Vec::new();
        let mut last = None;
        let mut h = Sha256::new();
        while (leaves.len() as u64) < rows {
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
        let tree = Tree::build(&leaves, 0)?;
        if tree.digest() != root || wrap(&c.chain, &c.genesis, version, &root)? != wrapped {
            return Err(bad("pack root"));
        }
        if height == 0
            && (id != c.parent || version != c.version || wrapped != c.expected || archive_len != 0)
        {
            return Err(bad("pinned origin"));
        }
        Ok(Self {
            view: View {
                tree,
                rows,
                height,
                id,
                version,
                prior: (height, wrapped),
                config: c,
                generation,
            },
            archive,
            archive_len,
        })
    }
}
/// Streaming writer. The checksum covers exactly the flushed bytes.
pub(crate) struct Output<'a> {
    out: BufWriter<File>,
    sum: Sha256,
    len: u64,
    c: &'a Config,
}
impl<'a> Output<'a> {
    pub fn new(path: &Path, c: &'a Config) -> Result<Self> {
        Ok(Self {
            out: BufWriter::with_capacity(1 << 20, File::create_new(path)?),
            sum: Sha256::new(),
            len: 0,
            c,
        })
    }
    pub fn reserve(&self, bytes: u64) -> Result<()> {
        allocate(self.out.get_ref(), bytes, self.c)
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
        self.out.get_ref().sync_all()?;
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
    archive: (u64, Sum),
) -> Result<Sum> {
    let c = &v.config;
    let mut m = Vec::new();
    m.extend(b"PFCHK2");
    m.extend(c.genesis);
    m.extend(v.height.to_be_bytes());
    m.extend(v.id);
    m.extend(v.version.to_be_bytes());
    m.extend(v.root());
    m.extend(v.wrapped());
    m.extend(v.rows.to_be_bytes());
    for (n, s) in [rows, archive] {
        m.extend(n.to_be_bytes());
        m.extend(s)
    }
    let sum: Sum = Sha256::digest(&m).into();
    write_file(&tmp.path().join("manifest"), &m, c)?;
    sync_dir(tmp.path(), c)?;
    let path = dir.join(hex::encode(sum));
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
    sync_dir(dir, c)?;
    Ok(sum)
}
pub(crate) fn install(dir: &Path, sum: Sum, c: &Config) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&sum)?;
    c.event("pointer write")?;
    tmp.as_file().sync_all()?;
    c.event("pointer sync")?;
    tmp.persist(dir.join("CURRENT"))?;
    c.event("pointer rename")?;
    sync_dir(dir, c)
}
