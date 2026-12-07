//! A write journal travels with each speculative copy. Shared borrows expose the
//! original collection. Clones share each collection until its first mutable
//! borrow. Every mutable borrow goes through a recording operation.
use super::LedgerRecord;
use imbl::{OrdSet, Vector};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    ops::{Deref, Index, IndexMut},
    sync::{Arc, OnceLock},
};

/// A weak reference pins only the allocation identity. Arc::make_mut
/// dissociates weak observers even on an otherwise uniquely owned tree.
#[derive(Clone)]
pub struct CollectionVersion(std::sync::Weak<dyn Send + Sync>);
impl PartialEq for CollectionVersion {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}
impl Eq for CollectionVersion {}
impl CollectionVersion {
    fn of<T: Send + Sync + 'static>(value: &Arc<T>) -> Self {
        let erased: Arc<dyn Send + Sync> = value.clone();
        Self(Arc::downgrade(&erased))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tracked<C, K: Ord + Clone> {
    inner: Arc<C>,
    #[serde(skip)]
    journal: Option<Journal<K>>,
}

#[derive(Clone)]
struct Journal<K: Ord + Clone> {
    epoch: Arc<()>,
    field: u8,
    keys: OrdSet<K>,
    old_keys: OrdSet<Vec<u8>>,
    invalid: bool,
    removed_native: Option<u128>,
    base_version: Option<CollectionVersion>,
}

impl<C: Send + Sync + 'static, K: Ord + Clone> Tracked<C, K> {
    pub fn version(&self) -> CollectionVersion {
        CollectionVersion::of(&self.inner)
    }
}
impl<C, K: Ord + Clone> Tracked<C, K> {
    pub(super) fn arm(&mut self, epoch: &Arc<()>, field: u8) {
        self.journal = Some(Journal {
            epoch: epoch.clone(),
            field,
            keys: OrdSet::new(),
            old_keys: OrdSet::new(),
            invalid: false,
            removed_native: Some(0),
            base_version: None,
        });
    }
    pub(super) fn touched(&self, epoch: &Arc<()>, field: u8) -> Option<&OrdSet<K>> {
        self.journal
            .as_ref()
            .filter(|j| j.field == field && Arc::ptr_eq(&j.epoch, epoch))
            .map(|j| &j.keys)
    }
    fn mark(&mut self, k: K) {
        if let Some(j) = &mut self.journal {
            j.keys.insert(k);
        }
    }
}
impl<C, K: Ord + Clone> From<C> for Tracked<C, K> {
    fn from(inner: C) -> Self {
        Self {
            inner: Arc::new(inner),
            journal: None,
        }
    }
}
impl<C: Default, K: Ord + Clone> Default for Tracked<C, K> {
    fn default() -> Self {
        C::default().into()
    }
}
impl<C: PartialEq, K: Ord + Clone> PartialEq for Tracked<C, K> {
    fn eq(&self, rhs: &Self) -> bool {
        self.inner == rhs.inner
    }
}
impl<C: Eq, K: Ord + Clone> Eq for Tracked<C, K> {}
impl<C: fmt::Debug, K: Ord + Clone> fmt::Debug for Tracked<C, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}
impl<C, K: Ord + Clone> Deref for Tracked<C, K> {
    type Target = C;
    fn deref(&self) -> &C {
        &self.inner
    }
}
impl<C: IntoIterator + Clone, K: Ord + Clone> IntoIterator for Tracked<C, K> {
    type Item = C::Item;
    type IntoIter = C::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.inner).into_iter()
    }
}
impl<'a, C, K: Ord + Clone> IntoIterator for &'a Tracked<C, K>
where
    &'a C: IntoIterator,
{
    type Item = <&'a C as IntoIterator>::Item;
    type IntoIter = <&'a C as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.as_ref().into_iter()
    }
}

/// The ordered row sequence is a persistent RRB tree. Slice-only legacy
/// encoders can request a contiguous snapshot. Point access never builds it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
pub struct LedgerVec<T: Clone> {
    inner: Arc<Vector<T>>,
    #[serde(skip)]
    contiguous: Arc<OnceLock<Vec<T>>>,
    #[serde(skip)]
    journal: Option<Journal<usize>>,
    #[serde(skip)]
    index: Option<Arc<IdentityIndex>>,
    #[serde(skip)]
    parent_native: Option<u128>,
}

