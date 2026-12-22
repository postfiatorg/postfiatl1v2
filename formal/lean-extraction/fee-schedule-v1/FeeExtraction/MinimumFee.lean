import FeeExtraction.StateBytes

/-! The minimum fee. `minimum_fee_v1_exact` at the end is the result. -/

set_option linter.unusedSimpArgs false -- one proof script covers many families; each uses a subset of the lemmas
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open fee_schedule_v1

/-- `u64::try_from` keeps the number when it fits and returns an error when it does not. -/
theorem try_from_spec (x : U128) :
    U64.Insts.CoreConvertTryFromU128TryFromIntError.try_from x
    ⦃ r => (x.val ≤ U64.max ∧ ∃ y : U64, r = .Ok y ∧ y.val = x.val) ∨ (U64.max < x.val ∧ r = .Err ()) ⦄ := by
  unfold U64.Insts.CoreConvertTryFromU128TryFromIntError.try_from core.num.tryFromUScalar
  split <;> rename_i h <;> simp only [WP.spec_ok]
  · left
    refine ⟨by scalar_tac, UScalar.cast .U64 x, by simp, ?_⟩
    have hc := UScalar.cast_inBounds_spec (src_ty := .U128) (tgt_ty := .U64) x (by scalar_tac)
    simpa only [lift, WP.spec_ok] using hc
  · right; exact ⟨by scalar_tac, trivial⟩

@[step] theorem ceil_div_spec (n q : U64) :
    ceil_div_u64 n q ⦃ r => r.val = FeeScheduleV1.ceilDiv n.val q.val ⦄ := by
  obtain ⟨r, h, hv⟩ := ceil_div_exact n q
  rw [h]; simpa using hv

@[step] theorem sig_fee_spec (s : SigScheme) :
    SigScheme.fee s ⦃ r => r.val = FeeScheduleV1.sigVerifyFee FeeScheduleV1.v1Params (sigAbs s) ∧ r.val ≤ 129 ⦄ := by
  cases s <;> simp only [SigScheme.fee, sigAbs, FeeScheduleV1.sigVerifyFee, FeeScheduleV1.v1Params] <;> step* <;>
    simp_all [global_simps]
  scalar_tac

/-- What a result `r` for metrics `m` has to mean. -/
def Post (m : TxMetrics) (r : Option U64) : Prop :=
  match r with
  | some f => FeeScheduleV1.canonicalStateBytes (abs m) ≤ U64.max ∧
      f.val = FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs m)
  | none => U64.max < FeeScheduleV1.canonicalStateBytes (abs m) ∨
      U64.max < FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs m)

theorem ceilDiv_le (n q : Nat) (hq : 0 < q) : FeeScheduleV1.ceilDiv n q ≤ n := by
  unfold FeeScheduleV1.ceilDiv
  split
  · omega
  · rename_i h; simp at h
    apply Nat.div_le_of_le_mul
    have : n ≤ q * n := Nat.le_mul_of_pos_left n hq
    have : q ≤ q * n := Nat.le_mul_of_pos_right q (by omega)
    rcases Nat.lt_or_ge q 2 with h2 | h2
    · have : q = 1 := by omega
      subst this; omega
    · have : q + n ≤ q * n + 1 := by nlinarith [Nat.pos_of_ne_zero h.1]
      omega

/-- The last two calls: `try_into().ok()`. -/
theorem tail_spec (m : TxMetrics) (F : U128) (hs : FeeScheduleV1.canonicalStateBytes (abs m) ≤ U64.max)
    (hF : F.val = FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs m)) :
    (do let r ← U64.Insts.CoreConvertTryFromU128TryFromIntError.try_from F
        core.result.Result.ok r) ⦃ r => Post m r ⦄ := by
  have h0 := try_from_spec F
  cases he : U64.Insts.CoreConvertTryFromU128TryFromIntError.try_from F <;> rw [he] at h0 <;> try (simp at h0; done)
  rename_i r
  simp only [WP.spec_ok] at h0
  rcases h0 with ⟨hle, y, rfl, hy⟩ | ⟨hgt, rfl⟩
  · simp [core.result.Result.ok, Post, hs, hy, hF]
  · simp only [hF] at hgt
    simp [core.result.Result.ok, Post, hgt]

theorem from_val (x : U64) : (core.convert.num.FromU128U64.from x).val = x.val :=
  core.convert.num.FromU128U64.from_val_eq x

