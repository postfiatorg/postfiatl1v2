//! NAV reserve guardrails. Parent views are projected before any transaction
//! in the next block. Price use reads the pinned statement and cumulative
//! differences, never reconstructs a proof from the current lot set.
use super::*;
use postfiat_nav_reserve_protocol::*;
use postfiat_types::{
    NavAssetFlowCountersV1 as Counters, NavAssetFlowStateV1 as Flow, NavCutoffAncestorV1,
    NavCutoffProjectionV1 as View, NavCutoffSnapshotRecordV1 as Snapshot,
};
use std::collections::{BTreeMap, BTreeSet};

#[path = "nav_provenance.rs"]
mod provenance;

type Error = (&'static str, String);
type Check<T> = Result<T, Error>;
const BACKING: &str = "nav_overlay_backing_invalid";
const INVALID: &str = "nav_cutoff_snapshot_invalid";
const HEIGHT: &str = "nav_overlay_height_invalid";
const ROW: &str = "nav_overlay_row_invalid";
const RECONCILE: &str = "nav_overlay_reconciliation_required";
const LOSS: &str = "nav_backing_invalidated";
const OVERFLOW: &str = "nav_subscription_overlay_overflow";
const SUPPLY: &str = "nav_overlay_supply_invalid";
const UNDER: &str = "nav_reserve_undercollateralized";
const PREV: &str = "nav_overlay_predecessor_invalid";
const INTAKE: &str = "nav_intake_limit_exceeded";
const RESUBMIT: &str = "nav_overlay_resubmit_required";
const VOLUME: &str = "nav_epoch_flow_exceeded";
const UNIT: &str = "invalid_nav_valuation_unit";
const STALE: &str = "stale_vault_bridge_receipt";
fn err(code: &'static str) -> Error {
    (code, code.replace('_', " "))
}
fn proof_err(e: NavSp1VerifyError) -> Error {
    (e.code(), e.message())
}
fn codec(e: NavOverlayCompositeError) -> Error {
    err(e.code())
}
fn sum(iter: impl IntoIterator<Item = u64>) -> Check<u64> {
    iter.into_iter()
        .try_fold(0u64, |a, b| a.checked_add(b).ok_or_else(|| err(OVERFLOW)))
}
fn scale(unit: &str) -> Check<u64> {
    valuation_unit_scale_strict(unit)
        .ok()
        .and_then(|n| u64::try_from(n).ok())
        .ok_or_else(|| err(UNIT))
}
fn convert(
    l: &LedgerState,
    nav: &NavTrackedAsset,
    settlement: &str,
    atoms: u64,
) -> Check<(u64, u64)> {
    let v = scale(&nav.valuation_unit)?;
    let vi = scale(
        &l.nav_asset(settlement)
            .ok_or_else(|| err(BACKING))?
            .valuation_unit,
    )?;
    let n = u128::from(atoms) * u128::from(v);
    let d = u128::from(vi);
    Ok((
        u64::try_from(n / d).map_err(|_| err(OVERFLOW))?,
        u64::try_from(n.div_ceil(d)).map_err(|_| err(OVERFLOW))?,
    ))
}
fn issued(l: &LedgerState, id: &str, orchard: &[AssetOrchardAssetBalance]) -> Check<u64> {
    let native = issued_asset_family_supply(l, id)?;
    sum(std::iter::once(native).chain(
        orchard
            .iter()
            .filter(|b| {
                b.asset_id == id
                    || l.asset_definition(&b.asset_id)
                        .is_some_and(|d| d.asset_family_id == id)
            })
            .map(|b| b.live_total),
    ))
}
fn capacity(
    l: &LedgerState,
    b: &VaultBridgeBucketState,
    orchard: &[AssetOrchardAssetBalance],
) -> Check<()> {
    let mut custody = 0u64;
    let mut inventory = 0u64;
    for series in l
        .asset_definitions
        .iter()
        .filter(|d| d.source_bucket_id == b.bucket_id)
    {
        if series.asset_family_id != b.asset_id || series.source_series_id != series.asset_id {
            return Err(err(BACKING));
        }
        inventory = sum([
            inventory,
            issued_asset_supply(l, &series.asset_id)?,
            sum(orchard
                .iter()
                .filter(|a| a.asset_id == series.asset_id)
                .map(|a| a.live_total))?,
        ])?;
        for r in l
            .pftl_uniswap_source_custody
            .iter()
            .filter(|r| r.asset_id == series.asset_id)
        {
            custody = sum([
                custody,
                r.principal_atoms,
                r.spread_atoms,
                sum(r.reservation_escrows.values().copied())?,
            ])?;
        }
    }
    if custody > b.outstanding_vault_bridge_atoms || inventory > b.outstanding_vault_bridge_atoms {
        return Err(err(BACKING));
    }
    Ok(())
}

/// Backing checks must use the same historical route contract as settlement,
/// both in transaction trials and when projecting a finalized parent.
#[derive(Clone, Copy, Default)]
pub(super) struct BackingContext<'a> {
    pub orchard: &'a [AssetOrchardAssetBalance],
    pub authority: Option<&'a postfiat_types::GovernanceState>,
}

#[derive(Default)]
struct BucketRows<'a> {
    receipts: Vec<&'a VaultBridgeReceipt>,
    allocations: Vec<&'a VaultBridgeAllocation>,
}

#[derive(Default)]
struct BackingIndex<'a> {
    deposits: BTreeMap<&'a str, Option<&'a VaultBridgeDepositRecord>>,
    rows: BTreeMap<&'a str, BucketRows<'a>>,
    conflicts: Vec<Vec<String>>,
}

impl<'a> BackingIndex<'a> {
    fn new(l: &'a LedgerState) -> Self {
        let mut index = Self::default();
        for d in &l.vault_bridge_deposits {
            index
                .deposits
                .entry(&d.evidence_root)
                .and_modify(|d| *d = None)
                .or_insert(Some(d));
        }
        for a in &l.vault_bridge_allocations {
            index
                .rows
                .entry(&a.bucket_id)
                .or_default()
                .allocations
                .push(a);
        }
        let mut identities = BTreeMap::<_, Vec<_>>::new();
        for r in l
            .vault_bridge_receipts
            .iter()
            .filter(|r| r.status == VAULT_BRIDGE_RECEIPT_STATUS_COUNTED)
        {
            index.rows.entry(&r.bucket_id).or_default().receipts.push(r);
            identities
                .entry((None, &r.receipt_id))
                .or_default()
                .push(&r.bucket_id);
            if let Some(e) = &r.bridge_deposit_evidence {
                identities
                    .entry((Some(&e.route_binding), &e.deposit_id))
                    .or_default()
                    .push(&r.bucket_id);
            }
        }
        for mut group in identities.into_values().filter(|g| g.len() > 1) {
            group.sort_unstable();
            index.conflicts.push(group.into_iter().cloned().collect());
        }
        index
    }

    fn bucket(
        &self,
        l: &LedgerState,
        id: &str,
        height: u64,
        context: BackingContext<'_>,
    ) -> Check<u64> {
        let rows = self.rows.get(id).ok_or_else(|| err(BACKING))?;
        let b = l.vault_bridge_bucket(id).ok_or_else(|| err(BACKING))?;
        if b.status != VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
            || b.impairment_factor_bps != 10_000
            || b.allocated_atoms().map_err(|_| err(BACKING))? > b.counted_value_atoms
            || b.last_updated_height > height
            || b.validate().is_err()
        {
            return Err(err(BACKING));
        }
        let settlement = l.nav_asset(&b.asset_id).ok_or_else(|| err(BACKING))?;
        let profile = vault_bridge_profile_for_pinned_policy(
            l,
            settlement,
            &b.source_domain,
            &b.policy_hash,
            context.authority,
        )
        .map_err(|_| err(BACKING))?;
        let mut counted = 0;
        let mut horizon = u64::MAX;
        let mut allocated = 0;
        let mut by_receipt = BTreeMap::new();
        let mut claims = BTreeMap::new();
        let mut stale = false;
        for &a in &rows.allocations {
            if a.asset_id != b.asset_id {
                return Err(err(BACKING));
            }
            if a.purpose == VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY && a.created_at_height <= height
            {
                claims
                    .entry((&a.receipt_id, &a.consumer_id))
                    .and_modify(|v| *v = None)
                    .or_insert(Some(a));
            }
            if a.purpose != VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION {
                continue;
            }
            let remaining = a
                .amount_atoms
                .checked_sub(a.released_atoms)
                .ok_or_else(|| err(ROW))?;
            if remaining == 0 {
                continue;
            }
            let n = by_receipt.entry(&a.receipt_id).or_insert(0);
            *n = sum([*n, remaining])?;
            allocated = sum([allocated, remaining])?;
        }
        if allocated > b.nav_subscription_allocations_atoms {
            return Err(err(BACKING));
        }
        for &r in &rows.receipts {
            let evidence = r
                .bridge_deposit_evidence
                .as_ref()
                .ok_or_else(|| err(BACKING))?;
            let root = vault_bridge_deposit_evidence_root(evidence).map_err(|_| err(BACKING))?;
            let d = self
                .deposits
                .get(root.as_str())
                .copied()
                .flatten()
                .ok_or_else(|| err(BACKING))?;
            let claim = format!("vault_bridge_deposit_claim:{root}");
            let supply = claims
                .get(&(&r.receipt_id, &claim))
                .copied()
                .flatten()
                .ok_or_else(|| err(BACKING))?;
            let subscribed = by_receipt.remove(&r.receipt_id).unwrap_or(0);
            if d.validate().is_err()
                || r.validate().is_err()
                || r.asset_id != b.asset_id
                || r.source_domain != b.source_domain
                || r.policy_hash != b.policy_hash
                || evidence.source_domain() != b.source_domain
                || r.claim_type != VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT
                || r.allocated_value_atoms > r.counted_value_atoms
                || r.counted_value_atoms > r.amount_atoms
                || r.amount_atoms > evidence.amount_atoms
                || r.finalized_at_height == 0
                || r.counted_at_height < r.finalized_at_height
                || r.counted_at_height > height
                || r.created_at_height > r.finalized_at_height
                || d.finalized_at_height == 0
                || d.finalized_at_height > height
                || d.submitted_at_height > d.finalized_at_height
                || d.asset_id != b.asset_id
                || d.policy_hash != b.policy_hash
                || d.status != VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
                || d.evidence != *evidence
                || d.source_proof_kind != NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1
                || d.source_proof_hash.is_empty()
                || d.source_public_values_hash.is_empty()
                || subscribed > r.counted_value_atoms
            {
                return Err(err(BACKING));
            }
            if let Err(expired) = ensure_vault_bridge_receipt_fresh(profile, r, height) {
                // A settled supply receipt can remain in history after its
                // entire claim has left the bucket. Never refresh its date,
                // lend its value, or ignore a still-funded subscription.
                if subscribed != 0
                    || supply.released_atoms != supply.amount_atoms
                    || supply.retired_at_height == 0
                    || supply.retired_at_height > height
                {
                    return Err(expired);
                }
                stale = true;
                continue;
            }
            horizon = horizon.min(r.expires_at_height);
            if profile.max_snapshot_age_blocks != 0 && r.created_at_height != 0 {
                horizon = horizon.min(
                    r.created_at_height
                        .checked_add(profile.max_snapshot_age_blocks)
                        .ok_or_else(|| err(HEIGHT))?,
                );
            }
            counted = sum([counted, r.counted_value_atoms])?;
        }
        if stale && (counted < b.counted_value_atoms || counted == 0) {
            return Err(err(STALE));
        }
        if !by_receipt.is_empty() || counted < b.counted_value_atoms || counted == 0 {
            return Err(err(BACKING));
        }
        capacity(l, b, context.orchard)?;
        Ok(horizon)
    }
}

