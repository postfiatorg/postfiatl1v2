import ConsensusV2.Types
import ConsensusV2.StateMachine

/-!
# General properties of the timeout-certificate high-QC rules

`highestTimeoutQcFixed` models Rust `highest_timeout_qc_merge_same_block`
(`ConsensusV2TimeoutQcRule::MergeSameBlock`); `highestTimeoutQc` models the released
`highest_timeout_qc_strict` (commit `cade001b2`). Both are defined in `StateMachine.lean` with
the same loop structure as the Rust functions.

Every theorem here is general: it holds for every list of timeout votes.

* `highestTimeoutQcFixed_some_spec`: the result is a reported QC of top rank with the
  smallest certificate id at that rank, and every QC at that rank names its block.
* `highestTimeoutQcFixed_none_iff`: no high QC exactly when no vote reports one.
* `highestTimeoutQcFixed_error_iff`: refusal exactly when the top rank holds two blocks.
* `highestTimeoutQcFixed_ok_of_single_block`: never refuses when the top rank holds one block.
* `highestTimeoutQcFixed_eq_of_same_reported` and `highestTimeoutQcFixed_perm`: the result
  depends only on the set of reported QCs, so not on vote order.
* `highestTimeoutQcFixed_extends_strict`: whenever the released rule succeeds, the merged
  rule succeeds with the same result.
-/

namespace ConsensusV2

/-! ## Rank order as natural-number facts -/

theorem phase_eq_iff_toNat {a b : Phase} : a = b ↔ a.toNat = b.toNat := by
  cases a <;> cases b <;> simp [Phase.toNat]

theorem round_eq_iff {a b : Round} : a = b ↔ a.height = b.height ∧ a.view = b.view := by
  cases a; cases b; simp

theorem qcRankLt_iff {a b : QcRef} : qcRankLt a b ↔
    a.round.height < b.round.height ∨
    (a.round.height = b.round.height ∧ (a.round.view < b.round.view ∨
      (a.round.view = b.round.view ∧ a.phase.toNat < b.phase.toNat))) := by
  show (Round.lt a.round b.round ∨ (a.round = b.round ∧ Phase.lt a.phase b.phase)) ↔ _
  unfold Round.lt Phase.lt
  rw [round_eq_iff]
  constructor
  · intro h; ((try simp only [Height, View] at *) <;> omega)
  · intro h; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankEq_iff {a b : QcRef} : qcRankEq a b ↔
    a.round.height = b.round.height ∧ a.round.view = b.round.view ∧
      a.phase.toNat = b.phase.toNat := by
  unfold qcRankEq
  rw [round_eq_iff, phase_eq_iff_toNat]
  constructor
  · intro h; ((try simp only [Height, View] at *) <;> omega)
  · intro h; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankLe_iff {a b : QcRef} : qcRankLe a b ↔
    a.round.height < b.round.height ∨
    (a.round.height = b.round.height ∧ (a.round.view < b.round.view ∨
      (a.round.view = b.round.view ∧ a.phase.toNat ≤ b.phase.toNat))) := by
  show (Round.lt a.round b.round ∨ (a.round = b.round ∧ Phase.le a.phase b.phase)) ↔ _
  unfold Round.lt Phase.le
  rw [round_eq_iff]
  constructor
  · intro h; ((try simp only [Height, View] at *) <;> omega)
  · intro h; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankEq_refl (a : QcRef) : qcRankEq a a := ⟨rfl, rfl⟩

theorem qcRankEq_symm {a b : QcRef} (h : qcRankEq a b) : qcRankEq b a := by
  rw [qcRankEq_iff] at *; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankEq_trans {a b c : QcRef} (h1 : qcRankEq a b) (h2 : qcRankEq b c) :
    qcRankEq a c := by
  rw [qcRankEq_iff] at *; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankEq_of_le_of_le {a b : QcRef} (h1 : qcRankLe a b) (h2 : qcRankLe b a) :
    qcRankEq a b := by
  rw [qcRankLe_iff] at h1 h2; rw [qcRankEq_iff]; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankLe_of_le_of_eq {a b c : QcRef} (h1 : qcRankLe a b) (h2 : qcRankEq c b) :
    qcRankLe a c := by
  rw [qcRankLe_iff] at *; rw [qcRankEq_iff] at h2; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankLe_of_eq {a b : QcRef} (h : qcRankEq a b) : qcRankLe a b := by
  rw [qcRankLe_iff]; rw [qcRankEq_iff] at h; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankLe_of_not_lt {a b : QcRef} (h : ¬ qcRankLt a b) : qcRankLe b a := by
  rw [qcRankLt_iff] at h; rw [qcRankLe_iff]; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankLe_of_lt_of_le {a b c : QcRef} (h1 : qcRankLt a b) (h2 : qcRankLe b c) :
    qcRankLe a c := by
  rw [qcRankLt_iff] at h1; rw [qcRankLe_iff] at *; ((try simp only [Height, View] at *) <;> omega)

