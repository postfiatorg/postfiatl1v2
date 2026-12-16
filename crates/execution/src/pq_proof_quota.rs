//! Deterministic quota checks and memoized recovery from authenticated payment pages.
use crate::{
    destination_address_rejection_for_genesis, FEE_COLLECTOR_ADDRESS, MIN_TRANSFER_FEE,
    TRANSFER_ACCOUNT_CREATION_FEE,
};
use postfiat_crypto_provider::bytes_to_hex;
use postfiat_types::{
    pq_payment::{Mode, Terms},
    pq_proof_quota::*,
    Genesis, GovernanceState, ShieldedAction, ShieldedActionBatch, PQ_REHEARSAL_ISSUE,
};
use PqQuotaError::*;

pub struct PqValidationView<'a> {
    pub genesis: &'a Genesis,
    pub genesis_hash: &'a str,
    pub governance: &'a GovernanceState,
    pub candidate_height: u64,
    pub active_validator_count: u64,
    pub effects_encoded_bytes: u64,
    pub anchored_effects_work: u64,
    pub account_work_limit: u64,
    pub pricing_state: Option<&'a PqPricingState>,
}

pub fn check_pq_block_v1(
    view: &PqValidationView<'_>,
    batches: &[ShieldedActionBatch],
) -> Result<PqBlockMeter, PqQuotaError> {
    if !batches
        .iter()
        .flat_map(|b| &b.actions)
        .any(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
    {
        return Ok(PqBlockMeter::default());
    }
    let [batch] = batches else {
        return Err(MultipleBatches);
    };
    if !batch.atomic {
        return Err(AtomicBatchRequired);
    }
    if !batch
        .actions
        .iter()
        .all(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
    {
        return Err(MixedBatch);
    }
    let chain = &view.genesis.chain_id;
    let digest = view.genesis_hash;
    let protocol = view.genesis.protocol_version;
    let gov = view.governance;
    let h = view.candidate_height;
    let quota = gov.pq_block_quota_at(chain, digest, protocol, h)?;
    let count = u64::try_from(batch.actions.len()).map_err(|_| MeterOverflow)?;
    let schedule = postfiat_types::fee_schedule_v1_activation_height(view.genesis, gov)
        .is_some_and(|start| h >= start);
    if schedule && count > postfiat_types::FEE_V1_PQ_MAX_PROOFS_PER_BLOCK {
        return Err(BlockLimit);
    }
    if !(1..=quota.max_pq_proofs_per_block).contains(&count) {
        return Err(BlockLimit);
    }
    if batch.batch_id != atomic_batch_id(chain, digest, protocol, &batch.actions)? {
        return Err(BatchId);
    }
    if !postfiat_types::pq_rehearsal_domain(chain, digest)
        || gov
            .shielded_atomic_batch_activation_height()
            .is_none_or(|a| a > h)
    {
        return Err(SettlementInactive);
    }
    let mut meter = PqBlockMeter::default();
    let mut batch_bytes = 8u64;
    for action in &batch.actions {
        let ShieldedAction::PqPaymentV1(payment) = action else {
            return Err(MixedBatch);
        };
        let (terms, _, inner) = payment.parts().map_err(|_| Encoding)?;
        gov.pq_rehearsal_mode_allowed(chain, digest, protocol, h, terms.mode)
            .map_err(|e| {
                if e == "pq_exit_frozen" {
                    ExitFrozen
                } else {
                    SettlementInactive
                }
            })?;
        if terms.mode == Mode::Exit {
            let address = format!("pf{}", bytes_to_hex(&inner[84..104]));
            if address == FEE_COLLECTOR_ADDRESS
                || destination_address_rejection_for_genesis(view.genesis, &[("pq_exit", &address)])
                    .is_some()
            {
                return Err(RecipientPolicy);
            }
        }
        meter.charge(terms.mode, archive_charge(batch, payment)?, quota)?;
        let pricing = pricing_for_candidate(gov, chain, digest, protocol, h, view.pricing_state)?;
        // Destination creation is assessed after applying earlier account effects.
        check_pq_fee_at_height(view.genesis, gov, payment, h, pricing.as_ref())?;
        let body = u64::try_from(payment.bytes().len()).map_err(|_| MeterOverflow)?;
        batch_bytes = batch_bytes
            .checked_add(4)
            .and_then(|n| n.checked_add(body))
            .ok_or(MeterOverflow)?;
    }
    meter.transport_bytes = check_transport_budget(
        batch_bytes,
        view.effects_encoded_bytes,
        view.active_validator_count,
    )?;
    if view
        .anchored_effects_work
        .checked_add(meter.account_units)
        .ok_or(MeterOverflow)?
        > view.account_work_limit
    {
        return Err(AccountBudget);
    }
    Ok(meter)
}

fn pricing_for_candidate(
    gov: &GovernanceState,
    chain: &str,
    hash: &str,
    protocol: u32,
    h: u64,
    parent: Option<&PqPricingState>,
) -> Result<Option<PqPricingState>, PqQuotaError> {
    let Some(start) = gov
        .pq_congestion_pricing_v1_activation_height(chain, hash, protocol)
        .filter(|start| *start <= h)
    else {
        return Ok(None);
    };
    if h == start {
        let initial = PqPricingState::initial(h);
        if parent.is_some_and(|s| *s != initial) {
            return Err(LocalUnavailable);
        }
        return Ok(Some(initial));
    }
    let state = parent.ok_or(LocalUnavailable)?;
    if state.activation_height != start
        || state.epoch_start != h - (h - start) % PQ_FEE_EPOCH_BLOCKS
    {
        return Err(LocalUnavailable);
    }
    Ok(Some(*state))
}

pub fn effective_pq_fee_requirements_v1(
    gov: &GovernanceState,
    h: u64,
    pricing: Option<&PqPricingState>,
    scheduled: Option<u64>,
) -> Result<PqFeeQuote, PqQuotaError> {
    let initial = PqPricingState::initial(h);
    let state = pricing.unwrap_or(&initial);
    let pft = |mode| {
        Some(
            scale_fee_bps(
                MIN_TRANSFER_FEE.max(postfiat_types::PQ_REHEARSAL_MIN_FEE),
                state.effective_multiplier_bps(h, mode),
            )
            .to_string(),
        )
    };
    let issued = |mode| {
        let mut fees = Vec::new();
        if let Some(base) = gov.pq_issued_fee_for_mode(PQ_REHEARSAL_ISSUE, h, mode) {
            for m in state.accepted_multipliers_bps(h, mode) {
                fees.push(scale_fee_bps(base, m).to_string())
            }
            fees.dedup();
        }
        fees
    };
    let internal = issued(Mode::Internal);
    let exit = issued(Mode::Exit);
    Ok(PqFeeQuote {
        pq_fee_multiplier_bps: state.current_multiplier_bps,
        previous_multiplier_bps: state.previous_multiplier_bps,
        next_fee_epoch_height: match pricing {
            Some(s) => Some(
                s.epoch_start
                    .checked_add(PQ_FEE_EPOCH_BLOCKS)
                    .ok_or(MeterOverflow)?,
            ),
            None => scheduled,
        },
        grace_blocks_remaining: state.grace_blocks_remaining(h),
        effective_min_pft_fee: PqModeFeeQuote {
            internal: pft(Mode::Internal),
            shield: pft(Mode::Shield),
            exit: pft(Mode::Exit),
        },
        effective_issued_fee: PqModeFeeQuote {
            internal: internal.first().cloned(),
            shield: None,
            exit: exit.first().cloned(),
        },
        issued_series_id: (!internal.is_empty() || !exit.is_empty())
            .then(|| PQ_REHEARSAL_ISSUE.to_owned()),
        creation_fee: TRANSFER_ACCOUNT_CREATION_FEE.to_string(),
        accepted_issued_fees: PqModeFeeQuote {
            internal,
            shield: vec![],
            exit,
        },
    })
}

/// Parse the single proof envelope and check its fee before Binius verification.
/// Destination creation is still charged against sequential pre-transaction state.
pub fn check_pq_fee_at_height(
    genesis: &Genesis,
    gov: &GovernanceState,
    payment: &postfiat_types::pq_payment::PqPayment,
    h: u64,
    pricing: Option<&PqPricingState>,
) -> Result<(u64, u64), PqQuotaError> {
    let (terms, _, inner) = payment.parts().map_err(|_| Encoding)?;
    let inner_fee = u64::from_le_bytes(
        inner
            .get(104..112)
            .ok_or(Encoding)?
            .try_into()
            .map_err(|_| Encoding)?,
    );
    let (paid, legacy) = check_pq_fee_terms_v1(gov, &terms, inner_fee, h, pricing, false)?;
    if postfiat_types::fee_schedule_v1_activation_height(genesis, gov).is_none_or(|a| h < a) {
        return Ok((paid, legacy));
    }
    let minimum = pq_minimum_v1(terms.mode, h, pricing, payment.bytes().len() as u64)?;
    if paid < minimum {
        return Err(MinimumFee);
    }
    Ok((paid, minimum))
}

fn pq_minimum_v1(
    mode: Mode,
    height: u64,
    pricing: Option<&PqPricingState>,
    bytes: u64,
) -> Result<u64, PqQuotaError> {
    use crate::fee_schedule_v1::{minimum_fee_v1, TxFamily, TxMetrics};
    let initial = PqPricingState::initial(height);
    minimum_fee_v1(&TxMetrics {
        proof_count: 1,
        pq_multiplier_bps: pricing
            .unwrap_or(&initial)
            .effective_multiplier_bps(height, mode),
        ..TxMetrics::new(TxFamily::PqBiniusShielded, bytes)
    })
    .ok_or(MeterOverflow)
}

/// Returns the actual paid fee and required minimum, in the payment's fee asset.
pub fn check_pq_fee_terms_v1(
    gov: &GovernanceState,
    terms: &Terms,
    inner_fee: u64,
    h: u64,
    pricing: Option<&PqPricingState>,
    new_destination: bool,
) -> Result<(u64, u64), PqQuotaError> {
    let default = PqPricingState::initial(h);
    let state = pricing.unwrap_or(&default);
    let issued = terms.asset != [0; 48];
    if issued {
        let id = bytes_to_hex(&terms.asset);
        if id != PQ_REHEARSAL_ISSUE
            && !(pricing.is_none()
                && terms.mode == Mode::Shield
                && id == postfiat_types::PQ_ARCHIVE_FIXTURE_ISSUE)
        {
            return Err(IssueDisabled);
        }
        if terms.mode != Mode::Shield {
            let base = gov
                .pq_issued_fee_for_mode(&id, h, terms.mode)
                .ok_or(FeeUnconfigured)?;
            if !state
                .accepted_multipliers_bps(h, terms.mode)
                .into_iter()
                .any(|m| scale_fee_bps(base, m) == inner_fee)
            {
                return Err(FeeMismatch);
            }
            return Ok((inner_fee, inner_fee));
        }
        if inner_fee != 0 {
            return Err(Encoding);
        }
    }
    let paid = if issued { terms.public_fee } else { inner_fee };
    let mut min = scale_fee_bps(
        MIN_TRANSFER_FEE.max(postfiat_types::PQ_REHEARSAL_MIN_FEE),
        state.effective_multiplier_bps(h, terms.mode),
    );
    if new_destination && !issued && terms.mode == Mode::Exit {
        min = min
            .checked_add(TRANSFER_ACCOUNT_CREATION_FEE)
            .ok_or(MinimumFee)?;
    }
    if paid < min {
        return Err(MinimumFee);
    }
    Ok((paid, min))
}

pub fn advance_pq_pricing_for_accepted_block(
    parent_pricing: Option<&PqPricingState>,
    genesis: &Genesis,
    genesis_hash_hex: &str,
    governance: &GovernanceState,
    height: u64,
    accepted_pq_meter: &PqBlockMeter,
    inner_post_state_root: &str,
) -> Result<(Option<PqPricingState>, String), PqQuotaError> {
    let chain = &genesis.chain_id;
    let protocol = genesis.protocol_version;
    let Some(mut next) = pricing_for_candidate(
        governance,
        chain,
        genesis_hash_hex,
        protocol,
        height,
        parent_pricing,
    )?
    else {
        return Ok((None, inner_post_state_root.to_owned()));
    };
    // The authenticated target is also a cursor within this epoch. A stale
    // checkpoint, gap or second application of a height must not advance it.
    // Use each historical limit, including a possible mid-epoch change.
    let schedule = governance.pq_quota_schedule(chain, genesis_hash_hex, protocol)?;
    let quota_at = |h| schedule[schedule.partition_point(|(due, _)| *due <= h) - 1].1;
    let expected_target = (next.epoch_start..height).try_fold(0u64, |total, h| {
        let quota = quota_at(h);
        total
            .checked_add(quota.max_pq_verify_units_per_block / 2)
            .ok_or(MeterOverflow)
    })?;
    if next.epoch_target_units != expected_target {
        return Err(LocalUnavailable);
    }
    let quota = quota_at(height);
    next.apply_accepted_block(height, quota, accepted_pq_meter.pq_verify_units)?;
    Ok((
        Some(next),
        next.wrap_post_state_root(inner_post_state_root)?,
    ))
}

pub fn verify_pq_pricing_checkpoint(
    checkpoint_state: &PqPricingState,
    checkpoint_inner_root: &str,
    checkpoint_committed_root: &str,
) -> Result<(), PqQuotaError> {
    checkpoint_state.verify_post_state_root(checkpoint_inner_root, checkpoint_committed_root)
}

use postfiat_types::pq_payment::PqIndexes;
use std::{collections::VecDeque, sync::Mutex};

#[derive(PartialEq, Eq)]
struct PricingHistory {
    chain: String,
    genesis: String,
    protocol: u32,
    start: u64,
    schedule: String,
}
struct PricingCheckpoint {
    history: PricingHistory,
    pairs: u64,
    last_page: String,
    height: u64,
    state: PqPricingState,
}

impl PricingCheckpoint {
    fn covers_prefix(&self, indexes: Option<&PqIndexes>, pairs: u64, last_page: &str) -> bool {
        if self.pairs == pairs {
            return self.last_page == last_page;
        }
        // A page digest commits to its parent and height. Reuse the prior
        // head only if every new page is outside the cached interval.
        let Some(index) = indexes else { return false };
        self.pairs < pairs
            && pairs - self.pairs <= PQ_QUOTA_MAX_PROOFS
            && (self.pairs == 0 || index.page_at(self.pairs - 1) == Some(self.last_page.as_str()))
            && (self.pairs..pairs)
                .all(|i| index.payment_height_at(i).is_some_and(|h| h >= self.height))
    }
}

const CACHE_LIMIT: usize = 32;
static PRICING_CACHE: Mutex<VecDeque<PricingCheckpoint>> = Mutex::new(VecDeque::new());

/// Rebuild the authenticated parent tuple without extending historical state
/// formats. Page hydration reconstructs the per-height index on cold reads.
pub fn recover_pq_pricing(
    genesis: &Genesis,
    hash: &str,
    gov: &GovernanceState,
    shielded: &postfiat_types::ShieldedState,
    candidate: u64,
) -> Result<Option<PqPricingState>, PqQuotaError> {
    let chain = &genesis.chain_id;
    let protocol = genesis.protocol_version;
    let Some(start) = gov
        .pq_congestion_pricing_v1_activation_height(chain, hash, protocol)
        .filter(|s| *s <= candidate)
    else {
        return Ok(None);
    };
    // Validate before any cache hit or idle skip, even at activation.
    if !gov.pq_quota_active_at(chain, hash, protocol, start) {
        return Err(LocalUnavailable);
    }
    let schedule = gov.pq_quota_schedule(chain, hash, protocol)?;
    let mut bytes = Vec::with_capacity(schedule.len() * 24);
    for (height, quota) in &schedule {
        bytes.extend(height.to_le_bytes());
        bytes.extend(quota.max_pq_proofs_per_block.to_le_bytes());
        bytes.extend(quota.max_pq_verify_units_per_block.to_le_bytes());
    }
    let history = PricingHistory {
        chain: chain.clone(),
        genesis: hash.into(),
        protocol,
        start,
        schedule: postfiat_crypto_provider::hash_hex("postfiat.pq.schedule.v1", &bytes),
    };
    let (indexes, pairs, last_page) = match &shielded.pq_pool_v1 {
        Some(pool) => {
            let pairs = pool.head.pairs;
            if pool.indexes.pairs != pairs
                || pairs
                    .checked_sub(1)
                    .and_then(|i| pool.indexes.page_at(i))
                    .unwrap_or_default()
                    != pool.head.last_page
            {
                return Err(LocalUnavailable);
            }
            (Some(&pool.indexes), pairs, pool.head.last_page.as_str())
        }
        None => (None, 0, ""),
    };
    let (height, state) = PRICING_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .rev()
        .filter(|c| {
            c.height <= candidate
                && c.history == history
                && c.covers_prefix(indexes, pairs, last_page)
        })
        .max_by_key(|c| c.height)
        .map(|c| (c.height, c.state))
        .unwrap_or((start, PqPricingState::initial(start)));
    let state = recover_interval(indexes, &schedule, height, candidate, state)?;
    let mut cache = PRICING_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|c| {
        !(c.history == history
            && c.pairs == pairs
            && c.last_page == last_page
            && c.height <= candidate)
    });
    if cache.len() >= CACHE_LIMIT {
        cache.pop_front();
    }
    cache.push_back(PricingCheckpoint {
        history,
        pairs,
        last_page: last_page.into(),
        height: candidate,
        state,
    });
    Ok(Some(state))
}

fn recover_interval(
    indexes: Option<&PqIndexes>,
    schedule: &[(u64, PqBlockQuota)],
    mut h: u64,
    candidate: u64,
    mut state: PqPricingState,
) -> Result<PqPricingState, PqQuotaError> {
    let mut cursor = schedule.partition_point(|(due, _)| *due <= h) - 1;
    while h < candidate {
        if h == state.epoch_start && candidate - h >= PQ_FEE_EPOCH_BLOCKS {
            let end = indexes
                .and_then(|i| i.next_payment_height(h))
                .unwrap_or(candidate)
                .min(candidate);
            let epochs = (end - h) / PQ_FEE_EPOCH_BLOCKS;
            if epochs > 0 {
                let prev = state.current_multiplier_bps;
                state.previous_multiplier_bps = prev;
                state.current_multiplier_bps = prev
                    .checked_mul(4)
                    .ok_or(MeterOverflow)?
                    .div_ceil(5)
                    .max(PQ_FEE_MULTIPLIER_BASE_BPS);
                h += if prev == PQ_FEE_MULTIPLIER_BASE_BPS {
                    epochs * PQ_FEE_EPOCH_BLOCKS
                } else {
                    PQ_FEE_EPOCH_BLOCKS
                };
                state.epoch_start = h;
                state.epoch_used_units = 0;
                state.epoch_target_units = 0;
                continue;
            }
        }
        while schedule.get(cursor + 1).is_some_and(|(due, _)| *due <= h) {
            cursor += 1;
        }
        state.apply_accepted_block(
            h,
            schedule[cursor].1,
            indexes.map_or(0, |i| i.accepted_units(h)),
        )?;
        h += 1;
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_fast_forward_preserves_previous_multiplier_and_partial_target() {
        let schedule = [
            (0, PqBlockQuota::default()),
            (65, PqBlockQuota::new(4, 1027).unwrap()),
        ];
        let mut initial = PqPricingState::initial(1);
        initial.current_multiplier_bps = PQ_FEE_MULTIPLIER_MAX_BPS;
        let mut reference = initial;
        let mut h = 1;
        for end in [33, 65, 417, 449, 100_012] {
            while h < end {
                reference
                    .apply_accepted_block(h, schedule[usize::from(h >= 65)].1, 0)
                    .unwrap();
                h += 1;
            }
            assert_eq!(
                recover_interval(None, &schedule, 1, end, initial).unwrap(),
                reference
            );
        }
    }

    #[test]
    fn scaled_fees_and_epoch_bounds() {
        for base in [0, 1, 3, 9999, 10000, 10001, u64::MAX / 16, u64::MAX] {
            for m in [10000, 12500, 20000, 160000, u64::MAX] {
                assert_eq!(
                    scale_fee_bps(base, m),
                    (u128::from(base) * u128::from(m))
                        .div_ceil(10000)
                        .min(u128::from(u64::MAX)) as u64
                );
            }
        }
        let mut s = PqPricingState::initial(50);
        for h in 50..82 {
            s.apply_accepted_block(h, PqBlockQuota::default(), 1020)
                .unwrap();
        }
        assert_eq!((s.epoch_start, s.current_multiplier_bps), (82, 12500));
        for h in 82..114 {
            s.apply_accepted_block(h, PqBlockQuota::default(), 0)
                .unwrap();
        }
        assert_eq!(s.current_multiplier_bps, 10000);
        assert_eq!(
            s.apply_accepted_block(113, PqBlockQuota::default(), 0),
            Err(LocalUnavailable)
        );
    }
    #[test]
    fn empty_and_checkpoint() {
        let g = Genesis::new_with_validator_count("unactivated", 1);
        let gov = GovernanceState::new(1);
        let view = PqValidationView {
            genesis: &g,
            genesis_hash: "",
            governance: &gov,
            candidate_height: 7,
            active_validator_count: 1,
            effects_encoded_bytes: 0,
            anchored_effects_work: 0,
            account_work_limit: 0,
            pricing_state: None,
        };
        let m = check_pq_block_v1(&view, &[]).unwrap();
        assert_eq!(m, PqBlockMeter::default());
        assert_eq!(
            advance_pq_pricing_for_accepted_block(None, &g, "", &gov, 7, &m, "legacy").unwrap(),
            (None, "legacy".into())
        );
        let mut s = PqPricingState::initial(7);
        let inner = "ab".repeat(48);
        let root = s.wrap_post_state_root(&inner).unwrap();
        verify_pq_pricing_checkpoint(&s, &inner, &root).unwrap();
        s.epoch_target_units += 1;
        assert_eq!(
            verify_pq_pricing_checkpoint(&s, &inner, &root),
            Err(PricingRoot)
        );
    }
    #[test]
    fn fee_schedule_v1_pq_activation_checks_full_wire_size() {
        use postfiat_types::pq_payment::PqPayment;
        let mut genesis = Genesis::new("pq-test");
        genesis.fee_schedule_v1_activation_height = Some(5);
        let gov = GovernanceState::new(1);
        let original = PqPayment::from_bytes(
            include_bytes!("../../../tools/pft-binius-shielded-pq/l1-vectors/pft-shield.bin")
                .to_vec(),
        )
        .unwrap();
        let (terms, signature, inner) = original.parts().unwrap();
        let minimum = 4_508 + (original.bytes().len() as u64).div_ceil(512);
        let check = |fee: u64, height| {
            let mut body = inner.to_vec();
            body[104..112].copy_from_slice(&fee.to_le_bytes());
            let tx = PqPayment::encode(&terms, signature, &body).unwrap();
            check_pq_fee_at_height(&genesis, &gov, &tx, height, None)
        };
        assert_eq!(check(1, 4), Ok((1, 1)));
        assert_eq!(check(minimum - 1, 5), Err(MinimumFee));
        assert_eq!(check(minimum, 5), Ok((minimum, minimum)));
    }

    #[test]
    fn fee_schedule_v1_pq_scaled_proof_and_exit_cap() {
        assert_eq!(pq_minimum_v1(Mode::Shield, 9, None, 513), Ok(4_510));
        let mut state = PqPricingState::initial(1);
        state.current_multiplier_bps = 160_000;
        assert_eq!(
            pq_minimum_v1(Mode::Internal, 9, Some(&state), 512),
            Ok(72_009)
        );
        assert_eq!(pq_minimum_v1(Mode::Exit, 9, Some(&state), 512), Ok(9_009));
    }

    #[test]
    fn issued_shield_and_native_creation() {
        let gov = GovernanceState::new(1);
        let mut state = PqPricingState::initial(1);
        state.current_multiplier_bps = 160000;
        let mut terms = Terms {
            asset: [0; 48],
            mode: Mode::Exit,
            account: None,
            epoch: 0,
            public_fee: 0,
        };
        assert_eq!(
            check_pq_fee_terms_v1(&gov, &terms, 11, 9, Some(&state), true),
            Err(MinimumFee)
        );
        assert_eq!(
            check_pq_fee_terms_v1(&gov, &terms, 12, 9, Some(&state), true),
            Ok((12, 12))
        );
        terms.mode = Mode::Shield;
        terms.asset = postfiat_crypto_provider::hex_to_bytes(PQ_REHEARSAL_ISSUE)
            .unwrap()
            .try_into()
            .unwrap();
        terms.public_fee = 15;
        assert_eq!(
            check_pq_fee_terms_v1(&gov, &terms, 0, 9, Some(&state), false),
            Err(MinimumFee)
        );
        terms.public_fee = 16;
        assert_eq!(
            check_pq_fee_terms_v1(&gov, &terms, 0, 9, Some(&state), false),
            Ok((16, 16))
        );
    }
}
