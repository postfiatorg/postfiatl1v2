//! COB-4 (1–3), COB-9, COB-11–16. The caller supplies times and finality.
//! Attach a coin book to drive threshold coins automatically.
//! Persist the entire StoredState before dispatch.
//! Peer mail can be incomplete, so it cannot be the only record of local
//! decisions, view use or COB-14 progress.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use postfiat_crypto_provider::SignatureKeyPair;
use postfiat_types::pq_proof_quota::{
    validate_pq_quota_pair, validate_proof_count_step, GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1,
    GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1, PQ_QUOTA_LAUNCH_PROOFS,
    PQ_QUOTA_LAUNCH_VERIFY_UNITS, PQ_QUOTA_MAX_PROOFS, PQ_QUOTA_MAX_VERIFY_UNITS,
    PQ_QUOTA_MIN_PROOFS, PQ_QUOTA_MIN_VERIFY_UNITS,
};

use super::binary::{BinaryRun, CoinDecision};
pub use super::broadcast::Outbound;
use super::broadcast::{Action, Ballot, BroadcastEngine, BroadcastUndo, BroadcastUndoOp};
use super::value::{
    Recovery, ValueCoinDecision, ValueEngine, ValueEngineUndo, ValueRun, ValueRunUndoOp,
};
use super::view::Validators;
use super::wire::{
    keyring, Amendment, AmendmentBody, CheckCoinKey, CheckedFrame, CoinKey, ContRef, Digest, Error,
    EssentialSubset, Keyring, Message, MessageBody, ParsedFrame, PublicKey, SignedTrustView,
    TrustView, ValidatorAction, ValidatorId, ValidatorKeys, Value,
};

#[path = "coin.rs"]
pub mod coin;

#[cfg(test)]
#[path = "coin_tests.rs"]
mod coin_tests;

#[path = "sync.rs"]
pub mod sync;
pub use sync::SlotProof;

/// Appendix A: times are u64 in milliseconds; COB-14 ticks every 15 seconds.
pub const CHECK_INTERVAL_MS: u64 = 15_000;
pub const MAX_CHECKS_PER_BATCH: usize = 64;
pub const DEFAULT_MAX_CLOCK_JUMP_MS: u64 = 24 * 60 * 60 * 1_000;
/// COB-20 (4). Provisional signed plaintext budget across all connections.
pub const MAX_SPECULATIVE_BYTES_PER_SIGNER: usize = 64 * 1024 * 1024;
pub const MAX_FUTURE_SLOTS: u64 = 8;
pub const MAX_FUTURE_CHECK_MS: u64 = 120_000;
pub const MAX_GET_AMENDMENTS_PER_STEP: usize = 8;
type Pair = (u64, Digest);
type Checks = BTreeMap<ValidatorId, Arc<[Pair]>>;

/// Evidence at the first gap in the COB-16 prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IncompleteMarkStatus {
    pub time_ms: u64,
    /// Distinct CHECK senders across the current view, including senders
    /// whose pairs still need ratification. Overlapping subsets count once.
    pub check_signers: usize,
    /// Lowest unratified slot named by any of those CHECKs, if any.
    pub blocking_slot: Option<u64>,
}

/// A setting can be introduced by one switch and widened by another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingRule {
    pub initial: u64,
    pub min: u64,
    pub max: u64,
    pub required_switch: Option<String>,
    /// Switch name and inclusive bounds while enabled.
    pub widened: Option<(String, u64, u64)>,
}

/// COB-11 built-in PQ proof-count setting (`pq-proof-block-quota-v1.md` §B.3.4).
pub const PQ_MAX_PROOFS_SETTING: &str = GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1;
/// COB-11 built-in PQ verify-unit setting (`pq-proof-block-quota-v1.md` §B.3.4).
pub const PQ_MAX_VERIFY_UNITS_SETTING: &str = GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1;

/// Closed set of effects. Names are opaque. A switch can enable a setting
/// or widen its bounds. Neither table can express a validator restriction.
///
/// Production chains construct this via [`RuleCatalog::built_in`],
/// [`RuleCatalog::built_in_with_pq_quota`], or [`RuleCatalog::built_in_from_pq_quota`];
/// custom struct literals exist for generic COB-11 switch/widening tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleCatalog {
    pub switches: BTreeMap<String, bool>,
    pub settings: BTreeMap<String, SettingRule>,
}

impl RuleCatalog {
    /// COB-11 built-in catalog initialized at the spec launch PQ quota `(4, 1_024)`.
    /// Contains only the settings whose spec pins both exact ASCII name and static
    /// bounds; every other setting or rule switch name is absent and refused as unknown.
    pub fn built_in() -> Self {
        const {
            assert!(PQ_QUOTA_MIN_PROOFS == 1);
            assert!(PQ_QUOTA_MAX_PROOFS == 16);
            assert!(PQ_QUOTA_MIN_PROOFS <= PQ_QUOTA_LAUNCH_PROOFS);
            assert!(PQ_QUOTA_LAUNCH_PROOFS <= PQ_QUOTA_MAX_PROOFS);
            assert!(PQ_QUOTA_MIN_VERIFY_UNITS <= PQ_QUOTA_LAUNCH_VERIFY_UNITS);
            assert!(PQ_QUOTA_LAUNCH_VERIFY_UNITS <= PQ_QUOTA_MAX_VERIFY_UNITS);
            assert!(
                PQ_QUOTA_LAUNCH_VERIFY_UNITS
                    >= PQ_QUOTA_LAUNCH_PROOFS
                        * postfiat_types::pq_proof_quota::PQ_VERIFY_UNITS_SHIELD
            );
        }
        Self {
            switches: BTreeMap::new(),
            settings: BTreeMap::from([
                (
                    PQ_MAX_PROOFS_SETTING.to_string(),
                    SettingRule {
                        initial: PQ_QUOTA_LAUNCH_PROOFS,
                        min: PQ_QUOTA_MIN_PROOFS,
                        max: PQ_QUOTA_MAX_PROOFS,
                        required_switch: None,
                        widened: None,
                    },
                ),
                (
                    PQ_MAX_VERIFY_UNITS_SETTING.to_string(),
                    SettingRule {
                        initial: PQ_QUOTA_LAUNCH_VERIFY_UNITS,
                        min: PQ_QUOTA_MIN_VERIFY_UNITS,
                        max: PQ_QUOTA_MAX_VERIFY_UNITS,
                        required_switch: None,
                        widened: None,
                    },
                ),
            ]),
        }
    }

    /// COB-11 built-in catalog with explicit initial `(P, U_cap)` values validated
    /// against `pq-proof-block-quota-v1.md` §B.3.4 bounds and `U_cap >= 255 * P` coupling.
    pub fn built_in_with_pq_quota(
        initial_proofs: u64,
        initial_verify_units: u64,
    ) -> Result<Self, Error> {
        validate_pq_quota_pair(initial_proofs, initial_verify_units)
            .map_err(|_| Error::InvalidGenesis)?;
        let catalog = Self {
            switches: BTreeMap::new(),
            settings: BTreeMap::from([
                (
                    PQ_MAX_PROOFS_SETTING.to_string(),
                    SettingRule {
                        initial: initial_proofs,
                        min: PQ_QUOTA_MIN_PROOFS,
                        max: PQ_QUOTA_MAX_PROOFS,
                        required_switch: None,
                        widened: None,
                    },
                ),
                (
                    PQ_MAX_VERIFY_UNITS_SETTING.to_string(),
                    SettingRule {
                        initial: initial_verify_units,
                        min: PQ_QUOTA_MIN_VERIFY_UNITS,
                        max: PQ_QUOTA_MAX_VERIFY_UNITS,
                        required_switch: None,
                        widened: None,
                    },
                ),
            ]),
        };
        catalog.validate()?;
        Ok(catalog)
    }

    /// Initial setting values defined by this catalog, matching `SlotState::start`.
    pub fn initial_settings(&self) -> BTreeMap<String, u64> {
        self.settings
            .iter()
            .map(|(name, rule)| (name.clone(), rule.initial))
            .collect()
    }

    fn validate(&self) -> Result<(), Error> {
        for name in self.switches.keys().chain(self.settings.keys()) {
            if !name.is_ascii() || name.len() > u8::MAX as usize {
                return Err(Error::InvalidGenesis);
            }
        }
        for rule in self.settings.values() {
            if rule.min > rule.max
                || rule
                    .required_switch
                    .as_ref()
                    .is_some_and(|s| !self.switches.contains_key(s))
                || rule.widened.as_ref().is_some_and(|(s, lo, hi)| {
                    !self.switches.contains_key(s) || *lo > rule.min || *hi < rule.max
                })
                || !rule.in_range(rule.initial, &self.switches)
            {
                return Err(Error::InvalidGenesis);
            }
        }
        match (
            self.settings.get(PQ_MAX_PROOFS_SETTING),
            self.settings.get(PQ_MAX_VERIFY_UNITS_SETTING),
        ) {
            (Some(proofs), Some(units)) => {
                if proofs.min < PQ_QUOTA_MIN_PROOFS
                    || proofs.max > PQ_QUOTA_MAX_PROOFS
                    || units.min < PQ_QUOTA_MIN_VERIFY_UNITS
                    || units.max > PQ_QUOTA_MAX_VERIFY_UNITS
                    || proofs.widened.as_ref().is_some_and(|(_, lo, hi)| {
                        *lo < PQ_QUOTA_MIN_PROOFS || *hi > PQ_QUOTA_MAX_PROOFS
                    })
                    || units.widened.as_ref().is_some_and(|(_, lo, hi)| {
                        *lo < PQ_QUOTA_MIN_VERIFY_UNITS || *hi > PQ_QUOTA_MAX_VERIFY_UNITS
                    })
                    || validate_pq_quota_pair(proofs.initial, units.initial).is_err()
                {
                    return Err(Error::InvalidGenesis);
                }
            }
            (Some(_), None) | (None, Some(_)) => return Err(Error::InvalidGenesis),
            (None, None) => {}
        }
        Ok(())
    }
}

impl SettingRule {
    fn in_range(&self, value: u64, switches: &BTreeMap<String, bool>) -> bool {
        let (lo, hi) = match &self.widened {
            Some((name, lo, hi)) if switches.get(name) == Some(&true) => (*lo, *hi),
            _ => (self.min, self.max),
        };
        (lo..=hi).contains(&value)
    }
}