theorem not_qcRankEq_of_lt_of_le {a b c : QcRef} (h1 : qcRankLt a b) (h2 : qcRankLe b c) :
    ¬ qcRankEq a c := by
  rw [qcRankLt_iff] at h1; rw [qcRankLe_iff] at h2; rw [qcRankEq_iff]; ((try simp only [Height, View] at *) <;> omega)

theorem qcRankEq_of_le_of_le_of_eq {r c m : QcRef} (h1 : qcRankLe r c) (h2 : qcRankLe c m)
    (h3 : qcRankEq r m) : qcRankEq r c := by
  rw [qcRankLe_iff] at h1 h2; rw [qcRankEq_iff] at *; ((try simp only [Height, View] at *) <;> omega)

/-- Two references of equal rank with equal certificate id and block are equal. -/
theorem qcRef_eq_of_rank_cert_block {a b : QcRef} (hr : qcRankEq a b) (hc : a.certId = b.certId)
    (hb : a.block = b.block) : a = b := by
  cases a; cases b
  rcases hr with ⟨hr, hp⟩
  simp only at hr hp hc hb
  subst hr hp hc hb
  rfl

/-! ## Reported QCs -/

/-- The QC references the votes report, in vote order (Rust: `filter_map(|vote| vote.high_qc)`). -/
def reportedQcs (votes : List TimeoutVote) : List QcRef := votes.filterMap (·.highQc)

theorem mem_reportedQcs {votes : List TimeoutVote} {r : QcRef} :
    r ∈ reportedQcs votes ↔ ∃ v ∈ votes, v.highQc = some r := by
  simp [reportedQcs, List.mem_filterMap]

theorem highestTimeoutQcFixed_def (votes : List TimeoutVote) :
    highestTimeoutQcFixed votes =
      match maxRankRef (reportedQcs votes) with
      | none => .ok none
      | some top => mergeGo top none (reportedQcs votes) := rfl

theorem highestTimeoutQc_def (votes : List TimeoutVote) :
    highestTimeoutQc votes = strictGo none (reportedQcs votes) := rfl

/-! ## First pass: `maxRankRef` -/

theorem maxRankRef_none_iff {l : List QcRef} : maxRankRef l = none ↔ l = [] := by
  cases l with
  | nil => simp [maxRankRef]
  | cons r rs =>
    simp only [maxRankRef, reduceCtorEq, iff_false]
    cases maxRankRef rs with
    | none => simp
    | some best => by_cases h : qcRankLt best r <;> simp [h]

theorem maxRankRef_spec : ∀ {l : List QcRef} {t : QcRef}, maxRankRef l = some t →
    t ∈ l ∧ ∀ x ∈ l, qcRankLe x t
  | [], _, h => by simp [maxRankRef] at h
  | r :: rs, t, h => by
    unfold maxRankRef at h
    cases hrest : maxRankRef rs with
    | none =>
      rw [hrest] at h
      simp only [Option.some.injEq] at h
      subst h
      have hrs : rs = [] := maxRankRef_none_iff.mp hrest
      subst hrs
      refine ⟨List.mem_singleton_self _, ?_⟩
      intro x hx
      rw [List.mem_singleton] at hx
      subst hx
      exact qcRankLe_refl _
    | some best =>
      rw [hrest] at h
      have ih := maxRankRef_spec hrest
      by_cases hlt : qcRankLt best r
      · simp only [hlt, ↓reduceIte, Option.some.injEq] at h
        subst h
        refine ⟨List.mem_cons_self, ?_⟩
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact qcRankLe_refl _
        · exact qcRankLe_trans (ih.2 x hx) (qcRankLe_of_lt hlt)
      · simp only [hlt, ↓reduceIte, Option.some.injEq] at h
        subst h
        refine ⟨List.mem_cons_of_mem _ ih.1, ?_⟩
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact qcRankLe_of_not_lt hlt
        · exact ih.2 x hx

/-! ## Second pass: `mergeGo` -/

theorem mergeStep_error {h : Option QcRef} {r : QcRef} {e : String}
    (hs : mergeStep h r = .error e) : e = timeoutQcConflict := by
  unfold mergeStep at hs
  cases h with
  | none => cases hs
  | some c =>
    simp only at hs
    split at hs
    · injection hs with hs; exact hs.symm
    · split at hs <;> cases hs

theorem mergeGo_error : ∀ {top : QcRef} {h : Option QcRef} {rs : List QcRef} {e : String},
    mergeGo top h rs = .error e → e = timeoutQcConflict
  | _, _, [], _, hg => by simp [mergeGo] at hg
  | top, h, r :: rs, e, hg => by
    unfold mergeGo at hg
    split at hg
    · split at hg
      · rename_i e' hs
        injection hg with hg
        subst hg
        exact mergeStep_error hs
      · exact mergeGo_error hg
    · exact mergeGo_error hg

