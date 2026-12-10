import FastPayV3.StateMachine
import FastPayV3.Quorum

namespace FastPayV3

/-! ### Shared Concrete 6-Validator Fixture (n = 6, q = 5) -/

/-- Canonical test policy: activation = 90, max validity = 20, max recovery = 20. -/
def fixturePolicy : RecoveryPolicyV1 :=
  { activationHeight := 90, maxValidityBlocks := 20, maxRecoveryBlocks := 20 }

/-- Deterministic test output ID generator (collision-free on test inputs). -/
def fixtureDeriveOutputId (owner nonce idx : Nat) (spec : OwnedOutputSpec) : ObjectId :=
  10000 + owner * 1000 + nonce * 100 + idx * 10 + spec.owner

/-- 6-validator committee `[1, 2, 3, 4, 5, 6]` with `quorum = expectedQuorum 6 = 5`.
    Uses concrete deterministic signature predicates:
    - Owner signature valid iff `sig == owner * 100 + order.nonce`
    - Validator signature valid iff `sig == validatorId * 1000 + order.nonce` -/
def fixtureCtx6 : VerificationContext :=
  { committee          := [1, 2, 3, 4, 5, 6]
    expectedDomain     := 1
    committeeEpoch     := 7
    policy             := fixturePolicy
    quorum             := expectedQuorum 6
    maxOwnedObjects    := 65536
    maxRecoveryReveals := 4096
    maxVersionFences   := 65536
    verifyOwnerSig     := fun owner order sig => sig == owner * 100 + order.nonce
    verifyValidatorSig := fun vid order sig => sig == vid * 1000 + order.nonce
    deriveOutputId     := fixtureDeriveOutputId }

def aliceId : OwnerId := 1
def bobId   : OwnerId := 2
def obj1Id  : ObjectId := 42

/-- Initial ledger with Alice owning object 42 (version 1, value 100 PFT). -/
def fixtureLedger : LedgerState :=
  { accounts     := [{ addr := 1, balance := 500 }]
    ownedObjects := [{ id := obj1Id, version := 1, owner := aliceId, value := 100, asset := nativeAssetId }]
    reveals      := []
    fences       := []
    burnedFees   := 0 }

/-- Order A: Alice pays Bob 99 PFT (+1 fee) from `(obj 42, v=1)`, valid `[100, 110]`, recovery closes `120`. -/
def orderACore : OrderCore :=
  { domainId := 1
    recovery :=
      { committeeEpoch         := 7
        validFromHeight        := 100
        expiresAtHeight        := 110
        recoveryClosesAtHeight := 120 }
    payload := .transfer
      [{ id := obj1Id, version := 1 }]
      [{ owner := bobId, value := 99, asset := nativeAssetId }]
      1
      1 }

def orderA : FastPayOrderV3 :=
  { core := orderACore, lockId := orderACore }

def signedOrderA : SignedOrderV3 :=
  { order := orderA, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 1 }

/-- Quorum subset 1: validators `{1, 2, 3, 4, 5}` (5 of 6). -/
def certA_subset1 : FastPayCertificateV3 :=
  { order       := orderA
    ownerPubkey := aliceId
    ownerSig    := aliceId * 100 + 1
    votes       := [1, 2, 3, 4, 5].map fun v => { validatorId := v, sig := v * 1000 + 1 } }

/-- Quorum subset 2: validators `{2, 3, 4, 5, 6}` (5 of 6) for the EXACT SAME order & lock_id. -/
def certA_subset2 : FastPayCertificateV3 :=
  { order       := orderA
    ownerPubkey := aliceId
    ownerSig    := aliceId * 100 + 1
    votes       := [2, 3, 4, 5, 6].map fun v => { validatorId := v, sig := v * 1000 + 1 } }

/-! ### Bug 2 (counter-example, historical model): two quorum subsets of one order deadlock recovery -/

/-- Helper: when a filtered reveal list has two elements with distinct `certificateDigest`s,
    `dedupBy (·.certificateDigest)` has length `> 1`. -/
private theorem dedupBy_two_ne_gt_one {α β : Type} [DecidableEq β] (key : α → β)
    (a b : α) (hne : key a ≠ key b) :
    (dedupBy key [a, b]).length > 1 := by
  simp [dedupBy, Ne.symm hne]

/-- **General Multi-Subset Deadlock Theorem (`n > q`):**
    For ANY committee context `ctx`, ANY initial state `s0` with unfenced inputs, empty reveals
    for `order.lockId`, and reveal buffer room for 2 entries, and ANY two valid certificates
    `cert1, cert2` for the **exact same order** (`cert1.order = cert2.order`) with distinct
    canonical vote subsets (`sortVotes cert1.votes ≠ sortVotes cert2.votes`):
    - Both `recordRecoveryRevealLive` calls SUCCEED, AND
    - `executeRecoveryDecisionLive` returns `.error .invalidRecovery` at every
      height `hDec ≥ order.recovery.recoveryClosesAtHeight`! -/
