/-
  Hand-written model of the durable FastPay certificate outbox state machine from
  `wallet-proxy/fastpay-certificate-outbox.js`.

  This is a model, not verification of the JavaScript code. See `README.md`.
-/

namespace WalletProxySafety

/-- Models a durable outbox record in `wallet-proxy/fastpay-certificate-outbox.js`. -/
structure OutboxRecord where
  certificateId : String
  method : String
  operationDigest : String
  terminalDigest : Option String
  deriving DecidableEq, Repr

/-- Models the pending and completed maps of `FastpayCertificateOutbox`. -/
structure OutboxState where
  maxPending : Nat
  pending : List OutboxRecord
  completed : List OutboxRecord
  deriving DecidableEq, Repr

/-- Lookup a record by `certificateId`. -/
def findById (id : String) : List OutboxRecord → Option OutboxRecord
  | [] => none
  | r :: rs => if r.certificateId == id then some r else findById id rs

/-- Remove all records with `certificateId`. -/
def removeById (id : String) : List OutboxRecord → List OutboxRecord
  | [] => []
  | r :: rs => if r.certificateId == id then removeById id rs else r :: removeById id rs

/-- Update the terminal digest of a pending record by `certificateId`. -/
def setTerminalById (id digest : String) : List OutboxRecord → List OutboxRecord
  | [] => []
  | r :: rs =>
    if r.certificateId == id then
      { r with terminalDigest := some digest } :: rs
    else
      r :: setTerminalById id digest rs

/-- All certificate IDs in a record list. -/
def certIds (rs : List OutboxRecord) : List String :=
  rs.map (·.certificateId)

/-- Structural safety invariant for `FastpayCertificateOutbox`:
    1. Pending certificate IDs are unique.
    2. Completed certificate IDs are unique.
    3. Pending and completed certificate IDs are disjoint.
    4. Every completed record has a terminal result (`terminalDigest.isSome`).
    5. Pending count never exceeds `maxPending`. -/
structure ValidOutbox (st : OutboxState) : Prop where
  pendingNodup : (certIds st.pending).Nodup
  completedNodup : (certIds st.completed).Nodup
  disjoint : ∀ id, id ∈ certIds st.pending → id ∉ certIds st.completed
  completedTerminal : ∀ r ∈ st.completed, r.terminalDigest.isSome = true
  pendingBounded : st.pending.length ≤ st.maxPending

/-- Empty initial outbox state. -/
def initOutbox (maxPending : Nat) : OutboxState :=
  { maxPending := maxPending, pending := [], completed := [] }

/-- Models `FastpayCertificateOutbox.enqueue`:
    - If `certificateId` exists in pending or completed, requires matching `(method, operationDigest)`
      and is idempotent; conflicting operation is rejected (`none`).
    - Otherwise rejects if `pending.length ≥ maxPending`, else inserts with `terminalDigest := none`. -/
def enqueue (st : OutboxState) (certId method opDigest : String) : Option OutboxState :=
  match findById certId st.pending with
  | some existing =>
    if existing.method == method && existing.operationDigest == opDigest then
      some st
    else
      none
  | none =>
    match findById certId st.completed with
    | some existing =>
      if existing.method == method && existing.operationDigest == opDigest then
        some st
      else
        none
    | none =>
      if st.pending.length ≥ st.maxPending then
        none
      else
        let entry : OutboxRecord := {
          certificateId := certId
          method := method
          operationDigest := opDigest
          terminalDigest := none
        }
        some { st with pending := entry :: st.pending }

/-- Models `FastpayCertificateOutbox.markTerminal`:
    - Requires a pending record with `certId`.
    - Rejects a conflicting `terminalDigest` if one is already recorded. -/
def markTerminal (st : OutboxState) (certId digest : String) : Option OutboxState :=
  match findById certId st.pending with
  | none => none
  | some existing =>
    match existing.terminalDigest with
    | some prev =>
      if prev == digest then some st else none
    | none =>
      some { st with pending := setTerminalById certId digest st.pending }

/-- Models `FastpayCertificateOutbox.complete`:
    - Idempotent if already completed.
    - Requires a pending record whose `terminalDigest` is `some _`.
    - Moves the record from `pending` to `completed`. -/
def complete (st : OutboxState) (certId : String) : Option OutboxState :=
  match findById certId st.completed with
  | some _ => some st
  | none =>
    match findById certId st.pending with
    | none => none
    | some existing =>
      match existing.terminalDigest with
      | none => none
      | some _ =>
        some {
          st with
          pending := removeById certId st.pending
          completed := existing :: st.completed
        }

private theorem findById_none_not_mem (id : String) :
    ∀ rs : List OutboxRecord, findById id rs = none → id ∉ certIds rs := by
  intro rs
  induction rs with
  | nil => intro _ h; cases h
  | cons r tl ih =>
    intro hFind hMem
    unfold findById at hFind
    split at hFind
    · contradiction
    · rename_i hNe
      simp only [certIds, List.map_cons, List.mem_cons] at hMem
      rcases hMem with hEq | hInTl
      · exact hNe (beq_iff_eq.mpr hEq.symm)
      · exact ih hFind hInTl

