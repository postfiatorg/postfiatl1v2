//! Account and issue settlement for the disposable L1 proof profile.
use super::*;
use postfiat_execution::{
    check_pq_recipient, prepare_pq_account_debit, prepare_pq_line_balance, prepare_pq_native_credit,
};
use postfiat_types::pq_payment::{Chain, Mode, PqPayment, PqPool};
use postfiat_types::{
    AssetDefinition, AssetOrchardEgressPolicyRegistry, VAULT_BRIDGE_BUCKET_STATUS_ACTIVE,
};

use postfiat_privacy_binius::{PaymentStatement, VerifyL1Error};
use postfiat_types::pq_proof_quota::{PqBlockQuota, PqPricingState, PqQuotaError};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Only cryptographic verification can be reused. The ordered-state tests run
// on every use, including a retry on the same thread at another height.
type Cached<T> = (String, [u8; 48], u32, String, T);
pub(super) type Verified = Cached<PaymentStatement>;
const NEGATIVE_CACHE_LIMIT: usize = 1_024;

#[derive(Default)]
struct VerificationCaches {
    verified: Mutex<VecDeque<Verified>>,
    invalid: Mutex<VecDeque<Cached<PqQuotaError>>>,
}

fn verified_cache() -> &'static VerificationCaches {
    static CACHES: std::sync::OnceLock<VerificationCaches> = std::sync::OnceLock::new();
    CACHES.get_or_init(VerificationCaches::default)
}

fn remember<T>(
    cache: &Mutex<VecDeque<Cached<T>>>,
    chain: Chain<'_>,
    entry: Cached<T>,
    limit: usize,
) {
    let mut entries = cache.lock().unwrap_or_else(|e| e.into_inner());
    if !entries.iter().any(|e| matches_key(e, chain, &entry.3)) {
        entries.push_back(entry);
    }
    trim(&mut entries, limit);
}

// Separate verification semaphores so untrusted RPC admission traffic can never
// starve consensus block verification / voting.
static CONSENSUS_VERIFIERS: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static CONSENSUS_SLOT_READY: std::sync::Condvar = std::sync::Condvar::new();
static ADMISSION_VERIFIERS: AtomicUsize = AtomicUsize::new(0);

// The saturation test intentionally holds every admission permit.
#[cfg(test)]
pub(super) static ADMISSION_SLOT_TEST: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PqWorkClass {
    Consensus,
    Admission,
}

pub(super) struct VerificationSlot(PqWorkClass);
impl VerificationSlot {
    pub(super) fn acquire(
        class: PqWorkClass,
        policy: &EffectivePqOperatorPolicy,
    ) -> Result<Self, PqQuotaError> {
        match class {
            PqWorkClass::Consensus => {
                let active = CONSENSUS_VERIFIERS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut active = CONSENSUS_SLOT_READY
                    .wait_while(active, |n| *n >= policy.consensus_max_verifiers as usize)
                    .unwrap_or_else(|e| e.into_inner());
                *active += 1;
            }
            PqWorkClass::Admission => {
                if !policy.admission_enabled {
                    return Err(PqQuotaError::AdmissionVerifierBusy);
                }
                ADMISSION_VERIFIERS
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        (n < policy.admission_max_verifiers as usize).then(|| n + 1)
                    })
                    .map_err(|_| PqQuotaError::AdmissionVerifierBusy)?;
            }
        }
        Ok(Self(class))
    }
}
impl Drop for VerificationSlot {
    fn drop(&mut self) {
        match self.0 {
            PqWorkClass::Consensus => {
                *CONSENSUS_VERIFIERS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) -= 1;
                CONSENSUS_SLOT_READY.notify_one();
            }
            PqWorkClass::Admission => {
                ADMISSION_VERIFIERS.fetch_sub(1, Ordering::Release);
            }
        }
    }
}

pub(super) fn matches_key<T>(entry: &Cached<T>, chain: Chain<'_>, digest: &str) -> bool {
    entry.0 == chain.id
        && entry.1 == chain.genesis
        && entry.2 == chain.protocol
        && entry.3 == digest
}
pub(super) fn trim<T>(entries: &mut VecDeque<T>, limit: usize) {
    while entries.len() > limit {
        entries.pop_front();
    }
}

