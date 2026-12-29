import CobaltV2.Machine

/-!
Strong and weak support (COB-3) and the two facts that carry everything
(lemmas 1 and 2 of the paper).
-/

namespace CobaltV2

variable {N M : Type}

/-- From at least `q` members of every subset, a message of the kind `p`. -/
def Strong (V : List (Sub N)) (g : N → M → Prop) (p : M → Prop) : Prop :=
  ∀ S ∈ V, AtLeast S.q S.members fun j => ∃ m, p m ∧ g j m

/-- From at least `t + 1` members of some subset, a message of the kind `p`. -/
def Weak (V : List (Sub N)) (g : N → M → Prop) (p : M → Prop) : Prop :=
  ∃ S ∈ V, AtLeast (S.t + 1) S.members fun j => ∃ m, p m ∧ g j m

theorem Strong.mono {V : List (Sub N)} {g g' : N → M → Prop} {p p' : M → Prop}
    (h : Strong V g p) (hg : ∀ j m, g j m → g' j m) (hp : ∀ m, p m → p' m) :
    Strong V g' p' := fun S hS =>
  (h S hS).mono fun j _ ⟨m, hm, hj⟩ => ⟨m, hp m hm, hg j m hj⟩

theorem Weak.mono {V : List (Sub N)} {g g' : N → M → Prop} {p p' : M → Prop}
    (h : Weak V g p) (hg : ∀ j m, g j m → g' j m) (hp : ∀ m, p m → p' m) : Weak V g' p' := by
  obtain ⟨S, hS, hl⟩ := h
  exact ⟨S, hS, hl.mono fun j _ ⟨m, hm, hj⟩ => ⟨m, hp m hm, hg j m hj⟩⟩

/-- COB-2: two groups of `q` members of a sound subset share an honest one, as long as at
most `t` members lie. -/
theorem quorums_share_honest {S : Sub N} (hs : S.Sound) {liar : N → Prop}
    (hl : AtMost S.t S.members liar) {P Q : N → Prop}
    (hP : AtLeast S.q S.members P) (hQ : AtLeast S.q S.members Q) :
    ∃ x ∈ S.members, ¬ liar x ∧ P x ∧ Q x := by
  have h := (hP.overlap hQ).split hl
  obtain ⟨x, hx, ⟨hp, hq⟩, hn⟩ := h.exists (by have := hs.overlap; omega)
  exact ⟨x, hx, hn, hp, hq⟩

theorem Strong.later {V : List (Sub N)} {v w : World N M} {i : N} {p : M → Prop}
    (h : Strong V (v.got i) p) (hle : v.Le w) : Strong V (w.got i) p :=
  h.mono (hle.got i) fun _ hm => hm

