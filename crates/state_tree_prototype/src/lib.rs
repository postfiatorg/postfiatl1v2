//! Slice 0 of `docs/specs/ledger-state-by-key-v1.md`: a prototype of ledger
//! state stored by key with a Merkle root that is updated from the changed
//! entries only. It is not wired into the node and is not consensus code.
//!
//! Layout (one redb file, the node's storage engine):
//!
//! - `state_v0`: canonical key bytes -> value bytes. Execution reads and
//!   writes go here; they never walk the tree.
//! - `tree_nodes_v0`: (version, nibble path) -> node. A node is a leaf
//!   (key hash, value hash) or an internal node with up to 16 children.
//! - `tree_stale_v0`: (version at which a node was replaced, node key). The
//!   pruner deletes exactly these.
//! - `meta_v0`: the current version and root child.
//!
//! The root is the root of a binary sparse Merkle tree over SHA3-384 key
//! hashes in which a subtree holding exactly one leaf is replaced by that
//! leaf, and an empty subtree by 48 zero bytes. It is a function of the set of
//! (key, value) pairs only: not of insertion order, batching or history.
//! `reference_root` states that function directly; the tests compare the two.

use redb::{Database, Durability, ReadableDatabase, ReadableTable, Table, TableDefinition};
use sha3::{Digest as _, Sha3_384};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

pub const DIGEST_BYTES: usize = 48;
pub type Digest = [u8; DIGEST_BYTES];
pub const EMPTY: Digest = [0u8; DIGEST_BYTES];
pub const MAX_PROOF_SIBLINGS: usize = DIGEST_BYTES * 8;

const TAG_LEAF: u8 = 0x00;
const TAG_INTERNAL: u8 = 0x01;
const TAG_VALUE: u8 = 0x02;
const TAG_KEY: u8 = 0x03;

const NODES: TableDefinition<&[u8], &[u8]> = TableDefinition::new(NODES_NAME);
const STALE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("tree_stale_v0");
const STATE: TableDefinition<&[u8], &[u8]> = TableDefinition::new(STATE_NAME);
const META: TableDefinition<&[u8], &[u8]> = TableDefinition::new("meta_v0");
const META_ROOT: &[u8] = b"root";

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// The 48-byte hash used for every tree and key hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashKind {
    /// What the chain uses today.
    Sha3_384,
    /// SHA-2, proposed for the new chain (Network P0s, decisions waiting).
    Sha384,
}

/// Fixed when the crate is built: the cargo feature `sha-384` selects
/// SHA-384, otherwise SHA3-384. There is no way to choose at run time.
pub const fn hash_kind() -> HashKind {
    if cfg!(feature = "sha-384") {
        HashKind::Sha384
    } else {
        HashKind::Sha3_384
    }
}

enum Stream {
    Sha3(Sha3_384),
    Sha2(sha2::Sha384),
}

impl Stream {
    fn new() -> Self {
        match hash_kind() {
            HashKind::Sha3_384 => Self::Sha3(Sha3_384::new()),
            HashKind::Sha384 => Self::Sha2(<sha2::Sha384 as sha2::Digest>::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha3(hasher) => hasher.update(bytes),
            Self::Sha2(hasher) => sha2::Digest::update(hasher, bytes),
        }
    }

    fn finish(self) -> Digest {
        let mut out = EMPTY;
        match self {
            Self::Sha3(hasher) => out.copy_from_slice(&hasher.finalize()),
            Self::Sha2(hasher) => out.copy_from_slice(&sha2::Digest::finalize(hasher)),
        }
        out
    }
}

fn hash_parts(tag: u8, parts: &[&[u8]]) -> Digest {
    let mut stream = Stream::new();
    stream.update(&[tag]);
    for part in parts {
        stream.update(part);
    }
    stream.finish()
}

const ENVELOPE_VERSION: u8 = 1;
const ENVELOPE_BYTES: usize = 1 + DIGEST_BYTES;
const SHA3_384_RATE: usize = 104;

/// The per-row integrity tag of the node's store (`authenticated_value` in
/// `crates/storage/src/transactional.rs`): one envelope-version byte and an
/// HMAC-SHA3-384 over the table name, the key and the payload. It is local
/// to a validator and is in no tree hash.
pub struct Seal {
    inner: [u8; SHA3_384_RATE],
    outer: [u8; SHA3_384_RATE],
}

impl Seal {
    pub fn new(key: &[u8; DIGEST_BYTES]) -> Self {
        let mut inner = [0x36u8; SHA3_384_RATE];
        let mut outer = [0x5cu8; SHA3_384_RATE];
        for (index, byte) in key.iter().enumerate() {
            inner[index] ^= byte;
            outer[index] ^= byte;
        }
        Self { inner, outer }
    }

