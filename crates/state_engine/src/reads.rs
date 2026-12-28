//! Issue positioned reads in file/offset order and restore the caller's order
//! by index. The blocking fallback also runs on the bounded value-reader pool.
use crate::{tree::Row, Config, Result};
use rayon::prelude::*;
use std::{collections::HashMap, os::fd::AsRawFd};

type Completed = Vec<(usize, Vec<u8>)>;
const DEPTH: usize = 128;

pub(crate) fn batch(mut reads: Vec<(usize, &Row)>, c: &Config) -> Result<Completed> {
    if reads.is_empty() {
        return Ok(Vec::new());
    }
    c.event("parent value batch")?;
    reads.sort_unstable_by_key(|(_, r)| (r.file.as_raw_fd(), r.offset));
    if c.readers.is_none() && reads.len() < 2 * crate::codec::MIN_KEYS_PER_JOB {
        return reads.iter().map(|(i, r)| Ok((*i, r.sealed(c)?))).collect();
    }
    let read = || {
        if reads.len() >= 32 {
            thread_local! { static RING: Option<tokio_uring::Runtime> =
            tokio_uring::Runtime::new(&tokio_uring::builder()).ok(); }
            if let Some(result) = RING.with(|rt| rt.as_ref().map(|rt| rt.block_on(queued(&reads))))
            {
                let completed = result?;
                completed
                    .par_iter()
                    .zip(&reads)
                    .try_for_each(|((_, bytes), (_, row))| row.authenticate(c, bytes))?;
                c.event("queued value reads")?;
                return Ok(completed);
            }
        }
        reads
            .par_iter()
            .map(|(index, r)| Ok((*index, r.sealed(c)?)))
            .collect()
    };
    // Enter a worker before starting an io_uring runtime on the larger batches.
    match &c.readers {
        Some(pool) => pool.install(read),
        None => rayon::join(read, || ()).0,
    }
}

async fn queued(reads: &[(usize, &Row)]) -> Result<Completed> {
    let mut files = HashMap::new();
    for (_, row) in reads {
        if let std::collections::hash_map::Entry::Vacant(entry) = files.entry(row.file.as_raw_fd())
        {
            entry.insert(tokio_uring::fs::File::from_std(row.file.try_clone()?));
        }
    }
    let mut completed = Vec::with_capacity(reads.len());
    for chunk in reads.chunks(DEPTH) {
        let jobs = chunk.iter().map(|(index, row)| {
            let f = &files[&row.file.as_raw_fd()];
            async move {
                let (result, buf) = f.read_exact_at(vec![0; row.len as usize], row.offset).await;
                result.map(|()| (*index, buf))
            }
        });
        for result in futures_util::future::join_all(jobs).await {
            completed.push(result?);
        }
    }
    Ok(completed)
}