// Scoped pins survive concurrent FIFO evictions between verification and
// ordered execution. The guard cannot move to a different worker thread.
thread_local! {
 static PINS: std::cell::RefCell<Vec<Verified>>=const{std::cell::RefCell::new(Vec::new())};
 static ADMISSION_START:std::cell::Cell<Option<Instant>>=const{std::cell::Cell::new(None)};
}
pub(super) struct PqPins(Vec<Verified>, std::marker::PhantomData<std::rc::Rc<()>>);
impl Drop for PqPins {
    fn drop(&mut self) {
        PINS.set(std::mem::take(&mut self.0));
    }
}
pub(super) fn pin(entries: Vec<Verified>) -> PqPins {
    PqPins(PINS.replace(entries), std::marker::PhantomData)
}
pub(super) struct AdmissionClock(Option<Instant>);
impl Drop for AdmissionClock {
    fn drop(&mut self) {
        ADMISSION_START.set(self.0);
    }
}
pub(super) fn begin_admission() -> AdmissionClock {
    AdmissionClock(
        ADMISSION_START.replace(Some(ADMISSION_START.get().unwrap_or_else(Instant::now))),
    )
}
pub(super) fn admission_deadline(policy: &EffectivePqOperatorPolicy) -> Instant {
    ADMISSION_START.get().unwrap_or_else(Instant::now)
        + Duration::from_millis(policy.admission_verifier_timeout_ms)
}

#[derive(Debug)]
pub(super) enum ApplyError {
    Rejected(&'static str),
    Local(PqQuotaError),
}
impl From<&'static str> for ApplyError {
    fn from(code: &'static str) -> Self {
        Self::Rejected(code)
    }
}
impl From<PqQuotaError> for ApplyError {
    fn from(e: PqQuotaError) -> Self {
        match e {
            PqQuotaError::Encoding | PqQuotaError::InvalidProof => Self::Rejected(e.code()),
            _ => Self::Local(e),
        }
    }
}
#[cfg(test)]
impl ApplyError {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Rejected(code) => code,
            Self::Local(e) => e.code(),
        }
    }
}

pub(super) fn verify_statement(
    payment: &PqPayment,
    chain: Chain<'_>,
    class: PqWorkClass,
    quota: Option<PqBlockQuota>,
) -> Result<PaymentStatement, PqQuotaError> {
    let digest = payment.digest();
    if let Some(s) = PINS.with_borrow(|entries| {
        entries
            .iter()
            .find(|e| matches_key(e, chain, &digest))
            .map(|e| e.4.clone())
    }) {
        return Ok(s);
    }
    let policy =
        crate::lifecycle_queries::pq_runtime_policy(quota.unwrap_or_default(), quota.is_some())?;
    verify_statement_classified(
        payment,
        chain,
        &AtomicBool::new(false),
        class,
        &policy,
        (class == PqWorkClass::Admission).then(|| admission_deadline(&policy)),
    )
    .map(|(entry, _)| entry.4)
}

pub(super) fn verify_statement_classified(
    payment: &PqPayment,
    chain: Chain<'_>,
    abort: &AtomicBool,
    class: PqWorkClass,
    policy: &EffectivePqOperatorPolicy,
    deadline: Option<Instant>,
) -> Result<(Verified, bool), PqQuotaError> {
    verified_cache().verify(payment, chain, abort, class, policy, || {
        deadline.is_some_and(|d| Instant::now() >= d)
    })
}

