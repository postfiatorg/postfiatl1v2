#[path = "b23_ingress_route_authorization.rs"]
mod b23_ingress_route_authorization;

pub const GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT: &str = "yolo_target_activation_height";

pub const DEFAULT_SHIELDED_ASSET_ID: &str = "POSTFIAT";
pub const GOVERNANCE_KIND_VALIDATOR_SET: &str = "validator_set";
pub const GOVERNANCE_KIND_CRYPTO_POLICY: &str = "crypto_policy";
pub const GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH: &str = "bridge_witness_epoch";
pub const GOVERNANCE_KIND_AUTHORITY_MODE: &str = "authority_mode";
pub const COBALT_AUTHORITY_TRANSITION_SCHEMA_V1: &str =
    "postfiat.cobalt_governance_authority_transition.v1";
pub const SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1: &str =
    "postfiat.signed_cobalt_authority_transition_approval.v1";
pub const SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1: &str =
    "postfiat.signed_cobalt_validator_update_authorization.v1";
pub const COBALT_VALIDATOR_UPDATE_DECISION_CERTIFICATE_SCHEMA_V1: &str =
    "postfiat.cobalt_validator_update_decision_certificate.v1";
pub const COBALT_AUTHORITY_TRANSITION_ACTIVATE: &str = "activate_cobalt";
pub const COBALT_AUTHORITY_TRANSITION_ROLLBACK: &str = "rollback_to_foundation";
pub const COBALT_AUTHORITY_SCOPE_VALIDATOR_TRUST_V1: &str = "validator_trust_evolution_v1";
pub const GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT: &str =
    "bridge_verification_activation_height";
pub const GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT: &str =
    "orchard_aware_bridge_claim_activation_height";
pub const GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT: &str =
    "pfusdc_source_series_activation_height";
pub const GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT: &str =
    "vault_bridge_route_authority_activation_height";
pub const GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1: &str = "vault_bridge_route_v1";
pub const VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1: &str =
    "postfiat.vault_bridge.route_profile_activation.v1";
pub const VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2: &str =
    "postfiat.vault_bridge.route_profile_activation.v2";
pub const VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1: &str =
    "postfiat.vault_bridge.route_profile_record.v1";
pub const GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT: &str = "atomic_swap_activation_height";
/// Height from which an authenticated, correctly sequenced transaction that a
/// certified transparent block rejects for an effect-level reason still pays
/// its fee (burned) and consumes its sequence (`tec_` receipt codes).
pub const GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT: &str =
    "rejected_tx_fee_activation_height";
/// Height from which the `account_set` require-memo flag, `issued_payment_v2`
/// and the destination-memo check on covered payments are active.
pub const GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT: &str = "require_memo_activation_height";
/// Execution gates for the three rules above. Release 6.4 never applied the
/// original kinds after the 2026-11-12 rollout, so execution reads only these
/// v2 kinds: unset means off, and the original kinds stay parseable and stored
/// so their historical amendments still apply. Semantics match the originals:
/// for the fee and require-memo gates the latest committed amendment wins.
pub const GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT: &str =
    "rejected_tx_fee_v2_activation_height";
pub const GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT: &str =
    "require_memo_v2_activation_height";
/// Recipient-format execution gate; the earliest unpaused height wins, like
/// `recipient_format_activation_height`.
pub const GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT: &str =
    "recipient_format_v2_activation_height";
pub const GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT: &str =
    "fee_schedule_v1_activation_height";
pub const GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT: &str =
    "fee_schedule_v2_activation_height";
/// Train A governance activation gates (latest committed amendment wins).
pub const GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_fee_v1_activation_height";
pub const GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT: &str =
    "nft_scaling_v1_activation_height";
pub const GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT: &str = "asset_gate_v1_activation_height";
pub const GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT: &str =
    "dex_fill_budget_v1_activation_height";
pub const GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT: &str =
    "dex_limit_price_v1_activation_height";
/// Orchard deposit binding gate (one-way, earliest committed height wins): from
/// this height a native Orchard deposit's funding transfer must sign the digest
/// of its Orchard action, and an AssetOrchard ingress burn must sign
/// `orchard_delivery` on every genesis profile.
pub const GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT: &str =
    "orchard_deposit_binding_v1_activation_height";
/// NAVCoin vault safety gate (one-way, earliest committed height wins): from
/// this height primary redemption and NAV redeem settlement round the base
/// value down, backing capacity rounds the required backing up, the alignment
/// reserve minimum rounds up, and B23 facility minting refuses a paused route
/// or one whose live value is disabled. Unset keeps the historical rules.
pub const GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT: &str =
    "navcoin_vault_safety_v1_activation_height";
/// One-way activation for proof-backed vault bridge registration and ingress.
pub const GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT: &str =
    "vault_bridge_proof_lock_v1_activation_height";

/// Vault-bridge deposit liveness gate (one-way, earliest committed height
/// wins): from this height a pfUSDC Arc ingress proof for the pinned Arc block
/// or an older one under the pinned validator set is admitted (so several
/// deposits of one Arc block, and a late older deposit, can all be proposed),
/// and an expired, unclaimed deposit record can be proposed again with the
/// same evidence. Unset keeps the historical rules.
pub const GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT: &str =
    "vault_bridge_deposit_liveness_v1_activation_height";
/// A one-way admission cutoff. Existing records retain their original
/// identifiers and remain available to verification and settlement.
pub const GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT: &str =
    "arbitrum_bridge_retirement_v1_activation_height";
pub const GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT: &str =
    "pfusdc_arc_recovery_v1_activation_height";
/// Asset-Orchard ingress commitment binding gate (one-way, earliest committed
/// height wins): from this height `asset_orchard_ingress_v2` must carry a valid
/// `commitment_opening` whose Sinsemilla commitment under the chain's pool
/// domain opens to the burned asset's tag and exact burned amount, and
/// disclosed egress (`asset_orchard_egress_v1`) runs the governed egress policy
/// check. Unset keeps the historical rules for byte-identical archive replay.
pub const GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT: &str =
    "orchard_ingress_binding_v1_activation_height";
/// AssetOrchard sound circuits cutover gate (one-way, earliest committed height
/// wins): from this height live AssetOrchard swap verification requires
/// `asset_orchard.swap.pricing_bound.v5` and live private-egress / private-primary
/// verification requires `asset_orchard.private_egress.v3`, refusing prior
/// circuit IDs (`v4`/`v3` swap, `v2`/`v1` private egress) as replay-only.
/// Unset or below this height keeps the prior live `v4`/`v2` rules for
/// byte-identical replay.
pub const GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT: &str =
    "asset_orchard_sound_circuits_v1_activation_height";
/// Governance BFT quorum v1 (one-way, earliest committed height wins). From
/// this height every signed governance action needs a declared quorum of at
/// least the BFT quorum of the current active validators, and at least that
/// many distinct valid signatures from them: every amendment kind, every
/// validator registry update, FastSwap and FastPay installs and vault route
/// activations. Unsigned governance-agent dry-run records are refused. Higher
/// minimums that a kind already has are kept. Unset keeps the historical
/// rule, a quorum each action declares for itself, so archived chains replay
/// unchanged. A genesis may set the same height (`Genesis`).
pub const GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT: &str =
    "governance_bft_quorum_v1_activation_height";
/// FastPay committee rules v1 (earliest unpaused height wins; one-way). From
/// this height a FastPay committee install needs signatures from at least the
/// BFT quorum of the active validators, its members must be exactly the active
/// validators with their registered keys, its quorum must be the BFT quorum for
/// its size, and it must have at least four members. A lapsed order window can
/// then be followed by a rotation that starts one block after the installing
/// block, and owned deposits are refused when no committee admits orders now
/// or later.
pub const GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_committee_rules_v1_activation_height";
/// FastPay recovery v2 gate: the PR #366 reveal/decision rules (reveal
/// deduplication by order, capacity after deduplication, owner-bound replay,
/// and validator cancel attestations). Earliest committed amendment wins; a
/// genesis value (`Genesis::fastpay_recovery_v2_activation_height`) wins over it.
pub const GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT: &str =
    "fastpay_recovery_v2_activation_height";
pub const GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_pruning_v1_activation_height";
pub const GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_redemption_v1_activation_height";
pub const GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_strict_votes_v1_activation_height";
pub const GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT: &str =
    "escrow_security_v2_activation_height";
/// Solana bridge epoch-history pruning and `MAX_EPOCH_LAG` enforcement gate.
pub const GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT: &str =
    "solana_epoch_history_bounds_v1_activation_height";
/// NAVCoin strict valuation-unit scaling gate: fixed `10^6` for `usdc`/`micro_usd`
/// and explicit rejection of unknown/overflowing valuation units.
pub const GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT: &str =
    "navcoin_valuation_scale_v1_activation_height";
pub const GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT: &str =
    "bridge_quorum_policy_v2_activation_height";
pub const GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT: &str =
    "bridge_cancel_v2_activation_height";
pub const GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT: &str =
    "navcoin_overlay_guardrails_v1_activation_height";
pub const GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT: &str =
    "replicated_state_v2_activation_height";
pub const GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT: &str =
    "bridge_exit_root_activation_height";
/// Height from which block headers carry `external_lane_export_root` and
/// `external_lane_export_v1` is applied, on a chain whose genesis does not set it.
pub const GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT: &str =
    "external_lane_export_root_activation_height";
/// Height from which consensus v2 timeout certificates use
/// `ConsensusV2TimeoutQcRule::MergeSameBlock`, on a chain whose genesis does
/// not set it. The lowest unpaused amendment wins.
pub const GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT: &str =
    "consensus_v2_timeout_qc_merge_activation_height";
/// Signed amendment value is the earliest candidate height. Zero pauses Shield/Internal
/// while leaving `Mode::Exit` open (two-tier circuit breaker).
pub const PQ_REHEARSAL_V1: &str = "pq_payment_rehearsal_v1";
/// Emergency exit-freeze amendment. `value` is the inclusive block height through
/// which `Mode::Exit` is halted (`0` lifts an active freeze early). Hard-capped at
/// `MAX_PQ_EXIT_FREEZE_BLOCKS` (~7 days at 1 s blocks) past inclusion height so an
/// indefinite exit freeze is impossible at the protocol layer, and requires an
/// elevated validator supermajority (`pq_exit_freeze_quorum`).
pub const PQ_EXIT_FREEZE_UNTIL_V1: &str = "pq_exit_freeze_until_v1";
pub const MAX_PQ_EXIT_FREEZE_BLOCKS: u64 = 604_800;

pub fn pq_exit_freeze_quorum(validator_count: usize) -> usize {
    if validator_count == 0 {
        0
    } else {
        ((5 * validator_count) / 6 + 1).min(validator_count)
    }
}

/// The rehearsal enables exactly one source series. Its optional fee suffix is
/// covered by the signed amendment kind. The value remains the activation height.
pub const PQ_REHEARSAL_FEE_PREFIX: &str = "pq_payment_rehearsal_v1:fee:";
pub const PQ_FEE_WITHDRAW_PREFIX: &str = "pq_private_fee_withdraw_v1:";
pub fn pq_rehearsal_fee(kind: &str) -> Option<u64> {
    let text = kind.strip_prefix(PQ_REHEARSAL_FEE_PREFIX)?;
    let amount: u64 = text.parse().ok()?;
    (amount > 0 && amount.to_string() == text).then_some(amount)
}

pub fn is_pq_rehearsal_kind(kind: &str) -> bool {
    kind == PQ_REHEARSAL_V1 || pq_rehearsal_fee(kind).is_some()
}

pub fn pq_fee_withdraw_recipient(kind: &str) -> Option<&str> {
    let recipient = kind.strip_prefix(PQ_FEE_WITHDRAW_PREFIX)?;
    pq_payment::destination(recipient).ok()?;
    Some(recipient)
}

pub const PQ_REHEARSAL_CHAIN_ID: &str = "postfiat-pfsh02-m1-disposable";
pub const PQ_REHEARSAL_GENESIS_HASH: &str = "e9c735eecfc4550f152330b52f782de84eea2aa7d59dc7e9e317718ed2ba28473854f0cb7c6c972f7f2825ba944b72e8";
pub const PQ_DEVNET_CHAIN_ID: &str = "postfiat-wan-devnet-2";
pub const PQ_DEVNET_GENESIS_HASH: &str = "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9";

pub fn pq_rehearsal_domain(chain: &str, genesis: &str) -> bool {
    (chain == PQ_REHEARSAL_CHAIN_ID && genesis == PQ_REHEARSAL_GENESIS_HASH)
        || (chain == PQ_DEVNET_CHAIN_ID && genesis == PQ_DEVNET_GENESIS_HASH)
}

pub fn pq_fee_governance_kind(kind: &str) -> bool {
    pq_rehearsal_fee(kind).is_some()
        || pq_fee_withdraw_recipient(kind).is_some()
        || kind == PQ_EXIT_FREEZE_UNTIL_V1
}

/// Exact development source series selected by the rehearsal amendment.
pub const PQ_REHEARSAL_ISSUE: &str = "bbf2fb96437f2e87ff3b470f19aa2455ae226ab810b06b64ab327b0daa71a2d1ad14638a107b7bbd3b0cf3a6f4d56269";
/// Published M2 archive vector. Account settlement has no enabled route for this issue.
pub const PQ_ARCHIVE_FIXTURE_ISSUE: &str = "a1c5b7e096966c3736cbcf2291c0d10a166f3c2edee2d7c5faf9c870c565d0009ad5b0e23e1dbdee4ca9f7e07b954cb8";
pub const PQ_REHEARSAL_PROOFS: usize = 4;
pub const PQ_REHEARSAL_BYTES: usize = PQ_REHEARSAL_PROOFS * pq_payment::ARCHIVE_LIMIT;
/// Profile-1 storage allocation per payment, in addition to its body and
/// detached batch reference. The 238-byte MAC envelope/newline and 96-byte
/// body key cover both supported archive backends.
pub const PQ_REHEARSAL_ARCHIVE_OVERHEAD: usize = 334;
pub const PQ_REHEARSAL_MIN_FEE: u64 = 1;

pub const GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT: &str =
    "shielded_atomic_batch_activation_height";
/// First block height at which an at-NAV Asset-Orchard swap pricing claim
/// must be fresh, priced against the base NAV asset's governed settlement
/// asset and labelled with the validator policy's mode. `value` is the
/// effective height; it must be scheduled strictly after its amendment block
/// and the earliest unpaused height wins. Absent by default, so historical
/// blocks replay unchanged.
pub const GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT: &str =
    "asset_orchard_pricing_enforcement_activation_height";
/// Optional payload of the pricing enforcement: `value` is the maximum age in
/// blocks of the latest finalized NAV epoch at the inclusion height (nonzero;
/// the latest unpaused amendment wins). Absent, the NAV asset's proof-profile
/// `max_epoch_gap_blocks` applies.
pub const GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS: &str =
    "asset_orchard_pricing_max_nav_age_blocks";
/// First block height from which every Asset-Orchard private egress must be
/// bound to a governed egress policy for its asset; an asset with no
/// effective record is then refused. `value` is the height, scheduled
/// strictly after its amendment block; the earliest unpaused height wins.
pub const GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT: &str =
    "asset_orchard_egress_policy_activation_height";
/// Governed egress policy record, version 1. The amendment kind is
/// `asset_orchard_egress_policy_v1:<asset_id>:<disclosure_schema_hash>:<policy_id>`
/// and its `value` is the record's effective height. See
/// [`AssetOrchardEgressPolicyRecordV1`].
pub const GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1: &str =
    "asset_orchard_egress_policy_v1";
/// The disclosure schema a version-1 record governs: a private egress
/// discloses exactly its public payload (destination, asset, amount, fee,
/// anchor and nullifier), and its `disclosure_hash` must equal the record's
/// `disclosure_schema_hash`, the hash of the governed schema document.
pub const ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1: &str =
    "postfiat.asset_orchard.private_egress.disclosure.v1";
