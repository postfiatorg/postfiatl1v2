import FastPayV3.StateMachine

namespace FastPayV3

/-! ### BFT Quorum Arithmetic -/

/-- Exact Rust quorum formula (`expected_quorum` in `fastpay_recovery_types.rs:192`)
    satisfies strict honest-quorum intersection `2q > n + f` whenever `n ≥ 3f + 1`. -/
theorem expectedQuorum_bft_bound (n f : Nat) (h : n ≥ 3 * f + 1) :
    2 * expectedQuorum n > n + f := by
  unfold expectedQuorum
  have hn : n ≠ 0 := by omega
  simp [hn]
  omega

/-- Concrete check for `n = 6, f = 1`: `expectedQuorum 6 = 5` and `2 * 5 > 6 + 1`. -/
theorem expectedQuorum_6_eq_5 : expectedQuorum 6 = 5 := by decide

/-- Concrete check for `n = 4, f = 1`: `expectedQuorum 4 = 3` and `2 * 3 > 4 + 1`. -/
theorem expectedQuorum_4_eq_3 : expectedQuorum 4 = 3 := by decide

/-! ### Self-Contained List Cardinality & Pigeonhole Lemmas (Zero Mathlib) -/

private theorem mem_erase_of_ne {α : Type} [DecidableEq α] {a b : α} {l : List α}
    (hb : b ∈ l) (hne : b ≠ a) : b ∈ l.erase a := by
  induction l with
  | nil => cases hb
  | cons x xs ih =>
    simp only [List.erase_cons]
    split
    · next h =>
      have hx : x = a := by simpa using h
      subst hx
      cases hb with
      | head => exact absurd rfl hne
      | tail _ hmem => exact hmem
    · next h =>
      cases hb with
      | head => exact List.Mem.head _
      | tail _ hmem => exact List.Mem.tail _ (ih hmem)

private theorem length_erase_of_mem {α : Type} [DecidableEq α] {a : α} {l : List α}
    (ha : a ∈ l) : (l.erase a).length + 1 = l.length := by
  induction l with
  | nil => cases ha
  | cons x xs ih =>
    simp only [List.erase_cons]
    split
    · simp
    · next h =>
      have hne : a ≠ x := by
        intro heq
        subst heq
        simp at h
      cases ha with
      | head => exact absurd rfl hne
      | tail _ hmem =>
        simp only [List.length_cons]
        have := ih hmem
        omega

/-- If `a` has no duplicates and every element of `a` belongs to `u`, then `a.length ≤ u.length`. -/
theorem nodup_subset_length_le {α : Type} [DecidableEq α] :
    ∀ {a u : List α}, a.Nodup → (∀ x, x ∈ a → x ∈ u) → a.length ≤ u.length
  | [], _, _, _ => Nat.zero_le _
  | x :: xs, u, hnodup, hsub => by
    rw [List.nodup_cons] at hnodup
    rcases hnodup with ⟨hxnot, hxs⟩
    have hxu : x ∈ u := hsub x (List.Mem.head _)
    have hsub' : ∀ y, y ∈ xs → y ∈ u.erase x := by
      intro y hy
      have hne : y ≠ x := fun h => hxnot (h ▸ hy)
      exact mem_erase_of_ne (hsub y (List.Mem.tail _ hy)) hne
    have ih := nodup_subset_length_le hxs hsub'
    have her := length_erase_of_mem hxu
    simp only [List.length_cons]
    omega

private theorem filter_length_add_not {α : Type} (p : α → Bool) :
    ∀ (l : List α), (l.filter p).length + (l.filter (fun x => !p x)).length = l.length
  | [] => rfl
  | x :: xs => by
    have ih := filter_length_add_not p xs
    cases hp : p x <;> simp [List.filter_cons, hp] <;> omega