#[derive(Clone)]
struct IdentityIndex {
    // Labels are strictly increasing, even after a middle deletion. This
    // keeps untouched identity mappings valid when positional ranks change.
    labels: Vector<u64>,
    by_key: imbl::HashMap<Vec<u8>, u64>,
    terms: imbl::HashMap<u64, Vec<Vec<u8>>>,
    groups: imbl::HashMap<Vec<u8>, OrdSet<u64>>,
}

impl IdentityIndex {
    fn add_row<T: LedgerRecord>(&mut self, row: &T, label: u64) {
        if let Ok(id) = row.identity() {
            self.by_key.insert(id, label);
        }
        let terms = row.index_terms();
        if !terms.is_empty() {
            for term in &terms {
                self.groups.entry(term.clone()).or_default().insert(label);
            }
            self.terms.insert(label, terms);
        }
    }
    fn remove_row(&mut self, id: &[u8]) {
        let Some(label) = self.by_key.remove(id) else {
            return;
        };
        if let Some(terms) = self.terms.remove(&label) {
            for term in terms {
                if let Some(group) = self.groups.get_mut(&term) {
                    group.remove(&label);
                    if group.is_empty() {
                        self.groups.remove(&term);
                    }
                }
            }
        }
    }
    fn position(&self, label: &u64) -> Option<usize> {
        let slot = usize::try_from(*label).ok()?;
        if self.labels.get(slot) == Some(label) {
            Some(slot)
        } else {
            self.labels.binary_search(label).ok()
        }
    }
}

impl<T: Clone> Default for LedgerVec<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}
impl<T: Clone> From<Vec<T>> for LedgerVec<T> {
    fn from(rows: Vec<T>) -> Self {
        Self {
            inner: Arc::new(rows.into_iter().collect()),
            contiguous: Default::default(),
            journal: None,
            index: None,
            parent_native: None,
        }
    }
}
impl<T: Clone + PartialEq> PartialEq for LedgerVec<T> {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}
impl<T: Clone + Eq> Eq for LedgerVec<T> {}
impl<T: Clone + fmt::Debug> fmt::Debug for LedgerVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}
impl<T: Clone> LedgerVec<T> {
    pub fn len(&self) -> usize {
        self.inner.len()
    }
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
    pub fn get(&self, i: usize) -> Option<&T> {
        self.inner.get(i)
    }
    pub fn iter(&self) -> imbl::vector::Iter<'_, T, imbl::shared_ptr::DefaultSharedPtr> {
        self.inner.iter()
    }
    pub fn first(&self) -> Option<&T> {
        self.inner.front()
    }
    pub fn last(&self) -> Option<&T> {
        self.inner.back()
    }
    pub fn to_vec(&self) -> Vec<T> {
        self.iter().cloned().collect()
    }
    pub fn as_slice(&self) -> &[T] {
        self.contiguous.get_or_init(|| self.to_vec())
    }
    fn invalidate_slice(&mut self) {
        if self.contiguous.get().is_some() || Arc::strong_count(&self.contiguous) > 1 {
            self.contiguous = Default::default();
        }
    }
    fn mark(&mut self, slot: usize) {
        if let Some(j) = &mut self.journal {
            j.keys.insert(slot);
        }
    }
    pub(super) fn touched(&self, epoch: &Arc<()>, tag: u8) -> Option<&OrdSet<usize>> {
        self.journal
            .as_ref()
            .filter(|j| j.field == tag && Arc::ptr_eq(&j.epoch, epoch))
            .map(|j| &j.keys)
    }
}
impl<T: Clone> Deref for LedgerVec<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T: Clone> IntoIterator for LedgerVec<T> {
    type Item = T;
    type IntoIter = <Vector<T> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.inner).into_iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a LedgerVec<T> {
    type Item = &'a T;
    type IntoIter = <&'a Vector<T> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.iter()
    }
}
pub type LedgerMap<T> = Tracked<imbl::OrdMap<String, T>, String>;
pub type LedgerOption<T> = Tracked<Option<T>, ()>;

