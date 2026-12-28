/-!
Solana anchor activation and ingress gates. One ledger per stable source domain, across
profile revisions. Keys are ordered compressed byte strings represented by
big-endian naturals. Pairing checks and commitment openings are external inputs.
-/
namespace BridgeFinality.GovernedIngress

structure Validator where
  key : Nat
  stake : Nat
  pop : Nat

def anchor (verify : Nat → Nat → Bool) (opensSet opensTable : Bool)
    (total : Nat) (vs : List Validator) : Bool :=
  decide (0 < vs.length ∧ vs.length ≤ 2000 ∧ (vs.map Validator.key).Nodup ∧
    vs.Pairwise (fun a b => a.stake > b.stake ∨ (a.stake = b.stake ∧ a.key < b.key)) ∧
    (vs.map Validator.stake).sum ≤ total) &&
  vs.all (fun v => decide (0 < v.stake) && verify v.key v.pop) && opensSet && opensTable

theorem anchor_authenticated {verify : Nat → Nat → Bool} {a b : Bool} {n : Nat}
    {vs : List Validator} (h : anchor verify a b n vs = true) :
    (vs.map Validator.key).Nodup ∧
    vs.Pairwise (fun x y => x.stake > y.stake ∨ (x.stake = y.stake ∧ x.key < y.key)) ∧
    (∀ v ∈ vs, 0 < v.stake ∧ verify v.key v.pop = true) ∧
    (vs.map Validator.stake).sum ≤ n ∧ a = true ∧ b = true := by
  simp [anchor, List.all_eq_true] at h
  obtain ⟨⟨⟨⟨_, _, keys, ranks, stake⟩, pops⟩, ha⟩, hb⟩ := h
  exact ⟨keys, ranks, pops, stake, ha, hb⟩

structure Policy where
  cumulative : Nat
  rolling : Nat
  window : Nat

def valid (p : Policy) : Bool :=
  decide (0 < p.rolling ∧ p.rolling ≤ p.cumulative ∧ p.cumulative ≤ 500000000 ∧ 0 < p.window)

structure Deposit where
  id : Nat
  atoms : Nat
  expiry : Option Nat

structure Leaf where
  id : Nat
  expiry : Nat
  height : Nat
  deriving DecidableEq

structure State where
  receipts : List (Nat × Deposit) := []
  excluded : List Leaf := []

def ids (s : State) := s.receipts.map (fun r => r.2.id)
def gross (s : State) := (s.receipts.map (fun r => r.2.atoms)).sum
def recent (s : State) (height window : Nat) :=
  gross { s with receipts := s.receipts.filter (fun r => height - r.1 < window) }

-- All guards precede settlement. A rejected batch leaves the caller's ledger intact.
def credit (p : Policy) (s : State) (height : Nat) (batch : List Deposit) : Except String State :=
  let next := { s with receipts := s.receipts ++ batch.map (height, ·) }
  if !valid p || batch.isEmpty then .error "invalid"
  else if ¬ (ids next).Nodup then .error "duplicate_solana_deposit"
  else if batch.any (fun d => s.excluded.any (·.id == d.id)) then .error "solana_deposit_excluded"
  else if batch.any (fun d => d.expiry.any (height ≥ ·)) then .error "solana_deposit_expired"
  else if s.receipts.any (·.1 > height) || gross next > 18446744073709551615 then
    .error "solana_mint_overflow"
  else if gross next > p.cumulative then .error "solana_mint_cap"
  else if recent next height p.window > p.rolling then .error "solana_mint_rate"
  else .ok next

-- After profile, exit-root activation and receipt preimage checks.
def exclude (s : State) (l : Leaf) : Except String State :=
  if l.expiry = 0 ∨ l.height < l.expiry then .error "invalid_solana_exclusion"
  else if l.id ∈ ids s ∨ l.id ∈ s.excluded.map Leaf.id then .error "solana_deposit_consumed"
  else .ok { s with excluded := l :: s.excluded }

