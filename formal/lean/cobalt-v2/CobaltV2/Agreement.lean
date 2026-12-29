import CobaltV2.Slots

/-!
Agreement over all slots (COB-14, COB-15 and theorem 37 of the paper).

One thing is assumed by name: `ValuesEnd`, that a run of COB-10 ends. The paper proves this with
probability 1 (proposition 29). The conditions under which it does are proved here.
-/

namespace CobaltV2.Slots

variable {N A K : Type}

open Msg

variable {net : Net N} {p : Params N A K}

/-- An honest world is finite at any time: finitely many steps have been taken. -/
theorem did_finite {M : Type} {rule : Rule N M} {w : World N M} (hw : Reachable net rule w) :
    ∃ L : List M, ∀ i m, w.did i m → m ∈ L := by
  induction hw with
  | start => exact ⟨[], fun _ _ h => h.elim⟩
  | step _ hs ih =>
    obtain ⟨L, hL⟩ := ih
    cases hs with
    | act a x _ _ =>
      refine ⟨x :: L, fun i m h => ?_⟩
      rcases h with h | ⟨_, rfl⟩
      · exact List.mem_cons_of_mem _ (hL i m h)
      · exact List.mem_cons_self ..
    | deliver _ _ _ _ => exact ⟨L, hL⟩

/-- Assumed by name (proposition 29): in a strongly connected network, if some value is valid
at every unblocked validator and only finitely many values are, then each of them gets a
result. -/
def ValuesEnd (r : Run net (rule net p) due) (c : N) : Prop :=
  ∀ k, (∃ x, ∀ j, net.Reach c j → net.Unblocked j → ∃ n, (r.at_ n).did j (val k (.valid x))) →
    (∃ L : List (A × Nat), ∀ j, net.Reach c j → net.Unblocked j →
      ∀ n x, (r.at_ n).did j (val k (.valid x)) → x ∈ L) →
    ∀ j, net.Reach c j → net.Unblocked j → ∃ n x q, (r.at_ n).did j (val k (.result x q))

theorem valid_val (r : Run net (rule net p) due) {n : Nat} {j : N} {k : Nat}
    {x : A × Nat} (h : (r.at_ n).did j (val k (.valid x))) :
    Valid net j ((r.at_ n).got j) x.1 k x.2 := by
  obtain ⟨v, _, hle, _, hr⟩ := (r.reachable n).justified h
  exact (hr.2 x rfl).later hle

/-- After some time, no unblocked validator names a slot any more for which all of them have a
valid value. So only finitely many values can become valid for it (lemma 34). -/
theorem valid_finite (r : Run net (rule net p) due) {c : N}
    (all : List N) (hall : ∀ i, i ∈ all) {k : Nat} {x : A × Nat}
    (hx : ∀ j, net.Reach c j → net.Unblocked j → ∃ n, (r.at_ n).did j (val k (.valid x))) :
    ∃ L : List (A × Nat), ∀ j, net.Reach c j → net.Unblocked j →
      ∀ n y, (r.at_ n).did j (val k (.valid y)) → y ∈ L := by
  obtain ⟨n0, h0⟩ := Run.all_happen
    (P := fun n j => net.Reach c j → net.Unblocked j → (r.at_ n).did j (val k (.valid x)))
    (fun a b j hab h h1 h2 => (r.le hab).did _ _ (h h1 h2)) all (by
      intro j _
      by_cases h : net.Reach c j ∧ net.Unblocked j
      · obtain ⟨n, hn⟩ := hx j h.1 h.2
        exact ⟨n, fun _ _ => hn⟩
      · exact ⟨0, fun h1 h2 => (h ⟨h1, h2⟩).elim⟩)
  have still : ∀ d u, net.Reach c u → net.Unblocked u → ∀ P T a, (a, k) ∈ P →
      (r.at_ (n0 + d)).did u (check P T) → (r.at_ n0).did u (check P T) := by
    intro d
    induction d with
    | zero => exact fun _ _ _ _ _ _ _ h => h
    | succ d ih =>
      intro u hru hu P T a hP h
      apply ih u hru hu P T a hP
      have hn := r.next (n0 + d)
      rw [show n0 + (d + 1) = n0 + d + 1 from rfl] at h
      rcases hn with hn | hn
      · rwa [hn] at h
      · generalize hw' : r.at_ (n0 + d + 1) = w' at hn h
        cases hn with
        | act i m _ ha =>
          rcases h with h | ⟨rfl, rfl⟩
          · exact h
          · have hv := valid_val r ((r.le (Nat.le_add_right n0 d)).did _ _ (h0 u (hall u) hru hu))
            exact (((ha.2.2.2 a k).mp hP).2 _ _ hv).elim
        | deliver i j m _ => exact h
  obtain ⟨L, hL⟩ := did_finite (r.reachable n0)
  refine ⟨L.flatMap fun m => match m with
    | check P T => P.map fun e => (e.1, T)
    | _ => [], fun j hrj hj n y hy => ?_⟩
  obtain ⟨o, v, hco, hv, hle, hn⟩ :=
    valid_origin Net.unblocked_closed (r.reachable n) hj (valid_val r hy)
  obtain ⟨u, m, htu, hu, ⟨P, hP, rfl⟩, hd⟩ :=
    Net.unblocked_closed.weak_sender hv hco.last (Strong.weak hn)
  have hru : net.Reach c u :=
    .step (hco.reach_from Net.unblocked_closed hrj) hco.last.healthy.honest htu
  have hd0 : (r.at_ n0).did u (check P y.2) := by
    have hdn := hle.did _ _ hd
    rcases Nat.le_total n n0 with h | h
    · exact (r.le h).did _ _ hdn
    · refine still (n - n0) u hru hu P y.2 y.1 hP ?_
      rwa [show n0 + (n - n0) = n by omega]
  exact List.mem_flatMap.mpr ⟨_, hL _ _ hd0, List.mem_map.mpr ⟨_, hP, rfl⟩⟩