fn conflict(group: &[String], buckets: &BTreeSet<String>) -> bool {
    group
        .iter()
        .filter(|id| buckets.contains(*id))
        .nth(1)
        .is_some()
}

fn backing(
    l: &LedgerState,
    buckets: &BTreeSet<String>,
    height: u64,
    context: BackingContext<'_>,
) -> Check<BTreeMap<String, u64>> {
    if buckets.is_empty() {
        return Ok(BTreeMap::new());
    }
    let index = BackingIndex::new(l);
    if index.conflicts.iter().any(|g| conflict(g, buckets)) {
        return Err(err(BACKING));
    }
    buckets
        .iter()
        .map(|id| Ok((id.clone(), index.bucket(l, id, height, context)?)))
        .collect()
}

fn subscriptions<'a>(
    l: &'a LedgerState,
    id: &'a str,
) -> impl Iterator<Item = &'a VaultBridgeAllocation> {
    l.vault_bridge_allocations.iter().filter(move |a| {
        a.purpose == VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION
            && nav_subscription_consumer_matches(&a.consumer_id, id)
    })
}
fn allocation_remaining(a: &VaultBridgeAllocation, h: u64, gate: u64) -> Check<u64> {
    let t = a.retired_at_height;
    if a.created_at_height > h
        || (t != 0 && (t < a.created_at_height || t > h))
        || (a.last_release_height != 0
            && (t == 0
                || a.last_release_height < t
                || a.last_release_height > h
                || a.released_atoms == 0))
        || (a.released_atoms != 0 && t >= gate && a.last_release_height == 0)
    {
        return Err(err(HEIGHT));
    }
    a.amount_atoms
        .checked_sub(a.released_atoms)
        .ok_or_else(|| err(ROW))
}

#[derive(Default)]
struct RouteActivity<'a> {
    latest: u64,
    credits: BTreeSet<u64>,
    sources: Vec<&'a postfiat_types::PftlUniswapSourceCustody>,
}

struct ParentIndex<'a> {
    backing: BackingIndex<'a>,
    checks: BTreeMap<String, Check<u64>>,
    activity: BTreeMap<&'a str, RouteActivity<'a>>,
    routes: BTreeMap<&'a str, Vec<&'a PftlUniswapConsensusRouteState>>,
    allocations: BTreeMap<&'a str, Vec<&'a VaultBridgeAllocation>>,
}

impl<'a> ParentIndex<'a> {
    fn new(l: &'a LedgerState) -> Self {
        let mut activity = BTreeMap::<&str, RouteActivity>::new();
        for r in &l.pftl_uniswap_receipts {
            let credit = match r.transition.as_str() {
                "primary_subscription" | "private_primary_subscription" | "redemption_funded" => {
                    true
                }
                "primary_redeemed" | "private_primary_redeemed" => false,
                _ => continue,
            };
            let entry = activity.entry(&r.route_id).or_default();
            entry.latest = entry.latest.max(r.block_height);
            if credit {
                entry.credits.insert(r.block_height);
            }
        }
        for s in &l.pftl_uniswap_source_custody {
            activity.entry(&s.route_id).or_default().sources.push(s);
        }
        let mut routes = BTreeMap::<&str, Vec<_>>::new();
        for r in &l.pftl_uniswap_routes {
            routes.entry(&r.native_nav_asset_id).or_default().push(r);
        }
        let mut allocations = BTreeMap::<&str, Vec<_>>::new();
        for a in &l.vault_bridge_allocations {
            if let Some(id) = subscription_asset(a) {
                allocations.entry(id).or_default().push(a);
            }
        }
        Self {
            backing: BackingIndex::new(l),
            checks: BTreeMap::new(),
            activity,
            routes,
            allocations,
        }
    }
}

fn subscription_asset(a: &VaultBridgeAllocation) -> Option<&str> {
    if a.purpose != VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION {
        return None;
    }
    let id = a
        .consumer_id
        .strip_prefix("nav_subscription:")?
        .split(':')
        .next()?;
    nav_subscription_consumer_matches(&a.consumer_id, id).then_some(id)
}

fn eligible(route: &PftlUniswapConsensusRouteState) -> bool {
    route
        .v2
        .as_ref()
        .is_some_and(|v| v.route_schema_version == postfiat_types::PFTL_UNISWAP_ROUTE_SCHEMA_V2)
        && !route.paused
        && route.live_value_enabled
}

#[cfg(test)]
fn project(
    l: &LedgerState,
    nav: &NavTrackedAsset,
    h: u64,
    gate: u64,
    orchard: &[AssetOrchardAssetBalance],
) -> Check<View> {
    project_indexed(
        l,
        nav,
        h,
        gate,
        BackingContext {
            orchard,
            authority: None,
        },
        &mut ParentIndex::new(l),
    )
}

fn project_indexed(
    l: &LedgerState,
    nav: &NavTrackedAsset,
    h: u64,
    gate: u64,
    context: BackingContext<'_>,
    index: &mut ParentIndex<'_>,
) -> Check<View> {
    let id = &nav.asset_id;
    let mut v = View {
        counter_origins: l.nav_flow.get(id).map(|f| f.counters).unwrap_or_default(),
        issued_inventory: issued(l, id, context.orchard)?,
        pending_liabilities: sum(l
            .nav_redemptions
            .iter()
            .filter(|r| r.asset_id == *id && r.state == NAV_REDEMPTION_STATE_PENDING)
            .map(|r| r.redemption_claim))?,
        ..Default::default()
    };
    let mut buckets = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for &a in index.allocations.get(id.as_str()).into_iter().flatten() {
        if !seen.insert(&a.allocation_id) {
            return Err(err(ROW));
        }
        let n = allocation_remaining(a, h, gate)?;
        if a.retired_at_height == 0 || n == 0 {
            continue;
        }
        if a.retired_at_height < gate
            || l.nav_flow
                .get(id)
                .is_some_and(|f| a.retired_at_height <= f.reconciled_base)
        {
            continue;
        }
        buckets.insert(a.bucket_id.clone());
        v.allocations.push(NavOverlayAllocationRowV2 {
            allocation_id: a.allocation_id.clone(),
            asset_id: a.asset_id.clone(),
            bucket_id: a.bucket_id.clone(),
            receipt_id: a.receipt_id.clone(),
            amount_atoms: a.amount_atoms,
            released_atoms: a.released_atoms,
            retired_at_height: a.retired_at_height,
            value_nav_units: convert(l, nav, &a.asset_id, n)?.0,
        });
    }
    let mut sources = BTreeSet::new();
    for &route in index.routes.get(id.as_str()).into_iter().flatten() {
        // Retirement is an epoch advance, not a priced receipt. Its empty
        // source has no outstanding principal or price dependency.
        if route.native_only()
            && route
                .v2
                .as_ref()
                .is_some_and(|v| v.locked_owner_atoms == Some(0))
        {
            continue;
        }
        let rid = &route.route_id;
        let Some(activity) = index.activity.get(rid.as_str()) else {
            continue;
        };
        if sum(activity.sources.iter().map(|s| s.principal_atoms))? > route.settlement_reserve_atoms
        {
            return Err(err(BACKING));
        }
        if activity.latest > h {
            return Err(err(HEIGHT));
        }
        for &s in &activity.sources {
            if !sources.insert((rid, &s.asset_id)) {
                return Err(err(ROW));
            }
            s.validate_principal(gate, h).map_err(|_| err(HEIGHT))?;
            v.route_activity |= s.last_principal_update_height != 0;
            if s.last_principal_update_height > activity.latest {
                return Err(err(RECONCILE));
            }
            if s.principal_atoms == 0 || (!route.native_only() && !eligible(route)) {
                continue;
            }
            // BMNRC's external account excludes all route cash. Commit one
            // reconciled balance, even after the original intake lots age out.
            let retained;
            let rows = if route.native_only() {
                retained = BTreeMap::from([(s.last_principal_update_height, s.principal_atoms)]);
                &retained
            } else {
                &s.principal_by_height
            };
            for (&t, &n) in rows {
                if t < gate
                    || (!route.native_only()
                        && l.nav_flow.get(id).is_some_and(|f| t <= f.reconciled_base))
                {
                    continue;
                }
                if !route.native_only() && !activity.credits.contains(&t) {
                    return Err(err(RECONCILE));
                }
                let bucket = &l
                    .asset_definition(&s.asset_id)
                    .ok_or_else(|| err(BACKING))?
                    .source_bucket_id;
                if pftl_source_asset_check(l, route, &s.asset_id).is_err() {
                    v.bucket_errors.insert(bucket.clone(), BACKING.into());
                }
                buckets.insert(bucket.clone());
                v.principals.push(NavOverlayPrincipalRowV2 {
                    route_id: rid.clone(),
                    ethereum_chain_id: route.ethereum_chain_id,
                    handoff_controller: if route.native_only() {
                        "00".repeat(20)
                    } else {
                        route.handoff_controller.clone()
                    },
                    settlement_asset_id: route.settlement_asset_id.clone(),
                    series_id: s.asset_id.clone(),
                    bucket_id: bucket.clone(),
                    credit_height: t,
                    last_principal_update_height: s.last_principal_update_height,
                    remaining_atoms: n,
                    value_nav_units: convert(l, nav, &route.settlement_asset_id, n)?.0,
                });
            }
        }
    }
    // Freeze independent results, including failures. Selecting a later
    // base may remove every row relying on a particular bucket.
    for id in &buckets {
        if let Some(result) = native_solana_backing(l, &nav.asset_id, id, h, context.orchard) {
            if let Err(e) = result {
                v.bucket_errors.insert(id.clone(), e.0.into());
            }
            continue;
        }
        let result = index
            .checks
            .entry(id.clone())
            .or_insert_with(|| index.backing.bucket(l, id, h, context));
        if let Err(e) = result {
            v.bucket_errors.insert(id.clone(), e.0.into());
        }
    }
    v.conflicting_buckets = index
        .backing
        .conflicts
        .iter()
        .filter(|g| conflict(g, &buckets))
        .cloned()
        .collect();
    v.allocations
        .sort_by(|a, b| a.allocation_id.cmp(&b.allocation_id));
    v.principals.sort_by(|a, b| {
        (&a.route_id, &a.series_id, a.credit_height).cmp(&(
            &b.route_id,
            &b.series_id,
            b.credit_height,
        ))
    });
    Ok(v)
}

