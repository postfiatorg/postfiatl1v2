import FeeExtraction.Funs
import FeeScheduleV1.Schedule

/-!
How the Rust metrics map to the model's, and the state-byte count.

`FeeScheduleV1` is `formal/lean/fee-schedule-v1`, imported unedited. `fee_schedule_v1` is the translated Rust.
-/

set_option linter.unusedSimpArgs false -- one proof script covers many families; each uses a subset of the lemmas
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open fee_schedule_v1

/-- The model's transaction family with the same name. -/
def famAbs : TxFamily → FeeScheduleV1.TxFamily
  | .TransparentTransfer => .transparentTransfer
  | .FastPayCert => .fastPayCert
  | .FastPayUnwrap => .fastPayUnwrap
  | .FastPayDeposit => .fastPayDeposit
  | .FastLaneCertificate => .fastLaneCertificate
  | .FastSwapSettlement => .fastSwapSettlement
  | .Sp1Groth16Asset => .sp1Groth16Asset
  | .NavCoinMint => .navCoinMint
  | .OrchardNative => .orchardNative
  | .AssetOrchardSwap => .assetOrchardSwap
  | .AssetOrchardPrivateEgress => .assetOrchardPrivateEgress
  | .AssetOrchardPrivatePrimary => .assetOrchardPrivatePrimary
  | .PqBiniusShielded => .pqBiniusShielded
  | .NftMint => .nftMint
  | .NftOfferAccept => .nftOfferAccept
  | .GovernanceQuorumBatch => .governanceQuorumBatch
  | .GovernanceRelayedBatch => .governanceRelayedBatch

/-- The model's signature scheme with the same name. -/
def sigAbs : SigScheme → FeeScheduleV1.SigScheme
  | .MlDsa65 => .mlDsa65
  | .MlDsa87 => .mlDsa87
  | .SlhDsaRoot => .slhDsaRoot
  | .SlhDsaRootWithEveryday => .slhDsaRootWithEveryday

/-- The Rust metrics read as the model's: field by field, each `u64` as the number it holds. -/
def abs (m : TxMetrics) : FeeScheduleV1.TxMetrics :=
  { family := famAbs m.family, sigScheme := sigAbs m.sig_scheme, payloadBytes := m.payload_bytes.val
    createsNewAccount := m.creates_new_account, creationReserve := m.creation_reserve.val
    quorumVotes := m.quorum_votes.val, inputCount := m.input_count.val, outputCount := m.output_count.val
    proofCount := m.proof_count.val, orchardActionCount := m.orchard_action_count.val
    governanceWork := m.governance_work.val, amendmentCount := m.amendment_count.val
    fastPayPruningActive := m.fastpay_pruning_active, pqMultiplierBps := m.pq_multiplier_bps.val }

/-- `ceil_div_u64` is the model's `ceilDiv`, including division by zero. -/
theorem ceil_div_exact (n q : U64) :
    ∃ r, ceil_div_u64 n q = ok r ∧ r.val = FeeScheduleV1.ceilDiv n.val q.val := by
  by_cases hq : q.val = 0
  · have : q = 0#u64 := by scalar_tac
    exact ⟨0#u64, by simp [ceil_div_u64, this], by simp [FeeScheduleV1.ceilDiv, hq]⟩
  · have hq' : ¬ q = 0#u64 := by scalar_tac
    obtain ⟨r, hr, hv⟩ : ∃ r, core.num.U64.div_ceil n q = ok r ∧ r.val = n.val ⌈/⌉ q.val := by
      have h := core.num.U64.div_ceil.spec n q hq
      cases hc : core.num.U64.div_ceil n q <;> simp_all
    refine ⟨r, by simp [ceil_div_u64, hq', hr], ?_⟩
    rw [hv, Nat.ceilDiv_eq_add_pred_div]
    by_cases hn : n.val = 0
    · simp only [FeeScheduleV1.ceilDiv, hn]; simp; omega
    · simp [FeeScheduleV1.ceilDiv, hn, hq]

/-- A checked product, as `Option`, for any factor. -/
theorem mul_opt (x y : U64) :
    if x.val * y.val ≤ U64.max then ∃ s, U64.checked_mul x y = some s ∧ s.val = x.val * y.val
    else U64.checked_mul x y = none := by
  have hm := U64.checked_mul_bv_spec x y
  cases hc : U64.checked_mul x y with
  | none => rw [hc] at hm; simp only at hm; simp; omega
  | some p => rw [hc] at hm; obtain ⟨h1, h2, _⟩ := hm; simp [h2]; omega

/-- Every family, every input: `canonical_state_bytes` returns the model's number, or `None` exactly when
    that number does not fit in a `u64`. It never panics. -/
theorem canonical_state_bytes_exact (m : TxMetrics) :
    if FeeScheduleV1.canonicalStateBytes (abs m) ≤ U64.max then
      ∃ s, canonical_state_bytes m = ok (some s) ∧ s.val = FeeScheduleV1.canonicalStateBytes (abs m)
    else canonical_state_bytes m = ok none := by
  have h1 := mul_opt (core.cmp.impls.OrdU64.max m.proof_count 1#u64) 5120#u64
  have h2 := mul_opt (core.cmp.impls.OrdU64.max m.orchard_action_count 1#u64) 2048#u64
  have h3 := mul_opt (core.cmp.impls.OrdU64.max m.amendment_count 1#u64) 23296#u64
  simp only [core.cmp.impls.OrdU64.max_val] at h1 h2 h3
  cases hf : m.family <;>
    simp only [canonical_state_bytes, hf, FeeScheduleV1.canonicalStateBytes, abs, famAbs, lift, bind_tc_ok]
  case TransparentTransfer =>
    cases m.creates_new_account
    · simp
    · simp; scalar_tac
  case Sp1Groth16Asset =>
    have e : 5120 * max 1 m.proof_count.val = max m.proof_count.val (1#u64).val * (5120#u64).val := by
      rw [Nat.mul_comm, Nat.max_comm]; rfl
    rw [e]
    split at h1 <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h1
      simp only [hh, ite_true]
      exact ⟨s, by simp [hs, core.option.Option.Insts.CoreOpsTry_traitTry.branch], hv⟩
    · simp only [hh, ite_false]
      simp [h1, core.option.Option.Insts.CoreOpsTry_traitTry.branch,
        core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual]
  case OrchardNative =>
    have e : 2048 * max 1 m.orchard_action_count.val
        = max m.orchard_action_count.val (1#u64).val * (2048#u64).val := by
      rw [Nat.mul_comm, Nat.max_comm]; rfl
    rw [e]
    split at h2 <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h2
      simp only [hh, ite_true]
      exact ⟨s, by simp [hs, core.option.Option.Insts.CoreOpsTry_traitTry.branch], hv⟩
    · simp only [hh, ite_false]
      simp [h2, core.option.Option.Insts.CoreOpsTry_traitTry.branch,
        core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual]
  case GovernanceQuorumBatch | GovernanceRelayedBatch =>
    have e : 23296 * max 1 m.amendment_count.val
        = max m.amendment_count.val (1#u64).val * (23296#u64).val := by
      rw [Nat.mul_comm, Nat.max_comm]; rfl
    rw [e]
    split at h3 <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h3
      simp only [hh, ite_true]
      exact ⟨s, by simp [hs, core.option.Option.Insts.CoreOpsTry_traitTry.branch], hv⟩
    · simp only [hh, ite_false]
      simp [h3, core.option.Option.Insts.CoreOpsTry_traitTry.branch,
        core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual]
  all_goals simp
  all_goals scalar_tac

end postfiat_execution
