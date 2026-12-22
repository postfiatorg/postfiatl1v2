import SpendExtraction.Exact

/-! Many debits. `spending_limit_holds` is the property an account owner relies on. -/

open Aeneas Aeneas.Std Result
namespace postfiat_types
open root_accounts

/-- What an accepted debit does to the meter. -/
theorem accepted (m r : SpendingMeter) (h w : U64) (d : U128)
    (ho : SpendingMeter.after_debit m h w d = ok (.Ok r)) :
    m.window.val ≤ (h.val - 1) / w.val ∧ r.window.val = (h.val - 1) / w.val ∧
    r.used.val = prior m h w + d.val ∧ r.limit = m.limit ∧
    ∀ L, m.limit = some L → d.val = 0 ∨ r.used.val ≤ L.val := by
  have e := after_debit_exact m h w d
  split at e
  · rw [ho] at e; simp at e
  · rename_i hg
    split at e
    · rw [ho] at e; simp at e
    · rename_i hov
      split at e
      · rw [ho] at e; simp at e
      · rename_i n hn
        obtain ⟨r', hr, ha⟩ := e
        rw [ho] at hr
        have : r = r' := by simpa using hr
        subst this
        have hg' : ¬ h.val = 0 ∧ ¬ w.val = 0 ∧ ¬ (h.val - 1) / w.val < m.window.val := by omega
        have hf : ∀ u : Nat, ({ limit := m.limit.map (·.val), window := (h.val - 1) / w.val, used := u } :
            AccountGovV1.SpendingMeter) = abs r → r.window.val = (h.val - 1) / w.val ∧ r.used.val = u ∧ r.limit = m.limit := by
          intro u hu
          simp only [abs, AccountGovV1.SpendingMeter.mk.injEq] at hu
          refine ⟨hu.2.1.symm, hu.2.2.symm, ?_⟩
          have := hu.1
          cases h1 : m.limit <;> cases h2 : r.limit <;> simp_all
          scalar_tac
        rw [← ha] at hn
        simp only [AccountGovV1.SpendingMeter.afterDebit, abs] at hn
        simp only [prior]
        cases hl : m.limit with
        | none =>
          simp [hg'.1, hg'.2.1, hg'.2.2, hl] at hn
          have := hf _ (by simpa [hl, abs] using hn)
          refine ⟨by omega, this.1, this.2.1, by rw [this.2.2, hl], by simp⟩
        | some L =>
          simp only [hl, Option.map_some] at hf hn
          by_cases hs : m.window.val = (h.val - 1) / w.val
          all_goals
            simp only [hs, ite_true, ite_false]
            simp [hg'.1, hg'.2.1, hg'.2.2, hs] at hn
            split at hn
            · simp at hn
            · rename_i hx
              have := hf _ (by simpa [abs] using hn)
              refine ⟨by omega, this.1, by simpa using this.2.1, this.2.2, ?_⟩
              intro L' hL'
              have : L = L' := by simpa using hL'
              subst this
              omega

/-- A list of debits, each at its own block height, that the meter accepts one after the other. -/
def Accepts (w : U64) : SpendingMeter → List (U64 × U128) → Prop
  | _, [] => True
  | m, (h, d) :: rest => ∃ r, SpendingMeter.after_debit m h w d = ok (.Ok r) ∧ Accepts w r rest

/-- The sum of the debits whose height falls in window `k`. -/
def spent (w : U64) (k : Nat) : List (U64 × U128) → Nat
  | [] => 0
  | (h, d) :: rest => (if (h.val - 1) / w.val = k then d.val else 0) + spent w k rest

/-- The induction behind the result. It also counts what the meter had already used in its window, and records that no
    accepted debit falls in an earlier window. -/
theorem spent_inv (w : U64) (L : U64) (k : Nat) (ds : List (U64 × U128)) :
    ∀ m : SpendingMeter, m.limit = some L → Accepts w m ds →
      (k < m.window.val → spent w k ds = 0) ∧
      (spent w k ds = 0 ∨ spent w k ds + (if m.window.val = k then m.used.val else 0) ≤ L.val) := by
  induction ds with
  | nil => intro m _ _; simp [spent]
  | cons x rest ih =>
    obtain ⟨h, d⟩ := x
    intro m hl ha
    obtain ⟨r, hr, ha⟩ := ha
    obtain ⟨h1, h2, h3, h4, h5⟩ := accepted m r h w d hr
    have h5 := h5 L hl
    obtain ⟨i1, i2⟩ := ih r (by rw [h4, hl]) ha
    simp only [spent, prior] at *
    rw [h2] at i1 i2
    generalize (h.val - 1) / w.val = win at *
    split_ifs at * <;> omega

/-- Whatever the heights and amounts, the debits the Rust accepts in one window never total more than the limit. -/
theorem spending_limit_holds (w L : U64) (m : SpendingMeter) (ds : List (U64 × U128)) (k : Nat)
    (hl : m.limit = some L) (ha : Accepts w m ds) : spent w k ds ≤ L.val := by
  have := (spent_inv w L k ds m hl ha).2
  split_ifs at this <;> omega

end postfiat_types