private theorem nodup_filter {α : Type} (p : α → Bool) :
    ∀ {l : List α}, l.Nodup → (l.filter p).Nodup
  | [], _ => List.nodup_nil
  | x :: xs, h => by
    rw [List.nodup_cons] at h
    rcases h with ⟨hx, hxs⟩
    have ih := nodup_filter p hxs
    cases hp : p x
    · simp [List.filter_cons, hp, ih]
    · simp only [List.filter_cons, hp, ↓reduceIte, List.nodup_cons]
      refine ⟨?_, ih⟩
      intro hmem
      exact hx (List.mem_filter.mp hmem).1

private theorem nodup_append_of_disjoint {α : Type} :
    ∀ {a b : List α}, a.Nodup → b.Nodup → (∀ x, x ∈ a → x ∉ b) → (a ++ b).Nodup
  | [], _, _, hb, _ => hb
  | x :: xs, b, ha, hb, hdisj => by
    rw [List.nodup_cons] at ha
    rcases ha with ⟨hx, hxs⟩
    simp only [List.cons_append, List.nodup_cons]
    refine ⟨?_, nodup_append_of_disjoint hxs hb (fun y hy => hdisj y (List.Mem.tail _ hy))⟩
    intro hmem
    rw [List.mem_append] at hmem
    cases hmem with
    | inl h => exact hx h
    | inr h => exact hdisj x (List.Mem.head _) h

/-- Pigeonhole intersection: two duplicate-free subsets `v1, v2` of `committee` of size `≥ q`,
    where `2 * q > committee.length + f` and `byzantine.length ≤ f`, MUST share an honest
    validator `v ∈ committee` with `v ∈ v1`, `v ∈ v2`, and `v ∉ byzantine`. -/
theorem quorum_intersection_honest
    {committee byzantine v1 v2 : List ValidatorId} {q f : Nat}
    (hv1_nodup : v1.Nodup)
    (hv2_nodup : v2.Nodup)
    (hv1_sub : ∀ v, v ∈ v1 → v ∈ committee)
    (hv2_sub : ∀ v, v ∈ v2 → v ∈ committee)
    (hv1_len : v1.length ≥ q)
    (hv2_len : v2.length ≥ q)
    (hbyz_len : byzantine.length ≤ f)
    (hquorum : 2 * q > committee.length + f) :
    ∃ v, v ∈ committee ∧ v ∈ v1 ∧ v ∈ v2 ∧ v ∉ byzantine := by
  let inV2 : ValidatorId → Bool := fun x => v2.contains x
  let inter := v1.filter inV2
  let onlyV1 := v1.filter (fun x => !inV2 x)
  have hsplit := filter_length_add_not inV2 v1
  have honly_nodup : onlyV1.Nodup := nodup_filter (fun x => !inV2 x) hv1_nodup
  have hdisj : ∀ x, x ∈ onlyV1 → x ∉ v2 := by
    intro x hx hxv2
    have hx' := (List.mem_filter.mp hx).2
    have hcont : v2.contains x = true := List.contains_iff_mem.mpr hxv2
    simp [inV2, hcont] at hx'
    exact hx' hxv2
  have hunion_nodup : (onlyV1 ++ v2).Nodup :=
    nodup_append_of_disjoint honly_nodup hv2_nodup hdisj
  have hunion_sub : ∀ x, x ∈ onlyV1 ++ v2 → x ∈ committee := by
    intro x hx
    rw [List.mem_append] at hx
    cases hx with
    | inl h => exact hv1_sub x (List.mem_filter.mp h).1
    | inr h => exact hv2_sub x h
  have hunion_le : (onlyV1 ++ v2).length ≤ committee.length :=
    nodup_subset_length_le hunion_nodup hunion_sub
  rw [List.length_append] at hunion_le
  have hinter_gt : inter.length > byzantine.length := by
    change inter.length + onlyV1.length = v1.length at hsplit
    omega
  have hinter_nodup : inter.Nodup := nodup_filter inV2 hv1_nodup
  -- If every element of `inter` were in `byzantine`, `inter.length ≤ byzantine.length`, contradiction.
  by_cases hall : ∀ v, v ∈ inter → v ∈ byzantine
  · have hle := nodup_subset_length_le hinter_nodup hall
    omega
  · have hex : ∃ v, v ∈ inter ∧ v ∉ byzantine := by
      have hnotall : ¬ (inter.all (fun v => byzantine.contains v) = true) := by
        intro hallb
        apply hall
        intro v hv
        have := List.all_eq_true.mp hallb v hv
        exact List.contains_iff_mem.mp this
      have hnotall' : inter.all (fun v => byzantine.contains v) = false := by
        cases h : inter.all (fun v => byzantine.contains v)
        · rfl
        · exact absurd h hnotall
      rw [List.all_eq_false] at hnotall'
      rcases hnotall' with ⟨v, hv, hvb⟩
      refine ⟨v, hv, ?_⟩
      intro hmem
      have : byzantine.contains v = true := List.contains_iff_mem.mpr hmem
      simp [this] at hvb
      exact hvb hmem
    rcases hex with ⟨v, hv_inter, hv_honest⟩
    have hv_parts := List.mem_filter.mp hv_inter
    have hv1 : v ∈ v1 := hv_parts.1
    have hv2 : v ∈ v2 := List.contains_iff_mem.mp hv_parts.2
    exact ⟨v, hv1_sub v hv1, hv1, hv2, hv_honest⟩

