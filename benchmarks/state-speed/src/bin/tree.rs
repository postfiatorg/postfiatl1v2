//! A full resident digest/offset index, split at 20 prefix bits. The packed checkpoint
//! holds canonical values. Alternative root rules change only the fold functions.
use postfiat_state_tree_prototype::{key_hash, perf};
use rayon::prelude::*;
use sha2::Digest as _;
use sha3::Digest as _;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{File, OpenOptions},
    io::{BufWriter, Read, Write},
    os::{fd::AsRawFd, unix::fs::FileExt},
    path::Path,
    time::Instant,
};

const TAG_BYTES: usize = 49;
const ACCOUNT_ROW: usize = 2000 + TAG_BYTES;
const ROW_GROUP_BYTES: u64 = 10400 + 11 * TAG_BYTES as u64;
const TABLE: &str = "state_v0";
fn local_seal() -> postfiat_state_tree_prototype::Seal {
    postfiat_state_tree_prototype::Seal::new(&[0x5a; 48])
}
const BITS: usize = 20;
const BUCKETS: usize = 1 << BITS;
const LOG: u64 = 1 << 63;
const EMPTY_POS: u64 = 0;
const ROUNDS: usize = 30;
fn mix(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9e3779b97f4a7c15);
    let mut x = *s;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn key(i: u64) -> Vec<u8> {
    let hash = key_hash(&i.to_be_bytes());
    let acct = i % 11 == 0;
    let mut k = if acct {
        b"account/".to_vec()
    } else {
        b"fastpay_fence/".to_vec()
    };
    k.extend_from_slice(&hash[..if acct { 20 } else { 48 }]);
    k
}
fn len(i: u64) -> usize {
    if i % 11 == 0 {
        2000
    } else {
        840
    }
}
fn value(i: u64, rev: u64) -> Vec<u8> {
    let mut seed = i ^ rev.rotate_left(32) ^ 0x5bd1e995;
    let mut v = vec![0; len(i)];
    for b in v.chunks_exact_mut(8) {
        b.copy_from_slice(&mix(&mut seed).to_le_bytes());
    }
    v
}
fn base_offset(i: u64) -> u64 {
    i * (840 + TAG_BYTES as u64) + i.div_ceil(11) * 1160
}
fn pos(offset: u64, len: usize) -> u64 {
    assert!(offset < (1 << 47));
    (offset << 16) | len as u64
}
fn digest<const N: usize>(tag: u8, parts: &[&[u8]]) -> [u8; N] {
    let mut out = [0; N];
    if N == 48 {
        let mut h = sha3::Sha3_384::new();
        h.update([tag]);
        for s in parts {
            h.update(s);
        }
        out.copy_from_slice(&h.finalize());
    } else {
        let mut h = sha2::Sha256::new();
        h.update([tag]);
        for s in parts {
            h.update(s);
        }
        out.copy_from_slice(&h.finalize());
    }
    out
}
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum Shape {
    Binary,
    Radix,
    Bucket,
}
#[derive(Clone, Copy)]
struct Leaf<const N: usize> {
    key: [u8; N],
    val: [u8; N],
    pos: u64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
struct Node<const N: usize> {
    hash: [u8; N],
    count: u8,
}
impl<const N: usize> Node<N> {
    fn empty() -> Self {
        Self {
            hash: [0; N],
            count: 0,
        }
    }
}
fn slot<const N: usize>(k: &[u8; N], d: usize, bits: usize) -> usize {
    (k[d / 8] as usize >> (8 - d % 8 - bits)) & ((1 << bits) - 1)
}
fn bucket<const N: usize>(k: &[u8; N]) -> usize {
    (usize::from(k[0]) << 12) | (usize::from(k[1]) << 4) | (usize::from(k[2]) >> 4)
}
fn combine<const N: usize>(shape: Shape, children: &[Node<N>]) -> Node<N> {
    let count = children.iter().map(|c| c.count as u16).sum::<u16>().min(2) as u8;
    if count == 0 {
        return Node::empty();
    }
    if count == 1 && shape != Shape::Bucket {
        return *children.iter().find(|c| c.count > 0).unwrap();
    }
    let hash = if shape == Shape::Radix {
        let bitmap = children
            .iter()
            .enumerate()
            .fold(0u16, |m, (i, c)| m | ((c.count != 0) as u16) << i)
            .to_be_bytes();
        let mut frame = Vec::with_capacity(2 + 16 * N);
        frame.extend_from_slice(&bitmap);
        for c in children.iter().filter(|c| c.count > 0) {
            frame.extend_from_slice(&c.hash);
        }
        digest(4, &[&frame])
    } else {
        digest(
            if shape == Shape::Bucket { 6 } else { 1 },
            &[&children[0].hash, &children[1].hash],
        )
    };
    Node { hash, count }
}
fn subtree<const N: usize>(shape: Shape, items: &[Leaf<N>], depth: usize) -> Node<N> {
    if items.is_empty() {
        return Node::empty();
    }
    if shape == Shape::Bucket {
        let mut frame = Vec::with_capacity(4 + 2 * N * items.len());
        frame.extend_from_slice(&(items.len() as u32).to_be_bytes());
        for l in items {
            frame.extend_from_slice(&l.key);
            frame.extend_from_slice(&l.val);
        }
        return Node {
            hash: digest(5, &[&frame]),
            count: items.len().min(2) as u8,
        };
    }
    if items.len() == 1 {
        return Node {
            hash: digest(0, &[&items[0].key, &items[0].val]),
            count: 1,
        };
    }
    let bits = if shape == Shape::Radix { 4 } else { 1 };
    let radix = 1 << bits;
    let mut children = [Node::empty(); 16];
    let mut offset = 0;
    while offset < items.len() {
        let n = slot(&items[offset].key, depth, bits);
        let count = items[offset..].partition_point(|l| slot(&l.key, depth, bits) == n);
        children[n] = subtree(shape, &items[offset..offset + count], depth + bits);
        offset += count;
    }
    combine(shape, &children[..radix])
}
struct Index<const N: usize> {
    buckets: Vec<Vec<Leaf<N>>>,
    levels: Vec<Vec<Node<N>>>,
    shape: Shape,
    radix: usize,
}
impl<const N: usize> Index<N> {
    fn build(size: u64, shape: Shape) -> Self {
        let mut leaves: Vec<Leaf<N>> = (0..size)
            .into_par_iter()
            .map(|i| Leaf {
                key: digest(3, &[&key(i)]),
                val: digest(2, &[&value(i, 0)]),
                pos: pos(base_offset(i), len(i) + TAG_BYTES),
            })
            .collect();
        leaves.par_sort_unstable_by_key(|l| l.key);
        let mut rest = leaves.as_slice();
        let mut buckets = Vec::with_capacity(BUCKETS);
        for id in 0..BUCKETS {
            let n = rest.partition_point(|l| bucket(&l.key) == id);
            buckets.push(rest[..n].to_vec());
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
        drop(leaves);
        let mut idx = Self {
            buckets,
            levels: Vec::new(),
            shape,
            radix: 0,
        };
        idx.set_shape(shape);
        idx
    }
    fn set_shape(&mut self, shape: Shape) {
        self.levels.clear();
        let layer = self
            .buckets
            .par_iter()
            .map(|b| subtree(shape, b, BITS))
            .collect::<Vec<_>>();
        let radix = if shape == Shape::Radix { 16 } else { 2 };
        let mut levels = vec![layer];
        while levels.last().unwrap().len() > 1 {
            let next = levels
                .last()
                .unwrap()
                .par_chunks(radix)
                .map(|c| combine(shape, c))
                .collect();
            levels.push(next);
        }
        self.levels = levels;
        self.shape = shape;
        self.radix = radix;
    }
    fn root(&self) -> [u8; N] {
        self.levels.last().unwrap()[0].hash
    }
    fn get(&self, k: &[u8; N]) -> Option<Leaf<N>> {
        let b = &self.buckets[bucket(k)];
        b.binary_search_by_key(k, |l| l.key).ok().map(|i| b[i])
    }
    fn verify_paths(&self, keys: &[[u8; N]], trusted_parent: &[u8; N]) {
        let mut dirty: Vec<_> = keys.iter().map(bucket).collect();
        dirty.sort_unstable();
        dirty.dedup();
        assert!(
            dirty
                .par_iter()
                .all(|&i| subtree(self.shape, &self.buckets[i], BITS) == self.levels[0][i]),
            "bucket authentication failed"
        );
        for depth in 1..self.levels.len() {
            dirty.iter_mut().for_each(|i| *i /= self.radix);
            dirty.dedup();
            let children = &self.levels[depth - 1];
            for &i in &dirty {
                assert_eq!(
                    combine(self.shape, &children[i * self.radix..(i + 1) * self.radix]),
                    self.levels[depth][i],
                    "cached ancestor authentication failed"
                );
            }
        }
        assert_eq!(&self.root(), trusted_parent);
    }
    fn update(&mut self, changes: &[Leaf<N>]) {
        let mut dirty = Vec::with_capacity(changes.len());
        for &l in changes {
            let id = bucket(&l.key);
            let b = &mut self.buckets[id];
            match b.binary_search_by_key(&l.key, |x| x.key) {
                Ok(i) => b[i] = l,
                Err(i) => b.insert(i, l),
            }
            dirty.push(id);
        }
        dirty.sort_unstable();
        dirty.dedup();
        self.rehash(dirty);
    }
    fn rehash(&mut self, mut dirty: Vec<usize>) {
        let layer: Vec<_> = dirty
            .par_iter()
            .map(|&i| subtree(self.shape, &self.buckets[i], BITS))
            .collect();
        for (&i, v) in dirty.iter().zip(layer) {
            self.levels[0][i] = v;
        }
        for depth in 1..self.levels.len() {
            dirty.iter_mut().for_each(|i| *i /= self.radix);
            dirty.dedup();
            let (prev, next) = self.levels.split_at_mut(depth);
            let children = &prev[depth - 1];
            for &i in &dirty {
                next[0][i] = combine(self.shape, &children[i * self.radix..(i + 1) * self.radix]);
            }
        }
    }
    fn bytes(&self) -> usize {
        self.buckets
            .iter()
            .map(|b| b.capacity() * size_of::<Leaf<N>>())
            .sum::<usize>()
            + self.buckets.capacity() * size_of::<Vec<Leaf<N>>>()
            + self
                .levels
                .iter()
                .map(|l| l.capacity() * size_of::<Node<N>>())
                .sum::<usize>()
    }
}
fn hint(file: &File, how: i32) {
    let ret = unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, how) };
    assert_eq!(ret, 0);
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn hex(h: &[u8]) -> String {
    h.iter().map(|v| format!("{v:02x}")).collect()
}
fn pread(pos: u64, base: &File, log: &File) -> Vec<u8> {
    let mut v = vec![0; (pos & 65535) as usize];
    let f = if pos & LOG == 0 { base } else { log };
    f.read_exact_at(&mut v, (pos & !LOG) >> 16).unwrap();
    v
}
fn io_bytes(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/io")
        .unwrap()
        .lines()
        .find_map(|s| s.strip_prefix(field))
        .unwrap()
        .parse()
        .unwrap()
}
fn checkpoint(path: &Path, size: u64) {
    let file = File::create_new(path).unwrap();
    let mut w = BufWriter::with_capacity(4 << 20, file);
    let seal = local_seal();
    for start in (0..size).step_by(8192) {
        let rows: Vec<_> = (start..(start + 8192).min(size))
            .into_par_iter()
            .map(|i| seal.seal(TABLE, &key(i), &value(i, 0)))
            .collect();
        for row in rows {
            w.write_all(&row).unwrap();
        }
    }
    w.flush().unwrap();
    w.get_ref().sync_all().unwrap();
    assert_eq!(w.get_ref().metadata().unwrap().len(), base_offset(size));
}
struct Input {
    id: u64,
    key: Vec<u8>,
    value: Vec<u8>,
}
fn inputs(size: &mut u64, seed: &mut u64, rev: u64, count: usize) -> Vec<Input> {
    let old = *size;
    // Preserve the original 1,000-operation stream for cross-machine root comparison.
    let mut seen = HashSet::new();
    (0..count)
        .map(|s| {
            let id = loop {
                let candidate = match s % 4 {
                    0 | 1 => (mix(seed) % old.div_ceil(11)) * 11,
                    2 => loop {
                        let id = mix(seed) % old;
                        if id % 11 != 0 {
                            break id;
                        }
                    },
                    _ => {
                        let id = *size;
                        *size += 1;
                        id
                    }
                };
                if count == 1000 || seen.insert(candidate) {
                    break candidate;
                }
            };
            Input {
                id,
                key: key(id),
                value: value(id, rev),
            }
        })
        .collect()
}
fn run<const N: usize>(
    dir: &Path,
    base_size: u64,
    idx: &mut Index<N>,
    mode: &str,
    rounds: usize,
    count: usize,
    detail: bool,
) {
    let shape = idx.shape;
    let initial = idx.root();
    eprintln!(
        "ready {base_size} {shape:?} {N} {mode} index_bytes {} root {} load {}",
        idx.bytes(),
        hex(&initial),
        perf::load()
    );
    let seal = local_seal();
    let disk = mode != "memory";
    let base = disk.then(|| File::open(dir.join("values.pack")).unwrap());
    let mut log = disk.then(|| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(dir.join("candidate.wal"))
            .unwrap()
    });
    if let Some(f) = &log {
        f.sync_all().unwrap();
        File::open(dir).unwrap().sync_all().unwrap();
    }
    let pinned = if mode == "accounts" {
        let mut input = std::io::BufReader::with_capacity(
            4 << 20,
            File::open(dir.join("values.pack")).unwrap(),
        );
        let mut accounts = Vec::with_capacity(base_size.div_ceil(11) as usize * ACCOUNT_ROW);
        let mut row = [0u8; ACCOUNT_ROW];
        for i in 0..base_size {
            input.read_exact(&mut row[..len(i) + TAG_BYTES]).unwrap();
            if i % 11 == 0 {
                accounts.extend_from_slice(&row);
            }
        }
        accounts
    } else {
        Vec::new()
    };
    let rss = std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|s| s.starts_with("VmRSS:"))
        .unwrap()
        .to_owned();
    eprintln!(
        "resident {base_size} {shape:?} {N} {mode} pinned_bytes {} {rss}",
        pinned.len()
    );
    let io_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(16)
        .build()
        .unwrap();
    let mut seed = 0x706f737466696174;
    let mut size = base_size;
    let mut revisions = HashMap::new();
    let mut before = BTreeMap::new();
    let mut wal_off = 0;
    let mut trusted_parent = initial;
    for b in 0..rounds {
        let rev = b as u64 + 1;
        let old_size = size;
        let value_rev = base_size.div_ceil(200_000) + 1 + rev;
        let data = inputs(&mut size, &mut seed, value_rev, count);
        // Fixture preparation and explicit cache controls are outside the timed block.
        let old_ram: Vec<_> = if !disk {
            data.iter()
                .map(|u| {
                    (u.id < old_size).then(|| value(u.id, *revisions.get(&u.id).unwrap_or(&0)))
                })
                .collect()
        } else {
            Vec::new()
        };
        if mode == "cold" || mode == "accounts" {
            hint(base.as_ref().unwrap(), libc::POSIX_FADV_DONTNEED);
        }
        if mode == "warm" {
            for u in &data {
                if let Some(l) = idx.get(&digest(3, &[&u.key])) {
                    std::hint::black_box(pread(
                        l.pos,
                        base.as_ref().unwrap(),
                        log.as_ref().unwrap(),
                    ));
                }
            }
        }
        let writes_before = detail.then(|| io_bytes("write_bytes: "));
        let bytes_before = io_bytes("read_bytes: ");
        let t = Instant::now();
        let keys: Vec<[u8; N]> = data.par_iter().map(|u| digest(3, &[&u.key])).collect();
        let found: Vec<_> = keys.iter().map(|k| idx.get(k)).collect();
        let fetched: Vec<_> = if disk {
            io_pool.install(|| {
                found
                    .par_iter()
                    .map(|l| {
                        l.map(|l| {
                            // Each packed group has one tagged account and ten tagged fences.
                            let offset = (l.pos & !LOG) >> 16;
                            if !pinned.is_empty()
                                && l.pos & LOG == 0
                                && l.pos & 65535 == ACCOUNT_ROW as u64
                            {
                                let first = (offset / ROW_GROUP_BYTES) as usize * ACCOUNT_ROW;
                                pinned[first..first + ACCOUNT_ROW].to_vec()
                            } else {
                                pread(l.pos, base.as_ref().unwrap(), log.as_ref().unwrap())
                            }
                        })
                    })
                    .collect()
            })
        } else {
            old_ram
        };
        for (l, v) in found
            .par_iter()
            .zip(&fetched)
            .zip(&data)
            .map(|((l, v), u)| {
                (
                    l.map(|n| n.val),
                    v.as_ref().map(|v| {
                        let payload = if disk {
                            seal.open(TABLE, &u.key, v).unwrap()
                        } else {
                            v.as_slice()
                        };
                        digest(2, &[payload])
                    }),
                )
            })
            .collect::<Vec<_>>()
        {
            assert_eq!(l, v);
        }
        let read = ms(t);
        let h = Instant::now();
        idx.verify_paths(&keys, &trusted_parent);
        let prev = trusted_parent;
        let digests: Vec<_> = data
            .par_iter()
            .map(|u| {
                (
                    digest::<N>(2, &[&u.value]),
                    disk.then(|| seal.seal(TABLE, &u.key, &u.value)),
                )
            })
            .collect();
        // Record = length, sequence, previous root, operations, new root, SHA-256 checksum.
        let mut record = Vec::with_capacity(2 << 20);
        if disk {
            record.extend_from_slice(&0u64.to_le_bytes());
            record.extend_from_slice(&rev.to_le_bytes());
            record.extend_from_slice(&prev);
            record.extend_from_slice(&(data.len() as u32).to_le_bytes());
        }
        let mut changes = Vec::with_capacity(data.len());
        for ((u, k), (v, row)) in data.iter().zip(keys).zip(digests) {
            let p = if let Some(row) = row {
                record.extend_from_slice(&(u.key.len() as u16).to_le_bytes());
                record.extend_from_slice(&u.key);
                record.extend_from_slice(&(row.len() as u16).to_le_bytes());
                let p = pos(wal_off + record.len() as u64, row.len()) | LOG;
                record.extend_from_slice(&row);
                p
            } else {
                EMPTY_POS
            };
            changes.push(Leaf {
                key: k,
                val: v,
                pos: p,
            });
        }
        idx.update(&changes);
        let root = idx.root();
        let hash = ms(h);
        let w = Instant::now();
        if let Some(f) = &mut log {
            record.extend_from_slice(&root);
            let length = (record.len() + 32) as u64;
            record[..8].copy_from_slice(&length.to_le_bytes());
            record.extend_from_slice(&sha2::Sha256::digest(&record));
            f.write_all(&record).unwrap();
            f.sync_all().unwrap();
            wal_off += length;
        }
        trusted_parent = root;
        let write = ms(w);
        let total = ms(t);
        let reads = io_bytes("read_bytes: ") - bytes_before;
        if let Some(writes_before) = writes_before {
            let writes = io_bytes("write_bytes: ") - writes_before;
            let unique = data.iter().map(|u| u.id).collect::<HashSet<_>>().len();
            let tagged_read_bytes: usize = fetched.iter().flatten().map(Vec::len).sum();
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let rss_kib = status
                .lines()
                .find_map(|s| s.strip_prefix("VmRSS:"))
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap();
            eprintln!("io\t{base_size}\t{N}\t{mode}\t{count}\t{b}\t{unique}\t{tagged_read_bytes}\t{writes}\t{rss_kib}");
        }
        println!("{base_size}\t{shape:?}\t{N}\t{mode}\t{b}\t{}\t{read:.3}\t{hash:.3}\t{write:.3}\t{total:.3}\t{reads}\t{}\t{}",perf::load(),record.len(),hex(&root));
        for ((u, k), old) in data.into_iter().zip(changes).zip(found) {
            revisions.insert(u.id, value_rev);
            before.entry(k.key).or_insert(old);
        }
    }
    let end = idx.root();
    if shape == Shape::Binary && N == 48 && base_size == 21_000_000 && mode == "memory" {
        let start = Instant::now();
        let pairs: Vec<([u8; 48], [u8; 48])> = idx
            .buckets
            .iter()
            .flatten()
            .map(|l| {
                (
                    l.key.as_slice().try_into().unwrap(),
                    l.val.as_slice().try_into().unwrap(),
                )
            })
            .collect();
        assert_eq!(pairs.len() as u64, size);
        let reference = postfiat_state_tree_prototype::reference_root(&pairs);
        assert_eq!(end.as_slice(), reference.as_slice());
        eprintln!(
            "full prototype reference {} entries root {} elapsed_ms {:.3} load {}",
            size,
            hex(&reference),
            ms(start),
            perf::load()
        );
    }
    drop(log);
    let restore = |idx: &mut Index<N>| {
        let mut dirty = Vec::new();
        for (&k, &old) in &before {
            let id = bucket(&k);
            let rows = &mut idx.buckets[id];
            let i = rows.binary_search_by_key(&k, |x| x.key).unwrap();
            if let Some(old) = old {
                rows[i] = old;
            } else {
                rows.remove(i);
            }
            dirty.push(id);
        }
        dirty.sort_unstable();
        dirty.dedup();
        idx.rehash(dirty);
        assert_eq!(idx.root(), initial);
    };
    restore(idx);
    if disk {
        validate_log::<N>(dir, idx, &end, rounds);
        restore(idx);
        std::fs::remove_file(dir.join("candidate.wal")).unwrap();
    }
}
// Verify all persisted frames, sequence, root links and value offsets through actual rereads.
fn validate_log<const N: usize>(dir: &Path, index: &mut Index<N>, end: &[u8; N], rounds: usize) {
    let mut f = File::open(dir.join("candidate.wal")).unwrap();
    let seal = local_seal();
    let mut prev = index.root();
    let mut offset = 0u64;
    for rev in 1..=rounds {
        let mut header = [0; 8];
        f.read_exact(&mut header).unwrap();
        let len = u64::from_le_bytes(header) as usize;
        let mut bytes = vec![0; len];
        bytes[..8].copy_from_slice(&header);
        f.read_exact(&mut bytes[8..]).unwrap();
        assert_eq!(
            &bytes[len - 32..],
            &sha2::Sha256::digest(&bytes[..len - 32])[..]
        );
        assert_eq!(
            u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
            rev as u64
        );
        assert_eq!(&bytes[16..16 + N], prev);
        let count = u32::from_le_bytes(bytes[16 + N..20 + N].try_into().unwrap());
        let mut at = 20 + N;
        let mut changes = Vec::new();
        for _ in 0..count {
            let kl = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
            at += 2;
            let raw_key = &bytes[at..at + kl];
            let key = digest(3, &[raw_key]);
            at += kl;
            let vl = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
            at += 2;
            let val = digest(
                2,
                &[seal.open(TABLE, raw_key, &bytes[at..at + vl]).unwrap()],
            );
            changes.push(Leaf {
                key,
                val,
                pos: LOG | pos(offset + at as u64, vl),
            });
            at += vl;
        }
        assert_eq!(at, len - 32 - N);
        index.update(&changes);
        prev = index.root();
        assert_eq!(&prev[..], &bytes[at..at + N]);
        offset += len as u64;
    }
    assert_eq!(prev, *end);
    let mut tail = [0];
    assert_eq!(f.read(&mut tail).unwrap(), 0);
}
fn suite<const N: usize>(
    dir: &Path,
    size: u64,
    shapes: &[Shape],
    modes: &[&str],
    rounds: usize,
    counts: &[usize],
    detail: bool,
) {
    let mut index = Index::<N>::build(size, shapes[0]);
    for &shape in shapes {
        if index.shape != shape {
            index.set_shape(shape);
        }
        for &mode in modes {
            if mode == "accounts" && shape != Shape::Binary {
                continue;
            }
            for &count in counts {
                // Additional cap probes start from the same restored index.
                let blocks = if counts.len() > 1 && count != counts[0] {
                    1
                } else {
                    rounds
                };
                run(dir, size, &mut index, mode, blocks, count, detail);
            }
        }
    }
}
fn main() {
    let a: Vec<_> = std::env::args().collect();
    let dir = Path::new(&a[1]);
    let size = a[2].parse().unwrap();
    if a[3] == "checkpoint" {
        return checkpoint(&dir.join("values.pack"), size);
    }
    let shapes: Vec<_> = a[3]
        .split(',')
        .map(|s| match s {
            "binary" => Shape::Binary,
            "radix" => Shape::Radix,
            "bucket" => Shape::Bucket,
            _ => panic!(),
        })
        .collect();
    let modes: Vec<_> = a[5].split(',').collect();
    let rounds = a.get(6).map_or(ROUNDS, |v| v.parse().unwrap());
    // An optional comma-separated list enables per-block I/O and RSS evidence.
    let counts: Vec<usize> = a
        .get(7)
        .map_or("1000", String::as_str)
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    for &count in &counts {
        assert!(count > 0 && count % 4 == 0);
        if count != 1000 {
            assert!(count as u64 / 2 <= size.div_ceil(11));
            assert!(count as u64 / 4 <= size - size.div_ceil(11));
        }
    }
    if a[4] == "sha3" {
        suite::<48>(
            dir,
            size,
            &shapes,
            &modes,
            rounds,
            &counts,
            a.get(7).is_some(),
        );
    } else {
        assert_eq!(a[4], "sha256");
        suite::<32>(
            dir,
            size,
            &shapes,
            &modes,
            rounds,
            &counts,
            a.get(7).is_some(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_binary_fold_matches_prototype_including_deep_collision() {
        let mut entries: Vec<Leaf<48>> = (0u64..80)
            .map(|i| Leaf {
                key: digest(3, &[&key(i)]),
                val: digest(2, &[&value(i, 0)]),
                pos: 0,
            })
            .collect();
        let mut next = entries[0];
        next.key[47] ^= 1;
        entries.push(next);
        entries.sort_unstable_by_key(|l| l.key);
        let pairs: Vec<_> = entries.iter().map(|l| (l.key, l.val)).collect();
        assert_eq!(
            subtree(Shape::Binary, &entries, 0).hash,
            postfiat_state_tree_prototype::reference_root(&pairs)
        );
    }

    #[test]
    #[should_panic(expected = "bucket authentication failed")]
    fn modified_resident_leaf_is_rejected_before_publication() {
        let key = [0u8; 48];
        let mut leaf = Leaf {
            key,
            val: [1; 48],
            pos: 0,
        };
        let child = subtree(Shape::Binary, &[leaf], BITS);
        let children = vec![child, Node::empty()];
        let root = combine(Shape::Binary, &children);
        leaf.val[0] ^= 1;
        let idx = Index {
            buckets: vec![vec![leaf], vec![]],
            levels: vec![children, vec![root]],
            shape: Shape::Binary,
            radix: 2,
        };
        idx.verify_paths(&[key], &root.hash);
    }

    #[test]
    fn physical_address_matches_packed_lengths() {
        let mut off = 0u64;
        for i in 0..700u64 {
            assert_eq!(base_offset(i), off);
            assert_eq!(pos(off, len(i)) >> 16, off);
            if i % 11 == 0 {
                assert_eq!(off / ROW_GROUP_BYTES, i / 11);
            }
            off += (len(i) + TAG_BYTES) as u64;
        }
    }
}