impl<T: Clone> LedgerOption<T> {
    pub fn as_mut(&mut self) -> Option<&mut T> {
        self.mark(());
        Arc::make_mut(&mut self.inner).as_mut()
    }
    pub fn unwrap(self) -> T {
        Arc::unwrap_or_clone(self.inner).unwrap()
    }
}
impl<T: Clone> Index<usize> for LedgerVec<T> {
    type Output = T;
    fn index(&self, index: usize) -> &T {
        &self.inner[index]
    }
}
impl<T: LedgerRecord> IndexMut<usize> for LedgerVec<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        self.touch(index);
        &mut Arc::make_mut(&mut self.inner)[index]
    }
}
impl Journal<usize> {
    fn touch<T: LedgerRecord>(&mut self, i: usize, row: &T) {
        if !self.keys.contains(&i) {
            self.removed_native = self
                .removed_native
                .and_then(|sum| sum.checked_add(row.native_atoms()?));
            match row.keys(self.field) {
                Ok(keys) => self.old_keys.extend(keys),
                Err(_) => self.invalid = true,
            }
            self.keys.insert(i);
        }
    }
}

impl<T: LedgerRecord> LedgerVec<T> {
    pub fn version(&self) -> CollectionVersion {
        CollectionVersion::of(&self.inner)
    }

    /// Only used for predicates on individual rows. Deletions leave no row
    /// to check. Fail closed to the full iterator for an unrelated version.
    pub fn edits_since(&self, version: &CollectionVersion) -> Option<impl Iterator<Item = &T>> {
        let j = self.journal.as_ref()?;
        if j.base_version.as_ref() != Some(version) || j.invalid {
            return None;
        }
        Some(j.keys.iter().map(|&slot| &self.inner[slot]))
    }

    pub(super) fn arm(&mut self, epoch: &Arc<()>, tag: u8) {
        self.parent_native = self.native_total().or_else(|| {
            self.iter()
                .try_fold(0u128, |sum, row| sum.checked_add(row.native_atoms()?))
        });
        if let (Some(index), Some(j)) = (&mut self.index, &self.journal) {
            let index = Arc::make_mut(index);
            for key in &j.old_keys {
                if key[0] == tag {
                    index.remove_row(&key[1..]);
                }
            }
            for &slot in &j.keys {
                index.add_row(&self.inner[slot], index.labels[slot]);
            }
        } else {
            let mut index = IdentityIndex {
                labels: (0..self.len() as u64).collect(),
                by_key: Default::default(),
                groups: Default::default(),
                terms: Default::default(),
            };
            for (slot, row) in self.inner.iter().enumerate() {
                index.add_row(row, slot as u64);
            }
            self.index = Some(Arc::new(index));
        }
        self.journal = Some(Journal {
            epoch: epoch.clone(),
            field: tag,
            keys: OrdSet::new(),
            old_keys: OrdSet::new(),
            invalid: false,
            removed_native: Some(0),
            base_version: Some(self.version()),
        });
    }

    /// None requests the independent scan for a detached or malformed candidate.
    /// The certified parent has unique row identities. Check edits against
    /// both that index and each other before using its cached custody total.
    pub fn native_total(&self) -> Option<u128> {
        if self.is_empty() {
            return Some(0);
        }
        let j = self.journal.as_ref()?;
        if !self.indexed_identities_unique()? {
            return None;
        }
        j.keys.iter().try_fold(
            self.parent_native?.checked_sub(j.removed_native?)?,
            |total, &slot| total.checked_add(self.inner[slot].native_atoms()?),
        )
    }

    /// An armed base was checked by entries/decode. Test candidate identities
    /// against that base and against the other rows changed by this block.
    pub fn indexed_identities_unique(&self) -> Option<bool> {
        let index = self.index.as_ref()?;
        let j = self.journal.as_ref()?;
        let mut seen = std::collections::BTreeSet::new();
        for &slot in &j.keys {
            let key = self.inner[slot].identity().ok()?;
            if index.by_key.contains_key(&key) && !j.old_keys.contains(&super::key(j.field, &key))
                || !seen.insert(key)
            {
                return Some(false);
            }
        }
        Some(true)
    }

