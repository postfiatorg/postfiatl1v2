//! Counters and deliberate negative controls for the foreground growth test.
use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};
pub(crate) static HASHES: AtomicU64 = AtomicU64::new(0);
pub(crate) static NODES: AtomicU64 = AtomicU64::new(0);
pub(crate) static VISITS: AtomicU64 = AtomicU64::new(0);
pub fn counters() -> [u64; 3] {
    [&HASHES, &NODES, &VISITS].map(|n| n.load(Ordering::Relaxed))
}
pub(crate) fn tick(n: &AtomicU64) {
    n.fetch_add(1, Ordering::Relaxed);
}
pub fn scan_index(view: &View) -> Result<()> {
    view.tree.visit(&mut |r| {
        std::hint::black_box(r.digest);
        Ok(())
    })
}

/// Cumulative physical reads charged by Linux to this engine's dedicated
/// value-read workers. Sampling a thread's own counters does not read the pack.
pub fn value_worker_read_bytes(config: &Config) -> Result<u64> {
    let pool = config
        .readers
        .as_ref()
        .ok_or_else(|| bad("dedicated read workers required"))?;
    pool.broadcast(|_| {
        let io = std::fs::read_to_string("/proc/thread-self/io")?;
        io.lines()
            .find_map(|l| l.strip_prefix("read_bytes:"))
            .and_then(|v| v.trim().parse::<u64>().ok())
            .ok_or_else(|| bad("thread I/O counters"))
    })
    .into_iter()
    .sum()
}
