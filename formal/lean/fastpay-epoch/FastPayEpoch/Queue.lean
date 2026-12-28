import FastPayEpoch.Working

/-! # 6. Every carried-out certificate gets into a block (FPAY-22) -/
namespace FastPayEpoch

variable {α : Type} [DecidableEq α]

/-- The proposer's walk through its queue. `stand acc x`: `x` can stand in this block after
the entries `acc` chosen so far. `fits acc x`: it passes no limit of the block. The walk stops
at the first entry that can stand and does not fit. An entry that cannot stand is passed over. -/
def fill (stand fits : List α → α → Bool) : List α → List α → List α
  | _, [] => []
  | acc, x :: q =>
    if stand acc x then
      if fits acc x then x :: fill stand fits (acc ++ [x]) q else []
    else fill stand fits acc q

/-- Entries that stand before the first `c`. -/
def before (c : α) : List α → List α
  | [] => []
  | x :: q => if x = c then [] else x :: before c q

/-- If `c` or an entry before it can stand, the block takes `c` or an entry before it. -/
theorem fill_takes {stand fits : List α → α → Bool} {c : α} : ∀ {q : List α},
    (∀ x ∈ q, stand [] x = true → fits [] x = true) →
    (∃ x, (x = c ∧ c ∈ q ∨ x ∈ before c q) ∧ stand [] x = true) →
    ∃ y ∈ fill stand fits [] q, y = c ∨ y ∈ before c q
  | [], _, h => by
    obtain ⟨x, h | h, _⟩ := h
    · cases h.2
    · cases h
  | x :: q, one, h => by
    by_cases s : stand [] x = true
    · have f := one x List.mem_cons_self s
      refine ⟨x, by simp [fill, s, f], ?_⟩
      by_cases e : x = c
      · exact .inl e
      · right; simp [before, e]
    · have s' : stand [] x = false := by simpa using s
      obtain ⟨y, hy, sy⟩ := h
      have hne : x ≠ c := by
        intro e
        rcases hy with ⟨rfl, _⟩ | hy
        · rw [← e, s'] at sy; cases sy
        · simp [before, e] at hy
      have ynx : y ≠ x := by intro e; rw [e, s'] at sy; cases sy
      have : ∃ z, (z = c ∧ c ∈ q ∨ z ∈ before c q) ∧ stand [] z = true := by
        refine ⟨y, ?_, sy⟩
        rcases hy with ⟨rfl, hy⟩ | hy
        · rw [List.mem_cons] at hy
          exact .inl ⟨rfl, hy.resolve_left ynx⟩
        · right; simpa [before, hne, ynx] using hy
      obtain ⟨z, hz, hzz⟩ := fill_takes (fun x hx => one x (List.mem_cons_of_mem _ hx)) this
      refine ⟨z, by simpa [fill, s'] using hz, ?_⟩
      exact hzz.imp id (fun h => by simp [before, hne, h])

/-- What is left of the queue after a committed block: `gone x` holds for entries that the
block holds or that can never become valid. New entries go to the end. -/
def after (gone : α → Bool) (new q : List α) : List α := q.filter (fun x => !gone x) ++ new

theorem before_append {c : α} : ∀ {q : List α} (n : List α), c ∈ q →
    before c (q ++ n) = before c q
  | [], _, h => by cases h
  | x :: q, n, h => by
    by_cases e : x = c
    · simp [before, e]
    · have := before_append n (List.mem_of_ne_of_mem (fun h => e h.symm) h)
      simp [before, e, this]

theorem before_filter {c : α} {gone : α → Bool} (hc : gone c = false) : ∀ (q : List α),
    before c (q.filter fun x => !gone x) = (before c q).filter (fun x => !gone x)
  | [] => rfl
  | x :: q => by
    by_cases e : x = c
    · subst e; simp [before, hc]
    · by_cases g : gone x = true
      · simp [before, e, g, before_filter hc q]
      · simp [before, e, g, before_filter hc q]

/-- **6a. The number of entries before `c` never grows** while `c` waits. -/
theorem queue_never_grows_before {c : α} {gone : α → Bool} {new q : List α} (hq : c ∈ q)
    (hc : gone c = false) :
    c ∈ after gone new q ∧ (before c (after gone new q)).length ≤ (before c q).length := by
  have m : c ∈ q.filter (fun x => !gone x) := List.mem_filter.mpr ⟨hq, by simp [hc]⟩
  refine ⟨List.mem_append.mpr (.inl m), ?_⟩
  rw [after, before_append _ m, before_filter hc]
  exact List.length_filter_le _ _

theorem filter_lt {g : α → Bool} {y : α} : ∀ {l : List α}, y ∈ l → g y = false →
    (l.filter g).length < l.length
  | [], h, _ => by cases h
  | x :: l, h, hy => by
    by_cases e : x = y
    · subst e
      rw [List.filter_cons_of_neg (by simp [hy])]
      exact Nat.lt_succ_of_le (List.length_filter_le _ _)
    · have ih := filter_lt (List.mem_of_ne_of_mem (fun h => e h.symm) h) hy
      by_cases gx : g x = true
      · rw [List.filter_cons_of_pos gx]; simp only [List.length_cons]; omega
      · rw [List.filter_cons_of_neg gx]; simp only [List.length_cons]; omega

/-- One validator's queue over time. At step `n` a block with the entries `block n` is
committed, whoever proposed it. -/
structure Life (α : Type) [DecidableEq α] where
  queue : Nat → List α
  block : Nat → List α
  dead : Nat → α → Bool
  new : Nat → List α
  next : ∀ n, queue (n + 1) = after (fun x => decide (x ∈ block n) || dead n x) (new n) (queue n)

def Life.gone (L : Life α) (n : Nat) (x : α) : Bool := decide (x ∈ L.block n) || L.dead n x

theorem Life.step (L : Life α) (n : Nat) :
    L.queue (n + 1) = after (L.gone n) (L.new n) (L.queue n) := L.next n

/-- The words Ready and End of a validator's view: at step `n` it holds the valid words
`words n`. There are finitely many (`all`): one of each for a member and a root. A word that a
block holds is not valid any more. -/
structure Words (L : Life α) where
  words : Nat → List α
  all : List α
  among : ∀ n, ∀ x ∈ words n, x ∈ all
  once : ∀ n m, n < m → ∀ x ∈ L.block n, x ∉ words m

/-- One turn of the validator to propose, seen from the entry `c` of its queue. `line` is the
order in which it fills the block. Before `c` stand only words and entries that are before `c` in
the queue. -/
structure Turn (L : Life α) (W : Words L) (c : α) (k : Nat) (line : List α)
    (stand fits : List α → α → Bool) : Prop where
  filled : ∀ x ∈ fill stand fits [] line, x ∈ L.block k
  one : ∀ x ∈ line, stand [] x = true → fits [] x = true
  ahead : ∀ x ∈ before c line, x ∈ W.words k ∨ x ∈ before c (L.queue k)
  can : ∃ x, (x = c ∧ c ∈ line ∨ x ∈ before c line) ∧ stand [] x = true

/-- Words that no block before step `n` holds. -/
def Words.left {L : Life α} (W : Words L) (n : Nat) : List α :=
  W.all.filter fun x => decide (∀ i, i < n → x ∉ L.block i)

theorem Words.left_le {L : Life α} (W : Words L) {n m : Nat} (h : n ≤ m) :
    (W.left m).length ≤ (W.left n).length := by
  unfold Words.left
  rw [← List.countP_eq_length_filter, ← List.countP_eq_length_filter]
  refine List.countP_mono_left fun x _ hx => ?_
  simp only [decide_eq_true_eq] at hx ⊢
  exact fun i hi => hx i (by omega)

theorem Words.left_lt {L : Life α} (W : Words L) {k : Nat} {y : α} (hy : y ∈ W.words k)
    (hb : y ∈ L.block k) : (W.left (k + 1)).length < (W.left k).length := by
  have hin : y ∈ W.left k := List.mem_filter.mpr ⟨W.among k y hy, by
    simp only [decide_eq_true_eq]
    exact fun i hi h => W.once i k hi y h hy⟩
  have he : W.left (k + 1) = (W.left k).filter fun x => decide (x ∉ L.block k) := by
    unfold Words.left
    rw [List.filter_filter]
    refine List.filter_congr fun x _ => ?_
    rw [Bool.eq_iff_iff]
    simp only [decide_eq_true_eq, Bool.and_eq_true]
    constructor
    · exact fun h => ⟨h k (by omega), fun i hi => h i (by omega)⟩
    · rintro ⟨h1, h2⟩ i hi
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hi) with h | rfl
      · exact h2 i h
      · exact h1
  rw [he]
  exact filter_lt hin (by simpa using hb)

/-- **6b. Every waiting entry gets into a block**, although Ready and End words go before it.
`c` never becomes invalid (theorems 1 and 4), and the validator's turns keep coming (A4). -/
theorem gets_in (L : Life α) (W : Words L) (c : α) {n : Nat} (hc : c ∈ L.queue n)
    (alive : ∀ m, L.dead m c = false)
    (turns : ∀ m, ∃ k ≥ m, c ∈ L.queue k →
      ∃ (line : List α) (stand fits : List α → α → Bool), Turn L W c k line stand fits) :
    ∃ m ≥ n, c ∈ L.block m := by
  -- while `c` is in no block it stays, and nothing gets before it in the queue
  have stay : ∀ d m, c ∈ L.queue m → (∀ i, m ≤ i → i < m + d → c ∉ L.block i) →
      c ∈ L.queue (m + d) ∧
        (before c (L.queue (m + d))).length ≤ (before c (L.queue m)).length := by
    intro d
    induction d with
    | zero => intro m h _; exact ⟨h, Nat.le_refl _⟩
    | succ d ih =>
      intro m h nb
      obtain ⟨a, b⟩ := ih m h (fun i h1 h2 => nb i h1 (by omega))
      have g : L.gone (m + d) c = false := by
        simp [Life.gone, nb (m + d) (by omega) (by omega), alive]
      have := queue_never_grows_before (new := L.new (m + d)) a g
      rw [← L.step (m + d)] at this
      exact ⟨this.1, Nat.le_trans this.2 b⟩
  have main : ∀ fuel m, m ≥ n → c ∈ L.queue m →
      (before c (L.queue m)).length + (W.left m).length < fuel → ∃ j ≥ n, c ∈ L.block j := by
    intro fuel
    induction fuel with
    | zero => intro m _ _ h; omega
    | succ fuel ih =>
      intro m hm hq len
      obtain ⟨k, hk, hturn⟩ := turns m
      by_cases early : ∃ i, m ≤ i ∧ i ≤ k ∧ c ∈ L.block i
      · obtain ⟨i, h1, _, h3⟩ := early; exact ⟨i, by omega, h3⟩
      obtain ⟨a, b⟩ := stay (k - m) m hq (fun i h1 h2 h3 => early ⟨i, h1, by omega, h3⟩)
      have e : m + (k - m) = k := by omega
      rw [e] at a b
      obtain ⟨line, st, fi, t⟩ := hturn a
      obtain ⟨y, hy, hyc⟩ := fill_takes t.one t.can
      have cb : c ∉ L.block k := fun h => early ⟨k, by omega, Nat.le_refl _, h⟩
      rcases hyc with hyc | hyc
      · exact ⟨k, by omega, hyc ▸ t.filled y hy⟩
      have g : L.gone k c = false := by simp [Life.gone, cb, alive]
      have next := queue_never_grows_before (new := L.new k) a g
      rw [← L.step k] at next
      have w1 := W.left_le hk
      have w2 := W.left_le (Nat.le_succ k)
      refine ih (k + 1) (by omega) next.1 ?_
      rcases t.ahead y hyc with hw | hb
      · have := W.left_lt hw (t.filled y hy)
        omega
      · have mem : c ∈ (L.queue k).filter (fun x => !L.gone k x) :=
          List.mem_filter.mpr ⟨a, by simp [g]⟩
        have lt : (before c (L.queue (k + 1))).length < (before c (L.queue k)).length := by
          rw [L.step k, after, before_append _ mem, before_filter g]
          exact filter_lt hb (by simp [Life.gone, t.filled y hy])
        have w2 : (W.left (k + 1)).length ≤ (W.left k).length := w2
        omega
  exact main _ n (Nat.le_refl _) hc (Nat.lt_succ_self _)

/-! ### The order of FPAY-22 -/

/-- Words first, then the queue. While the epoch is closing, the certificates in the queue go
before the other transactions, both in the order of arrival. -/
def line (isCert : α → Bool) (closing : Bool) (words queue : List α) : List α :=
  words ++ if closing then queue.filter isCert ++ queue.filter (fun x => !isCert x) else queue

omit [DecidableEq α] in
theorem mem_line {isCert : α → Bool} {closing : Bool} {ws q : List α} {c : α} (h : c ∈ q) :
    c ∈ line isCert closing ws q := by
  refine List.mem_append.mpr (.inr ?_)
  cases closing with
  | false => exact h
  | true =>
    simp only [if_true, List.mem_append, List.mem_filter]
    cases hc : isCert c <;> simp [h]

theorem before_words {c x : α} : ∀ {ws q : List α}, x ∈ before c (ws ++ q) →
    x ∈ ws ∨ x ∈ before c q
  | [], _, h => .inr h
  | w :: ws, q, h => by
    by_cases e : w = c
    · simp [before, e] at h
    · simp only [List.cons_append, before, e, if_false, List.mem_cons] at h
      rcases h with rfl | h
      · exact .inl List.mem_cons_self
      · exact (before_words h).imp (List.mem_cons_of_mem _) id

theorem before_sub {c x : α} (p : α → Bool) (hc : p c = true) : ∀ {q : List α},
    x ∈ before c (q.filter p) → x ∈ before c q
  | [], h => h
  | y :: q, h => by
    by_cases e : y = c
    · subst e; simp [before, hc] at h
    · by_cases hp : p y = true
      · simp only [List.filter_cons_of_pos hp, before, e, if_false, List.mem_cons] at h ⊢
        exact h.imp id (before_sub p hc)
      · rw [List.filter_cons_of_neg hp] at h
        simp only [before, e, if_false, List.mem_cons]
        exact .inr (before_sub p hc h)

/-- Before a certificate stand only words and what was before it in the queue, also while the
epoch is closing. -/
theorem ahead_of_certificate {isCert : α → Bool} {closing : Bool} {ws q : List α} {c x : α}
    (hc : c ∈ q) (hcert : isCert c = true) (h : x ∈ before c (line isCert closing ws q)) :
    x ∈ ws ∨ x ∈ before c q := by
  refine (before_words h).imp id fun h => ?_
  cases closing with
  | false => exact h
  | true =>
    simp only [if_true] at h
    rw [before_append _ (List.mem_filter.mpr ⟨hc, hcert⟩)] at h
    exact before_sub isCert hcert h

/-- Before any other transaction too, as long as the epoch is open. -/
theorem ahead_while_open {isCert : α → Bool} {ws q : List α} {c x : α}
    (h : x ∈ before c (line isCert false ws q)) : x ∈ ws ∨ x ∈ before c q :=
  before_words h

/-- While the epoch is closing, only certificates can also pass another transaction. -/
theorem ahead_while_closing {isCert : α → Bool} {closing : Bool} {ws q : List α} {c x : α}
    (h : x ∈ before c (line isCert closing ws q)) :
    x ∈ ws ∨ x ∈ before c q ∨ (x ∈ q ∧ isCert x = true) := by
  refine (before_words h).imp id fun h => ?_
  cases closing with
  | false => exact .inl h
  | true =>
    simp only [if_true] at h
    rcases before_words h with h | h
    · exact .inr (List.mem_filter.mp h)
    · by_cases hc : isCert c = true
      · -- a certificate stands in the first part, so nothing of the second is before it
        by_cases hq : c ∈ q
        · rw [before_append _ (List.mem_filter.mpr ⟨hq, hc⟩)] at *
          rename_i h'
          exact .inl (before_sub isCert hc h')
        · refine .inl ?_
          have all : ∀ {l : List α}, c ∉ l → before c l = l := by
            intro l
            induction l with
            | nil => exact fun _ => rfl
            | cons y l ih =>
              intro hn
              simp only [List.mem_cons, not_or] at hn
              simp [before, Ne.symm hn.1, ih hn.2]
          rw [all (fun h => hq (List.mem_filter.mp h).1)] at h
          rw [all hq]
          exact (List.mem_filter.mp h).1
      · exact .inl (before_sub (fun x => !isCert x) (by simpa using hc) h)

/-- **6b for certificates**, with the order of FPAY-22, whether the epoch is open or closing. -/
theorem carried_out_gets_in (L : Life α) (W : Words L) (isCert : α → Bool) (closing : Nat → Bool)
    (c : α) (hcert : isCert c = true) {n : Nat} (hc : c ∈ L.queue n)
    (alive : ∀ m, L.dead m c = false)
    (turns : ∀ m, ∃ k ≥ m, c ∈ L.queue k → ∃ stand fits : List α → α → Bool,
      let l := line isCert (closing k) (W.words k) (L.queue k)
      (∀ x ∈ fill stand fits [] l, x ∈ L.block k) ∧
      (∀ x ∈ l, stand [] x = true → fits [] x = true) ∧
      ∃ x, (x = c ∧ c ∈ l ∨ x ∈ before c l) ∧ stand [] x = true) :
    ∃ m ≥ n, c ∈ L.block m := by
  refine gets_in L W c hc alive fun m => ?_
  obtain ⟨k, hk, h⟩ := turns m
  refine ⟨k, hk, fun hq => ?_⟩
  obtain ⟨st, fi, h1, h2, h3⟩ := h hq
  exact ⟨_, st, fi, h1, h2, fun x hx => ahead_of_certificate hq hcert hx, h3⟩

/-- **6b for all other transactions**: they get in too, if the validator's turns also keep coming
while an epoch is open. A closing only delays them, and it ends (`closing_epoch_ends`). -/
theorem other_gets_in (L : Life α) (W : Words L) (isCert : α → Bool) (closing : Nat → Bool)
    (c : α) {n : Nat} (hc : c ∈ L.queue n) (alive : ∀ m, L.dead m c = false)
    (turns : ∀ m, ∃ k ≥ m, closing k = false ∧ (c ∈ L.queue k →
      ∃ stand fits : List α → α → Bool,
      let l := line isCert (closing k) (W.words k) (L.queue k)
      (∀ x ∈ fill stand fits [] l, x ∈ L.block k) ∧
      (∀ x ∈ l, stand [] x = true → fits [] x = true) ∧
      ∃ x, (x = c ∧ c ∈ l ∨ x ∈ before c l) ∧ stand [] x = true)) :
    ∃ m ≥ n, c ∈ L.block m := by
  refine gets_in L W c hc alive fun m => ?_
  obtain ⟨k, hk, hopen, h⟩ := turns m
  refine ⟨k, hk, fun hq => ?_⟩
  obtain ⟨st, fi, h1, h2, h3⟩ := h hq
  exact ⟨_, st, fi, h1, h2, fun x hx => ahead_while_open (isCert := isCert) (hopen ▸ hx), h3⟩

/-! ### One kind of other transactions in a block

`stand` may ask what the block already holds, so the theorems above cover this rule. It changes
nothing for the first entry of a block, and that is all they need. -/

/-- `kind x = none` for certificates and words. The first other transaction in the block fixes
the kind. -/
def kindOk (kind : α → Option Nat) (acc : List α) (x : α) : Bool :=
  match kind x, acc.findSome? kind with
  | some a, some b => a == b
  | _, _ => true
/-- One turn with one kind for each block still takes `c` or an entry before it. -/
theorem kind_turn_takes {ledger fits : List α → α → Bool} {kind : α → Option Nat} {c : α}
    {l : List α} (one : ∀ x ∈ l, ledger [] x = true → fits [] x = true)
    (can : ∃ x, (x = c ∧ c ∈ l ∨ x ∈ before c l) ∧ ledger [] x = true) :
    ∃ y ∈ fill (fun acc x => ledger acc x && kindOk kind acc x) fits [] l,
      y = c ∨ y ∈ before c l := by
  have h0 : ∀ x, kindOk kind [] x = true := fun x => by
    unfold kindOk; cases kind x <;> rfl
  refine fill_takes (fun x hx h => one x hx ?_) ?_
  · simpa [h0] using h
  · obtain ⟨x, h1, h2⟩ := can
    exact ⟨x, h1, by simp [h0, h2]⟩

/-! ### The link to the model: the first certificate of an honest queue can stand -/

/-- A word is an `other` entry here. -/
inductive Entry where
  | cert (o : Order)
  | other (n : Nat)
deriving DecidableEq

def Entry.isCert : Entry → Bool
  | .cert _ => true
  | .other _ => false

def certs : List Entry → List Order
  | [] => []
  | .cert o :: q => o :: certs q
  | .other _ :: q => certs q

theorem first_cert_before {c o : Order} {t : List Order} : ∀ {q : List Entry},
    certs q = o :: t → Entry.cert c ∈ q →
    (Entry.cert o = Entry.cert c ∧ Entry.cert c ∈ q) ∨ Entry.cert o ∈ before (.cert c) q
  | [], h, _ => by cases h
  | .cert x :: q, h, m => by
    simp only [certs, List.cons.injEq] at h
    obtain ⟨rfl, _⟩ := h
    by_cases e : x = c
    · subst e; exact .inl ⟨rfl, m⟩
    · right; simp [before, e]
  | .other k :: q, h, m => by
    have m' : Entry.cert c ∈ q := by
      rw [List.mem_cons] at m; exact m.resolve_left (by intro h; cases h)
    rcases first_cert_before (q := q) h m' with a | a
    · exact .inl ⟨a.1, m⟩
    · right; simp [before, a]

theorem certs_append (a b : List Entry) : certs (a ++ b) = certs a ++ certs b := by
  induction a with
  | nil => rfl
  | cons x a ih => cases x <;> simp [certs, ih]

/-- The order of FPAY-22 leaves the certificates in the order of the queue. -/
theorem certs_line {closing : Bool} {ws q : List Entry} (hw : certs ws = []) :
    certs (line Entry.isCert closing ws q) = certs q := by
  rw [line, certs_append, hw, List.nil_append]
  cases closing with
  | false => rfl
  | true =>
    simp only [if_true]
    induction q with
    | nil => rfl
    | cons x q ih =>
      cases x with
      | cert o => simpa [Entry.isCert, certs] using ih
      | other k => simpa [Entry.isCert, certs, certs_append] using ih

/-- **6c.** If the certificates in the queue are the hand-in list, oldest first, and the
validator has applied all blocks, then for every certificate of the queue it or an entry
before it is a valid next entry of the history. This is what 6b asks for at each turn. `q` may be
the queue or, by `certs_line`, the order in which the proposer fills its block. -/
theorem queue_can_go_on {P : Params} {w : World} (h : Reach P w) (v : V)
    (hv : v ∉ P.bad (w.loc v).e) (up : (w.loc v).vw = w.chain) {q : List Entry}
    (hq : certs q = (w.loc v).hand.reverse) {c : Order} (hc : Entry.cert c ∈ q) :
    ∃ o, (Entry.cert o = Entry.cert c ∧ Entry.cert c ∈ q ∨ Entry.cert o ∈ before (.cert c) q) ∧
      Valid P w (.pay (w.loc v).e o) := by
  cases hr : (w.loc v).hand.reverse with
  | nil =>
    rw [hr] at hq
    exfalso
    clear hr
    induction q with
    | nil => cases hc
    | cons x q ih =>
      cases x with
      | cert x => cases hq
      | other k =>
        rw [List.mem_cons] at hc
        exact ih hq (hc.resolve_left (by intro h; cases h))
  | cons o t =>
    refine ⟨o, first_cert_before (hq.trans hr) hc, ?_⟩
    apply oldest_can_stand h v hv up (a := t.reverse)
    have := congrArg List.reverse hr
    simpa using this

end FastPayEpoch
