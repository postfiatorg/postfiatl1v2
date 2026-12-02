/-
  Hand-written Lean 4 model of the **debug shielded pool only**
  (`mint_debug_note_with_creator_for_chain`, `spend_debug_note_for_chain`,
  `migrate_debug_note` in `crates/privacy/src/lib.rs`, gated to local/test/devnet
  chain IDs at `crates/proofs/src/lib.rs:186-199`).

  No Orchard pool state (`OrchardPoolState`,
  `crates/types/src/shielded_bridge_governance.rs:346`), Orchard nullifier set,
  Orchard value balance, or Halo2/Orchard circuit (`crates/privacy_orchard`) is
  modelled here.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace DebugShieldedPool

/-- A debug shielded note in `ShieldedState`. -/
structure Note where
  noteId : Nat
  owner : String
  assetId : String
  value : Nat
  deriving DecidableEq, Repr

/-- Turnstile migration record for a debug note leaving the debug shielded pool. -/
structure Migration where
  noteId : Nat
  targetPool : String
  deriving DecidableEq, Repr

/-- Debug shielded pool state modelling `ShieldedState` in `crates/privacy/src/lib.rs`. -/
structure PoolState where
  notes : List Note
  nullifiers : List Nat
  nextNoteId : Nat
  migrations : List Migration
  deriving DecidableEq, Repr

def PoolState.empty : PoolState := {
  notes := []
  nullifiers := []
  nextNoteId := 0
  migrations := []
}

/-- Look up a note by `noteId`. -/
def findNote : List Note → Nat → Option Note
  | [], _ => none
  | n :: rest, id => if n.noteId == id then some n else findNote rest id

/-- Sum of values of all unspent (non-nullified) notes in `notes` across all assets. -/
def unspentBalance (nullifiers : List Nat) : List Note → Nat
  | [] => 0
  | n :: rest =>
    (if nullifiers.contains n.noteId then 0 else n.value) + unspentBalance nullifiers rest

/-- Pool well-formedness: all note IDs are strictly below `nextNoteId`, unique,
    and every note has positive value; all recorded nullifiers are below `nextNoteId`. -/
def PoolState.WellFormed (st : PoolState) : Prop :=
  (st.notes.map (·.noteId)).Nodup ∧
  (∀ n ∈ st.notes, n.noteId < st.nextNoteId ∧ n.value > 0) ∧
  (∀ nf ∈ st.nullifiers, nf < st.nextNoteId)

/-- Mint a new debug shielded note (`mint_debug_note_with_creator_for_chain`). -/
def mintNote (st : PoolState) (owner assetId : String) (value : Nat) : Option PoolState :=
  if value == 0 then
    none
  else
    let newNote : Note := {
      noteId := st.nextNoteId
      owner := owner
      assetId := assetId
      value := value
    }
    some {
      st with
      notes := newNote :: st.notes
      nextNoteId := st.nextNoteId + 1
    }

/-- Spend an unspent debug shielded note (`spend_debug_note_for_chain`), producing a
    recipient note of `amount` and (if `src.value > amount`) a change note of
    `src.value - amount`. -/
def spendNote (st : PoolState) (noteId : Nat) (recipient : String) (amount : Nat) : Option PoolState :=
  if amount == 0 then
    none
  else
    match findNote st.notes noteId with
    | none => none
    | some src =>
      if st.nullifiers.contains noteId then
        none
      else if amount > src.value then
        none
      else
        let change := src.value - amount
        let recip : Note := {
          noteId := st.nextNoteId
          owner := recipient
          assetId := src.assetId
          value := amount
        }
        if change > 0 then
          let changeNote : Note := {
            noteId := st.nextNoteId + 1
            owner := src.owner
            assetId := src.assetId
            value := change
          }
          some {
            st with
            notes := changeNote :: recip :: st.notes
            nullifiers := noteId :: st.nullifiers
            nextNoteId := st.nextNoteId + 2
          }
        else
          some {
            st with
            notes := recip :: st.notes
            nullifiers := noteId :: st.nullifiers
            nextNoteId := st.nextNoteId + 1
          }

/-- Debug shielded pool identifier (`DEBUG_SHIELDED_POOL_ID` in
    `crates/types/src/shielded_bridge_governance.rs:254`). -/
def debugShieldedPoolId : String := "debug-shielded-pool-v1"

/-- Record a turnstile migration (`migrate_debug_note`), also nullifying `noteId`
    matching `state.nullifiers.push(nullifier)` in `crates/privacy/src/lib.rs:347`. -/