impl VerificationCaches {
    fn verify(
        &self,
        payment: &PqPayment,
        chain: Chain<'_>,
        abort: &AtomicBool,
        class: PqWorkClass,
        policy: &EffectivePqOperatorPolicy,
        mut expired: impl FnMut() -> bool,
    ) -> Result<(Verified, bool), PqQuotaError> {
        use PqQuotaError::*;
        if expired() {
            return Err(AdmissionTimeout);
        }
        if class == PqWorkClass::Admission && !policy.admission_enabled {
            return Err(AdmissionVerifierBusy);
        }
        if abort.load(Ordering::Acquire) {
            return Err(LocalUnavailable);
        }
        let digest = payment.digest();
        let limit = policy.cache_entries_limit as usize;
        {
            let mut entries = self.verified.lock().unwrap_or_else(|e| e.into_inner());
            trim(&mut entries, limit);
            if let Some(entry) = entries.iter().find(|e| matches_key(e, chain, &digest)) {
                return Ok((entry.clone(), true));
            }
        }
        {
            let entries = self.invalid.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = entries.iter().find(|e| matches_key(e, chain, &digest)) {
                return Err(entry.4);
            }
        }
        let _slot = VerificationSlot::acquire(class, policy)?;
        if abort.load(Ordering::Acquire) {
            return Err(LocalUnavailable);
        }
        #[cfg(test)]
        PROOF_VERIFICATIONS.with(|n| n.set(n.get() + 1));
        let result =
            postfiat_privacy_binius::verify_l1_abortable_classified(payment, chain, Some(abort));
        self.finish(chain, digest, limit, result, expired)
    }

    fn finish(
        &self,
        chain: Chain<'_>,
        digest: String,
        limit: usize,
        result: Result<PaymentStatement, VerifyL1Error>,
        expired: impl FnOnce() -> bool,
    ) -> Result<(Verified, bool), PqQuotaError> {
        use PqQuotaError::*;
        // Completed verdicts remain reusable even when this admission times out.
        match result {
            Ok(statement) => {
                let entry = (
                    chain.id.to_owned(),
                    chain.genesis,
                    chain.protocol,
                    digest,
                    statement,
                );
                remember(&self.verified, chain, entry.clone(), limit);
                if expired() {
                    return Err(AdmissionTimeout);
                }
                Ok((entry, false))
            }
            Err(error) => {
                let verdict = match error {
                    VerifyL1Error::Encoding => Encoding,
                    VerifyL1Error::InvalidProof | VerifyL1Error::InvalidPublicFlow => InvalidProof,
                    VerifyL1Error::Aborted => {
                        return Err(if expired() {
                            AdmissionTimeout
                        } else {
                            LocalUnavailable
                        })
                    }
                };
                let entry = (
                    chain.id.to_owned(),
                    chain.genesis,
                    chain.protocol,
                    digest,
                    verdict,
                );
                remember(&self.invalid, chain, entry, NEGATIVE_CACHE_LIMIT);
                Err(verdict)
            }
        }
    }
}

