//! Pure reconstruction of the indexes from authenticated output pairs. Execution
//! and cold import use the same append rules. Only node execution admits proofs.
use super::*;
use imbl::{OrdMap, OrdSet};
use sha3::digest::{ExtendableOutput, Update, XofReader};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, OnceLock},
};

pub const PQ_DEPTH: usize = 24;
pub const PQ_CAPACITY: u32 = 1 << PQ_DEPTH;
pub const PQ_WINDOW: usize = 256;
type Node = [u8; 48];

fn parent(left: &Node, right: &Node) -> Node {
    let mut h = sha3::Shake256::default();
    h.update(&[3]);
    h.update(left);
    h.update(right);
    let mut out = [0; 48];
    h.finalize_xof().read(&mut out);
    out
}

fn empty() -> &'static [Node; PQ_DEPTH + 1] {
    static EMPTY: OnceLock<[Node; PQ_DEPTH + 1]> = OnceLock::new();
    EMPTY.get_or_init(|| {
        let mut hashes = [[0; 48]; PQ_DEPTH + 1];
        for level in 0..PQ_DEPTH {
            hashes[level + 1] = parent(&hashes[level], &hashes[level]);
        }
        hashes
    })
}

fn node(s: &str) -> Result<Node, &'static str> {
    if s.len() != 96
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("pq_noncanonical_digest");
    }
    hex_to_bytes(s)
        .map_err(|_| "pq_digest")?
        .try_into()
        .map_err(|_| "pq_digest")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PqEpoch {
    pub count: u32,
    pub frontier: [Option<String>; PQ_DEPTH],
    pub anchors: VecDeque<String>,
}

impl Default for PqEpoch {
    fn default() -> Self {
        Self {
            count: 0,
            frontier: Default::default(),
            anchors: [bytes_to_hex(&empty()[PQ_DEPTH])].into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PqIndexes {
    pub pairs: u64,
    // Rebuilt from the same authenticated pages as the serial index.
    units_by_height: OrdMap<u64, u64>,
    serials: OrdSet<Node>,
    commitments: OrdSet<Node>,
    frozen: OrdMap<(Node, u64), Arc<PqEpoch>>,
    // Completed subtrees never change. Partial right edges at any historical
    // count are obtained by padding these subtrees with the recursive empties.
    nodes: OrdMap<(Node, u64, u8, u32), Node>,
    ordered_pages: OrdMap<u64, (String, u64)>,
    pages: OrdMap<(Node, u64, u32), String>,
}

const CHECKPOINT_MAGIC: &[u8; 8] = b"PFPQCP01";
const OVERSIZE: &str = "pq_checkpoint_oversize";
const TRUNCATED: &str = "pq_checkpoint_truncated";
const INVALID_JSON: &str = "pq_checkpoint_json";

// Measure variable-length fields without materializing a second copy of the
// anchor windows. On decode, compare the canonical encoding to the input.
#[derive(Default)]
struct JsonSize<'a> {
    len: usize,
    expected: Option<&'a [u8]>,
}

impl std::io::Write for JsonSize<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(rest) = self.expected {
            self.expected = Some(
                rest.strip_prefix(bytes)
                    .ok_or_else(|| std::io::Error::other(INVALID_JSON))?,
            );
        }
        self.len = self
            .len
            .checked_add(bytes.len())
            .ok_or_else(|| std::io::Error::other(OVERSIZE))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn json_len(value: &impl Serialize) -> Result<usize, &'static str> {
    let mut size = JsonSize::default();
    serde_json::to_writer(&mut size, value).map_err(|_| OVERSIZE)?;
    Ok(size.len)
}

fn canonical_json<T: serde::de::DeserializeOwned + Serialize>(
    bytes: &[u8],
) -> Result<T, &'static str> {
    let value: T = serde_json::from_slice(bytes).map_err(|_| INVALID_JSON)?;
    let mut check = JsonSize {
        len: 0,
        expected: Some(bytes),
    };
    serde_json::to_writer(&mut check, &value).map_err(|_| INVALID_JSON)?;
    if check.len != bytes.len() {
        return Err(INVALID_JSON);
    }
    Ok(value)
}

struct CheckpointReader<'a>(&'a [u8]);