def migrateNote (st : PoolState) (noteId : Nat) (targetPool : String) : Option PoolState :=
  if targetPool == debugShieldedPoolId then
    none
  else
    match findNote st.notes noteId with
    | none => none
    | some _ =>
      if st.nullifiers.contains noteId then
        none
      else if st.migrations.contains { noteId := noteId, targetPool := targetPool } then
        none
      else
        some {
          st with
          nullifiers := noteId :: st.nullifiers
          migrations := { noteId := noteId, targetPool := targetPool } :: st.migrations
        }

/-- Single state transition of the debug shielded pool (mint, spend, or migrate). -/
inductive Step : PoolState → PoolState → Prop where
  | mint {st st' : PoolState} {owner assetId : String} {value : Nat}
      (h : mintNote st owner assetId value = some st') : Step st st'
  | spend {st st' : PoolState} {noteId : Nat} {recipient : String} {amount : Nat}
      (h : spendNote st noteId recipient amount = some st') : Step st st'
  | migrate {st st' : PoolState} {noteId : Nat} {targetPool : String}
      (h : migrateNote st noteId targetPool = some st') : Step st st'

/-- Reflexive-transitive reachability over debug shielded pool transitions. -/
inductive Reachable : PoolState → PoolState → Prop where
  | refl (st : PoolState) : Reachable st st
  | step {st₁ st₂ st₃ : PoolState}
      (hr : Reachable st₁ st₂) (hs : Step st₂ st₃) : Reachable st₁ st₃

theorem empty_pool_wf : PoolState.empty.WellFormed := by
  refine ⟨by simp [PoolState.empty], ?_, ?_⟩
  · intro n h; simp [PoolState.empty] at h
  · intro nf h; simp [PoolState.empty] at h

private theorem findNote_mem (notes : List Note) (id : Nat) (n : Note)
    (h : findNote notes id = some n) :
    n ∈ notes ∧ n.noteId = id := by
  induction notes with
  | nil => simp [findNote] at h
  | cons hd tl ih =>
    simp only [findNote] at h
    by_cases hid : hd.noteId = id
    · simp only [hid, beq_self_eq_true, ↓reduceIte, Option.some.injEq] at h
      subst h
      exact ⟨List.mem_cons_self, hid⟩
    · have hbeq : (hd.noteId == id) = false := beq_false_of_ne hid
      simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at h
      rcases ih h with ⟨hmem, heq⟩
      exact ⟨List.mem_cons_of_mem _ hmem, heq⟩

private theorem unspentBalance_cons_nullifier
    (nfs : List Nat) (notes : List Note) (id : Nat) (src : Note)
    (hnd : (notes.map (·.noteId)).Nodup)
    (hfind : findNote notes id = some src)
    (hnotnf : nfs.contains id = false) :
    unspentBalance (id :: nfs) notes + src.value = unspentBalance nfs notes := by
  induction notes with
  | nil => simp [findNote] at hfind
  | cons hd tl ih =>
    simp only [List.map_cons, List.nodup_cons] at hnd
    rcases hnd with ⟨hnotmem, htl_nd⟩
    simp only [findNote] at hfind
    by_cases hid : hd.noteId = id
    · simp only [hid, beq_self_eq_true, ↓reduceIte, Option.some.injEq] at hfind
      subst hfind
      have htl_eq : unspentBalance (hd.noteId :: nfs) tl = unspentBalance nfs tl := by
        clear ih hnotnf
        induction tl with
        | nil => rfl
        | cons x xs ih2 =>
          simp only [List.map_cons, List.mem_cons, not_or] at hnotmem
          simp only [unspentBalance, List.contains_cons]
          have hne' : (x.noteId == hd.noteId) = false := beq_false_of_ne (Ne.symm hnotmem.1)
          simp only [hne', Bool.false_or]
          have := ih2 hnotmem.2 (List.nodup_cons.mp htl_nd).2
          omega
      rw [← hid] at hnotnf ⊢
      simp only [unspentBalance, List.contains_cons, beq_self_eq_true, Bool.true_or, ↓reduceIte,
        hnotnf, Bool.false_eq_true, htl_eq]
      omega
    · have hbeq : (hd.noteId == id) = false := beq_false_of_ne hid
      simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hfind
      have hrec := ih htl_nd hfind
      simp only [unspentBalance]
      rw [List.contains_cons, hbeq]
      simp only [Bool.false_or]
      split
      · omega
      · omega

private theorem contains_fresh_false (nfs : List Nat) (bound k : Nat)
    (hbound : ∀ nf ∈ nfs, nf < bound) (hge : k ≥ bound) :
    nfs.contains k = false := by
  induction nfs with
  | nil => rfl
  | cons a tl ih =>
    have ha : a < bound := hbound a List.mem_cons_self
    have hne : (k == a) = false := beq_false_of_ne (by omega)
    have htl : tl.contains k = false := ih (fun nf hnf => hbound nf (List.mem_cons_of_mem _ hnf))
    rw [List.contains_cons, hne, htl]
    rfl

/-- Minting a positive-value debug note preserves `WellFormed` and increases total
    unspent pool balance by exactly `value`. -/
theorem mintNote_preserves_wf_and_adds_value
    (st st' : PoolState) (owner assetId : String) (value : Nat)
    (hwf : st.WellFormed)
    (h : mintNote st owner assetId value = some st') :
    st'.WellFormed ∧
    unspentBalance st'.nullifiers st'.notes = unspentBalance st.nullifiers st.notes + value := by
  rcases hwf with ⟨hnd, hnotes, hnfs⟩
  unfold mintNote at h
  split at h
  · contradiction
  · rename_i hpos
    injection h with hst'
    subst hst'
    simp only [beq_iff_eq] at hpos
    have hfresh : st.nullifiers.contains st.nextNoteId = false :=
      contains_fresh_false st.nullifiers st.nextNoteId st.nextNoteId hnfs (Nat.le_refl _)
    refine ⟨⟨?_, ?_, ?_⟩, ?_⟩
    · simp only [List.map_cons, List.nodup_cons]
      refine ⟨?_, hnd⟩
      intro hmem
      rw [List.mem_map] at hmem
      rcases hmem with ⟨n, hn, hnid⟩
      have := (hnotes n hn).1
      omega
    · intro n hn
      simp only [List.mem_cons] at hn
      rcases hn with rfl | hold
      · dsimp only; omega
      · have := hnotes n hold; dsimp only; omega
    · intro nf hnf
      have := hnfs nf hnf; dsimp only; omega
    · simp only [unspentBalance, hfresh, Bool.false_eq_true, ↓reduceIte]
      omega

/-- Spending an unspent debug note preserves `WellFormed`, adds `noteId` to
    `nullifiers`, and strictly conserves `unspentBalance`. -/
theorem spendNote_preserves_wf_and_conserves_value
    (st st' : PoolState) (noteId : Nat) (recipient : String) (amount : Nat)
    (hwf : st.WellFormed)
    (h : spendNote st noteId recipient amount = some st') :
    st'.WellFormed ∧
    st'.nullifiers.contains noteId = true ∧
    unspentBalance st'.nullifiers st'.notes = unspentBalance st.nullifiers st.notes := by
  rcases hwf with ⟨hnd, hnotes, hnfs⟩
  unfold spendNote at h
  split at h
  · contradiction
  · rename_i hamt
    cases hfind : findNote st.notes noteId with
    | none => rw [hfind] at h; contradiction
    | some src =>
      rw [hfind] at h
      dsimp only at h
      rcases findNote_mem st.notes noteId src hfind with ⟨hsrcMem, hsrcId⟩
      have hsrcBound := hnotes src hsrcMem
      split at h
      · contradiction
      · rename_i hnotnf
        have hnotnfF : st.nullifiers.contains noteId = false := Bool.eq_false_iff.mpr hnotnf
        split at h
        · contradiction
        · rename_i hle
          simp only [beq_iff_eq] at hamt
          have hsub := unspentBalance_cons_nullifier st.nullifiers st.notes noteId src hnd hfind hnotnfF
          have hnfNewBound : ∀ nf ∈ (noteId :: st.nullifiers), nf < st.nextNoteId := by
            intro nf hnf
            simp only [List.mem_cons] at hnf
            rcases hnf with rfl | hold
            · omega
            · exact hnfs nf hold
          split at h
          · rename_i hchg
            injection h with hst'
            subst hst'
            have hfr0 : (noteId :: st.nullifiers).contains st.nextNoteId = false :=
              contains_fresh_false _ st.nextNoteId st.nextNoteId hnfNewBound (Nat.le_refl _)
            have hfr1 : (noteId :: st.nullifiers).contains (st.nextNoteId + 1) = false :=
              contains_fresh_false _ st.nextNoteId (st.nextNoteId + 1) hnfNewBound (by omega)
            refine ⟨⟨?_, ?_, ?_⟩, by simp, ?_⟩
            · simp only [List.map_cons, List.nodup_cons, List.mem_cons, not_or]
              refine ⟨⟨by omega, ?_⟩, ⟨?_, hnd⟩⟩
              · intro hmem
                rw [List.mem_map] at hmem
                rcases hmem with ⟨n, hn, hnid⟩
                have := (hnotes n hn).1; omega
              · intro hmem
                rw [List.mem_map] at hmem
                rcases hmem with ⟨n, hn, hnid⟩
                have := (hnotes n hn).1; omega
            · intro n hn
              simp only [List.mem_cons] at hn
              rcases hn with rfl | rfl | hold
              · dsimp only; omega
              · dsimp only; omega
              · have := hnotes n hold; dsimp only; omega
            · intro nf hnf
              have := hnfNewBound nf hnf; dsimp only; omega
            · simp only [unspentBalance, hfr1, hfr0, Bool.false_eq_true, ↓reduceIte]
              omega
          · rename_i hnochg
            injection h with hst'
            subst hst'
            have hfr0 : (noteId :: st.nullifiers).contains st.nextNoteId = false :=
              contains_fresh_false _ st.nextNoteId st.nextNoteId hnfNewBound (Nat.le_refl _)
            refine ⟨⟨?_, ?_, ?_⟩, by simp, ?_⟩
            · simp only [List.map_cons, List.nodup_cons]
              refine ⟨?_, hnd⟩
              intro hmem
              rw [List.mem_map] at hmem
              rcases hmem with ⟨n, hn, hnid⟩
              have := (hnotes n hn).1; omega
            · intro n hn
              simp only [List.mem_cons] at hn
              rcases hn with rfl | hold
              · dsimp only; omega
              · have := hnotes n hold; dsimp only; omega
            · intro nf hnf
              have := hnfNewBound nf hnf; dsimp only; omega
            · simp only [unspentBalance, hfr0, Bool.false_eq_true, ↓reduceIte]
              omega

/-- Migrating an unspent debug note preserves `WellFormed`, nullifies `noteId`,
    and decreases `unspentBalance` by exactly the migrated note's value. -/
theorem migrateNote_preserves_wf_and_drops_value
    (st st' : PoolState) (noteId : Nat) (targetPool : String) (src : Note)
    (hwf : st.WellFormed)
    (hfind : findNote st.notes noteId = some src)
    (h : migrateNote st noteId targetPool = some st') :
    st'.WellFormed ∧
    st'.nullifiers.contains noteId = true ∧
    unspentBalance st'.nullifiers st'.notes + src.value = unspentBalance st.nullifiers st.notes := by
  rcases hwf with ⟨hnd, hnotes, hnfs⟩
  unfold migrateNote at h
  split at h
  · contradiction
  · rw [hfind] at h
    dsimp only at h
    rcases findNote_mem st.notes noteId src hfind with ⟨hsrcMem, hsrcId⟩
    have hsrcBound := hnotes src hsrcMem
    split at h
    · contradiction
    · rename_i hnotnf
      have hnotnfF : st.nullifiers.contains noteId = false := Bool.eq_false_iff.mpr hnotnf
      split at h
      · contradiction
      · injection h with hst'
        subst hst'
        have hsub := unspentBalance_cons_nullifier st.nullifiers st.notes noteId src hnd hfind hnotnfF
        refine ⟨⟨hnd, hnotes, ?_⟩, by simp, hsub⟩
        intro nf hnf
        simp only [List.mem_cons] at hnf
        rcases hnf with rfl | hold
        · dsimp only; omega
        · exact hnfs nf hold

/-- Every single step (`mintNote`, `spendNote`, `migrateNote`) preserves `WellFormed`. -/
theorem step_preserves_wf {st st' : PoolState} (hwf : st.WellFormed) (hs : Step st st') :
    st'.WellFormed := by
  cases hs with
  | mint h => exact (mintNote_preserves_wf_and_adds_value _ _ _ _ _ hwf h).1
  | spend h => exact (spendNote_preserves_wf_and_conserves_value _ _ _ _ _ hwf h).1
  | migrate h =>
    rename_i noteId targetPool
    have hsome : ∃ src, findNote st.notes noteId = some src := by
      unfold migrateNote at h
      split at h
      · contradiction
      · cases hfn : findNote st.notes noteId with
        | none => rw [hfn] at h; contradiction
        | some src => exact ⟨src, rfl⟩
    rcases hsome with ⟨src, hfn⟩
    exact (migrateNote_preserves_wf_and_drops_value _ _ _ _ src hwf hfn h).1

/-- Every reachable state from a well-formed state remains `WellFormed`. -/
theorem reachable_preserves_wf {st st' : PoolState} (hwf : st.WellFormed) (hr : Reachable st st') :
    st'.WellFormed := by
  induction hr with
  | refl => exact hwf
  | step _ hs ih => exact step_preserves_wf ih hs

/-- Nullifiers are append-only: any `nf` present in `st.nullifiers` remains present
    after any single `Step`. -/
theorem step_nullifiers_mono {st st' : PoolState} (hs : Step st st') (nf : Nat)
    (hmem : st.nullifiers.contains nf = true) :
    st'.nullifiers.contains nf = true := by
  cases hs with
  | mint h =>
    unfold mintNote at h
    split at h
    · contradiction
    · injection h with hst'; subst hst'; exact hmem
  | spend h =>
    unfold spendNote at h
    split at h
    · contradiction
    · cases hfn : findNote st.notes _ with
      | none => rw [hfn] at h; contradiction
      | some src =>
        rw [hfn] at h; dsimp only at h
        split at h
        · contradiction
        · split at h
          · contradiction
          · split at h
            · injection h with hst'; subst hst'
              simp only [List.contains_cons, hmem, Bool.or_true]
            · injection h with hst'; subst hst'
              simp only [List.contains_cons, hmem, Bool.or_true]
  | migrate h =>
    unfold migrateNote at h
    split at h
    · contradiction
    · cases hfn : findNote st.notes _ with
      | none => rw [hfn] at h; contradiction
      | some _ =>
        rw [hfn] at h; dsimp only at h
        split at h
        · contradiction
        · split at h
          · contradiction
          · injection h with hst'; subst hst'
            simp only [List.contains_cons, hmem, Bool.or_true]

/-- Nullifier monotonicity across arbitrary reachable sequences of transitions. -/
theorem reachable_nullifiers_mono {st st' : PoolState} (hr : Reachable st st') (nf : Nat)
    (hmem : st.nullifiers.contains nf = true) :
    st'.nullifiers.contains nf = true := by
  induction hr with
  | refl => exact hmem
  | step _ hs ih => exact step_nullifiers_mono hs nf ih

/-- Trace-level double-spend and post-spend migration prevention: once `noteId` is
    spent, EVERY reachable state `st₂` rejects any further spend or migration of `noteId`. -/
theorem spendNote_rejects_reuse_reachable
    (st st₁ st₂ : PoolState) (noteId : Nat) (r1 r2 targetPool : String) (a1 a2 : Nat)
    (hwf : st.WellFormed)
    (h : spendNote st noteId r1 a1 = some st₁)
    (hr : Reachable st₁ st₂) :
    spendNote st₂ noteId r2 a2 = none ∧
    migrateNote st₂ noteId targetPool = none := by
  have hnf1 : st₁.nullifiers.contains noteId = true :=
    (spendNote_preserves_wf_and_conserves_value st st₁ noteId r1 a1 hwf h).2.1
  have hnf2 : st₂.nullifiers.contains noteId = true :=
    reachable_nullifiers_mono hr noteId hnf1
  constructor
  · unfold spendNote
    split
    · rfl
    · cases findNote st₂.notes noteId with
      | none => rfl
      | some _ => simp [hnf2]
  · unfold migrateNote
    split
    · rfl
    · cases findNote st₂.notes noteId with
      | none => rfl
      | some _ => simp [hnf2]

/-- Trace-level post-migration replay and spend prevention: once `noteId` is migrated,
    its nullifier is permanently recorded so EVERY reachable state `st₂` rejects any
    further migration (to any target pool) or spend of `noteId`. -/
theorem migrateNote_rejects_reuse_reachable
    (st st₁ st₂ : PoolState) (noteId : Nat) (targetPool targetPool2 recipient : String) (amt : Nat)
    (h : migrateNote st noteId targetPool = some st₁)
    (hr : Reachable st₁ st₂) :
    migrateNote st₂ noteId targetPool2 = none ∧
    spendNote st₂ noteId recipient amt = none := by
  have hnf1 : st₁.nullifiers.contains noteId = true := by
    unfold migrateNote at h
    split at h
    · contradiction
    · cases hfn : findNote st.notes noteId with
      | none => rw [hfn] at h; contradiction
      | some _ =>
        rw [hfn] at h; dsimp only at h
        split at h
        · contradiction
        · split at h
          · contradiction
          · injection h with hst'; subst hst'; simp
  have hnf2 : st₂.nullifiers.contains noteId = true :=
    reachable_nullifiers_mono hr noteId hnf1
  constructor
  · unfold migrateNote
    split
    · rfl
    · cases findNote st₂.notes noteId with
      | none => rfl
      | some _ => simp [hnf2]
  · unfold spendNote
    split
    · rfl
    · cases findNote st₂.notes noteId with
      | none => rfl
      | some _ => simp [hnf2]

end DebugShieldedPool
