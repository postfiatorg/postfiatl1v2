//! Immutable binary index. A view owns the files behind every reachable leaf.
use crate::*;
use sha3::{Digest, Sha3_384};
use std::{fs::File, os::unix::fs::FileExt, sync::Arc};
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
pub fn wrap(chain: &[u8], genesis: &Hash, version: u32, bare: &Hash) -> Result<Hash> {
    let len = u16::try_from(chain.len()).map_err(|_| bad("chain ID length"))?;
    Ok(hash(
        4,
        &[
            b"postfiat.state.sbk1",
            &len.to_be_bytes(),
            chain,
            genesis,
            &version.to_be_bytes(),
            bare,
        ],
    ))
}
pub(crate) fn bit(path: &Hash, d: usize) -> bool {
    path[d / 8] & (128 >> (d % 8)) != 0
}
#[derive(Clone)]
pub(crate) struct Row {
    pub key: Box<[u8]>,
    pub path: Hash,
    pub value: Hash,
    pub digest: Hash,
    pub file: Arc<File>,
    pub offset: u64,
    pub len: u32,
}
impl Row {
    pub fn new(key: Vec<u8>, value: Hash, file: Arc<File>, offset: u64, len: u32) -> Self {
        let path = hash(3, &[&key]);
        let digest = hash(0, &[&path, &value]);
        Self {
            key: key.into(),
            path,
            value,
            digest,
            file,
            offset,
            len,
        }
    }
    pub fn read(&self, config: &Config) -> Result<Vec<u8>> {
        let mut bytes = vec![0; self.len as usize];
        self.file.read_exact_at(&mut bytes, self.offset)?;
        codec::verify_seal(config, &self.key, &bytes)?;
        if hash(2, &[&bytes[49..]]) != self.value {
            return Err(bad("row value hash"));
        }
        bytes.drain(..49);
        Ok(bytes)
    }
}
#[derive(Clone, Default)]
pub(crate) enum Tree {
    #[default]
    Empty,
    Leaf(Arc<Row>),
    Branch(Arc<Branch>),
}
pub(crate) struct Branch {
    children: [Tree; 2],
    digest: Hash,
}
impl Tree {
    pub fn digest(&self) -> Hash {
        match self {
            Self::Empty => [0; 48],
            Self::Leaf(r) => r.digest,
            Self::Branch(n) => n.digest,
        }
    }
    fn pair(left: Self, right: Self) -> Self {
        match (&left, &right) {
            (Self::Empty, Self::Leaf(_)) => right,
            (Self::Leaf(_), Self::Empty) | (Self::Empty, Self::Empty) => left,
            _ => Self::Branch(Arc::new(Branch {
                digest: hash(1, &[&left.digest(), &right.digest()]),
                children: [left, right],
            })),
        }
    }
    pub fn find(&self, key: &[u8], path: &Hash) -> Result<Option<&Row>> {
        let mut node = self;
        let mut depth = 0;
        loop {
            #[cfg(feature = "work-counts")]
            crate::work::tick(&crate::work::NODES);

            match node {
                Self::Empty => return Ok(None),
                Self::Leaf(row) => {
                    if hash(0, &[&row.path, &row.value]) != row.digest
                        || hash(3, &[&row.key]) != row.path
                    {
                        return Err(bad("leaf digest"));
                    }
                    if path != &row.path {
                        return Ok(None);
                    }
                    if key != row.key.as_ref() {
                        return Err(bad("key collision"));
                    }
                    return Ok(Some(row));
                }
                Self::Branch(n) => {
                    if depth >= 384
                        || hash(1, &[&n.children[0].digest(), &n.children[1].digest()]) != n.digest
                    {
                        return Err(bad("membership path"));
                    }
                    node = &n.children[usize::from(bit(path, depth))];
                    depth += 1
                }
            }
        }
    }
    pub fn build(rows: &[Arc<Row>], d: usize) -> Result<Self> {
        match rows {
            [] => Ok(Self::Empty),
            [r] => Ok(Self::Leaf(r.clone())),
            _ => {
                if d == 384 {
                    return Err(bad("duplicate or colliding genesis key"));
                }
                let m = rows.partition_point(|r| !bit(&r.path, d));
                let (l, r) = if rows.len() > 8192 {
                    rayon::join(
                        || Self::build(&rows[..m], d + 1),
                        || Self::build(&rows[m..], d + 1),
                    )
                } else {
                    (
                        Self::build(&rows[..m], d + 1),
                        Self::build(&rows[m..], d + 1),
                    )
                };
                Ok(Self::pair(l?, r?))
            }
        }
    }
    /// Merge sorted patch paths. Clean subtrees keep their original allocation.
    pub fn patch(&self, changes: &[(Hash, Self)], d: usize) -> Result<Self> {
        #[cfg(feature = "work-counts")]
        crate::work::tick(&crate::work::NODES);
        if changes.is_empty() {
            return Ok(self.clone());
        }
        if changes.len() == 1
            && (matches!(self, Self::Empty) || matches!(self,Self::Leaf(r) if r.path==changes[0].0))
        {
            return Ok(changes[0].1.clone());
        }
        if d >= 384 {
            return Err(bad("duplicate patch path"));
        }
        let empty = Self::Empty;
        let (l, r) = match self {
            Self::Empty => (&empty, &empty),
            Self::Leaf(row) => {
                if bit(&row.path, d) {
                    (&empty, self)
                } else {
                    (self, &empty)
                }
            }
            Self::Branch(n) => (&n.children[0], &n.children[1]),
        };
        let m = changes.partition_point(|(path, _)| !bit(path, d));
        let (a, b) = if changes.len() > 64 {
            rayon::join(
                || l.patch(&changes[..m], d + 1),
                || r.patch(&changes[m..], d + 1),
            )
        } else {
            (l.patch(&changes[..m], d + 1), r.patch(&changes[m..], d + 1))
        };
        Ok(Self::pair(a?, b?))
    }
    pub fn visit(&self, f: &mut impl FnMut(&Row) -> Result<()>) -> Result<()> {
        #[cfg(feature = "work-counts")]
        crate::work::tick(&crate::work::VISITS);
        match self {
            Self::Empty => Ok(()),
            Self::Leaf(r) => f(r),
            Self::Branch(n) => {
                n.children[0].visit(f)?;
                n.children[1].visit(f)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_383_bits_and_collision() {
        let file = Arc::new(tempfile::tempfile().unwrap());
        let r = Row::new(vec![], [9; 48], file, 0, 49);
        let mut a = r.clone();
        a.path = [0; 48];
        let mut b = a.clone();
        b.path[47] = 1;
        let a = Arc::new(a);
        let b = Arc::new(b);
        assert!(Tree::build(&[a.clone(), a.clone()], 0).is_err());
        let tree = Tree::build(&[a.clone(), b.clone()], 0).unwrap();
        let mut root = hash(1, &[&a.digest, &b.digest]);
        for _ in 0..383 {
            root = hash(1, &[&root, &[0; 48]])
        }
        assert_eq!(tree.digest(), root);
        assert_eq!(
            tree.patch(&[(b.path, Tree::Empty)], 0).unwrap().digest(),
            a.digest
        );
    }
}