theorem live_multisubset_reveal_deadlock_general
    (ctx : VerificationContext)
    (s0 : LedgerState)
    (cert1 cert2 : FastPayCertificateV3)
    (h1 h2 k1 k2 : Nat)
    (hsameOrder : cert2.order = cert1.order)
    (hdiffVotes : sortVotes cert1.votes ≠ sortVotes cert2.votes)
    (hnonEmptyInputs : cert1.order.inputs ≠ [])
    (hh1_gt : h1 > cert1.order.recovery.expiresAtHeight)
    (hh1_lt : h1 < cert1.order.recovery.recoveryClosesAtHeight)
    (hh2_gt : h2 > cert1.order.recovery.expiresAtHeight)
    (hh2_lt : h2 < cert1.order.recovery.recoveryClosesAtHeight)
    (hunfenced : ensureInputsUnfenced s0 cert1.order.inputs = .ok ())
    (hnoExisting : ∀ r ∈ s0.reveals, r.lockId ≠ cert1.order.lockId ∧ r.certificateDigest ≠ certificateDigest cert1 ∧ r.certificateDigest ≠ certificateDigest cert2)
    (hcap : s0.reveals.length + 2 ≤ ctx.maxRecoveryReveals)
    (hfenceCap : s0.fences.length < ctx.maxVersionFences)
    (hnoFence : s0.fences.find? (fun f => f.lockId == cert1.order.lockId && f.inputs == cert1.order.inputs) = none)
    (hver1 : verifyCertificateV3 cert1 ctx cert1.order.recovery.expiresAtHeight = .ok k1)
    (hver2 : verifyCertificateV3 cert2 ctx cert2.order.recovery.expiresAtHeight = .ok k2) :
    ∃ s1 rev1 s2 rev2,
      recordRecoveryRevealLive s0 cert1 ctx h1 = .ok (s1, rev1) ∧
      recordRecoveryRevealLive s1 cert2 ctx h2 = .ok (s2, rev2) ∧
      ∀ hDec ≥ cert1.order.recovery.recoveryClosesAtHeight,
        hDec > 0 →
        executeRecoveryDecisionLive s2
          { submittedAtHeight := hDec
            signedOrder := { order := cert1.order, ownerPubkey := cert1.ownerPubkey, ownerSig := cert1.ownerSig } }
          ctx hDec = .error .invalidRecovery := by
  have hdiffDig : certificateDigest cert1 ≠ certificateDigest cert2 := by
    intro heq
    apply hdiffVotes
    have := congrArg CertDigest.sortedVotes heq
    exact this
  have hfind1 : s0.reveals.find? (fun e => e.certificateDigest == certificateDigest cert1) = none := by
    rw [List.find?_eq_none]
    intro r hr
    have hne := (hnoExisting r hr).2.1
    simp [hne]
  have hcap1 : ¬ (s0.reveals.length ≥ ctx.maxRecoveryReveals) := by omega
  have hrev1_eq : recordRecoveryRevealLive s0 cert1 ctx h1 =
      .ok ({ s0 with reveals := s0.reveals ++ [{ lockId := cert1.order.lockId
                                                 orderDigest := orderDigest cert1.order
                                                 certificateDigest := certificateDigest cert1
                                                 revealedAtHeight := h1
                                                 certificate := cert1 }] },
           { lockId := cert1.order.lockId
             orderDigest := orderDigest cert1.order
             certificateDigest := certificateDigest cert1
             revealedAtHeight := h1
             certificate := cert1 }) := by
    unfold recordRecoveryRevealLive
    have hle1 : ¬ (h1 ≤ cert1.order.recovery.expiresAtHeight) := by omega
    have hge1 : ¬ (h1 ≥ cert1.order.recovery.recoveryClosesAtHeight) := by omega
    simp [hle1, hge1, hunfenced, hcap1, hver1, hfind1, bind, Except.bind]
  let rev1 : RecoveryRevealV1 :=
    { lockId := cert1.order.lockId
      orderDigest := orderDigest cert1.order
      certificateDigest := certificateDigest cert1
      revealedAtHeight := h1
      certificate := cert1 }
  let s1 : LedgerState := { s0 with reveals := s0.reveals ++ [rev1] }
  have hunfenced1 : ensureInputsUnfenced s1 cert2.order.inputs = .ok () := by
    rw [hsameOrder]
    exact hunfenced
  have hcap2 : ¬ (s1.reveals.length ≥ ctx.maxRecoveryReveals) := by
    simp [s1]
    omega
  have hfind2 : s1.reveals.find? (fun e => e.certificateDigest == certificateDigest cert2) = none := by
    rw [List.find?_eq_none]
    intro r hr
    simp only [s1, List.mem_append, List.mem_singleton] at hr
    cases hr with
    | inl h =>
      have hne := (hnoExisting r h).2.2
      simp [hne]
    | inr h =>
      subst h
      simp [rev1, hdiffDig]
  let rev2 : RecoveryRevealV1 :=
    { lockId := cert2.order.lockId
      orderDigest := orderDigest cert2.order
      certificateDigest := certificateDigest cert2
      revealedAtHeight := h2
      certificate := cert2 }
  let s2 : LedgerState := { s1 with reveals := s1.reveals ++ [rev2] }
  have hrev2_eq : recordRecoveryRevealLive s1 cert2 ctx h2 = .ok (s2, rev2) := by
    unfold recordRecoveryRevealLive
    have hle2 : ¬ (h2 ≤ cert2.order.recovery.expiresAtHeight) := by rw [hsameOrder]; omega
    have hge2 : ¬ (h2 ≥ cert2.order.recovery.recoveryClosesAtHeight) := by rw [hsameOrder]; omega
    simp [hle2, hge2, hunfenced1, hcap2, hver2, hfind2, s2, rev2, bind, Except.bind]
  refine ⟨s1, rev1, s2, rev2, hrev1_eq, hrev2_eq, ?_⟩
  intro hDec hhDec hhDecPos
  unfold executeRecoveryDecisionLive
  have hinputsEmpty : cert1.order.inputs.isEmpty = false := by
    cases h : cert1.order.inputs
    · exact absurd h hnonEmptyInputs
    · rfl
  have hne0 : hDec ≠ 0 := by omega
  have hlt : ¬ (hDec < cert1.order.recovery.recoveryClosesAtHeight) := by omega
  have hfenceCap' : ensureFenceCapacity s2 ctx = .ok () := by
    unfold ensureFenceCapacity
    have : ¬ (s2.fences.length ≥ ctx.maxVersionFences) := by
      simp [s2, s1]
      omega
    simp [this]
  have hunfenced2 : ensureInputsUnfenced s2 cert1.order.inputs = .ok () := hunfenced
  have hnoFence2 : s2.fences.find? (fun f => f.lockId == cert1.order.lockId && f.inputs == cert1.order.inputs) = none :=
    hnoFence
  have hfilter0 : s0.reveals.filter (fun r => r.lockId == cert1.order.lockId) = [] := by
    rw [List.filter_eq_nil_iff]
    intro r hr
    have hne := (hnoExisting r hr).1
    simp [hne]
  have hfilter2 : s2.reveals.filter (fun r => r.lockId == cert1.order.lockId) = [rev1, rev2] := by
    simp [s2, s1, List.filter_append, hfilter0, rev1, rev2, hsameOrder]
  have hdedup_gt : (dedupBy (·.certificateDigest) [rev1, rev2]).length > 1 :=
    dedupBy_two_ne_gt_one (·.certificateDigest) rev1 rev2 hdiffDig
  simp [hinputsEmpty, hne0, hlt, hnoFence2, hunfenced2, hfenceCap', hfilter2, hdedup_gt,
        bind, Except.bind]