impl<'a> CheckpointReader<'a> {
    fn read<const N: usize>(&mut self) -> Result<[u8; N], &'static str> {
        let (value, rest) = self.0.split_first_chunk::<N>().ok_or(TRUNCATED)?;
        self.0 = rest;
        Ok(*value)
    }

    fn u32(&mut self) -> Result<u32, &'static str> {
        Ok(u32::from_le_bytes(self.read()?))
    }

    fn u64(&mut self) -> Result<u64, &'static str> {
        Ok(u64::from_le_bytes(self.read()?))
    }

    fn section<const WIDTH: usize>(&mut self) -> Result<&'a [[u8; WIDTH]], &'static str> {
        let len = (self.u32()? as usize).checked_mul(WIDTH).ok_or(TRUNCATED)?;
        let (bytes, rest) = self.0.split_at_checked(len).ok_or(TRUNCATED)?;
        self.0 = rest;
        Ok(bytes.as_chunks::<WIDTH>().0)
    }
}

fn increasing<T: Ord>(previous: &mut Option<T>, key: T) -> Result<(), &'static str> {
    if previous.as_ref().is_some_and(|last| last >= &key) {
        return Err("pq_checkpoint_order");
    }
    *previous = Some(key);
    Ok(())
}

impl PqIndexes {
    /// Encode derived local indexes only. Storage authenticates the entire payload.
    pub fn encode_local_checkpoint(
        &self,
        head: &PqHead,
        max_bytes: usize,
    ) -> Result<Vec<u8>, &'static str> {
        // Magic, pair count and eight u32 section lengths. Check fixed-width
        // sections before building any lookup tables proportional to the chain.
        let mut total_len = CHECKPOINT_MAGIC.len() + 8 + 8 * 4;
        let mut add_section = |count: usize, width: usize| {
            u32::try_from(count).map_err(|_| OVERSIZE)?;
            total_len = total_len
                .checked_add(count.checked_mul(width).ok_or(OVERSIZE)?)
                .filter(|&len| len <= max_bytes)
                .ok_or(OVERSIZE)?;
            Ok::<_, &'static str>(())
        };
        add_section(head.assets.len(), 48)?;
        add_section(self.units_by_height.len(), 16)?;
        add_section(self.serials.len(), 48)?;
        add_section(self.nodes.len(), 65)?;
        add_section(self.ordered_pages.len(), 64)?;
        add_section(self.pages.len(), 24)?;
        let head_len = json_len(head)?;
        add_section(head_len, 1)?;

        let assets = head
            .assets
            .keys()
            .map(|id| node(id))
            .collect::<Result<Vec<_>, _>>()?;
        let asset_idx = |asset: &Node| {
            assets
                .binary_search(asset)
                .map(|idx| idx as u32)
                .map_err(|_| "pq_checkpoint_asset")
        };
        let frozen = self
            .frozen
            .iter()
            .map(|((asset, epoch), tree)| Ok((asset_idx(asset)?, *epoch, tree.as_ref())))
            .collect::<Result<Vec<_>, &'static str>>()?;
        let frozen_len = json_len(&frozen)?;
        add_section(frozen_len, 1)?;

