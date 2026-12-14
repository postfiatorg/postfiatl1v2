import PFSH02.Params
import PFSH02.DualBinding

/-!
## PFSH03 baseline in docs/specs/pq-private-payments-v4-pfsh04.md
§2.4 and “Round 34 sampling and masked Reed–Solomon distance” use D = 565
(strict), n = 2^21 and two fixed-challenge equations on 163 active rows.
`masked_rs_distance` gives distance 2,096,588. Above 1,048,858 agreements
`unique_pair` gives uniqueness. Above √(2Dn), `fixed_challenge_list` bounds
the list by 86 without identifying witnesses across challenges.

`round34_count` counts functions because only the Merkle openings are
deduplicated. The prefix and 52 draws are decoded in Conformance.lean.
`round34_grind_bound` assumes a pre-draw good set with |A|² ≤ 2Dn and
budgets 2^27 honest attempts. It proves neither correlated agreement nor
the proposed 82-query variant (§2.5) or full verifier refinement (§6.3).
-/
namespace PFSH02.Proximity
open Params Polynomial

/-- The RS distance bound for the masked degree *strictly below* 565. -/
theorem masked_rs_distance {E : Type*} [Field E] [DecidableEq E]
    (p q : E[X]) (hp : p.natDegree < D) (hq : q.natDegree < D) (hne : p ≠ q)
    (domain : Finset E) (size : domain.card = n) :
    2096588 ≤ domain.card - (domain.filter fun x => p.eval x = q.eval x).card := by
  have h : (domain.filter fun x => p.eval x = q.eval x).card < D := by
    by_contra! hc
    apply hne
    apply DualBinding.eq_of_agree_on_finset (.inl hp) (.inl hq) _ hc
    exact fun x hx => (Finset.mem_filter.mp hx).2
  rw [size]
  unfold D at h
  unfold n
  omega

/-- One winning PoW prefix. All draws land in a fixed agreement set.
    Unused bits cancel in the ratio of the two cardinalities. -/
theorem round34_count (good : Finset (Fin n)) :
    Fintype.card (Fin t_open → ↥good) = good.card ^ 52 ∧
    Fintype.card (Fin (2 ^ k_pow) × (Fin t_open → Fin n)) = 2 ^ 20 * n ^ 52 := by
  simp [Fintype.card_fun, t_open, k_pow]

/-- Cross-multiplied sampling error under the Peel agreement hypothesis.
    The 27-bit honest grind budget is a union bound, not an adversary cap. -/
theorem round34_grind_bound (good : Finset (Fin n))
    (agreement : good.card ^ 2 ≤ 2 * D * n) :
    2 ^ 275 * (2 ^ 27 * Fintype.card (Fin t_open → ↥good)) <
      Fintype.card (Fin (2 ^ k_pow) × (Fin t_open → Fin n)) := by
  rw [(round34_count good).1, (round34_count good).2]
  have h := Nat.pow_le_pow_left agreement 26
  rw [← pow_mul] at h
  apply lt_of_le_of_lt (Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _ h))
  unfold D n
  norm_num

/-- Actual pair of column equations from verify_with_checkpoints. The
    163 entries are already embedded in E. The two mask rows are separate. -/
def passes {E : Type*} [Field E] (lp lo : E) (weights : Fin 163 → E)
    (rows : Fin 163 → E) (bProx bPcs vp vo : E) : Prop :=
  vp = bProx + lp * bPcs + ∑ i, lp ^ (i.val + 2) * rows i ∧
  vo = bPcs + ∑ i, (lo * weights i) * rows i

/-- At most one degree-bounded pair can pass on more than (n+564)/2
    columns of a fixed matrix at fixed challenges. This uses no Peel assumption. -/
theorem unique_pair {E : Type*} [Field E] [DecidableEq E]
    (domain : Finset E) (size : domain.card = n)
    (lp lo : E) (weights : Fin 163 → E)
    (rows : E → Fin 163 → E) (bp bc : E → E)
    (p q r s : E[X])
    (hp : p.natDegree < D) (hq : q.natDegree < D)
    (hr : r.natDegree < D) (hs : s.natDegree < D)
    (A B : Finset E) (ha : A ⊆ domain) (hb : B ⊆ domain)
    (ca : 1048858 < A.card) (cb : 1048858 < B.card)
    (a : ∀ x ∈ A, passes lp lo weights (rows x) (bp x) (bc x) (p.eval x) (q.eval x))
    (b : ∀ x ∈ B, passes lp lo weights (rows x) (bp x) (bc x) (r.eval x) (s.eval x)) :
    p = r ∧ q = s := by
  have u := Finset.card_le_card (Finset.union_subset ha hb)
  have v := Finset.card_union_add_card_inter A B
  have enough : D ≤ (A ∩ B).card := by
    unfold D
    unfold n at size
    omega
  constructor
  · apply DualBinding.eq_of_agree_on_finset (.inl hp) (.inl hr) _ enough
    intro x hx
    exact (a x (Finset.mem_inter.mp hx).1).1.trans (b x (Finset.mem_inter.mp hx).2).1.symm
  · apply DualBinding.eq_of_agree_on_finset (.inl hq) (.inl hs) _ enough
    intro x hx
    exact (a x (Finset.mem_inter.mp hx).1).2.trans (b x (Finset.mem_inter.mp hx).2).2.symm