/-- **Counterexample Theorem (Concrete `n = 6, q = 5`):**
    In the historical model (`recordRecoveryRevealLive`, `executeRecoveryDecisionLive`):
    1. `certA_subset1` (`{v1..v5}`) and `certA_subset2` (`{v2..v6}`) certify the **exact same
       order and `lock_id`**, yet have **distinct `certificateDigest`s**.
    2. BOTH certificates are accepted by `recordRecoveryRevealLive` during the reveal window.
    3. Thereafter, `executeRecoveryDecisionLive` rejects with `.invalidRecovery`
       at EVERY height `hDec ≥ 120`, permanently deadlocking recovery and freezing Alice's/Bob's funds! -/
theorem live_multisubset_reveal_deadlock_6v :
    certA_subset1.order = certA_subset2.order ∧
    certA_subset1.order.lockId = certA_subset2.order.lockId ∧
    certificateDigest certA_subset1 ≠ certificateDigest certA_subset2 ∧
    ∃ s1 rev1 s2 rev2,
      recordRecoveryRevealLive fixtureLedger certA_subset1 fixtureCtx6 111 = .ok (s1, rev1) ∧
      recordRecoveryRevealLive s1 certA_subset2 fixtureCtx6 112 = .ok (s2, rev2) ∧
      ∀ hDec ≥ 120,
        executeRecoveryDecisionLive s2
          { submittedAtHeight := hDec, signedOrder := signedOrderA }
          fixtureCtx6 hDec = .error .invalidRecovery := by
  refine ⟨rfl, rfl, by decide, ?_⟩
  have hgen := live_multisubset_reveal_deadlock_general
    fixtureCtx6 fixtureLedger certA_subset1 certA_subset2 111 112 5 5
    rfl (by decide) (by decide) (by decide) (by decide) (by decide) (by decide)
    rfl (by intro r hr; simp [fixtureLedger] at hr) (by decide) (by decide) rfl
    rfl rfl
  rcases hgen with ⟨s1, rev1, s2, rev2, h1, h2, hdec⟩
  exact ⟨s1, rev1, s2, rev2, h1, h2, fun hDec hh => hdec hDec hh (by omega)⟩