/-- What a successful second pass returns. -/
theorem mergeGo_ok_spec : ∀ {top : QcRef} {h res : Option QcRef} {rs : List QcRef},
    mergeGo top h rs = .ok res →
    (res = none → h = none ∧ ∀ x ∈ rs, ¬ qcRankEq x top) ∧
    ∀ m, res = some m →
      ((m ∈ rs ∧ qcRankEq m top) ∨ h = some m) ∧
      (∀ x ∈ rs, qcRankEq x top → m.certId ≤ x.certId ∧ x.block = m.block) ∧
      (∀ c, h = some c → m.certId ≤ c.certId ∧ c.block = m.block)
  | _, h, res, [], hg => by
    simp only [mergeGo, Except.ok.injEq] at hg
    subst hg
    refine ⟨fun hn => ⟨hn, by simp⟩, ?_⟩
    intro m hm
    refine ⟨Or.inr hm, by simp, ?_⟩
    intro c hc
    rw [hm] at hc
    injection hc with hc
    subst hc
    exact ⟨Nat.le_refl _, rfl⟩
  | top, h, res, r :: rs, hg => by
    unfold mergeGo at hg
    by_cases htop : qcRankEq r top
    · simp only [htop, ↓reduceIte] at hg
      split at hg
      · cases hg
      · rename_i next hs
        have ih := mergeGo_ok_spec hg
        -- the step always yields `some`
        have hnext : ∃ n, next = some n ∧
            (h = none → n = r) ∧
            (∀ c, h = some c → r.block = c.block ∧
              ((n = r ∧ r.certId < c.certId) ∨ (n = c ∧ ¬ r.certId < c.certId))) := by
          unfold mergeStep at hs
          cases h with
          | none =>
            injection hs with hs
            refine ⟨r, hs.symm, fun _ => rfl, ?_⟩
            intro c hc
            cases hc
          | some c =>
            simp only at hs
            split at hs
            · cases hs
            · rename_i hblk
              have hblk' : r.block = c.block := Classical.byContradiction hblk
              split at hs
              · rename_i hlt
                injection hs with hs
                refine ⟨r, hs.symm, ?_, ?_⟩
                · intro hc; cases hc
                intro c' hc'
                injection hc' with hc'
                subst hc'
                exact ⟨hblk', Or.inl ⟨rfl, hlt⟩⟩
              · rename_i hlt
                injection hs with hs
                refine ⟨c, hs.symm, ?_, ?_⟩
                · intro hc; cases hc
                intro c' hc'
                injection hc' with hc'
                subst hc'
                exact ⟨hblk', Or.inr ⟨rfl, hlt⟩⟩
        rcases hnext with ⟨n, hn, hnone, hsome⟩
        subst hn
        refine ⟨fun hres => absurd (ih.1 hres).1 (by simp), ?_⟩
        intro m hm
        rcases ih.2 m hm with ⟨hfirst, hrest, hprev⟩
        have hn_le := hprev n rfl
        cases h with
        | none =>
          have hnr : n = r := hnone rfl
          subst hnr
          refine ⟨?_, ?_, fun c hc => by cases hc⟩
          · rcases hfirst with ⟨hmem, heq⟩ | hsome'
            · exact Or.inl ⟨List.mem_cons_of_mem _ hmem, heq⟩
            · injection hsome' with hsome'
              subst hsome'
              exact Or.inl ⟨List.mem_cons_self, htop⟩
          · intro x hx hxtop
            rcases List.mem_cons.mp hx with rfl | hx
            · exact hn_le
            · exact hrest x hx hxtop
        | some c =>
          rcases hsome c rfl with ⟨hblk, hcase⟩
          rcases hcase with ⟨hnr, hlt⟩ | ⟨hnc, hnlt⟩
          · subst hnr
            refine ⟨?_, ?_, ?_⟩
            · rcases hfirst with ⟨hmem, heq⟩ | hsome'
              · exact Or.inl ⟨List.mem_cons_of_mem _ hmem, heq⟩
              · injection hsome' with hsome'
                subst hsome'
                exact Or.inl ⟨List.mem_cons_self, htop⟩
            · intro x hx hxtop
              rcases List.mem_cons.mp hx with rfl | hx
              · exact hn_le
              · exact hrest x hx hxtop
            · intro c' hc'
              injection hc' with hc'
              subst hc'
              exact ⟨Nat.le_of_lt (Nat.lt_of_le_of_lt hn_le.1 hlt), hblk.symm.trans hn_le.2⟩
          · subst hnc
            refine ⟨?_, ?_, ?_⟩
            · rcases hfirst with ⟨hmem, heq⟩ | hsome'
              · exact Or.inl ⟨List.mem_cons_of_mem _ hmem, heq⟩
              · exact Or.inr hsome'
            · intro x hx hxtop
              rcases List.mem_cons.mp hx with rfl | hx
              · exact ⟨Nat.le_trans hn_le.1 (Nat.le_of_not_lt hnlt), hblk.trans hn_le.2⟩
              · exact hrest x hx hxtop
            · intro c' hc'
              injection hc' with hc'
              subst hc'
              exact hn_le
    · simp only [htop, ↓reduceIte] at hg
      have ih := mergeGo_ok_spec hg
      refine ⟨?_, ?_⟩
      · intro hres
        refine ⟨(ih.1 hres).1, ?_⟩
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact htop
        · exact (ih.1 hres).2 x hx
      · intro m hm
        rcases ih.2 m hm with ⟨hfirst, hrest, hprev⟩
        refine ⟨?_, ?_, hprev⟩
        · rcases hfirst with ⟨hmem, heq⟩ | hsome'
          · exact Or.inl ⟨List.mem_cons_of_mem _ hmem, heq⟩
          · exact Or.inr hsome'
        · intro x hx hxtop
          rcases List.mem_cons.mp hx with rfl | hx
          · exact absurd hxtop htop
          · exact hrest x hx hxtop

