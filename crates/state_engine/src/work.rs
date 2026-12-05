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
