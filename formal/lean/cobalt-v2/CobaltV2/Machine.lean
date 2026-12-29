import CobaltV2.Views

/-!
The network, for any protocol.

A world holds what the honest validators have done and what everybody has received.
`did i m` covers messages that `i` sent to everybody who listens to it, and steps that it
only takes for itself, such as "accept".

An honest validator acts by the rule of the protocol, from what it did and received so far.
A message of an honest validator arrives as it was sent, at any time and in any order, or
never. A liar can make anything arrive at anybody: each receiver may get something else, and
several contradicting messages.
-/

namespace CobaltV2

variable {N M : Type}

structure World (N M : Type) where
  did : N → M → Prop
  /-- `got i j m`: `i` has received `m` from `j`. -/
  got : N → N → M → Prop

namespace World

def start : World N M := ⟨fun _ _ => False, fun _ _ _ => False⟩

def act (w : World N M) (i : N) (m : M) : World N M :=
  { w with did := fun j x => w.did j x ∨ (j = i ∧ x = m) }

def deliver (w : World N M) (i j : N) (m : M) : World N M :=
  { w with got := fun a b x => w.got a b x ∨ (a = i ∧ b = j ∧ x = m) }

end World

/-- What an honest validator may do next, from its own past and its own mail. -/
abbrev Rule (N M : Type) := N → (M → Prop) → (N → M → Prop) → M → Prop

inductive Step (net : Net N) (rule : Rule N M) (w : World N M) : World N M → Prop
  | act (i : N) (m : M) : ¬ net.liar i → rule i (w.did i) (w.got i) m →
      Step net rule w (w.act i m)
  | deliver (i j : N) (m : M) : net.liar j ∨ w.did j m → Step net rule w (w.deliver i j m)