/// Called on the authenticated parent, before the first operation of any kind.
/// A temporarily ineligible asset must not prevent unrelated blocks.
pub fn checkpoint_nav_cutoff(
    l: &mut LedgerState,
    orchard: &[AssetOrchardAssetBalance],
    height: u64,
    root: &str,
    gate: u64,
) {
    checkpoint_nav_cutoff_with_governance(l, orchard, height, root, gate, None)
}

pub fn checkpoint_nav_cutoff_with_governance(
    l: &mut LedgerState,
    orchard: &[AssetOrchardAssetBalance],
    height: u64,
    root: &str,
    gate: u64,
    governance: Option<&postfiat_types::GovernanceState>,
) {
    if gate == 0 || height < gate {
        return;
    }
    let ancestor = project_nav_parent_with_governance(l, orchard, height, root, gate, governance);
    install_nav_parent(l, ancestor);
}

pub fn project_nav_parent(
    l: &LedgerState,
    orchard: &[AssetOrchardAssetBalance],
    height: u64,
    root: &str,
    gate: u64,
) -> NavCutoffAncestorV1 {
    project_nav_parent_with_governance(l, orchard, height, root, gate, None)
}

pub fn project_nav_parent_with_governance(
    l: &LedgerState,
    orchard: &[AssetOrchardAssetBalance],
    height: u64,
    root: &str,
    gate: u64,
    governance: Option<&postfiat_types::GovernanceState>,
) -> NavCutoffAncestorV1 {
    let mut ancestor = NavCutoffAncestorV1 {
        height,
        ancestor_ledger_root: root.into(),
        ..Default::default()
    };
    let authority = governance.and_then(|g| {
        AssetExecutionCompatibility::strict()
            .with_governance_bindings(g)
            .locked_route_authority(height)
    });
    let mut index = None;
    for nav in &l.nav_assets {
        if nav_profile_for_asset(l, nav)
            .is_none_or(|p| p.verifier_kind != NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)
        {
            continue;
        }
        let view = project_indexed(
            l,
            nav,
            height,
            gate,
            BackingContext { orchard, authority },
            index.get_or_insert_with(|| ParentIndex::new(l)),
        )
        .unwrap_or_else(|e| View {
            error: Some(e.0.into()),
            ..Default::default()
        });
        ancestor.assets.insert(nav.asset_id.clone(), view);
    }
    ancestor
}

/// A live builder may already have speculative transfers in its trial
/// state. Project the immutable, finalized store version instead.
pub fn checkpoint_nav_parent_into(
    parent: &LedgerState,
    trial: &mut LedgerState,
    orchard: &[AssetOrchardAssetBalance],
    height: u64,
    root: &str,
    gate: u64,
) {
    if gate == 0 || height < gate {
        return;
    }
    install_nav_parent(
        trial,
        project_nav_parent(parent, orchard, height, root, gate),
    );
}
pub fn install_nav_parent(l: &mut LedgerState, ancestor: NavCutoffAncestorV1) {
    let height = ancestor.height;
    // The next block cannot finalize expired candidates. Keep the last
    // finalized rows for predecessor verification until rollover.
    let expired_candidates: Vec<_> = l
        .nav_cutoff
        .iter()
        .filter(|(_, s)| {
            s.pinned
                && height.saturating_sub(s.observation_not_after) >= MAX_PRICE_USE_WINDOW
                && l.nav_asset(&s.asset_id)
                    .is_some_and(|a| s.epoch > a.finalized_epoch)
        })
        .map(|(key, _)| key.clone())
        .collect();
    release_rows(l, expired_candidates);
    let expired: Vec<_> = l
        .nav_ancestors
        .iter()
        .filter(|(_, v)| {
            height
                .checked_sub(v.height)
                .is_none_or(|n| n >= MAX_SUBMISSION_LAG_BLOCKS)
        })
        .map(|(k, _)| k.clone())
        .collect();
    for key in expired {
        l.nav_ancestors.remove(&key);
    }
    if !ancestor.assets.is_empty() {
        l.nav_ancestors.insert(height.to_string(), ancestor);
    }
}

fn select(mut view: View, base: u64, h: u64) -> Check<View> {
    if let Some(code) = view.error {
        return Err(err([
            BACKING, HEIGHT, ROW, RECONCILE, STALE, OVERFLOW, UNIT, LOSS,
        ]
        .into_iter()
        .find(|s| *s == code)
        .unwrap_or(INVALID)));
    }
    if view.route_activity && base < h.saturating_sub(101) {
        return Err(err(RECONCILE));
    }
    view.allocations.retain(|r| r.retired_at_height > base);
    view.principals
        .retain(|r| r.ethereum_chain_id == 0 || r.credit_height > base);
    for t in view.allocations.iter().map(|r| r.retired_at_height).chain(
        view.principals
            .iter()
            .filter(|r| r.ethereum_chain_id != 0)
            .map(|r| r.credit_height),
    ) {
        if h.checked_sub(t).ok_or_else(|| err(HEIGHT))? > MAX_PRICE_USE_WINDOW {
            return Err(err("nav_overlay_expired"));
        }
    }
    if view.allocations.len() + view.principals.len() > MAX_OVERLAY_ROWS {
        return Err(err(INTAKE));
    }
    view.allocations.retain(|r| r.value_nav_units != 0);
    view.principals.retain(|r| r.value_nav_units != 0);
    let buckets: BTreeSet<_> = view
        .allocations
        .iter()
        .map(|r| r.bucket_id.clone())
        .chain(view.principals.iter().map(|r| r.bucket_id.clone()))
        .collect();
    for id in &buckets {
        if let Some(code) = view.bucket_errors.get(id) {
            return Err(err([STALE, HEIGHT, ROW, OVERFLOW]
                .into_iter()
                .find(|s| *s == code)
                .unwrap_or(BACKING)));
        }
    }
    if view
        .conflicting_buckets
        .iter()
        .any(|g| conflict(g, &buckets))
    {
        return Err(err(BACKING));
    }
    Ok(view)
}

fn packet_values(p: &NavReservePacket) -> Check<NavReservePublicValuesV1> {
    p.validate().map_err(|_| err(INVALID))?;
    let v = decode_nav_v2(&p.sp1_public_values).map_err(|_| err(INVALID))?;
    if p.asset_id != v.nav_asset_id
        || p.epoch != v.observation_epoch
        || p.proof_profile != v.proof_profile_id
        || p.public_values_schema != v.schema
        || p.observation_not_before != v.observation_not_before
        || p.observation_not_after != v.observation_not_after
        || p.proof_verified_net_assets != v.verified_net_assets
        || p.attestor_root != v.valuation_trust_root
        || p.valuation_unit_id != v.valuation_unit_id
        || p.gross_assets != v.gross_assets
        || p.total_liabilities != v.total_liabilities
        || p.source_manifest_hash != v.source_manifest_hash
        || p.cryptographically_verified_value != v.cryptographically_verified_value
        || p.controlled_value != v.controlled_value
        || p.attested_value != v.attested_value
        || p.source_count != v.source_count
        || p.valuation_trust_counts != v.valuation_trust_counts
        || p.quantity_trust_counts != v.quantity_trust_counts
        || p.source_disclosure_root != v.source_disclosure_root
        || p.quantity_trust_root != v.quantity_trust_root
        || p.sp1_proof_bytes.is_empty()
    {
        return Err(err(INVALID));
    }
    Ok(v)
}

fn predecessor(
    l: &LedgerState,
    nav: &NavTrackedAsset,
    v: &NavReservePublicValuesV1,
    gate: u64,
) -> Check<u64> {
    let regression = || err("nav_overlay_cutoff_regressed");
    if nav.finalized_epoch.checked_add(1) != Some(v.observation_epoch) {
        return Err(err(PREV));
    }
    if gate == 0 || v.observation_not_before < gate - 1 || v.observation_not_after < gate {
        return Err(regression());
    }
    let mut finalized = l
        .nav_reserve_packets
        .iter()
        .filter(|p| p.asset_id == nav.asset_id && p.state == NAV_RESERVE_STATE_FINALIZED);
    if nav.finalized_epoch == 0 {
        if !nav.finalized_reserve_packet_hash.is_empty() || finalized.next().is_some() {
            return Err(err(PREV));
        }
        return Ok(0);
    }
    let mut last = finalized.filter(|p| p.epoch == nav.finalized_epoch);
    let p = last.next().ok_or_else(|| err(PREV))?;
    if last.next().is_some()
        || p.reserve_packet_hash != nav.finalized_reserve_packet_hash
        || p.issuer != nav.issuer
        || p.proof_profile != nav.proof_profile
        || packet_values(p).is_err()
    {
        return Err(err(PREV));
    }
    if p.submitted_at_height >= gate {
        if p.cutoff_snapshot_id.is_none()
            || nav.active_cutoff_snapshot_id != p.cutoff_snapshot_id
            || frozen(l, p).is_err()
        {
            return Err(err(PREV));
        }
        if v.observation_not_before < p.observation_not_before
            || v.observation_not_after <= p.observation_not_after
            || v.observation_not_after < nav.finalized_at_height
        {
            return Err(regression());
        }
    } else if v.observation_not_before < p.observation_not_after {
        return Err(regression());
    }
    Ok(p.consensus_overlay_value)
}