pub(super) fn verify_group(
    payments: &[&PqPayment],
    chain: Chain<'_>,
    class: PqWorkClass,
    policy: EffectivePqOperatorPolicy,
    height: u64,
    units: u64,
) -> Result<(PqPins, PqProofLatencyMetrics), PqQuotaError> {
    use PqQuotaError::*;
    let start = Instant::now();
    let deadline = (class == PqWorkClass::Admission).then(|| admission_deadline(&policy));
    let abort = AtomicBool::new(false);
    let mut seen = std::collections::BTreeSet::new();
    let distinct: Vec<_> = payments
        .iter()
        .copied()
        .filter(|p| seen.insert(p.digest()))
        .collect();
    let workers = match class {
        PqWorkClass::Consensus => policy.consensus_max_verifiers,
        PqWorkClass::Admission => policy.admission_max_verifiers,
    }
    .min(distinct.len() as u64) as usize;
    let mut metrics = PqProofLatencyMetrics {
        height,
        units,
        proofs: payments.len() as u64,
        workers: workers as u64,
        ..Default::default()
    };
    let results = std::thread::scope(|scope| {
        let (send, recv) = std::sync::mpsc::channel();
        let mut results = vec![Err(LocalUnavailable); distinct.len()];

        // A large candidate may span several waves of the same bounded pool.
        // Never require simultaneous permits for every proof in the batch.
        for worker in 0..workers {
            let jobs = &distinct;
            let tx = send.clone();
            let cancel = &abort;

            std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    for index in (worker..jobs.len()).step_by(workers) {
                        let p = jobs[index];
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            verify_statement_classified(p, chain, cancel, class, &policy, deadline)
                        }))
                        .unwrap_or(Err(LocalUnavailable));
                        let definite = matches!(result, Err(InvalidProof | Encoding));
                        let _ = tx.send((index, result));
                        if definite {
                            cancel.store(true, Ordering::Release);
                        }
                    }
                })
                .map_err(|_| LocalUnavailable)?;
        }
        drop(send);
        let mut warned = false;
        for _ in 0..results.len() {
            let threshold = deadline
                .unwrap_or(start + Duration::from_millis(policy.consensus_watchdog_warn_ms));
            let item = if warned {
                recv.recv().map_err(|_| LocalUnavailable)?
            } else {
                match recv.recv_timeout(threshold.saturating_duration_since(Instant::now())) {
                    Ok(item) => item,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) if deadline.is_some() => {
                        abort.store(true, Ordering::Release);
                        return Err(AdmissionTimeout);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        warned = true;
                        metrics.elapsed_ms = start.elapsed().as_millis() as u64;
                        if let Some(alert) = pq_consensus_watchdog_alert(&policy, metrics) {
                            eprintln!("pq_consensus_watchdog {}", serde_json::json!(alert));
                        }
                        recv.recv().map_err(|_| LocalUnavailable)?
                    }
                    Err(_) => return Err(LocalUnavailable),
                }
            };
            if matches!(item.1, Ok((_, true))) {
                metrics.cache_hits += 1
            }
            results[item.0] = item.1;
        }
        Ok(results)
    })?;
    metrics.elapsed_ms = start.elapsed().as_millis() as u64;
    if deadline.is_some_and(|d| Instant::now() >= d) {
        return Err(AdmissionTimeout);
    }
    if let Some(e) = group_failure(results.iter().filter_map(|r| r.as_ref().err().copied())) {
        return Err(e);
    }
    Ok((
        pin(results
            .into_iter()
            .flatten()
            .map(|(entry, _)| entry)
            .collect()),
        metrics,
    ))
}

