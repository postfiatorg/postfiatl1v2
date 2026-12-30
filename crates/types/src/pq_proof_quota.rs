//! Consensus arithmetic for the v1 Binius budget and its independently gated fee epoch.
use crate::{
    pq_payment::{Mode, PqPayment},
    ShieldedAction, ShieldedActionBatch,
};
use postfiat_crypto_provider::{hash_hex, hex_to_bytes};
use serde::{Deserialize, Serialize};
use PqQuotaError::*;

pub const PQ_QUOTA_MIN_PROOFS: u64 = 1;
pub const PQ_QUOTA_LAUNCH_PROOFS: u64 = 4;
pub const PQ_QUOTA_MAX_PROOFS: u64 = 16;
pub const PQ_QUOTA_ARCHIVE_BYTES_PER_PROOF: u64 = 160_000;
pub const PQ_QUOTA_LAUNCH_BYTES: u64 = 640_000;
pub const PQ_QUOTA_MAX_BYTES: u64 = 2_560_000;
pub const PQ_QUOTA_MIN_VERIFY_UNITS: u64 = 256;
pub const PQ_QUOTA_LAUNCH_VERIFY_UNITS: u64 = 1_024;
pub const PQ_QUOTA_MAX_VERIFY_UNITS: u64 = 4_096;
pub const PQ_VERIFY_UNIT_SCALE: u64 = 10;
pub const PQ_VERIFY_UNITS_PCS_BASE: u64 = 240;
pub const PQ_VERIFY_UNITS_PER_AUTH: u64 = 5;
pub const PQ_VERIFY_UNITS_INTERNAL: u64 = PQ_VERIFY_UNITS_PCS_BASE + 2 * PQ_VERIFY_UNITS_PER_AUTH;
pub const PQ_VERIFY_UNITS_EXIT: u64 = PQ_VERIFY_UNITS_INTERNAL;
pub const PQ_VERIFY_UNITS_SHIELD: u64 = PQ_VERIFY_UNITS_INTERNAL + PQ_VERIFY_UNITS_PER_AUTH;
pub const PQ_ACCOUNT_UNITS_INTERNAL: u64 = 2;
pub const PQ_ACCOUNT_UNITS_EXIT: u64 = 2;
pub const PQ_ACCOUNT_UNITS_SHIELD: u64 = 3;
pub const PQ_BATCH_LIMIT_BYTES: u64 = 3_000_000;
pub const PQ_FRAME_LIMIT_BYTES: u64 = 4_194_304;
pub const PQ_FRAME_FIXED_RESERVE_BYTES: u64 = 65_536;
pub const PQ_FRAME_PER_VALIDATOR_RESERVE_BYTES: u64 = 42_000;
pub const PQ_FEE_EPOCH_BLOCKS: u64 = 32;
pub const PQ_FEE_GRACE_BLOCKS: u64 = 8;
pub const PQ_FEE_MULTIPLIER_BASE_BPS: u64 = 10_000;
pub const PQ_FEE_MULTIPLIER_MAX_BPS: u64 = 160_000;
pub const PQ_FEE_EXIT_MULTIPLIER_CAP_BPS: u64 = 20_000;
pub const PQ_QUOTA_ACTIVATION_LEAD_BLOCKS: u64 = 64;
pub const PQ_PRICING_STATE_DOMAIN: &str = "postfiat.pq_quota.state.v1";
pub const PQ_BINARY_BATCH_MAGIC: &[u8; 4] = b"PQB1";
pub const GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT: &str = "pq_quota_v1_activation_height";
pub const GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1: &str = "pq_max_proofs_per_block_v1";
pub const GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1: &str =
    "pq_max_verify_units_per_block_v1";
pub const GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT: &str =
    "pq_congestion_pricing_v1_activation_height";

pub fn is_pq_quota_governance_kind(kind: &str) -> bool {
    matches!(
        kind,
        GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT
            | GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1
            | GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1
            | GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT
    )
}

/// PQ quota parameters whose ownership transfers from legacy governance to
/// Cobalt v2 starting at Block C (COB-11). Activation-height gates stay outside
/// Cobalt settings.
pub fn is_cobalt_owned_pq_quota_setting(kind: &str) -> bool {
    matches!(
        kind,
        GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1
            | GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1
    )
}

