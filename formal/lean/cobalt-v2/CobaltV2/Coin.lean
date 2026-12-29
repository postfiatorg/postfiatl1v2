import CobaltV2.Proofs

/-!
COB-9: linked validators get the same coin, and every unblocked validator gets it.

Assumed by name:
- `Scheme.unique`: a key has one valid signature on a tag. This holds for BLS signatures.
- `Scheme.combine`: `t + 1` good signed shares give a signature, if they go with the same public
  shares of the same key and subset. `a` stands for the digest of these public shares. Shares that go
  with different public shares do not fit together, so ALLOW and a signed share both name `a`.
- `Truthful`: an honest validator that sends ALLOW holds a good share, one that goes with the public
  shares it names. That enough others hold theirs is proved, from the number of ALLOWs behind every key.

How the shares came about is no matter here. Nothing is assumed about who else has one.

The digest and the key list are functions of what goes into them. Nothing is assumed about
secrecy or randomness, and nothing is proved about them.
-/

namespace CobaltV2.Coin

open Slots Slots.Msg

variable {N A : Type} {P T Sig Sh C : Type}

/-! ### The same coin -/

/-- `P` keys, `T` tags, `Sig` signatures, `Sh` signed shares. -/
structure Scheme (N P T Sig Sh : Type) where
  /-- The check of a signature with the public key alone. -/
  signs : P → T → Sig → Prop
  unique : ∀ p t s s', signs p t s → signs p t s' → s = s'
  /-- `good a p S j t c`: the check of the signed share `c` against the public share of member `j`
  of the subset `S`, for the key `p`. `a` names the public shares of all members. -/
  good : Nat → P → Sub N → N → T → Sh → Prop
  combine : ∀ a p S t, AtLeast (S.t + 1) S.members (fun j => ∃ c, good a p S j t c) →
    ∃ s, signs p t s

/-- The list of coin keys, part (d). `change` applies the amendment of a slot to the list. It
keeps the rising order. -/
structure Keys (A P : Type) where
  start : List P
  change : List P → A → List P

/-- The keys for slot `k`, if `hist` holds the amendments ratified for the slots below. -/
def Keys.for (K : Keys A P) (hist : Nat → A × Nat) : Nat → List P
  | 0 => K.start
  | k + 1 => K.change (K.for hist k) (hist k).1