fn row_total(a: &[NavOverlayAllocationRowV2], p: &[NavOverlayPrincipalRowV2]) -> Check<u64> {
    sum(a
        .iter()
        .map(|r| r.value_nav_units)
        .chain(p.iter().map(|r| r.value_nav_units)))
}
fn unit(l: &LedgerState, id: &str) -> Check<u128> {
    10u128
        .checked_pow(
            l.asset_definition(id)
                .ok_or_else(|| err(SUPPLY))?
                .precision
                .into(),
        )
        .ok_or_else(|| err(SUPPLY))
}
fn check_supply(l: &LedgerState, id: &str, s: u64, n: u64) -> Check<()> {
    if s < n
        || l.asset_definition(id)
            .ok_or_else(|| err(SUPPLY))?
            .max_supply
            .is_some_and(|m| s > m)
    {
        return Err(err(SUPPLY));
    }
    Ok(())
}
fn lag(h: u64, sub: u64) -> Check<()> {
    if !sub
        .checked_sub(h)
        .is_some_and(|n| (1..=MAX_SUBMISSION_LAG_BLOCKS).contains(&n))
    {
        return Err(err("nav_cutoff_lag_invalid"));
    }
    Ok(())
}
/// Shared packet builder and validator projection. There is no tip fallback.
pub fn nav_subscription_reserve_overlay_v2(
    l: &LedgerState,
    v: &NavReservePublicValuesV1,
    gate: u64,
    sub: u64,
) -> Check<Snapshot> {
    derive_overlay(l, v, gate, sub, None)
}

fn derive_overlay(
    l: &LedgerState,
    v: &NavReservePublicValuesV1,
    gate: u64,
    sub: u64,
    operation: Option<&NavReserveSubmitOperation>,
) -> Check<Snapshot> {
    let nav = l.nav_asset(&v.nav_asset_id).ok_or_else(|| err(INVALID))?;
    let profile = nav_profile_for_asset(l, nav)
        .filter(|p| {
            p.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
                && p.profile_id == v.proof_profile_id
        })
        .ok_or_else(|| err(INVALID))?;
    let prev = predecessor(l, nav, v, gate)?;
    validate_nav_unit_v2(profile, v, &nav.valuation_unit).map_err(proof_err)?;
    let policy = NavOverlayPolicyV1::live_for_scale(v.valuation_scale).map_err(codec)?;
    let h = v.observation_not_after;
    lag(h, sub)?;
    let ancestor = l
        .nav_ancestors
        .get(&h.to_string())
        .filter(|a| a.height == h)
        .ok_or_else(|| err(INVALID))?;
    let view = select(
        ancestor
            .assets
            .get(&nav.asset_id)
            .cloned()
            .ok_or_else(|| err(INVALID))?,
        v.observation_not_before,
        h,
    )?;
    if v.total_liabilities < view.pending_liabilities {
        return Err(err(RECONCILE));
    }
    let overlay_source_root = nav_overlay_source_root_v2(
        &nav.asset_id,
        &v.valuation_unit_id,
        &view.allocations,
        &view.principals,
    )
    .map_err(codec)?;
    let overlay_value = row_total(&view.allocations, &view.principals)?;
    if let Some(r) = native_pilot(l, &nav.asset_id) {
        if overlay_value != r.settlement_reserve_atoms
            || !view.allocations.is_empty()
            || view.issued_inventory != nav.circulating_supply
            || operation.is_some_and(|o| o.circulating_supply != view.issued_inventory)
        {
            return Err(err(RECONCILE));
        }
    }
    if let Some(op) = operation {
        check_supply(
            l,
            &nav.asset_id,
            op.circulating_supply,
            view.issued_inventory,
        )?;
        let residual = op
            .verified_net_assets
            .checked_sub(overlay_value)
            .ok_or_else(|| err("nav_subscription_overlay_exceeds_assets"))?;
        if residual != v.verified_net_assets {
            return Err(proof_err(NavSp1VerifyError::PublicValuesMismatch));
        }
    }
    let (composite_source_root, total_assets) = nav_reserve_subscription_composite_source_root_v2(
        v,
        &overlay_source_root,
        overlay_value,
        &policy,
        prev,
    )
    .map_err(codec)?;
    Ok(Snapshot {
        asset_id: nav.asset_id.clone(),
        epoch: v.observation_epoch,
        ancestor_ledger_root: ancestor.ancestor_ledger_root.clone(),
        observation_not_before: v.observation_not_before,
        observation_not_after: h,
        counter_origins: view.counter_origins,
        cutoff_issued_inventory: view.issued_inventory,
        verified_net_assets: v.verified_net_assets,
        overlay_value,
        total_assets,
        overlay_source_root,
        overlay_policy_hash: nav_overlay_policy_hash_v1(&policy, h),
        composite_source_root,
        allocations: view.allocations,
        principals: view.principals,
        previous_overlay_value: prev,
        ..Default::default()
    })
}
fn snapshot_id(s: &Snapshot, packet_id: &str) -> Check<String> {
    nav_cutoff_snapshot_id_v1(
        packet_id,
        s.observation_not_before,
        s.observation_not_after,
        &s.ancestor_ledger_root,
        &s.composite_source_root,
        s.circulating_supply,
        s.nav_per_unit,
    )
    .map_err(|_| err(INVALID))
}
fn projection_hash(s: &Snapshot, proof: &[u8]) -> String {
    // The public snapshot ID is fixed by the protocol. Bind the additional
    // cached data independently so it can be checked after archive eviction.
    hash_hex(
        "postfiat.nav_cutoff_projection.v1",
        &serde_json::to_vec(&(
            s.counter_origins,
            s.cutoff_issued_inventory,
            s.previous_overlay_value,
            &s.snapshot_id,
            hash_hex("postfiat.nav_proof.v1", proof),
        ))
        .expect("fixed fields"),
    )
}
#[allow(clippy::too_many_arguments)]
pub(super) fn bind_submission(
    l: &LedgerState,
    genesis: &Genesis,
    nav: &NavTrackedAsset,
    profile: &NavProofProfile,
    op: &NavReserveSubmitOperation,
    h: u64,
    gate: u64,
    v: NavReservePublicValuesV1,
) -> Check<(NavReservePublicValuesV1, Snapshot)> {
    let genesis_hash = genesis_hash(genesis);
    let ctx = NavReserveVerifyContext {
        pftl_genesis_hash: &genesis_hash,
        nav_asset_id: &nav.asset_id,
        proof_profile_id: &profile.profile_id,
        valuation_policy_hash: &profile.valuation_policy_hash,
        source_manifest_hash: &profile.source_manifest_hash,
        valuation_unit_id: &profile.valuation_unit_id,
        observation_epoch: op.epoch,
        current_height: h,
        expected_proof_net_assets: 0,
        packet_source_root: &op.source_root,
        packet_attestor_root: &op.attestor_root,
        subscription_overlay_source_root: None,
        subscription_overlay_value: 0,
    };
    validate_nav_statement(profile, &v, &ctx).map_err(proof_err)?;
    validate_nav_trust(profile, &v, &ctx).map_err(proof_err)?;
    provenance::verify(genesis, op, &v, h)?;
    let mut s = derive_overlay(l, &v, gate, h, Some(op))?;
    if s.composite_source_root != op.source_root {
        return Err(proof_err(NavSp1VerifyError::SourceRootMismatch));
    }
    if op.circulating_supply == 0 {
        if s.overlay_value != 0 || op.nav_per_unit != v.valuation_scale {
            return Err(err(SUPPLY));
        }
    } else if nav_per_unit_floor_with_unit_scale(
        s.total_assets,
        op.circulating_supply,
        unit(l, &nav.asset_id)?,
    )
    .ok()
        != Some(op.nav_per_unit)
        || op.nav_per_unit == 0
    {
        return Err(err("nav_reserve_nav_floor_mismatch"));
    }
    s.circulating_supply = op.circulating_supply;
    s.nav_per_unit = op.nav_per_unit;
    s.reserve_packet_hash = op.reserve_packet_hash.clone();
    let packet_id =
        postfiat_types::nav_reserve_packet_id(&nav.asset_id, op.epoch, &s.reserve_packet_hash)
            .map_err(|_| err(INVALID))?;
    s.snapshot_id = snapshot_id(&s, &packet_id)?;
    s.projection_hash = projection_hash(&s, &op.sp1_proof_bytes);
    s.pinned = true;
    Ok((v, s))
}
fn frozen<'a>(l: &'a LedgerState, p: &NavReservePacket) -> Check<&'a Snapshot> {
    let s = l
        .nav_cutoff
        .get(&p.packet_id)
        .filter(|s| s.pinned)
        .ok_or_else(|| err(INVALID))?;
    let v = packet_values(p)?;
    let policy = NavOverlayPolicyV1::live_for_scale(v.valuation_scale).map_err(|_| err(INVALID))?;
    let root = nav_overlay_source_root_v2(
        &p.asset_id,
        &v.valuation_unit_id,
        &s.allocations,
        &s.principals,
    )
    .map_err(|_| err(INVALID))?;
    let (composite, total) = nav_reserve_subscription_composite_source_root_v2(
        &v,
        &root,
        s.overlay_value,
        &policy,
        s.previous_overlay_value,
    )
    .map_err(|_| err(INVALID))?;
    if s.asset_id != p.asset_id
        || s.epoch != p.epoch
        || s.reserve_packet_hash != p.reserve_packet_hash
        || s.observation_not_before != v.observation_not_before
        || s.observation_not_after != v.observation_not_after
        || s.verified_net_assets != v.verified_net_assets
        || s.overlay_value != p.consensus_overlay_value
        || s.total_assets != total
        || total != p.verified_net_assets
        || s.circulating_supply != p.circulating_supply
        || s.nav_per_unit != p.nav_per_unit
        || s.cutoff_issued_inventory > s.circulating_supply
        || s.composite_source_root != composite
        || composite != p.source_root
        || s.overlay_source_root != root
        || s.overlay_policy_hash != nav_overlay_policy_hash_v1(&policy, v.observation_not_after)
        || row_total(&s.allocations, &s.principals).ok() != Some(s.overlay_value)
        || p.cutoff_snapshot_id.as_ref() != Some(&s.snapshot_id)
        || s.snapshot_id != snapshot_id(s, &p.packet_id)?
        || s.projection_hash != projection_hash(s, &p.sp1_proof_bytes)
    {
        return Err(err(INVALID));
    }
    Ok(s)
}

fn combine(a: Counters, b: Counters, subtract: bool) -> Check<Counters> {
    let mut words = a.amounts();
    for (w, v) in words.iter_mut().zip(b.amounts()) {
        *w = if subtract {
            w.checked_sub(v).ok_or_else(|| err(INVALID))?
        } else {
            w.checked_add(v).ok_or_else(|| err(OVERFLOW))?
        };
    }
    Ok(words.into())
}

