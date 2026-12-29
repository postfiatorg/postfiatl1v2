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

/// COB-4 (4). Margins describe a shared subset's capacity, not observations
/// about which members are honest or working. None means no qualifying subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewLinkImpact {
    pub peer: ValidatorId,
    pub status: ViewStatus,
    pub old_liar_margin: Option<usize>,
    pub new_liar_margin: Option<usize>,
    pub old_fail_margin: Option<usize>,
    pub new_fail_margin: Option<usize>,
    pub old_linked: bool,
    pub new_linked: bool,
    pub old_fully_linked: bool,
    pub new_fully_linked: bool,
    pub link_lost: bool,
    pub full_link_lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewStatus {
    Known,
    Unknown,
}

fn margins(view: &TrustView, peer: Option<&TrustView>) -> (Option<usize>, Option<usize>) {
    // With no observations of liars or outages, use the same link tests
    // as TrustGraph with all members working. Prefer a full link, then
    // maximize t and break ties by spare capacity on that very subset.
    let best = view
        .subsets()
        .iter()
        .filter(|s| peer.is_some_and(|p| p.subsets().contains(s)))
        .map(|s| {
            let spare = s.members().len() - s.q();
            (s.t() <= spare, s.t(), spare)
        })
        .max();
    best.map_or((None, None), |(_, t, spare)| (Some(t), Some(spare)))
}

/// Follow the union of both trusted lists through the supplied views. A
/// reachable ID with no published view stays visible as an unknown leaf.
/// As in TrustGraph, the owner is reachable only if a list names it.
pub fn view_change_report(
    current: &TrustView,
    proposed: &TrustView,
    reachable_views: &[TrustView],
) -> Result<Vec<ViewLinkImpact>, Error> {
    if current.owner != proposed.owner || current.chain != proposed.chain {
        return Err(Error::InvalidView);
    }
    let mut views = BTreeMap::new();
    for v in reachable_views {
        if v.chain != current.chain || views.insert(v.owner, v).is_some() {
            return Err(Error::InvalidView);
        }
    }
    let mut pending = &current.trusted_list() | &proposed.trusted_list();
    let mut reached = Validators::new();
    let mut report = Vec::new();
    while let Some(peer) = pending.pop_first() {
        if !reached.insert(peer) {
            continue;
        }
        let other = views.get(&peer).copied();
        let own = peer == current.owner;
        if let Some(view) = other.filter(|_| !own) {
            pending.extend(view.trusted_list());
        }
        let (old_liar_margin, old_fail_margin) =
            margins(current, if own { Some(current) } else { other });
        let (new_liar_margin, new_fail_margin) =
            margins(proposed, if own { Some(proposed) } else { other });
        let old_linked = old_liar_margin.is_some();
        let new_linked = new_liar_margin.is_some();
        let old_fully_linked = old_linked && old_liar_margin <= old_fail_margin;
        let new_fully_linked = new_linked && new_liar_margin <= new_fail_margin;
        report.push(ViewLinkImpact {
            peer,
            status: if own || other.is_some() {
                ViewStatus::Known
            } else {
                ViewStatus::Unknown
            },
            old_liar_margin,
            new_liar_margin,
            old_fail_margin,
            new_fail_margin,
            old_linked,
            new_linked,
            old_fully_linked,
            new_fully_linked,
            full_link_lost: old_fully_linked && !new_fully_linked,
            link_lost: old_linked && !new_linked,
        });
    }
    report.sort_by_key(|p| {
        let priority = if p.link_lost {
            0
        } else if p.full_link_lost {
            1
        } else if p.status == ViewStatus::Unknown
            || p.new_liar_margin < p.old_liar_margin
            || p.new_fail_margin < p.old_fail_margin
        {
            2
        } else {
            3
        };
        (priority, p.peer)
    });
    Ok(report)
}

/// The COB-4 overlap bound applies only for fixed n and t with q = n - t.
pub fn safe_replacement_bound(s: &EssentialSubset) -> Option<usize> {
    let n = s.members().len();
    (s.q() == n - s.t()).then(|| n - 3 * s.t() - 1)
}

pub fn within_replacement_bound(old: &EssentialSubset, new: &EssentialSubset) -> bool {
    old.members().len() == new.members().len()
        && old.t() == new.t()
        && old.q() == new.q()
        && safe_replacement_bound(old).is_some_and(|limit| {
            old.members()
                .iter()
                .filter(|id| new.members().binary_search(id).is_err())
                .count()
                <= limit
        })
}