    fn matching_labels(&self, term: &[u8]) -> Option<OrdSet<u64>> {
        let index = self.index.as_ref()?;
        let j = self.journal.as_ref()?;
        let mut matches = index.groups.get(term).cloned().unwrap_or_default();
        for key in &j.old_keys {
            if key[0] == j.field {
                if let Some(label) = index.by_key.get(&key[1..]) {
                    matches.remove(label);
                }
            }
        }
        for &slot in &j.keys {
            if self.inner[slot]
                .index_terms()
                .iter()
                .any(|value| value == term)
            {
                matches.insert(index.labels[slot]);
            }
        }
        Some(matches)
    }
    pub(crate) fn first_matching(&self, term: &[u8]) -> Option<usize> {
        let label = self.matching_labels(term)?.get_min().copied()?;
        self.index.as_ref()?.position(&label)
    }
    pub(crate) fn matching_count(&self, term: &[u8]) -> Option<usize> {
        Some(self.matching_labels(term)?.len())
    }

    pub(crate) fn has_identity_index(&self) -> bool {
        self.index.is_some()
    }

    /// Resolve against this candidate, including identity changes made through
    /// mutable borrows since its parent was indexed. The journal is block-local.
    pub fn identity_position(&self, key: &[u8]) -> Option<usize> {
        let matches = |row: &T| row.identity().is_ok_and(|id| id == key);
        let (Some(index), Some(journal)) = (&self.index, &self.journal) else {
            return self.iter().position(matches);
        };
        let parent = index
            .by_key
            .get(key)
            .and_then(|label| index.position(label))
            .filter(|&pos| matches(&self.inner[pos]));
        let edited = journal
            .keys
            .iter()
            .copied()
            .find(|&pos| matches(&self.inner[pos]));
        parent.into_iter().chain(edited).min()
    }

