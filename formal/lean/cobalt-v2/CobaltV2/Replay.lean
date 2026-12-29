import CobaltV2.Blocks

/-!
COB-19, step 5, and COB-17: what somebody gets who applies the blocks from the start.

A validator, a rule switch or a setting is a *thing* with a value. An amendment gives a new
value to one thing. Applying a block changes the state step by step, in the order of the slots,
and keeps waiting what is not due yet: rule switches, and settings behind them. This is a function of the blocks alone,
so everybody gets the same at every height (`went_along`, `replay_prefix`).

`replay_right` says that it is also the right state, the one that COB-15 demands: each thing has
the value of the amendment with the highest slot among those in force for it. So it does not
matter how somebody computes it.
-/

namespace CobaltV2.Replay

open Slots Blocks

variable {A Θ Val : Type}

/-- What an amendment changes, to what, and when it takes effect (COB-11, COB-15). Amendments to
the same thing are of the same kind. -/
structure Changes (A Θ Val : Type) where
  thing : A → Θ
  value : A → Val
  kind : A → Kind
  same_kind : ∀ a b, thing a = thing b → kind a = kind b

/-- A rule switch that is not due at the time `X`. -/
def Late (ch : Changes A Θ Val) (W D X : Nat) (e : Entry A) : Prop :=
  ch.kind e.2.1 = .later ∧ ¬ e.2.2 + W + D ≤ X

/-- The entry has to wait, if `L` are the entries that count: it is a rule switch that is not due, or
a setting with such a switch in a lower slot. -/
def Held (ch : Changes A Θ Val) (W D : Nat) (L : Entry A → Prop) (X : Nat) (e : Entry A) : Prop :=
  Late ch W D X e ∨ (ch.kind e.2.1 = .setting ∧ ∃ f, L f ∧ f.1 < e.1 ∧ Late ch W D X f)

/-- The entry has taken effect at the time `X`, once it is listed. Coin keys do not take effect
through blocks (COB-9 (b)). -/
def Due (ch : Changes A Θ Val) (W D : Nat) (L : Entry A → Prop) (X : Nat) (e : Entry A) : Prop :=
  ch.kind e.2.1 ≠ .key ∧ ¬ Held ch W D L X e

/-- What somebody keeps who applies the blocks: the state, and what is listed and has to
wait. -/
structure Node (A Θ Val : Type) where
  state : Θ → Val
  waiting : List (Entry A)

open Classical in
noncomputable def set (ch : Changes A Θ Val) (σ : Θ → Val) (e : Entry A) : Θ → Val :=
  fun θ => if ch.thing e.2.1 = θ then ch.value e.2.1 else σ θ

open Classical in
/-- Applying one block. -/
noncomputable def step (ch : Changes A Θ Val) (W D : Nat) (n : Node A Θ Val) (B : Block A) :
    Node A Θ Val where
  state := ((n.waiting ++ B.list).filter fun e =>
    decide (Due ch W D (· ∈ n.waiting ++ B.list) B.X e)).foldl (set ch) n.state
  waiting := (n.waiting ++ B.list).filter fun e =>
    decide (Held ch W D (· ∈ n.waiting ++ B.list) B.X e)

/-- Applying a chain from the start. The newest block stands first. -/
noncomputable def replay (ch : Changes A Θ Val) (W D : Nat) (start : Θ → Val) :
    List (Block A) → Node A Θ Val
  | [] => ⟨start, []⟩
  | B :: C => step ch W D (replay ch W D start C) B

variable {ch : Changes A Θ Val} {W D : Nat} {start : Θ → Val}

/-- Who has gone along since the start, block by block, has the same as somebody who replays the
blocks later, at every height. -/
theorem went_along (blocks : Nat → Block A) (node : Nat → Node A Θ Val)
    (h0 : node 0 = ⟨start, []⟩) (hs : ∀ n, node (n + 1) = step ch W D (node n) (blocks n))
    (n : Nat) :
    node n = replay ch W D start (((List.range n).map blocks).reverse) := by
  induction n with
  | zero => exact h0
  | succ n ih => rw [hs, ih, List.range_succ, List.map_append, List.reverse_append]; rfl