theorem abs_fields (m : TxMetrics) :
    (abs m).family = famAbs m.family ∧
    (abs m).sigScheme = sigAbs m.sig_scheme ∧
    (abs m).payloadBytes = m.payload_bytes.val ∧
    (abs m).createsNewAccount = m.creates_new_account ∧
    (abs m).creationReserve = m.creation_reserve.val ∧
    (abs m).quorumVotes = m.quorum_votes.val ∧
    (abs m).inputCount = m.input_count.val ∧
    (abs m).outputCount = m.output_count.val ∧
    (abs m).proofCount = m.proof_count.val ∧
    (abs m).orchardActionCount = m.orchard_action_count.val ∧
    (abs m).governanceWork = m.governance_work.val ∧
    (abs m).fastPayPruningActive = m.fastpay_pruning_active ∧
    (abs m).pqMultiplierBps = m.pq_multiplier_bps.val := by
  simp [abs]

theorem sat_sub (x y : U64) : (core.num.U64.saturating_sub x y).val = x.val - y.val := by
  simp only [core.num.U64.saturating_sub, UScalar.saturating_sub, UScalar.val]
  have := x.hBounds
  have h2 : 2 ^ UScalarTy.U64.numBits = 18446744073709551616 := by simp
  simp only [BitVec.toNat_ofNat]
  rw [Nat.mod_eq_of_lt] <;> omega

/-- The derived `==` on `TxFamily`, at the five places the fee code uses it. -/
theorem fam_eq :
    TxFamily.Insts.CoreCmpPartialEqTxFamily.eq .FastPayCert .FastPayCert = ok true ∧
    TxFamily.Insts.CoreCmpPartialEqTxFamily.eq .FastPayUnwrap .FastPayCert = ok false ∧
    TxFamily.Insts.CoreCmpPartialEqTxFamily.eq .AssetOrchardSwap .AssetOrchardPrivatePrimary = ok false ∧
    TxFamily.Insts.CoreCmpPartialEqTxFamily.eq .AssetOrchardPrivateEgress .AssetOrchardPrivatePrimary = ok false ∧
    TxFamily.Insts.CoreCmpPartialEqTxFamily.eq .AssetOrchardPrivatePrimary .AssetOrchardPrivatePrimary = ok true := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;> simp [TxFamily.Insts.CoreCmpPartialEqTxFamily.eq, TxFamily.read_discriminant]

theorem ceilDiv_eq (n q : Nat) (hq : 0 < q) : n ⌈/⌉ q = FeeScheduleV1.ceilDiv n q := by
  rw [Nat.ceilDiv_eq_add_pred_div]
  by_cases hn : n = 0
  · subst hn; simp only [FeeScheduleV1.ceilDiv]; simp; omega
  · have : q ≠ 0 := by omega
    simp [FeeScheduleV1.ceilDiv, hn, this]

