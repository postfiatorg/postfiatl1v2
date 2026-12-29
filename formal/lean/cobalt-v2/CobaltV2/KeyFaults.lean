/-!
The draft on adding a coin key: what was wrong with earlier forms of its rules, as small examples, and that
the present rules pass the same examples. `Old` is the first form. `Between` has one key for each
dealer, and keys that stay pending from slot to slot. `Now` is the present form.

An example shows what one validator supports, from what it knows. That the rules hold in the whole
protocol is proved in `Keys.lean`. Dealers and keys are numbers here.
-/

namespace CobaltV2.KeyFaults

inductive Change
  | add (e x : Nat)
  | remove (e x : Nat)
  | other
  deriving DecidableEq

/-- What a validator knows: the changes ratified in the slots below, the oldest first; the
ALLOW(e, x, g) for which it has weak support; and the additions `(e, x, n)` that are valid values
of a slot, where `n` is the number of keys that `e` had had before that slot. -/
structure Known where
  hist : List Change
  allowed : List (Nat × Nat × Nat)
  valid : List (Nat × Nat × Nat)

/-- The keys on the list. -/
def list : List (Nat × Nat) → List Change → List (Nat × Nat)
  | L, [] => L
  | L, .add e x :: h => list (L ++ [(e, x)]) h
  | L, .remove e x :: h => list (L.filter (· != (e, x))) h
  | L, .other :: h => list L h

/-- All keys that have ever been on it. -/
def ever : List (Nat × Nat) → List Change → List (Nat × Nat)
  | L, [] => L
  | L, .add e x :: h => ever (L ++ [(e, x)]) h
  | L, _ :: h => ever L h

/-- The start block has one key, 100, of dealer 9. -/
def start : List (Nat × Nat) := [(9, 100)]

def hasKey (s : Known) (e : Nat) : Bool := (list start s.hist).any (·.1 == e)

/-! ### The rules as they were -/

namespace Old

/-- Pending until some slot ratifies it. -/
def pending (s : Known) (e x : Nat) : Bool :=
  s.valid.any (fun v => v.1 == e && v.2.1 == x) && !(ever start s.hist).contains (e, x)

def anyPending (s : Known) : Bool := s.valid.any fun v => pending s v.1 v.2.1

/-- What a validator may support, with the yes of its operator for everything. -/
def supports (s : Known) : Change → Bool
  | .add e x => !hasKey s e && s.allowed.any (fun v => v.1 == e && v.2.1 == x) &&
      (!anyPending s || pending s e x)
  | .remove e x => (list start s.hist).contains (e, x) && !anyPending s
  | .other => !anyPending s

/-- Fault 1. Key 7 of dealer 1 was removed. The old ALLOWs are enough to bring it back. -/
theorem removed_key_returns :
    supports ⟨[.add 1 7, .remove 1 7], [(1, 7, 0)], [(1, 7, 0)]⟩ (.add 1 7) = true := by decide

/-- Fault 2. Dealer 1 dealt the keys 7 and 8 at once, and both became valid values of one slot. Key 7
won it. Now key 8 stays pending and may not be supported, and so nothing at all is. -/
theorem one_liar_stops_all (c : Change) :
    supports ⟨[.add 1 7], [(1, 7, 0), (1, 8, 0)], [(1, 7, 0), (1, 8, 0)]⟩ c = false := by
  cases c with
  | add e x =>
    by_cases he : e = 1
    · subst he; simp [supports, hasKey, list, start]
    · have h : ¬ (1 = e) := fun h => he h.symm
      simp [supports, h]
  | remove e x =>
    have h : anyPending ⟨[.add 1 7], [(1, 7, 0), (1, 8, 0)], [(1, 7, 0), (1, 8, 0)]⟩ = true := by
      decide
    simp [supports, h]
  | other => decide

/-- Fault 3. Two dealers with the same key: the second one could follow the first. The list then
holds one key twice, and a list kept as a set gives other coins than one kept by dealer. -/
theorem same_key_twice :
    supports ⟨[.add 1 7], [(1, 7, 0), (2, 7, 0)], []⟩ (.add 2 7) = true ∧
      (list start [.add 1 7, .add 2 7]).map (·.2) = [100, 7, 7] := by decide