fn projected(
    s: &Snapshot,
    current: Counters,
    policy: &NavOverlayPolicyV1,
    u: u128,
    inventory: u64,
    max: Option<u64>,
) -> Check<u64> {
    let d = combine(current, s.counter_origins, true)?;
    let gross = d
        .flow_in
        .checked_add(d.flow_out)
        .ok_or_else(|| err(VOLUME))?;
    if gross > u128::from(policy.max_overlay_epoch_delta_units) {
        return Err(err(VOLUME));
    }
    let net = (d.flow_in as i128)
        .checked_sub(d.flow_out as i128)
        .ok_or_else(|| err(VOLUME))?;
    if net.unsigned_abs() > gross {
        return Err(err(VOLUME));
    }
    if u128::from(s.overlay_value)
        .checked_add(d.credit)
        .is_none_or(|n| n > u128::from(policy.exposure_limit(s.verified_net_assets)))
    {
        return Err(err("nav_overlay_live_limit_exceeded"));
    }
    let supply = u128::from(s.circulating_supply)
        .checked_add(d.shares_added)
        .and_then(|v| v.checked_sub(d.shares_redeemed))
        .and_then(|v| v.checked_sub(d.shares_burned_direct))
        .and_then(|v| u64::try_from(v).ok())
        .ok_or_else(|| err(UNDER))?;
    let available = u128::from(s.total_assets)
        .checked_add(d.credit)
        .and_then(|v| v.checked_sub(d.debit))
        .and_then(|v| u64::try_from(v).ok())
        .ok_or_else(|| err(UNDER))?;
    if supply < inventory
        || max.is_some_and(|n| supply > n)
        || postfiat_types::nav_amount_claim_ceil(supply, s.nav_per_unit, u)
            .map_err(|_| err(UNDER))?
            > available
    {
        return Err(err(UNDER));
    }
    Ok(supply)
}

pub(super) fn date_principal(
    s: &mut postfiat_types::PftlUniswapSourceCustody,
    h: u64,
    amount: u64,
    credit: bool,
) -> Check<()> {
    if amount == 0 {
        return Ok(());
    }
    s.validate_principal(1, h).map_err(|_| err(HEIGHT))?;
    if h == 0 {
        return Err(err(HEIGHT));
    }
    s.principal_by_height
        .retain(|&t, _| h - t <= MAX_PRICE_USE_WINDOW);
    if credit {
        let n = s.principal_by_height.entry(h).or_default();
        *n = sum([*n, amount])?;
    } else {
        let mut left = amount;
        while left > 0 {
            let Some(mut e) = s.principal_by_height.last_entry() else {
                break;
            };
            let take = left.min(*e.get());
            left -= take;
            *e.get_mut() -= take;
            if *e.get() == 0 {
                e.remove();
            }
        }
    }
    s.last_principal_update_height = h;
    Ok(())
}

fn current_lots(l: &LedgerState, id: &str, flow: &Flow) -> Check<(String, BTreeSet<String>)> {
    let mut buckets = BTreeSet::new();
    let mut lots = BTreeMap::new();
    for a in subscriptions(l, id)
        .filter(|a| a.retired_at_height != 0 && a.amount_atoms != a.released_atoms)
    {
        if a.retired_at_height > flow.reconciled_base {
            buckets.insert(a.bucket_id.clone());
        }
        if lots
            .insert(
                a.allocation_id.clone(),
                serde_json::to_vec(a).map_err(|_| err(LOSS))?,
            )
            .is_some()
        {
            return Err(err(LOSS));
        }
    }
    let routes: BTreeMap<_, _> = l
        .pftl_uniswap_routes
        .iter()
        .filter(|r| r.native_nav_asset_id == id)
        .map(|r| (&r.route_id, r))
        .collect();
    let mut totals = BTreeMap::new();
    for s in &l.pftl_uniswap_source_custody {
        let Some(&route) = routes.get(&s.route_id) else {
            continue;
        };
        if s.principal_atoms == 0 {
            continue;
        }
        let total = totals.entry(&s.route_id).or_insert(0);
        *total = sum([*total, s.principal_atoms])?;
        if *total > route.settlement_reserve_atoms {
            return Err(err(LOSS));
        }
        let bucket = &l
            .asset_definition(&s.asset_id)
            .ok_or_else(|| err(LOSS))?
            .source_bucket_id;
        // Folding principal must not remove reliance on a still-unreconciled
        // credit. A previously admitted lot also survives a route pause.
        let prefix = format!("{}:{}:", s.route_id, s.asset_id);
        let tracked = flow
            .unreconciled
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&prefix));
        if route.native_only()
            || tracked
            || ((eligible(route) || flow.backing_expiry.contains_key(bucket))
                && s.principal_by_height
                    .keys()
                    .next_back()
                    .is_some_and(|&t| t > flow.reconciled_base))
        {
            pftl_source_asset_check(l, route, &s.asset_id).map_err(|_| err(LOSS))?;
            buckets.insert(bucket.clone());
        }
        let body = serde_json::to_vec(&(
            &route.handoff_controller,
            route.ethereum_chain_id,
            &route.settlement_asset_id,
            bucket,
            s.principal_atoms,
            &s.principal_by_height,
            s.last_principal_update_height,
        ))
        .map_err(|_| err(LOSS))?;
        if lots
            .insert(format!("{}:{}", s.route_id, s.asset_id), body)
            .is_some()
        {
            return Err(err(LOSS));
        }
    }
    Ok((
        hash_hex(
            "postfiat.nav_live_custody.v1",
            &serde_json::to_vec(&lots).map_err(|_| err(LOSS))?,
        ),
        buckets,
    ))
}

// Only the gated native pilot can count a finalized Solana deposit. Solana
// commits the evidence on the receipt itself (no Arc deposit record). Rebuild
// each receipt and match its remaining supply allocation after withdrawals.
fn native_solana_backing(
    l: &LedgerState,
    id: &str,
    bucket: &str,
    h: u64,
    orchard: &[AssetOrchardAssetBalance],
) -> Option<Check<u64>> {
    use postfiat_types::{solana_exit::TESTNET, SOLANA_DEPOSIT_PROOF};
    let b = l.vault_bridge_bucket(bucket)?;
    if b.source_domain != TESTNET.domain || b.asset_id != TESTNET.family {
        return None;
    }
    let mut routes = l
        .pftl_uniswap_routes
        .iter()
        .filter(|r| r.native_nav_asset_id == id);
    let r = routes.next()?;
    if !r.native_only() || routes.next().is_some() || r.settlement_asset_id != b.asset_id {
        return None;
    }
    Some((|| {
        let chain = postfiat_types::solana_exit::TESTNET_CHAIN;
        let series = postfiat_types::solana_source_series_id(chain, &b.asset_id, bucket);
        pftl_source_asset_check(l, r, &series)?;
        if !l
            .pftl_uniswap_source_custody
            .iter()
            .any(|s| s.route_id == r.route_id && s.asset_id == series && s.principal_atoms > 0)
            || b.validate().is_err()
            || b.last_updated_height > h
            || b.nav_subscription_allocations_atoms != 0
            || b.other_allocations_atoms != 0
            || b.allocated_atoms().map_err(|_| err(BACKING))? > b.counted_value_atoms
        {
            return Err(err(BACKING));
        }
        let client = l
            .solana_clients()
            .find(|c| c.profile.profile_hash().ok().as_ref() == Some(&b.policy_hash))
            .ok_or_else(|| err(BACKING))?;
        let p = &client.profile;
        if p.source_domain() != TESTNET.domain
            || p.asset_id != TESTNET.family
            || p.verifier_kind != SOLANA_DEPOSIT_PROOF
            || h >= p.expires_at_height
            || l.solana_route_superseded(p)
            || h < p.activation_height
        {
            return Err(err(BACKING));
        }
        let mut claims = BTreeMap::new();
        for a in l
            .vault_bridge_allocations
            .iter()
            .filter(|a| a.bucket_id == bucket)
        {
            if a.validate_for_chain(chain).is_err()
                || a.asset_id != b.asset_id
                || a.purpose != VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY
                || a.consumer_id != format!("vault_bridge_deposit_claim:{}", a.receipt_id)
                || claims.insert(&a.receipt_id, a).is_some()
            {
                return Err(err(BACKING));
            }
        }
        let mut deposits = BTreeSet::new();
        let mut total = 0;
        let mut gross = 0;
        let mut horizon = p.expires_at_height - 1;
        for row in l
            .vault_bridge_receipts
            .iter()
            .filter(|a| a.bucket_id == bucket)
        {
            let e = row
                .solana_deposit_evidence
                .as_ref()
                .ok_or_else(|| err(BACKING))?;
            let a = claims.remove(&row.receipt_id).ok_or_else(|| err(BACKING))?;
            if !deposits.insert(&e.deposit_id)
                || client.exclusions.contains_key(&e.deposit_id)
                || e.program_id != p.vault_address
                || row.created_at_height < p.activation_height
                || row.counted_at_height > h
                || row.counted_at_height != row.created_at_height
                || row.finalized_at_height != row.created_at_height
                || row.haircut_bps != 0
                || a.created_at_height != row.created_at_height
                || a.amount_atoms != row.amount_atoms
                || row.validate_for_chain(chain).is_err()
            {
                return Err(err(BACKING));
            }
            let mut expected =
                VaultBridgeReceipt::from_solana(chain, p, e.clone(), row.created_at_height)
                    .map_err(|_| err(BACKING))?;
            expected.status = VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.into();
            expected.counted_at_height = row.created_at_height;
            expected.finalized_at_height = row.created_at_height;
            expected.counted_value_atoms = row.amount_atoms;
            expected.allocated_value_atoms = row.amount_atoms;
            if &expected != row {
                return Err(err(BACKING));
            }
            if a.released_atoms < a.amount_atoms && p.max_snapshot_age_blocks > 0 {
                horizon = horizon.min(
                    row.created_at_height
                        .saturating_add(p.max_snapshot_age_blocks),
                );
            }
            gross = sum([gross, row.amount_atoms])?;
            total = sum([
                total,
                a.amount_atoms
                    .checked_sub(a.released_atoms)
                    .ok_or_else(|| err(BACKING))?,
            ])?;
        }
        if !claims.is_empty()
            || gross != b.gross_receipt_atoms
            || total != b.counted_value_atoms
            || total == 0
        {
            return Err(err(BACKING));
        }
        capacity(l, b, orchard)?;
        if h > horizon {
            return Err(err(STALE));
        }
        Ok(horizon)
    })())
}