/-! ### Connecting `verifyVotesV3` / `verifyCertificateV3` to Quorum Intersection -/

theorem hasDupValidatorIds_false_iff_nodup :
    ∀ (l : List ValidatorId), hasDupValidatorIds l = false ↔ l.Nodup
  | [] => by simp [hasDupValidatorIds]
  | v :: rest => by
    simp only [hasDupValidatorIds, Bool.or_eq_false_iff, List.nodup_cons]
    rw [hasDupValidatorIds_false_iff_nodup rest]
    constructor
    · rintro ⟨hcont, hnodup⟩
      refine ⟨?_, hnodup⟩
      intro hmem
      have : rest.contains v = true := List.contains_iff_mem.mpr hmem
      rw [this] at hcont
      cases hcont
    · rintro ⟨hnotmem, hnodup⟩
      refine ⟨?_, hnodup⟩
      cases h : rest.contains v
      · rfl
      · exact absurd (List.contains_iff_mem.mp h) hnotmem

/-- The list of validator IDs whose signatures verified in `votes`. -/
def validVoters (ctx : VerificationContext) (order : FastPayOrderV3) (votes : List Vote) :
    List ValidatorId :=
  (votes.filter (fun v => ctx.verifyValidatorSig v.validatorId order v.sig)).map (·.validatorId)

private theorem validVoters_sub_map (ctx : VerificationContext) (order : FastPayOrderV3)
    (votes : List Vote) :
    ∀ v, v ∈ validVoters ctx order votes → v ∈ votes.map (·.validatorId) := by
  intro v hv
  unfold validVoters at hv
  rw [List.mem_map] at hv
  rcases hv with ⟨vote, hmem, rfl⟩
  exact List.mem_map.mpr ⟨vote, (List.mem_filter.mp hmem).1, rfl⟩

