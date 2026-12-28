//! Immutable binary index. A view owns the files behind every reachable leaf.
use crate::resources::StoreFile;
use crate::*;
use rayon::prelude::*;

use crate::digest::{bit, hash, sorted_fold};
use std::{os::unix::fs::FileExt, sync::Arc};
#[derive(Clone)]
pub(crate) struct Row {
    pub key: Arc<[u8]>,
    pub path: Hash,
    pub value: Hash,
    pub digest: Hash,
    pub file: Arc<StoreFile>,
    pub offset: u64,
    pub len: u32,
}
impl Row {
    pub fn new(key: Vec<u8>, value: Hash, file: Arc<StoreFile>, offset: u64, len: u32) -> Self {
        let path = hash(3, &[&key]);
        Self::at_path(key, path, value, file, offset, len)
    }
    pub fn at_path(
        key: Vec<u8>,
        path: Hash,
        value: Hash,
        file: Arc<StoreFile>,
        offset: u64,
        len: u32,
    ) -> Self {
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
    pub fn sealed(&self, config: &Config) -> Result<Vec<u8>> {
        let mut bytes = vec![0; self.len as usize];
        self.file.read_exact_at(&mut bytes, self.offset)?;
        self.authenticate(config, &bytes)?;
        Ok(bytes)
    }
    pub fn authenticate(&self, config: &Config, bytes: &[u8]) -> Result<()> {
        codec::verify_seal(config, &self.key, bytes)?;
        if hash(2, &[&bytes[49..]]) != self.value {
            return Err(bad("row value hash"));
        }
        Ok(())
    }
    pub fn read(&self, config: &Config) -> Result<Vec<u8>> {
        use std::io::{ErrorKind, IoSliceMut};
        let mut header = [0; 49];
        let size = self.len.checked_sub(49).ok_or_else(|| bad("short seal"))?;
        let mut value = vec![0; size as usize];
        let mut slices = [IoSliceMut::new(&mut header), IoSliceMut::new(&mut value)];
        let mut left = &mut slices[..];
        let mut offset = self.offset;
        while !left.is_empty() {
            match rustix::io::preadv(&**self.file, left, offset) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    IoSliceMut::advance_slices(&mut left, n);
                    offset += n as u64;
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(err) => return Err(err.into()),
            }
        }
        codec::verify_parts(config, &self.key, &header, &value)?;
        if hash(2, &[&value]) != self.value {
            return Err(bad("row value hash"));
        }
        Ok(value)
    }
}
// Packed subtrees share a file and concatenate raw keys. Upper branch hashes
// remain resident. The small terminal fold is independently checked on lookup.
const BUCKET: usize = 16;
struct Slot {
    value: Hash,
    end: u16,
    key_end: u16,
}
pub(crate) struct Bucket {
    slots: Box<[Slot]>,
    base: u64,
    framed: bool,
    split: u8,
    children: [Hash; 2],
    keys: Box<[u8]>,
    file: Arc<StoreFile>,
}
impl Bucket {
    fn key(&self, i: usize) -> &[u8] {
        let start = if i == 0 { 0 } else { self.slots[i - 1].key_end };
        &self.keys[start as usize..self.slots[i].key_end as usize]
    }
    fn location(&self, i: usize) -> (u64, u32) {
        let start = if i == 0 {
            0
        } else {
            u32::from(self.slots[i - 1].end)
                + if self.framed {
                    8 + self.key(i).len() as u32
                } else {
                    0
                }
        };
        (
            self.base + u64::from(start),
            u32::from(self.slots[i].end) - start,
        )
    }
    fn contents(&self) -> Result<Vec<u8>> {
        let len = usize::from(
            self.slots
                .last()
                .ok_or_else(|| bad("empty packed bucket"))?
                .end,
        );
        let mut bytes = vec![0; len];
        self.file.read_exact_at(&mut bytes, self.base)?;
        Ok(bytes)
    }
    fn seal<'a>(&self, i: usize, buf: &'a [u8]) -> &'a [u8] {
        let (offset, len) = self.location(i);
        let start = (offset - self.base) as usize;
        &buf[start..start + len as usize]
    }
    fn compare(&self, other: &Self, c: &Config) -> Result<()> {
        if self.slots.len() != other.slots.len() {
            return Err(bad("archive row count"));
        }
        let a = self.contents()?;
        let b = other.contents()?;
        for (i, (x, y)) in self.slots.iter().zip(&other.slots).enumerate() {
            let first = self.seal(i, &a);
            let second = other.seal(i, &b);
            let key = self.key(i);
            if key != other.key(i) || x.value != y.value || first != second {
                return Err(bad("archive row mismatch"));
            }
            // Identical key and sealed octets authenticate both physical copies.
            codec::verify_seal(c, key, first)?;
            if hash(2, &[&first[49..]]) != x.value {
                return Err(bad("archive value hash"));
            }
        }
        Ok(())
    }
    fn row(&self, i: usize) -> Row {
        let s = &self.slots[i];
        let (offset, len) = self.location(i);
        Row::new(
            self.key(i).to_vec(),
            s.value,
            self.file.clone(),
            offset,
            len,
        )
    }
    fn expand(&self, depth: usize, charge: &impl Fn(usize) -> Result<()>) -> Result<Tree> {
        charge(self.keys.len() + self.slots.len() * 288)?;
        let rows = (0..self.slots.len())
            .map(|i| Arc::new(self.row(i)))
            .collect::<Vec<_>>();
        charge(Tree::branch_count(&rows, depth)?.saturating_mul(128))?;
        Tree::build(&rows, depth)
    }
    fn find(&self, key: &[u8], path: &Hash, depth: usize) -> Result<Option<Row>> {
        let mut leaves = [([0; 48], [0; 48]); BUCKET];
        let mut found = None;
        let side = usize::from(bit(path, depth));
        let range = if side == 0 {
            0..self.split as usize
        } else {
            self.split as usize..self.slots.len()
        };
        for (j, i) in range.clone().enumerate() {
            let slot = &self.slots[i];
            let k = self.key(i);
            let p = hash(3, &[k]);
            let leaf = hash(0, &[&p, &slot.value]);
            leaves[j] = (p, leaf);
            if p == *path {
                if key != k {
                    return Err(bad("key collision"));
                }
                let (offset, len) = self.location(i);
                found = Some(Row {
                    key: k.into(),
                    path: p,
                    value: slot.value,
                    digest: leaf,
                    file: self.file.clone(),
                    offset,
                    len,
                });
            }
        }
        let digest = sorted_fold(
            &leaves[..range.len()],
            depth + 1,
            |e| &e.0,
            || [0; 48],
            |e| e.1,
            |l, r| hash(1, &[&l, &r]),
        )?;
        if digest != self.children[side] {
            return Err(bad("packed membership path"));
        }
        Ok(found)
    }
}
/// Assemble one sorted prefix at a time. Final upper branches retain canonical
/// empty children and lift singletons exactly like ordinary incremental edits.
pub(crate) struct PackIndex {
    depth: usize,
    prefix: usize,
    pending: Vec<Arc<Row>>,
    roots: Vec<Tree>,
    last: Option<Hash>,
    count: u64,
}
impl PackIndex {
    pub fn new(count: u64, c: &Config) -> Result<Self> {
        let shards = count.div_ceil(4096).clamp(1, 65536).next_power_of_two() as usize;
        let _mem = c.memory(shards.saturating_mul(160))?;
        Ok(Self {
            depth: shards.trailing_zeros() as usize,
            prefix: 0,
            pending: Vec::new(),
            roots: vec![Tree::Empty; shards],
            last: None,
            count: 0,
        })
    }
    fn fold_bytes(rows: &[Arc<Row>], depth: usize) -> Result<usize> {
        let keys = rows.iter().try_fold(0usize, |a, r| {
            a.checked_add(r.key.len()).ok_or_else(|| bad("key bytes"))
        })?;
        Ok(keys
            .saturating_add(rows.len().saturating_mul(144))
            .saturating_add(Tree::branch_count(rows, depth)?.saturating_mul(128)))
    }
    fn flush(&mut self, c: &Config) -> Result<()> {
        let _mem = c.memory(Self::fold_bytes(&self.pending, self.depth)?)?;
        self.roots[self.prefix] = Tree::compact(&self.pending, self.depth)?;
        self.pending.clear();
        Ok(())
    }
    pub fn push(&mut self, r: Arc<Row>, c: &Config) -> Result<()> {
        if self.last.is_some_and(|last| last >= r.path) {
            return Err(bad("pack row order"));
        }
        let prefix = usize::from(u16::from_be_bytes([r.path[0], r.path[1]])) >> (16 - self.depth);
        if prefix != self.prefix {
            self.flush(c)?;
            self.prefix = prefix;
        }
        self.last = Some(r.path);
        self.count += 1;
        if self.pending.len() == self.pending.capacity() {
            let _mem = c.memory(self.pending.capacity().saturating_mul(16).max(256))?;
            self.pending.reserve(1);
        }
        self.pending.push(r);
        Ok(())
    }
    pub fn finish(mut self, count: u64, c: &Config) -> Result<Tree> {
        if self.count != count {
            return Err(bad("pack row count"));
        }
        self.flush(c)?;
        while self.roots.len() > 1 {
            self.roots = self
                .roots
                .into_par_iter()
                .chunks(2)
                .map(|pair| {
                    let mut iter = pair.into_iter();
                    let left = iter.next().ok_or_else(|| bad("empty pack shard pair"))?;
                    let right = iter.next().ok_or_else(|| bad("odd pack shard pair"))?;
                    Ok(Tree::pair(left, right))
                })
                .collect::<Result<Vec<_>>>()?;
        }
        self.roots.pop().ok_or_else(|| bad("empty pack index"))
    }
}
#[derive(Clone, Default)]
pub(crate) enum Tree {
    #[default]
    Empty,
    Leaf(Arc<Row>),
    Branch(Arc<Branch>),
    Packed(Arc<Bucket>),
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
            Self::Packed(b) => hash(1, &[&b.children[0], &b.children[1]]),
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
    pub fn find(&self, key: &[u8], path: &Hash) -> Result<Option<Row>> {
        self.find_from(key, path, 0, |k| hash(3, &[k]))
    }
    fn find_from(
        &self,
        key: &[u8],
        path: &Hash,
        mut depth: usize,
        key_path: impl Fn(&[u8]) -> Hash,
    ) -> Result<Option<Row>> {
        let mut node = self;

        loop {
            #[cfg(feature = "work-counts")]
            crate::work::tick(&crate::work::NODES);

            match node {
                Self::Empty => return Ok(None),
                Self::Packed(b) => return b.find(key, path, depth),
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
                    return Ok(Some((**row).clone()));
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
        let _branches = c.memory(Self::branch_count(rows, 0)?.saturating_mul(160))?;
        Self::build(rows, 0)
    }
    fn branch_count(rows: &[Arc<Row>], depth: usize) -> Result<usize> {
        // Each distinct prefix shared by adjacent sorted paths creates one branch.
        // Successive adjacent pairs share exactly the shorter of their two prefixes.
        let mut previous = depth;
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
        Ok(branches)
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
    fn compact(rows: &[Arc<Row>], d: usize) -> Result<Self> {
        if rows.len() <= 1 {
            return Self::build(rows, d);
        }
        if d >= 384 {
            return Err(bad("duplicate pack path"));
        }
        let base = rows[0].offset;
        let framed = rows[1].offset != base + u64::from(rows[0].len);
        if rows.len() <= BUCKET
            && rows.iter().map(|r| r.key.len()).sum::<usize>() <= 4096
            && rows
                .last()
                .and_then(|r| (r.offset + u64::from(r.len)).checked_sub(base))
                .is_some_and(|span| u16::try_from(span).is_ok())
            && rows.windows(2).all(|p| {
                Arc::ptr_eq(&p[0].file, &p[1].file)
                    && p[1].offset.checked_sub(p[0].offset + u64::from(p[0].len))
                        == Some(if framed { 8 + p[1].key.len() as u64 } else { 0 })
            })
        {
            let file = rows[0].file.clone();
            let mut keys = Vec::with_capacity(rows.iter().map(|r| r.key.len()).sum());
            let mut slots = Vec::with_capacity(rows.len());
            for r in rows {
                keys.extend_from_slice(&r.key);
                slots.push(Slot {
                    value: r.value,
                    end: (r.offset + u64::from(r.len) - base) as u16,
                    key_end: keys.len() as u16,
                });
            }
            let split = rows.partition_point(|r| !bit(&r.path, d));
            let fold = |slice: &[Arc<Row>]| {
                sorted_fold(
                    slice,
                    d + 1,
                    |r| &r.path,
                    || [0; 48],
                    |r| r.digest,
                    |l, r| hash(1, &[&l, &r]),
                )
            };
            let children = [fold(&rows[..split])?, fold(&rows[split..])?];
            return Ok(Self::Packed(Arc::new(Bucket {
                file,
                keys: keys.into(),
                slots: slots.into(),
                base,
                framed,
                split: split as u8,
                children,
            })));
        }
        let m = rows.partition_point(|r| !bit(&r.path, d));
        let (l, r) = if rows.len() > 512 {
            rayon::join(
                || Self::compact(&rows[..m], d + 1),
                || Self::compact(&rows[m..], d + 1),
            )
        } else {
            (
                Self::compact(&rows[..m], d + 1),
                Self::compact(&rows[m..], d + 1),
            )
        };
        Ok(Self::pair(l?, r?))
    }
    /// Merge sorted patch paths. Clean subtrees keep their original allocation.
    pub fn patch(
        &self,
        changes: &[(Hash, Self)],
        d: usize,
        charge: &(impl Fn(usize) -> Result<()> + Sync),
    ) -> Result<Self> {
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
        if let Self::Packed(b) = self {
            // Materialize at most BUCKET rows in the touched immutable subtree.
            return b.expand(d, charge)?.patch(changes, d, charge);
        }
        let empty = Self::Empty;
        let (l, r) = match self {
            Self::Empty => (&empty, &empty),
            Self::Packed(_) => unreachable!(),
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
                || l.patch(&changes[..m], d + 1, charge),
                || r.patch(&changes[m..], d + 1, charge),
            )
        } else {
            (
                l.patch(&changes[..m], d + 1, charge),
                r.patch(&changes[m..], d + 1, charge),
            )
        };
        let (a, b) = (a?, b?);
        if !matches!(
            (&a, &b),
            (Self::Empty, Self::Empty | Self::Leaf(_)) | (Self::Leaf(_), Self::Empty)
        ) {
            charge(128)?;
        }
        Ok(Self::pair(a, b))
    }
    pub fn compare_rows(&self, other: &Self, c: &Config, depth: usize) -> Result<()> {
        match (self, other) {
            (Self::Empty, Self::Empty) => Ok(()),
            (Self::Packed(a), Self::Packed(b)) if Arc::ptr_eq(a, b) => Ok(()),
            (Self::Packed(a), Self::Packed(b)) => a.compare(b, c),
            (Self::Packed(a), b) => a
                .expand(depth, &|bytes| c.memory(bytes).map(drop))?
                .compare_rows(b, c, depth),
            (a, Self::Packed(b)) => a.compare_rows(
                &b.expand(depth, &|bytes| c.memory(bytes).map(drop))?,
                c,
                depth,
            ),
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
            Self::Packed(b) => (0..b.slots.len()).try_for_each(|i| f(&b.row(i))),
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
        let file = Arc::new(StoreFile::Plain(tempfile::tempfile().unwrap()));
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
            tree.patch(&[(b.path, Tree::Empty)], 0, &|_| Ok(()))
                .unwrap()
                .digest(),
            a.digest
        );
    }
}