/-- What a replay gives at an earlier height does not depend on later blocks. -/
theorem replay_prefix (later C : List (Block A)) :
    replay ch W D start (later ++ C) =
      later.foldr (fun B n => step ch W D n B) (replay ch W D start C) := by
  induction later with
  | nil => rfl
  | cons B L ih => simp only [List.cons_append, List.foldr_cons, replay, ih]

/-! ### It is the state that COB-15 demands -/

theorem fold_other {θ : Θ} : ∀ (l : List (Entry A)) (σ : Θ → Val),
    (∀ e ∈ l, ch.thing e.2.1 ≠ θ) → l.foldl (set ch) σ θ = σ θ
  | [], _, _ => rfl
  | a :: l, σ, h => by
    rw [List.foldl_cons, fold_other l _ fun e he => h e (List.mem_cons_of_mem _ he)]
    exact if_neg (h a (List.mem_cons_self ..))

theorem fold_last {θ : Θ} : ∀ (l : List (Entry A)) (σ : Θ → Val),
    (l.Pairwise fun e f => e.1 < f.1) → ∀ e ∈ l, ch.thing e.2.1 = θ →
    (∀ f ∈ l, ch.thing f.2.1 = θ → f.1 ≤ e.1) → l.foldl (set ch) σ θ = ch.value e.2.1
  | [], _, _, _, he, _, _ => nomatch he
  | a :: l, σ, hp, e, he, ht, hmax => by
    rw [List.pairwise_cons] at hp
    rw [List.foldl_cons]
    rcases List.mem_cons.mp he with rfl | he
    · rw [fold_other l _ fun f hf hft => by
        have h1 := hp.1 f hf
        have h2 := hmax f (List.mem_cons_of_mem _ hf) hft
        omega]
      exact if_pos ht
    · exact fold_last l _ hp.2 e he ht fun f hf => hmax f (List.mem_cons_of_mem _ hf)

/-- What a chain needs for this. For chains with a healthy voter behind each block it is proved:
see `voted_ordered`. -/
inductive Ordered : List (Block A) → Prop
  | nil : Ordered []
  | cons {B : Block A} {C : List (Block A)} : Ordered C →
      (∀ B' ∈ C, B'.X ≤ B.X) → (B.list.Pairwise fun e f => e.1 < f.1) →
      (∀ e, Listed C e → ∀ f ∈ B.list, e.1 < f.1) →
      (∀ e f, Listed (B :: C) e → Listed (B :: C) f → e.1 < f.1 → e.2.2 ≤ f.2.2) →
      Ordered (B :: C)

/-- The time of the newest block. -/
def now : List (Block A) → Nat
  | [] => 0
  | B :: _ => B.X

/-- In force for somebody who has applied the chain. -/
def Effective (ch : Changes A Θ Val) (W D : Nat) (C : List (Block A)) (e : Entry A) : Prop :=
  Listed C e ∧ Due ch W D (Listed C) (now C) e

