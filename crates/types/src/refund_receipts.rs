//! Derived, persistent projections of the authenticated receipt collection.
//! The wire/checkpoint representation remains exactly the historical LedgerVec.
//! Never deserialize secondary keys or roots supplied by a peer.
use crate::{
    hash48, pftl_uniswap_consensus_receipt_computed_hash as computed_hash,
    pftl_uniswap_consensus_receipt_root_from_hashes as root_from_hashes, LedgerState, LedgerVec,
    PftlUniswapConsensusExportPacket as Packet, PftlUniswapConsensusReceipt as Receipt,
    PftlUniswapConsensusRouteState as Route, MAX_PFTL_UNISWAP_RECEIPTS,
};
use postfiat_crypto_provider::hex_to_bytes;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

type Key = [u8; 48];

fn digest(s: &str) -> Option<Key> {
    hex_to_bytes(s).ok()?.try_into().ok()
}

fn route_key(route: &str, packet: Option<Key>) -> Key {
    let mut preimage = (route.len() as u32).to_be_bytes().to_vec();
    preimage.extend_from_slice(route.as_bytes());
    if let Some(packet) = packet {
        preimage.extend_from_slice(&packet);
        hash48(b"postfiat.refund.debit.v1", &preimage)
    } else {
        hash48(b"postfiat.refund.lineage.v1", &preimage)
    }
}

// Path-copying compressed radix tree. Branch bit positions strictly increase,
// so every lookup takes at most 384 decisions, including adversarial keys.
#[derive(Debug, Clone)]
enum Node<T> {
    Leaf(Key, T),
    Branch(usize, [Arc<Node<T>>; 2]),
}

fn side(key: &Key, bit: usize) -> usize {
    usize::from((key[bit / 8] >> (7 - bit % 8)) & 1)
}

#[derive(Debug, Clone)]
struct Radix<T>(Option<Arc<Node<T>>>);

impl<T> Default for Radix<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Clone> Radix<T> {
    fn leaf(&self, key: &Key) -> Option<(&Key, &T)> {
        self.walk(key, |_| {})
    }

    fn walk(&self, key: &Key, mut visit: impl FnMut(usize)) -> Option<(&Key, &T)> {
        let mut node = self.0.as_deref()?;
        loop {
            match node {
                Node::Leaf(k, value) => return Some((k, value)),
                Node::Branch(bit, children) => {
                    visit(*bit);
                    node = &children[side(key, *bit)];
                }
            }
        }
    }