    fn tag(&self, table: &str, key: &[u8], payload: &[u8]) -> Digest {
        let mut hasher = Sha3_384::new();
        hasher.update(self.inner);
        hasher.update((table.len() as u16).to_be_bytes());
        hasher.update(table.as_bytes());
        hasher.update((key.len() as u32).to_be_bytes());
        hasher.update(key);
        hasher.update(payload);
        let first = hasher.finalize();
        let mut hasher = Sha3_384::new();
        hasher.update(self.outer);
        hasher.update(first);
        let mut out = EMPTY;
        out.copy_from_slice(&hasher.finalize());
        out
    }

    fn seal(&self, table: &str, key: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut row = Vec::with_capacity(ENVELOPE_BYTES + payload.len());
        row.push(ENVELOPE_VERSION);
        row.extend_from_slice(&self.tag(table, key, payload));
        row.extend_from_slice(payload);
        row
    }

    fn open<'a>(&self, table: &str, key: &[u8], row: &'a [u8]) -> Result<&'a [u8]> {
        if row.len() < ENVELOPE_BYTES || row[0] != ENVELOPE_VERSION {
            return Err(format!("row in `{table}` has no valid envelope").into());
        }
        let payload = &row[ENVELOPE_BYTES..];
        let expected = self.tag(table, key, payload);
        let mut difference = 0u8;
        for (left, right) in expected.iter().zip(&row[1..ENVELOPE_BYTES]) {
            difference |= left ^ right;
        }
        if difference != 0 {
            return Err(format!("row in `{table}` fails its integrity tag").into());
        }
        Ok(payload)
    }
}

const NODES_NAME: &str = "tree_nodes_v0";
const STATE_NAME: &str = "state_v0";

pub fn key_hash(key: &[u8]) -> Digest {
    hash_parts(TAG_KEY, &[key])
}

pub fn value_hash(value: &[u8]) -> Digest {
    hash_parts(TAG_VALUE, &[value])
}

pub fn leaf_hash(key_hash: &Digest, value_hash: &Digest) -> Digest {
    hash_parts(TAG_LEAF, &[key_hash, value_hash])
}

pub fn internal_hash(left: &Digest, right: &Digest) -> Digest {
    hash_parts(TAG_INTERNAL, &[left, right])
}

fn bit(digest: &Digest, index: usize) -> bool {
    (digest[index / 8] >> (7 - index % 8)) & 1 == 1
}

fn nibble(digest: &Digest, index: usize) -> u8 {
    let byte = digest[index / 2];
    if index.is_multiple_of(2) {
        byte >> 4
    } else {
        byte & 0x0f
    }
}

/// The root as a plain function of the set of (key hash, value hash) pairs.
/// `items` must be sorted by key hash and hold no duplicate key.
pub fn reference_root(items: &[(Digest, Digest)]) -> Digest {
    reference_subtree(items, 0)
}

/// `T(items, depth)`: the hash of the entries that agree on their first
/// `depth` bits. `items` must be sorted by key hash with no duplicate.
pub fn reference_subtree(items: &[(Digest, Digest)], depth: usize) -> Digest {
    match items {
        [] => EMPTY,
        [(key, value)] => leaf_hash(key, value),
        _ => {
            let split = items.partition_point(|(key, _)| !bit(key, depth));
            let left = reference_subtree(&items[..split], depth + 1);
            let right = reference_subtree(&items[split..], depth + 1);
            internal_hash(&left, &right)
        }
    }
}

/// What a snapshot manifest says about one chunk: the entries whose key
/// hashes share one prefix of `prefix_bits` bits. Entry counts are not part
/// of it: the root does not commit to counts, so a count proves nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkSummary {
    Empty,
    /// Exactly one entry. The verifier hashes it as a leaf itself.
    SingleLeaf {
        key_hash: Digest,
        value_hash: Digest,
    },
    /// Two or more entries: `T(entries, prefix_bits)`.
    Subtree {
        hash: Digest,
    },
}

fn prefix_of(key_hash: &Digest, prefix_bits: usize) -> usize {
    (0..prefix_bits).fold(0, |acc, index| {
        (acc << 1) | usize::from(bit(key_hash, index))
    })
}

/// The summary an honest server writes for the sorted entries of one chunk.
pub fn chunk_summary(items: &[(Digest, Digest)], prefix_bits: usize) -> ChunkSummary {
    match items {
        [] => ChunkSummary::Empty,
        [(key_hash, value_hash)] => ChunkSummary::SingleLeaf {
            key_hash: *key_hash,
            value_hash: *value_hash,
        },
        _ => ChunkSummary::Subtree {
            hash: reference_subtree(items, prefix_bits),
        },
    }
}