set_option maxHeartbeats 4000000 in
/-- Every family: the call returns, and its result means what `Post` says. -/
theorem minimum_fee_v1_spec (m : TxMetrics) : minimum_fee_v1 m ⦃ r => Post m r ⦄ := by
  have hs := canonical_state_bytes_exact m
  unfold minimum_fee_v1
  split at hs <;> rename_i hh
  · obtain ⟨st, hst, hsv⟩ := hs
    simp only [hst, core.option.Option.Insts.CoreOpsTry_traitTry.branch, lift]
    step as ⟨b, hb⟩
    step as ⟨sf, hsf⟩
    step as ⟨v, hv, hvle⟩
    step as ⟨votes, hvotes⟩
    replace hb : b.val = FeeScheduleV1.ceilDiv m.payload_bytes.val 512 := by simpa [global_simps] using hb
    replace hsf : sf.val = FeeScheduleV1.ceilDiv st.val 256 := by simpa [global_simps] using hsf
    replace hvotes : votes.val = m.quorum_votes.val * 16 := by simpa [global_simps, from_val] using hvotes
    have hsub := sat_sub m.output_count m.input_count
    obtain ⟨a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13⟩ := abs_fields m
    cases hf : m.family <;>
      simp only [fam_eq.1, fam_eq.2.1, fam_eq.2.2.1, fam_eq.2.2.2.1, fam_eq.2.2.2.2, bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
    case FastPayCert | FastPayUnwrap =>
      cases hp : m.fastpay_pruning_active <;> simp <;> step* <;>
      first
      | (simp only [from_val, hsub, global_simps] at *
         scalar_tac)
      | (apply tail_spec m _ hh
         simp only [FeeScheduleV1.minimumFee, a1, a3, a6, a7, a8, a12, hf, famAbs, ← hsv, hp]
         simp only [FeeScheduleV1.v1Params, Bool.false_eq_true, ↓reduceIte]
         simp only [from_val, hsub, global_simps] at *
         simp only [← hb, ← hsf]
         (try split) <;> scalar_tac)
    case PqBiniusShielded =>
      have hc : (core.convert.num.FromU128U64.from postfiat_types.FEE_V1_PQ_BINIUS_PROOF_FEE_ATOMS).val = 4500 := by
        rw [from_val]; simp [global_simps]
      have hx : (core.convert.num.FromU128U64.from (core.cmp.impls.OrdU64.max m.pq_multiplier_bps 10000#u64)).val
          = max 10000 m.pq_multiplier_bps.val := by rw [from_val, core.cmp.impls.OrdU64.max_val, Nat.max_comm]; rfl
      have e1 := from_val b
      have e2 := from_val sf
      have e3 := from_val m.creation_reserve
      step as ⟨x1, h1⟩
      have b2 : x1.val + (core.convert.num.FromU128U64.from m.creation_reserve).val ≤ U128.max := by scalar_tac
      step as ⟨x2, h2⟩
      have b3 : (core.convert.num.FromU128U64.from postfiat_types.FEE_V1_PQ_BINIUS_PROOF_FEE_ATOMS).val *
          (core.convert.num.FromU128U64.from (core.cmp.impls.OrdU64.max m.pq_multiplier_bps 10000#u64)).val ≤ U128.max := by
        rw [hc, hx]; scalar_tac
      step as ⟨p, h3⟩
      step as ⟨c, h4⟩
      have h5 : c.val = FeeScheduleV1.ceilDiv (4500 * max 10000 m.pq_multiplier_bps.val) 10000 := by
        rw [h4, h3, hc, hx, ← ceilDiv_eq _ _ (by omega)]
      have h6 := ceilDiv_le (4500 * max 10000 m.pq_multiplier_bps.val) 10000 (by omega)
      have h7 : x2.val + c.val ≤ U128.max := by scalar_tac
      step as ⟨F, h8⟩
      apply tail_spec m _ hh
      simp only [FeeScheduleV1.minimumFee, a1, a3, a5, a13, hf, famAbs, ← hsv, FeeScheduleV1.scaleFeeBps]
      simp only [FeeScheduleV1.v1Params, ← h5, ← hb, ← hsf]
      omega
    case AssetOrchardSwap | AssetOrchardPrivateEgress | AssetOrchardPrivatePrimary =>
      simp
      step* <;>
      first
      | (simp only [from_val, core.cmp.impls.OrdU64.max_val, global_simps] at *
         scalar_tac)
      | (apply tail_spec m _ hh
         simp only [FeeScheduleV1.minimumFee, a1, a3, a9, hf, famAbs, ← hsv]
         simp only [FeeScheduleV1.v1Params]
         simp only [from_val, core.cmp.impls.OrdU64.max_val, global_simps] at *
         simp only [← hb, ← hsf]
         scalar_tac)
    case GovernanceQuorumBatch =>
      step*
      apply tail_spec m _ hh
      simp [FeeScheduleV1.minimumFee, a1, hf, famAbs]
    all_goals
      step* <;>
      first
      | (simp only [from_val, core.cmp.impls.OrdU128.max_val, core.cmp.impls.OrdU64.max_val, global_simps] at *
         scalar_tac)
      | (apply tail_spec m _ hh
         simp only [FeeScheduleV1.minimumFee, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, hf, famAbs,
           ← hsv, ← hv]
         simp only [FeeScheduleV1.v1Params]
         simp only [from_val, core.cmp.impls.OrdU128.max_val, core.cmp.impls.OrdU64.max_val, global_simps] at *
         simp only [← hb, ← hsf]
         scalar_tac)
  · simp only [hs, core.option.Option.Insts.CoreOpsTry_traitTry.branch, lift,
      core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual]
    step*
    simp only [Post]; left; omega

/-- Every family, every input: `minimum_fee_v1` returns the model's fee, or `None` exactly when the state
    bytes or the fee do not fit in a `u64`. It never panics. -/
theorem minimum_fee_v1_exact (m : TxMetrics) :
    if FeeScheduleV1.canonicalStateBytes (abs m) ≤ U64.max ∧
        FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs m) ≤ U64.max then
      ∃ f, minimum_fee_v1 m = ok (some f) ∧ f.val = FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs m)
    else minimum_fee_v1 m = ok none := by
  have h := minimum_fee_v1_spec m
  cases hr : minimum_fee_v1 m with
  | ret r =>
    rw [hr] at h; simp only [WP.spec_ok] at h
    cases r with
    | none => simp only [Post] at h; rw [ite_eq_right (by omega)]
    | some f => simp only [Post] at h; have := f.hBounds; rw [ite_eq_left ⟨h.1, by scalar_tac⟩]; exact ⟨f, rfl, h.2⟩
  | _ => rw [hr] at h; simp at h
end postfiat_execution