pub(super) fn group_failure(
    errors: impl IntoIterator<Item = PqQuotaError>,
) -> Option<PqQuotaError> {
    let mut local = None;
    for e in errors {
        if matches!(e, PqQuotaError::Encoding | PqQuotaError::InvalidProof) {
            return Some(e);
        }
        local.get_or_insert(e);
    }
    local
}
#[cfg(test)]
pub(super) fn clear_verified() {
    verified_cache()
        .invalid
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    verified_cache()
        .verified
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

#[cfg(test)]
thread_local! {
    static PROOF_VERIFICATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Uncached proof verifications on this thread.
#[cfg(test)]
pub(super) fn proof_verifications() -> u64 {
    PROOF_VERIFICATIONS.with(std::cell::Cell::get)
}

fn enabled_issue<'a>(
    ledger: &'a LedgerState,
    genesis: &Genesis,
    governance: &GovernanceState,
    policies: &AssetOrchardEgressPolicyRegistry,
    height: u64,
    asset_id: &str,
    reserve: u64,
) -> Result<&'a AssetDefinition, &'static str> {
    if asset_id != postfiat_types::PQ_REHEARSAL_ISSUE {
        return Err("pq_issue_disabled");
    }
    let asset = ledger
        .asset_definition(asset_id)
        .ok_or("pq_issue_disabled")?;
    let family = ledger
        .asset_definition(&asset.asset_family_id)
        .ok_or("pq_issue_family")?;
    if !family.asset_family_id.is_empty()
        || asset.source_series_id != asset_id
        || asset.issuer != family.issuer
        || asset.precision != family.precision
        || asset.requires_authorization != family.requires_authorization
        || asset.freeze_enabled != family.freeze_enabled
        || asset.clawback_enabled != family.clawback_enabled
    {
        return Err("pq_issue_family");
    }
    if policies.record_at(asset_id, height).is_some()
        || policies.record_at(&family.asset_id, height).is_some()
        || policies.activated_at(height)
    {
        return Err("pq_unsupported_disclosure");
    }
    if ledger
        .nav_asset(&family.asset_id)
        .is_none_or(|nav| nav.halted || nav.issuer != asset.issuer)
    {
        return Err("pq_issue_halted");
    }
    let (policy_hash, _) = governance
        .active_vault_bridge_route_policy_hash(&family.asset_id, height)
        .map_err(|_| "pq_route_inactive")?;
    let route = governance
        .authorized_vault_bridge_route_profile(&family.asset_id, &policy_hash)
        .map_err(|_| "pq_route_inactive")?;
    if route.authorized_height > height
        || crate::execution_actions::validate_vault_bridge_route_profile_against_ledger(
            ledger,
            &route.profile,
            &policy_hash,
        )
        .is_err()
    {
        return Err("pq_route_inactive");
    }
    let bucket = ledger
        .vault_bridge_bucket(&asset.source_bucket_id)
        .ok_or("pq_issue_backing")?;
    if bucket.policy_hash != policy_hash
        || bucket.status != VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
        || bucket.validate().is_err()
        || bucket.outstanding_vault_bridge_atoms < reserve
        || route
            .profile
            .bucket_source_series_id(&genesis.chain_id, bucket)
            .as_deref()
            != Ok(asset_id)
    {
        return Err("pq_issue_backing");
    }
    Ok(asset)
}

/// The activation check precedes this lookup at both block admission and settlement.
pub(super) fn fee_terms(
    governance: &GovernanceState,
    terms: &postfiat_types::pq_payment::Terms,
    inner_fee: u64,
    height: u64,
) -> Result<(u64, u64), &'static str> {
    let pft_minimum = MIN_TRANSFER_FEE.max(postfiat_types::PQ_REHEARSAL_MIN_FEE);
    if terms.asset == [0; 48] {
        return Ok((inner_fee, pft_minimum));
    }
    let id = bytes_to_hex(&terms.asset);
    if terms.mode == Mode::Shield {
        if id != postfiat_types::PQ_REHEARSAL_ISSUE
            && id != postfiat_types::PQ_ARCHIVE_FIXTURE_ISSUE
        {
            return Err("pq_issue_disabled");
        }
        return Ok((terms.public_fee, pft_minimum));
    }
    let required = governance
        .pq_issued_fee_for_mode(&id, height, terms.mode)
        .ok_or("pq_fee_unconfigured")?;
    if inner_fee != required {
        return Err("pq_fee_mismatch");
    }
    Ok((inner_fee, required))
}

/// Only the ratified governance batch calls this transfer. All recipient and
/// backing checks precede both writes, just as they do for a public exit.
pub(super) fn withdraw_fees(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    recipient: &str,
    amount: u64,
    height: u64,
) -> Result<(), &'static str> {
    let digest = genesis_hash(genesis);
    if !postfiat_types::pq_rehearsal_domain(&genesis.chain_id, &digest)
        || !governance.pq_rehearsal_active(
            &genesis.chain_id,
            &digest,
            genesis.protocol_version,
            height,
        )
    {
        return Err("pq_settlement_inactive");
    }
    let id = postfiat_types::PQ_REHEARSAL_ISSUE;
    let held = ledger
        .collected_private_fees
        .get(id)
        .copied()
        .ok_or("pq_fee_balance")?;
    let remaining = held.checked_sub(amount).ok_or("pq_fee_balance")?;
    let compatibility =
        crate::execution_actions::asset_execution_compatibility_for_genesis_and_governance(
            genesis, governance,
        );
    if !compatibility.pfusdc_source_series_active(height) {
        return Err("pq_issue_disabled");
    }
    let asset = enabled_issue(
        ledger,
        genesis,
        governance,
        &governance.asset_orchard_egress_policy_registry(),
        height,
        id,
        held,
    )?;
    check_pq_recipient(genesis, ledger, recipient, height, compatibility)?;
    let (index, balance) = prepare_pq_line_balance(ledger, asset, recipient, amount, true)?;
    ledger.trustlines[index].balance = balance;
    if remaining == 0 {
        ledger.collected_private_fees.remove(id);
    } else {
        ledger
            .collected_private_fees
            .insert(id.to_owned(), remaining);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn apply(
    genesis: &Genesis,
    genesis_digest: &str,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    payment: &PqPayment,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    governance: &GovernanceState,
    policies: &AssetOrchardEgressPolicyRegistry,
) -> Result<Receipt, &'static str> {
    apply_for_class(
        genesis,
        genesis_digest,
        ledger,
        shielded,
        payment,
        height,
        compatibility,
        governance,
        policies,
        PqWorkClass::Consensus,
    )
    .map_err(ApplyError::code)
}

