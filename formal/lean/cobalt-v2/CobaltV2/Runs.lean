import CobaltV2.Support

/-!
Endless runs, for the claims that something happens in the end.

The only assumptions are the two that the paper makes in section 2: a working validator takes
every step that is due and stays allowed, and messages between working validators arrive. There
is no bound on the delay, and the order is free. Steps that are not `due` are free decisions,
such as the yes of an operator: they may be taken or not.

`exists_run` shows that such runs exist, so the claims about them are not empty.
-/

namespace CobaltV2

variable {N M : Type}

structure Run (net : Net N) (rule : Rule N M) (due : M → Prop) where
  at_ : Nat → World N M
  start : at_ 0 = World.start
  next : ∀ n, at_ (n + 1) = at_ n ∨ Step net rule (at_ n) (at_ (n + 1))
  /-- A step that is due and allowed from some time on until it is taken is taken. -/
  acts : ∀ i m n, due m → net.works i →
    (∀ k, n ≤ k → ¬ (at_ k).did i m → rule i ((at_ k).did i) ((at_ k).got i) m) →
    ∃ k, (at_ k).did i m
  /-- Messages between working validators arrive at those who listen. -/
  arrives : ∀ i j m n, net.works i → net.works j → net.Trusts i j → (at_ n).did j m →
    ∃ k, (at_ k).got i j m

variable {net : Net N} {rule : Rule N M} {due : M → Prop}

namespace Run

variable (r : Run net rule due)

theorem reachable (n : Nat) : Reachable net rule (r.at_ n) := by
  induction n with
  | zero => rw [r.start]; exact .start
  | succ n ih =>
    rcases r.next n with h | h
    · rw [h]; exact ih
    · exact .step ih h

theorem le {a b : Nat} (h : a ≤ b) : (r.at_ a).Le (r.at_ b) := by
  induction h with
  | refl => exact World.Le.refl _
  | step _ ih =>
    rcases r.next _ with h | h
    · rw [h]; exact ih
    · exact ih.trans h.le

/-- Finitely many things that each happen some time have all happened at one time. -/
theorem all_happen {P : Nat → N → Prop} (hmono : ∀ a b x, a ≤ b → P a x → P b x)
    (l : List N) (h : ∀ x ∈ l, ∃ n, P n x) : ∃ n, ∀ x ∈ l, P n x := by
  induction l with
  | nil => exact ⟨0, fun _ hx => nomatch hx⟩
  | cons a l ih =>
    obtain ⟨n, hn⟩ := ih fun x hx => h x (List.mem_cons_of_mem _ hx)
    obtain ⟨m, hm⟩ := h a (List.mem_cons_self ..)
    refine ⟨max n m, fun x hx => ?_⟩
    rcases List.mem_cons.mp hx with rfl | hx
    · exact hmono _ _ _ (Nat.le_max_right ..) hm
    · exact hmono _ _ _ (Nat.le_max_left ..) (hn x hx)

/-- What `k` working members of a subset send, a working listener gets from all `k`. -/
theorem collect {i : N} (hi : net.works i) {S : Sub N} (hS : S ∈ net.view i) {c : Nat}
    {p : M → Prop}
    (h : AtLeast c S.members fun j => net.works j ∧ ∃ m n, p m ∧ (r.at_ n).did j m) :
    ∃ n, AtLeast c S.members fun j => ∃ m, p m ∧ (r.at_ n).got i j m := by
  obtain ⟨l, hn, hm, hk⟩ := h
  obtain ⟨n, hall⟩ := all_happen (P := fun n j => ∃ m, p m ∧ (r.at_ n).got i j m)
    (fun a b x hab ⟨m, hp, hg⟩ => ⟨m, hp, (r.le hab).got _ _ _ hg⟩) l (by
      intro j hj
      obtain ⟨hjS, hjw, m, n, hp, hd⟩ := hm j hj
      obtain ⟨k, hg⟩ := r.arrives i j m n hi hjw ⟨S, hS, hjS⟩ hd
      exact ⟨k, m, hp, hg⟩)
  exact ⟨n, l, hn, fun j hj => ⟨(hm j hj).1, hall j hj⟩, hk⟩

