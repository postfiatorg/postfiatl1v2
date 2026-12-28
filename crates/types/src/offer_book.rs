//! The only persisted data is the original sequence of offers. Each speculative
//! ledger shares persistent index trees, never a mutable cache with its parent.
use crate::{LedgerVec, Offer};
use imbl::{OrdMap, OrdSet};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::BTreeSet,
    ops::{Deref, Index, IndexMut},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug)]
struct Priority {
    gets: u64,
    pays: u64,
    height: u64,
    sequence: u64,
    id: String,
    slot: usize,
    expiry: u64,
}

impl Ord for Priority {
    fn cmp(&self, other: &Self) -> Ordering {
        (u128::from(self.pays) * u128::from(other.gets))
            .cmp(&(u128::from(other.pays) * u128::from(self.gets)))
            .then_with(|| self.height.cmp(&other.height))
            .then_with(|| self.sequence.cmp(&other.sequence))
            .then_with(|| self.id.cmp(&other.id))
            .then_with(|| self.slot.cmp(&other.slot))
    }
}
impl PartialOrd for Priority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Priority {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Priority {}

#[derive(Clone, Debug, Default)]
struct Indexes {
    books: OrdMap<(String, String), OrdSet<Priority>>,
    owners: OrdMap<String, OrdSet<usize>>,
    // Closed offers are still addressable. Preserve first-match semantics
    // even on an invalid snapshot containing duplicate IDs.
    ids: OrdSet<(String, usize)>,
}

fn update<K: Ord + Clone, V: Ord + Clone>(
    map: &mut OrdMap<K, OrdSet<V>>,
    key: K,
    value: V,
    insert: bool,
) {
    if insert {
        map.entry(key).or_default().insert(value);
    } else if let Some(set) = map.get_mut(&key) {
        set.remove(&value);
        if set.is_empty() {
            map.remove(&key);
        }
    }
}

impl Indexes {
    fn edit(&mut self, slot: usize, row: &Offer, insert: bool) {
        let id = (row.offer_id.clone(), slot);
        if insert {
            self.ids.insert(id);
        } else {
            self.ids.remove(&id);
        }
        if !row.is_open() {
            return;
        }
        update(&mut self.owners, row.owner.clone(), slot, insert);
        // A zero denominator has no price. Ledger validation rejects it.
        if row.taker_gets_amount_remaining == 0 {
            return;
        }
        update(
            &mut self.books,
            (
                row.taker_gets_asset_id.clone(),
                row.taker_pays_asset_id.clone(),
            ),
            Priority {
                gets: row.taker_gets_amount_remaining,
                pays: row.taker_pays_amount_remaining,
                height: row.created_height,
                sequence: row.owner_sequence,
                id: row.offer_id.clone(),
                slot,
                expiry: row.expiration_height,
            },
            insert,
        );
    }
}

#[derive(Debug)]
struct Validated {
    chain: String,
    assets: BTreeSet<String>,
}

impl Validated {
    fn matches(&self, chain: &str, assets: &BTreeSet<String>) -> bool {
        self.chain == chain && self.assets == *assets
    }
}

/// Append-only ledger slots. Mutable point borrows remove their old keys
/// immediately. The first subsequent read publishes only those slots' new keys.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub struct OfferRows {
    rows: LedgerVec<Offer>,
    #[serde(skip)]
    base: Indexes,
    #[serde(skip)]
    dirty: OrdSet<usize>,
    #[serde(skip)]
    refreshed: OnceLock<Indexes>,
    #[serde(skip)]
    validated: OnceLock<Arc<Validated>>,
    #[serde(skip)]
    parent: Option<(Arc<Validated>, OrdSet<usize>)>,
}

impl<'de> Deserialize<'de> for OfferRows {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<Offer>::deserialize(deserializer).map(Self::from)
    }
}

impl From<Vec<Offer>> for OfferRows {
    fn from(rows: Vec<Offer>) -> Self {
        let mut base = Indexes::default();
        for (slot, row) in rows.iter().enumerate() {
            base.edit(slot, row, true);
        }
        Self {
            rows: crate::ledger_vec(rows),
            base,
            ..Self::default()
        }
    }
}

