use super::*;

#[derive(Debug)]
struct AdmissionVersionConflict(&'static str);

impl std::fmt::Display for AdmissionVersionConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for AdmissionVersionConflict {}

pub fn admission_version_conflict(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, AdmissionVersionConflict(message))
}

pub fn is_admission_version_conflict(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|e| e.is::<AdmissionVersionConflict>())
}

/// An open version of the durable pending file. Holding the descriptor pins
/// its inode across the atomic rename used by NodeStore writers. The version
/// contract requires atomic replacement for complete file rewrites.
pub struct AdmissionMempoolFile {
    file: Option<File>,
    #[cfg(unix)]
    version: Option<FileVersion>,
    key_fingerprint: String,
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
struct FileVersion {
    device: u64,
    inode: u64,
    size: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

#[cfg(unix)]
impl From<fs::Metadata> for FileVersion {
    fn from(m: fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
        }
    }
}

impl AdmissionMempoolFile {
    pub fn same_version(&self, other: &Self) -> bool {
        #[cfg(unix)]
        {
            self.version == other.version && self.key_fingerprint == other.key_fingerprint
        }
        #[cfg(not(unix))]
        {
            let _ = other;
            false
        }
    }
}

impl NodeStore {
    pub fn open_admission_mempool(&self) -> io::Result<AdmissionMempoolFile> {
        self.open_admission_file(&self.data_dir.join(MEMPOOL_FILE))
    }

    pub fn admission_receipt_files(&self) -> io::Result<AdmissionReceiptFiles> {
        let append = self.data_dir.join(RECEIPTS_APPEND_FILE);
        Ok(AdmissionReceiptFiles([
            self.open_admission_file(&self.data_dir.join(RECEIPTS_FILE))?,
            self.open_admission_file(&append)?,
            self.open_admission_file(&Self::jsonl_head_path(&append))?,
            self.open_admission_file(&self.data_dir.join(CHAIN_TIP_FILE))?,
            self.open_admission_file(&self.data_dir.join(GENESIS_FILE))?,
        ]))
    }

    fn open_admission_file(&self, path: &Path) -> io::Result<AdmissionMempoolFile> {
        let file = match File::open(path) {
            Ok(file) => Some(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        self.admission_file_version(file)
    }

    /// Pin the serialized file before publication, then sample its metadata
    /// after rename. The caller holds the mempool mutation lock.
    pub fn write_admission_mempool_unlocked(
        &self,
        state: &MempoolState,
    ) -> io::Result<Option<AdmissionMempoolFile>> {
        let mut pinned = None;
        self.write_json_checked(self.data_dir.join(MEMPOOL_FILE), state, |temporary| {
            pinned = Some(File::open(temporary)?);
            Ok(())
        })?;
        // A successful durable write stands even if cache initialization fails.
        Ok(self.admission_file_version(pinned).ok())
    }

    fn admission_file_version(&self, file: Option<File>) -> io::Result<AdmissionMempoolFile> {
        Ok(AdmissionMempoolFile {
            #[cfg(unix)]
            version: file
                .as_ref()
                .map(File::metadata)
                .transpose()?
                .map(Into::into),
            file,
            key_fingerprint: self.integrity_key.fingerprint(),
        })
    }

    pub fn read_admission_mempool(
        &self,
        opened: &mut AdmissionMempoolFile,
    ) -> io::Result<MempoolState> {
        if self.allow_legacy_migration || self.integrity_key.fingerprint() != opened.key_fingerprint
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "admission requires the same authenticated store",
            ));
        }
        let Some(file) = opened.file.as_mut() else {
            return Ok(MempoolState::empty());
        };
        #[cfg(feature = "admission-work-counts")]
        WORK_COUNT.with(|n| n.set(n.get() + 1));
        let path = self.data_dir.join(MEMPOOL_FILE);
        enforce_serialized_size("state file", file.metadata()?.len(), MAX_STATE_FILE_BYTES)?;
        file.rewind()?;
        let mut raw = String::new();
        file.take(MAX_STATE_FILE_BYTES + 1)
            .read_to_string(&mut raw)?;
        enforce_serialized_size("state file", raw.len() as u64, MAX_STATE_FILE_BYTES)?;
        let body = self.verify_file_body(&path, "state file", raw)?;
        #[cfg(unix)]
        if opened.version != Some(file.metadata()?.into()) {
            return Err(admission_version_conflict(
                "pending file changed during read",
            ));
        }
        serde_json::from_str(&body).map_err(|error| parse_error(&path, "state file", error))
    }
}

/// Legacy receipt snapshots include the base, append log, accepted head and chain context.
pub struct AdmissionReceiptFiles([AdmissionMempoolFile; 5]);

impl AdmissionReceiptFiles {
    pub fn same_version(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a.same_version(b))
    }
}

#[cfg(all(test, unix))]
#[test]
fn authenticated_pending_read_retains_descriptor() {
    use std::os::unix::fs::MetadataExt;
    let path = std::env::temp_dir().join(format!("admission-pin-{}", std::process::id()));
    let store = NodeStore::new(&path);
    store.write_mempool(&MempoolState::empty()).unwrap();
    let mut opened = store.open_admission_mempool().unwrap();
    store.read_admission_mempool(&mut opened).unwrap();
    let identity = fs::metadata(path.join(MEMPOOL_FILE)).unwrap().ino();
    store.write_mempool(&MempoolState::empty()).unwrap();
    assert_eq!(
        opened.file.as_ref().unwrap().metadata().unwrap().ino(),
        identity
    );
    assert_ne!(
        fs::metadata(path.join(MEMPOOL_FILE)).unwrap().ino(),
        identity
    );
    fs::remove_dir_all(path).unwrap();
}

#[cfg(feature = "admission-work-counts")]
std::thread_local! {
    #[doc(hidden)]
    pub static BEFORE_MEMPOOL_MUTATION: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}