/-- Fault 4. Dealer 1 dealt the keys 7 and 8 at once. Key 7 was added and later removed. Then key 8
comes on the list by old ALLOWs, although its holders may have left. -/
theorem second_key_follows :
    supports ⟨[.add 1 7, .other, .remove 1 7], [(1, 7, 0), (1, 8, 0)], [(1, 7, 0)]⟩ (.add 1 8) =
      true := by decide

end Old

/-! ### One key for each dealer, and pending keys -/

namespace Between

def free (s : Known) (e x : Nat) : Bool :=
  !(ever start s.hist).any fun q => q.1 == e || q.2 == x

def pending (s : Known) (e x : Nat) : Bool :=
  free s e x && s.valid.any fun v => v.1 == e && v.2.1 == x

def anyPending (s : Known) : Bool := s.valid.any fun v => pending s v.1 v.2.1

/-- The third number of `allowed` is the slot for which the ALLOWs are. -/
def supports (s : Known) : Change → Bool
  | .add e x => free s e x &&
      (pending s e x || (s.allowed.contains (e, x, s.hist.length) && !anyPending s))
  | .remove e x => (list start s.hist).contains (e, x) && 2 ≤ (list start s.hist).length &&
      !anyPending s
  | .other => !anyPending s

theorem removed_key_stays_away :
    supports ⟨[.add 1 7, .remove 1 7], [(1, 7, 2)], [(1, 7, 0)]⟩ (.add 1 7) = false := by decide

/-- One liar with two keys at once. After key 7, key 8 is void, now and after the removal. -/
theorem second_key_is_void :
    let s (h : List Change) : Known := ⟨h, [(1, 8, h.length)], [(1, 7, 0), (1, 8, 0)]⟩
    supports (s [.add 1 7]) .other = true ∧ supports (s [.add 1 7]) (.remove 1 7) = true ∧
      supports (s [.add 1 7]) (.add 1 8) = false ∧
      supports (s [.add 1 7, .remove 1 7]) (.add 1 8) = false ∧
      supports (s [.add 1 7, .remove 1 7]) .other = true := by decide

theorem same_key_once :
    supports ⟨[.add 1 7], [(2, 7, 1)], [(2, 7, 0)]⟩ (.add 2 7) = false := by decide

/-- Two dealers with two keys each, all four valid in one slot: two slots, and all is free. -/
theorem two_dealers_two_keys :
    let v := [(1, 7, 0), (1, 8, 0), (2, 5, 0), (2, 6, 0)]
    let s (h : List Change) : Known := ⟨h, [], v⟩
    supports (s [.other]) .other = false ∧
      supports (s [.other, .add 1 7]) .other = false ∧
      supports (s [.other, .add 1 7]) (.add 1 8) = false ∧
      supports (s [.other, .add 1 7]) (.add 2 6) = true ∧
      supports (s [.other, .add 1 7, .add 2 6]) .other = true := by decide

/-- A removal waits while the key of another dealer is pending, and goes through after it. -/
theorem removal_waits_one_slot :
    let s (h : List Change) : Known := ⟨h, [], [(1, 7, 0), (2, 5, 1)]⟩
    supports (s [.add 1 7]) (.remove 1 7) = false ∧
      supports (s [.add 1 7]) (.add 2 5) = true ∧
      supports (s [.add 1 7, .add 2 5]) (.remove 1 7) = true := by decide

/-- The last key stays. -/
theorem last_key_stays : supports ⟨[], [], []⟩ (.remove 9 100) = false := by decide

/-- One more gap, for six validators with `q = 5`, if a validator may stop collecting the ACCEPTs
of an old slot. Four know that key 7 is a valid value, the fifth one does not, because it had
stopped, and it has no weak support for ALLOW. The liar is silent. Then no change gets five votes.
-/
theorem stopping_early_blocks (c : Change) :
    let knows : Known := ⟨[.other], [(1, 7, 1)], [(1, 7, 0)]⟩
    let late : Known := ⟨[.other], [], []⟩
    ([knows, knows, knows, knows, late].filter fun s => supports s c).length < 5 := by
  intro knows late
  have h : ¬ (supports knows c = true ∧ supports late c = true) := by
    cases c with
    | add e x => simp [supports, late, pending, anyPending]
    | remove e x =>
      have h : anyPending knows = true := by decide
      simp [supports, h]
    | other => decide
  cases h1 : supports knows c <;> cases h2 : supports late c <;> simp_all