/// B.3.4 / COB-11 proof-count step applicability for block application and
/// ratified slot replay. Same-value no-op amendments (`4 -> 4`) change nothing
/// and are applicable; upward steps ending above 4 permit only `(4, 8)` and
/// `(8, 16)`. Proposal-time support still rejects no-op changes via COB-11's
/// `settings.get(name) != Some(value)` check in `SlotState::eligible`.
pub(super) fn pq_proof_step_applicable(old: u64, new: u64) -> bool {
    (PQ_QUOTA_MIN_PROOFS..=PQ_QUOTA_MAX_PROOFS).contains(&new)
        && (new <= old || new <= PQ_QUOTA_LAUNCH_PROOFS || matches!((old, new), (4, 8) | (8, 16)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisConfig {
    pub start_digest: Digest,
    pub first_time: u64,
    /// COB-15/COB-17 find delay `W` (ms).
    pub find_delay_ms: u64,
    /// COB-15/COB-17 rule-switch install delay `D` (ms): a listed `RuleSwitch`
    /// and any following `Setting` stay held until a final block has
    /// `X >= T + W + D` (matching `blocks::classify()`).
    pub rule_switch_delay_ms: u64,
    /// Block (ML-DSA-87) and bridge (SLH-DSA-SHA2-256s) keys, indexed by Cobalt ID.
    pub initial_validators: BTreeMap<ValidatorId, ValidatorKeys>,
    pub initial_coin_keys: BTreeSet<(ValidatorId, CoinKey)>,
    /// Sharing subsets from the start content, independent of later trust views.
    pub initial_coin_subsets: BTreeMap<CoinKey, Vec<EssentialSubset>>,
    pub catalog: RuleCatalog,
}

/// The COB-11 projection through a contiguous prefix of ratified texts.
/// This state is for judging proposals, independent of block application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotState {
    pub applied_through: u64,
    pub previous: Digest,
    pub validators: BTreeMap<ValidatorId, ValidatorKeys>,
    pub coin_keys: BTreeSet<(ValidatorId, CoinKey)>,
    pub switches: BTreeMap<String, bool>,
    pub settings: BTreeMap<String, u64>,
    pub rules_known: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PqInForceContext {
    in_force_proofs: Option<u64>,
    open_proofs: bool,
    open_verify_units: bool,
}

impl SlotState {
    fn start(g: &GenesisConfig, check: CheckCoinKey<'_>) -> Result<Self, Error> {
        if g.first_time == 0 || !g.first_time.is_multiple_of(CHECK_INTERVAL_MS) {
            return Err(Error::InvalidTime);
        }
        if g.initial_validators.is_empty()
            || g.initial_validators.len() > 255
            || g.initial_coin_keys.is_empty()
        {
            return Err(Error::InvalidGenesis);
        }
        let mut block_keys = BTreeSet::new();
        let mut bridge_keys = BTreeSet::new();
        for keys in g.initial_validators.values() {
            keys.validate()?;
            if !block_keys.insert(keys.block_key.as_ref()) || !bridge_keys.insert(&keys.bridge_key)
            {
                return Err(Error::InvalidGenesis);
            }
        }
        let mut keys = BTreeSet::new();
        for (_, key) in &g.initial_coin_keys {
            if !keys.insert(key) {
                return Err(Error::InvalidGenesis);
            }
            if !check(key.as_bytes()) {
                return Err(Error::InvalidKey);
            }
        }
        g.catalog.validate()?;
        Ok(Self {
            applied_through: 0,
            previous: g.start_digest,
            validators: g.initial_validators.clone(),
            coin_keys: g.initial_coin_keys.clone(),
            switches: g.catalog.switches.clone(),
            settings: g
                .catalog
                .settings
                .iter()
                .map(|(n, r)| (n.clone(), r.initial))
                .collect(),
            rules_known: true,
        })
    }

    /// Check COB-11 eligibility of an amendment body against this projected slot state.
    pub fn is_eligible(&self, catalog: &RuleCatalog, body: &AmendmentBody) -> bool {
        self.eligible_with_in_force(
            catalog,
            body,
            PqInForceContext {
                in_force_proofs: self.settings.get(PQ_MAX_PROOFS_SETTING).copied(),
                open_proofs: false,
                open_verify_units: false,
            },
        )
    }

    fn setting_transition_allowed_with_in_force(
        &self,
        name: &str,
        value: u64,
        ctx: PqInForceContext,
    ) -> bool {
        match name {
            PQ_MAX_PROOFS_SETTING => {
                // B.3.4 / COB-11: at most one open change of `pq_max_proofs_per_block_v1`
                // may exist at a time, steps are measured from the value in force, and
                // the combined pair is checked against the value of `U_cap` that holds
                // when any open `U_cap` change and this change are both applied.
                if ctx.open_proofs {
                    return false;
                }
                let (Some(&cur_p), Some(&cur_u)) = (
                    self.settings.get(PQ_MAX_PROOFS_SETTING),
                    self.settings.get(PQ_MAX_VERIFY_UNITS_SETTING),
                ) else {
                    return false;
                };
                let base_p = ctx.in_force_proofs.unwrap_or(cur_p);
                validate_proof_count_step(base_p, value).is_ok()
                    && validate_pq_quota_pair(value, cur_u).is_ok()
            }
            PQ_MAX_VERIFY_UNITS_SETTING => {
                // B.3.4 / COB-11: at most one open change of `pq_max_verify_units_per_block_v1`
                // may exist at a time; one open change of each setting may coexist, checked
                // on the combined values that hold when both are applied.
                if ctx.open_verify_units {
                    return false;
                }
                let Some(&cur_p) = self.settings.get(PQ_MAX_PROOFS_SETTING) else {
                    return false;
                };
                validate_pq_quota_pair(cur_p, value).is_ok()
            }
            _ => true,
        }
    }

    fn eligible_with_in_force(
        &self,
        catalog: &RuleCatalog,
        body: &AmendmentBody,
        ctx: PqInForceContext,
    ) -> bool {
        match body {
            // COB-11: this arm never consults any rule or setting.
            // Both block and bridge keys are nonzero and distinct across listed validators;
            // replace must change at least one key.
            AmendmentBody::Validator { id, action } => match action {
                ValidatorAction::Add {
                    block_key,
                    bridge_key,
                } => {
                    self.validators.len() < 255
                        && !self.validators.contains_key(id)
                        && super::wire::validate_block_key(block_key.as_ref()).is_ok()
                        && super::wire::validate_bridge_key(bridge_key).is_ok()
                        && !self.validators.values().any(|existing| {
                            existing.block_key == *block_key || existing.bridge_key == *bridge_key
                        })
                }
                ValidatorAction::Replace {
                    block_key,
                    bridge_key,
                } => {
                    let Some(current) = self.validators.get(id) else {
                        return false;
                    };
                    super::wire::validate_block_key(block_key.as_ref()).is_ok()
                        && super::wire::validate_bridge_key(bridge_key).is_ok()
                        && (current.block_key != *block_key || current.bridge_key != *bridge_key)
                        && !self.validators.iter().any(|(other_id, existing)| {
                            other_id != id
                                && (existing.block_key == *block_key
                                    || existing.bridge_key == *bridge_key)
                        })
                }
                ValidatorAction::Remove => {
                    self.validators.len() > 1 && self.validators.contains_key(id)
                }
            },
            AmendmentBody::RemoveCoinKey { dealer, key } => {
                self.coin_keys.len() > 1 && self.coin_keys.contains(&(*dealer, key.clone()))
            }
            AmendmentBody::RuleSwitch { name, enabled } => {
                self.rules_known && self.switches.get(name).is_some_and(|old| old != enabled)
            }
            AmendmentBody::Setting { name, value } => {
                self.rules_known
                    && catalog.settings.get(name).is_some_and(|r| {
                        r.required_switch
                            .as_ref()
                            .is_none_or(|s| self.switches.get(s) == Some(&true))
                            && r.in_range(*value, &self.switches)
                            && self.settings.get(name) != Some(value)
                            && self.setting_transition_allowed_with_in_force(name, *value, ctx)
                    })
            }
        }
    }

    // Support is never a condition for applying the result. Even an old
    // program can keep tracking committee and coin-key changes exactly.
    fn apply(&mut self, catalog: &RuleCatalog, digest: Digest, a: &Amendment) {
        match &a.body {
            AmendmentBody::Validator { id, action } => match action {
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
            },
            AmendmentBody::RemoveCoinKey { dealer, key } => {
                self.coin_keys.remove(&(*dealer, key.clone()));
            }
            AmendmentBody::RuleSwitch { name, enabled } => {
                if let Some(old) = self.switches.get_mut(name) {
                    *old = *enabled;
                } else {
                    self.rules_known = false;
                }
            }
            AmendmentBody::Setting { name, value } => {
                if let Some(rule) = catalog.settings.get(name) {
                    let in_range = rule
                        .required_switch
                        .as_ref()
                        .is_none_or(|s| self.switches.get(s) == Some(&true))
                        && rule.in_range(*value, &self.switches);
                    if !in_range {
                        self.rules_known = false;
                    }
                    if let Some(old) = self.settings.get_mut(name) {
                        let prev = *old;
                        *old = *value;
                        if name == PQ_MAX_PROOFS_SETTING && !pq_proof_step_applicable(prev, *value)
                        {
                            self.rules_known = false;
                        }
                    } else {
                        self.rules_known = false;
                    }
                } else {
                    self.rules_known = false;
                }
            }
        }
        self.previous = digest;
        self.applied_through = a.slot;
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ValueCoins {
    pub binary: Vec<(u32, CoinDecision)>,
    pub value: Vec<ValueCoinDecision>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredState {
    pub views: Vec<TrustView>,
    /// Highest slot whose view is fixed by local use (COB-4).
    pub used_through: u64,
    pub signed_views: BTreeMap<ValidatorId, SignedTrustView>,
    pub known_keys: BTreeMap<ValidatorId, Box<PublicKey>>,
    /// Texts whose original INIT or AMENDMENT envelope was compacted.
    pub retained_texts: BTreeMap<Digest, Amendment>,
    /// Local decisions survive loss of any or all peer envelopes.
    pub pruned_slots: BTreeMap<u64, (Value, u32)>,
    pub pruned_checks_through: Option<u64>,
    pub last_pruned_check: Option<u64>,
    pub stored_frames: Vec<Vec<u8>>,
    pub stored_coins: BTreeMap<u64, ValueCoins>,
    pub operator_yeses: Vec<Amendment>,
    /// COB-14 P survives even if the peer READYs are missing.
    pub pending: BTreeSet<Pair>,
    /// Once a slot has a valid value, it can never re-enter P.
    pub slots_with_valid_value: BTreeSet<u64>,
    pub final_block_z: Option<u64>,
    pub final_x_ms: Option<u64>,
    pub listed_amendments: BTreeMap<u64, Value>,
}

#[derive(Clone)]
struct Slot<'a> {
    broadcast: BroadcastEngine<'a>,
    value: ValueEngine<'a>,
    accepts: BTreeMap<Value, Validators>,
    valid: BTreeSet<Value>,
    // A broadcast acceptance or any valid time supports the digest.
    supported: BTreeSet<Digest>,
    has_valid_value: bool,
}

/// Runtime work counters for verifying O(1) steady-state pruning and recovery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineMetrics {
    pub parsed_frames: u64,
    pub sig_verifies: u64,
    pub coin_checks: u64,
    pub rebuilds: u64,
}

#[derive(Clone)]
struct State<'a> {
    coin_book: Option<Rc<coin::CoinBook>>,
    coin_mail: BTreeMap<u64, coin::CoinMail>,
    views: Vec<Arc<TrustView>>,
    signed_views: Arc<BTreeMap<ValidatorId, SignedTrustView>>,
    retained_texts: BTreeSet<Digest>,
    pruned_slots: BTreeMap<u64, (Value, u32)>,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
    used_through: u64,
    // Mail from a former member can count again under a later view.
    archived_through: u64,
    slots: BTreeMap<u64, Slot<'a>>,
    // Only INIT, fetched AMENDMENT and retained proof texts live here.
    // Operator decisions supply their own text for as long as they survive.
    texts: BTreeMap<Digest, Arc<Amendment>>,
    yeses: BTreeMap<Digest, Arc<Amendment>>,
    requested: BTreeMap<Digest, BTreeSet<u64>>,
    mentioners: BTreeMap<Pair, Validators>,
    retry_after: Option<(Digest, u64, ValidatorId)>,
    pending: BTreeSet<Pair>,
    last_check_t: Option<u64>,
    ratified: BTreeMap<u64, Value>,
    projection: Arc<SlotState>,
    in_force_through: u64,
    in_force_pq_proofs: Option<u64>,
    final_block_z: Option<u64>,
    final_x_ms: Option<u64>,
    listed_amendments: BTreeMap<u64, Value>,
    // O(1) indexes backing `final_matches(z)`:
    // - `listed_matched`: count of `(k, v)` in `listed_amendments` matching `ratified[k] == v`.
    // - `unlisted_ratified_times`: multiset of `v.time` for `(k, v)` in `ratified` where
    //   `listed_amendments.get(k) != Some(v)`.
    listed_matched: usize,
    unlisted_ratified_times: BTreeMap<u64, usize>,
}

impl State<'_> {
    fn record_ratified(&mut self, k: u64, v: Value) {
        let prev = self.ratified.insert(k, v);
        debug_assert!(prev.is_none());
        if self.listed_amendments.get(&k) == Some(&v) {
            self.listed_matched += 1;
        } else {
            *self.unlisted_ratified_times.entry(v.time).or_default() += 1;
        }
    }

    fn rollback_ratified(&mut self, k: u64) {
        if let Some(v) = self.ratified.remove(&k) {
            if self.listed_amendments.get(&k) == Some(&v) {
                self.listed_matched -= 1;
            } else if let Some(count) = self.unlisted_ratified_times.get_mut(&v.time) {
                *count -= 1;
                if *count == 0 {
                    self.unlisted_ratified_times.remove(&v.time);
                }
            }
        }
    }

    pub(super) fn record_listed(&mut self, k: u64, v: Value) {
        let prev = self.listed_amendments.insert(k, v);
        debug_assert!(prev.is_none());
        if self.ratified.get(&k) == Some(&v) {
            self.listed_matched += 1;
            if let Some(count) = self.unlisted_ratified_times.get_mut(&v.time) {
                *count -= 1;
                if *count == 0 {
                    self.unlisted_ratified_times.remove(&v.time);
                }
            }
        }
    }

    fn rollback_listed(&mut self, k: u64) {
        if let Some(v) = self.listed_amendments.remove(&k) {
            if self.ratified.get(&k) == Some(&v) {
                self.listed_matched -= 1;
                *self.unlisted_ratified_times.entry(v.time).or_default() += 1;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WaitKey {
    Digest(Digest),
    Ballot(Ballot),
    Accept(Value),
    ValueRound(u32),
    Value(Value),
    BinaryRound(u32, u32),
    BinaryQuestion(u32),
    CoinTag(Digest),
}

#[derive(Default)]
struct Speculation {
    used: BTreeMap<ValidatorId, usize>,
    votes: BTreeMap<u64, Vec<(usize, bool)>>,
    // Watched-witness index for currently-charged frames in slot `open`.
    // Each entry holds a position in `votes[&open]`.
    waiting: BTreeMap<WaitKey, Vec<usize>>,
    // Currently-exempt Share/Coin positions in `votes[&open]`, keyed by tag.
    // Needed when BinaryFinish cancels an awaited binary coin without advancing
    // `open`, turning previously-exempt frames for that tag back into charged.
    exempt_coins: BTreeMap<Digest, Vec<usize>>,
    // Positions in `votes[&0]` (CHECKs) that are currently charged.
    charged_checks: Vec<usize>,
    // After ratification only charged non-proofs need an index. Keep it
    // by signer so an unauthenticated budget check never scans the log.
    reclaimable: BTreeMap<ValidatorId, Reclaimable>,
}

#[derive(Default)]
struct Reclaimable {
    bytes: usize,
    indices: Vec<usize>,
}

impl Speculation {
    fn index(
        &mut self,
        open: u64,
        (slot, sender, charged): (u64, ValidatorId, bool),
        index: usize,
        bytes: usize,
    ) -> Option<usize> {
        if slot == 0 || slot >= open {
            let votes = self.votes.entry(slot).or_default();
            let pos = votes.len();
            votes.push((index, charged));
            if slot == 0 && charged {
                self.charged_checks.push(pos);
            }
            Some(pos)
        } else {
            if charged {
                self.retire(sender, index, bytes);
            }
            None
        }
    }

    fn register_wait(&mut self, key: WaitKey, pos: usize) {
        self.waiting.entry(key).or_default().push(pos);
    }

    fn register_exempt_coin(&mut self, tag: Digest, pos: usize) {
        self.exempt_coins.entry(tag).or_default().push(pos);
    }

    fn has_coin_waiters(&self) -> bool {
        self.waiting
            .range(WaitKey::CoinTag(Digest([0; 48]))..)
            .next()
            .is_some()
    }

    fn retire(&mut self, sender: ValidatorId, index: usize, bytes: usize) {
        let old = self.reclaimable.entry(sender).or_default();
        old.bytes += bytes;
        old.indices.push(index);
    }
}

enum StageOp {
    CheckInsert {
        time: u64,
        sender: ValidatorId,
        created_time: bool,
    },
    TextPrev {
        digest: Digest,
        prev: Option<Arc<Amendment>>,
    },
    YesPrev {
        digest: Digest,
        prev: Option<Arc<Amendment>>,
    },
    RequestedInsert {
        digest: Digest,
        slot: u64,
    },
    RequestedRemove {
        digest: Digest,
        prev: BTreeSet<u64>,
    },
    MentionerInsert {
        pair: Pair,
        sender: ValidatorId,
    },
    PendingInsert(Pair),
    PendingRemove(Pair),
    RatifiedInsert(u64),
    SlotCreated(u64),
    SlotAcceptInsert {
        slot: u64,
        value: Value,
        sender: ValidatorId,
    },
    SlotValidInsert {
        slot: u64,
        value: Value,
    },
    SlotSupportedInsert {
        slot: u64,
        digest: Digest,
    },
    SlotHasValidValue {
        slot: u64,
        prev: bool,
    },
    CoinBookAttached(BTreeMap<u64, coin::CoinMail>),
    CoinMailGroup(coin::CoinMailUndo),
    Broadcast(u64, BroadcastUndo),
    Value(u64, ValueEngineUndo),
}

#[cfg(test)]
impl StageOp {
    fn tag(&self) -> &'static str {
        match self {
            Self::CheckInsert { .. } => "CheckInsert",
            Self::TextPrev { .. } => "TextPrev",
            Self::YesPrev { .. } => "YesPrev",
            Self::RequestedInsert { .. } => "RequestedInsert",
            Self::RequestedRemove { .. } => "RequestedRemove",
            Self::MentionerInsert { .. } => "MentionerInsert",
            Self::PendingInsert(_) => "PendingInsert",
            Self::PendingRemove(_) => "PendingRemove",
            Self::RatifiedInsert(_) => "RatifiedInsert",
            Self::SlotCreated(_) => "SlotCreated",
            Self::SlotAcceptInsert { .. } => "SlotAcceptInsert",
            Self::SlotValidInsert { .. } => "SlotValidInsert",
            Self::SlotSupportedInsert { .. } => "SlotSupportedInsert",
            Self::SlotHasValidValue { .. } => "SlotHasValidValue",
            Self::CoinBookAttached(_) => "CoinBookAttached",
            Self::CoinMailGroup(_) => "CoinMailGroup",
            Self::Broadcast(_, _) => "Broadcast",
            Self::Value(_, _) => "Value",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TrustStored {
    VerifyAll,
    AlreadyVerified,
}

struct StageUndo {
    used_through: u64,
    last_check_t: Option<u64>,
    retry_after: Option<(Digest, u64, ValidatorId)>,
    projection: Arc<SlotState>,
    in_force_through: u64,
    in_force_pq_proofs: Option<u64>,
    final_block_z: Option<u64>,
    final_x_ms: Option<u64>,
    listed_added: Vec<u64>,
    frames_len: usize,
    fetched_amendments: usize,
    prune_amendments_dirty: bool,
    non_tail_revision: u64,
    ops: Vec<StageOp>,
}

impl StageUndo {
    fn rollback(self, engine: &mut SlotsEngine<'_>) {
        engine.state.used_through = self.used_through;
        engine.state.last_check_t = self.last_check_t;
        engine.state.retry_after = self.retry_after;
        engine.state.projection = self.projection;
        engine.state.in_force_through = self.in_force_through;
        engine.state.in_force_pq_proofs = self.in_force_pq_proofs;
        engine.state.final_block_z = self.final_block_z;
        engine.state.final_x_ms = self.final_x_ms;
        for slot in self.listed_added {
            engine.state.rollback_listed(slot);
        }
        engine.frames.truncate(self.frames_len);
        engine.fetched_amendments = self.fetched_amendments;
        engine.prune_amendments_dirty = self.prune_amendments_dirty;
        engine.non_tail_revision = self.non_tail_revision;
        for op in self.ops.into_iter().rev() {
            match op {
                StageOp::CheckInsert {
                    time,
                    sender,
                    created_time,
                } => {
                    engine.check_frames.remove(&(time, sender));
                    if let Some(checks) = engine.checks.get_mut(&time) {
                        checks.remove(&sender);
                        if created_time && checks.is_empty() {
                            engine.checks.remove(&time);
                        }
                    }
                }
                StageOp::TextPrev { digest, prev } => match prev {
                    Some(a) => {
                        engine.state.texts.insert(digest, a);
                    }
                    None => {
                        engine.state.texts.remove(&digest);
                    }
                },
                StageOp::YesPrev { digest, prev } => match prev {
                    Some(a) => {
                        engine.state.yeses.insert(digest, a);
                    }
                    None => {
                        engine.state.yeses.remove(&digest);
                    }
                },
                StageOp::RequestedInsert { digest, slot } => {
                    if let Some(slots) = engine.state.requested.get_mut(&digest) {
                        slots.remove(&slot);
                        if slots.is_empty() {
                            engine.state.requested.remove(&digest);
                        }
                    }
                }
                StageOp::RequestedRemove { digest, prev } => {
                    engine.state.requested.insert(digest, prev);
                }
                StageOp::MentionerInsert { pair, sender } => {
                    if let Some(ids) = engine.state.mentioners.get_mut(&pair) {
                        ids.remove(&sender);
                        if ids.is_empty() {
                            engine.state.mentioners.remove(&pair);
                        }
                    }
                }
                StageOp::PendingInsert(pair) => {
                    engine.state.pending.remove(&pair);
                }
                StageOp::PendingRemove(pair) => {
                    engine.state.pending.insert(pair);
                }
                StageOp::RatifiedInsert(slot) => {
                    engine.state.rollback_ratified(slot);
                }
                StageOp::SlotCreated(slot) => {
                    engine.state.slots.remove(&slot);
                }
                StageOp::SlotAcceptInsert {
                    slot,
                    value,
                    sender,
                } => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        if let Some(ids) = s.accepts.get_mut(&value) {
                            ids.remove(&sender);
                            if ids.is_empty() {
                                s.accepts.remove(&value);
                            }
                        }
                    }
                }
                StageOp::SlotValidInsert { slot, value } => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        s.valid.remove(&value);
                    }
                }
                StageOp::SlotSupportedInsert { slot, digest } => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        s.supported.remove(&digest);
                    }
                }
                StageOp::SlotHasValidValue { slot, prev } => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        s.has_valid_value = prev;
                    }
                }
                StageOp::CoinBookAttached(prev_mail) => {
                    engine.state.coin_book = None;
                    engine.state.coin_mail = prev_mail;
                }
                StageOp::CoinMailGroup(undo) => {
                    let slot = undo.slot;
                    let created_slot = undo.created_slot;
                    if let Some(mail) = engine.state.coin_mail.get_mut(&slot) {
                        mail.rollback_group(undo);
                    }
                    if created_slot {
                        engine.state.coin_mail.remove(&slot);
                    }
                }
                StageOp::Broadcast(slot, undo) => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        undo.rollback(&mut s.broadcast);
                    }
                }
                StageOp::Value(slot, undo) => {
                    if let Some(s) = engine.state.slots.get_mut(&slot) {
                        undo.rollback(&mut s.value);
                    }
                }
            }
        }
    }
}

pub struct SlotsEngine<'a> {
    now_ms: u64,
    genesis: Arc<GenesisConfig>,
    signer: &'a SignatureKeyPair,
    keys: Keyring,
    requested_keys: Validators,
    check: CheckCoinKey<'a>,
    state: State<'a>,
    // Derived from the contiguous decisions, outside the per-message copy.
    // Index i commits to slots 1..=i+1, including every winning time.
    ratified_prefixes: Vec<Digest>,
    frames: Vec<Vec<u8>>,
    speculation: Speculation,
    log_revision: u64,
    non_tail_revision: u64,
    checks: BTreeMap<u64, Checks>,
    // Exact frame index in `self.frames` for each stored CHECK, mirroring `self.checks`.
    check_frames: BTreeMap<(u64, ValidatorId), (usize, Digest)>,
    // Cached Appendix A message digest of the stored CHECK verified by the most
    // recent `receive`/`receive_checked` call (reuses the first check without a
    // second parse or signature verification).
    last_verified_check: Option<Digest>,
    proof_senders: BTreeMap<(u64, u8, u32), Validators>,
    fetched_amendments: usize,
    prune_amendments_dirty: bool,
    stage_undo: Option<StageUndo>,
    rebuilds: u64,
    parsed_frames: std::cell::Cell<u64>,
    sig_verifies: std::cell::Cell<u64>,
    coin_checks: std::cell::Cell<u64>,
    #[cfg(test)]
    panic_after_stage_ops: Option<usize>,
    #[cfg(test)]
    fail_after_stage_ops: Option<usize>,
    #[cfg(test)]
    fail_in_window_checks: bool,
    #[cfg(test)]
    fail_rebuild_from_snapshot: bool,
    #[cfg(test)]
    panic_after_speculation_update: bool,
    #[cfg(test)]
    recorded_stage_ops: Vec<&'static str>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