/-! ### Bug 1 (counter-example, historical model): cross-lock cancellation of a revealed certificate -/

/-- Shadow Order B: Alice privately signs a SECOND order spending the SAME `(obj 42, v=1)`
    with a different nonce (`nonce = 2`, paying herself), giving `lockId B ≠ lockId A`,
    and collects **ZERO** validator votes. -/
def orderBCore : OrderCore :=
  { domainId := 1
    recovery :=
      { committeeEpoch         := 7
        validFromHeight        := 100
        expiresAtHeight        := 110
        recoveryClosesAtHeight := 120 }
    payload := .transfer
      [{ id := obj1Id, version := 1 }]
      [{ owner := aliceId, value := 99, asset := nativeAssetId }]
      1
      2 }

def orderB : FastPayOrderV3 :=
  { core := orderBCore, lockId := orderBCore }

def signedOrderB : SignedOrderV3 :=
  { order := orderB, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 2 }

/-- **Counter-example (Bug 1, cross-lock cancellation; historical model):**
    In the historical model (`executeRecoveryDecisionLive`):
    1. Bob has a valid 5-of-6 quorum certificate `certA_subset1` for `orderA` paying Bob 99 PFT
       from `(obj 42, v=1)`, and Bob reveals it on-chain at height 111 (`s0 → s1`).
    2. At height 120, Alice submits `executeRecoveryDecisionLive` for her un-voted shadow order
       `orderB` (same input `(obj 42, v=1)`, different `lockId`).
    3. Because `executeRecoveryDecisionLive` filters reveals ONLY by `reveal.lockId == orderB.lockId`,
       it ignores Bob's revealed certificate `certA_subset1`, executes `.cancelled`, bumps `obj 42`
       to version 2 (still owned by Alice with full 100 PFT!), and fences `(obj 42, 1)` (`s1 → s2`).
    4. Bob's subsequent recovery decision for his validly certified & revealed `orderA` is
       permanently rejected with `.error .versionFenced`! -/
theorem live_cross_lock_cancellation_exploit :
    orderA.lockId ≠ orderB.lockId ∧
    ∃ s1 revA s2 fenceB,
      recordRecoveryRevealLive fixtureLedger certA_subset1 fixtureCtx6 111 = .ok (s1, revA) ∧
      executeRecoveryDecisionLive s1
        { submittedAtHeight := 120, signedOrder := signedOrderB }
        fixtureCtx6 120 = .ok (s2, fenceB) ∧
      fenceB.decision = .cancelled ∧
      s2.ownedObjects = [{ id := obj1Id, version := 2, owner := aliceId, value := 100, asset := nativeAssetId }] ∧
      executeRecoveryDecisionLive s2
        { submittedAtHeight := 120, signedOrder := signedOrderA }
        fixtureCtx6 120 = .error .versionFenced := by
  refine ⟨by decide, ?_⟩
  refine ⟨_, _, _, _, rfl, rfl, rfl, rfl, rfl⟩

/-! ### Bug 3 (counter-example, historical model): capacity check before deduplication -/

/-- **Counter-example (Bug 3, capacity check before deduplication; historical model):**
    When `s.reveals.length = ctx.maxRecoveryReveals` and `certA_subset1` is ALREADY in `s.reveals`:
    - `recordRecoveryRevealLive` rejects re-submitting the identical certificate with
      `.error .resourceLimitExceeded` (the capacity check runs before the lookup),
    - whereas `recordRecoveryRevealFixed` returns `.ok (s, existing)` idempotently! -/
theorem live_capacity_check_before_dedup_bug :
    let ctxCap1 : VerificationContext := { fixtureCtx6 with maxRecoveryReveals := 1 }
    ∃ s1 rev1,
      recordRecoveryRevealLive fixtureLedger certA_subset1 ctxCap1 111 = .ok (s1, rev1) ∧
      recordRecoveryRevealLive s1 certA_subset1 ctxCap1 112 = .error .resourceLimitExceeded ∧
      recordRecoveryRevealFixed s1 certA_subset1 ctxCap1 112 = .ok (s1, rev1) := by
  refine ⟨_, _, rfl, rfl, rfl⟩

end FastPayV3
