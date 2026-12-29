import NotStuck.Value
import NotStuck.Xrp

/-!
# Cobalt does not get stuck where the XRP Ledger protocol does

First the general theorems for a strongly connected network of the paper, then the 102
validators of example 9.
-/

namespace NotStuck

open CobaltV2

section General

variable {N V K : Type} {net : Net N}

/-- What COB-9 must give in the questions and for the ranks: linked validators get the same
coins. This is the CRS-Consistency of the paper (4.1). -/
structure SameCoins (net : Net N) (w : World N (Value.Msg V K)) : Prop where
  bits : ∀ r, Binary.CoinAgrees net (w.pull (.stop r))
  ranks : ∀ i j, net.Linked i j → ∀ A s B t r, w.did i (.next A s r) → w.did j (.next B t r) →
    s = t

/-- **COB-8.** In a strongly connected finite network, from every reachable state, there is a
continuation in which every unblocked validator gets a result. Only unblocked validators act in
it, and those that have a result already have stopped. -/
theorem cobalt_binary_not_stuck {c : N} (hc : net.StronglyConnected c) (all : List N)
    (hall : ∀ i, i ∈ all) {w : World N Binary.Msg} (hw : Reachable net (Binary.rule net) w)
    (hcoin : Binary.CoinAgrees net w) :
    ∃ w', Cont net (fun i => net.Reach c i ∧ net.Unblocked i) (Bin.sRule net True) w w' ∧
      ∀ i, net.Reach c i → net.Unblocked i → ∃ v, w'.did i (.output v) := by
  have hC := core_of_stronglyConnected hc
  obtain ⟨w', h1, _, h2⟩ := Bin.not_stuck_any hC all hall hw
    fun i j _ _ _ _ _ _ r hi hj a b => hcoin i j (hC.linked i j hi hj) _ _ _ _ _ _ r a b
  exact ⟨w', h1, fun i hr hi => h2 i ⟨hr, hi⟩⟩

/-- **COB-10.** The same for one of several values, as soon as some healthy validator has a valid
value. Only values that were valid for a healthy validator become valid for others. -/
theorem cobalt_not_stuck [Inhabited K] {rank : K → V → Nat}
    (hinj : ∀ s A B, rank s A = rank s B → A = B) {c : N} (hc : net.StronglyConnected c)
    (all : List N) (hall : ∀ i, i ∈ all) {w : World N (Value.Msg V K)}
    (hw : Reachable net (Value.rule net rank) w) (hcoin : SameCoins net w)
    (hsome : ∃ i A, (net.Reach c i ∧ net.Healthy i) ∧ w.did i (.valid A)) :
    ∃ w', Cont net (fun i => net.Reach c i ∧ net.Unblocked i)
        (Val.vRule net rank fun A => ∃ i, (net.Reach c i ∧ net.Healthy i) ∧ w.did i (.valid A))
        w w' ∧
      ∀ i, net.Reach c i → net.Unblocked i → ∃ A r, w'.did i (.result A r) := by
  have hC := core_of_stronglyConnected hc
  obtain ⟨w', h1, h2⟩ := Val.not_stuck hC all hall hinj hw
    ⟨fun q i j _ _ _ _ _ _ r hi hj a b =>
        hcoin.bits q i j (hC.linked i j hi hj) _ _ _ _ _ _ r a b,
      fun i j _ _ _ _ r hi hj a b => hcoin.ranks i j (hC.linked i j hi hj) _ _ _ _ r a b⟩ hsome
  exact ⟨w', h1, fun i hr hi => h2 i ⟨hr, hi⟩⟩

