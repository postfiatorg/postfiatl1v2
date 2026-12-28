import FastPayEpoch.World

/-! # 5. Never more out than in, with the storage fund (FPAY-3, 4, 5, 14, 31, 32) -/
namespace FastPayEpoch

structure Coin where
  ref : Ref
  owner : Nat
  value : Nat
  /-- What was paid for its place. -/
  p : Nat
deriving DecidableEq

/-- FPAY-14: 99 percent, rounded. -/
def give (p : Nat) : Nat := (9900 * p + 5000) / 10000

theorem give_le (p : Nat) : give p ≤ p := by unfold give; omega

def values (l : List Coin) : Nat := (l.map Coin.value).sum
def places (l : List Coin) : Nat := (l.map Coin.p).sum
def gives (l : List Coin) : Nat := (l.map fun c => give c.p).sum

structure Ledger where
  coins : List Coin
  fund : Nat
  /-- Taken from accounts by deposits, storage amounts included. -/
  deposited : Nat
  /-- Credited to accounts by exits and by recoveries with the root key. -/
  credited : Nat
  /-- Fees of orders. -/
  burned : Nat

/-- Takes the named coins out, each once. Fails if one is missing. -/
def takeCoins : List Ref → List Coin → Option (List Coin × List Coin)
  | [], l => some ([], l)
  | r :: rs, l => do
    let c ← l.find? (fun c => c.ref == r)
    let (t, k) ← takeCoins rs (l.erase c)
    pure (c :: t, k)

/-- The money side of an order. A payment has `credit = 0`. -/
structure Transfer where
  ins : List Ref
  new : List Coin
  credit : Nat
  fee : Nat

inductive Op where
  | deposit (c : Coin)
  | order (t : Transfer)
  | recover (r : Ref)

/-- FPAY-3 is the test in the case of an order. -/
def run (L : Ledger) : Op → Option Ledger
  | .deposit c => some { L with
      coins := c :: L.coins, fund := L.fund + c.p, deposited := L.deposited + (c.value + c.p) }
  | .order t => do
    let (spent, rest) ← takeCoins t.ins L.coins
    if values spent + gives spent = values t.new + t.credit + t.fee + places t.new then
      some { L with
        coins := t.new ++ rest
        fund := L.fund + places t.new - gives spent
        credited := L.credited + t.credit
        burned := L.burned + t.fee }
    else none
  | .recover r => do
    let (spent, rest) ← takeCoins [r] L.coins
    some { L with
      coins := rest
      fund := L.fund - gives spent
      credited := L.credited + (values spent + gives spent) }

def runAll (L : Ledger) : List Op → Option Ledger
  | [] => some L
  | o :: os => do runAll (← run L o) os

theorem sum_erase {g : Coin → Nat} : ∀ {l : List Coin} {c : Coin}, c ∈ l →
    g c + ((l.erase c).map g).sum = (l.map g).sum
  | [], _, h => by cases h
  | x :: l, c, h => by
    by_cases e : x = c
    · subst e; simp
    · rw [List.erase_cons_tail (by simpa using e)]
      have := sum_erase (g := g) (List.mem_of_ne_of_mem (fun h => e h.symm) h)
      simp only [List.map_cons, List.sum_cons]
      omega