enum CanonicalFrame {
    Own(Box<Message>),
    Peer(Vec<u8>),
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SlotMemorySnapshot {
    broadcast: super::broadcast::BroadcastEngineSnapshot,
    value: super::value::ValueEngineSnapshot,
    accepts: BTreeMap<Value, Validators>,
    valid: BTreeSet<Value>,
    supported: BTreeSet<Digest>,
    has_valid_value: bool,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FullMemorySnapshot {
    now_ms: u64,
    owner: ValidatorId,
    requested_keys: Validators,
    coin_book: Option<coin::CoinBookSnapshot>,
    coin_mail: BTreeMap<u64, BTreeMap<(Digest, CoinKey), coin::CoinMailGroupSnapshot>>,
    views: Vec<TrustView>,
    signed_views: BTreeMap<ValidatorId, SignedTrustView>,
    retained_texts: BTreeSet<Digest>,
    pruned_slots: BTreeMap<u64, (Value, u32)>,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
    used_through: u64,
    archived_through: u64,
    slots: BTreeMap<u64, SlotMemorySnapshot>,
    texts: BTreeMap<Digest, Amendment>,
    yeses: BTreeMap<Digest, Amendment>,
    requested: BTreeMap<Digest, BTreeSet<u64>>,
    mentioners: BTreeMap<Pair, Validators>,
    retry_after: Option<(Digest, u64, ValidatorId)>,
    pending: BTreeSet<Pair>,
    last_check_t: Option<u64>,
    ratified: BTreeMap<u64, Value>,
    projection: SlotState,
    in_force_through: u64,
    in_force_pq_proofs: Option<u64>,
    final_block_z: Option<u64>,
    final_x_ms: Option<u64>,
    listed_amendments: BTreeMap<u64, Value>,
    frames: Vec<Vec<u8>>,
    speculation: SpeculationSnapshot,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalSlotMemorySnapshot {
    broadcast_runs: BTreeMap<Ballot, super::broadcast::BroadcastRun<()>>,
    broadcast_runs_by_digest: BTreeMap<Digest, BTreeSet<Ballot>>,
    broadcast_accepted_digests: BTreeSet<Digest>,
    broadcast_amendments: BTreeMap<Digest, Amendment>,
    broadcast_requested: BTreeMap<Digest, BTreeSet<u64>>,
    broadcast_supported_amendments: BTreeSet<Digest>,
    broadcast_messages: Vec<CanonicalFrame>,
    value_runs: BTreeMap<u64, ValueRun>,
    value_messages: Vec<CanonicalFrame>,
    value_binary_coins: Vec<(u64, u32, CoinDecision)>,
    value_coins: Vec<(u64, ValueCoinDecision)>,
    value_valid_values: BTreeMap<u64, BTreeSet<Value>>,
    accepts: BTreeMap<Value, Validators>,
    valid: BTreeSet<Value>,
    supported: BTreeSet<Digest>,
    has_valid_value: bool,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalMemorySnapshot {
    now_ms: u64,
    owner: ValidatorId,
    requested_keys: Validators,
    coin_book: Option<coin::CoinBookSnapshot>,
    coin_mail: BTreeMap<u64, BTreeMap<(Digest, CoinKey), coin::CoinMailGroupSnapshot>>,
    views: Vec<TrustView>,
    signed_views: BTreeMap<ValidatorId, SignedTrustView>,
    retained_texts: BTreeSet<Digest>,
    pruned_slots: BTreeMap<u64, (Value, u32)>,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
    used_through: u64,
    archived_through: u64,
    slots: BTreeMap<u64, CanonicalSlotMemorySnapshot>,
    texts: BTreeMap<Digest, Amendment>,
    yeses: BTreeMap<Digest, Amendment>,
    requested: BTreeMap<Digest, BTreeSet<u64>>,
    mentioners: BTreeMap<Pair, Validators>,
    retry_after: Option<(Digest, u64, ValidatorId)>,
    pending: BTreeSet<Pair>,
    last_check_t: Option<u64>,
    ratified: BTreeMap<u64, Value>,
    projection: SlotState,
    in_force_through: u64,
    in_force_pq_proofs: Option<u64>,
    final_block_z: Option<u64>,
    final_x_ms: Option<u64>,
    listed_amendments: BTreeMap<u64, Value>,
    frames: Vec<CanonicalFrame>,
    speculation: SpeculationSnapshot,
}

#[cfg(test)]
impl FullMemorySnapshot {
    /// Strip only non-deterministic ML-DSA-87 signature bytes from own stored frames
    /// when comparing two independent clean runs (reference vs post-rollback replay).
    /// Peer-signed frames stay raw byte-for-byte.
    pub(super) fn canonical(&self) -> CanonicalMemorySnapshot {
        let owner = self.owner;
        let canonicalize = |raw: &[Vec<u8>]| -> Vec<CanonicalFrame> {
            raw.iter()
                .map(|f| {
                    let msg = ParsedFrame::parse_run(f, &|_| true).unwrap().message;
                    if msg.sender == owner {
                        CanonicalFrame::Own(Box::new(msg))
                    } else {
                        CanonicalFrame::Peer(f.clone())
                    }
                })
                .collect()
        };
        CanonicalMemorySnapshot {
            now_ms: self.now_ms,
            owner: self.owner,
            requested_keys: self.requested_keys.clone(),
            coin_book: self.coin_book.clone(),
            coin_mail: self.coin_mail.clone(),
            views: self.views.clone(),
            signed_views: self.signed_views.clone(),
            retained_texts: self.retained_texts.clone(),
            pruned_slots: self.pruned_slots.clone(),
            pruned_checks_through: self.pruned_checks_through,
            last_pruned_check: self.last_pruned_check,
            used_through: self.used_through,
            archived_through: self.archived_through,
            slots: self
                .slots
                .iter()
                .map(|(&k, s)| {
                    (
                        k,
                        CanonicalSlotMemorySnapshot {
                            broadcast_runs: s.broadcast.runs.clone(),
                            broadcast_runs_by_digest: s.broadcast.runs_by_digest.clone(),
                            broadcast_accepted_digests: s.broadcast.accepted_digests.clone(),
                            broadcast_amendments: s.broadcast.amendments.clone(),
                            broadcast_requested: s.broadcast.requested.clone(),
                            broadcast_supported_amendments: s
                                .broadcast
                                .supported_amendments
                                .clone(),
                            broadcast_messages: canonicalize(&s.broadcast.stored_messages),
                            value_runs: s.value.runs.clone(),
                            value_messages: canonicalize(&s.value.stored_messages),
                            value_binary_coins: s.value.stored_binary_coins.clone(),
                            value_coins: s.value.stored_value_coins.clone(),
                            value_valid_values: s.value.stored_valid_values.clone(),
                            accepts: s.accepts.clone(),
                            valid: s.valid.clone(),
                            supported: s.supported.clone(),
                            has_valid_value: s.has_valid_value,
                        },
                    )
                })
                .collect(),
            texts: self.texts.clone(),
            yeses: self.yeses.clone(),
            requested: self.requested.clone(),
            mentioners: self.mentioners.clone(),
            retry_after: self.retry_after,
            pending: self.pending.clone(),
            last_check_t: self.last_check_t,
            ratified: self.ratified.clone(),
            projection: self.projection.clone(),
            in_force_through: self.in_force_through,
            in_force_pq_proofs: self.in_force_pq_proofs,
            final_block_z: self.final_block_z,
            final_x_ms: self.final_x_ms,
            listed_amendments: self.listed_amendments.clone(),
            frames: canonicalize(&self.frames),
            speculation: self.speculation.clone(),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SpeculationSnapshot {
    used: BTreeMap<ValidatorId, usize>,
    votes: BTreeMap<u64, Vec<(usize, bool)>>,
    waiting: BTreeMap<WaitKey, Vec<usize>>,
    reclaimable_bytes: BTreeMap<ValidatorId, (usize, Vec<usize>)>,
    exempt_coins: BTreeMap<Digest, Vec<usize>>,
    charged_checks: Vec<usize>,
    checks: BTreeMap<u64, Checks>,
    proof_senders: BTreeMap<(u64, u8, u32), Validators>,
    ratified_prefixes: Vec<Digest>,
    log_revision: u64,
}

struct StageGuard<'a, 'b> {
    engine: &'b mut SlotsEngine<'a>,
    active: bool,
}

impl<'a> std::ops::Deref for StageGuard<'a, '_> {
    type Target = SlotsEngine<'a>;
    fn deref(&self) -> &Self::Target {
        self.engine
    }
}

impl std::ops::DerefMut for StageGuard<'_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.engine
    }
}

impl Drop for StageGuard<'_, '_> {
    fn drop(&mut self) {
        if self.active {
            if let Some(undo) = self.engine.stage_undo.take() {
                undo.rollback(self.engine);
            }
        }
    }
}

struct StageCommitGuard<'a, 'b> {
    engine: &'b mut SlotsEngine<'a>,
    undo: Option<StageUndo>,
    prev_prefixes_len: usize,
    speculation_mutated: bool,
}

impl Drop for StageCommitGuard<'_, '_> {
    fn drop(&mut self) {
        if let Some(undo) = self.undo.take() {
            undo.rollback(self.engine);
            self.engine
                .ratified_prefixes
                .truncate(self.prev_prefixes_len);
            if self.speculation_mutated {
                self.engine.rebuild_speculation_from_frames();
            }
        }
    }
}

// Local comparison index only. Neither the wire digests nor StoredState
// change. Recovery derives the index again from the verified decisions.
pub(super) fn extend_prefix(previous: Digest, value: Value) -> Digest {
    let mut bytes = [0; 104];
    bytes[..48].copy_from_slice(&previous.0);
    bytes[48..].copy_from_slice(&value.encode());
    Digest(postfiat_crypto_provider::sha3_384_bytes(&bytes))
}

impl<'a> SlotsEngine<'a> {
    pub fn new(
        view: TrustView,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        genesis: GenesisConfig,
        check: CheckCoinKey<'a>,
    ) -> Result<Self, Error> {
        let signed = view.clone().sign(signer)?;
        Self::initialize(view, signer, known_keys, genesis, check, signed)
    }

    fn initialize(
        view: TrustView,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        genesis: GenesisConfig,
        check: CheckCoinKey<'a>,
        signed: SignedTrustView,
    ) -> Result<Self, Error> {
        if view.first_slot == 0 {
            return Err(Error::InvalidView);
        }
        let keys = keyring(view.owner, signer, known_keys)?;
        let projection = Arc::new(SlotState::start(&genesis, check)?);
        debug_assert_eq!(projection.applied_through, 0);
        let in_force_pq_proofs = genesis
            .catalog
            .settings
            .get(PQ_MAX_PROOFS_SETTING)
            .map(|r| r.initial);
        Ok(Self {
            now_ms: genesis.first_time,
            genesis: Arc::new(genesis),
            signer,
            keys,
            requested_keys: Validators::new(),
            check,
            state: State {
                coin_book: None,
                coin_mail: BTreeMap::new(),
                signed_views: Arc::new(BTreeMap::from([(view.owner, signed)])),
                retained_texts: BTreeSet::new(),
                pruned_slots: BTreeMap::new(),
                pruned_checks_through: None,
                last_pruned_check: None,
                views: vec![Arc::new(view)],
                used_through: 0,
                archived_through: 0,
                slots: BTreeMap::new(),
                texts: BTreeMap::new(),
                yeses: BTreeMap::new(),
                requested: BTreeMap::new(),
                mentioners: BTreeMap::new(),
                retry_after: None,
                pending: BTreeSet::new(),
                last_check_t: None,
                ratified: BTreeMap::new(),
                projection,
                in_force_through: 0,
                in_force_pq_proofs,
                final_block_z: None,
                final_x_ms: None,
                listed_amendments: BTreeMap::new(),
                listed_matched: 0,
                unlisted_ratified_times: BTreeMap::new(),
            },
            ratified_prefixes: Vec::new(),
            frames: Vec::new(),
            speculation: Speculation::default(),
            log_revision: 0,
            non_tail_revision: 0,
            checks: BTreeMap::new(),
            check_frames: BTreeMap::new(),
            last_verified_check: None,
            proof_senders: BTreeMap::new(),
            fetched_amendments: 0,
            prune_amendments_dirty: false,
            stage_undo: None,
            rebuilds: 0,
            parsed_frames: std::cell::Cell::new(0),
            sig_verifies: std::cell::Cell::new(0),
            coin_checks: std::cell::Cell::new(0),
            #[cfg(test)]
            panic_after_stage_ops: None,
            #[cfg(test)]
            fail_after_stage_ops: None,
            #[cfg(test)]
            fail_in_window_checks: false,
            #[cfg(test)]
            fail_rebuild_from_snapshot: false,
            #[cfg(test)]
            panic_after_speculation_update: false,
            #[cfg(test)]
            recorded_stage_ops: Vec::new(),
        })
    }

    fn is_staging(&self) -> bool {
        self.stage_undo.is_some()
    }

    fn push_undo(&mut self, op: StageOp) {
        if matches!(
            op,
            StageOp::TextPrev { .. }
                | StageOp::YesPrev { .. }
                | StageOp::PendingInsert(_)
                | StageOp::PendingRemove(_)
                | StageOp::SlotHasValidValue { .. }
                | StageOp::CoinBookAttached(_)
                | StageOp::Value(_, _)
        ) {
            self.bump_non_tail_revision();
        }
        if let Some(undo) = &mut self.stage_undo {
            #[cfg(test)]
            self.recorded_stage_ops.push(op.tag());
            undo.ops.push(op);
            #[cfg(test)]
            if self.panic_after_stage_ops == Some(undo.ops.len()) {
                self.panic_after_stage_ops = None;
                panic!("injected stage panic after op {}", undo.ops.len());
            }
        }
    }

    #[cfg(test)]
    pub(super) fn set_panic_after_stage_ops(&mut self, n: Option<usize>) {
        self.panic_after_stage_ops = n;
    }

    #[cfg(test)]
    pub(super) fn set_fail_after_stage_ops(&mut self, n: Option<usize>) {
        self.fail_after_stage_ops = n;
    }

    #[cfg(test)]
    pub(super) fn set_fail_in_window_checks(&mut self, fail: bool) {
        self.fail_in_window_checks = fail;
    }

    #[cfg(test)]
    pub(super) fn set_fail_rebuild_from_snapshot(&mut self, fail: bool) {
        self.fail_rebuild_from_snapshot = fail;
    }

    #[cfg(test)]
    pub(super) fn set_panic_after_speculation_update(&mut self, panic: bool) {
        self.panic_after_speculation_update = panic;
    }

    #[cfg(test)]
    pub(super) fn take_recorded_stage_ops(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.recorded_stage_ops)
    }

    pub fn metrics(&self) -> EngineMetrics {
        EngineMetrics {
            parsed_frames: self.parsed_frames.get(),
            sig_verifies: self.sig_verifies.get(),
            coin_checks: self.coin_checks.get(),
            rebuilds: self.rebuilds,
        }
    }

    /// Monotonic revision bumped whenever any non-tail `StoredState` field changes
    /// (anything other than `stored_frames`, `used_through`, `final_block_z`,
    /// `pruned_checks_through`, and `last_pruned_check`).
    pub fn non_tail_revision(&self) -> u64 {
        self.non_tail_revision
    }

    pub(super) fn bump_non_tail_revision(&mut self) {
        self.non_tail_revision = self.non_tail_revision.wrapping_add(1);
    }

    pub(super) fn record_parsed_frame(&self) {
        self.parsed_frames
            .set(self.parsed_frames.get().saturating_add(1));
    }

    pub(super) fn record_sig_verify(&self) {
        self.sig_verifies
            .set(self.sig_verifies.get().saturating_add(1));
    }

    pub(super) fn record_coin_check(&self) {
        self.coin_checks
            .set(self.coin_checks.get().saturating_add(1));
    }

    #[cfg(test)]
    pub(super) fn rebuild_count(&self) -> usize {
        self.rebuilds as usize
    }

    #[cfg(test)]
    pub(super) fn sig_verify_count(&self) -> usize {
        self.sig_verifies.get() as usize
    }

    #[cfg(test)]
    pub(super) fn has_binary_question(&self, slot: u64, round: u32) -> bool {
        self.state
            .slots
            .get(&slot)
            .is_some_and(|s| s.value.has_binary_question(slot, round))
    }

    #[cfg(test)]
    pub(super) fn value_current_round(&self, slot: u64) -> u32 {
        self.current_round(slot)
    }

    #[cfg(test)]
    pub(super) fn retry_after_state(&self) -> Option<(Digest, u64, ValidatorId)> {
        self.state.retry_after
    }

    #[cfg(test)]
    pub(super) fn set_retry_after_state(
        &mut self,
        retry_after: Option<(Digest, u64, ValidatorId)>,
    ) {
        self.state.retry_after = retry_after;
    }

    #[cfg(test)]
    pub(super) fn requested_digests(&self) -> BTreeSet<Digest> {
        self.state.requested.keys().copied().collect()
    }

    #[cfg(test)]
    pub(super) fn full_memory_snapshot(&self) -> FullMemorySnapshot {
        let Self {
            now_ms,
            genesis: _,
            signer: _,
            keys: _,
            requested_keys,
            check: _,
            state,
            ratified_prefixes: _,
            frames,
            speculation: _,
            log_revision: _,
            non_tail_revision: _,
            checks: _,
            check_frames: _,
            last_verified_check: _,
            proof_senders: _,
            fetched_amendments: _,
            prune_amendments_dirty: _,
            stage_undo: _,
            rebuilds: _,
            parsed_frames: _,
            sig_verifies: _,
            coin_checks: _,
            panic_after_stage_ops: _,
            fail_after_stage_ops: _,
            fail_in_window_checks: _,
            fail_rebuild_from_snapshot: _,
            panic_after_speculation_update: _,
            recorded_stage_ops: _,
        } = self;
        let State {
            coin_book,
            coin_mail,
            views,
            signed_views,
            retained_texts,
            pruned_slots,
            pruned_checks_through,
            last_pruned_check,
            used_through,
            archived_through,
            slots,
            texts,
            yeses,
            requested,
            mentioners,
            retry_after,
            pending,
            last_check_t,
            ratified,
            projection,
            in_force_through,
            in_force_pq_proofs,
            final_block_z,
            final_x_ms,
            listed_amendments,
            listed_matched: _,
            unlisted_ratified_times: _,
        } = state;
        FullMemorySnapshot {
            now_ms: *now_ms,
            owner: self.owner(),
            requested_keys: requested_keys.clone(),
            coin_book: coin_book.as_ref().map(|b| b.test_snapshot()),
            coin_mail: coin_mail
                .iter()
                .map(|(&slot, mail)| (slot, mail.test_snapshot()))
                .collect(),
            views: views.iter().map(|v| v.as_ref().clone()).collect(),
            signed_views: signed_views.as_ref().clone(),
            retained_texts: retained_texts.clone(),
            pruned_slots: pruned_slots.clone(),
            pruned_checks_through: *pruned_checks_through,
            last_pruned_check: *last_pruned_check,
            used_through: *used_through,
            archived_through: *archived_through,
            slots: slots
                .iter()
                .map(|(&k, s)| {
                    let Slot {
                        broadcast,
                        value,
                        accepts,
                        valid,
                        supported,
                        has_valid_value,
                    } = s;
                    (
                        k,
                        SlotMemorySnapshot {
                            broadcast: broadcast.test_snapshot(),
                            value: value.test_snapshot(),
                            accepts: accepts.clone(),
                            valid: valid.clone(),
                            supported: supported.clone(),
                            has_valid_value: *has_valid_value,
                        },
                    )
                })
                .collect(),
            texts: texts
                .iter()
                .map(|(&d, a)| (d, a.as_ref().clone()))
                .collect(),
            yeses: yeses
                .iter()
                .map(|(&d, a)| (d, a.as_ref().clone()))
                .collect(),
            requested: requested.clone(),
            mentioners: mentioners.clone(),
            retry_after: *retry_after,
            pending: pending.clone(),
            last_check_t: *last_check_t,
            ratified: ratified.clone(),
            projection: projection.as_ref().clone(),
            in_force_through: *in_force_through,
            in_force_pq_proofs: *in_force_pq_proofs,
            final_block_z: *final_block_z,
            final_x_ms: *final_x_ms,
            listed_amendments: listed_amendments.clone(),
            frames: frames.clone(),
            speculation: self.speculation_snapshot(),
        }
    }

    #[cfg(test)]
    pub(super) fn speculation_snapshot(&self) -> SpeculationSnapshot {
        let Speculation {
            used,
            votes,
            waiting,
            exempt_coins,
            charged_checks,
            reclaimable,
        } = &self.speculation;
        SpeculationSnapshot {
            used: used.clone(),
            votes: votes.clone(),
            waiting: waiting.clone(),
            reclaimable_bytes: reclaimable
                .iter()
                .map(|(&id, r)| (id, (r.bytes, r.indices.clone())))
                .collect(),
            exempt_coins: exempt_coins.clone(),
            charged_checks: charged_checks.clone(),
            checks: self.checks.clone(),
            proof_senders: self.proof_senders.clone(),
            ratified_prefixes: self.ratified_prefixes.clone(),
            log_revision: self.log_revision,
        }
    }

    fn attach_coin_book_staged(
        &mut self,
        book: Rc<coin::CoinBook>,
        mail: BTreeMap<u64, coin::CoinMail>,
    ) {
        let prev_mail = std::mem::replace(&mut self.state.coin_mail, mail);
        self.state.coin_book = Some(book);
        self.push_undo(StageOp::CoinBookAttached(prev_mail));
    }

    // Mutate in place with a Drop-guarded exact undo journal until all resulting
    // sends have been signed. Both Err and caught panics roll back completely.
    fn stage(
        &mut self,
        change: impl FnOnce(&mut Self) -> Result<Vec<Outbound>, Error>,
    ) -> Result<Vec<Outbound>, Error> {
        debug_assert!(self.stage_undo.is_none());
        let before_open = self.lowest_unratified_slot();
        let before_applied = self.slot_state().applied_through;
        let before_frames_len = self.frames.len();
        self.stage_undo = Some(StageUndo {
            used_through: self.state.used_through,
            last_check_t: self.state.last_check_t,
            retry_after: self.state.retry_after,
            projection: self.state.projection.clone(),
            in_force_through: self.state.in_force_through,
            in_force_pq_proofs: self.state.in_force_pq_proofs,
            final_block_z: self.state.final_block_z,
            final_x_ms: self.state.final_x_ms,
            listed_added: Vec::new(),
            frames_len: before_frames_len,
            fetched_amendments: self.fetched_amendments,
            prune_amendments_dirty: self.prune_amendments_dirty,
            non_tail_revision: self.non_tail_revision,
            ops: Vec::new(),
        });
        let mut guard = StageGuard {
            engine: self,
            active: true,
        };
        let mut evaluated_open = before_open;
        let mut out = change(&mut guard)?;
        loop {
            if guard.lowest_unratified_slot() > evaluated_open {
                guard.evaluate_window_checks(&mut evaluated_open, &mut out)?;
            }
            let before_coins = guard.lowest_unratified_slot();
            guard.drive_coins(&mut out)?;
            if guard.lowest_unratified_slot() == before_coins
                && guard.lowest_unratified_slot() <= evaluated_open
            {
                break;
            }
        }
        #[cfg(test)]
        if let Some(limit) = guard.fail_after_stage_ops {
            if guard
                .stage_undo
                .as_ref()
                .is_some_and(|u| u.ops.len() >= limit)
            {
                guard.fail_after_stage_ops = None;
                return Err(Error::InvalidSignature);
            }
        }
        guard.active = false;
        drop(guard);
        let undo = self.stage_undo.take().expect("stage undo active");
        let prev_prefixes_len = self.ratified_prefixes.len();
        let mut commit_guard = StageCommitGuard {
            engine: self,
            undo: Some(undo),
            prev_prefixes_len,
            speculation_mutated: false,
        };
        let snapshot = {
            let undo_ref = commit_guard.undo.as_ref().unwrap();
            commit_guard.engine.update_speculation(
                before_open,
                before_applied,
                before_frames_len,
                undo_ref,
                &mut commit_guard.speculation_mutated,
            )
        };
        if let Some(snapshot) = snapshot {
            // Rebuild without invalidated or excess mail before committing any
            // part of this transition, including its secondary indexes.
            #[cfg(test)]
            if commit_guard.engine.fail_rebuild_from_snapshot {
                commit_guard.engine.fail_rebuild_from_snapshot = false;
                return Err(Error::InvalidSignature);
            }
            let (mut restored, due) = commit_guard.engine.rebuild_from_snapshot(&snapshot)?;
            out.extend(due);
            restored.requested_keys = std::mem::take(&mut commit_guard.engine.requested_keys);
            restored.log_revision = commit_guard.engine.log_revision.wrapping_add(1);
            *commit_guard.engine = restored;
            let _ = commit_guard.undo.take();
            return Ok(out);
        }
        commit_guard.engine.index_ratifications();
        #[cfg(test)]
        if commit_guard.engine.panic_after_speculation_update {
            commit_guard.engine.panic_after_speculation_update = false;
            panic!("injected commit-phase panic after speculation update");
        }
        let _ = commit_guard.undo.take();
        Ok(out)
    }

    // Cold unwind-only repair if a panic happens mid-speculation update.
    fn rebuild_speculation_from_frames(&mut self) {
        let open = self.lowest_unratified_slot();
        self.speculation = Speculation::default();
        for index in 0..self.frames.len() {
            let (slot, sender, class) = self.classify_stored(&self.frames[index]);
            let Some(charged) = class else {
                continue;
            };
            let bytes = self.frames[index].len() - 4;
            if charged {
                *self.speculation.used.entry(sender).or_default() += bytes;
            }
            self.speculation
                .index(open, (slot, sender, charged), index, bytes);
        }
        self.rebuild_waiting_for_open();
    }

    #[cfg(test)]
    pub(super) fn buffered_counts(&self) -> (usize, usize, usize) {
        (
            self.state.slots.len(),
            self.checks.len(),
            self.state.mentioners.len(),
        )
    }

    #[cfg(test)]
    pub(super) fn envelope_counts(&self, k: u64) -> (usize, usize) {
        (
            self.state
                .slots
                .get(&k)
                .map_or(0, |s| s.broadcast.run_count()),
            self.state.coin_mail.get(&k).map_or(0, |m| m.len()),
        )
    }

    #[cfg(test)]
    pub(super) fn seed_valid_values(&mut self, k: u64, values: impl Iterator<Item = Value>) {
        self.slot(k).valid.extend(values);
    }

    #[cfg(test)]
    pub(super) fn assert_speculation_consistent(&self) {
        let open = self.lowest_unratified_slot();
        let mut expected_used: BTreeMap<ValidatorId, usize> = BTreeMap::new();
        let mut indexed: BTreeMap<usize, (u64, bool)> = BTreeMap::new();
        for (&k, votes) in &self.speculation.votes {
            assert!(k == 0 || k >= open, "stale slot {k} in votes (open={open})");
            for (pos, &(index, charged)) in votes.iter().enumerate() {
                assert!(indexed.insert(index, (k, charged)).is_none());
                let (slot, sender, class) = self.classify_stored(&self.frames[index]);
                assert_eq!(slot, k, "vote slot mismatch at index {index}");
                assert_eq!(
                    class,
                    Some(charged),
                    "charged bit mismatch for index {index} slot {k}"
                );
                if charged {
                    *expected_used.entry(sender).or_default() += self.frames[index].len() - 4;
                    if k == open {
                        let key = self
                            .wait_key_for_frame(&self.frames[index])
                            .expect("charged open-slot frame must have WaitKey");
                        assert!(
                            self.speculation
                                .waiting
                                .get(&key)
                                .is_some_and(|list| list.contains(&pos)),
                            "charged open-slot pos {pos} (index {index}) missing from waiting[{key:?}]"
                        );
                    }
                    if k == 0 {
                        assert!(self.speculation.charged_checks.contains(&pos));
                    }
                } else if k == open {
                    if let Some(tag) = self.coin_tag_of_frame(&self.frames[index]) {
                        assert!(
                            self.speculation
                                .exempt_coins
                                .get(&tag)
                                .is_some_and(|list| list.contains(&pos)),
                            "exempt open-slot coin pos {pos} (index {index}) missing from exempt_coins"
                        );
                    }
                }
            }
        }
        for (&sender, rec) in &self.speculation.reclaimable {
            let mut sum = 0usize;
            for &index in &rec.indices {
                assert!(indexed.insert(index, (0, true)).is_none());
                let (slot, s, class) = self.classify_stored(&self.frames[index]);
                assert_eq!(s, sender);
                assert!(slot > 0 && slot < open);
                assert_eq!(class, Some(true));
                let len = self.frames[index].len() - 4;
                sum += len;
                *expected_used.entry(sender).or_default() += len;
            }
            assert_eq!(sum, rec.bytes);
        }
        for (index, frame) in self.frames.iter().enumerate() {
            let (slot, sender, class) = self.classify_stored(frame);
            match class {
                None => assert!(!indexed.contains_key(&index)),
                Some(charged) => {
                    if slot == 0 || slot >= open || charged {
                        assert!(
                            indexed.contains_key(&index),
                            "frame {index} (slot {slot}, sender {sender:?}, charged {charged}) missing from speculation"
                        );
                    }
                }
            }
        }
        let actual_used: BTreeMap<_, _> = self
            .speculation
            .used
            .iter()
            .filter(|&(_, &b)| b > 0)
            .map(|(&id, &b)| (id, b))
            .collect();
        assert_eq!(actual_used, expected_used);
        let mut expected_check_keys = BTreeSet::new();
        for (&t, senders) in &self.checks {
            for &sender in senders.keys() {
                expected_check_keys.insert((t, sender));
                let &(idx, digest) = self
                    .check_frames
                    .get(&(t, sender))
                    .expect("check_frames must contain every key in checks");
                let msg = ParsedFrame::parse_run(&self.frames[idx], &|_| true)
                    .expect("authenticated log frame")
                    .message;
                assert_eq!(msg.sender, sender);
                assert!(matches!(msg.body, MessageBody::Check { time, .. } if time == t));
                assert_eq!(
                    super::sync::check_frame_digest(
                        &self.state.views[0].chain.encode(),
                        &self.frames[idx]
                    ),
                    Some(digest)
                );
            }
        }
        assert_eq!(
            self.check_frames.keys().copied().collect::<BTreeSet<_>>(),
            expected_check_keys
        );
    }

    /// Changes when admission rewrites the log instead of appending to it.
    pub fn log_revision(&self) -> u64 {
        self.log_revision
    }

    pub fn stored_messages(&self) -> &[Vec<u8>] {
        &self.frames
    }

    pub(crate) fn has_stored_check(&self, time: u64, sender: ValidatorId, frame: &[u8]) -> bool {
        self.check_frames
            .get(&(time, sender))
            .is_some_and(|&(idx, _)| {
                self.frames
                    .get(idx)
                    .is_some_and(|stored| stored.as_slice() == frame)
            })
    }

    /// Return the cached Appendix A message digest ONLY if `frame` matches the
    /// exact stored wire bytes of the stored `CHECK` for its `(sender, time)`.
    /// Performs no hashing, no parsing, and no signature verification.
    pub fn stored_check_digest(&self, frame: &[u8]) -> Option<Digest> {
        let chain = self.state.views[0].chain.encode();
        let (time, sender, _) = super::sync::check_frame_header_and_payload(&chain, frame)?;
        let &(idx, stored_digest) = self.check_frames.get(&(time, sender))?;
        self.frames
            .get(idx)
            .is_some_and(|stored| stored.as_slice() == frame)
            .then_some(stored_digest)
    }

    /// Return true if `frame` is a `CHECK` whose unsigned payload bytes match
    /// the stored `CHECK` for its `(time, sender)` without hashing or verifying
    /// the signature. Used for stranger duplicate charging when `receive_parsed`
    /// returns early without a verified digest; never used to remember digests
    /// for `GET-MESSAGES` omission.
    pub fn has_stored_check_payload(&self, frame: &[u8]) -> bool {
        let chain = self.state.views[0].chain.encode();
        let Some((time, sender, incoming_payload)) =
            super::sync::check_frame_header_and_payload(&chain, frame)
        else {
            return false;
        };
        let Some(&(idx, _)) = self.check_frames.get(&(time, sender)) else {
            return false;
        };
        self.frames.get(idx).is_some_and(|stored| {
            super::sync::check_frame_header_and_payload(&chain, stored)
                .is_some_and(|(_, _, stored_payload)| stored_payload == incoming_payload)
        })
    }

    /// Take the cached Appendix A message digest of a stored `CHECK` whose
    /// signature was verified by the most recent `receive`/`receive_checked`
    /// call (including valid re-signed duplicates from other signers without a
    /// second parse or signature verification). Own `CHECK`s are never verified
    /// by `receive_parsed` and match only via exact stored bytes above.
    pub fn take_verified_check_digest(&mut self) -> Option<Digest> {
        self.last_verified_check.take()
    }

    /// Appendix A message digests of all `CHECK`s currently stored in this engine.
    pub fn stored_check_digests(&self) -> BTreeSet<Digest> {
        self.check_frames.values().map(|&(_, d)| d).collect()
    }

    pub fn stored_coins(&self) -> BTreeMap<u64, ValueCoins> {
        self.state
            .slots
            .iter()
            .filter_map(|(&k, slot)| {
                let binary = slot.value.stored_binary_coins();
                let value = slot.value.stored_value_coins();
                if binary.is_empty() && value.is_empty() {
                    return None;
                }
                Some((
                    k,
                    ValueCoins {
                        binary: binary.iter().map(|&(_, r, d)| (r, d)).collect(),
                        value: value.iter().map(|&(_, d)| d).collect(),
                    },
                ))
            })
            .collect()
    }

    pub fn stored_state(&self) -> StoredState {
        self.snapshot(self.frames.clone())
    }

    fn snapshot(&self, stored_frames: Vec<Vec<u8>>) -> StoredState {
        StoredState {
            views: self
                .state
                .views
                .iter()
                .map(|v| v.as_ref().clone())
                .collect(),
            used_through: self.state.used_through,
            signed_views: self.state.signed_views.as_ref().clone(),
            known_keys: self.keys.as_ref().clone(),
            retained_texts: self
                .state
                .retained_texts
                .iter()
                .map(|&d| (d, self.state.texts[&d].as_ref().clone()))
                .collect(),
            pruned_slots: self.state.pruned_slots.clone(),
            pruned_checks_through: self.state.pruned_checks_through,
            last_pruned_check: self.state.last_pruned_check,
            stored_frames,
            stored_coins: self.stored_coins(),
            operator_yeses: self
                .state
                .yeses
                .values()
                .map(|a| a.as_ref().clone())
                .collect(),
            pending: self.state.pending.clone(),
            slots_with_valid_value: self
                .state
                .slots
                .iter()
                .filter_map(|(&k, slot)| slot.has_valid_value.then_some(k))
                .collect(),
            final_block_z: self.state.final_block_z,
            final_x_ms: self.state.final_x_ms,
            listed_amendments: self.state.listed_amendments.clone(),
        }
    }

    pub fn slot_state(&self) -> &SlotState {
        &self.state.projection
    }

    pub fn ratified(&self) -> &BTreeMap<u64, Value> {
        &self.state.ratified
    }

    fn index_ratifications(&mut self) {
        if self.ratified_prefixes.len() > self.state.ratified.len() {
            self.ratified_prefixes.clear();
        }
        if self.ratified_prefixes.len() == self.state.ratified.len() {
            return;
        }
        let first = self.ratified_prefixes.len() as u64 + 1;
        let mut prefix = self
            .ratified_prefixes
            .last()
            .copied()
            .unwrap_or(self.genesis.start_digest);
        for (expected, (&slot, &value)) in (first..).zip(self.state.ratified.range(first..)) {
            debug_assert_eq!(
                slot, expected,
                "ratified slots must form a contiguous prefix"
            );
            if slot != expected {
                break;
            }
            prefix = extend_prefix(prefix, value);
            self.ratified_prefixes.push(prefix);
        }
    }

    pub(super) fn ratified_prefixes(&self) -> &[Digest] {
        &self.ratified_prefixes
    }

    pub(super) fn coin_key_check(&self) -> CheckCoinKey<'a> {
        self.check
    }

    pub(super) fn genesis(&self) -> &GenesisConfig {
        &self.genesis
    }

    pub fn lowest_unratified_slot(&self) -> u64 {
        self.state.ratified.len() as u64 + 1
    }

    pub fn used_through(&self) -> u64 {
        self.state.used_through
    }

    pub fn final_block_z(&self) -> Option<u64> {
        self.state.final_block_z
    }

    pub fn pruned_checks_through(&self) -> Option<u64> {
        self.state.pruned_checks_through
    }

    pub fn last_pruned_check(&self) -> Option<u64> {
        self.state.last_pruned_check
    }

    pub fn pending(&self) -> &BTreeSet<Pair> {
        &self.state.pending
    }

    pub fn last_check_t(&self) -> Option<u64> {
        self.state.last_check_t
    }

    pub fn last_own_check_time(&self) -> Option<u64> {
        self.state.last_check_t.max(self.state.last_pruned_check)
    }

    /// Verified CHECKs still in the log, newest marks first.
    pub fn check_times_since(
        &self,
        since_ms: u64,
    ) -> impl Iterator<Item = (ValidatorId, u64)> + '_ {
        self.checks
            .range(since_ms..)
            .rev()
            .flat_map(|(&t, checks)| checks.keys().map(move |&sender| (sender, t)))
    }

    pub fn is_pruned(&self, slot: u64) -> bool {
        self.state.pruned_slots.contains_key(&slot)
    }

    pub fn amendment(&self, digest: Digest) -> Option<&Amendment> {
        self.state
            .texts
            .get(&digest)
            .or_else(|| self.state.yeses.get(&digest))
            .map(AsRef::as_ref)
    }

    fn view(&self, k: u64) -> &Arc<TrustView> {
        let views = &self.state.views;
        &views[views
            .partition_point(|v| v.first_slot <= k)
            .saturating_sub(1)]
    }

    pub fn view_for_slot(&self, k: u64) -> &TrustView {
        self.view(k)
    }

    fn owner(&self) -> ValidatorId {
        self.state.views[0].owner
    }

    fn slot(&mut self, k: u64) -> &mut Slot<'a> {
        debug_assert_ne!(k, 0, "start shares belong only in coin_mail");
        if !self.state.slots.contains_key(&k) {
            let view = self.view(k).clone();
            self.state.slots.insert(
                k,
                Slot {
                    broadcast: BroadcastEngine::with_keys(
                        view.clone(),
                        self.signer,
                        self.keys.clone(),
                        self.check,
                    ),
                    value: ValueEngine::with_keys(view, self.signer, self.keys.clone()),
                    accepts: BTreeMap::new(),
                    valid: BTreeSet::new(),
                    supported: BTreeSet::new(),
                    has_valid_value: false,
                },
            );
            self.push_undo(StageOp::SlotCreated(k));
        }
        self.state.slots.get_mut(&k).unwrap()
    }

