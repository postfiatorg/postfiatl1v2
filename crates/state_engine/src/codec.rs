use crate::resources::StoreFile;
use crate::*;
use hmac::{Hmac, Mac};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use sha3::Sha3_384;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
pub(crate) fn length(n: usize) -> Result<[u8; 4]> {
    Ok(u32::try_from(n)
        .map_err(|_| bad("field length"))?
        .to_be_bytes())
}
fn mac(c: &Config, k: &[u8], v: &[u8]) -> Result<Hmac<Sha3_384>> {
    let mut m = c.mac.clone();
    m.update(&length(k.len())?);
    m.update(k);
    m.update(&(v.len() as u64).to_be_bytes());
    m.update(v);
    Ok(m)
}
pub(crate) fn seal(c: &Config, k: &[u8], v: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(digest::sealed_length(v.len())? as usize);
    out.push(1);
    out.extend(mac(c, k, v)?.finalize().into_bytes());
    out.extend(v);
    Ok(out)
}
pub(crate) fn verify_seal(c: &Config, k: &[u8], v: &[u8]) -> Result<()> {
    let (header, value) = v.split_at_checked(49).ok_or_else(|| bad("seal header"))?;
    verify_parts(c, k, header, value)
}
pub(crate) fn verify_parts(c: &Config, k: &[u8], header: &[u8], value: &[u8]) -> Result<()> {
    if header.first() != Some(&1) {
        return Err(bad("seal header"));
    }
    mac(c, k, value)?
        .verify_slice(&header[1..])
        .map_err(|_| bad("seal MAC"))
}
pub(crate) fn checked(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or_else(|| bad("size overflow"))
}
pub(crate) fn blob(out: &mut Vec<u8>, s: &[u8]) -> Result<()> {
    out.extend(length(s.len())?);
    out.extend(s);
    Ok(())
}
pub(crate) fn take<'a>(s: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (x, y) = s
        .split_at_checked(n)
        .ok_or_else(|| bad("truncated field"))?;
    *s = y;
    Ok(x)
}
pub(crate) fn take_array<const N: usize>(s: &mut &[u8]) -> Result<[u8; N]> {
    take(s, N)?.try_into().map_err(|_| bad("truncated field"))
}
pub(crate) fn get_blob<'a>(s: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = u32::from_be_bytes(take_array(s)?);
    take(s, n as usize)
}
pub(crate) fn evidence(record: &[u8]) -> Result<&[u8]> {
    if record.len() < 32 {
        return Err(bad("short checksum"));
    }
    let (mut s, sum) = record.split_at(record.len() - 32);
    if Sha256::digest(s).as_slice() != sum
        || take(&mut s, 8)? != (record.len() as u64).to_be_bytes()
        || take(&mut s, 6)? != b"PFWAL2"
    {
        return Err(bad("record checksum, length or magic"));
    }
    take(&mut s, 8 + 48 + 48 + 8 + 48)?;
    for _ in 0..2 {
        match take(&mut s, 1)? {
            [0] => (),
            [1] => {
                take(&mut s, 48)?;
            }
            _ => return Err(bad("optional digest tag")),
        }
    }
    get_blob(&mut s)
}
// An ordinary transfer often changes just two keys. Keep those hashes on the
// writer thread. The larger benchmark batches still split across the pool.
pub(crate) const MIN_KEYS_PER_JOB: usize = 4;
type Candidate<'a> = (&'a [u8], (Hash, Option<&'a [u8]>));
fn net_candidates(
    changes: &[Change],
    path_of: impl Fn(&[u8]) -> Hash + Sync,
) -> Result<Vec<Candidate<'_>>> {
    let mut last = BTreeMap::new();
    let mut paths = HashMap::new();
    let keyed = changes
        .par_iter()
        .with_min_len(MIN_KEYS_PER_JOB)
        .map(|change| {
            let (k, v) = change.parts();
            (path_of(k), k, v)
        })
        .collect::<Vec<_>>();
    for (path, k, v) in keyed {
        if paths.insert(path, k).is_some_and(|old| old != k) {
            return Err(bad("intermediate path collision"));
        }
        last.insert(k, (path, v));
    }
    Ok(last.into_iter().collect())
}
pub(crate) struct Staged {
    pub view: View,
    pub record: Vec<u8>,
    pub patch: Vec<(Hash, tree::Tree)>,
}
pub(crate) fn stage(
    parent: &View,
    evidence: &[u8],
    verify: impl FnOnce(&View, &[u8]) -> Result<Block>,
    claim: Option<Tip>,
    file: Arc<StoreFile>,
    offset: u64,
) -> Result<Staged> {
    let c = &parent.config;
    let _stage = c.memory(c.stage_budget)?;
    let mut parent = parent.snapshot();
    parent.cache = Some(Default::default());
    let b = verify(&parent, evidence)?;
    if let Some(tip) = claim {
        c.event("interpreter finished")?;
        if (b.height, b.id) != tip {
            return Err(bad("claimed identity"));
        }
    }
    if b.height
        != parent
            .height
            .checked_add(1)
            .ok_or_else(|| bad("height overflow"))?
        || b.parent != parent.id
        || b.prior != parent.prior
        || b.due != b.signed_root.is_some()
    {
        return Err(bad("verified block metadata"));
    }
    // Bound the raw interpreter output (including repeated operations) before building any index or record.
    if b.changes.len() > c.work.raw_changes {
        return Err(std::io::Error::other(
            "incremental commitment change budget",
        ));
    }
    let mut memory = evidence.len();
    let mut size = 8 + 6 + 8 + 48 + 48 + 8 + 48 + 2 + 4 + 4 + 4 + 32 + if b.due { 96 } else { 0 };
    size = checked(size, evidence.len())?;
    length(evidence.len())?;
    length(b.receipts.len())?;
    for receipt in &b.receipts {
        memory = checked(memory, checked(receipt.len(), 24)?)?;
        length(receipt.len())?;
        size = checked(checked(size, 4)?, receipt.len())?
    }
    for change in &b.changes {
        let (k, v) = change.parts();
        length(k.len())?;
        if let Some(v) = v {
            digest::sealed_length(v.len())?;
        }
        memory = checked(
            memory,
            checked(checked(k.len(), v.map_or(0, <[u8]>::len))?, 512)?,
        )?;
    }
    if memory > c.stage_budget || size > c.record_budget {
        return Err(bad("staging budget"));
    }
    let keys = net_candidates(&b.changes, |k| digest::hash(3, &[k]))?;
    let cache = parent
        .cache
        .as_ref()
        .map(|cache| cache.lock().map_err(|_| bad("read cache lock poisoned")))
        .transpose()?;
    memory = checked(memory, cache.as_ref().map_or(0, |c| c.bytes))?;
    let found = keys
        .par_iter()
        .with_min_len(MIN_KEYS_PER_JOB)
        .map(|(k, (path, _))| {
            if let Some(cached) = cache.as_ref().and_then(|c| c.values.get(*k)) {
                Ok((None, Some(cached)))
            } else {
                Ok((parent.find(k, path)?, None))
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let mut packed_bytes = parent.packed_bytes;
    let mut reads = Vec::new();
    for (index, ((k, (_, v)), (row, cached))) in keys.iter().zip(&found).enumerate() {
        let old_len = if let Some(row) = row {
            reads.push((index, row));
            memory = checked(memory, row.len as usize)?;
            Some(u64::from(row.len))
        } else {
            cached
                .and_then(|v| v.as_ref())
                .map(|(_, v)| 49 + v.len() as u64)
        };
        if let Some(len) = old_len {
            packed_bytes = packed_bytes
                .checked_sub(8 + k.len() as u64 + len)
                .ok_or_else(|| bad("pack length underflow"))?;
        }
        if let Some(v) = v {
            packed_bytes = packed_bytes
                .checked_add(57 + k.len() as u64 + v.len() as u64)
                .ok_or_else(|| bad("pack length overflow"))?;
        }
    }
    if memory > c.stage_budget {
        return Err(bad("parent read budget"));
    }
    c.event("parent paths checked")?;
    let mut values = vec![None; keys.len()];
    for (index, sealed) in crate::reads::batch(reads, c)? {
        values[index] = Some(sealed);
    }
    let ops: Vec<_> = keys
        .into_par_iter()
        .zip(found)
        .zip(values)
        .with_min_len(MIN_KEYS_PER_JOB)
        .map(|(((k, (path, v)), (row, cached)), sealed)| {
            let old = cached.and_then(|v| v.as_ref());
            let bytes = old
                .map(|(_, v)| v.as_slice())
                .or_else(|| sealed.as_ref().map(|v| &v[49..]));
            (
                k,
                path,
                v,
                bytes != v,
                old.map(|(hash, _)| *hash).or_else(|| row.map(|r| r.value)),
            )
        })
        .collect();
    c.event("parent values checked")?;
    let mut count = 0usize;
    for (k, _, v, changed, old) in &ops {
        if *changed {
            count += 1;
            size = checked(size, checked(6 + 48 * usize::from(old.is_some()), k.len())?)?;
            if let Some(v) = v {
                size = checked(size, checked(53, v.len())?)?
            }
        }
    }
    if size > c.record_budget || checked(memory, size)? > c.stage_budget {
        return Err(bad("record budget"));
    }
    let available = c
        .stage_budget
        .checked_sub(checked(checked(memory, size)?, size)?)
        .ok_or_else(|| bad("tree staging budget"))?;
    let remaining = std::sync::atomic::AtomicUsize::new(available);
    let mut out = Vec::with_capacity(size);
    out.extend((size as u64).to_be_bytes());
    out.extend(b"PFWAL2");
    out.extend(b.height.to_be_bytes());
    out.extend(b.parent);
    out.extend(b.id);
    out.extend(b.prior.0.to_be_bytes());
    out.extend(b.prior.1);
    let roots = out.len();
    if b.due {
        out.push(1);
        out.extend([0; 48]);
        out.push(1);
        out.extend([0; 48]);
    } else {
        out.extend([0, 0]);
    }
    blob(&mut out, evidence)?;
    out.extend(length(b.receipts.len())?);
    for r in &b.receipts {
        blob(&mut out, r)?
    }
    out.extend(length(count)?);
    let mut patch = Vec::with_capacity(count);
    let mut rows = parent.rows;
    // MACs and tagged new-value digests are independent. Keep their results
    // in raw-key order so the serial pass only assigns offsets and emits bytes.
    let prepared = ops
        .into_par_iter()
        .with_min_len(MIN_KEYS_PER_JOB)
        .filter(|op| op.3)
        .map(|(k, path, v, _, old)| {
            let new = v
                .map(|bytes| -> Result<_> { Ok((seal(c, k, bytes)?, digest::hash(2, &[bytes]))) })
                .transpose()?;
            Ok((k, path, new, old))
        })
        .collect::<Result<Vec<_>>>()?;
    for (k, path, v, old) in prepared {
        out.push(if v.is_some() { 1 } else { 2 });
        blob(&mut out, k)?;
        out.push(u8::from(old.is_some()));
        if let Some(h) = old {
            out.extend(h)
        }
        let node = if let Some((sealed, value_hash)) = v {
            out.extend(length(sealed.len())?);
            let pos = offset
                .checked_add(out.len() as u64)
                .ok_or_else(|| bad("journal offset"))?;
            let r = tree::Row::at_path(
                k.to_vec(),
                path,
                value_hash,
                file.clone(),
                pos,
                sealed.len() as u32,
            );
            out.extend(sealed);
            if old.is_none() {
                rows = rows.checked_add(1).ok_or_else(|| bad("row count"))?
            }
            tree::Tree::Leaf(Arc::new(r))
        } else {
            rows = rows.checked_sub(1).ok_or_else(|| bad("row count"))?;
            tree::Tree::Empty
        };
        patch.push((path, node))
    }
    c.event("record encoded")?;
    patch.sort_unstable_by_key(|x| x.0);
    // Charge all prefix workers to one ceiling. Unchanged children retain
    // their authenticated digests, including when a sibling is deleted.
    let patch_left = std::sync::atomic::AtomicUsize::new(c.work.patch_bytes);
    let tree = parent.tree.patch(&patch, 0, &|bytes| {
        use std::sync::atomic::Ordering::Relaxed;
        patch_left
            .fetch_update(Relaxed, Relaxed, |n| n.checked_sub(bytes))
            .map_err(|_| std::io::Error::other("incremental commitment patch budget"))?;
        remaining
            .fetch_update(Relaxed, Relaxed, |n| n.checked_sub(bytes))
            .map(|_| ())
            .map_err(|_| bad("tree staging budget"))
    })?;
    let bare = tree.digest();
    let wrapped = wrap(&c.chain, &c.genesis, b.version, &bare)?;
    let prior = if b.due {
        if b.signed_root != Some(wrapped) {
            return Err(bad("signed root mismatch"));
        }
        out[roots + 1..roots + 49].copy_from_slice(&bare);
        out[roots + 50..roots + 98].copy_from_slice(&wrapped);
        (b.height, wrapped)
    } else {
        parent.prior
    };
    out.extend(Sha256::digest(&out));
    if out.len() != size {
        return Err(bad("internal record length"));
    }
    Ok(Staged {
        view: View {
            tree,
            bare,
            rows,
            packed_bytes,
            height: b.height,
            id: b.id,
            version: b.version,
            prior,
            ..parent.snapshot()
        },
        record: out,
        patch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absent_delete_and_transient_put_claim_the_path_in_both_orders() {
        for reverse in [false, true] {
            let mut changes = vec![
                Change::Delete(b"a".to_vec()),
                Change::Put(b"b".to_vec(), vec![]),
                Change::Delete(b"b".to_vec()),
            ];
            if reverse {
                changes.reverse();
            }
            assert!(net_candidates(&changes, |_| [1; 48]).is_err());
        }
    }
}

#[cfg(test)]
mod small_block_tests {
    use super::*;

    #[test]
    fn two_row_projection_hashes_on_the_calling_thread() {
        let caller = std::thread::current().id();
        let changes = [
            Change::Put(vec![1], vec![2]),
            Change::Put(vec![27], vec![3]),
        ];
        net_candidates(&changes, |key| {
            assert_eq!(std::thread::current().id(), caller);
            digest::hash(3, &[key])
        })
        .unwrap();
    }
}