def Safe (s : State) : Prop :=
  (ids s).Nodup ∧ (s.excluded.map Leaf.id).Nodup ∧
  ∀ l ∈ s.excluded, l.id ∉ ids s ∧ 0 < l.expiry ∧ l.expiry ≤ l.height

theorem credit_spec {p s h batch t} (ok : credit p s h batch = .ok t) :
    t.excluded = s.excluded ∧ ids t = ids s ++ batch.map Deposit.id ∧
    (ids t).Nodup ∧ gross t ≤ p.cumulative ∧ recent t h p.window ≤ p.rolling ∧
    (∀ d ∈ batch, (∀ l ∈ s.excluded, l.id ≠ d.id) ∧ d.expiry.any (h ≥ ·) = false) := by
  unfold credit at ok
  dsimp only at ok
  repeat first | split at ok | contradiction
  cases ok
  simp_all [ids, List.map_map, Function.comp_def, List.any_eq_false]

theorem no_overmint {p s h batch t} (ok : credit p s h batch = .ok t) :
    gross t ≤ p.cumulative ∧ recent t h p.window ≤ p.rolling := by
  have spec := credit_spec ok
  exact ⟨spec.2.2.2.1, spec.2.2.2.2.1⟩

theorem credit_before_expiry {p s h batch t d deadline} (ok : credit p s h batch = .ok t)
    (member : d ∈ batch) (timed : d.expiry = some deadline) : h < deadline := by
  have live := ((credit_spec ok).2.2.2.2.2 d member).2
  simpa [timed] using live

inductive Reachable : State → Prop where
  | initial : Reachable {}
  | mint {p s h batch t} : Reachable s → credit p s h batch = .ok t → Reachable t
  | retire {s l t} : Reachable s → exclude s l = .ok t → Reachable t

theorem safe_reachable {s} (r : Reachable s) : Safe s := by
  induction r with
  | initial => simp [Safe, ids]
  | mint _ ok ih =>
    obtain ⟨he, hi, hn, _, _, fresh⟩ := credit_spec ok
    refine ⟨hn, he.symm ▸ ih.2.1, ?_⟩
    rw [he, hi]
    intro l hl
    obtain ⟨old, bounds⟩ := ih.2.2 l hl
    refine ⟨?_, bounds⟩
    simp only [List.mem_append, List.mem_map]
    rintro (bad | ⟨d, hd, eq⟩)
    · exact old bad
    · exact (fresh d hd).1 l hl eq.symm
  | retire _ ok ih =>
    unfold exclude at ok
    split at ok <;> try contradiction
    split at ok <;> try contradiction
    cases ok
    obtain ⟨keys, leaves, disjoint⟩ := ih
    rename_i expired unused
    simp only [not_or] at unused
    refine ⟨keys, List.nodup_cons.mpr ⟨unused.2, leaves⟩, ?_⟩
    intro x hx
    rcases List.mem_cons.mp hx with rfl | old
    · exact ⟨unused.1, by omega, by omega⟩
    · exact disjoint x old

theorem no_duplicate_credit {s} (r : Reachable s) : (ids s).Nodup :=
  (safe_reachable r).1

-- The proof path must open the voted root at the exclusion height. The
-- checkpoint verifier supplies the genesis, prior block and starting committee.
structure Pins where
  genesis : Nat
  prior : Nat
  committee : Nat
  deriving DecidableEq

def refund (s : State) (pins start : Pins) (finality path : Bool)
    (height : Nat) (expected proven : Leaf) : Bool :=
  finality && decide (pins = start) && path && decide (expected = proven ∧
    proven.height = height ∧ proven ∈ s.excluded)