    fn supply_binary_coin_staged(
        &mut self,
        k: u64,
        q: u32,
        round: u32,
        bit: bool,
    ) -> Result<Vec<Outbound>, Error> {
        let (out, undo) = self
            .slot(k)
            .value
            .supply_binary_coin_undo(k, q, round, bit)?;
        if let Some(undo) = undo {
            self.push_undo(StageOp::Value(k, undo));
        }
        Ok(out)
    }

    fn supply_value_coin_staged(
        &mut self,
        k: u64,
        q: u32,
        coin: [u8; 48],
    ) -> Result<Vec<Outbound>, Error> {
        let (out, undo) = self.slot(k).value.supply_value_coin_undo(k, q, coin)?;
        if let Some(undo) = undo {
            self.push_undo(StageOp::Value(k, undo));
        }
        Ok(out)
    }

    pub fn value_run(&self, k: u64) -> Option<&ValueRun> {
        self.state.slots.get(&k)?.value.run(k)
    }

    pub fn is_valid(&self, k: u64, value: Value) -> bool {
        self.state
            .pruned_slots
            .get(&k)
            .is_some_and(|&(v, _)| v == value)
            || self
                .state
                .slots
                .get(&k)
                .is_some_and(|s| s.valid.contains(&value))
    }

    pub fn accepted(&self, ballot: Ballot) -> bool {
        self.state
            .slots
            .get(&ballot.slot)
            .is_some_and(|s| s.broadcast.accepted(ballot))
    }

    fn outgoing(
        &self,
        recipient: Option<ValidatorId>,
        slot: u64,
        body: MessageBody,
    ) -> Result<Outbound, Error> {
        let msg = Message {
            chain: self.state.views[0].chain.clone(),
            sender: self.owner(),
            slot,
            body,
        };
        Ok(Outbound {
            recipient,
            frame: msg.encode(Some(self.signer))?,
        })
    }

    fn sent(&mut self, k: u64, out: &[Outbound]) {
        if !out.is_empty() {
            self.state.used_through = self.state.used_through.max(k);
        }
    }

    fn collect(&mut self, k: u64, out: &[Outbound]) {
        self.sent(k, out);
        let slot = self.slot(k);
        let broadcast = slot.broadcast.take_stored_messages();
        let value = slot.value.take_stored_messages();
        self.frames.extend(broadcast);
        self.frames.extend(value);
    }

    fn check_amendment(&self, a: &Amendment) -> Result<Digest, Error> {
        if a.chain != self.state.views[0].chain {
            return Err(Error::WrongChain);
        }
        if let AmendmentBody::RemoveCoinKey { key, .. } = &a.body {
            if !(self.check)(key.as_bytes()) {
                return Err(Error::InvalidKey);
            }
        }
        a.digest()
    }

    /// COB-13 conditions 1 and 2. A missing lower text leaves the projection
    /// behind the ratified prefix, so even a correct previous digest must wait.
    pub fn eligible(&self, a: &Amendment) -> bool {
        a.slot == self.lowest_unratified_slot()
            && self.check_amendment(a).is_ok()
            && self.fits_projection(a)
    }

    fn pq_in_force_context(&self) -> PqInForceContext {
        let mut open_proofs = false;
        let mut open_verify_units = false;
        for k in (self.state.in_force_through + 1)..=self.slot_state().applied_through {
            if let Some(v) = self.state.ratified.get(&k) {
                if let Some(a) = self.amendment(v.amendment_digest) {
                    if let AmendmentBody::Setting { name, .. } = &a.body {
                        if name == PQ_MAX_PROOFS_SETTING {
                            open_proofs = true;
                        } else if name == PQ_MAX_VERIFY_UNITS_SETTING {
                            open_verify_units = true;
                        }
                    }
                }
            }
        }
        PqInForceContext {
            in_force_proofs: self.state.in_force_pq_proofs,
            open_proofs,
            open_verify_units,
        }
    }

    fn fits_projection(&self, a: &Amendment) -> bool {
        let state = self.slot_state();
        state.applied_through + 1 == a.slot
            && a.previous == state.previous
            && state.eligible_with_in_force(
                &self.genesis.catalog,
                &a.body,
                self.pq_in_force_context(),
            )
    }

    pub fn supports(&self, a: &Amendment) -> bool {
        self.state.slots.get(&a.slot).is_some_and(|slot| {
            slot.broadcast
                .supported_amendments()
                .any(|supported| supported == a)
        })
    }

    pub fn propose(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        if !self.active(a.slot) {
            return Ok(Vec::new());
        }
        let digest = self.check_amendment(&a)?;
        self.stage(|engine| {
            let k = a.slot;
            let b = Ballot {
                proposer: engine.owner(),
                slot: k,
                amendment_digest: digest,
            };
            let (mut out, b_undo) = engine.slot(k).broadcast.propose_undo(a.clone())?;
            engine.push_undo(StageOp::Broadcast(k, b_undo));
            engine.collect(k, &out);
            engine.note_accepted(b);
            engine.remember(digest, a);
            engine.advance_prefix(&mut out)?;
            Ok(out)
        })
    }

    /// A yes is bound to the whole amendment, including its parent and slot.
    /// An early decision can become effective only when its context is known.
    pub fn operator_yes(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        let digest = self.check_amendment(&a)?;
        if self.state.pruned_slots.contains_key(&a.slot)
            || self.state.ratified.contains_key(&a.slot)
            || (self.state.yeses.contains_key(&digest)
                && (self.supports(&a) || !self.fits_projection(&a)))
        {
            return Ok(Vec::new());
        }
        self.stage(|engine| {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                engine.state.yeses.entry(digest)
            {
                slot.insert(Arc::new(a));
                engine.push_undo(StageOp::YesPrev { digest, prev: None });
                if let Some(prev_req) = engine.state.requested.remove(&digest) {
                    engine.push_undo(StageOp::RequestedRemove {
                        digest,
                        prev: prev_req,
                    });
                }
            }
            let mut out = Vec::new();
            engine.activate_yes(digest, &mut out)?;
            Ok(out)
        })
    }

    /// COB-13. Withdraw an open decision across all proposers. Any ECHO
    /// already sent remains on disk and continues to count.
    pub fn operator_withdraw_yes(&mut self, digest: Digest) -> Result<(), Error> {
        let Some(a) = self.state.yeses.get(&digest) else {
            if self
                .state
                .ratified
                .values()
                .any(|v| v.amendment_digest == digest)
            {
                return Err(Error::WrongSlot);
            }
            return Ok(());
        };
        let k = a.slot;
        if self.state.ratified.contains_key(&k) {
            return Err(Error::WrongSlot);
        }
        self.stage(|next| {
            next.remove_yes(k, digest);
            if let Some(slot) = next.state.slots.get_mut(&k) {
                let b_undo = slot.broadcast.withdraw_support_for_digest_undo(k, digest);
                next.push_undo(StageOp::Broadcast(k, b_undo));
            }
            Ok(Vec::new())
        })?;
        Ok(())
    }

    fn remove_yes(&mut self, k: u64, digest: Digest) {
        if let Some(prev) = self.state.yeses.remove(&digest) {
            self.push_undo(StageOp::YesPrev {
                digest,
                prev: Some(prev),
            });
        }
        // The operator may have supplied the only copy while votes arrived.
        // Restore the same fetch eligibility that replay would reconstruct.
        if self.amendment(digest).is_none()
            && self
                .state
                .mentioners
                .get(&(k, digest))
                .is_some_and(|ids| self.view(k).has_weak_support(ids))
            && self.state.requested.entry(digest).or_default().insert(k)
        {
            self.push_undo(StageOp::RequestedInsert { digest, slot: k });
        }
    }

    fn activate_yes(&mut self, digest: Digest, out: &mut Vec<Outbound>) -> Result<(), Error> {
        let a = self.state.yeses[&digest].clone();
        if self.state.pruned_slots.contains_key(&a.slot)
            || self.supports(&a)
            || !self.fits_projection(&a)
        {
            return Ok(());
        }
        let k = a.slot;
        let (sends, b_undo) = self.slot(k).broadcast.support_undo(a.as_ref().clone())?;
        self.push_undo(StageOp::Broadcast(k, b_undo));
        self.collect(k, &sends);
        if self.state.slots[&k].broadcast.accepted_digest(digest) {
            self.note_pair(k, digest);
        }
        out.extend(sends);
        Ok(())
    }

    fn remember(&mut self, d: Digest, a: Amendment) {
        if let Some(prev_req) = self.state.requested.remove(&d) {
            self.push_undo(StageOp::RequestedRemove {
                digest: d,
                prev: prev_req,
            });
        }
        let prev = self.state.texts.insert(d, Arc::new(a));
        self.push_undo(StageOp::TextPrev { digest: d, prev });
    }

    fn note_accepted(&mut self, b: Ballot) {
        if self.accepted(b) {
            if self.slot(b.slot).supported.insert(b.amendment_digest) {
                self.push_undo(StageOp::SlotSupportedInsert {
                    slot: b.slot,
                    digest: b.amendment_digest,
                });
            }
            self.state.used_through = self.state.used_through.max(b.slot);
            self.note_pair(b.slot, b.amendment_digest);
        }
    }

    fn slot_has_valid_value(&self, k: u64) -> bool {
        self.state.pruned_slots.contains_key(&k)
            || self
                .state
                .slots
                .get(&k)
                .is_some_and(|slot| slot.has_valid_value)
    }

    fn note_pair(&mut self, k: u64, digest: Digest) {
        if !self.slot_has_valid_value(k)
            && !self.state.ratified.contains_key(&k)
            && self.state.pending.insert((k, digest))
        {
            self.push_undo(StageOp::PendingInsert((k, digest)));
        }
    }

    fn remove_pending_for_slot(&mut self, k: u64) {
        let removed: Vec<_> = self
            .state
            .pending
            .iter()
            .copied()
            .filter(|&(slot, _)| slot == k)
            .collect();
        if !removed.is_empty() && self.fetched_amendments > 0 {
            self.prune_amendments_dirty = true;
        }
        for pair in removed {
            self.state.pending.remove(&pair);
            self.push_undo(StageOp::PendingRemove(pair));
        }
    }