fn verified_expiry(
    l: &LedgerState,
    asset: &str,
    buckets: &BTreeSet<String>,
    h: u64,
    context: BackingContext<'_>,
) -> Check<BTreeMap<String, u64>> {
    if buckets.len() == 1 {
        let bucket = buckets.first().unwrap();
        if let Some(result) = native_solana_backing(l, asset, bucket, h, context.orchard) {
            return result
                .map(|end| BTreeMap::from([(bucket.clone(), end)]))
                .map_err(|_| err(LOSS));
        }
    }
    backing(l, buckets, h, context).map_err(|e| if e.0 == STALE { e } else { err(LOSS) })
}

fn continuing(
    l: &LedgerState,
    id: &str,
    flow: &Flow,
    h: u64,
    context: BackingContext<'_>,
) -> Check<(String, BTreeMap<String, u64>)> {
    let (root, buckets) = current_lots(l, id, flow)?;
    if !flow.backing_commitment.is_empty() && flow.backing_commitment != root {
        return Err(err(LOSS));
    }
    let expiry = verified_expiry(l, id, &buckets, h, context)?;
    if !flow.backing_commitment.is_empty()
        && flow
            .backing_expiry
            .iter()
            .any(|(k, v)| expiry.get(k) < Some(v))
    {
        return Err(err(LOSS));
    }
    Ok((root, expiry))
}
fn window(s: &Snapshot, h: u64, age: u64) -> Check<()> {
    let elapsed = h
        .checked_sub(s.observation_not_after)
        .ok_or_else(|| err(INVALID))?;
    if elapsed > MAX_PRICE_USE_WINDOW {
        return Err(err("nav_price_window_expired"));
    }
    if age > 0 && elapsed > age {
        return Err(err("nav_reserve_observation_stale"));
    }
    Ok(())
}
fn supply(
    l: &LedgerState,
    nav: &NavTrackedAsset,
    s: &Snapshot,
    c: Counters,
    inventory: u64,
) -> Check<u64> {
    let policy = NavOverlayPolicyV1::live_for_scale(scale(&nav.valuation_unit)?).map_err(codec)?;
    projected(
        s,
        c,
        &policy,
        unit(l, &nav.asset_id)?,
        inventory,
        l.asset_definition(&nav.asset_id)
            .ok_or_else(|| err(SUPPLY))?
            .max_supply,
    )
}

pub(super) fn finalize(
    l: &mut LedgerState,
    nav: &NavTrackedAsset,
    profile: &NavProofProfile,
    packet_id: &str,
    h: u64,
    gate: u64,
    context: BackingContext<'_>,
) -> Check<u64> {
    let p = l
        .nav_reserve_packets
        .iter()
        .find(|p| p.packet_id == packet_id)
        .ok_or_else(|| err(INVALID))?;
    if p.proof_profile != nav.proof_profile || p.submitted_at_height > h {
        return Err(err(INVALID));
    }
    let v = packet_values(p)?;
    lag(v.observation_not_after, p.submitted_at_height).map_err(|_| err(INVALID))?;
    let prev = predecessor(l, nav, &v, gate)?;
    if h.saturating_sub(v.observation_not_after) > MAX_PRICE_USE_WINDOW {
        return Err(err("nav_price_window_expired"));
    }
    let s = frozen(l, p)?;
    if s.previous_overlay_value != prev {
        return Err(err(INVALID));
    }
    validate_nav_unit_v2(profile, &v, &nav.valuation_unit).map_err(proof_err)?;
    window(s, h, profile.max_snapshot_age_blocks)?;
    let id = &nav.asset_id;
    let mut flow = l.nav_flow.get(id).cloned().unwrap_or_default();
    if flow.impaired {
        if s.observation_not_before < flow.impaired_at_height
            || nav.halted
            || flow.backing_expiry.keys().any(|id| {
                l.vault_bridge_bucket(id).is_none_or(|b| {
                    b.status != VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
                        || b.impairment_factor_bps != 10_000
                })
            })
        {
            return Err(err(LOSS));
        }
        // An authorized unhalt and a new proof covering the incident permit
        // a repaired custody projection. Recheck all evidence below.
        flow.backing_commitment.clear();
    }
    flow.reconciled_base = s.observation_not_before;
    flow.reconciled_cutoff = s.observation_not_after;
    flow.unreconciled
        .retain(|_, (t, _)| *t > flow.reconciled_base);
    // Reconcile the commitment to all custody, but require fresh evidence
    // only for surviving lots outside this packet's authenticated base.
    let (root, buckets) = current_lots(l, id, &flow)?;
    if !flow.backing_commitment.is_empty() && flow.backing_commitment != root {
        return Err(err(LOSS));
    }
    let expiry = verified_expiry(l, id, &buckets, h, context)?;
    if !flow.backing_commitment.is_empty()
        && expiry
            .iter()
            .any(|(k, v)| flow.backing_expiry.get(k) > Some(v))
    {
        return Err(err(LOSS));
    }
    flow.backing_expiry = expiry;
    flow.backing_commitment = root;
    let live = supply(l, nav, s, flow.counters, issued(l, id, context.orchard)?)?;
    flow.impaired = false;
    let retired: Vec<_> = l
        .nav_cutoff
        .iter()
        .filter(|(k, r)| {
            r.asset_id == *id && k.as_str() != packet_id && r.epoch <= s.epoch && r.pinned
        })
        .map(|(k, _)| k.clone())
        .collect();
    release_rows(l, retired);
    l.nav_flow.insert(id.clone(), flow);
    Ok(live)
}

fn release_rows(l: &mut LedgerState, keys: Vec<String>) {
    for k in keys {
        if let Some(r) = l.nav_cutoff.get_mut(&k) {
            r.pinned = false;
            r.allocations.clear();
            r.principals.clear();
        }
    }
}

fn active<'a>(
    l: &'a LedgerState,
    nav: &NavTrackedAsset,
    h: u64,
    gate: u64,
    context: BackingContext<'_>,
) -> Check<Option<&'a Snapshot>> {
    let id = &nav.asset_id;
    let Some(profile) = nav_profile_for_asset(l, nav)
        .filter(|p| p.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)
    else {
        return Ok(None);
    };
    let p = l
        .nav_reserve_packet(id, nav.finalized_epoch, &nav.finalized_reserve_packet_hash)
        .ok_or_else(|| err(RESUBMIT))?;
    if p.submitted_at_height < gate {
        return Err(err(RESUBMIT));
    }
    if p.state != NAV_RESERVE_STATE_FINALIZED
        || p.issuer != nav.issuer
        || p.proof_profile != profile.profile_id
        || p.nav_per_unit != nav.nav_per_unit
        || h < nav.finalized_at_height
        || nav.finalized_at_height < p.submitted_at_height
    {
        return Err(err(INVALID));
    }
    if l.nav_flow.get(id).is_some_and(|f| f.impaired) {
        return Err(err(LOSS));
    }
    ensure_nav_asset_live_for_epoch(l, nav, p.epoch, &p.reserve_packet_hash, h)?;
    let s = frozen(l, p)?;
    if nav.active_cutoff_snapshot_id != p.cutoff_snapshot_id {
        return Err(err(INVALID));
    }
    if p.valuation_unit_id != profile.valuation_unit_id
        || p.source_manifest_hash != profile.source_manifest_hash
        || postfiat_types::nav_reserve_valuation_unit_id(&nav.valuation_unit).as_ref()
            != Ok(&profile.valuation_unit_id)
    {
        return Err(err(INVALID));
    }
    window(s, h, profile.max_snapshot_age_blocks)?;
    let f = l.nav_flow.get(id).ok_or_else(|| err(INVALID))?;
    if f.backing_commitment.is_empty() {
        return Err(err(LOSS));
    }
    if f.reconciled_base != s.observation_not_before
        || f.reconciled_cutoff != s.observation_not_after
    {
        return Err(err(INVALID));
    }
    continuing(l, id, f, h, context)?;
    if supply(l, nav, s, f.counters, issued(l, id, context.orchard)?)? != nav.circulating_supply {
        return Err(err(RECONCILE));
    }
    Ok(Some(s))
}

fn admit(
    f: &mut Flow,
    key: String,
    h: u64,
    atoms: u64,
    credit: u64,
    v: u64,
    minimum: u64,
) -> Check<()> {
    if credit < minimum.checked_mul(v).ok_or_else(|| err(OVERFLOW))?
        || (f.unreconciled.len() >= MAX_OVERLAY_ROWS && !f.unreconciled.contains_key(&key))
    {
        return Err(err(INTAKE));
    }
    let lot = f.unreconciled.entry(key).or_insert((h, 0));
    if lot.0 != h {
        return Err(err(RECONCILE));
    }
    lot.1 = sum([lot.1, atoms])?;
    Ok(())
}
fn consume(f: &mut Flow, prefix: &str, mut atoms: u64) {
    // Retain provenance after compaction. The portion in excess of tracked
    // lots comes from the reconciled opening balance.
    let mut keys: Vec<_> = f
        .unreconciled
        .iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .map(|(k, (h, _))| (*h, k.clone()))
        .collect();
    keys.sort_unstable();
    for (_, key) in keys.into_iter().rev() {
        let Some((_, n)) = f.unreconciled.get_mut(&key) else {
            continue;
        };
        let take = atoms.min(*n);
        *n -= take;
        atoms -= take;
        if *n == 0 {
            f.unreconciled.remove(&key);
        }
        if atoms == 0 {
            break;
        }
    }
}

fn claim(l: &LedgerState, nav: &NavTrackedAsset, qty: u64) -> Check<u64> {
    postfiat_types::nav_amount_claim_ceil(qty, nav.nav_per_unit, unit(l, &nav.asset_id)?)
        .map_err(|_| err(OVERFLOW))
}

