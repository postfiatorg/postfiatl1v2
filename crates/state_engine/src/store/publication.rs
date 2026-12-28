//! Read-only admission against a snapshot captured by the verified writer.
use super::*;
use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publication {
    pub height: u64,
    pub block_hash: String,
    genesis: Sum,
    installed: Sum,
    installed_height: u64,
    manifest_limit: u64,
    segments: BTreeMap<u64, (u64, Sum)>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct FileIdentity {
    device: u64,
    inode: u64,
    len: u64,
    ctime: (i64, i64),
    mtime: (i64, i64),
}

impl FileIdentity {
    fn read(file: &File) -> Result<Self> {
        let m = file.metadata()?;
        Ok(Self {
            device: m.dev(),
            inode: m.ino(),
            len: m.len(),
            ctime: (m.ctime(), m.ctime_nsec()),
            mtime: (m.mtime(), m.mtime_nsec()),
        })
    }

    // During the filesystem timestamp tick a same-length rewrite can retain both
    // timestamps. Only memoize a hash taken after that tick has elapsed. Allow
    // a full extra second for coarse clocks on local Unix filesystems.
    fn cacheable(self, now: std::time::SystemTime) -> bool {
        now.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .is_some_and(|sec| sec.saturating_sub(self.ctime.0) > 1)
    }
}

fn verify_file(path: &Path, limit: u64, expected: Sum) -> Result<File> {
    type Cache = BTreeMap<PathBuf, (FileIdentity, Sum)>;
    static VERIFIED: std::sync::LazyLock<Mutex<Cache>> = std::sync::LazyLock::new(Default::default);
    let lock_verified = || {
        VERIFIED.lock().unwrap_or_else(|poisoned| {
            let mut guard = poisoned.into_inner();
            guard.clear();
            VERIFIED.clear_poison();
            guard
        })
    };
    let mut file = File::open(path)?;
    let identity = FileIdentity::read(&file)?;
    if identity.len > limit {
        return Err(bad("checkpoint format file length"));
    }
    let cacheable = identity.cacheable(std::time::SystemTime::now());
    if cacheable && lock_verified().get(path) == Some(&(identity, expected)) {
        return Ok(file);
    }
    let mut sum = Sha256::new();
    io::copy(&mut (&mut file).take(identity.len), &mut sum)?;
    if sum.finalize().as_slice() != expected || identity != FileIdentity::read(&file)? {
        return Err(bad("checkpoint format file checksum"));
    }
    if !cacheable {
        return Ok(file);
    }
    let mut cache = lock_verified();
    if cache.len() >= 128 {
        cache.clear();
    }
    cache.insert(path.to_owned(), (identity, expected));
    Ok(file)
}

impl Engine {
    pub fn publication(&self) -> Result<Publication> {
        self.ready()?;
        Ok(Publication {
            height: self.view.height,
            block_hash: if self.view.height == 0 {
                "genesis".into()
            } else {
                hex::encode(self.view.id)
            },
            genesis: self.genesis,
            installed: self.installed,
            installed_height: self.installed_height,
            manifest_limit: (pack::FIXED + 4 + self.view.config.record_budget) as u64,
            segments: self
                .segments
                .iter()
                .filter(|s| s.start <= self.view.height || self.segments.len() == 1)
                .map(|s| {
                    let sum = self.segment_sums.get(&s.start).cloned().unwrap_or_default();
                    Ok((s.start, (s.file.metadata()?.len(), sum.finalize().into())))
                })
                .collect::<Result<_>>()?,
        })
    }
}

impl Publication {
    pub fn verify(&self, dir: &Path) -> Result<()> {
        if pack::pointer(dir, "GENESIS")? != self.genesis
            || pack::pointer(dir, "CURRENT")? != self.installed
        {
            return Err(bad("checkpoint format pointer"));
        }
        let path = dir.join("gen").join(hex::encode(self.installed));
        let manifest = verify_file(&path.join("manifest"), self.manifest_limit, self.installed)?;
        // PFCHK3 through the packed-row digest. The manifest is content-addressed.
        let mut prefix = [0; 6 + 48 + 8 + 48 + 4 + 48 + 48 + 8 + 8 + 32];
        manifest.read_exact_at(&mut prefix, 0)?;
        let sum: Sum = prefix[prefix.len() - 32..]
            .try_into()
            .map_err(|_| bad("checkpoint manifest prefix"))?;
        let length = u64::from_be_bytes(
            prefix[prefix.len() - 40..prefix.len() - 32]
                .try_into()
                .map_err(|_| bad("checkpoint manifest prefix"))?,
        );
        verify_file(&path.join("rows"), length, sum)?;
        let mut seen = 0;
        for entry in fs::read_dir(dir.join("wal"))? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| bad("checkpoint format segment"))?;
            let h = u64::from_str_radix(name, 16).map_err(|_| bad("checkpoint format segment"))?;
            if h == 0 || name != format!("{h:016x}") || !entry.file_type()?.is_file() {
                return Err(bad("checkpoint format segment"));
            }
            if h <= self.installed_height {
                continue;
            }
            if let Some((length, sum)) = self.segments.get(&h) {
                verify_file(&entry.path(), *length, *sum)?;
                seen += 1;
            } else if Some(h) != self.height.checked_add(1) || entry.metadata()?.len() != 0 {
                return Err(bad("checkpoint format suffix"));
            }
        }
        if seen != self.segments.len() {
            return Err(bad("checkpoint format missing segment"));
        }
        Ok(())
    }
}