pub(super) fn apply_for_class(
    genesis: &Genesis,
    genesis_digest: &str,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    payment: &PqPayment,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    governance: &GovernanceState,
    policies: &AssetOrchardEgressPolicyRegistry,
    class: PqWorkClass,
) -> Result<Receipt, ApplyError> {
    let pricing = postfiat_execution::pq_proof_quota::recover_pq_pricing(
        genesis,
        genesis_digest,
        governance,
        shielded,
        height,
    )?;
    apply_with_pricing(
        genesis,
        genesis_digest,
        ledger,
        shielded,
        payment,
        height,
        compatibility,
        governance,
        policies,
        pricing.as_ref(),
        class,
    )
}

pub(super) fn fee_terms_with_pricing(
    governance: &GovernanceState,
    terms: &postfiat_types::pq_payment::Terms,
    inner_fee: u64,
    height: u64,
    pricing: Option<&PqPricingState>,
) -> Result<(u64, u64), &'static str> {
    if pricing.is_none() {
        return fee_terms(governance, terms, inner_fee, height);
    }
    postfiat_execution::pq_proof_quota::check_pq_fee_terms_v1(
        governance, terms, inner_fee, height, pricing, false,
    )
    .map_err(|e| e.code())
}

/// The proof-bound fee moves from the pool to the existing collector.
/// Validate the total required backing both before and after settlement.
pub(super) fn issued_fee_custody(
    held: u64,
    paid: u64,
    old_reserve: u64,
    new_reserve: u64,
) -> Result<(u64, u64), &'static str> {
    let next_held = held.checked_add(paid).ok_or("pq_fee_balance")?;
    let before = old_reserve.checked_add(held).ok_or("pq_issue_backing")?;
    let after = new_reserve
        .checked_add(next_held)
        .ok_or("pq_issue_backing")?;
    Ok((next_held, before.max(after)))
}

