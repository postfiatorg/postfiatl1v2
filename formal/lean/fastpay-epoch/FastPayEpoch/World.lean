import FastPayEpoch.Quorum

/-!
# The protocol of docs/specs/fastpay-v2.md as a transition system

One committed history (A4), any number of validators, each with its own view of
it. The history is a list of single entries, newest first. A block is several
entries in a row. Validators may stop between any two entries, which allows more
behaviour than whole blocks do.

Signatures are modelled by the lists `votes`, `rcpts`, `endSaid` and `signed`
(A3): a signature exists exactly when its owner has made it. A faulty member of
epoch `e` may sign anything for epoch `e` at any time and may hold any local state.
-/
namespace FastPayEpoch

abbrev V := ValidatorId
/-- A coin reference: ID and version. -/
abbrev Ref := Nat

/-- FPAY-1. `body` stands for outputs, credited account, fee and memos. -/
structure Order where
  payer : Nat
  key : Nat
  last : Nat
  ins : List Ref
  body : Nat
deriving DecidableEq

inductive Item where
  | pay (e : Nat) (o : Order)
  | deposit (r : Ref)
  | keyChange (a : Nat)
  | closing
  | endWord (v : V)
  /-- `rs`: coins that root keys take back at this moment (FPAY-5, 27). -/
  | handover (rs : List Ref)
deriving DecidableEq

structure Params where
  f : Nat
  com : Nat → List V
  bad : Nat → List V
  /-- FPAY-2: references of the coins an order makes. -/
  outs : Order → List Ref
  /-- Coins at the start (FPAY-33). -/
  genesis : Ref → Prop
  /-- Sums, fee and signature kind: fixed for an epoch (FPAY-3, 4, 14, 23). -/
  good : Nat → Order → Prop
  com_nodup : ∀ e, (com e).Nodup
  bft : ∀ e, (com e).length ≥ 3 * f + 1
  bad_le : ∀ e, (bad e).length ≤ f

def Params.q (P : Params) (e : Nat) : Nat := expectedQuorum (P.com e).length

/-! ### What the history says -/

def bump : Item → Nat
  | .handover _ => 1
  | _ => 0

/-- Number of the running epoch. -/
def ep : List Item → Nat
  | [] => 0
  | x :: l => ep l + bump x

/-- FPAY-19: is the running epoch closing? -/
def clos : List Item → Bool
  | [] => false
  | x :: l => match x with
    | .closing => true
    | .handover _ => false
    | _ => clos l

/-- End words of the running epoch. -/
def ends : List Item → List V
  | [] => []
  | x :: l => match x with
    | .endWord v => v :: ends l
    | .handover _ => []
    | _ => ends l

/-- Number of the present key of account `a` (FPAY-30). -/
def present (a : Nat) : List Item → Nat
  | [] => 0
  | x :: l => if x = .keyChange a then present a l + 1 else present a l

/-- FPAY-30: `k` was the present key of `a` at some moment of the running epoch. -/
def allowed (a k : Nat) : List Item → Prop
  | [] => k = 0
  | x :: l => match x with
    | .handover _ => k = present a l
    | .keyChange b => allowed a k l ∨ k = present a (.keyChange b :: l)
    | _ => allowed a k l

def made (P : Params) (l : List Item) (r : Ref) : Prop :=
  P.genesis r ∨ Item.deposit r ∈ l ∨ ∃ e o, Item.pay e o ∈ l ∧ r ∈ P.outs o

/-- A coin is gone if a payment in the history spent it or a root key took it back. -/
def used (l : List Item) (r : Ref) : Prop :=
  (∃ e o, Item.pay e o ∈ l ∧ r ∈ o.ins) ∨ ∃ rs, Item.handover rs ∈ l ∧ r ∈ rs

/-- Every coin of the order is unspent. -/
def Unspent (P : Params) (l : List Item) (o : Order) : Prop :=
  ∀ r ∈ o.ins, made P l r ∧ ¬ used l r

/-! ### Validators and their state -/

structure Loc where
  vw : List Item
  lock : Ref → Option Order
  hand : List Order

structure World where
  chain : List Item
  votes : List (V × Nat × Order)
  rcpts : List (V × Nat × Order)
  endSaid : List (V × Nat)
  signed : List Order
  loc : V → Loc

def Loc.e (L : Loc) : Nat := ep L.vw

/-- FPAY-12: the ledger as seen, plus the certificates that are in no block yet. -/
def Loc.work (L : Loc) : List Item := L.hand.map (.pay L.e) ++ L.vw

/-- FPAY-9: exactly q votes of different members for one epoch. -/
def Cert (P : Params) (w : World) (e : Nat) (o : Order) : Prop :=
  o ∈ w.signed ∧ ∃ vs : List V, vs.Nodup ∧ vs.length = P.q e ∧
    ∀ v ∈ vs, v ∈ P.com e ∧ (v, e, o) ∈ w.votes

/-- FPAY-15: q receipts of different members. -/
def Settled (P : Params) (w : World) (e : Nat) (o : Order) : Prop :=
  ∃ vs : List V, vs.Nodup ∧ vs.length ≥ P.q e ∧
    ∀ v ∈ vs, v ∈ P.com e ∧ (v, e, o) ∈ w.rcpts

/-- FPAY-10 against the state `l`: all checks except the coins. -/
def Checks (P : Params) (l : List Item) (o : Order) : Prop :=
  P.good (ep l) o ∧ ep l ≤ o.last ∧ allowed o.payer o.key l ∧ o.ins ≠ [] ∧ o.ins.Nodup