private theorem findById_some_mem (id : String) :
    ∀ (rs : List OutboxRecord) (r : OutboxRecord),
      findById id rs = some r → r ∈ rs ∧ r.certificateId = id := by
  intro rs
  induction rs with
  | nil => intro r h; simp [findById] at h
  | cons x tl ih =>
    intro r hFind
    unfold findById at hFind
    split at hFind
    · rename_i hEq
      injection hFind with hr
      subst hr
      exact ⟨List.mem_cons_self .., beq_iff_eq.mp hEq⟩
    · have ⟨hMem, hId⟩ := ih r hFind
      exact ⟨List.mem_cons_of_mem _ hMem, hId⟩

private theorem certIds_setTerminalById (id digest : String) :
    ∀ rs : List OutboxRecord, certIds (setTerminalById id digest rs) = certIds rs := by
  intro rs
  induction rs with
  | nil => rfl
  | cons r tl ih =>
    unfold setTerminalById
    split
    · simp [certIds]
    · simp only [certIds, List.map_cons]
      exact congrArg (r.certificateId :: ·) ih

private theorem setTerminalById_length (id digest : String) :
    ∀ rs : List OutboxRecord, (setTerminalById id digest rs).length = rs.length := by
  intro rs
  induction rs with
  | nil => rfl
  | cons r tl ih =>
    unfold setTerminalById
    split
    · simp
    · simp [ih]

private theorem removeById_subset_ids (id : String) :
    ∀ rs : List OutboxRecord, ∀ x, x ∈ certIds (removeById id rs) → x ∈ certIds rs ∧ x ≠ id := by
  intro rs
  induction rs with
  | nil => intro x hx; cases hx
  | cons r tl ih =>
    intro x hx
    unfold removeById at hx
    split at hx
    · have ⟨hInTl, hNe⟩ := ih x hx
      exact ⟨List.mem_cons_of_mem _ hInTl, hNe⟩
    · rename_i hNeHead
      simp only [certIds, List.map_cons, List.mem_cons] at hx
      rcases hx with rfl | hInRem
      · exact ⟨List.mem_cons_self .., fun heq => hNeHead (beq_iff_eq.mpr heq)⟩
      · have ⟨hInTl, hNe⟩ := ih x hInRem
        exact ⟨List.mem_cons_of_mem _ hInTl, hNe⟩

