//! A write journal travels with each speculative copy. Shared borrows expose the
//! original collection. Clones share each collection until its first mutable
//! borrow. Every mutable borrow goes through a recording operation.
use super::LedgerRecord;
use imbl::OrdSet;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    ops::{Deref, Index, IndexMut},
    sync::Arc,
};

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
}

impl<C, K: Ord + Clone> Tracked<C, K> {
    pub(super) fn arm(&mut self, epoch: &Arc<()>, field: u8) {
        self.journal = Some(Journal {
            epoch: epoch.clone(),
            field,
            keys: OrdSet::new(),
            old_keys: OrdSet::new(),
            invalid: false,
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

pub type LedgerVec<T> = Tracked<Vec<T>, usize>;
pub type LedgerMap<T> = Tracked<BTreeMap<String, T>, String>;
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
impl<T, I: std::slice::SliceIndex<[T]>> Index<I> for LedgerVec<T> {
    type Output = I::Output;
    fn index(&self, index: I) -> &Self::Output {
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
            match row.keys(self.field) {
                Ok(keys) => self.old_keys.extend(keys),
                Err(_) => self.invalid = true,
            }
            self.keys.insert(i);
        }
    }
}

impl<T: LedgerRecord> LedgerVec<T> {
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
        if let (Some(j), Some(row)) = (&mut self.journal, self.inner.get(i)) {
            j.touch(i, row);
        }
    }
    pub fn push(&mut self, value: T) {
        self.mark(self.len());
        Arc::make_mut(&mut self.inner).push(value);
    }
    pub fn pop(&mut self) -> Option<T> {
        let i = self.len().checked_sub(1)?;
        self.touch(i);
        if let Some(j) = &mut self.journal {
            j.keys.remove(&i);
        }
        Arc::make_mut(&mut self.inner).pop()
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
        Arc::make_mut(&mut self.inner).reverse();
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
        self.touch(i);
        if let Some(j) = &mut self.journal {
            j.keys.remove(&i);
            if j.keys.remove(&last).is_some() && last != i {
                j.keys.insert(i);
            }
        }
        Arc::make_mut(&mut self.inner).swap_remove(i)
    }
    pub fn remove(&mut self, i: usize) -> T {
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
        if self.journal.is_none() {
            Arc::make_mut(&mut self.inner).retain(keep);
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
        let mut mask = retained.into_iter();
        Arc::make_mut(&mut self.inner).retain(|_| mask.next().unwrap());
    }
    pub fn sort_by_key<B: Ord>(&mut self, mut key: impl FnMut(&T) -> B) {
        let Some(j) = &mut self.journal else {
            Arc::make_mut(&mut self.inner).sort_by_key(key);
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
        for start in 0..order.len() {
            let mut i = start;
            while order[i] != i {
                let next = std::mem::replace(&mut order[i], i);
                if next == start {
                    break;
                }
                Arc::make_mut(&mut self.inner).swap(i, next);
                i = next;
            }
        }
    }
    pub fn sort(&mut self)
    where
        T: Ord + Clone,
    {
        self.sort_by_key(|v| v.clone());
    }
    pub fn iter_mut(&mut self) -> MutRows<'_, T> {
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
impl<T> FromIterator<T> for LedgerVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}
pub struct MutRows<'a, T> {
    rows: std::iter::Enumerate<std::slice::IterMut<'a, T>>,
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
impl<T: Clone> LedgerMap<T> {
    pub fn clear(&mut self) {
        // Wholesale replacement uses the namespace comparison.
        *self = Self::default();
    }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let journal = &mut self.journal;
        Arc::make_mut(&mut self.inner)
            .iter_mut()
            .map(move |(k, v)| {
                if let Some(j) = journal {
                    j.keys.insert(k.clone());
                }
                v
            })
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
    pub fn entry(&mut self, k: String) -> std::collections::btree_map::Entry<'_, String, T> {
        self.mark(k.clone());
        Arc::make_mut(&mut self.inner).entry(k)
    }
}
impl<T: Clone> Extend<(String, T)> for LedgerMap<T> {
    fn extend<I: IntoIterator<Item = (String, T)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<T: PartialEq> PartialEq<Vec<T>> for LedgerVec<T> {
    fn eq(&self, rhs: &Vec<T>) -> bool {
        self.inner.as_ref() == rhs
    }
}
impl<T: PartialEq> PartialEq<LedgerVec<T>> for Vec<T> {
    fn eq(&self, rhs: &LedgerVec<T>) -> bool {
        self == rhs.inner.as_ref()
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