/-- Lemma 1 (COB-3): if one of two fully linked validators has strong support for a message
and the other one works, the other will have weak support for it. -/
theorem strong_gives_weak {i j : N} (hij : net.FullyLinked i j) (hj : net.works j)
    {p : M → Prop} {n : Nat} (hi : Strong (net.view i) ((r.at_ n).got i) p) :
    ∃ k, Weak (net.view j) ((r.at_ k).got j) p := by
  obtain ⟨S, hS, hs⟩ := fully_linked_senders (r.reachable n) hij hi
  obtain ⟨k, hk⟩ := r.collect hj hS (hs.mono fun h _ ⟨hw, m, hp, hd⟩ => ⟨hw, m, n, hp, hd⟩)
  exact ⟨k, S, hS, hk⟩

/-- If every unblocked validator on the list of an unblocked one sends it, that one gets
strong support. -/
theorem gets_strong {i : N} (hi : net.Unblocked i) {p : M → Prop}
    (h : ∀ j, net.Trusts i j → net.Unblocked j → ∃ m n, p m ∧ (r.at_ n).did j m) :
    ∃ k, Strong (net.view i) ((r.at_ k).got i) p := by
  have each : ∀ V : List (Sub N), (∀ S ∈ V, S ∈ net.view i) →
      ∃ k, Strong V ((r.at_ k).got i) p := by
    intro V
    induction V with
    | nil => exact fun _ => ⟨0, fun _ hS => nomatch hS⟩
    | cons S V ih =>
      intro hV
      obtain ⟨a, ha⟩ := ih fun T hT => hV T (List.mem_cons_of_mem _ hT)
      have hS := hV S (List.mem_cons_self ..)
      obtain ⟨b, hb⟩ := r.collect hi.works hS ((hi.enough hS).mono fun j hj hu =>
        ⟨hu.works, h j ⟨S, hS, hj⟩ hu⟩)
      refine ⟨max a b, fun T hT => ?_⟩
      rcases List.mem_cons.mp hT with rfl | hT
      · exact hb.mono fun j _ ⟨m, hp, hg⟩ => ⟨m, hp, (r.le (Nat.le_max_right ..)).got _ _ _ hg⟩
      · exact (ha T hT).mono fun j _ ⟨m, hp, hg⟩ =>
          ⟨m, hp, (r.le (Nat.le_max_left ..)).got _ _ _ hg⟩
  exact each _ fun _ hS => hS

end Run

/-! ### Such runs exist -/

/-- Counts 0; 0 1; 0 1 2; and so on: every number comes again and again. -/
def rounds : Nat → Nat × Nat
  | 0 => (0, 0)
  | n + 1 => if (rounds n).1 < (rounds n).2 then ((rounds n).1 + 1, (rounds n).2)
      else (0, (rounds n).2 + 1)

theorem rounds_climb {n b : Nat} (h : rounds n = (0, b)) :
    ∀ c, c ≤ b → rounds (n + c) = (c, b) := by
  intro c
  induction c with
  | zero => exact fun _ => h
  | succ c ih =>
    intro hc
    have hr := ih (by omega)
    rw [show n + (c + 1) = (n + c) + 1 from rfl, rounds, hr]
    simp [show c < b by omega]

theorem rounds_start : ∀ b, ∃ n, b ≤ n ∧ rounds n = (0, b)
  | 0 => ⟨0, Nat.le_refl _, rfl⟩
  | b + 1 => by
    obtain ⟨n, hn, h⟩ := rounds_start b
    refine ⟨n + b + 1, by omega, ?_⟩
    rw [rounds, rounds_climb h b (Nat.le_refl _)]
    simp

