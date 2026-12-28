import FastPayEpoch.Queue
import FastPayEpoch.Free

/-!
# The block as proof of its votes (FPAY-20), and certificates that stay good (FPAY-11)

An honest member signs a block only if it has checked the votes of every certificate in it. So
the votes may be deleted: the signatures on the block show that they were there.
-/
namespace FastPayEpoch

variable {P : Params} {w : World}

/-- What the signatures under a block of epoch `e` say in the state `w`: `q` different members
have signed, and each honest one checked, at some moment before, the votes of all certificates. -/
structure SignedBlock (P : Params) (w : World) (e : Nat) (certs : List Order) (sigs : List V) :
    Prop where
  nodup : sigs.Nodup
  enough : sigs.length ≥ P.q e
  members : ∀ v ∈ sigs, v ∈ P.com e
  checked : ∀ v ∈ sigs, v ∉ P.bad e → ∃ u, Reach P u ∧ Steps P u w ∧ ∀ o ∈ certs, Cert P u e o

/-- **The block proves the votes**: with `q` signatures on the block, every certificate in it had
`q` valid votes when an honest member signed, whether or not anybody still has them. -/
theorem block_proves_votes {e : Nat} {certs : List Order} {sigs : List V}
    (h : SignedBlock P w e certs sigs) :
    ∃ v ∈ sigs, v ∉ P.bad e ∧ ∃ u, Reach P u ∧ Steps P u w ∧ ∀ o ∈ certs, Cert P u e o := by
  obtain ⟨v, hv, _, hb⟩ := two_quorums P e h.nodup h.nodup h.enough h.enough h.members h.members
  exact ⟨v, hv, hb, h.checked v hv hb⟩

/-- So who replays the block may count on what a certificate promises: no other certificate of
the epoch spends the same coin. -/
theorem replayed_has_no_rival (hw : Reach P w) {e : Nat} {certs : List Order} {sigs : List V}
    (h : SignedBlock P w e certs sigs) {o o' : Order} (ho : o ∈ certs) (c' : Cert P w e o')
    {r : Ref} (hr : r ∈ o.ins) (hr' : r ∈ o'.ins) : o = o' := by
  obtain ⟨_, _, _, u, _, s, hc⟩ := block_proves_votes h
  exact no_two_certificates hw (s.cert (hc o ho)) c' hr hr'

/-- **A valid certificate stays good** (FPAY-11): as long as the epoch lasts, it either stands in
the ledger or can still enter it. -/
theorem certificate_stays_good {w' : World} (hw : Reach P w) (s : Steps P w w') {e : Nat}
    {o : Order} (v : Valid P w (.pay e o)) (same : ep w'.chain = ep w.chain) :
    Item.pay e o ∈ w'.chain ∨ Valid P w' (.pay e o) := by
  by_cases inn : Item.pay e o ∈ w'.chain
  · exact .inl inn
  right
  obtain ⟨he, ct, ck, un⟩ := v
  have hw' := hw.steps s
  have ct' := s.cert ct
  obtain ⟨m, hm⟩ := s.chain
  have em : ep (m ++ w.chain) = ep w.chain := by rw [hm]; exact same
  refine ⟨he.trans same.symm, ct', ?_, fun q hq => ?_⟩
  · have := ck.same_epoch em
    rwa [hm] at this
  obtain ⟨hmade, hused⟩ := un q hq
  refine ⟨made_mono (fun x hx => s.chain.subset hx) hmade, fun now => ?_⟩
  rw [← hm] at now
  obtain ⟨e', o', h1, h2, h3⟩ := coin_leaves_only_by_certificate hw' hm.symm em now hused
  have hin : Item.pay e' o' ∈ w'.chain := by rw [← hm]; exact List.mem_append.mpr (.inl h1)
  have I := inv hw'
  have hle : e' ≤ ep w'.chain := I.tag.le hin
  have hge : ¬ e' < ep w.chain := by
    intro lt
    have tg := I.tag
    rw [← hm] at tg hin
    exact hused (.inl ⟨e', o', tg.back hin lt, h2⟩)
  have ee : e' = e := by omega
  rw [ee] at h3 hin
  have := I.oneCert h3 ct' h2 hq
  rw [this] at hin
  exact inn hin

end FastPayEpoch
