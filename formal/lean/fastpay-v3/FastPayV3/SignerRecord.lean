import FastPayV3.Pruning
import FastPayV3.Bugs
import FastPayV3.Attestation

namespace FastPayV3

/-! The validator signer's FastPay record (`guard/lanes.wal`,
`reserve_fastpay` in `crates/node/src/validator_signer_guard/fastpay.rs`) and
three ways to shrink it. `HonestSingleLock` (`Quorum.lean`) and
`HonestVoteAttestLock` (`Attestation.lean`) are assumptions about this record.
Here they are derived from the record, or shown to fail.

`signed` lists the claims this key has signed and `retired` the inputs dropped
as retired. Both exist only for the proofs; the signer never reads them. -/

/-- What a vote and a cancel attestation have in common: a lock over inputs. -/
structure SignerClaim where
  lock   : LockId
  inputs : List OwnedObjectRef
  deriving Repr, DecidableEq

def FastPayOrderV3.claim (o : FastPayOrderV3) : SignerClaim := ⟨o.lockId, o.inputs⟩

structure RecordEntry where
  input : OwnedObjectRef
  lock  : LockId
  deriving Repr, DecidableEq

structure SignerRecord where
  entries       : List RecordEntry := []
  /-- `P` of issue #384: every lock closing at or below it is refused. -/
  prunedThrough : Nat := 0
  tombstones    : List OwnedObjectRef := []
  signed        : List SignerClaim := []
  retired       : List OwnedObjectRef := []
  deriving Repr, DecidableEq

/-- What the signer checks before it signs: the lock closes after `P`, no input
is a tombstone, and no input is recorded for another lock. -/
def SignerRecord.admits (r : SignerRecord) (c : SignerClaim) : Bool :=
  decide (r.prunedThrough < c.lock.recovery.recoveryClosesAtHeight) &&
  c.inputs.all fun i => !r.tombstones.contains i &&
    r.entries.all fun e => e.input != i || e.lock == c.lock

def SignerRecord.sign (r : SignerRecord) (c : SignerClaim) : SignerRecord :=
  if r.admits c then
    { r with entries := c.inputs.map (⟨·, c.lock⟩) ++ r.entries, signed := c :: r.signed }
  else r

/-- Issue #384 as read here: an input entry goes with the lock it is tagged
with (step 1), so pruning forgets every entry whose lock closes at or below `P`
(step 4) and refuses every order that closes at or below `P` (step 2). -/
def SignerRecord.pruneByClose (r : SignerRecord) (P : Nat) : SignerRecord :=
  { r with
    entries := r.entries.filter fun e => decide (P < e.lock.recovery.recoveryClosesAtHeight)
    prunedThrough := max r.prunedThrough P }

/-- The same, but each forgotten input leaves its reference behind. -/
def SignerRecord.pruneToTombstones (r : SignerRecord) (P : Nat) : SignerRecord :=
  { r.pruneByClose P with
    tombstones := (r.entries.filter fun e =>
      !decide (P < e.lock.recovery.recoveryClosesAtHeight)).map (·.input) ++ r.tombstones }

/-- Or drop nothing and only refuse what closes at or below `P`. -/
def SignerRecord.keepEntries (r : SignerRecord) (P : Nat) : SignerRecord :=
  { r with prunedThrough := max r.prunedThrough P }

/-- Forget every trace of inputs the finalized ledger shows as retired. -/
def SignerRecord.dropRetired (r : SignerRecord) (gone : List OwnedObjectRef) : SignerRecord :=
  { r with
    entries := r.entries.filter fun e => !gone.contains e.input
    tombstones := r.tombstones.filter fun i => !gone.contains i
    retired := gone ++ r.retired }

inductive SignerAction where
  | sign (claim : SignerClaim)
  | prune (through : Nat)
  | dropRetired (gone : List OwnedObjectRef)

def SignerRecord.act (r : SignerRecord) : SignerAction → SignerRecord
  | .sign c => r.sign c
  | .prune P => r.pruneToTombstones P
  | .dropRetired gone => r.dropRetired gone

def SignerRecord.after (actions : List SignerAction) : SignerRecord :=
  actions.foldl SignerRecord.act {}

/-! ### Dropping everything about a closed order -/