fn route_guard(
    l: &LedgerState,
    route: &PftlUniswapConsensusRouteState,
    nav: &NavTrackedAsset,
    h: u64,
) -> Check<()> {
    let p = &route
        .v2
        .as_ref()
        .ok_or_else(|| err(BACKING))?
        .primary_market_policy;
    if p.pricing_nav_epoch != nav.finalized_epoch
        || p.pricing_reserve_packet_hash != nav.finalized_reserve_packet_hash
        || h < p.valid_from_height
        || h > p.expires_at_height
    {
        return Err(err("pftl_uniswap_pricing_binding_mismatch"));
    }
    ensure_pftl_uniswap_policy_pricing_fresh(nav, p.max_nav_age_blocks, h)?;
    pftl_uniswap_pricing_nav_asset(l, route, h)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_flow(
    l: &mut LedgerState,
    nav: &NavTrackedAsset,
    s: &Snapshot,
    mut f: Flow,
    d: Counters,
    h: u64,
    context: BackingContext<'_>,
    inventory: u64,
) -> Check<()> {
    f.counters = combine(f.counters, d, false)?;
    let live = supply(l, nav, s, f.counters, inventory)?;
    // A priced write moves custody or retires an existing allocation. It
    // cannot change deposit evidence or receipt terms checked by active().
    let (root, buckets) = current_lots(l, &nav.asset_id, &f)?;
    if buckets.iter().any(|id| !f.backing_expiry.contains_key(id)) {
        f.backing_expiry = verified_expiry(l, &nav.asset_id, &buckets, h, context)?;
    } else {
        f.backing_expiry.retain(|k, _| buckets.contains(k));
        for id in &buckets {
            capacity(
                l,
                l.vault_bridge_bucket(id).ok_or_else(|| err(LOSS))?,
                context.orchard,
            )?;
        }
    }
    f.backing_commitment = root;
    l.nav_asset_mut(&nav.asset_id)
        .ok_or_else(|| err(INVALID))?
        .circulating_supply = live;
    l.nav_flow.insert(nav.asset_id.clone(), f);
    Ok(())
}

use AssetTransactionOperation as Op;
fn priced<'a>(
    l: &'a LedgerState,
    op: &'a Op,
) -> Option<(&'a str, Option<&'a PftlUniswapConsensusRouteState>)> {
    let rid = match op {
        Op::NavMintAtNav(o) => return Some((&o.asset_id, None)),
        Op::NavRedeemAtNav(o) => return Some((&o.asset_id, None)),
        Op::PftlUniswapPrimarySubscribe(o) => &o.route_id,
        Op::PftlUniswapPrimarySubscribeV2(o) => &o.route_id,
        Op::PftlUniswapPrimaryRedeem(o) => &o.route_id,
        Op::PftlUniswapRedemptionFund(o) => &o.route_id,
        _ => return None,
    };
    let route = l.pftl_uniswap_route(rid)?;
    Some((&route.native_nav_asset_id, Some(route)))
}

pub(super) fn governed(l: &LedgerState, nav: &NavTrackedAsset) -> bool {
    nav_profile_for_asset(l, nav)
        .is_some_and(|p| p.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)
}

pub(super) fn requires_overlay(l: &LedgerState, op: &Op) -> bool {
    let id = match op {
        Op::VaultBridgeNavSubscriptionAllocate(o) => &o.nav_asset_id,
        Op::NavReserveSubmit(o) => &o.asset_id,
        Op::NavReserveAttest(o) => &o.asset_id,
        Op::NavReserveChallenge(o) => &o.asset_id,
        Op::NavEpochFinalize(o) => &o.asset_id,
        Op::PftlUniswapRouteEpochAdvance(o) => {
            let Some(r) = l.pftl_uniswap_route(&o.route_id) else {
                return false;
            };
            &r.native_nav_asset_id
        }
        _ => {
            let Some((id, _)) = priced(l, op) else {
                return false;
            };
            id
        }
    };
    l.nav_asset(id).is_some_and(|nav| governed(l, nav))
}

/// Validate the old pin before quoting, so a disabled or expired price
/// cannot be masked by a downstream escrow, inventory or route error.
pub(super) fn prepare<'a>(
    before: &'a LedgerState,
    op: &Op,
    h: u64,
    gate: u64,
    context: BackingContext<'_>,
) -> Check<Option<&'a Snapshot>> {
    // Avoid holding cash if already-known backing or price expiry
    // prevents settlement in the very next block.
    if let Op::PftlUniswapOrderReserve(o) = op {
        if let Some(r) = before
            .pftl_uniswap_route(&o.route_id)
            .filter(|r| r.native_only())
        {
            let nav = before
                .nav_asset(&r.native_nav_asset_id)
                .ok_or_else(|| err(INVALID))?;
            active(before, nav, h.saturating_add(1), gate, context)?;
        }
    }
    let Some((id, route)) = priced(before, op) else {
        return Ok(None);
    };
    let nav = before
        .nav_asset(id)
        .ok_or_else(|| err("missing_nav_asset"))?;
    if matches!(op, Op::PftlUniswapPrimaryRedeem(_))
        && route.is_some_and(|r| native_return(before, r, h))
    {
        return Ok(None);
    }
    let candidate = active(before, nav, h, gate, context)?;
    if candidate.is_some() {
        if let Some(route) = route {
            route_guard(before, route, nav, h)?;
        }
    }
    Ok(candidate)
}

// A cost return can exceed today's NAV. Account for the actual outflow
// without requiring the old price to cover the owner's subordinated balance.
// The next proof must use a cutoff after retirement with zero inventory.
fn native_outflow(
    after: &mut LedgerState,
    prior: &PftlUniswapConsensusRouteState,
    h: u64,
    retiring: bool,
) -> Check<()> {
    let id = &prior.native_nav_asset_id;
    let Some(mut flow) = after.nav_flow.get(id).cloned() else {
        return Ok(());
    };
    let next = after
        .pftl_uniswap_route(&prior.route_id)
        .ok_or_else(|| err(INVALID))?;
    let debit = prior
        .settlement_reserve_atoms
        .checked_sub(next.settlement_reserve_atoms)
        .ok_or_else(|| err(UNDER))?;
    let shares = if retiring {
        prior
            .v2
            .as_ref()
            .and_then(|v| v.locked_owner_atoms)
            .ok_or_else(|| err(INVALID))?
    } else {
        prior.authorized_valid_supply_atoms
    };
    flow.counters = combine(
        flow.counters,
        Counters {
            debit: debit.into(),
            flow_out: debit.into(),
            shares_redeemed: shares.into(),
            ..Default::default()
        },
        false,
    )?;
    consume(&mut flow, &format!("{}:", prior.route_id), debit);
    if retiring {
        flow.reserve_updates.remove(&prior.route_id);
        flow.backing_expiry.clear();
    } else {
        flow.reserve_updates.insert(prior.route_id.clone(), h);
    }
    // An impaired source cannot veto a refund. Keep the old commitment on
    // error so pricing stays blocked until the custody can be reconciled.
    if let Ok((root, _)) = current_lots(after, id, &flow) {
        flow.backing_commitment = root;
    }
    after.nav_flow.insert(id.clone(), flow);
    Ok(())
}

/// Public writes run against the transaction's existing trial ledger. Compute
/// quantities from both sides of the write, before it can be committed.
pub(super) fn account(
    before: &LedgerState,
    after: &mut LedgerState,
    op: &Op,
    h: u64,
    price: Option<&Snapshot>,
    context: BackingContext<'_>,
) -> Check<()> {
    if matches!(
        op,
        Op::VaultBridgeNavSubscriptionAllocate(_)
            | Op::VaultBridgeRedeemSettle(_)
            | Op::VaultBridgeDepositClaim(_)
    ) {
        let released: BTreeMap<_, _> = before
            .vault_bridge_allocations
            .iter()
            .map(|a| (&a.allocation_id, a.released_atoms))
            .collect();
        for a in after.vault_bridge_allocations.iter_mut().filter(|a| {
            a.released_atoms != 0 && a.purpose == VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY
        }) {
            if released
                .get(&a.allocation_id)
                .is_none_or(|&old| old < a.released_atoms)
            {
                a.last_release_height = h;
            }
        }
    }
    if let Op::PftlUniswapRouteEpochAdvance(o) = op {
        if let Some(r) = before
            .pftl_uniswap_route(&o.route_id)
            .filter(|r| r.native_only())
        {
            if o.settlement_source_asset_ids
                .as_ref()
                .is_some_and(Vec::is_empty)
            {
                return native_outflow(after, r, h, true);
            }
        }
    }
    let Some((id, route)) = priced(before, op) else {
        return dispositions(before, after, op, h, context);
    };
    let nav = before.nav_asset(id).ok_or_else(|| err(INVALID))?;
    let Some(s) = price else {
        if let (Op::PftlUniswapPrimaryRedeem(_), Some(r)) = (op, route) {
            if native_return(before, r, h) {
                return native_outflow(after, r, h, false);
            }
        }
        return Ok(());
    };
    let mut f = before
        .nav_flow
        .get(id)
        .cloned()
        .ok_or_else(|| err(INVALID))?;
    let mut d = Counters::default();
    let v = scale(&nav.valuation_unit)?;
    if let Some(r) = route {
        let next = after
            .pftl_uniswap_route(&r.route_id)
            .ok_or_else(|| err(INVALID))?;
        let live = after
            .nav_asset(id)
            .ok_or_else(|| err(INVALID))?
            .circulating_supply;
        let atoms = next
            .settlement_reserve_atoms
            .abs_diff(r.settlement_reserve_atoms);
        let shares = live.abs_diff(nav.circulating_supply);
        let (floor, ceil) = convert(before, nav, &r.settlement_asset_id, atoms)?;
        let volume = ceil.max(claim(before, nav, shares)?);
        f.reserve_updates.insert(r.route_id.clone(), h);
        if let Op::PftlUniswapPrimaryRedeem(o) = op {
            d.debit = ceil.into();
            d.flow_out = volume.into();
            d.shares_redeemed = shares.into();
            if let Some(series) = &o.settlement_source_asset_id {
                consume(&mut f, &format!("{}:{series}:", r.route_id), atoms);
            }
        } else {
            let prior: BTreeMap<_, _> = before
                .pftl_uniswap_source_custody
                .iter()
                .filter(|s| s.route_id == r.route_id)
                .map(|s| (&s.asset_id, s.principal_atoms))
                .collect();
            let source = after
                .pftl_uniswap_source_custody
                .iter()
                .find(|a| {
                    a.route_id == r.route_id
                        && atoms != 0
                        && prior
                            .get(&a.asset_id)
                            .is_some_and(|&n| a.principal_atoms.checked_sub(n) == Some(atoms))
                })
                .ok_or_else(|| err(BACKING))?;
            admit(
                &mut f,
                format!("{}:{}:{h}", r.route_id, source.asset_id),
                h,
                atoms,
                floor,
                v,
                // One paid unit in the internal pilot.
                if r.native_only() {
                    1
                } else {
                    MIN_INTAKE_WHOLE_UNITS
                },
            )?;
            d.credit = floor.into();
            d.flow_in = volume.into();
            d.shares_added = shares.into();
        }
    } else if let Op::NavMintAtNav(o) = op {
        let mut volume = claim(before, nav, o.amount)?;
        if o.has_vault_bridge_settlement() {
            let a = after
                .vault_bridge_allocation(&o.settlement_allocation_id)
                .filter(|a| a.retired_at_height == h)
                .ok_or_else(|| err(BACKING))?;
            let (floor, ceil) = convert(before, nav, &a.asset_id, a.amount_atoms)?;
            admit(
                &mut f,
                a.allocation_id.clone(),
                h,
                a.amount_atoms,
                floor,
                v,
                MIN_INTAKE_WHOLE_UNITS,
            )?;
            d.credit = floor.into();
            volume = volume.max(ceil);
        }
        d.flow_in = volume.into();
    } else if let Op::NavRedeemAtNav(o) = op {
        let old: BTreeSet<_> = before
            .nav_redemptions
            .iter()
            .map(|r| &r.redemption_id)
            .collect();
        let r = after
            .nav_redemptions
            .iter()
            .find(|r| r.asset_id == id && !old.contains(&r.redemption_id))
            .ok_or_else(|| err(RECONCILE))?;
        d.shares_burned_direct = o.amount.into();
        d.debit = r.redemption_claim.into();
        d.flow_out = d.debit.max(claim(before, nav, o.amount)?.into());
    }
    let n = issued(after, id, context.orchard)?;
    apply_flow(after, nav, s, f, d, h, context, n)
}

