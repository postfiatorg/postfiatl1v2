//! COB-15–19. Replay depends only on committed blocks. Local CHECKs, proofs
//! and program capabilities enter only at the proposal and voting boundary.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

use postfiat_types::pq_proof_quota::{
    validate_pq_quota_pair, PqBlockQuota, PqQuotaError, GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1,
    GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1,
};

use super::slots::{
    extend_prefix, pq_proof_step_applicable, GenesisConfig, RuleCatalog, SlotsEngine,
    CHECK_INTERVAL_MS as STEP,
};
use super::wire::{
    amendment_list_digest, Amendment, AmendmentBody, CheckCoinKey, CobaltBlockFields, CoinKey,
    Digest, Error, ListedAmendment, StartContent, ValidatorAction, ValidatorId, ValidatorKeys,
    Value,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartBlock {
    pub x_ms: u64,
    pub z_ms: u64,
    pub id: Digest,
    pub content: StartContent,
    first_check_t_ms: u64,
}

fn floor_step(x: u64) -> u64 {
    x - x % STEP
}

impl StartBlock {
    pub fn new(x_ms: u64, id: Digest, content: StartContent) -> Result<Self, Error> {
        content.validate(x_ms)?;
        Self::from_approved(x_ms, id, content)
    }

    /// COB-21 (5): install start content already validated at `cobalt_start`
    /// inclusion without repeating cryptographic checks. Restricted to the
    /// Cobalt v2 module so external callers cannot bypass `StartBlock::new`.
    pub(super) fn from_approved(
        x_ms: u64,
        id: Digest,
        content: StartContent,
    ) -> Result<Self, Error> {
        StartContent::check_window_bounds(content.w_ms, content.d_ms)?;
        if content
            .w_ms
            .checked_add(content.d_ms)
            .is_none_or(|sum| sum >= x_ms)
        {
            return Err(Error::InvalidTime);
        }
        let diff = x_ms.checked_sub(content.w_ms).ok_or(Error::InvalidTime)?;
        // W + D < X, so rounding X - W down gives Z + W <= X < Z + W + step.
        let z_ms = floor_step(diff);
        let first_check_t_ms = floor_step(x_ms)
            .checked_add(STEP)
            .ok_or(Error::InvalidTime)?;
        Ok(Self {
            x_ms,
            z_ms,
            id,
            content,
            first_check_t_ms,
        })
    }

    pub fn first_check_t_ms(&self) -> u64 {
        self.first_check_t_ms
    }

    /// Slot one names the ID of block C, not the digest of its content.
    pub fn genesis(&self, catalog: RuleCatalog) -> GenesisConfig {
        GenesisConfig {
            start_digest: self.id,
            first_time: self.first_check_t_ms(),
            find_delay_ms: self.content.w_ms,
            rule_switch_delay_ms: self.content.d_ms,
            initial_validators: self
                .content
                .validators
                .iter()
                .map(|v| (v.validator_id(), v.committee_keys()))
                .collect(),
            initial_coin_keys: self
                .content
                .coin_keys
                .iter()
                .map(|k| (k.dealer, k.public_key.clone()))
                .collect(),
            initial_coin_subsets: self
                .content
                .coin_keys
                .iter()
                .map(|k| {
                    let subsets = k.subsets.iter().map(|s| s.subset.clone()).collect();
                    (k.public_key.clone(), subsets)
                })
                .collect(),
            catalog,
        }
    }

    /// Build the Block C `GenesisConfig` with the COB-11 built-in `RuleCatalog`
    /// seeded from the active pre-C PQ block quota carried over at Block C.
    pub fn genesis_built_in(&self, initial_pq_quota: PqBlockQuota) -> Result<GenesisConfig, Error> {
        Ok(self.genesis(RuleCatalog::built_in_from_pq_quota(initial_pq_quota)?))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltBlock {
    pub height: u64,
    pub x_ms: u64,
    pub fields: CobaltBlockFields,
}

impl CobaltBlock {
    /// Cobalt field of the FastPay header after the start block.
    pub fn amendment_list_digest(&self) -> Result<Digest, Error> {
        amendment_list_digest(&self.fields.listed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramCapabilities {
    pub rule_switches: BTreeSet<String>,
    /// Inclusive bounds supported by this binary.
    pub settings: BTreeMap<String, (u64, u64)>,
}

impl RuleCatalog {
    /// COB-11 built-in catalog carrying over a validated pre-C PQ block quota into Block C.
    pub fn built_in_from_pq_quota(quota: PqBlockQuota) -> Result<Self, Error> {
        Self::built_in_with_pq_quota(
            quota.max_pq_proofs_per_block,
            quota.max_pq_verify_units_per_block,
        )
    }

    /// Activation capabilities matching this catalog's known switches and setting bounds.
    pub fn capabilities(&self) -> ProgramCapabilities {
        ProgramCapabilities {
            rule_switches: self.switches.keys().cloned().collect(),
            settings: self
                .settings
                .iter()
                .map(|(name, rule)| {
                    let bounds = match &rule.widened {
                        Some((_, lo, hi)) => ((*lo).min(rule.min), (*hi).max(rule.max)),
                        None => (rule.min, rule.max),
                    };
                    (name.clone(), bounds)
                })
                .collect(),
        }
    }
}

impl ProgramCapabilities {
    /// COB-11 built-in activation capabilities matching [`RuleCatalog::built_in`].
    pub fn built_in() -> Self {
        RuleCatalog::built_in().capabilities()
    }

    pub fn is_known_for_activation(&self, amendment: &Amendment) -> bool {
        match &amendment.body {
            AmendmentBody::RuleSwitch { name, .. } => self.rule_switches.contains(name),
            AmendmentBody::Setting { name, value } => self
                .settings
                .get(name)
                .is_some_and(|&(lo, hi)| (lo..=hi).contains(value)),
            AmendmentBody::Validator { .. } | AmendmentBody::RemoveCoinKey { .. } => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownAmendmentReport {
    pub slot: u64,
    pub time_ms: u64,
    pub change: AmendmentBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockApplyError {
    WrongHeight,
    StaleTime,
    InvalidZ,
    DecreasingZ,
    BeforeWindow,
    AfterWindow,
    SlotOrder,
    WrongChain,
    InvalidListedTime,
    InvalidCoinKey,
    InvalidEncoding(Error),
}

impl std::fmt::Display for BlockApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cobalt v2 block: {self:?}")
    }
}

impl std::error::Error for BlockApplyError {}

/// FPAY-23 and Appendix A, Settings. Replay must classify the same names
/// even on a binary whose voting capabilities omit them. V is the load limit.
/// The reference price comes from quotes and is outside Settings.
pub fn is_fastpay_setting(name: &str) -> bool {
    matches!(
        name,
        "storage_price"
            | "V"
            | "load_limit"
            | "max_bytes"
            | "max_work"
            | "order_min_fee"
            | "fee_bytes_per_unit"
            | "order_ml_dsa_87_fee"
            | "order_slh_dsa_fee"
            | "deposit_min_fee"
            | "deposit_new_coin_fee"
            | "deposit_ml_dsa_87_fee"
            | "deposit_slh_dsa_fee"
            | "accepted_signature_kinds"
    )
}

/// State after this block's Ready and End words (FPAY-24, FPAY-27).
/// The FastPay ledger supplies this context at the handover boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastPayPhase {
    Open,
    Closing,
    Handover,
}

impl FastPayPhase {
    /// COB-17 (5). Closing freezes the incoming epoch. The old committee
    /// still signs the handover, which opens signing_epoch + 1.
    pub fn epoch_for_end_changes(self, signing_epoch: u64) -> Option<u64> {
        signing_epoch.checked_add(match self {
            Self::Open => 1,
            Self::Closing | Self::Handover => 2,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppliedBlockEffects {
    pub rule_switches_at_start: Vec<ListedAmendment>,
    pub settings_at_start: Vec<ListedAmendment>,
    /// Both end lists target FastPayPhase::epoch_for_end_changes.
    pub validator_changes_at_end: Vec<ListedAmendment>,
    pub fastpay_settings_at_end: Vec<ListedAmendment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockReplayState {
    pub start: StartBlock,
    pub last_height: u64,
    pub last_x_ms: u64,
    pub last_z_ms: u64,
    pub validators: BTreeMap<ValidatorId, ValidatorKeys>,
    pub coin_keys: BTreeSet<CoinKey>,
    pub rule_switches: BTreeMap<String, bool>,
    pub settings: BTreeMap<String, u64>,
    /// Latest governance targets at block end. FastPay keeps the running
    /// and frozen epoch settings separately until the eligible handover.
    pub fastpay_settings: BTreeMap<String, u64>,
    pub waiting: Vec<ListedAmendment>,
    // Append only. Keep the entries and their indexes private so callers
    // cannot change an earlier time or text behind the prefix check.
    listed: BTreeMap<u64, ListedAmendment>,
    prefixes: Vec<Digest>,
    // Capabilities can change between votes. Index all activations, even
    // overwritten values, so only unsupported slots need to be visited.
    activated_rules: BTreeMap<String, Vec<u64>>,
    activated_settings: BTreeMap<String, BTreeMap<u64, Vec<u64>>>,
    // Initial launch/carryover PQ quota and per-block batches of due PQ
    // setting changes, so COB-18 remembers unapplicable PQ steps/pairs across
    // subsequent blocks and full replays.
    initial_pq_quota: (Option<u64>, Option<u64>),
    activated_pq_batches: Vec<Vec<PqDueChange>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PqDueChange {
    slot: u64,
    is_proofs: bool,
    value: u64,
}

struct CheckedList<'a> {
    removed: BTreeSet<&'a CoinKey>,
    values: Vec<(u64, Value)>,
}

/// Holds the exact state and block checked before a durable commit. Dropping
/// the preparation on a write failure leaves the replay state untouched.
pub struct PreparedBlock<'a> {
    state: &'a mut BlockReplayState,
    block: &'a CobaltBlock,
    checked: CheckedList<'a>,
}

impl PreparedBlock<'_> {
    pub fn values(&self) -> &[(u64, Value)] {
        &self.checked.values
    }

    pub fn apply(self) -> AppliedBlockEffects {
        self.state.apply_validated(self.block, self.checked)
    }
}

#[derive(PartialEq, Eq)]
enum Status {
    Held,
    Due,
    CoinKey,
}

// Replay.Late, Held and Due. In a rising-slot pool, the existence of ANY
// lower late rule switch is exactly the flag accumulated before this entry.
fn classify<'a>(
    content: &StartContent,
    x_ms: u64,
    pool: impl Iterator<Item = &'a ListedAmendment>,
) -> impl Iterator<Item = (&'a ListedAmendment, Status)> {
    let delay = u128::from(content.w_ms) + u128::from(content.d_ms);
    let mut lower_late = false;
    pool.map(move |entry| {
        let status = match entry.amendment.body {
            AmendmentBody::RemoveCoinKey { .. } => Status::CoinKey,
            AmendmentBody::RuleSwitch { .. }
                if u128::from(entry.time_ms) + delay > u128::from(x_ms) =>
            {
                lower_late = true;
                Status::Held
            }
            AmendmentBody::Setting { .. } if lower_late => Status::Held,
            _ => Status::Due,
        };
        (entry, status)
    })
}

fn pq_quota_known(capabilities: &ProgramCapabilities) -> bool {
    capabilities
        .settings
        .contains_key(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1)
        && capabilities
            .settings
            .contains_key(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1)
}

/// Single source of truth for evaluating one block's simultaneous due PQ quota
/// setting changes (COB-17 (4), COB-18, B.3.4). Used identically for candidate
/// block voting (`may_vote`) and replayed effective history
/// (`unknown_effective_changes`).
///
/// - At most one change of `pq_max_proofs_per_block_v1` and at most one change
///   of `pq_max_verify_units_per_block_v1` may become due in the same block; a
///   second due change of either setting triggers COB-18 abstention.
/// - Same-value no-op amendments (`4 -> 4`) are valid (`pq_proof_step_applicable`).
/// - The proof-count step is measured from the pre-block in-force value.
/// - Both due PQ changes in the block apply together before checking the pair
///   coupling `U_cap >= 255 * P` (allowing `[P -> 8, U -> 2040]` in one block
///   from `(4, 1024)`).
fn eval_pq_block_transition(
    cur_p: &mut Option<u64>,
    cur_u: &mut Option<u64>,
    pq_proofs_known: bool,
    pq_units_known: bool,
    pq_known: bool,
    batch: &[PqDueChange],
) -> Vec<u64> {
    if batch.is_empty() {
        return Vec::new();
    }
    let in_force_p = *cur_p;
    let mut seen_proofs = false;
    let mut seen_units = false;
    let mut bad_slots = Vec::new();
    for change in batch {
        if change.is_proofs {
            if pq_proofs_known {
                let single_open_ok = !seen_proofs;
                let step_ok =
                    in_force_p.is_some_and(|p0| pq_proof_step_applicable(p0, change.value));
                if !single_open_ok || !step_ok {
                    bad_slots.push(change.slot);
                }
            }
            seen_proofs = true;
            *cur_p = Some(change.value);
        } else {
            if pq_units_known && seen_units {
                bad_slots.push(change.slot);
            }
            seen_units = true;
            *cur_u = Some(change.value);
        }
    }
    if pq_known {
        let pair_ok = matches!(
            (*cur_p, *cur_u),
            (Some(p), Some(u)) if validate_pq_quota_pair(p, u).is_ok()
        );
        if !pair_ok {
            if let Some(last) = batch.last() {
                bad_slots.push(last.slot);
            }
        }
    }
    bad_slots
}

fn unknown_due_changes<'a>(
    capabilities: &ProgramCapabilities,
    state: &BlockReplayState,
    classified: impl Iterator<Item = (&'a ListedAmendment, Status)>,
) -> Vec<UnknownAmendmentReport> {
    let pq_proofs_known = capabilities
        .settings
        .contains_key(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1);
    let pq_units_known = capabilities
        .settings
        .contains_key(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1);
    let pq_known = pq_quota_known(capabilities);
    let mut cur_p = state
        .settings
        .get(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1)
        .copied();
    let mut cur_u = state
        .settings
        .get(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1)
        .copied();
    let mut reports: BTreeMap<u64, UnknownAmendmentReport> = BTreeMap::new();
    let mut by_slot: BTreeMap<u64, &'a ListedAmendment> = BTreeMap::new();
    let mut pq_batch: Vec<PqDueChange> = Vec::new();

    for (e, status) in classified {
        if status != Status::Due {
            continue;
        }
        by_slot.insert(e.amendment.slot, e);
        if !capabilities.is_known_for_activation(&e.amendment) {
            reports.insert(
                e.amendment.slot,
                UnknownAmendmentReport {
                    slot: e.amendment.slot,
                    time_ms: e.time_ms,
                    change: e.amendment.body.clone(),
                },
            );
        }
        if let AmendmentBody::Setting { name, value } = &e.amendment.body {
            if name == GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1 {
                pq_batch.push(PqDueChange {
                    slot: e.amendment.slot,
                    is_proofs: true,
                    value: *value,
                });
            } else if name == GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1 {
                pq_batch.push(PqDueChange {
                    slot: e.amendment.slot,
                    is_proofs: false,
                    value: *value,
                });
            }
        }
    }
    for slot in eval_pq_block_transition(
        &mut cur_p,
        &mut cur_u,
        pq_proofs_known,
        pq_units_known,
        pq_known,
        &pq_batch,
    ) {
        if let Some(e) = by_slot.get(&slot) {
            reports
                .entry(slot)
                .or_insert_with(|| UnknownAmendmentReport {
                    slot: e.amendment.slot,
                    time_ms: e.time_ms,
                    change: e.amendment.body.clone(),
                });
        }
    }
    reports.into_values().collect()
}

impl BlockReplayState {
    pub fn new(
        start: StartBlock,
        initial_rules: BTreeMap<String, bool>,
        initial_settings: BTreeMap<String, u64>,
    ) -> Result<Self, BlockApplyError> {
        // Start content is public. Recheck the ordered, nonempty key list
        // before collecting it into a set that would hide duplicates.
        start
            .content
            .check_layout()
            .map_err(BlockApplyError::InvalidEncoding)?;
        let (fastpay_settings, settings): (BTreeMap<String, u64>, BTreeMap<String, u64>) =
            initial_settings
                .into_iter()
                .partition(|(name, _)| is_fastpay_setting(name));
        let initial_pq_quota = (
            settings
                .get(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1)
                .copied(),
            settings
                .get(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1)
                .copied(),
        );
        Ok(Self {
            last_height: 0,
            last_x_ms: start.x_ms,
            last_z_ms: start.z_ms,
            validators: start
                .content
                .validators
                .iter()
                .map(|v| (v.validator_id(), v.committee_keys()))
                .collect(),
            coin_keys: start
                .content
                .coin_keys
                .iter()
                .map(|k| k.public_key.clone())
                .collect(),
            start,
            rule_switches: initial_rules,
            settings,
            fastpay_settings,
            waiting: Vec::new(),
            listed: BTreeMap::new(),
            prefixes: Vec::new(),
            activated_rules: BTreeMap::new(),
            activated_settings: BTreeMap::new(),
            initial_pq_quota,
            activated_pq_batches: Vec::new(),
        })
    }

    pub fn listed(&self) -> &BTreeMap<u64, ListedAmendment> {
        &self.listed
    }

    pub fn last_listed_slot(&self) -> u64 {
        self.listed.len() as u64
    }

    /// Resolve the active post-C PQ block quota from Cobalt's replayed settings.
    pub fn pq_block_quota(&self) -> Result<PqBlockQuota, PqQuotaError> {
        let proofs = self
            .settings
            .get(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1)
            .copied()
            .ok_or(PqQuotaError::LocalUnavailable)?;
        let units = self
            .settings
            .get(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1)
            .copied()
            .ok_or(PqQuotaError::LocalUnavailable)?;
        PqBlockQuota::new(proofs, units)
    }

    /// Latest mark allowed by the upper bound Z <= X - W in COB-17.
    pub fn z_limit_ms(&self, x_ms: u64) -> u64 {
        floor_step(x_ms.saturating_sub(self.start.content.w_ms))
    }

    /// Signed time left for a fresh proposal at X, given the first COB-16
    /// gap. Even if X regresses, the final Z is a floor. Zero is admissible.
    /// This only describes the time window, independent of other vote checks.
    pub fn remaining_time_ms(&self, x_ms: u64, first_incomplete: Option<u64>) -> i128 {
        let z = complete_z(self.z_limit_ms(x_ms), first_incomplete).max(self.last_z_ms);
        i128::from(z) + i128::from(self.start.content.w_ms) + i128::from(self.start.content.d_ms)
            - i128::from(x_ms)
    }

    pub fn unknown_effective_changes(
        &self,
        capabilities: &ProgramCapabilities,
    ) -> Vec<UnknownAmendmentReport> {
        let mut slots = Vec::new();
        for (name, history) in &self.activated_rules {
            if !capabilities.rule_switches.contains(name) {
                slots.extend_from_slice(history);
            }
        }
        for (name, values) in &self.activated_settings {
            match capabilities.settings.get(name) {
                Some(&(lo, hi)) if lo <= hi => {
                    slots.extend(values.range(..lo).flat_map(|(_, v)| v));
                    slots.extend(values.range((Excluded(hi), Unbounded)).flat_map(|(_, v)| v));
                }
                _ => slots.extend(values.values().flatten()),
            }
        }
        let pq_proofs_known = capabilities
            .settings
            .contains_key(GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1);
        let pq_units_known = capabilities
            .settings
            .contains_key(GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1);
        let pq_known = pq_quota_known(capabilities);
        if pq_proofs_known || pq_units_known || pq_known {
            let (mut cur_p, mut cur_u) = self.initial_pq_quota;
            for batch in &self.activated_pq_batches {
                slots.extend(eval_pq_block_transition(
                    &mut cur_p,
                    &mut cur_u,
                    pq_proofs_known,
                    pq_units_known,
                    pq_known,
                    batch,
                ));
            }
        }
        slots.sort_unstable();
        slots.dedup();
        slots
            .into_iter()
            .map(|slot| {
                let entry = &self.listed[&slot];
                UnknownAmendmentReport {
                    slot,
                    time_ms: entry.time_ms,
                    change: entry.amendment.body.clone(),
                }
            })
            .collect()
    }

    fn check_header(&self, height: u64, x_ms: u64, z_ms: u64) -> Result<(), BlockApplyError> {
        use BlockApplyError::*;
        if Some(height) != self.last_height.checked_add(1) {
            return Err(WrongHeight);
        }
        if x_ms <= self.last_x_ms {
            return Err(StaleTime);
        }
        if !z_ms.is_multiple_of(STEP) {
            return Err(InvalidZ);
        }
        if z_ms < self.last_z_ms {
            return Err(DecreasingZ);
        }
        let earliest = u128::from(z_ms) + u128::from(self.start.content.w_ms);
        if u128::from(x_ms) < earliest {
            return Err(BeforeWindow);
        }
        if u128::from(x_ms) > earliest + u128::from(self.start.content.d_ms) {
            return Err(AfterWindow);
        }
        Ok(())
    }

    // After the header check, stage removals in slot order. Ratifications may be ahead of
    // finality, so only the replay state determines which keys remain.
    fn check_block<'b>(
        &self,
        block: &'b CobaltBlock,
        check: Option<CheckCoinKey<'_>>,
    ) -> Result<CheckedList<'b>, BlockApplyError> {
        use BlockApplyError::*;
        let mut removed = BTreeSet::new();
        let (mut slot, mut time) = self
            .listed
            .last_key_value()
            .map_or((0, self.start.first_check_t_ms()), |(&k, e)| (k, e.time_ms));
        for entry in &block.fields.listed {
            if Some(entry.amendment.slot) != slot.checked_add(1) {
                return Err(SlotOrder);
            }
            if entry.amendment.chain != self.start.content.chain {
                return Err(WrongChain);
            }
            if !entry.time_ms.is_multiple_of(STEP)
                || entry.time_ms < time
                || entry.time_ms > block.fields.z_ms
            {
                return Err(InvalidListedTime);
            }
            if let AmendmentBody::RemoveCoinKey { dealer, key } = &entry.amendment.body {
                let initial = &self.start.content.coin_keys;
                let index = initial
                    .binary_search_by(|k| k.public_key.cmp(key))
                    .map_err(|_| InvalidCoinKey)?;
                if initial[index].dealer != *dealer
                    || !self.coin_keys.contains(key)
                    || !removed.insert(key)
                    || removed.len() >= self.coin_keys.len()
                    || check.is_some_and(|valid| !valid(key.as_bytes()))
                {
                    return Err(InvalidCoinKey);
                }
            }
            slot = entry.amendment.slot;
            time = entry.time_ms;
        }
        let values = block.fields.checked_values().map_err(InvalidEncoding)?;
        Ok(CheckedList { removed, values })
    }

    /// Replay.step. Validate the entire block before updating anything.
    pub fn apply_block(
        &mut self,
        block: &CobaltBlock,
    ) -> Result<AppliedBlockEffects, BlockApplyError> {
        self.apply_checked(block, None)
    }

    /// Live callers use the same key provider as voting. Offline replay
    /// accepts only exact keys from the already validated start content.
    pub fn apply_checked(
        &mut self,
        block: &CobaltBlock,
        check: Option<CheckCoinKey<'_>>,
    ) -> Result<AppliedBlockEffects, BlockApplyError> {
        Ok(self.prepare(block, check)?.apply())
    }

    pub fn prepare<'a>(
        &'a mut self,
        block: &'a CobaltBlock,
        check: Option<CheckCoinKey<'_>>,
    ) -> Result<PreparedBlock<'a>, BlockApplyError> {
        self.check_header(block.height, block.x_ms, block.fields.z_ms)?;
        let checked = self.check_block(block, check)?;
        Ok(PreparedBlock {
            state: self,
            block,
            checked,
        })
    }

    fn apply_validated(
        &mut self,
        block: &CobaltBlock,
        checked: CheckedList<'_>,
    ) -> AppliedBlockEffects {
        for key in checked.removed {
            self.coin_keys.remove(key);
        }
        let mut effects = AppliedBlockEffects::default();
        let mut pq_batch = Vec::new();
        let waiting = std::mem::take(&mut self.waiting);
        let pool = waiting.iter().chain(&block.fields.listed);
        for (entry, status) in classify(&self.start.content, block.x_ms, pool) {
            match status {
                Status::Held => {
                    self.waiting.push(entry.clone());
                    continue;
                }
                Status::CoinKey => continue,
                Status::Due => {}
            }
            match &entry.amendment.body {
                AmendmentBody::Validator { id, action } => {
                    match action {
                        ValidatorAction::Add {
                            block_key,
                            bridge_key,
                        }
                        | ValidatorAction::Replace {
                            block_key,
                            bridge_key,
                        } => {
                            self.validators.insert(
                                *id,
                                ValidatorKeys {
                                    block_key: block_key.clone(),
                                    bridge_key: *bridge_key,
                                },
                            );
                        }
                        ValidatorAction::Remove => {
                            self.validators.remove(id);
                        }
                    }
                    effects.validator_changes_at_end.push(entry.clone());
                }
                AmendmentBody::RuleSwitch { name, enabled } => {
                    self.activated_rules
                        .entry(name.clone())
                        .or_default()
                        .push(entry.amendment.slot);
                    self.rule_switches.insert(name.clone(), *enabled);
                    effects.rule_switches_at_start.push(entry.clone());
                }
                AmendmentBody::Setting { name, value } => {
                    self.activated_settings
                        .entry(name.clone())
                        .or_default()
                        .entry(*value)
                        .or_default()
                        .push(entry.amendment.slot);
                    if name == GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1 {
                        pq_batch.push(PqDueChange {
                            slot: entry.amendment.slot,
                            is_proofs: true,
                            value: *value,
                        });
                    } else if name == GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1 {
                        pq_batch.push(PqDueChange {
                            slot: entry.amendment.slot,
                            is_proofs: false,
                            value: *value,
                        });
                    }
                    if is_fastpay_setting(name) {
                        self.fastpay_settings.insert(name.clone(), *value);
                        effects.fastpay_settings_at_end.push(entry.clone());
                    } else {
                        self.settings.insert(name.clone(), *value);
                        effects.settings_at_start.push(entry.clone());
                    }
                }
                AmendmentBody::RemoveCoinKey { .. } => unreachable!("coin keys are never due"),
            }
        }
        if !pq_batch.is_empty() {
            self.activated_pq_batches.push(pq_batch);
        }
        let mut prefix = self.prefixes.last().copied().unwrap_or(self.start.id);
        assert_eq!(checked.values.len(), block.fields.listed.len());
        for ((slot, value), entry) in checked.values.into_iter().zip(&block.fields.listed) {
            prefix = extend_prefix(prefix, value);
            self.prefixes.push(prefix);
            self.listed.insert(slot, entry.clone());
        }
        self.last_height = block.height;
        self.last_x_ms = block.x_ms;
        self.last_z_ms = block.fields.z_ms;
        effects
    }
}

/// Blocks in chronological order, starting immediately after C.
pub fn replay_from_start(
    start: StartBlock,
    initial_rules: BTreeMap<String, bool>,
    initial_settings: BTreeMap<String, u64>,
    blocks: &[CobaltBlock],
) -> Result<BlockReplayState, BlockApplyError> {
    let mut state = BlockReplayState::new(start, initial_rules, initial_settings)?;
    for block in blocks {
        state.apply_block(block)?;
    }
    Ok(state)
}

/// Includes the initial state at height zero.
pub fn replay_history(
    start: StartBlock,
    initial_rules: BTreeMap<String, bool>,
    initial_settings: BTreeMap<String, u64>,
    blocks: &[CobaltBlock],
) -> Result<Vec<BlockReplayState>, BlockApplyError> {
    let mut state = BlockReplayState::new(start, initial_rules, initial_settings)?;
    let mut history = vec![state.clone()];
    for block in blocks {
        state.apply_block(block)?;
        history.push(state.clone());
    }
    Ok(history)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockVoteRefusal {
    ReloadRequired,
    InvalidBlock(BlockApplyError),
    WrongStart,
    ChainDivergence { slot: u64 },
    Incomplete { time_ms: u64 },
    ListMismatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoteOutcome {
    Vote,
    Refuse(BlockVoteRefusal),
    AbstainUnknownChange(Vec<UnknownAmendmentReport>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlocksStopped;

pub type ProposeOutcome = Result<CobaltBlock, BlocksStopped>;

// Check the full COB-19 (3) premise before using earlier-block coverage.
// Verify local ratification against the replayed chain even after pruning.
fn check_prefix(
    engine: &SlotsEngine<'_>,
    state: &BlockReplayState,
) -> Result<(), BlockVoteRefusal> {
    if engine.genesis().start_digest != state.start.id
        || engine.genesis().first_time != state.start.first_check_t_ms()
        || engine.view_for_slot(1).chain != state.start.content.chain
    {
        return Err(BlockVoteRefusal::WrongStart);
    }
    // Every digest covers the complete ordered prefix, not just its last
    // amendment. A different engine or a restored shorter proof log cannot
    // inherit coverage. Locate the first disagreement only on failure.
    let local = engine.ratified_prefixes();
    let common = local.len().min(state.prefixes.len());
    if local[..common].last() != state.prefixes[..common].last() {
        let (mut low, mut high) = (0, common);
        while low < high {
            let mid = low + (high - low) / 2;
            if local[mid] == state.prefixes[mid] {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        return Err(BlockVoteRefusal::ChainDivergence {
            slot: low as u64 + 1,
        });
    }
    if local.len() < state.prefixes.len() {
        return Err(BlockVoteRefusal::ChainDivergence {
            slot: engine.lowest_unratified_slot(),
        });
    }
    // Even a later slot can carry an omitted time. Do not assume the
    // unlisted tail is time-ordered when evaluating untrusted evidence.
    if let Some((slot, _)) = new_ratifications(engine, state, state.last_z_ms).next() {
        return Err(BlockVoteRefusal::ChainDivergence { slot });
    }
    Ok(())
}

// Blocks.Ready after check_prefix. Stop at the first hole, even if later
// CHECKs have arrived. Times before the first CHECK require no evidence.
fn first_missing(engine: &SlotsEngine<'_>, state: &BlockReplayState, limit: u64) -> Option<u64> {
    let mut t = state.last_z_ms.max(floor_step(state.start.x_ms));
    while t < limit {
        t = t.checked_add(STEP)?;
        if !engine.is_complete_at_t(t) {
            return Some(t);
        }
    }
    None
}

fn complete_z(limit: u64, first_incomplete: Option<u64>) -> u64 {
    first_incomplete.map_or(limit, |t| limit.min(t.saturating_sub(STEP)))
}

fn new_ratifications<'a>(
    engine: &'a SlotsEngine<'_>,
    state: &'a BlockReplayState,
    z_ms: u64,
) -> impl Iterator<Item = (u64, &'a Value)> + Clone {
    engine
        .ratified()
        .range((Excluded(state.last_listed_slot()), Unbounded))
        .filter_map(move |(&slot, value)| (value.time <= z_ms).then_some((slot, value)))
}

pub fn propose_block(
    engine: &SlotsEngine<'_>,
    state: &BlockReplayState,
    height: u64,
    x_ms: u64,
) -> ProposeOutcome {
    check_prefix(engine, state).map_err(|_| BlocksStopped)?;
    let high = floor_step(
        x_ms.checked_sub(state.start.content.w_ms)
            .ok_or(BlocksStopped)?,
    );
    let z_ms = complete_z(high, first_missing(engine, state, high));
    state
        .check_header(height, x_ms, z_ms)
        .map_err(|_| BlocksStopped)?;
    let listed = new_ratifications(engine, state, z_ms)
        .map(|(_, v)| {
            Ok(ListedAmendment {
                time_ms: v.time,
                amendment: engine
                    .amendment(v.amendment_digest)
                    .ok_or(BlocksStopped)?
                    .clone(),
            })
        })
        .collect::<Result<_, _>>()?;
    let block = CobaltBlock {
        height,
        x_ms,
        fields: CobaltBlockFields { z_ms, listed },
    };
    state
        .check_block(&block, Some(engine.coin_key_check()))
        .map_err(|_| BlocksStopped)?;
    Ok(block)
}

/// Reuse X, Z and the exact list while the proposal remains admissible.
/// Later CHECKs alone never force a different proposal.
#[derive(Clone, Debug, Default)]
pub struct ReproposalCache(Option<CobaltBlock>);

impl ReproposalCache {
    /// Restore a pending proposal saved by this consensus instance.
    pub fn restore(block: CobaltBlock) -> Self {
        Self(Some(block))
    }

    pub fn pending(&self) -> Option<&CobaltBlock> {
        self.0.as_ref()
    }

    pub fn propose_block(
        &mut self,
        engine: &SlotsEngine<'_>,
        state: &BlockReplayState,
        height: u64,
        x_ms: u64,
    ) -> ProposeOutcome {
        if let Some(block) = &self.0 {
            if block.height == height {
                if check_proposal(engine, state, block).is_ok() {
                    return Ok(block.clone());
                }
                self.0 = None;
            }
        }
        let block = propose_block(engine, state, height, x_ms)?;
        self.0 = Some(block.clone());
        Ok(block)
    }
}

// Voting and reproposal both require the same complete, current list.
// Program capabilities affect voting only, never the validity of a proposal.
fn check_proposal(
    engine: &SlotsEngine<'_>,
    state: &BlockReplayState,
    block: &CobaltBlock,
) -> Result<(), BlockVoteRefusal> {
    use BlockVoteRefusal::*;
    state
        .check_header(block.height, block.x_ms, block.fields.z_ms)
        .map_err(InvalidBlock)?;
    check_prefix(engine, state)?;
    let listed = &block.fields.listed;
    // Reject an impossible count without touching any proposed entry or
    // walking the local tail to find the exact cutoff at Z.
    if listed.len() > engine.ratified().len().saturating_sub(state.listed.len()) {
        return Err(ListMismatch);
    }
    if let Some(time_ms) = first_missing(engine, state, block.fields.z_ms) {
        return Err(Incomplete { time_ms });
    }
    let expected = new_ratifications(engine, state, block.fields.z_ms);
    if listed.len() != expected.clone().count() {
        return Err(ListMismatch);
    }
    for (entry, (slot, value)) in listed.iter().zip(expected) {
        if slot != entry.amendment.slot
            || value.time != entry.time_ms
            || !engine.amendment(value.amendment_digest).map_or_else(
                // A proof can arrive before its text. In that case the
                // ratified digest still authenticates the supplied text.
                || entry.amendment.digest().ok() == Some(value.amendment_digest),
                |text| text == &entry.amendment,
            )
        {
            return Err(ListMismatch);
        }
    }
    state
        .check_block(block, Some(engine.coin_key_check()))
        .map_err(InvalidBlock)?;
    Ok(())
}

pub fn may_vote(
    engine: &SlotsEngine<'_>,
    state: &BlockReplayState,
    capabilities: &ProgramCapabilities,
    block: &CobaltBlock,
) -> VoteOutcome {
    use VoteOutcome::*;
    if let Err(reason) = check_proposal(engine, state, block) {
        return Refuse(reason);
    }
    // Replay.effective_grows: earlier activations remain relevant, but only
    // held and newly listed changes can become due at this X.
    let mut reports = state.unknown_effective_changes(capabilities);
    let pool = state.waiting.iter().chain(&block.fields.listed);
    reports.extend(unknown_due_changes(
        capabilities,
        state,
        classify(&state.start.content, block.x_ms, pool),
    ));
    reports.sort_unstable_by_key(|report| report.slot);
    reports.dedup_by_key(|report| report.slot);
    if reports.is_empty() {
        Vote
    } else {
        AbstainUnknownChange(reports)
    }
}