/-- What a dead coin key does: without a coin nobody healthy ever gets a result. So the coin is
a real condition for the two theorems above. -/
theorem no_coin_no_result {w : World N Binary.Msg} (hw : Reachable net (Binary.rule net) w)
    (hnone : ∀ i v s b r, ¬ w.did i (.next v s b r)) {i : N} (hi : net.Healthy i) (v : Bool) :
    ¬ w.did i (.output v) := by
  intro h
  obtain ⟨j, m, _, hj, rfl, hd⟩ := Net.healthy_closed.weak_sender hw hi
    (Strong.weak (Binary.output_strong hw h))
  obtain ⟨o, r, _, ho⟩ := Binary.finish_origin Net.healthy_closed hw hj hd
  exact hnone o _ _ _ _ ho

end General

/-! ### The 102 validators -/

namespace Example9

variable {V K : Type}

abbrev P := Fin 102

/-- The 100 validators that both lists have in common, with t = 33 and q = 67. -/
def shared : CobaltV2.Sub P := ⟨(List.finRange 102).filter fun j => decide (1 ≤ j.val ∧ j.val ≤ 100), 33, 67⟩

/-- The whole list of a validator in the XRP example, with t = 33 and q = 68. -/
def own (i : P) : CobaltV2.Sub P :=
  ⟨(List.finRange 102).filter fun j => decide (if i.val < 51 then j.val ≤ 100 else 1 ≤ j.val), 33, 68⟩

theorem finRange_nodup : (List.finRange 102).Nodup := by decide +kernel

theorem mem_all (i : P) : i ∈ List.finRange 102 := by
  revert i; decide +kernel

theorem shared_nodup : shared.members.Nodup :=
  CobaltV2.nodup_filter finRange_nodup fun j => decide (1 ≤ j.val ∧ j.val ≤ 100)

theorem own_nodup (i : P) : (own i).members.Nodup :=
  CobaltV2.nodup_filter finRange_nodup fun j =>
    decide (if i.val < 51 then j.val ≤ 100 else 1 ≤ j.val)

theorem shared_length : shared.members.length = 100 := by decide +kernel

theorem own_length (i : P) : (own i).members.length = 101 := by
  unfold own
  by_cases h : i.val < 51
  · simp only [h, if_true]; decide +kernel
  · simp only [h, if_false]; decide +kernel

/-- Everybody listens to the same validators as in the XRP example. Nobody lies, all work. -/
def net : Net P where
  view i := [shared, own i]
  liar _ := False
  works _ := True
  some_subset _ := by simp
  sound i S hS := by
    rcases List.mem_cons.mp hS with rfl | hS
    · have h := shared_length
      have ht : shared.t = 33 := rfl
      have hq : shared.q = 67 := rfl
      exact ⟨shared_nodup, by omega, by omega, by omega, by omega⟩
    · rw [List.mem_singleton.mp hS]
      have h := own_length i
      have ht : (own i).t = 33 := rfl
      have hq : (own i).q = 68 := rfl
      exact ⟨own_nodup i, by omega, by omega, by omega, by omega⟩
  honest_of_works _ _ := id

/-- The trusted lists are those of the XRP example. -/
theorem same_lists (i j : P) : net.Trusts i j ↔ j.val ∈ Xrp.unl i.val := by
  have hj := j.isLt
  constructor
  · rintro ⟨S, hS, hm⟩
    rcases List.mem_cons.mp hS with rfl | hS
    · simp only [shared, List.mem_filter, decide_eq_true_eq] at hm
      exact Xrp.mem_unl hm.2.1 hm.2.2
    · rw [List.mem_singleton.mp hS] at hm
      simp only [own, List.mem_filter, decide_eq_true_eq] at hm
      unfold Xrp.unl
      have := hm.2
      split at this
      · next h => rw [if_pos h]; exact List.mem_range.mpr (by omega)
      · next h => rw [if_neg h]; exact List.mem_range'_1.mpr (by omega)
  · intro h
    refine ⟨own i, by simp [net], ?_⟩
    simp only [own, List.mem_filter, decide_eq_true_eq]
    refine ⟨mem_all j, ?_⟩
    unfold Xrp.unl at h
    split at h
    · next hi => rw [if_pos hi]; have := List.mem_range.mp h; omega
    · next hi => rw [if_neg hi]; have := List.mem_range'_1.mp h; omega

