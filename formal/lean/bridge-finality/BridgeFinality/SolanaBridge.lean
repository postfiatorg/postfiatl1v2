/-
  Part C: a hand-written Lean 4 model of the Solana deposit bridge (one route).

  This is NOT a verification of the Rust code. It was written by hand from these sources
  at commit cade001b and is not mechanically linked to them:
  - crates/types/src/solana_bridge.rs (`SolanaLightClient::validate`,
    `SolanaRoutePins::slot_epoch`, `SolanaRouteState::client_at`,
    `apply_verified_handoff`, `successor_from`)
  - crates/execution/src/solana_bridge.rs (`apply_proof`, `credit_verified`)

  Left out of the model:
  - in `apply_proof`: route activation and expiry heights, route supersession, the
    profile-hash check, the proof-kind / verifying-key selection, proof size bounds and the
    SP1 Groth16 verification itself (`handoffProofOk` / `depositProofOk` are arbitrary
    predicates; only `handoffProofOk` is constrained, by the `HandoffProofSound` ASSUMPTION);
  - the real epoch schedule: `slot_epoch` uses `EpochSchedule::custom` with warmup and a
    minimum / power-of-two `slots_per_epoch`; the model uses `slot / slotsPerEpoch`;
  - the journal byte formats (`PFSOLHP1` / `PFSOLHP2` handoff journals, deposit journal
    decoding, the warmup byte) and the PFSOLHP1-only-before-release-key rule;
  - the recomputed `solana_deposit_route_binding` (only the pinned value is compared);
  - the supply source: Rust computes supply with `bridge_supply_after_claim` and the cap
    from `nav.circulating_supply`; the model uses its own `issuedSupply` / `navCap`;
  - asset gate, trustline, hold settlement, and secondary routes;
  - the scratch-ledger rollback: the model is a pure function, so batch atomicity is
    automatic here and says nothing about the Rust rollback.
  The live-path history insert uses a `historyEnabled` flag where Rust tests
  `!epoch_history.is_empty()`.
  See formal/lean/bridge-finality/README.md for the full limits.
-/

namespace BridgeFinality.SolanaBridge

abbrev Hash32 := Nat
abbrev AccountId := Nat
abbrev DepositId := Nat

/-! ## Section 1: Data Structures (`crates/types/src/solana_bridge.rs`) -/

structure SolanaRankedHandoff where
  predecessorSetHash : Hash32
  predecessorKeyTableHash : Hash32
  listedStake : Nat
  deriving Repr, DecidableEq

structure SolanaLightClient where
  epoch : Nat
  validatorSetHash : Hash32
  totalStake : Nat
  knownKeyTableHash : Hash32
  handoff : Option SolanaRankedHandoff
  deriving Repr, DecidableEq

/-- `SolanaLightClient::validate`. -/
def SolanaLightClient.isValid (c : SolanaLightClient) : Bool :=
  c.validatorSetHash != 0 &&
  c.knownKeyTableHash != 0 &&
  c.totalStake > 0 &&
  match c.handoff with
  | none => true
  | some h =>
    h.predecessorSetHash != 0 &&
    h.predecessorKeyTableHash != 0 &&
    h.listedStake > 0 &&
    h.listedStake <= c.totalStake &&
    h.predecessorKeyTableHash == c.knownKeyTableHash

structure SolanaRoutePins where
  genesisHash : Hash32
  routeBinding : Hash32
  shredVersion : Nat
  slotsPerEpoch : Nat
  recorderProgram : Hash32
  vaultAddress : Hash32
  anchorSlot : Nat
  anchor : SolanaLightClient
  deriving Repr, DecidableEq

/-- Simplified stand-in for `SolanaRoutePins::slot_epoch` (no warmup, no minimum). -/
def SolanaRoutePins.slotEpoch (pins : SolanaRoutePins) (slot : Nat) : Option Nat :=
  if pins.slotsPerEpoch == 0 then none else some (slot / pins.slotsPerEpoch)

structure SolanaRouteState where
  pins : SolanaRoutePins
  client : SolanaLightClient
  epochHistory : Nat → Option SolanaLightClient
  historyEnabled : Bool

/-- `SolanaRouteState::client_at`. -/
def SolanaRouteState.clientAt (r : SolanaRouteState) (epoch : Nat) : Option SolanaLightClient :=
  if r.client.epoch == epoch then some r.client else r.epochHistory epoch

structure SolanaHandoffJournal where
  recorderProgram : Hash32
  slot : Nat
  shredVersion : Nat
  slotsPerEpoch : Nat
  epoch : Nat
  predecessorSetHash : Hash32
  nextSetHash : Hash32
  totalStake : Nat
  listedStake : Option Nat
  keyTableHash : Hash32
  deriving Repr, DecidableEq

structure SolanaDepositEvidence where
  programId : Hash32
  slot : Nat
  recipient : AccountId
  amountAtoms : Nat
  depositId : DepositId
  deriving Repr, DecidableEq

structure SolanaDepositPublicValues where
  certificateSlot : Nat
  validatorSetHash : Hash32
  totalStake : Nat
  shredVersion : Nat
  routeBinding : Hash32
  receipts : List SolanaDepositEvidence
  deriving Repr, DecidableEq

/-- Ghost audit record of each credited deposit. -/
structure CreditedRecord where
  depositId : DepositId
  slot : Nat
  certificateEpoch : Nat
  validatorSetHash : Hash32
  totalStake : Nat
  programId : Hash32
  amountAtoms : Nat
  deriving Repr, DecidableEq

structure SolanaLedgerState where
  route : SolanaRouteState
  creditedDepositIds : List DepositId
  creditedRecords : List CreditedRecord
  issuedSupply : Nat
  navCap : Nat
  maxSupply : Option Nat
  issuer : AccountId

inductive SolanaErr where
  | invalidProof
  | invalidHandoff
  | missingHistoricalPredecessor
  | historicalSuccessorMismatch
  | emptyBatch
  | invalidCertificateEpoch
  | unauthenticatedCertificateEpoch
  | validatorSetMismatch
  | routeMismatch
  | sourceMismatch
  | duplicateDeposit
  | issuedSupplyCapExceeded
  | proofBoundedNavCapExceeded
  | unsupportedIssuerMint
  deriving Repr, DecidableEq

def SolanaLedgerState.init
    (pins : SolanaRoutePins) (initialSupply initialCap : Nat)
    (maxSupply : Option Nat) (issuer : AccountId) : SolanaLedgerState where
  route := {
    pins := pins
    client := pins.anchor
    epochHistory := fun _ => none
    historyEnabled := false
  }
  creditedDepositIds := []
  creditedRecords := []
  issuedSupply := initialSupply
  navCap := initialCap
  maxSupply := maxSupply
  issuer := issuer

