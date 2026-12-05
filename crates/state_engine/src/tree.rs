//! Immutable binary index. A view owns the files behind every reachable leaf.
use crate::*;

use crate::digest::{bit, hash, sorted_fold};
use std::{fs::File, os::unix::fs::FileExt, sync::Arc};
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
        self.find_from(key, path, 0, |k| hash(3, &[k]))
    }
    fn find_from(
        &self,
        key: &[u8],
        path: &Hash,
        mut depth: usize,
        key_path: impl Fn(&[u8]) -> Hash,
    ) -> Result<Option<&Row>> {
        let mut node = self;

        loop {
            #[cfg(feature = "work-counts")]
            crate::work::tick(&crate::work::NODES);

            match node {
                Self::Empty => return Ok(None),
                Self::Leaf(row) => {
                    if hash(0, &[&row.path, &row.value]) != row.digest
                        || key_path(&row.key) != row.path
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
    pub fn build_budgeted(rows: &[Arc<Row>], c: &Config) -> Result<Self> {
        // Each distinct prefix shared by adjacent sorted paths creates one branch.
        // Successive adjacent pairs share exactly the shorter of their two prefixes.
        let mut previous = 0;
        let mut branches = 0usize;
        for pair in rows.windows(2) {
            let mut common = 0usize;
            for (&a, &b) in pair[0].path.iter().zip(&pair[1].path) {
                common += (a ^ b).leading_zeros() as usize;
                if a != b {
                    break;
                }
            }
            let prefixes = common + 1;
            branches = branches
                .checked_add(prefixes.saturating_sub(previous))
                .ok_or_else(|| bad("index size"))?;
            previous = prefixes;
        }
        let _branches = c.memory(branches.saturating_mul(160))?;
        Self::build(rows, 0)
    }
    pub fn build(rows: &[Arc<Row>], d: usize) -> Result<Self> {
        sorted_fold(
            rows,
            d,
            |r| &r.path,
            || Self::Empty,
            |r| Self::Leaf(r.clone()),
            Self::pair,
        )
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
    /// Replace unchanged subtrees with their packed counterparts. For splits and
    /// collapses, a singleton follows its path exactly as in the sparse fold.
    pub fn rebase(cut: &Self, live: &Self, packed: &Self, d: usize) -> Result<Self> {
        if cut.digest() == live.digest() {
            return Ok(packed.clone());
        }
        if matches!(cut, Self::Empty) || matches!(live, Self::Empty) {
            return Ok(live.clone());
        }
        match live {
            Self::Leaf(row) => {
                if let Some(clean) = packed.find_from(&row.key, &row.path, d, |k| hash(3, &[k]))? {
                    if clean.value == row.value {
                        return Ok(Self::Leaf(Arc::new(clean.clone())));
                    }
                }
                Ok(live.clone())
            }
            Self::Branch(node) if d < 384 => {
                fn child(tree: &Tree, d: usize, side: bool) -> &Tree {
                    match tree {
                        Tree::Branch(n) => &n.children[usize::from(side)],
                        Tree::Leaf(r) if bit(&r.path, d) == side => tree,
                        _ => &Tree::Empty,
                    }
                }
                let subtree = |side| {
                    Self::rebase(
                        child(cut, d, side),
                        &node.children[usize::from(side)],
                        child(packed, d, side),
                        d + 1,
                    )
                };
                Ok(Self::pair(subtree(false)?, subtree(true)?))
            }
            _ => Err(bad("invalid rebase depth")),
        }
    }
    pub fn compare_rows(&self, other: &Self, c: &Config, depth: usize) -> Result<()> {
        match (self, other) {
            (Self::Empty, Self::Empty) => Ok(()),
            (Self::Leaf(a), Self::Leaf(b)) if Arc::ptr_eq(a, b) => Ok(()),
            (Self::Branch(a), Self::Branch(b)) if Arc::ptr_eq(a, b) => Ok(()),
            (Self::Leaf(a), Self::Leaf(b)) if a.key == b.key && a.read(c)? == b.read(c)? => Ok(()),
            (Self::Branch(a), Self::Branch(b)) => {
                let left = || a.children[0].compare_rows(&b.children[0], c, depth + 1);
                let right = || a.children[1].compare_rows(&b.children[1], c, depth + 1);
                if depth < 5 {
                    let (l, r) = rayon::join(left, right);
                    l?;
                    r
                } else {
                    left()?;
                    right()
                }
            }
            _ => Err(bad("archive row mismatch")),
        }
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
        a.digest = hash(0, &[&a.path, &a.value]);
        let mut b = a.clone();
        b.path[47] = 1;
        b.key = vec![1].into();
        b.digest = hash(0, &[&b.path, &b.value]);
        let a = Arc::new(a);
        let b = Arc::new(b);
        assert!(Tree::build(&[a.clone(), a.clone()], 0).is_err());
        let occupied = Tree::Leaf(a.clone());
        assert!(occupied
            .find_from(b"other", &a.path, 0, |_| a.path)
            .is_err());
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
