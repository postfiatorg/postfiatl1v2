//! Process resident limit shared by foreground work, readers and compaction.
//! Reservations deliberately count pending bytes even after they become resident.
use crate::*;
use std::{
    fs,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
#[derive(Default)]
pub(crate) struct Usage {
    pending: Mutex<usize>,
    leases: AtomicUsize,
}
pub(crate) struct Memory(Arc<Usage>, usize);
impl Drop for Memory {
    fn drop(&mut self) {
        *self.0.pending.lock().unwrap() -= self.1;
    }
}
pub(crate) struct Lease {
    usage: Arc<Usage>,
    _slot: fs::File,
    witness: Option<Arc<dyn Witness>>,
}
impl Lease {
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
        let mut pending = self.usage.pending.lock().unwrap();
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
        use std::os::fd::AsRawFd;
        // GENESIS is a permanent inode. Independent open-file-description
        // locks bound snapshots across engine reopen, including another process.
        let slot = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("GENESIS"))?;
        for index in 0..self.lease_limit {
            // SAFETY: flock has no invalid zero representation. The kernel
            // receives a fully initialized range and a live file descriptor.
            let mut range: libc::flock = unsafe { std::mem::zeroed() };
            range.l_type = libc::F_WRLCK as _;
            range.l_whence = libc::SEEK_SET as _;
            range.l_start = i64::try_from(index).map_err(|_| bad("lease index"))?;
            range.l_len = 1;
            if unsafe { libc::fcntl(slot.as_raw_fd(), libc::F_OFD_SETLK, &range) } < 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) {
                    continue;
                }
                return Err(error);
            }

            self.usage
                .leases
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < self.lease_limit).then_some(n + 1)
                })
                .map_err(|_| bad("reader lease limit"))?;
            return Ok(Lease {
                usage: self.usage.clone(),
                _slot: slot,
                witness,
            });
        }
        Err(bad("reader lease limit"))
    }
    pub fn reader_leases(&self) -> usize {
        self.usage.leases.load(Ordering::Acquire)
    }
}
