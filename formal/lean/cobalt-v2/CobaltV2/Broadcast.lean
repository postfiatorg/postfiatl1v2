import CobaltV2.Runs

/-!
COB-7: democratic reliable broadcast (4.2 of the paper), one run.

`V` is the type of what may be proposed. `support x` is the operator's yes, which may come at
any time. `noInit x` is true for the additions of coin keys, for which COB-9 lets a validator
send ECHO without an INIT.
-/

namespace CobaltV2.Broadcast

variable {N V : Type}

inductive Msg (V : Type)
  | init (x : V)
  | echo (x : V)
  | ready (x : V)
  | support (x : V)
  | accept (x : V)

open Msg

def rule (net : Net N) (proposer : N) (noInit : V → Prop) : Rule N (Msg V) :=
  fun i d g m => match m with
  | init _ => i = proposer ∧ ∀ y, ¬ d (init y)
  | support _ => True
  | echo x => d (support x) ∧ (∀ y, ¬ d (echo y)) ∧
      ((g proposer (init x) ∨ noInit x) ∨ Weak (net.view i) g (· = echo x))
  | ready x => (∀ y, ¬ d (ready y)) ∧
      (Strong (net.view i) g (· = echo x) ∨ Weak (net.view i) g (· = ready x))
  | accept x => Strong (net.view i) g (· = ready x)

/-- Whether to propose and whether to support is free. -/
def due : Msg V → Prop
  | init _ => False
  | support _ => False
  | _ => True

variable {net : Net N} {proposer : N} {noInit : V → Prop} {w : World N (Msg V)}