/-- The weaker unique-decoding threshold gives only 71 full bits for
    the joint event in a single ideal draw. -/
theorem unique_radius_sampling (good : Finset (Fin n)) (small : good.card ≤ 1048858) :
    2 ^ 71 * Fintype.card (Fin t_open → ↥good) <
      Fintype.card (Fin (2 ^ k_pow) × (Fin t_open → Fin n)) := by
  rw [(round34_count good).1, (round34_count good).2]
  apply lt_of_le_of_lt (Nat.mul_le_mul_left _ (Nat.pow_le_pow_left small 52))
  unfold n
  norm_num

/-- Direct list bound for the actual two equations at fixed challenges.
    No 87 distinct pairs of the stated degrees can each pass on more
    than sqrt(2Dn) columns. No distribution on the matrix is assumed. -/
theorem fixed_challenge_list {E : Type*} [Field E] [DecidableEq E]
    (domain : Finset E) (size : domain.card = n)
    (lp lo : E) (weights : Fin 163 → E)
    (rows : E → Fin 163 → E) (bp bc : E → E)
    (p q : Fin 87 → E[X]) (distinct : Function.Injective fun i => (p i, q i))
    (hp : ∀ i, (p i).natDegree < D) (hq : ∀ i, (q i).natDegree < D)
    (A : Fin 87 → Finset E) (sub : ∀ i, A i ⊆ domain)
    (ok : ∀ i, ∀ x ∈ A i, passes lp lo weights (rows x) (bp x) (bc x)
      ((p i).eval x) ((q i).eval x)) :
    ∃ i, (A i).card ^ 2 ≤ 2 * D * n := by
  by_contra! large
  have lower (i : Fin 87) : 48681 ≤ (A i).card := by
    by_contra! h
    have v := Nat.pow_le_pow_left (show (A i).card ≤ 48680 by omega) 2
    have w := large i
    unfold D n at w
    omega
  have overlap (i j : Fin 87) (h : i ≠ j) : (A i ∩ A j).card ≤ 564 := by
    by_contra! many
    have enough : D ≤ (A i ∩ A j).card := many
    apply h
    apply distinct
    apply Prod.ext
    · apply DualBinding.eq_of_agree_on_finset (.inl (hp i)) (.inl (hp j)) _ enough
      intro x hx
      exact (ok i x (Finset.mem_inter.mp hx).1).1.trans (ok j x (Finset.mem_inter.mp hx).2).1.symm
    · apply DualBinding.eq_of_agree_on_finset (.inl (hq i)) (.inl (hq j)) _ enough
      intro x hx
      exact (ok i x (Finset.mem_inter.mp hx).1).2.trans (ok j x (Finset.mem_inter.mp hx).2).2.symm
  have cover (s : Finset (Fin 87)) :
      2 * 48681 * s.card + 564 * s.card ≤
        2 * (s.biUnion A).card + 564 * s.card ^ 2 := by
    induction s using Finset.induction_on with
    | empty => simp
    | @insert i s hi ih =>
      have shared : (A i ∩ s.biUnion A).card ≤ s.card * 564 := by
        rw [Finset.inter_biUnion]
        apply le_trans Finset.card_biUnion_le
        calc
          _ ≤ ∑ _j ∈ s, 564 := Finset.sum_le_sum fun j hj =>
            overlap i j (fun e => hi (e ▸ hj))
          _ = _ := by simp
      rw [Finset.card_insert_of_notMem hi, Finset.biUnion_insert]
      have u := Finset.card_union_add_card_inter (A i) (s.biUnion A)
      nlinarith [lower i]
  have h := cover Finset.univ
  have upper : (Finset.univ.biUnion A).card ≤ domain.card := by
    apply Finset.card_le_card
    exact Finset.biUnion_subset.mpr fun i _ => sub i
  rw [Finset.card_univ, Fintype.card_fin] at h
  unfold n at size
  omega

end PFSH02.Proximity