/-- A key that was never ratified, and whose holders leave. Six validators with `t = 1`; dealer 6
lies. The honest members 1 to 5 got shares of key 7, but only member 1 vouched for it, and dealer 6
kept its own ALLOW back. So nothing happened. Later 2 to 5 leave and 10 to 13 come. Now dealer 6
sends its ALLOW: two ALLOWs are weak support for everybody. With ALLOWs that stay good for ever the
key comes on the list, and only one working holder is left where two are needed. -/
theorem old_allow_brings_dead_key :
    let members := [1, 6, 10, 11, 12, 13]
    let vouched := [1, 6]
    let holders := [1, 2, 3, 4, 5]
    let working := [1, 10, 11, 12, 13]
    2 ≤ (members.filter vouched.contains).length ∧
      (working.filter holders.contains).length < 2 := by decide

/-- The same with an ACCEPT that a liar holds back. In an old slot only member 1 sent ACCEPT for key 7.
It is kept, and since one is not weak support, the key is pending for nobody and 2 to 5 may leave.
Then dealer 6 sends its ACCEPT. Two are weak support, so 10 to 13 send theirs, and with member 1 they
are the five that make the key a valid value. It is pending then and needs no ALLOW. -/
theorem late_accept_brings_dead_key :
    let members := [1, 6, 10, 11, 12, 13]
    let early := [1]
    let late := [1, 6]
    let passed_on := [1, 10, 11, 12, 13]
    let holders := [1, 2, 3, 4, 5]
    let working := [1, 10, 11, 12, 13]
    (members.filter early.contains).length < 2 ∧ 2 ≤ (members.filter late.contains).length ∧
      5 ≤ (members.filter passed_on.contains).length ∧
      (working.filter holders.contains).length < 2 := by decide

/-- Vouching anew in every slot is not enough either, if `t + 1` vouchers suffice and one is not asked
for the others. Members 1 and 6 hold shares from the time of 2 to 5. Both vouch now, and only one of
them is honest. With `2t + 1` vouchers they are too few. -/
theorem two_vouchers_are_too_few :
    let members := [1, 6, 10, 11, 12, 13]
    let vouch_now := [1, 6]
    let honest_holders := [1]
    2 ≤ (members.filter vouch_now.contains).length ∧
      (members.filter honest_holders.contains).length < 2 ∧
      (members.filter vouch_now.contains).length < 3 := by decide

end Between

/-! ### The present rules -/

namespace Now

/-- `vouched` are the keys `(e, x, k)` for which `2t + 1` members of an own subset vouch in slot
`k`. -/
structure Known where
  hist : List Change
  vouched : List (Nat × Nat × Nat)

def free (s : Known) (e x : Nat) : Bool :=
  !(ever start s.hist).any fun q => q.1 == e || q.2 == x

def supports (s : Known) : Change → Bool
  | .add e x => free s e x && s.vouched.contains (e, x, s.hist.length)
  | .remove e x => (list start s.hist).contains (e, x) && 2 ≤ (list start s.hist).length
  | .other => true

theorem removed_key_stays_away :
    supports ⟨[.add 1 7, .remove 1 7], [(1, 7, 2)]⟩ (.add 1 7) = false := by decide

/-- One liar with two keys at once: it gets one of them, once. -/
theorem second_key_is_void :
    let s (h : List Change) : Known := ⟨h, [(1, 7, h.length), (1, 8, h.length)]⟩
    supports (s []) (.add 1 7) = true ∧ supports (s []) (.add 1 8) = true ∧
      supports (s [.add 1 7]) (.add 1 8) = false ∧
      supports (s [.add 1 7]) (.remove 1 7) = true ∧
      supports (s [.add 1 7, .remove 1 7]) (.add 1 8) = false := by decide

