//! COB-4 (1–3), COB-9, COB-11–16. The caller supplies times and finality.
//! Attach a coin book to drive threshold coins automatically.
//! Persist the entire StoredState before dispatch.
//! Peer mail can be incomplete, so it cannot be the only record of local
//! decisions, view use or COB-14 progress.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use postfiat_crypto_provider::SignatureKeyPair;

use super::binary::CoinDecision;
pub use super::broadcast::Outbound;
use super::broadcast::{Action, Ballot, BroadcastEngine};
use super::value::{Recovery, ValueCoinDecision, ValueEngine, ValueRun};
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

/// Closed set of effects. Names are opaque. A switch can enable a setting
/// or widen its bounds. Neither table can express a validator restriction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleCatalog {
    pub switches: BTreeMap<String, bool>,
    pub settings: BTreeMap<String, SettingRule>,
}

impl RuleCatalog {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisConfig {
    pub start_digest: Digest,
    pub first_time: u64,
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

    fn eligible(&self, catalog: &RuleCatalog, body: &AmendmentBody) -> bool {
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
                    })
            }
        }
    }

    // Support is never a condition for applying the result. Even an old
    // program can keep tracking committee and coin-key changes exactly.
    fn apply(&mut self, digest: Digest, a: &Amendment) {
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
                if let Some(old) = self.settings.get_mut(name) {
                    *old = *value;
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

#[derive(Clone)]
struct State<'a> {
    coin_book: Option<Rc<coin::CoinBook>>,
    coin_mail: BTreeMap<u64, Rc<coin::CoinMail>>,
    views: Vec<Arc<TrustView>>,
    signed_views: Arc<BTreeMap<ValidatorId, SignedTrustView>>,
    retained_texts: BTreeSet<Digest>,
    pruned_slots: BTreeMap<u64, (Value, u32)>,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
    used_through: u64,
    // Mail from a former member can count again under a later view.
    archived_through: u64,
    slots: BTreeMap<u64, Rc<Slot<'a>>>,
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
    final_block_z: Option<u64>,
    listed_amendments: BTreeMap<u64, Value>,
}

#[derive(Default)]
struct Speculation {
    used: BTreeMap<ValidatorId, usize>,
    votes: BTreeMap<u64, Vec<(usize, bool)>>,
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
    ) {
        if slot == 0 || slot >= open {
            self.votes.entry(slot).or_default().push((index, charged));
        } else if charged {
            self.retire(sender, index, bytes);
        }
    }

    fn retire(&mut self, sender: ValidatorId, index: usize, bytes: usize) {
        let old = self.reclaimable.entry(sender).or_default();
        old.bytes += bytes;
        old.indices.push(index);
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
    checks: BTreeMap<u64, Checks>,
    proof_senders: BTreeMap<(u64, u8, u32), Validators>,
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
                final_block_z: None,
                listed_amendments: BTreeMap::new(),
            },
            ratified_prefixes: Vec::new(),
            frames: Vec::new(),
            speculation: Speculation::default(),
            log_revision: 0,
            checks: BTreeMap::new(),
            proof_senders: BTreeMap::new(),
        })
    }

    // Stage changes until all resulting sends have been signed. Signed
    // history stays outside the copy. Only touched runs need a private copy.
    fn stage(
        &mut self,
        change: impl FnOnce(&mut Self, &BTreeMap<u64, Checks>) -> Result<Vec<Outbound>, Error>,
    ) -> Result<Vec<Outbound>, Error> {
        let mut next = Self {
            now_ms: self.now_ms,
            genesis: self.genesis.clone(),
            signer: self.signer,
            keys: self.keys.clone(),
            requested_keys: Validators::new(),
            check: self.check,
            state: self.state.clone(),
            ratified_prefixes: Vec::new(),
            frames: Vec::new(),
            speculation: Speculation::default(),
            log_revision: 0,
            checks: BTreeMap::new(),
            proof_senders: BTreeMap::new(),
        };
        // Copy only the times touched by a CHECK or ACCEPT. The history
        // may contain many more times than active slots.
        let mut evaluated_open = self.lowest_unratified_slot();
        let mut out = change(&mut next, &self.checks)?;
        loop {
            if next.lowest_unratified_slot() > evaluated_open {
                next.evaluate_window_checks(&mut evaluated_open, &self.checks, &mut out)?;
            }
            let before_coins = next.lowest_unratified_slot();
            next.drive_coins(&mut out)?;
            if next.lowest_unratified_slot() == before_coins
                && next.lowest_unratified_slot() <= evaluated_open
            {
                break;
            }
        }
        if let Some(snapshot) = self.update_speculation(&next) {
            // Rebuild without invalidated or excess mail before committing any
            // part of this transition, including its secondary indexes.
            let (mut restored, due) = next.rebuild_from_snapshot(&snapshot)?;
            out.extend(due);
            restored.requested_keys = std::mem::take(&mut self.requested_keys);
            restored.log_revision = self.log_revision.wrapping_add(1);
            *self = restored;
            return Ok(out);
        }
        self.checks.extend(next.checks);
        self.state = next.state;
        self.index_ratifications();
        self.frames.extend(next.frames);
        Ok(out)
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

    /// Changes when admission rewrites the log instead of appending to it.
    pub fn log_revision(&self) -> u64 {
        self.log_revision
    }

    pub fn stored_messages(&self) -> &[Vec<u8>] {
        &self.frames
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
        let view = self.view(k).clone();
        Rc::make_mut(self.state.slots.entry(k).or_insert_with(|| {
            Rc::new(Slot {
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
            })
        }))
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

    fn fits_projection(&self, a: &Amendment) -> bool {
        let state = self.slot_state();
        state.applied_through + 1 == a.slot
            && a.previous == state.previous
            && state.eligible(&self.genesis.catalog, &a.body)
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
        self.stage(|engine, _| {
            let k = a.slot;
            let b = Ballot {
                proposer: engine.owner(),
                slot: k,
                amendment_digest: digest,
            };
            let mut out = engine.slot(k).broadcast.propose(a.clone())?;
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
            || self.state.yeses.contains_key(&digest)
        {
            return Ok(Vec::new());
        }
        self.stage(|engine, _| {
            let a = Arc::new(a);
            engine.state.yeses.insert(digest, a);
            engine.state.requested.remove(&digest);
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
        self.stage(|next, _| {
            next.remove_yes(k, digest);
            if let Some(slot) = next.state.slots.get_mut(&k) {
                Rc::make_mut(slot)
                    .broadcast
                    .withdraw_support_for_digest(k, digest);
            }
            Ok(Vec::new())
        })?;
        Ok(())
    }

    fn remove_yes(&mut self, k: u64, digest: Digest) {
        self.state.yeses.remove(&digest);
        // The operator may have supplied the only copy while votes arrived.
        // Restore the same fetch eligibility that replay would reconstruct.
        if self.amendment(digest).is_none()
            && self
                .state
                .mentioners
                .get(&(k, digest))
                .is_some_and(|ids| self.view(k).has_weak_support(ids))
        {
            self.state.requested.entry(digest).or_default().insert(k);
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
        let sends = self.slot(k).broadcast.support(a.as_ref().clone())?;
        self.collect(k, &sends);
        if self.state.slots[&k].broadcast.accepted_digest(digest) {
            self.note_pair(k, digest);
        }
        out.extend(sends);
        Ok(())
    }

    fn remember(&mut self, d: Digest, a: Amendment) {
        self.state.requested.remove(&d);
        self.state.texts.insert(d, Arc::new(a));
    }

    fn note_accepted(&mut self, b: Ballot) {
        if self.accepted(b) {
            self.slot(b.slot).supported.insert(b.amendment_digest);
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
        if !self.slot_has_valid_value(k) && !self.state.ratified.contains_key(&k) {
            self.state.pending.insert((k, digest));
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
            self.state.ratified.insert(k, v);
            self.state.pending.retain(|&(slot, _)| slot != k);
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
                self.slot(k)
                    .broadcast
                    .void_losing_support(v.amendment_digest);
            }
        }
        while let Some(v) = self
            .state
            .ratified
            .get(&(self.slot_state().applied_through + 1))
        {
            let d = v.amendment_digest;
            // Restore any surviving operator decision in its original
            // context for late INITs. It has no bearing on ratification or
            // application, which both proceed without local support.
            if self.state.yeses.contains_key(&d) {
                self.activate_yes(d, out)?;
            }
            let Some(a) = self
                .state
                .texts
                .get(&d)
                .or_else(|| self.state.yeses.get(&d))
            else {
                break;
            };
            if a.slot != self.slot_state().applied_through + 1 {
                break;
            }
            if matches!(a.body, AmendmentBody::RemoveCoinKey { .. })
                && !self.slot_state().eligible(&self.genesis.catalog, &a.body)
            {
                return Err(Error::InvalidKey);
            }
            Arc::make_mut(&mut self.state.projection).apply(d, a);
        }
        let applied_after = self.slot_state().applied_through;
        for (&rk, &rv) in self.state.ratified.range((applied_after + 1)..) {
            let d = rv.amendment_digest;
            if self.amendment(d).is_none() {
                self.state.requested.entry(d).or_default().insert(rk);
            }
        }
        let k = self.lowest_unratified_slot();
        if k != before {
            // COB-4 (2–3): CHECKs now count under the new lowest open
            // view. That choice must survive losing the preceding proof.
            self.state.used_through = self.state.used_through.max(k);
        }
        if k != before || applied != self.slot_state().applied_through {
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
            v.supply_binary_coin(k, value_round, binary_round, bit)
        })
    }

    pub fn deliver_value_coin(
        &mut self,
        k: u64,
        round: u32,
        coin: [u8; 48],
    ) -> Result<Vec<Outbound>, Error> {
        self.deliver_coin(k, |v| v.supply_value_coin(k, round, coin))
    }

    fn deliver_coin(
        &mut self,
        k: u64,
        apply: impl FnOnce(&mut ValueEngine<'a>) -> Result<Vec<Outbound>, Error>,
    ) -> Result<Vec<Outbound>, Error> {
        if self.state.coin_book.is_some() || !self.can_take_coin(k) {
            return Err(Error::UnexpectedCoin);
        }
        self.stage(|engine, _| {
            let before_open = engine.lowest_unratified_slot();
            let mut out = apply(&mut engine.slot(k).value)?;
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
        let peers = self.state.mentioners.entry(pair).or_default();
        if peers.insert(sender)
            && !self.state.texts.contains_key(&d)
            && !self.state.yeses.contains_key(&d)
            && view.has_weak_support(peers)
        {
            self.state.requested.entry(d).or_default().insert(k);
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

    pub fn mark_block_final(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<(), Error> {
        if !z.is_multiple_of(CHECK_INTERVAL_MS)
            || self.state.final_block_z.is_some_and(|old| z < old)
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
        self.state.listed_amendments.extend(additions);
        self.state.final_block_z = Some(z);
        self.advance_time(z);
        self.state.used_through = self.state.used_through.max(self.lowest_unratified_slot());
        Ok(())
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

    fn final_matches(&self, z: u64) -> bool {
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
        if previous / CHECK_INTERVAL_MS == self.now_ms / CHECK_INTERVAL_MS {
            return;
        }
        // Time can only release CHECKs. Support changes are handled in stage.
        if let Some(mut votes) = self.speculation.votes.remove(&0) {
            for (index, charged) in &mut votes {
                if *charged {
                    let frame = &self.frames[*index];
                    let (_, sender, class) = self.classify_stored(frame);
                    if class == Some(false) {
                        *self.speculation.used.get_mut(&sender).unwrap() -= frame.len() - 4;
                        *charged = false;
                    }
                }
            }
            self.speculation.votes.insert(0, votes);
        }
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
        let out = self.stage(|engine, checks| {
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
                engine.frames.push(send.frame.clone());
                out.push(send);
                if let Some(previous) = checks.get(&time) {
                    engine.checks.insert(time, previous.clone());
                }
                engine.record_check(engine.owner(), time, &pairs, false)?;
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
        restoring: bool,
    ) -> Result<bool, Error> {
        let checks = self.checks.entry(time).or_default();
        if let Some(old) = checks.get(&sender) {
            if restoring && old.as_ref() != pairs {
                return Err(Error::InconsistentLog);
            }
            return Ok(false);
        }
        checks.insert(sender, pairs.into());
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
        hist_checks: &BTreeMap<u64, Checks>,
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
            let mut touched_times = BTreeSet::new();
            let mut stamps = BTreeSet::new();
            let mut mentions = BTreeSet::new();
            let collect = |source: &BTreeMap<u64, Checks>,
                           touched_times: &mut BTreeSet<u64>,
                           stamps: &mut BTreeSet<(u64, Value)>,
                           mentions: &mut BTreeSet<(Pair, ValidatorId)>| {
                for (&time, checks) in source {
                    for (&sender, pairs) in checks {
                        let from = pairs.partition_point(|&(slot, _)| slot < start_slot);
                        for &(slot, amendment_digest) in &pairs[from..] {
                            if slot > end_slot {
                                break;
                            }
                            touched_times.insert(time);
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
            };
            collect(hist_checks, &mut touched_times, &mut stamps, &mut mentions);
            collect(&self.checks, &mut touched_times, &mut stamps, &mut mentions);
            for time in touched_times {
                if let Some(hist) = hist_checks.get(&time) {
                    let entry = self.checks.entry(time).or_default();
                    for (&sender, pairs) in hist {
                        entry.entry(sender).or_insert_with(|| pairs.clone());
                    }
                }
            }
            for (pair, sender) in mentions {
                self.mention(pair, sender);
            }
            for (slot, v) in stamps {
                self.evaluate_stamp(slot, v, out)?;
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
            self.slot(k).accepts.entry(v).or_default().insert(owner);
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
            let slot = self.slot(k);
            slot.valid.insert(v);
            slot.supported.insert(v.amendment_digest);
            slot.has_valid_value = true;
            self.state.pending.retain(|&(slot, _)| slot != k);
            let sends = self.slot(k).value.add_valid_value(k, v)?;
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

    // A delivery precedes its resulting local sends. Classify that first
    // frame in the resulting state, together with any older votes that
    // gained support or ceased to be current. Release bytes before adding.
    fn update_speculation(&mut self, next: &Self) -> Option<StoredState> {
        let open = self.lowest_unratified_slot();
        let new_open = next.lowest_unratified_slot();
        let first = next.frames.first().map(|f| next.classify_stored(f));
        let advanced = open != new_open;
        let progressed = advanced
            || self.progress(open) != next.progress(open)
            || (self.state.coin_mail.contains_key(&open)
                && (self.awaiting_binary_coins(open) != next.awaiting_binary_coins(open)
                    || self.awaiting_value_coins(open) != next.awaiting_value_coins(open)))
            || self.slot_state().applied_through != next.slot_state().applied_through
            || next.frames.len() > 1
            || first.is_some_and(|(k, _, charge)| k == open && charge != Some(true));
        let mut changes = Vec::new();
        let mut retired = Vec::new();
        let mut additions = Vec::new();
        let mut totals = BTreeMap::new();
        for (&k, votes) in self.speculation.votes.range(..=new_open) {
            if k == 0 {
                if !advanced && self.progress(open).0 == next.progress(open).0 {
                    continue;
                }
            } else if k < open || !progressed {
                continue;
            }
            for (pos, &(index, charged)) in votes.iter().enumerate() {
                let frame = &self.frames[index];
                let (_, sender, class) = next.classify_stored(frame);
                let now_charged = class == Some(true);
                if k != 0 && k < new_open && now_charged {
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
        let mut excess = BTreeSet::new();
        if let Some((k, sender, Some(true))) = first {
            let total = totals
                .entry(sender)
                .or_insert_with(|| self.speculative_bytes(sender));
            *total += next.frames[0].len() - 4;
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
        let removed = self.slot_state().coin_keys.len() != next.slot_state().coin_keys.len()
            && self
                .slot_state()
                .coin_keys
                .difference(&next.slot_state().coin_keys)
                .any(|(_, key)| next.state.coin_mail.values().any(|m| m.contains_key(key)));
        if removed
            || !excess.is_empty()
            || totals
                .values()
                .any(|&n| n > MAX_SPECULATIVE_BYTES_PER_SIGNER)
        {
            return Some(self.filtered_snapshot(next, excess));
        }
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
        }
        if let Some((k, sender, Some(charge))) = first {
            self.speculation.index(
                new_open,
                (k, sender, charge),
                self.frames.len(),
                next.frames[0].len() - 4,
            );
        }
        None
    }

    fn filtered_snapshot(&self, next: &Self, excess: BTreeSet<usize>) -> StoredState {
        let frames = self
            .frames
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (!excess.contains(&i)).then_some(f))
            .chain(&next.frames)
            .cloned()
            .collect();
        let mut snapshot = next.snapshot(frames);
        // An evicted INIT can be our only copy of the winning text.
        for index in excess {
            let frame = &self.frames[index];
            if ContRef::read(frame, &self.state.views[0].chain).is_some() {
                continue;
            }
            let msg = self.parse_stored(frame);
            debug_assert!(!next.is_proof(&msg));
            if let MessageBody::Init(a) = msg.body {
                if let Some(v) = next.ratified().get(&a.slot) {
                    if next.amendment(v.amendment_digest) == Some(&a) {
                        snapshot.retained_texts.insert(v.amendment_digest, a);
                    }
                }
            }
        }
        snapshot
    }

    // These sets only grow within a staged transition. An extra buffered
    // round alone must neither release bytes nor cause a scan of the log.
    fn progress(&self, k: u64) -> (usize, usize, usize, usize) {
        self.state.slots.get(&k).map_or_else(Default::default, |s| {
            (
                s.supported.len(),
                s.valid.len(),
                s.value.run(k).map_or(0, ValueRun::joined_count),
                s.value.stored_binary_coins().len(),
            )
        })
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
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            if !self.too_far_ahead(cont.slot) && !self.exceeds_budget(cont.slot, cont.sender, frame)
            {
                return None;
            }
        }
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
        parsed.verify(key.as_ref())?;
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
        if let Some(cont) = ContRef::read(frame, &self.state.views[0].chain) {
            if self.exceeds_budget(cont.slot, cont.sender, frame)
                && self.speculative_values(cont.slot, cont.round, cont.values())
            {
                return Ok(Vec::new());
            }
        }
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
        self.receive_parsed(frame, checked.bind(frame)?)
    }

    fn receive_parsed(
        &mut self,
        frame: &[u8],
        parsed: ParsedFrame<'_>,
    ) -> Result<Vec<Outbound>, Error> {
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
        self.stage(|engine, checks| {
            if let MessageBody::Check { time, .. } | MessageBody::Accept { time, .. } = msg.body {
                if let Some(previous) = checks.get(&time) {
                    engine.checks.insert(time, previous.clone());
                }
            }
            engine.authenticated(msg, frame)
        })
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
                out = self.slot(k).broadcast.advance(b, action, Some(frame))?;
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
                self.frames.push(frame.to_vec());
                self.advance_prefix(&mut out)?;
            }
            Check { time, pairs } => {
                if !self.record_check(sender, *time, pairs, false)? {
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
                self.frames.push(frame.to_vec());
                self.evaluate_stamp(k, v, &mut out)?;
            }
            _ => {
                out = self.slot(k).value.authenticated(msg, frame)?;
                if self.state.slots[&k].value.stored_messages().is_empty() {
                    return Ok(out);
                }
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

    fn rebuild_from_snapshot(
        &self,
        snapshot: &StoredState,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let (mut engine, mut sends) = Self::from_stored_state_at(
            self.genesis.as_ref().clone(),
            self.signer,
            &[],
            snapshot,
            self.check,
            self.now_ms,
        )?;
        sends.extend(engine.resume_coin_book(self.state.coin_book.clone())?);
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
        let (mut engine, mut out) = Self::recover(genesis, signer, known_keys, stored, check)?;
        loop {
            engine.now_ms = engine.now_ms.max(now_ms);
            // Recovery is unordered. Count distinct frames only after
            // rebuilding all views, questions, approvals and valid values.
            let excess: BTreeSet<_> = (0..engine.frames.len())
                .filter(|&index| !engine.track_frame(index))
                .collect();
            if excess.is_empty() {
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
            drop(engine);
            let (restored, due) = Self::recover(config, signer, &[], &bounded, check)?;
            engine = restored;
            engine.log_revision = 1;
            out.retain(|s| s.recipient.is_none());
            out.extend(due);
        }
    }

    fn recover(
        genesis: GenesisConfig,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored: &StoredState,
        check: CheckCoinKey<'a>,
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
        engine.restore_sync(stored)?;
        for v in rest {
            engine.check_view(v)?;
            engine.state.views.push(Arc::new(v.clone()));
        }
        if stored.stored_coins.contains_key(&0) {
            return Err(Error::WrongSlot);
        }
        if let Some(z) = stored.final_block_z {
            engine.mark_block_final(z, stored.listed_amendments.iter().map(|(&k, &v)| (k, v)))?;
        } else if !stored.listed_amendments.is_empty() {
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
            let parsed = ParsedFrame::parse_run(frame, check)?;
            let msg = engine.verify(parsed)?;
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
            if engine.load(msg, &mut store)? {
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
        for (index, msg) in coins {
            // Our durable COINs still witness decisions for historical key
            // sets. A removal must invalidate buffered peer mail only.
            if msg.sender != engine.owner() && (msg.slot == 0 || engine.coin_support(&msg).is_err())
            {
                engine.frames[index].clear();
                engine.log_revision = 1;
            }
        }
        engine.frames.retain(|f| !f.is_empty());
        engine.activate_slot(engine.lowest_unratified_slot(), &mut out)?;
        engine.relay_pruned_proofs(&mut out)?;
        for (msg, frame) in deferred_proofs {
            if engine.is_proof(&msg) {
                engine.late_proof(&msg, frame)?;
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

    fn load(&mut self, msg: Message, store: &mut StoredVotes) -> Result<bool, Error> {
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
                if !self.record_check(sender, *time, pairs, true)? {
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
