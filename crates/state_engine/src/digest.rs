use crate::*;
use rayon::prelude::*;
use sha3::{Digest, Sha3_384};
pub(crate) fn hash(tag: u8, parts: &[&[u8]]) -> Hash {
    #[cfg(feature = "work-counts")]
    crate::work::tick(&crate::work::HASHES);
    let mut h = Sha3_384::new();
    h.update([tag]);
    for p in parts {
        h.update(p)
    }
    h.finalize().into()
}
pub(crate) fn sealed_length(value_bytes: usize) -> Result<u32> {
    u32::try_from(value_bytes)
        .ok()
        .and_then(|n| n.checked_add(49))
        .ok_or_else(|| bad("sealed value length"))
}
/// Compute the domain-wrapped root for an already validated chain ID (`1..=64` bytes).
pub(crate) fn wrap_validated(chain: &[u8], genesis: &Hash, version: u32, bare: &Hash) -> Hash {
    let len = chain.len() as u16;
    hash(
        4,
        &[
            b"postfiat.state.sbk1",
            &len.to_be_bytes(),
            chain,
            genesis,
            &version.to_be_bytes(),
            bare,
        ],
    )
}

/// Bind the bare tree root to the chain ID, genesis digest and active version.
pub fn wrap(chain: &[u8], genesis: &Hash, version: u32, bare: &Hash) -> Result<Hash> {
    if !(1..=64).contains(&chain.len()) {
        return Err(bad("chain ID length"));
    }
    Ok(wrap_validated(chain, genesis, version, bare))
}
pub(crate) fn bit(path: &Hash, d: usize) -> bool {
    path[d / 8] & (128 >> (d % 8)) != 0
}

/// Compute the canonical bare root from supplied key/value bytes in any order.
/// Duplicate keys and colliding paths return an error, including equal-value duplicates.
pub fn bare_root<K: AsRef<[u8]>, V: AsRef<[u8]>>(
    rows: impl IntoIterator<Item = (K, V)>,
) -> Result<Hash> {
    let mut entries = Vec::new();
    for (k, v) in rows {
        u32::try_from(k.as_ref().len()).map_err(|_| bad("key length"))?;
        sealed_length(v.as_ref().len())?;
        let p = hash(3, &[k.as_ref()]);
        entries.push((p, hash(0, &[&p, &hash(2, &[v.as_ref()])])));
    }
    entries.par_sort_unstable_by_key(|row| row.0);
    if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(bad("duplicate or colliding paths"));
    }
    sorted_fold(
        &entries,
        0,
        |r| &r.0,
        || [0; 48],
        |r| r.1,
        |l, r| hash(1, &[&l, &r]),
    )
}
pub(crate) fn sorted_fold<E: Sync, N: Send>(
    rows: &[E],
    depth: usize,
    path: fn(&E) -> &Hash,
    empty: fn() -> N,
    leaf: fn(&E) -> N,
    branch: fn(N, N) -> N,
) -> Result<N> {
    match rows {
        [] => Ok(empty()),
        [r] => Ok(leaf(r)),
        _ => {
            if depth >= 384 {
                return Err(bad("duplicate or colliding paths"));
            }
            let split = rows.partition_point(|r| !bit(path(r), depth));
            let left = || sorted_fold(&rows[..split], depth + 1, path, empty, leaf, branch);
            let right = || sorted_fold(&rows[split..], depth + 1, path, empty, leaf, branch);
            let (l, r) = if rows.len() > 8192 {
                rayon::join(left, right)
            } else {
                (left(), right())
            };
            Ok(branch(l?, r?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sealed_frame_boundaries_without_giant_allocations() {
        let max = u32::MAX as usize - 49;
        assert_eq!(sealed_length(max).unwrap(), u32::MAX);
        assert!(sealed_length(max + 1).is_err());
        assert!(sealed_length(usize::MAX).is_err());
    }
}