/-- Agreement: in a strongly connected network, if one healthy validator ratifies an amendment
with a time, every unblocked one ratifies the same for the same slot in the end, provided that
the runs of COB-10 end. -/
theorem agreement (r : Run net (rule net p) due) {c : N}
    (hc : net.StronglyConnected c) (all : List N) (hall : ∀ i, i ∈ all) (hend : ValuesEnd r c)
    {i j : N} (hri : net.Reach c i) (hi : net.Healthy i) (hrj : net.Reach c j)
    (hj : net.Unblocked j) {k n : Nat} {x : A × Nat} (h : (r.at_ n).did i (ratify k x)) :
    ∃ n', (r.at_ n').did j (ratify k x) := by
  induction k using Nat.strongRecOn generalizing x with
  | ind k ih =>
    have hij := hc.linked hri hrj hi hj.healthy
    have hvalid : ∀ u, net.Reach c u → net.Unblocked u →
        ∃ n', (r.at_ n').did u (val k (.valid x)) := fun u hru hu =>
      valid_reaches_all r hc hri hru hi hu (ratified_valid (r.reachable n) h)
    obtain ⟨n1, y, q, h1⟩ :=
      hend k ⟨x, hvalid⟩ (valid_finite r all hall hvalid) j hrj hj
    obtain ⟨⟨q', hq'⟩, hbelow⟩ := ratify_facts (r.reachable n) h
    have hyx : x = y := by
      have hn := r.reachable (max n n1)
      exact Value.consistency (val_run hn k) hij
        ((r.le (Nat.le_max_left ..)).did _ _ hq') ((r.le (Nat.le_max_right ..)).did _ _ h1)
    subst hyx
    obtain ⟨n2, h2⟩ : ∃ n2, ∀ l, l < k → ∃ z, (r.at_ n2).did j (ratify l z) := by
      have : ∀ m, m ≤ k → ∃ n2, ∀ l, l < m → ∃ z, (r.at_ n2).did j (ratify l z) := by
        intro m
        induction m with
        | zero => exact fun _ => ⟨0, fun l hl => by omega⟩
        | succ m ihm =>
          intro hm
          obtain ⟨a, ha⟩ := ihm (by omega)
          obtain ⟨z, hz⟩ := hbelow m (by omega)
          obtain ⟨b, hb⟩ := ih m (by omega) hz
          refine ⟨max a b, fun l hl => ?_⟩
          rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hl) with hl | rfl
          · obtain ⟨z', hz'⟩ := ha l hl
            exact ⟨z', (r.le (Nat.le_max_left ..)).did _ _ hz'⟩
          · exact ⟨z, (r.le (Nat.le_max_right ..)).did _ _ hb⟩
      exact this k (Nat.le_refl _)
    refine r.acts j _ (max n (max n1 n2)) trivial hj.works fun m hm hnot =>
      ⟨⟨q, (r.le (by omega : n1 ≤ m)).did _ _ h1⟩, fun z hz => ?_, fun l hl => ?_⟩
    · exact hnot (ratify_same (r.reachable m) hij
        ((r.le (by omega : n ≤ m)).did _ _ h) hz ▸ hz)
    · obtain ⟨z, hz⟩ := h2 l hl
      exact ⟨z, (r.le (by omega : n2 ≤ m)).did _ _ hz⟩

end CobaltV2.Slots