    fn get(&self, key: &Key) -> Option<&T> {
        self.leaf(key).filter(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn insert(&mut self, key: Key, value: T) -> Result<(), String> {
        let new = Arc::new(Node::Leaf(key, value));
        let Some((other, _)) = self.leaf(&key) else {
            self.0 = Some(new);
            return Ok(());
        };
        let bit = key
            .iter()
            .zip(other)
            .enumerate()
            .find_map(|(i, (a, b))| (a != b).then(|| i * 8 + (a ^ b).leading_zeros() as usize))
            .ok_or("duplicate or ambiguous PFTL receipt key")?;
        let mut at = self.0.as_mut().expect("nonempty radix");
        while matches!(at.as_ref(), Node::Branch(b, _) if *b < bit) {
            let Node::Branch(b, children) = Arc::make_mut(at) else {
                unreachable!()
            };
            at = &mut children[side(&key, *b)];
        }
        let mut pair = [new, at.clone()];
        if side(&key, bit) == 1 {
            pair.swap(0, 1);
        }
        *at = Arc::new(Node::Branch(bit, pair));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pins {
    controller: String,
    wrapped: String,
    primary: bool,
    finality: u64,
    hashes: Option<([u8; 32], [u8; 32])>,
}

impl From<&Route> for Pins {
    fn from(route: &Route) -> Self {
        Self {
            controller: route.handoff_controller.clone(),
            wrapped: route.wrapped_navcoin_token.clone(),
            primary: route.v2.is_some(),
            finality: route.return_finality_blocks,
            hashes: route
                .ethereum_verification_policy
                .as_ref()
                .map(|p| (p.handoff_controller_code_hash, p.wrapped_navcoin_code_hash)),
        }
    }
}

#[derive(Debug, Clone)]
struct Init {
    slot: usize,
    pins: Pins,
}

#[derive(Debug, Clone, Default)]
struct Index {
    route_ids: imbl::OrdSet<String>,
    count: usize,
    reordered: bool,
    restore_error: Option<String>,
    membership: Radix<()>,
    inits: Radix<Init>,
    debits: Radix<usize>,
    roots: imbl::OrdMap<u64, Key>,
    height: u64,
    // A memo of the immutable prefix, never a coverage flag. A trial clone
    // inherits the cached value but cannot populate its parent's cell.
    tip: OnceLock<Result<Key, String>>,
}

impl Index {
    fn record(&mut self, r: &Receipt, slot: usize, pins: Option<Pins>) -> Result<(), String> {
        r.validate()?;
        if r.receipt_hash != computed_hash(r) {
            return Err("noncanonical PFTL receipt".into());
        }
        self.membership
            .insert(digest(&r.receipt_hash).ok_or("bad receipt hash")?, ())?;
        match r.transition.as_str() {
            "route_init" => {
                if r.packet_hash.is_some()
                    || r.burn_event_hash.is_some()
                    || r.amount_atoms.is_some()
                    || r.wallet.is_none()
                {
                    return Err("invalid PFTL initialization receipt".into());
                }
                self.inits.insert(
                    route_key(&r.route_id, None),
                    Init {
                        slot,
                        pins: pins.ok_or("missing route pins")?,
                    },
                )?;
            }
            "export_debit" => {
                let packet = r
                    .packet_hash
                    .as_deref()
                    .and_then(digest)
                    .ok_or("missing debit packet")?;
                if r.burn_event_hash.is_some() || r.wallet.is_none() || r.amount_atoms.is_none() {
                    return Err("invalid PFTL export debit receipt".into());
                }
                self.debits
                    .insert(route_key(&r.route_id, Some(packet)), slot)?;
            }
            _ => {}
        }
        self.route_ids.insert(r.route_id.clone());
        self.count += 1;
        // Historical standalone callers could submit heights out of order.
        // Their header still covers all rows, but a prefix needs sorted restore.
        self.reordered |= r.block_height < self.height;
        self.height = self.height.max(r.block_height);
        Ok(())
    }
}

/// The ledger owns both the rows and their indexes, so staging, rollback and
/// checkpoint replacement cannot accidentally share writes across forks.
#[derive(Debug, Clone, Default)]
pub struct PftlReceiptHistory {
    pub(crate) rows: Rows,
    index: Index,
    #[cfg(not(feature = "keyed-ledger"))]
    contiguous: Arc<OnceLock<Vec<Receipt>>>,
}

// Avoid copying the full history during transaction staging in either build.
#[cfg(feature = "keyed-ledger")]
type Rows = LedgerVec<Receipt>;
#[cfg(not(feature = "keyed-ledger"))]
type Rows = imbl::Vector<Receipt>;

impl PartialEq for PftlReceiptHistory {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}
impl Eq for PftlReceiptHistory {}
impl<'a> IntoIterator for &'a PftlReceiptHistory {
    type Item = &'a Receipt;
    type IntoIter = <&'a Rows as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        (&self.rows).into_iter()
    }
}

#[cfg(feature = "keyed-ledger")]
impl std::ops::Deref for PftlReceiptHistory {
    type Target = Rows;
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}
#[cfg(feature = "keyed-ledger")]
impl std::ops::DerefMut for PftlReceiptHistory {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.index = Index::default();
        &mut self.rows
    }
}

#[cfg(not(feature = "keyed-ledger"))]
impl std::ops::Deref for PftlReceiptHistory {
    type Target = [Receipt];
    fn deref(&self) -> &Self::Target {
        self.contiguous
            .get_or_init(|| self.iter().cloned().collect())
    }
}
#[cfg(not(feature = "keyed-ledger"))]
impl std::ops::Index<usize> for PftlReceiptHistory {
    type Output = Receipt;
    fn index(&self, i: usize) -> &Receipt {
        &self.rows[i]
    }
}
#[cfg(not(feature = "keyed-ledger"))]
impl std::ops::IndexMut<usize> for PftlReceiptHistory {
    fn index_mut(&mut self, i: usize) -> &mut Receipt {
        self.index = Index::default();
        self.contiguous = Arc::default();
        &mut self.rows[i]
    }
}

impl Serialize for PftlReceiptHistory {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self)
    }
}
impl<'de> Deserialize<'de> for PftlReceiptHistory {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let rows = LedgerVec::<Receipt>::deserialize(d)?;
        #[cfg(not(feature = "keyed-ledger"))]
        let rows = rows.into();
        Ok(Self {
            rows,
            ..Default::default()
        })
    }
}