/-- One signer, any claim `a`, any `P` past its close, any later claim `b`: the
signer signs both. No margin added to `P` changes this. -/
theorem close_pruning_signs_again {a b : SignerClaim} {P : Nat}
    (opened : 0 < a.lock.recovery.recoveryClosesAtHeight)
    (closed : a.lock.recovery.recoveryClosesAtHeight ≤ P)
    (later : P < b.lock.recovery.recoveryClosesAtHeight) :
    ((({} : SignerRecord).sign a).pruneByClose P |>.sign b).signed = [b, a] := by
  have first : ({} : SignerRecord).sign a =
      { entries := a.inputs.map (⟨·, a.lock⟩), signed := [a] } := by
    simp [SignerRecord.sign, SignerRecord.admits, opened]
  have emptied : (a.inputs.map (RecordEntry.mk · a.lock)).filter
      (fun e => decide (P < e.lock.recovery.recoveryClosesAtHeight)) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro e mem
    obtain ⟨i, _, rfl⟩ := List.mem_map.mp mem
    simp [Nat.not_lt.mpr closed]
  simp only [first, SignerRecord.pruneByClose, emptied]
  simp [SignerRecord.sign, SignerRecord.admits, later]

/-- Alice's second order on the same input, to a third party, valid
`[130, 140]`, closing at `150`. -/
def secondOrder : FastPayOrderV3 :=
  let core : OrderCore :=
    { domainId := 1
      recovery := { committeeEpoch := 7, validFromHeight := 130, expiresAtHeight := 140,
                    recoveryClosesAtHeight := 150 }
      payload := .transfer [{ id := obj1Id, version := 1 }]
        [{ owner := 3, value := 99, asset := nativeAssetId }] 1 2 }
  { core, lockId := core }

/-- Six signers that all prune this way. Each signs `orderA`,
prunes through 125 and is then asked for `secondOrder`. An honest node would
not ask: its own lock table, not modelled here, still holds the input. -/
def closePrunedSigner : SignerRecord :=
  ((({} : SignerRecord).sign orderA.claim).pruneByClose 125).sign secondOrder.claim

/-- A signature verifies only if that signer's record shows the claim. -/
def closePrunedCtx : VerificationContext :=
  { fixtureCtx6 with
    verifyValidatorSig := fun v o sig =>
      sig == v * 1000 + o.nonce && closePrunedSigner.signed.contains o.claim }

def secondCert : FastPayCertificateV3 :=
  { order := secondOrder, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 2
    votes := [1, 2, 3, 4, 5].map fun v => { validatorId := v, sig := v * 1000 + 2 } }

/-- With redemption v1 active the first certificate has no deadline, so both
certificates are complete and each settles at height 150 on the fixture ledger.
The Rust ledger test shows that settling one voids the other. -/
theorem close_pruning_two_certificates :
    (verifyCertificateV3 certA_subset1 closePrunedCtx 110).isOk = true ∧
    (verifyCertificateV3 secondCert closePrunedCtx 140).isOk = true ∧
    certA_subset1.order ≠ secondCert.order ∧
    inputsOverlap certA_subset1.order.inputs secondCert.order.inputs = true ∧
    (fileCertificate (some 1) false fixtureLedger certA_subset1 closePrunedCtx 150).isOk = true ∧
    (fileCertificate (some 1) false fixtureLedger secondCert closePrunedCtx 150).isOk = true := by
  decide

/-- So the assumption behind `cross_lane_exclusivity` fails with no faulty
signer at all. -/
theorem close_pruning_breaks_single_lock : ¬ HonestSingleLock closePrunedCtx [] := by
  intro single
  exact absurd (single 1 orderA secondOrder 1001 1002 (by decide) (by decide) (by decide)
    (by decide) (by decide)) (by decide)

/-! ### Records that keep the promise -/

/-- Every signed claim is still accounted for, input by input, and claims under
two locks share only retired inputs. -/
structure SignerRecord.Sound (r : SignerRecord) : Prop where
  kept : ∀ c ∈ r.signed, ∀ i ∈ c.inputs,
    ⟨i, c.lock⟩ ∈ r.entries ∨ i ∈ r.tombstones ∨ i ∈ r.retired
  single : ∀ c ∈ r.signed, ∀ d ∈ r.signed, ∀ i ∈ c.inputs, i ∈ d.inputs →
    i ∉ r.retired → c.lock = d.lock