impl PartialEq for OfferRows {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}
impl Eq for OfferRows {}
impl Deref for OfferRows {
    type Target = LedgerVec<Offer>;
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}
impl<'a> IntoIterator for &'a OfferRows {
    type Item = &'a Offer;
    type IntoIter = <&'a LedgerVec<Offer> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}
impl Index<usize> for OfferRows {
    type Output = Offer;
    fn index(&self, slot: usize) -> &Offer {
        &self.rows[slot]
    }
}
impl IndexMut<usize> for OfferRows {
    fn index_mut(&mut self, slot: usize) -> &mut Offer {
        self.get_mut(slot).expect("offer index out of bounds")
    }
}

impl OfferRows {
    fn indexes(&self) -> &Indexes {
        if self.dirty.is_empty() {
            return &self.base;
        }
        self.refreshed.get_or_init(|| {
            let mut next = self.base.clone();
            for &slot in &self.dirty {
                next.edit(slot, &self.rows[slot], true);
            }
            next
        })
    }

    fn before_edit(&mut self, slot: usize) {
        if let Some(context) = self.validated.take() {
            self.parent = Some((context, OrdSet::new()));
        }
        if let Some((_, edits)) = &mut self.parent {
            edits.insert(slot);
        }
        if let Some(next) = self.refreshed.take() {
            self.base = next;
            self.dirty.clear();
        }
    }

    pub fn push(&mut self, row: Offer) {
        self.before_edit(self.rows.len());
        self.base.edit(self.rows.len(), &row, true);
        self.rows.push(row);
    }

    pub fn get_mut(&mut self, slot: usize) -> Option<&mut Offer> {
        self.rows.get(slot)?;
        self.before_edit(slot);
        let row = self.rows.get_mut(slot)?;
        if self.dirty.insert(slot).is_none() {
            self.base.edit(slot, row, false);
        }
        Some(row)
    }

    // Validation depends only on row contents, ID uniqueness, chain and
    // referenced assets. Never trust an on-disk cache. On any failed fast
    // check, repeat the canonical walk to preserve the first error exactly.
    pub(crate) fn validate(&self, chain: &str, assets: BTreeSet<String>) -> Result<(), String> {
        if self
            .validated
            .get()
            .is_some_and(|v| v.matches(chain, &assets))
        {
            return Ok(());
        }
        let references_exist = |row: &Offer| {
            [&row.taker_gets_asset_id, &row.taker_pays_asset_id]
                .into_iter()
                .all(|id| id == "PFT" || assets.contains(id))
        };
        if let Some((context, edits)) = &self.parent {
            if context.matches(chain, &assets)
                && edits.iter().all(|&slot| {
                    let row = &self.rows[slot];
                    row.validate_for_chain(chain).is_ok()
                        && references_exist(row)
                        && self
                            .indexes()
                            .ids
                            .range((row.offer_id.clone(), 0)..)
                            .nth(1)
                            .is_none_or(|(id, _)| id != &row.offer_id)
                })
            {
                self.validated.get_or_init(|| context.clone());
                return Ok(());
            }
        }
        let mut ids = BTreeSet::new();
        for offer in self {
            offer.validate_for_chain(chain)?;
            if !ids.insert(&offer.offer_id) {
                return Err(format!("duplicate offer id `{}`", offer.offer_id));
            }
            for asset_id in [&offer.taker_gets_asset_id, &offer.taker_pays_asset_id] {
                if asset_id != "PFT" && !assets.contains(asset_id) {
                    return Err(format!(
                        "offer `{}` references missing asset `{asset_id}`",
                        offer.offer_id
                    ));
                }
            }
        }
        self.validated.get_or_init(|| {
            Arc::new(Validated {
                chain: chain.into(),
                assets,
            })
        });
        Ok(())
    }

    pub(crate) fn position_by_id(&self, id: &str) -> Option<usize> {
        let (found, slot) = self.indexes().ids.range((id.to_owned(), 0)..).next()?;
        (found == id).then_some(*slot)
    }

    pub fn open_by_owner(&self, owner: &str) -> impl Iterator<Item = &Offer> {
        self.indexes()
            .owners
            .get(owner)
            .into_iter()
            .flatten()
            .map(|&slot| &self.rows[slot])
    }