// Determine dependencies without validating custody. An impaired asset must
// remain discoverable for recovery, and cannot veto another bucket's writes.
fn affected_nav(l: &LedgerState, bucket: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for (id, flow) in l.nav_flow.iter() {
        if flow.backing_expiry.contains_key(bucket) {
            ids.insert(id.clone());
        }
    }
    for (_, s) in l.nav_cutoff.iter() {
        if s.pinned
            && (s.allocations.iter().any(|a| a.bucket_id == bucket)
                || s.principals.iter().any(|p| p.bucket_id == bucket))
        {
            ids.insert(s.asset_id.clone());
        }
    }
    ids
}

fn impair(l: &mut LedgerState, id: &str, h: u64) {
    let f = l.nav_flow.entry(id.to_owned()).or_default();
    f.impaired = true;
    f.impaired_at_height = h;
    if let Some(nav) = l.nav_asset_mut(id) {
        nav.halted = true;
        nav.halt_reason = LOSS.into();
    }
}

fn dispositions(
    before: &LedgerState,
    after: &mut LedgerState,
    op: &Op,
    h: u64,
    context: BackingContext<'_>,
) -> Check<()> {
    match op {
        Op::NavRedeemSettle(o) if o.has_vault_bridge_settlement() => {
            let Some(mut f) = before.nav_flow.get(&o.asset_id).cloned() else {
                return Ok(());
            };
            let a = after
                .vault_bridge_allocation(&o.settlement_allocation_id)
                .ok_or_else(|| err(RECONCILE))?;
            let old = before
                .vault_bridge_allocation(&a.allocation_id)
                .ok_or_else(|| err(RECONCILE))?;
            let released = a
                .released_atoms
                .checked_sub(old.released_atoms)
                .ok_or_else(|| err(RECONCILE))?;
            consume(&mut f, &a.allocation_id, released);
            let valid = current_lots(before, &o.asset_id, &f)
                .is_ok_and(|(root, _)| root == f.backing_commitment);
            if let Ok((root, buckets)) = current_lots(after, &o.asset_id, &f) {
                if valid {
                    f.backing_commitment = root;
                    f.backing_expiry.retain(|id, _| buckets.contains(id));
                    after.nav_flow.insert(o.asset_id.clone(), f);
                    return Ok(());
                }
            }
            impair(after, &o.asset_id, h);
        }
        Op::VaultBridgeBucketImpair(_)
        | Op::VaultBridgeRedeemSettle(_)
        | Op::VaultBridgeDepositClaim(_)
        | Op::VaultBridgeReceiptCount(_) => {
            let bucket = match op {
                Op::VaultBridgeBucketImpair(o) => o.bucket_id.clone(),
                Op::VaultBridgeRedeemSettle(o) => after
                    .vault_bridge_redemption(&o.redemption_id)
                    .ok_or_else(|| err(RECONCILE))?
                    .bucket_id
                    .clone(),
                Op::VaultBridgeDepositClaim(o) => {
                    let d = after
                        .vault_bridge_deposit(&o.asset_id, &o.evidence_root)
                        .ok_or_else(|| err(RECONCILE))?;
                    vault_bridge_bucket_id(&d.asset_id, &d.evidence.source_domain(), &d.policy_hash)
                        .map_err(|_| err(RECONCILE))?
                }
                Op::VaultBridgeReceiptCount(o) => after
                    .vault_bridge_receipt(&o.receipt_id)
                    .ok_or_else(|| err(RECONCILE))?
                    .bucket_id
                    .clone(),
                _ => unreachable!(),
            };
            let ids = affected_nav(before, &bucket);
            if ids.is_empty() {
                return Ok(());
            }
            let Some(old) = before.vault_bridge_bucket(&bucket) else {
                return Ok(());
            };
            let new = after
                .vault_bridge_bucket(&bucket)
                .ok_or_else(|| err(RECONCILE))?;
            let settled = match op {
                Op::VaultBridgeRedeemSettle(o) => o.settled_atoms,
                _ => 0,
            };
            let mut adverse = new.impairment_factor_bps < old.impairment_factor_bps
                || (old.status == VAULT_BRIDGE_BUCKET_STATUS_ACTIVE && new.status != old.status)
                || new.counted_value_atoms < old.counted_value_atoms.saturating_sub(settled);
            let ingress = matches!(
                op,
                Op::VaultBridgeDepositClaim(_) | Op::VaultBridgeReceiptCount(_)
            );
            if ingress || settled > 0 {
                let buckets = BTreeSet::from([bucket.clone()]);
                let horizon = |ledger: &LedgerState| {
                    ids.iter()
                        .find_map(|id| {
                            native_solana_backing(ledger, id, &bucket, h, context.orchard)
                        })
                        .map(|r| r.map(|end| BTreeMap::from([(bucket.clone(), end)])))
                        .unwrap_or_else(|| backing(ledger, &buckets, h, context))
                        .ok()
                        .and_then(|m| m.get(&bucket).copied())
                };
                let prior = horizon(before);
                let next = horizon(after);
                // Invalid pre-state cannot veto ingress or settlement.
                if prior.is_some() {
                    if ingress && (adverse || next < prior) {
                        return Err(err(BACKING));
                    }
                    adverse |= next.is_none();
                }
                if let Some(horizon) = next {
                    for id in &ids {
                        if let Some(f) = after.nav_flow.get_mut(id) {
                            if let Some(expiry) = f.backing_expiry.get_mut(&bucket) {
                                *expiry = horizon;
                            }
                        }
                    }
                }
            }
            if adverse {
                for id in ids {
                    impair(after, &id, h);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn private_guard(
    genesis: Option<&Genesis>,
    l: &LedgerState,
    route: &PftlUniswapConsensusRouteState,
    h: u64,
    c: AssetExecutionRules<'_>,
    orchard: &[AssetOrchardAssetBalance],
    issue: bool,
) -> Check<Option<Snapshot>> {
    let c = genesis.map_or(c, |g| c.with_nav_genesis(g));
    if !c.navcoin_overlay_guardrails_v1_active(h) {
        return Ok(None);
    }
    let nav = l
        .nav_asset(&route.native_nav_asset_id)
        .ok_or_else(|| err(INVALID))?;
    if !governed(l, nav) {
        return Ok(None);
    }
    if !c.bridge_quorum_policy_v2_active(h)
        || !c.bridge_cancel_v2_active(h)
        || !c.navcoin_valuation_scale_v1_active(h)
        || !c.navcoin_vault_safety_v1_active(h)
    {
        return Err(err(postfiat_types::BRIDGE_GUARDRAIL_PREREQUISITE_MISSING));
    }
    let s = active(
        l,
        nav,
        h,
        c.navcoin_overlay_guardrails_v1_activation_height
            .ok_or_else(|| err(INVALID))?,
        BackingContext {
            orchard,
            authority: c.locked_route_authority(h),
        },
    )?;
    route_guard(l, route, nav, h)?;
    // The current private issue witness carries pooled settlement only.
    if issue {
        return Err(err(BACKING));
    }
    Ok(s.cloned())
}
#[allow(clippy::too_many_arguments)]
pub(super) fn private_redeem(
    l: &mut LedgerState,
    s: &Snapshot,
    nav: &NavTrackedAsset,
    r: &PftlUniswapConsensusRouteState,
    base: u64,
    shares: u64,
    h: u64,
    context: BackingContext<'_>,
) -> Check<()> {
    let mut f = l
        .nav_flow
        .get(&nav.asset_id)
        .cloned()
        .ok_or_else(|| err(INVALID))?;
    let debit = convert(l, nav, &r.settlement_asset_id, base)?.1;
    let d = Counters {
        debit: debit.into(),
        flow_out: debit.max(claim(l, nav, shares)?).into(),
        shares_redeemed: shares.into(),
        ..Default::default()
    };
    f.reserve_updates.insert(r.route_id.clone(), h);
    let n = issued(l, &nav.asset_id, context.orchard)?
        .checked_sub(shares)
        .ok_or_else(|| err(UNDER))?;
    apply_flow(l, nav, s, f, d, h, context, n)
}

pub(super) fn bind_packet(
    packet: &mut NavReservePacket,
    values: NavReservePublicValuesV1,
    reserve_overlay_value: u64,
) {
    packet.public_values_schema = values.schema;
    packet.source_manifest_hash = values.source_manifest_hash;
    packet.valuation_unit_id = values.valuation_unit_id;
    packet.observation_not_before = values.observation_not_before;
    packet.observation_not_after = values.observation_not_after;
    packet.proof_verified_net_assets = values.verified_net_assets;
    packet.consensus_overlay_value = reserve_overlay_value;
    packet.gross_assets = values.gross_assets;
    packet.total_liabilities = values.total_liabilities;
    packet.cryptographically_verified_value = values.cryptographically_verified_value;
    packet.attested_value = values.attested_value;
    packet.controlled_value = values.controlled_value;
    packet.source_count = values.source_count;
    packet.quantity_trust_counts = values.quantity_trust_counts;
    packet.valuation_trust_counts = values.valuation_trust_counts;
    packet.quantity_trust_root = values.quantity_trust_root;
    packet.valuation_trust_root = values.valuation_trust_root;
    packet.source_disclosure_root = values.source_disclosure_root;
}

#[cfg(test)]
#[path = "nav_overlay_tests.rs"]
mod tests;