/-- FPAY-20 and FPAY-27: what may follow the history. -/
def Valid (P : Params) (w : World) : Item → Prop
  | .pay e o => e = ep w.chain ∧ Cert P w e o ∧ Checks P w.chain o ∧ Unspent P w.chain o
  | .deposit r => ¬ made P w.chain r
  | .keyChange _ => True
  | .closing => True
  | .endWord v => clos w.chain = true ∧ v ∈ P.com (ep w.chain) ∧ v ∉ ends w.chain ∧
      (v, ep w.chain) ∈ w.endSaid
  | .handover rs => (clos w.chain = true ∧ (ends w.chain).length ≥ P.q (ep w.chain)) ∧
      ∀ r ∈ rs, made P w.chain r ∧ ¬ used w.chain r

/-- What a validator does with the next entry of a committed block (FPAY-22, 28). -/
def recv (L : Loc) (x : Item) : Loc := match x with
  | .handover _ => { vw := x :: L.vw, lock := fun _ => none, hand := [] }
  | .pay _ o => { L with vw := x :: L.vw, hand := L.hand.filter (fun y => decide (y ≠ o)) }
  | _ => { L with vw := x :: L.vw }

def upd (g : V → Loc) (v : V) (L : Loc) : V → Loc := fun u => if u = v then L else g u

/-- FPAY-6 and FPAY-7 at validator state `L`. -/
def MayLock (P : Params) (w : World) (L : Loc) (o : Order) : Prop :=
  o ∈ w.signed ∧ clos L.vw = false ∧ P.good L.e o ∧ L.e ≤ o.last ∧
  o.key = present o.payer L.vw ∧ o.ins ≠ [] ∧ o.ins.Nodup ∧
  Unspent P L.work o ∧ ∀ r ∈ o.ins, L.lock r = none ∨ L.lock r = some o

def Loc.locked (L : Loc) (o : Order) : Loc :=
  { L with lock := fun r => if r ∈ o.ins then some o else L.lock r }

inductive Step (P : Params) (w : World) : World → Prop
  /-- An owner signs an order. Nothing keeps him from signing several. -/
  | sign (o : Order) : Step P w { w with signed := o :: w.signed }
  /-- A block entry is committed. -/
  | append (x : Item) (h : Valid P w x) : Step P w { w with chain := x :: w.chain }
  /-- A validator learns the next committed entry. -/
  | commit (v : V) (x : Item) (h : (x :: (w.loc v).vw) <:+ w.chain) :
      Step P w { w with loc := upd w.loc v (recv (w.loc v) x) }
  /-- FPAY-13: lock, but hold back the vote. -/
  | lock (v : V) (o : Order) (h : MayLock P w (w.loc v) o) :
      Step P w { w with loc := upd w.loc v ((w.loc v).locked o) }
  /-- FPAY-6 to 8. -/
  | vote (v : V) (o : Order) (h : MayLock P w (w.loc v) o) :
      Step P w { w with
        loc := upd w.loc v ((w.loc v).locked o)
        votes := (v, (w.loc v).e, o) :: w.votes }
  /-- FPAY-10 to 12, 25: only while the epoch is open. -/
  | carry (v : V) (o : Order) (hc : clos (w.loc v).vw = false)
      (cert : Cert P w (w.loc v).e o) (chk : Checks P (w.loc v).vw o)
      (coins : Unspent P (w.loc v).work o) :
      Step P w { w with
        loc := upd w.loc v { w.loc v with hand := o :: (w.loc v).hand }
        rcpts := (v, (w.loc v).e, o) :: w.rcpts }
  /-- A receipt for a payment that a committed block holds. -/
  | again (v : V) (o : Order) (h : Item.pay (w.loc v).e o ∈ (w.loc v).vw) :
      Step P w { w with rcpts := (v, (w.loc v).e, o) :: w.rcpts }
  /-- FPAY-26. -/
  | sayEnd (v : V) (hc : clos (w.loc v).vw = true) (hh : (w.loc v).hand = []) :
      Step P w { w with endSaid := (v, (w.loc v).e) :: w.endSaid }
  /-- A faulty member of epoch `e` signs what it likes for `e`. -/
  | badVote (v : V) (e : Nat) (o : Order) (h : v ∈ P.bad e) :
      Step P w { w with votes := (v, e, o) :: w.votes }
  | badRcpt (v : V) (e : Nat) (o : Order) (h : v ∈ P.bad e) :
      Step P w { w with rcpts := (v, e, o) :: w.rcpts }
  | badEnd (v : V) (e : Nat) (h : v ∈ P.bad e) :
      Step P w { w with endSaid := (v, e) :: w.endSaid }
  /-- Its locks and lists may be anything (lost memory, FPAY-29). It follows the blocks. -/
  | badLoc (v : V) (lock : Ref → Option Order) (hand : List Order)
      (h : v ∈ P.bad (w.loc v).e) :
      Step P w { w with loc := upd w.loc v { vw := (w.loc v).vw, lock := lock, hand := hand } }

def World.init : World :=
  { chain := [], votes := [], rcpts := [], endSaid := [], signed := []
    loc := fun _ => { vw := [], lock := fun _ => none, hand := [] } }

inductive Reach (P : Params) : World → Prop
  | init : Reach P World.init
  | step {w w' : World} (h : Reach P w) (s : Step P w w') : Reach P w'

end FastPayEpoch