/// Longest policy id that keeps a version-1 record kind within the 256-byte
/// governance text bound.
pub const ASSET_ORCHARD_EGRESS_POLICY_ID_MAX_BYTES: usize = 31;
/// First block height at which execution rejects transactions whose
/// destination address fields are not canonical PFTL addresses. Absent by
/// default, so historical blocks replay unchanged.
pub const GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT: &str =
    "recipient_format_activation_height";
pub const GOVERNANCE_KIND_STORAGE_COMMITMENT_ACTIVATION: &str = "storage_commitment_activation";
pub const GOVERNANCE_KIND_STORAGE_COMMITMENT_CANCELLATION: &str = "storage_commitment_cancellation";
pub const STORAGE_COMMITMENT_ACTIVATION_SCHEMA_V1: &str =
    "postfiat.storage_commitment_activation.v1";
pub const STORAGE_COMMITMENT_CANCELLATION_SCHEMA_V1: &str =
    "postfiat.storage_commitment_cancellation.v1";
pub const STORAGE_COMMITMENT_FEATURE_ID_V1: &str = "ordered_history_redb_v1";
pub const STORAGE_COMMITMENT_LEGACY_VERSION_V1: &str = "postfiat.replicated_state.v1";
pub const STORAGE_COMMITMENT_NEW_VERSION_V1: &str = "postfiat.replicated_state.v2";
pub const STORAGE_COMMITMENT_VERIFIER_VERSION_V2: &str = "postfiat.storage_verifier.v2";
pub const GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE: &str = "atomic_swap_pause";
pub const GOVERNANCE_KIND_ORCHARD_POOL_PAUSE: &str = "orchard_pool_pause";
pub const GOVERNANCE_AUTHORITY_MODE_FOUNDATION: u32 = 0;
pub const GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED: u32 = 1;
pub const GOVERNANCE_AMENDMENT_ACTIVATION_SCHEMA: &str =
    "postfiat.governance_amendment_activation.v1";
pub const GOVERNANCE_AMENDMENT_SUPERSESSION_SCHEMA: &str =
    "postfiat.governance_amendment_supersession.v1";
pub const GOVERNANCE_AMENDMENT_ROLLBACK_SCHEMA: &str = "postfiat.governance_amendment_rollback.v1";
pub const GOVERNANCE_AGENT_DRY_RUN_AMENDMENT_SCHEMA: &str =
    "postfiat.governance_agent_dry_run_amendment.v1";
pub const GOVERNANCE_AGENT_DRY_RUN_RECORD_SCHEMA: &str =
    "postfiat.governance_agent_dry_run_record.v1";
pub const GOVERNANCE_AGENT_ACTION_MODE_DRY_RUN_VALIDATE: &str = "DryRunValidate";
pub const TURNSTILE_KIND_BOOTSTRAP_DEPOSIT: &str = "bootstrap_deposit";
pub const TURNSTILE_KIND_POOL_MIGRATION: &str = "pool_migration";
pub const TURNSTILE_KIND_ORCHARD_DEPOSIT: &str = "orchard_deposit";
pub const DEBUG_SHIELDED_POOL_ID: &str = "debug-shielded-pool-v1";

mod u128_hex_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &u128, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&format!("{value:032x}"))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<u128, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        if value.len() != 32 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom(
                "expected a 32-character hexadecimal u128 string",
            ));
        }
        u128::from_str_radix(&value, 16).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedNote {
    pub note_id: String,
    pub commitment: String,
    pub position: u64,
    pub owner: String,
    pub asset_id: String,
    pub value: u64,
    pub rho: String,
    pub memo: String,
    pub created_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqFixtureState {
    pub commitments: Vec<String>,
    pub spent_serials: Vec<String>,
    pub root: String,
    pub reserve: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedState {
    #[serde(default)]
    pub next_note_position: u64,
    pub notes: Vec<ShieldedNote>,
    pub nullifiers: Vec<String>,
    #[serde(default)]
    pub turnstile_events: Vec<TurnstileEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard: Option<OrchardPoolState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_fixture: Option<PqFixtureState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_pool_v1: Option<pq_payment::PqPool>,
}

impl ShieldedState {
    pub fn asset_orchard_balances(&self) -> &[AssetOrchardAssetBalance] {
        self.orchard
            .as_ref()
            .map_or(&[], |pool| pool.asset_orchard_balances.as_slice())
    }

    pub fn empty() -> Self {
        Self {
            pq_fixture: None,
            pq_pool_v1: None,
            next_note_position: 0,
            notes: Vec::new(),
            nullifiers: Vec::new(),
            turnstile_events: Vec::new(),
            orchard: None,
        }
    }

    pub fn note(&self, note_id: &str) -> Option<&ShieldedNote> {
        self.notes.iter().find(|note| note.note_id == note_id)
    }

    pub fn is_nullified(&self, nullifier: &str) -> bool {
        self.nullifiers.iter().any(|existing| existing == nullifier)
    }
}

/// The sequence alone is consensus data. Keep historical insertion order (including
/// duplicates for the state validator) and rebuild the lookup on deserialization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct IndexedNullifiers {
    ordered: Vec<String>,
    #[serde(skip)]
    index: std::collections::BTreeSet<String>,
}

impl IndexedNullifiers {
    pub fn push(&mut self, value: String) {
        self.index.insert(value.clone());
        self.ordered.push(value);
    }

    pub fn contains(&self, value: &str) -> bool {
        self.index.contains(value)
    }
}

impl Extend<String> for IndexedNullifiers {
    fn extend<I: IntoIterator<Item = String>>(&mut self, values: I) {
        for value in values {
            self.push(value);
        }
    }
}

impl FromIterator<String> for IndexedNullifiers {
    fn from_iter<I: IntoIterator<Item = String>>(values: I) -> Self {
        let mut indexed = Self::default();
        indexed.extend(values);
        indexed
    }
}

impl std::ops::Deref for IndexedNullifiers {
    type Target = [String];
    fn deref(&self) -> &Self::Target {
        &self.ordered
    }
}

impl<'a> IntoIterator for &'a IndexedNullifiers {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.ordered.iter()
    }
}

