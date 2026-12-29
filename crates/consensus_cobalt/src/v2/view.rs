//! COB-1 to COB-3. Fixed views, corresponding to Net in Views.lean.

use std::collections::{BTreeMap, BTreeSet};

use super::wire::{Error, EssentialSubset, TrustView, ValidatorId};

pub type Validators = BTreeSet<ValidatorId>;

impl EssentialSubset {
    fn count(&self, ids: &Validators) -> usize {
        self.members().iter().filter(|id| ids.contains(*id)).count()
    }

    fn spare(&self) -> usize {
        self.t().min(self.members().len() - self.q())
    }
}

impl TrustView {
    pub fn trusted_list(&self) -> Validators {
        self.subsets()
            .iter()
            .flat_map(|s| s.members().iter().copied())
            .collect()
    }

    pub fn trusts(&self, id: ValidatorId) -> bool {
        self.subsets()
            .iter()
            .any(|s| s.members().binary_search(&id).is_ok())
    }

    pub fn has_strong_support(&self, senders: &Validators) -> bool {
        self.subsets().iter().all(|s| s.count(senders) >= s.q())
    }

    pub fn has_weak_support(&self, senders: &Validators) -> bool {
        self.subsets().iter().any(|s| s.count(senders) > s.t())
    }
}

/// A finite Lean `Net` with views even for stopped validators. Working
/// validators are honest. As in Views.lean:75–82, `Reach root` starts at the
/// trusted list and follows only honest intermediaries. It need not include root.
pub struct TrustGraph {
    views: BTreeMap<ValidatorId, TrustView>,
    liars: Validators,
    working: Validators,
}

impl TrustGraph {
    pub fn new(
        views: impl IntoIterator<Item = TrustView>,
        liars: Validators,
        working: Validators,
    ) -> Result<Self, Error> {
        let mut map = BTreeMap::new();
        for view in views {
            if map.insert(view.owner, view).is_some() {
                return Err(Error::InvalidView);
            }
        }
        let first = map.values().next().ok_or(Error::InvalidView)?;
        if !liars.is_disjoint(&working)
            || liars.union(&working).any(|id| !map.contains_key(id))
            || map.values().any(|v| {
                v.chain != first.chain || v.trusted_list().iter().any(|id| !map.contains_key(id))
            })
        {
            return Err(Error::InvalidView);
        }
        Ok(Self {
            views: map,
            liars,
            working,
        })
    }

    fn shared(&self, i: ValidatorId, j: ValidatorId, fully: bool) -> bool {
        let (Some(left), Some(right)) = (self.views.get(&i), self.views.get(&j)) else {
            return false;
        };
        left.subsets().iter().any(|s| {
            right.subsets().contains(s)
                && s.count(&self.liars) <= s.t()
                && (!fully
                    || (s.t() <= s.members().len() - s.q() && s.count(&self.working) >= s.q()))
        })
    }

    pub fn are_linked(&self, i: ValidatorId, j: ValidatorId) -> bool {
        self.shared(i, j, false)
    }

    pub fn are_fully_linked(&self, i: ValidatorId, j: ValidatorId) -> bool {
        self.shared(i, j, true)
    }

    // Complement of the least fixed point in Views.lean. Removing a member
    // can only cause further removals, never reinstate a member.
    fn survivors(&self, mut remaining: Validators) -> Validators {
        loop {
            let before = remaining.len();
            for (&id, view) in &self.views {
                if view
                    .subsets()
                    .iter()
                    .any(|s| s.members().len() - s.count(&remaining) > s.spare())
                {
                    remaining.remove(&id);
                }
            }
            if before == remaining.len() {
                return remaining;
            }
        }
    }

    pub fn healthy_validators(&self) -> Validators {
        self.survivors(
            self.views
                .keys()
                .copied()
                .filter(|id| !self.liars.contains(id))
                .collect(),
        )
    }

    pub fn unblocked_validators(&self) -> Validators {
        self.survivors(&self.healthy_validators() & &self.working)
    }

    pub fn reachable_validators(&self, root: ValidatorId) -> Validators {
        let mut reached = Validators::new();
        let mut pending = vec![root];
        while let Some(i) = pending.pop() {
            if let Some(view) = self.views.get(&i) {
                for j in view.trusted_list() {
                    if reached.insert(j) && !self.liars.contains(&j) {
                        pending.push(j);
                    }
                }
            }
        }
        reached
    }

    /// `Net.WeaklyConnected` (Views.lean:75–82 and 83) requires a full link
    /// from root i to each healthy j in `Reach root` with i ≠ j.
    pub fn is_weakly_connected(&self, root: ValidatorId) -> bool {
        self.views.contains_key(&root)
            && self
                .reachable_validators(root)
                .intersection(&self.healthy_validators())
                .all(|&j| root == j || self.are_fully_linked(root, j))
    }

    /// `Net.StronglyConnected` (Views.lean:75–82 and 85–88) requires a full
    /// link for each pair of healthy j, k in `Reach root` with j ≠ k.
    pub fn is_strongly_connected(&self, root: ValidatorId) -> bool {
        let healthy = &self.reachable_validators(root) & &self.healthy_validators();
        self.views.contains_key(&root)
            && healthy.iter().all(|&i| {
                healthy
                    .iter()
                    .all(|&j| i == j || self.are_fully_linked(i, j))
            })
    }
}