// Serde's remote derive keeps a single ledger schema and its historical field
// order. Bind the derived projection only after both collections have decoded.
impl Serialize for LedgerState {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        LedgerState::serialize(self, s)
    }
}
impl<'de> Deserialize<'de> for LedgerState {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut ledger = LedgerState::deserialize(d)?;
        ledger.restore_pftl_receipts();
        Ok(ledger)
    }
}

fn root(hashes: &[String]) -> Result<Key, String> {
    digest(&root_from_hashes(hashes)?).ok_or_else(|| "bad PFTL root".into())
}

impl PftlReceiptHistory {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn iter(&self) -> <&Rows as IntoIterator>::IntoIter {
        self.into_iter()
    }
    pub fn get(&self, i: usize) -> Option<&Receipt> {
        self.rows.get(i)
    }
    pub fn last(&self) -> Option<&Receipt> {
        self.rows.last()
    }

    #[cfg(not(feature = "keyed-ledger"))]
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    #[cfg(not(feature = "keyed-ledger"))]
    pub fn push(&mut self, receipt: Receipt) {
        self.contiguous = Arc::default();
        self.rows.push_back(receipt);
    }

    pub(crate) fn validate_routes(
        &self,
        routes: &std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        if !self.covered() || !self.index.route_ids.iter().all(|id| routes.contains(id)) {
            return Err("missing PFTL receipt index coverage or route".into());
        }
        Ok(())
    }

    // Keyed ledger restores in identity order, not necessarily height order.
    fn restore(&mut self, routes: &LedgerVec<Route>) -> Result<(), String> {
        if self.len() > MAX_PFTL_UNISWAP_RECEIPTS {
            return Err("too many PFTL receipts".into());
        }
        let mut index = Index::default();
        let by_id: std::collections::BTreeMap<_, _> = routes
            .iter()
            .map(|route| (route.route_id.as_str(), route))
            .collect();
        if by_id.len() != routes.len() {
            return Err("ambiguous PFTL route".into());
        }
        let mut order: Vec<_> = self.iter().enumerate().collect();
        order.sort_unstable_by_key(|(_, r)| r.block_height);
        // Identity-ordered restores can reorder writes in the same block.
        // The authenticated route must match one final state at the last
        // writing height. Do not adopt altered runtime pins on restart.
        let mut last = std::collections::BTreeMap::new();
        let mut hashes = Vec::with_capacity(order.len());
        for (slot, r) in order {
            if index.height != 0 && index.height != r.block_height {
                index.roots.insert(index.height, root(&hashes)?);
            }
            let route = *by_id
                .get(r.route_id.as_str())
                .ok_or("unknown receipt route")?;
            let (height, matched, expected) = last
                .entry(r.route_id.as_str())
                .or_insert_with(|| (0, false, crate::pftl_uniswap_route_state_hash(route)));
            if *height != r.block_height {
                *height = r.block_height;
                *matched = false;
            }
            *matched |= r.state_after_hash == *expected;
            index.record(
                r,
                slot,
                (r.transition == "route_init").then(|| Pins::from(route)),
            )?;
            hashes.push(r.receipt_hash.clone());
        }
        for (id, (_, matched, _)) in last {
            if !matched && index.inits.get(&route_key(id, None)).is_some() {
                return Err("PFTL route does not match its final receipt".into());
            }
        }
        if !hashes.is_empty() {
            index.tip = OnceLock::from(Ok(root(&hashes)?));
        }
        self.index = index;
        Ok(())
    }