impl<'de> Deserialize<'de> for IndexedNullifiers {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<String>::deserialize(deserializer).map(|values| values.into_iter().collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardPoolState {
    pub pool_id: String,
    pub nullifiers: IndexedNullifiers,
    pub output_commitments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontier_cache: Option<OrchardFrontierCache>,
    pub encrypted_outputs: Vec<OrchardEncryptedOutputRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_commitment_records: Vec<OrchardAssetCommitmentRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_orchard_outputs: Vec<AssetOrchardEncryptedOutputRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_orchard_balances: Vec<AssetOrchardAssetBalance>,
    #[serde(default)]
    pub root_history: Vec<OrchardRootRecord>,
    pub accepted_anchors: Vec<String>,
    #[serde(default)]
    pub value_balance_total: i64,
    #[serde(default)]
    pub turnstile_deposit_total: u64,
    #[serde(default)]
    pub fee_burn_total: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub withdraw_total: u64,
}

impl OrchardPoolState {
    pub fn empty(pool_id: impl Into<String>) -> Self {
        Self {
            pool_id: pool_id.into(),
            nullifiers: IndexedNullifiers::default(),
            output_commitments: Vec::new(),
            frontier_cache: None,
            encrypted_outputs: Vec::new(),
            asset_commitment_records: Vec::new(),
            asset_orchard_outputs: Vec::new(),
            asset_orchard_balances: Vec::new(),
            root_history: Vec::new(),
            accepted_anchors: Vec::new(),
            value_balance_total: 0,
            turnstile_deposit_total: 0,
            fee_burn_total: 0,
            withdraw_total: 0,
        }
    }

    pub fn is_nullified(&self, nullifier: &str) -> bool {
        self.nullifiers.contains(nullifier)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardFrontierCache {
    pub output_count: u64,
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_leaf: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ommers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardRootRecord {
    pub root: String,
    pub output_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardEncryptedOutputRecord {
    pub cmx: String,
    pub epk: String,
    pub enc_ciphertext: String,
    pub out_ciphertext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_ciphertext: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardAssetCommitmentRecord {
    pub output_commitment: String,
    pub asset_commitment: String,
    pub value_commitment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardEncryptedOutputRecord {
    pub output_commitment: String,
    pub encrypted_output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardAssetBalance {
    pub asset_id: String,
    pub ingress_total: u64,
    pub egress_total: u64,
    pub live_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnstileEvent {
    pub event_id: String,
    pub kind: String,
    pub owner: String,
    pub asset_id: String,
    pub amount: u64,
    pub note_id: String,
    pub source_pool: String,
    pub target_pool: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnstileSummary {
    pub event_count: u64,
    pub bootstrap_deposit_total: u64,
    pub migration_total: u64,
    pub orchard_deposit_total: u64,
    pub events: Vec<TurnstileEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedSpendResult {
    pub spend_id: String,
    pub spent_note_id: String,
    pub nullifier: String,
    pub outputs: Vec<ShieldedNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldMintAction {
    pub owner: String,
    pub asset_id: String,
    pub amount: u64,
    pub memo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldSpendAction {
    pub note_id: String,
    pub to: String,
    pub amount: u64,
    pub memo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldMigrateAction {
    pub note_id: String,
    pub target_pool: String,
    pub memo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardActionPayload {
    pub action_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardWithdrawActionPayload {
    pub action_json: String,
    pub to: String,
    pub amount: u64,
    pub fee: u64,
    pub policy_id: String,
    pub disclosure_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardDepositActionPayload {
    pub action_json: String,
    pub funding_transfer: SignedTransfer,
    pub amount: u64,
    pub fee: u64,
    pub policy_id: String,
    pub disclosure_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchardRelayerFeeV1 {
    pub fee_payer: String,
    pub sequence: u64,
    pub relayer_fee_pft: u64,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedSwapActionPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayer: Option<OrchardRelayerFeeV1>,
    pub swap_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardIngressNote {
    pub diversifier: String,
    pub g_d: String,
    pub pk_d: String,
    #[serde(with = "u128_hex_serde")]
    pub asset_tag_lo: u128,
    #[serde(with = "u128_hex_serde")]
    pub asset_tag_hi: u128,
    pub value: u64,
    pub rho: String,
    pub psi: String,
    pub rcm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardIngressActionPayload {
    pub burn_transaction: SignedAssetTransaction,
    pub pool_id: String,
    pub asset_id: String,
    pub amount: u64,
    pub output_commitment: String,
    pub encrypted_output: String,
    pub note: AssetOrchardIngressNote,
}

/// Minimal commitment opening for `AssetOrchardIngressV2ActionPayload`.
///
/// Carries only the five commitment inputs not already public on the ingress
/// payload (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) so consensus can recompute the
/// Sinsemilla note commitment against the chain's `pool_domain`,
/// `AssetTag(asset_id)` and burned `amount`. Omits `diversifier` (unused in
/// `cmx`) and all spend/nullifier/viewing secrets (`nk`, `rivk`,
/// `spend_auth_signing_key`, `rseed`), so the note's nullifier stays hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardIngressCommitmentOpening {
    pub g_d: String,
    pub pk_d: String,
    pub rho: String,
    pub psi: String,
    pub rcm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardIngressV2ActionPayload {
    pub burn_transaction: SignedAssetTransaction,
    pub pool_id: String,
    pub asset_id: String,
    pub amount: u64,
    pub output_commitment: String,
    pub encrypted_output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commitment_opening: Option<AssetOrchardIngressCommitmentOpening>,
}

/// Archive-only V1 includes the public note opening in its delivery commitment.
pub fn historical_asset_orchard_delivery(
    hash: root_accounts::ChainHash,
    pool: &str,
    asset: &str,
    amount: u64,
    commitment: &str,
    ciphertext: &str,
    note: &AssetOrchardIngressNote,
) -> String {
    let fields = serde_json::to_vec(&(pool, asset, amount, commitment, ciphertext, note))
        .expect("serializable historical Orchard fields");
    postfiat_crypto_provider::bytes_to_hex(&hash.digest(&[
        b"postfiat.account.orchard.historical-delivery.v1\0",
        &fields,
    ]))
}

/// The signed burn commits to every note-delivery field independently of its witnesses.
pub fn asset_orchard_account_delivery(
    hash: root_accounts::ChainHash,
    pool: &str,
    asset: &str,
    amount: u64,
    commitment: &str,
    ciphertext: &str,
    opening: Option<&AssetOrchardIngressCommitmentOpening>,
) -> String {
    let fields = serde_json::to_vec(&(pool, asset, amount, commitment, ciphertext, opening))
        .expect("serializable Orchard delivery fields");
    postfiat_crypto_provider::bytes_to_hex(
        &hash.digest(&[b"postfiat.account.orchard.delivery.v1\0", &fields]),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardEgressActionPayload {
    pub pool_id: String,
    pub to: String,
    pub asset_id: String,
    pub amount: u64,
    pub output_commitment: String,
    pub nullifier: String,
    pub note: AssetOrchardIngressNote,
    pub nk: String,
    pub rivk: String,
    pub spend_auth_verification_key: String,
    pub spend_auth_randomizer: String,
    pub randomized_verification_key: String,
    pub spend_authorization_signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedFundingPolicy {
    pub asset_id: String,
    pub association_key: [u8; 32],
    pub venue_key: [u8; 32],
    pub dex: String,
    pub market: String,
}

/// Reuse the v3 private-egress circuit on an independently approved tree.
/// All other public inputs come directly from the spending action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssociationProof {
    pub root: String,
    pub root_signature: Vec<u8>,
    pub randomized_verification_key: String,
    pub proof: String,
    pub spend_authorization_signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueAdmission {
    pub dex: String,
    pub market: String,
    pub dex_index: u32,
    pub market_index: u32,
    pub asset_id: u32,
    pub halt_trading: bool,
    pub available: bool,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardPrivateEgressActionPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayer: Option<OrchardRelayerFeeV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub association: Option<AssociationProof>,
    pub version: u16,
    pub schema: String,
    pub pool_id: String,
    pub to: String,
    pub asset_id: String,
    pub amount: u64,
    pub fee: u64,
    pub policy_id: String,
    pub disclosure_hash: String,
    pub proof_system_id: String,
    pub circuit_id: String,
    pub pool_domain: String,
    pub anchor: String,
    pub nullifier: String,
    pub randomized_verification_key: String,
    #[serde(with = "u128_hex_serde")]
    pub asset_tag_lo: u128,
    #[serde(with = "u128_hex_serde")]
    pub asset_tag_hi: u128,
    pub exit_binding_hash: String,
    pub proof: String,
    pub spend_authorization_signature: String,
}

/// Versioned private-primary issue action.
///
/// The Halo2 proof consumes one retained Asset-Orchard settlement note. The
/// primary-market fields are public consensus bindings: validators resolve the
/// two issued assets from `route_id`, enforce the governed price/capacity
/// transition, append the encrypted NAV output, and allocate one export
/// entitlement atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardPrivatePrimaryIssueActionPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayer: Option<OrchardRelayerFeeV1>,
    pub version: u16,
    pub schema: String,
    pub pool_id: String,
    pub route_id: String,
    pub subscriber: String,
    pub ethereum_recipient: String,
    pub reservation_id: String,
    pub subscription_nonce: String,
    pub route_epoch: u64,
    pub policy_epoch: u64,
    pub policy_hash: String,
    pub pricing_nav_epoch: u64,
    pub pricing_reserve_packet_hash: String,
    pub mint_amount_atoms: u64,
    pub settlement_value_atoms: u64,
    pub expires_at_height: u64,
    pub output_commitment: String,
    pub encrypted_output: String,
    pub output_validity_action_json: String,
    pub proof_system_id: String,
    pub circuit_id: String,
    pub pool_domain: String,
    pub anchor: String,
    pub nullifier: String,
    pub randomized_verification_key: String,
    #[serde(with = "u128_hex_serde")]
    pub settlement_asset_tag_lo: u128,
    #[serde(with = "u128_hex_serde")]
    pub settlement_asset_tag_hi: u128,
    #[serde(with = "u128_hex_serde")]
    pub native_nav_asset_tag_lo: u128,
    #[serde(with = "u128_hex_serde")]
    pub native_nav_asset_tag_hi: u128,
    pub primary_binding_hash: String,
    pub proof: String,
    pub spend_authorization_signature: String,
}

/// Private-primary redemption uses the same bounded wire fields and pinned
/// one-note proof container as private-primary issuance.  The action `schema`
/// is consensus-significant and selects the opposite input/output asset
/// semantics; it is never accepted by the issuance transition.
pub type AssetOrchardPrivatePrimaryRedeemActionPayload =
    AssetOrchardPrivatePrimaryIssueActionPayload;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
#[allow(clippy::large_enum_variant)]
pub enum ShieldedAction {
    #[serde(rename = "shield_mint")]
    Mint(ShieldMintAction),
    #[serde(rename = "shield_spend")]
    Spend(ShieldSpendAction),
    #[serde(rename = "shield_migrate")]
    Migrate(ShieldMigrateAction),
    #[serde(rename = "orchard_action_v1")]
    OrchardV1(OrchardActionPayload),
    #[serde(rename = "orchard_withdraw_v1")]
    OrchardWithdrawV1(OrchardWithdrawActionPayload),
    #[serde(rename = "orchard_deposit_v1")]
    OrchardDepositV1(OrchardDepositActionPayload),
    #[serde(rename = "shielded_swap_v1")]
    ShieldedSwapV1(ShieldedSwapActionPayload),
    #[serde(rename = "asset_orchard_ingress_v1")]
    AssetOrchardIngressV1(AssetOrchardIngressActionPayload),
    #[serde(rename = "asset_orchard_ingress_v2")]
    AssetOrchardIngressV2(AssetOrchardIngressV2ActionPayload),
    #[serde(rename = "asset_orchard_egress_v1")]
    AssetOrchardEgressV1(AssetOrchardEgressActionPayload),
    #[serde(rename = "asset_orchard_private_egress_v1")]
    AssetOrchardPrivateEgressV1(AssetOrchardPrivateEgressActionPayload),
    #[serde(rename = "asset_orchard_private_primary_issue_v1")]
    AssetOrchardPrivatePrimaryIssueV1(AssetOrchardPrivatePrimaryIssueActionPayload),
    #[serde(rename = "asset_orchard_private_primary_redeem_v1")]
    AssetOrchardPrivatePrimaryRedeemV1(AssetOrchardPrivatePrimaryRedeemActionPayload),
    #[serde(rename = "pq_payment_v1")]
    PqPaymentV1(pq_payment::PqPayment),
    #[serde(rename = "pq_fixture_hop")]
    PqFixtureHop { payment_hex: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedActionBatch {
    pub batch_id: String,
    #[serde(default, skip_serializing_if = "shielded_batch_atomic_is_false")]
    pub atomic: bool,
    pub actions: Vec<ShieldedAction>,
}

fn shielded_batch_atomic_is_false(value: &bool) -> bool {
    !*value
}

impl ShieldedActionBatch {
    /// Inspect only action kinds, without decoding payment bodies or proofs.
    pub fn contains_pq_json(raw: &str) -> Result<bool, serde_json::Error> {
        #[derive(Deserialize)]
        struct Kinds {
            actions: Vec<Kind>,
        }
        #[derive(Deserialize)]
        struct Kind {
            kind: String,
        }
        Ok(serde_json::from_str::<Kinds>(raw)?
            .actions
            .iter()
            .any(|a| a.kind == "pq_payment_v1"))
    }

    pub fn new(batch_id: impl Into<String>, actions: Vec<ShieldedAction>) -> Self {
        Self {
            batch_id: batch_id.into(),
            atomic: false,
            actions,
        }
    }

    pub fn new_atomic(batch_id: impl Into<String>, actions: Vec<ShieldedAction>) -> Self {
        Self {
            batch_id: batch_id.into(),
            atomic: true,
            actions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShieldedDisclosure {
    pub note: ShieldedNote,
    pub nullifier: String,
    pub spent: bool,
}

pub const DEFAULT_BRIDGE_DOMAIN_ID: &str = "local-sim";
pub const BRIDGE_DIRECTION_INBOUND: &str = "inbound";
pub const BRIDGE_DIRECTION_OUTBOUND: &str = "outbound";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeDomain {
    pub domain_id: String,
    pub name: String,
    #[serde(default)]
    pub source_chain: String,
    #[serde(default)]
    pub target_chain: String,
    #[serde(default)]
    pub bridge_id: String,
    #[serde(default)]
    pub door_account: String,
    pub inbound_cap: u64,
    pub outbound_cap: u64,
    pub inbound_used: u64,
    pub outbound_used: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeDomainSpec {
    pub domain_id: String,
    pub name: String,
    pub source_chain: String,
    pub target_chain: String,
    pub bridge_id: String,
    pub door_account: String,
    pub inbound_cap: u64,
    pub outbound_cap: u64,
}

impl BridgeDomainSpec {
    pub fn new(
        domain_id: impl Into<String>,
        name: impl Into<String>,
        inbound_cap: u64,
        outbound_cap: u64,
    ) -> Self {
        let domain_id = domain_id.into();
        let source_chain = domain_id.clone();
        let target_chain = "postfiat-local".to_string();
        let bridge_id = domain_id.clone();
        let door_account = format!("door:{domain_id}");
        Self {
            domain_id,
            name: name.into(),
            source_chain,
            target_chain,
            bridge_id,
            door_account,
            inbound_cap,
            outbound_cap,
        }
    }
}

impl BridgeDomain {
    pub fn new(
        domain_id: impl Into<String>,
        name: impl Into<String>,
        inbound_cap: u64,
        outbound_cap: u64,
    ) -> Self {
        Self::with_metadata(BridgeDomainSpec::new(
            domain_id,
            name,
            inbound_cap,
            outbound_cap,
        ))
    }

    pub fn with_metadata(spec: BridgeDomainSpec) -> Self {
        Self {
            domain_id: spec.domain_id,
            name: spec.name,
            source_chain: spec.source_chain,
            target_chain: spec.target_chain,
            bridge_id: spec.bridge_id,
            door_account: spec.door_account,
            inbound_cap: spec.inbound_cap,
            outbound_cap: spec.outbound_cap,
            inbound_used: 0,
            outbound_used: 0,
            paused: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeWitnessAttestation {
    pub attestation_id: String,
    #[serde(default)]
    pub chain_id: String,
    #[serde(default)]
    pub genesis_hash: String,
    #[serde(default)]
    pub protocol_version: u32,
    pub signer: String,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeTransfer {
    pub transfer_id: String,
    pub domain_id: String,
    #[serde(default)]
    pub source_chain: String,
    #[serde(default)]
    pub target_chain: String,
    #[serde(default)]
    pub bridge_id: String,
    #[serde(default)]
    pub door_account: String,
    pub direction: String,
    pub from: String,
    pub to: String,
    pub asset_id: String,
    pub amount: u64,
    pub witness_id: String,
    pub witness_epoch: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness_attestation: Option<BridgeWitnessAttestation>,
    pub sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeDomainAction {
    pub domain_id: String,
    pub name: String,
    #[serde(default)]
    pub source_chain: String,
    #[serde(default)]
    pub target_chain: String,
    #[serde(default)]
    pub bridge_id: String,
    #[serde(default)]
    pub door_account: String,
    pub inbound_cap: u64,
    pub outbound_cap: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeTransferAction {
    pub domain_id: String,
    pub direction: String,
    pub from: String,
    pub to: String,
    pub asset_id: String,
    pub amount: u64,
    pub witness_id: String,
    pub witness_epoch: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness_attestation: Option<BridgeWitnessAttestation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgePauseAction {
    pub domain_id: String,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum BridgeAction {
    #[serde(rename = "bridge_domain")]
    Domain(BridgeDomainAction),
    #[serde(rename = "bridge_transfer")]
    Transfer(BridgeTransferAction),
    #[serde(rename = "bridge_pause")]
    Pause(BridgePauseAction),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeActionBatch {
    pub batch_id: String,
    pub actions: Vec<BridgeAction>,
}

impl BridgeActionBatch {
    pub fn new(batch_id: impl Into<String>, actions: Vec<BridgeAction>) -> Self {
        Self {
            batch_id: batch_id.into(),
            actions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeState {
    pub domains: Vec<BridgeDomain>,
    pub transfers: Vec<BridgeTransfer>,
    pub replay_cache: Vec<String>,
}

pub const BRIDGE_REPLAY_CACHE_MAX_ENTRIES: usize = 4_096;
pub const BRIDGE_REPLAY_CACHE_EPOCH_RETENTION: u32 = 2;

impl BridgeState {
    pub fn empty() -> Self {
        Self {
            domains: Vec::new(),
            transfers: Vec::new(),
            replay_cache: Vec::new(),
        }
    }

    pub fn domain(&self, domain_id: &str) -> Option<&BridgeDomain> {
        self.domains
            .iter()
            .find(|domain| domain.domain_id == domain_id)
    }

    pub fn domain_mut(&mut self, domain_id: &str) -> Option<&mut BridgeDomain> {
        self.domains
            .iter_mut()
            .find(|domain| domain.domain_id == domain_id)
    }

    pub fn has_witness(&self, witness_id: &str) -> bool {
        self.replay_cache
            .iter()
            .any(|existing| existing == witness_id)
    }

    pub fn has_witness_replay(
        &self,
        domain_id: &str,
        witness_epoch: u32,
        witness_id: &str,
    ) -> bool {
        let replay_key = bridge_witness_replay_key(domain_id, witness_epoch, witness_id);
        self.has_witness(&replay_key)
            || self.transfers.iter().any(|transfer| {
                transfer.domain_id == domain_id
                    && transfer.witness_epoch == witness_epoch
                    && transfer.witness_id == witness_id
            })
    }

    pub fn record_witness_replay(&mut self, domain_id: &str, witness_epoch: u32, witness_id: &str) {
        let replay_key = bridge_witness_replay_key(domain_id, witness_epoch, witness_id);
        if !self.has_witness(&replay_key) {
            self.replay_cache.push(replay_key);
        }
        self.prune_replay_cache(domain_id, witness_epoch);
    }

    fn prune_replay_cache(&mut self, domain_id: &str, witness_epoch: u32) {
        let minimum_epoch = witness_epoch.saturating_sub(BRIDGE_REPLAY_CACHE_EPOCH_RETENTION);
        self.replay_cache.retain(|entry| {
            let Some((entry_domain, entry_epoch, _)) = parse_bridge_witness_replay_key(entry)
            else {
                return false;
            };
            entry_domain != domain_id || entry_epoch >= minimum_epoch
        });
        if self.replay_cache.len() > BRIDGE_REPLAY_CACHE_MAX_ENTRIES {
            let remove_count = self.replay_cache.len() - BRIDGE_REPLAY_CACHE_MAX_ENTRIES;
            self.replay_cache.drain(..remove_count);
        }
    }
}

fn bridge_witness_replay_key(domain_id: &str, witness_epoch: u32, witness_id: &str) -> String {
    format!("{domain_id}:{witness_epoch}:{witness_id}")
}

fn parse_bridge_witness_replay_key(value: &str) -> Option<(&str, u32, &str)> {
    let (domain_id, rest) = value.split_once(':')?;
    let (epoch, witness_id) = rest.split_once(':')?;
    Some((domain_id, epoch.parse().ok()?, witness_id))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeRouteProfileActivationV1 {
    pub schema: String,
    pub profile: VaultBridgeRouteProfileV1,
    pub amendment: GovernanceAmendment,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier4_finality_bootstrap: Option<EthereumArbitrumFinalityStateV2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc_finality_bootstrap: Option<PfUsdcArcFinalityStateV1>,
    /// Beacon anchor for the `sp1-ethereum-finality-v1` lane (R2-1). Without
    /// one pinned here, that lane admits no deposit at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beacon_finality_bootstrap: Option<PfUsdcBeaconFinalityStateV1>,
}

pub const ARBITRUM_SEPOLIA_CHAIN_ID: u64 = 421_614;

/// Historical proof kinds and the older observer routes both identify Arbitrum.
/// These identifiers remain valid in wire formats and committed state.
pub fn is_arbitrum_bridge(verifier_kind: &str, chain_id: u64) -> bool {
    matches!(
        verifier_kind,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1 | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1
    ) || matches!(chain_id, ARBITRUM_ONE_CHAIN_ID | ARBITRUM_SEPOLIA_CHAIN_ID)
}

impl VaultBridgeRouteProfileActivationV1 {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(state) = self.beacon_finality_bootstrap.as_ref() {
            state.validate()?;
        }
        if self.profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1
            && self.schema != VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
        {
            return Err(
                "Arc route activation requires bootstrap-bound authorization v2".to_string(),
            );
        }
        self.validate_for_replay()
    }

    /// Historical V1 is replay-only; live admission must call `validate`.
    pub fn validate_for_replay(&self) -> Result<(), String> {
        if self.schema != VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1
            && self.schema != VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
        {
            return Err("vault bridge route profile activation schema mismatch".to_string());
        }
        self.profile.validate()?;
        let profile_hash = self.profile.profile_hash()?;
        match (
            self.profile.verifier_kind.as_str(),
            self.tier4_finality_bootstrap.as_ref(),
            self.arc_finality_bootstrap.as_ref(),
        ) {
            (
                NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1
                | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
                Some(state),
                None,
            ) => {
                state.validate()?;
                if state.route_profile_hash != profile_hash
                    || state.route_epoch != u64::from(self.profile.route_epoch)
                    || state.arbitrum_chain_id != self.profile.source_chain_id
                    || state.vault_address != self.profile.vault_address
                    || state.vault_runtime_code_hash != self.profile.vault_runtime_code_hash
                    || state.token_address != self.profile.token_address
                    || state.token_runtime_code_hash != self.profile.token_runtime_code_hash
                {
                    return Err(
                        "Tier-4 route finality bootstrap does not match route profile".to_string(),
                    );
                }
            }
            (
                NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1
                | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
                None,
                None,
            ) => {
                return Err("Tier-4 route activation requires a finality bootstrap".to_string());
            }
            (NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1, None, Some(state)) => {
                state.validate()?;
                if state.validator_era_floor.is_some_and(|floor| floor != state.latest_block_height
                    || self.schema != VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2) {
                    return Err("Arc eras require a bound bootstrap at the initial pin".into());
                }
                if state.deposit_refunds_enabled
                    && self.schema != VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
                {
                    return Err("Arc refunds require a bootstrap-bound route amendment".into());
                }
                let expected_route_binding =
                    vault_bridge_route_binding(&profile_hash, self.profile.route_epoch)?;
                if state.route_profile_hash != profile_hash
                    || state.route_epoch != u64::from(self.profile.route_epoch)
                    || state.arc_chain_id != self.profile.source_chain_id
                    || state.vault_address != self.profile.vault_address
                    || state.vault_runtime_code_hash != self.profile.vault_runtime_code_hash
                    || state.token_address != self.profile.token_address
                    || state.token_runtime_code_hash != self.profile.token_runtime_code_hash
                    || state.route_binding != expected_route_binding
                {
                    return Err(
                        "Arc Tier-4 route finality bootstrap does not match route profile"
                            .to_string(),
                    );
                }
            }
            (NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1, None, None) => {
                return Err("Arc Tier-4 route activation requires a finality bootstrap".to_string());
            }
            (_, Some(_), _) | (_, _, Some(_)) => {
                return Err(
                    "non-Tier-4 route activation cannot carry a finality bootstrap".to_string(),
                );
            }
            (_, None, None) => {}
        }
        if let Some(state) = self.beacon_finality_bootstrap.as_ref() {
            if self.profile.verifier_kind != NAV_PROFILE_VERIFIER_SP1_GROTH16 {
                return Err("beacon finality bootstrap requires an sp1-groth16 route".to_string());
            }
            // Decode/authenticate historical envelopes without admitting an
            // anchor missing the committee. Execution still validates the anchor
            // after the legacy NAV-profile rejection checks.
            state.historical_bootstrap_commitment_bytes()?;
            let expected_route_binding =
                vault_bridge_route_binding(&profile_hash, self.profile.route_epoch)?;
            if state.route_profile_hash != profile_hash
                || state.route_epoch != u64::from(self.profile.route_epoch)
                || state.source_chain_id != self.profile.source_chain_id
                || state.vault_address != self.profile.vault_address
                || state.token_address != self.profile.token_address
                || state.route_binding != expected_route_binding
            {
                return Err("beacon finality bootstrap does not match route profile".to_string());
            }
        }
        let expected_kind = if self.schema == VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2 {
            vault_bridge_arc_route_amendment_kind_v2(
                &self.profile,
                self.arc_finality_bootstrap
                    .as_ref()
                    .ok_or_else(|| "route activation v2 requires an Arc bootstrap".to_string())?,
            )?
        } else if let Some(state) = self.beacon_finality_bootstrap.as_ref() {
            vault_bridge_beacon_route_amendment_kind_v2(&self.profile, state)?
        } else {
            vault_bridge_route_amendment_kind(&self.profile)?
        };
        if self.amendment.kind != expected_kind
            || self.amendment.value != self.profile.route_epoch
            || self.amendment.activation_height != self.profile.activation_height
            || self.amendment.paused
        {
            return Err(
                "vault bridge route profile does not match its governance amendment".to_string(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeRouteProfileRecordV1 {
    pub schema: String,
    pub profile_hash: String,
    pub profile: VaultBridgeRouteProfileV1,
    pub governance_amendment_id: String,
    pub authorized_height: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc_bootstrap_hash: Option<String>,
}

impl VaultBridgeRouteProfileRecordV1 {
    pub fn new(
        activation: &VaultBridgeRouteProfileActivationV1,
        authorized_height: u64,
    ) -> Result<Self, String> {
        activation.validate()?;
        Self::new_for_replay(activation, authorized_height)
    }

    /// Construct only after archived governance identity and signatures are checked.
    pub fn new_for_replay(
        activation: &VaultBridgeRouteProfileActivationV1,
        authorized_height: u64,
    ) -> Result<Self, String> {
        activation.validate_for_replay()?;
        if let Some(state) = activation.beacon_finality_bootstrap.as_ref() {
            state.validate()?;
        }
        if authorized_height < activation.profile.activation_height {
            return Err(
                "vault bridge route profile cannot be recorded before its activation height"
                    .to_string(),
            );
        }
        Ok(Self {
            schema: VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1.to_string(),
            profile_hash: activation.profile.profile_hash()?,
            profile: activation.profile.clone(),
            governance_amendment_id: activation.amendment.amendment_id.clone(),
            authorized_height,
            arc_bootstrap_hash: if activation.schema
                == VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
            {
                activation
                    .arc_finality_bootstrap
                    .as_ref()
                    .map(arc_bootstrap_hash_v2)
                    .transpose()?
            } else {
                None
            },
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema != VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1 {
            return Err("vault bridge route profile record schema mismatch".to_string());
        }
        self.profile.validate()?;
        if let Some(hash) = &self.arc_bootstrap_hash {
            validate_lower_hex_len("route_record.arc_bootstrap_hash", hash, 96)?;
            if self.profile.verifier_kind != NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1 {
                return Err("only Arc route records can bind an Arc bootstrap".to_string());
            }
        }
        if self.profile_hash != self.profile.profile_hash()? {
            return Err("vault bridge route profile record hash mismatch".to_string());
        }
        if self.governance_amendment_id.is_empty()
            || self.authorized_height < self.profile.activation_height
        {
            return Err("vault bridge route profile record authorization mismatch".to_string());
        }
        Ok(())
    }

    fn amendment_kind(&self) -> Result<String, String> {
        let legacy = vault_bridge_route_amendment_kind(&self.profile)?;
        Ok(match &self.arc_bootstrap_hash {
            Some(hash) => format!("{legacy}:arc-bootstrap-v2:{hash}"),
            None => legacy,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCommitmentActivationRecordV1 {
    pub schema: String,
    pub feature_id: String,
    pub activation_id: String,
    pub authorization_amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub scheduling_block_height: u64,
    pub activation_height: u64,
    pub legacy_commitment_version: String,
    pub new_commitment_version: String,
    pub pre_activation_finalized_height: u64,
    pub pre_activation_block_hash: String,
    pub pre_activation_state_root: String,
    pub pre_activation_ordered_count: u64,
    pub pre_activation_ordered_accumulator: String,
    pub migration_packet_root: String,
    pub required_verifier_version: String,
}

impl StorageCommitmentActivationRecordV1 {
    pub fn expected_activation_id(&self) -> Result<String, String> {
        let encoded = serde_json::to_vec(&(
            self.schema.as_str(),
            self.feature_id.as_str(),
            self.chain_id.as_str(),
            self.genesis_hash.as_str(),
            self.protocol_version,
            self.scheduling_block_height,
            self.activation_height,
            self.legacy_commitment_version.as_str(),
            self.new_commitment_version.as_str(),
            self.pre_activation_finalized_height,
            self.pre_activation_block_hash.as_str(),
            self.pre_activation_state_root.as_str(),
            self.pre_activation_ordered_count,
            self.pre_activation_ordered_accumulator.as_str(),
            self.migration_packet_root.as_str(),
            self.required_verifier_version.as_str(),
        ))
        .map_err(|error| format!("storage commitment activation encoding failed: {error}"))?;
        let mut hasher = Sha3_384::new();
        hasher.update(b"postfiat.storage_commitment_activation.id.v1");
        hasher.update((encoded.len() as u64).to_be_bytes());
        hasher.update(encoded);
        Ok(hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    pub fn authorization_kind(&self) -> String {
        format!(
            "{GOVERNANCE_KIND_STORAGE_COMMITMENT_ACTIVATION}:{}",
            self.activation_id
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema != STORAGE_COMMITMENT_ACTIVATION_SCHEMA_V1
            || self.feature_id != STORAGE_COMMITMENT_FEATURE_ID_V1
        {
            return Err("storage commitment activation schema mismatch".to_string());
        }
        for (label, value) in [
            ("activation id", self.activation_id.as_str()),
            (
                "authorization amendment id",
                self.authorization_amendment_id.as_str(),
            ),
            ("chain id", self.chain_id.as_str()),
            ("genesis hash", self.genesis_hash.as_str()),
            (
                "legacy commitment version",
                self.legacy_commitment_version.as_str(),
            ),
            (
                "new commitment version",
                self.new_commitment_version.as_str(),
            ),
            (
                "pre-activation block hash",
                self.pre_activation_block_hash.as_str(),
            ),
            (
                "pre-activation state root",
                self.pre_activation_state_root.as_str(),
            ),
            (
                "pre-activation ordered accumulator",
                self.pre_activation_ordered_accumulator.as_str(),
            ),
            ("migration packet root", self.migration_packet_root.as_str()),
            (
                "required verifier version",
                self.required_verifier_version.as_str(),
            ),
        ] {
            if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
                return Err(format!("storage commitment activation {label} is invalid"));
            }
        }
        if self.protocol_version == 0
            || self.scheduling_block_height == 0
            || self.activation_height <= self.scheduling_block_height
            || self.pre_activation_finalized_height
                != self.scheduling_block_height.saturating_sub(1)
        {
            return Err("storage commitment activation height binding is invalid".to_string());
        }
        if self.legacy_commitment_version != STORAGE_COMMITMENT_LEGACY_VERSION_V1
            || self.new_commitment_version != STORAGE_COMMITMENT_NEW_VERSION_V1
            || self.required_verifier_version != STORAGE_COMMITMENT_VERIFIER_VERSION_V2
        {
            return Err("storage commitment activation version is unsupported".to_string());
        }
        for (label, value) in [
            ("activation id", self.activation_id.as_str()),
            (
                "authorization amendment id",
                self.authorization_amendment_id.as_str(),
            ),
            ("genesis hash", self.genesis_hash.as_str()),
            (
                "pre-activation block hash",
                self.pre_activation_block_hash.as_str(),
            ),
            (
                "pre-activation state root",
                self.pre_activation_state_root.as_str(),
            ),
            (
                "pre-activation ordered accumulator",
                self.pre_activation_ordered_accumulator.as_str(),
            ),
            ("migration packet root", self.migration_packet_root.as_str()),
        ] {
            if value.len() != 96
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!(
                    "storage commitment activation {label} must be a lowercase SHA3-384 digest"
                ));
            }
        }
        if self.pre_activation_ordered_count != self.pre_activation_finalized_height {
            return Err(
                "storage commitment activation frozen ordered count does not match height"
                    .to_string(),
            );
        }
        if self.activation_id != self.expected_activation_id()? {
            return Err("storage commitment activation id mismatch".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCommitmentCancellationRecordV1 {
    pub schema: String,
    pub cancellation_id: String,
    pub activation_id: String,
    pub authorization_amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub cancellation_height: u64,
    pub reason: String,
}

impl StorageCommitmentCancellationRecordV1 {
    pub fn expected_cancellation_id(&self) -> Result<String, String> {
        let encoded = serde_json::to_vec(&(
            self.schema.as_str(),
            self.activation_id.as_str(),
            self.chain_id.as_str(),
            self.genesis_hash.as_str(),
            self.protocol_version,
            self.cancellation_height,
            self.reason.as_str(),
        ))
        .map_err(|error| format!("storage commitment cancellation encoding failed: {error}"))?;
        let mut hasher = Sha3_384::new();
        hasher.update(b"postfiat.storage_commitment_cancellation.id.v1");
        hasher.update((encoded.len() as u64).to_be_bytes());
        hasher.update(encoded);
        Ok(hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    pub fn authorization_kind(&self) -> String {
        format!(
            "{GOVERNANCE_KIND_STORAGE_COMMITMENT_CANCELLATION}:{}",
            self.cancellation_id
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema != STORAGE_COMMITMENT_CANCELLATION_SCHEMA_V1 {
            return Err("storage commitment cancellation schema mismatch".to_string());
        }
        for (label, value) in [
            ("cancellation id", self.cancellation_id.as_str()),
            ("activation id", self.activation_id.as_str()),
            (
                "authorization amendment id",
                self.authorization_amendment_id.as_str(),
            ),
            ("chain id", self.chain_id.as_str()),
            ("genesis hash", self.genesis_hash.as_str()),
            ("reason", self.reason.as_str()),
        ] {
            if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
                return Err(format!(
                    "storage commitment cancellation {label} is invalid"
                ));
            }
        }
        if self.protocol_version == 0 || self.cancellation_height == 0 {
            return Err("storage commitment cancellation height is invalid".to_string());
        }
        for (label, value) in [
            ("cancellation id", self.cancellation_id.as_str()),
            ("activation id", self.activation_id.as_str()),
            (
                "authorization amendment id",
                self.authorization_amendment_id.as_str(),
            ),
            ("genesis hash", self.genesis_hash.as_str()),
        ] {
            if value.len() != 96
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!(
                    "storage commitment cancellation {label} must be a lowercase SHA3-384 digest"
                ));
            }
        }
        if self.cancellation_id != self.expected_cancellation_id()? {
            return Err("storage commitment cancellation id mismatch".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyCutover {
    #[serde(default, skip_serializing_if = "is_false")]
    pub renewal_disabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub payouts_disabled: bool,
    pub height: u64,
    pub parent: String,
    pub pending: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_cutover: Option<PolicyCutover>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_retirement_height: Option<u64>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_parameters: Option<root_accounts::ScheduledAccountParameters>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_lane_control: Option<root_accounts::ScheduledLaneControl>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_governance_roster: Option<root_accounts::GovernanceRoster>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_account_roster: Option<root_accounts::ScheduledGovernanceRoster>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub account_governance_nonce: u64,
    pub active_validator_count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_validators: Vec<String>,
    #[serde(default = "default_crypto_policy_version")]
    pub crypto_policy_version: u32,
    #[serde(default = "default_bridge_witness_epoch")]
    pub bridge_witness_epoch: u32,
    #[serde(default = "default_authority_mode")]
    pub authority_mode: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub orchard_pool_paused: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub atomic_swap_paused: bool,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub validator_changes: Vec<crate::validator_profile::ValidatorChange>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub profile_governance_nonce: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_history_v1: Option<ValidatorDecisionHistoryV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub validator_registry_updates: Vec<ValidatorRegistryUpdateRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cobalt_authority_transitions: Vec<CobaltGovernanceAuthorityTransitionV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendment_activation_records: Vec<GovernanceAmendmentActivationRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendment_supersession_records: Vec<GovernanceAmendmentSupersessionRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendment_rollback_records: Vec<GovernanceAmendmentRollbackRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub governance_agent_dry_run_records: Vec<GovernanceAgentDryRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_bridge_route_profiles: Vec<VaultBridgeRouteProfileRecordV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage_commitment_activations: Vec<StorageCommitmentActivationRecordV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage_commitment_cancellations: Vec<StorageCommitmentCancellationRecordV1>,
    pub amendments: Vec<GovernanceAmendment>,
}

impl GovernanceState {
    pub fn new(active_validator_count: u32) -> Self {
        Self {
            everyday_retirement_height: None,
            account_parameters: None,
            scheduled_lane_control: None,
            account_governance_roster: None,
            scheduled_account_roster: None,
            account_governance_nonce: 0,
            active_validator_count,
            active_validators: Vec::new(),
            crypto_policy_version: default_crypto_policy_version(),
            bridge_witness_epoch: default_bridge_witness_epoch(),
            authority_mode: default_authority_mode(),
            orchard_pool_paused: false,
            atomic_swap_paused: false,
            validator_changes: Vec::new(),
            profile_governance_nonce: 0,
            policy_cutover: None,
            decision_history_v1: None,
            validator_registry_updates: Vec::new(),
            cobalt_authority_transitions: Vec::new(),
            amendment_activation_records: Vec::new(),
            amendment_supersession_records: Vec::new(),
            amendment_rollback_records: Vec::new(),
            governance_agent_dry_run_records: Vec::new(),
            vault_bridge_route_profiles: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
            amendments: Vec::new(),
        }
    }

    pub fn apply(&mut self, amendment: GovernanceAmendment) {
        match amendment.kind.as_str() {
            GOVERNANCE_KIND_VALIDATOR_SET => {
                self.active_validator_count = amendment.value;
                self.active_validators.clear();
            }
            GOVERNANCE_KIND_CRYPTO_POLICY => self.crypto_policy_version = amendment.value,
            GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH => self.bridge_witness_epoch = amendment.value,
            GOVERNANCE_KIND_AUTHORITY_MODE => self.authority_mode = amendment.value,
            GOVERNANCE_KIND_ORCHARD_POOL_PAUSE => self.orchard_pool_paused = amendment.value == 1,
            GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE => self.atomic_swap_paused = amendment.value == 1,
            _ => {}
        }
        self.amendments.push(amendment);
    }

    pub fn scheduled_storage_commitment_activation(
        &self,
    ) -> Option<&StorageCommitmentActivationRecordV1> {
        self.storage_commitment_activations
            .iter()
            .rev()
            .find(|activation| {
                !self
                    .storage_commitment_cancellations
                    .iter()
                    .any(|cancellation| cancellation.activation_id == activation.activation_id)
            })
    }

    pub fn storage_commitment_activation_height(&self) -> Option<u64> {
        self.scheduled_storage_commitment_activation()
            .map(|activation| activation.activation_height)
    }

    pub fn bridge_verification_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| {
                amendment.kind == GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT
            })
            .map(|amendment| u64::from(amendment.value))
    }

    /// Height at which transparent bridge-claim execution must include the
    /// live Asset-Orchard balance in global issued-supply accounting.
    ///
    /// This is deliberately independent from bridge-proof verification: the
    /// latter was activated before Asset-Orchard existed, so reusing that gate
    /// would change historical execution when an upgraded validator replays
    /// the chain.
    pub fn orchard_aware_bridge_claim_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| {
                amendment.kind == GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT
            })
            .map(|amendment| u64::from(amendment.value))
    }

    /// Height at which new pfUSDC bridge claims mint the exact source-series
    /// asset instead of increasing the pre-existing pooled/legacy ticker.
    pub fn pfusdc_source_series_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| {
                amendment.kind == GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT
            })
            .map(|amendment| u64::from(amendment.value))
    }

    pub fn vault_bridge_route_authority_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    pub fn active_vault_bridge_route_policy_hash(
        &self,
        asset_id: &str,
        current_height: u64,
    ) -> Result<(String, &GovernanceAmendment), String> {
        let record = self.active_vault_bridge_route_profile(asset_id, current_height)?;
        let amendment = self
            .amendments
            .iter()
            .find(|amendment| amendment.amendment_id == record.governance_amendment_id)
            .ok_or_else(|| {
                "vault bridge route profile authorization amendment is missing".to_string()
            })?;
        if !b23_ingress_route_authorization::matches(record, amendment)?
            || amendment.value != record.profile.route_epoch
            || amendment.activation_height != record.profile.activation_height
            || amendment.paused
        {
            return Err(
                "vault bridge route profile authorization amendment is inconsistent".to_string(),
            );
        }
        Ok((record.profile_hash.clone(), amendment))
    }

    /// Resolve any historically authorized route by its immutable profile
    /// hash. This is deliberately distinct from `active_*`: new ingress must
    /// use the active route, while an already-pinned deposit or redemption
    /// must remain finishable after a later route becomes active.
    pub fn authorized_vault_bridge_route_profile(
        &self,
        asset_id: &str,
        profile_hash: &str,
    ) -> Result<&VaultBridgeRouteProfileRecordV1, String> {
        let mut matches = self.vault_bridge_route_profiles.iter().filter(|record| {
            record.profile.asset_id == asset_id && record.profile_hash == profile_hash
        });
        let record = matches
            .next()
            .ok_or_else(|| "vault bridge route profile is not governed".to_string())?;
        if matches.next().is_some() {
            return Err("vault bridge route profile hash resolves ambiguously".to_string());
        }
        record.validate()?;
        let amendment = self
            .amendments
            .iter()
            .find(|amendment| amendment.amendment_id == record.governance_amendment_id)
            .ok_or_else(|| {
                "vault bridge route profile authorization amendment is missing".to_string()
            })?;
        if !b23_ingress_route_authorization::matches(record, amendment)?
            || amendment.value != record.profile.route_epoch
            || amendment.activation_height != record.profile.activation_height
            || amendment.paused
        {
            return Err(
                "vault bridge route profile authorization amendment is inconsistent".to_string(),
            );
        }
        Ok(record)
    }

    pub fn active_vault_bridge_route_profile(
        &self,
        asset_id: &str,
        current_height: u64,
    ) -> Result<&VaultBridgeRouteProfileRecordV1, String> {
        let (latest, retired) = self.vault_bridge_route_profile_with_retirement(asset_id, current_height)?;
        if retired {
            return Err("Arbitrum bridge retired".into());
        }
        Ok(latest)
    }

    /// Return the latest governed profile and whether ingress has retired.
    /// Conservation still needs the retired profile to validate the ledger.
    pub fn vault_bridge_route_profile_with_retirement(
        &self,
        asset_id: &str,
        current_height: u64,
    ) -> Result<(&VaultBridgeRouteProfileRecordV1, bool), String> {
        let authority_height = self
            .vault_bridge_route_authority_activation_height()
            .ok_or_else(|| "vault bridge route authority is not activated".to_string())?;
        if current_height < authority_height {
            return Err("vault bridge route authority is not active at this height".to_string());
        }
        let mut latest = None::<&VaultBridgeRouteProfileRecordV1>;
        for record in &self.vault_bridge_route_profiles {
            if matches!(record.profile_hash.as_str(), solana_exit::PROFILE_HASH | solana_exit::TESTNET_PROFILE_HASH)
                && solana_exit::registered(self).is_some_and(|(exit, _)| exit.profile_hash == record.profile_hash)
            {
                continue;
            }
            if record.profile.solana.is_some()
                || record.profile.asset_id != asset_id
                || record.profile.activation_height > current_height
            {
                continue;
            }
            record.validate()?;
            let candidate_key = (record.profile.route_epoch, record.profile.activation_height);
            if let Some(existing) = latest {
                let existing_key = (
                    existing.profile.route_epoch,
                    existing.profile.activation_height,
                );
                if candidate_key == existing_key && record.profile_hash != existing.profile_hash {
                    return Err(
                        "vault bridge route governance is ambiguous at the latest epoch"
                            .to_string(),
                    );
                }
                if candidate_key <= existing_key {
                    continue;
                }
            }
            latest = Some(record);
        }
        let latest = latest
            .ok_or_else(|| "vault bridge route has no active governed profile".to_string())?;
        // Never fall back to a superseded route. Pinned lifecycle lookups
        // still use authorized_vault_bridge_route_profile.
        let retired = self.arbitrum_bridge_retirement_v1_activation_height()
            .is_some_and(|height| current_height >= height)
            && is_arbitrum_bridge(&latest.profile.verifier_kind, latest.profile.source_chain_id);
        if !retired && current_height >= latest.profile.expires_at_height {
            return Err("latest vault bridge route profile is expired".to_string());
        }
        Ok((latest, retired))
    }

    pub fn active_vault_bridge_route_amendment(
        &self,
        profile: &VaultBridgeRouteProfileV1,
        current_height: u64,
    ) -> Result<&GovernanceAmendment, String> {
        profile.validate()?;
        let active = self.active_vault_bridge_route_profile(&profile.asset_id, current_height)?;
        let (active_policy_hash, amendment) =
            self.active_vault_bridge_route_policy_hash(&profile.asset_id, current_height)?;
        if active.profile != *profile || active_policy_hash != profile.profile_hash()? {
            return Err(
                "vault bridge route profile does not match the active governed profile".to_string(),
            );
        }
        Ok(amendment)
    }

    /// The committed cap amendments of an external lane, in commit order,
    /// each with the height governance applied it (its activation record).
    /// Execution writes the record with the amendment, so one without a
    /// record was not committed by execution and is skipped, not dated at
    /// height 0.
    pub fn external_lane_release_cap_amendments(
        &self,
        lane_id: &str,
    ) -> Vec<crate::ExternalLaneReleaseCapAmendment> {
        self.amendments
            .iter()
            .filter(|amendment| {
                crate::external_lane_release_cap_amendment_lane(&amendment.kind) == Some(lane_id)
            })
            .filter_map(|amendment| {
                let record = self
                    .amendment_activation_records
                    .iter()
                    .find(|record| record.amendment_id == amendment.amendment_id)?;
                Some(crate::ExternalLaneReleaseCapAmendment {
                    amendment_id: amendment.amendment_id.clone(),
                    cap_bps: amendment.value,
                    committed_height: record.activated_height,
                })
            })
            .collect()
    }

    /// The committed committee moves of an external lane, in commit order,
    /// each with the height governance applied it (its activation record).
    /// As for cap amendments, one without a record was not committed by
    /// execution and is skipped, not dated at height 0.
    pub fn external_lane_committee_amendments(
        &self,
        lane_id: &str,
    ) -> Vec<crate::ExternalLaneCommitteeAmendment> {
        self.amendments
            .iter()
            .filter_map(|amendment| {
                let (lane, binding) =
                    crate::external_lane_committee_amendment_parts(&amendment.kind)?;
                if lane != lane_id {
                    return None;
                }
                let record = self
                    .amendment_activation_records
                    .iter()
                    .find(|record| record.amendment_id == amendment.amendment_id)?;
                Some(crate::ExternalLaneCommitteeAmendment {
                    amendment_id: amendment.amendment_id.clone(),
                    committee_epoch: u64::from(amendment.value),
                    binding: binding.to_string(),
                    committed_height: record.activated_height,
                })
            })
            .collect()
    }

    /// The governed committee table of `genesis`'s external lanes.
    pub fn external_lane_committees(
        &self,
        genesis: &crate::Genesis,
    ) -> crate::ExternalLaneCommittees {
        crate::ExternalLaneCommittees::from_amendments(genesis.external_lanes(), |lane_id| {
            self.external_lane_committee_amendments(lane_id)
        })
    }

    /// The governed release cap table of `genesis`'s external lanes.
    pub fn external_lane_release_caps(
        &self,
        genesis: &crate::Genesis,
    ) -> crate::ExternalLaneReleaseCaps {
        crate::ExternalLaneReleaseCaps::from_amendments(genesis.external_lanes(), |lane_id| {
            self.external_lane_release_cap_amendments(lane_id)
        })
    }

    pub fn yolo_target_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|a| a.kind == GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT)
            .map(|a| u64::from(a.value))
    }

    pub fn atomic_swap_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| amendment.kind == GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT)
            .map(|amendment| u64::from(amendment.value))
    }

    /// Latest committed amendment wins, exactly like the atomic-swap gate, so
    /// governance can postpone the rule before it takes effect.
    pub fn rejected_tx_fee_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| amendment.kind == GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT)
            .map(|amendment| u64::from(amendment.value))
    }

    /// Latest committed amendment wins, exactly like the atomic-swap gate.
    pub fn require_memo_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| amendment.kind == GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT)
            .map(|amendment| u64::from(amendment.value))
    }

    /// Execution gate for the rejected-transaction fee; latest amendment wins.
    pub fn rejected_tx_fee_v2_activation_height(&self) -> Option<u64> {
        self.latest_amendment_value(GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT)
    }

    /// Execution gate for require-memo; latest amendment wins.
    pub fn require_memo_v2_activation_height(&self) -> Option<u64> {
        self.latest_amendment_value(GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT)
    }

    pub fn fee_schedule_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT)
    }

    /// Optional corrections to v1 pricing. This does not enable v1 by itself.
    pub fn fee_schedule_v2_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT)
    }

    /// Execution gate for Train A FastPay fee & owned-object spam guard; one-way.
    pub fn fastpay_fee_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for Train A keyed NFT storage & serial tombstones; one-way.
    pub fn nft_scaling_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for Train A unified `asset_gate(...)` & bridge holds; one-way.
    pub fn asset_gate_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT)
    }

    pub fn vault_bridge_proof_lock_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for the vault-bridge deposit liveness rules; one-way.
    pub fn vault_bridge_deposit_liveness_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
        )
    }

    pub fn arbitrum_bridge_retirement_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT)
    }

    pub fn pfusdc_arc_recovery_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT)
    }

    pub fn dex_fill_budget_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT)
    }

    pub fn dex_limit_price_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for `orchard_deposit_binding_v1`; one-way.
    pub fn orchard_deposit_binding_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for the NAVCoin vault safety rules; one-way.
    pub fn navcoin_vault_safety_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for Asset-Orchard ingress commitment binding and
    /// disclosed-egress policy checks; one-way.
    pub fn orchard_ingress_binding_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT)
    }

    /// Execution gate for the sound AssetOrchard v5/v3 circuits; one-way.
    pub fn asset_orchard_sound_circuits_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
        )
    }

    /// Governance BFT quorum v1 scheduled by governance; one-way. Use
    /// `governance_bft_quorum_v1_active`, which also reads the genesis option.
    pub fn governance_bft_quorum_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT)
    }

    /// Gate for the FastPay committee rules v1; one-way.
    pub fn fastpay_committee_rules_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT)
    }

    pub fn fastpay_committee_rules_v1_active(&self, height: u64) -> bool {
        self.fastpay_committee_rules_v1_activation_height()
            .is_some_and(|activation| height >= activation)
    }

    /// Execution gate for FastPay recovery v2; one-way.
    pub fn fastpay_recovery_v2_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT)
    }
    pub fn fastpay_pruning_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT)
    }
    pub fn fastpay_redemption_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT)
    }
    pub fn fastpay_strict_votes_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT)
    }

    pub fn escrow_security_v2_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT)
    }

    pub fn solana_epoch_history_bounds_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
        )
    }

    pub fn navcoin_valuation_scale_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT)
    }

    /// Only dated, matching commitments are eligible. Retain all candidates so
    /// resolution can reject ambiguity instead of selecting by insertion order.
    pub fn bridge_quorum_bindings(
        &self,
    ) -> impl Iterator<Item = (BridgeQuorumBinding, &GovernanceAmendmentActivationRecord)> {
        self.amendments.iter().filter_map(|amendment| {
            let binding = BridgeQuorumBinding::parse(&amendment.kind, amendment.value)?;
            let mut records = self
                .amendment_activation_records
                .iter()
                .filter(|record| record.amendment_id == amendment.amendment_id);
            let record = records.next()?;
            if records.next().is_some()
                || record.activated_height == 0
                || record.kind != amendment.kind
                || record.value != amendment.value
                || record.new_value != amendment.value
                || record.activation_height != amendment.activation_height
                || record.veto_until_height != amendment.veto_until_height
                || record.chain_id != amendment.chain_id
                || record.genesis_hash != amendment.genesis_hash
                || record.protocol_version != amendment.protocol_version
            {
                return None;
            }
            Some((binding, record))
        })
    }

    pub fn bridge_quorum_policy_v2_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT,
        )
    }

    pub fn bridge_cancel_v2_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT,
        )
    }

    pub fn navcoin_overlay_guardrails_v1_activation_height(&self) -> Option<u64> {
        self.earliest_amendment_value(
            GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT,
        )
    }

    /// The earliest committed height, as `replicated_state_v2` does: a later
    /// amendment is scheduled strictly after its own block, so once a height
    /// is reached no later amendment can move or unset it.
    fn earliest_amendment_value(&self, kind: &str) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| amendment.kind == kind && amendment.value > 0)
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    fn latest_amendment_value(&self, kind: &str) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| amendment.kind == kind)
            .map(|amendment| u64::from(amendment.value))
    }

    pub fn replicated_state_v2_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    pub fn external_lane_export_root_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    /// The lowest unpaused amendment value. A later amendment can bring the
    /// height forward (never below its own block) but not postpone it, so a
    /// block accepted under the merge rule stays valid on replay.
    pub fn consensus_v2_timeout_qc_merge_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT
                    && !amendment.paused
                    && amendment.value > 0
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    pub fn bridge_exit_root_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    fn pq_schedule_at(&self, height: u64) -> Option<&GovernanceAmendment> {
        self.amendments.iter().rev().find(|a| {
            is_pq_rehearsal_kind(&a.kind)
                && (a.kind == PQ_REHEARSAL_V1
                    || (height >= a.activation_height && height >= u64::from(a.value)))
        })
    }

    /// Once any fee-carrying PQ schedule has taken effect at or before `height`,
    /// a subsequent standard pause (including bare `PQ_REHEARSAL_V1` with `value == 0`)
    /// keeps the fee schedule in force so governance quorum, atomic-batch rules, and
    /// unconfigured-fee protections cannot be bypassed while paused.
    pub fn pq_fee_schedule_in_force(&self, height: u64) -> bool {
        self.amendments.iter().any(|a| {
            pq_rehearsal_fee(&a.kind).is_some()
                && height >= a.activation_height
                && (a.value == 0 || height >= u64::from(a.value))
        })
    }

    /// For the candidate height, after checking the network and pool activation.
    pub fn pq_issued_fee(&self, asset: &str, height: u64) -> Option<u64> {
        if asset != PQ_REHEARSAL_ISSUE {
            return None;
        }
        let schedule = self.pq_schedule_at(height)?;
        if schedule.value == 0 || schedule.paused {
            return None;
        }
        pq_rehearsal_fee(&schedule.kind)
    }

    /// Issued-asset fee lookup that also permits `Mode::Exit` during a standard
    /// (exit-open) pool pause by using the most recent active fee schedule.
    /// If the latest schedule is an unpaused bare schedule (no fee configured),
    /// returns `None` (`pq_fee_unconfigured`).
    pub fn pq_issued_fee_for_mode(
        &self,
        asset: &str,
        height: u64,
        mode: pq_payment::Mode,
    ) -> Option<u64> {
        if let Some(fee) = self.pq_issued_fee(asset, height) {
            return Some(fee);
        }
        if mode != pq_payment::Mode::Exit || asset != PQ_REHEARSAL_ISSUE {
            return None;
        }
        let latest = self.pq_schedule_at(height)?;
        if latest.value != 0 && !latest.paused {
            return None;
        }
        self.amendments.iter().rev().find_map(|a| {
            let fee = pq_rehearsal_fee(&a.kind)?;
            if !a.paused
                && a.value != 0
                && height >= a.activation_height
                && height >= u64::from(a.value)
            {
                Some(fee)
            } else {
                None
            }
        })
    }

    pub fn pq_rehearsal_active(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
    ) -> bool {
        self.pq_schedule_at(height).is_some_and(|a| {
            a.chain_id == chain
                && a.genesis_hash == genesis
                && a.protocol_version == protocol
                && !a.paused
                && a.value != 0
                && height >= a.activation_height
                && height >= u64::from(a.value)
        })
    }

    /// True if the PQ pool was ever activated on this chain at or before `height`.
    pub fn pq_ever_activated_by(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
    ) -> bool {
        self.amendments.iter().any(|a| {
            is_pq_rehearsal_kind(&a.kind)
                && a.chain_id == chain
                && a.genesis_hash == genesis
                && a.protocol_version == protocol
                && !a.paused
                && a.value != 0
                && height >= a.activation_height
                && height >= u64::from(a.value)
        })
    }

    /// True if an auto-expiring emergency exit-freeze (`PQ_EXIT_FREEZE_UNTIL_V1`)
    /// is actively blocking `Mode::Exit` at `height`. Automatically expires once
    /// `height > value`, or immediately if superseded by a `value == 0` lift.
    pub fn pq_exit_frozen_at(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
    ) -> bool {
        self.amendments
            .iter()
            .rev()
            .find(|a| {
                a.kind == PQ_EXIT_FREEZE_UNTIL_V1
                    && a.chain_id == chain
                    && a.genesis_hash == genesis
                    && a.protocol_version == protocol
                    && !a.paused
                    && height >= a.activation_height
            })
            .is_some_and(|a| a.value != 0 && height <= u64::from(a.value))
    }

    /// Two-tier circuit breaker:
    /// - `Shield` / `Internal` require the pool to be active (halted by a standard pause).
    /// - `Exit` remains open during a standard pause once the pool has ever activated,
    ///   and is halted ONLY by an active, auto-expiring `PQ_EXIT_FREEZE_UNTIL_V1`.
    pub fn pq_rehearsal_mode_allowed(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
        mode: pq_payment::Mode,
    ) -> Result<(), &'static str> {
        if self.pq_rehearsal_active(chain, genesis, protocol, height) {
            if mode == pq_payment::Mode::Exit
                && self.pq_exit_frozen_at(chain, genesis, protocol, height)
            {
                return Err("pq_exit_frozen");
            }
            return Ok(());
        }
        if mode == pq_payment::Mode::Exit
            && self.pq_ever_activated_by(chain, genesis, protocol, height)
        {
            if self.pq_exit_frozen_at(chain, genesis, protocol, height) {
                return Err("pq_exit_frozen");
            }
            return Ok(());
        }
        Err("pq_settlement_inactive")
    }

    pub fn shielded_atomic_batch_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    /// The earliest unpaused scheduled height wins, so a later amendment
    /// cannot postpone or disable the rule once it is scheduled.
    pub fn asset_orchard_pricing_enforcement_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind
                    == GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    /// The earliest unpaused scheduled height wins.
    pub fn asset_orchard_egress_policy_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    /// Every unpaused governed egress policy record, in amendment order, and
    /// the global activation height.
    pub fn asset_orchard_egress_policy_registry(&self) -> AssetOrchardEgressPolicyRegistry {
        AssetOrchardEgressPolicyRegistry {
            activation_height: self.asset_orchard_egress_policy_activation_height(),
            records: self
                .amendments
                .iter()
                .filter(|amendment| !amendment.paused)
                .filter_map(|amendment| {
                    AssetOrchardEgressPolicyRecordV1::from_amendment(
                        &amendment.kind,
                        amendment.value,
                    )
                })
                .collect(),
        }
    }

    pub fn asset_orchard_pricing_max_nav_age_blocks(&self) -> Option<u64> {
        self.amendments
            .iter()
            .rev()
            .find(|amendment| {
                amendment.kind == GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS
                    && !amendment.paused
                    && amendment.value != 0
            })
            .map(|amendment| u64::from(amendment.value))
    }

    /// The earliest unpaused scheduled height wins, so a later amendment
    /// cannot postpone or disable the rule once it is scheduled.
    pub fn recipient_format_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }

    /// Execution gate for recipient format; earliest unpaused height wins.
    pub fn recipient_format_v2_activation_height(&self) -> Option<u64> {
        self.amendments
            .iter()
            .filter(|amendment| {
                amendment.kind == GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT
                    && !amendment.paused
            })
            .map(|amendment| u64::from(amendment.value))
            .min()
    }
}

pub fn vault_bridge_route_amendment_prefix(asset_id: &str) -> String {
    format!("{GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1}:{asset_id}:")
}

pub fn vault_bridge_route_amendment_kind(
    profile: &VaultBridgeRouteProfileV1,
) -> Result<String, String> {
    profile.validate()?;
    Ok(format!(
        "{}{}",
        vault_bridge_route_amendment_prefix(&profile.asset_id),
        profile.profile_hash()?
    ))
}

fn arc_bootstrap_hash_v2(state: &PfUsdcArcFinalityStateV1) -> Result<String, String> {
    Ok(hash_hex_domain(
        "postfiat.vault_bridge.arc_bootstrap.authorization.v2",
        &state.state_commitment_bytes()?,
    ))
}

fn beacon_bootstrap_hash_v2(state: &PfUsdcBeaconFinalityStateV1) -> Result<String, String> {
    Ok(hash_hex_domain(
        "postfiat.vault_bridge.beacon_bootstrap.authorization.v2",
        &state.historical_bootstrap_commitment_bytes()?,
    ))
}

/// Bind an Ethereum beacon anchor into the amendment the validators sign.
///
/// Without this the anchor would ride along in the activation record while the
/// signatures covered only the profile, so whoever assembled the batch could
/// substitute a different anchor after the validators had signed. That is the
/// same shape as the defect this anchor exists to fix -- an unauthenticated
/// input deciding what gets trusted -- so the anchor must be inside the signed
/// kind, exactly as the Arc lane does it.
pub fn vault_bridge_beacon_route_amendment_kind_v2(
    profile: &VaultBridgeRouteProfileV1,
    bootstrap: &PfUsdcBeaconFinalityStateV1,
) -> Result<String, String> {
    if profile.verifier_kind != NAV_PROFILE_VERIFIER_SP1_GROTH16 {
        return Err("beacon bootstrap authorization requires an sp1-groth16 route".to_string());
    }
    Ok(format!(
        "{}:beacon-bootstrap-v2:{}",
        vault_bridge_route_amendment_kind(profile)?,
        beacon_bootstrap_hash_v2(bootstrap)?,
    ))
}

/// V1 amendment kinds remain unchanged for historical replay and other routes.
pub fn vault_bridge_arc_route_amendment_kind_v2(
    profile: &VaultBridgeRouteProfileV1,
    bootstrap: &PfUsdcArcFinalityStateV1,
) -> Result<String, String> {
    if profile.verifier_kind != NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1 {
        return Err("Arc bootstrap authorization requires an Arc route".to_string());
    }
    Ok(format!(
        "{}:arc-bootstrap-v2:{}",
        vault_bridge_route_amendment_kind(profile)?,
        arc_bootstrap_hash_v2(bootstrap)?,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAgentDryRunAmendment {
    pub schema: String,
    pub dry_run_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub action_mode: String,
    pub expected_previous_dry_run_id: String,
    pub bundle_hash: String,
    pub architecture_statement_hash: String,
    pub objective_statement_hash: String,
    pub ruleset_source_bundle_hash: String,
    pub ruleset_hash: String,
    pub compiled_policy_ruleset_hash: String,
    pub compiled_policy_hash: String,
    pub replay_bundle_root: String,
    pub replay_bundle_uri: String,
    pub report_root: String,
    pub report_uri: String,
    pub validator_registry_root_before: String,
    pub validator_registry_root_after: String,
    pub registry_mutation_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAgentDryRunRecord {
    pub schema: String,
    pub record_id: String,
    pub dry_run_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub batch_id: String,
    pub recorded_height: u64,
    pub action_mode: String,
    pub previous_dry_run_id: String,
    pub bundle_hash: String,
    pub architecture_statement_hash: String,
    pub objective_statement_hash: String,
    pub ruleset_hash: String,
    pub compiled_policy_hash: String,
    pub replay_bundle_root: String,
    pub replay_bundle_uri: String,
    pub report_root: String,
    pub report_uri: String,
    pub validator_registry_root_before: String,
    pub validator_registry_root_after: String,
    pub registry_mutation_count: u32,
}

fn default_crypto_policy_version() -> u32 {
    1
}

fn default_bridge_witness_epoch() -> u32 {
    1
}

fn default_authority_mode() -> u32 {
    GOVERNANCE_AUTHORITY_MODE_FOUNDATION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorRegistryEntry {
    pub node_id: String,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAmendment {
    pub amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub instance_id: String,
    pub proposal_id: String,
    pub certificate_id: String,
    pub proposer: String,
    pub validators: Vec<String>,
    pub quorum: usize,
    pub kind: String,
    pub value: u32,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub activation_height: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub veto_until_height: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    pub support: Vec<String>,
    pub votes: Vec<GovernanceVote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed_authorizations: Vec<SignedGovernanceAuthorizationV2>,
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceVote {
    pub vote_id: String,
    pub validator: String,
    pub accept: bool,
}

pub const SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2: &str =
    "postfiat.signed_governance_authorization.v2";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedGovernanceAuthorizationV2 {
    pub schema: String,
    pub validator: String,
    pub vote_id: String,
    pub old_registry_root: String,
    pub committee_epoch: u64,
    pub proposal_slot: u64,
    pub expires_at_height: u64,
    pub algorithm_id: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedCobaltAuthorityTransitionApprovalV1 {
    pub schema: String,
    pub validator: String,
    pub old_registry_root: String,
    pub proposal_slot: u64,
    pub expires_at_height: u64,
    pub algorithm_id: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CobaltSafetyWitnessV1 {
    pub challenge_state: String,
    pub report_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CobaltGovernanceAuthorityTransitionV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cobalt_safety_witness: Option<CobaltSafetyWitnessV1>,
    pub schema: String,
    pub transition_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub from_authority_mode: u32,
    pub to_authority_mode: u32,
    pub transition_kind: String,
    pub previous_transition_id: Option<String>,
    pub old_registry_root: String,
    pub cobalt_lock_hash: String,
    pub trust_graph_root: String,
    pub cobalt_registry_root: String,
    pub amendment_sequence: u64,
    pub activation_height: u64,
    pub cobalt_protocol_version: u32,
    pub authority_scope: String,
    pub validators: Vec<String>,
    pub approval_quorum: usize,
    pub approvals: Vec<SignedCobaltAuthorityTransitionApprovalV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedCobaltValidatorUpdateAuthorizationV1 {
    pub schema: String,
    pub validator: String,
    pub authority_transition_id: String,
    pub parent_cobalt_lock_hash: String,
    pub amendment_sequence: u64,
    pub proposal_slot: u64,
    pub expires_at_height: u64,
    pub algorithm_id: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAmendmentActivationRecord {
    pub schema: String,
    pub activation_record_id: String,
    pub amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub batch_id: String,
    pub kind: String,
    pub value: u32,
    pub previous_value: u32,
    pub new_value: u32,
    pub activation_height: u64,
    pub veto_until_height: u64,
    pub activated_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAmendmentSupersessionRecord {
    pub schema: String,
    pub supersession_record_id: String,
    pub superseded_amendment_id: String,
    pub superseding_amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub batch_id: String,
    pub kind: String,
    pub previous_value: u32,
    pub new_value: u32,
    pub supersession_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernanceAmendmentRollbackRecord {
    pub schema: String,
    pub rollback_record_id: String,
    pub rolled_back_amendment_id: String,
    pub restored_amendment_id: String,
    pub rollback_amendment_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub batch_id: String,
    pub kind: String,
    pub previous_value: u32,
    pub restored_value: u32,
    pub rollback_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CobaltValidatorUpdateDecisionCertificateV1 {
    pub schema: String,
    pub registry_binding: serde_json::Value,
    pub protocol_transcript: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorRegistryUpdateRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cobalt_safety_witness: Option<CobaltSafetyWitnessV1>,
    pub schema: String,
    pub update_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub instance_id: String,
    pub proposal_id: String,
    pub certificate_id: String,
    pub proposer: String,
    pub validators: Vec<String>,
    pub quorum: usize,
    pub support: Vec<String>,
    pub votes: Vec<GovernanceVote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed_authorizations: Vec<SignedGovernanceAuthorizationV2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cobalt_authorizations: Vec<SignedCobaltValidatorUpdateAuthorizationV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cobalt_decision_certificate: Option<CobaltValidatorUpdateDecisionCertificateV1>,
    pub activation_height: u64,
    pub previous_registry_root: String,
    pub new_registry_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_trust_graph_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_trust_graph_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_graph_transition_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_validators: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_validators: Vec<String>,
    pub operation: String,
    pub subject_node_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_record: Option<ValidatorRegistryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_record: Option<ValidatorRegistryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorDecisionHistoryV1 {
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<CobaltValidatorUpdateDecisionCertificateV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorDecisionV1 {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readiness: Vec<crate::validator_profile::Approval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<CobaltValidatorUpdateDecisionCertificateV1>,
    pub approvals: Vec<crate::validator_profile::Approval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteAction {
    Renew,
    DisableRenewal,
    RecordPayouts,
    DisablePayouts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct ValidatorDecisionV2 {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_action: Option<RouteAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_control: Option<BridgeAction>,
    pub ancestor: String,
    pub first: u64,
    pub last: u64,
    pub nonce: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    pub approvals: Vec<crate::validator_profile::Approval>,
}

// The signed legacy object discards extensions. Collect unknown top-level
// fields separately so a new decision can reject them without changing
// serialization, nested readers or duplicate-field checks.
macro_rules! governance_batch {
    ($( $(#[$attr:meta])* pub $name:ident: $ty:ty, )*) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        pub struct GovernanceActionBatch {
            $( $(#[$attr])* pub $name: $ty, )*
        }

        impl<'de> Deserialize<'de> for GovernanceActionBatch {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                struct Wire {
                    $( $(#[$attr])* $name: $ty, )*
                    #[serde(flatten)]
                    extra: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
                }
                let wire = Wire::deserialize(d)?;
                if (wire.validator_decision_v2.is_some() || wire.validator_decision_v1.is_some())
                    && !wire.extra.is_empty()
                {
                    return Err(serde::de::Error::custom("unknown field in validator decision batch"));
                }
                Ok(Self { $( $name: wire.$name, )* })
            }
        }
    };
}

governance_batch! {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator_decision_v2: Option<ValidatorDecisionV2>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_approval: Option<root_accounts::GovernanceApproval>,
    pub batch_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendments: Vec<GovernanceAmendment>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator_change: Option<crate::validator_profile::ValidatorChange>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_approval: Option<crate::validator_profile::GovernanceBatchApproval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator_decision_v1: Option<ValidatorDecisionV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub validator_registry_updates: Vec<ValidatorRegistryUpdateRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cobalt_authority_transitions: Vec<CobaltGovernanceAuthorityTransitionV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub governance_agent_dry_runs: Vec<GovernanceAgentDryRunAmendment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fastswap_bootstraps: Vec<FastSwapGovernanceBootstrapV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fastpay_recovery_bootstraps: Vec<FastPayRecoveryGovernanceBootstrapV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_bridge_route_profile_activations: Vec<VaultBridgeRouteProfileActivationV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage_commitment_activations: Vec<StorageCommitmentActivationRecordV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage_commitment_cancellations: Vec<StorageCommitmentCancellationRecordV1>,
}

impl GovernanceActionBatch {
    pub fn account_policy_action_count(&self) -> usize {
        self.root_approval.as_ref().map_or(0, |approval| {
            usize::from(approval.lane_control.is_some())
                + usize::from(approval.next_roster.is_some())
                + usize::from(approval.retire_everyday_at.is_some())
                + usize::from(approval.successor.is_some())
        })
    }

    pub fn new(batch_id: impl Into<String>, amendments: Vec<GovernanceAmendment>) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments,
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_registry_updates(
        batch_id: impl Into<String>,
        amendments: Vec<GovernanceAmendment>,
        validator_registry_updates: Vec<ValidatorRegistryUpdateRecord>,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments,
            validator_registry_updates,
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_governance_agent_dry_runs(
        batch_id: impl Into<String>,
        amendments: Vec<GovernanceAmendment>,
        validator_registry_updates: Vec<ValidatorRegistryUpdateRecord>,
        governance_agent_dry_runs: Vec<GovernanceAgentDryRunAmendment>,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments,
            validator_registry_updates,
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs,
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_fastswap_bootstrap(
        batch_id: impl Into<String>,
        bootstrap: FastSwapGovernanceBootstrapV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: Vec::new(),
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: vec![bootstrap],
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_vault_bridge_route_profile_activation(
        batch_id: impl Into<String>,
        activation: VaultBridgeRouteProfileActivationV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: Vec::new(),
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: vec![activation],
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_fastpay_recovery_bootstrap(
        batch_id: impl Into<String>,
        bootstrap: FastPayRecoveryGovernanceBootstrapV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: Vec::new(),
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: vec![bootstrap],
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_cobalt_authority_transition(
        batch_id: impl Into<String>,
        transition: CobaltGovernanceAuthorityTransitionV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: Vec::new(),
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: vec![transition],
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_storage_commitment_activation(
        batch_id: impl Into<String>,
        authorization: GovernanceAmendment,
        activation: StorageCommitmentActivationRecordV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: vec![authorization],
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: vec![activation],
            storage_commitment_cancellations: Vec::new(),
        }
    }

    pub fn with_storage_commitment_cancellation(
        batch_id: impl Into<String>,
        authorization: GovernanceAmendment,
        cancellation: StorageCommitmentCancellationRecordV1,
    ) -> Self {
        Self {
            root_approval: None,
            batch_id: batch_id.into(),
            amendments: vec![authorization],
            validator_registry_updates: Vec::new(),
            validator_change: None,
            profile_approval: None,
            validator_decision_v2: None,
            validator_decision_v1: None,
            cobalt_authority_transitions: Vec::new(),
            governance_agent_dry_runs: Vec::new(),
            fastswap_bootstraps: Vec::new(),
            fastpay_recovery_bootstraps: Vec::new(),
            vault_bridge_route_profile_activations: Vec::new(),
            storage_commitment_activations: Vec::new(),
            storage_commitment_cancellations: vec![cancellation],
        }
    }
}

/// A governed egress policy for one issued asset, registered by an ordinary
/// signed governance amendment whose kind encodes the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetOrchardEgressPolicyRecordV1 {
    pub version: u32,
    pub asset_id: String,
    pub policy_id: String,
    pub disclosure_schema_id: String,
    pub disclosure_schema_hash: String,
    pub effective_height: u64,
}

fn egress_policy_lower_hex_96(value: &str) -> bool {
    value.len() == 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl AssetOrchardEgressPolicyRecordV1 {
    pub fn new(
        asset_id: impl Into<String>,
        policy_id: impl Into<String>,
        disclosure_schema_hash: impl Into<String>,
        effective_height: u64,
    ) -> Result<Self, String> {
        let record = Self {
            version: 1,
            asset_id: asset_id.into(),
            policy_id: policy_id.into(),
            disclosure_schema_id: ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1.to_string(),
            disclosure_schema_hash: disclosure_schema_hash.into(),
            effective_height,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("egress policy record version must be 1".to_string());
        }
        if self.disclosure_schema_id != ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1 {
            return Err(format!(
                "egress policy record v1 governs disclosure schema `{ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1}`"
            ));
        }
        validate_asset_orchard_egress_policy_kind_parts(
            &self.asset_id,
            &self.disclosure_schema_hash,
            &self.policy_id,
        )?;
        if self.effective_height == 0 || u32::try_from(self.effective_height).is_err() {
            return Err("egress policy effective height must be a nonzero u32".to_string());
        }
        Ok(())
    }

    /// The amendment kind that registers this record.
    pub fn governance_kind(&self) -> String {
        format!(
            "{GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1}:{}:{}:{}",
            self.asset_id, self.disclosure_schema_hash, self.policy_id
        )
    }

    /// The record an amendment registers, if its kind is a valid version-1
    /// egress policy kind.
    pub fn from_amendment(kind: &str, value: u32) -> Option<Self> {
        let body = kind.strip_prefix(&format!(
            "{GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1}:"
        ))?;
        let mut parts = body.splitn(3, ':');
        let (asset_id, schema_hash, policy_id) = (parts.next()?, parts.next()?, parts.next()?);
        let record = Self {
            version: 1,
            asset_id: asset_id.to_string(),
            policy_id: policy_id.to_string(),
            disclosure_schema_id: ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1.to_string(),
            disclosure_schema_hash: schema_hash.to_string(),
            effective_height: u64::from(value),
        };
        record.validate().ok()?;
        Some(record)
    }
}

/// Validates the parts of an `asset_orchard_egress_policy_v1` kind: a
/// lowercase 48-byte asset id, a lowercase 48-byte disclosure schema hash
/// that is not all zero, and a policy id of 1 to 31 bytes of `[a-z0-9._-]`.
pub fn validate_asset_orchard_egress_policy_kind_parts(
    asset_id: &str,
    disclosure_schema_hash: &str,
    policy_id: &str,
) -> Result<(), String> {
    if !egress_policy_lower_hex_96(asset_id) {
        return Err("egress policy asset id must be a lowercase 48-byte hash".to_string());
    }
    if !egress_policy_lower_hex_96(disclosure_schema_hash)
        || disclosure_schema_hash.bytes().all(|byte| byte == b'0')
    {
        return Err(
            "egress policy disclosure schema hash must be a nonzero lowercase 48-byte hash"
                .to_string(),
        );
    }
    if policy_id.is_empty()
        || policy_id.len() > ASSET_ORCHARD_EGRESS_POLICY_ID_MAX_BYTES
        || !policy_id.bytes().all(|byte| {
            byte.is_ascii_digit() || byte.is_ascii_lowercase() || matches!(byte, b'.' | b'_' | b'-')
        })
    {
        return Err(format!(
            "egress policy id must be 1-{ASSET_ORCHARD_EGRESS_POLICY_ID_MAX_BYTES} bytes of [a-z0-9._-]"
        ));
    }
    Ok(())
}

/// Validates an `asset_orchard_egress_policy_v1:` amendment kind.
pub fn validate_asset_orchard_egress_policy_kind(kind: &str) -> Result<(), String> {
    let body = kind
        .strip_prefix(&format!(
            "{GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1}:"
        ))
        .ok_or_else(|| "not an egress policy governance kind".to_string())?;
    let mut parts = body.splitn(3, ':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(asset_id), Some(schema_hash), Some(policy_id)) => {
            validate_asset_orchard_egress_policy_kind_parts(asset_id, schema_hash, policy_id)
        }
        _ => Err(
            "egress policy governance kind must bind an asset id, schema hash and policy id"
                .to_string(),
        ),
    }
}

/// The governed egress policies in force, derived from governance amendments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetOrchardEgressPolicyRegistry {
    pub activation_height: Option<u64>,
    pub records: Vec<AssetOrchardEgressPolicyRecordV1>,
}

impl AssetOrchardEgressPolicyRegistry {
    /// The record in force for `asset_id` at `height`: the latest effective
    /// height not after `height`; a later amendment wins a tie.
    pub fn record_at(
        &self,
        asset_id: &str,
        height: u64,
    ) -> Option<&AssetOrchardEgressPolicyRecordV1> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.asset_id == asset_id && record.effective_height <= height)
            .max_by_key(|(index, record)| (record.effective_height, *index))
            .map(|(_, record)| record)
    }

    pub fn activated_at(&self, height: u64) -> bool {
        self.activation_height
            .is_some_and(|activation_height| height >= activation_height)
    }
}

#[cfg(test)]
mod shielded_bridge_governance_tests {
    use super::*;

    fn vault_route(epoch: u32, activation_height: u64) -> VaultBridgeRouteProfileV1 {
        VaultBridgeRouteProfileV1 {
            solana: None,
            schema: VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.to_string(),
            route_id: "arbitrum-pfusdc".to_string(),
            asset_id: "11".repeat(48),
            source_chain_id: 42_161,
            vault_address: "0x1111111111111111111111111111111111111111".to_string(),
            vault_runtime_code_hash: format!("0x{}", "22".repeat(32)),
            token_address: "0x3333333333333333333333333333333333333333".to_string(),
            token_runtime_code_hash: format!("0x{}", "44".repeat(32)),
            route_epoch: epoch,
            verifier_kind: NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
            evidence_tier: VAULT_BRIDGE_EVIDENCE_TIER_INDEPENDENTLY_OBSERVED.to_string(),
            verifier_policy_hash: String::new(),
            verifier_program_vkey: String::new(),
            verifier_proof_encoding: String::new(),
            max_proof_bytes: 0,
            max_public_values_bytes: 0,
            max_snapshot_age_blocks: 100,
            challenge_window_blocks: 6,
            max_epoch_gap_blocks: 1_000,
            settle_deadline_blocks: 1_000,
            min_challenge_bond: 1,
            min_attestations: 3,
            minimum_confirmations: 64,
            activation_height,
            expires_at_height: activation_height + 10_000,
        }
    }

    fn amendment(kind: &str, value: u32) -> GovernanceAmendment {
        GovernanceAmendment {
            amendment_id: format!("{kind}:{value}"),
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "aa".repeat(48),
            protocol_version: 1,
            instance_id: "instance".to_string(),
            proposal_id: "proposal".to_string(),
            certificate_id: "certificate".to_string(),
            proposer: "proposer".to_string(),
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            kind: kind.to_string(),
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support: vec!["validator-0".to_string()],
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
        }
    }

    fn activate_route(governance: &mut GovernanceState, profile: &VaultBridgeRouteProfileV1) {
        let mut amendment = amendment(
            &vault_bridge_route_amendment_kind(profile).expect("route amendment kind"),
            profile.route_epoch,
        );
        amendment.activation_height = profile.activation_height;
        let activation = VaultBridgeRouteProfileActivationV1 {
            beacon_finality_bootstrap: None,
            schema: VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.to_string(),
            profile: profile.clone(),
            amendment: amendment.clone(),
            tier4_finality_bootstrap: None,
            arc_finality_bootstrap: None,
        };
        let record = VaultBridgeRouteProfileRecordV1::new(&activation, profile.activation_height)
            .expect("route profile record");
        governance.apply(amendment);
        governance.vault_bridge_route_profiles.push(record);
    }

    #[test]
    fn bridge_verification_activation_height_derives_from_committed_amendment_log() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.bridge_verification_activation_height(), None);

        governance.apply(amendment(
            GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
            300,
        ));
        governance.apply(amendment(GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, 4));
        assert_eq!(governance.active_validator_count, 6);
        assert_eq!(governance.bridge_witness_epoch, 4);
        assert_eq!(
            governance.bridge_verification_activation_height(),
            Some(300)
        );

        governance.apply(amendment(
            GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
            512,
        ));
        assert_eq!(
            governance.bridge_verification_activation_height(),
            Some(512)
        );
    }

    #[test]
    fn orchard_aware_bridge_claim_activation_height_is_independent_and_latest_wins() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(
            governance.orchard_aware_bridge_claim_activation_height(),
            None
        );
        governance.apply(amendment(
            GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
            901,
        ));
        governance.apply(amendment(GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, 6));
        governance.apply(amendment(
            GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
            905,
        ));
        assert_eq!(
            governance.orchard_aware_bridge_claim_activation_height(),
            Some(905)
        );
    }

    #[test]
    fn pfusdc_source_series_activation_height_is_independent_and_latest_wins() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.pfusdc_source_series_activation_height(), None);
        governance.apply(amendment(
            GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
            904,
        ));
        governance.apply(amendment(GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, 6));
        governance.apply(amendment(
            GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
            910,
        ));
        assert_eq!(
            governance.pfusdc_source_series_activation_height(),
            Some(910)
        );
    }

    #[test]
    fn rejected_tx_fee_and_require_memo_activation_heights_are_independent_and_latest_wins() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.rejected_tx_fee_activation_height(), None);
        assert_eq!(governance.require_memo_activation_height(), None);
        governance.apply(amendment(
            GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
            700,
        ));
        assert_eq!(governance.rejected_tx_fee_activation_height(), Some(700));
        assert_eq!(governance.require_memo_activation_height(), None);
        governance.apply(amendment(
            GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
            710,
        ));
        governance.apply(amendment(GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT, 5));
        governance.apply(amendment(
            GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
            900,
        ));
        assert_eq!(governance.rejected_tx_fee_activation_height(), Some(900));
        assert_eq!(governance.require_memo_activation_height(), Some(710));
        assert_eq!(governance.atomic_swap_activation_height(), Some(5));
        // Neither kind materializes a GovernanceState field, so the committed
        // governance encoding only changes through the ordered amendment log.
        let encoded = serde_json::to_value(&governance).expect("serialize governance");
        assert!(encoded.get("rejected_tx_fee_activation_height").is_none());
        assert!(encoded.get("require_memo_activation_height").is_none());
    }

    #[test]
    fn fee_schedule_v1_is_optional_and_one_way() {
        let mut gov = GovernanceState::new(6);
        let mut g = Genesis::new("legacy");
        assert_eq!(fee_schedule_v1_activation_height(&g, &gov), None);
        assert!(!g.to_json().unwrap().contains("fee_schedule_v1"));
        assert_eq!(Genesis::new_with_validator_count("legacy", 6).fee_schedule_v1_activation_height, None);
        let fresh = Genesis::for_new_chain("new", 25);
        assert_eq!(fresh.fee_schedule_v1_activation_height, Some(1));
        assert_eq!(fresh.fastpay_pruning_v1_activation_height, Some(1));
        g.fee_schedule_v1_activation_height = Some(0);
        assert!(g.validate().is_err());
        for h in [0, 80, 40, 90] {
            gov.apply(amendment(GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT, h));
        }
        assert_eq!(fee_schedule_v1_activation_height(&g, &gov), Some(40));
        g.fee_schedule_v1_activation_height = Some(60);
        assert_eq!(fee_schedule_v1_activation_height(&g, &gov), Some(40));
        assert_eq!(fee_schedule_v1_activation_height(&fresh, &gov), Some(1));
        assert_eq!(gov.fee_schedule_v2_activation_height(), None);
        for h in [0, 90, 60, 80] {
            gov.apply(amendment(GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT, h));
        }
        assert_eq!(gov.fee_schedule_v2_activation_height(), Some(60));
        assert_eq!(fee_schedule_v1_activation_height(&g, &gov), Some(40));
    }

    #[test]
    fn v2_execution_gates_ignore_the_original_kinds() {
        let mut governance = GovernanceState::new(6);
        for kind in [
            GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
            GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
            GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
        ] {
            governance.apply(amendment(kind, 1153));
        }
        assert_eq!(governance.rejected_tx_fee_v2_activation_height(), None);
        assert_eq!(governance.require_memo_v2_activation_height(), None);
        assert_eq!(governance.recipient_format_v2_activation_height(), None);
        governance.apply(amendment(
            GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            3000,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            3001,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
            3002,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            3100,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
            3200,
        ));
        assert_eq!(
            governance.rejected_tx_fee_v2_activation_height(),
            Some(3100)
        );
        assert_eq!(governance.require_memo_v2_activation_height(), Some(3001));
        assert_eq!(
            governance.recipient_format_v2_activation_height(),
            Some(3002)
        );
        assert_eq!(governance.rejected_tx_fee_activation_height(), Some(1153));
        assert_eq!(governance.recipient_format_activation_height(), Some(1153));
    }

    #[test]
    fn orchard_pool_pause_defaults_off_and_round_trips_only_when_active() {
        let mut governance = GovernanceState::new(6);
        let legacy_shape = serde_json::to_value(&governance).expect("serialize governance");
        assert!(legacy_shape.get("orchard_pool_paused").is_none());

        governance.apply(amendment(GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, 1));
        assert!(governance.orchard_pool_paused);
        let paused = serde_json::to_value(&governance).expect("serialize paused governance");
        assert_eq!(
            paused.get("orchard_pool_paused"),
            Some(&serde_json::json!(true))
        );

        governance.apply(amendment(GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, 0));
        assert!(!governance.orchard_pool_paused);
    }

    #[test]
    fn atomic_swap_governance_is_backward_compatible_latest_wins_and_pause_round_trips() {
        let mut governance = GovernanceState::new(6);
        let legacy = serde_json::to_value(&governance).expect("serialize legacy governance");
        assert!(legacy.get("atomic_swap_paused").is_none());
        assert_eq!(governance.atomic_swap_activation_height(), None);

        governance.apply(amendment(
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            300,
        ));
        governance.apply(amendment(GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, 4));
        governance.apply(amendment(
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            512,
        ));
        assert_eq!(governance.atomic_swap_activation_height(), Some(512));

        governance.apply(amendment(GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE, 1));
        assert!(governance.atomic_swap_paused);
        let paused = serde_json::to_value(&governance).expect("serialize paused governance");
        assert_eq!(
            paused.get("atomic_swap_paused"),
            Some(&serde_json::json!(true))
        );
        governance.apply(amendment(GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE, 0));
        assert!(!governance.atomic_swap_paused);
    }

    #[test]
    fn shielded_atomic_batch_encoding_preserves_legacy_shape_and_binds_atomic_mode() {
        let action = ShieldedAction::Mint(ShieldMintAction {
            owner: "historical-owner".to_string(),
            asset_id: DEFAULT_SHIELDED_ASSET_ID.to_string(),
            amount: 1,
            memo: String::new(),
        });
        let legacy = ShieldedActionBatch::new("legacy", vec![action.clone()]);
        let legacy_json = serde_json::to_value(&legacy).expect("serialize legacy shielded batch");
        assert!(legacy_json.get("atomic").is_none());
        let parsed: ShieldedActionBatch =
            serde_json::from_value(legacy_json).expect("parse legacy shielded batch");
        assert!(!parsed.atomic);

        let atomic = ShieldedActionBatch::new_atomic("atomic", vec![action]);
        let atomic_json = serde_json::to_value(&atomic).expect("serialize atomic shielded batch");
        assert_eq!(atomic_json.get("atomic"), Some(&serde_json::json!(true)));
        let parsed: ShieldedActionBatch =
            serde_json::from_value(atomic_json).expect("parse atomic shielded batch");
        assert!(parsed.atomic);
    }

    #[test]
    fn asset_orchard_egress_policy_records_round_trip_through_governance_kinds() {
        let asset = "ab".repeat(48);
        let schema = "cd".repeat(48);
        let record =
            AssetOrchardEgressPolicyRecordV1::new(&asset, "a666.private-egress.v1", &schema, 900)
                .expect("record");
        let kind = record.governance_kind();
        assert!(kind.len() <= 256, "{}", kind.len());
        assert_eq!(validate_asset_orchard_egress_policy_kind(&kind), Ok(()));
        assert_eq!(
            AssetOrchardEgressPolicyRecordV1::from_amendment(&kind, 900),
            Some(record.clone())
        );
        let longest = AssetOrchardEgressPolicyRecordV1::new(&asset, "p".repeat(31), &schema, 900)
            .expect("31-byte policy id");
        assert_eq!(longest.governance_kind().len(), 256);

        for (asset_id, schema_hash, policy_id) in [
            (asset.as_str(), "0".repeat(96), "a666.v1".to_string()),
            (asset.as_str(), "CD".repeat(48), "a666.v1".to_string()),
            ("ab", schema.clone(), "a666.v1".to_string()),
            (asset.as_str(), schema.clone(), "tnapp owned".to_string()),
            (asset.as_str(), schema.clone(), "p".repeat(32)),
            (asset.as_str(), schema.clone(), String::new()),
        ] {
            assert!(
                validate_asset_orchard_egress_policy_kind_parts(asset_id, &schema_hash, &policy_id)
                    .is_err(),
                "{asset_id} {schema_hash} {policy_id}"
            );
        }
        assert_eq!(
            AssetOrchardEgressPolicyRecordV1::from_amendment(&kind, 0),
            None
        );
        assert!(
            validate_asset_orchard_egress_policy_kind("asset_orchard_egress_policy_v1:ab").is_err()
        );

        let mut governance = GovernanceState::new(1);
        assert_eq!(
            governance.asset_orchard_egress_policy_registry(),
            AssetOrchardEgressPolicyRegistry::default()
        );
        governance.apply(amendment(&kind, 900));
        let later =
            AssetOrchardEgressPolicyRecordV1::new(&asset, "a666.private-egress.v2", &schema, 950)
                .expect("later record");
        governance.apply(amendment(&later.governance_kind(), 950));
        let mut paused = amendment(
            &AssetOrchardEgressPolicyRecordV1::new(&asset, "paused", &schema, 920)
                .expect("paused record")
                .governance_kind(),
            920,
        );
        paused.paused = true;
        governance.apply(paused);
        governance.apply(amendment(
            GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
            1_000,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
            1_100,
        ));
        let registry = governance.asset_orchard_egress_policy_registry();
        assert_eq!(registry.records.len(), 2);
        assert_eq!(registry.activation_height, Some(1_000));
        assert_eq!(registry.record_at(&asset, 899), None);
        assert_eq!(registry.record_at(&asset, 900), Some(&record));
        assert_eq!(registry.record_at(&asset, 949), Some(&record));
        assert_eq!(registry.record_at(&asset, 950), Some(&later));
        assert_eq!(registry.record_at(&"ef".repeat(48), 2_000), None);
        assert!(!registry.activated_at(999));
        assert!(registry.activated_at(1_000));
    }

    #[test]
    fn shielded_atomic_batch_activation_is_absent_for_legacy_and_cannot_be_postponed() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.shielded_atomic_batch_activation_height(), None);

        governance.apply(amendment(
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            500,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            700,
        ));
        assert_eq!(
            governance.shielded_atomic_batch_activation_height(),
            Some(500)
        );
    }

    #[test]
    fn recipient_format_activation_is_absent_for_legacy_and_cannot_be_postponed() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.recipient_format_activation_height(), None);
        let legacy = serde_json::to_value(&governance).expect("serialize legacy governance");
        assert!(!legacy
            .to_string()
            .contains(GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT));

        governance.apply(amendment(
            GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
            800,
        ));
        governance.apply(amendment(
            GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
            900,
        ));
        assert_eq!(governance.recipient_format_activation_height(), Some(800));

        let mut paused = amendment(GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT, 700);
        paused.paused = true;
        governance.apply(paused);
        assert_eq!(governance.recipient_format_activation_height(), Some(800));
    }

    #[test]
    fn replicated_state_v2_activation_is_absent_for_legacy_and_irreversible_once_scheduled() {
        let mut governance = GovernanceState::new(6);
        assert_eq!(governance.replicated_state_v2_activation_height(), None);

        governance.apply(amendment(
            GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
            500,
        ));
        assert_eq!(
            governance.replicated_state_v2_activation_height(),
            Some(500)
        );

        governance.apply(amendment(
            GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
            700,
        ));
        assert_eq!(
            governance.replicated_state_v2_activation_height(),
            Some(500),
            "a later amendment must not postpone an already scheduled root transition"
        );
    }

    #[test]
    fn arbitrum_retirement_matches_proof_or_domain_and_never_revives_an_older_route() {
        for kind in [
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1,
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
        ] {
            assert!(is_arbitrum_bridge(kind, ETHEREUM_MAINNET_CHAIN_ID));
        }
        assert!(is_arbitrum_bridge(NAV_PROFILE_VERIFIER_SP1_GROTH16, ARBITRUM_SEPOLIA_CHAIN_ID));
        assert!(!is_arbitrum_bridge(NAV_PROFILE_VERIFIER_SP1_GROTH16, ETHEREUM_MAINNET_CHAIN_ID));
        assert!(!is_arbitrum_bridge(NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1, 5_042_002));
        assert!(!is_arbitrum_bridge(SOLANA_DEPOSIT_PROOF, 0));

        let mut gov = GovernanceState::new(6);
        gov.apply(amendment(GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT, 1));
        let mut first = vault_route(1, 2);
        first.source_chain_id = ETHEREUM_MAINNET_CHAIN_ID;
        first.route_id = "ethereum-pfusdc".into();
        activate_route(&mut gov, &first);
        let last = vault_route(2, 3);
        activate_route(&mut gov, &last);
        gov.apply(amendment(GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT, 5));
        let restored: GovernanceState = serde_json::from_slice(&serde_json::to_vec(&gov).unwrap()).unwrap();
        assert_eq!(restored.active_vault_bridge_route_profile(&last.asset_id, 4).unwrap().profile, last);
        assert_eq!(
            restored.active_vault_bridge_route_profile(&last.asset_id, 5).unwrap_err(),
            "Arbitrum bridge retired"
        );
    }

    #[test]
    fn governed_vault_bridge_route_requires_exact_latest_active_profile() {
        let mut governance = GovernanceState::new(6);
        governance.apply(amendment(
            GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
            100,
        ));

        let first = vault_route(1, 110);
        activate_route(&mut governance, &first);
        assert!(governance
            .active_vault_bridge_route_amendment(&first, 110)
            .is_ok());

        let second = vault_route(2, 120);
        activate_route(&mut governance, &second);
        assert!(governance
            .active_vault_bridge_route_amendment(&first, 120)
            .is_err());
        assert!(governance
            .active_vault_bridge_route_amendment(&second, 120)
            .is_ok());

        let mut substituted = second.clone();
        substituted.vault_runtime_code_hash = format!("0x{}", "55".repeat(32));
        assert!(governance
            .active_vault_bridge_route_amendment(&substituted, 120)
            .is_err());

        governance.apply(amendment(
            GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
            999,
        ));
        assert_eq!(
            governance.vault_bridge_route_authority_activation_height(),
            Some(100),
            "route authority activation cannot be postponed after it is scheduled"
        );
    }

    #[test]
    fn governed_vault_bridge_route_policy_selection_fails_closed_on_ambiguity() {
        let mut governance = GovernanceState::new(6);
        governance.apply(amendment(
            GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
            100,
        ));
        let first = vault_route(1, 110);
        activate_route(&mut governance, &first);

        let mut conflicting = first.clone();
        conflicting.vault_runtime_code_hash = format!("0x{}", "55".repeat(32));
        activate_route(&mut governance, &conflicting);

        let error = governance
            .active_vault_bridge_route_policy_hash(&first.asset_id, 110)
            .expect_err("same-epoch conflicting routes must fail closed");
        assert!(error.contains("ambiguous"), "{error}");
    }

    #[test]
    fn vault_bridge_route_profile_rejects_retired_vault_and_expiry_errors() {
        let mut route = vault_route(1, 110);
        route.vault_address = RETIRED_VAULT_BRIDGE_ADDRESS.to_string();
        assert!(route.validate().is_err());

        let mut route = vault_route(1, 110);
        route.expires_at_height = route.activation_height;
        assert!(route.validate().is_err());
    }

    fn activation_record(
        amendment: &GovernanceAmendment,
        height: u64,
    ) -> GovernanceAmendmentActivationRecord {
        GovernanceAmendmentActivationRecord {
            schema: "test".to_string(),
            activation_record_id: format!("record-{}", amendment.amendment_id),
            amendment_id: amendment.amendment_id.clone(),
            chain_id: amendment.chain_id.clone(),
            genesis_hash: amendment.genesis_hash.clone(),
            protocol_version: amendment.protocol_version,
            batch_id: "batch".to_string(),
            kind: amendment.kind.clone(),
            value: amendment.value,
            previous_value: 0,
            new_value: amendment.value,
            activation_height: amendment.activation_height,
            veto_until_height: amendment.veto_until_height,
            activated_height: height,
        }
    }

    #[test]
    fn cap_amendment_without_an_activation_record_is_skipped_not_dated_at_genesis() {
        let kind = crate::external_lane_release_cap_amendment_kind("base-erc20");
        let mut governance = GovernanceState::new(6);
        let dated = amendment(&kind, 50);
        let undated = amendment(&kind, 0);
        governance.apply(dated.clone());
        governance
            .amendment_activation_records
            .push(activation_record(&dated, 40));
        governance.apply(undated);
        assert_eq!(
            governance.external_lane_release_cap_amendments("base-erc20"),
            vec![crate::ExternalLaneReleaseCapAmendment {
                amendment_id: dated.amendment_id,
                cap_bps: 50,
                committed_height: 40,
            }]
        );
    }

    #[test]
    fn committee_amendment_without_an_activation_record_is_skipped_not_dated_at_genesis() {
        let root = [7_u8; 48];
        let mut governance = GovernanceState::new(6);
        let dated = amendment(
            &crate::external_lane_committee_amendment_kind("base-erc20", 2, &root),
            2,
        );
        let undated = amendment(
            &crate::external_lane_committee_amendment_kind("base-erc20", 3, &root),
            3,
        );
        governance.apply(dated.clone());
        governance
            .amendment_activation_records
            .push(activation_record(&dated, 40));
        governance.apply(undated);
        assert_eq!(
            governance.external_lane_committee_amendments("base-erc20"),
            vec![crate::ExternalLaneCommitteeAmendment {
                amendment_id: dated.amendment_id,
                committee_epoch: 2,
                binding: crate::external_lane_committee_binding("base-erc20", 2, &root),
                committed_height: 40,
            }]
        );
    }
}

/// The consensus v2 timeout-QC merge activation height of a chain: its
/// genesis value, else the lowest unpaused governed one. Below it every node
/// and replay applies the released timeout-certificate rule.
pub fn consensus_v2_timeout_qc_merge_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .consensus_v2_timeout_qc_merge_activation_height
        .or_else(|| governance.consensus_v2_timeout_qc_merge_activation_height())
}

pub use pq_proof_quota::{
    is_pq_quota_governance_kind, GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1, GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1,
    GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT,
};