theorem rounds_again (c n : Nat) : ∃ k, n ≤ k ∧ (rounds k).1 = c := by
  obtain ⟨k, hk, h⟩ := rounds_start (max c n)
  exact ⟨k + c, by omega, by rw [rounds_climb h c (Nat.le_max_left ..)]⟩

/-- What the schedule can pick: a step of a validator, or a delivery. -/
inductive Event (N M : Type)
  | act (i : N) (m : M)
  | deliver (i j : N) (m : M)

open Classical in
/-- One step of the schedule: do what is picked if it is possible, otherwise nothing. -/
noncomputable def pick (net : Net N) (rule : Rule N M) (w : World N M) :
    Option (Event N M) → World N M
  | none => w
  | some (.act i m) =>
      if ¬ net.liar i ∧ rule i (w.did i) (w.got i) m then w.act i m else w
  | some (.deliver i j m) => if net.liar j ∨ w.did j m then w.deliver i j m else w

theorem pick_step (net : Net N) (rule : Rule N M) (w : World N M) (e : Option (Event N M)) :
    pick net rule w e = w ∨ Step net rule w (pick net rule w e) := by
  match e with
  | none => exact .inl rfl
  | some (.act i m) =>
    simp only [pick]
    split
    · next h => exact .inr (.act i m h.1 h.2)
    · exact .inl rfl
  | some (.deliver i j m) =>
    simp only [pick]
    split
    · next h => exact .inr (.deliver i j m h)
    · exact .inl rfl

/-- For any net and any protocol with countably many validators and messages there is a run
in which everything due happens and every message arrives. -/
theorem exists_run (net : Net N) (rule : Rule N M) (due : M → Prop)
    (event : Nat → Option (Event N M)) (all : ∀ e, ∃ c, event c = some e) :
    Nonempty (Run net rule due) := by
  let σ : Nat → World N M := fun n =>
    Nat.rec World.start (fun n w => pick net rule w (event (rounds n).1)) n
  have hσ : ∀ n, σ (n + 1) = pick net rule (σ n) (event (rounds n).1) := fun _ => rfl
  have hnext : ∀ n, σ (n + 1) = σ n ∨ Step net rule (σ n) (σ (n + 1)) := by
    intro n
    rw [hσ]
    exact pick_step ..
  have hle : ∀ a c, (σ a).Le (σ (a + c)) := by
    intro a c
    induction c with
    | zero => exact World.Le.refl _
    | succ c ih =>
      rcases hnext (a + c) with h | h
      · rw [show a + (c + 1) = a + c + 1 from rfl, h]; exact ih
      · exact ih.trans h.le
  refine ⟨⟨σ, rfl, hnext, ?_, ?_⟩⟩
  · intro i m n _ hi hall
    obtain ⟨c, hc⟩ := all (.act i m)
    obtain ⟨k, hk, hr⟩ := rounds_again c n
    apply Classical.byContradiction
    intro hno
    have hno' : ∀ k, ¬ (σ k).did i m := fun k h => hno ⟨k, h⟩
    apply hno' (k + 1)
    rw [hσ, hr, hc]
    simp only [pick]
    rw [if_pos ⟨net.honest_of_works i hi, hall k hk (hno' k)⟩]
    exact .inr ⟨rfl, rfl⟩
  · intro i j m n _ _ _ hd
    obtain ⟨c, hc⟩ := all (.deliver i j m)
    obtain ⟨k, hk, hr⟩ := rounds_again c n
    refine ⟨k + 1, ?_⟩
    have hd' : (σ k).did j m := by
      have := (hle n (k - n)).did _ _ hd
      rwa [show n + (k - n) = k by omega] at this
    rw [hσ, hr, hc]
    simp only [pick]
    rw [if_pos (.inr hd')]
    exact .inr ⟨rfl, rfl, rfl⟩

end CobaltV2