theorem healthy (i : P) : net.Healthy i := by
  intro h
  induction h with
  | liar h => exact h
  | misled S l _ _ _ _ hlt ih =>
    cases l with
    | nil => simp at hlt
    | cons a l => exact ih a List.mem_cons_self

theorem unblocked (i : P) : net.Unblocked i := by
  intro h
  induction h with
  | unhealthy h => exact healthy _ h
  | stopped h => exact h trivial
  | held S l _ _ _ _ hlt ih =>
    cases l with
    | nil => simp at hlt
    | cons a l => exact ih a List.mem_cons_self

theorem fullyLinked (i j : P) : net.FullyLinked i j := by
  refine ⟨shared, by simp [net], by simp [net], ?_, ?_, ?_⟩
  · intro l _ h
    cases l with
    | nil => exact Nat.zero_le _
    | cons a l => exact (h a List.mem_cons_self).2.elim
  · exact ⟨shared.members, shared_nodup, fun x hx => ⟨hx, trivial⟩, by
      rw [shared_length]; simp [shared]⟩
  · rw [shared_length]; simp [shared]

theorem stronglyConnected (c : P) : net.StronglyConnected c :=
  fun i j _ _ _ _ _ => fullyLinked i j

theorem reach (i : P) : net.Reach 1 i := by
  have hi := i.isLt
  by_cases h : i.val ≤ 100
  · refine .direct ((same_lists 1 i).mpr ?_)
    have : (1 : P).val = 1 := rfl
    rw [this]
    simp only [Xrp.unl, show (1 : Nat) < 51 by decide, if_true]
    exact List.mem_range.mpr (by omega)
  · refine .step (j := 60) (.direct ((same_lists 1 60).mpr (by decide +kernel))) id
      ((same_lists 60 i).mpr ?_)
    have : (60 : P).val = 60 := rfl
    rw [this]
    simp only [Xrp.unl, show ¬ (60 : Nat) < 51 by decide, if_false]
    exact List.mem_range'_1.mpr (by omega)

