import FeeExtraction.StateBytes

/-! The proof units a transaction uses. -/

set_option linter.unusedSimpArgs false -- one proof script covers many families; each uses a subset of the lemmas
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open fee_schedule_v1

/-- `c * max x k` checked in a `u64`, with the constants already read as numbers. -/
theorem mul_max_opt (c x k : U64) (n lo : Nat) (hc : c.val = n) (hk : k.val = lo) :
    if n * max lo x.val ≤ U64.max then
      ∃ s, U64.checked_mul c (core.cmp.impls.OrdU64.max x k) = some s ∧ s.val = n * max lo x.val
    else U64.checked_mul c (core.cmp.impls.OrdU64.max x k) = none := by
  have h := mul_opt c (core.cmp.impls.OrdU64.max x k)
  rwa [core.cmp.impls.OrdU64.max_val, Nat.max_comm, hc, hk] at h

/-- Every family, every input: `tx_proof_units_v1` returns the model's number, or `None` exactly when that
    number does not fit in a `u64`. It never panics. -/
theorem tx_proof_units_exact (m : TxMetrics) :
    if FeeScheduleV1.txProofUnits FeeScheduleV1.v1Params (abs m) ≤ U64.max then
      ∃ s, tx_proof_units_v1 m = ok (some s) ∧ s.val = FeeScheduleV1.txProofUnits FeeScheduleV1.v1Params (abs m)
    else tx_proof_units_v1 m = ok none := by
  have c1 : postfiat_types.FEE_V1_SP1_GROTH16_PROOF_UNITS.val = 1000 := by simp [postfiat_types.FEE_V1_SP1_GROTH16_PROOF_UNITS]
  have c2 : postfiat_types.FEE_V1_ASSET_ORCHARD_PROOF_UNITS.val = 1050 := by simp [postfiat_types.FEE_V1_ASSET_ORCHARD_PROOF_UNITS]
  have c3 : postfiat_types.FEE_V1_ORCHARD_ACTION_PROOF_UNITS.val = 125 := by simp [postfiat_types.FEE_V1_ORCHARD_ACTION_PROOF_UNITS]
  have c4 : postfiat_types.FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_UNITS.val = 325 := by simp [postfiat_types.FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_UNITS]
  have c5 : postfiat_types.FEE_V1_PQ_BINIUS_PROOF_UNITS.val = 250 := by simp [postfiat_types.FEE_V1_PQ_BINIUS_PROOF_UNITS]
  cases hf : m.family <;>
    simp only [tx_proof_units_v1, hf, FeeScheduleV1.txProofUnits, FeeScheduleV1.v1Params, abs, famAbs, lift, bind_tc_ok]
  case Sp1Groth16Asset =>
    have h := mul_max_opt _ m.proof_count 1#u64 _ 1 c1 rfl
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      simp only [hh, ite_true]; exact ⟨s, by simp [hs], hv⟩
    · simp only [hh, ite_false]; simp [h]
  case AssetOrchardSwap =>
    have h := mul_max_opt _ m.proof_count 1#u64 _ 1 c2 rfl
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      simp only [hh, ite_true]; exact ⟨s, by simp [hs], hv⟩
    · simp only [hh, ite_false]; simp [h]
  case AssetOrchardPrivateEgress =>
    have h := mul_max_opt _ m.proof_count 1#u64 _ 1 c2 rfl
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      simp only [hh, ite_true]; exact ⟨s, by simp [hs], hv⟩
    · simp only [hh, ite_false]; simp [h]
  case AssetOrchardPrivatePrimary =>
    have h := mul_max_opt _ m.proof_count 2#u64 _ 2 c2 rfl
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      simp only [hh, ite_true]; exact ⟨s, by simp [hs], hv⟩
    · simp only [hh, ite_false]; simp [h]
  case PqBiniusShielded =>
    have h := mul_max_opt _ m.proof_count 1#u64 _ 1 c5 rfl
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      simp only [hh, ite_true]; exact ⟨s, by simp [hs], hv⟩
    · simp only [hh, ite_false]; simp [h]
  case OrchardNative =>
    have h := mul_opt postfiat_types.FEE_V1_ORCHARD_ACTION_PROOF_UNITS m.orchard_action_count
    rw [c3] at h
    split at h <;> rename_i hh
    · obtain ⟨s, hs, hv⟩ := h
      have : max (125 * m.orchard_action_count.val) 325 ≤ U64.max := by scalar_tac
      simp only [this, ite_true]
      exact ⟨core.cmp.impls.OrdU64.max s postfiat_types.FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_UNITS,
        by simp [hs, core.option.Option.Insts.CoreOpsTry_traitTry.branch],
        by rw [core.cmp.impls.OrdU64.max_val, hv, c4]⟩
    · have : ¬ max (125 * m.orchard_action_count.val) 325 ≤ U64.max := by omega
      simp only [this, ite_false]
      simp [h, core.option.Option.Insts.CoreOpsTry_traitTry.branch,
        core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual]
  all_goals simp
end postfiat_execution
