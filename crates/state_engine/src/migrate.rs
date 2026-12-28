//! Rebuild a PFCHK2 candidate in a distinct directory under the PFCHK3 rules.
use crate::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

struct Legacy {
    path: PathBuf,
    manifest: [u8; 298],
}
impl Legacy {
    fn load(root: &Path, pointer: &str, c: &Config) -> Result<Self> {
        let sum = pack::pointer(root, pointer)?;
        let path = root.join(hex::encode(sum));
        let mut f = File::open(path.join("manifest"))?;
        let mut manifest = [0; 298];
        f.read_exact(&mut manifest)?;
        pack::eof(&mut f)?;
        if &manifest[..6] != b"PFCHK2"
            || manifest[6..54] != c.genesis
            || Sha256::digest(manifest).as_slice() != sum
        {
            return Err(bad("legacy manifest identity"));
        }
        for (name, at) in [("rows", 218), ("archive", 258)] {
            let mut file = File::open(path.join(name))?;
            let mut h = Sha256::new();
            let length = u64::from_be_bytes(
                manifest
                    .get(at..at + 8)
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| bad("legacy manifest bounds"))?,
            );
            if file.metadata()?.len() != length
                || std::io::copy(&mut file, &mut h)? != length
                || h.finalize().as_slice() != &manifest[at + 8..at + 40]
            {
                return Err(bad("legacy rows or archive mismatch"));
            }
        }
        Ok(Self { path, manifest })
    }
    fn height(&self) -> u64 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&self.manifest[54..62]);
        u64::from_be_bytes(bytes)
    }
    fn compare(&self, root: &Path) -> Result<()> {
        let dir = root
            .join("gen")
            .join(hex::encode(pack::pointer(root, "CURRENT")?));
        let mut prefix = [0; 258];
        File::open(dir.join("manifest"))?.read_exact(&mut prefix)?;
        if prefix[6..] != self.manifest[6..258] {
            return Err(bad("legacy cut differs from rebuilt state"));
        }
        Ok(())
    }
}
impl Engine {
    /// With the old store locked, verify its origin and archive, rebuild its
    /// current cut and replay its WAL suffix. Install into a fresh destination.
    pub fn rebuild_pfchk2(
        source: &Path,
        dest: &Path,
        mut c: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        let _lock = crate::resources::StoreFile::exclusive(File::open(source)?)?;
        if dest.try_exists()? {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        let parent = dest.parent().ok_or_else(|| bad("destination parent"))?;
        let temp = tempfile::tempdir_in(parent)?;
        let root = temp.path().join("rebuilt");
        c.anchor = None;
        let verify = Arc::new(verify);
        let callback = |f: Arc<store::Verify>| move |v: &View, e: &[u8]| f(v, e);
        let origin = Legacy::load(source, "GENESIS", &c)?;
        if origin.height() != 0 || File::open(origin.path.join("archive"))?.metadata()?.len() != 0 {
            return Err(bad("invalid PFCHK2 genesis"));
        }
        let mut f = BufReader::new(File::open(origin.path.join("rows"))?);
        let mut left = f.get_ref().metadata()?.len();
        let mut failure = None;
        let rows = std::iter::from_fn(|| {
            if left == 0 || failure.is_some() {
                return None;
            }
            let mut read = || -> Result<_> {
                let k = pack::read_blob(&mut f, &mut left, c.record_budget)?;
                let v = pack::read_blob(&mut f, &mut left, c.record_budget)?;
                codec::verify_seal(&c, &k, &v)?;
                Ok((k, v[49..].to_vec()))
            };
            match read() {
                Ok(pair) => Some(pair),
                Err(e) => {
                    failure = Some(e);
                    None
                }
            }
        });
        let mut db = Engine::create_sorted(&root, c.clone(), rows, callback(verify.clone()), None)?;
        if let Some(e) = failure {
            return Err(e);
        }
        origin.compare(&root)?;
        let cut = Legacy::load(source, "CURRENT", &c)?;
        let mut f = BufReader::new(File::open(cut.path.join("archive"))?);
        let mut left = f.get_ref().metadata()?.len();
        for h in 1..=cut.height() {
            let e = pack::read_blob(&mut f, &mut left, c.record_budget)?;
            let id = verify(&db.view()?, &e)?.id;
            db.submit(h, id, &e)?;
        }
        if left != 0 {
            return Err(bad("legacy archive trailer"));
        }
        if cut.height() > 0 {
            let job = db.begin_checkpoint(c.disk_reserve)?.build()?;
            db.finish_checkpoint(job)?;
        }
        cut.compare(&root)?;
        drop(db);
        let first = cut
            .height()
            .checked_add(1)
            .ok_or_else(|| bad("legacy cut overflow"))?;
        let mut required = false;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(n) = name.to_str().and_then(|s| s.strip_prefix("segment-")) else {
                continue;
            };
            let h = n.parse::<u64>().map_err(|_| bad("legacy WAL name"))?;
            if h == 0 || n != format!("{h:020}") {
                return Err(bad("legacy WAL name"));
            }
            if h < first {
                continue;
            }
            required |= h == first;
            let mut input = File::open(entry.path())?;
            let path = root.join("wal").join(format!("{h:016x}"));
            let out = if h == first {
                fs::OpenOptions::new().write(true).open(path)?
            } else {
                File::create_new(path)?
            };
            let mut buf = [0; 65536];
            loop {
                let len = input.read(&mut buf)?;
                if len == 0 {
                    break;
                }
                store::disk_space(&root, c.disk_reserve.saturating_add(len as u64))?;
                pack::write_all(&out, &buf[..len], &c, "migration WAL copy")?;
            }
            out.sync_all()?;
            c.event("migration WAL sync")?;
        }
        if !required {
            return Err(bad("legacy WAL successor missing"));
        }
        pack::sync_dir(&root.join("wal"), &c)?;
        // Verify the suffix and the witness before publishing the new path.
        Engine::open(&root, c, callback(verify), witness)?.publish_new(dest, "migration publish")
    }
}