    // A result needs no text. Application advances separately, in order,
    // including when a previously requested text is the only new input.
    fn advance_prefix(&mut self, out: &mut Vec<Outbound>) -> Result<(), Error> {
        let before = self.lowest_unratified_slot();
        let applied = self.slot_state().applied_through;
        loop {
            let k = self.lowest_unratified_slot();
            let Some((v, _)) = self.decision(k) else {
                break;
            };
            self.state.record_ratified(k, v);
            self.push_undo(StageOp::RatifiedInsert(k));
            self.remove_pending_for_slot(k);
            let losing: Vec<_> = self
                .state
                .yeses
                .iter()
                .filter_map(|(&d, a)| (a.slot == k && d != v.amendment_digest).then_some(d))
                .collect();
            for digest in losing {
                self.remove_yes(k, digest);
            }
            if !self.state.pruned_slots.contains_key(&k) {
                let b_undo = self
                    .slot(k)
                    .broadcast
                    .void_losing_support_undo(v.amendment_digest);
                self.push_undo(StageOp::Broadcast(k, b_undo));
            }
        }
        while let Some(v) = self
            .state
            .ratified
            .get(&(self.slot_state().applied_through + 1))
        {
            let k = self.slot_state().applied_through + 1;
            let d = v.amendment_digest;
            // Restore any surviving operator decision in its original
            // context for late INITs, or void an ineligible yes for an
            // already-ratified slot so live execution, prune rebuilds, and
            // cold recovery stay identical.
            if let Some(yes) = self.state.yeses.get(&d).cloned() {
                if self.fits_projection(&yes) {
                    self.activate_yes(d, out)?;
                } else {
                    self.remove_yes(k, d);
                }
            }
            let Some(a) = self
                .state
                .texts
                .get(&d)
                .or_else(|| self.state.yeses.get(&d))
            else {
                break;
            };
            if a.slot != k {
                break;
            }
            if matches!(a.body, AmendmentBody::RemoveCoinKey { .. })
                && !self
                    .slot_state()
                    .is_eligible(&self.genesis.catalog, &a.body)
            {
                return Err(Error::InvalidKey);
            }
            Arc::make_mut(&mut self.state.projection).apply(&self.genesis.catalog, d, a);
            self.advance_in_force();
        }
        let applied_after = self.slot_state().applied_through;
        let newly_requested: Vec<_> = self
            .state
            .ratified
            .range((applied_after + 1)..)
            .filter_map(|(&rk, &rv)| {
                let d = rv.amendment_digest;
                self.amendment(d).is_none().then_some((d, rk))
            })
            .collect();
        for (d, rk) in newly_requested {
            if self.state.requested.entry(d).or_default().insert(rk) {
                self.push_undo(StageOp::RequestedInsert {
                    digest: d,
                    slot: rk,
                });
            }
        }
        let k = self.lowest_unratified_slot();
        if k != before {
            // COB-4 (2–3): CHECKs now count under the new lowest open
            // view. That choice must survive losing the preceding proof.
            self.state.used_through = self.state.used_through.max(k);
        }
        if k != before
            || applied != self.slot_state().applied_through
            || !self.state.yeses.is_empty()
        {
            self.activate_slot(k, out)?;
        }
        Ok(())
    }

    fn activate_slot(&mut self, k: u64, out: &mut Vec<Outbound>) -> Result<(), Error> {
        let approvals: Vec<_> = self
            .state
            .yeses
            .iter()
            .filter_map(|(&d, a)| (a.slot == k).then_some(d))
            .collect();
        for d in approvals {
            self.activate_yes(d, out)?;
        }
        Ok(())
    }

    // COB-9 (b). The caller cannot take a coin while a predecessor's
    // removal might still be unknown. FINISH proofs can always arrive.
    fn can_take_coin(&self, k: u64) -> bool {
        !self.state.pruned_slots.contains_key(&k)
            && k == self.lowest_unratified_slot()
            && self.slot_state().applied_through + 1 == k
    }

    pub fn awaiting_binary_coins(&self, k: u64) -> Vec<(u32, u32)> {
        self.value_run(k)
            .filter(|_| self.can_take_coin(k))
            .map(ValueRun::awaiting_binary_coins)
            .unwrap_or_default()
    }

    pub fn awaiting_value_coins(&self, k: u64) -> Vec<u32> {
        self.value_run(k)
            .filter(|_| self.can_take_coin(k))
            .map(ValueRun::awaiting_value_coins)
            .unwrap_or_default()
    }

    pub fn deliver_binary_coin(
        &mut self,
        k: u64,
        value_round: u32,
        binary_round: u32,
        bit: bool,
    ) -> Result<Vec<Outbound>, Error> {
        self.deliver_coin(k, |v| {
            v.supply_binary_coin_undo(k, value_round, binary_round, bit)
        })
    }

    pub fn deliver_value_coin(
        &mut self,
        k: u64,
        round: u32,
        coin: [u8; 48],
    ) -> Result<Vec<Outbound>, Error> {
        self.deliver_coin(k, |v| v.supply_value_coin_undo(k, round, coin))
    }

    fn deliver_coin(
        &mut self,
        k: u64,
        apply: impl FnOnce(
            &mut ValueEngine<'a>,
        ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error>,
    ) -> Result<Vec<Outbound>, Error> {
        if self.state.coin_book.is_some() || !self.can_take_coin(k) {
            return Err(Error::UnexpectedCoin);
        }
        self.stage(|engine| {
            let before_open = engine.lowest_unratified_slot();
            let (mut out, v_undo) = apply(&mut engine.slot(k).value)?;
            if let Some(v_undo) = v_undo {
                engine.push_undo(StageOp::Value(k, v_undo));
            }
            engine.collect(k, &out);
            engine.advance_prefix(&mut out)?;
            if before_open != engine.lowest_unratified_slot() {
                engine.request_missing_ratified_texts(&mut out)?;
            }
            Ok(out)
        })
    }

    fn mention(&mut self, pair: Pair, sender: ValidatorId) {
        let (k, d) = pair;
        if self.too_far_ahead(k)
            || self.state.texts.get(&d).is_some_and(|a| a.slot != k)
            || self.state.pruned_slots.contains_key(&k)
        {
            return;
        }
        let view = self.view(k).clone();
        if !view.trusts(sender) {
            return;
        }
        // A fetched AMENDMENT still needs its mentions for accounting, even
        // when unordered recovery has already loaded the text.
        let inserted = self
            .state
            .mentioners
            .entry(pair)
            .or_default()
            .insert(sender);
        if inserted {
            self.push_undo(StageOp::MentionerInsert { pair, sender });
            if !self.state.texts.contains_key(&d)
                && !self.state.yeses.contains_key(&d)
                && view.has_weak_support(&self.state.mentioners[&pair])
                && self.state.requested.entry(d).or_default().insert(k)
            {
                self.push_undo(StageOp::RequestedInsert { digest: d, slot: k });
            }
        }
    }

    /// All missing texts, with trusted sources that mentioned each digest.
    /// A ratified value needs no further evidence to request its text.
    pub fn missing_amendment_requests(&self) -> BTreeMap<Digest, Vec<ValidatorId>> {
        let mut needed = BTreeMap::new();
        for (&digest, slots) in &self.state.requested {
            let mut active = false;
            let mut sources = Validators::new();
            for &slot in slots {
                if self.is_pruned(slot) {
                    continue;
                }
                active = true;
                if self
                    .ratified()
                    .get(&slot)
                    .is_some_and(|v| v.amendment_digest == digest)
                {
                    sources.extend(self.view(slot).trusted_list());
                } else if let Some(ids) = self.state.mentioners.get(&(slot, digest)) {
                    sources.extend(ids);
                }
            }
            if active {
                sources.remove(&self.owner());
                needed.insert(digest, sources.into_iter().collect());
            }
        }
        needed
    }

    /// Retry a bounded batch even when there is no new CHECK to send.
    pub fn retry_amendment_requests(&mut self) -> Result<Vec<Outbound>, Error> {
        let mut out = Vec::new();
        self.retry_texts(false, &mut out)?;
        Ok(out)
    }

    fn request_missing_ratified_texts(&mut self, out: &mut Vec<Outbound>) -> Result<(), Error> {
        self.retry_texts(true, out)
    }

    fn retry_texts(&mut self, ratified_only: bool, out: &mut Vec<Outbound>) -> Result<(), Error> {
        // Rotate across both digests and peers, including when the first
        // eight requests are lost or the first peer never answers.
        let mut next = Vec::new();
        let mut wrap = Vec::new();
        'batch: for (&d, slots) in &self.state.requested {
            for &k in slots {
                let winner = self
                    .ratified()
                    .get(&k)
                    .is_some_and(|v| v.amendment_digest == d);
                if ratified_only && !winner {
                    continue;
                }
                let peers = self.state.mentioners.get(&(k, d));
                let trusted;
                let targets = if winner && (ratified_only || peers.is_none()) {
                    trusted = self.view(k).trusted_list();
                    &trusted
                } else if let Some(peers) = peers {
                    peers
                } else {
                    continue;
                };
                for &peer in targets {
                    if peer == self.owner() {
                        continue;
                    }
                    let target = (d, k, peer);
                    if Some(target) > self.state.retry_after {
                        next.push(target);
                        if next.len() == MAX_GET_AMENDMENTS_PER_STEP {
                            break 'batch;
                        }
                    } else if wrap.len() < MAX_GET_AMENDMENTS_PER_STEP {
                        wrap.push(target);
                    }
                }
            }
        }
        for target @ (d, _, peer) in next
            .into_iter()
            .chain(wrap)
            .take(MAX_GET_AMENDMENTS_PER_STEP)
        {
            out.push(self.outgoing(Some(peer), 0, MessageBody::GetAmendment(d))?);
            self.state.retry_after = Some(target);
        }
        Ok(())
    }

    pub(super) fn default_final_x(&self, z: u64) -> u64 {
        let min_x = z.saturating_add(self.genesis.find_delay_ms);
        self.state.final_x_ms.map_or(min_x, |old| old.max(min_x))
    }

    pub(super) fn would_advance_in_force(
        &self,
        final_x: u64,
        new_listed: &BTreeMap<u64, Value>,
    ) -> bool {
        if self.state.in_force_through >= self.state.projection.applied_through {
            return false;
        }
        let next = self.state.in_force_through + 1;
        let Some(&listed_v) = new_listed
            .get(&next)
            .or_else(|| self.state.listed_amendments.get(&next))
        else {
            return false;
        };
        if self.state.ratified.get(&next) != Some(&listed_v) {
            return false;
        }
        let Some(a) = self
            .amendment(listed_v.amendment_digest)
            .filter(|a| a.slot == next)
        else {
            return false;
        };
        let delay =
            u128::from(self.genesis.find_delay_ms) + u128::from(self.genesis.rule_switch_delay_ms);
        !(matches!(a.body, AmendmentBody::RuleSwitch { .. })
            && u128::from(listed_v.time) + delay > u128::from(final_x))
    }

    pub(super) fn open_slot_has_yes(&self) -> bool {
        let open = self.lowest_unratified_slot();
        self.state.yeses.values().any(|a| a.slot == open)
    }

    pub(super) fn advance_in_force(&mut self) {
        let Some(final_x) = self.state.final_x_ms else {
            return;
        };
        // COB-15 / COB-17: exact same threshold as `blocks::classify()`:
        // a listed RuleSwitch (and any Setting listed after it) takes effect
        // in the first final block with `X >= T + W + D`.
        let delay =
            u128::from(self.genesis.find_delay_ms) + u128::from(self.genesis.rule_switch_delay_ms);
        while self.state.in_force_through < self.state.projection.applied_through {
            let next = self.state.in_force_through + 1;
            let Some(&listed_v) = self.state.listed_amendments.get(&next) else {
                break;
            };
            if self.state.ratified.get(&next) != Some(&listed_v) {
                break;
            }
            let Some(a) = self
                .amendment(listed_v.amendment_digest)
                .filter(|a| a.slot == next)
            else {
                break;
            };
            if matches!(a.body, AmendmentBody::RuleSwitch { .. })
                && u128::from(listed_v.time) + delay > u128::from(final_x)
            {
                break;
            }
            if let AmendmentBody::Setting { name, value } = &a.body {
                if name == PQ_MAX_PROOFS_SETTING && self.state.in_force_pq_proofs.is_some() {
                    self.state.in_force_pq_proofs = Some(*value);
                }
            }
            self.state.in_force_through = next;
        }
    }