theorem listed_cons {B : Block A} {C : List (Block A)} {e : Entry A} :
    Listed (B :: C) e ↔ e ∈ B.list ∨ Listed C e := by
  constructor
  · rintro ⟨B', hB, he⟩
    rcases List.mem_cons.mp hB with rfl | hB
    · exact .inl he
    · exact .inr ⟨B', hB, he⟩
  · rintro (he | ⟨B', hB, he⟩)
    · exact ⟨B, List.mem_cons_self .., he⟩
    · exact ⟨B', List.mem_cons_of_mem _ hB, he⟩

/-- In an ordered chain a slot has one entry. -/
theorem one_entry {C : List (Block A)} (hC : Ordered C) {e f : Entry A} (he : Listed C e)
    (hf : Listed C f) (h : e.1 = f.1) : e = f := by
  induction hC with
  | nil => obtain ⟨_, h, _⟩ := he; cases h
  | @cons B C _ _ hB hnew _ ih =>
    rcases listed_cons.mp he with he | he
    · rcases listed_cons.mp hf with hf | hf
      · apply Classical.byContradiction
        intro hne
        have : ∀ l : List (Entry A), (l.Pairwise fun e f => e.1 < f.1) → e ∈ l → f ∈ l → False := by
          intro l
          induction l with
          | nil => exact fun _ h => nomatch h
          | cons a l ihl =>
            intro hp h1 h2
            rw [List.pairwise_cons] at hp
            rcases List.mem_cons.mp h1 with h3 | h3
            · rcases List.mem_cons.mp h2 with h4 | h4
              · exact hne (h3.trans h4.symm)
              · have := hp.1 f h4
                rw [← h3] at this
                omega
            · rcases List.mem_cons.mp h2 with h4 | h4
              · have := hp.1 e h3
                rw [← h4] at this
                omega
              · exact ihl hp.2 h3 h4
        exact this _ hB he hf
      · have := hnew f hf e he; omega
    · rcases listed_cons.mp hf with hf | hf
      · have := hnew e he f hf; omega
      · exact ih he hf

theorem late_before {X X' : Nat} (hX : X ≤ X') {e : Entry A} (h : Late ch W D X' e) :
    Late ch W D X e := ⟨h.1, fun h' => h.2 (by omega)⟩

theorem now_le {B : Block A} {C : List (Block A)} (hX : ∀ B' ∈ C, B'.X ≤ B.X) {e : Entry A}
    (he : Listed C e) : now C ≤ B.X := by
  cases C with
  | nil => obtain ⟨_, h, _⟩ := he; cases h
  | cons B' C => exact hX B' (List.mem_cons_self ..)

/-- With the next block nothing old gets held that was not held before. -/
theorem held_before {B : Block A} {C : List (Block A)} (hX : ∀ B' ∈ C, B'.X ≤ B.X)
    (hnew : ∀ e, Listed C e → ∀ f ∈ B.list, e.1 < f.1) {e : Entry A} (he : Listed C e)
    (h : Held ch W D (Listed (B :: C)) B.X e) : Held ch W D (Listed C) (now C) e := by
  have hle := now_le hX he
  rcases h with h | ⟨hk, f, hf, hlt, hl⟩
  · exact .inl (late_before hle h)
  · rcases listed_cons.mp hf with hf | hf
    · have := hnew e he f hf; omega
    · exact .inr ⟨hk, f, hf, hlt, late_before hle hl⟩

theorem waiting_spec {C : List (Block A)} (hC : Ordered C) :
    (∀ e, e ∈ (replay ch W D start C).waiting ↔ Listed C e ∧ Held ch W D (Listed C) (now C) e) ∧
      (replay ch W D start C).waiting.Pairwise fun e f => e.1 < f.1 := by
  induction hC with
  | nil =>
    refine ⟨fun e => ⟨fun h => (nomatch h), fun ⟨⟨_, h, _⟩, _⟩ => (nomatch h)⟩, .nil⟩
  | @cons B C hC hX hB hnew _ ih =>
    have hsub : ∀ e ∈ (replay ch W D start C).waiting, Listed C e := fun e he => ((ih.1 e).mp he).1
    -- Whoever applies the blocks looks only at what waits. That is enough.
    have hpool : ∀ e, Held ch W D (· ∈ (replay ch W D start C).waiting ++ B.list) B.X e ↔
        Held ch W D (Listed (B :: C)) B.X e := by
      intro e
      constructor
      · rintro (h | ⟨hk, f, hf, rest⟩)
        · exact .inl h
        · refine .inr ⟨hk, f, listed_cons.mpr ?_, rest⟩
          exact (List.mem_append.mp hf).symm.imp_right (hsub f)
      · rintro (h | ⟨hk, f, hf, hlt, hl⟩)
        · exact .inl h
        · refine .inr ⟨hk, f, List.mem_append.mpr ?_, hlt, hl⟩
          exact (listed_cons.mp hf).symm.imp_left fun hf =>
            (ih.1 f).mpr ⟨hf, .inl (late_before (now_le hX hf) hl)⟩
    constructor
    · intro e
      simp only [replay, step, List.mem_filter, decide_eq_true_eq, hpool]
      simp only [List.mem_append, listed_cons, now]
      constructor
      · rintro ⟨he | he, hw⟩
        · exact ⟨.inr (hsub e he), hw⟩
        · exact ⟨.inl he, hw⟩
      · rintro ⟨he | he, hw⟩
        · exact ⟨.inr he, hw⟩
        · exact ⟨.inl ((ih.1 e).mpr ⟨he, held_before hX hnew he hw⟩), hw⟩
    · refine List.Pairwise.filter _ (List.pairwise_append.mpr ⟨ih.2, hB, ?_⟩)
      exact fun e he f hf => hnew e (hsub e he) f hf

/-- What takes effect with a block, seen by somebody who applies it. -/
theorem due_pool {B : Block A} {C : List (Block A)} (hC : Ordered C)
    (hX : ∀ B' ∈ C, B'.X ≤ B.X) (e : Entry A) :
    Due ch W D (· ∈ (replay ch W D start C).waiting ++ B.list) B.X e ↔
      Due ch W D (Listed (B :: C)) B.X e := by
  have hs := waiting_spec (ch := ch) (W := W) (D := D) (start := start) hC
  refine and_congr_right fun _ => not_congr ⟨?_, ?_⟩
  · rintro (h | ⟨hk, f, hf, rest⟩)
    · exact .inl h
    · refine .inr ⟨hk, f, listed_cons.mpr ?_, rest⟩
      exact (List.mem_append.mp hf).symm.imp_right fun h => ((hs.1 f).mp h).1
  · rintro (h | ⟨hk, f, hf, hlt, hl⟩)
    · exact .inl h
    · refine .inr ⟨hk, f, List.mem_append.mpr ?_, hlt, hl⟩
      exact (listed_cons.mp hf).symm.imp_left fun hf =>
        (hs.1 f).mpr ⟨hf, .inl (late_before (now_le hX hf) hl)⟩

/-- The replayed state is the right one: a thing has the value of the amendment with the highest
slot among those in force for it, and its first value if there is none. -/
theorem replay_right {C : List (Block A)} (hC : Ordered C) (θ : Θ) :
    (∀ e, Effective ch W D C e → ch.thing e.2.1 = θ →
      (∀ f, Effective ch W D C f → ch.thing f.2.1 = θ → f.1 ≤ e.1) →
      (replay ch W D start C).state θ = ch.value e.2.1) ∧
    ((∀ e, Effective ch W D C e → ch.thing e.2.1 ≠ θ) →
      (replay ch W D start C).state θ = start θ) := by
  classical
  induction hC with
  | nil =>
    refine ⟨fun e ⟨⟨_, h, _⟩, _⟩ => (nomatch h), fun _ => rfl⟩
  | @cons B C hC hX hB hnew htimes ih =>
    have hwait := waiting_spec (ch := ch) (W := W) (D := D) (start := start) hC
    have hnow : ∀ {e : Entry A}, Listed C e → Due ch W D (Listed C) (now C) e →
        Due ch W D (Listed (B :: C)) B.X e :=
      fun he h => ⟨h.1, fun h' => h.2 (held_before hX hnew he h')⟩
    -- The amendments that take effect with this block.
    let new := ((replay ch W D start C).waiting ++ B.list).filter fun e =>
      decide (Due ch W D (· ∈ (replay ch W D start C).waiting ++ B.list) B.X e)
    have hstate : (replay ch W D start (B :: C)).state θ
        = new.foldl (set ch) (replay ch W D start C).state θ := rfl
    have hmem : ∀ e, e ∈ new ↔
        ((Listed C e ∧ Held ch W D (Listed C) (now C) e) ∨ e ∈ B.list) ∧
          Due ch W D (Listed (B :: C)) B.X e := by
      intro e
      simp only [new, List.mem_filter, decide_eq_true_eq, due_pool hC hX]
      simp only [List.mem_append, hwait.1]
    have hsorted : new.Pairwise fun e f => e.1 < f.1 :=
      List.Pairwise.filter _ (List.pairwise_append.mpr ⟨hwait.2, hB,
        fun e he f hf => hnew e ((hwait.1 e).mp he).1 f hf⟩)
    have heff : ∀ e, Effective ch W D (B :: C) e ↔ e ∈ new ∨ Effective ch W D C e := by
      intro e
      rw [hmem]
      constructor
      · rintro ⟨hl, hd⟩
        rcases listed_cons.mp hl with he | he
        · exact .inl ⟨.inr he, hd⟩
        · by_cases hd' : Held ch W D (Listed C) (now C) e
          · exact .inl ⟨.inl ⟨he, hd'⟩, hd⟩
          · exact .inr ⟨he, hd.1, hd'⟩
      · rintro (⟨he | he, hd⟩ | ⟨he, hd⟩)
        · exact ⟨listed_cons.mpr (.inr he.1), hd⟩
        · exact ⟨listed_cons.mpr (.inl he), hd⟩
        · exact ⟨listed_cons.mpr (.inr he), hnow he hd⟩
    -- What takes effect now has a higher slot than what did before, for the same thing.
    have hhigher : ∀ e ∈ new, ∀ f, Effective ch W D C f → ch.thing f.2.1 = ch.thing e.2.1 →
        f.1 ≤ e.1 := by
      intro e he f hf ht
      rcases ((hmem e).mp he).1 with ⟨hl, hw⟩ | hl
      · apply Classical.byContradiction
        intro hlt
        have hT := htimes e f (listed_cons.mpr (.inr hl)) (listed_cons.mpr (.inr hf.1)) (by omega)
        have hk := ch.same_kind _ _ ht
        apply hf.2.2
        rcases hw with hw | ⟨hs, g, hg, hlt', hl'⟩
        · exact .inl ⟨hk.trans hw.1, fun h => hw.2 (by omega)⟩
        · exact .inr ⟨hk.trans hs, g, hg, by omega, hl'⟩
      · exact Nat.le_of_lt (hnew f hf.1 e hl)
    by_cases hany : ∃ e ∈ new, ch.thing e.2.1 = θ
    · obtain ⟨e0, he0, ht0⟩ := hany
      refine ⟨fun e he ht hmax => ?_, fun hno => (hno e0 ((heff e0).mpr (.inl he0)) ht0).elim⟩
      rcases (heff e).mp he with hen | heo
      · rw [hstate]
        exact fold_last new _ hsorted e hen ht fun f hf => hmax f ((heff f).mpr (.inl hf))
      · -- An older one can only be the last if it stands for the same slot, which is excluded.
        exfalso
        have h1 := hhigher e0 he0 e heo (ht.trans ht0.symm)
        have h2 := hmax e0 ((heff e0).mpr (.inl he0)) ht0
        rcases ((hmem e0).mp he0).1 with ⟨hl, hw⟩ | hl
        · have he : e = e0 := one_entry hC heo.1 hl (by omega)
          exact heo.2.2 (he ▸ hw)
        · have := hnew e heo.1 e0 hl
          omega
    · have hnone : ∀ e ∈ new, ch.thing e.2.1 ≠ θ := fun e he ht => hany ⟨e, he, ht⟩
      rw [hstate, fold_other new _ hnone]
      refine ⟨fun e he ht hmax => ?_, fun hno => ?_⟩
      · rcases (heff e).mp he with h | h
        · exact (hnone e h ht).elim
        · exact ih.1 e h ht fun f hf => hmax f ((heff f).mpr (.inr hf))
      · exact ih.2 fun e he => hno e ((heff e).mpr (.inr he))

/-! ### Chains with healthy voters are ordered -/

variable {N K : Type} {net : Net N} {p : Params N A K} {c : N} {w : World N (Msg N A K)}

/-- A chain with a healthy voter behind every block meets all that `replay_right` needs. -/
theorem voted_ordered (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C : List (Block A)} (hC : Voted net p W D c w C) : Ordered C := by
  have times : ∀ {C : List (Block A)}, Voted net p W D c w C → ∀ e f, Listed C e → Listed C f →
      e.1 < f.1 → e.2.2 ≤ f.2.2 := by
    intro C hC e f he hf hlt
    obtain ⟨i, hri, hi, hd⟩ := listed_ratified hC (k := e.1) (x := e.2) he
    obtain ⟨j, hrj, hj, hd'⟩ := listed_ratified hC (k := f.1) (x := f.2) hf
    exact Nat.le_of_lt (times_rise hc hw hri hrj hi hj hlt hd hd')
  induction hC with
  | start hs =>
    refine .cons .nil (fun _ h => nomatch h) (by rw [hs.empty]; exact .nil)
      (fun _ ⟨_, h, _⟩ => nomatch h) ?_
    rintro e _ ⟨B', hB, he⟩
    rw [List.mem_singleton.mp hB, hs.empty] at he
    cases he
  | cons i v hC hri hi hv hle hvote ih =>
    exact .cons ih (fun B' h => Nat.le_of_lt (hvote.newer B' h)) hvote.order
      (fun e he f hf => slots_rise hc hw hC hri hi hle hvote he hf)
      (times (.cons i v hC hri hi hv hle hvote))

/-- COB-19, step 5, for real chains: in every chain with a healthy voter behind each block, and
at every height, each thing has the value of the last amendment in force for it. -/
theorem replay_right_voted (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C : List (Block A)} (hC : Voted net p W D c w C) {e : Entry A}
    (he : Effective ch W D C e)
    (hlast : ∀ f, Effective ch W D C f → ch.thing f.2.1 = ch.thing e.2.1 → f.1 ≤ e.1) :
    (replay ch W D start C).state (ch.thing e.2.1) = ch.value e.2.1 :=
  (replay_right (voted_ordered hc hw hC) _).1 e he rfl hlast

/-! ### No new validator signs its own admission (COB-17) -/

/-- A block is signed by a committee that comes from the state after some earlier block: the last
handover (FPAY-23, FPAY-27). `signers` are the validators whose signatures count for it, and
`member` says which values stand for a validator that makes blocks. -/
def SignedBy (ch : Changes A Θ Val) (W D : Nat) (start : Θ → Val) (member : Val → Prop)
    (signers : Θ → Prop) (C : List (Block A)) : Prop :=
  ∃ later handover, C = later ++ handover ∧
    ∀ θ, signers θ → member ((replay ch W D start handover).state θ)

theorem Ordered.tail : ∀ (later : List (Block A)) {handover : List (Block A)},
    Ordered (later ++ handover) → Ordered handover
  | [], _, h => h
  | _ :: L, _, h => by
    cases h with
    | cons h _ _ _ _ => exact Ordered.tail L h

/-- If the signature of a validator counts for a block on top of the chain `C`, and it was no
member at the start, then an amendment about this validator is listed and in force already at the
handover that made the committee, which is a block of `C`. So the signature of a new validator
never counts for the block that admits it, or for an earlier one. -/
theorem not_its_own_admission {member : Val → Prop} {signers : Θ → Prop}
    {C : List (Block A)} (hC : Ordered C) (hs : SignedBy ch W D start member signers C) {θ : Θ}
    (hθ : signers θ) (hnew : ¬ member (start θ)) :
    ∃ later handover, C = later ++ handover ∧
      ∃ e, Effective ch W D handover e ∧ ch.thing e.2.1 = θ := by
  obtain ⟨later, handover, hCe, hm⟩ := hs
  refine ⟨later, handover, hCe, ?_⟩
  apply Classical.byContradiction
  intro hno
  apply hnew
  have hstart := (replay_right (ch := ch) (W := W) (D := D) (start := start)
    ((hCe ▸ hC : Ordered (later ++ handover)).tail later) θ).2 fun e he ht => hno ⟨e, he, ht⟩
  have := hm θ hθ
  rwa [hstart] at this

/-- What was in force stays in force with the next block. -/
theorem effective_grows {B : Block A} {C : List (Block A)} (hC : Ordered (B :: C)) {e : Entry A}
    (h : Effective ch W D C e) : Effective ch W D (B :: C) e := by
  cases hC with
  | cons _ hX _ hnew _ =>
    exact ⟨listed_cons.mpr (.inr h.1), h.2.1, fun h' => h.2.2 (held_before hX hnew h.1 h')⟩