theorem Keys.for_congr (K : Keys A P) {h h' : Nat → A × Nat} {k : Nat}
    (he : ∀ l, l < k → h l = h' l) : K.for h k = K.for h' k := by
  induction k with
  | zero => rfl
  | succ k ih =>
    simp only [Keys.for]
    rw [ih fun l hl => he l (Nat.lt_succ_of_lt hl), he k (Nat.lt_succ_self k)]

/-- Valid signatures of all keys on the tag, in the order of the keys. -/
def AllSigned (X : Scheme N P T Sig Sh) (t : T) : List P → List Sig → Prop
  | [], [] => True
  | p :: L, s :: M => X.signs p t s ∧ AllSigned X t L M
  | _, _ => False

theorem AllSigned.same {X : Scheme N P T Sig Sh} {t : T} :
    ∀ {L : List P} {M M' : List Sig}, AllSigned X t L M → AllSigned X t L M' → M = M'
  | [], [], [], _, _ => rfl
  | p :: L, s :: M, s' :: M', h, h' => by
    rw [X.unique p t s s' h.1 h'.1, AllSigned.same h.2 h'.2]
  | [], [], _ :: _, _, h' => h'.elim
  | [], _ :: _, _, h, _ => h.elim
  | _ :: _, [], _, h, _ => h.elim
  | _ :: _, _ :: _, [], _, h' => h'.elim

/-- What a validator with the past `d` may take as the coin with the tag `t` in slot `k`,
part (e): it has ratified all slots below, and `c` is the digest of the tag and of valid
signatures of all keys for the slot. It needs nobody else for this. -/
def MayTake (X : Scheme N P T Sig Sh) (K : Keys A P) (digest : T → List Sig → C) {K' : Type}
    (d : Slots.Msg N A K' → Prop) (k : Nat) (t : T) (c : C) : Prop :=
  ∃ hist : Nat → A × Nat, (∀ l, l < k → d (ratify l (hist l))) ∧
    ∃ M, AllSigned X t (K.for hist k) M ∧ c = digest t M

/-- What fixes the coins of a chain. A tag names the slot, the round of COB-10 and the round of
COB-8, or `none` for the coin of COB-10 itself. -/
structure Setup (N A P T Sig Sh C : Type) where
  scheme : Scheme N P T Sig Sh
  keys : Keys A P
  tag : Nat → Nat → Option Nat → T
  digest : T → List Sig → C
  bit : C → Bool

/-- The coins that a step uses are those of COB-9. -/
def UsesCoin (U : Setup N A P T Sig Sh C) (d : Slots.Msg N A C → Prop) : Slots.Msg N A C → Prop
  | val k (.stop q (.next _ s _ r)) =>
      ∃ c, MayTake U.scheme U.keys U.digest d k (U.tag k q (some r)) c ∧ s = U.bit c
  | val k (.next _ c r) => MayTake U.scheme U.keys U.digest d k (U.tag k r none) c
  | _ => True

/-- The rules of `Slots.rule` with the coins of COB-9. -/
def rule (net : Net N) (p : Params N A C) (U : Setup N A P T Sig Sh C) :
    Rule N (Slots.Msg N A C) :=
  fun i d g m => Slots.rule net p i d g m ∧ UsesCoin U d m

variable {net : Net N} {p : Params N A C} {U : Setup N A P T Sig Sh C}
  {w : World N (Slots.Msg N A C)}

/-- Everything proved for `Slots.rule` holds here too. -/
theorem to_slots (hw : Reachable net (rule net p U) w) : Reachable net (Slots.rule net p) w := by
  induction hw with
  | start => exact .start
  | step _ hs ih =>
    refine .step ih ?_
    cases hs with
    | act i m hi hr => exact .act i m hi hr.1
    | deliver i j m hsrc => exact .deliver i j m hsrc

/-- Linked validators take the same coin for a tag. -/
theorem same_coin (hw : Reachable net (rule net p U) w) {i j : N} (hij : net.Linked i j)
    {k : Nat} {t : T} {a b : C} (ha : MayTake U.scheme U.keys U.digest (w.did i) k t a)
    (hb : MayTake U.scheme U.keys U.digest (w.did j) k t b) : a = b := by
  obtain ⟨h, hh, M, hM, rfl⟩ := ha
  obtain ⟨h', hh', M', hM', rfl⟩ := hb
  have he : ∀ l, l < k → h l = h' l := fun l hl =>
    ratify_same (to_slots hw) hij (hh l hl) (hh' l hl)
  rw [Keys.for_congr U.keys he] at hM
  rw [hM.same hM']

theorem MayTake.later {v : World N (Slots.Msg N A C)} (hle : v.Le w) {i : N} {k : Nat} {t : T}
    {c : C} (h : MayTake U.scheme U.keys U.digest (v.did i) k t c) :
    MayTake U.scheme U.keys U.digest (w.did i) k t c := by
  obtain ⟨hist, hh, rest⟩ := h
  exact ⟨hist, fun l hl => hle.did _ _ (hh l hl), rest⟩

/-- What `Binary.finish_same` and `Slots.ratifier_signs` ask of the coin is a theorem now. -/
theorem coin_agrees (hw : Reachable net (rule net p U) w) (k q : Nat) :
    Binary.CoinAgrees net (question w k q) := by
  intro i j hij v u s t b b' r hi hj
  obtain ⟨x, _, hle, _, _, c, hc, rfl⟩ := hw.justified (m := val k (.stop q (.next v s b r))) hi
  obtain ⟨y, _, hle', _, _, c', hc', rfl⟩ :=
    hw.justified (m := val k (.stop q (.next u t b' r))) hj
  rw [same_coin hw hij (hc.later hle) (hc'.later hle')]

/-- The same for the coin with which COB-10 ranks its values. -/
theorem rank_coin_agrees (hw : Reachable net (rule net p U) w) {i j : N} (hij : net.Linked i j)
    {k r : Nat} {x y : A × Nat} {a b : C} (hi : w.did i (val k (.next x a r)))
    (hj : w.did j (val k (.next y b r))) : a = b := by
  obtain ⟨_, _, hle, _, _, hc⟩ := hw.justified hi
  obtain ⟨_, _, hle', _, _, hc'⟩ := hw.justified hj
  exact same_coin hw hij (MayTake.later (U := U) hle hc) (MayTake.later (U := U) hle' hc')

/-- A run with these coins, seen as a run of `Slots.rule`. In it, a coin step is not due by
itself: it waits for the coin. -/
def slotsRun (r : Run net (rule net p U) fun m => Slots.due m ∧ ¬ IsCoinStep m) :
    Run net (Slots.rule net p) fun m => Slots.due m ∧ ¬ IsCoinStep m where
  at_ := r.at_
  start := r.start
  next n := (r.next n).imp_right fun hs => by
    generalize r.at_ (n + 1) = w' at hs
    cases hs with
    | act i m hi hr => exact .act i m hi hr.1
    | deliver i j m hsrc => exact .deliver i j m hsrc
  acts i m n hd hi hall := r.acts i m n hd hi fun k hk hnot => ⟨hall k hk hnot, by
    unfold UsesCoin
    split
    · exact (hd.2 trivial).elim
    · exact (hd.2 trivial).elim
    · trivial⟩
  arrives := r.arrives

/-- `Slots.ratifier_signs` without any assumption about the coin (COB-19, step 2). -/
theorem ratifier_signs (r : Run net (rule net p U) fun m => Slots.due m ∧ ¬ IsCoinStep m)
    {c : N}
    (hc : net.StronglyConnected c) {i : N} (hri : net.Reach c i) (hi : net.Healthy i)
    (hiw : net.works i) {k n : Nat} {x : A × Nat} (h : (r.at_ n).did i (ratify k x)) :
    ∃ s, Proof net (r.at_ n) i k x s ∧ (∃ n', (r.at_ n').did i (accept x.1 k x.2)) ∧
      (∀ q, q < s → ∃ n', (r.at_ n').did i (val k (.stop q (.finish false)))) ∧
      (∃ n', (r.at_ n').did i (val k (.stop s (.finish true)))) ∧
      ∃ n', (r.at_ n').did i (val k (.finish x s)) :=
  Slots.ratifier_signs (fun _ h h' => ⟨h, h'⟩) (slotsRun r) hc
    (fun n k q => coin_agrees (r.reachable n) k q) hri hi hiw h

/-! ### Everybody gets the coin -/

/-- The messages of part (e). -/
inductive Msg (N P T Sig Sh : Type)
  /-- The validator takes the coin itself, because a run asks for it. -/
  | want (t : T)
  | share (a : Nat) (p : P) (S : Sub N) (t : T) (c : Sh)
  | sig (p : P) (t : T) (s : Sig)

open Msg

/-- Who can sign with a key: its dealer, and the holders of shares. -/
structure Holders (X : Scheme N P T Sig Sh) where
  deals : N → P → Prop
  /-- `holds j a p S`: member `j` of `S` holds a good share, one that goes with the public shares
  `a`. -/
  holds : N → Nat → P → Sub N → Prop
  /-- The dealer knows the secret. -/
  dealer_signs : ∀ i p, deals i p → ∀ t, ∃ s, X.signs p t s
  holder_signs : ∀ i a p S, holds i a p S → ∀ t, ∃ c, X.good a p S i t c

def signing {X : Scheme N P T Sig Sh} (H : Holders X) : Rule N (Msg N P T Sig Sh) :=
  fun i d g m => match m with
  | want _ => True
  | share e p S t c => d (want t) ∧ H.holds i e p S ∧ X.good e p S i t c
  | sig p t s => X.signs p t s ∧ ((H.deals i p ∧ d (want t)) ∨
      (∃ e S, AtLeast (S.t + 1) S.members fun j =>
        ∃ c, X.good e p S j t c ∧ g j (share e p S t c)) ∨
      ∃ j, g j (sig p t s))

def signingDue : Msg N P T Sig Sh → Prop
  | want _ => False
  | _ => True

variable {X : Scheme N P T Sig Sh} {H : Holders X}

/-- Whoever has a signature passes it on: along a chain of trust through unblocked validators it
comes back to the first one. -/
theorem signature_spreads (r : Run net (signing H) signingDue) {i h : N}
    (hc : net.Chain net.Unblocked i h) {q : P} {t : T} {s : Sig}
    (hs : ∃ n, (r.at_ n).did h (sig q t s)) : ∃ n, (r.at_ n).did i (sig q t s) := by
  induction hc with
  | here _ => exact hs
  | @link i j k hi ht hc ih =>
    obtain ⟨n, hn⟩ := ih hs
    have hvalid : X.signs q t s := by
      obtain ⟨_, _, _, _, hr⟩ := (r.reachable n).justified hn
      exact hr.1
    obtain ⟨m, hm⟩ := r.arrives i j _ n hi.works hc.first.works ht hn
    exact r.acts i _ m trivial hi.works fun k hk _ =>
      ⟨hvalid, .inr (.inr ⟨j, (r.le hk).got _ _ _ hm⟩)⟩

/-- The key still answers for `i`: through unblocked validators `i` reaches one that listens to
the working dealer, or that listens to `t + 1` unblocked members of one subset `S` that hold shares
with the same public shares. `S` need not be a subset of its own. -/
def Answers (net : Net N) (H : Holders X) (i : N) (q : P) : Prop :=
  ∃ h, net.Chain net.Unblocked i h ∧
    ((∃ d, net.Trusts h d ∧ net.Unblocked d ∧ H.deals d q) ∨
      ∃ e S, AtLeast (S.t + 1) S.members fun j =>
        net.Trusts h j ∧ net.Unblocked j ∧ H.holds j e q S)

/-- If a key answers for an unblocked validator, and all that it reaches
through unblocked ones take the coin, it gets the signature of the key. -/
theorem gets_signature (r : Run net (signing H) signingDue) {i : N} {q : P} {t : T}
    (ha : Answers net H i q)
    (hwant : ∀ j, net.Chain net.Unblocked i j → ∃ n, (r.at_ n).did j (want t)) :
    ∃ s, X.signs q t s ∧ ∃ n, (r.at_ n).did i (sig q t s) := by
  obtain ⟨h, hc, hsrc⟩ := ha
  have hh := hc.last
  suffices hs : ∃ s, X.signs q t s ∧ ∃ n, (r.at_ n).did h (sig q t s) by
    obtain ⟨s, hv, hn⟩ := hs
    exact ⟨s, hv, signature_spreads r hc hn⟩
  rcases hsrc with ⟨d, htd, hd, hdeal⟩ | ⟨e, S, hhold⟩
  · obtain ⟨s, hs⟩ := H.dealer_signs d q hdeal t
    obtain ⟨n, hn⟩ := hwant d (hc.trans (.link hh htd (.here hd)))
    obtain ⟨m, hm⟩ := r.acts d (sig q t s) n trivial hd.works fun k hk _ =>
      ⟨hs, .inl ⟨hdeal, (r.le hk).did _ _ hn⟩⟩
    obtain ⟨m', hm'⟩ := r.arrives h d _ m hh.works hd.works htd hm
    exact ⟨s, hs, r.acts h _ m' trivial hh.works fun k hk _ =>
      ⟨hs, .inr (.inr ⟨d, (r.le hk).got _ _ _ hm'⟩)⟩⟩
  · have hsend : AtLeast (S.t + 1) S.members fun j => (net.Trusts h j ∧ net.works j) ∧
        ∃ m n, (∃ c, X.good e q S j t c ∧ m = share e q S t c) ∧ (r.at_ n).did j m := by
      refine hhold.mono fun j _ ⟨htj, hj, hjh⟩ => ⟨⟨htj, hj.works⟩, ?_⟩
      obtain ⟨c, hgood⟩ := H.holder_signs j e q S hjh t
      obtain ⟨n, hn⟩ := hwant j (hc.trans (.link hh htj (.here hj)))
      obtain ⟨m, hm⟩ := r.acts j (share e q S t c) n trivial hj.works fun k hk _ =>
        ⟨(r.le hk).did _ _ hn, hjh, hgood⟩
      exact ⟨_, m, ⟨c, hgood, rfl⟩, hm⟩
    -- The kind of message depends on the sender, so the shares are collected one by one.
    obtain ⟨l, hn, hm, hk⟩ := hsend
    obtain ⟨n, hall⟩ := Run.all_happen
      (P := fun n j => ∃ c, X.good e q S j t c ∧ (r.at_ n).got h j (share e q S t c))
      (fun a b j hab ⟨c, hg, hd⟩ => ⟨c, hg, (r.le hab).got _ _ _ hd⟩) l (by
        intro j hj
        obtain ⟨_, ⟨htj, hjw⟩, _, m, ⟨c, hg, rfl⟩, hd⟩ := hm j hj
        obtain ⟨m', hm'⟩ := r.arrives h j _ m hh.works hjw htj hd
        exact ⟨m', c, hg, hm'⟩)
    have hgot : AtLeast (S.t + 1) S.members fun j =>
        ∃ c, X.good e q S j t c ∧ (r.at_ n).got h j (share e q S t c) :=
      ⟨l, hn, fun j hj => ⟨(hm j hj).1, hall j hj⟩, hk⟩
    obtain ⟨s, hs⟩ := X.combine e q S t (hgot.mono fun j _ ⟨c, hg, _⟩ => ⟨c, hg⟩)
    exact ⟨s, hs, r.acts h _ n trivial hh.works fun k hk _ =>
      ⟨hs, .inr (.inl ⟨e, S, hgot.mono fun j _ ⟨c, hg, hd⟩ => ⟨c, hg, (r.le hk).got _ _ _ hd⟩⟩)⟩⟩

/-- If all keys answer for an unblocked validator, it gets valid signatures of all of them, and
so the coin. -/
theorem gets_all (r : Run net (signing H) signingDue) {i : N} {t : T} (L : List P)
    (ha : ∀ q ∈ L, Answers net H i q)
    (hwant : ∀ j, net.Chain net.Unblocked i j → ∃ n, (r.at_ n).did j (want t)) :
    ∃ M, AllSigned X t L M ∧ ∃ n, ∀ q ∈ L, ∃ s ∈ M, (r.at_ n).did i (sig q t s) := by
  induction L with
  | nil => exact ⟨[], trivial, 0, fun _ h => nomatch h⟩
  | cons q L ih =>
    obtain ⟨M, hM, n, hn⟩ := ih fun q hq => ha q (List.mem_cons_of_mem _ hq)
    obtain ⟨s, hs, m, hm⟩ := gets_signature r (ha q (List.mem_cons_self ..)) hwant
    refine ⟨s :: M, ⟨hs, hM⟩, max n m, fun q' hq' => ?_⟩
    rcases List.mem_cons.mp hq' with rfl | hq'
    · exact ⟨s, List.mem_cons_self .., (r.le (Nat.le_max_right ..)).did _ _ hm⟩
    · obtain ⟨s', hs', hd⟩ := hn q' hq'
      exact ⟨s', List.mem_cons_of_mem _ hs', (r.le (Nat.le_max_left ..)).did _ _ hd⟩

/-! ### The keys on the list answer -/

/-- What an amendment does to the list: a key comes on it only through an amendment that adds
exactly this key. `num` is the number that the amendment writes for a public key. -/
structure Adds (K : Keys A P) (p : Params N A C) (num : P → Nat) : Prop where
  only : ∀ L a q, q ∈ K.change L a → q ∈ L ∨ ∃ e, p.change a = .add e (num q)

/-- An honest validator sends ALLOW only if it holds a good share, one that goes with the public
shares that it names (part (b)). That others hold theirs is not assumed: the `2t + 1` ALLOWs behind
every key show it. -/
def Truthful (net : Net N) (H : Holders X) (num : P → Nat) (w : World N (Slots.Msg N A C)) :
    Prop :=
  ∀ j e q k S a, net.Unblocked j → w.did j (allow e (num q) k S a) → H.holds j a q S

/-- When a key of the start block answers (COB-21): in one subset of an unblocked validator that `i`
reaches through unblocked ones, for instance its own, `2t + 1` members show shares that go with the
same public shares, and the honest ones among them do hold them. `t + 1` would not be enough, because
some of them may lie or stop. -/
theorem start_key_answers {i h : N} (hc : net.Chain net.Unblocked i h) {q : P} {S : Sub N}
    (hS : S ∈ net.view h) {a : Nat}
    (hl : AtLeast (2 * S.t + 1) S.members fun j => ¬ net.liar j → H.holds j a q S) :
    Answers net H i q := by
  refine ⟨h, hc, .inr ⟨a, S,
    ((hl.split (Net.unblocked_closed.few h hc.last S hS)).weaken (by omega)).mono ?_⟩⟩
  rintro j hjS ⟨hj, hu⟩
  have hu := Classical.not_not.mp hu
  exact ⟨⟨S, hS, hjS⟩, hu, hj hu.healthy.honest⟩

/-- As long as who works and the views stay the same, every key on the list answers for every
unblocked validator: the keys of the start block by the setup, and later ones because they were
vouched for. So no key can die in such a network. -/
theorem keys_answer {K : Keys A P} {num : P → Nat} (hK : Adds K p num)
    (hw : Reachable net (rule net p U) w) (htrue : Truthful net H num w) {i : N}
    (hi : net.Unblocked i) (hstart : ∀ q ∈ K.start, Answers net H i q) {hist : Nat → A × Nat} :
    ∀ k, (∀ l, l < k → w.did i (ratify l (hist l))) → ∀ q ∈ K.for hist k, Answers net H i q
  | 0, _ => hstart
  | k + 1, hh => by
    intro q hq
    rcases hK.only _ _ _ hq with hq | ⟨e, hq⟩
    · exact keys_answer hK hw htrue hi hstart k (fun l hl => hh l (Nat.lt_succ_of_lt hl)) q hq
    · obtain ⟨o, hc, S, hS, a, hl⟩ := ratified_has_holders Net.unblocked_closed (to_slots hw) hi
        (hh k (Nat.lt_succ_self k)) hq
      exact ⟨o, hc, .inr ⟨a, S, hl.mono fun j hjS hj =>
        ⟨⟨S, hS, hjS⟩, hj.1, htrue j e q k S a hj.1 hj.2⟩⟩⟩

/-- Every unblocked validator that has ratified all slots below `k` gets the coin for any tag of
slot `k`, if all that it reaches through unblocked ones take it: at some time `n` it holds valid signatures of all
keys for the slot, and their digest is a coin that it may take. -/
theorem unblocked_gets_coin [Inhabited A] {H : Holders U.scheme} (r : Run net (signing H) signingDue)
    {num : P → Nat} (hK : Adds U.keys p num) (hw : Reachable net (rule net p U) w)
    (htrue : Truthful net H num w) {i : N} (hi : net.Unblocked i)
    (hstart : ∀ q ∈ U.keys.start, Answers net H i q) {k : Nat}
    (hbelow : ∀ l, l < k → ∃ x, w.did i (ratify l x)) {t : T}
    (hwant : ∀ j, net.Chain net.Unblocked i j → ∃ n, (r.at_ n).did j (want t)) :
    ∃ (hist : Nat → A × Nat) (M : List Sig) (n : Nat),
      AllSigned U.scheme t (U.keys.for hist k) M ∧
      (∀ q ∈ U.keys.for hist k, ∃ s ∈ M, (r.at_ n).did i (sig q t s)) ∧
      MayTake U.scheme U.keys U.digest (w.did i) k t (U.digest t M) := by
  classical
  cases k with
  | zero =>
    obtain ⟨M, hM, n, hn⟩ := gets_all r U.keys.start hstart hwant
    exact ⟨fun _ => (default, 0), M, n, hM, hn, fun _ => (default, 0),
      fun _ h => absurd h (Nat.not_lt_zero _), M, hM, rfl⟩
  | succ k =>
    obtain ⟨x0, _⟩ := hbelow 0 (Nat.succ_pos k)
    let hist : Nat → A × Nat := fun l =>
      if h : ∃ x, w.did i (ratify l x) then Classical.choose h else x0
    have hh : ∀ l, l < k + 1 → w.did i (ratify l (hist l)) := by
      intro l hl
      have he := hbelow l hl
      simp only [hist, dif_pos he]
      exact Classical.choose_spec he
    obtain ⟨M, hM, n, hn⟩ := gets_all r (U.keys.for hist (k + 1))
      (keys_answer hK hw htrue hi hstart (k + 1) hh) hwant
    exact ⟨hist, M, n, hM, hn, hist, hh, M, hM, rfl⟩

end CobaltV2.Coin