theorem takeCoins_sum (g : Coin → Nat) : ∀ {rs : List Ref} {l t k : List Coin},
    takeCoins rs l = some (t, k) → (t.map g).sum + (k.map g).sum = (l.map g).sum
  | [], l, t, k, h => by
    simp only [takeCoins, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h; simp
  | r :: rs, l, t, k, h => by
    simp only [takeCoins, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨c, hc, ⟨t', k'⟩, h2, h3⟩ := h
    simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq] at h3
    obtain ⟨rfl, rfl⟩ := h3
    have a := sum_erase (g := g) (List.mem_of_find?_eq_some hc)
    have b := takeCoins_sum g h2
    simp only [List.map_cons, List.sum_cons]
    omega

theorem sum_app : ∀ (a b : List Nat), (a ++ b).sum = a.sum + b.sum
  | [], b => by simp
  | x :: a, b => by
    have := sum_app a b
    simp only [List.cons_append, List.sum_cons]; omega

theorem gives_le (l : List Coin) : gives l ≤ places l := by
  induction l with
  | nil => exact Nat.le_refl _
  | cons c l ih =>
    have := give_le c.p
    simp only [gives, places, List.map_cons, List.sum_cons] at ih ⊢
    omega

/-- Coins and fund are what came in, less what went out. `start` is the value of the
coins that exist when the protocol starts (FPAY-33). -/
structure Balanced (start : Nat) (L : Ledger) : Prop where
  money : values L.coins + L.fund + L.credited + L.burned = start + L.deposited
  /-- The fund holds at least what was paid for the coins that exist. -/
  fund : places L.coins ≤ L.fund

theorem run_balanced {start : Nat} {L L' : Ledger} {o : Op} (B : Balanced start L)
    (h : run L o = some L') : Balanced start L' := by
  obtain ⟨m, f⟩ := B
  cases o with
  | deposit c =>
    simp only [run, Option.some.injEq] at h
    subst h
    constructor
    · simp only [values, List.map_cons, List.sum_cons] at m ⊢; omega
    · simp only [places, List.map_cons, List.sum_cons] at f ⊢; omega
  | order t =>
    simp only [run, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨⟨s, k⟩, h1, h2⟩ := h
    dsimp only at h2
    split at h2
    · next eq =>
      simp only [Option.some.injEq] at h2
      subst h2
      have a := takeCoins_sum Coin.value h1
      have b := takeCoins_sum Coin.p h1
      have c := gives_le s
      constructor
      · simp only [values, places, List.map_append, sum_app] at *; omega
      · simp only [values, places, List.map_append, sum_app] at *; omega
    · cases h2
  | recover r =>
    simp only [run, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨⟨s, k⟩, h1, h2⟩ := h
    simp only [Option.some.injEq] at h2
    subst h2
    have a := takeCoins_sum Coin.value h1
    have b := takeCoins_sum Coin.p h1
    have c := gives_le s
    constructor
    · simp only [values, places] at *; omega
    · simp only [values, places] at *; omega

theorem runAll_balanced {start : Nat} : ∀ {os : List Op} {L L' : Ledger}, Balanced start L →
    runAll L os = some L' → Balanced start L'
  | [], L, L', B, h => by simp only [runAll, Option.some.injEq] at h; exact h ▸ B
  | o :: os, L, L', B, h => by
    simp only [runAll, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨M, h1, h2⟩ := h
    exact runAll_balanced (run_balanced B h1) h2

/-- The ledger at the start: old coins with nothing paid for their place. -/
def Ledger.start (l : List Coin) : Ledger :=
  { coins := l, fund := 0, deposited := 0, credited := 0, burned := 0 }

theorem start_balanced {l : List Coin} (h : ∀ c ∈ l, c.p = 0) :
    Balanced (values l) (Ledger.start l) := by
  refine ⟨by simp [Ledger.start], ?_⟩
  have : places l = 0 := by
    induction l with
    | nil => rfl
    | cons c l ih =>
      have h1 := h c List.mem_cons_self
      have h2 := ih (fun c hc => h c (List.mem_cons_of_mem _ hc))
      simp only [places, List.map_cons, List.sum_cons] at h2 ⊢
      omega
  simp [Ledger.start, this]

/-- **5a. The sum always fits**: coins + fund + credited + burned = start + deposited. -/
theorem conservation {l : List Coin} (h : ∀ c ∈ l, c.p = 0) {os : List Op} {L : Ledger}
    (r : runAll (Ledger.start l) os = some L) :
    values L.coins + L.fund + L.credited + L.burned = values l + L.deposited :=
  (runAll_balanced (start_balanced h) r).money

/-- **5b. Never more out than in** (FP theorem 5.1). -/
theorem never_more_out_than_in {l : List Coin} (h : ∀ c ∈ l, c.p = 0) {os : List Op}
    {L : Ledger} (r : runAll (Ledger.start l) os = some L) :
    L.credited ≤ values l + L.deposited := by
  have := conservation h r; omega

/-- **5c. The fund covers what it owes**: it can give back for every coin that exists. -/
theorem fund_covers {l : List Coin} (h : ∀ c ∈ l, c.p = 0) {os : List Op} {L : Ledger}
    (r : runAll (Ledger.start l) os = some L) : gives L.coins ≤ L.fund :=
  Nat.le_trans (gives_le _) (runAll_balanced (start_balanced h) r).fund

/-- The worked example of section 9: Alice, Bob, Carol. -/
example : (runAll (Ledger.start []) [
    .deposit ⟨1, 0, 25000000, 8800⟩,
    .order ⟨[1], [⟨2, 1, 10000000, 8800⟩, ⟨3, 0, 14975012, 8800⟩], 0, 16100⟩,
    .order ⟨[2], [⟨4, 2, 4000000, 8800⟩, ⟨5, 1, 5975012, 8800⟩], 0, 16100⟩,
    .order ⟨[4], [], 3992612, 16100⟩]).map
      (fun L => (values L.coins, L.fund, L.credited, L.burned, L.deposited))
    = some (20950024, 17864, 3992612, 48300, 25008800) := by decide

end FastPayEpoch