theorem effective_grows_all {C : List (Block A)} {e : Entry A} (h : Effective ch W D C e) :
    ∀ later : List (Block A), Ordered (later ++ C) → Effective ch W D (later ++ C) e
  | [], _ => h
  | _ :: L, hO => by
    have hL : Ordered (L ++ C) := by cases hO with | cons h _ _ _ _ => exact h
    exact effective_grows hO (effective_grows_all h L hL)

/-- If the value of a thing differs between two heights, an amendment about it came into force in
between. -/
theorem changed_since {C : List (Block A)} {θ : Θ} : ∀ (later : List (Block A)),
    Ordered (later ++ C) →
    (replay ch W D start (later ++ C)).state θ ≠ (replay ch W D start C).state θ →
    ∃ e, Effective ch W D (later ++ C) e ∧ ch.thing e.2.1 = θ ∧ ¬ Effective ch W D C e
  | [], _, h => (h rfl).elim
  | B :: L, hO, h => by
    classical
    have hL : Ordered (L ++ C) := by cases hO with | cons h _ _ _ _ => exact h
    by_cases hsame : (replay ch W D start (L ++ C)).state θ = (replay ch W D start C).state θ
    · apply Classical.byContradiction
      intro hno
      apply h
      rw [← hsame]
      refine fold_other _ _ fun e he ht => hno ⟨e, ?_⟩
      have hX : ∀ B' ∈ L ++ C, B'.X ≤ B.X := by cases hO with | cons _ h _ _ _ => exact h
      obtain ⟨he, hdue⟩ := List.mem_filter.mp he
      have hdue := (due_pool hL hX e).mp (of_decide_eq_true hdue)
      have he := List.mem_append.mp he
      have hw := (waiting_spec (ch := ch) (W := W) (D := D) (start := start) hL).1 e
      have hold : ¬ Effective ch W D (L ++ C) e := by
        rintro ⟨hl, hd⟩
        rcases he with he1 | he1
        · exact hd.2 (hw.mp he1).2
        · cases hO with
          | cons _ _ _ hnew _ => exact Nat.lt_irrefl _ (hnew e hl e he1)
      refine ⟨⟨listed_cons.mpr ?_, hdue⟩, ht, fun hC => hold (effective_grows_all hC L hL)⟩
      exact he.symm.imp_right fun h1 => (hw.mp h1).1
    · obtain ⟨e, he, ht, hn⟩ := changed_since L hL hsame
      exact ⟨e, effective_grows hO he, ht, hn⟩

/-- The same for a validator that was removed and comes back, or for any that was no member after
some block, the newest of `earlier`: if it is a member in the state of a later handover, whose
committee signs, then an amendment about it has come into force since. So nobody who is no member
signs an own admission or return. -/
theorem not_its_own_return {member : Val → Prop} {earlier since : List (Block A)}
    (hC : Ordered (since ++ earlier)) {θ : Θ}
    (hout : ¬ member ((replay ch W D start earlier).state θ))
    (hin : member ((replay ch W D start (since ++ earlier)).state θ)) :
    ∃ e, Effective ch W D (since ++ earlier) e ∧ ch.thing e.2.1 = θ ∧
      ¬ Effective ch W D earlier e :=
  changed_since since hC fun he => hout (he ▸ hin)

end CobaltV2.Replay