/-! ## Section 2: Handoff & Deposit Transitions -/

def predecessorMatches (client : SolanaLightClient) (j : SolanaHandoffJournal) : Bool :=
  if j.epoch == client.epoch then
    match client.handoff, j.listedStake with
    | some prior, some stake =>
      decide (stake > prior.listedStake) &&
      client.totalStake == j.totalStake &&
      j.predecessorSetHash == prior.predecessorSetHash &&
      j.keyTableHash == prior.predecessorKeyTableHash
    | _, _ => false
  else
    j.epoch == client.epoch + 1 &&
    j.predecessorSetHash == client.validatorSetHash &&
    j.keyTableHash == client.knownKeyTableHash

/-- `SolanaRouteState::successor_from`, on decoded journal fields (no byte format). -/
def successorFrom
    (pins : SolanaRoutePins) (client : SolanaLightClient) (j : SolanaHandoffJournal) :
    Except SolanaErr SolanaLightClient :=
  if j.recorderProgram != pins.recorderProgram ||
     j.shredVersion != pins.shredVersion ||
     j.slotsPerEpoch != pins.slotsPerEpoch ||
     decide (j.slot < pins.anchorSlot) ||
     pins.slotEpoch j.slot != some j.epoch then
    .error .invalidHandoff
  else if !predecessorMatches client j then
    .error .invalidHandoff
  else
    let next : SolanaLightClient := {
      epoch := j.epoch
      validatorSetHash := j.nextSetHash
      totalStake := j.totalStake
      knownKeyTableHash := j.keyTableHash
      handoff := j.listedStake.map fun ls => {
        predecessorSetHash := j.predecessorSetHash
        predecessorKeyTableHash := j.keyTableHash
        listedStake := ls
      }
    }
    if !next.isValid then .error .invalidHandoff
    else .ok next

def hasSuccessorMismatch (r : SolanaRouteState) (epoch : Nat) (next : SolanaLightClient) : Bool :=
  match r.clientAt (epoch + 1) with
  | some succ =>
    match succ.handoff with
    | some h =>
      h.predecessorSetHash != next.validatorSetHash ||
      h.predecessorKeyTableHash != next.knownKeyTableHash
    | none => false
  | none => false

/--
  `SolanaRouteState::apply_verified_handoff`.
  Called only after SP1 handoff proof verifies.