private theorem nodup_validVoters_of_nodup_ids (ctx : VerificationContext) (order : FastPayOrderV3) :
    ∀ (votes : List Vote), (votes.map (·.validatorId)).Nodup →
      (validVoters ctx order votes).Nodup
  | [], _ => by simp [validVoters]
  | vote :: rest, hnodup => by
    simp only [List.map_cons, List.nodup_cons] at hnodup
    rcases hnodup with ⟨hnotmem, hrest⟩
    have ih := nodup_validVoters_of_nodup_ids ctx order rest hrest
    unfold validVoters
    cases hsig : ctx.verifyValidatorSig vote.validatorId order vote.sig
    · simp [List.filter_cons, hsig]
      exact ih
    · simp only [List.filter_cons, hsig, ↓reduceIte, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih⟩
      intro hmem
      exact hnotmem (validVoters_sub_map ctx order rest vote.validatorId hmem)

private theorem verifyVotesAux_spec (ctx : VerificationContext) (order : FastPayOrderV3) :
    ∀ (votes : List Vote) (acc k : Nat),
      verifyVotesAux ctx order votes acc = .ok k →
      (∀ v, v ∈ votes → v.validatorId ∈ ctx.committee) ∧
      k = acc + (validVoters ctx order votes).length
  | [], acc, k, h => by
    simp [verifyVotesAux, validVoters] at h ⊢
    omega
  | vote :: rest, acc, k, h => by
    unfold verifyVotesAux at h
    split at h
    · cases h
    · next hcomm =>
      have hcomm_mem : vote.validatorId ∈ ctx.committee := by
        simpa using hcomm
      split at h
      · next hsig =>
        have ⟨hrest_comm, hrest_len⟩ := verifyVotesAux_spec ctx order rest (acc + 1) k h
        refine ⟨?_, ?_⟩
        · intro v hv
          cases hv with
          | head => exact hcomm_mem
          | tail _ hmem => exact hrest_comm v hmem
        · unfold validVoters
          simp only [List.filter_cons, hsig, ↓reduceIte, List.map_cons, List.length_cons]
          unfold validVoters at hrest_len
          omega
      · next hsig =>
        have hsig_f : ctx.verifyValidatorSig vote.validatorId order vote.sig = false := by
          cases hb : ctx.verifyValidatorSig vote.validatorId order vote.sig
          · rfl
          · exact absurd hb hsig
        have ⟨hrest_comm, hrest_len⟩ := verifyVotesAux_spec ctx order rest acc k h
        refine ⟨?_, ?_⟩
        · intro v hv
          cases hv with
          | head => exact hcomm_mem
          | tail _ hmem => exact hrest_comm v hmem
        · unfold validVoters
          simp only [List.filter_cons, hsig_f, Bool.false_eq_true, ↓reduceIte]
          unfold validVoters at hrest_len
          exact hrest_len

theorem verifyCertificateV3_validVoters
    {cert : FastPayCertificateV3} {ctx : VerificationContext} {h k : Nat}
    (hver : verifyCertificateV3 cert ctx h = .ok k) :
    (validVoters ctx cert.order cert.votes).Nodup ∧
    (∀ v, v ∈ validVoters ctx cert.order cert.votes → v ∈ ctx.committee) ∧
    (validVoters ctx cert.order cert.votes).length ≥ ctx.quorum ∧
    (∀ v, v ∈ validVoters ctx cert.order cert.votes →
      ∃ sig, ctx.verifyValidatorSig v cert.order sig = true) := by
  unfold verifyCertificateV3 at hver
  cases hrec : validateFastPayV3Recovery cert.order ctx h with
  | error e => simp [hrec, bind, Except.bind] at hver
  | ok u =>
    simp [hrec, bind, Except.bind] at hver
    split at hver
    · cases hver
    · cases hvv : verifyVotesV3 ctx cert.order cert.votes with
      | error e => simp [hvv] at hver
      | ok valid =>
        simp [hvv] at hver
        split at hver
        · cases hver
        · next hge =>
          have hvalid_ge : valid ≥ ctx.quorum := Nat.le_of_not_lt hge
          unfold verifyVotesV3 at hvv
          split at hvv
          · cases hvv
          · split at hvv
            · cases hvv
            · next hnodup_b =>
              have hnodup_f : hasDupValidatorIds (cert.votes.map (·.validatorId)) = false := by
                cases hb : hasDupValidatorIds (cert.votes.map (·.validatorId))
                · rfl
                · exact absurd hb hnodup_b
              have hnodup_ids : (cert.votes.map (·.validatorId)).Nodup :=
                (hasDupValidatorIds_false_iff_nodup _).mp hnodup_f
              have ⟨hcomm, hlen⟩ := verifyVotesAux_spec ctx cert.order cert.votes 0 valid hvv
              refine ⟨nodup_validVoters_of_nodup_ids ctx cert.order cert.votes hnodup_ids, ?_, ?_, ?_⟩
              · intro v hv
                unfold validVoters at hv
                rw [List.mem_map] at hv
                rcases hv with ⟨vote, hmem, rfl⟩
                exact hcomm vote (List.mem_filter.mp hmem).1
              · omega
              · intro v hv
                unfold validVoters at hv
                rw [List.mem_map] at hv
                rcases hv with ⟨vote, hmem, rfl⟩
                exact ⟨vote.sig, (List.mem_filter.mp hmem).2⟩

/-! ### Cross-Lane Exclusivity via Honest Quorum Intersection -/

/-- Honest validator single-lock invariant: no honest validator (`v ∉ byzantine`) ever
    signs two distinct orders that share an input `(object_id, version)`. -/
def HonestSingleLock (ctx : VerificationContext) (byzantine : List ValidatorId) : Prop :=
  ∀ (v : ValidatorId) (o1 o2 : FastPayOrderV3) (s1 s2 : SigVal),
    v ∈ ctx.committee →
    v ∉ byzantine →
    inputsOverlap o1.inputs o2.inputs = true →
    ctx.verifyValidatorSig v o1 s1 = true →
    ctx.verifyValidatorSig v o2 s2 = true →
    o1 = o2

/-- **Cross-Lane Exclusivity Theorem (General Quorum Bound):**
    Under `2 * ctx.quorum > ctx.committee.length + f`, at most `f` Byzantine validators,
    and honest single-lock uniqueness, any two valid quorum certificates whose orders share
    at least one input `(object_id, version)` MUST certify the EXACT SAME order (and hence
    the exact same `orderDigest`). -/
theorem cross_lane_exclusivity
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert1 cert2 : FastPayCertificateV3} {h1 h2 k1 k2 : Nat}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestSingleLock ctx byzantine)
    (hcert1 : verifyCertificateV3 cert1 ctx h1 = .ok k1)
    (hcert2 : verifyCertificateV3 cert2 ctx h2 = .ok k2)
    (hoverlap : inputsOverlap cert1.order.inputs cert2.order.inputs = true) :
    cert1.order = cert2.order ∧ orderDigest cert1.order = orderDigest cert2.order := by
  have ⟨hn1, hsub1, hlen1, hsig1⟩ := verifyCertificateV3_validVoters hcert1
  have ⟨hn2, hsub2, hlen2, hsig2⟩ := verifyCertificateV3_validVoters hcert2
  obtain ⟨v, hv_comm, hv1, hv2, hv_honest⟩ :=
    quorum_intersection_honest hn1 hn2 hsub1 hsub2 hlen1 hlen2 hbyz hquorum
  obtain ⟨s1, hs1⟩ := hsig1 v hv1
  obtain ⟨s2, hs2⟩ := hsig2 v hv2
  have heq : cert1.order = cert2.order :=
    hhonest v cert1.order cert2.order s1 s2 hv_comm hv_honest hoverlap hs1 hs2
  exact ⟨heq, congrArg orderDigest heq⟩

/-- **Cross-Lane Exclusivity under BFT `n ≥ 3f + 1` and Rust's `expectedQuorum`:** -/
theorem cross_lane_exclusivity_bft
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert1 cert2 : FastPayCertificateV3} {h1 h2 k1 k2 : Nat}
    (hbft : ctx.committee.length ≥ 3 * f + 1)
    (hq : ctx.quorum = expectedQuorum ctx.committee.length)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestSingleLock ctx byzantine)
    (hcert1 : verifyCertificateV3 cert1 ctx h1 = .ok k1)
    (hcert2 : verifyCertificateV3 cert2 ctx h2 = .ok k2)
    (hoverlap : inputsOverlap cert1.order.inputs cert2.order.inputs = true) :
    cert1.order = cert2.order ∧ orderDigest cert1.order = orderDigest cert2.order := by
  have hbound : 2 * ctx.quorum > ctx.committee.length + f := by
    rw [hq]
    exact expectedQuorum_bft_bound ctx.committee.length f hbft
  exact cross_lane_exclusivity hbound hbyz hhonest hcert1 hcert2 hoverlap

end FastPayV3