enum Folded {
    Empty,
    LoneLeaf(Digest),
    Inner(Digest),
}

/// Folds a manifest's `2^prefix_bits` chunk summaries into the tree root it
/// claims, or `None` if a summary is malformed: the wrong number of chunks,
/// a lone leaf listed under a chunk its key hash does not belong to, or a
/// subtree with the empty hash. A lone leaf is lifted only when the verifier
/// itself hashed it with the leaf tag, so an inner hash cannot pose as one.
pub fn fold_manifest(chunks: &[ChunkSummary], prefix_bits: usize) -> Option<Digest> {
    fn fold(chunks: &[ChunkSummary], low: usize, prefix_bits: usize) -> Option<Folded> {
        if let [chunk] = chunks {
            return Some(match chunk {
                ChunkSummary::Empty => Folded::Empty,
                ChunkSummary::SingleLeaf {
                    key_hash,
                    value_hash,
                } => {
                    if prefix_of(key_hash, prefix_bits) != low {
                        return None;
                    }
                    Folded::LoneLeaf(leaf_hash(key_hash, value_hash))
                }
                ChunkSummary::Subtree { hash } => {
                    if *hash == EMPTY {
                        return None;
                    }
                    Folded::Inner(*hash)
                }
            });
        }
        let half = chunks.len() / 2;
        let left = fold(&chunks[..half], low, prefix_bits)?;
        let right = fold(&chunks[half..], low + half, prefix_bits)?;
        Some(match (left, right) {
            (Folded::Empty, Folded::Empty) => Folded::Empty,
            (Folded::LoneLeaf(hash), Folded::Empty) | (Folded::Empty, Folded::LoneLeaf(hash)) => {
                Folded::LoneLeaf(hash)
            }
            (left, right) => {
                let hash_of = |side: &Folded| match side {
                    Folded::Empty => EMPTY,
                    Folded::LoneLeaf(hash) | Folded::Inner(hash) => *hash,
                };
                Folded::Inner(internal_hash(&hash_of(&left), &hash_of(&right)))
            }
        })
    }
    if prefix_bits == 0 || prefix_bits > 24 || chunks.len() != 1 << prefix_bits {
        return None;
    }
    Some(match fold(chunks, 0, prefix_bits)? {
        Folded::Empty => EMPTY,
        Folded::LoneLeaf(hash) | Folded::Inner(hash) => hash,
    })
}