    /// A zero height gives the raw open book. Expiry is a height predicate,
    /// not a state transition. Never evict a row based on a speculative height.
    pub fn book(&self, gets: &str, pays: &str, height: u64) -> impl Iterator<Item = usize> + '_ {
        self.indexes()
            .books
            .get(&(gets.to_owned(), pays.to_owned()))
            .into_iter()
            .flatten()
            .filter(move |key| key.expiry == 0 || key.expiry > height)
            .map(|key| key.slot)
    }

    #[cfg(feature = "keyed-ledger")]
    pub(crate) fn arm_field(&mut self, epoch: &std::sync::Arc<()>, tag: u8) {
        self.rows.arm(epoch, tag);
    }

    #[cfg(feature = "keyed-ledger")]
    pub(crate) fn restore(&mut self, suffix: &[u8], value: &[u8]) -> std::io::Result<()> {
        let row: Offer = crate::keyed_ledger::read(value)?;
        if row.offer_id.as_bytes() != suffix {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "wrong record identity",
            ));
        }
        self.push(row);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LedgerState, OFFER_STATE_CANCELED, OFFER_STATE_FILLED, OFFER_STATE_UNFUNDED};

    fn ask(sequence: u64, gets: u64, pays: u64) -> Offer {
        Offer::new(
            "test",
            "maker",
            sequence,
            "a".repeat(96),
            gets,
            "PFT",
            pays,
            2,
            0,
        )
        .unwrap()
    }

    #[test]
    fn offer_book_only_indexes_open_directional_slots_among_2048_terminal_rows() {
        let mut rows = OfferRows::default();
        for i in 1..=2048 {
            let mut row = ask(i, 1, 1);
            row.state = [
                OFFER_STATE_CANCELED,
                OFFER_STATE_FILLED,
                OFFER_STATE_UNFUNDED,
            ][i as usize % 3]
                .into();
            row.taker_gets_amount_remaining = 0;
            row.taker_pays_amount_remaining = 0;
            row.reserve_paid = 0;
            rows.push(row);
        }
        let asset = "a".repeat(96);
        assert!(rows.indexes().books.is_empty());
        rows.push(ask(2050, u64::MAX - 1, u64::MAX - 2));
        rows.push(ask(2051, u64::MAX, u64::MAX - 1));
        rows.push(ask(2052, 3, 2));
        let mut earlier = ask(2054, 6, 4);
        earlier.created_height = 1;
        rows.push(earlier);
        rows.push(ask(2053, 9, 6));
        let mut expiring = ask(2055, 10, 1);
        expiring.expiration_height = 5;
        rows.push(expiring);
        rows.push(Offer::new("test", "maker", 2056, "PFT", 10, &asset, 1, 1, 0).unwrap());
        // Count the actual backing keys, not just the post-filter result.
        assert_eq!(
            rows.indexes().books[&(asset.clone(), "PFT".into())].len(),
            6
        );
        assert_eq!(
            rows.book(&asset, "PFT", 5).collect::<Vec<_>>(),
            [2051, 2050, 2052, 2048, 2049]
        );
        assert_eq!(rows.book(&asset, "PFT", 4).next(), Some(2053));
        assert_eq!(rows.book("PFT", &asset, 4).collect::<Vec<_>>(), [2054]);
        assert_eq!(rows.open_by_owner("maker").count(), 7);
        assert_eq!(rows.position_by_id(&rows[42].offer_id), Some(42));
    }

    #[test]
    fn offer_book_matches_historical_sort_before_and_after_edits() {
        let asset = "a".repeat(96);
        let mut rows = OfferRows::default();
        for i in (0..600).rev() {
            let mut row = Offer::new(
                "test",
                format!("maker-{i}"),
                1 + i % 3,
                &asset,
                1 + i % 7,
                "PFT",
                1 + i % 5,
                1 + i % 2,
                0,
            )
            .unwrap();
            if i % 11 == 0 {
                row.expiration_height = 5;
            }
            rows.push(row);
        }
        for round in 0..3 {
            let mut expected: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, o)| {
                    o.is_open() && (o.expiration_height == 0 || o.expiration_height > 5)
                })
                .collect();
            expected.sort_unstable_by(|(i, a), (j, b)| {
                let left = u128::from(a.taker_pays_amount_remaining)
                    * u128::from(b.taker_gets_amount_remaining);
                let right = u128::from(b.taker_pays_amount_remaining)
                    * u128::from(a.taker_gets_amount_remaining);
                (left, a.created_height, a.owner_sequence, &a.offer_id, i).cmp(&(
                    right,
                    b.created_height,
                    b.owner_sequence,
                    &b.offer_id,
                    j,
                ))
            });
            assert!(rows
                .book(&asset, "PFT", 5)
                .eq(expected.into_iter().map(|(i, _)| i)));
            for slot in (round..rows.len()).step_by(5) {
                rows[slot].state = OFFER_STATE_CANCELED.into();
            }
        }
    }

    #[test]
    fn offer_book_point_edits_and_reloads_preserve_canonical_rows_and_forks() {
        let original = vec![ask(1, 8, 4), ask(2, 10, 8)];
        let bytes = serde_json::to_vec(&original).unwrap();
        let rows: OfferRows = serde_json::from_slice(&bytes).unwrap();
        let asset = &original[0].taker_gets_asset_id;
        let order = |rows: &OfferRows| rows.book(asset, "PFT", 3).collect::<Vec<_>>();
        let mut child = rows.clone();
        child[0].taker_gets_amount_remaining = 4;
        child[0].taker_pays_amount_remaining = 4;
        assert_eq!(order(&child), [1, 0]);
        child[1].state = OFFER_STATE_CANCELED.into();
        let mut fork = child.clone();
        assert_eq!(order(&fork), [0]);
        fork[0].state = OFFER_STATE_FILLED.into();
        fork[0].taker_gets_amount_remaining = 0;
        fork[0].taker_pays_amount_remaining = 0;
        assert!(order(&fork).is_empty());
        assert_eq!(order(&child), [0]);
        assert_eq!(order(&rows), [0, 1]);
        assert_eq!(serde_json::to_vec(&rows).unwrap(), bytes);
        let mut ledger = LedgerState::empty();
        ledger.offers = child;
        let encoded = serde_json::to_vec(&ledger).unwrap();
        let restored: LedgerState = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(restored, ledger);
        assert_eq!(order(&restored.offers), [0]);
        assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
    }

    #[test]
    fn offer_validation_rechecks_edits_ids_and_context_after_a_valid_parent() {
        let mut rows: OfferRows = vec![ask(1, 10, 2), ask(2, 10, 4)].into();
        let assets = BTreeSet::from(["a".repeat(96)]);
        rows.validate("test", assets.clone()).unwrap();
        let mut duplicate = rows.clone();
        duplicate.push(rows[0].clone());
        assert!(duplicate
            .validate("test", assets.clone())
            .unwrap_err()
            .contains("duplicate"));
        rows[0].taker_gets_amount_remaining = 5;
        rows.validate("test", assets.clone()).unwrap();
        assert!(rows.validate("wrong", assets.clone()).is_err());
        assert!(rows.validate("test", BTreeSet::new()).is_err());
        let valid = rows.clone();
        rows[1].reserve_paid = 0;
        assert!(rows.validate("test", assets.clone()).is_err());
        valid.validate("test", assets).unwrap();
    }

    #[cfg(feature = "keyed-ledger")]
    #[test]
    fn offer_book_keyed_delta_and_restore_use_only_canonical_records() {
        use crate::keyed_ledger::{entries, Mirror};
        let mut ledger = LedgerState::empty();
        ledger.offers.push(ask(1, 4, 2));
        ledger.offers.push(ask(2, 8, 2));
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        ledger.offers[1].state = OFFER_STATE_CANCELED.into();
        assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 1);
        assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
        let (decoded, _) = Mirror::from_rows(mirror.rows().clone()).unwrap();
        let ids = decoded
            .offers
            .book(&"a".repeat(96), "PFT", 3)
            .map(|i| decoded.offers[i].owner_sequence)
            .collect::<Vec<_>>();
        assert_eq!(ids, [1]);
    }
}