    pub fn mark_block_final(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<Vec<Outbound>, Error> {
        self.mark_block_final_at(self.default_final_x(z), z, listed)
    }

    pub fn mark_block_final_changed(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<bool, Error> {
        let x = self.default_final_x(z);
        let prev_z = self.state.final_block_z;
        let prev_x = self.state.final_x_ms;
        let prev_used = self.state.used_through;
        let prev_listed_len = self.state.listed_amendments.len();
        let sends = self.mark_block_final_at(x, z, listed)?;
        Ok(!sends.is_empty()
            || self.state.final_block_z != prev_z
            || self.state.final_x_ms != prev_x
            || self.state.used_through != prev_used
            || self.state.listed_amendments.len() != prev_listed_len)
    }

    pub fn mark_block_final_at(
        &mut self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<Vec<Outbound>, Error> {
        if !z.is_multiple_of(CHECK_INTERVAL_MS)
            || self.state.final_block_z.is_some_and(|old| z < old)
            || self.state.final_x_ms.is_some_and(|old| x < old)
            || u128::from(x) < u128::from(z) + u128::from(self.genesis.find_delay_ms)
        {
            return Err(Error::InvalidTime);
        }
        let mut additions = BTreeMap::new();
        for (k, v) in listed {
            if k == 0 {
                return Err(Error::WrongSlot);
            }
            if v.time < self.genesis.first_time
                || !v.time.is_multiple_of(CHECK_INTERVAL_MS)
                || v.time > z
            {
                return Err(Error::InvalidTime);
            }
            if self
                .state
                .listed_amendments
                .get(&k)
                .is_some_and(|old| *old != v)
                || additions.insert(k, v).is_some_and(|old| old != v)
            {
                return Err(Error::InconsistentLog);
            }
        }
        let out = self.stage(|engine| {
            let mut added_any = false;
            for (k, v) in additions {
                if !engine.state.listed_amendments.contains_key(&k) {
                    if let Some(undo) = &mut engine.stage_undo {
                        undo.listed_added.push(k);
                    }
                    engine.state.record_listed(k, v);
                    added_any = true;
                }
            }
            if added_any {
                engine.bump_non_tail_revision();
            }
            engine.state.final_block_z = Some(z);
            engine.state.final_x_ms = Some(x);
            engine.state.used_through = engine
                .state
                .used_through
                .max(engine.lowest_unratified_slot());
            let prev_in_force_through = engine.state.in_force_through;
            engine.advance_in_force();
            let mut out = Vec::new();
            if engine.state.in_force_through != prev_in_force_through {
                engine.activate_slot(engine.lowest_unratified_slot(), &mut out)?;
            }
            Ok(out)
        })?;
        // Advance time (and release expired speculative CHECK charges) ONLY
        // after the staged transition commits, so a failed stage never mutates
        // `self.speculation`.
        self.advance_time(z);
        Ok(out)
    }

    fn first_after(&self, z: Option<u64>) -> Option<u64> {
        match z {
            Some(t) if t >= self.genesis.first_time => t.checked_add(CHECK_INTERVAL_MS),
            _ => Some(self.genesis.first_time),
        }
    }

    pub fn is_complete_up_to(&self, z: u64) -> bool {
        z.is_multiple_of(CHECK_INTERVAL_MS) && self.first_incomplete_through(z).is_none()
    }

    /// COB-16 evidence for a single T, independent of any final block.
    pub fn is_complete_at_t(&self, t: u64) -> bool {
        let Some(checks) = self.checks.get(&t) else {
            return false;
        };
        let open = self.lowest_unratified_slot();
        // A contiguous prefix and sorted pairs make the highest slot
        // sufficient. Each subset may choose its own q complete senders.
        let complete = checks
            .iter()
            .filter_map(|(&sender, pairs)| {
                pairs
                    .last()
                    .is_none_or(|&(k, _)| k < open)
                    .then_some(sender)
            })
            .collect();
        self.view(open).has_strong_support(&complete)
    }

    /// First CHECK time still needed under COB-16, or None if even the
    /// last representable interval is covered.
    pub fn first_incomplete_time(&self) -> Option<u64> {
        self.first_incomplete_through(u64::MAX)
    }

    /// Use the same subset quorums and finality coverage as GET-MESSAGES.
    /// A stray unratified pair cannot make an otherwise complete mark a gap.
    pub fn first_incomplete_mark(&self) -> Option<IncompleteMarkStatus> {
        let time_ms = self.first_incomplete_time()?;
        let open = self.lowest_unratified_slot();
        let mut mark = IncompleteMarkStatus {
            time_ms,
            check_signers: 0,
            blocking_slot: None,
        };
        if let Some(checks) = self.checks.get(&time_ms) {
            for sender in self.view(open).trusted_list() {
                let Some(pairs) = checks.get(&sender) else {
                    continue;
                };
                mark.check_signers += 1;
                let first = pairs.partition_point(|&(k, _)| k < open);
                if let Some(&(k, _)) = pairs.get(first) {
                    mark.blocking_slot = Some(mark.blocking_slot.map_or(k, |old| old.min(k)));
                }
            }
        }
        Some(mark)
    }

    fn first_incomplete_through(&self, z: u64) -> Option<u64> {
        let covered = self.state.final_block_z.filter(|&t| self.final_matches(t));
        let unmatched = self
            .state
            .final_block_z
            .filter(|&t| t <= z && covered.is_none());
        let mut next = self.first_after(covered);
        while let Some(t) = next.filter(|&t| t <= unmatched.unwrap_or(z)) {
            if !self.is_complete_at_t(t) {
                return Some(t);
            }
            next = t.checked_add(CHECK_INTERVAL_MS);
        }
        // A quorum of CHECKs cannot excuse an omitted ratification.
        unmatched
    }

    pub(super) fn final_matches(&self, z: u64) -> bool {
        self.state.listed_matched == self.state.listed_amendments.len()
            && self
                .state
                .unlisted_ratified_times
                .first_key_value()
                .is_none_or(|(&min_t, _)| min_t > z)
    }

    #[cfg(test)]
    pub(super) fn final_matches_naive(&self, z: u64) -> bool {
        self.state
            .listed_amendments
            .iter()
            .all(|(k, v)| self.ratified().get(k) == Some(v))
            && self
                .ratified()
                .iter()
                .all(|(k, v)| v.time > z || self.state.listed_amendments.get(k) == Some(v))
    }

    /// Advance the local time supplied by the caller without emitting CHECKs.
    pub fn advance_time(&mut self, now_ms: u64) {
        let previous = self.now_ms;
        self.now_ms = previous.max(now_ms);
        if previous / CHECK_INTERVAL_MS == self.now_ms / CHECK_INTERVAL_MS
            || self.speculation.charged_checks.is_empty()
        {
            return;
        }
        // Time can only release CHECKs. Support changes are handled in stage.
        let mut still_charged = Vec::new();
        let charged_checks = std::mem::take(&mut self.speculation.charged_checks);
        let mut votes = self.speculation.votes.remove(&0).unwrap_or_default();
        for pos in charged_checks {
            let (index, charged) = &mut votes[pos];
            if *charged {
                let frame = &self.frames[*index];
                let (_, sender, class) = self.classify_stored(frame);
                if class == Some(false) {
                    *self.speculation.used.get_mut(&sender).unwrap() -= frame.len() - 4;
                    *charged = false;
                } else {
                    still_charged.push(pos);
                }
            }
        }
        if !votes.is_empty() {
            self.speculation.votes.insert(0, votes);
        }
        self.speculation.charged_checks = still_charged;
    }

    pub fn tick(&mut self, now: u64) -> Result<Vec<Outbound>, Error> {
        let (mut out, _) = self.tick_batch(now, usize::MAX)?;
        self.request_missing_ratified_texts(&mut out)?;
        Ok(out)
    }

    /// Emit a prefix of the skipped CHECKs. The caller schedules text retries
    /// independently so a no-op tick need not sign or persist anything.
    pub fn tick_batch(
        &mut self,
        now: u64,
        max_checks: usize,
    ) -> Result<(Vec<Outbound>, bool), Error> {
        self.advance_time(now);
        // COB-14 / COB-19 (3): skip times already on disk or covered by a final block.
        let floor = self.last_own_check_time().max(self.state.final_block_z);
        let mut next = self.first_after(floor);
        if next.is_none_or(|t| t > now) {
            return Ok((Vec::new(), false));
        }
        let out = self.stage(|engine| {
            let mut out = Vec::new();
            for _ in 0..max_checks {
                let Some(time) = next.filter(|&t| t <= now) else {
                    break;
                };
                // COB-14 (1) / COB-20 (4): include pairs only for slots still open in P,
                // from the lowest unratified slot through MAX_FUTURE_SLOTS (8) above it.
                let open = engine.lowest_unratified_slot();
                let window_end = open.saturating_add(MAX_FUTURE_SLOTS);
                let pairs: Vec<_> = engine
                    .state
                    .pending
                    .iter()
                    .copied()
                    .filter(|&(k, _)| k >= open && k <= window_end)
                    .collect();
                let send = engine.outgoing(
                    None,
                    0,
                    MessageBody::Check {
                        time,
                        pairs: pairs.clone(),
                    },
                )?;
                let chain = engine.state.views[0].chain.encode();
                let digest = super::sync::check_frame_digest(&chain, &send.frame)
                    .ok_or(Error::InconsistentLog)?;
                let frame_index = engine.frames.len();
                engine.frames.push(send.frame.clone());
                out.push(send);
                engine.record_check(engine.owner(), time, &pairs, frame_index, digest, false)?;
                engine.evaluate_check(time, &pairs, &mut out)?;
                next = time.checked_add(CHECK_INTERVAL_MS);
            }
            Ok(out)
        })?;
        Ok((out, next.is_some_and(|t| t <= now)))
    }

    fn record_check(
        &mut self,
        sender: ValidatorId,
        time: u64,
        pairs: &[Pair],
        frame_index: usize,
        digest: Digest,
        restoring: bool,
    ) -> Result<bool, Error> {
        let created_time = !self.checks.contains_key(&time);
        let checks = self.checks.entry(time).or_default();
        if let Some(old) = checks.get(&sender) {
            if restoring && old.as_ref() != pairs {
                return Err(Error::InconsistentLog);
            }
            return Ok(false);
        }
        checks.insert(sender, pairs.into());
        self.check_frames
            .insert((time, sender), (frame_index, digest));
        self.push_undo(StageOp::CheckInsert {
            time,
            sender,
            created_time,
        });
        self.state.used_through = self.state.used_through.max(self.lowest_unratified_slot());
        if sender == self.owner() {
            self.state.last_check_t = Some(time.max(self.state.last_check_t.unwrap_or(0)));
            // Only our own CHECK names slots we already accepted under their views;
            // a peer's bogus pair must never block future COB-4 (3) view changes.
            if let Some(&(k, _)) = pairs.last() {
                self.state.used_through = self.state.used_through.max(k);
            }
        }
        Ok(true)
    }

    fn evaluate_check(
        &mut self,
        time: u64,
        pairs: &[Pair],
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        for &(k, amendment_digest) in pairs {
            // COB-20 (4): admit valid CHECKs from faster peers, but never
            // evaluate or create slot state beyond our open + MAX_FUTURE_SLOTS window.
            if self.too_far_ahead(k) {
                continue;
            }
            self.evaluate_stamp(
                k,
                Value {
                    amendment_digest,
                    time,
                },
                out,
            )?;
        }
        Ok(())
    }

    /// Re-evaluate previously stored CHECK pairs that entered the active
    /// `open + MAX_FUTURE_SLOTS` window when `open` advanced, keeping live
    /// execution identical to `recover`.
    fn evaluate_window_checks(
        &mut self,
        evaluated_open: &mut u64,
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        let owner = self.owner();
        while self.lowest_unratified_slot() > *evaluated_open {
            let target_open = self.lowest_unratified_slot();
            let start_slot = evaluated_open
                .saturating_add(MAX_FUTURE_SLOTS)
                .saturating_add(1);
            let end_slot = target_open.saturating_add(MAX_FUTURE_SLOTS);
            *evaluated_open = target_open;
            if start_slot > end_slot {
                continue;
            }
            let mut stamps = BTreeSet::new();
            let mut mentions = BTreeSet::new();
            for (&time, checks) in &self.checks {
                for (&sender, pairs) in checks {
                    let from = pairs.partition_point(|&(slot, _)| slot < start_slot);
                    for &(slot, amendment_digest) in &pairs[from..] {
                        if slot > end_slot {
                            break;
                        }
                        stamps.insert((
                            slot,
                            Value {
                                amendment_digest,
                                time,
                            },
                        ));
                        if sender != owner {
                            mentions.insert(((slot, amendment_digest), sender));
                        }
                    }
                }
            }
            for (pair, sender) in mentions {
                self.mention(pair, sender);
            }
            for (slot, v) in stamps {
                self.evaluate_stamp(slot, v, out)?;
            }
            #[cfg(test)]
            if self.fail_in_window_checks {
                self.fail_in_window_checks = false;
                return Err(Error::InvalidSignature);
            }
        }
        Ok(())
    }

    fn active(&self, k: u64) -> bool {
        !self.state.pruned_slots.contains_key(&k)
            && !self.state.ratified.get(&k).is_some_and(|v| {
                self.state.listed_amendments.get(&k) == Some(v)
                    && self
                        .state
                        .slots
                        .get(&k)
                        .and_then(|s| s.accepts.get(v))
                        .is_some_and(|ids| ids.contains(&self.owner()))
            })
    }

    fn named(&self, k: u64, v: Value) -> bool {
        self.checks.get(&v.time).is_some_and(|checks| {
            let senders = checks
                .iter()
                .filter_map(|(&sender, pairs)| {
                    pairs
                        .binary_search(&(k, v.amendment_digest))
                        .is_ok()
                        .then_some(sender)
                })
                .collect();
            self.view(k).has_strong_support(&senders)
        })
    }

    // COB-14 (2–4). Only this triple can gain support. An ACCEPT may be
    // due even if we never accepted a broadcast, or our own time is behind.
    fn evaluate_stamp(&mut self, k: u64, v: Value, out: &mut Vec<Outbound>) -> Result<(), Error> {
        if !self.active(k) {
            return Ok(());
        }
        let owner = self.owner();
        let view = self.view(k).clone();
        let votes = self.state.slots.get(&k).and_then(|s| s.accepts.get(&v));
        if !votes.is_some_and(|s| s.contains(&owner))
            && (votes.is_some_and(|s| view.has_weak_support(s)) || self.named(k, v))
        {
            let send = self.outgoing(
                None,
                k,
                MessageBody::Accept {
                    amendment_digest: v.amendment_digest,
                    time: v.time,
                },
            )?;
            if self.slot(k).accepts.entry(v).or_default().insert(owner) {
                self.push_undo(StageOp::SlotAcceptInsert {
                    slot: k,
                    value: v,
                    sender: owner,
                });
            }
            self.state.used_through = self.state.used_through.max(k);
            self.frames.push(send.frame.clone());
            out.push(send);
        }
        if !self.is_valid(k, v)
            && self
                .state
                .slots
                .get(&k)
                .and_then(|s| s.accepts.get(&v))
                .is_some_and(|ids| view.has_strong_support(ids))
        {
            if self.slot(k).valid.insert(v) {
                self.push_undo(StageOp::SlotValidInsert { slot: k, value: v });
            }
            if self.slot(k).supported.insert(v.amendment_digest) {
                self.push_undo(StageOp::SlotSupportedInsert {
                    slot: k,
                    digest: v.amendment_digest,
                });
            }
            if !self.slot(k).has_valid_value {
                self.slot(k).has_valid_value = true;
                self.push_undo(StageOp::SlotHasValidValue {
                    slot: k,
                    prev: false,
                });
            }
            self.remove_pending_for_slot(k);
            let (sends, v_undo) = self.slot(k).value.add_valid_value_undo(k, v)?;
            if let Some(v_undo) = v_undo {
                self.push_undo(StageOp::Value(k, v_undo));
            }
            self.collect(k, &sends);
            out.extend(sends);
            self.advance_prefix(out)?;
        }
        Ok(())
    }

    pub fn trusts_in_any_view(&self, id: ValidatorId) -> bool {
        self.state.views.iter().any(|v| v.trusts(id))
    }

    fn too_far_ahead(&self, k: u64) -> bool {
        k > self
            .lowest_unratified_slot()
            .saturating_add(MAX_FUTURE_SLOTS)
    }

    fn beyond_window(&self, msg: &Message) -> bool {
        (self.too_far_ahead(msg.slot) && !self.is_proof(msg))
            || matches!(msg.body, MessageBody::Check { time, .. }
                if time > self.now_ms.saturating_add(MAX_FUTURE_CHECK_MS))
    }

    fn current_round(&self, k: u64) -> u32 {
        self.value_run(k).map_or(0, ValueRun::current_round)
    }

    fn speculative_values(
        &self,
        k: u64,
        round: u32,
        mut values: impl Iterator<Item = Value>,
    ) -> bool {
        if k != self.lowest_unratified_slot() || round > self.current_round(k) {
            return true;
        }
        let Some(slot) = self.state.slots.get(&k) else {
            return values.next().is_some();
        };
        let joined = slot.value.run(k).and_then(|run| run.values(round));
        values.any(|v| !slot.valid.contains(&v) && !joined.is_some_and(|set| set.contains(&v)))
    }

    fn supported_pair(&self, (k, d): Pair) -> bool {
        self.state
            .ratified
            .get(&k)
            .is_some_and(|v| v.amendment_digest == d)
            || (k == self.lowest_unratified_slot()
                && self
                    .state
                    .slots
                    .get(&k)
                    .is_some_and(|s| s.supported.contains(&d)))
    }

    // Only our records and the exact COB-19 proof of a ratified slot
    // permanently leave the budget. Everything else can change class.
    fn speculative(&self, msg: &Message) -> Option<bool> {
        use MessageBody::*;
        if msg.sender == self.owner() || self.is_proof(msg) {
            return None;
        }
        let k = msg.slot;
        let open = self.lowest_unratified_slot();
        let slot = self.state.slots.get(&k);
        let run = self.value_run(k);
        let current = self.current_round(k);
        let question = |r| run.filter(|_| r <= current).and_then(|run| run.question(r));
        let supported = match &msg.body {
            // COB-20 reserves the entire CHECK window, including pairs
            // the receiver has not yet learned about.
            Check { time, .. } => *time <= self.now_ms.saturating_add(MAX_FUTURE_CHECK_MS),
            Amendment(a) => a.digest().is_ok_and(|d| {
                self.supported_pair((a.slot, d))
                    || (a.slot == open
                        && self
                            .state
                            .mentioners
                            .get(&(a.slot, d))
                            .is_some_and(|ids| self.view(a.slot).has_weak_support(ids)))
            }),
            _ if k != open => false,
            Init(_) | Echo { .. } => Ballot::from_message(msg)
                .is_ok_and(|(b, _)| slot.is_some_and(|s| s.broadcast.has_echo_support(b))),
            Ready { .. } => Ballot::from_message(msg)
                .is_ok_and(|(b, _)| slot.is_some_and(|s| s.broadcast.has_ready_support(b))),
            Accept {
                amendment_digest,
                time,
            } => {
                let v = Value {
                    amendment_digest: *amendment_digest,
                    time: *time,
                };
                run.and_then(ValueRun::result)
                    .is_some_and(|(winner, _)| v == winner)
                    || slot
                        .and_then(|s| s.accepts.get(&v))
                        .is_some_and(|ids| self.view(k).has_weak_support(ids))
            }
            ValueInit { round, value } => {
                *round <= current.saturating_add(1)
                    && (self.is_valid(k, *value)
                        || run.is_some_and(|r| {
                            r.has_init_support(*round, *value)
                                || r.values(*round).is_some_and(|vs| vs.contains(value))
                        }))
            }
            ValueElect { round, value } => {
                !self.speculative_values(k, *round, std::iter::once(*value))
            }
            ValueCont { round, values } => {
                !self.speculative_values(k, *round, values.iter().copied())
            }
            ValueFinish { round, value } => {
                *round <= current
                    && run.is_some_and(|r| {
                        r.result().is_some_and(|(winner, _)| winner == *value)
                            || r.values(*round).is_some_and(|vs| vs.contains(value))
                            || r.has_finish_support(*round, *value)
                    })
            }
            BinaryInit {
                cob10_round,
                round,
                bit,
            } => question(*cob10_round).is_some_and(|q| {
                q.current_round()
                    .is_some_and(|r| *round <= r.saturating_add(1))
                    && (*round == 0
                        || q.values(*round - 1).is_some_and(|vs| vs.contains(*bit))
                        || q.has_init_support(*round, *bit))
            }),
            BinaryAux {
                cob10_round,
                round,
                bit,
            } => question(*cob10_round)
                .and_then(|q| q.values(*round))
                .is_some_and(|vs| vs.contains(*bit)),
            BinaryConf {
                cob10_round,
                round,
                set,
            } => question(*cob10_round)
                .and_then(|q| q.values(*round))
                .is_some_and(|vs| set.is_subset_of(vs)),
            BinaryFinish {
                cob10_round,
                round,
                bit,
            } => question(*cob10_round).is_some_and(|q| {
                q.output() == Some(*bit) || q.values(*round).is_some_and(|vs| vs.contains(*bit))
            }),
            Share { .. } | Coin { .. } => self.coin_support(msg).unwrap_or(false),
            _ => false,
        };
        Some(!supported)
    }

    pub fn speculative_bytes(&self, sender: ValidatorId) -> usize {
        self.speculation.used.get(&sender).copied().unwrap_or(0)
    }

    fn over_limit(&self, sender: ValidatorId, frame: &[u8]) -> bool {
        self.speculative_bytes(sender)
            .saturating_add(frame.len().saturating_sub(4))
            > MAX_SPECULATIVE_BYTES_PER_SIGNER
    }

    // Gossip preflight and direct/portion delivery must agree. No eviction
    // until a verified, distinct frame actually enters the staged log.
    fn exceeds_budget(&self, slot: u64, sender: ValidatorId, frame: &[u8]) -> bool {
        if !self.over_limit(sender, frame) {
            return false;
        }
        slot != self.lowest_unratified_slot()
            || self.speculation.reclaimable.get(&sender).is_none_or(|old| {
                self.speculative_bytes(sender) - old.bytes + frame.len() - 4
                    > MAX_SPECULATIVE_BYTES_PER_SIGNER
            })
    }

    fn parse_stored(&self, frame: &[u8]) -> Message {
        self.record_parsed_frame();
        ParsedFrame::parse_run(frame, &|bytes| {
            self.prepared_coin_key(bytes) || (self.check)(bytes)
        })
        .expect("authenticated log frame")
        .message
    }

    // The log owns the bytes. Keep just an offset and its last classification,
    // never another copy of the values in a CONT.
    fn classify_stored(&self, frame: &[u8]) -> (u64, ValidatorId, Option<bool>) {
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            return (
                cont.slot,
                cont.sender,
                (cont.sender != self.owner())
                    .then(|| self.speculative_values(cont.slot, cont.round, cont.values())),
            );
        }
        let msg = self.parse_stored(frame);
        let k = match &msg.body {
            MessageBody::Amendment(a) => a.slot,
            _ => msg.slot,
        };
        (k, msg.sender, self.speculative(&msg))
    }

    fn track_frame(&mut self, index: usize) -> bool {
        let frame = &self.frames[index];
        if let (slot, sender, Some(charged)) = self.classify_stored(frame) {
            if charged && self.over_limit(sender, frame) {
                return false;
            }
            self.speculation.index(
                self.lowest_unratified_slot(),
                (slot, sender, charged),
                index,
                frame.len() - 4,
            );
            if charged {
                *self.speculation.used.entry(sender).or_default() += self.frames[index].len() - 4;
            }
        }
        true
    }

    fn coin_tag_of_frame(&self, frame: &[u8]) -> Option<Digest> {
        let chain = self.state.views[0].chain.encode();
        let header = frame.get(4..)?.strip_prefix(chain.as_slice())?;
        let code = *header.get(40)?;
        if !matches!(code, 15 | 16) {
            return None;
        }
        match self.parse_stored(frame).body {
            MessageBody::Share { tag, .. } | MessageBody::Coin { tag, .. } => Some(tag),
            _ => None,
        }
    }

    fn coin_step_tags_for_rounds(
        &self,
        k: u64,
        rounds: impl IntoIterator<Item = u32>,
    ) -> Vec<Digest> {
        let Some(run) = self.value_run(k) else {
            return Vec::new();
        };
        let chain = &self.state.views[0].chain;
        let mut tags = Vec::new();
        for r in rounds {
            if run.is_awaiting_value_coin(r) || run.decision(r).is_some() {
                tags.push(Digest::coin_tag(chain, k, r, None));
            }
            if let Some(q) = run.question(r) {
                for b in q
                    .awaiting_coin()
                    .into_iter()
                    .chain(q.decisions().iter().map(|d| d.round))
                {
                    tags.push(Digest::coin_tag(chain, k, r, Some(b)));
                }
            }
        }
        tags
    }

    fn coin_step_tags(&self, k: u64) -> Vec<Digest> {
        let Some(run) = self.value_run(k) else {
            return Vec::new();
        };
        self.coin_step_tags_for_rounds(k, run.coin_rounds().collect::<Vec<_>>())
    }

    fn wait_key_for_frame(&self, frame: &[u8]) -> Option<WaitKey> {
        let open = self.lowest_unratified_slot();
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            if cont.slot != open {
                return None;
            }
            if cont.round > self.current_round(open) {
                return Some(WaitKey::ValueRound(cont.round));
            }
            let slot = self.state.slots.get(&open);
            let joined = slot
                .and_then(|s| s.value.run(open))
                .and_then(|run| run.values(cont.round));
            return cont
                .values()
                .find(|v| {
                    !slot.is_some_and(|s| s.valid.contains(v))
                        && !joined.is_some_and(|set| set.contains(v))
                })
                .map(WaitKey::Value);
        }
        let msg = self.parse_stored(frame);
        let slot = match &msg.body {
            MessageBody::Amendment(a) => a.slot,
            _ => msg.slot,
        };
        if slot != open {
            return None;
        }
        use MessageBody::*;
        match &msg.body {
            Amendment(a) => a.digest().ok().map(WaitKey::Digest),
            Init(_) | Echo { .. } | Ready { .. } => Ballot::from_message(&msg)
                .ok()
                .map(|(b, _)| WaitKey::Ballot(b)),
            Accept {
                amendment_digest,
                time,
            } => Some(WaitKey::Accept(Value {
                amendment_digest: *amendment_digest,
                time: *time,
            })),
            ValueInit { round, value } => {
                if *round > self.current_round(open).saturating_add(1) {
                    Some(WaitKey::ValueRound(round.saturating_sub(1)))
                } else {
                    Some(WaitKey::Value(*value))
                }
            }
            ValueElect { round, value } | ValueFinish { round, value } => {
                if *round > self.current_round(open) {
                    Some(WaitKey::ValueRound(*round))
                } else {
                    Some(WaitKey::Value(*value))
                }
            }
            BinaryInit {
                cob10_round, round, ..
            } => {
                if *cob10_round > self.current_round(open) {
                    Some(WaitKey::ValueRound(*cob10_round))
                } else {
                    let q_cur = self
                        .value_run(open)
                        .and_then(|r| r.question(*cob10_round))
                        .and_then(BinaryRun::current_round);
                    if q_cur.is_none_or(|c| *round > c.saturating_add(1)) {
                        Some(WaitKey::BinaryRound(*cob10_round, round.saturating_sub(1)))
                    } else {
                        Some(WaitKey::BinaryQuestion(*cob10_round))
                    }
                }
            }
            BinaryAux {
                cob10_round, round, ..
            }
            | BinaryConf {
                cob10_round, round, ..
            } => {
                if *cob10_round > self.current_round(open) {
                    Some(WaitKey::ValueRound(*cob10_round))
                } else {
                    let q_cur = self
                        .value_run(open)
                        .and_then(|r| r.question(*cob10_round))
                        .and_then(BinaryRun::current_round);
                    if q_cur.is_none_or(|c| *round > c) {
                        Some(WaitKey::BinaryRound(*cob10_round, *round))
                    } else {
                        Some(WaitKey::BinaryQuestion(*cob10_round))
                    }
                }
            }
            BinaryFinish { cob10_round, .. } => {
                if *cob10_round > self.current_round(open) {
                    Some(WaitKey::ValueRound(*cob10_round))
                } else {
                    Some(WaitKey::BinaryQuestion(*cob10_round))
                }
            }
            Share { tag, .. } | Coin { tag, .. } => Some(WaitKey::CoinTag(*tag)),
            _ => None,
        }
    }

    fn rebuild_waiting_for_open(&mut self) {
        self.speculation.waiting.clear();
        self.speculation.exempt_coins.clear();
        let open = self.lowest_unratified_slot();
        let Some(votes) = self.speculation.votes.get(&open) else {
            return;
        };
        let mut entries = Vec::new();
        let mut exempt_coins = Vec::new();
        for (pos, &(index, charged)) in votes.iter().enumerate() {
            if charged {
                if let Some(key) = self.wait_key_for_frame(&self.frames[index]) {
                    entries.push((key, pos));
                }
            } else if let Some(tag) = self.coin_tag_of_frame(&self.frames[index]) {
                exempt_coins.push((tag, pos));
            }
        }
        for (key, pos) in entries {
            self.speculation.register_wait(key, pos);
        }
        for (tag, pos) in exempt_coins {
            self.speculation.register_exempt_coin(tag, pos);
        }
    }

    fn collect_wakes(
        &self,
        open: u64,
        before_applied: u64,
        undo: &StageUndo,
    ) -> (BTreeSet<WaitKey>, BTreeSet<Digest>) {
        let mut wakes = BTreeSet::new();
        let mut cancelled_coins = BTreeSet::new();
        let has_waiting = !self.speculation.waiting.is_empty();
        let has_exempt_coins = !self.speculation.exempt_coins.is_empty();
        if !has_waiting && !has_exempt_coins {
            return (wakes, cancelled_coins);
        }
        let applied_changed = before_applied != self.slot_state().applied_through;
        let check_coin_waiters = self.speculation.has_coin_waiters();
        let mut touched_value_rounds = BTreeSet::new();
        for op in &undo.ops {
            match op {
                StageOp::MentionerInsert { pair: (k, d), .. }
                    if has_waiting
                        && *k == open
                        && self
                            .state
                            .mentioners
                            .get(&(*k, *d))
                            .is_some_and(|ids| self.view(open).has_weak_support(ids)) =>
                {
                    wakes.insert(WaitKey::Digest(*d));
                }
                StageOp::SlotSupportedInsert { slot, digest } if has_waiting && *slot == open => {
                    wakes.insert(WaitKey::Digest(*digest));
                }
                StageOp::SlotAcceptInsert { slot, value, .. }
                    if has_waiting
                        && *slot == open
                        && self
                            .state
                            .slots
                            .get(&open)
                            .and_then(|s| s.accepts.get(value))
                            .is_some_and(|ids| self.view(open).has_weak_support(ids)) =>
                {
                    wakes.insert(WaitKey::Accept(*value));
                }
                StageOp::SlotValidInsert { slot, value } if has_waiting && *slot == open => {
                    wakes.insert(WaitKey::Value(*value));
                }
                StageOp::Broadcast(slot, b_undo) if has_waiting && *slot == open => {
                    for bop in &b_undo.ops {
                        if let BroadcastUndoOp::RunPrev { ballot, .. } = bop {
                            wakes.insert(WaitKey::Ballot(*ballot));
                        }
                    }
                }
                StageOp::Value(slot, v_undo) if *slot == open => {
                    let Some(run) = self.value_run(open) else {
                        continue;
                    };
                    if has_waiting {
                        if run.current_round() > v_undo.run_undo.prev_current {
                            let lo = WaitKey::ValueRound(v_undo.run_undo.prev_current + 1);
                            let hi = WaitKey::ValueRound(run.current_round());
                            for (key, _) in self.speculation.waiting.range(lo..=hi) {
                                wakes.insert(key.clone());
                            }
                        }
                        if run.result() != v_undo.run_undo.prev_result {
                            if let Some((winner, _)) = run.result() {
                                wakes.insert(WaitKey::Accept(winner));
                                wakes.insert(WaitKey::Value(winner));
                            }
                        }
                    }
                    for vop in &v_undo.run_undo.ops {
                        match vop {
                            ValueRunUndoOp::ValueInsert(r, v) => {
                                if check_coin_waiters {
                                    touched_value_rounds.insert(*r);
                                }
                                if has_waiting {
                                    wakes.insert(WaitKey::Value(*v));
                                }
                            }
                            ValueRunUndoOp::InitInsert { round, value, .. }
                                if has_waiting && run.has_init_support(*round, *value) =>
                            {
                                wakes.insert(WaitKey::Value(*value));
                            }
                            ValueRunUndoOp::FinishInsert { round, value, .. }
                                if has_waiting && run.has_finish_support(*round, *value) =>
                            {
                                wakes.insert(WaitKey::Value(*value));
                            }
                            ValueRunUndoOp::ContInsert { round, .. }
                            | ValueRunUndoOp::LastContPrev(round, _)
                            | ValueRunUndoOp::DecisionPrev(round, _)
                                if check_coin_waiters =>
                            {
                                touched_value_rounds.insert(*round);
                            }
                            ValueRunUndoOp::QuestionUndo(q, bin_undo) => {
                                if check_coin_waiters {
                                    touched_value_rounds.insert(*q);
                                }
                                let output = run.question(*q).and_then(BinaryRun::output);
                                if has_exempt_coins
                                    && bin_undo.prev_output().is_none()
                                    && output.is_some()
                                {
                                    if let Some(r) = bin_undo.prev_current() {
                                        let decided = run
                                            .question(*q)
                                            .is_some_and(|bq| bq.decisions().len() > r as usize);
                                        if !decided {
                                            cancelled_coins.insert(Digest::coin_tag(
                                                &self.state.views[0].chain,
                                                open,
                                                *q,
                                                Some(r),
                                            ));
                                        }
                                    }
                                }
                                if has_waiting {
                                    wakes.insert(WaitKey::BinaryQuestion(*q));
                                    let cur = run.question(*q).and_then(BinaryRun::current_round);
                                    if cur != bin_undo.prev_current() {
                                        if let Some(new_c) = cur {
                                            let start = bin_undo
                                                .prev_current()
                                                .map_or(0, |old| old.saturating_add(1));
                                            if start <= new_c {
                                                let lo = WaitKey::BinaryRound(*q, start);
                                                let hi = WaitKey::BinaryRound(*q, new_c);
                                                for (key, _) in
                                                    self.speculation.waiting.range(lo..=hi)
                                                {
                                                    wakes.insert(key.clone());
                                                }
                                            }
                                        }
                                    }
                                    if output == Some(true) && bin_undo.prev_output() != Some(true)
                                    {
                                        for v in run.finish_values(*q) {
                                            wakes.insert(WaitKey::Value(v));
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if check_coin_waiters && self.can_take_coin(open) {
            let tags = if applied_changed {
                self.coin_step_tags(open)
            } else if !touched_value_rounds.is_empty() {
                self.coin_step_tags_for_rounds(open, touched_value_rounds)
            } else {
                Vec::new()
            };
            for tag in tags {
                wakes.insert(WaitKey::CoinTag(tag));
            }
        }
        (wakes, cancelled_coins)
    }

    // A delivery precedes its resulting local sends. Classify that first
    // frame in the resulting state, together with only the older votes whose
    // watched wait condition changed. Release bytes before adding.
    fn update_speculation(
        &mut self,
        open: u64,
        before_applied: u64,
        before_frames_len: usize,
        undo: &StageUndo,
        mutated: &mut bool,
    ) -> Option<StoredState> {
        let new_open = self.lowest_unratified_slot();
        let first = self
            .frames
            .get(before_frames_len)
            .map(|f| self.classify_stored(f));
        let advanced = open != new_open;
        let mut changes = Vec::new();
        let mut retired = Vec::new();
        let mut additions = Vec::new();
        let mut totals = BTreeMap::new();
        let mut woken_keys = Vec::new();
        let mut reregister = Vec::new();
        let mut new_exempt_coins = Vec::new();
        let mut cancelled_coin_tags = Vec::new();

        if advanced {
            for (&k, votes) in self.speculation.votes.range(open..=new_open) {
                for (pos, &(index, charged)) in votes.iter().enumerate() {
                    let frame = &self.frames[index];
                    let (_, sender, class) = self.classify_stored(frame);
                    let now_charged = class == Some(true);
                    if k < new_open && now_charged {
                        retired.push((sender, index));
                    }
                    if charged == now_charged {
                        continue;
                    }
                    changes.push((k, pos, now_charged));
                    if now_charged {
                        additions.push((sender, index));
                    } else {
                        *totals
                            .entry(sender)
                            .or_insert_with(|| self.speculative_bytes(sender)) -= frame.len() - 4;
                    }
                }
            }
        } else {
            let (wakes, cancelled_coins) = self.collect_wakes(open, before_applied, undo);
            if !wakes.is_empty() || !cancelled_coins.is_empty() {
                if let Some(votes) = self.speculation.votes.get(&open) {
                    let mut positions = BTreeSet::new();
                    for key in wakes {
                        if let Some(list) = self.speculation.waiting.get(&key) {
                            positions.extend(list.iter().copied());
                            woken_keys.push(key);
                        }
                    }
                    for pos in positions {
                        let (index, charged) = votes[pos];
                        if !charged {
                            continue;
                        }
                        let frame = &self.frames[index];
                        let (_, sender, class) = self.classify_stored(frame);
                        if class == Some(true) {
                            if let Some(new_key) = self.wait_key_for_frame(frame) {
                                reregister.push((new_key, pos));
                            }
                        } else {
                            changes.push((open, pos, false));
                            *totals
                                .entry(sender)
                                .or_insert_with(|| self.speculative_bytes(sender)) -=
                                frame.len() - 4;
                            if let Some(tag) = self.coin_tag_of_frame(frame) {
                                new_exempt_coins.push((tag, pos));
                            }
                        }
                    }
                    let mut cancelled_positions = BTreeSet::new();
                    for tag in cancelled_coins {
                        if let Some(list) = self.speculation.exempt_coins.get(&tag) {
                            cancelled_positions.extend(list.iter().copied());
                            cancelled_coin_tags.push(tag);
                        }
                    }
                    for pos in cancelled_positions {
                        let (index, charged) = votes[pos];
                        if charged {
                            continue;
                        }
                        let frame = &self.frames[index];
                        let (_, sender, class) = self.classify_stored(frame);
                        if class == Some(true) {
                            changes.push((open, pos, true));
                            additions.push((sender, index));
                            if let Some(new_key) = self.wait_key_for_frame(frame) {
                                reregister.push((new_key, pos));
                            }
                        }
                    }
                }
            }
        }

        let mut excess = BTreeSet::new();
        if let Some((k, sender, Some(true))) = first {
            let total = totals
                .entry(sender)
                .or_insert_with(|| self.speculative_bytes(sender));
            *total += self.frames[before_frames_len].len() - 4;
            if k == open && *total > MAX_SPECULATIVE_BYTES_PER_SIGNER {
                if let Some(old) = self.speculation.reclaimable.get(&sender) {
                    excess.extend(&old.indices);
                    *total -= old.bytes;
                }
            }
        }
        for (sender, index) in additions {
            let bytes = self.frames[index].len() - 4;
            let total = totals
                .entry(sender)
                .or_insert_with(|| self.speculative_bytes(sender));
            if total.saturating_add(bytes) <= MAX_SPECULATIVE_BYTES_PER_SIGNER {
                *total += bytes;
            } else {
                excess.insert(index);
            }
        }
        // A removal also invalidates envelopes buffered for later slots.
        let removed = undo.projection.coin_keys.len() != self.slot_state().coin_keys.len()
            && undo
                .projection
                .coin_keys
                .difference(&self.slot_state().coin_keys)
                .any(|(_, key)| self.state.coin_mail.values().any(|m| m.contains_key(key)));
        if removed
            || !excess.is_empty()
            || totals
                .values()
                .any(|&n| n > MAX_SPECULATIVE_BYTES_PER_SIGNER)
        {
            return Some(self.filtered_snapshot(excess));
        }
        *mutated = true;
        self.speculation.used.extend(totals);
        for (k, pos, charge) in changes {
            self.speculation.votes.get_mut(&k).unwrap()[pos].1 = charge;
        }
        if advanced {
            self.speculation
                .votes
                .retain(|&k, _| k == 0 || k >= new_open);
            for (sender, index) in retired {
                self.speculation
                    .retire(sender, index, self.frames[index].len() - 4);
            }
            self.rebuild_waiting_for_open();
        } else {
            for key in woken_keys {
                self.speculation.waiting.remove(&key);
            }
            for tag in cancelled_coin_tags {
                self.speculation.exempt_coins.remove(&tag);
            }
            for (key, pos) in reregister {
                self.speculation.register_wait(key, pos);
            }
            for (tag, pos) in new_exempt_coins {
                self.speculation.register_exempt_coin(tag, pos);
            }
        }
        if let Some((k, sender, Some(charge))) = first {
            let pos = self.speculation.index(
                new_open,
                (k, sender, charge),
                before_frames_len,
                self.frames[before_frames_len].len() - 4,
            );
            if k == new_open {
                if charge {
                    if let (Some(pos), Some(key)) = (
                        pos,
                        self.wait_key_for_frame(&self.frames[before_frames_len]),
                    ) {
                        self.speculation.register_wait(key, pos);
                    }
                } else if let (Some(pos), Some(tag)) =
                    (pos, self.coin_tag_of_frame(&self.frames[before_frames_len]))
                {
                    self.speculation.register_exempt_coin(tag, pos);
                }
            }
        }
        None
    }

    fn filtered_snapshot(&self, excess: BTreeSet<usize>) -> StoredState {
        let frames = self
            .frames
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (!excess.contains(&i)).then_some(f))
            .cloned()
            .collect();
        let mut snapshot = self.snapshot(frames);
        // An evicted INIT can be our only copy of the winning text.
        for index in excess {
            let frame = &self.frames[index];
            if ContRef::read(frame, &self.state.views[0].chain).is_some() {
                continue;
            }
            let msg = self.parse_stored(frame);
            debug_assert!(!self.is_proof(&msg));
            if let MessageBody::Init(a) = msg.body {
                if let Some(v) = self.ratified().get(&a.slot) {
                    if self.amendment(v.amendment_digest) == Some(&a) {
                        snapshot.retained_texts.insert(v.amendment_digest, a);
                    }
                }
            }
        }
        snapshot
    }

    /// Only authenticated non-coin member gossip qualifies for a free discard.
    /// A claimed sender (including a borrowed CONT header) proves nothing.
    pub fn drops_future_gossip(&self, peer: ValidatorId, frame: &[u8]) -> bool {
        self.discarded_gossip(peer, frame).is_some()
    }

    /// Return the verified message on a free discard so the transport can
    /// observe a peer's CHECK time without admitting it to the log.
    pub fn discarded_gossip(&self, peer: ValidatorId, frame: &[u8]) -> Option<Message> {
        if !self.trusts_in_any_view(peer) {
            return None;
        }
        // In-window CHECKs are always admitted under COB-20 (4) and never
        // discarded here; avoid allocating and parsing up to 65,535 pairs on
        // every live duplicate before CobaltV2Node checks `self.stored`.
        let chain = self.state.views[0].chain.encode();
        if let Some(header) = frame
            .get(4..)
            .and_then(|b| b.strip_prefix(chain.as_slice()))
        {
            if header.len() >= 49 && header[32..40] == [0; 8] && header[40] == 4 {
                let time = u64::from_be_bytes(header[41..49].try_into().unwrap());
                if time <= self.now_ms.saturating_add(MAX_FUTURE_CHECK_MS) {
                    return None;
                }
            }
        }
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            if !self.too_far_ahead(cont.slot) && !self.exceeds_budget(cont.slot, cont.sender, frame)
            {
                return None;
            }
        }
        self.record_parsed_frame();
        let parsed = ParsedFrame::parse(frame, &|bytes| {
            self.prepared_coin_key(bytes) || (self.check)(bytes)
        })
        .ok()?;
        let msg = &parsed.message;
        if !matches!(
            msg.body,
            MessageBody::Share { .. } | MessageBody::Coin { .. }
        ) && self.listens(msg)
            && (self.beyond_window(msg)
                || self.cross_slot_broadcast(msg)
                || (self.exceeds_budget(msg.slot, msg.sender, frame)
                    && self.speculative(msg) == Some(true)))
        {
            return self.verify(parsed).ok();
        }
        None
    }

    // CHECK has no slot. An earlier view still matters while it can
    // enable an ACCEPT. Later installed views may need these CHECKs too.
    fn listens(&self, msg: &Message) -> bool {
        match msg.body {
            MessageBody::Check { .. } => {
                let open = self.lowest_unratified_slot();
                self.view(open).trusts(msg.sender)
                    || self
                        .state
                        .views
                        .iter()
                        .any(|v| v.first_slot > open && v.trusts(msg.sender))
                    || (1..open).any(|k| self.active(k) && self.view(k).trusts(msg.sender))
            }
            MessageBody::Share { ref public_key, .. }
            | MessageBody::Coin { ref public_key, .. } => {
                self.view(msg.slot).trusts(msg.sender)
                    || self
                        .state
                        .coin_book
                        .as_ref()
                        .is_some_and(|book| book.participant(public_key, msg.sender))
            }
            MessageBody::Amendment(_) => self.trusts_in_any_view(msg.sender),
            _ => self.view(msg.slot).trusts(msg.sender),
        }
    }

    fn verify(&self, parsed: ParsedFrame<'_>) -> Result<Message, Error> {
        self.verify_frame(parsed, TrustStored::VerifyAll)
    }

    fn verify_frame(&self, parsed: ParsedFrame<'_>, trust: TrustStored) -> Result<Message, Error> {
        let msg = &parsed.message;
        if msg.chain != self.state.views[0].chain {
            return Err(Error::WrongChain);
        }
        let invalid = |t: u64| t < self.genesis.first_time || !t.is_multiple_of(CHECK_INTERVAL_MS);
        let invalid_time = match &msg.body {
            MessageBody::Check { time, .. } | MessageBody::Accept { time, .. } => invalid(*time),
            MessageBody::ValueInit { value, .. }
            | MessageBody::ValueElect { value, .. }
            | MessageBody::ValueFinish { value, .. } => invalid(value.time),
            MessageBody::ValueCont { values, .. } => values.iter().any(|v| invalid(v.time)),
            _ => false,
        };
        if invalid_time {
            return Err(Error::InvalidTime);
        }
        let key = self.keys.get(&msg.sender).ok_or(Error::WrongSigner)?;
        if trust == TrustStored::VerifyAll {
            self.record_sig_verify();
            parsed.verify(key.as_ref())?;
        }
        Ok(parsed.message)
    }

    fn is_proof(&self, msg: &Message) -> bool {
        self.state.ratified.contains_key(&msg.slot)
            && self
                .decision(msg.slot)
                .is_some_and(|(value, round)| sync::proves(&msg.body, value, round))
    }

    fn cross_slot_broadcast(&self, msg: &Message) -> bool {
        match msg.body {
            MessageBody::Echo {
                amendment_digest, ..
            }
            | MessageBody::Ready {
                amendment_digest, ..
            } => self
                .amendment(amendment_digest)
                .is_some_and(|text| text.slot != msg.slot),
            _ => false,
        }
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        self.last_verified_check = None;
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            if self.exceeds_budget(cont.slot, cont.sender, frame)
                && self.speculative_values(cont.slot, cont.round, cont.values())
            {
                return Ok(Vec::new());
            }
        }
        self.record_parsed_frame();
        let parsed = ParsedFrame::parse(frame, &|bytes| {
            self.prepared_coin_key(bytes) || (self.check)(bytes)
        })?;
        self.receive_parsed(frame, parsed)
    }

    pub fn receive_checked(
        &mut self,
        frame: &[u8],
        checked: CheckedFrame,
    ) -> Result<Vec<Outbound>, Error> {
        self.last_verified_check = None;
        self.receive_parsed(frame, checked.bind(frame)?)
    }

    fn receive_parsed(
        &mut self,
        frame: &[u8],
        parsed: ParsedFrame<'_>,
    ) -> Result<Vec<Outbound>, Error> {
        self.last_verified_check = None;
        let msg = &parsed.message;
        if msg.chain != self.state.views[0].chain {
            return Err(Error::WrongChain);
        }
        if matches!(msg.body.type_code(), 20..=22 | 24..=27) {
            return self.receive_sync(parsed, None);
        }
        if matches!(
            msg.body,
            MessageBody::Share { .. } | MessageBody::Coin { .. }
        ) {
            let msg = self.verify(parsed)?;
            return self.receive_coin(&msg, frame);
        }
        let late = self.is_proof(msg);
        if (!late && self.is_pruned(msg.slot))
            || matches!(msg.body, MessageBody::Check { time, .. }
                if self.state.pruned_checks_through.is_some_and(|z| time <= z))
        {
            return Ok(Vec::new());
        }
        if late {
            if msg.sender != self.owner() && !self.trusts_in_any_view(msg.sender) {
                return Ok(Vec::new());
            }
        } else if msg.sender == self.owner() || !self.listens(msg) {
            return Ok(Vec::new());
        }
        // COB-20 (4) applies equally to gossip and forwarded portion frames.
        if self.beyond_window(msg)
            || (self.exceeds_budget(msg.slot, msg.sender, frame)
                && self.speculative(msg) == Some(true))
        {
            return Ok(Vec::new());
        }
        let msg = self.verify(parsed)?;
        if late {
            return self.late_proof(&msg, frame);
        }
        if self.cross_slot_broadcast(&msg) || (msg.slot != 0 && !self.active(msg.slot)) {
            return Ok(Vec::new());
        }
        let verified_check = match &msg.body {
            MessageBody::Check { time, .. } => Some((*time, msg.sender)),
            _ => None,
        };
        let out = self.stage(|engine| engine.authenticated(msg, frame))?;
        if let Some((time, sender)) = verified_check {
            let chain = self.state.views[0].chain.encode();
            if let Some((&(idx, stored_digest), (_, _, incoming_payload))) = self
                .check_frames
                .get(&(time, sender))
                .zip(super::sync::check_frame_header_and_payload(&chain, frame))
            {
                if let Some(stored) = self.frames.get(idx) {
                    if stored.as_slice() == frame
                        || super::sync::check_frame_header_and_payload(&chain, stored).is_some_and(
                            |(_, _, stored_payload)| stored_payload == incoming_payload,
                        )
                    {
                        self.last_verified_check = Some(stored_digest);
                    }
                }
            }
        }
        Ok(out)
    }

    // Match only actual waits and frozen decisions. Strong FINISH can
    // start a question before the validator joins that COB-10 round.
    fn coin_step(&self, k: u64, tag: Digest) -> bool {
        let Some(run) = self.value_run(k) else {
            return false;
        };
        let chain = &self.state.views[0].chain;
        run.coin_rounds().any(|r| {
            ((run.is_awaiting_value_coin(r) || run.decision(r).is_some())
                && tag == Digest::coin_tag(chain, k, r, None))
                || run.question(r).is_some_and(|q| {
                    q.awaiting_coin()
                        .into_iter()
                        .chain(q.decisions().iter().map(|d| d.round))
                        .any(|b| tag == Digest::coin_tag(chain, k, r, Some(b)))
                })
        })
    }

    fn authenticated(&mut self, msg: Message, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        use MessageBody::*;
        let sender = msg.sender;
        let k = msg.slot;
        let before_open = self.lowest_unratified_slot();
        let mut out = Vec::new();
        let mentions = references(&msg);
        match &msg.body {
            Init(_) | Echo { .. } | Ready { .. } => {
                let (b, action) = Ballot::from_message(&msg)?;
                if let Init(a) = msg.body {
                    self.remember(b.amendment_digest, a);
                    self.mention((k, b.amendment_digest), sender);
                }
                let (sends, b_undo) =
                    self.slot(k)
                        .broadcast
                        .advance_undo(b, action, Some(frame))?;
                self.push_undo(StageOp::Broadcast(k, b_undo));
                out = sends;
                self.collect(k, &out);
                self.note_accepted(b);
                self.advance_prefix(&mut out)?;
            }
            Amendment(a) => {
                let d = a.digest()?;
                if self.amendment(d).is_some() {
                    return Ok(out);
                }
                if !self
                    .state
                    .requested
                    .get(&d)
                    .is_some_and(|slots| slots.contains(&a.slot))
                {
                    return Err(Error::WrongAmendment);
                }
                self.remember(d, a.clone());
                self.fetched_amendments += 1;
                self.prune_amendments_dirty = true;
                self.frames.push(frame.to_vec());
                self.advance_prefix(&mut out)?;
            }
            Check { time, pairs } => {
                if self
                    .checks
                    .get(time)
                    .is_some_and(|senders| senders.contains_key(&sender))
                {
                    return Ok(out);
                }
                let chain = self.state.views[0].chain.encode();
                let digest = super::sync::check_frame_digest(&chain, frame).ok_or(Error::Length)?;
                let frame_index = self.frames.len();
                if !self.record_check(sender, *time, pairs, frame_index, digest, false)? {
                    return Ok(out);
                }
                self.frames.push(frame.to_vec());
                self.evaluate_check(*time, pairs, &mut out)?;
            }
            Accept {
                amendment_digest,
                time,
            } => {
                let v = Value {
                    amendment_digest: *amendment_digest,
                    time: *time,
                };
                if !self.active(k) || !self.slot(k).accepts.entry(v).or_default().insert(sender) {
                    return Ok(out);
                }
                self.push_undo(StageOp::SlotAcceptInsert {
                    slot: k,
                    value: v,
                    sender,
                });
                self.frames.push(frame.to_vec());
                self.evaluate_stamp(k, v, &mut out)?;
            }
            _ => {
                let (sends, v_undo) = self.slot(k).value.authenticated_undo(msg, frame)?;
                let Some(v_undo) = v_undo else {
                    return Ok(out);
                };
                self.push_undo(StageOp::Value(k, v_undo));
                out = sends;
                self.collect(k, &out);
                self.advance_prefix(&mut out)?;
            }
        }
        let end = self.lowest_unratified_slot();
        let mut wanted = BTreeSet::new();
        for rk in (before_open..end).chain([k]) {
            if let Some(v) = self.ratified().get(&rk) {
                if self.amendment(v.amendment_digest).is_none() {
                    wanted.insert(v.amendment_digest);
                }
            }
        }
        for pair @ (slot, d) in mentions {
            self.mention(pair, sender);
            if wanted.len() < MAX_GET_AMENDMENTS_PER_STEP
                && self
                    .state
                    .requested
                    .get(&d)
                    .is_some_and(|slots| slots.contains(&slot))
            {
                wanted.insert(d);
            }
        }
        for d in wanted.into_iter().take(MAX_GET_AMENDMENTS_PER_STEP) {
            out.push(self.outgoing(Some(sender), 0, GetAmendment(d))?);
        }
        Ok(out)
    }

    fn check_view(&self, v: &TrustView) -> Result<(), Error> {
        let last = self.state.views.last().unwrap();
        if v.chain != last.chain
            || v.owner != last.owner
            || v.first_slot <= last.first_slot
            || v.number <= last.number
        {
            return Err(Error::InvalidView);
        }
        Ok(())
    }

    /// COB-4 (3). Only peer mail can have arrived for an unused slot.
    /// Rebind that mail to the new subsets before counting another vote.
    /// Returns newly enabled sends along with the change of view.
    pub fn install_view(&mut self, view: TrustView) -> Result<Vec<Outbound>, Error> {
        self.check_view(&view)?;
        let first = view.first_slot;
        if first <= self.lowest_unratified_slot() || first <= self.state.used_through {
            return Err(Error::InvalidView);
        }
        let buffered = self.state.archived_through >= first
            || self.state.coin_mail.range(first..).next().is_some()
            || self.state.slots.range(first..).next().is_some()
            || self.checks.values().any(|checks| {
                checks
                    .values()
                    .any(|pairs| pairs.last().is_some_and(|p| p.0 >= first))
            });
        let signed = view.clone().sign(self.signer)?;
        if !buffered {
            Arc::make_mut(&mut self.state.signed_views).insert(view.owner, signed);
            self.state.views.push(Arc::new(view));
            self.bump_non_tail_revision();
            return Ok(Vec::new());
        }
        let mut snapshot = self.stored_state();
        snapshot.signed_views.insert(view.owner, signed);
        snapshot.views.push(view);
        let (mut engine, sends) = self.rebuild_from_snapshot(&snapshot)?;
        engine.requested_keys = std::mem::take(&mut self.requested_keys);
        *self = engine;
        Ok(sends)
    }

    pub(super) fn rebuild_from_snapshot(
        &self,
        snapshot: &StoredState,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        // Every frame, key, and signed view in `snapshot` originates from this
        // live engine's already-authenticated in-memory log (or local signer).
        let (mut engine, mut sends) = Self::from_stored_state_with_trust(
            self.genesis.as_ref().clone(),
            self.signer,
            &[],
            snapshot,
            self.check,
            self.now_ms,
            TrustStored::AlreadyVerified,
        )?;
        sends.extend(engine.resume_coin_book(self.state.coin_book.clone())?);
        engine.rebuilds = self.rebuilds.saturating_add(1);
        engine.parsed_frames.set(
            self.parsed_frames
                .get()
                .saturating_add(engine.parsed_frames.get()),
        );
        engine.sig_verifies.set(
            self.sig_verifies
                .get()
                .saturating_add(engine.sig_verifies.get()),
        );
        engine.coin_checks.set(
            self.coin_checks
                .get()
                .saturating_add(engine.coin_checks.get()),
        );
        engine.non_tail_revision = self.non_tail_revision.wrapping_add(1);
        Ok((engine, sends))
    }

    /// COB-5 (2). No rule is evaluated by replaying frames in arrival
    /// order. Rebuild the vote tables first, then resume each fixed run.
    pub fn from_stored_state(
        genesis: GenesisConfig,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored: &StoredState,
        check: CheckCoinKey<'a>,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        Self::from_stored_state_at(genesis, signer, known_keys, stored, check, 0)
    }

    /// Apply the caller's time before enforcing the budget. A CHECK that
    /// became current since our last tick must survive even a full log.
    pub fn from_stored_state_at(
        genesis: GenesisConfig,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored: &StoredState,
        check: CheckCoinKey<'a>,
        now_ms: u64,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        Self::from_stored_state_with_trust(
            genesis,
            signer,
            known_keys,
            stored,
            check,
            now_ms,
            TrustStored::VerifyAll,
        )
    }

    fn from_stored_state_with_trust(
        genesis: GenesisConfig,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored: &StoredState,
        check: CheckCoinKey<'a>,
        now_ms: u64,
        trust: TrustStored,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let (mut engine, mut out) =
            Self::recover(genesis, signer, known_keys, stored, check, trust)?;
        loop {
            engine.now_ms = engine.now_ms.max(now_ms);
            // Recovery is unordered. Count distinct frames only after
            // rebuilding all views, questions, approvals and valid values.
            let excess: BTreeSet<_> = (0..engine.frames.len())
                .filter(|&index| !engine.track_frame(index))
                .collect();
            if excess.is_empty() {
                engine.rebuild_waiting_for_open();
                engine.index_ratifications();
                return Ok((engine, out));
            }
            // A legacy snapshot or loss of peer support can put previously
            // exempt votes over budget. Rebuild indexes from the kept log.
            let frames = std::mem::take(&mut engine.frames)
                .into_iter()
                .enumerate()
                .filter_map(|(i, frame)| (!excess.contains(&i)).then_some(frame))
                .collect();
            let bounded = engine.snapshot(frames);
            let config = engine.genesis.as_ref().clone();
            let parsed_so_far = engine.parsed_frames.get();
            let verified_so_far = engine.sig_verifies.get();
            let coin_so_far = engine.coin_checks.get();
            drop(engine);
            // Every surviving frame, key, and signed view passed full
            // verification on the initial recover pass above.
            let (restored, due) = Self::recover(
                config,
                signer,
                &[],
                &bounded,
                check,
                TrustStored::AlreadyVerified,
            )?;
            engine = restored;
            engine
                .parsed_frames
                .set(parsed_so_far.saturating_add(engine.parsed_frames.get()));
            engine
                .sig_verifies
                .set(verified_so_far.saturating_add(engine.sig_verifies.get()));
            engine
                .coin_checks
                .set(coin_so_far.saturating_add(engine.coin_checks.get()));
            engine.log_revision = 1;
            out.retain(|s| s.recipient.is_none());
            for send in due {
                if !out.contains(&send) {
                    out.push(send);
                }
            }
        }
    }

    fn recover(
        genesis: GenesisConfig,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored: &StoredState,
        check: CheckCoinKey<'a>,
        trust: TrustStored,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let (first, rest) = stored.views.split_first().ok_or(Error::InvalidView)?;
        let signed = stored
            .signed_views
            .get(&first.owner)
            .ok_or(Error::InvalidView)?;
        if stored.views.last() != Some(signed.view()) {
            return Err(Error::InvalidView);
        }
        let mut engine = Self::initialize(
            first.clone(),
            signer,
            known_keys,
            genesis,
            check,
            signed.clone(),
        )?;
        engine.restore_sync(stored, trust)?;
        for v in rest {
            engine.check_view(v)?;
            engine.state.views.push(Arc::new(v.clone()));
        }
        if stored.stored_coins.contains_key(&0) {
            return Err(Error::WrongSlot);
        }
        if let Some(z) = stored.final_block_z {
            let x = stored
                .final_x_ms
                .unwrap_or_else(|| z.saturating_add(engine.genesis.find_delay_ms));
            let _ = engine.mark_block_final_at(
                x,
                z,
                stored.listed_amendments.iter().map(|(&k, &v)| (k, v)),
            )?;
        } else if !stored.listed_amendments.is_empty() || stored.final_x_ms.is_some() {
            return Err(Error::InconsistentLog);
        }
        for a in &stored.operator_yeses {
            let digest = engine.check_amendment(a)?;
            let a = Arc::new(a.clone());
            engine.state.yeses.insert(digest, a);
        }
        let mut store = StoredVotes::default();
        let mut deferred_proofs = Vec::new();
        let mut coins = Vec::new();
        for frame in &stored.stored_frames {
            engine.record_parsed_frame();
            let parsed = ParsedFrame::parse_run(frame, check)?;
            let msg = engine.verify_frame(parsed, trust)?;
            if let Some(&(winner, round)) = stored.pruned_slots.get(&msg.slot) {
                if (msg.sender != engine.owner() && !engine.trusts_in_any_view(msg.sender))
                    || !sync::proves(&msg.body, winner, round)
                {
                    return Err(Error::InconsistentLog);
                }
                if engine.record_proof(&msg) {
                    engine.frames.push(frame.clone());
                }
                continue;
            }
            // A start holder need not belong to a trust view. Reconstruct the
            // projection and local rounds before checking its envelope. The
            // coin book verifies the contributions before using them.
            if matches!(
                msg.body,
                MessageBody::Share { .. } | MessageBody::Coin { .. }
            ) {
                coins.push((engine.frames.len(), msg));
                engine.frames.push(frame.clone());
                continue;
            }
            if msg.sender != engine.owner() && !engine.listens(&msg) {
                if !engine.trusts_in_any_view(msg.sender) {
                    return Err(Error::InconsistentLog);
                }
                // Never count another view's proof toward the original decision.
                // Check it once the fixed run has been rebuilt.
                deferred_proofs.push((msg, frame));
                continue;
            }
            let is_fetched_amendment = matches!(msg.body, MessageBody::Amendment(_));
            let next_index = engine.frames.len();
            if engine.load(msg, next_index, &mut store)? {
                if is_fetched_amendment {
                    engine.fetched_amendments += 1;
                    engine.prune_amendments_dirty = true;
                }
                engine.frames.push(frame.clone());
            }
        }
        for &k in &stored.slots_with_valid_value {
            if k == 0 {
                return Err(Error::InconsistentLog);
            }
            if stored.pruned_slots.contains_key(&k) {
                continue;
            }
            engine.slot(k).has_valid_value = true;
            engine.state.used_through = engine.state.used_through.max(k);
        }
        // Only live responses require an outstanding request. The peer
        // frame which prompted a stored fetch may have been lost.
        for (d, a) in store.fetched {
            engine.remember(d, a);
        }

        // Seed COB-10 from stored strong ACCEPTs before resuming the run.
        // A newly enabled relay cannot justify a recorded coin decision.
        for k in engine.state.slots.keys().copied().collect::<Vec<_>>() {
            let view = engine.view(k).clone();
            let slot = engine.slot(k);
            for (&v, ids) in &slot.accepts {
                if view.has_strong_support(ids) {
                    slot.valid.insert(v);
                }
            }
            if !slot.valid.is_empty() {
                store.values.entry(k).or_insert_with(|| Recovery::new(view));
            }
        }
        if stored
            .stored_coins
            .keys()
            .any(|k| !store.values.contains_key(k))
        {
            return Err(Error::InconsistentLog);
        }
        let mut out = Vec::new();
        for (k, votes) in store.values {
            let slot = engine.slot(k);
            let empty = ValueCoins::default();
            let coins = stored.stored_coins.get(&k).unwrap_or(&empty);
            let sends =
                slot.value
                    .restore_slot(k, votes, &slot.valid, &coins.binary, &coins.value)?;
            // Our round-zero ELECT and CONT also witness validity even
            // when the peer ACCEPTs that enabled them are gone.
            slot.valid.extend(slot.value.run(k).unwrap().valid_values());
            slot.supported
                .extend(slot.valid.iter().map(|v| v.amendment_digest));
            slot.has_valid_value |= !slot.valid.is_empty();
            engine.collect(k, &sends);
            out.extend(sends);
        }
        // A compacted winner is backed by either a pruned decision or the
        // unpruned proof just restored, never by the text itself.
        for (&d, a) in &stored.retained_texts {
            if engine.check_amendment(a)? != d
                || engine
                    .decision(a.slot)
                    .is_none_or(|(v, _)| v.amendment_digest != d)
            {
                return Err(Error::InconsistentLog);
            }
            engine.remember(d, a.clone());
            engine.state.retained_texts.insert(d);
        }
        for &(k, d) in &stored.pending {
            if k == 0 || engine.slot_has_valid_value(k) {
                return Err(Error::InconsistentLog);
            }
            engine.state.pending.insert((k, d));
            engine.state.used_through = engine.state.used_through.max(k);
        }
        engine.state.used_through = engine.state.used_through.max(stored.used_through);
        for (b, votes) in store.broadcast {
            if engine
                .amendment(b.amendment_digest)
                .is_some_and(|a| a.slot != b.slot)
            {
                if votes.contains(&(Action::Echo(engine.owner()), ())) {
                    return Err(Error::InconsistentLog);
                }
                continue;
            }
            let sends = engine.slot(b.slot).broadcast.restore_ballot(b, &votes)?;
            engine.collect(b.slot, &sends);
            engine.note_accepted(b);
            out.extend(sends);
        }
        engine.advance_prefix(&mut out)?;
        engine.validate_own_checks(&stored.pending)?;
        for (k, v) in store.stamps {
            if engine.too_far_ahead(k) {
                continue;
            }
            engine.evaluate_stamp(k, v, &mut out)?;
        }
        let mut dropped_coin_indices = Vec::new();
        for (index, msg) in coins {
            // Our durable COINs still witness decisions for historical key
            // sets. A removal must invalidate buffered peer mail only.
            if msg.sender != engine.owner() && (msg.slot == 0 || engine.coin_support(&msg).is_err())
            {
                engine.frames[index].clear();
                dropped_coin_indices.push(index);
                engine.log_revision = 1;
            }
        }
        if !dropped_coin_indices.is_empty() {
            engine.frames.retain(|f| !f.is_empty());
            for (idx, _) in engine.check_frames.values_mut() {
                *idx -= dropped_coin_indices.partition_point(|&d| d < *idx);
            }
        }
        engine.activate_slot(engine.lowest_unratified_slot(), &mut out)?;
        engine.relay_pruned_proofs(&mut out)?;
        for (msg, frame) in deferred_proofs {
            if engine.is_proof(&msg) {
                out.extend(engine.late_proof(&msg, frame)?);
            } else if engine
                .state
                .views
                .iter()
                .any(|v| v.first_slot <= msg.slot && v.trusts(msg.sender))
            {
                // Buffered mail may predate a change of view.
                engine.state.archived_through = engine.state.archived_through.max(msg.slot);
                engine.frames.push(frame.clone());
            } else {
                return Err(Error::InconsistentLog);
            }
        }
        // Any frame reordering, deduplication, relay emission, or drop during
        // recovery changes live frame order relative to `stored_frames`.
        // Mark `log_revision = 1` so runtime startup persists the canonical order.
        if engine.frames != stored.stored_frames {
            engine.log_revision = 1;
        }
        engine.advance_time(engine.last_check_t().unwrap_or_default());
        for (pair, sender) in store.mentions {
            engine.mention(pair, sender);
        }
        out.extend(engine.retry_amendment_requests()?);
        Ok((engine, out))
    }

    // Own CHECK history is monotonic: pairs in an active slot never vanish
    // until the slot gains a valid value or is ratified, after which that
    // slot can never reappear in a later CHECK or in P.
    fn validate_own_checks(&self, stored_pending: &BTreeSet<Pair>) -> Result<(), Error> {
        let owner = self.owner();
        let mut prev: Option<&[Pair]> = None;
        let mut dropped = BTreeSet::new();
        for checks in self.checks.values() {
            let Some(pairs) = checks.get(&owner) else {
                continue;
            };
            if let Some(prev_pairs) = prev {
                for &(k, _) in pairs.iter() {
                    if dropped.contains(&k) {
                        return Err(Error::InconsistentLog);
                    }
                }
                for &(k, d) in prev_pairs {
                    let slot_kept = pairs.iter().any(|&(s, _)| s == k);
                    if slot_kept {
                        if pairs.binary_search(&(k, d)).is_err() {
                            return Err(Error::InconsistentLog);
                        }
                    } else {
                        dropped.insert(k);
                        if !self.slot_has_valid_value(k) && !self.state.ratified.contains_key(&k) {
                            return Err(Error::InconsistentLog);
                        }
                    }
                }
            }
            prev = Some(pairs.as_ref());
        }
        if dropped
            .iter()
            .any(|&k| stored_pending.iter().any(|&(s, _)| s == k))
        {
            return Err(Error::InconsistentLog);
        }
        if let Some(last) = prev {
            for &(k, d) in last {
                if !self.state.pending.contains(&(k, d))
                    && !self.slot_has_valid_value(k)
                    && !self.state.ratified.contains_key(&k)
                {
                    return Err(Error::InconsistentLog);
                }
            }
        }
        Ok(())
    }

    fn load(
        &mut self,
        msg: Message,
        frame_index: usize,
        store: &mut StoredVotes,
    ) -> Result<bool, Error> {
        use MessageBody::*;
        let sender = msg.sender;
        let k = msg.slot;
        let own = sender == self.owner();
        if own {
            self.state.used_through = self.state.used_through.max(k);
        } else {
            store
                .mentions
                .extend(references(&msg).into_iter().map(|pair| (pair, sender)));
        }
        match &msg.body {
            Init(_) | Echo { .. } | Ready { .. } => {
                let (b, action) = Ballot::from_message(&msg)?;
                let votes = store.broadcast.entry(b).or_default();
                if votes.contains(&(action, ())) {
                    return Ok(false);
                }
                votes.push((action, ()));
                if let Init(a) = msg.body {
                    self.remember(b.amendment_digest, a);
                    if !own {
                        store.mentions.push(((k, b.amendment_digest), sender));
                    }
                }
                Ok(true)
            }
            Check { time, pairs } => {
                let digest = msg.digest()?;
                if !self.record_check(sender, *time, pairs, frame_index, digest, true)? {
                    return Ok(false);
                }
                store
                    .stamps
                    .extend(pairs.iter().map(|&(k, amendment_digest)| {
                        (
                            k,
                            Value {
                                amendment_digest,
                                time: *time,
                            },
                        )
                    }));
                Ok(true)
            }
            Accept {
                amendment_digest,
                time,
            } => {
                let v = Value {
                    amendment_digest: *amendment_digest,
                    time: *time,
                };
                store.stamps.insert((k, v));
                Ok(self.slot(k).accepts.entry(v).or_default().insert(sender))
            }
            Amendment(a) if !own => Ok(store
                .fetched
                .insert(self.check_amendment(a)?, a.clone())
                .is_none()),
            Amendment(_) | GetAmendment(_) => Err(Error::InconsistentLog),
            _ => store
                .values
                .entry(k)
                .or_insert_with(|| Recovery::new(self.view(k).clone()))
                .load(sender, msg.body),
        }
    }
}

#[derive(Default)]
struct StoredVotes {
    broadcast: BTreeMap<Ballot, Vec<(Action, ())>>,
    values: BTreeMap<u64, Recovery>,
    stamps: BTreeSet<(u64, Value)>,
    mentions: Vec<(Pair, ValidatorId)>,
    fetched: BTreeMap<Digest, Amendment>,
}

// COB-6 (4) applies across families. A digest can be named for several
// slots before the first authenticated copy of its text arrives.
fn references(msg: &Message) -> Vec<Pair> {
    use MessageBody::*;
    match &msg.body {
        Echo {
            amendment_digest, ..
        }
        | Ready {
            amendment_digest, ..
        }
        | Accept {
            amendment_digest, ..
        } => vec![(msg.slot, *amendment_digest)],
        Check { pairs, .. } => pairs.clone(),
        ValueInit { value, .. } | ValueElect { value, .. } | ValueFinish { value, .. } => {
            vec![(msg.slot, value.amendment_digest)]
        }
        ValueCont { values, .. } => values
            .iter()
            .map(|v| (msg.slot, v.amendment_digest))
            .collect(),
        _ => Vec::new(),
    }
}
