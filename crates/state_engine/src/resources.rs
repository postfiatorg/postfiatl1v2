//! Process resident limit shared by foreground work, readers and compaction.
//! Reservations deliberately count pending bytes even after they become resident.
use crate::*;
use std::{
    fs,
    os::fd::AsRawFd,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, PoisonError,
    },
};
pub(crate) enum StoreFile {
    Plain(fs::File),
    Locked(fs::File),
}

impl StoreFile {
    pub(crate) fn exclusive(file: fs::File) -> std::result::Result<Self, fs::TryLockError> {
        file.try_lock()?;
        Ok(Self::Locked(file))
    }

    pub(crate) fn exclusive_wait(file: fs::File) -> Result<Self> {
        file.lock()?;
        Ok(Self::Locked(file))
    }

    pub(crate) fn shared(file: fs::File) -> Result<Self> {
        file.lock_shared()?;
        Ok(Self::Locked(file))
    }
}

impl std::ops::Deref for StoreFile {
    type Target = fs::File;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Plain(file) | Self::Locked(file) => file,
        }
    }
}

impl Drop for StoreFile {
    fn drop(&mut self) {
        if let Self::Locked(file) = self {
            let _ = file.unlock();
        }
    }
}

#[derive(Default)]
pub(crate) struct Usage {
    pending: Mutex<usize>,
    leases: AtomicUsize,
}
pub(crate) struct Memory(Arc<Usage>, usize);
impl Drop for Memory {
    fn drop(&mut self) {
        *self
            .0
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner) -= self.1;
    }
}
// Each snapshot owns a distinct open file description and one byte-range lock.
struct Slot {
    file: fs::File,
    index: i64,
}
impl Slot {
    fn set(file: &fs::File, index: i64, kind: libc::c_int) -> Result<()> {
        // SAFETY: the lock range is initialized and the file descriptor is live.
        let mut range: libc::flock = unsafe { std::mem::zeroed() };
        range.l_type = kind as _;
        range.l_whence = libc::SEEK_SET as _;
        range.l_start = index;
        range.l_len = 1;
        loop {
            if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &range) } == 0 {
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        // A child between fork and exec may still hold this file description.
        // End the lock with the owning lease even while that descriptor exists.
        let _ = Self::set(&self.file, self.index, libc::F_UNLCK);
    }
}
pub(crate) struct Lease {
    usage: Arc<Usage>,
    _slot: Slot,
    small_read: Mutex<(usize, Option<Memory>)>,
    witness: Option<Arc<dyn Witness>>,
}
impl Lease {
    // Reuse one reservation for sequential point reads on a lease. Overlapping
    // readers independently reserve their buffers and never borrow the same credit.
    pub fn read<T>(&self, bytes: usize, c: &Config, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if bytes <= 4096 {
            if let Ok(mut credit) = self.small_read.try_lock() {
                if credit.0 < bytes {
                    credit.1 = None;
                    let chunk = bytes.saturating_mul(8).min(32 << 10);
                    let reserved = c.memory(chunk).or_else(|e| {
                        if chunk > bytes {
                            c.memory(bytes)
                        } else {
                            Err(e)
                        }
                    })?;
                    credit.0 = reserved.1;
                    credit.1 = Some(reserved);
                }
                // Returned Vecs can outlive this call. Consume credit even if
                // the caller retains every result, then resample before refill.
                credit.0 -= bytes;
                return f();
            }
        }
        let _memory = c.memory(bytes)?;
        f()
    }
    pub fn available(&self, pinned: Tip) -> Result<()> {
        if let Some(w) = &self.witness {
            let current = w.current()?;
            if current.0 < pinned.0 || (current.0 == pinned.0 && current.1 != pinned.1) {
                return Err(bad("pinned reader witness conflict"));
            }
        }
        Ok(())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.usage.leases.fetch_sub(1, Ordering::AcqRel);
    }
}
pub(crate) fn proc_kib(field: &str) -> Result<usize> {
    let status = fs::read_to_string("/proc/self/status")?;
    status
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        .ok_or_else(|| bad("process resident accounting"))
}
impl Config {
    pub(crate) fn memory(&self, bytes: usize) -> Result<Memory> {
        let mut pending = self
            .usage
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let rss = proc_kib("VmRSS:")?.saturating_mul(1024);
        if rss.saturating_add(*pending).saturating_add(bytes) > self.resident_limit {
            return Err(bad("total resident limit"));
        }
        *pending += bytes;
        Ok(Memory(self.usage.clone(), bytes))
    }
    pub(crate) fn lease(
        &self,
        dir: &std::path::Path,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Lease> {
        // GENESIS is a permanent inode. Independent open-file-description
        // locks bound snapshots across engine reopen, including another process.
        let slot = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("GENESIS"))?;
        for index in 0..self.lease_limit {
            let index = i64::try_from(index).map_err(|_| bad("lease index"))?;
            if let Err(error) = Slot::set(&slot, index, libc::F_WRLCK) {
                if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) {
                    continue;
                }
                return Err(error);
            }
            let slot = Slot { file: slot, index };
            self.usage
                .leases
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < self.lease_limit).then_some(n + 1)
                })
                .map_err(|_| bad("reader lease limit"))?;
            return Ok(Lease {
                usage: self.usage.clone(),
                _slot: slot,
                small_read: Mutex::default(),
                witness,
            });
        }
        Err(bad("reader lease limit"))
    }
    pub fn reader_leases(&self) -> usize {
        self.usage.leases.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_a_lease_releases_its_slot_with_a_duplicated_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        fs::File::create(dir.path().join("GENESIS")).unwrap();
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
        )
        .unwrap();
        let lease = config.lease(dir.path(), None).unwrap();
        // A process between fork and exec holds this same open file description.
        let inherited = lease._slot.file.try_clone().unwrap();
        assert!(config.lease(dir.path(), None).is_err());
        drop(lease);
        let replacement = config.lease(dir.path(), None).unwrap();
        drop(inherited);
        assert!(config.lease(dir.path(), None).is_err());
        drop(replacement);
        assert_eq!(config.reader_leases(), 0);
    }
}
