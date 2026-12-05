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
pub(crate) struct Lease(Arc<Usage>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.leases.fetch_sub(1, Ordering::AcqRel);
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
    pub(crate) fn lease(&self) -> Result<Lease> {
        self.usage
            .leases
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.lease_limit).then_some(n + 1)
            })
            .map_err(|_| bad("reader lease limit"))?;
        Ok(Lease(self.usage.clone()))
    }
    pub fn reader_leases(&self) -> usize {
        self.usage.leases.load(Ordering::Acquire)
    }
}
