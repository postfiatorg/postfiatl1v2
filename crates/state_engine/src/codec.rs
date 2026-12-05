use crate::*;
use hmac::{Hmac, Mac};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use sha3::Sha3_384;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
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
    if v.len() < 49 || v[0] != 1 {
        return Err(bad("seal header"));
    }
    mac(c, k, &v[49..])?
        .verify_slice(&v[1..49])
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
pub(crate) fn get_blob<'a>(s: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = u32::from_be_bytes(take(s, 4)?.try_into().unwrap());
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
type Candidate<'a> = (&'a [u8], (Hash, Option<&'a [u8]>));
fn net_candidates(
    changes: &[Change],
    path_of: impl Fn(&[u8]) -> Hash,
) -> Result<Vec<Candidate<'_>>> {
    let mut last = BTreeMap::new();
    let mut paths = HashMap::new();
    for change in changes {
        let (k, v) = change.parts();
        let path = path_of(k);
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
    b: Block,
    file: Arc<File>,
    offset: u64,
) -> Result<Staged> {
    let c = &parent.config;
    let _stage = c.memory(c.stage_budget)?;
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
    let found = keys
        .par_iter()
        .map(|(k, (p, _))| parent.tree.find(k, p))
        .collect::<Result<Vec<_>>>()?;
    for old in found.iter().flatten() {
        memory = checked(memory, old.len as usize)?;
    }
    if memory > c.stage_budget {
        return Err(bad("parent read budget"));
    }
    c.event("parent paths checked")?;
    let read = || {
        keys.into_par_iter()
            .zip(found)
            .map(|((k, (path, v)), row)| {
                let old = row.map(|r| r.read(c)).transpose()?;
                Ok((k, path, v, old.as_deref() != v, row.map(|r| r.value)))
            })
            .collect::<Result<Vec<_>>>()
    };
    let ops = match &c.readers {
        Some(pool) => pool.install(read),
        None => read(),
    }?;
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
    // One edited path can allocate at most 384 branch Arcs. Charge before
    // allocating the record or path copies, including Arc headers and allocator rounding.
    let branches = count
        .checked_mul(384 * 128)
        .ok_or_else(|| bad("branch budget"))?;
    if checked(checked(checked(memory, size)?, size)?, branches)? > c.stage_budget {
        return Err(bad("tree staging budget"));
    }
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
    let tree = parent.tree.patch(&patch, 0)?;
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
            rows,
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
