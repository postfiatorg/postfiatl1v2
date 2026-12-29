import CobaltV2.Coin

/-!
COB-9 (b) and (d), and the draft on adding a coin key: the list of coin keys.

Proved: linked validators have the same keys for a slot; a key that was removed never comes back;
the last key stays; behind every key stand enough holders that said so for the very slot that adds
it (`Slots.ratified_has_holders`, over changes of views `Changing.support_has_holders`); and keys
take at most one slot for each dealer from other changes. Nothing but the list goes over from one
slot to the next.

Not proved, because it does not hold: that a new key gets on the list in the end. Other amendments
can win slot after slot, and a liar can disturb the vouching for its own key.
-/

namespace CobaltV2.Keys

open Slots Slots.Msg

variable {N A K : Type} {net : Net N} {p : Params N A K} {w : World N (Msg N A K)}

/-! ### The list, slot by slot -/

theorem book_congr {h h' : Nat → A × Nat} {k : Nat} (he : ∀ l, l < k → h l = h' l) :
    book p h k = book p h' k := by
  induction k with
  | zero => rfl
  | succ k ih =>
    simp only [book]
    rw [ih fun l hl => he l (Nat.lt_succ_of_lt hl), he k (Nat.lt_succ_self k)]

/-- COB-9 (b): two linked validators have the same keys for a slot. -/
theorem book_same (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j) {k : Nat}
    {B B' : Book N} (hB : BookAt p (w.did i) k B) (hB' : BookAt p (w.did j) k B') : B = B' := by
  obtain ⟨h, hh, rfl⟩ := hB
  obtain ⟨h', hh', rfl⟩ := hB'
  exact book_congr fun l hl => ratify_same hw hij (hh l hl) (hh' l hl)

theorem BookAt.later {v : World N (Msg N A K)} (hle : v.Le w) {i : N} {k : Nat} {B : Book N}
    (h : BookAt p (v.did i) k B) : BookAt p (w.did i) k B := by
  obtain ⟨hist, hh, rfl⟩ := h
  exact ⟨hist, fun l hl => hle.did _ _ (hh l hl), rfl⟩

/-- What the list allows: to add a free key (draft), and to remove any but the last (COB-9). -/
def Legal (B : Book N) (c : Change N) : Prop :=
  (∀ e x, c = .add e x → B.Free e x) ∧
    ∀ e x, c = .remove e x → (e, x) ∈ B.list ∧ 2 ≤ B.list.length

/-- What a healthy, weakly connected validator ratifies is allowed by its own list. -/
theorem ratified_legal {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {k : Nat} {y : A × Nat} (h : w.did i (ratify k y))
    {B : Book N} (hB : BookAt p (w.did i) k B) : Legal B (p.change y.1) := by
  obtain ⟨f, b, hch, hb, rfl, hd⟩ :=
    valid_supporter Net.healthy_closed hw hi (ratified_valid hw h)
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified hd
  obtain ⟨_, _, _, _, ⟨B', hB', hadd, hrem⟩, _⟩ := hr.2 rfl
  have he := book_same hw (hc.linked hi hch) hB (BookAt.later hle hB')
  subst he
  rw [hb] at hadd hrem
  exact ⟨fun e x hx => (hadd e x hx).1, hrem⟩

theorem mem_step {B : Book N} {c : Change N} {q : N × Nat} (h : q ∈ (B.step c).list) :
    q ∈ B.list ∨ c = .add q.1 q.2 := by
  cases c with
  | add e x =>
    rcases List.mem_cons.mp h with rfl | h
    · exact .inr rfl
    · exact .inl h
  | remove e x => exact .inl (List.mem_filter.mp h).1
  | other => exact .inl h

theorem all_step {B : Book N} {c : Change N} {q : N × Nat} (h : q ∈ B.all) :
    q ∈ (B.step c).all := by
  cases c with
  | add e x => exact List.mem_cons_of_mem _ h
  | remove e x => exact h
  | other => exact h

theorem all_mono {hist : Nat → A × Nat} {q : N × Nat} {k m : Nat} (hkm : k ≤ m)
    (h : q ∈ (book p hist k).all) : q ∈ (book p hist m).all := by
  induction hkm with
  | refl => exact h
  | step _ ih => exact all_step ih

theorem list_all {hist : Nat → A × Nat} {q : N × Nat} :
    ∀ k, q ∈ (book p hist k).list → q ∈ (book p hist k).all
  | 0, h => h
  | k + 1, h => by
    rcases mem_step h with h | h
    · exact all_step (list_all k h)
    · simp only [book] at h ⊢
      rw [h]
      exact List.mem_cons_self ..

/-- A list that follows COB-9 never takes a key back. -/
theorem gone_stays_gone {hist : Nat → A × Nat} {x l m : Nat}
    (hlegal : ∀ k, m ≤ k → Legal (book p hist k) (p.change (hist k).1)) (hlm : l ≤ m)
    (hon : ∃ e, (e, x) ∈ (book p hist l).list) (hoff : ∀ e, (e, x) ∉ (book p hist m).list) :
    ∀ k, m ≤ k → ∀ e, (e, x) ∉ (book p hist k).list := by
  intro k hk
  induction hk with
  | refl => exact hoff
  | @step k hk ih =>
    intro e he
    rcases mem_step he with he | he
    · exact ih e he
    · obtain ⟨e', h'⟩ := hon
      exact ((hlegal k hk).1 e x he).2 e' (all_mono (Nat.le_trans hlm hk) (list_all l h'))

/-- COB-9 (d): a key that was on the list for slot `l` and is not on it for slot `m` is on
it for no later slot, whatever old ALLOWs arrive, and for no dealer. -/
theorem removed_key_never_returns {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {l m k x : Nat} {Bl Bm Bk : Book N} (hlm : l ≤ m)
    (hmk : m ≤ k) (hBl : BookAt p (w.did i) l Bl) (hBm : BookAt p (w.did i) m Bm)
    (hBk : BookAt p (w.did i) k Bk) (hon : ∃ e, (e, x) ∈ Bl.list) (hoff : ∀ e, (e, x) ∉ Bm.list) :
    ∀ e, (e, x) ∉ Bk.list := by
  obtain ⟨hist, hh, rfl⟩ := hBk
  have hl : BookAt p (w.did i) l (book p hist l) := ⟨hist, fun a ha => hh a (by omega), rfl⟩
  have hm : BookAt p (w.did i) m (book p hist m) := ⟨hist, fun a ha => hh a (by omega), rfl⟩
  rw [book_same hw hi.linked_self hBl hl] at hon
  rw [book_same hw hi.linked_self hBm hm] at hoff
  -- Only the slots below `k` are ratified, so the claim is shown up to there.
  have key : ∀ j, m ≤ j → j ≤ k → ∀ e, (e, x) ∉ (book p hist j).list := by
    intro j hj
    induction hj with
    | refl => exact fun _ => hoff
    | @step j hj ih =>
      intro hjk e he
      rcases mem_step he with he | he
      · exact ih (by omega) e he
      · have := ratified_legal hi hc hw (hh j hjk) ⟨hist, fun a ha => hh a (by omega), rfl⟩
        obtain ⟨e', h'⟩ := hon
        exact (this.1 e x he).2 e' (all_mono (Nat.le_trans hlm hj) (list_all l h'))
  exact key k hmk (Nat.le_refl _)

/-- COB-9 (d): the list never gets empty. -/
theorem last_key_stays {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) (hstart : p.keys ≠ []) (hnodup : p.keys.Nodup) {k : Nat}
    {B : Book N} (hB : BookAt p (w.did i) k B) : B.list ≠ [] := by
  obtain ⟨hist, hh, rfl⟩ := hB
  suffices h : ∀ k, (∀ l, l < k → w.did i (ratify l (hist l))) →
      (book p hist k).list ≠ [] ∧ (book p hist k).list.Nodup from (h k hh).1
  intro k
  induction k with
  | zero => exact fun _ => ⟨hstart, hnodup⟩
  | succ k ih =>
    intro hh
    obtain ⟨hne, hnd⟩ := ih fun l hl => hh l (by omega)
    have hleg := ratified_legal hi hc hw (hh k (Nat.lt_succ_self k))
      ⟨hist, fun a ha => hh a (by omega), rfl⟩
    simp only [book]
    cases hx : p.change (hist k).1 with
    | other => exact ⟨hne, hnd⟩
    | add e x =>
      exact ⟨List.cons_ne_nil _ _, List.nodup_cons.mpr
        ⟨fun h => (hleg.1 e x hx).1 x (list_all k h), hnd⟩⟩
    | remove e x =>
      refine ⟨?_, nodup_filter hnd _⟩
      obtain ⟨_, h2⟩ := hleg.2 e x hx
      intro hnil
      simp only [Book.step] at hnil
      have hall : ∀ y ∈ (book p hist k).list, y ∈ [(e, x)] := by
        intro y hy
        have := List.filter_eq_nil_iff.mp hnil y hy
        simpa using this
      have := length_le_of_subset hnd hall
      simp at this
      omega

/-! ### One key for each dealer, for ever -/

theorem free_before {hist : Nat → A × Nat} {e : N} {x k m : Nat} (hkm : k ≤ m)
    (h : (book p hist m).Free e x) : (book p hist k).Free e x :=
  ⟨fun y hy => h.1 y (all_mono hkm hy), fun e' hy => h.2 e' (all_mono hkm hy)⟩

/-- A dealer gets a key in one slot at most, and a key gets on the list in one slot at most: two
ratified additions with the same dealer or the same key are of the same slot. -/
theorem one_slot_each {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {k m : Nat} {y z : A × Nat} (hy : w.did i (ratify k y))
    (hz : w.did i (ratify m z)) {e e' : N} {x x' : Nat} (hye : p.change y.1 = .add e x)
    (hze : p.change z.1 = .add e' x') (hsame : e = e' ∨ x = x') : k = m := by
  classical
  have lt : ∀ {k m : Nat} {y z : A × Nat}, w.did i (ratify k y) → w.did i (ratify m z) →
      ∀ {e e' x x'}, p.change y.1 = .add e x → p.change z.1 = .add e' x' → (e = e' ∨ x = x') →
      ¬ k < m := by
    intro k m y z hy hz e e' x x' hye hze hsame hkm
    let hist : Nat → A × Nat := fun l => if h : ∃ u, w.did i (ratify l u) then Classical.choose h else y
    have hh : ∀ l, l < m → w.did i (ratify l (hist l)) := by
      intro l hl
      have h := (ratify_facts hw hz).2 l hl
      simp only [hist, dif_pos h]
      exact Classical.choose_spec h
    have hf := (ratified_legal hi hc hw hz ⟨hist, hh, rfl⟩).1 e' x' hze
    have he : hist k = y := ratify_same hw hi.linked_self (hh k hkm) hy
    have hin : (e, x) ∈ (book p hist (k + 1)).all := by
      simp only [book]
      rw [he, hye]
      exact List.mem_cons_self ..
    have hin := all_mono (p := p) (hist := hist) (Nat.succ_le_of_lt hkm) hin
    rcases hsame with rfl | rfl
    · exact hf.1 _ hin
    · exact hf.2 _ hin
  have h1 := lt hy hz hye hze hsame
  have h2 := lt hz hy hze hye (hsame.imp Eq.symm Eq.symm)
  omega

/-- Keys take at most one slot for each dealer from other changes. If `L` are different slots in
which a validator has ratified the addition of a key, and `D` holds the dealers, then `L` is not
longer than `D`. -/
theorem slots_for_keys {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {D : List N} : ∀ {L : List Nat}, L.Nodup →
    (∀ k ∈ L, ∃ y e x, w.did i (ratify k y) ∧ p.change y.1 = .add e x ∧ e ∈ D) →
    L.length ≤ D.length := by
  classical
  suffices h : ∀ L : List Nat, L.Nodup →
      (∀ k ∈ L, ∃ y e x, w.did i (ratify k y) ∧ p.change y.1 = .add e x ∧ e ∈ D) →
      ∃ E : List N, E.Nodup ∧ E.length = L.length ∧ ∀ e ∈ E, e ∈ D ∧
        ∃ k ∈ L, ∃ y x, w.did i (ratify k y) ∧ p.change y.1 = .add e x by
    intro L hL hall
    obtain ⟨E, h1, h2, h3⟩ := h L hL hall
    exact h2 ▸ length_le_of_subset h1 fun e he => (h3 e he).1
  intro L
  induction L with
  | nil => exact fun _ _ => ⟨[], List.nodup_nil, rfl, fun _ h => nomatch h⟩
  | cons k L ih =>
    intro hL hall
    obtain ⟨hk, hL⟩ := List.nodup_cons.mp hL
    obtain ⟨E, h1, h2, h3⟩ := ih hL fun l hl => hall l (List.mem_cons_of_mem _ hl)
    obtain ⟨y, e, x, hy, hx, he⟩ := hall k (List.mem_cons_self ..)
    refine ⟨e :: E, List.nodup_cons.mpr ⟨?_, h1⟩, by simp [h2], ?_⟩
    · intro hin
      obtain ⟨_, l, hl, z, x', hz, hx'⟩ := h3 e hin
      exact hk (one_slot_each hi hc hw hy hz hx hx' (.inl rfl) ▸ hl)
    · intro e' he'
      rcases List.mem_cons.mp he' with rfl | he'
      · exact ⟨he, k, List.mem_cons_self .., y, x, hy, hx⟩
      · obtain ⟨h4, l, hl, rest⟩ := h3 e' he'
        exact ⟨h4, l, List.mem_cons_of_mem _ hl, rest⟩

/-! ### Holders that leave -/

/-- COB-9, on holders that leave. The key `x` was on the list for some slot `l`, for instance from the
start on. Final blocks list all slots below `J`, and `x` is not on the list after them. Then every
slot `j` whose coin needs `x` is one of those that the blocks list already. So no coin that is still
open needs a holder that has gone. -/
theorem leaving_is_safe {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {l j J x : Nat} {Bl Bj BJ : Book N} (hlJ : l ≤ J)
    (hBl : BookAt p (w.did i) l Bl) (hBj : BookAt p (w.did i) j Bj)
    (hBJ : BookAt p (w.did i) J BJ) (hon : ∃ e, (e, x) ∈ Bl.list)
    (hgone : ∀ e, (e, x) ∉ BJ.list) (hneeds : ∃ e, (e, x) ∈ Bj.list) : j < J := by
  apply Classical.byContradiction
  intro h
  obtain ⟨e, he⟩ := hneeds
  exact removed_key_never_returns hi hc hw hlJ (Nat.le_of_not_lt h) hBl hBJ hBj hon hgone e he

/-! ### Nobody is held up -/

/-- COB-9 stands in the way of no change that is not about coin keys, whatever keys were dealt,
vouched for or proposed. So for all other amendments the rules are those of the paper, and a key is
one more proposal among others. -/
theorem open_for_others {i : N} {d : Msg N A K → Prop} {g : N → Msg N A K → Prop} {k : Nat}
    (hbelow : ∀ l, l < k → ∃ y, d (ratify l y)) (y0 : A × Nat) : KeyOk net p i d g k .other := by
  classical
  refine ⟨_, ⟨fun l => if h : ∃ y, d (ratify l y) then Classical.choose h else y0, ?_, rfl⟩,
    fun _ _ h => (by cases h), fun _ _ h => (by cases h)⟩
  intro l hl
  have h := hbelow l hl
  simp only [dif_pos h]
  exact Classical.choose_spec h

/-- Without its operator a validator supports nothing but a key. -/
theorem nothing_else_without_operator (hw : Reachable net (rule net p) w) {j : N}
    {b : Ballot N A} (h : w.did j (bc b (.support ()))) :
    w.did j (yes b.am) ∨ ∃ e x, p.change b.am = .add e x := by
  by_cases hk : p.isKey b.am
  · exact .inr hk
  · exact .inl (supported_with_yes hw h hk)

end CobaltV2.Keys