    pub(super) fn edits(
        &self,
        epoch: &Arc<()>,
        tag: u8,
    ) -> Option<(&OrdSet<usize>, &OrdSet<Vec<u8>>)> {
        let slots = self.touched(epoch, tag)?;
        let journal = self.journal.as_ref()?;
        (!journal.invalid).then_some((slots, &journal.old_keys))
    }
    fn touch(&mut self, i: usize) {
        self.invalidate_slice();
        if let (Some(j), Some(row)) = (&mut self.journal, self.inner.get(i)) {
            j.touch(i, row);
        }
    }
    pub fn push(&mut self, value: T) {
        self.invalidate_slice();
        self.mark(self.len());
        if let Some(index) = &mut self.index {
            let index = Arc::make_mut(index);
            let label = index
                .labels
                .back()
                .map_or(0, |last| last.checked_add(1).expect("ledger slot overflow"));
            index.labels.push_back(label);
        }
        Arc::make_mut(&mut self.inner).push_back(value);
    }
    pub fn pop(&mut self) -> Option<T> {
        let i = self.len().checked_sub(1)?;
        self.touch(i);
        if let Some(j) = &mut self.journal {
            j.keys.remove(&i);
        }
        if let Some(index) = &mut self.index {
            let index = Arc::make_mut(index);
            index.labels.pop_back();
        }
        Arc::make_mut(&mut self.inner).pop_back()
    }
    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.touch(i);
        Arc::make_mut(&mut self.inner).get_mut(i)
    }
    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.get_mut(self.len().checked_sub(1)?)
    }
    pub fn reverse(&mut self) {
        let len = self.len();
        if let Some(j) = &mut self.journal {
            if super::order::is_order_tag(128 + j.field) {
                for (i, row) in self.inner.iter().enumerate() {
                    j.touch(i, row);
                }
            }
            j.keys = j.keys.iter().map(|i| len - 1 - i).collect();
        }
        self.invalidate_slice();
        self.index = None;
        self.inner = Arc::new(self.inner.iter().rev().cloned().collect());
    }
    pub fn swap_remove(&mut self, i: usize) -> T {
        assert!(
            i < self.len(),
            "swap_remove index {i} exceeds length {}",
            self.len()
        );
        let last = self.len() - 1;
        if self
            .journal
            .as_ref()
            .is_some_and(|j| super::order::is_order_tag(128 + j.field))
        {
            self.touch(last);
            self.touch(i + 1);
        }
        self.touch(last);
        self.touch(i);
        if let Some(j) = &mut self.journal {
            if last != i {
                j.keys.remove(&i);
            }
            if j.keys.remove(&last).is_some() && last != i {
                j.keys.insert(i);
            }
        }
        if let Some(index) = &mut self.index {
            let index = Arc::make_mut(index);
            index.labels.pop_back();
        }
        let rows = Arc::make_mut(&mut self.inner);
        let end = rows.pop_back().expect("bounds checked");
        if i == last {
            end
        } else {
            rows.set(i, end)
        }
    }
    pub fn remove(&mut self, i: usize) -> T {
        assert!(i < self.len());
        if self
            .journal
            .as_ref()
            .is_some_and(|j| super::order::is_order_tag(128 + j.field))
        {
            self.touch(i + 1);
        }
        self.touch(i);
        if let Some(j) = &mut self.journal {
            j.keys.remove(&i);
            j.keys = j
                .keys
                .iter()
                .map(|&k| if k > i { k - 1 } else { k })
                .collect();
        }
        if let Some(index) = &mut self.index {
            let index = Arc::make_mut(index);
            index.labels.remove(i);
        }
        Arc::make_mut(&mut self.inner).remove(i)
    }
    pub fn truncate(&mut self, len: usize) {
        while self.len() > len {
            self.pop();
        }
    }
    pub fn clear(&mut self) {
        self.truncate(0);
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.invalidate_slice();
        if self.journal.is_none() {
            self.inner = Arc::new(self.iter().filter(|row| keep(row)).cloned().collect());
            return;
        }
        // Finish caller code before touching the vector or its journal.
        let retained = self.iter().map(&mut keep).collect::<Vec<_>>();
        let mut dirty = OrdSet::new();
        let mut new = 0;
        let journal = self.journal.as_mut().unwrap();
        for (old, &kept) in retained.iter().enumerate() {
            if kept {
                if old > 0 && !retained[old - 1] && super::order::is_order_tag(128 + journal.field)
                {
                    journal.touch(old, &self.inner[old]);
                }
                if journal.keys.contains(&old) {
                    dirty.insert(new);
                }
                new += 1;
            } else {
                journal.touch(old, &self.inner[old]);
            }
        }
        journal.keys = dirty;
        if let Some(index) = &mut self.index {
            let index = Arc::make_mut(index);
            index.labels = index
                .labels
                .iter()
                .zip(&retained)
                .filter_map(|(label, kept)| kept.then_some(*label))
                .collect();
        }
        self.inner = Arc::new(
            self.iter()
                .zip(retained)
                .filter(|(_, kept)| *kept)
                .map(|(row, _)| row.clone())
                .collect(),
        );
    }
    pub fn sort_by_key<B: Ord>(&mut self, mut key: impl FnMut(&T) -> B) {
        self.invalidate_slice();
        self.index = None;
        let Some(j) = &mut self.journal else {
            let mut rows = self.to_vec();
            rows.sort_by_key(key);
            self.inner = Arc::new(rows.into_iter().collect());
            return;
        };
        let mut order: Vec<_> = (0..self.inner.len()).collect();
        order.sort_by_key(|&i| key(&self.inner[i]));
        if super::order::is_order_tag(128 + j.field) {
            for (new, &old) in order.iter().enumerate() {
                if new.checked_sub(1).map(|i| order[i]) != old.checked_sub(1) {
                    j.touch(old, &self.inner[old]);
                }
            }
        }
        j.keys = order
            .iter()
            .enumerate()
            .filter_map(|(new, old)| j.keys.contains(old).then_some(new))
            .collect();
        self.inner = Arc::new(order.into_iter().map(|i| self.inner[i].clone()).collect());
    }
    pub fn sort(&mut self)
    where
        T: Ord + Clone,
    {
        self.sort_by_key(|v| v.clone());
    }
    pub fn iter_mut(&mut self) -> MutRows<'_, T> {
        self.invalidate_slice();
        MutRows {
            rows: Arc::make_mut(&mut self.inner).iter_mut().enumerate(),
            journal: self.journal.as_mut(),
        }
    }
}
impl<T: LedgerRecord> Extend<T> for LedgerVec<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for value in iter {
            self.push(value);
        }
    }
}
impl<T: Clone> FromIterator<T> for LedgerVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}
pub struct MutRows<'a, T: Clone> {
    rows: std::iter::Enumerate<imbl::vector::IterMut<'a, T, imbl::shared_ptr::DefaultSharedPtr>>,
    journal: Option<&'a mut Journal<usize>>,
}
impl<'a, T: LedgerRecord> MutRows<'a, T> {
    /// The predicate gets a shared borrow. Journal only rows yielded mutably.
    pub fn filter<P>(self, mut predicate: P) -> impl Iterator<Item = &'a mut T>
    where
        P: FnMut(&&'a mut T) -> bool,
    {
        let mut journal = self.journal;
        self.rows.filter_map(move |(i, row)| {
            if !predicate(&row) {
                return None;
            }
            if let Some(j) = &mut journal {
                j.touch(i, row);
            }
            Some(row)
        })
    }
}
impl<'a, T: LedgerRecord> Iterator for MutRows<'a, T> {
    type Item = &'a mut T;
    fn next(&mut self) -> Option<Self::Item> {
        let (i, row) = self.rows.next()?;
        if let Some(j) = &mut self.journal {
            j.touch(i, row);
        }
        Some(row)
    }
    fn find<P>(&mut self, mut predicate: P) -> Option<Self::Item>
    where
        P: FnMut(&Self::Item) -> bool,
    {
        // find's predicate only has a shared borrow. Only its result can change.
        let (i, row) = self.rows.find(|(_, row)| predicate(row))?;
        if let Some(j) = &mut self.journal {
            j.touch(i, row);
        }
        Some(row)
    }
}
impl<'a, T: LedgerRecord> IntoIterator for &'a mut LedgerVec<T> {
    type Item = &'a mut T;
    type IntoIter = MutRows<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
impl<T: Clone> From<BTreeMap<String, T>> for LedgerMap<T> {
    fn from(map: BTreeMap<String, T>) -> Self {
        map.into_iter().collect::<imbl::OrdMap<_, _>>().into()
    }
}
impl<T: Clone> LedgerMap<T> {
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
    pub fn clear(&mut self) {
        // Wholesale replacement uses the namespace comparison.
        *self = Self::default();
    }
    pub fn insert(&mut self, k: String, v: T) -> Option<T> {
        self.mark(k.clone());
        Arc::make_mut(&mut self.inner).insert(k, v)
    }
    pub fn remove(&mut self, k: &str) -> Option<T> {
        self.mark(k.into());
        Arc::make_mut(&mut self.inner).remove(k)
    }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut T> {
        self.mark(k.into());
        Arc::make_mut(&mut self.inner).get_mut(k)
    }
    pub fn entry(
        &mut self,
        k: String,
    ) -> imbl::ordmap::Entry<'_, String, T, imbl::shared_ptr::DefaultSharedPtr> {
        self.mark(k.clone());
        Arc::make_mut(&mut self.inner).entry(k)
    }
}
impl<T: Clone> FromIterator<(String, T)> for LedgerMap<T> {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(iter: I) -> Self {
        iter.into_iter().collect::<imbl::OrdMap<_, _>>().into()
    }
}

impl<T: Clone> Extend<(String, T)> for LedgerMap<T> {
    fn extend<I: IntoIterator<Item = (String, T)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<T: Clone + PartialEq> PartialEq<Vec<T>> for LedgerVec<T> {
    fn eq(&self, rhs: &Vec<T>) -> bool {
        self.iter().eq(rhs)
    }
}
impl<T: Clone + PartialEq> PartialEq<LedgerVec<T>> for Vec<T> {
    fn eq(&self, rhs: &LedgerVec<T>) -> bool {
        self.iter().eq(rhs.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl LedgerRecord for usize {
        fn identity(&self) -> std::io::Result<Vec<u8>> {
            Ok(self.to_be_bytes().to_vec())
        }
    }
    #[test]
    fn scanning_for_a_mutable_row_only_marks_the_result() {
        let mut rows = LedgerVec::from((0..10_000).collect::<Vec<_>>());
        let epoch = Arc::new(());
        rows.arm(&epoch, 1);
        *rows.iter_mut().find(|v| **v == 9_999).unwrap() += 1;
        for v in rows.iter_mut().filter(|v| **v == 5_000) {
            *v += 1;
        }
        assert_eq!(
            rows.touched(&epoch, 1)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            [5_000, 9_999]
        );
    }
}
