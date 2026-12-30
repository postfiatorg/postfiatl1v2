import FastPayEpoch.Replay

/-!
# Blocks, Ready and End words, and the price (FPAY-4, 10, 19, 20, 22 to 27)

The other files have a history of single entries. Here a history is a list of blocks, oldest
first, and a block carries the bytes that a validator has to judge: certificates with their
votes, and the two kinds of words. `block_is_history` joins the two models.

Two things are functions of the committed blocks alone: the state of the epoch (`state`) and
whether the next block is valid (`Ok`). A validator's working state is no argument of them. So
validators that have committed the same blocks judge alike. `shortcut_splits` shows what happens
if a validator may skip checks for a certificate that it has carried out itself.
-/
namespace FastPayEpoch.Blocks

/-- A committee with its settings. Its number stands for the digest without the epoch, so a
decision that is taken back gives the same root again. -/
abbrev Root := Nat

structure Env where
  P : Params
  members : Root → List V
  members_nodup : ∀ r, (members r).Nodup
  members_some : ∀ r, members r ≠ []
  /-- Checks of signatures: functions of the bytes. The last argument is the signature. -/
  voteOk : V → Nat → Root → Order → Nat → Bool
  ownerOk : Order → Nat → Bool
  readyOk : V → Nat → Root → Nat → Nat → Nat → Nat → Bool
  /-- Abstract post-state checkpoint predicate, indexed by final height in the history. -/
  eligible : Nat → Root → Bool
  endOk : V → Nat → Root → Nat → Bool

def Env.q (E : Env) (r : Root) : Nat := expectedQuorum (E.members r).length

structure Certificate where
  epoch : Nat
  root : Root
  order : Order
  ownerSig : Nat
  votes : List (V × Nat)

structure ReadyWord where
  v : V
  epoch : Nat
  root : Root
  opening : Nat
  eligibility : Nat
  quote : Nat
  sig : Nat

structure EndWord where
  v : V
  epoch : Nat
  root : Root
  sig : Nat

/-- The other transactions, as far as they matter here. -/
inductive Other where
  | deposit (r : Ref)
  | keyChange (a : Nat)
  /-- Governance names the next committee with its settings. -/
  | decide (r : Root)
  /-- The wish of a root key to take a coin back (FPAY-5). -/
  | wish (r : Ref)

inductive Block where
  | normal (time : Nat) (ready : List ReadyWord) (ends : List EndWord)
      (certs : List Certificate) (others : List Other)
  /-- Block H + 1. It has no place for words, certificates or other transactions. -/
  | handover (time : Nat)

/-! ### The state of the epoch (FPAY-19) -/

structure State where
  epoch : Nat
  closing : Bool
  /-- The block time at which the epoch began. -/
  began : Nat
  /-- A committed block has ended the day. -/
  dayOver : Bool
  run : Root
  next : Root
  /-- A decision made after the epoch began to close. -/
  later : Option Root
  /-- Heights stand for unique final block IDs on this history. -/
  height : Nat
  opening : Nat
  eligibility : Option Nat
  /-- Only this candidacy's words survive. -/
  ready : List ReadyWord
  ends : List V
  price : Nat
  /-- What a member of the running committee has named itself, in the last Ready word that came
  into force, without a gap in its membership since. -/
  named : V → Option Nat
  wishes : List Ref

/-- Ready words for the root `r`. A new candidacy starts empty. -/
def State.wordsFor (s : State) (r : Root) : List ReadyWord :=
  s.ready.filter fun w => decide (w.root = r)

/-- Enough End words are in the ledger: the next block is the handover. -/
def State.full (E : Env) (s : State) : Prop :=
  s.closing = true ∧ E.q s.run ≤ s.ends.length

/-! ### The price (FPAY-4) -/

/-- The new quote of a member, if it has one. -/
def State.newQuote (s : State) (v : V) : Option Nat :=
  ((s.wordsFor s.next).find? fun w => decide (w.v = v)).map ReadyWord.quote

/-- The quote with which a member of the next committee counts. There is one in every case: the
new one, else the last one that it has named as a member without a gap, else the running price. -/
def State.quote (s : State) (v : V) : Nat :=
  match s.newQuote v, s.named v with
  | some n, _ => n
  | none, some n => n
  | none, none => s.price

/-- Insert into a list sorted from high to low. -/
def put (a : Nat) : List Nat → List Nat
  | [] => [a]
  | b :: l => if b ≤ a then a :: b :: l else b :: put a l

def sorted : List Nat → List Nat
  | [] => []
  | a :: l => put a (sorted l)

/-- The quotes of the next committee from high to low, and the one at place n − q + 1. -/
def State.nextPrice (E : Env) (s : State) : Nat :=
  (sorted ((E.members s.next).map s.quote)).getD ((E.members s.next).length - E.q s.next) 0

/-! ### One block after another -/

def decideNext (closing : Bool) (s : State) : List Other → State
  | [] => s
  | .decide r :: l =>
    decideNext closing (if closing then { s with later := some r } else { s with next := r }) l
  | .wish r :: l => decideNext closing { s with wishes := r :: s.wishes } l
  | _ :: l => decideNext closing s l

def dayLength : Nat := 86400000

/-- The words of a block count first, then the decisions among its other transactions. -/
def afterWords (E : Env) (s : State) (time : Nat) (ready : List ReadyWord)
    (ends : List EndWord) : State :=
  let s1 := { s with ready := s.ready ++ ready, ends := s.ends ++ ends.map EndWord.v }
  { s1 with
    closing := s.closing || decide (E.q s.next ≤ (s1.wordsFor s.next).length)
    dayOver := s.dayOver || decide (s.began + dayLength ≤ time) }

def beforeReset (E : Env) (s : State) : Block → State
  | .normal time ready ends _ others =>
    let s1 := afterWords E s time ready ends
    decideNext s1.closing s1 others
  | .handover time =>
    { epoch := s.epoch + 1, closing := false, began := time, dayOver := false
      run := s.next, next := s.later.getD s.next, later := none
      height := s.height, opening := s.opening, eligibility := none
      ready := [], ends := [], price := s.nextPrice E
      named := fun v => if v ∈ E.members s.next then
          (s.newQuote v).orElse fun _ => if v ∈ E.members s.run then s.named v else none
        else none
      wishes := [] }

