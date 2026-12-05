/-
  Hand-written model of core account state, reserves, and total-balance
  accounting from `crates/execution/src/entrypoints.rs` and
  `crates/execution/src/fees_offer_planning.rs`.

  This is a model, not verification of the Rust code. See `README.md` for scope limits.
-/

namespace ExecutionLedger

/-- Maximum unsigned 64-bit integer (`u64::MAX`). -/
def maxU64 : Nat := 18446744073709551615

/-- Minimum native transfer fee (`MIN_TRANSFER_FEE`). -/
def minTransferFee : Nat := 1

/-- Base account reserve (`ACCOUNT_RESERVE`). -/
def accountReserve : Nat := 10

/-- State-expansion fee charged when creating a new recipient account (`TRANSFER_ACCOUNT_CREATION_FEE`). -/
def accountCreationFee : Nat := 10

/-- Historical reserved fee sink address exempt from account reserve (`FEE_COLLECTOR_ADDRESS`). -/
def feeCollectorAddress : String := "pffee000000000000000000000000000000000000"

/-- Required minimum reserve balance (`required_account_reserve`). -/
def requiredAccountReserve (address : String) : Nat :=
  if address == feeCollectorAddress then 0 else accountReserve

/-- Single account record modelling the native PFT fields of `postfiat_types::Account`. -/
structure Account where
  balance : Nat
  sequence : Nat
  boundKey : Option String
  deriving DecidableEq, Repr

/-- Finite ledger state with explicit burned-fee accumulator for supply conservation proofs. -/
structure Ledger where
  accounts : List (String × Account)
  burnedFees : Nat
  deriving DecidableEq, Repr

/-- No duplicate account addresses in `accounts`. -/
def AccountsNodup (accounts : List (String × Account)) : Prop :=
  (accounts.map Prod.fst).Nodup

/-- Well-formedness predicate for a `Ledger`. -/
def Ledger.WellFormed (l : Ledger) : Prop :=
  AccountsNodup l.accounts

/-- Look up an account by address. -/
def lookupAccount : List (String × Account) → String → Option Account
  | [], _ => none
  | (k, v) :: rest, addr => if k == addr then some v else lookupAccount rest addr

/-- Insert or replace an account by address, preserving key order. -/
def upsertAccount : List (String × Account) → String → Account → List (String × Account)
  | [], addr, acc => [(addr, acc)]
  | (k, v) :: rest, addr, acc =>
    if k == addr then (k, acc) :: rest else (k, v) :: upsertAccount rest addr acc

/-- Sum of native PFT balances across all ledger accounts. -/
def totalBalance : List (String × Account) → Nat
  | [] => 0
  | (_, acc) :: rest => acc.balance + totalBalance rest

/-- Total native supply tracked across all accounts plus cumulative burned fees. -/
def totalSupply (l : Ledger) : Nat :=
  totalBalance l.accounts + l.burnedFees

theorem lookupAccount_none_not_mem (accounts : List (String × Account)) (addr : String)
    (h : lookupAccount accounts addr = none) :
    addr ∉ accounts.map Prod.fst := by
  induction accounts with
  | nil => simp
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    simp only [lookupAccount] at h
    by_cases hk : k = addr
    · subst hk
      simp at h
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      rw [hbeq] at h
      simp only [List.map_cons, List.mem_cons, not_or]
      exact ⟨Ne.symm hk, ih h⟩

theorem upsertAccount_lookup_self (accounts : List (String × Account)) (addr : String) (acc : Account) :
    lookupAccount (upsertAccount accounts addr acc) addr = some acc := by
  induction accounts with
  | nil => simp [upsertAccount, lookupAccount]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = addr
    · subst hk
      simp [upsertAccount, lookupAccount]
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      simp [upsertAccount, lookupAccount, hbeq, ih]

