use super::*;

/// An open version of the durable pending file. Holding the descriptor pins
/// its inode across the atomic rename used by mempool writers.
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
        let file = match File::open(self.data_dir.join(MEMPOOL_FILE)) {
            Ok(file) => Some(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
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
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "pending file changed during read",
            ));
        }
        serde_json::from_str(&body).map_err(|error| parse_error(&path, "state file", error))
    }
}
