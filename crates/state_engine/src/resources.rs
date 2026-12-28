//! Engine memory budget shared by foreground work, readers and compaction.
//!
//! The budget counts only memory this engine owns: the resident index of the
//! published tip, the edits retained for a checkpoint in flight, the state
//! its host holds on its behalf, and every live reservation. It never samples the process. Verifying keys, caches and
//! network buffers of the host process cannot exhaust it, and its decisions
//! are a pure function of engine state.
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
    // Long-lived engine memory. Reservations cover transient work only.
    index: AtomicUsize,
    overlay: AtomicUsize,
    host: AtomicUsize,
}
/// Charged for each row of the published tip: its resident slot, its share of
/// the upper branches and its bucket header.
pub(crate) const INDEX_ROW_BYTES: usize = 160;
/// Charged for each edit retained while a checkpoint is in flight: its map
/// entry and the leaf it keeps alive. A delete retains its entry too, so the
/// charge follows retained entries and not the live row count.
pub(crate) const OVERLAY_ENTRY_BYTES: usize =
    std::mem::size_of::<(Hash, tree::Tree)>() + INDEX_ROW_BYTES;
/// Engine-owned memory, in bytes, charged against [`Limits::resident`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryUsage {
    /// Resident index of the published tip.
    pub index: usize,
    /// Edits retained for a checkpoint in flight, deletions included.
    pub overlay: usize,
    /// State the host reported with [`Engine::set_host_state_bytes`].
    pub host: usize,
    /// Live reservations for staging, reads, replay and compaction.
    pub reserved: usize,
    /// The configured budget.
    pub limit: usize,
}
impl MemoryUsage {
    pub fn total(&self) -> usize {
        self.index
            .saturating_add(self.overlay)
            .saturating_add(self.host)
            .saturating_add(self.reserved)
    }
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
impl Config {
    pub(crate) fn memory(&self, bytes: usize) -> Result<Memory> {
        let mut pending = self
            .usage
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let owned = self.owned();
        if owned.saturating_add(*pending).saturating_add(bytes) > self.resident_limit {
            return Err(bad("engine memory budget"));
        }
        *pending += bytes;
        Ok(Memory(self.usage.clone(), bytes))
    }
    /// Engine-owned memory currently charged against the budget.
    pub fn memory_usage(&self) -> MemoryUsage {
        MemoryUsage {
            index: self.usage.index.load(Ordering::Acquire),
            overlay: self.usage.overlay.load(Ordering::Acquire),
            host: self.usage.host.load(Ordering::Acquire),
            reserved: *self
                .usage
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            limit: self.resident_limit,
        }
    }
    pub(crate) fn set_index_rows(&self, rows: u64) {
        let bytes = usize::try_from(rows)
            .unwrap_or(usize::MAX)
            .saturating_mul(INDEX_ROW_BYTES);
        self.usage.index.store(bytes, Ordering::Release);
    }
    /// Charge the edits retained for a checkpoint in flight. Call it with the
    /// overlay locked, so that the charge follows the map it describes.
    pub(crate) fn set_overlay_entries(&self, entries: usize) {
        self.usage.overlay.store(
            entries.saturating_mul(OVERLAY_ENTRY_BYTES),
            Ordering::Release,
        );
    }
    /// Report the bytes of decoded state the host keeps resident for the
    /// engine opened with this configuration or a clone of it. A host uses
    /// this handle while `Engine::open` replays, before it has the engine.
    pub fn set_host_state_bytes(&self, bytes: usize) {
        self.usage.host.store(bytes, Ordering::Release);
    }
    fn owned(&self) -> usize {
        self.usage
            .index
            .load(Ordering::Acquire)
            .saturating_add(self.usage.overlay.load(Ordering::Acquire))
            .saturating_add(self.usage.host.load(Ordering::Acquire))
    }
    /// Check, before anything is written, the long-lived memory a block would
    /// leave charged once it is published: `rows` index rows, `overlay`
    /// retained edits and the host's state (`None` keeps the current report).
    ///
    /// A block that grows this memory must leave room for one more stage
    /// reservation, so the tip it publishes can always be followed. A block
    /// that does not grow it always fits, so capacity can be recovered.
    pub(crate) fn publication_fits(
        &self,
        rows: u64,
        overlay: usize,
        host: Option<usize>,
    ) -> Result<()> {
        let projected = usize::try_from(rows)
            .unwrap_or(usize::MAX)
            .saturating_mul(INDEX_ROW_BYTES)
            .saturating_add(overlay.saturating_mul(OVERLAY_ENTRY_BYTES))
            .saturating_add(host.unwrap_or_else(|| self.usage.host.load(Ordering::Acquire)));
        if projected > self.owned()
            && projected.saturating_add(self.stage_budget) > self.resident_limit
        {
            return Err(bad("engine memory budget"));
        }
        Ok(())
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