theorem same_key_once : supports ⟨[.add 1 7], [(2, 7, 1)]⟩ (.add 2 7) = false := by decide

/-- What was vouched for in an old slot counts for nothing. -/
theorem old_slot_does_not_matter : supports ⟨[.other], [(1, 7, 0)]⟩ (.add 1 7) = false := by decide

/-- Whatever a validator knows about keys, it is free to support any other change. So the four who
know of a key and the fifth who does not never stand against each other. -/
theorem others_are_free (s : Known) : supports s .other = true := rfl

theorem last_key_stays : supports ⟨[], []⟩ (.remove 9 100) = false := by decide

/-! Vouching on demand, for six members with `t = 1`. A member vouches once it has the INIT, or weak
support (two) for the ECHO; it supports with three ALLOWs, and then ECHOs. -/

/-- One step for all: who has the INIT or two ECHOs vouches, who has three ALLOWs echoes. -/
def round (honest init : List Nat) (st : List Nat × List Nat) : List Nat × List Nat :=
  let allows := honest.filter fun m => init.contains m || 2 ≤ st.2.length || st.1.contains m
  let echoes := honest.filter fun m => (st.2.contains m || 3 ≤ allows.length) &&
    (init.contains m || 2 ≤ st.2.length || 3 ≤ allows.length)
  (allows, echoes)

def run (honest init : List Nat) : Nat → List Nat × List Nat
  | 0 => ([], [])
  | n + 1 => round honest init (run honest init n)

/-- An honest dealer whose INIT reaches all: in two steps all five vouch and all five echo, so the
key gets its five ECHOs when nothing competes. -/
theorem honest_dealer_gets_in :
    run [1, 2, 3, 4, 5] [1, 2, 3, 4, 5] 2 = ([1, 2, 3, 4, 5], [1, 2, 3, 4, 5]) := by decide

/-- A liar shows its INIT to members 1 and 2 only. Two ALLOWs are too few, and nothing happens, for
ever. Only its own key is concerned, since a key blocks no other change. -/
theorem liar_shows_few : run [1, 2, 3, 4, 5] [1, 2] 5 = ([1, 2], []) := by decide

/-- If it shows the INIT to three, the key goes through, and it holds enough honest holders. -/
theorem liar_shows_three : (run [1, 2, 3, 4, 5] [1, 2, 3] 3).2 = [1, 2, 3, 4, 5] := by decide

/-! ### The sharing with two commitments of one liar (COB-9 (a))

Six members, `t = 1`: `⌈(n + t + 1) / 2⌉ = 4` ECHOs or `t + 1 = 2` READYs give a READY, `2t + 1 = 3`
READYs the share. Dealer 6 lies: it deals `C1` to 1, 2 and 3, `C2` to 4 and 5, and echoes and is
ready for `C1`. A member echoes only for the DEAL it answered and is ready once per sharing. -/

/-- Who gets a share of `C1`, if 4 and 5 count the ECHOs and READYs of `C1` or ignore them. -/
def shares (count_other : Bool) : List Nat :=
  let echo1 := [1, 2, 3, 6]
  let ready1 := if 4 ≤ echo1.length then [1, 2, 3, 6] else []
  let late := if count_other && 2 ≤ ready1.length then [4, 5] else []
  ([1, 2, 3, 4, 5].filter fun m => (ready1.contains m || late.contains m) &&
    3 ≤ (ready1 ++ late).length)

/-- Counting for each `C` separately: all five honest members get a share. -/
theorem counting_each_c_holds : shares true = [1, 2, 3, 4, 5] := by decide

/-- Taking part only in the first sharing seen breaks it: 4 and 5 never get a share. -/
theorem first_sharing_only_breaks : shares false = [1, 2, 3] := by decide

/-- `C2` can never get its READYs: 4, 5 and 6 are three ECHOs, and four are needed. So "once per
sharing" never makes 4 and 5 ready for another `C`. -/
theorem other_c_stays_short : ([4, 5, 6].length < 4) ∧ ([6].length < 2) := by decide

end Now

end CobaltV2.KeyFaults