/-- The second pass succeeds whenever every reference it keeps names one block. -/
theorem mergeGo_ok_of_single_block : ∀ {top : QcRef} {h : Option QcRef} {rs : List QcRef},
    (∀ x y, ((x ∈ rs ∧ qcRankEq x top) ∨ h = some x) →
      ((y ∈ rs ∧ qcRankEq y top) ∨ h = some y) → x.block = y.block) →
    ∃ res, mergeGo top h rs = .ok res
  | _, h, [], _ => ⟨h, rfl⟩
  | top, h, r :: rs, hsingle => by
    unfold mergeGo
    by_cases htop : qcRankEq r top
    · simp only [htop, ↓reduceIte]
      have hr_in : (r ∈ r :: rs ∧ qcRankEq r top) ∨ h = some r :=
        Or.inl ⟨List.mem_cons_self, htop⟩
      -- the step succeeds and keeps one of `h`, `r`
      have hstep : ∃ n, mergeStep h r = .ok (some n) ∧ (n = r ∨ h = some n) := by
        unfold mergeStep
        cases h with
        | none => exact ⟨r, rfl, Or.inl rfl⟩
        | some c =>
          have hblk : r.block = c.block := hsingle r c hr_in (Or.inr rfl)
          simp only [hblk, ne_eq, not_true_eq_false, ↓reduceIte]
          by_cases hlt : r.certId < c.certId
          · exact ⟨r, by simp [hlt], Or.inl rfl⟩
          · exact ⟨c, by simp [hlt], Or.inr rfl⟩
      rcases hstep with ⟨n, hs, hn⟩
      rw [hs]
      apply mergeGo_ok_of_single_block
      intro x y hx hy
      have lift : ∀ z, ((z ∈ rs ∧ qcRankEq z top) ∨ some n = some z) →
          ((z ∈ r :: rs ∧ qcRankEq z top) ∨ h = some z) := by
        intro z hz
        rcases hz with ⟨hm, he⟩ | hz
        · exact Or.inl ⟨List.mem_cons_of_mem _ hm, he⟩
        · injection hz with hz
          subst hz
          rcases hn with rfl | hn
          · exact hr_in
          · exact Or.inr hn
      exact hsingle x y (lift x hx) (lift y hy)
    · simp only [htop, ↓reduceIte]
      apply mergeGo_ok_of_single_block
      intro x y hx hy
      have lift : ∀ z, ((z ∈ rs ∧ qcRankEq z top) ∨ h = some z) →
          ((z ∈ r :: rs ∧ qcRankEq z top) ∨ h = some z) := by
        intro z hz
        rcases hz with ⟨hm, he⟩ | hz
        · exact Or.inl ⟨List.mem_cons_of_mem _ hm, he⟩
        · exact Or.inr hz
      exact hsingle x y (lift x hx) (lift y hy)

/-! ## The merged rule (`highestTimeoutQcFixed`) -/

/-- **Spec, some.** The chosen QC is reported by some vote, has top rank, has the smallest
    certificate id among the QCs at that rank, and every QC at that rank names its block. -/
theorem highestTimeoutQcFixed_some_spec {votes : List TimeoutVote} {r : QcRef}
    (h : highestTimeoutQcFixed votes = .ok (some r)) :
    r ∈ reportedQcs votes ∧
    (∀ x ∈ reportedQcs votes, qcRankLe x r) ∧
    (∀ x ∈ reportedQcs votes, qcRankEq x r → r.certId ≤ x.certId ∧ x.block = r.block) := by
  rw [highestTimeoutQcFixed_def] at h
  cases htop : maxRankRef (reportedQcs votes) with
  | none => rw [htop] at h; cases h
  | some top =>
    rw [htop] at h
    have hmax := maxRankRef_spec htop
    rcases (mergeGo_ok_spec h).2 r rfl with ⟨hfirst, hrest, _⟩
    rcases hfirst with ⟨hmem, hrtop⟩ | hnone
    · refine ⟨hmem, ?_, ?_⟩
      · intro x hx
        exact qcRankLe_of_le_of_eq (hmax.2 x hx) hrtop
      · intro x hx hxr
        exact hrest x hx (qcRankEq_trans hxr hrtop)
    · cases hnone

