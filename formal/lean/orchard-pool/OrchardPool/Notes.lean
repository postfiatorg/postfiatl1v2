/-
  Hand-written Lean 4 model of shielded note minting, nullifier double-spend
  prevention, value conservation across spends with change notes, and turnstile
  pool-migration uniqueness from `crates/privacy/src/lib.rs`.

  This is a model, not verification of the Rust or Halo2/Orchard circuit code.
  See `README.md` for explicit scope limits.
-/

namespace OrchardPool

/-- Shielded note record modelling the value-accounting fields of `ShieldedNote`. -/
structure Note where
  noteId : Nat
  owner : String
  assetId : String
  value : Nat
  deriving DecidableEq, Repr

/-- Turnstile migration record `(noteId, targetPool)`. -/
structure Migration where
  noteId : Nat
  targetPool : String
  deriving DecidableEq, Repr

/-- Shielded pool state modelling `ShieldedState` in `crates/privacy/src/lib.rs`. -/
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

/-- Sum of values of all unspent (non-nullified) notes in `notes`. -/
def unspentBalance (nullifiers : List Nat) : List Note → Nat
  | [] => 0
  | n :: rest =>
    (if nullifiers.contains n.noteId then 0 else n.value) + unspentBalance nullifiers rest

/-- Pool well-formedness: all note IDs are strictly below `nextNoteId`, unique,
    and every note has positive value. -/
def PoolState.WellFormed (st : PoolState) : Prop :=
  (st.notes.map (·.noteId)).Nodup ∧
  (∀ n ∈ st.notes, n.noteId < st.nextNoteId ∧ n.value > 0) ∧
  (∀ nf ∈ st.nullifiers, nf < st.nextNoteId)

/-- Mint a new shielded note (`mint_debug_note_with_creator_for_chain`). -/
def mintNote (st : PoolState) (owner assetId : String) (value : Nat) : Option PoolState :=
  if value == 0 then
    none
  else
    let note : Note := { noteId := st.nextNoteId, owner := owner, assetId := assetId, value := value }
    some {
      st with
      notes := note :: st.notes
      nextNoteId := st.nextNoteId + 1
    }

/-- Spend an existing unspent note into a recipient note plus an optional change note
    (`spend_debug_note_for_chain`). -/
def spendNote (st : PoolState) (noteId : Nat) (to : String) (amount : Nat) : Option PoolState :=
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
        let recip : Note := {
          noteId := st.nextNoteId
          owner := to
          assetId := src.assetId
          value := amount
        }
        let change := src.value - amount
        if change > 0 then
          let chNote : Note := {
            noteId := st.nextNoteId + 1
            owner := src.owner
            assetId := src.assetId
            value := change
          }
          some {
            st with
            notes := chNote :: recip :: st.notes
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
    `crates/types/src/shielded_bridge_governance.rs`). -/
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
      rcases ih h with ⟨hm, heq⟩
      exact ⟨List.mem_cons_of_mem _ hm, heq⟩

private theorem unspentBalance_cons_nullifier
    (notes : List Note) (nfs : List Nat) (id : Nat) (src : Note)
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
      -- `hd.noteId = id` is not in `tl.map (·.noteId)`, so prepending `id` to `nfs`
      -- does not change `unspentBalance` on `tl`.
      have htl_eq : unspentBalance (hd.noteId :: nfs) tl = unspentBalance nfs tl := by
        clear ih hnotnf
        induction tl with
        | nil => rfl
        | cons x xs ih2 =>
          simp only [List.map_cons, List.mem_cons, not_or] at hnotmem
          simp only [unspentBalance, List.contains_cons]
          have hne : (hd.noteId == x.noteId) = false := beq_false_of_ne hnotmem.1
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
      have hbeqSym : (id == hd.noteId) = false := beq_false_of_ne (Ne.symm hid)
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

/-- Minting a positive-value note preserves `WellFormed` and increases total unspent
    pool balance by exactly `value`. -/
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
    have hval_pos : value > 0 := by simp only [beq_iff_eq] at hpos; omega
    have hnotmem : st.nextNoteId ∉ st.notes.map (·.noteId) := by
      intro hmem
      rcases List.mem_map.mp hmem with ⟨n, hn, heq⟩
      have := (hnotes n hn).1
      omega
    have hfresh_nf : st.nullifiers.contains st.nextNoteId = false :=
      contains_fresh_false st.nullifiers st.nextNoteId st.nextNoteId hnfs (Nat.le_refl _)
    refine ⟨⟨?_, ?_, ?_⟩, ?_⟩
    · simp [List.nodup_cons, hnotmem, hnd]
    · intro n hm
      simp only [List.mem_cons] at hm
      rcases hm with rfl | hold
      · dsimp only; exact ⟨by omega, hval_pos⟩
      · have := hnotes n hold; dsimp only; omega
    · intro nf hnf
      have := hnfs nf hnf; dsimp only; omega
    · simp only [unspentBalance, hfresh_nf, Bool.false_eq_true, ↓reduceIte]
      omega

/-- Main safety theorem: spending an unspent shielded note preserves `WellFormed`,
    nullifies `noteId`, and **strictly conserves total unspent pool value**
    (whether or not a change note is created). -/