/-- Compare the resulting root once, after all decisions. Keep the first eligible height. -/
def step (E : Env) (s : State) (b : Block) : State :=
  let u := beforeReset E s b
  let same := u.epoch == s.epoch && u.next == s.next
  let h := s.height + 1
  { u with
    height := h
    opening := if same then s.opening else h
    eligibility := (if same then s.eligibility else none).orElse fun _ =>
      if E.eligible h u.next then some h else none
    ready := if same then u.ready else [] }

/-- The state after the blocks `bs`, from the state `s` at the start (FPAY-33). -/
def state (E : Env) (s : State) (bs : List Block) : State := bs.foldl (step E) s

/-! ### The entries of the ledger -/

def pays (e : Nat) (l : List Item) : List Certificate → List Item
  | [] => l
  | c :: cs => pays e (.pay e c.order :: l) cs

def words (l : List Item) : List EndWord → List Item
  | [] => l
  | w :: ws => words (.endWord w.v :: l) ws

def rest (l : List Item) : List Other → List Item
  | [] => l
  | .deposit r :: os => rest (.deposit r :: l) os
  | .keyChange a :: os => rest (.keyChange a :: l) os
  | _ :: os => rest l os

open Classical in
/-- What a block adds to the history of single entries: words, certificates, other transactions,
and *closing* at the very end. -/
noncomputable def entries (E : Env) (s : State) (l : List Item) : Block → List Item
  | .normal time ready ends certs others =>
    let l1 := rest (pays s.epoch (words l ends) certs) others
    if s.closing = false ∧ (afterWords E s time ready ends).closing = true then
      .closing :: l1 else l1
  | .handover _ => .handover (s.wishes.filter fun r => made E.P l r ∧ ¬ used l r) :: l

noncomputable def ledger (E : Env) (s : State) (l : List Item) : List Block → List Item
  | [] => l
  | b :: bs => ledger E (step E s b) (entries E s l b) bs

/-! ### When a block is valid (FPAY-20, 24, 27) -/

/-- FPAY-10 for a certificate in a block. Every point is checked on the bytes of the certificate
and on the ledger `l`. -/
structure CertOk (E : Env) (s : State) (l : List Item) (c : Certificate) : Prop where
  epoch : c.epoch = s.epoch
  root : c.root = s.run
  owner : E.ownerOk c.order c.ownerSig = true
  count : c.votes.length = E.q s.run
  different : (c.votes.map Prod.fst).Nodup
  votes : ∀ x ∈ c.votes, x.1 ∈ E.members s.run ∧
    E.voteOk x.1 c.epoch c.root c.order x.2 = true
  checks : Checks E.P l c.order
  coins : Unspent E.P l c.order

def CertsOk (E : Env) (s : State) : List Item → List Certificate → Prop
  | _, [] => True
  | l, c :: cs => CertOk E s l c ∧ CertsOk E s (.pay s.epoch c.order :: l) cs

def OthersOk (E : Env) : List Item → List Other → Prop
  | _, [] => True
  | l, .deposit r :: os => ¬ made E.P l r ∧ OthersOk E (.deposit r :: l) os
  | l, .keyChange a :: os => OthersOk E (.keyChange a :: l) os
  | l, _ :: os => OthersOk E l os

/-- Ready words: by the state at the start of the block, one for each member and candidacy in the
ledger and the block together. -/
def ReadyOk (E : Env) (s : State) (ws : List ReadyWord) : Prop :=
  (ws.map ReadyWord.v).Nodup ∧ ∀ w ∈ ws, s.closing = false ∧ s.dayOver = true ∧
    w.epoch = s.epoch + 1 ∧ w.root = s.next ∧ w.v ∈ E.members s.next ∧
    (w.opening = s.opening ∧ s.eligibility = some w.eligibility ∧
      E.readyOk w.v w.epoch w.root w.opening w.eligibility w.quote w.sig = true) ∧ ∀ x ∈ s.wordsFor s.next, x.v ≠ w.v

/-- End words: by the state at the start of the block. -/
def EndOk (E : Env) (s : State) (ws : List EndWord) : Prop :=
  (ws.map EndWord.v).Nodup ∧ ∀ w ∈ ws, s.closing = true ∧ w.epoch = s.epoch ∧ w.root = s.run ∧
    w.v ∈ E.members s.run ∧ E.endOk w.v w.epoch w.root w.sig = true ∧ w.v ∉ s.ends

/-- Whether a block is valid after a history with the state `s` and the entries `l`. -/
def Ok (E : Env) (s : State) (l : List Item) : Block → Prop
  | .normal _ ready ends certs others => ¬ s.full E ∧ ReadyOk E s ready ∧ EndOk E s ends ∧
      CertsOk E s (words l ends) certs ∧ OthersOk E (pays s.epoch (words l ends) certs) others
  | .handover _ => s.full E

/-! ### All honest validators judge alike -/

/-- What a validator holds: the blocks that it has committed, and its working state. -/
structure Validator where
  blocks : List Block
  hand : List Order

/-- A rule by which validators judge a block. -/
abbrev Rule := Validator → Block → Prop

/-- FPAY-20: the block and the ledger decide. `s` and `l` are the start, the same for all. -/
def judge (E : Env) (s : State) (l : List Item) : Rule := fun v b =>
  Ok E (state E s v.blocks) (ledger E s l v.blocks) b