        let mut out = Vec::new();
        out.try_reserve_exact(total_len).map_err(|_| OVERSIZE)?;
        let len_bytes = |n: usize| (n as u32).to_le_bytes(); // checked by add_section
        out.extend_from_slice(CHECKPOINT_MAGIC);
        out.extend_from_slice(&len_bytes(head_len));
        serde_json::to_writer(&mut out, head).map_err(|_| INVALID_JSON)?;
        out.extend_from_slice(&self.pairs.to_le_bytes());
        out.extend_from_slice(&len_bytes(assets.len()));
        for asset in &assets {
            out.extend_from_slice(asset);
        }
        out.extend_from_slice(&len_bytes(self.units_by_height.len()));
        for (height, units) in &self.units_by_height {
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&units.to_le_bytes());
        }
        out.extend_from_slice(&len_bytes(self.serials.len()));
        for serial in &self.serials {
            out.extend_from_slice(serial);
        }
        out.extend_from_slice(&len_bytes(frozen_len));
        serde_json::to_writer(&mut out, &frozen).map_err(|_| INVALID_JSON)?;
        out.extend_from_slice(&len_bytes(self.nodes.len()));
        for ((asset, epoch, level, pos), hash) in &self.nodes {
            out.extend_from_slice(&asset_idx(asset)?.to_le_bytes());
            out.extend_from_slice(&epoch.to_le_bytes());
            out.push(*level);
            out.extend_from_slice(&pos.to_le_bytes());
            out.extend_from_slice(hash);
        }
        out.extend_from_slice(&len_bytes(self.ordered_pages.len()));
        let mut ordinals = HashMap::with_capacity(self.ordered_pages.len());
        for (ordinal, (id, height)) in &self.ordered_pages {
            out.extend_from_slice(&ordinal.to_le_bytes());
            out.extend_from_slice(&node(id)?);
            out.extend_from_slice(&height.to_le_bytes());
            ordinals.insert(id, ordinal);
        }
        out.extend_from_slice(&len_bytes(self.pages.len()));
        for ((asset, epoch, pos), id) in &self.pages {
            out.extend_from_slice(&asset_idx(asset)?.to_le_bytes());
            out.extend_from_slice(&epoch.to_le_bytes());
            out.extend_from_slice(&pos.to_le_bytes());
            out.extend_from_slice(&ordinals.get(id).ok_or("pq_checkpoint_page")?.to_le_bytes());
        }
        debug_assert_eq!(out.len(), total_len);
        Ok(out)
    }

    /// Decode an authenticated local checkpoint. Validate every section's byte
    /// extent before using any stored count to allocate or parse JSON.
    pub fn decode_local_checkpoint(bytes: &[u8]) -> Result<(PqHead, Self), &'static str> {
        let mut input = CheckpointReader(bytes);
        if &input.read()? != CHECKPOINT_MAGIC {
            return Err("pq_checkpoint_magic");
        }
        let head_json = input.section::<1>()?.as_flattened();
        let pairs = input.u64()?;
        let assets = input.section::<48>()?;
        let units = input.section::<16>()?;
        let serials = input.section::<48>()?;
        let frozen_json = input.section::<1>()?.as_flattened();
        let nodes = input.section::<65>()?;
        let ordered = input.section::<64>()?;
        let pages = input.section::<24>()?;
        if !input.0.is_empty() {
            return Err("pq_checkpoint_trailing");
        }
        let count = usize::try_from(pairs).map_err(|_| "pq_checkpoint_pairs")?;
        let leaves = count.checked_mul(2).ok_or("pq_checkpoint_pairs")?;
        if pairs == 0 || ordered.len() != count || pages.len() != count || serials.len() != leaves {
            return Err("pq_checkpoint_pairs");
        }
        let head: PqHead = canonical_json(head_json)?;
        if head.pairs != pairs || head.assets.len() != assets.len() {
            return Err("pq_checkpoint_head");
        }
        let mut states = Vec::with_capacity(assets.len());
        let mut epochs = 0_u64;
        for (asset, (id, state)) in assets.iter().zip(&head.assets) {
            let tree = &state.writable;
            if node(id)? != *asset
                || tree.count >= PQ_CAPACITY
                || !tree.count.is_multiple_of(2)
                || tree.anchors.len() > PQ_WINDOW
                || tree.anchors.back() != Some(&bytes_to_hex(&tree.frontier_root()?))
            {
                return Err("pq_checkpoint_asset");
            }
            for anchor in &tree.anchors {
                node(anchor)?;
            }
            epochs = epochs
                .checked_add(state.epoch)
                .ok_or("pq_checkpoint_epochs")?;
            states.push((*asset, state));
        }
        let lookup = |idx: u32| {
            states
                .get(idx as usize)
                .copied()
                .ok_or("pq_checkpoint_asset")
        };
        let mut out = Self {
            pairs,
            ..Default::default()
        };
        let mut last = None;
        for record in units {
            let mut row = CheckpointReader(record);
            let height = row.u64()?;
            increasing(&mut last, height)?;
            out.units_by_height.insert(height, row.u64()?);
        }
        let mut last = None;
        for &serial in serials {
            increasing(&mut last, serial)?;
            out.serials.insert(serial);
        }

        let frozen: Vec<(u32, u64, PqEpoch)> = canonical_json(frozen_json)?;
        // Distinct in-range keys of this cardinality cover every epoch of
        // every asset, without iterating a potentially forged epoch count.
        if frozen.len() as u64 != epochs {
            return Err("pq_checkpoint_epochs");
        }
        let mut last = None;
        for (idx, epoch, tree) in frozen {
            let (asset, state) = lookup(idx)?;
            increasing(&mut last, (idx, epoch))?;
            if epoch >= state.epoch
                || tree.count != PQ_CAPACITY
                || tree.frontier.iter().any(Option::is_some)
                || tree.anchors.is_empty()
                || tree.anchors.len() > PQ_WINDOW
            {
                return Err("pq_checkpoint_frozen");
            }
            for anchor in &tree.anchors {
                node(anchor)?;
            }
            out.frozen.insert((asset, epoch), Arc::new(tree));
        }

        let mut last = None;
        for record in nodes {
            let mut row = CheckpointReader(record);
            let idx = row.u32()?;
            let (asset, state) = lookup(idx)?;
            let epoch = row.u64()?;
            let [level] = row.read()?;
            let pos = row.u32()?;
            let hash = row.read()?;
            increasing(&mut last, (idx, epoch, level, pos))?;
            if epoch > state.epoch || usize::from(level) > PQ_DEPTH || pos >= (PQ_CAPACITY >> level)
            {
                return Err("pq_checkpoint_node");
            }
            if level == 0 && (hash == [0; 48] || out.commitments.insert(hash).is_some()) {
                return Err("pq_checkpoint_commitment");
            }
            out.nodes.insert((asset, epoch, level, pos), hash);
        }
        if out.commitments.len() != leaves {
            return Err("pq_checkpoint_leaves");
        }

        let mut ids = HashSet::with_capacity(count);
        for (expected, record) in ordered.iter().enumerate() {
            let mut row = CheckpointReader(record);
            let ordinal = row.u64()?;
            let id = row.read::<48>()?;
            let height = row.u64()?;
            if ordinal != expected as u64 || height == 0 || !ids.insert(id) {
                return Err("pq_checkpoint_ordered_page");
            }
            out.ordered_pages
                .insert(ordinal, (bytes_to_hex(&id), height));
        }
        drop(ids);
        if out.page_at(pairs - 1) != Some(head.last_page.as_str()) {
            return Err("pq_checkpoint_last_page");
        }
        out.validate_checkpoint_units()?;

        let mut seen = vec![false; count];
        let mut last = None;
        for record in pages {
            let mut row = CheckpointReader(record);
            let idx = row.u32()?;
            let (asset, state) = lookup(idx)?;
            let epoch = row.u64()?;
            let pos = row.u32()?;
            let ordinal = row.u64()?;
            increasing(&mut last, (idx, epoch, pos))?;
            let tree_count = if epoch == state.epoch {
                state.writable.count
            } else {
                PQ_CAPACITY
            };
            let in_bounds = pos
                .checked_mul(2)
                .and_then(|i| i.checked_add(2))
                .is_some_and(|end| end <= tree_count);
            if epoch > state.epoch
                || ordinal >= pairs
                || seen[ordinal as usize]
                || !in_bounds
                || !out.nodes.contains_key(&(asset, epoch, 0, pos * 2))
                || !out.nodes.contains_key(&(asset, epoch, 0, pos * 2 + 1))
            {
                return Err("pq_checkpoint_page");
            }
            seen[ordinal as usize] = true;
            let id = out.page_at(ordinal).ok_or("pq_checkpoint_page")?.to_owned();
            out.pages.insert((asset, epoch, pos), id);
        }
        Ok((head, out))
    }

    // Consume exactly one nonempty run per sorted height. This also rejects
    // decreasing heights and heights missing from either index.
    fn validate_checkpoint_units(&self) -> Result<(), &'static str> {
        let mut heights = self
            .ordered_pages
            .values()
            .map(|(_, height)| *height)
            .peekable();
        for (&height, &units) in &self.units_by_height {
            let mut k = 0_u64;
            while heights.next_if_eq(&height).is_some() {
                k += 1;
            }
            let min = k.checked_mul(250).ok_or("pq_checkpoint_units")?;
            let max = k.checked_mul(255).ok_or("pq_checkpoint_units")?;
            if k == 0 || !(min..=max).contains(&units) || !(units - min).is_multiple_of(5) {
                return Err("pq_checkpoint_units");
            }
        }
        if heights.next().is_some() {
            return Err("pq_checkpoint_units");
        }
        Ok(())
    }

    pub fn accepted_units(&self, height: u64) -> u64 {
        self.units_by_height.get(&height).copied().unwrap_or(0)
    }
    pub fn next_payment_height(&self, height: u64) -> Option<u64> {
        self.units_by_height.range(height..).next().map(|(h, _)| *h)
    }

    pub fn is_spent(&self, serial: &str) -> bool {
        node(serial).is_ok_and(|s| self.serials.contains(&s))
    }
    pub fn contains_commitment(&self, commitment: &str) -> bool {
        node(commitment).is_ok_and(|c| self.commitments.contains(&c))
    }
    pub fn page_at(&self, ordinal: u64) -> Option<&str> {
        self.ordered_pages
            .get(&ordinal)
            .map(|(page, _)| page.as_str())
    }
    pub fn payment_height_at(&self, ordinal: u64) -> Option<u64> {
        self.ordered_pages.get(&ordinal).map(|(_, height)| *height)
    }
    pub fn page_for_output(&self, asset: &str, epoch: u64, index: u32) -> Option<&str> {
        self.pages
            .get(&(node(asset).ok()?, epoch, index / 2))
            .map(String::as_str)
    }

    fn subtree(&self, asset: Node, epoch: u64, count: u32, level: usize, pos: u32) -> Option<Node> {
        if pos << level >= count {
            return Some(empty()[level]);
        }
        if (pos + 1) << level <= count {
            return self.nodes.get(&(asset, epoch, level as u8, pos)).copied();
        }
        Some(parent(
            &self.subtree(asset, epoch, count, level - 1, pos * 2)?,
            &self.subtree(asset, epoch, count, level - 1, pos * 2 + 1)?,
        ))
    }

    fn append(
        &mut self,
        asset: Node,
        epoch: u64,
        tree: &mut PqEpoch,
        coin: Node,
    ) -> Result<Node, &'static str> {
        let mut pos = tree.count;
        let mut carry = coin;
        for level in 0..=PQ_DEPTH {
            self.nodes.insert((asset, epoch, level as u8, pos), carry);
            if level == PQ_DEPTH {
                break;
            }
            if pos & 1 == 0 {
                tree.frontier[level] = Some(bytes_to_hex(&carry));
                break;
            }
            let left = tree.frontier[level].take().ok_or("pq_missing_frontier")?;
            carry = parent(&node(&left)?, &carry);
            pos >>= 1;
        }
        tree.count += 1;
        Ok(carry)
    }
}