    fn covered(&self) -> bool {
        self.index.restore_error.is_none() && self.index.count == self.len()
    }

    /// Block-end work, also for legacy-only blocks that omit the header field.
    pub(crate) fn block_root(&self) -> Result<Key, String> {
        if !self.covered() {
            return Err("restore PFTL receipt index coverage".into());
        }
        self.index
            .tip
            .get_or_init(|| {
                root(
                    &self
                        .iter()
                        .map(|r| r.receipt_hash.clone())
                        .collect::<Vec<_>>(),
                )
            })
            .clone()
    }

    /// Appending the first row of a block saves the previous prefix. A
    /// replay without an explicit block-end hook can seal it on demand.
    pub fn has_parent_coverage(&self, block: u64) -> bool {
        self.covered()
            && !self.index.reordered
            && !self.is_empty()
            && (self.index.height == block
                || (self.index.height < block && self.block_root().is_ok()))
    }

    pub fn root_at(&self, height: u64) -> Option<Key> {
        if !self.covered() || self.index.reordered || self.is_empty() {
            return None;
        }
        if height >= self.index.height {
            return self.block_root().ok();
        }
        self.index.roots.get_prev(&height).map(|(_, r)| *r)
    }

    pub fn lineage_height(&self, route: &Route) -> Option<u64> {
        if !self.covered() {
            return None;
        }
        let init = self.index.inits.get(&route_key(&route.route_id, None))?;
        let r = self.get(init.slot)?;
        if r.route_id != route.route_id || r.transition != "route_init" {
            return None;
        }
        (init.pins == Pins::from(route)).then_some(r.block_height)
    }

    pub fn debit_hash(&self, route: &str, packet: &Packet) -> Option<Key> {
        if !self.covered() {
            return None;
        }
        let key = route_key(route, Some(digest(&packet.packet_hash)?));
        let r = self.get(*self.index.debits.get(&key)?)?;
        if r.transition != "export_debit"
            || r.route_id != route
            || r.packet_hash.as_ref() != Some(&packet.packet_hash)
            || r.block_height != packet.source_height
            || r.wallet.as_ref() != Some(&packet.source_wallet)
            || r.amount_atoms != Some(packet.amount_atoms)
            || r.burn_event_hash.is_some()
            || r.redemption_settlement.is_some()
            || r.receipt_hash != computed_hash(r)
        {
            return None;
        }
        digest(&r.receipt_hash)
    }

    fn append(&mut self, receipt: Receipt, pins: Option<Pins>) -> Result<(), String> {
        if !self.covered() || self.len() >= MAX_PFTL_UNISWAP_RECEIPTS {
            return Err("invalid PFTL receipt coverage, height or collection limit".into());
        }
        let mut next = self.index.clone();
        if next.height != 0 && receipt.block_height > next.height {
            next.roots.insert(next.height, self.block_root()?);
        }
        next.tip = OnceLock::new();
        next.record(&receipt, self.len(), pins)?;
        #[cfg(feature = "keyed-ledger")]
        self.rows.push(receipt);
        #[cfg(not(feature = "keyed-ledger"))]
        self.push(receipt);
        self.index = next;
        Ok(())
    }
}