variable {net : Net N} {rule : Rule N M} {w w' : World N M}

/-- Lemma 2, in its general form: if two linked validators have strong support, one for a
message of the kind `p` and the other for one of the kind `p'`, perhaps at different times,
then one honest validator sent both. -/
theorem Net.Linked.common (hw : Reachable net rule w) (hw' : Reachable net rule w')
    {i j : N} (hij : net.Linked i j) {p p' : M → Prop}
    (hi : Strong (net.view i) (w.got i) p) (hj : Strong (net.view j) (w'.got j) p') :
    ∃ h m m', ¬ net.liar h ∧ p m ∧ p' m' ∧ w.did h m ∧ w'.did h m' := by
  obtain ⟨S, hSi, hSj, hl⟩ := hij
  obtain ⟨h, _, hn, ⟨m, hm, hgm⟩, m', hm', hgm'⟩ :=
    quorums_share_honest (net.sound i S hSi) hl (hi S hSi) (hj S hSj)
  exact ⟨h, m, m', hn, hm, hm', (hw.authentic hgm).resolve_left hn,
    (hw'.authentic hgm').resolve_left hn⟩

/-- Lemma 2 (COB-3): linked validators never have strong support for contradicting messages,
that is, for messages of which no honest validator sends both. -/
theorem linked_no_contradiction (hw : Reachable net rule w)
    {i j : N} (hij : net.Linked i j) {m m' : M}
    (hcontra : ∀ h, ¬ net.liar h → ¬ (w.did h m ∧ w.did h m'))
    (hi : Strong (net.view i) (w.got i) (· = m)) :
    ¬ Strong (net.view j) (w.got j) (· = m') := by
  intro hj
  obtain ⟨h, a, b, hn, rfl, rfl, ha, hb⟩ := hij.common hw hw hi hj
  exact hcontra h hn ⟨ha, hb⟩

/-- Lemma 1, the part that holds at once: if one of two fully linked validators has strong
support for a message, more than `t` working members of a subset they share have sent it. -/
theorem fully_linked_senders (hw : Reachable net rule w) {i j : N}
    (hij : net.FullyLinked i j) {p : M → Prop}
    (hi : Strong (net.view i) (w.got i) p) :
    ∃ S ∈ net.view j, AtLeast (S.t + 1) S.members fun h =>
      net.works h ∧ ∃ m, p m ∧ w.did h m := by
  obtain ⟨S, hSi, hSj, _, hworks, _⟩ := hij
  have hs := net.sound i S hSi
  refine ⟨S, hSj, (((hi S hSi).overlap hworks).weaken ?_).mono ?_⟩
  · have := hs.overlap
    omega
  · rintro h _ ⟨⟨m, hm, hg⟩, hh⟩
    exact ⟨hh, m, hm, (hw.authentic hg).resolve_left (net.honest_of_works h hh)⟩

/-- A member of a closed group is not misled: behind weak support stands a sender out of the
group that it trusts. -/
theorem Net.Closed.weak_sender {G : N → Prop} (hG : net.Closed G) (hw : Reachable net rule w)
    {i : N} (hi : G i) {p : M → Prop} (h : Weak (net.view i) (w.got i) p) :
    ∃ j m, net.Trusts i j ∧ G j ∧ p m ∧ w.did j m := by
  obtain ⟨S, hS, hl⟩ := h
  obtain ⟨j, hj, ⟨m, hm, hg⟩, hh⟩ := (hl.split (hG.few i hi S hS)).exists (by omega)
  have hjG := Classical.not_not.mp hh
  exact ⟨j, m, ⟨S, hS, hj⟩, hjG, hm, (hw.authentic hg).resolve_left (hG.honest j hjG)⟩

/-- Who sent it first. If a message is sent only for a reason `Base` or on weak support for
the same message, then behind every member of a closed group that sent it stands, along a
chain of trust inside the group, one that had the reason. -/
theorem Net.Closed.origin {G : N → Prop} (hG : net.Closed G) {m : M}
    {Base : N → (M → Prop) → (N → M → Prop) → Prop}
    (hrule : ∀ i d g, rule i d g m → Base i d g ∨ Weak (net.view i) g (· = m))
    (hw : Reachable net rule w) {i : N} (hi : G i) (hd : w.did i m) :
    ∃ o v, net.Chain G i o ∧ Reachable net rule v ∧ v.Le w ∧ rule o (v.did o) (v.got o) m ∧
      Base o (v.did o) (v.got o) := by
  induction hw generalizing i with
  | start => exact hd.elim
  | @step v w' hr hs ih =>
    have hvw := hs.le
    have old : ∀ {j}, G j → v.did j m → ∃ o u, net.Chain G j o ∧ Reachable net rule u ∧
        u.Le w' ∧ rule o (u.did o) (u.got o) m ∧ Base o (u.did o) (u.got o) := by
      intro j hj hdj
      obtain ⟨o, u, hc, hu, hle, rest⟩ := ih hj hdj
      exact ⟨o, u, hc, hu, hle.trans hvw, rest⟩
    cases hs with
    | act a x _ ha =>
      rcases hd with hd | ⟨rfl, rfl⟩
      · exact old hi hd
      · rcases hrule _ _ _ ha with hb | hweak
        · exact ⟨i, v, .here hi, hr, hvw, ha, hb⟩
        · obtain ⟨j, x, ht, hj, rfl, hdj⟩ := hG.weak_sender hr hi hweak
          obtain ⟨o, u, hc, rest⟩ := old hj hdj
          exact ⟨o, u, .link hi ht hc, rest⟩
    | deliver a b x _ => exact old hi hd

/-- Strong support is also weak support, if the view is not empty. -/
theorem Strong.weak {i : N} {g : N → M → Prop} {p : M → Prop}
    (h : Strong (net.view i) g p) : Weak (net.view i) g p := by
  obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset i)
  exact ⟨S, hS, (h S hS).weaken (by have := (net.sound i S hS).alive; omega)⟩

end CobaltV2