impl PqEpoch {
    /// Reconstruct the padded root from the complete left subtrees of a
    /// writable epoch. Frontier occupancy is uniquely determined by count.
    pub fn frontier_root(&self) -> Result<Node, &'static str> {
        if self.count >= PQ_CAPACITY {
            return Err("pq_tree_capacity");
        }
        let mut root = empty()[0];
        for (level, item) in self.frontier.iter().enumerate() {
            if item.is_some() != ((self.count >> level) & 1 != 0) {
                return Err("pq_frontier_count");
            }
            root = if let Some(left) = item {
                parent(&node(left)?, &root)
            } else {
                parent(&root, &empty()[level])
            };
        }
        Ok(root)
    }
}

impl PqPool {
    pub fn tree(&self, asset: &str, epoch: u64) -> Option<&PqEpoch> {
        let state = self.head.assets.get(asset)?;
        if epoch == state.epoch {
            Some(&state.writable)
        } else {
            self.indexes
                .frozen
                .get(&(node(asset).ok()?, epoch))
                .map(Arc::as_ref)
        }
    }
    pub fn witness(
        &self,
        asset: &str,
        epoch: u64,
        count: u32,
        index: u32,
    ) -> Option<[Node; PQ_DEPTH]> {
        let id = node(asset).ok()?;
        let actual = self.tree(asset, epoch)?.count;
        if count > actual || index >= count || !count.is_multiple_of(2) {
            return None;
        }
        let mut path = [[0; 48]; PQ_DEPTH];
        for (level, sibling) in path.iter_mut().enumerate() {
            *sibling = self
                .indexes
                .subtree(id, epoch, count, level, (index >> level) ^ 1)?;
        }
        Some(path)
    }