theorem SignerRecord.Sound.act {r : SignerRecord} (sound : r.Sound) (x : SignerAction) :
    (r.act x).Sound := by
  cases x with
  | sign c =>
    simp only [SignerRecord.act, SignerRecord.sign]
    split
    · next ok =>
      simp only [SignerRecord.admits, Bool.and_eq_true, beq_iff_eq, List.all_eq_true,
        Bool.or_eq_true, bne_iff_ne, Bool.not_eq_true', decide_eq_true_eq] at ok
      obtain ⟨_, free⟩ := ok
      have fresh : ∀ d ∈ r.signed, ∀ i ∈ c.inputs, i ∈ d.inputs → i ∉ r.retired →
          c.lock = d.lock := by
        intro d hd i hi hid live
        obtain ⟨noStone, recorded⟩ := free i hi
        rcases sound.kept d hd i hid with entry | stone | gone
        · rcases recorded _ entry with other | same
          · exact absurd rfl other
          · exact same.symm
        · exact absurd (List.contains_iff_mem.mpr stone) (by rw [noStone]; decide)
        · exact absurd gone live
      refine ⟨?_, ?_⟩
      · intro d hd i hi
        rcases List.mem_cons.mp hd with rfl | hd
        · exact .inl (List.mem_append.mpr (.inl (List.mem_map.mpr ⟨i, hi, rfl⟩)))
        · rcases sound.kept d hd i hi with entry | rest
          · exact .inl (List.mem_append.mpr (.inr entry))
          · exact .inr rest
      · intro d hd e he i hi hj live
        rcases List.mem_cons.mp hd with ed | md <;> rcases List.mem_cons.mp he with ee | me
        · rw [ed, ee]
        · subst ed; exact fresh e me i hi hj live
        · subst ee; exact (fresh d md i hj hi live).symm
        · exact sound.single d md e me i hi hj live
    · exact sound
  | prune P =>
    refine ⟨?_, sound.single⟩
    intro o ho i hi
    rcases sound.kept o ho i hi with entry | stone | gone
    · by_cases open_ : P < o.lock.recovery.recoveryClosesAtHeight
      · exact .inl (List.mem_filter.mpr ⟨entry, by simpa using open_⟩)
      · refine .inr (.inl (List.mem_append.mpr (.inl (List.mem_map.mpr ⟨⟨i, o.lock⟩, ?_, rfl⟩))))
        exact List.mem_filter.mpr ⟨entry, by simpa using open_⟩
    · exact .inr (.inl (List.mem_append.mpr (.inr stone)))
    · exact .inr (.inr gone)
  | dropRetired gone =>
    refine ⟨?_, ?_⟩
    · intro o ho i hi
      by_cases drop : i ∈ gone
      · exact .inr (.inr (List.mem_append.mpr (.inl drop)))
      · rcases sound.kept o ho i hi with entry | stone | old
        · exact .inl (List.mem_filter.mpr ⟨entry, by simpa using drop⟩)
        · exact .inr (.inl (List.mem_filter.mpr ⟨stone, by simpa using drop⟩))
        · exact .inr (.inr (List.mem_append.mpr (.inr old)))
    · intro o ho p hp i hi hj live
      exact sound.single o ho p hp i hi hj fun old =>
        live (List.mem_append.mpr (.inr old))

/-- A tombstone and the whole input entry are interchangeable: whatever is asked
(`inl`) and pruned (`inr`), in whatever order, a key that follows either rule
signs the same claims. A claim under a closed lock never gets as far as its
inputs, so the lock in a closed entry decides nothing. -/
theorem tombstones_sign_as_kept_entries (steps : List (SignerClaim ⊕ Nat)) :
    (steps.foldl (fun r x => x.elim r.sign r.pruneToTombstones) ({} : SignerRecord)).signed =
      (steps.foldl (fun r x => x.elim r.sign r.keepEntries) ({} : SignerRecord)).signed := by
  have pruned : ∀ (r : SignerRecord) (P : Nat) (c : SignerClaim),
      (r.pruneToTombstones P).admits c =
        (decide (P < c.lock.recovery.recoveryClosesAtHeight) && r.admits c) := by
    intro r P c
    rw [Bool.eq_iff_iff]
    simp only [SignerRecord.admits, SignerRecord.pruneToTombstones, SignerRecord.pruneByClose,
      Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq, Nat.max_lt, Bool.not_eq_true',
      Bool.or_eq_true, bne_iff_ne, beq_iff_eq, List.mem_filter, ← Bool.not_eq_true,
      List.contains_iff_mem, List.mem_append, List.mem_map]
    constructor
    · rintro ⟨⟨old, new⟩, free⟩
      refine ⟨new, old, fun i hi => ⟨fun stone => (free i hi).1 (.inr stone), fun e he => ?_⟩⟩
      by_cases live : P < e.lock.recovery.recoveryClosesAtHeight
      · exact (free i hi).2 e ⟨he, live⟩
      · exact .inl fun same => (free i hi).1 (.inl ⟨e, ⟨he, live⟩, same⟩)
    · rintro ⟨new, old, free⟩
      refine ⟨⟨old, new⟩, fun i hi => ⟨?_, fun e he => (free i hi).2 e he.1⟩⟩
      rintro (⟨e, ⟨he, closed⟩, same⟩ | stone)
      · rcases (free i hi).2 e he with other | lock
        · exact other same
        · exact closed (lock ▸ new)
      · exact (free i hi).1 stone
  have kept : ∀ (r : SignerRecord) (P : Nat) (c : SignerClaim),
      (r.keepEntries P).admits c =
        (decide (P < c.lock.recovery.recoveryClosesAtHeight) && r.admits c) := by
    intro r P c
    rw [Bool.eq_iff_iff]
    simp only [SignerRecord.admits, SignerRecord.keepEntries, Bool.and_eq_true,
      decide_eq_true_eq, Nat.max_lt]
    constructor
    · rintro ⟨⟨old, new⟩, free⟩; exact ⟨new, old, free⟩
    · rintro ⟨new, old, free⟩; exact ⟨⟨old, new⟩, free⟩
  have recorded : ∀ (r : SignerRecord) (d c : SignerClaim), r.admits d = true →
      (r.sign d).admits c = (r.admits c && c.inputs.all fun i =>
        (d.inputs.map (RecordEntry.mk · d.lock)).all fun e => e.input != i || e.lock == c.lock) := by
    intro r d c ok
    rw [SignerRecord.sign, if_pos ok, Bool.eq_iff_iff]
    simp only [SignerRecord.admits, List.all_append, Bool.and_eq_true, List.all_eq_true]
    constructor
    · rintro ⟨above, free⟩
      exact ⟨⟨above, fun i hi => ⟨(free i hi).1, (free i hi).2.2⟩⟩, fun i hi => (free i hi).2.1⟩
    · rintro ⟨⟨above, free⟩, new⟩
      exact ⟨above, fun i hi => ⟨(free i hi).1, new i hi, (free i hi).2⟩⟩
  suffices ∀ (xs : List (SignerClaim ⊕ Nat)) (r s : SignerRecord),
      (∀ c, r.admits c = s.admits c) → r.signed = s.signed →
      (xs.foldl (fun r x => x.elim r.sign r.pruneToTombstones) r).signed =
        (xs.foldl (fun r x => x.elim r.sign r.keepEntries) s).signed from
    this steps {} {} (fun _ => rfl) rfl
  intro xs
  induction xs with
  | nil => exact fun _ _ _ same => same
  | cons x xs ih =>
    intro r s admits same
    cases x with
    | inl d =>
      by_cases ok : r.admits d = true
      · have ok' : s.admits d = true := admits d ▸ ok
        refine ih _ _ (fun c => ?_) ?_
        · simp only [Sum.elim_inl]
          rw [recorded r d c ok, recorded s d c ok', admits c]
        · simp [SignerRecord.sign, ok, ok', same]
      · have ok' : ¬ s.admits d = true := admits d ▸ ok
        refine ih _ _ (fun c => ?_) ?_
        · simp [SignerRecord.sign, ok, ok', admits c]
        · simp [SignerRecord.sign, ok, ok', same]
    | inr P =>
      refine ih _ _ (fun c => ?_) same
      simp only [Sum.elim_inr]
      rw [pruned, kept, admits c]

theorem SignerRecord.after_sound (actions : List SignerAction) :
    (SignerRecord.after actions).Sound := by
  suffices ∀ (xs : List SignerAction) (r : SignerRecord), r.Sound →
      (xs.foldl SignerRecord.act r).Sound from
    this actions {} ⟨by simp, by simp⟩
  intro xs
  induction xs with
  | nil => exact fun _ h => h
  | cons x xs ih => exact fun r h => ih _ (h.act x)

/-- Honest signatures come from a record that followed the rules above. The
guard also recomputes the lock of an order before it votes. -/
structure SignsFromRecord (ctx : VerificationContext) (byzantine : List ValidatorId)
    (history : ValidatorId → List SignerAction) : Prop where
  vote : ∀ v o sig, v ∈ ctx.committee → v ∉ byzantine → ctx.verifyValidatorSig v o sig = true →
    o.lockId = o.core ∧ o.claim ∈ (SignerRecord.after (history v)).signed
  attest : ∀ v lock inputs sig, v ∈ ctx.committee → v ∉ byzantine →
    ctx.verifyAttestationSig v lock inputs sig = true →
    ⟨lock, inputs⟩ ∈ (SignerRecord.after (history v)).signed

theorem order_eq_of_lock {a b : FastPayOrderV3} (la : a.lockId = a.core)
    (lb : b.lockId = b.core) (same : a.lockId = b.lockId) : a = b := by
  cases a; cases b; simp_all

/-- Tombstones keep both assumptions in full, whatever was pruned and whenever,
with nothing to learn from the chain. -/
theorem tombstones_give_both_locks {ctx : VerificationContext} {byzantine : List ValidatorId}
    {history : ValidatorId → List SignerAction} (signs : SignsFromRecord ctx byzantine history)
    (keeps : ∀ v, (SignerRecord.after (history v)).retired = []) :
    HonestSingleLock ctx byzantine ∧ HonestVoteAttestLock ctx byzantine := by
  constructor
  · intro v o p s t member honest overlap hs ht
    obtain ⟨i, hi, hj⟩ := (inputsOverlap_iff _ _).mp overlap
    obtain ⟨lo, mo⟩ := signs.vote v o s member honest hs
    obtain ⟨lp, mp⟩ := signs.vote v p t member honest ht
    exact order_eq_of_lock lo lp ((SignerRecord.after_sound (history v)).single _ mo _ mp
      i hi hj (by simp [keeps v]))
  · intro v o lock inputs s t member honest overlap hs ht
    obtain ⟨i, hi, hj⟩ := (inputsOverlap_iff _ _).mp overlap
    exact (SignerRecord.after_sound (history v)).single _ (signs.attest v lock inputs t member
      honest ht) _ (signs.vote v o s member honest hs).2 i hj hi (by simp [keeps v])

/-- Dropping retired inputs too bounds the record, and no complete certificate
can conflict with a payment that is still redeemable. -/
theorem dropping_retired_keeps_live_claims {ctx : VerificationContext}
    {byzantine : List ValidatorId} {f h k : Nat} {s : LedgerState}
    {c d : FastPayCertificateV3} {history : ValidatorId → List SignerAction}
    (quorum : 2 * ctx.quorum > ctx.committee.length + f) (faulty : byzantine.length ≤ f)
    (signs : SignsFromRecord ctx byzantine history)
    (gone : ∀ v, ∀ i ∈ (SignerRecord.after (history v)).retired, i ∈ c.order.inputs →
      currentInputs s c = false)
    (claim : LiveClaim s c ctx) (other : verifyCertificateV3 d ctx h = .ok k)
    (overlap : inputsOverlap c.order.inputs d.order.inputs = true) :
    c.order = d.order := by
  obtain ⟨n, valid⟩ := claim.valid
  obtain ⟨nc, sc, lc, vc⟩ := verifyCertificateV3_validVoters valid
  obtain ⟨nd, sd, ld, vd⟩ := verifyCertificateV3_validVoters other
  obtain ⟨v, member, hc, hd, honest⟩ :=
    quorum_intersection_honest nc nd sc sd lc ld faulty quorum
  obtain ⟨sig, hs⟩ := vc v hc
  obtain ⟨tig, ht⟩ := vd v hd
  obtain ⟨i, hi, hj⟩ := (inputsOverlap_iff _ _).mp overlap
  obtain ⟨lo, mo⟩ := signs.vote v _ sig member honest hs
  obtain ⟨lp, mp⟩ := signs.vote v _ tig member honest ht
  refine order_eq_of_lock lo lp ((SignerRecord.after_sound (history v)).single _ mo _ mp
    i hi hj fun old => ?_)
  exact absurd (gone v i old hi) (by simp [claim.current])

end FastPayV3