private theorem removeById_nodup (id : String) :
    ∀ rs : List OutboxRecord, (certIds rs).Nodup → (certIds (removeById id rs)).Nodup := by
  intro rs
  induction rs with
  | nil => intro _; simp [removeById, certIds]
  | cons r tl ih =>
    intro hNodup
    simp only [certIds, List.map_cons, List.nodup_cons] at hNodup
    rcases hNodup with ⟨hNotInTl, hNodupTl⟩
    unfold removeById
    split
    · exact ih hNodupTl
    · simp only [certIds, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih hNodupTl⟩
      intro hInRem
      exact hNotInTl (removeById_subset_ids id tl r.certificateId hInRem).1

private theorem removeById_length_le (id : String) :
    ∀ rs : List OutboxRecord, (removeById id rs).length ≤ rs.length := by
  intro rs
  induction rs with
  | nil => simp [removeById]
  | cons r tl ih =>
    unfold removeById
    split
    · simp only [List.length_cons]; omega
    · simp only [List.length_cons]; omega

theorem initOutbox_valid (maxPending : Nat) : ValidOutbox (initOutbox maxPending) := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · simp [initOutbox, certIds]
  · simp [initOutbox, certIds]
  · intro id h; cases h
  · intro r h; cases h
  · simp [initOutbox]

theorem enqueue_rejects_pending_conflict (st : OutboxState) (existing : OutboxRecord)
    (certId method opDigest : String)
    (hFind : findById certId st.pending = some existing)
    (hConflict : existing.method ≠ method ∨ existing.operationDigest ≠ opDigest) :
    enqueue st certId method opDigest = none := by
  unfold enqueue
  rw [hFind]
  rcases hConflict with hM | hO
  · have hBm : (existing.method == method) = false := beq_false_of_ne hM
    simp [hBm]
  · have hBo : (existing.operationDigest == opDigest) = false := beq_false_of_ne hO
    simp [hBo]

theorem enqueue_idempotent_pending (st : OutboxState) (existing : OutboxRecord)
    (certId : String)
    (hFind : findById certId st.pending = some existing) :
    enqueue st certId existing.method existing.operationDigest = some st := by
  simp [enqueue, hFind]

theorem enqueue_rejects_when_full (st : OutboxState) (certId method opDigest : String)
    (hNotPend : findById certId st.pending = none)
    (hNotComp : findById certId st.completed = none)
    (hFull : st.pending.length ≥ st.maxPending) :
    enqueue st certId method opDigest = none := by
  simp [enqueue, hNotPend, hNotComp, hFull]

theorem enqueue_preserves_valid (st next : OutboxState) (certId method opDigest : String)
    (hValid : ValidOutbox st)
    (hStep : enqueue st certId method opDigest = some next) :
    ValidOutbox next := by
  unfold enqueue at hStep
  split at hStep
  · split at hStep
    · injection hStep with hEq; subst hEq; exact hValid
    · contradiction
  · rename_i hNotPend
    split at hStep
    · split at hStep
      · injection hStep with hEq; subst hEq; exact hValid
      · contradiction
    · rename_i hNotComp
      split at hStep
      · contradiction
      · rename_i hNotFull
        injection hStep with hEq
        subst hEq
        have hIdNotPend : certId ∉ certIds st.pending := findById_none_not_mem certId st.pending hNotPend
        have hIdNotComp : certId ∉ certIds st.completed := findById_none_not_mem certId st.completed hNotComp
        refine ⟨?_, hValid.completedNodup, ?_, hValid.completedTerminal, ?_⟩
        · simp only [certIds, List.map_cons, List.nodup_cons]
          exact ⟨hIdNotPend, hValid.pendingNodup⟩
        · intro id hIn
          simp only [certIds, List.map_cons, List.mem_cons] at hIn
          rcases hIn with rfl | hOld
          · exact hIdNotComp
          · exact hValid.disjoint id hOld
        · simp only [List.length_cons]
          omega

theorem markTerminal_rejects_digest_conflict (st : OutboxState) (existing : OutboxRecord)
    (certId prevDigest newDigest : String)
    (hFind : findById certId st.pending = some existing)
    (hPrev : existing.terminalDigest = some prevDigest)
    (hNe : prevDigest ≠ newDigest) :
    markTerminal st certId newDigest = none := by
  have hBeq : (prevDigest == newDigest) = false := beq_false_of_ne hNe
  simp [markTerminal, hFind, hPrev, hBeq]

theorem markTerminal_preserves_valid (st next : OutboxState) (certId digest : String)
    (hValid : ValidOutbox st)
    (hStep : markTerminal st certId digest = some next) :
    ValidOutbox next := by
  unfold markTerminal at hStep
  split at hStep
  · contradiction
  · split at hStep
    · split at hStep
      · injection hStep with hEq; subst hEq; exact hValid
      · contradiction
    · injection hStep with hEq
      subst hEq
      refine ⟨?_, hValid.completedNodup, ?_, hValid.completedTerminal, ?_⟩
      · rw [certIds_setTerminalById]; exact hValid.pendingNodup
      · intro id hIn
        rw [certIds_setTerminalById] at hIn
        exact hValid.disjoint id hIn
      · rw [setTerminalById_length]; exact hValid.pendingBounded

theorem complete_requires_terminal (st : OutboxState) (existing : OutboxRecord) (certId : String)
    (hNotComp : findById certId st.completed = none)
    (hFind : findById certId st.pending = some existing)
    (hNoTerm : existing.terminalDigest = none) :
    complete st certId = none := by
  simp [complete, hNotComp, hFind, hNoTerm]

theorem complete_preserves_valid (st next : OutboxState) (certId : String)
    (hValid : ValidOutbox st)
    (hStep : complete st certId = some next) :
    ValidOutbox next := by
  unfold complete at hStep
  split at hStep
  · injection hStep with hEq; subst hEq; exact hValid
  · rename_i hNotComp
    split at hStep
    · contradiction
    · rename_i existing hFindPend
      split at hStep
      · contradiction
      · rename_i d hTerm
        injection hStep with hEq
        subst hEq
        have ⟨_, hExistingId⟩ := findById_some_mem certId st.pending existing hFindPend
        have hNotInComp : existing.certificateId ∉ certIds st.completed := by
          rw [hExistingId]
          exact findById_none_not_mem certId st.completed hNotComp
        refine ⟨removeById_nodup certId st.pending hValid.pendingNodup, ?_, ?_, ?_, ?_⟩
        · simp only [certIds, List.map_cons, List.nodup_cons]
          exact ⟨hNotInComp, hValid.completedNodup⟩
        · intro id hInRem hInComp
          have ⟨hInOldPend, hNeCert⟩ := removeById_subset_ids certId st.pending id hInRem
          simp only [certIds, List.map_cons, List.mem_cons] at hInComp
          rcases hInComp with hEqExisting | hInOldComp
          · exact hNeCert (hEqExisting.trans hExistingId)
          · exact hValid.disjoint id hInOldPend hInOldComp
        · intro r hr
          simp only [List.mem_cons] at hr
          rcases hr with rfl | hOld
          · simp [hTerm]
          · exact hValid.completedTerminal r hOld
        · have hLe := removeById_length_le certId st.pending
          have hB := hValid.pendingBounded
          dsimp only
          omega

end WalletProxySafety