/-- **Spec, none.** No high QC exactly when no vote reports a QC. -/
theorem highestTimeoutQcFixed_none_iff {votes : List TimeoutVote} :
    highestTimeoutQcFixed votes = .ok none ↔ reportedQcs votes = [] := by
  constructor
  · intro h
    rw [highestTimeoutQcFixed_def] at h
    cases htop : maxRankRef (reportedQcs votes) with
    | none => exact maxRankRef_none_iff.mp htop
    | some top =>
      rw [htop] at h
      have hmax := maxRankRef_spec htop
      exact absurd (qcRankEq_refl top) (((mergeGo_ok_spec h).1 rfl).2 top hmax.1)
  · intro h
    rw [highestTimeoutQcFixed_def, h]
    rfl

/-- Every refusal carries the one conflict message. -/
theorem highestTimeoutQcFixed_error_msg {votes : List TimeoutVote} {e : String}
    (h : highestTimeoutQcFixed votes = .error e) : e = timeoutQcConflict := by
  rw [highestTimeoutQcFixed_def] at h
  cases htop : maxRankRef (reportedQcs votes) with
  | none => rw [htop] at h; cases h
  | some top => rw [htop] at h; exact mergeGo_error h

/-- The top rank holds two blocks: some reported QC `x` of top rank and a reported QC `y` of the
    same rank name different blocks. -/
def TopRankConflict (votes : List TimeoutVote) : Prop :=
  ∃ x ∈ reportedQcs votes, ∃ y ∈ reportedQcs votes,
    (∀ z ∈ reportedQcs votes, qcRankLe z x) ∧ qcRankEq y x ∧ y.block ≠ x.block

/-- **Never refuses when the top rank holds a single block.** -/
theorem highestTimeoutQcFixed_ok_of_single_block {votes : List TimeoutVote}
    (h : ¬ TopRankConflict votes) : ∃ res, highestTimeoutQcFixed votes = .ok res := by
  rw [highestTimeoutQcFixed_def]
  cases htop : maxRankRef (reportedQcs votes) with
  | none => exact ⟨none, rfl⟩
  | some top =>
    have hmax := maxRankRef_spec htop
    apply mergeGo_ok_of_single_block
    intro x y hx hy
    rcases hx with ⟨hxm, hxt⟩ | hx
    · rcases hy with ⟨hym, hyt⟩ | hy
      · apply Classical.byContradiction
        intro hne
        apply h
        refine ⟨x, hxm, y, hym, ?_, qcRankEq_trans hyt (qcRankEq_symm hxt), fun hb => hne hb.symm⟩
        intro z hz
        exact qcRankLe_of_le_of_eq (hmax.2 z hz) hxt
      · cases hy
    · cases hx

/-- **Refusal exactly when the top rank holds two blocks.** -/
theorem highestTimeoutQcFixed_error_iff {votes : List TimeoutVote} :
    (∃ e, highestTimeoutQcFixed votes = .error e) ↔ TopRankConflict votes := by
  constructor
  · rintro ⟨e, he⟩
    apply Classical.byContradiction
    intro hno
    rcases highestTimeoutQcFixed_ok_of_single_block hno with ⟨res, hres⟩
    rw [he] at hres
    cases hres
  · rintro ⟨x, hx, y, hy, hxtop, hyx, hblk⟩
    cases hres : highestTimeoutQcFixed votes with
    | error e => exact ⟨e, rfl⟩
    | ok res =>
      cases res with
      | none =>
        have hempty := highestTimeoutQcFixed_none_iff.mp hres
        rw [hempty] at hx
        cases hx
      | some m =>
        have hspec := highestTimeoutQcFixed_some_spec hres
        have hxm : qcRankEq x m := qcRankEq_of_le_of_le (hspec.2.1 x hx) (hxtop m hspec.1)
        have hbx := (hspec.2.2 x hx hxm).2
        have hby := (hspec.2.2 y hy (qcRankEq_trans hyx hxm)).2
        exact absurd (hby.trans hbx.symm) hblk