impl LedgerState {
    // Row codecs also transport unvalidated snapshots. Preserve their bytes
    // for diagnostics, but never expose a partially restored index to execution.
    pub(crate) fn restore_pftl_receipts(&mut self) {
        if let Err(error) = self
            .pftl_uniswap_receipts
            .restore(&self.pftl_uniswap_routes)
        {
            self.pftl_uniswap_receipts.index = Index {
                restore_error: Some(error),
                ..Default::default()
            };
        }
    }

    /// Offline bootstrap for authenticated imports. Ordinary execution never
    /// tries to repair missing evidence by scanning receipt history.
    pub fn rebuild_pftl_receipt_index(&mut self) -> Result<(), String> {
        self.restore_pftl_receipts();
        if let Some(err) = &self.pftl_uniswap_receipts.index.restore_error {
            return Err(err.clone());
        }
        if let Err(error) = self.check_pftl_receipt_history() {
            self.pftl_uniswap_receipts.index = Index {
                restore_error: Some(error.clone()),
                ..Default::default()
            };
            return Err(error);
        }
        Ok(())
    }

    fn check_pftl_receipt_history(&self) -> Result<(), String> {
        for route in &self.pftl_uniswap_routes {
            route.validate()?;
            self.pftl_uniswap_receipts
                .lineage_height(route)
                .ok_or("missing route initialization")?;
            for packet in route.export_packets.values() {
                self.pftl_uniswap_receipts
                    .debit_hash(&route.route_id, packet)
                    .ok_or("missing canonical export debit")?;
            }
        }
        for r in &self.pftl_uniswap_receipts {
            let route = self
                .pftl_uniswap_route(&r.route_id)
                .ok_or("unknown receipt route")?;
            let creation = self
                .pftl_uniswap_receipts
                .lineage_height(route)
                .ok_or("missing receipt lineage")?;
            if r.block_height < creation {
                return Err("receipt predates route".into());
            }
            if r.transition == "export_debit" {
                let packet = r
                    .packet_hash
                    .as_ref()
                    .and_then(|h| route.export_packets.get(h))
                    .ok_or("unknown receipt packet")?;
                self.pftl_uniswap_receipts
                    .debit_hash(&r.route_id, packet)
                    .ok_or("bad export debit")?;
            }
        }
        Ok(())
    }

    pub fn append_pftl_receipt(&mut self, receipt: Receipt) -> Result<(), String> {
        let pins = if receipt.transition == "route_init" {
            Some(Pins::from(
                self.pftl_uniswap_route(&receipt.route_id)
                    .ok_or("unknown route")?,
            ))
        } else {
            None
        };
        self.pftl_uniswap_receipts.append(receipt, pins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c16_receipt_lookups_are_bounded_at_capacity() {
        let mut tree = Radix::default();
        let mut heights = imbl::OrdMap::new();
        for n in 1..=MAX_PFTL_UNISWAP_RECEIPTS {
            let mut key = [0; 48];
            key[..8].copy_from_slice(&(n as u64).reverse_bits().to_be_bytes());
            tree.insert(key, n).unwrap();
            heights.insert(n as u64 * 2, key);
            if [1, 65_536, 131_072].contains(&n) {
                let mut decisions = 0;
                let mut prev = None;
                assert_eq!(
                    tree.walk(&key, |bit| {
                        assert!(prev.is_none_or(|p| bit > p));
                        prev = Some(bit);
                        decisions += 1;
                    }),
                    Some((&key, &n))
                );
                assert!(3 * decisions + 2 * 64 <= 1_280);
                assert!(tree.insert(key, n).is_err());
                assert_eq!(heights.get_prev(&(n as u64 * 2 + 1)).unwrap().1, &key);
            }
        }
        let snapshot = tree.clone();
        tree.insert([0; 48], 0).unwrap();
        assert_eq!(snapshot.get(&[0; 48]), None);
        assert_eq!(tree.get(&[0; 48]), Some(&0));
    }
}