inductive Reachable (net : Net N) (rule : Rule N M) : World N M → Prop
  | start : Reachable net rule World.start
  | step {w w' : World N M} : Reachable net rule w → Step net rule w w' → Reachable net rule w'

/-- Everything done or received stays so. -/
structure World.Le (w w' : World N M) : Prop where
  did : ∀ i m, w.did i m → w'.did i m
  got : ∀ i j m, w.got i j m → w'.got i j m

theorem World.Le.refl (w : World N M) : w.Le w := ⟨fun _ _ h => h, fun _ _ _ h => h⟩

theorem World.Le.trans {a b c : World N M} (h : a.Le b) (h' : b.Le c) : a.Le c :=
  ⟨fun i m x => h'.did i m (h.did i m x), fun i j m x => h'.got i j m (h.got i j m x)⟩

variable {net : Net N} {rule : Rule N M}

theorem Step.le {w w' : World N M} (h : Step net rule w w') : w.Le w' := by
  cases h with
  | act i m _ _ => exact ⟨fun _ _ h => .inl h, fun _ _ _ h => h⟩
  | deliver i j m _ => exact ⟨fun _ _ h => h, fun _ _ _ h => .inl h⟩

/-- Signatures: what arrives from an honest validator was sent by it. -/
theorem Reachable.authentic {w : World N M} (h : Reachable net rule w) {i j : N} {m : M}
    (hg : w.got i j m) : net.liar j ∨ w.did j m := by
  induction h with
  | start => exact hg.elim
  | step _ hs ih =>
    cases hs with
    | act a x _ _ =>
      rcases ih hg with h | h
      · exact .inl h
      · exact .inr (.inl h)
    | deliver a b x hsrc =>
      rcases hg with hg | ⟨_, rfl, rfl⟩
      · exact ih hg
      · exact hsrc

/-- Every step of a validator was allowed when it was taken. -/
theorem Reachable.justified {w : World N M} (h : Reachable net rule w) {i : N} {m : M}
    (hd : w.did i m) :
    ∃ v, Reachable net rule v ∧ v.Le w ∧ ¬ net.liar i ∧ rule i (v.did i) (v.got i) m := by
  induction h with
  | start => exact hd.elim
  | @step v w' hr hs ih =>
    have hvw := hs.le
    cases hs with
    | act a x hl hrule =>
      rcases hd with hd | ⟨rfl, rfl⟩
      · obtain ⟨u, hu, hle, rest⟩ := ih hd
        exact ⟨u, hu, hle.trans hvw, rest⟩
      · exact ⟨v, hr, hvw, hl, hrule⟩
    | deliver a b x _ =>
      obtain ⟨u, hu, hle, rest⟩ := ih hd
      exact ⟨u, hu, hle.trans hvw, rest⟩

/-- If the rule allows a step of a kind only while none of this kind was taken, an honest
validator takes at most one of the kind. -/
theorem Reachable.once {K : Type} (kind : M → Option K)
    (hrule : ∀ i d g m m' k, rule i d g m → kind m = some k → d m' → kind m' ≠ some k)
    {w : World N M} (h : Reachable net rule w) {i : N} {m m' : M} {k : K}
    (hd : w.did i m) (hd' : w.did i m') (hk : kind m = some k) (hk' : kind m' = some k) :
    m = m' := by
  induction h with
  | start => exact hd.elim
  | step _ hs ih =>
    cases hs with
    | act a x _ hr =>
      rcases hd with hd | ⟨rfl, rfl⟩
      · rcases hd' with hd' | ⟨rfl, rfl⟩
        · exact ih hd hd'
        · exact absurd hk (hrule _ _ _ _ _ _ hr hk' hd)
      · rcases hd' with hd' | ⟨_, rfl⟩
        · exact absurd hk' (hrule _ _ _ _ _ _ hr hk hd')
        · rfl
    | deliver a b x _ => exact ih hd hd'

/-- Only who lies matters for what can happen, besides the rule. -/
theorem Reachable.same_liars {net' : Net N} (hl : net.liar = net'.liar) {w : World N M}
    (h : Reachable net rule w) : Reachable net' rule w := by
  induction h with
  | start => exact .start
  | step _ hs ih =>
    refine .step ih ?_
    cases hs with
    | act i m hi hr => exact .act i m (hl ▸ hi) hr
    | deliver i j m hsrc => exact .deliver i j m (hl ▸ hsrc)

/-! ### A protocol inside another one -/

/-- What a world shows of an inner protocol, whose messages are sent wrapped by `f`. -/
def World.pull {M' : Type} (w : World N M) (f : M' → M) : World N M' :=
  ⟨fun i m => w.did i (f m), fun i j m => w.got i j (f m)⟩

/-- If the outer rule keeps the inner one, the inner protocol runs as if it were alone. -/
theorem Reachable.pull {M' : Type} {rule' : Rule N M'} (f : M' → M)
    (hf : ∀ a b, f a = f b → a = b)
    (hr : ∀ i d g m, rule i d g (f m) → rule' i (fun x => d (f x)) (fun j x => g j (f x)) m)
    {w : World N M} (h : Reachable net rule w) : Reachable net rule' (w.pull f) := by
  induction h with
  | start => exact .start
  | @step v w' _ hs ih =>
    cases hs with
    | act i m hl ha =>
      by_cases hm : ∃ x, f x = m
      · obtain ⟨x, rfl⟩ := hm
        have he : (v.act i (f x)).pull f = (v.pull f).act i x := by
          simp only [World.pull, World.act, World.mk.injEq, and_true]
          funext j y
          exact propext ⟨fun h => h.imp_right fun ⟨a, b⟩ => ⟨a, hf _ _ b⟩,
            fun h => h.imp_right fun ⟨a, b⟩ => ⟨a, b ▸ rfl⟩⟩
        rw [he]
        exact .step ih (.act i x hl (hr _ _ _ _ ha))
      · have he : (v.act i m).pull f = v.pull f := by
          simp only [World.pull, World.act, World.mk.injEq, and_true]
          funext j y
          exact propext ⟨fun h => h.resolve_right fun ⟨_, b⟩ => hm ⟨y, b⟩, .inl⟩
        rw [he]
        exact ih
    | deliver i j m hsrc =>
      by_cases hm : ∃ x, f x = m
      · obtain ⟨x, rfl⟩ := hm
        have he : (v.deliver i j (f x)).pull f = (v.pull f).deliver i j x := by
          simp only [World.pull, World.deliver, World.mk.injEq, true_and]
          funext a b y
          exact propext ⟨fun h => h.imp_right fun ⟨p, q, c⟩ => ⟨p, q, hf _ _ c⟩,
            fun h => h.imp_right fun ⟨p, q, c⟩ => ⟨p, q, c ▸ rfl⟩⟩
        rw [he]
        exact .step ih (.deliver i j x hsrc)
      · have he : (v.deliver i j m).pull f = v.pull f := by
          simp only [World.pull, World.deliver, World.mk.injEq, true_and]
          funext a b y
          exact propext ⟨fun h => h.resolve_right fun ⟨_, _, c⟩ => hm ⟨y, c⟩, .inl⟩
        rw [he]
        exact ih

end CobaltV2