    // Caller publishes the returned view together with its prepared account
    // writes. Path copying in the ordered maps keeps trial cost logarithmic.
    pub fn append_pair(&self, pair: PqPair) -> Result<Self, &'static str> {
        if self.indexes.pairs != self.head.pairs || pair.previous != self.head.last_page {
            return Err("pq_wrong_parent");
        }
        let asset = node(&pair.asset)?;
        let mut state = self
            .head
            .assets
            .get(&pair.asset)
            .cloned()
            .unwrap_or_default();
        if pair.epoch != state.epoch || pair.first_index != state.writable.count {
            return Err("pq_wrong_output_position");
        }
        let read = if pair.read_epoch == state.epoch {
            &state.writable
        } else {
            self.indexes
                .frozen
                .get(&(asset, pair.read_epoch))
                .ok_or("pq_unknown_epoch")?
                .as_ref()
        };
        if !read.anchors.contains(&pair.anchor) {
            return Err("pq_unknown_anchor");
        }
        if state.writable.count > PQ_CAPACITY - 2 || state.writable.count % 2 != 0 {
            return Err("pq_tree_capacity");
        }
        let serials = [node(&pair.serials[0])?, node(&pair.serials[1])?];
        if serials[0] == serials[1] || serials.iter().any(|s| self.indexes.serials.contains(s)) {
            return Err("pq_spent_serial");
        }
        let coins = [
            node(&pair.outputs[0].commitment)?,
            node(&pair.outputs[1].commitment)?,
        ];
        if coins[0] == coins[1]
            || coins.contains(&[0; 48])
            || coins.iter().any(|c| self.indexes.commitments.contains(c))
        {
            return Err("pq_invalid_commitment");
        }
        for out in &pair.outputs {
            out.envelope()?;
        }
        if pair.height == 0
            || (pair.kind == Mode::Shield) != (pair.mint != 0)
            || (pair.kind == Mode::Exit) != (pair.exit != 0)
            || (asset != [0; 48] && pair.kind == Mode::Shield && pair.fee != 0)
        {
            return Err("pq_invalid_flow");
        }
        let outflow = pair.exit.checked_add(pair.fee).ok_or("pq_invalid_flow")?;
        state.reserve = (u128::from(state.reserve) + u128::from(pair.mint))
            .checked_sub(u128::from(outflow))
            .and_then(|v| v.try_into().ok())
            .ok_or("pq_reserve")?;
        state.ingress = state
            .ingress
            .checked_add(pair.mint.into())
            .ok_or("pq_ingress")?;
        state.exits = state.exits.checked_add(pair.exit.into()).ok_or("pq_exit")?;
        state.fees = state.fees.checked_add(pair.fee.into()).ok_or("pq_fee")?;
        let mut next = self.clone();
        let units = self
            .indexes
            .accepted_units(pair.height)
            .checked_add(crate::pq_proof_quota::weights(pair.kind).0)
            .ok_or("pq_meter_overflow")?;
        next.indexes.units_by_height.insert(pair.height, units);
        next.head.pairs = self.head.pairs.checked_add(1).ok_or("pq_pair_count")?;
        for serial in serials {
            next.indexes.serials.insert(serial);
        }
        for coin in coins {
            next.indexes.commitments.insert(coin);
        }
        let tree = &mut state.writable;
        next.indexes.append(asset, state.epoch, tree, coins[0])?;
        let carry = next.indexes.append(asset, state.epoch, tree, coins[1])?;
        let root = if tree.count == PQ_CAPACITY {
            carry
        } else {
            tree.frontier_root()?
        };
        if tree.anchors.len() == PQ_WINDOW {
            tree.anchors.pop_front();
        }
        tree.anchors.push_back(bytes_to_hex(&root));
        if tree.count == PQ_CAPACITY {
            state.frozen_epochs_root = digest_record(
                "postfiat.pq.frozen_epoch.v1",
                &(&state.frozen_epochs_root, &pair.asset, state.epoch, &tree),
            );
            next.indexes
                .frozen
                .insert((asset, state.epoch), Arc::new(std::mem::take(tree)));
            state.epoch = state.epoch.checked_add(1).ok_or("pq_epoch_overflow")?;
        }
        // These append commitments authenticate the deterministic index insertions,
        // including the location of both wire-ordered records in the page.
        let page = pair.digest();
        let head = &mut next.head;
        head.serial_index_root = digest_record(
            "postfiat.pq.serial_index.v1",
            &(&head.serial_index_root, &pair.serials),
        );
        head.commitment_index_root = digest_record(
            "postfiat.pq.commitment_index.v1",
            &(
                &head.commitment_index_root,
                &pair.asset,
                pair.epoch,
                pair.first_index,
                &pair.outputs[0].commitment,
                &pair.outputs[1].commitment,
            ),
        );
        head.output_index_root = digest_record(
            "postfiat.pq.output_index.v1",
            &(
                &head.output_index_root,
                &pair.asset,
                pair.epoch,
                pair.first_index,
                &page,
            ),
        );
        head.last_page = page.clone();
        next.indexes
            .ordered_pages
            .insert(self.head.pairs, (page.clone(), pair.height));
        next.indexes
            .pages
            .insert((asset, pair.epoch, pair.first_index / 2), page);
        next.indexes.pairs = head.pairs;
        head.assets.insert(pair.asset.clone(), state);
        next.pending.push_back(Arc::new(pair));
        Ok(next)
    }
}