theorem upsertAccount_lookup_other (accounts : List (String × Account)) (addr other : String) (acc : Account)
    (hne : other ≠ addr) :
    lookupAccount (upsertAccount accounts addr acc) other = lookupAccount accounts other := by
  induction accounts with
  | nil =>
    have hbeq : (addr == other) = false := beq_false_of_ne (Ne.symm hne)
    simp [upsertAccount, lookupAccount, hbeq]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = addr
    · subst hk
      have hbeq : (k == other) = false := beq_false_of_ne (Ne.symm hne)
      simp [upsertAccount, lookupAccount, hbeq]
    · have hbeqA : (k == addr) = false := beq_false_of_ne hk
      by_cases hko : k = other
      · subst hko
        simp [upsertAccount, lookupAccount, hbeqA]
      · have hbeqO : (k == other) = false := beq_false_of_ne hko
        simp [upsertAccount, lookupAccount, hbeqA, hbeqO, ih]

private theorem mem_map_fst_upsert (accounts : List (String × Account)) (addr x : String) (acc : Account) :
    x ∈ (upsertAccount accounts addr acc).map Prod.fst ↔ x = addr ∨ x ∈ accounts.map Prod.fst := by
  induction accounts with
  | nil => simp [upsertAccount]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = addr
    · subst hk
      simp [upsertAccount]
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      simp only [upsertAccount, hbeq, Bool.false_eq_true, ↓reduceIte, List.map_cons, List.mem_cons, ih]
      constructor
      · intro h
        rcases h with rfl | h1 | h2
        · exact Or.inr (Or.inl rfl)
        · exact Or.inl h1
        · exact Or.inr (Or.inr h2)
      · intro h
        rcases h with h1 | rfl | h2
        · exact Or.inr (Or.inl h1)
        · exact Or.inl rfl
        · exact Or.inr (Or.inr h2)

theorem upsertAccount_preserves_nodup (accounts : List (String × Account)) (addr : String) (acc : Account)
    (hnd : AccountsNodup accounts) :
    AccountsNodup (upsertAccount accounts addr acc) := by
  unfold AccountsNodup at *
  induction accounts with
  | nil => simp [upsertAccount]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    simp only [List.map_cons, List.nodup_cons] at hnd
    rcases hnd with ⟨hk_not_mem, htl_nd⟩
    by_cases hk : k = addr
    · subst hk
      simp [upsertAccount, List.nodup_cons, hk_not_mem, htl_nd]
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      simp only [upsertAccount, hbeq, Bool.false_eq_true, ↓reduceIte, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih htl_nd⟩
      intro hmem
      rw [mem_map_fst_upsert] at hmem
      rcases hmem with rfl | hmem_tl
      · exact hk rfl
      · exact hk_not_mem hmem_tl

theorem totalBalance_upsert_existing (accounts : List (String × Account)) (addr : String)
    (old acc : Account)
    (hnd : AccountsNodup accounts)
    (hlook : lookupAccount accounts addr = some old) :
    totalBalance (upsertAccount accounts addr acc) + old.balance =
      totalBalance accounts + acc.balance := by
  unfold AccountsNodup at hnd
  induction accounts with
  | nil => simp [lookupAccount] at hlook
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    simp only [List.map_cons, List.nodup_cons] at hnd
    rcases hnd with ⟨_, htl_nd⟩
    by_cases hk : k = addr
    · subst hk
      simp only [lookupAccount, beq_self_eq_true, ↓reduceIte, Option.some.injEq] at hlook
      subst hlook
      simp only [upsertAccount, beq_self_eq_true, ↓reduceIte, totalBalance]
      omega
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      simp only [lookupAccount, hbeq, Bool.false_eq_true, ↓reduceIte] at hlook
      simp only [upsertAccount, hbeq, Bool.false_eq_true, ↓reduceIte, totalBalance]
      have hrec := ih htl_nd hlook
      omega

theorem totalBalance_upsert_new (accounts : List (String × Account)) (addr : String) (acc : Account)
    (hlook : lookupAccount accounts addr = none) :
    totalBalance (upsertAccount accounts addr acc) = totalBalance accounts + acc.balance := by
  induction accounts with
  | nil =>
    simp [upsertAccount, totalBalance]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = addr
    · subst hk
      simp [lookupAccount] at hlook
    · have hbeq : (k == addr) = false := beq_false_of_ne hk
      simp only [lookupAccount, hbeq, Bool.false_eq_true, ↓reduceIte] at hlook
      simp only [upsertAccount, hbeq, Bool.false_eq_true, ↓reduceIte, totalBalance]
      have hrec := ih hlook
      omega

end ExecutionLedger