pub(super) fn apply_with_pricing(
    genesis: &Genesis,
    genesis_digest: &str,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    payment: &PqPayment,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    governance: &GovernanceState,
    policies: &AssetOrchardEgressPolicyRegistry,
    pricing: Option<&PqPricingState>,
    class: PqWorkClass,
) -> Result<Receipt, ApplyError> {
    let (terms, _, inner) = payment.parts().map_err(|_| "pq_encoding")?;
    if !postfiat_types::pq_rehearsal_domain(&genesis.chain_id, genesis_digest) {
        return Err("pq_settlement_inactive".into());
    }
    governance.pq_rehearsal_mode_allowed(
        &genesis.chain_id,
        genesis_digest,
        genesis.protocol_version,
        height,
        terms.mode,
    )?;
    let chain = Chain {
        id: &genesis.chain_id,
        genesis: hex_to_bytes(genesis_digest)
            .map_err(|_| "pq_genesis")?
            .try_into()
            .map_err(|_| "pq_genesis")?,
        protocol: genesis.protocol_version,
    };
    let empty = PqPool::default();
    let pool = shielded.pq_pool_v1.as_ref().unwrap_or(&empty);
    let quota = governance
        .pq_quota_active_at(chain.id, genesis_digest, chain.protocol, height)
        .then(|| governance.pq_block_quota_at(chain.id, genesis_digest, chain.protocol, height))
        .transpose()?;
    let v1_fee = if postfiat_types::fee_schedule_v1_activation_height(genesis, governance)
        .is_some_and(|start| height >= start)
    {
        Some(postfiat_execution::pq_proof_quota::check_pq_fee_at_height(
            genesis, governance, payment, height, pricing,
        )?)
    } else {
        None
    };
    let (next, receipt) =
        pq_pool_state::prepare_pair_for_class(pool, payment, chain, height, class, quota)?;
    let pair = next.pending.back().ok_or("pq_missing_pair")?;
    let native = terms.asset == [0; 48];
    let (fee, base_minimum) = match v1_fee {
        Some(fees) => fees,
        None => fee_terms_with_pricing(governance, &terms, pair.fee, height, pricing)?,
    };
    let issued_spend = !native && terms.mode != Mode::Shield;
    let mut collector = None;
    let payer = terms
        .account
        .as_ref()
        .map(|auth| prepare_pq_account_debit(ledger, auth, if native { pair.mint } else { fee }))
        .transpose()?;
    let recipient = if terms.mode == Mode::Exit {
        let address = format!("pf{}", bytes_to_hex(&inner[84..104]));
        check_pq_recipient(genesis, ledger, &address, height, compatibility)?;
        Some(address)
    } else {
        None
    };
    let mut line = None;
    let mut credit = None;
    let mut creation_fee = 0;
    if native {
        if let Some(address) = &recipient {
            let (account, expansion) = prepare_pq_native_credit(ledger, address, pair.exit)?;
            credit = Some(account);
            creation_fee = expansion;
        }
    } else {
        if !compatibility.pfusdc_source_series_active(height) {
            return Err("pq_issue_disabled".into());
        }
        let held = ledger
            .collected_private_fees
            .get(&pair.asset)
            .copied()
            .unwrap_or(0);
        let previous_reserve = pool
            .head
            .assets
            .get(&pair.asset)
            .map_or(0, |asset| asset.reserve);
        let (next_held, required_backing) = issued_fee_custody(
            held,
            pair.fee,
            previous_reserve,
            next.head.assets[&pair.asset].reserve,
        )?;
        let asset = enabled_issue(
            ledger,
            genesis,
            governance,
            policies,
            height,
            &pair.asset,
            required_backing,
        )?;
        if issued_spend {
            collector = Some((pair.asset.clone(), next_held));
        }
        line = match terms.mode {
            Mode::Shield => Some(prepare_pq_line_balance(
                ledger,
                asset,
                &payer.as_ref().ok_or("pq_missing_source")?.address,
                pair.mint,
                false,
            )?),
            Mode::Exit => Some(prepare_pq_line_balance(
                ledger,
                asset,
                recipient.as_deref().ok_or("pq_missing_recipient")?,
                pair.exit,
                true,
            )?),
            Mode::Internal => None,
        };
    }
    let minimum = base_minimum
        .checked_add(creation_fee)
        .ok_or("pq_minimum_fee")?;
    if fee < minimum {
        return Err("pq_minimum_fee".into());
    }
    // These receipt fields feed chain-wide PFT totals. The pair records the asset fee.
    let (pft_fee, pft_minimum) = if issued_spend { (0, 0) } else { (fee, minimum) };
    let receipt = receipt.with_fee_policy_and_state_expansion(
        pft_fee,
        pft_fee,
        pft_minimum,
        ACCOUNT_RESERVE,
        creation_fee,
    );

    for account in [payer, credit].into_iter().flatten() {
        let slot = ledger.ensure_account(&account.address);
        *slot = account;
    }
    if let Some((index, balance)) = line {
        ledger.trustlines[index].balance = balance;
    }
    if let Some((asset, balance)) = collector {
        ledger.collected_private_fees.insert(asset, balance);
    }
    shielded.pq_pool_v1 = Some(next);
    Ok(receipt)
}

#[cfg(test)]
mod pq_cache_tests {
    use super::*;
    use PqQuotaError::*;