-/
def applyVerifiedHandoff
    (handoffProofOk : SolanaHandoffJournal → Bool)
    (r : SolanaRouteState) (j : SolanaHandoffJournal) :
    Except SolanaErr SolanaRouteState :=
  if !handoffProofOk j then .error .invalidProof
  else if j.epoch < r.client.epoch then
    let priorOpt :=
      match r.epochHistory j.epoch with
      | some c => some c
      | none => if j.epoch == 0 then none else r.epochHistory (j.epoch - 1)
    match priorOpt with
    | none => .error .missingHistoricalPredecessor
    | some prior =>
      match successorFrom r.pins prior j with
      | .error e => .error e
      | .ok next =>
        if hasSuccessorMismatch r j.epoch next then .error .historicalSuccessorMismatch
        else
          .ok { r with
            epochHistory := fun e => if e == j.epoch then some next else r.epochHistory e
            historyEnabled := true }
  else
    match successorFrom r.pins r.client j with
    | .error e => .error e
    | .ok next =>
      let hist' :=
        if r.historyEnabled = true ∧ next.epoch > r.client.epoch then
          fun e => if e == r.client.epoch then some r.client else r.epochHistory e
        else
          r.epochHistory
      .ok { r with client := next, epochHistory := hist' }

/-- Helper: decidable duplicate-free check on a list of deposit IDs. -/
def noDupIds : List DepositId → Bool
  | [] => true
  | x :: xs => !(xs.contains x) && noDupIds xs

/-- Helper: total proven deposit amount of a batch. -/
def batchAmount : List SolanaDepositEvidence → Nat
  | [] => 0
  | ev :: rest => ev.amountAtoms + batchAmount rest

/-- Helper: check all receipts in batch against pins, certificateEpoch, and prior credits. -/
def validateReceipts
    (pins : SolanaRoutePins) (certEpoch : Nat) (existingIds : List DepositId)
    (receipts : List SolanaDepositEvidence) : Except SolanaErr Unit :=
  if receipts.isEmpty then .error .emptyBatch
  else if !(receipts.all fun ev =>
    decide (ev.amountAtoms > 0) &&
    ev.programId == pins.vaultAddress &&
    decide (ev.slot >= pins.anchorSlot) &&
    match pins.slotEpoch ev.slot with
    | none => false
    | some se => decide (se >= certEpoch - 1)) then
    .error .sourceMismatch
  else if !noDupIds (receipts.map (·.depositId)) then
    .error .duplicateDeposit
  else if receipts.any (fun ev => existingIds.contains ev.depositId) then
    .error .duplicateDeposit
  else
    .ok ()

def isMaxSupplyExceeded (maxSupply : Option Nat) (supply : Nat) : Bool :=
  match maxSupply with
  | some m => decide (supply > m)
  | none => false

/-- Cap and issuer checks of one receipt in `credit_verified` (supply/cap are model fields). -/
def creditSingleReceipt
    (s : SolanaLedgerState) (certEpoch : Nat) (valSetHash : Hash32) (totStake : Nat)
    (ev : SolanaDepositEvidence) : Except SolanaErr SolanaLedgerState :=
  let supply := s.issuedSupply + ev.amountAtoms
  if isMaxSupplyExceeded s.maxSupply supply then .error .issuedSupplyCapExceeded
  else
    let cap := s.navCap
    if supply > cap ∧ supply - cap > ev.amountAtoms then
      .error .proofBoundedNavCapExceeded
    else if ev.recipient == s.issuer then
      .error .unsupportedIssuerMint
    else
      let cap' := if supply > cap then supply else cap
      let record : CreditedRecord := {
        depositId := ev.depositId
        slot := ev.slot
        certificateEpoch := certEpoch
        validatorSetHash := valSetHash
        totalStake := totStake
        programId := ev.programId
        amountAtoms := ev.amountAtoms
      }
      .ok { s with
        issuedSupply := supply
        navCap := cap'
        creditedDepositIds := ev.depositId :: s.creditedDepositIds
        creditedRecords := record :: s.creditedRecords }

/-- The per-receipt loop of `credit_verified`. -/
def creditBatchLoop
    (s : SolanaLedgerState) (certEpoch : Nat) (valSetHash : Hash32) (totStake : Nat) :
    List SolanaDepositEvidence → Except SolanaErr SolanaLedgerState
  | [] => .ok s
  | ev :: rest =>
    match creditSingleReceipt s certEpoch valSetHash totStake ev with
    | .error e => .error e
    | .ok s1 => creditBatchLoop s1 certEpoch valSetHash totStake rest

/--
  `credit_verified` (partial). The Rust runs on a scratch ledger and rolls back on error;
  here the function is pure, so an error trivially commits nothing. `depositProofOk` is
  never constrained by any hypothesis: the cap theorems bound growth by the amounts the
  batch CLAIMS, not by proven deposits.
-/
def creditVerified
    (depositProofOk : SolanaDepositPublicValues → Bool)
    (s : SolanaLedgerState) (pv : SolanaDepositPublicValues) :
    Except SolanaErr SolanaLedgerState :=
  if !depositProofOk pv then .error .invalidProof
  else
    let pins := s.route.pins
    match pins.slotEpoch pv.certificateSlot with
    | none => .error .invalidCertificateEpoch
    | some certEpoch =>
      match s.route.clientAt certEpoch with
      | none => .error .unauthenticatedCertificateEpoch
      | some signingClient =>
        if pv.validatorSetHash != signingClient.validatorSetHash ||
           pv.totalStake != signingClient.totalStake then
          .error .validatorSetMismatch
        else if pv.routeBinding != pins.routeBinding ||
                pv.shredVersion != pins.shredVersion then
          .error .routeMismatch
        else
          match validateReceipts pins certEpoch s.creditedDepositIds pv.receipts with
          | .error e => .error e
          | .ok () =>
            creditBatchLoop s certEpoch pv.validatorSetHash pv.totalStake pv.receipts


/-! ## Section 3: Trace Semantics & Abstract Handoff Soundness -/

/-- Abstract cryptographic soundness hypothesis for the SP1 handoff guest program. -/
structure HandoffProofSound
    (handoffProofOk : SolanaHandoffJournal → Bool)
    (ValidHandoff : SolanaLightClient → SolanaLightClient → Prop) : Prop where
  sound : ∀ pins prior j next,
    handoffProofOk j = true →
    successorFrom pins prior j = .ok next →
    ValidHandoff prior next

/-- Inductive chain of epoch-authenticated Solana light clients rooted at `anchor`. -/
inductive AuthenticatedClient
    (anchor : SolanaLightClient)
    (ValidHandoff : SolanaLightClient → SolanaLightClient → Prop) :
    SolanaLightClient → Prop where
  | anchor : AuthenticatedClient anchor ValidHandoff anchor
  | handoff : ∀ {prior next},
      AuthenticatedClient anchor ValidHandoff prior →
      ValidHandoff prior next →
      AuthenticatedClient anchor ValidHandoff next

/-- Single step of the Solana bridge state machine. -/
inductive SolanaStep
    (handoffProofOk : SolanaHandoffJournal → Bool)
    (depositProofOk : SolanaDepositPublicValues → Bool) :
    SolanaLedgerState → SolanaLedgerState → Prop where
  | handoff {s : SolanaLedgerState} {r' : SolanaRouteState} (j : SolanaHandoffJournal) :
      applyVerifiedHandoff handoffProofOk s.route j = .ok r' →
      SolanaStep handoffProofOk depositProofOk s { s with route := r' }
  | credit {s s' : SolanaLedgerState} (pv : SolanaDepositPublicValues) :
      creditVerified depositProofOk s pv = .ok s' →
      SolanaStep handoffProofOk depositProofOk s s'

inductive SolanaTrace
    (handoffProofOk : SolanaHandoffJournal → Bool)
    (depositProofOk : SolanaDepositPublicValues → Bool) :
    SolanaLedgerState → SolanaLedgerState → Prop where
  | refl (s : SolanaLedgerState) : SolanaTrace handoffProofOk depositProofOk s s
  | tail {s1 s2 s3} :
      SolanaTrace handoffProofOk depositProofOk s1 s2 →
      SolanaStep handoffProofOk depositProofOk s2 s3 →
      SolanaTrace handoffProofOk depositProofOk s1 s3

def SolanaReachable
    (handoffProofOk : SolanaHandoffJournal → Bool)
    (depositProofOk : SolanaDepositPublicValues → Bool)
    (s0 s : SolanaLedgerState) : Prop :=
  SolanaTrace handoffProofOk depositProofOk s0 s


/-! ## Section 4: Proof-Bounded Supply Cap & Atomicity Theorems -/

/--
  **Theorem (Single-Receipt Proof-Bounded Cap):**
  When `creditSingleReceipt` succeeds for deposit `ev`:
  1. `s.issuedSupply ≤ s.navCap` (pre-existing supply did NOT exceed cap);
  2. `s'.issuedSupply = s.issuedSupply + ev.amountAtoms`;
  3. `s'.navCap = max s.navCap (s.issuedSupply + ev.amountAtoms)`;
  4. `s'.navCap ≤ s.navCap + ev.amountAtoms` (cap grows by at most the claimed `ev.amountAtoms`);
  5. `s'.issuedSupply ≤ s'.navCap`.
-/
theorem solana_single_receipt_cap_bound
    {s s' : SolanaLedgerState} {certEpoch valSetHash totStake : Nat}
    {ev : SolanaDepositEvidence}
    (hok : creditSingleReceipt s certEpoch valSetHash totStake ev = .ok s') :
    s.issuedSupply ≤ s.navCap ∧
    s'.issuedSupply = s.issuedSupply + ev.amountAtoms ∧
    s'.navCap = max s.navCap (s.issuedSupply + ev.amountAtoms) ∧
    s'.navCap ≤ s.navCap + ev.amountAtoms ∧
    s'.issuedSupply ≤ s'.navCap ∧
    s'.creditedDepositIds = ev.depositId :: s.creditedDepositIds ∧
    s'.route = s.route := by
  unfold creditSingleReceipt at hok
  dsimp at hok
  split at hok; · simp at hok
  split at hok; · simp at hok
  rename_i _ hCapGuard
  split at hok; · simp at hok
  cases hok
  have hPreLe : s.issuedSupply ≤ s.navCap := by
    by_cases hGt : s.issuedSupply + ev.amountAtoms > s.navCap
    · have hNotGt : ¬ (s.issuedSupply + ev.amountAtoms - s.navCap > ev.amountAtoms) := by
        intro hBad
        apply hCapGuard
        simp [hGt, hBad]
      omega
    · omega
  refine ⟨hPreLe, rfl, ?_, ?_, ?_, rfl, rfl⟩
  · by_cases hGt : s.issuedSupply + ev.amountAtoms > s.navCap
    · simp [hGt]; omega
    · simp [hGt]; omega
  · by_cases hGt : s.issuedSupply + ev.amountAtoms > s.navCap
    · simp [hGt]; omega
    · simp [hGt]
  · by_cases hGt : s.issuedSupply + ev.amountAtoms > s.navCap
    · simp [hGt]
    · simp [hGt]; omega

/-- Helper lemma connecting `noDupIds` to `List.Pairwise (· ≠ ·)`. -/
theorem noDupIds_imp_pairwise : ∀ {xs : List DepositId},
    noDupIds xs = true → xs.Pairwise (· ≠ ·)
  | [], _ => List.Pairwise.nil
  | x :: xs, h => by
    unfold noDupIds at h
    simp only [Bool.and_eq_true, Bool.not_eq_true'] at h
    rcases h with ⟨hNotMem, hTail⟩
    refine List.Pairwise.cons ?_ (noDupIds_imp_pairwise hTail)
    intro y hy hEq
    subst hEq
    have hCont : xs.contains x = true := List.elem_eq_true_of_mem hy
    rw [hCont] at hNotMem
    exact Bool.noConfusion hNotMem

theorem pairwise_imp_noDupIds : ∀ {xs : List DepositId},
    xs.Pairwise (· ≠ ·) → noDupIds xs = true
  | [], _ => rfl
  | x :: xs, List.Pairwise.cons hHead hTail => by
    unfold noDupIds
    simp only [Bool.and_eq_true, Bool.not_eq_true']
    refine ⟨?_, pairwise_imp_noDupIds hTail⟩
    cases hc : xs.contains x with
    | false => rfl
    | true =>
      have hMem : x ∈ xs := List.mem_of_elem_eq_true hc
      exact False.elim (hHead x hMem rfl)

/-- Inductive properties of `creditBatchLoop` for cap growth, supply, route, IDs, and records. -/
theorem creditBatchLoop_properties
    {s s' : SolanaLedgerState} {certEpoch valSetHash totStake : Nat}
    {rs : List SolanaDepositEvidence}
    (hok : creditBatchLoop s certEpoch valSetHash totStake rs = .ok s') :
    s'.issuedSupply = s.issuedSupply + batchAmount rs ∧
    s'.navCap ≤ max s.navCap (s.issuedSupply + batchAmount rs) ∧
    (rs ≠ [] → s'.navCap = max s.navCap (s.issuedSupply + batchAmount rs)) ∧
    s'.navCap ≤ s.navCap + batchAmount rs ∧
    (rs ≠ [] → s'.issuedSupply ≤ s'.navCap) ∧
    s'.route = s.route ∧
    (∀ id, id ∈ s'.creditedDepositIds ↔ id ∈ rs.map (·.depositId) ∨ id ∈ s.creditedDepositIds) ∧
    (s.creditedDepositIds.Pairwise (· ≠ ·) →
      (rs.map (·.depositId)).Pairwise (· ≠ ·) →
      (∀ ev ∈ rs, ev.depositId ∉ s.creditedDepositIds) →
      s'.creditedDepositIds.Pairwise (· ≠ ·)) ∧
    (∀ rec ∈ s'.creditedRecords,
      rec ∈ s.creditedRecords ∨
      ∃ ev ∈ rs,
        rec.depositId = ev.depositId ∧
        rec.slot = ev.slot ∧
        rec.certificateEpoch = certEpoch ∧
        rec.validatorSetHash = valSetHash ∧
        rec.totalStake = totStake ∧
        rec.programId = ev.programId ∧
        rec.amountAtoms = ev.amountAtoms) := by
  induction rs generalizing s with
  | nil =>
    unfold creditBatchLoop at hok
    cases hok
    refine ⟨by simp [batchAmount], ?_, by intro h; exact False.elim (h rfl),
            by simp [batchAmount], by intro h; exact False.elim (h rfl),
            rfl, by simp, fun h _ _ => h, fun rec h => Or.inl h⟩
    simp [batchAmount]
    exact Nat.le_max_left _ _
  | cons ev rest ih =>
    unfold creditBatchLoop at hok
    cases h1 : creditSingleReceipt s certEpoch valSetHash totStake ev with
    | error e => simp [h1] at hok
    | ok s1 =>
      rw [h1] at hok
      have ⟨hPre1, hSup1, hCap1, hCapLe1, hInv1, hIds1, hRoute1⟩ :=
        solana_single_receipt_cap_bound h1
      have hRec1 : s1.creditedRecords =
          { depositId := ev.depositId, slot := ev.slot, certificateEpoch := certEpoch,
            validatorSetHash := valSetHash, totalStake := totStake,
            programId := ev.programId, amountAtoms := ev.amountAtoms } :: s.creditedRecords := by
        unfold creditSingleReceipt at h1
        dsimp at h1
        split at h1; · simp at h1
        split at h1; · simp at h1
        split at h1; · simp at h1
        cases h1; rfl
      have ⟨hSupR, hCapLeMaxR, hCapEqR, hCapAddR, hInvR, hRouteR, hIdsR, hNodupR, hRecsR⟩ :=
        ih hok
      have hSupTotal : s'.issuedSupply = s.issuedSupply + batchAmount (ev :: rest) := by
        simp [batchAmount, hSupR, hSup1]; omega
      have hCapEqTotal : s'.navCap = max s.navCap (s.issuedSupply + batchAmount (ev :: rest)) := by
        cases rest with
        | nil =>
          unfold creditBatchLoop at hok; cases hok
          simp [batchAmount, hCap1]
        | cons ev2 rest2 =>
          have hNe : ev2 :: rest2 ≠ [] := List.cons_ne_nil _ _
          have hEq := hCapEqR hNe
          rw [hEq, hCap1, hSup1]
          simp [batchAmount]
          omega
      refine ⟨hSupTotal, by rw [hCapEqTotal]; exact Nat.le_refl _, fun _ => hCapEqTotal,
              ?_, ?_, by rw [hRouteR, hRoute1], ?_, ?_, ?_⟩
      · rw [hCapEqTotal]; omega
      · intro _
        rw [hSupTotal, hCapEqTotal]
        exact Nat.le_max_right _ _
      · intro id
        rw [hIdsR, hIds1]
        simp only [List.map_cons, List.mem_cons]
        constructor
        · rintro (hR | (hEq | hS))
          · exact Or.inl (Or.inr hR)
          · exact Or.inl (Or.inl hEq)
          · exact Or.inr hS
        · rintro ((hEq | hR) | hS)
          · exact Or.inr (Or.inl hEq)
          · exact Or.inl hR
          · exact Or.inr (Or.inr hS)
      · intro hNodupS hNodupCons hDisj
        cases hNodupCons with
        | cons hEvNotInRest hNodupRest =>
          have hEvNotInS : ev.depositId ∉ s.creditedDepositIds :=
            hDisj ev List.mem_cons_self
          have hNodupS1 : s1.creditedDepositIds.Pairwise (· ≠ ·) := by
            rw [hIds1]
            exact List.Pairwise.cons (fun y hy hEq => hEvNotInS (hEq ▸ hy)) hNodupS
          have hDisj1 : ∀ ev' ∈ rest, ev'.depositId ∉ s1.creditedDepositIds := by
            intro ev' hMem' hIn1
            rw [hIds1] at hIn1
            rcases List.mem_cons.mp hIn1 with hEq | hInS
            · exact hEvNotInRest ev'.depositId (List.mem_map_of_mem hMem') hEq.symm
            · exact hDisj ev' (List.mem_cons_of_mem _ hMem') hInS
          exact hNodupR hNodupS1 hNodupRest hDisj1
      · intro rec hMem
        rcases hRecsR rec hMem with hIn1 | ⟨ev', hMem', hFields⟩
        · rw [hRec1] at hIn1
          rcases List.mem_cons.mp hIn1 with rfl | hInS
          · right
            exact ⟨ev, List.mem_cons_self, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩
          · exact Or.inl hInS
        · exact Or.inr ⟨ev', List.mem_cons_of_mem _ hMem', hFields⟩

/--
  **Theorem (cap growth bounded by the batch amount, `creditVerified`):**
  For any successful `creditVerified` batch `pv` with claimed total `S = batchAmount pv.receipts`
  (claimed, not proven: `depositProofOk` is unconstrained in this model):
  1. `s'.issuedSupply = s.issuedSupply + S`;
  2. `s'.navCap = max s.navCap (s.issuedSupply + S)` (hence `≤ max s.navCap (s.issuedSupply + S)`);
  3. `s'.navCap ≤ s.navCap + S` (cap grows by at most the batch amount);
  4. `s'.issuedSupply ≤ s'.navCap`.
-/
theorem solana_batch_cap_bound
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {s s' : SolanaLedgerState} {pv : SolanaDepositPublicValues}
    (hok : creditVerified depositProofOk s pv = .ok s') :
    s'.issuedSupply = s.issuedSupply + batchAmount pv.receipts ∧
    s'.navCap = max s.navCap (s.issuedSupply + batchAmount pv.receipts) ∧
    s'.navCap ≤ s.navCap + batchAmount pv.receipts ∧
    s'.issuedSupply ≤ s'.navCap := by
  unfold creditVerified at hok
  split at hok; · simp at hok
  dsimp at hok
  cases hEp : s.route.pins.slotEpoch pv.certificateSlot with
  | none => simp [hEp] at hok
  | some certEpoch =>
    rw [hEp] at hok; dsimp at hok
    cases hCl : s.route.clientAt certEpoch with
    | none => simp [hCl] at hok
    | some signingClient =>
      rw [hCl] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hVal : validateReceipts s.route.pins certEpoch s.creditedDepositIds pv.receipts with
      | error e => simp [hVal] at hok
      | ok u =>
        rw [hVal] at hok; dsimp at hok
        have hNonEmpty : pv.receipts ≠ [] := by
          unfold validateReceipts at hVal
          intro hNil; rw [hNil] at hVal; simp at hVal
        have ⟨hSup, _, hCapEq, hCapAdd, hInv, _, _, _, _⟩ := creditBatchLoop_properties hok
        exact ⟨hSup, hCapEq hNonEmpty, hCapAdd, hInv hNonEmpty⟩

/--
  **Theorem (rejection when supply already exceeds the cap):**
  If `s.issuedSupply > s.navCap`, `creditVerified` returns an error for every batch.
  "Atomic" here is only because the model is a pure function: an error has no state.
  The Rust scratch-ledger rollback in `credit_verified` is not modelled.
-/
theorem solana_batch_fails_atomically_when_supply_exceeds_cap
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {s : SolanaLedgerState} {pv : SolanaDepositPublicValues}
    (hOver : s.issuedSupply > s.navCap) :
    ∀ s', creditVerified depositProofOk s pv ≠ .ok s' := by
  intro s' hok
  unfold creditVerified at hok
  split at hok; · simp at hok
  dsimp at hok
  cases hEp : s.route.pins.slotEpoch pv.certificateSlot with
  | none => simp [hEp] at hok
  | some certEpoch =>
    rw [hEp] at hok; dsimp at hok
    cases hCl : s.route.clientAt certEpoch with
    | none => simp [hCl] at hok
    | some signingClient =>
      rw [hCl] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hVal : validateReceipts s.route.pins certEpoch s.creditedDepositIds pv.receipts with
      | error e => simp [hVal] at hok
      | ok u =>
        rw [hVal] at hok; dsimp at hok
        cases hRs : pv.receipts with
        | nil =>
          unfold validateReceipts at hVal
          rw [hRs] at hVal; simp at hVal
        | cons ev rest =>
          rw [hRs] at hok
          unfold creditBatchLoop at hok
          cases h1 : creditSingleReceipt s certEpoch pv.validatorSetHash pv.totalStake ev with
          | error e => simp [h1] at hok
          | ok s1 =>
            have hPre := (solana_single_receipt_cap_bound h1).1
            omega


/-! ## Section 5: No Duplicate Deposit Credit & Epoch-Authenticated Validator Set Binding -/

theorem successorFrom_epoch_eq
    {pins : SolanaRoutePins} {prior next : SolanaLightClient} {j : SolanaHandoffJournal}
    (hok : successorFrom pins prior j = .ok next) :
    next.epoch = j.epoch := by
  unfold successorFrom at hok
  split at hok; · simp at hok
  split at hok; · simp at hok
  dsimp only at hok
  split at hok; · simp at hok
  cases hok; rfl

/-- Master inductive invariant for Solana bridge states. -/
structure SolanaInvariant
    (pins : SolanaRoutePins)
    (ValidHandoff : SolanaLightClient → SolanaLightClient → Prop)
    (s : SolanaLedgerState) : Prop where
  pins_immutable : s.route.pins = pins
  live_client_auth : AuthenticatedClient pins.anchor ValidHandoff s.route.client
  history_auth : ∀ e c, s.route.epochHistory e = some c →
    c.epoch = e ∧ AuthenticatedClient pins.anchor ValidHandoff c
  credited_ids_nodup : s.creditedDepositIds.Pairwise (· ≠ ·)
  credited_records_auth : ∀ rec ∈ s.creditedRecords,
    ∃ c, AuthenticatedClient pins.anchor ValidHandoff c ∧
      c.epoch = rec.certificateEpoch ∧
      rec.validatorSetHash = c.validatorSetHash ∧
      rec.totalStake = c.totalStake ∧
      rec.programId = pins.vaultAddress ∧
      rec.slot ≥ pins.anchorSlot ∧
      ∃ se, pins.slotEpoch rec.slot = some se ∧ se ≥ rec.certificateEpoch - 1

theorem solana_invariant_init
    (pins : SolanaRoutePins) (initialSupply initialCap : Nat)
    (maxSupply : Option Nat) (issuer : AccountId)
    (ValidHandoff : SolanaLightClient → SolanaLightClient → Prop) :
    SolanaInvariant pins ValidHandoff
      (SolanaLedgerState.init pins initialSupply initialCap maxSupply issuer) where
  pins_immutable := rfl
  live_client_auth := AuthenticatedClient.anchor
  history_auth := by intro e c h; simp [SolanaLedgerState.init] at h
  credited_ids_nodup := List.Pairwise.nil
  credited_records_auth := by intro rec h; simp [SolanaLedgerState.init] at h

theorem solana_invariant_step
    {pins : SolanaRoutePins}
    {handoffProofOk : SolanaHandoffJournal → Bool}
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {ValidHandoff : SolanaLightClient → SolanaLightClient → Prop}
    (hSound : HandoffProofSound handoffProofOk ValidHandoff)
    {s s' : SolanaLedgerState}
    (hInv : SolanaInvariant pins ValidHandoff s)
    (hStep : SolanaStep handoffProofOk depositProofOk s s') :
    SolanaInvariant pins ValidHandoff s' := by
  cases hStep with
  | handoff j hok =>
    unfold applyVerifiedHandoff at hok
    split at hok; · simp at hok
    rename_i hPrfNotFalse
    have hPrf : handoffProofOk j = true := by
      cases hp : handoffProofOk j <;> simp_all
    split at hok
    · -- Historical epoch backfill (`j.epoch < r.client.epoch`)
      dsimp at hok
      cases hPriorOpt :
        (match s.route.epochHistory j.epoch with
         | some c => some c
         | none => if j.epoch == 0 then none else s.route.epochHistory (j.epoch - 1)) with
      | none => rw [hPriorOpt] at hok; simp at hok
      | some prior =>
        rw [hPriorOpt] at hok; dsimp at hok
        have hPriorAuth : AuthenticatedClient pins.anchor ValidHandoff prior := by
          cases hH : s.route.epochHistory j.epoch with
          | some c =>
            rw [hH] at hPriorOpt; cases hPriorOpt
            exact (hInv.history_auth j.epoch prior hH).2
          | none =>
            rw [hH] at hPriorOpt; dsimp only at hPriorOpt
            split at hPriorOpt
            · simp at hPriorOpt
            · exact (hInv.history_auth (j.epoch - 1) prior hPriorOpt).2
        cases hSucc : successorFrom s.route.pins prior j with
        | error e => simp [hSucc] at hok
        | ok next =>
          rw [hSucc] at hok; dsimp at hok
          split at hok; · simp at hok
          cases hok
          have hNextAuth : AuthenticatedClient pins.anchor ValidHandoff next :=
            AuthenticatedClient.handoff hPriorAuth (hSound.sound s.route.pins prior j next hPrf hSucc)
          have hNextEp : next.epoch = j.epoch := successorFrom_epoch_eq hSucc
          refine {
            pins_immutable := hInv.pins_immutable
            live_client_auth := hInv.live_client_auth
            history_auth := ?_
            credited_ids_nodup := hInv.credited_ids_nodup
            credited_records_auth := hInv.credited_records_auth
          }
          intro e c hc
          dsimp at hc
          by_cases hEq : e = j.epoch
          · subst hEq; simp at hc; subst hc; exact ⟨hNextEp, hNextAuth⟩
          · have hBeq : (e == j.epoch) = false := beq_false_of_ne hEq
            simp [hBeq] at hc
            exact hInv.history_auth e c hc
    · -- Live epoch advance or same-epoch stake-increasing replacement
      cases hSucc : successorFrom s.route.pins s.route.client j with
      | error e => simp [hSucc] at hok
      | ok next =>
        rw [hSucc] at hok; dsimp at hok
        cases hok
        have hNextAuth : AuthenticatedClient pins.anchor ValidHandoff next :=
          AuthenticatedClient.handoff hInv.live_client_auth
            (hSound.sound s.route.pins s.route.client j next hPrf hSucc)
        refine {
          pins_immutable := hInv.pins_immutable
          live_client_auth := hNextAuth
          history_auth := ?_
          credited_ids_nodup := hInv.credited_ids_nodup
          credited_records_auth := hInv.credited_records_auth
        }
        intro e c hc
        dsimp at hc
        split at hc
        · by_cases hEq : e = s.route.client.epoch
          · subst hEq; simp at hc; subst hc; exact ⟨rfl, hInv.live_client_auth⟩
          · have hBeq : (e == s.route.client.epoch) = false := beq_false_of_ne hEq
            simp [hBeq] at hc
            exact hInv.history_auth e c hc
        · exact hInv.history_auth e c hc
  | credit pv hok =>
    unfold creditVerified at hok
    split at hok; · simp at hok
    dsimp at hok
    cases hEp : s.route.pins.slotEpoch pv.certificateSlot with
    | none => simp [hEp] at hok
    | some certEpoch =>
      rw [hEp] at hok; dsimp at hok
      cases hCl : s.route.clientAt certEpoch with
      | none => simp [hCl] at hok
      | some signingClient =>
        rw [hCl] at hok; dsimp at hok
        split at hok; · simp at hok
        rename_i hValMatch
        split at hok; · simp at hok
        cases hVal : validateReceipts s.route.pins certEpoch s.creditedDepositIds pv.receipts with
        | error e => simp [hVal] at hok
        | ok u =>
          rw [hVal] at hok; dsimp at hok
          have hClientAuth :
              signingClient.epoch = certEpoch ∧
              AuthenticatedClient pins.anchor ValidHandoff signingClient := by
            unfold SolanaRouteState.clientAt at hCl
            split at hCl
            · rename_i hLiveEp
              cases hCl
              exact ⟨by simpa [beq_iff_eq] using hLiveEp, hInv.live_client_auth⟩
            · exact hInv.history_auth certEpoch signingClient hCl
          have hValHash : pv.validatorSetHash = signingClient.validatorSetHash := by
            by_cases h : pv.validatorSetHash = signingClient.validatorSetHash
            · exact h
            · exfalso; apply hValMatch; simp [bne, beq_false_of_ne h]
          have hValStake : pv.totalStake = signingClient.totalStake := by
            by_cases h : pv.totalStake = signingClient.totalStake
            · exact h
            · exfalso; apply hValMatch; simp [bne, beq_false_of_ne h]
          -- Extract validateReceipts guarantees
          unfold validateReceipts at hVal
          split at hVal; · simp at hVal
          split at hVal; · simp at hVal
          rename_i _ hAllOk
          split at hVal; · simp at hVal
          rename_i hNoDupOk
          split at hVal; · simp at hVal
          rename_i hNoExisting
          have hAllEv : ∀ ev ∈ pv.receipts,
              ev.programId = s.route.pins.vaultAddress ∧
              ev.slot ≥ s.route.pins.anchorSlot ∧
              ∃ se, s.route.pins.slotEpoch ev.slot = some se ∧ se ≥ certEpoch - 1 := by
            have hAllTrue : (pv.receipts.all fun ev =>
                decide (ev.amountAtoms > 0) &&
                ev.programId == s.route.pins.vaultAddress &&
                decide (ev.slot >= s.route.pins.anchorSlot) &&
                match s.route.pins.slotEpoch ev.slot with
                | none => false
                | some se => decide (se >= certEpoch - 1)) = true := by
              cases h : (pv.receipts.all fun ev =>
                decide (ev.amountAtoms > 0) &&
                ev.programId == s.route.pins.vaultAddress &&
                decide (ev.slot >= s.route.pins.anchorSlot) &&
                match s.route.pins.slotEpoch ev.slot with
                | none => false
                | some se => decide (se >= certEpoch - 1))
              · rw [h] at hAllOk; exact False.elim (hAllOk rfl)
              · rfl
            intro ev hMem
            have hEv := List.all_eq_true.mp hAllTrue ev hMem
            simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at hEv
            rcases hEv with ⟨⟨⟨_, hProg⟩, hSlot⟩, hSe⟩
            cases hOpt : s.route.pins.slotEpoch ev.slot with
            | none => rw [hOpt] at hSe; exact Bool.noConfusion hSe
            | some se =>
              rw [hOpt] at hSe
              exact ⟨hProg, hSlot, se, rfl, of_decide_eq_true hSe⟩
          have hNoDupList : (pv.receipts.map (·.depositId)).Pairwise (· ≠ ·) := by
            apply noDupIds_imp_pairwise
            cases h : noDupIds (pv.receipts.map (·.depositId)) <;> simp_all
          have hDisj : ∀ ev ∈ pv.receipts, ev.depositId ∉ s.creditedDepositIds := by
            intro ev hMem hIn
            apply hNoExisting
            apply List.any_eq_true.mpr
            exact ⟨ev, hMem, List.elem_eq_true_of_mem hIn⟩
          have ⟨_, _, _, _, _, hRouteEq, _, hNodupS', hRecsS'⟩ := creditBatchLoop_properties hok
          refine {
            pins_immutable := by rw [hRouteEq, hInv.pins_immutable]
            live_client_auth := by rw [hRouteEq]; exact hInv.live_client_auth
            history_auth := by rw [hRouteEq]; exact hInv.history_auth
            credited_ids_nodup := hNodupS' hInv.credited_ids_nodup hNoDupList hDisj
            credited_records_auth := ?_
          }
          intro rec hMemRec
          rcases hRecsS' rec hMemRec with hOld | ⟨ev, hEvMem, hId, hSl, hCE, hVH, hTS, hPI, _⟩
          · exact hInv.credited_records_auth rec hOld
          · have ⟨hProg, hSlotGe, se, hSeEq, hSeGe⟩ := hAllEv ev hEvMem
            rw [hInv.pins_immutable] at hProg hSlotGe hSeEq
            refine ⟨signingClient, hClientAuth.2, ?_, ?_, ?_, ?_, ?_, se, ?_, ?_⟩
            · rw [hCE]; exact hClientAuth.1
            · rw [hVH]; exact hValHash
            · rw [hTS]; exact hValStake
            · rw [hPI]; exact hProg
            · rw [hSl]; exact hSlotGe
            · rw [hSl]; exact hSeEq
            · rw [hCE]; exact hSeGe

theorem solana_invariant_reachable
    {pins : SolanaRoutePins} {initialSupply initialCap : Nat}
    {maxSupply : Option Nat} {issuer : AccountId}
    {handoffProofOk : SolanaHandoffJournal → Bool}
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {ValidHandoff : SolanaLightClient → SolanaLightClient → Prop}
    (hSound : HandoffProofSound handoffProofOk ValidHandoff)
    {s : SolanaLedgerState}
    (hReach : SolanaReachable handoffProofOk depositProofOk
      (SolanaLedgerState.init pins initialSupply initialCap maxSupply issuer) s) :
    SolanaInvariant pins ValidHandoff s := by
  induction hReach with
  | refl =>
    exact solana_invariant_init pins initialSupply initialCap maxSupply issuer ValidHandoff
  | tail _ hStep ih => exact solana_invariant_step hSound ih hStep

/--
  **Theorem (No Duplicate Deposit Credit — Across & Within All Batches):**
  In ANY reachable Solana bridge state, `s.creditedDepositIds` has no duplicates
  (`List.Pairwise (· ≠ ·)`), and any subsequent `creditVerified` containing an
  already-credited `deposit_id` is rejected.
-/
theorem solana_no_duplicate_deposit_credit
    {pins : SolanaRoutePins} {initialSupply initialCap : Nat}
    {maxSupply : Option Nat} {issuer : AccountId}
    {handoffProofOk : SolanaHandoffJournal → Bool}
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {ValidHandoff : SolanaLightClient → SolanaLightClient → Prop}
    (hSound : HandoffProofSound handoffProofOk ValidHandoff)
    {s : SolanaLedgerState}
    (hReach : SolanaReachable handoffProofOk depositProofOk
      (SolanaLedgerState.init pins initialSupply initialCap maxSupply issuer) s) :
    s.creditedDepositIds.Pairwise (· ≠ ·) ∧
    (∀ pv ev, ev ∈ pv.receipts → ev.depositId ∈ s.creditedDepositIds →
      ∀ s', creditVerified depositProofOk s pv ≠ .ok s') := by
  refine ⟨(solana_invariant_reachable hSound hReach).credited_ids_nodup, ?_⟩
  intro pv ev hMem hIn s' hok
  unfold creditVerified at hok
  split at hok; · simp at hok
  dsimp at hok
  cases hEp : s.route.pins.slotEpoch pv.certificateSlot with
  | none => simp [hEp] at hok
  | some certEpoch =>
    rw [hEp] at hok; dsimp at hok
    cases hCl : s.route.clientAt certEpoch with
    | none => simp [hCl] at hok
    | some signingClient =>
      rw [hCl] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hVal : validateReceipts s.route.pins certEpoch s.creditedDepositIds pv.receipts with
      | error e => simp [hVal] at hok
      | ok u =>
        unfold validateReceipts at hVal
        split at hVal; · simp at hVal
        split at hVal; · simp at hVal
        split at hVal; · simp at hVal
        have hAny : pv.receipts.any (fun e => s.creditedDepositIds.contains e.depositId) = true :=
          List.any_eq_true.mpr ⟨ev, hMem, List.elem_eq_true_of_mem hIn⟩
        rw [hAny] at hVal
        simp at hVal

/--
  **Theorem (Epoch-Authenticated Validator Set Binding):**
  In ANY reachable Solana bridge state under `HandoffProofSound`, every credited receipt was
  verified against an `AuthenticatedClient` rooted at `pins.anchor` for `certificateEpoch`,
  matching `validatorSetHash` and `totalStake`, bound to `pins.vaultAddress`, with
  `slot ≥ pins.anchorSlot` and `slotEpoch slot ≥ certificateEpoch - 1`.
-/
theorem solana_epoch_authenticated_validator_binding
    {pins : SolanaRoutePins} {initialSupply initialCap : Nat}
    {maxSupply : Option Nat} {issuer : AccountId}
    {handoffProofOk : SolanaHandoffJournal → Bool}
    {depositProofOk : SolanaDepositPublicValues → Bool}
    {ValidHandoff : SolanaLightClient → SolanaLightClient → Prop}
    (hSound : HandoffProofSound handoffProofOk ValidHandoff)
    {s : SolanaLedgerState}
    (hReach : SolanaReachable handoffProofOk depositProofOk
      (SolanaLedgerState.init pins initialSupply initialCap maxSupply issuer) s) :
    ∀ rec ∈ s.creditedRecords,
      ∃ c, AuthenticatedClient pins.anchor ValidHandoff c ∧
        c.epoch = rec.certificateEpoch ∧
        rec.validatorSetHash = c.validatorSetHash ∧
        rec.totalStake = c.totalStake ∧
        rec.programId = pins.vaultAddress ∧
        rec.slot ≥ pins.anchorSlot ∧
        ∃ se, pins.slotEpoch rec.slot = some se ∧ se ≥ rec.certificateEpoch - 1 :=
  (solana_invariant_reachable hSound hReach).credited_records_auth

end BridgeFinality.SolanaBridge


namespace BridgeFinality.SolanaBridge

/-- MAX_EPOCH_LAG, with Nat subtraction matching saturating_sub. -/
def maxEpochLag : Nat := 16

def pruneHistory (r : SolanaRouteState) : SolanaRouteState :=
  { r with epochHistory := fun e =>
      if e ≥ r.client.epoch - maxEpochLag ∨ e = r.pins.anchor.epoch
      then r.epochHistory e else none }

def boundedHandoff (active : Bool) (proof : SolanaHandoffJournal → Bool)
    (r : SolanaRouteState) (j : SolanaHandoffJournal) : Except SolanaErr SolanaRouteState :=
  if active && j.epoch < r.client.epoch - maxEpochLag then .error .invalidHandoff
  else (applyVerifiedHandoff proof r j).map fun next =>
    if active then pruneHistory next else next

def boundedCredit (active : Bool) (proof : SolanaDepositPublicValues → Bool)
    (s : SolanaLedgerState) (pv : SolanaDepositPublicValues) : Except SolanaErr SolanaLedgerState :=
  if active && (s.route.pins.slotEpoch pv.certificateSlot).any
      (fun e => decide (e < s.route.client.epoch - maxEpochLag))
    then .error .invalidCertificateEpoch
  else creditVerified proof s pv

theorem stale_certificate_rejected {s : SolanaLedgerState} {pv : SolanaDepositPublicValues}
    {e : Nat} (epoch : s.route.pins.slotEpoch pv.certificateSlot = some e)
    (stale : e < s.route.client.epoch - maxEpochLag) (proof : SolanaDepositPublicValues → Bool) :
    boundedCredit true proof s pv = .error .invalidCertificateEpoch := by
  simp [boundedCredit, epoch, stale]

theorem lag_boundary_preserves_credit {s : SolanaLedgerState} {pv : SolanaDepositPublicValues}
    (epoch : s.route.pins.slotEpoch pv.certificateSlot = some (s.route.client.epoch - 16))
    (proof : SolanaDepositPublicValues → Bool) :
    boundedCredit true proof s pv = creditVerified proof s pv := by
  simp [boundedCredit, epoch, maxEpochLag]

theorem prune_preserves_invariant {pins : SolanaRoutePins}
    {valid : SolanaLightClient → SolanaLightClient → Prop} {s : SolanaLedgerState}
    (inv : SolanaInvariant pins valid s) :
    SolanaInvariant pins valid { s with route := pruneHistory s.route } := by
  refine ⟨inv.pins_immutable, inv.live_client_auth, ?_, inv.credited_ids_nodup, inv.credited_records_auth⟩
  intro e c h
  simp only [pruneHistory] at h
  split at h
  · exact inv.history_auth e c h
  · cases h

theorem bounded_handoff_invariant {pins : SolanaRoutePins}
    {proof : SolanaHandoffJournal → Bool} {valid : SolanaLightClient → SolanaLightClient → Prop}
    (sound : HandoffProofSound proof valid) {s : SolanaLedgerState}
    (inv : SolanaInvariant pins valid s) {j : SolanaHandoffJournal} {next : SolanaRouteState}
    (h : boundedHandoff true proof s.route j = .ok next) :
    j.epoch ≥ s.route.client.epoch - 16 ∧
    SolanaInvariant pins valid { s with route := next } := by
  unfold boundedHandoff at h
  split at h
  · cases h
  next allowed =>
    simp [maxEpochLag] at allowed
    cases step : applyVerifiedHandoff proof s.route j with
    | error e => simp [step, Except.map] at h
    | ok r =>
      simp [step, Except.map] at h
      subst next
      exact ⟨by omega, prune_preserves_invariant
        (solana_invariant_step (depositProofOk := fun _ => false) sound inv (.handoff j step))⟩

end BridgeFinality.SolanaBridge
