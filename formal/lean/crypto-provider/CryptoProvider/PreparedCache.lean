/-
  Hand-written model of ML-DSA-65 signature domain contexts and the bounded FIFO
  prepared-public-key cache (`MlDsa65PreparedCache`, `prepared_ml_dsa_65_verify`,
  `ml_dsa_65_verify_arrays_reference`) from `crates/crypto_provider/src/lib.rs`.

  Proves that all four signing contexts are pairwise distinct, that FIFO
  insertion/eviction preserves cache capacity (<= 64) and key-validity sound
  bindings, and that cached prepared-key verification returns the exact same
  boolean as the uncached reference verification path on every input.

  This is a model, not verification of the Rust or FIPS 204 code. See `README.md`.
-/

namespace CryptoProvider

/-- FIFO prepared-key cache capacity (`ML_DSA_65_PREPARED_CACHE_CAPACITY`). -/
def preparedCacheCapacity : Nat := 64

/-- The four ML-DSA-65 signing contexts defined in `crates/crypto_provider/src/lib.rs:19-22`
    (about 25 additional signing contexts live in `crates/node`, `crates/ordering_fast`,
    and `crates/types/src/fastswap_types.rs` and are not modelled here). -/
def txSignatureContext : String := "postfiat-l1-v2/tx/v1"
def blockCertificateSignatureContext : String := "postfiat-l1-v2/block-certificate/v1"
def bridgeWitnessSignatureContext : String := "postfiat-l1-v2/bridge-witness/v1"
def admissionReceiptSignatureContext : String := "postfiat-l1-v2/admission-receipt/v1"

/-- All four signature contexts as a list. -/
def allSignatureContexts : List String := [
  txSignatureContext,
  blockCertificateSignatureContext,
  bridgeWitnessSignatureContext,
  admissionReceiptSignatureContext
]

/-- All four ML-DSA-65 signing contexts are pairwise distinct. -/
theorem signature_contexts_pairwise_distinct : allSignatureContexts.Nodup := by
  decide

/-- Abstract cryptographic verifier interface matching `fips204::ml_dsa_65::PublicKey`. -/
structure MlDsaOracle (RawKey PreparedKey : Type) where
  parseKey : RawKey → Option PreparedKey
  verifyPrepared : PreparedKey → List UInt8 → List UInt8 → String → Bool

/-- Reference uncached verification path (`ml_dsa_65_verify_arrays_reference`). -/
def referenceVerify {RawKey PreparedKey : Type}
    (oracle : MlDsaOracle RawKey PreparedKey)
    (pk : RawKey) (msg sig : List UInt8) (ctx : String) : Bool :=
  match oracle.parseKey pk with
  | none => false
  | some prepared => oracle.verifyPrepared prepared msg sig ctx

/-- FIFO prepared-key cache (`MlDsa65PreparedCache`) storing `(rawKey, preparedKey)`
    pairs ordered oldest-first so head eviction matches `VecDeque::pop_front`. -/
structure PreparedCache (RawKey PreparedKey : Type) where
  entries : List (RawKey × PreparedKey)

/-- Empty cache (`MlDsa65PreparedCache::new`). -/
def PreparedCache.empty {RawKey PreparedKey : Type} : PreparedCache RawKey PreparedKey :=
  { entries := [] }

/-- Look up a prepared key by raw key bytes. -/
def lookupPrepared {RawKey PreparedKey : Type} [DecidableEq RawKey] :
    List (RawKey × PreparedKey) → RawKey → Option PreparedKey
  | [], _ => none
  | (k, v) :: rest, target => if k == target then some v else lookupPrepared rest target

/-- Cache soundness invariant: every entry matches `oracle.parseKey`, keys are unique,
    and occupancy never exceeds `preparedCacheCapacity` (64). -/
def PreparedCache.Sound {RawKey PreparedKey : Type}
    (oracle : MlDsaOracle RawKey PreparedKey)
    (c : PreparedCache RawKey PreparedKey) : Prop :=
  c.entries.length ≤ preparedCacheCapacity ∧
  (c.entries.map Prod.fst).Nodup ∧
  ∀ k v, (k, v) ∈ c.entries → oracle.parseKey k = some v