/-- The rule asks only for the block and the ledger. -/
def LedgerOnly (R : Rule) : Prop :=
  ∀ v v' b, v.blocks = v'.blocks → (R v b ↔ R v' b)

/-- **All honest validators judge a block alike**, whatever they have carried out. -/
theorem all_judge_alike (E : Env) (s : State) (l : List Item) : LedgerOnly (judge E s l) := by
  intro v v' b h
  unfold judge
  rw [h]

/-- A valid block has, for every certificate, `q` valid votes in the block itself. -/
theorem votes_in_block {E : Env} {s : State} : ∀ {cs : List Certificate} {l : List Item},
    CertsOk E s l cs → ∀ c ∈ cs, c.votes.length = E.q s.run ∧ (c.votes.map Prod.fst).Nodup ∧
      ∀ x ∈ c.votes, x.1 ∈ E.members s.run ∧ E.voteOk x.1 s.epoch s.run c.order x.2 = true
  | [], _, _, _, h => by cases h
  | c :: cs, l, ⟨h, hs⟩, d, hd => by
    rcases List.mem_cons.mp hd with rfl | hd
    · exact ⟨h.count, h.different, fun x hx => by
        have := h.votes x hx; rwa [h.epoch, h.root] at this⟩
    · exact votes_in_block hs d hd

/-- A rule that skips the checks for an order that the validator has carried out itself. -/
def shortcut (E : Env) (s : State) (l : List Item) : Rule := fun v b =>
  judge E s l v b ∨ ∃ t c, b = .normal t [] [] [c] [] ∧ c.order ∈ v.hand

/-- **With the shortcut they do not judge alike.** Two validators have committed the same blocks,
and one of them has carried the order out. A block holds this order without any vote. The one
accepts it and the other refuses it. -/
theorem shortcut_splits (E : Env) (s : State) (l : List Item) (o : Order) :
    ¬ LedgerOnly (shortcut E s l) := by
  intro h
  let c : Certificate := ⟨s.epoch, s.run, o, 0, []⟩
  have h1 := (h ⟨[], [o]⟩ ⟨[], []⟩ (.normal 0 [] [] [c] []) rfl).mp
    (.inr ⟨0, c, rfl, List.mem_singleton.mpr rfl⟩)
  rcases h1 with h1 | ⟨_, c', hc, hm⟩
  · have h2 := (votes_in_block h1.2.2.2.1 c (List.mem_singleton.mpr rfl)).1
    have h3 : 0 < E.q s.run := by
      have := List.length_pos_iff.mpr (E.members_some s.run)
      unfold Env.q expectedQuorum
      split <;> omega
    have h2 : 0 = E.q s.run := h2
    omega
  · cases hm

/-! ### All see the closing at the same block -/

variable {E : Env}

theorem decideNext_epoch (c : Bool) : ∀ (os : List Other) (s : State),
    (decideNext c s os).epoch = s.epoch ∧ (decideNext c s os).closing = s.closing ∧
      (decideNext c s os).ready = s.ready ∧ (decideNext c s os).ends = s.ends ∧
      (decideNext c s os).run = s.run ∧ (decideNext c s os).price = s.price ∧
      (decideNext c s os).dayOver = s.dayOver
  | [], _ => ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩
  | .decide r :: os, s => by
    unfold decideNext
    have h := decideNext_epoch c os (if c then { s with later := some r } else { s with next := r })
    cases c <;> simpa using h
  | .wish r :: os, s => by
    unfold decideNext
    exact decideNext_epoch c os { s with wishes := r :: s.wishes }
  | .deposit _ :: os, s => by unfold decideNext; exact decideNext_epoch c os s
  | .keyChange _ :: os, s => by unfold decideNext; exact decideNext_epoch c os s

/-- Once the epoch is closing, no decision changes the next committee (FPAY-24). -/
theorem next_fixed : ∀ (os : List Other) (s : State), (decideNext true s os).next = s.next
  | [], _ => rfl
  | .decide r :: os, s => by unfold decideNext; exact next_fixed os { s with later := some r }
  | .wish r :: os, s => by
    unfold decideNext; exact next_fixed os { s with wishes := r :: s.wishes }
  | .deposit _ :: os, s => by unfold decideNext; exact next_fixed os s
  | .keyChange _ :: os, s => by unfold decideNext; exact next_fixed os s

theorem step_epoch (s : State) (b : Block) : s.epoch ≤ (step E s b).epoch ∧
    ((step E s b).epoch = s.epoch → s.closing = true → (step E s b).closing = true ∧
      (step E s b).next = s.next) := by
  cases b with
  | normal t r e c os =>
    obtain ⟨h1, h2, _⟩ := decideNext_epoch (afterWords E s t r e).closing os (afterWords E s t r e)
    refine ⟨Nat.le_of_eq h1.symm, fun _ hc => ?_⟩
    have hc' : (afterWords E s t r e).closing = true := by simp [afterWords, hc]
    refine ⟨h2.trans hc', ?_⟩
    show (decideNext (afterWords E s t r e).closing (afterWords E s t r e) os).next = _
    rw [hc', next_fixed]
    rfl
  | handover t =>
    refine ⟨Nat.le_succ _, fun h => ?_⟩
    have h : s.epoch + 1 = s.epoch := h
    omega

theorem state_append (s : State) (a b : List Block) :
    state E s (a ++ b) = state E (state E s a) b := List.foldl_append ..

theorem stays_closing (s : State) : ∀ bs : List Block, s.epoch ≤ (state E s bs).epoch ∧
    ((state E s bs).epoch = s.epoch → s.closing = true → (state E s bs).closing = true ∧
      (state E s bs).next = s.next) := by
  intro bs
  induction bs generalizing s with
  | nil => exact ⟨Nat.le_refl _, fun _ h => ⟨h, rfl⟩⟩
  | cons b bs ih =>
    obtain ⟨h1, h2⟩ := step_epoch (E := E) s b
    obtain ⟨h3, h4⟩ := ih (step E s b)
    have he : state E s (b :: bs) = state E (step E s b) bs := rfl
    rw [he]
    refine ⟨Nat.le_trans h1 h3, fun h hc => ?_⟩
    obtain ⟨h5, h6⟩ := h2 (by omega) hc
    obtain ⟨h7, h8⟩ := h4 (by omega) h5
    exact ⟨h7, h8.trans h6⟩

/-- Block number `n` of `bs` (from 0) turns the state from open to closing. -/
def ClosesAt (E : Env) (s : State) (bs : List Block) (n : Nat) : Prop :=
  n < bs.length ∧ (state E s (bs.take n)).closing = false ∧
    (state E s (bs.take (n + 1))).closing = true

/-- **All honest validators go into closing with the same block.** They may have committed
different numbers of blocks of the one history `all` (A4). -/
theorem same_closing (s : State) {all b1 b2 : List Block} (h1 : b1 <+: all) (h2 : b2 <+: all)
    {n1 n2 : Nat} (c1 : ClosesAt E s b1 n1) (c2 : ClosesAt E s b2 n2)
    (same : (state E s (b1.take n1)).epoch = (state E s (b2.take n2)).epoch) : n1 = n2 := by
  have lift : ∀ {b : List Block} {n : Nat}, b <+: all → n ≤ b.length → b.take n = all.take n := by
    rintro b n ⟨t, rfl⟩ hn
    rw [List.take_append_of_le_length hn]
  have key : ∀ {b b' : List Block} {n m : Nat}, b <+: all → b' <+: all → ClosesAt E s b n →
      ClosesAt E s b' m → (state E s (b.take n)).epoch = (state E s (b'.take m)).epoch →
      ¬ n < m := by
    intro b b' n m hb hb' hn hm he hlt
    obtain ⟨l1, o1, c1⟩ := hn
    obtain ⟨l2, o2, _⟩ := hm
    rw [lift hb (by omega)] at o1 he
    rw [lift hb (by omega)] at c1
    rw [lift hb' (by omega)] at o2 he
    have e1 : all.take (n + 1) = all.take n ++ (all.drop n).take 1 := by
      rw [List.take_add]
    have e2 : all.take m = all.take (n + 1) ++ (all.drop (n + 1)).take (m - (n + 1)) := by
      rw [← List.take_add]; congr 1; omega
    have m1 := (stays_closing (E := E) (state E s (all.take n)) ((all.drop n).take 1)).1
    rw [← state_append, ← e1] at m1
    have m2 := stays_closing (E := E) (state E s (all.take (n + 1)))
      ((all.drop (n + 1)).take (m - (n + 1)))
    rw [← state_append, ← e2] at m2
    have := (m2.2 (by omega) c1).1
    rw [o2] at this
    cases this
  have a := key h1 h2 c1 c2 same
  have b := key h2 h1 c2 c1 same.symm
  omega

/-- **All honest validators compute the same price**, and the same state altogether, at every
height that they have committed. -/
theorem same_state (s : State) {all b1 b2 : List Block} (h1 : b1 <+: all) (h2 : b2 <+: all)
    {n : Nat} (l1 : n ≤ b1.length) (l2 : n ≤ b2.length) :
    state E s (b1.take n) = state E s (b2.take n) := by
  obtain ⟨t1, rfl⟩ := h1
  obtain ⟨t2, h2⟩ := h2
  have : b1.take n = b2.take n := by
    rw [← List.take_append_of_le_length (l₂ := t1) l1, ← h2, List.take_append_of_le_length l2]
  rw [this]

theorem same_price (s : State) {all b1 b2 : List Block} (h1 : b1 <+: all) (h2 : b2 <+: all)
    {n : Nat} (l1 : n ≤ b1.length) (l2 : n ≤ b2.length) :
    (state E s (b1.take n)).price = (state E s (b2.take n)).price := by
  rw [same_state s h1 h2 l1 l2]

/-! ### The words -/

theorem q_pos (E : Env) (r : Root) : 0 < E.q r := by
  have := List.length_pos_iff.mpr (E.members_some r)
  unfold Env.q expectedQuorum
  split <;> omega

/-- What holds of the words in the ledger: one for each member and root, and while the epoch is
open no root has a quorum. -/
structure WordsInv (E : Env) (s : State) : Prop where
  once : ∀ r, ((s.wordsFor r).map ReadyWord.v).Nodup
  member : ∀ w ∈ s.ready, w.v ∈ E.members w.root
  few : s.closing = false → ∀ r, (s.wordsFor r).length < E.q r
  endsOnce : s.ends.Nodup
  endsMember : ∀ v ∈ s.ends, v ∈ E.members s.run

theorem wordsFor_append (s : State) (ws : List ReadyWord) (r : Root) :
    ({ s with ready := s.ready ++ ws } : State).wordsFor r =
      s.wordsFor r ++ ws.filter fun w => decide (w.root = r) := by
  simp [State.wordsFor, List.filter_append]

theorem words_of_next {s : State} {ws : List ReadyWord} (h : ReadyOk E s ws) :
    (ws.filter fun w => decide (w.root = s.next)) = ws :=
  List.filter_eq_self.mpr fun w hw => by simpa using (h.2 w hw).2.2.2.1

theorem words_of_other {s : State} {ws : List ReadyWord} (h : ReadyOk E s ws) {r : Root}
    (hr : r ≠ s.next) : (ws.filter fun w => decide (w.root = r)) = [] :=
  List.filter_eq_nil_iff.mpr fun w hw => by
    simp only [decide_eq_true_eq]
    exact fun e => hr (e ▸ (h.2 w hw).2.2.2.1)

/-- **A quorum for the present next root closes the epoch, and nothing else does** (FPAY-24). -/
theorem closes_iff {s : State} {t : Nat} {ready : List ReadyWord} {ends : List EndWord}
    {certs : List Certificate} {others : List Other} (hopen : s.closing = false)
    (h : ReadyOk E s ready) :
    (step E s (.normal t ready ends certs others)).closing = true ↔
      E.q s.next ≤ (s.wordsFor s.next).length + ready.length := by
  have h1 : (step E s (.normal t ready ends certs others)).closing
      = (afterWords E s t ready ends).closing :=
    (decideNext_epoch _ others (afterWords E s t ready ends)).2.1
  rw [h1]
  have h2 : (({ s with ready := s.ready ++ ready, ends := s.ends ++ ends.map EndWord.v } : State)
      |>.wordsFor s.next).length = (s.wordsFor s.next).length + ready.length := by
    have := wordsFor_append s ready s.next
    rw [words_of_next h] at this
    simp only [State.wordsFor] at this ⊢
    rw [this, List.length_append]
  rw [hopen] at h2
  simp only [afterWords, hopen, Bool.false_or, decide_eq_true_eq]
  rw [h2]

theorem words_inv_beforeReset {s : State} {l : List Item} (I : WordsInv E s) {b : Block}
    (h : Ok E s l b) : WordsInv E (beforeReset E s b) := by
  cases b with
  | handover t =>
    exact ⟨fun _ => .nil, fun _ h => (by cases h), fun _ r => q_pos E r, .nil,
      fun _ h => (by cases h)⟩
  | normal t ready ends certs others =>
    obtain ⟨_, hr, he, _⟩ := h
    obtain ⟨e1, e2, e3, e4, e5, _⟩ := decideNext_epoch (afterWords E s t ready ends).closing others
      (afterWords E s t ready ends)
    have hready : (beforeReset E s (.normal t ready ends certs others)).ready = s.ready ++ ready := e3
    have hends : (beforeReset E s (.normal t ready ends certs others)).ends
        = s.ends ++ ends.map EndWord.v := e4
    have hrun : (beforeReset E s (.normal t ready ends certs others)).run = s.run := e5
    have hfor : ∀ r, (beforeReset E s (.normal t ready ends certs others)).wordsFor r
        = s.wordsFor r ++ ready.filter fun w => decide (w.root = r) := by
      intro r
      simp only [State.wordsFor]
      rw [hready, List.filter_append]
    refine ⟨fun r => ?_, fun w hw => ?_, fun hc r => ?_, ?_, fun v hv => ?_⟩
    · rw [hfor]
      by_cases hrn : r = s.next
      · subst hrn
        rw [words_of_next hr, List.map_append]
        refine List.pairwise_append.mpr ⟨I.once _, hr.1, ?_⟩
        intro a ha b hb hab
        obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ha
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hb
        exact (hr.2 y hy).2.2.2.2.2.2 x hx hab
      · rw [words_of_other hr hrn, List.append_nil]; exact I.once r
    · rw [hready] at hw
      rcases List.mem_append.mp hw with hw | hw
      · exact I.member w hw
      · have := hr.2 w hw
        rw [this.2.2.2.1]; exact this.2.2.2.2.1
    · have hopen : s.closing = false := by
        cases hs : s.closing with
        | false => rfl
        | true =>
          have : (beforeReset E s (.normal t ready ends certs others)).closing = true :=
            e2.trans (by simp [afterWords, hs])
          rw [hc] at this; cases this
      rw [hfor]
      by_cases hrn : r = s.next
      · subst hrn
        rw [words_of_next hr, List.length_append]
        have := (closes_iff (E := E) (t := t) (ends := ends) (certs := certs) (others := others)
          hopen hr).mpr
        change (step E s (.normal t ready ends certs others)).closing = false at hc
        rw [hc] at this
        apply Classical.byContradiction
        intro hlt
        cases this (by omega)
      · rw [words_of_other hr hrn, List.append_nil]; exact I.few hopen r
    · rw [hends]
      refine List.pairwise_append.mpr ⟨I.endsOnce, he.1, ?_⟩
      intro a ha b hb hab
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hb
      exact (he.2 y hy).2.2.2.2.2 (hab ▸ ha)
    · rw [hends] at hv
      rw [hrun]
      rcases List.mem_append.mp hv with hv | hv
      · exact I.endsMember v hv
      · obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hv
        exact (he.2 y hy).2.2.2.1

theorem words_inv_step {s : State} {l : List Item} (I : WordsInv E s) {b : Block}
    (h : Ok E s l b) : WordsInv E (step E s b) := by
  have inv := words_inv_beforeReset I h
  unfold step
  dsimp only
  by_cases same : ((beforeReset E s b).epoch == s.epoch && (beforeReset E s b).next == s.next) = true
  · simp only [same, if_true]
    exact ⟨inv.once, inv.member, inv.few, inv.endsOnce, inv.endsMember⟩
  · simp only [same, if_false]
    exact ⟨fun _ => .nil, fun _ h => (by cases h), fun _ r => q_pos E r,
      inv.endsOnce, inv.endsMember⟩

/-- A history in which every block was valid when it came. -/
def AllOk (E : Env) : State → List Item → List Block → Prop
  | _, _, [] => True
  | s, l, b :: bs => Ok E s l b ∧ AllOk E (step E s b) (entries E s l b) bs

theorem words_inv : ∀ (bs : List Block) {s : State} {l : List Item}, WordsInv E s →
    AllOk E s l bs → WordsInv E (state E s bs)
  | [], _, _, I, _ => I
  | _ :: bs, _, _, I, h => words_inv bs (words_inv_step I h.1) h.2

/-- Returning to a different candidacy of the same root clears the tally and rejects
even a resubmitted word bearing the previous opening (FPAY-24). -/
theorem root_comes_back {s : State} (I : WordsInv E s) (hopen : s.closing = false) (t t' : Nat)
    (r2 : Root) (different : r2 ≠ s.next) (past : s.opening ≤ s.height) :
    let s1 := step E s (.normal t [] [] [] [.decide r2])
    let s2 := step E s1 (.normal t' [] [] [] [.decide s.next])
    s1.next = r2 ∧ s2.next = s.next ∧ s2.ready = [] ∧ s2.closing = false ∧
      ∀ w : ReadyWord, w.opening = s.opening → ¬ ReadyOk E s2 [w] := by
  intro s1 s2
  have none_ : ∀ s : State, ReadyOk E s [] := fun _ => ⟨.nil, fun _ h => (by cases h)⟩
  have shut : ∀ {s : State} {t : Nat} {os : List Other}, WordsInv E s → s.closing = false →
      (step E s (.normal t [] [] [] os)).closing = false ∧
        (afterWords E s t [] []).closing = false := by
    intro s t os I h
    have h1 : (step E s (.normal t [] [] [] os)).closing = false := by
      have h2 := closes_iff (E := E) (t := t) (ends := []) (certs := []) (others := os) h (none_ s)
      have h3 := I.few h s.next
      cases hc : (step E s (.normal t [] [] [] os)).closing with
      | false => rfl
      | true => have := h2.mp hc; simp at this; omega
    exact ⟨h1, (decideNext_epoch _ os _).2.1.symm.trans h1⟩
  obtain ⟨c1, d1⟩ := shut (t := t) (os := [.decide r2]) I hopen
  have I1 : WordsInv E s1 := by
    refine words_inv_step (l := []) I ⟨fun h => ?_, none_ s, ⟨.nil, fun _ h => (by cases h)⟩,
      trivial, trivial⟩
    have := h.1; rw [hopen] at this; cases this
  obtain ⟨c2, d2⟩ := shut (t := t') (os := [.decide s.next]) I1 c1
  have n1 : s1.next = r2 := by
    show (decideNext (afterWords E s t [] []).closing (afterWords E s t [] []) [.decide r2]).next = _
    rw [d1]; rfl
  have n2 : s2.next = s.next := by
    show (decideNext (afterWords E s1 t' [] []).closing (afterWords E s1 t' [] [])
      [.decide s.next]).next = _
    rw [d2]; rfl
  have ne : (beforeReset E s1 (.normal t' [] [] [] [.decide s.next])).next ≠ s1.next := by
    change s2.next ≠ s1.next
    rw [n2, n1]
    exact Ne.symm different
  have cleared : s2.ready = [] := by simp [s2, step, ne]
  have fresh : s2.opening = s.height + 1 + 1 := by
    change s2.opening = s1.height + 1
    simp [s2, step, ne]
  refine ⟨n1, n2, cleared, c2, fun w old ok => ?_⟩
  have same := (ok.2 w List.mem_cons_self).2.2.2.2.2.1.1
  omega

/-- **Nobody is locked out.** Whatever roots came and went: a member of the present next
committee either has its word for this root in the ledger, where it counts, or may still bring
it in. Once eligible, the epoch can be closed: the words that are missing are a valid block. -/
theorem closing_is_possible {s : State} {l : List Item}
    (hopen : s.closing = false) (hday : s.dayOver = true) (t e : Nat) (eligible : s.eligibility = some e)
    (quote sig : V → Nat)
    (hsig : ∀ v ∈ E.members s.next,
      E.readyOk v (s.epoch + 1) s.next s.opening e (quote v) (sig v) = true) :
    ∃ ready, Ok E s l (.normal t ready [] [] []) ∧
      (step E s (.normal t ready [] [] [])).closing = true := by
  let missing := (E.members s.next).filter fun v =>
    decide (v ∉ (s.wordsFor s.next).map ReadyWord.v)
  let ready := missing.map fun v => (⟨v, s.epoch + 1, s.next, s.opening, e, quote v, sig v⟩ : ReadyWord)
  have hmap : ready.map ReadyWord.v = missing := by
    simp only [ready, List.map_map]
    exact List.map_id'' (fun _ => rfl) _
  have hr : ReadyOk E s ready := by
    refine ⟨by rw [hmap]; exact (E.members_nodup _).filter _, fun w hw => ?_⟩
    obtain ⟨v, hv, rfl⟩ := List.mem_map.mp hw
    obtain ⟨hv1, hv2⟩ := List.mem_filter.mp hv
    refine ⟨hopen, hday, rfl, rfl, hv1, ⟨rfl, eligible, hsig v hv1⟩, fun x hx e => ?_⟩
    simp only [decide_eq_true_eq] at hv2
    exact hv2 (List.mem_map.mpr ⟨x, hx, e⟩)
  refine ⟨ready, ⟨fun h => (by have := h.1; rw [hopen] at this; cases this), hr, ⟨.nil, fun _ h => (by cases h)⟩,
    trivial, trivial⟩, (closes_iff hopen hr).mpr ?_⟩
  -- every member has a word now
  have hall : (E.members s.next).length ≤
      ((s.wordsFor s.next).map ReadyWord.v ++ missing).length :=
    nodup_subset_length_le (E.members_nodup _) fun v hv => by
      by_cases h : v ∈ (s.wordsFor s.next).map ReadyWord.v
      · exact List.mem_append.mpr (.inl h)
      · exact List.mem_append.mpr (.inr (List.mem_filter.mpr ⟨hv, by simpa using h⟩))
  rw [List.length_append, List.length_map] at hall
  have hlen : ready.length = missing.length := by simp [ready]
  have hq : E.q s.next ≤ (E.members s.next).length := by
    unfold Env.q expectedQuorum; split <;> omega
  omega

/-- **After block H only the handover is valid**, and it holds no words, no certificates and no
other transactions (FPAY-27). -/
theorem only_handover {s : State} {l : List Item} (h : s.full E) {b : Block} (hb : Ok E s l b) :
    ∃ t, b = .handover t := by
  cases b with
  | normal _ _ _ _ _ => exact (hb.1 h).elim
  | handover t => exact ⟨t, rfl⟩

/-- And before that there is no handover. -/
theorem no_early_handover {s : State} {l : List Item} {t : Nat} (h : Ok E s l (.handover t)) :
    s.closing = true ∧ E.q s.run ≤ s.ends.length := h

/-! ### What the price means -/

theorem put_mem {a x : Nat} : ∀ {l : List Nat}, x ∈ put a l ↔ x = a ∨ x ∈ l
  | [] => by simp [put]
  | b :: l => by
    unfold put
    split
    · simp
    · simp only [List.mem_cons, put_mem (l := l)]
      constructor <;> (rintro (h | h | h) <;> simp [h])

theorem put_length (a : Nat) : ∀ l : List Nat, (put a l).length = l.length + 1
  | [] => rfl
  | b :: l => by unfold put; split <;> simp [put_length a l]

theorem put_sorted (a : Nat) : ∀ {l : List Nat}, l.Pairwise (· ≥ ·) → (put a l).Pairwise (· ≥ ·)
  | [], _ => by simp [put]
  | b :: l, h => by
    have h' := List.pairwise_cons.mp h
    unfold put
    split
    · next hle =>
      refine List.pairwise_cons.mpr ⟨fun x hx => ?_, h⟩
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hle
      · exact Nat.le_trans (h'.1 x hx) hle
    · next hle =>
      refine List.pairwise_cons.mpr ⟨fun x hx => ?_, put_sorted a h'.2⟩
      rcases put_mem.mp hx with rfl | hx
      · exact Nat.le_of_lt (Nat.lt_of_not_le hle)
      · exact h'.1 x hx

theorem put_count (p : Nat → Bool) (a : Nat) : ∀ l : List Nat,
    (put a l).countP p = (a :: l).countP p
  | [] => rfl
  | b :: l => by
    unfold put
    split
    · rfl
    · simp only [List.countP_cons, put_count p a l]; omega

theorem sorted_count (p : Nat → Bool) : ∀ l : List Nat, (sorted l).countP p = l.countP p
  | [] => rfl
  | a :: l => by
    rw [sorted, put_count, List.countP_cons, List.countP_cons, sorted_count p l]

theorem sorted_length : ∀ l : List Nat, (sorted l).length = l.length
  | [] => rfl
  | a :: l => by rw [sorted, put_length, sorted_length l]; rfl

theorem sorted_sorted : ∀ l : List Nat, (sorted l).Pairwise (· ≥ ·)
  | [] => .nil
  | a :: l => put_sorted a (sorted_sorted l)

/-- From place `k` on, all entries of a list sorted from high to low are at most the one there. -/
theorem below_place : ∀ {l : List Nat} {k : Nat}, l.Pairwise (· ≥ ·) → k < l.length →
    l.length - k ≤ l.countP fun x => decide (x ≤ l.getD k 0)
  | [], _, _, h => by cases h
  | a :: l, 0, h, _ => by
    have h' := List.pairwise_cons.mp h
    have : (a :: l).countP (fun x => decide (x ≤ (a :: l).getD 0 0)) = (a :: l).length := by
      rw [List.countP_eq_length]
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · simp
      · simpa using h'.1 x hx
    omega
  | a :: l, k + 1, h, hk => by
    have h' := List.pairwise_cons.mp h
    have := below_place (k := k) h'.2 (by simpa using hk)
    simp only [List.countP_cons, List.length_cons, List.getD_cons_succ] at this ⊢
    omega

/-- **A quorum is willing to work at the price** (FPAY-4): at least `q` members of the next
committee count with a quote that is not above it. -/
theorem quorum_is_willing (s : State) :
    E.q s.next ≤ (E.members s.next).countP fun v => decide (s.quote v ≤ s.nextPrice E) := by
  have hq : E.q s.next ≤ (E.members s.next).length := by
    unfold Env.q expectedQuorum; split <;> omega
  have hp := q_pos E s.next
  have h := below_place (sorted_sorted ((E.members s.next).map s.quote))
    (k := (E.members s.next).length - E.q s.next) (by
      rw [sorted_length, List.length_map]; omega)
  rw [sorted_count, sorted_length, List.length_map, List.countP_map] at h
  have : (E.members s.next).length - ((E.members s.next).length - E.q s.next) = E.q s.next := by
    omega
  rw [this] at h
  exact h

/-! ### Blocks and the history of single entries -/

/-- The checks of signatures mean what they should (A3). -/
structure Sound (E : Env) (w : World) (s : State) : Prop where
  votes : ∀ v o sig, E.voteOk v s.epoch s.run o sig = true → (v, s.epoch, o) ∈ w.votes
  owner : ∀ o sig, E.ownerOk o sig = true → o ∈ w.signed
  ends : ∀ v sig, E.endOk v s.epoch s.run sig = true → (v, s.epoch) ∈ w.endSaid

/-- The state of the blocks and the history of entries say the same. -/
structure Linked (E : Env) (l : List Item) (s : State) : Prop where
  epoch : ep l = s.epoch
  closing : clos l = s.closing
  ends : ends l = s.ends.reverse
  members : E.P.com s.epoch = E.members s.run

theorem Steps.enter {P : Params} {w v : World} {l : List Item} {x : Item}
    (h : Steps P w { v with chain := l }) (hx : Valid P { v with chain := l } x) :
    Steps P w { v with chain := x :: l } := .tail h (.append x hx)

theorem words_enter {w : World} {s : State} (hs : Sound E w s) :
    ∀ (ws : List EndWord) {l : List Item}, ep l = s.epoch → clos l = true →
    E.P.com s.epoch = E.members s.run → (ws.map EndWord.v).Nodup →
    (∀ x ∈ ws, x.epoch = s.epoch ∧ x.root = s.run ∧ x.v ∈ E.members s.run ∧
      E.endOk x.v x.epoch x.root x.sig = true ∧ x.v ∉ ends l) →
    Steps E.P { w with chain := l } { w with chain := words l ws } ∧
      ep (words l ws) = s.epoch ∧ clos (words l ws) = true ∧
      ends (words l ws) = (ws.map EndWord.v).reverse ++ ends l
  | [], _, h1, h2, _, _, _ => ⟨.refl, h1, h2, rfl⟩
  | x :: ws, l, h1, h2, h3, hn, h => by
    obtain ⟨a1, a2, a3, a4, a5⟩ := h x List.mem_cons_self
    have hn' := List.nodup_cons.mp hn
    have hv : Valid E.P { w with chain := l } (.endWord x.v) := by
      refine ⟨h2, ?_, a5, ?_⟩
      · show x.v ∈ E.P.com (ep l)
        rw [h1, h3]; exact a3
      · show (x.v, ep l) ∈ w.endSaid
        rw [h1]; rw [a1, a2] at a4; exact hs.ends _ _ a4
    obtain ⟨b1, b2, b3, b4⟩ := words_enter hs ws (l := .endWord x.v :: l) h1 h2 h3 hn'.2
      (fun y hy => by
        obtain ⟨c1, c2, c3, c4, c5⟩ := h y (List.mem_cons_of_mem _ hy)
        refine ⟨c1, c2, c3, c4, fun hm => ?_⟩
        rcases List.mem_cons.mp (show y.v ∈ x.v :: ends l from hm) with e | hm
        · exact hn'.1 (e ▸ List.mem_map.mpr ⟨y, hy, rfl⟩)
        · exact c5 hm)
    refine ⟨(Steps.enter .refl hv).trans b1, b2, b3, ?_⟩
    show ends (words (.endWord x.v :: l) ws) = _
    rw [b4]
    simp [ends]

theorem pays_enter {w : World} {s : State} (hs : Sound E w s)
    (hm : E.P.com s.epoch = E.members s.run) :
    ∀ (cs : List Certificate) {l : List Item}, ep l = s.epoch → CertsOk E s l cs →
    Steps E.P { w with chain := l } { w with chain := pays s.epoch l cs } ∧
      ep (pays s.epoch l cs) = s.epoch ∧ clos (pays s.epoch l cs) = clos l ∧
      ends (pays s.epoch l cs) = ends l
  | [], _, h1, _ => ⟨.refl, h1, rfl, rfl⟩
  | c :: cs, l, h1, ⟨h, hcs⟩ => by
    have hv : Valid E.P { w with chain := l } (.pay s.epoch c.order) := by
      refine ⟨h1.symm, ⟨hs.owner _ _ h.owner, c.votes.map Prod.fst, h.different, ?_, ?_⟩,
        h.checks, h.coins⟩
      · rw [List.length_map, h.count]
        unfold Env.q Params.q; rw [hm]
      · intro v hv
        obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hv
        obtain ⟨m1, m2⟩ := h.votes x hx
        rw [h.epoch, h.root] at m2
        exact ⟨by rw [hm]; exact m1, hs.votes _ _ _ m2⟩
    obtain ⟨b1, b2, b3, b4⟩ := pays_enter hs hm cs (l := .pay s.epoch c.order :: l) h1 hcs
    exact ⟨(Steps.enter .refl hv).trans b1, b2, b3, b4⟩

theorem rest_enter {w : World} {e : Nat} : ∀ (os : List Other) {l : List Item}, ep l = e →
    OthersOk E l os → Steps E.P { w with chain := l } { w with chain := rest l os } ∧
      ep (rest l os) = e ∧ clos (rest l os) = clos l ∧ ends (rest l os) = ends l
  | [], _, h1, _ => ⟨.refl, h1, rfl, rfl⟩
  | .deposit r :: os, l, h1, ⟨h, hos⟩ => by
    obtain ⟨b1, b2, b3, b4⟩ := rest_enter (w := w) os (l := .deposit r :: l) h1 hos
    exact ⟨(Steps.enter .refl (show Valid E.P { w with chain := l } (.deposit r) from h)).trans b1,
      b2, b3, b4⟩
  | .keyChange a :: os, l, h1, hos => by
    obtain ⟨b1, b2, b3, b4⟩ := rest_enter (w := w) os (l := .keyChange a :: l) h1 hos
    exact ⟨(Steps.enter .refl (show Valid E.P { w with chain := l } (.keyChange a) from
      trivial)).trans b1, b2, b3, b4⟩
  | .decide _ :: os, _, h1, hos => rest_enter os h1 hos
  | .wish _ :: os, _, h1, hos => rest_enter os h1 hos

/-- **A valid block is a piece of the history of single entries.** So everything proved about
that history holds for blocks: no coin is spent twice, a settled payment survives, and so on.
The members of the next committee are known at the handover, which is what `hnext` says. -/
theorem block_is_history {w : World} {s : State} (hs : Sound E w s) (hl : Linked E w.chain s)
    {b : Block} (hok : Ok E s w.chain b)
    (hnext : ∀ t, b = .handover t → E.P.com (s.epoch + 1) = E.members s.next) :
    Steps E.P w { w with chain := entries E s w.chain b } ∧
      Linked E (entries E s w.chain b) (step E s b) := by
  classical
  cases b with
  | handover t =>
    obtain ⟨hc, hq⟩ := hok
    refine ⟨Steps.enter (l := w.chain) .refl ⟨⟨hl.closing.trans hc, ?_⟩, ?_⟩, ?_, rfl, rfl, ?_⟩
    · show (ends w.chain).length ≥ E.P.q (ep w.chain)
      rw [hl.ends, List.length_reverse, hl.epoch]
      unfold Env.q at hq; unfold Params.q; rw [hl.members]; exact hq
    · intro r hr
      simpa using (List.mem_filter.mp hr).2
    · show ep w.chain + 1 = s.epoch + 1
      rw [hl.epoch]
    · exact hnext t rfl
  | normal t ready ends_ certs others =>
    obtain ⟨_, hr, he, hcs, hos⟩ := hok
    obtain ⟨g1, g2, g3, g4, g5, _⟩ := decideNext_epoch (afterWords E s t ready ends_).closing others
      (afterWords E s t ready ends_)
    -- the words
    have hw : Steps E.P w { w with chain := words w.chain ends_ } ∧
        ep (words w.chain ends_) = s.epoch ∧ clos (words w.chain ends_) = s.closing ∧
        ends (words w.chain ends_) = (ends_.map EndWord.v).reverse ++ ends w.chain := by
      cases ends_ with
      | nil => exact ⟨.refl, hl.epoch, hl.closing, rfl⟩
      | cons x ws =>
        have hc : s.closing = true := (he.2 x List.mem_cons_self).1
        have := words_enter (l := w.chain) hs (x :: ws) hl.epoch (hl.closing.trans hc) hl.members
          he.1 fun y hy => by
            obtain ⟨_, h2, h3, h4, h5, h6⟩ := he.2 y hy
            exact ⟨h2, h3, h4, h5, by rw [hl.ends]; simpa using h6⟩
        rw [hc]; exact this
    obtain ⟨w1, w2, w3, w4⟩ := hw
    obtain ⟨p1, p2, p3, p4⟩ := pays_enter hs hl.members certs w2 hcs
    obtain ⟨r1, r2, r3, r4⟩ := rest_enter (w := w) others p2 hos
    have all := (w1.trans p1).trans r1
    have hends : ends (rest (pays s.epoch (words w.chain ends_) certs) others)
        = (step E s (.normal t ready ends_ certs others)).ends.reverse := by
      have : (step E s (.normal t ready ends_ certs others)).ends
          = s.ends ++ ends_.map EndWord.v := g4
      rw [this, r4, p4, w4, hl.ends, List.reverse_append]
    have hmem : E.P.com (step E s (.normal t ready ends_ certs others)).epoch
        = E.members (step E s (.normal t ready ends_ certs others)).run := by
      have h1 : (step E s (.normal t ready ends_ certs others)).epoch = s.epoch := g1
      have h2 : (step E s (.normal t ready ends_ certs others)).run = s.run := g5
      rw [h1, h2]; exact hl.members
    have hep : (step E s (.normal t ready ends_ certs others)).epoch = s.epoch := g1
    have hcl : (step E s (.normal t ready ends_ certs others)).closing
        = (afterWords E s t ready ends_).closing := g2
    simp only [entries]
    split
    · next h =>
      refine ⟨Steps.enter all trivial, ?_, ?_, hends, hmem⟩
      · rw [hep]; exact r2
      · rw [hcl, h.2]; rfl
    · next h =>
      refine ⟨all, ?_, ?_, hends, hmem⟩
      · rw [hep]; exact r2
      · rw [hcl, r3, p3, w3]
        cases hc : s.closing with
        | true => simp [afterWords, hc]
        | false =>
          cases ha : (afterWords E s t ready ends_).closing with
          | false => rfl
          | true => exact (h ⟨hc, ha⟩).elim

end FastPayEpoch.Blocks
