//! A write journal travels with each speculative copy. Shared borrows expose the
//! original collection. Every mutable borrow goes through a recording operation.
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
    inner: C,
    #[serde(skip)]
    journal: Option<Journal<K>>,
}

#[derive(Clone)]
struct Journal<K: Ord + Clone> {
    epoch: Arc<()>,
    field: u8,
    keys: OrdSet<K>,
}

impl<C, K: Ord + Clone> Tracked<C, K> {
    pub(super) fn arm(&mut self, epoch: &Arc<()>, field: u8) {
        self.journal = Some(Journal {
            epoch: epoch.clone(),
            field,
            keys: OrdSet::new(),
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
            inner,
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
impl<C: IntoIterator, K: Ord + Clone> IntoIterator for Tracked<C, K> {
    type Item = C::Item;
    type IntoIter = C::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.into_iter()
    }
}
impl<'a, C, K: Ord + Clone> IntoIterator for &'a Tracked<C, K>
where
    &'a C: IntoIterator,
{
    type Item = <&'a C as IntoIterator>::Item;
    type IntoIter = <&'a C as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        (&self.inner).into_iter()
    }
}

pub type LedgerVec<T> = Tracked<Vec<T>, usize>;
pub type LedgerMap<T> = Tracked<BTreeMap<String, T>, String>;
pub type LedgerOption<T> = Tracked<Option<T>, ()>;

impl<T> LedgerOption<T> {
    pub fn as_mut(&mut self) -> Option<&mut T> {
        self.mark(());
        self.inner.as_mut()
    }
    pub fn unwrap(self) -> T {
        self.inner.unwrap()
    }
}
impl<T, I: std::slice::SliceIndex<[T]>> Index<I> for LedgerVec<T> {
    type Output = I::Output;
    fn index(&self, index: I) -> &Self::Output {
        &self.inner[index]
    }
}
impl<T> IndexMut<usize> for LedgerVec<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        self.mark(index);
        &mut self.inner[index]
    }
}
impl<T> LedgerVec<T> {
    pub fn push(&mut self, value: T) {
        self.mark(self.len());
        self.inner.push(value);
    }
    pub fn pop(&mut self) -> Option<T> {
        let i = self.len().checked_sub(1)?;
        self.mark(i);
        self.inner.pop()
    }
    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.mark(i);
        self.inner.get_mut(i)
    }
    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }
    pub fn reverse(&mut self) {
        for i in 0..self.len() {
            self.mark(i);
        }
        self.inner.reverse();
    }
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.get_mut(self.len().checked_sub(1)?)
    }
    pub fn swap_remove(&mut self, i: usize) -> T {
        self.mark(i);
        self.mark(self.len() - 1);
        self.inner.swap_remove(i)
    }
    pub fn remove(&mut self, i: usize) -> T {
        for index in i..self.len() {
            self.mark(index);
        }
        self.inner.remove(i)
    }
    pub fn truncate(&mut self, len: usize) {
        for i in len..self.len() {
            self.mark(i);
        }
        self.inner.truncate(len)
    }
    pub fn clear(&mut self) {
        self.truncate(0);
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let mut first = None;
        let mut i = 0;
        let len = self.len();
        self.inner.retain(|value| {
            let kept = keep(value);
            if !kept && first.is_none() {
                first = Some(i);
            }
            i += 1;
            kept
        });
        for i in first.unwrap_or(len)..len {
            self.mark(i);
        }
    }
    pub fn sort_by_key<B: Ord>(&mut self, mut key: impl FnMut(&T) -> B) {
        if self.journal.is_none() {
            self.inner.sort_by_key(key);
            return;
        }
        let mut order: Vec<_> = (0..self.len()).collect();
        order.sort_by_key(|&i| key(&self.inner[i]));
        // order[new] = old. Rotate each nontrivial cycle using swaps.
        for start in 0..order.len() {
            let mut i = start;
            while order[i] != i {
                let next = std::mem::replace(&mut order[i], i);
                self.mark(i);
                if next == start {
                    break;
                }
                self.inner.swap(i, next);
                i = next;
            }
        }
    }
    pub fn sort(&mut self)
    where
        T: Ord,
    {
        // The sort touches the collection as a whole.
        for i in 0..self.len() {
            self.mark(i);
        }
        self.inner.sort();
    }
    pub fn iter_mut(&mut self) -> MutRows<'_, T> {
        MutRows {
            rows: self.inner.iter_mut().enumerate(),
            journal: self.journal.as_mut(),
        }
    }
}
impl<T> Extend<T> for LedgerVec<T> {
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
impl<'a, T> MutRows<'a, T> {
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
                j.keys.insert(i);
            }
            Some(row)
        })
    }
}
impl<'a, T> Iterator for MutRows<'a, T> {
    type Item = &'a mut T;
    fn next(&mut self) -> Option<Self::Item> {
        let (i, row) = self.rows.next()?;
        if let Some(j) = &mut self.journal {
            j.keys.insert(i);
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
            j.keys.insert(i);
        }
        Some(row)
    }
}
impl<'a, T> IntoIterator for &'a mut LedgerVec<T> {
    type Item = &'a mut T;
    type IntoIter = MutRows<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
impl<T> LedgerMap<T> {
    pub fn clear(&mut self) {
        // Wholesale replacement uses the namespace comparison.
        *self = Self::default();
    }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let journal = &mut self.journal;
        self.inner.iter_mut().map(move |(k, v)| {
            if let Some(j) = journal {
                j.keys.insert(k.clone());
            }
            v
        })
    }
    pub fn insert(&mut self, k: String, v: T) -> Option<T> {
        self.mark(k.clone());
        self.inner.insert(k, v)
    }
    pub fn remove(&mut self, k: &str) -> Option<T> {
        self.mark(k.into());
        self.inner.remove(k)
    }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut T> {
        self.mark(k.into());
        self.inner.get_mut(k)
    }
    pub fn entry(&mut self, k: String) -> std::collections::btree_map::Entry<'_, String, T> {
        self.mark(k.clone());
        self.inner.entry(k)
    }
}
impl<T> Extend<(String, T)> for LedgerMap<T> {
    fn extend<I: IntoIterator<Item = (String, T)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<T: PartialEq> PartialEq<Vec<T>> for LedgerVec<T> {
    fn eq(&self, rhs: &Vec<T>) -> bool {
        self.inner == *rhs
    }
}
impl<T: PartialEq> PartialEq<LedgerVec<T>> for Vec<T> {
    fn eq(&self, rhs: &LedgerVec<T>) -> bool {
        *self == rhs.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