theorem refund_excludes_credit {s pins start finality path h expected proven}
    (r : Reachable s) (ok : refund s pins start finality path h expected proven = true) :
    expected.id ∉ ids s ∧ 0 < expected.expiry ∧ expected.expiry ≤ h ∧
    pins = start ∧ finality = true ∧ path = true := by
  simp [refund] at ok
  obtain ⟨⟨⟨hf, hp⟩, hm⟩, rfl, rfl, mem⟩ := ok
  obtain ⟨fresh, pos, bound⟩ := (safe_reachable r).2.2 _ mem
  exact ⟨fresh, pos, bound, hp, hf, hm⟩

-- Governance authenticates the VoteStateV4 snapshot. Mainnet genesis equality,
-- subgroup checks and commitment openings are external inputs, as are pairings
-- for explicit proofs. The unused pop field is ignored only in this branch.
def registeredAnchor (mainnet hasExplicitProofs : Bool) (validKey : Nat → Bool)
    (opensSet opensTable : Bool) (total : Nat) (vs : List Validator) : Bool :=
  mainnet && !hasExplicitProofs && decide ((vs.map Validator.stake).sum = total) &&
    anchor (fun key _ => validKey key) opensSet opensTable total vs

theorem registered_anchor_authenticated {m p a b : Bool} {validKey : Nat → Bool}
    {n : Nat} {vs : List Validator} (h : registeredAnchor m p validKey a b n vs = true) :
    m = true ∧ p = false ∧ (vs.map Validator.stake).sum = n ∧
    (vs.map Validator.key).Nodup ∧
    vs.Pairwise (fun x y => x.stake > y.stake ∨ (x.stake = y.stake ∧ x.key < y.key)) ∧
    (∀ v ∈ vs, 0 < v.stake ∧ validKey v.key = true) ∧ a = true ∧ b = true := by
  simp only [registeredAnchor, Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq] at h
  obtain ⟨⟨⟨genesis, single⟩, total⟩, accepted⟩ := h
  obtain ⟨keys, ranks, valid, _, ha, hb⟩ := anchor_authenticated accepted
  exact ⟨genesis, single, total, keys, ranks, valid, ha, hb⟩

/-- First executing block requiring safety, from `requires_safety` in
    `crates/execution/src/solana_bridge.rs`. A proposed profile's activation
    height has no effect on this check. Other chains require safety even at zero. -/
def safetyHeight (chain : String) : Nat :=
  if chain = "postfiat-wan-devnet-2" ∨ chain = "postfiat-testnet-1" then 4096
  else if chain = "postfiat-local" ∨ chain = "" then 32
  else 0

/-- First branch of `verify_solana_anchor`. Only `.ok none` bypasses validation.
    A present policy continues to the limits and witness checks. In particular,
    a Mainnet `ranked_keys_hex` witness uses `registeredAnchor` even though the
    historical missing-policy receipt mentions proofs of possession. -/
def safetyGate (chain : String) (height : Nat) (policy : Option Policy) :
    Except String (Option Policy) :=
  match policy with
  | some p => .ok (some p)
  | none =>
    if safetyHeight chain ≤ height then
      .error "missing governed Solana limits and BLS proofs of possession"
    else .ok none

theorem safetyGate_error_iff {chain height policy message} :
    safetyGate chain height policy = .error message ↔
      policy = none ∧ safetyHeight chain ≤ height ∧
      message = "missing governed Solana limits and BLS proofs of possession" := by
  cases policy with
  | some => simp [safetyGate]
  | none => by_cases h : safetyHeight chain ≤ height <;> simp [safetyGate, h, eq_comm]

theorem safetyGate_ok_iff {chain height policy next} :
    safetyGate chain height policy = .ok next ↔
      next = policy ∧ (policy ≠ none ∨ height < safetyHeight chain) := by
  cases policy with
  | some => simp [safetyGate, eq_comm]
  | none => by_cases h : safetyHeight chain ≤ height <;> simp [safetyGate, h, eq_comm, ← Nat.not_le]

theorem testnet_6506_missing_safety :
    safetyGate "postfiat-testnet-1" 6506 none =
      .error "missing governed Solana limits and BLS proofs of possession" := by
  rfl

end BridgeFinality.GovernedIngress