/-- **The result depends only on the set of reported QCs.** -/
theorem highestTimeoutQcFixed_eq_of_same_reported {votes votes' : List TimeoutVote}
    (hsame : ∀ r, r ∈ reportedQcs votes ↔ r ∈ reportedQcs votes') :
    highestTimeoutQcFixed votes = highestTimeoutQcFixed votes' := by
  have hconf : TopRankConflict votes ↔ TopRankConflict votes' := by
    unfold TopRankConflict
    constructor
    · rintro ⟨x, hx, y, hy, hz, hyx, hb⟩
      exact ⟨x, (hsame x).mp hx, y, (hsame y).mp hy,
        fun z hz' => hz z ((hsame z).mpr hz'), hyx, hb⟩
    · rintro ⟨x, hx, y, hy, hz, hyx, hb⟩
      exact ⟨x, (hsame x).mpr hx, y, (hsame y).mpr hy,
        fun z hz' => hz z ((hsame z).mp hz'), hyx, hb⟩
  have hempty : reportedQcs votes = [] ↔ reportedQcs votes' = [] := by
    constructor
    · intro h
      cases h' : reportedQcs votes' with
      | nil => rfl
      | cons r rs =>
        have : r ∈ reportedQcs votes := (hsame r).mpr (by rw [h']; exact List.mem_cons_self)
        rw [h] at this; cases this
    · intro h
      cases h' : reportedQcs votes with
      | nil => rfl
      | cons r rs =>
        have : r ∈ reportedQcs votes' := (hsame r).mp (by rw [h']; exact List.mem_cons_self)
        rw [h] at this; cases this
  cases hA : highestTimeoutQcFixed votes with
  | error eA =>
    rcases hconf.mp (highestTimeoutQcFixed_error_iff.mp ⟨eA, hA⟩) |>
      highestTimeoutQcFixed_error_iff.mpr with ⟨eB, hB⟩
    rw [hB, highestTimeoutQcFixed_error_msg hA, highestTimeoutQcFixed_error_msg hB]
  | ok resA =>
    have hnB : ¬ TopRankConflict votes' := fun hc =>
      by
        rcases highestTimeoutQcFixed_error_iff.mpr (hconf.mpr hc) with ⟨e, he⟩
        rw [he] at hA; cases hA
    rcases highestTimeoutQcFixed_ok_of_single_block hnB with ⟨resB, hB⟩
    rw [hB]
    cases resA with
    | none =>
      have := hempty.mp (highestTimeoutQcFixed_none_iff.mp hA)
      rw [highestTimeoutQcFixed_none_iff.mpr this] at hB
      exact hB
    | some r =>
      have hsA := highestTimeoutQcFixed_some_spec hA
      cases resB with
      | none =>
        have hnil := hempty.mpr (highestTimeoutQcFixed_none_iff.mp hB)
        rw [hnil] at hsA
        exact absurd hsA.1 List.not_mem_nil
      | some r' =>
        have hsB := highestTimeoutQcFixed_some_spec hB
        have hr'A : r' ∈ reportedQcs votes := (hsame r').mpr hsB.1
        have hrB : r ∈ reportedQcs votes' := (hsame r).mp hsA.1
        have heq : qcRankEq r' r := qcRankEq_of_le_of_le (hsA.2.1 r' hr'A) (hsB.2.1 r hrB)
        have h1 := hsA.2.2 r' hr'A heq
        have h2 := hsB.2.2 r hrB (qcRankEq_symm heq)
        have hcert : r.certId = r'.certId := Nat.le_antisymm h1.1 h2.1
        rw [qcRef_eq_of_rank_cert_block (qcRankEq_symm heq) hcert h1.2.symm]

/-- **Vote order does not matter.** -/
theorem highestTimeoutQcFixed_perm {votes votes' : List TimeoutVote} (hp : votes.Perm votes') :
    highestTimeoutQcFixed votes = highestTimeoutQcFixed votes' := by
  apply highestTimeoutQcFixed_eq_of_same_reported
  intro r
  rw [mem_reportedQcs, mem_reportedQcs]
  constructor
  · rintro ⟨v, hv, hq⟩; exact ⟨v, hp.mem_iff.mp hv, hq⟩
  · rintro ⟨v, hv, hq⟩; exact ⟨v, hp.mem_iff.mpr hv, hq⟩

/-! ## The released rule (`highestTimeoutQc`) and the extension theorem -/

/-- What a successful released loop returns: a reported QC of top rank that every other reported
    QC of that rank equals. -/
theorem strictGo_ok_spec : ∀ {h res : Option QcRef} {rs : List QcRef},
    strictGo h rs = .ok res →
    (res = none → h = none ∧ rs = []) ∧
    ∀ m, res = some m →
      (m ∈ rs ∨ h = some m) ∧
      (∀ x ∈ rs, qcRankLe x m ∧ (qcRankEq x m → x = m)) ∧
      (∀ c, h = some c → qcRankLe c m ∧ (qcRankEq c m → c = m))
  | h, res, [], hg => by
    simp only [strictGo, Except.ok.injEq] at hg
    subst hg
    refine ⟨fun hn => ⟨hn, rfl⟩, ?_⟩
    intro m hm
    refine ⟨Or.inr hm, by simp, ?_⟩
    intro c hc
    rw [hm] at hc
    injection hc with hc
    subst hc
    exact ⟨qcRankLe_refl _, fun _ => rfl⟩
  | h, res, r :: rs, hg => by
    unfold strictGo at hg
    split at hg
    · cases hg
    · rename_i next hs
      have ih := strictGo_ok_spec hg
      unfold strictStep at hs
      cases h with
      | none =>
        injection hs with hs
        subst hs
        refine ⟨fun hres => absurd (ih.1 hres).1 (by simp), ?_⟩
        intro m hm
        rcases ih.2 m hm with ⟨hfirst, hrest, hprev⟩
        refine ⟨?_, ?_, fun c hc => by cases hc⟩
        · rcases hfirst with hmem | hsome
          · exact Or.inl (List.mem_cons_of_mem _ hmem)
          · injection hsome with hsome
            subst hsome
            exact Or.inl (List.mem_cons_self)
        · intro x hx
          rcases List.mem_cons.mp hx with rfl | hx
          · exact hprev x rfl
          · exact hrest x hx
      | some c =>
        simp only at hs
        split at hs
        · rename_i hlt
          injection hs with hs
          subst hs
          refine ⟨fun hres => absurd (ih.1 hres).1 (by simp), ?_⟩
          intro m hm
          rcases ih.2 m hm with ⟨hfirst, hrest, hprev⟩
          have hrm := hprev r rfl
          refine ⟨?_, ?_, ?_⟩
          · rcases hfirst with hmem | hsome
            · exact Or.inl (List.mem_cons_of_mem _ hmem)
            · injection hsome with hsome
              subst hsome
              exact Or.inl (List.mem_cons_self)
          · intro x hx
            rcases List.mem_cons.mp hx with rfl | hx
            · exact hrm
            · exact hrest x hx
          · intro c' hc'
            injection hc' with hc'
            subst hc'
            exact ⟨qcRankLe_of_lt_of_le hlt hrm.1,
              fun heq => absurd heq (not_qcRankEq_of_lt_of_le hlt hrm.1)⟩
        · rename_i hnlt
          split at hs
          · cases hs
          · rename_i hnconf
            injection hs with hs
            subst hs
            refine ⟨fun hres => absurd (ih.1 hres).1 (by simp), ?_⟩
            intro m hm
            rcases ih.2 m hm with ⟨hfirst, hrest, hprev⟩
            have hcm := hprev c rfl
            have hrc : qcRankLe r c := qcRankLe_of_not_lt hnlt
            refine ⟨?_, ?_, ?_⟩
            · rcases hfirst with hmem | hsome
              · exact Or.inl (List.mem_cons_of_mem _ hmem)
              · exact Or.inr hsome
            · intro x hx
              rcases List.mem_cons.mp hx with rfl | hx
              · refine ⟨qcRankLe_trans hrc hcm.1, ?_⟩
                intro hxm
                have hxc : qcRankEq x c := qcRankEq_of_le_of_le_of_eq hrc hcm.1 hxm
                have hxeq : x = c := by
                  apply Classical.byContradiction
                  intro hne
                  exact hnconf ⟨qcRankEq_symm hxc, hne⟩
                subst hxeq
                exact hcm.2 hxm
              · exact hrest x hx
            · intro c' hc'
              injection hc' with hc'
              subst hc'
              exact hcm

/-- **The merged rule extends the released rule.** Whenever the released rule accepts a vote set,
    the merged rule accepts it with the same result. (It also accepts vote sets the released rule
    refuses: `bug1_every_quorum_deadlocks_highestTimeoutQc` with `bug1_fixed_succeeds_every_quorum`.) -/
theorem highestTimeoutQcFixed_extends_strict {votes : List TimeoutVote} {res : Option QcRef}
    (h : highestTimeoutQc votes = .ok res) : highestTimeoutQcFixed votes = .ok res := by
  rw [highestTimeoutQc_def] at h
  have hs := strictGo_ok_spec h
  cases res with
  | none =>
    exact highestTimeoutQcFixed_none_iff.mpr ((hs.1 rfl).2)
  | some m =>
    rcases hs.2 m rfl with ⟨hmem, hall, _⟩
    have hmem : m ∈ reportedQcs votes := by
      rcases hmem with hmem | hnone
      · exact hmem
      · cases hnone
    have hno : ¬ TopRankConflict votes := by
      rintro ⟨x, hx, y, hy, hxtop, hyx, hblk⟩
      have hxm : qcRankEq x m := qcRankEq_of_le_of_le (hall x hx).1 (hxtop m hmem)
      have hx_eq : x = m := (hall x hx).2 hxm
      have hy_eq : y = m := (hall y hy).2 (qcRankEq_trans hyx hxm)
      exact hblk (by rw [hx_eq, hy_eq])
    rcases highestTimeoutQcFixed_ok_of_single_block hno with ⟨res', hres'⟩
    rw [hres']
    cases res' with
    | none =>
      rw [highestTimeoutQcFixed_none_iff.mp hres'] at hmem
      cases hmem
    | some m' =>
      have hspec := highestTimeoutQcFixed_some_spec hres'
      have hm'm : qcRankEq m' m := qcRankEq_of_le_of_le (hall m' hspec.1).1 (hspec.2.1 m hmem)
      rw [(hall m' hspec.1).2 hm'm]

/-! ## Timeout-QC activation (mempool-and-ordering-v1.md §§4.5, 6–7)

Rust certification and verification both use `ConsensusV2TimeoutQcRule::at_height`
at the certificate height. The effective merge height is an input here. Governance
resolution, vote authentication and delivery are outside this selection step. -/

def highestTimeoutQcAtHeight (activation : Option Height) (height : Height)
    (votes : List TimeoutVote) : Except String (Option QcRef) :=
  if activation.any (fun start => decide (start ≤ height)) then
    highestTimeoutQcFixed votes
  else highestTimeoutQc votes

/-- Every successful Strict election survives any activation schedule, including
    the exact certificate ID and the case of no reported QC. -/
theorem highestTimeoutQcAtHeight_extends_strict {votes : List TimeoutVote} {res : Option QcRef}
    (activation : Option Height) (height : Height) (h : highestTimeoutQc votes = .ok res) :
    highestTimeoutQcAtHeight activation height votes = .ok res := by
  unfold highestTimeoutQcAtHeight
  split
  · exact highestTimeoutQcFixed_extends_strict h
  · exact h

/-- A Strict refusal is repaired exactly from the scheduled height onward and
    only if the top rank has no conflicting blocks. This includes the subset-QC
    stall in `BugHunt.lean` and lower-rank ties seen before the maximum. -/
theorem highestTimeoutQcAtHeight_repairs_iff {votes : List TimeoutVote} {e : String}
    (activation : Option Height) (height : Height) (refused : highestTimeoutQc votes = .error e) :
    (∃ res, highestTimeoutQcAtHeight activation height votes = .ok res) ↔
      (∃ start, activation = some start ∧ start ≤ height) ∧ ¬ TopRankConflict votes := by
  cases activation with
  | none => simp [highestTimeoutQcAtHeight, refused]
  | some start =>
    by_cases active : start ≤ height
    · simp [highestTimeoutQcAtHeight, active]
      constructor
      · rintro ⟨res, ok⟩ conflict
        obtain ⟨_, err⟩ := highestTimeoutQcFixed_error_iff.mpr conflict
        rw [ok] at err
        contradiction
      · exact highestTimeoutQcFixed_ok_of_single_block
    · simp [highestTimeoutQcAtHeight, active, refused]

/-! ## Timeout certificates -/

/-- A timeout certificate that verifies carries exactly the merged rule's result. -/
theorem verifyTimeoutCertificate_highQc {c : Committee} {graph : QcGraph}
    {tc : TimeoutCertificate} (h : verifyTimeoutCertificate c graph tc = .ok ()) :
    highestTimeoutQcFixed tc.votes = .ok tc.highQc := by
  unfold verifyTimeoutCertificate at h
  split at h
  · cases h
  split at h
  · cases h
  split at h
  · cases h
  split at h
  · cases h
  rename_i expected hexp
  split at h
  · cases h
  rename_i hne
  have heq : tc.highQc = expected := by
    simpa [bne_iff_ne] using hne
  rw [hexp, heq]

/-- **The certificate's high QC dominates every QC its votes report.** -/
theorem tc_high_qc_dominates_reported {c : Committee} {graph : QcGraph}
    {tc : TimeoutCertificate} {hq : QcRef}
    (h : verifyTimeoutCertificate c graph tc = .ok ()) (hhq : tc.highQc = some hq) :
    ∀ vt ∈ tc.votes, ∀ r, vt.highQc = some r → qcRankLe r hq := by
  have hfix := verifyTimeoutCertificate_highQc h
  rw [hhq] at hfix
  have hspec := highestTimeoutQcFixed_some_spec hfix
  intro vt hvt r hr
  exact hspec.2.1 r (mem_reportedQcs.mpr ⟨vt, hvt, hr⟩)

/-- A verified certificate carries no high QC exactly when none of its votes reports one. -/
theorem tc_high_qc_none_iff {c : Committee} {graph : QcGraph} {tc : TimeoutCertificate}
    (h : verifyTimeoutCertificate c graph tc = .ok ()) :
    tc.highQc = none ↔ ∀ vt ∈ tc.votes, vt.highQc = none := by
  have hfix := verifyTimeoutCertificate_highQc h
  constructor
  · intro hn vt hvt
    rw [hn] at hfix
    have hempty := highestTimeoutQcFixed_none_iff.mp hfix
    cases hq : vt.highQc with
    | none => rfl
    | some r =>
      have : r ∈ reportedQcs tc.votes := mem_reportedQcs.mpr ⟨vt, hvt, hq⟩
      rw [hempty] at this
      cases this
  · intro hall
    have hempty : reportedQcs tc.votes = [] := by
      cases h' : reportedQcs tc.votes with
      | nil => rfl
      | cons r rs =>
        have hr : r ∈ reportedQcs tc.votes := by rw [h']; exact List.mem_cons_self
        rcases mem_reportedQcs.mp hr with ⟨vt, hvt, hq⟩
        rw [hall vt hvt] at hq
        cases hq
    rw [highestTimeoutQcFixed_none_iff.mpr hempty] at hfix
    injection hfix with hfix
    exact hfix.symm

end ConsensusV2