    fn chain() -> Chain<'static> {
        Chain {
            id: postfiat_types::PQ_REHEARSAL_CHAIN_ID,
            genesis: hex_to_bytes(postfiat_types::PQ_REHEARSAL_GENESIS_HASH)
                .unwrap()
                .try_into()
                .unwrap(),
            protocol: 1,
        }
    }

    fn payment() -> PqPayment {
        PqPayment::from_bytes(
            include_bytes!("../../../tools/pft-binius-shielded-pq/l1-vectors/pft-pay.bin").to_vec(),
        )
        .unwrap()
    }

    #[test]
    fn deadline_after_verification_preserves_retry_and_local_failures_do_not_poison_it() {
        let _guard = ADMISSION_SLOT_TEST.lock().unwrap();
        let before = proof_verifications();
        let cache = VerificationCaches::default();
        let policy =
            resolve_pq_operator_policy(8, PqBlockQuota::default(), Default::default()).unwrap();
        let good = payment();
        let abort = AtomicBool::new(false);
        let run = |expired: &mut dyn FnMut() -> bool| {
            cache.verify(
                &good,
                chain(),
                &abort,
                PqWorkClass::Admission,
                &policy,
                expired,
            )
        };
        assert_eq!(run(&mut || true).err(), Some(AdmissionTimeout));
        abort.store(true, Ordering::Release);
        assert_eq!(run(&mut || false).err(), Some(LocalUnavailable));
        for (expired, expected) in [(true, AdmissionTimeout), (false, LocalUnavailable)] {
            let result = postfiat_privacy_binius::verify_l1_abortable_classified(
                &good,
                chain(),
                Some(&abort),
            );
            assert_eq!(
                cache
                    .finish(chain(), good.digest(), 1, result, || expired)
                    .err(),
                Some(expected)
            );
        }
        assert!(cache.invalid.lock().unwrap().is_empty());
        assert_eq!(proof_verifications() - before, 0);
        abort.store(false, Ordering::Release);
        // Advance the admission clock between the preflight and completed verdict.
        assert_eq!(
            run(&mut || proof_verifications() != before).err(),
            Some(AdmissionTimeout)
        );
        assert_eq!(proof_verifications() - before, 1);
        assert!(run(&mut || false).unwrap().1);
        assert_eq!(proof_verifications() - before, 1);
    }

    #[test]
    fn stateless_rejections_are_cached_by_domain_and_evicted_in_fifo_order() {
        let before = proof_verifications();
        let cache = VerificationCaches::default();
        let policy =
            resolve_pq_operator_policy(8, PqBlockQuota::default(), Default::default()).unwrap();
        let run = |payment: &PqPayment, chain| {
            cache
                .verify(
                    payment,
                    chain,
                    &AtomicBool::new(false),
                    PqWorkClass::Consensus,
                    &policy,
                    || false,
                )
                .err()
        };
        let mut bytes = payment().bytes().to_vec();
        bytes[72 + 7548] ^= 1;
        let bad = PqPayment::from_bytes(bytes.clone()).unwrap();
        bytes.truncate(72 + 14171);
        bytes[72 + 14166..72 + 14170].copy_from_slice(&1u32.to_le_bytes());
        let malformed = PqPayment::from_bytes(bytes).unwrap();
        for (p, expected) in [(&bad, InvalidProof), (&malformed, Encoding)] {
            let before = proof_verifications();
            assert_eq!(run(p, chain()), Some(expected));
            assert_eq!(run(p, chain()), Some(expected));
            assert_eq!(proof_verifications() - before, 1);
        }
        for domain in [
            Chain {
                id: "other",
                ..chain()
            },
            Chain {
                genesis: [0; 48],
                ..chain()
            },
            Chain {
                protocol: 2,
                ..chain()
            },
        ] {
            assert_eq!(run(&malformed, domain), Some(Encoding));
        }
        assert_eq!(proof_verifications() - before, 5);
        for i in 5..1024 {
            assert_eq!(
                cache
                    .finish(
                        chain(),
                        i.to_string(),
                        1,
                        Err(VerifyL1Error::Encoding),
                        || false
                    )
                    .err(),
                Some(Encoding)
            );
        }
        assert_eq!(cache.invalid.lock().unwrap().len(), 1024);
        assert_eq!(run(&bad, chain()), Some(InvalidProof));
        assert_eq!(proof_verifications() - before, 5);
        assert_eq!(
            run(
                &malformed,
                Chain {
                    protocol: 3,
                    ..chain()
                }
            ),
            Some(Encoding)
        );
        assert_eq!(cache.invalid.lock().unwrap().len(), 1024);
        assert_eq!(run(&malformed, chain()), Some(Encoding));
        assert_eq!(proof_verifications() - before, 6);
        assert_eq!(run(&bad, chain()), Some(InvalidProof));
        assert_eq!(proof_verifications() - before, 7);
    }
}