theorem ready_once (hw : Reachable net (rule net proposer noInit) w) {i : N} {x y : V}
    (hx : w.did i (ready x)) (hy : w.did i (ready y)) : x = y := by
  have h := hw.once (kind := fun m => match m with | ready _ => some () | _ => none)
    (by
      intro i d g m m' _ hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      exact hr.1 _ hd) hx hy rfl rfl
  injection h

theorem echo_once (hw : Reachable net (rule net proposer noInit) w) {i : N} {x y : V}
    (hx : w.did i (echo x)) (hy : w.did i (echo y)) : x = y := by
  have h := hw.once (kind := fun m => match m with | echo _ => some () | _ => none)
    (by
      intro i d g m m' _ hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      exact hr.2.1 _ hd) hx hy rfl rfl
  injection h

theorem echo_supported (hw : Reachable net (rule net proposer noInit) w) {i : N} {x : V}
    (h : w.did i (echo x)) : w.did i (support x) := by
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified h
  exact hle.did _ _ hr.1

theorem accept_strong (hw : Reachable net (rule net proposer noInit) w) {i : N} {x : V}
    (h : w.did i (accept x)) : Strong (net.view i) (w.got i) (· = ready x) := by
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified h
  exact Strong.later hr hle

/-- Consistency (proposition 3): linked validators accept the same. -/
theorem consistency (hw : Reachable net (rule net proposer noInit) w) {i j : N}
    (hij : net.Linked i j) {x y : V} (hx : w.did i (accept x)) (hy : w.did j (accept y)) :
    x = y := by
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ :=
    hij.common hw hw (accept_strong hw hx) (accept_strong hw hy)
  exact ready_once hw hm hm'

/-- Behind every READY of a member of a closed group stands one in the group that had strong
support for the ECHO. -/
theorem ready_origin {G : N → Prop} (hG : net.Closed G)
    (hw : Reachable net (rule net proposer noInit) w) {i : N} (hi : G i) {x : V}
    (h : w.did i (ready x)) :
    ∃ o, net.Chain G i o ∧ Strong (net.view o) (w.got o) (· = echo x) := by
  obtain ⟨o, v, hc, _, hle, _, hb⟩ := hG.origin
    (Base := fun i _ g => Strong (net.view i) g (· = echo x)) (fun _ _ _ hr => hr.2) hw hi h
  exact ⟨o, hc, hb.later hle⟩

/-- Lemma 4: in a strongly connected network all healthy validators send the same READY. -/
theorem ready_same {k : N} (hk : net.StronglyConnected k)
    (hw : Reachable net (rule net proposer noInit) w) {i j : N}
    (hri : net.Reach k i) (hrj : net.Reach k j) (hi : net.Healthy i) (hj : net.Healthy j)
    {x y : V} (hx : w.did i (ready x)) (hy : w.did j (ready y)) : x = y := by
  obtain ⟨a, ha, hsa⟩ := ready_origin Net.healthy_closed hw hi hx
  obtain ⟨b, hb, hsb⟩ := ready_origin Net.healthy_closed hw hj hy
  have hl := hk.linked (ha.reach_from Net.healthy_closed hri)
    (hb.reach_from Net.healthy_closed hrj) ha.last hb.last
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ := hl.common hw hw hsa hsb
  exact echo_once hw hm hm'

/-- Reliability (proposition 5): in a strongly connected network, if one healthy validator
accepts, every unblocked one does in the end. -/
theorem reliability (r : Run net (rule net proposer noInit) due) {k : N}
    (hk : net.StronglyConnected k) {i j : N} (hri : net.Reach k i) (hrj : net.Reach k j)
    (hi : net.Healthy i) (hj : net.Unblocked j) {x : V} {n : Nat}
    (h : (r.at_ n).did i (accept x)) : ∃ n', (r.at_ n').did j (accept x) := by
  have hs := accept_strong (r.reachable n) h
  obtain ⟨b, m, htb, hb, rfl, hdb⟩ :=
    Net.healthy_closed.weak_sender (r.reachable n) hi (Strong.weak hs)
  have hrb : net.Reach k b := .step hri hi.honest htb
  have ready : ∀ a, net.Reach k a → net.Unblocked a → ∃ n', (r.at_ n').did a (ready x) := by
    intro a hra ha
    have hweak : ∃ n', Weak (net.view a) ((r.at_ n').got a) (· = .ready x) := by
      by_cases hia : i = a
      · exact hia ▸ ⟨n, Strong.weak hs⟩
      · exact r.strong_gives_weak (hk i a hri hra hi ha.healthy hia) ha.works hs
    obtain ⟨n', hn'⟩ := hweak
    refine r.acts a (.ready x) (max n n') trivial ha.works fun c hc hnot => ⟨?_, .inr ?_⟩
    · intro y hy
      have hdb' := (r.le (Nat.le_trans (Nat.le_max_left ..) hc)).did _ _ hdb
      exact hnot (ready_same hk (r.reachable c) hrb hra hb ha.healthy hdb' hy ▸ hy)
    · exact hn'.mono ((r.le (Nat.le_trans (Nat.le_max_right ..) hc)).got a) fun _ hm => hm
  obtain ⟨c, hc⟩ := r.gets_strong hj (p := (· = .ready x)) fun a hta ha => by
    obtain ⟨n', hd⟩ := ready a (.step hrj hj.healthy.honest hta) ha
    exact ⟨_, n', rfl, hd⟩
  exact r.acts j (.accept x) c trivial hj.works fun _ hc' _ => hc.later (r.le hc')

/-- If one of two linked validators has strong support for the ECHO, then in a subset of the
other one `q - t` or more honest members have supported it and at most `n - q` have not. -/
theorem supporters (hw : Reachable net (rule net proposer noInit) w) {k o : N}
    (hl : net.Linked k o) {x : V} (hso : Strong (net.view o) (w.got o) (· = echo x)) :
    ∃ S ∈ net.view k,
      AtLeast (S.q - S.t) S.members (fun j => ¬ net.liar j ∧ w.did j (support x)) ∧
      AtMost (S.members.length - S.q) S.members
        (fun j => ¬ net.liar j ∧ ¬ w.did j (support x)) ∧
      S.members.length - S.q < S.q - S.t := by
  obtain ⟨S, hSk, hSo, hfew⟩ := hl
  have hs := net.sound k S hSk
  have hq := hso S hSo
  have key : ∀ j, ¬ net.liar j → (∃ m, m = echo x ∧ w.got o j m) → w.did j (support x) := by
    rintro j hj ⟨m, rfl, hg⟩
    exact echo_supported hw ((hw.authentic hg).resolve_left hj)
  refine ⟨S, hSk, (hq.split hfew).mono fun j _ hj => ⟨hj.2, key j hj.2 hj.1⟩,
    hq.rest.mono (fun j _ hj hg => hj.2 (key j hj.1 hg)) (Nat.le_refl _), ?_⟩
  have := hs.overlap
  have := hs.q_le
  omega

/-- Behind what a member of a closed group accepts stands one of the group, reached through the
group, that had strong support for the ECHO. -/
theorem accept_origin {G : N → Prop} (hG : net.Closed G)
    (hw : Reachable net (rule net proposer noInit) w) {k : N} (hk : G k) {x : V}
    (h : w.did k (accept x)) :
    ∃ o, net.Chain G k o ∧ Strong (net.view o) (w.got o) (· = echo x) := by
  obtain ⟨b, m, htb, hb, rfl, hdb⟩ :=
    hG.weak_sender hw hk (Strong.weak (accept_strong hw h))
  obtain ⟨o, hbo, hso⟩ := ready_origin hG hw hb hdb
  exact ⟨o, .link hk htb hbo, hso⟩

/-- Democracy (proposition 9): behind what a healthy, weakly connected validator accepts
stands one of its own subsets in which `q - t` or more honest members have supported it and at
most `n - q` honest members have not. By COB-2 the first number is the larger one. -/
theorem democracy {k : N} (hk : net.Healthy k) (hc : net.WeaklyConnected k)
    (hw : Reachable net (rule net proposer noInit) w) {x : V} (h : w.did k (accept x)) :
    ∃ S ∈ net.view k,
      AtLeast (S.q - S.t) S.members (fun j => ¬ net.liar j ∧ w.did j (support x)) ∧
      AtMost (S.members.length - S.q) S.members
        (fun j => ¬ net.liar j ∧ ¬ w.did j (support x)) ∧
      S.members.length - S.q < S.q - S.t := by
  obtain ⟨o, hko, hso⟩ := accept_origin Net.healthy_closed hw hk h
  exact supporters hw (hc.linked hk hko) hso

/-- What a member of a closed group sends an ECHO for came from the proposer. -/
theorem echo_from_proposer {G : N → Prop} (hG : net.Closed G) (hp : ¬ net.liar proposer)
    (hw : Reachable net (rule net proposer noInit) w) {i : N} (hi : G i) {x : V}
    (h : w.did i (echo x)) : w.did proposer (init x) ∨ noInit x := by
  obtain ⟨o, v, _, hv, hle, _, hb⟩ := hG.origin
    (Base := fun _ _ g => g proposer (init x) ∨ noInit x) (fun _ _ _ hr => hr.2.2) hw hi h
  rcases hb with hb | hb
  · exact .inl (hle.did _ _ ((hv.authentic hb).resolve_left hp))
  · exact .inr hb

theorem ready_from_proposer {G : N → Prop} (hG : net.Closed G) (hp : ¬ net.liar proposer)
    (hw : Reachable net (rule net proposer noInit) w) {i : N} (hi : G i) {x : V}
    (h : w.did i (ready x)) : w.did proposer (init x) ∨ noInit x := by
  obtain ⟨o, hc, hs⟩ := ready_origin hG hw hi h
  obtain ⟨b, m, _, hb, rfl, hd⟩ := hG.weak_sender hw hc.last (Strong.weak hs)
  exact echo_from_proposer hG hp hw hb hd

/-- Validity (proposition 6): from an honest proposer, a healthy validator accepts only what
that one proposed. -/
theorem validity (hp : ¬ net.liar proposer)
    (hw : Reachable net (rule net proposer noInit) w) {i : N} (hi : net.Healthy i) {x : V}
    (h : w.did i (accept x)) : w.did proposer (init x) ∨ noInit x := by
  obtain ⟨b, m, _, hb, rfl, hd⟩ :=
    Net.healthy_closed.weak_sender hw hi (Strong.weak (accept_strong hw h))
  exact ready_from_proposer Net.healthy_closed hp hw hb hd

theorem init_once (hw : Reachable net (rule net proposer noInit) w) {i : N} {x y : V}
    (hx : w.did i (init x)) (hy : w.did i (init y)) : x = y := by
  have h := hw.once (kind := fun m => match m with | init _ => some () | _ => none)
    (by
      intro i d g m m' _ hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      exact hr.2 _ hd) hx hy rfl rfl
  injection h

/-- Nobody can suppress a proposal (theorem 10): if the INIT of a working proposer reaches all
working validators and all of them support it, every unblocked validator accepts it in the end. -/
theorem censorship_resilience (hno : ∀ y, ¬ noInit y)
    (r : Run net (rule net proposer noInit) due) (hp : net.works proposer) {x : V}
    (hinit : ∀ j, net.works j → ∃ n, (r.at_ n).got j proposer (init x))
    (hsup : ∀ j, net.works j → ∃ n, (r.at_ n).did j (support x))
    {j : N} (hj : net.Unblocked j) : ∃ n, (r.at_ n).did j (accept x) := by
  have hpl := net.honest_of_works _ hp
  obtain ⟨n0, h0⟩ := hinit proposer hp
  have hsent := ((r.reachable n0).authentic h0).resolve_left hpl
  have echoes : ∀ a, net.Unblocked a → ∃ n, (r.at_ n).did a (echo x) := by
    intro a ha
    obtain ⟨n1, h1⟩ := hinit a ha.works
    obtain ⟨n2, h2⟩ := hsup a ha.works
    refine r.acts a (.echo x) (max n0 (max n1 n2)) trivial ha.works fun c hc hnot =>
      ⟨(r.le (by omega : n2 ≤ c)).did _ _ h2, ?_,
        .inl (.inl ((r.le (by omega : n1 ≤ c)).got _ _ _ h1))⟩
    intro y hy
    have hy' := (echo_from_proposer Net.unblocked_closed hpl (r.reachable c) ha hy).resolve_right
      (hno y)
    exact hnot (init_once (r.reachable c) ((r.le (by omega : n0 ≤ c)).did _ _ hsent) hy' ▸ hy)
  have readies : ∀ a, net.Unblocked a → ∃ n, (r.at_ n).did a (ready x) := by
    intro a ha
    obtain ⟨n1, h1⟩ := r.gets_strong ha (p := (· = .echo x)) fun b _ hb => by
      obtain ⟨n, hd⟩ := echoes b hb
      exact ⟨_, n, rfl, hd⟩
    refine r.acts a (.ready x) (max n0 n1) trivial ha.works fun c hc hnot =>
      ⟨?_, .inl (h1.later (r.le (by omega)))⟩
    intro y hy
    have hy' := (ready_from_proposer Net.unblocked_closed hpl (r.reachable c) ha hy).resolve_right
      (hno y)
    exact hnot (init_once (r.reachable c) ((r.le (by omega : n0 ≤ c)).did _ _ hsent) hy' ▸ hy)
  obtain ⟨c, hc⟩ := r.gets_strong hj (p := (· = .ready x)) fun a _ ha => by
    obtain ⟨n, hd⟩ := readies a ha
    exact ⟨_, n, rfl, hd⟩
  exact r.acts j (.accept x) c trivial hj.works fun _ hc' _ => hc.later (r.le hc')

/-- The same for the addition of a coin key (COB-9), which needs no proposer. Its run is about
this one key only: if all working validators support it, every unblocked one accepts it. -/
theorem censorship_resilience_key (r : Run net (rule net proposer noInit) due) {x : V}
    (hx : noInit x) (hone : ∀ y : V, y = x)
    (hsup : ∀ j, net.works j → ∃ n, (r.at_ n).did j (support x))
    {j : N} (hj : net.Unblocked j) : ∃ n, (r.at_ n).did j (accept x) := by
  have echoes : ∀ a, net.Unblocked a → ∃ n, (r.at_ n).did a (echo x) := by
    intro a ha
    obtain ⟨n, h⟩ := hsup a ha.works
    exact r.acts a (.echo x) n trivial ha.works fun c hc hnot =>
      ⟨(r.le hc).did _ _ h, fun y hy => hnot (hone y ▸ hy), .inl (.inr hx)⟩
  have readies : ∀ a, net.Unblocked a → ∃ n, (r.at_ n).did a (ready x) := by
    intro a ha
    obtain ⟨n, h⟩ := r.gets_strong ha (p := (· = .echo x)) fun b _ hb => by
      obtain ⟨n, hd⟩ := echoes b hb
      exact ⟨_, n, rfl, hd⟩
    exact r.acts a (.ready x) n trivial ha.works fun c hc hnot =>
      ⟨fun y hy => hnot (hone y ▸ hy), .inl (h.later (r.le hc))⟩
  obtain ⟨c, hc⟩ := r.gets_strong hj (p := (· = .ready x)) fun a _ ha => by
    obtain ⟨n, hd⟩ := readies a ha
    exact ⟨_, n, rfl, hd⟩
  exact r.acts j (.accept x) c trivial hj.works fun _ hc' _ => hc.later (r.le hc')

end CobaltV2.Broadcast