pub fn validate_quota_value(kind: &str, value: u32) -> Result<(), PqQuotaError> {
    let n = u64::from(value);
    let valid = match kind {
        GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1 => {
            (PQ_QUOTA_MIN_PROOFS..=PQ_QUOTA_MAX_PROOFS).contains(&n)
        }
        GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1 => {
            (PQ_QUOTA_MIN_VERIFY_UNITS..=PQ_QUOTA_MAX_VERIFY_UNITS).contains(&n)
        }
        GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT
        | GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT => n > 0,
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(GovernanceRange)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PqQuotaErrorLayer {
    Consensus,
    Governance,
    Admission,
}

// Keep every wire code and its admission response in a single table.
macro_rules! quota_errors {
    ($( $variant:ident => ($code:literal, $layer:ident, $status:literal, $retry:literal)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum PqQuotaError { $($variant),+ }

        impl PqQuotaError {
            pub const fn code(self) -> &'static str {
                match self { $(Self::$variant => $code),+ }
            }
            pub const fn layer(self) -> PqQuotaErrorLayer {
                match self { $(Self::$variant => PqQuotaErrorLayer::$layer),+ }
            }
            pub const fn http_status(self) -> u16 {
                match self { $(Self::$variant => $status),+ }
            }
            pub const fn retryable(self) -> bool {
                match self { $(Self::$variant => $retry),+ }
            }
            pub fn from_code(code: &str) -> Option<Self> {
                match code { $($code => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

quota_errors! {
    Encoding => ("pq_encoding", Consensus, 400, false),
    MultipleBatches => ("pq_multiple_batches", Consensus, 422, false),
    AtomicBatchRequired => ("pq_atomic_batch_required", Consensus, 422, false),
    MixedBatch => ("pq_mixed_batch", Consensus, 422, false),
    BlockLimit => ("pq_block_limit", Consensus, 422, false),
    BatchId => ("pq_batch_id", Consensus, 422, false),
    SettlementInactive => ("pq_settlement_inactive", Consensus, 409, true),
    ExitFrozen => ("pq_exit_frozen", Consensus, 409, true),
    RecipientPolicy => ("pq_recipient_policy", Consensus, 422, false),
    ArchiveLimit => ("pq_archive_limit", Consensus, 413, false),
    BlockByteLimit => ("pq_block_byte_limit", Consensus, 413, false),
    BlockUnitLimit => ("pq_block_unit_limit", Consensus, 422, false),
    MeterOverflow => ("pq_meter_overflow", Consensus, 422, false),
    IssueDisabled => ("pq_issue_disabled", Consensus, 422, false),
    FeeUnconfigured => ("pq_fee_unconfigured", Consensus, 409, true),
    FeeMismatch => ("pq_fee_mismatch", Consensus, 422, false),
    MinimumFee => ("pq_minimum_fee", Consensus, 422, false),
    TransportBudget => ("pq_transport_budget", Consensus, 413, false),
    AccountBudget => ("pq_account_budget", Consensus, 422, false),
    StateRejected => ("pq_state_rejected", Consensus, 422, false),
    InvalidProof => ("pq_invalid_proof", Consensus, 422, false),
    PricingRoot => ("pq_pricing_root", Consensus, 422, false),
    RpcValidatorLoopActive => ("rpc_validator_loop_active", Admission, 503, true),
    PrivateActionRateLimited => ("private_action_rate_limited", Admission, 429, true),
    PrivateActionBusy => ("private_action_busy", Admission, 503, true),
    RequestLimit => ("pq_request_limit", Admission, 413, false),
    PrivateActionRequestInvalid => ("private_action_request_invalid", Admission, 400, false),
    PrivateActionWrongDomain => ("private_action_wrong_domain", Admission, 403, false),
    PrivateIntentMismatch => ("private_intent_mismatch", Admission, 400, false),
    PrivateActionHashMismatch => ("private_action_hash_mismatch", Admission, 400, false),
    PrivateIntentConflict => ("private_intent_conflict", Admission, 409, false),
    PrivateActionDuplicate => ("private_action_duplicate", Admission, 409, false),
    PrivateActionQueueFull => ("private_action_queue_full", Admission, 429, true),
    AdmissionVerifierBusy => ("pq_admission_verifier_busy", Admission, 503, true),
    AdmissionTimeout => ("pq_admission_timeout", Admission, 504, true),
    PrivateActionStaleTip => ("private_action_stale_tip", Admission, 409, true),
    QueueExpired => ("pq_queue_expired", Admission, 410, false),
    QueueEvicted => ("pq_queue_evicted", Admission, 409, false),
    TransportInvalid => ("pq_transport_invalid", Admission, 400, false),
    LocalUnavailable => ("pq_local_unavailable", Admission, 503, true),
    GovernanceDomain => ("pq_governance_domain", Governance, 403, false),
    GovernanceQuorum => ("pq_governance_quorum", Governance, 403, false),
    GovernanceLifecycle => ("pq_governance_lifecycle", Governance, 422, false),
    GovernanceRange => ("pq_governance_range", Governance, 422, false),
    GovernanceLead => ("pq_governance_lead", Governance, 422, false),
    GovernanceOrder => ("pq_governance_order", Governance, 409, false),
    GovernanceCoupling => ("pq_governance_coupling", Governance, 422, false),
    PolicyInvalid => ("pq_policy_invalid", Admission, 400, false),
}
impl std::fmt::Display for PqQuotaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for PqQuotaError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqBlockQuota {
    pub max_pq_proofs_per_block: u64,
    pub max_pq_proof_bytes_per_block: u64,
    pub max_pq_verify_units_per_block: u64,
}
impl Default for PqBlockQuota {
    fn default() -> Self {
        Self {
            max_pq_proofs_per_block: PQ_QUOTA_LAUNCH_PROOFS,
            max_pq_proof_bytes_per_block: PQ_QUOTA_LAUNCH_BYTES,
            max_pq_verify_units_per_block: PQ_QUOTA_LAUNCH_VERIFY_UNITS,
        }
    }
}
impl PqBlockQuota {
    pub fn new(proofs: u64, units: u64) -> Result<Self, PqQuotaError> {
        validate_pq_quota_pair(proofs, units)?;
        Ok(Self {
            max_pq_proofs_per_block: proofs,
            max_pq_verify_units_per_block: units,
            max_pq_proof_bytes_per_block: proofs
                .checked_mul(PQ_QUOTA_ARCHIVE_BYTES_PER_PROOF)
                .ok_or(MeterOverflow)?,
        })
    }
}
pub fn validate_pq_quota_pair(proofs: u64, units: u64) -> Result<(), PqQuotaError> {
    if !(1..=PQ_QUOTA_MAX_PROOFS).contains(&proofs)
        || !(PQ_QUOTA_MIN_VERIFY_UNITS..=PQ_QUOTA_MAX_VERIFY_UNITS).contains(&units)
    {
        return Err(GovernanceRange);
    }
    if units
        < proofs
            .checked_mul(PQ_VERIFY_UNITS_SHIELD)
            .ok_or(MeterOverflow)?
    {
        return Err(GovernanceCoupling);
    }
    Ok(())
}
pub fn validate_proof_count_step(old: u64, new: u64) -> Result<(), PqQuotaError> {
    if !(1..=16).contains(&new) {
        return Err(GovernanceRange);
    }
    if new == old || (new > old && new > 4 && !matches!((old, new), (4, 8) | (8, 16))) {
        return Err(GovernanceOrder);
    }
    Ok(())
}
pub const fn weights(mode: Mode) -> (u64, u64) {
    match mode {
        Mode::Shield => (PQ_VERIFY_UNITS_SHIELD, PQ_ACCOUNT_UNITS_SHIELD),
        Mode::Exit => (PQ_VERIFY_UNITS_EXIT, PQ_ACCOUNT_UNITS_EXIT),
        Mode::Internal => (PQ_VERIFY_UNITS_INTERNAL, PQ_ACCOUNT_UNITS_INTERNAL),
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqBlockMeter {
    pub proofs: u64,
    pub archived_bytes: u64,
    pub pq_verify_units: u64,
    pub account_units: u64,
    pub transport_bytes: u64,
}

fn add(x: u64, y: u64) -> Result<u64, PqQuotaError> {
    x.checked_add(y).ok_or(MeterOverflow)
}
impl PqBlockMeter {
    pub fn charge(
        &mut self,
        mode: Mode,
        bytes: u64,
        quota: PqBlockQuota,
    ) -> Result<(), PqQuotaError> {
        let (units, auth) = weights(mode);
        let next = Self {
            proofs: add(self.proofs, 1)?,
            archived_bytes: add(self.archived_bytes, bytes)?,
            pq_verify_units: add(self.pq_verify_units, units)?,
            account_units: add(self.account_units, auth)?,
            ..*self
        };
        if next.proofs > quota.max_pq_proofs_per_block {
            return Err(BlockLimit);
        }
        if next.archived_bytes > quota.max_pq_proof_bytes_per_block {
            return Err(BlockByteLimit);
        }
        if next.pq_verify_units > quota.max_pq_verify_units_per_block {
            return Err(BlockUnitLimit);
        }
        *self = next;
        Ok(())
    }
}

pub fn frame_reserve_bytes(n: u64) -> Result<u64, PqQuotaError> {
    add(
        PQ_FRAME_FIXED_RESERVE_BYTES,
        n.checked_mul(PQ_FRAME_PER_VALIDATOR_RESERVE_BYTES)
            .ok_or(MeterOverflow)?,
    )
}
pub fn check_transport_budget(batch: u64, effects: u64, n: u64) -> Result<u64, PqQuotaError> {
    let frame = add(add(batch, effects)?, frame_reserve_bytes(n)?)?;
    if batch > PQ_BATCH_LIMIT_BYTES || frame > PQ_FRAME_LIMIT_BYTES {
        Err(TransportBudget)
    } else {
        Ok(frame)
    }
}

pub fn atomic_batch_id(
    chain: &str,
    genesis: &str,
    protocol: u32,
    actions: &[ShieldedAction],
) -> Result<String, PqQuotaError> {
    let bytes = serde_json::to_vec(&(chain, genesis, protocol, "shielded", actions))
        .map_err(|_| Encoding)?;
    Ok(hash_hex("postfiat.shielded_action_batch.atomic.v2", &bytes))
}
pub fn archive_charge(
    batch: &ShieldedActionBatch,
    payment: &PqPayment,
) -> Result<u64, PqQuotaError> {
    let digest = "0".repeat(96);
    let logical = crate::BatchArchiveEntry::pq_archived_payment_bytes(
        &batch.batch_id,
        &digest,
        true,
        batch.actions.len() > 1,
        &serde_json::json!({"pq_body_v1": &digest}),
        payment.bytes().len(),
    )
    .map_err(|_| ArchiveLimit)?;
    let bytes =
        crate::pq_payment::checked_archive_size(logical, crate::PQ_REHEARSAL_ARCHIVE_OVERHEAD)
            .map_err(|_| ArchiveLimit)?;
    bytes.try_into().map_err(|_| MeterOverflow)
}

pub fn encode_binary_batch(
    batch: &ShieldedActionBatch,
    quota: PqBlockQuota,
) -> Result<Vec<u8>, PqQuotaError> {
    if !batch.atomic {
        return Err(AtomicBatchRequired);
    }
    let count = u32::try_from(batch.actions.len()).map_err(|_| BlockLimit)?;
    if count == 0 || u64::from(count) > quota.max_pq_proofs_per_block.min(PQ_QUOTA_MAX_PROOFS) {
        return Err(BlockLimit);
    }
    let mut out = PQ_BINARY_BATCH_MAGIC.to_vec();
    out.extend(count.to_le_bytes());
    for a in &batch.actions {
        let ShieldedAction::PqPaymentV1(p) = a else {
            return Err(MixedBatch);
        };
        let len = u32::try_from(p.bytes().len()).map_err(|_| Encoding)?;
        out.extend(len.to_le_bytes());
        out.extend(p.bytes());
    }
    Ok(out)
}
pub fn decode_binary_batch(
    mut bytes: &[u8],
    quota: PqBlockQuota,
    chain: &str,
    genesis: &str,
    protocol: u32,
    expected_id: Option<&str>,
) -> Result<ShieldedActionBatch, PqQuotaError> {
    fn read_u32(input: &mut &[u8]) -> Result<u32, PqQuotaError> {
        let (b, rest) = input.split_first_chunk::<4>().ok_or(Encoding)?;
        *input = rest;
        Ok(u32::from_le_bytes(*b))
    }
    bytes = bytes.strip_prefix(PQ_BINARY_BATCH_MAGIC).ok_or(Encoding)?;
    let count = read_u32(&mut bytes)?;
    if count == 0 || u64::from(count) > quota.max_pq_proofs_per_block.min(PQ_QUOTA_MAX_PROOFS) {
        return Err(BlockLimit);
    }
    let mut actions = Vec::new();
    for _ in 0..count {
        let len = read_u32(&mut bytes)?;
        if !(1..=160_000).contains(&len) {
            return Err(Encoding);
        }
        let (body, rest) = bytes
            .split_at_checked(usize::try_from(len).map_err(|_| MeterOverflow)?)
            .ok_or(Encoding)?;
        actions.push(ShieldedAction::PqPaymentV1(
            PqPayment::from_bytes(body.to_vec()).map_err(|_| Encoding)?,
        ));
        bytes = rest;
    }
    if !bytes.is_empty() {
        return Err(Encoding);
    }
    let id = atomic_batch_id(chain, genesis, protocol, &actions)?;
    if expected_id.is_some_and(|v| v != id) {
        return Err(BatchId);
    }
    Ok(ShieldedActionBatch::new_atomic(id, actions))
}

/// The six committed fields describe the next candidate. The checkpoint/block
/// height is supplied by the enclosing authenticated history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqPricingState {
    pub activation_height: u64,
    pub epoch_start: u64,
    pub previous_multiplier_bps: u64,
    pub current_multiplier_bps: u64,
    pub epoch_used_units: u64,
    pub epoch_target_units: u64,
}

impl PqPricingState {
    pub fn initial(activation_height: u64) -> Self {
        Self {
            activation_height,
            epoch_start: activation_height,
            previous_multiplier_bps: PQ_FEE_MULTIPLIER_BASE_BPS,
            current_multiplier_bps: PQ_FEE_MULTIPLIER_BASE_BPS,
            epoch_used_units: 0,
            epoch_target_units: 0,
        }
    }
    pub fn apply_accepted_block(
        &mut self,
        height: u64,
        effective_quota: PqBlockQuota,
        accepted_pq_verify_units: u64,
    ) -> Result<(), PqQuotaError> {
        let offset = height
            .checked_sub(self.epoch_start)
            .filter(|v| *v < PQ_FEE_EPOCH_BLOCKS)
            .ok_or(LocalUnavailable)?;
        let used = add(self.epoch_used_units, accepted_pq_verify_units)?;
        let target = add(
            self.epoch_target_units,
            effective_quota.max_pq_verify_units_per_block / 2,
        )?;
        if offset == PQ_FEE_EPOCH_BLOCKS - 1 {
            let prev = self.current_multiplier_bps;
            let current = match used.cmp(&target) {
                std::cmp::Ordering::Greater => {
                    (prev.checked_mul(5).ok_or(MeterOverflow)? / 4).min(PQ_FEE_MULTIPLIER_MAX_BPS)
                }
                std::cmp::Ordering::Less => ceil_div(prev.checked_mul(4).ok_or(MeterOverflow)?, 5)?
                    .max(PQ_FEE_MULTIPLIER_BASE_BPS),
                std::cmp::Ordering::Equal => prev,
            };
            self.epoch_start = add(self.epoch_start, PQ_FEE_EPOCH_BLOCKS)?;
            self.previous_multiplier_bps = prev;
            self.current_multiplier_bps = current;
            self.epoch_used_units = 0;
            self.epoch_target_units = 0;
        } else {
            self.epoch_used_units = used;
            self.epoch_target_units = target;
        }
        Ok(())
    }
    pub fn is_upward_grace(&self, height: u64) -> bool {
        self.current_multiplier_bps > self.previous_multiplier_bps
            && height
                .checked_sub(self.epoch_start)
                .is_some_and(|d| d < PQ_FEE_GRACE_BLOCKS)
    }
    pub fn grace_blocks_remaining(&self, height: u64) -> u64 {
        if self.is_upward_grace(height) {
            PQ_FEE_GRACE_BLOCKS - (height - self.epoch_start)
        } else {
            0
        }
    }
    pub fn effective_multiplier_bps(&self, height: u64, mode: Mode) -> u64 {
        cap(
            if self.is_upward_grace(height) {
                self.previous_multiplier_bps
            } else {
                self.current_multiplier_bps
            },
            mode,
        )
    }
    pub fn accepted_multipliers_bps(&self, height: u64, mode: Mode) -> Vec<u64> {
        let mut result = vec![
            self.effective_multiplier_bps(height, mode),
            cap(self.current_multiplier_bps, mode),
        ];
        result.dedup();
        result
    }
    pub fn wrap_post_state_root(&self, inner_root_hex: &str) -> Result<String, PqQuotaError> {
        if inner_root_hex.len() != 96 {
            return Err(PricingRoot);
        }
        let mut raw = hex_to_bytes(inner_root_hex).map_err(|_| PricingRoot)?;
        for n in [
            self.activation_height,
            self.epoch_start,
            self.previous_multiplier_bps,
            self.current_multiplier_bps,
            self.epoch_used_units,
            self.epoch_target_units,
        ] {
            raw.extend(n.to_le_bytes());
        }
        Ok(hash_hex(PQ_PRICING_STATE_DOMAIN, &raw))
    }
    pub fn verify_post_state_root(&self, inner: &str, candidate: &str) -> Result<(), PqQuotaError> {
        if self.wrap_post_state_root(inner)? != candidate {
            return Err(PricingRoot);
        }
        Ok(())
    }
}
fn cap(multiplier: u64, mode: Mode) -> u64 {
    if mode == Mode::Exit {
        multiplier.min(PQ_FEE_EXIT_MULTIPLIER_CAP_BPS)
    } else {
        multiplier
    }
}
fn ceil_div(n: u64, d: u64) -> Result<u64, PqQuotaError> {
    add(n / d, u64::from(!n.is_multiple_of(d)))
}

pub fn scale_fee_bps(base_fee: u64, multiplier_bps: u64) -> u64 {
    const D: u64 = PQ_FEE_MULTIPLIER_BASE_BPS;
    if multiplier_bps == 0 {
        return 0;
    }
    let q = base_fee / D;
    let r = base_fee % D;
    // Split the multiplier too, so even an arbitrary u64 multiplier is safe.
    let tail = r * (multiplier_bps % D);
    let rounded = r * (multiplier_bps / D) + tail / D + u64::from(!tail.is_multiple_of(D));
    if q > (u64::MAX - rounded) / multiplier_bps {
        u64::MAX
    } else {
        q * multiplier_bps + rounded
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqModeFeeQuote<T = Option<String>> {
    pub internal: T,
    pub shield: T,
    pub exit: T,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqFeeQuote {
    pub pq_fee_multiplier_bps: u64,
    pub previous_multiplier_bps: u64,
    pub next_fee_epoch_height: Option<u64>,
    pub grace_blocks_remaining: u64,
    pub effective_min_pft_fee: PqModeFeeQuote,
    pub effective_issued_fee: PqModeFeeQuote,
    pub issued_series_id: Option<String>,
    pub creation_fee: String,
    pub accepted_issued_fees: PqModeFeeQuote<Vec<String>>,
}

use crate::{pq_rehearsal_domain, GovernanceAmendment, GovernanceState};
use GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT as PRICE_START;
use GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1 as PROOFS;
use GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1 as UNITS;
use GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT as QUOTA_START;

pub fn validate_quota_lifecycle(a: &GovernanceAmendment) -> Result<(), PqQuotaError> {
    if a.paused || a.activation_height != 0 || a.veto_until_height != 0 {
        return Err(GovernanceLifecycle);
    }
    Ok(())
}
pub fn validate_quota_lead(a: &GovernanceAmendment, h: u64) -> Result<(), PqQuotaError> {
    let earliest = h
        .checked_add(PQ_QUOTA_ACTIVATION_LEAD_BLOCKS)
        .ok_or(GovernanceLead)?;
    if matches!(a.kind.as_str(), QUOTA_START | PRICE_START) && u64::from(a.value) < earliest {
        return Err(GovernanceLead);
    }
    Ok(())
}
fn matches_domain(a: &GovernanceAmendment, chain: &str, genesis: &str, protocol: u32) -> bool {
    a.chain_id == chain && a.genesis_hash == genesis && a.protocol_version == protocol
}

impl GovernanceState {
    fn quota_gate(&self, chain: &str, genesis: &str, protocol: u32, kind: &str) -> Option<u64> {
        if !pq_rehearsal_domain(chain, genesis) {
            return None;
        }
        self.amendments
            .iter()
            .find(|a| {
                a.kind == kind
                    && matches_domain(a, chain, genesis, protocol)
                    && validate_quota_lifecycle(a).is_ok()
                    && a.value != 0
            })
            .map(|a| u64::from(a.value))
    }
    pub fn pq_quota_v1_activation_height(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
    ) -> Option<u64> {
        self.quota_gate(chain, genesis, protocol, QUOTA_START)
    }
    pub fn pq_congestion_pricing_v1_activation_height(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
    ) -> Option<u64> {
        self.quota_gate(chain, genesis, protocol, PRICE_START)
    }
    pub fn pq_quota_active_at(&self, chain: &str, genesis: &str, protocol: u32, h: u64) -> bool {
        self.pq_quota_v1_activation_height(chain, genesis, protocol)
            .is_some_and(|v| v <= h)
    }
    pub fn pq_pricing_active_at(&self, chain: &str, genesis: &str, protocol: u32, h: u64) -> bool {
        self.pq_congestion_pricing_v1_activation_height(chain, genesis, protocol)
            .is_some_and(|v| v <= h)
    }
    fn parameter_heights(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
    ) -> Result<Vec<(u64, &GovernanceAmendment)>, PqQuotaError> {
        let mut due = Vec::new();
        for a in self.amendments.iter().filter(|a| {
            matches!(a.kind.as_str(), PROOFS | UNITS) && matches_domain(a, chain, genesis, protocol)
        }) {
            let mut records = self
                .amendment_activation_records
                .iter()
                .filter(|r| r.amendment_id == a.amendment_id);
            let r = records.next().ok_or(LocalUnavailable)?;
            if records.next().is_some()
                || r.kind != a.kind
                || r.value != a.value
                || r.new_value != a.value
                || r.chain_id != chain
                || r.genesis_hash != genesis
                || r.protocol_version != protocol
                || r.activation_height != 0
                || r.veto_until_height != 0
                || validate_quota_lifecycle(a).is_err()
                || validate_quota_value(&a.kind, a.value).is_err()
                || !self.pq_quota_active_at(chain, genesis, protocol, r.activated_height)
            {
                return Err(LocalUnavailable);
            }
            let height = r
                .activated_height
                .checked_add(PQ_QUOTA_ACTIVATION_LEAD_BLOCKS)
                .ok_or(LocalUnavailable)?;
            due.push((height, a));
        }
        due.sort_by_key(|(h, a)| (*h, a.kind.as_str()));
        if due
            .windows(2)
            .any(|pair| pair[0].0 == pair[1].0 && pair[0].1.kind == pair[1].1.kind)
        {
            return Err(LocalUnavailable);
        }
        Ok(due)
    }
    /// Resolve each effective height as a pair, including changes inside idle epochs.
    pub fn pq_quota_schedule(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
    ) -> Result<Vec<(u64, PqBlockQuota)>, PqQuotaError> {
        let due = self.parameter_heights(chain, genesis, protocol)?;
        let mut schedule = vec![(0, PqBlockQuota::default())];
        let (mut p, mut u) = (PQ_QUOTA_LAUNCH_PROOFS, PQ_QUOTA_LAUNCH_VERIFY_UNITS);
        for group in due.chunk_by(|a, b| a.0 == b.0) {
            for &(_, a) in group {
                if a.kind == PROOFS {
                    p = a.value.into()
                } else {
                    u = a.value.into()
                }
            }
            schedule.push((
                group[0].0,
                PqBlockQuota::new(p, u).map_err(|_| LocalUnavailable)?,
            ));
        }
        Ok(schedule)
    }

    pub fn pq_block_quota_at(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
    ) -> Result<PqBlockQuota, PqQuotaError> {
        let schedule = self.pq_quota_schedule(chain, genesis, protocol)?;
        Ok(schedule[schedule.partition_point(|(due, _)| *due <= height) - 1].1)
    }

    /// Carryover quota handed from legacy governance to Cobalt v2 at Block C.
    /// Returns the active pre-C quota in force at height `C - 1`. Any pre-C
    /// legacy amendment included in `[C - 64, C - 1]` (whose 64-block lead
    /// would land at `due >= C`) remains valid historical pre-C inclusion data
    /// but is NOT carried over and never takes effect once Cobalt owns the
    /// parameters from Block C onward.
    pub fn pq_block_quota_for_cobalt_start(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        cobalt_start_height: u64,
    ) -> Result<PqBlockQuota, PqQuotaError> {
        let pre_c_height = cobalt_start_height.checked_sub(1).ok_or(LocalUnavailable)?;
        self.pq_block_quota_at(chain, genesis, protocol, pre_c_height)
    }

    /// Single-owner PQ quota schedule across the Block C boundary (for congestion
    /// pricing target `floor(U_cap / 2)` and checkpoint/recovery cache identity):
    /// - Before Block C (`cobalt_start_height` is `None`): requires empty
    ///   `cobalt_changes` (else fails closed with `LocalUnavailable`) and returns
    ///   the pure legacy schedule.
    /// - With Block C (`Some(c)`): truncates any legacy entry with `due >= c`
    ///   and appends validated post-C Cobalt quota transitions (`h >= c`,
    ///   strictly increasing heights, valid bounds and `U_cap >= 255 * P`).
    pub fn pq_quota_schedule_with_cobalt(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        cobalt_start_height: Option<u64>,
        cobalt_changes: &[(u64, PqBlockQuota)],
    ) -> Result<Vec<(u64, PqBlockQuota)>, PqQuotaError> {
        let mut schedule = self.pq_quota_schedule(chain, genesis, protocol)?;
        let Some(c) = cobalt_start_height else {
            if !cobalt_changes.is_empty() {
                return Err(LocalUnavailable);
            }
            return Ok(schedule);
        };
        if c == 0 {
            return Err(LocalUnavailable);
        }
        schedule.retain(|(due, _)| *due < c);
        let mut prev_h: Option<u64> = None;
        for &(h, quota) in cobalt_changes {
            if h < c || prev_h.is_some_and(|p| h <= p) {
                return Err(LocalUnavailable);
            }
            let validated = PqBlockQuota::new(
                quota.max_pq_proofs_per_block,
                quota.max_pq_verify_units_per_block,
            )
            .map_err(|_| LocalUnavailable)?;
            schedule.push((h, validated));
            prev_h = Some(h);
        }
        Ok(schedule)
    }

    /// Single-owner PQ block quota resolver for a specific block height across
    /// the Block C boundary:
    /// - Before Block C (`cobalt_start_height` is `None` or `height < C`):
    ///   owned by `GovernanceState` (ignores `cobalt_settings`).
    /// - From Block C onward (`height >= C`): owned exclusively by Cobalt.
    ///   The caller supplies the Cobalt `settings` map in force at `height`
    ///   (e.g. `BlockReplayState::settings` at `height` or `CobaltActiveState::settings`
    ///   at tip); any post-C legacy schedule entries are ignored. Multi-height
    ///   historical pricing/recovery MUST use [`Self::pq_quota_schedule_with_cobalt`].
    pub fn pq_block_quota_with_cobalt_at(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
        cobalt_start_height: Option<u64>,
        cobalt_settings: Option<&std::collections::BTreeMap<String, u64>>,
    ) -> Result<PqBlockQuota, PqQuotaError> {
        if let Some(c) = cobalt_start_height {
            if c == 0 {
                return Err(LocalUnavailable);
            }
            if height >= c {
                let settings = cobalt_settings.ok_or(LocalUnavailable)?;
                let proofs = settings.get(PROOFS).copied().ok_or(LocalUnavailable)?;
                let units = settings.get(UNITS).copied().ok_or(LocalUnavailable)?;
                return PqBlockQuota::new(proofs, units).map_err(|_| LocalUnavailable);
            }
        }
        self.pq_block_quota_at(chain, genesis, protocol, height)
    }

    /// Structural binding of supporters to votes and authorizations. The node
    /// verifies signatures against the old registry before accepting the subset.
    pub fn validate_pq_quota_governance_subset(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        h: u64,
        active_validators: &[String],
        bft_quorum_active: bool,
        amendments: &[&GovernanceAmendment],
    ) -> Result<(), PqQuotaError> {
        self.validate_pq_quota_governance_subset_with_cobalt_start(
            chain,
            genesis,
            protocol,
            h,
            active_validators,
            bft_quorum_active,
            None,
            amendments,
        )
    }

    /// Same as [`Self::validate_pq_quota_governance_subset`], enforcing the
    /// single-owner COB-11 boundary at Block C: once Cobalt is active
    /// (`cobalt_start_height == Some(c)` with `h >= c`), legacy governance
    /// refuses `pq_max_proofs_per_block_v1` and `pq_max_verify_units_per_block_v1`.
    #[allow(clippy::too_many_arguments)]
    pub fn validate_pq_quota_governance_subset_with_cobalt_start(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        h: u64,
        active_validators: &[String],
        bft_quorum_active: bool,
        cobalt_start_height: Option<u64>,
        amendments: &[&GovernanceAmendment],
    ) -> Result<(), PqQuotaError> {
        let group: Vec<_> = amendments
            .iter()
            .copied()
            .filter(|a| is_pq_quota_governance_kind(&a.kind))
            .collect();
        if group.is_empty() {
            return Ok(());
        }
        if !pq_rehearsal_domain(chain, genesis)
            || group
                .iter()
                .any(|a| !matches_domain(a, chain, genesis, protocol))
        {
            return Err(GovernanceDomain);
        }
        if group.iter().any(|a| {
            self.amendments
                .iter()
                .any(|old| old.amendment_id == a.amendment_id)
        }) {
            return Err(GovernanceOrder);
        }
        let n = active_validators.len();
        if !bft_quorum_active || n == 0 || active_validators.windows(2).any(|w| w[0] >= w[1]) {
            return Err(GovernanceQuorum);
        }
        let threshold = n.checked_mul(2).ok_or(GovernanceQuorum)? / 3 + 1;
        for a in &group {
            if a.validators != active_validators
                || a.quorum < threshold
                || a.support.len() < a.quorum
                || a.signed_authorizations.len() != a.support.len()
                || a.votes.len() != a.support.len()
                || a.support.windows(2).any(|w| w[0] >= w[1])
            {
                return Err(GovernanceQuorum);
            }
            for ((id, v), auth) in a.support.iter().zip(&a.votes).zip(&a.signed_authorizations) {
                if active_validators.binary_search(id).is_err()
                    || !v.accept
                    || v.validator != *id
                    || auth.validator != *id
                    || auth.vote_id != v.vote_id
                    || auth.proposal_slot != h
                    || auth.expires_at_height < h
                    || auth.signature_hex.is_empty()
                {
                    return Err(GovernanceQuorum);
                }
            }
        }
        for a in &group {
            validate_quota_lifecycle(a)?
        }
        for a in &group {
            validate_quota_value(&a.kind, a.value)?
        }
        for a in &group {
            validate_quota_lead(a, h)?
        }
        let mut values = std::collections::BTreeMap::new();
        for a in group {
            if values.insert(a.kind.as_str(), u64::from(a.value)).is_some() {
                return Err(GovernanceOrder);
            }
        }
        let mut start = self.pq_quota_v1_activation_height(chain, genesis, protocol);
        if let Some(&new) = values.get(QUOTA_START) {
            if start.is_some()
                || self
                    .shielded_atomic_batch_activation_height()
                    .is_none_or(|a| a > new)
            {
                return Err(GovernanceOrder);
            }
            start = Some(new);
        }
        let start = start.ok_or(GovernanceOrder)?;
        if let Some(&price) = values.get(PRICE_START) {
            if price < start
                || self
                    .pq_congestion_pricing_v1_activation_height(chain, genesis, protocol)
                    .is_some()
            {
                return Err(GovernanceOrder);
            }
        }
        if values.contains_key(PROOFS) || values.contains_key(UNITS) {
            if h < start
                || cobalt_start_height.is_some_and(|c| h >= c)
                || self
                    .parameter_heights(chain, genesis, protocol)?
                    .iter()
                    .any(|(due, _)| *due > h)
            {
                return Err(GovernanceOrder);
            }
            let old = self.pq_block_quota_at(chain, genesis, protocol, h)?;
            let mut p = old.max_pq_proofs_per_block;
            let mut u = old.max_pq_verify_units_per_block;
            if let Some(&new) = values.get(PROOFS) {
                validate_proof_count_step(p, new)?;
                p = new;
            }
            if let Some(&new) = values.get(UNITS) {
                if new == u {
                    return Err(GovernanceOrder);
                }
                u = new;
            }
            PqBlockQuota::new(p, u)?;
        }
        Ok(())
    }
}

/// Binary transport segments. Metadata is authenticated by the caller after
/// reconstructing the typed envelope. It cannot enlarge the payload budget.
#[derive(Debug, PartialEq, Eq)]
pub struct PqFrame {
    pub batch: Vec<u8>,
    pub effects: Vec<u8>,
    pub metadata: Vec<u8>,
}

impl PqFrame {
    const MAX_METADATA: usize = 134_217_728;
    const CHUNK: usize = 4_194_248;
    pub fn encode(&self, validators: u64) -> Result<Vec<Vec<u8>>, PqQuotaError> {
        use sha2::{Digest, Sha384};
        let size = |v: &Vec<u8>| u32::try_from(v.len()).map_err(|_| TransportInvalid);
        check_transport_budget(
            self.batch.len() as u64,
            self.effects.len() as u64,
            validators,
        )?;
        let b = size(&self.batch)?;
        let e = size(&self.effects)?;
        if self.metadata.len() > Self::MAX_METADATA
            || !self.batch.starts_with(PQ_BINARY_BATCH_MAGIC)
        {
            return Err(TransportInvalid);
        }
        let m = size(&self.metadata)?;
        let detached = u64::from(m) + 16 > frame_reserve_bytes(validators)?;
        let mut first = if detached { b"PQD1" } else { b"PQF1" }.to_vec();
        for len in [b, e, if detached { 52 } else { m }] {
            first.extend(len.to_le_bytes());
        }
        first.extend(&self.batch);
        first.extend(&self.effects);
        if !detached {
            first.extend(&self.metadata);
            return Ok(vec![first]);
        }
        let digest = Sha384::digest(&self.metadata);
        first.extend(digest);
        first.extend(m.to_le_bytes());
        let mut result = vec![first];
        for (i, part) in self.metadata.chunks(Self::CHUNK).enumerate() {
            let mut chunk = b"PQC1".to_vec();
            chunk.extend(digest);
            chunk.extend(
                u32::try_from(i)
                    .map_err(|_| TransportInvalid)?
                    .to_le_bytes(),
            );
            chunk.extend(part);
            result.push(chunk);
        }
        Ok(result)
    }

    pub fn decode(frames: &[Vec<u8>], validators: u64) -> Result<Self, PqQuotaError> {
        use sha2::{Digest, Sha384};
        let (first, parts) = frames.split_first().ok_or(TransportInvalid)?;
        if frames
            .iter()
            .any(|frame| frame.len() as u64 > PQ_FRAME_LIMIT_BYTES)
        {
            return Err(TransportBudget);
        }
        if first.len() < 16 {
            return Err(TransportInvalid);
        }
        let length = |b: &[u8]| {
            usize::try_from(u32::from_le_bytes(
                b.try_into().map_err(|_| TransportInvalid)?,
            ))
            .map_err(|_| TransportInvalid)
        };
        check_transport_budget(
            length(&first[4..8])? as u64,
            length(&first[8..12])? as u64,
            validators,
        )?;
        let mut rest = &first[16..];
        let mut segment = |at: usize| {
            let (bytes, next) = rest
                .split_at_checked(length(&first[at..at + 4])?)
                .ok_or(TransportInvalid)?;
            rest = next;
            Ok::<_, PqQuotaError>(bytes)
        };
        let batch = segment(4)?;
        let effects = segment(8)?;
        let meta = segment(12)?;
        if !rest.is_empty() || !batch.starts_with(PQ_BINARY_BATCH_MAGIC) {
            return Err(TransportInvalid);
        }
        let reserve = frame_reserve_bytes(validators)?;
        let metadata = match &first[..4] {
            b"PQF1" if parts.is_empty() && meta.len() as u64 + 16 <= reserve => meta.to_vec(),
            b"PQD1" if meta.len() == 52 => {
                let total = length(&meta[48..])?;
                if total > Self::MAX_METADATA
                    || total as u64 + 16 <= reserve
                    || parts.len() != total.div_ceil(Self::CHUNK)
                {
                    return Err(TransportInvalid);
                }
                let mut data = Vec::new();
                for (i, part) in parts.iter().enumerate() {
                    if part.len() != 56 + Self::CHUNK.min(total - data.len())
                        || &part[..4] != b"PQC1"
                        || part[4..52] != meta[..48]
                        || length(&part[52..56])? != i
                    {
                        return Err(TransportInvalid);
                    }
                    data.extend(&part[56..]);
                }
                if Sha384::digest(&data)[..] != meta[..48] {
                    return Err(TransportInvalid);
                }
                data
            }
            _ => return Err(TransportInvalid),
        };
        Ok(Self {
            batch: batch.to_vec(),
            effects: effects.to_vec(),
            metadata,
        })
    }
}

#[cfg(test)]
mod cobalt_ownership_tests {
    use super::*;
    use crate::{
        GovernanceAmendment, GovernanceAmendmentActivationRecord, GovernanceVote,
        SignedGovernanceAuthorizationV2, GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        PQ_REHEARSAL_CHAIN_ID, PQ_REHEARSAL_GENESIS_HASH,
        SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2,
    };
    use std::collections::BTreeMap;

    fn make_amendment(
        id: &str,
        kind: &str,
        value: u32,
        h: u64,
        validators: &[String],
    ) -> GovernanceAmendment {
        let quorum = validators.len() * 2 / 3 + 1;
        let support = validators[..quorum].to_vec();
        let votes: Vec<_> = support
            .iter()
            .enumerate()
            .map(|(idx, v)| GovernanceVote {
                vote_id: format!("vote-{id}-{idx}"),
                validator: v.clone(),
                accept: true,
            })
            .collect();
        let signed_authorizations = votes
            .iter()
            .map(|v| SignedGovernanceAuthorizationV2 {
                schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.into(),
                validator: v.validator.clone(),
                vote_id: v.vote_id.clone(),
                old_registry_root: "00".repeat(48),
                committee_epoch: 0,
                proposal_slot: h,
                expires_at_height: h,
                algorithm_id: "ML-DSA-65".into(),
                signature_hex: "01".into(),
            })
            .collect();
        GovernanceAmendment {
            amendment_id: id.into(),
            chain_id: PQ_REHEARSAL_CHAIN_ID.into(),
            genesis_hash: PQ_REHEARSAL_GENESIS_HASH.into(),
            protocol_version: 1,
            instance_id: format!("inst-{id}"),
            proposal_id: format!("prop-{id}"),
            certificate_id: format!("cert-{id}"),
            proposer: validators[0].clone(),
            validators: validators.to_vec(),
            quorum,
            kind: kind.into(),
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support,
            votes,
            signed_authorizations,
        }
    }

    fn apply_with_record(
        gov: &mut GovernanceState,
        amendment: GovernanceAmendment,
        activated_height: u64,
    ) {
        let record = GovernanceAmendmentActivationRecord {
            schema: "postfiat.governance_amendment_activation_record.v1".into(),
            activation_record_id: format!("act-{}", amendment.amendment_id),
            amendment_id: amendment.amendment_id.clone(),
            chain_id: amendment.chain_id.clone(),
            genesis_hash: amendment.genesis_hash.clone(),
            protocol_version: amendment.protocol_version,
            batch_id: format!("batch-{activated_height}"),
            kind: amendment.kind.clone(),
            value: amendment.value,
            previous_value: 0,
            new_value: amendment.value,
            activation_height: 0,
            veto_until_height: 0,
            activated_height,
        };
        gov.apply(amendment);
        gov.amendment_activation_records.push(record);
    }

    #[test]
    fn single_owner_pq_quota_boundary_before_and_from_block_c() {
        assert!(is_cobalt_owned_pq_quota_setting(PROOFS));
        assert!(is_cobalt_owned_pq_quota_setting(UNITS));
        assert!(!is_cobalt_owned_pq_quota_setting(QUOTA_START));
        assert!(!is_cobalt_owned_pq_quota_setting(PRICE_START));
        assert!(!is_cobalt_owned_pq_quota_setting("V"));

        let chain = PQ_REHEARSAL_CHAIN_ID;
        let genesis = PQ_REHEARSAL_GENESIS_HASH;
        let validators: Vec<String> = (0..6).map(|i| format!("v{i}")).collect();
        let block_c = 300u64;

        let mut gov = GovernanceState::new(validators.len() as u32);
        gov.apply(make_amendment(
            "atomic",
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            1,
            1,
            &validators,
        ));
        apply_with_record(
            &mut gov,
            make_amendment("start", QUOTA_START, 164, 100, &validators),
            100,
        );

        // Pre-C (h = C - 65 = 235 -> due = C - 1 = 299): legacy change due EXACTLY at C - 1
        // MUST be accepted by legacy governance and carried over into Block C.
        let pre_c_p = make_amendment("p-8", PROOFS, 8, block_c - 65, &validators);
        let pre_c_u = make_amendment("u-2040", UNITS, 2040, block_c - 65, &validators);
        gov.validate_pq_quota_governance_subset_with_cobalt_start(
            chain,
            genesis,
            1,
            block_c - 65,
            &validators,
            true,
            Some(block_c),
            &[&pre_c_p, &pre_c_u],
        )
        .unwrap();
        apply_with_record(&mut gov, pre_c_p, block_c - 65); // due = 299 == C - 1
        apply_with_record(&mut gov, pre_c_u, block_c - 65); // due = 299 == C - 1

        // Pre-C admission at h = C - 1 (while no earlier change is pending past C - 1):
        // legacy governance still owns the parameters at h = C - 1.
        let pre_c_last_block_u =
            make_amendment("u-3000-at-c-1", UNITS, 3000, block_c - 1, &validators);
        gov.validate_pq_quota_governance_subset_with_cobalt_start(
            chain,
            genesis,
            1,
            block_c - 1,
            &validators,
            true,
            Some(block_c),
            &[&pre_c_last_block_u],
        )
        .unwrap();

        // Record a late pre-C legacy amendment whose 64-block lead lands EXACTLY at Block C
        // (h_incl = C - 64 = 236 -> due = 300 == block_c; applied on a separate state so we
        // can also test the C - 1 inclusion above cleanly) to prove due == C NEVER fires
        // once Cobalt owns the settings from C onward.
        let mut gov_with_lame_duck = gov.clone();
        let late_u = make_amendment("u-4096-at-c", UNITS, 4096, block_c - 64, &validators);
        apply_with_record(&mut gov_with_lame_duck, late_u, block_c - 64); // due = 300 == C

        // Carryover at Block C takes the exact pre-C active quota at C - 1 (8, 2040),
        // including the due == C - 1 entry and EXCLUDING the due == C lame-duck entry (8, 4096).
        let carryover = gov_with_lame_duck
            .pq_block_quota_for_cobalt_start(chain, genesis, 1, block_c)
            .unwrap();
        assert_eq!(carryover, PqBlockQuota::new(8, 2040).unwrap());
        assert_eq!(
            gov_with_lame_duck.pq_block_quota_for_cobalt_start(chain, genesis, 1, 0),
            Err(LocalUnavailable)
        );

        // Single-owner schedule across C (pricing / recovery): truncates legacy due == C
        // entry and appends validated post-C Cobalt transitions at h >= C.
        let cobalt_changes = [
            (block_c + 1, PqBlockQuota::new(8, 4080).unwrap()),
            (block_c + 2, PqBlockQuota::new(16, 4080).unwrap()),
        ];
        let merged_schedule = gov_with_lame_duck
            .pq_quota_schedule_with_cobalt(chain, genesis, 1, Some(block_c), &cobalt_changes)
            .unwrap();
        assert_eq!(
            merged_schedule,
            vec![
                (0, PqBlockQuota::default()),
                (block_c - 1, PqBlockQuota::new(8, 2040).unwrap()),
                (block_c + 1, PqBlockQuota::new(8, 4080).unwrap()),
                (block_c + 2, PqBlockQuota::new(16, 4080).unwrap()),
            ]
        );
        // Without Block C, schedule retains the legacy due == C entry when cobalt_changes is empty,
        // and fails closed if inconsistent non-empty cobalt_changes are supplied.
        assert_eq!(
            gov_with_lame_duck
                .pq_quota_schedule_with_cobalt(chain, genesis, 1, None, &[])
                .unwrap()
                .last()
                .copied(),
            Some((block_c, PqBlockQuota::new(8, 4096).unwrap()))
        );
        assert_eq!(
            gov_with_lame_duck.pq_quota_schedule_with_cobalt(
                chain,
                genesis,
                1,
                None,
                &cobalt_changes,
            ),
            Err(LocalUnavailable)
        );
        // Schedule validation rejects C == 0, pre-C Cobalt change, non-rising heights, and bad coupling.
        assert_eq!(
            gov_with_lame_duck.pq_quota_schedule_with_cobalt(chain, genesis, 1, Some(0), &[]),
            Err(LocalUnavailable)
        );
        assert_eq!(
            gov_with_lame_duck.pq_quota_schedule_with_cobalt(
                chain,
                genesis,
                1,
                Some(block_c),
                &[(block_c - 1, PqBlockQuota::new(8, 4080).unwrap())],
            ),
            Err(LocalUnavailable)
        );
        assert_eq!(
            gov_with_lame_duck.pq_quota_schedule_with_cobalt(
                chain,
                genesis,
                1,
                Some(block_c),
                &[
                    (block_c + 2, PqBlockQuota::new(8, 4080).unwrap()),
                    (block_c + 2, PqBlockQuota::new(16, 4080).unwrap()),
                ],
            ),
            Err(LocalUnavailable)
        );
        let uncoupled = PqBlockQuota {
            max_pq_proofs_per_block: 16,
            max_pq_proof_bytes_per_block: 16 * PQ_QUOTA_ARCHIVE_BYTES_PER_PROOF,
            max_pq_verify_units_per_block: 1024,
        };
        assert_eq!(
            gov_with_lame_duck.pq_quota_schedule_with_cobalt(
                chain,
                genesis,
                1,
                Some(block_c),
                &[(block_c, uncoupled)],
            ),
            Err(LocalUnavailable)
        );
        let gov = gov_with_lame_duck;

        // Before Block C (h = C - 1): resolver reads legacy governance and ignores Cobalt settings.
        let cobalt_settings =
            BTreeMap::from([(PROOFS.to_string(), 8u64), (UNITS.to_string(), 2040u64)]);
        let bogus_cobalt =
            BTreeMap::from([(PROOFS.to_string(), 16u64), (UNITS.to_string(), 4096u64)]);
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(
                chain,
                genesis,
                1,
                block_c - 1,
                Some(block_c),
                Some(&bogus_cobalt),
            )
            .unwrap(),
            PqBlockQuota::new(8, 2040).unwrap()
        );
        // Without Block C (None), legacy schedule applies normally at h = 300.
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(chain, genesis, 1, block_c, None, None)
                .unwrap(),
            PqBlockQuota::new(8, 4096).unwrap()
        );

        // From Block C onward (h == C and h > C): Cobalt is the SOLE owner.
        // The stale legacy due == 300 entry is ignored; Cobalt's (8, 2040) rules!
        for h in [block_c, block_c + 1, block_c + 64] {
            assert_eq!(
                gov.pq_block_quota_with_cobalt_at(
                    chain,
                    genesis,
                    1,
                    h,
                    Some(block_c),
                    Some(&cobalt_settings),
                )
                .unwrap(),
                PqBlockQuota::new(8, 2040).unwrap()
            );
        }
        // After a Cobalt update to (16, 4080), resolver immediately reflects Cobalt's values.
        let cobalt_updated =
            BTreeMap::from([(PROOFS.to_string(), 16u64), (UNITS.to_string(), 4080u64)]);
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(
                chain,
                genesis,
                1,
                block_c + 1,
                Some(block_c),
                Some(&cobalt_updated),
            )
            .unwrap(),
            PqBlockQuota::new(16, 4080).unwrap()
        );

        // Missing/incomplete/invalid Cobalt settings or cobalt_start_height == Some(0) fail closed.
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(chain, genesis, 1, block_c, Some(block_c), None),
            Err(LocalUnavailable)
        );
        let missing_units = BTreeMap::from([(PROOFS.to_string(), 8u64)]);
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(
                chain,
                genesis,
                1,
                block_c,
                Some(block_c),
                Some(&missing_units),
            ),
            Err(LocalUnavailable)
        );
        let bad_coupling =
            BTreeMap::from([(PROOFS.to_string(), 16u64), (UNITS.to_string(), 2040u64)]);
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(
                chain,
                genesis,
                1,
                block_c,
                Some(block_c),
                Some(&bad_coupling),
            ),
            Err(LocalUnavailable)
        );
        assert_eq!(
            gov.pq_block_quota_with_cobalt_at(
                chain,
                genesis,
                1,
                1,
                Some(0),
                Some(&cobalt_settings),
            ),
            Err(LocalUnavailable)
        );

        // From Block C onward (h == C, C + 1, and C + 64): legacy governance MUST refuse
        // pq_max_proofs_per_block_v1 and pq_max_verify_units_per_block_v1 (alone, paired, or mixed),
        // while non-Cobalt activation height gates (pq_congestion_pricing_v1_activation_height) remain valid.
        for h in [block_c, block_c + 1, block_c + 64] {
            let post_c_p = make_amendment("post-c-p", PROOFS, 4, h, &validators);
            let post_c_u = make_amendment("post-c-u", UNITS, 3000, h, &validators);
            let post_c_price =
                make_amendment("post-c-price", PRICE_START, (h + 64) as u32, h, &validators);

            assert_eq!(
                gov.validate_pq_quota_governance_subset_with_cobalt_start(
                    chain,
                    genesis,
                    1,
                    h,
                    &validators,
                    true,
                    Some(block_c),
                    &[&post_c_p],
                ),
                Err(GovernanceOrder)
            );
            assert_eq!(
                gov.validate_pq_quota_governance_subset_with_cobalt_start(
                    chain,
                    genesis,
                    1,
                    h,
                    &validators,
                    true,
                    Some(block_c),
                    &[&post_c_u],
                ),
                Err(GovernanceOrder)
            );
            assert_eq!(
                gov.validate_pq_quota_governance_subset_with_cobalt_start(
                    chain,
                    genesis,
                    1,
                    h,
                    &validators,
                    true,
                    Some(block_c),
                    &[&post_c_p, &post_c_u],
                ),
                Err(GovernanceOrder)
            );
            assert_eq!(
                gov.validate_pq_quota_governance_subset_with_cobalt_start(
                    chain,
                    genesis,
                    1,
                    h,
                    &validators,
                    true,
                    Some(block_c),
                    &[&post_c_price, &post_c_p],
                ),
                Err(GovernanceOrder)
            );
            gov.validate_pq_quota_governance_subset_with_cobalt_start(
                chain,
                genesis,
                1,
                h,
                &validators,
                true,
                Some(block_c),
                &[&post_c_price],
            )
            .unwrap();
        }
    }
}
