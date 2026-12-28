import FastPayEpoch.Safety

/-! # 3. Changing the owner's key (FPAY-30) -/
namespace FastPayEpoch

theorem present_append (a : Nat) (m l : List Item) : present a l ≤ present a (m ++ l) := by
  induction m with
  | nil => exact Nat.le_refl _
  | cons x m ih => simp only [List.cons_append, present]; split <;> omega

theorem allowed_present (a : Nat) : ∀ l, allowed a (present a l) l
  | [] => rfl
  | x :: l => by
    have ih := allowed_present a l
    cases x with
    | handover rs => simp [allowed, present]
    | keyChange b => exact .inr rfl
    | _ => simpa [allowed, present] using ih

/-- A key that counts goes on counting while its epoch runs, whatever keys follow it. -/
theorem allowed_same_epoch {a k : Nat} {m l : List Item} (h : allowed a k l)
    (e : ep (m ++ l) = ep l) : allowed a k (m ++ l) := by
  induction m with
  | nil => exact h
  | cons x m ih =>
    have h1 := ep_append m l
    have e' : ep (m ++ l) + bump x = ep l := e
    have ih := ih (by omega)
    cases x with
    | handover rs => simp only [bump] at e'; omega
    | keyChange b => exact .inl ih
    | _ => simpa [allowed] using ih

theorem allowed_ge {a k : Nat} {m l : List Item} (h : allowed a k (m ++ l))
    (e : ep l < ep (m ++ l)) : present a l ≤ k := by
  induction m with
  | nil => simp at e
  | cons x m ih =>
    cases x with
    | handover rs =>
      have : k = present a (m ++ l) := h
      rw [this]; exact present_append a m l
    | keyChange b =>
      have e' : ep l < ep (m ++ l) := by simpa [ep, bump] using e
      rcases h with h | h
      · exact ih h e'
      · have h1 := present_append a m l
        have : k = present a (.keyChange b :: (m ++ l)) := h
        rw [this]; simp only [present]; split <;> omega
    | _ =>
      have e' : ep l < ep (m ++ l) := by simpa [ep, bump] using e
      exact ih (by simpa [allowed] using h) e'

/-- **A key replaced in an earlier epoch authorises nothing any more**, at a vote, in a
certificate or in a block. -/
theorem replaced_key_is_dead {a k : Nat} {l m : List Item} (s : l <:+ m)
    (later : ep l < ep m) (replaced : k < present a l) : ¬ allowed a k m := by
  obtain ⟨x, rfl⟩ := s
  intro h
  have := allowed_ge h later
  omega

/-- **3. A key change makes no second certificate.** Two orders under different keys of the
account that share a coin cannot both be certified in one epoch, even if every validator
sees the change at another moment. -/
theorem key_change_makes_no_second_certificate {P : Params} {w : World} (h : Reach P w)
    {e : Nat} {o o' : Order} {r : Ref} (hr : r ∈ o.ins) (hr' : r ∈ o'.ins)
    (keys : o.key ≠ o'.key) : ¬ (Cert P w e o ∧ Cert P w e o') := by
  rintro ⟨c, c'⟩
  exact keys (congrArg Order.key (no_two_certificates h c c' hr hr'))

/-- A key under which an honest validator votes counts in every block of that epoch. -/
theorem voted_key_counts {P : Params} {w : World} (h : Reach P w) (v : V) {o : Order}
    (k : o.key = present o.payer (w.loc v).vw) (e : (w.loc v).e = ep w.chain) :
    allowed o.payer o.key w.chain := by
  obtain ⟨m, hm⟩ := (inv h).suf v
  rw [← hm, k]
  refine allowed_same_epoch (allowed_present _ _) ?_
  rw [hm]; exact e.symm

end FastPayEpoch