/-- The split of opinion of example 9 can be reached here too: the first 51 validators hold the
value `L` for valid, the others `L'`, and nothing else has happened. -/
theorem split_reached {rank : K → V → Nat} (L L' : V) : ∃ w : World P (Value.Msg V K),
    Reachable net (Value.rule net rank) w ∧
      ∀ i m, w.did i m ↔ m = .valid (if i.val < 51 then L else L') := by
  have key : ∀ l : List P, ∃ w : World P (Value.Msg V K),
      Reachable net (Value.rule net rank) w ∧
        ∀ i m, w.did i m ↔ i ∈ l ∧ m = .valid (if i.val < 51 then L else L') := by
    intro l
    induction l with
    | nil => exact ⟨.start, .start, fun i m => by simp [World.start]⟩
    | cons a l ih =>
      obtain ⟨w, hw, h⟩ := ih
      refine ⟨_, .step hw (.act a (.valid (if a.val < 51 then L else L')) id
        (by simp [Value.rule])),
        fun i m => ?_⟩
      simp only [World.act, h, List.mem_cons]
      constructor
      · rintro (⟨h1, h2⟩ | ⟨rfl, h2⟩)
        · exact ⟨.inr h1, h2⟩
        · exact ⟨.inl rfl, h2⟩
      · rintro ⟨rfl | h1, h2⟩
        · exact .inr ⟨rfl, h2⟩
        · exact .inl ⟨h1, h2⟩
  obtain ⟨w, hw, h⟩ := key (List.finRange 102)
  exact ⟨w, hw, fun i m => by simp [h, mem_all]⟩

/-- Never two different results, whatever happens. -/
theorem one_result {rank : K → V → Nat} {w : World P (Value.Msg V K)}
    (hw : Reachable net (Value.rule net rank) w) {i j : P} {A B : V} {r q : Nat}
    (hi : w.did i (.result A r)) (hj : w.did j (.result B q)) : A = B :=
  Value.consistency hw (fullyLinked i j).linked hi hj

/-- **Cobalt gets out where the XRP Ledger protocol is stuck.** The same 102 validators with the
same lists: from every state that they can reach, once somebody holds a value for valid, they can
go on so that all 102 get a result, and it is the same one. -/
theorem not_stuck [Inhabited K] {rank : K → V → Nat}
    (hinj : ∀ s A B, rank s A = rank s B → A = B) {w : World P (Value.Msg V K)}
    (hw : Reachable net (Value.rule net rank) w) (hcoin : SameCoins net w)
    (hsome : ∃ i A, w.did i (.valid A)) :
    ∃ w', Reachable net (Value.rule net rank) w' ∧ w.Le w' ∧
      ∃ A, (∃ i, w.did i (.valid A)) ∧ ∀ i, ∃ r, w'.did i (.result A r) := by
  obtain ⟨i0, A0, h0⟩ := hsome
  have hC := core_of_stronglyConnected (stronglyConnected 1)
  obtain ⟨w', c, h⟩ := cobalt_not_stuck hinj (stronglyConnected 1) (List.finRange 102)
    mem_all hw hcoin ⟨i0, A0, ⟨reach i0, healthy i0⟩, h0⟩
  have hw' := c.reachable Val.toRule (fun _ _ => id) hw
  obtain ⟨A, r, hA⟩ := h 1 (reach 1) (unblocked 1)
  refine ⟨w', hw', c.le, A, ?_, fun i => ?_⟩
  · -- a value becomes valid only if it was valid for somebody before
    have key : ∀ {v}, Cont net (fun i => net.Reach 1 i ∧ net.Unblocked i) (Val.vRule net rank
        fun A => ∃ i, (net.Reach 1 i ∧ net.Healthy i) ∧ w.did i (.valid A)) w v →
        ∀ i, v.did i (.valid A) → ∃ i, w.did i (.valid A) := by
      intro v hv
      induction hv with
      | refl => exact fun i h => ⟨i, h⟩
      | act a m _ _ hr ih =>
        rintro i (h | ⟨_, rfl⟩)
        · exact ih i h
        · obtain ⟨j, _, hj⟩ := hr.2.2.1 A rfl
          exact ⟨j, hj⟩
      | deliver _ _ _ _ _ _ _ _ ih => exact ih
    exact key c 1 (Value.validity hw' hA)
  · obtain ⟨B, q, hB⟩ := h i (reach i) (unblocked i)
    exact ⟨q, one_result hw' hB hA ▸ hB⟩

/-- In particular from the split itself, in which nobody has drawn a coin yet. -/
theorem split_not_stuck [Inhabited K] {rank : K → V → Nat}
    (hinj : ∀ s A B, rank s A = rank s B → A = B) (L L' : V) :
    ∃ w w' : World P (Value.Msg V K), Reachable net (Value.rule net rank) w ∧
      (∀ i m, w.did i m ↔ m = .valid (if i.val < 51 then L else L')) ∧
      Reachable net (Value.rule net rank) w' ∧ w.Le w' ∧
      ∃ A, (A = L ∨ A = L') ∧ ∀ i, ∃ r, w'.did i (.result A r) := by
  obtain ⟨w, hw, h⟩ := split_reached (K := K) (rank := rank) L L'
  obtain ⟨w', hw', hle, A, ⟨i, hA⟩, hall⟩ := not_stuck hinj hw
    ⟨fun _ i _ _ _ _ _ _ _ _ _ a => (by have := (h i _).mp a; cases this),
      fun i _ _ _ _ _ _ _ a => (by have := (h i _).mp a; cases this)⟩ ⟨0, _, (h 0 _).mpr rfl⟩
  refine ⟨w, w', hw, h, hw', hle, A, ?_, hall⟩
  have := (h i _).mp hA
  injection this with this
  split at this
  · exact .inl this
  · exact .inr this

end Example9

end NotStuck
