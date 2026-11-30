import FastPayV3.StateMachine
import FastPayV3.Quorum

namespace FastPayV3

/-! ### Helper Predicates & Invariants -/

/-- All live owned objects have pairwise distinct `ObjectId`s. -/
def NoDupObjectIds (objs : List OwnedObject) : Prop :=
  (objs.map (·.id)).Nodup

/-- Pairwise fence exclusivity: no two distinct fence records in `fences` share any `(id, version)`. -/
def FencesPairwiseDisjoint (fences : List VersionFenceV1) : Prop :=
  ∀ (i j : Nat) (hi : i < fences.length) (hj : j < fences.length),
    i ≠ j → inputsOverlap fences[i].inputs fences[j].inputs = false

/-- Helper: `isRefFenced` restated via membership. -/
theorem isRefFenced_iff (s : LedgerState) (ref : OwnedObjectRef) :
    isRefFenced s ref = true ↔ ∃ f ∈ s.fences, ref ∈ f.inputs := by
  unfold isRefFenced
  simp only [List.any_eq_true, Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro ⟨f, hf, r, hr, hid, hvis⟩
    have : r = ref := by cases r; cases ref; simp_all
    exact ⟨f, hf, this ▸ hr⟩
  · rintro ⟨f, hf, hr⟩
    exact ⟨f, hf, ref, hr, rfl, rfl⟩

/-- Helper: `inputsOverlap` restated via shared `(id, version)` membership. -/
theorem inputsOverlap_iff (xs ys : List OwnedObjectRef) :
    inputsOverlap xs ys = true ↔ ∃ ref, ref ∈ xs ∧ ref ∈ ys := by
  unfold inputsOverlap
  simp only [List.any_eq_true, Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro ⟨x, hx, y, hy, hid, hvis⟩
    have : x = y := by cases x; cases y; simp_all
    exact ⟨x, hx, this ▸ hy⟩
  · rintro ⟨ref, hx, hy⟩
    exact ⟨ref, hx, ref, hy, rfl, rfl⟩

theorem ensureInputsUnfenced_ok_iff (s : LedgerState) (inputs : List OwnedObjectRef) :
    ensureInputsUnfenced s inputs = .ok () ↔ ∀ ref ∈ inputs, isRefFenced s ref = false := by
  unfold ensureInputsUnfenced
  constructor
  · intro h
    split at h
    · cases h
    · next hnot =>
      intro ref href
      cases hf : isRefFenced s ref
      · rfl
      · exfalso
        apply hnot
        rw [List.any_eq_true]
        exact ⟨ref, href, hf⟩
  · intro hall
    have hfalse : inputs.any (isRefFenced s) = false := by
      rw [List.any_eq_false]
      intro ref href
      simp [hall ref href]
    simp [hfalse]

/-- Appending one new fence whose inputs are unfenced in `s` preserves `FencesPairwiseDisjoint`. -/
theorem fencesPairwiseDisjoint_append_one
    {s : LedgerState} {newFence : VersionFenceV1}
    (hdisj : FencesPairwiseDisjoint s.fences)
    (hunf : ensureInputsUnfenced s newFence.inputs = .ok ()) :
    FencesPairwiseDisjoint (s.fences ++ [newFence]) := by
  have hall := (ensureInputsUnfenced_ok_iff s newFence.inputs).mp hunf
  intro i j hi hj hij
  have hlen : (s.fences ++ [newFence]).length = s.fences.length + 1 := by simp
  have hnoOverlap : ∀ f ∈ s.fences, inputsOverlap f.inputs newFence.inputs = false ∧
      inputsOverlap newFence.inputs f.inputs = false := by
    intro f hf
    constructor
    · cases h : inputsOverlap f.inputs newFence.inputs
      · rfl
      · exfalso
        rcases (inputsOverlap_iff _ _).mp h with ⟨ref, hrf, hrn⟩
        have hfenced : isRefFenced s ref = true := (isRefFenced_iff s ref).mpr ⟨f, hf, hrf⟩
        have hunfref := hall ref hrn
        rw [hfenced] at hunfref
        cases hunfref
    · cases h : inputsOverlap newFence.inputs f.inputs
      · rfl
      · exfalso
        rcases (inputsOverlap_iff _ _).mp h with ⟨ref, hrn, hrf⟩
        have hfenced : isRefFenced s ref = true := (isRefFenced_iff s ref).mpr ⟨f, hf, hrf⟩
        have hunfref := hall ref hrn
        rw [hfenced] at hunfref
        cases hunfref
  by_cases hi_old : i < s.fences.length
  · by_cases hj_old : j < s.fences.length
    · simp only [List.getElem_append_left hi_old, List.getElem_append_left hj_old]
      exact hdisj i j hi_old hj_old hij
    · have hj_eq : j = s.fences.length := by omega
      subst hj_eq
      simp only [List.getElem_append_left hi_old, List.getElem_append_right (Nat.le_refl _),
        Nat.sub_self, List.getElem_singleton]
      exact (hnoOverlap s.fences[i] (List.getElem_mem hi_old)).1
  · have hi_eq : i = s.fences.length := by omega
    subst hi_eq
    have hj_old : j < s.fences.length := by omega
    simp only [List.getElem_append_right (Nat.le_refl _), Nat.sub_self, List.getElem_singleton,
      List.getElem_append_left hj_old]
    exact (hnoOverlap s.fences[j] (List.getElem_mem hj_old)).2

/-! ### Extract / Consume / Output List Invariants -/

theorem extractObject_mem_and_subset {objs rem : List OwnedObject} {oid : ObjectId} {obj : OwnedObject}
    (h : extractObject objs oid = some (obj, rem)) :
    obj ∈ objs ∧ obj.id = oid ∧ (∀ o ∈ rem, o ∈ objs) := by
  induction objs generalizing rem with
  | nil => simp [extractObject] at h
  | cons x rest ih =>
    unfold extractObject at h
    split at h
    · next heq =>
      cases h
      refine ⟨List.Mem.head _, by simpa using heq, fun o ho => List.Mem.tail _ ho⟩
    · cases hex : extractObject rest oid with
      | none => simp [hex] at h
      | some pair =>
        simp [hex] at h
        rcases h with ⟨rfl, rfl⟩
        have ⟨hmem, hid, hsub⟩ := ih hex
        refine ⟨List.Mem.tail _ hmem, hid, ?_⟩
        intro o ho
        cases ho with
        | head => exact List.Mem.head _
        | tail _ ht => exact List.Mem.tail _ (hsub o ht)

theorem extractObject_preserves_nodup_and_removes
    {objs rem : List OwnedObject} {oid : ObjectId} {obj : OwnedObject}
    (hnodup : NoDupObjectIds objs)
    (h : extractObject objs oid = some (obj, rem)) :
    NoDupObjectIds rem ∧ oid ∉ rem.map (·.id) := by
  induction objs generalizing rem with
  | nil => simp [extractObject] at h
  | cons x rest ih =>
    unfold NoDupObjectIds at hnodup
    simp only [List.map_cons, List.nodup_cons] at hnodup
    rcases hnodup with ⟨hxnot, hrest⟩
    unfold extractObject at h
    split at h
    · next heq =>
      cases h
      have hxid : obj.id = oid := by simpa using heq
      rw [← hxid]
      exact ⟨hrest, hxnot⟩
    · next hne =>
      cases hex : extractObject rest oid with
      | none => simp [hex] at h
      | some pair =>
        simp [hex] at h
        rcases h with ⟨rfl, rfl⟩
        have ⟨hrem_nd, hoid_not⟩ := ih hrest hex
        have ⟨_, _, hsub⟩ := extractObject_mem_and_subset hex
        refine ⟨?_, ?_⟩
        · unfold NoDupObjectIds
          simp only [List.map_cons, List.nodup_cons]
          refine ⟨?_, hrem_nd⟩
          intro hmem
          rw [List.mem_map] at hmem
          rcases hmem with ⟨o, ho, hoid⟩
          exact hxnot (List.mem_map.mpr ⟨o, hsub o ho, hoid⟩)
        · simp only [List.map_cons, List.mem_cons, not_or]
          have hneq : oid ≠ x.id := by
            intro heq
            apply hne
            simp [heq]
          exact ⟨hneq, hoid_not⟩

theorem consumeInputs_spec
    {objs rem : List OwnedObject} {inputs : List OwnedObjectRef}
    {owner : OwnerId} {expectedAsset : Option AssetId} {val : Nat} {asset : AssetId}
    (hnodup : NoDupObjectIds objs)
    (h : consumeInputs objs inputs owner expectedAsset = .ok (rem, val, asset)) :
    NoDupObjectIds rem ∧
    (∀ o ∈ rem, o ∈ objs) ∧
    (∀ ref ∈ inputs, ref.id ∉ rem.map (·.id)) := by
  induction inputs generalizing objs rem expectedAsset val asset with
  | nil => simp [consumeInputs] at h
  | cons ref rest ih =>
    cases rest with
    | nil =>
      unfold consumeInputs at h
      cases hex : extractObject objs ref.id with
      | none => simp [hex, bind, Except.bind] at h
      | some pair =>
        rcases pair with ⟨obj, rem0⟩
        simp only [hex, bind, Except.bind] at h
        split at h
        · cases h
        · split at h
          · cases h
          · have hfin : rem0 = rem := by
              cases expectedAsset with
              | none => cases h; rfl
              | some a =>
                simp only at h
                split at h
                · cases h
                · cases h; rfl
            subst hfin
            have ⟨hnd, hnot⟩ := extractObject_preserves_nodup_and_removes hnodup hex
            have ⟨_, _, hsub⟩ := extractObject_mem_and_subset hex
            refine ⟨hnd, hsub, ?_⟩
            intro r hr
            simp only [List.mem_singleton] at hr
            subst hr
            exact hnot
    | cons ref2 rest2 =>
      unfold consumeInputs at h
      split at h
      · cases h
      · cases hex : extractObject objs ref.id with
        | none => simp [hex, bind, Except.bind] at h
        | some pair =>
          rcases pair with ⟨obj, rem0⟩
          simp only [hex, bind, Except.bind] at h
          split at h
          · cases h
          · split at h
            · cases h
            · have hstep : ∀ (a0 : AssetId),
                (do
                  let (rem', restVal, _) ← consumeInputs rem0 (ref2 :: rest2) owner (some a0)
                  Except.ok (rem', obj.value + restVal, a0)) = Except.ok (rem, val, asset) →
                NoDupObjectIds rem ∧ (∀ o ∈ rem, o ∈ objs) ∧ (∀ r ∈ ref :: ref2 :: rest2, r.id ∉ rem.map (·.id)) := by
                intro a0 hdo
                cases hrec : consumeInputs rem0 (ref2 :: rest2) owner (some a0) with
                | error e => simp [hrec, bind, Except.bind] at hdo
                | ok triple =>
                  rcases triple with ⟨rem', restVal, a1⟩
                  simp only [hrec, bind, Except.bind] at hdo
                  cases hdo
                  have ⟨hnd0, hnot0⟩ := extractObject_preserves_nodup_and_removes hnodup hex
                  have ⟨_, _, hsub0⟩ := extractObject_mem_and_subset hex
                  have ⟨hnd', hsub', hnot'⟩ := ih hnd0 hrec
                  refine ⟨hnd', fun o ho => hsub0 o (hsub' o ho), ?_⟩
                  intro r hr
                  cases hr with
                  | head =>
                    intro hmem
                    rw [List.mem_map] at hmem
                    rcases hmem with ⟨o, ho, hoid⟩
                    exact hnot0 (List.mem_map.mpr ⟨o, hsub' o ho, hoid⟩)
                  | tail _ hrt => exact hnot' r hrt
              cases expectedAsset with
              | none => exact hstep obj.asset h
              | some a =>
                simp only at h
                split at h
                · cases h
                · exact hstep a h

theorem buildOutputsAux_fresh_and_nodup
    {ctx : VerificationContext} {existingIds seenOutIds : List ObjectId}
    {owner : OwnerId} {nonce asset idx : Nat}
    {outputs : List OwnedOutputSpec} {created : List OwnedObject}
    (h : buildOutputsAux ctx existingIds owner nonce asset idx seenOutIds outputs = .ok created) :
    NoDupObjectIds created ∧
    (∀ o ∈ created, o.id ∉ existingIds ∧ o.id ∉ seenOutIds) := by
  induction outputs generalizing idx seenOutIds created with
  | nil =>
    cases h
    exact ⟨List.nodup_nil, fun _ hm => by cases hm⟩
  | cons spec rest ih =>
    unfold buildOutputsAux at h
    split at h
    · cases h
    · split at h
      · cases h
      · dsimp only at h
        split at h
        · cases h
        · next hfresh =>
          cases hrec : buildOutputsAux ctx existingIds owner nonce asset (idx + 1)
              (ctx.deriveOutputId owner nonce idx spec :: seenOutIds) rest with
          | error e => simp [hrec, bind, Except.bind] at h
          | ok tail =>
            simp [hrec, bind, Except.bind] at h
            subst h
            have ⟨htail_nd, htail_fresh⟩ := ih hrec
            have hnot_ex : ctx.deriveOutputId owner nonce idx spec ∉ existingIds := by
              intro hm
              apply hfresh
              have : existingIds.contains (ctx.deriveOutputId owner nonce idx spec) = true :=
                List.contains_iff_mem.mpr hm
              simp [this]
              exact Or.inl hm
            have hnot_seen : ctx.deriveOutputId owner nonce idx spec ∉ seenOutIds := by
              intro hm
              apply hfresh
              have : seenOutIds.contains (ctx.deriveOutputId owner nonce idx spec) = true :=
                List.contains_iff_mem.mpr hm
              simp [this]
              exact Or.inr hm
            refine ⟨?_, ?_⟩
            · unfold NoDupObjectIds
              simp only [List.map_cons, List.nodup_cons]
              refine ⟨?_, htail_nd⟩
              intro hmem
              rw [List.mem_map] at hmem
              rcases hmem with ⟨o, ho, hoid⟩
              have hnot := (htail_fresh o ho).2
              rw [hoid] at hnot
              exact hnot (List.Mem.head _)
            · intro o ho
              cases ho with
              | head => exact ⟨hnot_ex, hnot_seen⟩
              | tail _ ht =>
                have ⟨he, hs⟩ := htail_fresh o ht
                exact ⟨he, fun hm => hs (List.Mem.tail _ hm)⟩

private theorem nodup_append_ids {a b : List OwnedObject}
    (ha : NoDupObjectIds a) (hb : NoDupObjectIds b)
    (hdisj : ∀ o ∈ b, o.id ∉ a.map (·.id)) :
    NoDupObjectIds (a ++ b) := by
  unfold NoDupObjectIds at *
  rw [List.map_append]
  induction a with
  | nil => exact hb
  | cons x xs ih =>
    simp only [List.map_cons, List.cons_append, List.nodup_cons] at ha ⊢
    rcases ha with ⟨hxnot, hxs⟩
    refine ⟨?_, ih hxs (fun o ho hm => hdisj o ho (List.Mem.tail _ hm))⟩
    intro hmem
    rw [List.mem_append] at hmem
    cases hmem with
    | inl hm => exact hxnot hm
    | inr hm =>
      rw [List.mem_map] at hm
      rcases hm with ⟨o, ho, hoid⟩
      exact hdisj o ho (hoid ▸ List.Mem.head _)

theorem advanceObjectVersions_preserves_ids (objs : List OwnedObject) (inputs : List OwnedObjectRef) :
    (advanceObjectVersions objs inputs).map (·.id) = objs.map (·.id) := by
  induction objs with
  | nil => rfl
  | cons o rest ih =>
    unfold advanceObjectVersions
    simp only [List.map_cons]
    split <;> simp [advanceObjectVersions] at ih ⊢ <;> exact ih

theorem advanceObjectVersions_mono
    {objs : List OwnedObject} {inputs : List OwnedObjectRef} {o o' : OwnedObject}
    (hnodup : NoDupObjectIds objs)
    (ho : o ∈ objs) (ho' : o' ∈ advanceObjectVersions objs inputs) (hid : o'.id = o.id) :
    o.version ≤ o'.version := by
  unfold advanceObjectVersions at ho'
  rw [List.mem_map] at ho'
  rcases ho' with ⟨x, hx, rfl⟩
  have hx_eq_o : x = o := by
    have hidx : x.id = o.id := by
      split at hid <;> exact hid
    clear hid
    induction objs with
    | nil => cases ho
    | cons y ys ih =>
      unfold NoDupObjectIds at hnodup
      simp only [List.map_cons, List.nodup_cons] at hnodup
      rcases hnodup with ⟨hynot, hys⟩
      cases hx with
      | head =>
        cases ho with
        | head => rfl
        | tail _ hmem =>
          exfalso
          exact hynot (List.mem_map.mpr ⟨o, hmem, hidx.symm⟩)
      | tail _ hxm =>
        cases ho with
        | head =>
          exfalso
          exact hynot (List.mem_map.mpr ⟨x, hxm, hidx⟩)
        | tail _ hom => exact ih hys hom hxm
  subst hx_eq_o
  split <;> simp

/-- Helper: same-id objects in a `NoDupObjectIds` list are identical. -/
theorem eq_of_mem_nodup_id {objs : List OwnedObject} {o1 o2 : OwnedObject}
    (hnd : NoDupObjectIds objs) (h1 : o1 ∈ objs) (h2 : o2 ∈ objs) (hid : o1.id = o2.id) :
    o1 = o2 := by
  induction objs with
  | nil => cases h1
  | cons y ys ih =>
    unfold NoDupObjectIds at hnd
    simp only [List.map_cons, List.nodup_cons] at hnd
    rcases hnd with ⟨hyn, hys⟩
    cases h1 with
    | head =>
      cases h2 with
      | head => rfl
      | tail _ hm => exact absurd (List.mem_map.mpr ⟨o2, hm, hid.symm⟩) hyn
    | tail _ hm1 =>
      cases h2 with
      | head => exact absurd (List.mem_map.mpr ⟨o1, hm1, hid⟩) hyn
      | tail _ hm2 => exact ih hys hm1 hm2

/-- Helper: every consumed input's ID was present in `objs`. -/
theorem consumeInputs_inputs_mem
    {objs : List OwnedObject} {inps : List OwnedObjectRef}
    {own : OwnerId} {ea : Option AssetId} {res : List OwnedObject × Nat × AssetId}
    (hci : consumeInputs objs inps own ea = .ok res) :
    ∀ r ∈ inps, r.id ∈ objs.map (·.id) := by
  induction inps generalizing objs ea res with
  | nil => simp [consumeInputs] at hci
  | cons r0 rs ih_in =>
    cases rs with
    | nil =>
      unfold consumeInputs at hci
      cases hx : extractObject objs r0.id with
      | none => simp [hx, bind, Except.bind] at hci
      | some p =>
        have ⟨hm, hid, _⟩ := extractObject_mem_and_subset hx
        intro r hr
        simp only [List.mem_singleton] at hr
        subst hr
        exact List.mem_map.mpr ⟨p.1, hm, hid⟩
    | cons r1 rs1 =>
      unfold consumeInputs at hci
      split at hci
      · cases hci
      · cases hx : extractObject objs r0.id with
        | none => simp [hx, bind, Except.bind] at hci
        | some p =>
          rcases p with ⟨ob, rm⟩
          simp only [hx, bind, Except.bind] at hci
          split at hci
          · cases hci
          · split at hci
            · cases hci
            · have ⟨hm, hid, hsub⟩ := extractObject_mem_and_subset hx
              intro r hr
              cases hr with
              | head => exact List.mem_map.mpr ⟨ob, hm, hid⟩
              | tail _ hrt =>
                have hsub_ci : ∀ a0,
                    (do let (rem', restVal, _) ← consumeInputs rm (r1 :: rs1) own (some a0)
                        Except.ok (rem', ob.value + restVal, a0)) = .ok res →
                    r.id ∈ objs.map (·.id) := by
                  intro a0 hdo
                  cases hci2 : consumeInputs rm (r1 :: rs1) own (some a0) with
                  | error e => simp [hci2, bind, Except.bind] at hdo
                  | ok t =>
                    have hm2 := ih_in hci2 r hrt
                    rw [List.mem_map] at hm2
                    rcases hm2 with ⟨ox, hox, hoxid⟩
                    exact List.mem_map.mpr ⟨ox, hsub ox hox, hoxid⟩
                cases ea with
                | none => exact hsub_ci ob.asset hci
                | some a =>
                  simp only at hci
                  split at hci
                  · cases hci
                  · exact hsub_ci a hci

/-! ### Core Safety Theorems: Fence Persistence, Exclusivity, No Double-Spend, Version Monotonicity -/

/-- Every `applyOwnedTransferCertV3At` appends one fence, retires consumed inputs,
    preserves `NoDupObjectIds`, preserves `FencesPairwiseDisjoint`, and is version-monotone. -/
theorem applyOwnedTransferCertV3At_safety
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedTransferCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    s'.fences = s.fences ++ [fence] ∧
    fence.inputs = cert.order.inputs ∧
    ensureInputsUnfenced s cert.order.inputs = .ok () ∧
    (NoDupObjectIds s.ownedObjects →
      NoDupObjectIds s'.ownedObjects ∧
      (∀ ref ∈ cert.order.inputs, ref.id ∉ s'.ownedObjects.map (·.id)) ∧
      (∀ o ∈ s.ownedObjects, ∀ o' ∈ s'.ownedObjects, o'.id = o.id → o.version ≤ o'.version)) := by
  unfold applyOwnedTransferCertV3At at h
  cases hpay : cert.order.core.payload with
  | unwrap _ _ _ _ _ _ => simp [hpay] at h
  | transfer inputs outputs fee nonce =>
    simp only [hpay] at h
    cases hver : verifyCertificateV3 cert ctx vh with
    | error e => simp [hver, bind, Except.bind] at h
    | ok k =>
      simp only [hver, bind, Except.bind] at h
      cases hunf : ensureInputsUnfenced s inputs with
      | error e => simp [hunf] at h
      | ok u1 =>
        simp only [hunf] at h
        cases hfc : ensureFenceCapacity s ctx with
        | error e => simp [hfc] at h
        | ok u2 =>
          simp only [hfc] at h
          cases happ : applyOwnedTransfer s inputs outputs fee nonce cert.ownerPubkey ctx with
          | error e => simp [happ] at h
          | ok pair =>
            rcases pair with ⟨s1, created⟩
            simp only [happ] at h
            cases h
            have hinp : cert.order.inputs = inputs := by simp [FastPayOrderV3.inputs, hpay]
            -- Extract internals of applyOwnedTransfer
            unfold applyOwnedTransfer at happ
            split at happ
            · cases happ
            · split at happ
              · cases happ
              · cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length inputs.length outputs.length ctx.maxOwnedObjects with
                | error e => simp [hcap, bind, Except.bind] at happ
                | ok u =>
                  simp only [hcap, bind, Except.bind] at happ
                  cases hcons : consumeInputs s.ownedObjects inputs cert.ownerPubkey none with
                  | error e => simp [hcons] at happ
                  | ok triple =>
                    rcases triple with ⟨rem, inputValue, asset⟩
                    simp only [hcons] at happ
                    cases hbuild : buildOutputsAux ctx (s.ownedObjects.map (·.id)) cert.ownerPubkey nonce asset 0 [] outputs with
                    | error e => simp [hbuild] at happ
                    | ok created0 =>
                      simp only [hbuild] at happ
                      split at happ
                      · cases happ
                      · cases happ
                        refine ⟨rfl, rfl, by rw [hinp]; exact hunf, ?_⟩
                        intro hnd
                        have ⟨hrem_nd, hrem_sub, hrem_retired⟩ := consumeInputs_spec hnd hcons
                        have ⟨hcr_nd, hcr_fresh⟩ := buildOutputsAux_fresh_and_nodup hbuild
                        have hdisj_rc : ∀ o ∈ created, o.id ∉ rem.map (·.id) := by
                          intro o ho hm
                          rw [List.mem_map] at hm
                          rcases hm with ⟨x, hx, hoid⟩
                          have := (hcr_fresh o ho).1
                          exact this (List.mem_map.mpr ⟨x, hrem_sub x hx, hoid⟩)
                        refine ⟨nodup_append_ids hrem_nd hcr_nd hdisj_rc, ?_, ?_⟩
                        · intro ref href
                          rw [hinp] at href
                          simp only [List.map_append, List.mem_append, not_or]
                          refine ⟨hrem_retired ref href, ?_⟩
                          intro hmem
                          rw [List.mem_map] at hmem
                          rcases hmem with ⟨o, ho, hoid⟩
                          have hfresh := (hcr_fresh o ho).1
                          rw [hoid] at hfresh
                          exact hfresh (consumeInputs_inputs_mem hcons ref href)
                        · intro o ho o' ho' hoid
                          simp only [List.mem_append] at ho'
                          cases ho' with
                          | inl hm =>
                            have heq := eq_of_mem_nodup_id hnd (hrem_sub o' hm) ho hoid
                            rw [heq]
                            exact Nat.le_refl _
                          | inr hm =>
                            exfalso
                            have hfresh := (hcr_fresh o' hm).1
                            rw [hoid] at hfresh
                            exact hfresh (List.mem_map.mpr ⟨o, ho, rfl⟩)

/-- Every `applyOwnedUnwrapCertV3At` appends one fence, preserves `NoDupObjectIds`,
    preserves `FencesPairwiseDisjoint`, and is version-monotone. -/
theorem applyOwnedUnwrapCertV3At_safety
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedUnwrapCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    s'.fences = s.fences ++ [fence] ∧
    fence.inputs = cert.order.inputs ∧
    ensureInputsUnfenced s cert.order.inputs = .ok () ∧
    (NoDupObjectIds s.ownedObjects →
      NoDupObjectIds s'.ownedObjects ∧
      (∀ o ∈ s.ownedObjects, ∀ o' ∈ s'.ownedObjects, o'.id = o.id → o.version ≤ o'.version)) := by
  unfold applyOwnedUnwrapCertV3At at h
  cases hpay : cert.order.core.payload with
  | transfer _ _ _ _ => simp [hpay] at h
  | unwrap inputs toAddr amount asset fee nonce =>
    simp only [hpay] at h
    cases hver : verifyCertificateV3 cert ctx vh with
    | error e => simp [hver, bind, Except.bind] at h
    | ok k =>
      simp only [hver, bind, Except.bind] at h
      cases hunf : ensureInputsUnfenced s inputs with
      | error e => simp [hunf] at h
      | ok u1 =>
        simp only [hunf] at h
        cases hfc : ensureFenceCapacity s ctx with
        | error e => simp [hfc] at h
        | ok u2 =>
          simp only [hfc] at h
          cases happ : applyOwnedUnwrap s inputs toAddr amount asset fee nonce cert.ownerPubkey ctx with
          | error e => simp [happ] at h
          | ok pair =>
            rcases pair with ⟨s1, changeObj⟩
            simp only [happ] at h
            cases h
            have hinp : cert.order.inputs = inputs := by simp [FastPayOrderV3.inputs, hpay]
            unfold applyOwnedUnwrap at happ
            split at happ
            · cases happ
            · split at happ
              · cases happ
              · split at happ
                · cases happ
                · cases hcons : consumeInputs s.ownedObjects inputs cert.ownerPubkey (some asset) with
                  | error e => simp [hcons, bind, Except.bind] at happ
                  | ok triple =>
                    rcases triple with ⟨rem, inputValue, asset0⟩
                    simp only [hcons, bind, Except.bind] at happ
                    split at happ
                    · cases happ
                    · cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length inputs.length
                          (if inputValue - (amount + fee) > 0 then 1 else 0) ctx.maxOwnedObjects with
                      | error e => simp [hcap] at happ
                      | ok u =>
                        simp only [hcap] at happ
                        split at happ
                        · split at happ
                          · cases happ
                          · next hfresh =>
                            cases happ
                            refine ⟨rfl, rfl, by rw [hinp]; exact hunf, ?_⟩
                            intro hnd
                            have ⟨hrem_nd, hrem_sub, _⟩ := consumeInputs_spec hnd hcons
                            have hcid_not : ctx.deriveOutputId cert.ownerPubkey nonce 0
                                { owner := cert.ownerPubkey, value := inputValue - (amount + fee), asset := asset }
                                ∉ s.ownedObjects.map (·.id) := by
                              intro hm
                              apply hfresh
                              exact List.contains_iff_mem.mpr hm
                            refine ⟨?_, ?_⟩
                            · apply nodup_append_ids hrem_nd
                              · unfold NoDupObjectIds; simp
                              · intro o ho hm
                                simp only [List.mem_singleton] at ho
                                subst ho
                                rw [List.mem_map] at hm
                                rcases hm with ⟨x, hx, hoid⟩
                                exact hcid_not (List.mem_map.mpr ⟨x, hrem_sub x hx, hoid⟩)
                            · intro o ho o' ho' hoid
                              simp only [List.mem_append, List.mem_singleton] at ho'
                              cases ho' with
                              | inl hm =>
                                have heq := eq_of_mem_nodup_id hnd (hrem_sub o' hm) ho hoid
                                rw [heq]; exact Nat.le_refl _
                              | inr hm =>
                                subst hm
                                exfalso
                                exact hcid_not (List.mem_map.mpr ⟨o, ho, hoid.symm⟩)
                        · cases happ
                          refine ⟨rfl, rfl, by rw [hinp]; exact hunf, ?_⟩
                          intro hnd
                          have ⟨hrem_nd, hrem_sub, _⟩ := consumeInputs_spec hnd hcons
                          refine ⟨hrem_nd, ?_⟩
                          intro o ho o' ho' hoid
                          have heq := eq_of_mem_nodup_id hnd (hrem_sub o' ho') ho hoid
                          rw [heq]; exact Nat.le_refl _

/-- **Unified Single-Step Safety Theorem:**
    Every transition in `stepFixed` satisfies:
    1. **Fence persistence**: `fences` is append-only (`∃ extra, s'.fences = s.fences ++ extra`).
    2. **Fence exclusivity**: preserves `FencesPairwiseDisjoint`.
    3. **Unique object IDs**: preserves `NoDupObjectIds`.
    4. **Version monotonicity**: for any object present in both `s` and `s'` with the same `id`,
       `o.version ≤ o'.version`. -/
theorem stepFixed_safety
    {ctx : VerificationContext} {s s' : LedgerState} {op : FastPayOp}
    (h : stepFixed ctx s op = .ok s') :
    (∃ extra, s'.fences = s.fences ++ extra) ∧
    (FencesPairwiseDisjoint s.fences → FencesPairwiseDisjoint s'.fences) ∧
    (NoDupObjectIds s.ownedObjects →
      NoDupObjectIds s'.ownedObjects ∧
      (∀ o ∈ s.ownedObjects, ∀ o' ∈ s'.ownedObjects, o'.id = o.id → o.version ≤ o'.version)) := by
  cases op with
  | wrap fromAddr owner amount asset objectId =>
    unfold stepFixed at h
    cases hw : wrapToOwned s fromAddr owner amount asset objectId ctx with
    | error e => simp [hw, Except.map] at h
    | ok pair =>
      simp only [hw, Except.map] at h
      cases h
      unfold wrapToOwned at hw
      split at hw
      · cases hw
      · split at hw
        · cases hw
        · split at hw
          · cases hw
          · next hfresh =>
            cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length 0 1 ctx.maxOwnedObjects with
            | error e => simp [hcap, bind, Except.bind] at hw
            | ok u =>
              simp only [hcap, bind, Except.bind] at hw
              cases hdeb : debitAccount s.accounts fromAddr amount with
              | error e => simp [hdeb] at hw
              | ok accts' =>
                simp only [hdeb] at hw
                cases hw
                have hoid_not : objectId ∉ s.ownedObjects.map (·.id) := by
                  intro hm
                  rw [List.mem_map] at hm
                  rcases hm with ⟨o, ho, hoid⟩
                  apply hfresh
                  rw [List.any_eq_true]
                  exact ⟨o, ho, by simp [hoid]⟩
                refine ⟨⟨[], by simp⟩, fun hd => hd, ?_⟩
                intro hnd
                refine ⟨?_, ?_⟩
                · apply nodup_append_ids hnd (by unfold NoDupObjectIds; simp)
                  intro o ho hm
                  simp only [List.mem_singleton] at ho
                  subst ho
                  exact hoid_not hm
                · intro o ho o' ho' hoid
                  simp only [List.mem_append, List.mem_singleton] at ho'
                  cases ho' with
                  | inl hm =>
                    have heq := eq_of_mem_nodup_id hnd hm ho hoid
                    rw [heq]; exact Nat.le_refl _
                  | inr hm =>
                    subst hm
                    exfalso
                    exact hoid_not (List.mem_map.mpr ⟨o, ho, hoid.symm⟩)
  | transferCert cert vh =>
    unfold stepFixed at h
    cases ht : applyOwnedTransferCertV3 s cert ctx vh with
    | error e => simp [ht, Except.map] at h
    | ok pair =>
      simp only [ht, Except.map] at h
      cases h
      have ⟨hf, hfinp, hunf, hnd_part⟩ := applyOwnedTransferCertV3At_safety ht
      refine ⟨⟨[pair.2], hf⟩, ?_, ?_⟩
      · intro hdisj
        rw [hf]
        exact fencesPairwiseDisjoint_append_one hdisj (by rw [hfinp]; exact hunf)
      · intro hnd
        have ⟨hnd', _, hmono⟩ := hnd_part hnd
        exact ⟨hnd', hmono⟩
  | unwrapCert cert vh =>
    unfold stepFixed at h
    cases hu : applyOwnedUnwrapCertV3 s cert ctx vh with
    | error e => simp [hu, Except.map] at h
    | ok pair =>
      simp only [hu, Except.map] at h
      cases h
      have ⟨hf, hfinp, hunf, hnd_part⟩ := applyOwnedUnwrapCertV3At_safety hu
      refine ⟨⟨[pair.2], hf⟩, ?_, hnd_part⟩
      intro hdisj
      rw [hf]
      exact fencesPairwiseDisjoint_append_one hdisj (by rw [hfinp]; exact hunf)
  | recoveryReveal cert ch =>
    unfold stepFixed at h
    cases hr : recordRecoveryRevealFixed s cert ctx ch with
    | error e => simp [hr, Except.map] at h
    | ok pair =>
      simp only [hr, Except.map] at h
      cases h
      -- recordRecoveryRevealFixed does not touch ownedObjects or fences
      have hsame : pair.1.fences = s.fences ∧ pair.1.ownedObjects = s.ownedObjects := by
        unfold recordRecoveryRevealFixed at hr
        dsimp only at hr
        split at hr
        · cases hr
        · split at hr
          · cases hr
          · cases hunf : ensureInputsUnfenced s cert.order.inputs with
            | error e => simp [hunf, bind, Except.bind] at hr
            | ok u =>
              simp only [hunf, bind, Except.bind] at hr
              cases hver : verifyCertificateV3 cert ctx cert.order.recovery.expiresAtHeight with
              | error e => simp [hver] at hr
              | ok k =>
                simp only [hver] at hr
                cases hfind : s.reveals.find? (fun e => e.lockId == cert.order.lockId) with
                | some ex =>
                  simp only [hfind] at hr
                  split at hr
                  · cases hr; exact ⟨rfl, rfl⟩
                  · cases hr
                | none =>
                  simp only [hfind] at hr
                  split at hr
                  · cases hr
                  · cases hr; exact ⟨rfl, rfl⟩
      refine ⟨⟨[], by simp [hsame.1]⟩, fun hd => by rw [hsame.1]; exact hd, ?_⟩
      intro hnd
      rw [hsame.2]
      refine ⟨hnd, ?_⟩
      intro o ho o' ho' hoid
      have heq := eq_of_mem_nodup_id hnd ho' ho hoid
      rw [heq]; exact Nat.le_refl _
  | recoveryDecision req ch =>
    unfold stepFixed at h
    cases hd : executeRecoveryDecisionFixed s req ctx ch with
    | error e => simp [hd, Except.map] at h
    | ok pair =>
      simp only [hd, Except.map] at h
      cases h
      unfold executeRecoveryDecisionFixed at hd
      dsimp only at hd
      split at hd
      · cases hd
      · split at hd
        · cases hd
        · cases hval : validateFastPayV3Recovery req.signedOrder.order ctx req.signedOrder.order.recovery.expiresAtHeight with
          | error e => simp [hval, bind, Except.bind] at hd
          | ok u =>
            simp only [hval, bind, Except.bind] at hd
            split at hd
            · cases hd
            · cases hfind : s.fences.find? (fun f => f.lockId == req.signedOrder.order.lockId && f.inputs == req.signedOrder.order.inputs) with
              | some ex =>
                simp only [hfind] at hd
                cases hd
                refine ⟨⟨[], by simp⟩, fun h => h, ?_⟩
                intro hnd
                refine ⟨hnd, ?_⟩
                intro o ho o' ho' hoid
                have heq := eq_of_mem_nodup_id hnd ho' ho hoid
                rw [heq]; exact Nat.le_refl _
              | none =>
                simp only [hfind] at hd
                cases hunf : ensureInputsUnfenced s req.signedOrder.order.inputs with
                | error e => simp [hunf] at hd
                | ok u1 =>
                  simp only [hunf] at hd
                  cases hfc : ensureFenceCapacity s ctx with
                  | error e => simp [hfc] at hd
                  | ok u2 =>
                    simp only [hfc] at hd
                    split at hd
                    · cases hd
                    · cases hrev : dedupBy (·.orderDigest) (s.reveals.filter (fun r => r.lockId == req.signedOrder.order.lockId)) with
                      | nil =>
                        simp only [hrev] at hd
                        split at hd
                        · cases hd
                        · cases hadm : validateOrderV3Admission s req.signedOrder ctx req.signedOrder.order.recovery.expiresAtHeight with
                          | error e => simp [hadm] at hd
                          | ok u3 =>
                            simp only [hadm] at hd
                            cases hd
                            refine ⟨⟨[makeCancelledFence req.signedOrder.order ch], rfl⟩, ?_, ?_⟩
                            · intro hdisj
                              exact fencesPairwiseDisjoint_append_one hdisj hunf
                            · intro hnd
                              refine ⟨?_, ?_⟩
                              · unfold NoDupObjectIds
                                rw [advanceObjectVersions_preserves_ids]
                                exact hnd
                              · intro o ho o' ho' hoid
                                exact advanceObjectVersions_mono hnd ho ho' hoid
                      | cons reveal rest =>
                        cases rest with
                        | cons r2 rs => simp [hrev] at hd
                        | nil =>
                          simp only [hrev] at hd
                          split at hd
                          · cases hd
                          · cases hpay : reveal.certificate.order.core.payload with
                            | transfer _ _ _ _ =>
                              simp only [hpay] at hd
                              have ⟨hf, hfinp, hunf', hnd_part⟩ := applyOwnedTransferCertV3At_safety hd
                              refine ⟨⟨[pair.2], hf⟩, ?_, ?_⟩
                              · intro hdisj
                                rw [hf]
                                exact fencesPairwiseDisjoint_append_one hdisj (by rw [hfinp]; exact hunf')
                              · intro hnd
                                have ⟨hnd', _, hmono⟩ := hnd_part hnd
                                exact ⟨hnd', hmono⟩
                            | unwrap _ _ _ _ _ _ =>
                              simp only [hpay] at hd
                              have ⟨hf, hfinp, hunf', hnd_part⟩ := applyOwnedUnwrapCertV3At_safety hd
                              refine ⟨⟨[pair.2], hf⟩, ?_, hnd_part⟩
                              intro hdisj
                              rw [hf]
                              exact fencesPairwiseDisjoint_append_one hdisj (by rw [hfinp]; exact hunf')

/-- **Fence Persistence (Single Step):** Once an `(id, version)` is fenced, it remains fenced forever. -/
theorem fenced_persistent_step
    {ctx : VerificationContext} {s s' : LedgerState} {op : FastPayOp} {ref : OwnedObjectRef}
    (hf : isRefFenced s ref = true)
    (hstep : stepFixed ctx s op = .ok s') :
    isRefFenced s' ref = true := by
  have ⟨⟨extra, hextra⟩, _, _⟩ := stepFixed_safety hstep
  rw [isRefFenced_iff] at hf ⊢
  rcases hf with ⟨f, hfm, hrin⟩
  exact ⟨f, by rw [hextra]; exact List.mem_append_left extra hfm, hrin⟩

/-- **Multi-Step Trace Safety Theorem:**
    Across ANY arbitrary finite trace `runTraceFixed ctx s ops = .ok s'`:
    1. Every previously fenced `(id, version)` remains fenced forever.
    2. `FencesPairwiseDisjoint` is preserved (no two distinct fences ever share an `(id, version)`).
    3. `NoDupObjectIds` is preserved. -/
theorem traceFixed_safety
    {ctx : VerificationContext} {s s' : LedgerState} {ops : List FastPayOp}
    (h : runTraceFixed ctx s ops = .ok s') :
    (∀ ref, isRefFenced s ref = true → isRefFenced s' ref = true) ∧
    (FencesPairwiseDisjoint s.fences → FencesPairwiseDisjoint s'.fences) ∧
    (NoDupObjectIds s.ownedObjects → NoDupObjectIds s'.ownedObjects) := by
  induction ops generalizing s with
  | nil =>
    cases h
    exact ⟨fun _ hf => hf, fun hd => hd, fun hnd => hnd⟩
  | cons op rest ih =>
    unfold runTraceFixed at h
    cases hstep : stepFixed ctx s op with
    | error e => simp [hstep, bind, Except.bind] at h
    | ok s1 =>
      simp only [hstep, bind, Except.bind] at h
      have ⟨_, hdisj1, hnd1⟩ := stepFixed_safety hstep
      have ⟨hpers2, hdisj2, hnd2⟩ := ih h
      exact ⟨fun ref hf => hpers2 ref (fenced_persistent_step hf hstep),
             fun hd => hdisj2 (hdisj1 hd),
             fun hnd => hnd2 (hnd1 hnd).1⟩

/-- **Fence Exclusivity (Unique Decision per `(object_id, version)`):**
    In any state satisfying `FencesPairwiseDisjoint s.fences` (including every state reachable
    from `LedgerState.empty`), if two fences `f1, f2 ∈ s.fences` both cover the same
    `(object_id, version)`, then `f1 = f2` (and hence `f1.decision = f2.decision`).
    In particular, a `Confirmed` fence and a `Cancelled` fence — or two conflicting `Confirmed`
    fences — can NEVER coexist for the same `(object_id, version)`. -/
theorem no_conflicting_fences_for_ref
    {s : LedgerState} {f1 f2 : VersionFenceV1} {ref : OwnedObjectRef}
    (hdisj : FencesPairwiseDisjoint s.fences)
    (hf1 : f1 ∈ s.fences) (hf2 : f2 ∈ s.fences)
    (hr1 : ref ∈ f1.inputs) (hr2 : ref ∈ f2.inputs) :
    f1 = f2 := by
  rw [List.mem_iff_getElem] at hf1 hf2
  rcases hf1 with ⟨i, hi, rfl⟩
  rcases hf2 with ⟨j, hj, rfl⟩
  by_cases hij : i = j
  · subst hij; rfl
  · exfalso
    have hno := hdisj i j hi hj hij
    have hov : inputsOverlap s.fences[i].inputs s.fences[j].inputs = true :=
      (inputsOverlap_iff _ _).mpr ⟨ref, hr1, hr2⟩
    rw [hov] at hno
    cases hno

/-- **No Double-Spend on Fenced Transfer Inputs:**
    Once any input `(id, version)` of a valid transfer certificate is fenced,
    `applyOwnedTransferCertV3` unconditionally rejects with `.error .versionFenced`. -/
theorem fenced_blocks_transfer_cert
    {s : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh k : Nat} {ref : OwnedObjectRef}
    {inputs : List OwnedObjectRef} {outputs : List OwnedOutputSpec} {fee nonce : Nat}
    (hpay : cert.order.core.payload = .transfer inputs outputs fee nonce)
    (hver : verifyCertificateV3 cert ctx vh = .ok k)
    (href : ref ∈ inputs)
    (hfenced : isRefFenced s ref = true) :
    applyOwnedTransferCertV3 s cert ctx vh = .error .versionFenced := by
  unfold applyOwnedTransferCertV3 applyOwnedTransferCertV3At
  simp only [hpay, hver, bind, Except.bind]
  have hany : inputs.any (isRefFenced s) = true := by
    rw [List.any_eq_true]
    exact ⟨ref, href, hfenced⟩
  simp [ensureInputsUnfenced, hany]

/-- **No Double-Spend on Fenced Unwrap Inputs:**
    Once any input `(id, version)` of a valid unwrap certificate is fenced,
    `applyOwnedUnwrapCertV3` unconditionally rejects with `.error .versionFenced`. -/
theorem fenced_blocks_unwrap_cert
    {s : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh k : Nat} {ref : OwnedObjectRef}
    {inputs : List OwnedObjectRef} {toAddr : AddrId} {amount asset fee nonce : Nat}
    (hpay : cert.order.core.payload = .unwrap inputs toAddr amount asset fee nonce)
    (hver : verifyCertificateV3 cert ctx vh = .ok k)
    (href : ref ∈ inputs)
    (hfenced : isRefFenced s ref = true) :
    applyOwnedUnwrapCertV3 s cert ctx vh = .error .versionFenced := by
  unfold applyOwnedUnwrapCertV3 applyOwnedUnwrapCertV3At
  simp only [hpay, hver, bind, Except.bind]
  have hany : inputs.any (isRefFenced s) = true := by
    rw [List.any_eq_true]
    exact ⟨ref, href, hfenced⟩
  simp [ensureInputsUnfenced, hany]

/-- **No Second Fence via Recovery Decision:**
    Once any input `(id, version)` of an authenticated decision request is fenced (and no
    identical `(lockId, inputs)` fence already exists for idempotent replay),
    `executeRecoveryDecisionFixed` unconditionally rejects with `.error .versionFenced`. -/
theorem fenced_blocks_new_decision
    {s : LedgerState} {req : RecoveryDecisionRequestV1} {ctx : VerificationContext}
    {ch : Nat} {ref : OwnedObjectRef}
    (hchPos : ch > 0)
    (hsub : req.submittedAtHeight = ch)
    (hge : ch ≥ req.signedOrder.order.recovery.recoveryClosesAtHeight)
    (hval : validateFastPayV3Recovery req.signedOrder.order ctx req.signedOrder.order.recovery.expiresAtHeight = .ok ())
    (hsig : ctx.verifyOwnerSig req.signedOrder.ownerPubkey req.signedOrder.order req.signedOrder.ownerSig = true)
    (hnoExisting : s.fences.find? (fun f => f.lockId == req.signedOrder.order.lockId && f.inputs == req.signedOrder.order.inputs) = none)
    (href : ref ∈ req.signedOrder.order.inputs)
    (hfenced : isRefFenced s ref = true) :
    executeRecoveryDecisionFixed s req ctx ch = .error .versionFenced := by
  unfold executeRecoveryDecisionFixed
  dsimp only
  have hne0 : ch ≠ 0 := by omega
  have hneEmpty : req.signedOrder.order.inputs.isEmpty = false := by
    cases hi : req.signedOrder.order.inputs
    · rw [hi] at href; cases href
    · rfl
  have hnotlt : ¬ (ch < req.signedOrder.order.recovery.recoveryClosesAtHeight) := by omega
  have hany : req.signedOrder.order.inputs.any (isRefFenced s) = true := by
    rw [List.any_eq_true]
    exact ⟨ref, href, hfenced⟩
  simp [hne0, hneEmpty, hsub, hnotlt, hval, hsig, hnoExisting, ensureInputsUnfenced, hany,
        bind, Except.bind]

/-- **No Replay of Confirmed Transfer Certificate:**
    Immediately after `applyOwnedTransferCertV3 s cert ctx vh = .ok (s', fence)`, every
    input is fenced in `s'`, so replaying `cert` (at any valid height `vh'`) returns
    `.error .versionFenced`. -/
theorem confirmed_transfer_blocks_replay
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh vh' k' : Nat} {fence : VersionFenceV1}
    {inputs : List OwnedObjectRef} {outputs : List OwnedOutputSpec} {fee nonce : Nat}
    (hpay : cert.order.core.payload = .transfer inputs outputs fee nonce)
    (hnonEmpty : inputs ≠ [])
    (happ : applyOwnedTransferCertV3 s cert ctx vh = .ok (s', fence))
    (hver' : verifyCertificateV3 cert ctx vh' = .ok k') :
    applyOwnedTransferCertV3 s' cert ctx vh' = .error .versionFenced := by
  have ⟨hf, hfinp, _, _⟩ := applyOwnedTransferCertV3At_safety happ
  cases hcons : inputs with
  | nil => exact absurd hcons hnonEmpty
  | cons ref rest =>
    have href : ref ∈ inputs := by rw [hcons]; exact List.Mem.head _
    have hfenced : isRefFenced s' ref = true := by
      rw [isRefFenced_iff]
      refine ⟨fence, ?_, ?_⟩
      · rw [hf]; exact List.mem_append_right _ (List.Mem.head _)
      · rw [hfinp]; simp [FastPayOrderV3.inputs, hpay, href]
    exact fenced_blocks_transfer_cert hpay hver' href hfenced

/-- **Cancelled Fence Strictly Advances Input Versions:**
    For every live object `o ∈ s.ownedObjects` matching an input `ref ∈ inputs`
    (`o.id = ref.id ∧ o.version = ref.version`), `advanceObjectVersions s.ownedObjects inputs`
    produces `{ o with version := o.version + 1 }` (strictly increasing version, unchanged owner/value). -/
theorem cancelled_fence_advances_version
    {objs : List OwnedObject} {inputs : List OwnedObjectRef}
    {o : OwnedObject} {ref : OwnedObjectRef}
    (ho : o ∈ objs) (href : ref ∈ inputs)
    (hid : o.id = ref.id) (hver : o.version = ref.version) :
    { o with version := o.version + 1 } ∈ advanceObjectVersions objs inputs := by
  unfold advanceObjectVersions
  rw [List.mem_map]
  refine ⟨o, ho, ?_⟩
  have hany : inputs.any (fun r => r.id == o.id && r.version == o.version) = true := by
    rw [List.any_eq_true]
    exact ⟨ref, href, by simp [hid, hver]⟩
  simp [hany]

end FastPayV3