theorem spendNote_preserves_wf_and_conserves_value
    (st st' : PoolState) (noteId : Nat) (to : String) (amount : Nat)
    (hwf : st.WellFormed)
    (h : spendNote st noteId to amount = some st') :
    st'.WellFormed ∧
    st'.nullifiers.contains noteId = true ∧
    unspentBalance st'.nullifiers st'.notes = unspentBalance st.nullifiers st.notes := by
  rcases hwf with ⟨hnd, hnotes, hnfs⟩
  unfold spendNote at h
  split at h
  · contradiction
  · rename_i hamt0
    have hamt_pos : amount > 0 := by simp only [beq_iff_eq] at hamt0; omega
    cases hfind : findNote st.notes noteId with
    | none => rw [hfind] at h; contradiction
    | some src =>
      rw [hfind] at h
      dsimp only at h
      rcases findNote_mem st.notes noteId src hfind with ⟨hsrc_mem, hsrc_id⟩
      have hsrc_lt : noteId < st.nextNoteId := by rw [← hsrc_id]; exact (hnotes src hsrc_mem).1
      split at h
      · contradiction
      · rename_i hnotnf_p
        have hnotnf : st.nullifiers.contains noteId = false := Bool.eq_false_iff.mpr hnotnf_p
        split at h
        · contradiction
        · rename_i hle
          have hcons := unspentBalance_cons_nullifier st.notes st.nullifiers noteId src hnd hfind hnotnf
          have hfresh0 : (noteId :: st.nullifiers).contains st.nextNoteId = false := by
            refine contains_fresh_false _ st.nextNoteId st.nextNoteId ?_ (Nat.le_refl _)
            intro nf hnf
            simp only [List.mem_cons] at hnf
            rcases hnf with rfl | hold
            · exact hsrc_lt
            · exact hnfs nf hold
          have hfresh1 : (noteId :: st.nullifiers).contains (st.nextNoteId + 1) = false := by
            refine contains_fresh_false _ st.nextNoteId (st.nextNoteId + 1) ?_ (by omega)
            intro nf hnf
            simp only [List.mem_cons] at hnf
            rcases hnf with rfl | hold
            · exact hsrc_lt
            · exact hnfs nf hold
          have hnotmem0 : st.nextNoteId ∉ st.notes.map (·.noteId) := by
            intro hm; rcases List.mem_map.mp hm with ⟨n, hn, heq⟩; have := (hnotes n hn).1; omega
          have hnotmem1 : st.nextNoteId + 1 ∉ st.notes.map (·.noteId) := by
            intro hm; rcases List.mem_map.mp hm with ⟨n, hn, heq⟩; have := (hnotes n hn).1; omega
          split at h
          · rename_i hchg
            injection h with hst'
            subst hst'
            refine ⟨⟨?_, ?_, ?_⟩, by simp, ?_⟩
            · simp only [List.map_cons, List.nodup_cons, List.mem_cons, not_or]
              exact ⟨⟨by omega, hnotmem1⟩, ⟨hnotmem0, hnd⟩⟩
            · intro n hm
              simp only [List.mem_cons] at hm
              rcases hm with rfl | rfl | hold
              · dsimp only; exact ⟨by omega, hchg⟩
              · dsimp only; exact ⟨by omega, hamt_pos⟩
              · have := hnotes n hold; dsimp only; omega
            · intro nf hnf
              simp only [List.mem_cons] at hnf
              rcases hnf with rfl | hold
              · dsimp only; omega
              · have := hnfs nf hold; dsimp only; omega
            · simp only [unspentBalance, hfresh1, hfresh0, Bool.false_eq_true, ↓reduceIte]
              omega
          · rename_i hnochg
            injection h with hst'
            subst hst'
            refine ⟨⟨?_, ?_, ?_⟩, by simp, ?_⟩
            · simp [List.nodup_cons, hnotmem0, hnd]
            · intro n hm
              simp only [List.mem_cons] at hm
              rcases hm with rfl | hold
              · dsimp only; exact ⟨by omega, hamt_pos⟩
              · have := hnotes n hold; dsimp only; omega
            · intro nf hnf
              simp only [List.mem_cons] at hnf
              rcases hnf with rfl | hold
              · dsimp only; omega
              · have := hnfs nf hold; dsimp only; omega
            · simp only [unspentBalance, hfresh0, Bool.false_eq_true, ↓reduceIte]
              omega

/-- Double-spend prevention: once `spendNote` succeeds for `noteId`, any subsequent
    spend of `noteId` is unconditionally rejected. -/
theorem spendNote_rejects_double_spend
    (st st' : PoolState) (noteId : Nat) (to1 to2 : String) (amt1 amt2 : Nat)
    (hwf : st.WellFormed)
    (h : spendNote st noteId to1 amt1 = some st') :
    spendNote st' noteId to2 amt2 = none := by
  have hnf := (spendNote_preserves_wf_and_conserves_value st st' noteId to1 amt1 hwf h).2.1
  unfold spendNote
  split
  · rfl
  · cases findNote st'.notes noteId with
    | none => rfl
    | some _ => simp [hnf]

/-- Duplicate turnstile migration and post-migration spend prevention: once a note
    is migrated via `migrateNote`, its `noteId` is nullified so an immediate repeat
    migration (even to another `targetPool`) or spend of the same note ID on `st'`
    is rejected. -/
theorem migrateNote_rejects_duplicate
    (st st' : PoolState) (noteId : Nat) (targetPool targetPool2 recipient : String) (amt : Nat)
    (h : migrateNote st noteId targetPool = some st') :
    migrateNote st' noteId targetPool2 = none ∧
    spendNote st' noteId recipient amt = none := by
  unfold migrateNote at h
  split at h
  · contradiction
  · cases hfind : findNote st.notes noteId with
    | none => rw [hfind] at h; contradiction
    | some _ =>
      rw [hfind] at h
      dsimp only at h
      split at h
      · contradiction
      · split at h
        · contradiction
        · injection h with hst'
          subst hst'
          constructor
          · unfold migrateNote
            split
            · rfl
            · simp [hfind]
          · unfold spendNote
            split
            · rfl
            · simp [hfind]

end OrchardPool
