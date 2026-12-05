//! Fixed Part S storage qualification workload. Run with scripts/test-state-engine-growth.
mod common;
mod compaction;
use common::*;
use postfiat_state_engine::*;
use rayon::prelude::*;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};
fn prepare(dir: &Path, n: u64) -> Result<()> {
    let mut order: Vec<_> = (0..n)
        .into_par_iter()
        .map(|i| (digest(3, &key(i)), i))
        .collect();
    order.par_sort_unstable();
    let mut positions = vec![0u64; n as usize];
    let mut offset = 0u64;
    for (_, i) in &order {
        let id = *i;
        let pos = offset + 8 + key(id).len() as u64;
        positions[id as usize] = pos;
        offset = pos + 49 + size(id) as u64
    }
    let mut offsets = BufWriter::new(File::create_new(dir.join("positions"))?);
    for pos in positions {
        offsets.write_all(&pos.to_be_bytes())?
    }
    offsets.flush()?;
    let rows = order
        .into_iter()
        .map(|(_, i)| (key(i), value(i, 0, size(i))));
    Engine::create_sorted(
        &dir.join("base"),
        config(n),
        rows,
        |_, _| Err(std::io::Error::other("prepare only")),
        None,
    )?;
    Ok(())
}
#[cfg(feature = "work-counts")]
mod measure;
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    let n = a[2].parse().unwrap();
    let dir = Path::new(&a[1]);
    #[cfg(feature = "work-counts")]
    if let Some(mode) = a.get(3) {
        if mode == "compaction" {
            return compaction::run(dir, n);
        }
        return measure::run(dir, n, mode);
    }
    prepare(dir, n)
}