/// Checks the entries received for chunk `index` against its summary, alone:
/// strictly ascending key hashes (so no duplicate), every key hash under the
/// chunk's prefix, and the summary's leaf or subtree hash at depth
/// `prefix_bits`.
pub fn verify_chunk(
    summary: &ChunkSummary,
    index: usize,
    prefix_bits: usize,
    items: &[(Digest, Digest)],
) -> bool {
    if items.windows(2).any(|pair| pair[0].0 >= pair[1].0)
        || items
            .iter()
            .any(|(key_hash, _)| prefix_of(key_hash, prefix_bits) != index)
    {
        return false;
    }
    match summary {
        ChunkSummary::Empty => items.is_empty(),
        ChunkSummary::SingleLeaf {
            key_hash,
            value_hash,
        } => items == [(*key_hash, *value_hash)],
        ChunkSummary::Subtree { hash } => {
            items.len() >= 2 && reference_subtree(items, prefix_bits) == *hash
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Child {
    version: u64,
    hash: Digest,
    leaf: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
enum Node {
    Leaf {
        key_hash: Digest,
        value_hash: Digest,
    },
    Internal {
        children: [Option<Child>; 16],
    },
}

const CHILD_BYTES: usize = 1 + 8 + DIGEST_BYTES;

fn encode_node(node: &Node) -> Vec<u8> {
    match node {
        Node::Leaf {
            key_hash,
            value_hash,
        } => {
            let mut out = Vec::with_capacity(1 + 2 * DIGEST_BYTES);
            out.push(0);
            out.extend_from_slice(key_hash);
            out.extend_from_slice(value_hash);
            out
        }
        Node::Internal { children } => {
            let mut bitmap = 0u16;
            for (index, child) in children.iter().enumerate() {
                if child.is_some() {
                    bitmap |= 1 << index;
                }
            }
            let mut out = Vec::with_capacity(3 + 16 * CHILD_BYTES);
            out.push(1);
            out.extend_from_slice(&bitmap.to_be_bytes());
            for child in children.iter().flatten() {
                out.push(u8::from(child.leaf));
                out.extend_from_slice(&child.version.to_be_bytes());
                out.extend_from_slice(&child.hash);
            }
            out
        }
    }
}

fn decode_child(bytes: &[u8]) -> Result<Child> {
    if bytes.len() != CHILD_BYTES || bytes[0] > 1 {
        return Err("tree node child is malformed".into());
    }
    let mut hash = EMPTY;
    hash.copy_from_slice(&bytes[9..]);
    Ok(Child {
        leaf: bytes[0] == 1,
        version: u64::from_be_bytes(bytes[1..9].try_into()?),
        hash,
    })
}

fn decode_node(bytes: &[u8]) -> Result<Node> {
    match bytes.first() {
        Some(0) if bytes.len() == 1 + 2 * DIGEST_BYTES => {
            let mut key_hash = EMPTY;
            let mut value_hash = EMPTY;
            key_hash.copy_from_slice(&bytes[1..1 + DIGEST_BYTES]);
            value_hash.copy_from_slice(&bytes[1 + DIGEST_BYTES..]);
            Ok(Node::Leaf {
                key_hash,
                value_hash,
            })
        }
        Some(1) if bytes.len() >= 3 => {
            let bitmap = u16::from_be_bytes([bytes[1], bytes[2]]);
            let present = bitmap.count_ones() as usize;
            if bytes.len() != 3 + present * CHILD_BYTES {
                return Err("tree internal node has the wrong length".into());
            }
            let mut children = [None; 16];
            let mut offset = 3;
            for (index, slot) in children.iter_mut().enumerate() {
                if bitmap & (1 << index) != 0 {
                    *slot = Some(decode_child(&bytes[offset..offset + CHILD_BYTES])?);
                    offset += CHILD_BYTES;
                }
            }
            Ok(Node::Internal { children })
        }
        _ => Err("tree node is malformed".into()),
    }
}

fn node_key(version: u64, path: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + path.len().div_ceil(2));
    out.extend_from_slice(&version.to_be_bytes());
    out.push(path.len() as u8);
    for pair in path.chunks(2) {
        out.push((pair[0] << 4) | pair.get(1).copied().unwrap_or(0));
    }
    out
}

/// Hash of the binary subtree over a power-of-two slice of one node's
/// children: empty -> `EMPTY`; exactly one leaf below -> that leaf's hash.
fn range_hash(children: &[Option<Child>], hashes: &mut u64) -> Digest {
    let mut present = children.iter().flatten();
    match (present.next(), present.next()) {
        (None, _) => EMPTY,
        (Some(only), None) if only.leaf || children.len() == 1 => only.hash,
        _ => {
            let (left, right) = children.split_at(children.len() / 2);
            *hashes += 1;
            internal_hash(&range_hash(left, hashes), &range_hash(right, hashes))
        }
    }
}

fn encode_root(version: u64, root: Option<Child>) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + 1 + CHILD_BYTES);
    out.extend_from_slice(&version.to_be_bytes());
    match root {
        None => out.push(0),
        Some(child) => {
            out.push(1);
            out.push(u8::from(child.leaf));
            out.extend_from_slice(&child.version.to_be_bytes());
            out.extend_from_slice(&child.hash);
        }
    }
    out
}

fn decode_root(bytes: &[u8]) -> Result<(u64, Option<Child>)> {
    if bytes.len() < 9 {
        return Err("root record is malformed".into());
    }
    let version = u64::from_be_bytes(bytes[..8].try_into()?);
    match bytes[8] {
        0 if bytes.len() == 9 => Ok((version, None)),
        1 => Ok((version, Some(decode_child(&bytes[9..])?))),
        _ => Err("root record is malformed".into()),
    }
}

fn read_root(
    meta: &impl ReadableTable<&'static [u8], &'static [u8]>,
) -> Result<(u64, Option<Child>)> {
    match meta.get(META_ROOT)? {
        None => Ok((0, None)),
        Some(guard) => decode_root(guard.value()),
    }
}

fn read_node(
    nodes: &impl ReadableTable<&'static [u8], &'static [u8]>,
    seal: &Seal,
    version: u64,
    path: &[u8],
) -> Result<Node> {
    let key = node_key(version, path);
    let guard = nodes
        .get(key.as_slice())?
        .ok_or("tree node named by its parent is missing")?;
    decode_node(seal.open(NODES_NAME, &key, guard.value())?)
}

/// Work done by one `apply_block`, for the benchmark.
#[derive(Clone, Copy, Debug, Default)]
pub struct BlockWork {
    pub entries_written: u64,
    pub hashes: u64,
    pub nodes_read: u64,
    pub nodes_written: u64,
    pub nodes_pruned: u64,
    pub values_ns: u64,
    pub tree_ns: u64,
    pub prune_ns: u64,
    pub commit_ns: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct BlockOutcome {
    pub version: u64,
    pub root: Digest,
    pub work: BlockWork,
}

struct TreeWriter<'a, 'txn> {
    nodes: &'a mut Table<'txn, &'static [u8], &'static [u8]>,
    stale: &'a mut Table<'txn, &'static [u8], &'static [u8]>,
    /// The height nodes are stored under: the block's height, or always 0
    /// when the store keeps one version of the tree in place.
    version: u64,
    seal: &'a Seal,
    hashes: u64,
    nodes_read: u64,
    nodes_written: u64,
    nodes_retired_in_block: u64,
}

impl TreeWriter<'_, '_> {
    fn read(&mut self, version: u64, path: &[u8]) -> Result<Node> {
        self.nodes_read += 1;
        read_node(&*self.nodes, self.seal, version, path)
    }

    fn write(&mut self, path: &[u8], node: &Node) -> Result<()> {
        self.nodes_written += 1;
        let key = node_key(self.version, path);
        let row = self.seal.seal(NODES_NAME, &key, &encode_node(node));
        self.nodes.insert(key.as_slice(), row.as_slice())?;
        Ok(())
    }

    /// A node of an earlier version is listed for the pruner; a node stored
    /// under this block's own version is simply removed (always the case
    /// when the tree is kept in place).
    fn retire(&mut self, version: u64, path: &[u8]) -> Result<()> {
        let key = node_key(version, path);
        if version == self.version {
            self.nodes.remove(key.as_slice())?;
            self.nodes_retired_in_block += 1;
        } else {
            let mut stale_key = self.version.to_be_bytes().to_vec();
            stale_key.extend_from_slice(&key);
            self.stale.insert(stale_key.as_slice(), [].as_slice())?;
        }
        Ok(())
    }

    /// `updates` is sorted by key hash, has no duplicate key and every key
    /// starts with `path`. `None` as a value deletes the key.
    fn update(
        &mut self,
        current: Option<Child>,
        path: &mut Vec<u8>,
        updates: &[(Digest, Option<Digest>)],
    ) -> Result<Option<Child>> {
        let Some(current) = current else {
            let items: Vec<(Digest, Digest)> = updates
                .iter()
                .filter_map(|(key, value)| value.map(|value| (*key, value)))
                .collect();
            return self.build(path, &items);
        };
        let node = self.read(current.version, path)?;
        self.retire(current.version, path)?;
        match node {
            Node::Leaf {
                key_hash,
                value_hash,
            } => {
                let mut items: Vec<(Digest, Digest)> = Vec::with_capacity(updates.len() + 1);
                let mut kept = false;
                for (key, value) in updates {
                    if !kept && *key > key_hash {
                        items.push((key_hash, value_hash));
                        kept = true;
                    }
                    if *key == key_hash {
                        kept = true;
                    }
                    if let Some(value) = value {
                        items.push((*key, *value));
                    }
                }
                if !kept {
                    items.push((key_hash, value_hash));
                }
                self.build(path, &items)
            }
            Node::Internal { mut children } => {
                let depth = path.len();
                let mut start = 0;
                while start < updates.len() {
                    let index = nibble(&updates[start].0, depth);
                    let len =
                        updates[start..].partition_point(|(key, _)| nibble(key, depth) == index);
                    path.push(index);
                    children[index as usize] =
                        self.update(children[index as usize], path, &updates[start..start + len])?;
                    path.pop();
                    start += len;
                }
                self.finish_internal(path, children)
            }
        }
    }

    fn build(&mut self, path: &mut Vec<u8>, items: &[(Digest, Digest)]) -> Result<Option<Child>> {
        match items {
            [] => Ok(None),
            [(key, value)] => {
                self.write(
                    path,
                    &Node::Leaf {
                        key_hash: *key,
                        value_hash: *value,
                    },
                )?;
                Ok(Some(Child {
                    version: self.version,
                    hash: {
                        self.hashes += 1;
                        leaf_hash(key, value)
                    },
                    leaf: true,
                }))
            }
            _ => {
                let depth = path.len();
                let mut children = [None; 16];
                let mut start = 0;
                while start < items.len() {
                    let index = nibble(&items[start].0, depth);
                    let len =
                        items[start..].partition_point(|(key, _)| nibble(key, depth) == index);
                    path.push(index);
                    children[index as usize] = self.build(path, &items[start..start + len])?;
                    path.pop();
                    start += len;
                }
                self.finish_internal(path, children)
            }
        }
    }

    fn finish_internal(
        &mut self,
        path: &mut Vec<u8>,
        children: [Option<Child>; 16],
    ) -> Result<Option<Child>> {
        let mut present = children
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.map(|c| (i, c)));
        match (present.next(), present.next()) {
            (None, _) => Ok(None),
            (Some((index, only)), None) if only.leaf => {
                // One leaf left below this node: the leaf moves up one level.
                path.push(index as u8);
                let leaf = self.read(only.version, path)?;
                self.retire(only.version, path)?;
                path.pop();
                self.write(path, &leaf)?;
                Ok(Some(Child {
                    version: self.version,
                    hash: only.hash,
                    leaf: true,
                }))
            }
            _ => {
                self.write(path, &Node::Internal { children })?;
                Ok(Some(Child {
                    version: self.version,
                    hash: range_hash(&children, &mut self.hashes),
                    leaf: false,
                }))
            }
        }
    }
}

/// What a membership or absence proof ends in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// The key's position is an empty subtree.
    Empty,
    /// The key's position holds this leaf. If its key hash differs from the
    /// one asked for, the proof shows absence.
    Leaf {
        key_hash: Digest,
        value_hash: Digest,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    /// Sibling hashes from the root downwards.
    pub siblings: Vec<Digest>,
    pub terminal: Terminal,
}

impl Proof {
    /// The one wire encoding: a count, every sibling, the end.
    pub fn plain_bytes(&self) -> usize {
        2 + self.siblings.len() * DIGEST_BYTES + self.terminal_bytes()
    }

    fn terminal_bytes(&self) -> usize {
        match self.terminal {
            Terminal::Empty => 1,
            Terminal::Leaf { .. } => 1 + 2 * DIGEST_BYTES,
        }
    }
}

/// Checks `proof` against `root` for `key_hash`. Returns `Some(Some(v))` when
/// the key is proven present with value hash `v`, `Some(None)` when it is
/// proven absent, and `None` when the proof does not hold.
pub fn verify_proof(root: &Digest, key_hash: &Digest, proof: &Proof) -> Option<Option<Digest>> {
    let depth = proof.siblings.len();
    if depth > MAX_PROOF_SIBLINGS {
        return None;
    }
    let (mut hash, result) = match &proof.terminal {
        Terminal::Empty => (EMPTY, None),
        Terminal::Leaf {
            key_hash: found,
            value_hash,
        } => {
            let result = if found == key_hash {
                Some(*value_hash)
            } else {
                if (0..depth).any(|index| bit(found, index) != bit(key_hash, index)) {
                    return None;
                }
                None
            };
            (leaf_hash(found, value_hash), result)
        }
    };
    for index in (0..depth).rev() {
        let sibling = &proof.siblings[index];
        hash = if bit(key_hash, index) {
            internal_hash(sibling, &hash)
        } else {
            internal_hash(&hash, sibling)
        };
    }
    (hash == *root).then_some(result)
}

pub struct Store {
    database: Database,
    in_place: bool,
    seal: Seal,
}

impl Store {
    pub fn open(path: &Path, cache_bytes: usize) -> Result<Self> {
        Self::open_with(path, cache_bytes, false)
    }

    /// `in_place` keeps one version of the tree: a node is stored under its
    /// path alone and a block overwrites it. Nothing becomes stale and there
    /// is nothing to prune, but only the newest tree can be read. The roots
    /// are the same either way. A store must always be opened the way it was
    /// created.
    pub fn open_with(path: &Path, cache_bytes: usize, in_place: bool) -> Result<Self> {
        let database = redb::Builder::new()
            .set_cache_size(cache_bytes)
            .create(path)?;
        let transaction = database.begin_write()?;
        transaction.open_table(NODES)?;
        transaction.open_table(STALE)?;
        transaction.open_table(STATE)?;
        transaction.open_table(META)?;
        transaction.commit()?;
        Ok(Self {
            database,
            in_place,
            // A fixed key: the prototype measures the tag's cost, not its secrecy.
            seal: Seal::new(&[0x5a; DIGEST_BYTES]),
        })
    }

    /// The version (block height) last applied and its root.
    pub fn root(&self) -> Result<(u64, Digest)> {
        let transaction = self.database.begin_read()?;
        let (version, root) = read_root(&transaction.open_table(META)?)?;
        Ok((version, root.map_or(EMPTY, |child| child.hash)))
    }

    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let transaction = self.database.begin_read()?;
        let table = transaction.open_table(STATE)?;
        match table.get(key)? {
            None => Ok(None),
            Some(guard) => Ok(Some(
                self.seal.open(STATE_NAME, key, guard.value())?.to_vec(),
            )),
        }
    }

    /// Reads `keys` in one read transaction; returns the bytes read.
    pub fn read_many(&self, keys: &[Vec<u8>]) -> Result<u64> {
        let transaction = self.database.begin_read()?;
        let table = transaction.open_table(STATE)?;
        let mut bytes = 0u64;
        for key in keys {
            if let Some(guard) = table.get(key.as_slice())? {
                bytes += self.seal.open(STATE_NAME, key, guard.value())?.len() as u64;
            }
        }
        Ok(bytes)
    }

    /// Applies one block: `version` must be the current version plus one.
    /// A `None` value deletes the key. When a key is named twice the last
    /// write wins. Values, tree nodes, stale list and root commit together or
    /// not at all. `keep_versions` = how many earlier versions of the tree
    /// stay readable after the commit (0 keeps only the new one).
    pub fn apply_block(
        &self,
        version: u64,
        writes: &[(Vec<u8>, Option<Vec<u8>>)],
        durable: bool,
        keep_versions: u64,
    ) -> Result<BlockOutcome> {
        let mut transaction = self.database.begin_write()?;
        transaction.set_durability(if durable {
            Durability::Immediate
        } else {
            Durability::None
        })?;
        if durable {
            // The node's settings (`begin_durable_write`).
            transaction.set_two_phase_commit(true);
            transaction.set_quick_repair(true);
        }
        let mut work = BlockWork::default();
        let root;
        {
            let mut meta = transaction.open_table(META)?;
            let (current_version, current_root) = read_root(&meta)?;
            if version != current_version + 1 {
                return Err(format!(
                    "block version {version} does not follow the store's version {current_version}"
                )
                .into());
            }

            let started = Instant::now();
            let mut updates: BTreeMap<Digest, Option<Digest>> = BTreeMap::new();
            {
                let mut state = transaction.open_table(STATE)?;
                for (key, value) in writes {
                    match value {
                        Some(value) => {
                            let row = self.seal.seal(STATE_NAME, key, value);
                            state.insert(key.as_slice(), row.as_slice())?;
                            updates.insert(key_hash(key), Some(value_hash(value)));
                            work.hashes += 2;
                        }
                        None => {
                            // Deleting a key that is not there changes nothing
                            // and must not touch the tree.
                            let existed = state.remove(key.as_slice())?.is_some();
                            let key_hash = key_hash(key);
                            work.hashes += 1;
                            if existed || updates.contains_key(&key_hash) {
                                updates.insert(key_hash, None);
                            }
                        }
                    }
                }
            }
            work.entries_written = updates.len() as u64;
            work.values_ns = started.elapsed().as_nanos() as u64;

            let started = Instant::now();
            let mut nodes = transaction.open_table(NODES)?;
            let mut stale = transaction.open_table(STALE)?;
            let updates: Vec<(Digest, Option<Digest>)> = updates.into_iter().collect();
            let new_root = if updates.is_empty() {
                current_root
            } else {
                let mut writer = TreeWriter {
                    nodes: &mut nodes,
                    stale: &mut stale,
                    version: if self.in_place { 0 } else { version },
                    seal: &self.seal,
                    hashes: 0,
                    nodes_read: 0,
                    nodes_written: 0,
                    nodes_retired_in_block: 0,
                };
                let new_root = writer.update(current_root, &mut Vec::new(), &updates)?;
                work.hashes += writer.hashes;
                work.nodes_read = writer.nodes_read;
                work.nodes_written = if self.in_place {
                    writer.nodes_written
                } else {
                    writer.nodes_written - writer.nodes_retired_in_block
                };
                new_root
            };
            meta.insert(META_ROOT, encode_root(version, new_root).as_slice())?;
            root = new_root.map_or(EMPTY, |child| child.hash);
            work.tree_ns = started.elapsed().as_nanos() as u64;

            let started = Instant::now();
            if let Some(prune_through) = version.checked_sub(keep_versions) {
                work.nodes_pruned = prune(&mut nodes, &mut stale, prune_through)?;
            }
            work.prune_ns = started.elapsed().as_nanos() as u64;
        }
        let started = Instant::now();
        transaction.commit()?;
        work.commit_ns = started.elapsed().as_nanos() as u64;
        Ok(BlockOutcome {
            version,
            root,
            work,
        })
    }

    /// Deletes, in a transaction of its own, the nodes replaced at or before
    /// `through`. Returns the nodes deleted and the time taken, commit
    /// included.
    pub fn prune_through(&self, through: u64, durable: bool) -> Result<(u64, u64)> {
        let started = Instant::now();
        let mut transaction = self.database.begin_write()?;
        transaction.set_durability(if durable {
            Durability::Immediate
        } else {
            Durability::None
        })?;
        if durable {
            // The node's settings (`begin_durable_write`).
            transaction.set_two_phase_commit(true);
            transaction.set_quick_repair(true);
        }
        let pruned = {
            let mut nodes = transaction.open_table(NODES)?;
            let mut stale = transaction.open_table(STALE)?;
            prune(&mut nodes, &mut stale, through)?
        };
        transaction.commit()?;
        Ok((pruned, started.elapsed().as_nanos() as u64))
    }

    /// A proof for `key` against the current root.
    pub fn prove(&self, key: &[u8]) -> Result<Proof> {
        let transaction = self.database.begin_read()?;
        let (_, root) = read_root(&transaction.open_table(META)?)?;
        let nodes = transaction.open_table(NODES)?;
        let target = key_hash(key);
        let mut siblings = Vec::new();
        let mut path: Vec<u8> = Vec::new();
        let Some(mut current) = root else {
            return Ok(Proof {
                siblings,
                terminal: Terminal::Empty,
            });
        };
        loop {
            let node = read_node(&nodes, &self.seal, current.version, &path)?;
            let children = match node {
                Node::Leaf {
                    key_hash,
                    value_hash,
                } => {
                    return Ok(Proof {
                        siblings,
                        terminal: Terminal::Leaf {
                            key_hash,
                            value_hash,
                        },
                    })
                }
                Node::Internal { children } => children,
            };
            let index = nibble(&target, path.len()) as usize;
            let (mut low, mut len) = (0usize, 16usize);
            loop {
                let range = &children[low..low + len];
                let mut present = range
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| c.map(|c| (i, c)));
                match (present.next(), present.next()) {
                    (None, _) => {
                        return Ok(Proof {
                            siblings,
                            terminal: Terminal::Empty,
                        })
                    }
                    (Some((offset, only)), None) if only.leaf => {
                        path.push((low + offset) as u8);
                        let Node::Leaf {
                            key_hash,
                            value_hash,
                        } = read_node(&nodes, &self.seal, only.version, &path)?
                        else {
                            return Err("a child marked as a leaf is not a leaf".into());
                        };
                        return Ok(Proof {
                            siblings,
                            terminal: Terminal::Leaf {
                                key_hash,
                                value_hash,
                            },
                        });
                    }
                    (Some((_, only)), None) if len == 1 => {
                        current = only;
                        break;
                    }
                    _ => {}
                }
                let half = len / 2;
                if index < low + half {
                    siblings.push(range_hash(&children[low + half..low + len], &mut 0));
                } else {
                    siblings.push(range_hash(&children[low..low + half], &mut 0));
                    low += half;
                }
                len = half;
            }
            path.push(index as u8);
        }
    }

    /// Today's method, for contrast: one hash pass over every entry.
    /// Returns the digest, the entry count and the bytes hashed.
    pub fn flat_hash(&self) -> Result<(Digest, u64, u64)> {
        let transaction = self.database.begin_read()?;
        let table = transaction.open_table(STATE)?;
        let mut stream = Stream::new();
        let (mut entries, mut bytes) = (0u64, 0u64);
        for item in table.iter()? {
            let (key, row) = item?;
            let key = key.value();
            let value = self.seal.open(STATE_NAME, key, row.value())?;
            stream.update(&(key.len() as u32).to_be_bytes());
            stream.update(key);
            stream.update(&(value.len() as u32).to_be_bytes());
            stream.update(value);
            entries += 1;
            bytes += (key.len() + value.len() + 8) as u64;
        }
        let out = stream.finish();
        Ok((out, entries, bytes))
    }

    /// Recomputes the root from the stored entries alone, without reading a
    /// tree node. Whole-state work: for tests and for checking an import.
    pub fn recompute_root_from_entries(&self) -> Result<Digest> {
        let transaction = self.database.begin_read()?;
        let table = transaction.open_table(STATE)?;
        let mut items = Vec::new();
        for item in table.iter()? {
            let (key, value) = item?;
            let key = key.value();
            let value = self.seal.open(STATE_NAME, key, value.value())?;
            items.push((key_hash(key), value_hash(value)));
        }
        items.sort_unstable();
        Ok(reference_root(&items))
    }

    /// (entries, tree nodes, nodes waiting for the pruner).
    pub fn counts(&self) -> Result<(u64, u64, u64)> {
        use redb::ReadableTableMetadata;
        let transaction = self.database.begin_read()?;
        Ok((
            transaction.open_table(STATE)?.len()?,
            transaction.open_table(NODES)?.len()?,
            transaction.open_table(STALE)?.len()?,
        ))
    }
}

/// Deletes every node that was replaced at or before `through`. The work is
/// the number of nodes replaced, not the size of the tree.
fn prune(
    nodes: &mut Table<'_, &'static [u8], &'static [u8]>,
    stale: &mut Table<'_, &'static [u8], &'static [u8]>,
    through: u64,
) -> Result<u64> {
    let Some(end) = through.checked_add(1) else {
        return Ok(0);
    };
    let end = end.to_be_bytes();
    let mut keys = Vec::new();
    for item in stale.range::<&[u8]>(..end.as_slice())? {
        keys.push(item?.0.value().to_vec());
    }
    for key in &keys {
        nodes.remove(&key[8..])?;
        stale.remove(key.as_slice())?;
    }
    Ok(keys.len() as u64)
}

#[cfg(test)]
mod tests;