/-- Prepare and cache a key with FIFO eviction at capacity 64 (`MlDsa65PreparedCache::prepare`). -/
def prepareKey {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (oracle : MlDsaOracle RawKey PreparedKey)
    (c : PreparedCache RawKey PreparedKey)
    (pk : RawKey) : PreparedCache RawKey PreparedKey × Option PreparedKey :=
  match lookupPrepared c.entries pk with
  | some prepared => (c, some prepared)
  | none =>
    match oracle.parseKey pk with
    | none => (c, none)
    | some prepared =>
      let trimmed :=
        if c.entries.length ≥ preparedCacheCapacity then
          c.entries.tail
        else
          c.entries
      ({ entries := trimmed ++ [(pk, prepared)] }, some prepared)

/-- Guest-accelerated verification path (`prepared_ml_dsa_65_verify`). -/
def preparedVerify {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (oracle : MlDsaOracle RawKey PreparedKey)
    (c : PreparedCache RawKey PreparedKey)
    (pk : RawKey) (msg sig : List UInt8) (ctx : String) :
    PreparedCache RawKey PreparedKey × Bool :=
  let (c', optPrepared) := prepareKey oracle c pk
  match optPrepared with
  | none => (c', false)
  | some prepared => (c', oracle.verifyPrepared prepared msg sig ctx)

theorem empty_cache_sound {RawKey PreparedKey : Type}
    (oracle : MlDsaOracle RawKey PreparedKey) :
    (PreparedCache.empty : PreparedCache RawKey PreparedKey).Sound oracle := by
  refine ⟨by simp [PreparedCache.empty, preparedCacheCapacity], by simp [PreparedCache.empty], ?_⟩
  intro k v hmem
  simp [PreparedCache.empty] at hmem

private theorem lookupPrepared_mem {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (xs : List (RawKey × PreparedKey)) (k : RawKey) (v : PreparedKey)
    (h : lookupPrepared xs k = some v) :
    (k, v) ∈ xs := by
  induction xs with
  | nil => simp [lookupPrepared] at h
  | cons hd tl ih =>
    rcases hd with ⟨k0, v0⟩
    simp only [lookupPrepared] at h
    by_cases hk : k0 = k
    · subst hk
      simp only [beq_self_eq_true, ↓reduceIte, Option.some.injEq] at h
      subst h
      exact List.mem_cons_self
    · have hbeq : (k0 == k) = false := beq_false_of_ne hk
      simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at h
      exact List.mem_cons_of_mem _ (ih h)

private theorem lookupPrepared_none_not_mem {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (xs : List (RawKey × PreparedKey)) (k : RawKey)
    (h : lookupPrepared xs k = none) :
    k ∉ xs.map Prod.fst := by
  induction xs with
  | nil => simp
  | cons hd tl ih =>
    rcases hd with ⟨k0, v0⟩
    simp only [lookupPrepared] at h
    by_cases hk : k0 = k
    · subst hk
      simp at h
    · have hbeq : (k0 == k) = false := beq_false_of_ne hk
      simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at h
      simp only [List.map_cons, List.mem_cons, not_or]
      exact ⟨Ne.symm hk, ih h⟩

private theorem nodup_tail {α : Type} (xs : List α) (h : xs.Nodup) : xs.tail.Nodup := by
  cases xs with
  | nil => simp
  | cons _ tl => exact (List.nodup_cons.mp h).2

private theorem mem_tail_subset {α : Type} {x : α} {xs : List α} (h : x ∈ xs.tail) : x ∈ xs := by
  cases xs with
  | nil => simp at h
  | cons _ tl => exact List.mem_cons_of_mem _ h

private theorem nodup_append_singleton {α : Type} (xs : List α) (a : α)
    (hnd : xs.Nodup) (hnot : a ∉ xs) :
    (xs ++ [a]).Nodup := by
  induction xs with
  | nil => simp
  | cons x tl ih =>
    rw [List.nodup_cons] at hnd
    simp only [List.mem_cons, not_or] at hnot
    simp only [List.cons_append, List.nodup_cons, List.mem_append, List.mem_singleton, not_or]
    exact ⟨⟨hnd.1, Ne.symm hnot.1⟩, ih hnd.2 hnot.2⟩

/-- `prepareKey` preserves the cache soundness invariant (capacity <= 64, unique keys,
    and every cached entry matches `oracle.parseKey`). -/
theorem prepareKey_preserves_sound {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (oracle : MlDsaOracle RawKey PreparedKey)
    (c : PreparedCache RawKey PreparedKey) (pk : RawKey)
    (hsound : c.Sound oracle) :
    (prepareKey oracle c pk).1.Sound oracle := by
  rcases hsound with ⟨hlen, hnd, hvalid⟩
  unfold prepareKey
  cases hlook : lookupPrepared c.entries pk with
  | some p => exact ⟨hlen, hnd, hvalid⟩
  | none =>
    cases hparse : oracle.parseKey pk with
    | none => exact ⟨hlen, hnd, hvalid⟩
    | some p =>
      dsimp only
      have hnotmem : pk ∉ c.entries.map Prod.fst := lookupPrepared_none_not_mem c.entries pk hlook
      split
      · rename_i hge
        have hpos : c.entries.length > 0 := by unfold preparedCacheCapacity at *; omega
        have htail_len : c.entries.tail.length + 1 = c.entries.length := by
          cases hce : c.entries with
          | nil => rw [hce] at hpos; simp at hpos
          | cons _ _ => simp
        refine ⟨?_, ?_, ?_⟩
        · simp only [List.length_append, List.length_singleton]
          omega
        · rw [List.map_append, List.map_singleton]
          have htail_map : (c.entries.tail.map Prod.fst) = (c.entries.map Prod.fst).tail := by
            cases c.entries <;> rfl
          rw [htail_map]
          refine nodup_append_singleton _ pk (nodup_tail _ hnd) ?_
          intro hmem
          exact hnotmem (mem_tail_subset hmem)
        · intro k v hmem
          simp only [List.mem_append, List.mem_singleton, Prod.mk.injEq] at hmem
          rcases hmem with hmem_t | ⟨rfl, rfl⟩
          · exact hvalid k v (mem_tail_subset hmem_t)
          · exact hparse
      · rename_i hlt
        refine ⟨?_, ?_, ?_⟩
        · simp only [List.length_append, List.length_singleton]
          omega
        · rw [List.map_append, List.map_singleton]
          exact nodup_append_singleton _ pk hnd hnotmem
        · intro k v hmem
          simp only [List.mem_append, List.mem_singleton, Prod.mk.injEq] at hmem
          rcases hmem with hmem_c | ⟨rfl, rfl⟩
          · exact hvalid k v hmem_c
          · exact hparse

/-- Main equivalence theorem: on every sound cache state, guest-accelerated
    `preparedVerify` returns the exact same boolean as uncached `referenceVerify`,
    and leaves the cache sound. -/
theorem preparedVerify_eq_reference {RawKey PreparedKey : Type} [DecidableEq RawKey]
    (oracle : MlDsaOracle RawKey PreparedKey)
    (c : PreparedCache RawKey PreparedKey)
    (pk : RawKey) (msg sig : List UInt8) (ctx : String)
    (hsound : c.Sound oracle) :
    (preparedVerify oracle c pk msg sig ctx).2 = referenceVerify oracle pk msg sig ctx ∧
    (preparedVerify oracle c pk msg sig ctx).1.Sound oracle := by
  have hpres := prepareKey_preserves_sound oracle c pk hsound
  rcases hsound with ⟨_, _, hvalid⟩
  unfold preparedVerify referenceVerify prepareKey at *
  cases hlook : lookupPrepared c.entries pk with
  | some p =>
    have hmem := lookupPrepared_mem c.entries pk p hlook
    have hparse := hvalid pk p hmem
    simp [hlook, hparse] at hpres ⊢
    exact hpres
  | none =>
    cases hparse : oracle.parseKey pk with
    | none =>
      simp [hlook, hparse] at hpres ⊢
      exact hpres
    | some p =>
      simp [hlook, hparse] at hpres ⊢
      exact hpres

end CryptoProvider
