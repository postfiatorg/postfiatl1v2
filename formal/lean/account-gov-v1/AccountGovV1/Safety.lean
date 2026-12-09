import AccountGovV1.StateMachine

/-!
# AccountGovV1.Safety

Machine-checked safety theorems for the Option D Dual-Scheme Root / Everyday
Account Governance state machine (`AccountGovV1`).

Zero `sorry`, zero `admit`, zero custom `axiom`, zero `native_decide`, zero
`unsafe`, zero `partial`. All theorems depend strictly on Lean's foundational
axioms (`propext`, `Classical.choice`, `Quot.sound`).
-/

namespace AccountGovV1

/-! ## Helper Lemmas on Epoch Histories -/

theorem closeTail_length (es : List KeyEpoch) (h : Nat) :
    (closeTail es h).length = es.length := by
  induction es with
  | nil => rfl
  | cons e rest ih =>
    cases rest with
    | nil =>
      simp only [closeTail]
      cases e.supersededAtHeight <;> rfl
    | cons e2 rest2 =>
      simp only [closeTail, List.length_cons]
      exact congrArg Nat.succ ih

theorem closeTail_append_singleton (init : List KeyEpoch) (last : KeyEpoch) (h : Nat) :
    closeTail (init ++ [last]) h =
      init ++ [match last.supersededAtHeight with
               | none => { last with supersededAtHeight := some h }
               | some _ => last] := by
  induction init with
  | nil =>
    simp only [List.nil_append, closeTail]
    cases last.supersededAtHeight <;> rfl
  | cons a rest ih =>
    cases rest with
    | nil =>
      simp only [List.cons_append, List.nil_append, closeTail]
      cases last.supersededAtHeight <;> rfl
    | cons b rest2 =>
      simp only [List.cons_append, closeTail]
      exact congrArg (a :: ·) ih

theorem closeTail_of_allClosed (es : List KeyEpoch) (bound h : Nat)
    (hClosed : AllClosedBefore es bound) :
    closeTail es h = es := by
  induction es with
  | nil => rfl
  | cons e rest ih =>
    cases rest with
    | nil =>
      rcases hClosed e (List.Mem.head _) with ⟨endH, hSup, _, _⟩
      simp [closeTail, hSup]
    | cons e2 rest2 =>
      simp only [closeTail]
      have hRest : AllClosedBefore (e2 :: rest2) bound := fun x hx =>
        hClosed x (List.Mem.tail _ hx)
      exact congrArg (e :: ·) (ih hRest)

theorem allClosedBefore_mono {es : List KeyEpoch} {b1 b2 : Nat}
    (hClosed : AllClosedBefore es b1) (hle : b1 ≤ b2) :
    AllClosedBefore es b2 := by
  intro e he
  rcases hClosed e he with ⟨endH, hSup, hStart, hEnd⟩
  exact ⟨endH, hSup, hStart, Nat.le_trans hEnd hle⟩

theorem allBoundsBefore_mono {es : List KeyEpoch} {b1 b2 : Nat}
    (hBounds : AllBoundsBefore es b1) (hle : b1 ≤ b2) :
    AllBoundsBefore es b2 := by
  intro e he
  rcases hBounds e he with ⟨hStart, hSup⟩
  refine ⟨Nat.le_trans hStart hle, ?_⟩
  intro endH hEq
  rcases hSup endH hEq with ⟨h1, h2⟩
  exact ⟨h1, Nat.le_trans h2 hle⟩

theorem epochNumbers_closeTail (es : List KeyEpoch) (base h : Nat)
    (hSeq : EpochNumbersSequential es base) :
    EpochNumbersSequential (closeTail es h) base := by
  induction es generalizing base with
  | nil => trivial
  | cons e rest ih =>
    cases rest with
    | nil =>
      simp only [closeTail]
      cases e.supersededAtHeight with
      | none => exact hSeq
      | some _ => exact hSeq
    | cons e2 rest2 =>
      simp only [closeTail, EpochNumbersSequential] at hSeq ⊢
      exact ⟨hSeq.1, ih (base + 1) hSeq.2⟩

theorem epochNumbers_append_singleton (es : List KeyEpoch) (e : KeyEpoch) (base : Nat)
    (hSeq : EpochNumbersSequential es base)
    (hEp : e.epoch = base + es.length) :
    EpochNumbersSequential (es ++ [e]) base := by
  induction es generalizing base with
  | nil =>
    simp [EpochNumbersSequential, hEp]
  | cons a rest ih =>
    simp only [List.cons_append, EpochNumbersSequential] at hSeq ⊢
    refine ⟨hSeq.1, ih (base + 1) hSeq.2 ?_⟩
    simp only [List.length_cons] at hEp
    omega

theorem keyEpoch_contains_shrink {e : KeyEpoch} {h endH : Nat}
    (hSup : e.supersededAtHeight = none)
    (hCont : ({ e with supersededAtHeight := some endH } : KeyEpoch).contains h = true) :
    e.contains h = true := by
  simp only [KeyEpoch.contains, Bool.and_eq_true, decide_eq_true_eq] at hCont ⊢
  rw [hSup]
  exact ⟨hCont.1, rfl⟩

theorem mem_closeTail_cases (xs : List KeyEpoch) (h : Nat) (x : KeyEpoch)
    (hx : x ∈ closeTail xs h) :
    x ∈ xs ∨ (∃ y ∈ xs, y.supersededAtHeight = none ∧ x = { y with supersededAtHeight := some h }) := by
  induction xs with
  | nil => cases hx
  | cons u us ih =>
    cases us with
    | nil =>
      simp only [closeTail] at hx
      cases hU : u.supersededAtHeight with
      | none =>
        rw [hU] at hx
        simp only [List.mem_singleton] at hx
        exact Or.inr ⟨u, List.Mem.head _, hU, hx⟩
      | some endH =>
        rw [hU] at hx
        exact Or.inl hx
    | cons v vs =>
      simp only [closeTail, List.mem_cons] at hx
      rcases hx with rfl | hx'
      · exact Or.inl (List.Mem.head _)
      · rcases ih hx' with hIn | ⟨y, hy, hNone, hEq⟩
        · exact Or.inl (List.Mem.tail _ hIn)
        · exact Or.inr ⟨y, List.Mem.tail _ hy, hNone, hEq⟩

theorem disjoint_closeTail (es : List KeyEpoch) (h : Nat)
    (hDisj : DisjointHeights es) :
    DisjointHeights (closeTail es h) := by
  induction es with
  | nil => trivial
  | cons e rest ih =>
    cases rest with
    | nil =>
      simp only [closeTail]
      cases e.supersededAtHeight <;> simp [DisjointHeights]
    | cons e2 rest2 =>
      simp only [closeTail, DisjointHeights] at hDisj ⊢
      refine ⟨?_, ih hDisj.2⟩
      intro e' he' hh hCont
      rcases mem_closeTail_cases (e2 :: rest2) h e' he' with hIn | ⟨y, hy, hNone, rfl⟩
      · exact hDisj.1 e' hIn hh hCont
      · have hFalse := hDisj.1 y hy hh hCont
        cases hC : ({ y with supersededAtHeight := some h } : KeyEpoch).contains hh with
        | false => rfl
        | true =>
          have hyTrue := keyEpoch_contains_shrink hNone hC
          rw [hyTrue] at hFalse
          cases hFalse

theorem disjoint_append_singleton (es : List KeyEpoch) (newE : KeyEpoch)
    (hDisj : DisjointHeights es)
    (hClosed : AllClosedBefore es newE.activeFromHeight) :
    DisjointHeights (es ++ [newE]) := by
  induction es with
  | nil =>
    simp [DisjointHeights]
  | cons e rest ih =>
    simp only [List.cons_append, DisjointHeights] at hDisj ⊢
    refine ⟨?_, ih hDisj.2 (fun x hx => hClosed x (List.Mem.tail _ hx))⟩
    intro e' he' hh hCont
    rw [List.mem_append, List.mem_singleton] at he'
    rcases he' with hInRest | rfl
    · exact hDisj.1 e' hInRest hh hCont
    · rcases hClosed e (List.Mem.head _) with ⟨endH, hSup, _, hEndLe⟩
      simp only [KeyEpoch.contains, hSup, Bool.and_eq_true, decide_eq_true_eq] at hCont
      simp only [KeyEpoch.contains, Bool.and_eq_false_iff, decide_eq_false_iff_not]
      left
      omega

theorem filter_eq_nil_of_all_false {α : Type} (p : α → Bool) (xs : List α)
    (hAll : ∀ x ∈ xs, p x = false) :
    xs.filter p = [] := by
  induction xs with
  | nil => rfl
  | cons a rest ih =>
    simp only [List.filter_cons, hAll a (List.Mem.head _)]
    exact ih (fun x hx => hAll x (List.Mem.tail _ hx))

theorem disjoint_activeEpochsAt_le_one (es : List KeyEpoch) (h : Nat)
    (hDisj : DisjointHeights es) :
    (activeEpochsAt es h).length ≤ 1 := by
  induction es with
  | nil => simp [activeEpochsAt]
  | cons e rest ih =>
    simp only [activeEpochsAt, List.filter_cons]
    cases hCont : e.contains h with
    | false =>
      exact ih hDisj.2
    | true =>
      have hRestNil : rest.filter (fun x => x.contains h) = [] :=
        filter_eq_nil_of_all_false _ rest (fun e' he' => hDisj.1 e' he' h hCont)
      rw [hRestNil]
      simp

theorem allClosed_openEpochs_nil (es : List KeyEpoch) (bound : Nat)
    (hClosed : AllClosedBefore es bound) :
    openEpochs es = [] := by
  apply filter_eq_nil_of_all_false
  intro e he
  rcases hClosed e he with ⟨endH, hSup, _, _⟩
  simp [hSup]

theorem openEpochs_append_singleton_open (init : List KeyEpoch) (last : KeyEpoch) (bound : Nat)
    (hClosed : AllClosedBefore init bound)
    (hOpen : last.supersededAtHeight = none) :
    openEpochs (init ++ [last]) = [last] := by
  simp only [openEpochs, List.filter_append]
  have hInitNil : init.filter (fun e => e.supersededAtHeight.isNone) = [] :=
    allClosed_openEpochs_nil init bound hClosed
  rw [hInitNil]
  simp [hOpen]

/-! ## Transition Inversion Lemmas -/

theorem verifyRootEnvelope_ok_iff (s : AccountState) (env : SignedEnvelope) :
    verifyRootEnvelope s env = Except.ok () ↔
      env.signerScheme = .slhDsaSha2_256s ∧
      env.signerKeyHex = s.authority.rootPublicKeyHex ∧
      env.signatureValid = true ∧
      env.claimedSequence = s.authority.rootSequence + 1 := by
  unfold verifyRootEnvelope
  by_cases h1 : env.signerScheme = .slhDsaSha2_256s
  · by_cases h2 : env.signerKeyHex = s.authority.rootPublicKeyHex
    · by_cases h3 : env.signatureValid = true
      · by_cases h4 : env.claimedSequence = s.authority.rootSequence + 1
        · simp [h1, h2, h3, h4]
        · simp [h1, h2, h3, h4]
      · simp [h1, h2, h3]
    · simp [h1, h2]
  · simp [h1]

/-- Inversion lemma for `applyAppointEverydayKey`. -/
theorem applyAppointEverydayKey_ok {s s' : AccountState} {env : SignedEnvelope}
    {op : EverydayKeyAppointment} {height : Nat}
    (h : applyAppointEverydayKey s env op height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true ∧
    env.claimedSequence = s.authority.rootSequence + 1 ∧
    s.lastHeight ≤ height ∧
    op.account = s.address ∧
    op.epoch = s.authority.epoch ∧
    op.everydayScheme.isEveryday = true ∧
    op.everydayPublicKeyHex ≠ s.authority.rootPublicKeyHex ∧
    op.consentValid = true ∧
    s' = {
      s with
      authority := {
        s.authority with
        everydayScheme := some op.everydayScheme
        activeEverydayKey := some op.everydayPublicKeyHex
        epoch := s.authority.epoch + 1
        rootSequence := s.authority.rootSequence + 1
        guard := if s.authority.epoch == 0 then
          { enabled := op.initialLimit.isSome, spendingLimit := op.initialLimit }
        else s.authority.guard
        spending := if s.authority.epoch == 0 then
          { s.authority.spending with limit := op.initialLimit }
        else s.authority.spending
        epochs := closeTail s.authority.epochs height ++ [{
          epoch := s.authority.epoch + 1
          scheme := op.everydayScheme
          publicKeyHex := op.everydayPublicKeyHex
          guard := (if s.authority.epoch == 0 then
            { enabled := op.initialLimit.isSome, spendingLimit := op.initialLimit }
          else s.authority.guard).enabled
          activeFromHeight := height
          supersededAtHeight := none
        }]
        revoked := false
      }
      lastHeight := height
    } := by
  unfold applyAppointEverydayKey at h
  cases hRoot : verifyRootEnvelope s env with
  | error _ => rw [hRoot] at h; cases h
  | ok _ =>
    rw [hRoot] at h
    have hV := (verifyRootEnvelope_ok_iff s env).mp hRoot
    by_cases c1 : height < s.lastHeight
    · rw [if_pos c1] at h; cases h
    rw [if_neg c1] at h
    by_cases c2 : (op.account != s.address) = true
    · rw [if_pos c2] at h; cases h
    rw [if_neg c2] at h
    by_cases c3 : (op.epoch != s.authority.epoch) = true
    · rw [if_pos c3] at h; cases h
    rw [if_neg c3] at h
    by_cases c4 : (!op.everydayScheme.isEveryday) = true
    · rw [if_pos c4] at h; cases h
    rw [if_neg c4] at h
    by_cases c5 : (!allowsAppointment s op.everydayScheme height) = true
    · rw [if_pos c5] at h; cases h
    rw [if_neg c5] at h
    by_cases c6 : (s.authority.epoch == 0 && op.everydayScheme != .mlDsa87) = true
    · rw [if_pos c6] at h; cases h
    rw [if_neg c6] at h
    by_cases c7 : (s.authority.epoch != 0 && op.initialLimit.isSome) = true
    · rw [if_pos c7] at h; cases h
    rw [if_neg c7] at h
    by_cases c8 : (op.everydayPublicKeyHex == "" || op.everydayPublicKeyHex == s.authority.rootPublicKeyHex) = true
    · rw [if_pos c8] at h; cases h
    rw [if_neg c8] at h
    by_cases c9 : (!op.consentValid) = true
    · rw [if_pos c9] at h; cases h
    rw [if_neg c9] at h
    cases h
    have hAcct : op.account = s.address := by
      simpa [bne_iff_ne] using c2
    have hEp : op.epoch = s.authority.epoch := by
      simpa [bne_iff_ne] using c3
    have hEv : op.everydayScheme.isEveryday = true := by
      cases hS : op.everydayScheme.isEveryday <;> simp_all
    have hKeyNe : op.everydayPublicKeyHex ≠ s.authority.rootPublicKeyHex := by
      intro hEq; simp [hEq] at c8
    have hCon : op.consentValid = true := by
      cases hC : op.consentValid <;> simp_all
    exact ⟨hV.1, hV.2.1, hV.2.2.1, hV.2.2.2, Nat.le_of_not_lt c1, hAcct, hEp, hEv, hKeyNe, hCon, rfl⟩

/-- Inversion lemma for `applyRevokeEverydayKey`. -/
theorem applyRevokeEverydayKey_ok {s s' : AccountState} {env : SignedEnvelope}
    {acct : RootAddress} {expectedEpoch height : Nat}
    (h : applyRevokeEverydayKey s env acct expectedEpoch height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true ∧
    env.claimedSequence = s.authority.rootSequence + 1 ∧
    s.lastHeight ≤ height ∧
    acct = s.address ∧
    s.authority.epoch ≠ 0 ∧
    s.authority.revoked = false ∧
    expectedEpoch = s.authority.epoch ∧
    s' = {
      s with
      authority := {
        s.authority with
        everydayScheme := none
        activeEverydayKey := none
        rootSequence := s.authority.rootSequence + 1
        epochs := closeTail s.authority.epochs height
        revoked := true
      }
      lastHeight := height
    } := by
  unfold applyRevokeEverydayKey at h
  cases hRoot : verifyRootEnvelope s env with
  | error _ => rw [hRoot] at h; cases h
  | ok _ =>
    rw [hRoot] at h
    have hV := (verifyRootEnvelope_ok_iff s env).mp hRoot
    by_cases c1 : height < s.lastHeight
    · rw [if_pos c1] at h; cases h
    rw [if_neg c1] at h
    by_cases c2 : (acct != s.address) = true
    · rw [if_pos c2] at h; cases h
    rw [if_neg c2] at h
    by_cases c3 : (s.authority.epoch == 0 || s.authority.revoked) = true
    · rw [if_pos c3] at h; cases h
    rw [if_neg c3] at h
    by_cases c4 : (expectedEpoch != s.authority.epoch) = true
    · rw [if_pos c4] at h; cases h
    rw [if_neg c4] at h
    cases h
    have hAcct : acct = s.address := by simpa [bne_iff_ne] using c2
    have hEpNe : s.authority.epoch ≠ 0 := by intro hZ; simp [hZ] at c3
    have hNotRev : s.authority.revoked = false := by
      cases hR : s.authority.revoked <;> simp_all
    have hExp : expectedEpoch = s.authority.epoch := by simpa [bne_iff_ne] using c4
    exact ⟨hV.1, hV.2.1, hV.2.2.1, hV.2.2.2, Nat.le_of_not_lt c1, hAcct, hEpNe, hNotRev, hExp, rfl⟩

/-- Inversion lemma for `applyEditFastPayGuard`. -/
theorem applyEditFastPayGuard_ok {s s' : AccountState} {env : SignedEnvelope}
    {edit : FastPayGuardEdit} {height : Nat}
    (h : applyEditFastPayGuard s env edit height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true ∧
    env.claimedSequence = s.authority.rootSequence + 1 ∧
    s.lastHeight ≤ height ∧
    edit.account = s.address ∧
    s.authority.epoch ≠ 0 ∧
    s.authority.revoked = false ∧
    edit.epoch = s.authority.epoch ∧
    (s.authority.guard.enabled ≠ edit.enabled ∨ s.authority.spending.limit ≠ edit.effectiveLimit) ∧
    ∃ keyHex scheme,
      s.authority.activeEverydayKey = some keyHex ∧
      s.authority.everydayScheme = some scheme ∧
      s' = {
        s with
        authority := {
          s.authority with
          epoch := s.authority.epoch + 1
          rootSequence := s.authority.rootSequence + 1
          guard := { enabled := edit.enabled, spendingLimit := edit.effectiveLimit }
          spending := { s.authority.spending with limit := edit.effectiveLimit }
          epochs := closeTail s.authority.epochs height ++ [{
            epoch := s.authority.epoch + 1
            scheme := scheme
            publicKeyHex := keyHex
            guard := edit.enabled
            activeFromHeight := height
            supersededAtHeight := none
          }]
        }
        lastHeight := height
      } := by
  unfold applyEditFastPayGuard at h
  cases hRoot : verifyRootEnvelope s env with
  | error _ => rw [hRoot] at h; cases h
  | ok _ =>
    rw [hRoot] at h
    have hV := (verifyRootEnvelope_ok_iff s env).mp hRoot
    by_cases c1 : height < s.lastHeight
    · rw [if_pos c1] at h; cases h
    rw [if_neg c1] at h
    by_cases c2 : (edit.account != s.address) = true
    · rw [if_pos c2] at h; cases h
    rw [if_neg c2] at h
    by_cases c3 : (s.authority.epoch == 0 || s.authority.revoked) = true
    · rw [if_pos c3] at h; cases h
    rw [if_neg c3] at h
    by_cases c4 : (edit.epoch != s.authority.epoch) = true
    · rw [if_pos c4] at h; cases h
    rw [if_neg c4] at h
    cases hKey : s.authority.activeEverydayKey with
    | none => rw [hKey] at h; cases h
    | some keyHex =>
      cases hSch : s.authority.everydayScheme with
      | none => rw [hKey, hSch] at h; cases h
      | some scheme =>
        rw [hKey, hSch] at h
        dsimp only at h
        by_cases c5 : (s.authority.guard.enabled == edit.enabled &&
            s.authority.spending.limit == edit.effectiveLimit) = true
        · rw [if_pos c5] at h; cases h
        rw [if_neg c5] at h
        cases h
        have hAcct : edit.account = s.address := by simpa [bne_iff_ne] using c2
        have hEpNe : s.authority.epoch ≠ 0 := by intro hZ; simp [hZ] at c3
        have hNotRev : s.authority.revoked = false := by
          cases hR : s.authority.revoked <;> simp_all
        have hEp : edit.epoch = s.authority.epoch := by simpa [bne_iff_ne] using c4
        have hDiff : s.authority.guard.enabled ≠ edit.enabled ∨
            s.authority.spending.limit ≠ edit.effectiveLimit := by
          by_cases hE : s.authority.guard.enabled = edit.enabled
          · right; intro hL; simp [hE, hL] at c5
          · exact Or.inl hE
        exact ⟨hV.1, hV.2.1, hV.2.2.1, hV.2.2.2, Nat.le_of_not_lt c1, hAcct, hEpNe, hNotRev,
          hEp, hDiff, keyHex, scheme, rfl, rfl, rfl⟩

/-- Inversion lemma for `applyCheckEverydaySpend`. -/
theorem applyCheckEverydaySpend_ok {s s' : AccountState} {env : SignedEnvelope}
    {debit height : Nat}
    (h : applyCheckEverydaySpend s env debit height = Except.ok s') :
    s.lastHeight ≤ height ∧
    canAuthorizeEverydayTx s env height = true ∧
    env.claimedSequence = s.authority.everydaySequence + 1 ∧
    ∃ nextMeter,
      s.authority.spending.afterDebit height s.windowWidth debit = Except.ok nextMeter ∧
      s' = {
        s with
        authority := {
          s.authority with
          everydaySequence := s.authority.everydaySequence + 1
          spending := nextMeter
        }
        lastHeight := height
      } := by
  unfold applyCheckEverydaySpend at h
  by_cases c1 : height < s.lastHeight
  · rw [if_pos c1] at h; cases h
  rw [if_neg c1] at h
  by_cases c2 : (!canAuthorizeEverydayTx s env height) = true
  · rw [if_pos c2] at h; cases h
  rw [if_neg c2] at h
  cases hM : s.authority.spending.afterDebit height s.windowWidth debit with
  | error _ => rw [hM] at h; cases h
  | ok nextMeter =>
    rw [hM] at h
    cases h
    have hAuth : canAuthorizeEverydayTx s env height = true := by
      cases hA : canAuthorizeEverydayTx s env height <;> simp_all
    have hSeq : env.claimedSequence = s.authority.everydaySequence + 1 := by
      have hCopy := hAuth
      unfold canAuthorizeEverydayTx at hCopy
      simp only [Bool.and_eq_true, beq_iff_eq] at hCopy
      exact hCopy.2
    exact ⟨Nat.le_of_not_lt c1, hAuth, hSeq, nextMeter, rfl, rfl⟩

/-- Inversion lemma for `applyVerifyDepositWitness`. -/
theorem applyVerifyDepositWitness_ok {s s' : AccountState} {w : DepositWitness}
    {debit height : Nat}
    (h : applyVerifyDepositWitness s w debit height = Except.ok s') :
    s.lastHeight ≤ height ∧
    w.account = s.address ∧
    s.authority.revoked = false ∧
    s.authority.epoch ≠ 0 ∧
    w.epoch = s.authority.epoch ∧
    w.everydaySigValid = true ∧
    w.sequence = s.authority.everydaySequence + 1 ∧
    ((s.authority.guard.enabled = true ∧
      w.rootTailPresent = true ∧
      w.rootKeyHex = s.authority.rootPublicKeyHex ∧
      w.rootSigValid = true ∧
      s' = {
        s with
        authority := { s.authority with everydaySequence := s.authority.everydaySequence + 1 }
        lastHeight := height
      }) ∨
     (s.authority.guard.enabled = false ∧
      w.rootTailPresent = false ∧
      ∃ nextMeter,
        s.authority.spending.afterDebit height s.windowWidth debit = Except.ok nextMeter ∧
        s' = {
          s with
          authority := {
            s.authority with
            everydaySequence := s.authority.everydaySequence + 1
            spending := nextMeter
          }
          lastHeight := height
        })) := by
  unfold applyVerifyDepositWitness at h
  by_cases c1 : height < s.lastHeight
  · rw [if_pos c1] at h; cases h
  rw [if_neg c1] at h
  by_cases c2 : (w.account != s.address) = true
  · rw [if_pos c2] at h; cases h
  rw [if_neg c2] at h
  by_cases c3 : (s.authority.revoked || s.authority.epoch == 0) = true
  · rw [if_pos c3] at h; cases h
  rw [if_neg c3] at h
  by_cases c4 : (w.epoch != s.authority.epoch) = true
  · rw [if_pos c4] at h; cases h
  rw [if_neg c4] at h
  by_cases c5 : (w.everydayScheme != .mlDsa87 || s.authority.everydayScheme != some .mlDsa87) = true
  · rw [if_pos c5] at h; cases h
  rw [if_neg c5] at h
  by_cases c6 : everydayRetired s (height + 1) = true
  · rw [if_pos c6] at h; cases h
  rw [if_neg c6] at h
  by_cases c7 : (s.authority.activeEverydayKey != some w.everydayKeyHex) = true
  · rw [if_pos c7] at h; cases h
  rw [if_neg c7] at h
  by_cases c8 : (!w.everydaySigValid) = true
  · rw [if_pos c8] at h; cases h
  rw [if_neg c8] at h
  by_cases c9 : (w.sequence != s.authority.everydaySequence + 1) = true
  · rw [if_pos c9] at h; cases h
  rw [if_neg c9] at h
  have hAcct : w.account = s.address := by simpa [bne_iff_ne] using c2
  have hNotRev : s.authority.revoked = false := by
    cases hR : s.authority.revoked <;> simp_all
  have hEpNe : s.authority.epoch ≠ 0 := by intro hZ; simp [hZ] at c3
  have hEp : w.epoch = s.authority.epoch := by simpa [bne_iff_ne] using c4
  have hEvSig : w.everydaySigValid = true := by
    cases hE : w.everydaySigValid <;> simp_all
  have hSeq : w.sequence = s.authority.everydaySequence + 1 := by simpa [bne_iff_ne] using c9
  refine ⟨Nat.le_of_not_lt c1, hAcct, hNotRev, hEpNe, hEp, hEvSig, hSeq, ?_⟩
  cases hG : s.authority.guard.enabled with
  | true =>
    rw [hG] at h
    simp only [ite_true] at h
    by_cases c10 : (!w.rootTailPresent || w.rootKeyHex != s.authority.rootPublicKeyHex || !w.rootSigValid) = true
    · rw [if_pos c10] at h; cases h
    rw [if_neg c10] at h
    cases h
    have hTail : w.rootTailPresent = true := by cases hT : w.rootTailPresent <;> simp_all
    have hKey : w.rootKeyHex = s.authority.rootPublicKeyHex := by
      by_cases hEq : w.rootKeyHex = s.authority.rootPublicKeyHex
      · exact hEq
      · exfalso
        have hB : (w.rootKeyHex != s.authority.rootPublicKeyHex) = true := bne_iff_ne.mpr hEq
        simp [hB] at c10
    have hRSig : w.rootSigValid = true := by cases hS : w.rootSigValid <;> simp_all
    exact Or.inl ⟨rfl, hTail, hKey, hRSig, rfl⟩
  | false =>
    rw [hG] at h
    simp only [Bool.false_eq_true, ite_false] at h
    by_cases c10 : w.rootTailPresent = true
    · rw [if_pos c10] at h; cases h
    rw [if_neg c10] at h
    cases hM : s.authority.spending.afterDebit height s.windowWidth debit with
    | error _ => rw [hM] at h; cases h
    | ok nextMeter =>
      rw [hM] at h
      cases h
      have hTailFalse : w.rootTailPresent = false := by cases hT : w.rootTailPresent <;> simp_all
      exact Or.inr ⟨rfl, hTailFalse, nextMeter, rfl, rfl⟩

/-- Inversion lemma for `applyVerifyDirectDeposit`. -/
theorem applyVerifyDirectDeposit_ok {s s' : AccountState} {w : DirectDepositWitness}
    {height : Nat}
    (h : applyVerifyDirectDeposit s w height = Except.ok s') :
    s.lastHeight ≤ height ∧
    w.account = s.address ∧
    w.rootKeyHex = s.authority.rootPublicKeyHex ∧
    w.epoch = s.authority.epoch ∧
    w.sequence = s.authority.rootSequence + 1 ∧
    w.rootSigValid = true ∧
    ((w.mode = .dual ∧ requiresAccountRecovery s height = false) ∨
     (w.mode = .rootOnly ∧ requiresAccountRecovery s height = true)) ∧
    s' = {
      s with
      authority := { s.authority with rootSequence := s.authority.rootSequence + 1 }
      lastHeight := height
    } := by
  unfold applyVerifyDirectDeposit at h
  by_cases c1 : height < s.lastHeight
  · rw [if_pos c1] at h; cases h
  rw [if_neg c1] at h
  by_cases c2 : (w.account != s.address) = true
  · rw [if_pos c2] at h; cases h
  rw [if_neg c2] at h
  by_cases c3 : (w.rootKeyHex != s.authority.rootPublicKeyHex) = true
  · rw [if_pos c3] at h; cases h
  rw [if_neg c3] at h
  by_cases c4 : (w.epoch != s.authority.epoch) = true
  · rw [if_pos c4] at h; cases h
  rw [if_neg c4] at h
  by_cases c5 : (w.sequence != s.authority.rootSequence + 1) = true
  · rw [if_pos c5] at h; cases h
  rw [if_neg c5] at h
  by_cases c6 : (!w.rootSigValid) = true
  · rw [if_pos c6] at h; cases h
  rw [if_neg c6] at h
  have hAcct : w.account = s.address := by simpa [bne_iff_ne] using c2
  have hRoot : w.rootKeyHex = s.authority.rootPublicKeyHex := by simpa [bne_iff_ne] using c3
  have hEp : w.epoch = s.authority.epoch := by simpa [bne_iff_ne] using c4
  have hSeq : w.sequence = s.authority.rootSequence + 1 := by simpa [bne_iff_ne] using c5
  have hRSig : w.rootSigValid = true := by cases hR : w.rootSigValid <;> simp_all
  cases hMode : w.mode with
  | dual =>
    rw [hMode] at h
    dsimp only at h
    by_cases c7 : requiresAccountRecovery s height = true
    · rw [if_pos c7] at h; cases h
    rw [if_neg c7] at h
    by_cases c8 : (s.authority.revoked || s.authority.epoch == 0) = true
    · rw [if_pos c8] at h; cases h
    rw [if_neg c8] at h
    cases hSch : s.authority.everydayScheme with
    | none => rw [hSch] at h; cases h
    | some scheme =>
      cases hKey : s.authority.activeEverydayKey with
      | none => rw [hSch, hKey] at h; cases h
      | some activeKey =>
        rw [hSch, hKey] at h
        dsimp only at h
        by_cases c9 : (!allowsAppointment s scheme height) = true
        · rw [if_pos c9] at h; cases h
        rw [if_neg c9] at h
        by_cases c10 : (w.everydayKeyHex != some activeKey || !w.everydaySigValid) = true
        · rw [if_pos c10] at h; cases h
        rw [if_neg c10] at h
        cases h
        have hNotRec : requiresAccountRecovery s height = false := by
          cases hRec : requiresAccountRecovery s height <;> simp_all
        exact ⟨Nat.le_of_not_lt c1, hAcct, hRoot, hEp, hSeq, hRSig, Or.inl ⟨rfl, hNotRec⟩, by simp [hSch, hKey]⟩
  | rootOnly =>
    rw [hMode] at h
    dsimp only at h
    by_cases c7 : (!requiresAccountRecovery s height) = true
    · rw [if_pos c7] at h; cases h
    rw [if_neg c7] at h
    by_cases c8 : w.everydayKeyHex.isSome = true
    · rw [if_pos c8] at h; cases h
    rw [if_neg c8] at h
    cases h
    have hRec : requiresAccountRecovery s height = true := by
      cases hR : requiresAccountRecovery s height <;> simp_all
    exact ⟨Nat.le_of_not_lt c1, hAcct, hRoot, hEp, hSeq, hRSig, Or.inr ⟨rfl, hRec⟩, rfl⟩

/-! ## 1. Initialization & State Invariant Preservation -/

/-- A freshly initialized canonical account satisfies `AccountState.Valid`. -/
theorem initAccount_valid (addr : RootAddress) (rootKey : String) (width : Nat)
    (retire : Option Nat) (s : AccountState)
    (hInit : initAccount addr rootKey width retire = Except.ok s) :
    s.Valid := by
  unfold initAccount at hInit
  by_cases c1 : (!addr.isCanonical) = true
  · rw [if_pos c1] at hInit; cases hInit
  rw [if_neg c1] at hInit
  by_cases c2 : (rootKey == "") = true
  · rw [if_pos c2] at hInit; cases hInit
  rw [if_neg c2] at hInit
  by_cases c3 : (width == 0) = true
  · rw [if_pos c3] at hInit; cases hInit
  rw [if_neg c3] at hInit
  cases hInit
  have hCanon : addr.isCanonical = true := by cases hC : addr.isCanonical <;> simp_all
  have hKey : rootKey ≠ "" := by intro hEq; simp [hEq] at c2
  have hWidth : 0 < width := by
    cases width with
    | zero => simp at c3
    | succ _ => exact Nat.succ_pos _
  refine {
    canonicalAddr := hCanon
    nonEmptyRootKey := hKey
    posWindowWidth := hWidth
    epochsLen := rfl
    epochNumbers := trivial
    disjoint := trivial
    bounds := fun _ hm => nomatch hm
    rootSeqGeEpoch := Nat.le_refl 0
    limitSynced := rfl
    historyShape := by simp
  }

/-- Helper: closing the tail of a valid state's epoch history yields `AllClosedBefore` at `height`. -/
theorem closeTail_allClosed_of_valid {s : AccountState} {height : Nat}
    (hValid : s.Valid) (hHeight : s.lastHeight ≤ height) :
    AllClosedBefore (closeTail s.authority.epochs height) height := by
  have hShape := hValid.historyShape
  cases hRev : s.authority.revoked with
  | true =>
    rw [hRev] at hShape
    simp only [ite_true] at hShape
    rw [closeTail_of_allClosed s.authority.epochs s.lastHeight height hShape.1]
    exact allClosedBefore_mono hShape.1 hHeight
  | false =>
    rw [hRev] at hShape
    simp only [Bool.false_eq_true, ite_false] at hShape
    by_cases hEp0 : s.authority.epoch = 0
    · rw [if_pos hEp0] at hShape
      rw [hShape.1]
      intro e he
      cases he
    · rw [if_neg hEp0] at hShape
      rcases hShape with ⟨init, last, hEq, hInitClosed, hLastNone, _, _, _, _⟩
      rw [hEq, closeTail_append_singleton, hLastNone]
      have hLastBound : last.activeFromHeight ≤ s.lastHeight := by
        have hMem : last ∈ s.authority.epochs := by
          rw [hEq]; exact List.mem_append_right _ (List.Mem.head _)
        exact (hValid.bounds last hMem).1
      intro e he
      rw [List.mem_append, List.mem_singleton] at he
      rcases he with hInInit | rfl
      · exact allClosedBefore_mono hInitClosed (Nat.le_trans hLastBound hHeight) e hInInit
      · exact ⟨height, rfl, Nat.le_trans hLastBound hHeight, Nat.le_refl height⟩

/-- Helper: `AllBoundsBefore` holds for `closeTail epochs height ++ [newRow]`. -/
theorem allBoundsBefore_closeTail_append {s : AccountState} {height : Nat} {newRow : KeyEpoch}
    (hClosed : AllClosedBefore (closeTail s.authority.epochs height) height)
    (hNewStart : newRow.activeFromHeight = height)
    (hNewSup : newRow.supersededAtHeight = none) :
    AllBoundsBefore (closeTail s.authority.epochs height ++ [newRow]) height := by
  intro e he
  rw [List.mem_append, List.mem_singleton] at he
  rcases he with hIn | rfl
  · rcases hClosed e hIn with ⟨endH, hSup, h1, h2⟩
    refine ⟨Nat.le_trans h1 h2, ?_⟩
    intro endH' hSup'
    rw [hSup] at hSup'
    cases hSup'
    exact ⟨h1, h2⟩
  · refine ⟨Nat.le_of_eq hNewStart, ?_⟩
    intro endH hSup
    rw [hNewSup] at hSup
    cases hSup

/-- Inversion lemma for `SpendingMeter.afterDebit`. -/
theorem spending_afterDebit_ok {m m' : SpendingMeter} {height width debit : Nat}
    (h : m.afterDebit height width debit = Except.ok m') :
    0 < height ∧
    0 < width ∧
    m.window ≤ (height - 1) / width ∧
    (∀ cap, m.limit = some cap → debit ≠ 0 →
      (if m.window == (height - 1) / width then m.used else 0) + debit ≤ cap) ∧
    m' = {
      limit := m.limit
      window := (height - 1) / width
      used := (if m.window == (height - 1) / width then m.used else 0) + debit
    } := by
  unfold SpendingMeter.afterDebit at h
  by_cases c1 : (height == 0 || width == 0) = true
  · rw [if_pos c1] at h; cases h
  rw [if_neg c1] at h
  by_cases c2 : (height - 1) / width < m.window
  · rw [if_pos c2] at h; cases h
  rw [if_neg c2] at h
  dsimp only at h
  have hH : 0 < height := by cases height with | zero => simp at c1 | succ _ => exact Nat.succ_pos _
  have hW : 0 < width := by cases width with | zero => simp at c1 | succ _ => exact Nat.succ_pos _
  have hWin : m.window ≤ (height - 1) / width := Nat.le_of_not_lt c2
  cases hLim : m.limit with
  | none =>
    rw [hLim] at h
    simp only [Bool.false_eq_true, ↓reduceIte] at h
    cases h
    refine ⟨hH, hW, hWin, ?_, by simp⟩
    intro cap hC; cases hC
  | some cap =>
    rw [hLim] at h
    by_cases c3 : (decide (cap < (if m.window == (height - 1) / width then m.used else 0) + debit) &&
        decide (debit ≠ 0)) = true
    · rw [if_pos c3] at h; cases h
    rw [if_neg c3] at h
    cases h
    refine ⟨hH, hW, hWin, ?_, by simp⟩
    intro cap' hC hNe
    cases hC
    by_cases hGt : cap < (if m.window == (height - 1) / width then m.used else 0) + debit
    · exfalso; apply c3
      rw [Bool.and_eq_true, decide_eq_true_eq, decide_eq_true_eq]
      exact ⟨hGt, hNe⟩
    · exact Nat.le_of_not_lt hGt

theorem spending_afterDebit_preserves_limit {m m' : SpendingMeter} {height width debit : Nat}
    (h : m.afterDebit height width debit = Except.ok m') :
    m'.limit = m.limit := by
  rcases spending_afterDebit_ok h with ⟨_, _, _, _, rfl⟩
  rfl

/-- Every single governance transition preserves `AccountState.Valid`. -/
theorem step_preserves_valid (s s' : AccountState) (act : AccountGovernanceAction)
    (hValid : s.Valid) (hStep : step s act = Except.ok s') :
    s'.Valid := by
  cases act with
  | appointEverydayKey env op height =>
    rcases applyAppointEverydayKey_ok hStep with
      ⟨_, _, _, _, hHle, _, _, hEvTrue, _, _, rfl⟩
    have hClosed := closeTail_allClosed_of_valid hValid hHle
    refine {
      canonicalAddr := hValid.canonicalAddr
      nonEmptyRootKey := hValid.nonEmptyRootKey
      posWindowWidth := hValid.posWindowWidth
      epochsLen := by simp [closeTail_length, hValid.epochsLen]
      epochNumbers := by
        apply epochNumbers_append_singleton
        · exact epochNumbers_closeTail s.authority.epochs 1 height hValid.epochNumbers
        · simp [closeTail_length, hValid.epochsLen]; omega
      disjoint := by
        apply disjoint_append_singleton
        · exact disjoint_closeTail s.authority.epochs height hValid.disjoint
        · exact hClosed
      bounds := allBoundsBefore_closeTail_append hClosed rfl rfl
      rootSeqGeEpoch := by
        dsimp only
        have := hValid.rootSeqGeEpoch
        omega
      limitSynced := by
        by_cases h0 : s.authority.epoch = 0
        · simp [h0]
        · simp [h0, hValid.limitSynced]
      historyShape := by
        simp only [Bool.false_eq_true, ite_false]
        rw [if_neg (Nat.succ_ne_zero _)]
        refine ⟨closeTail s.authority.epochs height, _, rfl, hClosed, rfl, rfl, rfl, rfl, hEvTrue⟩
    }
  | revokeEverydayKey env acct expectedEpoch height =>
    rcases applyRevokeEverydayKey_ok hStep with
      ⟨_, _, _, _, hHle, _, _, _, _, rfl⟩
    have hClosed := closeTail_allClosed_of_valid hValid hHle
    refine {
      canonicalAddr := hValid.canonicalAddr
      nonEmptyRootKey := hValid.nonEmptyRootKey
      posWindowWidth := hValid.posWindowWidth
      epochsLen := by simp [closeTail_length, hValid.epochsLen]
      epochNumbers := epochNumbers_closeTail s.authority.epochs 1 height hValid.epochNumbers
      disjoint := disjoint_closeTail s.authority.epochs height hValid.disjoint
      bounds := by
        intro e he
        rcases hClosed e he with ⟨endH, hSup, h1, h2⟩
        refine ⟨Nat.le_trans h1 h2, ?_⟩
        intro endH' hSup'
        rw [hSup] at hSup'
        cases hSup'
        exact ⟨h1, h2⟩
      rootSeqGeEpoch := by
        dsimp only
        exact Nat.le_trans hValid.rootSeqGeEpoch (Nat.le_succ _)
      limitSynced := hValid.limitSynced
      historyShape := by simp [hClosed]
    }
  | editFastPayGuard env edit height =>
    rcases applyEditFastPayGuard_ok hStep with
      ⟨_, _, _, _, hHle, _, hEpNe0, hNotRev, _, _, keyHex, scheme, hKey, hSch, rfl⟩
    have hClosed := closeTail_allClosed_of_valid hValid hHle
    have hSchemeEv : scheme.isEveryday = true := by
      have hShape := hValid.historyShape
      rw [hNotRev] at hShape
      simp only [Bool.false_eq_true, ite_false, if_neg hEpNe0] at hShape
      rcases hShape with ⟨_, last, _, _, _, _, hSchEq, _, hEv⟩
      rw [hSch] at hSchEq
      cases hSchEq
      exact hEv
    refine {
      canonicalAddr := hValid.canonicalAddr
      nonEmptyRootKey := hValid.nonEmptyRootKey
      posWindowWidth := hValid.posWindowWidth
      epochsLen := by simp [closeTail_length, hValid.epochsLen]
      epochNumbers := by
        apply epochNumbers_append_singleton
        · exact epochNumbers_closeTail s.authority.epochs 1 height hValid.epochNumbers
        · simp [closeTail_length, hValid.epochsLen]; omega
      disjoint := by
        apply disjoint_append_singleton
        · exact disjoint_closeTail s.authority.epochs height hValid.disjoint
        · exact hClosed
      bounds := allBoundsBefore_closeTail_append hClosed rfl rfl
      rootSeqGeEpoch := by
        dsimp only
        have := hValid.rootSeqGeEpoch
        omega
      limitSynced := rfl
      historyShape := by
        rw [hNotRev]
        simp only [Bool.false_eq_true, ite_false, if_neg (Nat.succ_ne_zero _)]
        refine ⟨closeTail s.authority.epochs height, _, rfl, hClosed, rfl, hKey, hSch, rfl, hSchemeEv⟩
    }
  | checkEverydaySpend env debit height =>
    rcases applyCheckEverydaySpend_ok hStep with ⟨hHle, _, _, nextMeter, hM, rfl⟩
    have hLimEq := spending_afterDebit_preserves_limit hM
    refine {
      canonicalAddr := hValid.canonicalAddr
      nonEmptyRootKey := hValid.nonEmptyRootKey
      posWindowWidth := hValid.posWindowWidth
      epochsLen := hValid.epochsLen
      epochNumbers := hValid.epochNumbers
      disjoint := hValid.disjoint
      bounds := allBoundsBefore_mono hValid.bounds hHle
      rootSeqGeEpoch := hValid.rootSeqGeEpoch
      limitSynced := by rw [hLimEq]; exact hValid.limitSynced
      historyShape := by
        dsimp only
        have hShape := hValid.historyShape
        cases hRev : s.authority.revoked with
        | true =>
          rw [hRev] at hShape
          simp only [ite_true] at hShape ⊢
          exact ⟨allClosedBefore_mono hShape.1 hHle, hShape.2⟩
        | false =>
          rw [hRev] at hShape
          simp only [Bool.false_eq_true, ite_false] at hShape ⊢
          exact hShape
    }
  | verifyDepositWitness w debit height =>
    rcases applyVerifyDepositWitness_ok hStep with ⟨hHle, _, _, _, _, _, _, hBranch⟩
    rcases hBranch with ⟨_, _, _, _, rfl⟩ | ⟨_, _, nextMeter, hM, rfl⟩
    · refine {
        canonicalAddr := hValid.canonicalAddr
        nonEmptyRootKey := hValid.nonEmptyRootKey
        posWindowWidth := hValid.posWindowWidth
        epochsLen := hValid.epochsLen
        epochNumbers := hValid.epochNumbers
        disjoint := hValid.disjoint
        bounds := allBoundsBefore_mono hValid.bounds hHle
        rootSeqGeEpoch := hValid.rootSeqGeEpoch
        limitSynced := hValid.limitSynced
        historyShape := by
          dsimp only
          have hShape := hValid.historyShape
          cases hRev : s.authority.revoked with
          | true =>
            rw [hRev] at hShape
            simp only [ite_true] at hShape ⊢
            exact ⟨allClosedBefore_mono hShape.1 hHle, hShape.2⟩
          | false =>
            rw [hRev] at hShape
            simp only [Bool.false_eq_true, ite_false] at hShape ⊢
            exact hShape
      }
    · have hLimEq := spending_afterDebit_preserves_limit hM
      refine {
        canonicalAddr := hValid.canonicalAddr
        nonEmptyRootKey := hValid.nonEmptyRootKey
        posWindowWidth := hValid.posWindowWidth
        epochsLen := hValid.epochsLen
        epochNumbers := hValid.epochNumbers
        disjoint := hValid.disjoint
        bounds := allBoundsBefore_mono hValid.bounds hHle
        rootSeqGeEpoch := hValid.rootSeqGeEpoch
        limitSynced := by rw [hLimEq]; exact hValid.limitSynced
        historyShape := by
          dsimp only
          have hShape := hValid.historyShape
          cases hRev : s.authority.revoked with
          | true =>
            rw [hRev] at hShape
            simp only [ite_true] at hShape ⊢
            exact ⟨allClosedBefore_mono hShape.1 hHle, hShape.2⟩
          | false =>
            rw [hRev] at hShape
            simp only [Bool.false_eq_true, ite_false] at hShape ⊢
            exact hShape
      }
  | verifyDirectDeposit w height =>
    rcases applyVerifyDirectDeposit_ok hStep with ⟨hHle, _, _, _, _, _, _, rfl⟩
    refine {
      canonicalAddr := hValid.canonicalAddr
      nonEmptyRootKey := hValid.nonEmptyRootKey
      posWindowWidth := hValid.posWindowWidth
      epochsLen := hValid.epochsLen
      epochNumbers := hValid.epochNumbers
      disjoint := hValid.disjoint
      bounds := allBoundsBefore_mono hValid.bounds hHle
      rootSeqGeEpoch := by
        dsimp only
        exact Nat.le_trans hValid.rootSeqGeEpoch (Nat.le_succ _)
      limitSynced := hValid.limitSynced
      historyShape := by
        dsimp only
        have hShape := hValid.historyShape
        cases hRev : s.authority.revoked with
        | true =>
          rw [hRev] at hShape
          simp only [ite_true] at hShape ⊢
          exact ⟨allClosedBefore_mono hShape.1 hHle, hShape.2⟩
        | false =>
          rw [hRev] at hShape
          simp only [Bool.false_eq_true, ite_false] at hShape ⊢
          exact hShape
    }

/-- Every multi-step trace preserves `AccountState.Valid`. -/
theorem steps_preserves_valid (s s' : AccountState) (trace : List AccountGovernanceAction)
    (hValid : s.Valid) (hSteps : steps s trace = Except.ok s') :
    s'.Valid := by
  induction trace generalizing s with
  | nil =>
    simp only [steps] at hSteps
    cases hSteps
    exact hValid
  | cons act rest ih =>
    simp only [steps] at hSteps
    cases hOne : step s act with
    | error _ => rw [hOne] at hSteps; cases hSteps
    | ok s1 =>
      rw [hOne] at hSteps
      exact ih s1 (step_preserves_valid s s1 act hValid hOne) hSteps

/-! ## 2. Epoch Monotonicity & Strict Increase on Appointment / Rotation / Guard Edit -/

/-- No single transition ever decreases `authority.epoch`. -/
theorem epoch_monotone_step (s s' : AccountState) (act : AccountGovernanceAction)
    (hStep : step s act = Except.ok s') :
    s.authority.epoch ≤ s'.authority.epoch := by
  cases act with
  | appointEverydayKey env op height =>
    rcases applyAppointEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, rfl⟩
    exact Nat.le_succ _
  | revokeEverydayKey env acct expectedEpoch height =>
    rcases applyRevokeEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, rfl⟩
    exact Nat.le_refl _
  | editFastPayGuard env edit height =>
    rcases applyEditFastPayGuard_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, _, rfl⟩
    exact Nat.le_succ _
  | checkEverydaySpend env debit height =>
    rcases applyCheckEverydaySpend_ok hStep with ⟨_, _, _, _, _, rfl⟩
    exact Nat.le_refl _
  | verifyDepositWitness w debit height =>
    rcases applyVerifyDepositWitness_ok hStep with ⟨_, _, _, _, _, _, _, hB⟩
    rcases hB with ⟨_, _, _, _, rfl⟩ | ⟨_, _, _, _, rfl⟩ <;> exact Nat.le_refl _
  | verifyDirectDeposit w height =>
    rcases applyVerifyDirectDeposit_ok hStep with ⟨_, _, _, _, _, _, _, rfl⟩
    exact Nat.le_refl _

/-- Across any multi-step trace, `authority.epoch` never rolls back. -/
theorem epoch_monotone_steps (s s' : AccountState) (trace : List AccountGovernanceAction)
    (hSteps : steps s trace = Except.ok s') :
    s.authority.epoch ≤ s'.authority.epoch := by
  induction trace generalizing s with
  | nil =>
    simp only [steps] at hSteps; cases hSteps; exact Nat.le_refl _
  | cons act rest ih =>
    simp only [steps] at hSteps
    cases hOne : step s act with
    | error _ => rw [hOne] at hSteps; cases hSteps
    | ok s1 =>
      rw [hOne] at hSteps
      exact Nat.le_trans (epoch_monotone_step s s1 act hOne) (ih s1 hSteps)

/-- **Core Theorem 1 (`epoch_strictly_monotone`)**:
    Every everyday key appointment (initial `0 -> 1` or rotation `k -> k + 1`)
    strictly increases `authority.epoch` by exactly 1, and no subsequent trace
    can ever roll `authority.epoch` back to or below the prior epoch. -/
theorem epoch_strictly_monotone (s s' s'' : AccountState)
    (env : SignedEnvelope) (op : EverydayKeyAppointment) (height : Nat)
    (trace : List AccountGovernanceAction)
    (hApp : applyAppointEverydayKey s env op height = Except.ok s')
    (hTrace : steps s' trace = Except.ok s'') :
    s'.authority.epoch = s.authority.epoch + 1 ∧
    s.authority.epoch < s'.authority.epoch ∧
    s.authority.epoch < s''.authority.epoch := by
  rcases applyAppointEverydayKey_ok hApp with ⟨_, _, _, _, _, _, _, _, _, _, rfl⟩
  have hMono := epoch_monotone_steps _ s'' trace hTrace
  dsimp only at hMono ⊢
  exact ⟨rfl, Nat.lt_succ_self _, by omega⟩

/-- Guard policy edits also strictly advance `authority.epoch` by 1 to invalidate
    pre-edit everyday intents. -/
theorem guard_edit_epoch_strictly_monotone (s s' : AccountState)
    (env : SignedEnvelope) (edit : FastPayGuardEdit) (height : Nat)
    (hEdit : applyEditFastPayGuard s env edit height = Except.ok s') :
    s'.authority.epoch = s.authority.epoch + 1 ∧ s.authority.epoch < s'.authority.epoch := by
  rcases applyEditFastPayGuard_ok hEdit with ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, _, rfl⟩
  exact ⟨rfl, Nat.lt_succ_self _⟩

/-! ## 3. Revoked / Superseded Epoch Authorization Impossibility & Exclusivity -/

/-- **Core Theorem 2 (`revoked_epoch_cannot_authorize_tx`)**:
    A revoked everyday key, unappointed account (`epoch = 0`), or superseded
    epoch (`env.claimedEpoch ≠ s.authority.epoch`) can NEVER authorize an
    everyday consensus transaction (`canAuthorizeEverydayTx = false` and
    `applyCheckEverydaySpend` fails closed). -/
theorem revoked_epoch_cannot_authorize_tx (s : AccountState) (env : SignedEnvelope)
    (debit height : Nat)
    (hBad : s.authority.revoked = true ∨ s.authority.epoch = 0 ∨ env.claimedEpoch ≠ s.authority.epoch) :
    canAuthorizeEverydayTx s env height = false ∧
    ∃ err, applyCheckEverydaySpend s env debit height = Except.error err := by
  have hFalse : canAuthorizeEverydayTx s env height = false := by
    unfold canAuthorizeEverydayTx
    rcases hBad with hRev | hZero | hNe
    · simp [hRev]
    · simp [hZero]
    · have hBeq : (env.claimedEpoch == s.authority.epoch) = false := beq_false_of_ne hNe
      simp [hBeq]
  refine ⟨hFalse, ?_⟩
  unfold applyCheckEverydaySpend
  by_cases hH : height < s.lastHeight
  · exact ⟨"height_regression", by simp [hH]⟩
  · exact ⟨"everyday_auth_failed", by simp [hH, hFalse]⟩

/-- Once an everyday key is rotated (from `s` to `s'`), the superseded epoch
    (and every earlier epoch `≤ s.authority.epoch`) is permanently unable to
    authorize any everyday transaction in `s'` or ANY future reachable state `s''`. -/
theorem superseded_epoch_permanently_invalid (s s' s'' : AccountState)
    (envRot envTx : SignedEnvelope) (op : EverydayKeyAppointment)
    (rotHeight txHeight debit : Nat) (trace : List AccountGovernanceAction)
    (hRot : applyAppointEverydayKey s envRot op rotHeight = Except.ok s')
    (hTrace : steps s' trace = Except.ok s'')
    (hOldEpoch : envTx.claimedEpoch ≤ s.authority.epoch) :
    canAuthorizeEverydayTx s'' envTx txHeight = false ∧
    ∃ err, applyCheckEverydaySpend s'' envTx debit txHeight = Except.error err := by
  have hLt := (epoch_strictly_monotone s s' s'' envRot op rotHeight trace hRot hTrace).2.2
  exact revoked_epoch_cannot_authorize_tx s'' envTx debit txHeight (Or.inr (Or.inr (by omega)))

/-- Revocation and rotation are mutually exclusive on the same root sequence:
    if a revocation succeeds at `envRev.claimedSequence`, no appointment using
    the same sequence can succeed afterward; moreover, revocation leaves
    `revoked = true, activeEverydayKey = none`. -/
theorem revocation_and_rotation_mutually_exclusive (s sRev : AccountState)
    (envRev envApp : SignedEnvelope) (acct : RootAddress) (expectedEpoch h1 h2 : Nat)
    (op : EverydayKeyAppointment)
    (hRev : applyRevokeEverydayKey s envRev acct expectedEpoch h1 = Except.ok sRev)
    (hSameSeq : envApp.claimedSequence = envRev.claimedSequence) :
    sRev.authority.revoked = true ∧
    sRev.authority.activeEverydayKey = none ∧
    ∃ err, applyAppointEverydayKey sRev envApp op h2 = Except.error err := by
  rcases applyRevokeEverydayKey_ok hRev with ⟨_, _, _, hSeqRev, _, _, _, _, _, rfl⟩
  refine ⟨rfl, rfl, ?_⟩
  cases hRes : applyAppointEverydayKey _ envApp op h2 with
  | error e => exact ⟨e, rfl⟩
  | ok s3 =>
    rcases applyAppointEverydayKey_ok hRes with ⟨_, _, _, hSeqApp, _, _, _, _, _, _, _⟩
    dsimp only at hSeqApp
    omega

/-! ## 4. Single Active Everyday Key Per Account -/

/-- **Core Theorem 3 (`single_active_everyday_key_per_account`)**:
    In every valid account state `s`, at ANY block height `h`, at most one
    everyday key epoch in `s.authority.epochs` contains `h`, and at most one
    epoch in the account history is currently open (un-superseded). -/
theorem single_active_everyday_key_per_account (s : AccountState) (h : Nat)
    (hValid : s.Valid) :
    (activeEpochsAt s.authority.epochs h).length ≤ 1 ∧
    (openEpochs s.authority.epochs).length ≤ 1 := by
  refine ⟨disjoint_activeEpochsAt_le_one s.authority.epochs h hValid.disjoint, ?_⟩
  have hShape := hValid.historyShape
  cases hRev : s.authority.revoked with
  | true =>
    rw [hRev] at hShape
    simp only [ite_true] at hShape
    rw [allClosed_openEpochs_nil s.authority.epochs s.lastHeight hShape.1]
    simp
  | false =>
    rw [hRev] at hShape
    simp only [Bool.false_eq_true, ite_false] at hShape
    by_cases hEp0 : s.authority.epoch = 0
    · rw [if_pos hEp0] at hShape
      rw [hShape.1]
      simp [openEpochs]
    · rw [if_neg hEp0] at hShape
      rcases hShape with ⟨init, last, hEq, hInitClosed, hLastNone, _, _, _, _⟩
      rw [hEq, openEpochs_append_singleton_open init last last.activeFromHeight hInitClosed hLastNone]
      simp

/-! ## 5. Root-Only Authority for Appointment, Rotation, Guard Edits, and Revocation -/

/-- **Core Theorem 4 (`appoint_requires_valid_root_signature_and_consent`)**:
    Every successful everyday key appointment or rotation MUST be signed by
    the account's offline `SLH-DSA-SHA2-256s` root key, carry valid everyday-key
    consent, bind an independent everyday key (`≠ rootPublicKeyHex`), and match
    the exact current epoch. -/
theorem appoint_requires_valid_root_signature_and_consent (s s' : AccountState)
    (env : SignedEnvelope) (op : EverydayKeyAppointment) (height : Nat)
    (hApp : applyAppointEverydayKey s env op height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true ∧
    op.consentValid = true ∧
    op.everydayPublicKeyHex ≠ s.authority.rootPublicKeyHex ∧
    op.epoch = s.authority.epoch := by
  rcases applyAppointEverydayKey_ok hApp with
    ⟨hSch, hKey, hSig, _, _, _, hEp, _, hIndep, hCon, _⟩
  exact ⟨hSch, hKey, hSig, hCon, hIndep, hEp⟩

/-- Corollary: an everyday key (`ML-DSA-87` or `SLH-DSA-SHAKE-256s`) can NEVER
    self-appoint or self-rotate. -/
theorem everyday_key_cannot_self_appoint (s : AccountState)
    (env : SignedEnvelope) (op : EverydayKeyAppointment) (height : Nat)
    (hEv : env.signerScheme.isEveryday = true) :
    ∃ err, applyAppointEverydayKey s env op height = Except.error err := by
  have hNeRoot : env.signerScheme ≠ .slhDsaSha2_256s := by
    intro hEq; rw [hEq] at hEv; cases hEv
  have hBad : (env.signerScheme != .slhDsaSha2_256s) = true := bne_iff_ne.mpr hNeRoot
  refine ⟨"bad_root_scheme", ?_⟩
  simp [applyAppointEverydayKey, verifyRootEnvelope, hBad]

/-- **Core Theorem 5 (`fastpay_guard_edit_requires_root_authority`)**:
    Modifying `FastPayGuard` or its spending cap MUST be authorized by a valid
    `SLH-DSA-SHA2-256s` root signature matching `rootPublicKeyHex`, and must
    change either `guard.enabled` or `spending.limit`. -/
theorem fastpay_guard_edit_requires_root_authority (s s' : AccountState)
    (env : SignedEnvelope) (edit : FastPayGuardEdit) (height : Nat)
    (hEdit : applyEditFastPayGuard s env edit height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true ∧
    (s.authority.guard.enabled ≠ edit.enabled ∨
      s.authority.spending.limit ≠ edit.effectiveLimit) := by
  rcases applyEditFastPayGuard_ok hEdit with
    ⟨hSch, hKey, hSig, _, _, _, _, _, _, hDiff, _, _, _, _, _⟩
  exact ⟨hSch, hKey, hSig, hDiff⟩

/-- Corollary: an everyday key (`ML-DSA-87` or `SLH-DSA-SHAKE-256s`) can NEVER
    weaken, disable, or edit its own `FastPayGuard` or spending cap. -/
theorem everyday_key_cannot_edit_fastpay_guard (s : AccountState)
    (env : SignedEnvelope) (edit : FastPayGuardEdit) (height : Nat)
    (hEv : env.signerScheme.isEveryday = true) :
    ∃ err, applyEditFastPayGuard s env edit height = Except.error err := by
  have hNeRoot : env.signerScheme ≠ .slhDsaSha2_256s := by
    intro hEq; rw [hEq] at hEv; cases hEv
  have hBad : (env.signerScheme != .slhDsaSha2_256s) = true := bne_iff_ne.mpr hNeRoot
  refine ⟨"bad_root_scheme", ?_⟩
  simp [applyEditFastPayGuard, verifyRootEnvelope, hBad]

/-- Revoking an everyday key also requires a valid `SLH-DSA-SHA2-256s` root signature. -/
theorem revoke_requires_root_authority (s s' : AccountState)
    (env : SignedEnvelope) (acct : RootAddress) (expectedEpoch height : Nat)
    (hRev : applyRevokeEverydayKey s env acct expectedEpoch height = Except.ok s') :
    env.signerScheme = .slhDsaSha2_256s ∧
    env.signerKeyHex = s.authority.rootPublicKeyHex ∧
    env.signatureValid = true := by
  rcases applyRevokeEverydayKey_ok hRev with ⟨hSch, hKey, hSig, _, _, _, _, _, _, _⟩
  exact ⟨hSch, hKey, hSig⟩

/-- Enabling `FastPayGuard` with `limit = none` defaults fail-closed to a zero
    everyday spending cap (`some 0`); disabling clears the cap to `none`. -/
theorem fastpay_guard_edit_effective_limit_spec (edit : FastPayGuardEdit) :
    (edit.enabled = true ∧ edit.limit = none → edit.effectiveLimit = some 0) ∧
    (edit.enabled = false → edit.effectiveLimit = none) := by
  constructor
  · rintro ⟨hEn, hLim⟩
    simp [FastPayGuardEdit.effectiveLimit, hEn, hLim]
  · intro hDis
    simp [FastPayGuardEdit.effectiveLimit, hDis]

/-! ## 6. `SpendingMeter` Window Cap & Monotonicity -/

/-- **Core Theorem 6 (`spending_meter_enforces_window_cap`)**:
    Whenever `SpendingMeter.afterDebit` succeeds with a configured limit
    `m.limit = some cap`, every positive debit (`debit > 0`) guarantees that
    cumulative spend in the active window never exceeds `cap` (`m'.used ≤ cap`),
    and if `m.used ≤ cap` held beforehand, `m'.used ≤ cap` holds for ALL debits
    (including `debit = 0`). -/
theorem spending_meter_enforces_window_cap (m m' : SpendingMeter)
    (height width debit cap : Nat)
    (hLim : m.limit = some cap)
    (hOk : m.afterDebit height width debit = Except.ok m') :
    (debit > 0 → m'.used ≤ cap) ∧
    (m.used ≤ cap → m'.used ≤ cap) ∧
    m'.limit = some cap := by
  rcases spending_afterDebit_ok hOk with ⟨_, _, _, hCap, rfl⟩
  refine ⟨?_, ?_, hLim⟩
  · intro hPos
    exact hCap cap hLim (Nat.ne_of_gt hPos)
  · intro hPriorLe
    by_cases hZero : debit = 0
    · subst hZero
      dsimp only
      by_cases hSame : m.window = (height - 1) / width
      · simp [hSame, hPriorLe]
      · have hB : (m.window == (height - 1) / width) = false := beq_false_of_ne hSame
        simp [hB]
    · exact hCap cap hLim hZero

/-- `SpendingMeter.afterDebit` preserves window monotonicity (`m.window ≤ m'.window`)
    and requires strictly positive height and window width. -/
theorem spending_meter_window_monotone (m m' : SpendingMeter) (height width debit : Nat)
    (hOk : m.afterDebit height width debit = Except.ok m') :
    0 < height ∧ 0 < width ∧ m.window ≤ m'.window ∧ m'.window = (height - 1) / width := by
  rcases spending_afterDebit_ok hOk with ⟨hH, hW, hWin, _, rfl⟩
  exact ⟨hH, hW, hWin, rfl⟩

/-- Zero height, zero width, or a height belonging to an earlier window always fails closed. -/
theorem spending_meter_rejects_invalid_height_or_rollback (m : SpendingMeter)
    (height width debit : Nat)
    (hBad : height = 0 ∨ width = 0 ∨ (height - 1) / width < m.window) :
    m.afterDebit height width debit = Except.error "bad_guard_height" := by
  unfold SpendingMeter.afterDebit
  rcases hBad with rfl | rfl | hBack
  · simp
  · simp
  · by_cases hZ : (height == 0 || width == 0) = true
    · simp [hZ]
    · simp [hZ, hBack]

/-- Crossing into a strictly newer window resets prior cumulative spend to 0,
    so `m'.used = debit`. -/
theorem spending_meter_resets_on_new_window (m m' : SpendingMeter) (height width debit : Nat)
    (hNew : m.window < (height - 1) / width)
    (hOk : m.afterDebit height width debit = Except.ok m') :
    m'.window = (height - 1) / width ∧ m'.used = debit := by
  rcases spending_afterDebit_ok hOk with ⟨_, _, _, _, rfl⟩
  have hNe : (m.window == (height - 1) / width) = false := beq_false_of_ne (Nat.ne_of_lt hNew)
  simp [hNe]

/-- A zero-debit credit/action at a valid non-decreasing window is never blocked
    by `guard_limit_exceeded` (even when `limit = some 0`). -/
theorem spending_meter_zero_debit_allowed (m : SpendingMeter) (height width : Nat)
    (hPosH : 0 < height) (hPosW : 0 < width)
    (hWin : m.window ≤ (height - 1) / width) :
    ∃ m', m.afterDebit height width 0 = Except.ok m' := by
  unfold SpendingMeter.afterDebit
  have h1 : (height == 0 || width == 0) = false := by
    have hH : (height == 0) = false := beq_false_of_ne (Nat.ne_of_gt hPosH)
    have hW : (width == 0) = false := beq_false_of_ne (Nat.ne_of_gt hPosW)
    simp [hH, hW]
  have h2 : ¬ ((height - 1) / width < m.window) := Nat.not_lt.mpr hWin
  simp only [h1, Bool.false_eq_true, ↓reduceIte, h2]
  let m' : SpendingMeter := {
    limit := m.limit
    window := (height - 1) / width
    used := (if m.window == (height - 1) / width then m.used else 0) + 0
  }
  refine ⟨m', ?_⟩
  cases hLim : m.limit <;> simp [m', hLim]

/-- End-to-end state-machine cap theorem: any accepted `checkEverydaySpend`
    with `debit > 0` under a configured cap `some cap` preserves `used ≤ cap`. -/
theorem checkEverydaySpend_enforces_window_cap (s s' : AccountState)
    (env : SignedEnvelope) (debit height cap : Nat)
    (hLim : s.authority.spending.limit = some cap)
    (hDebit : debit > 0)
    (hSpend : applyCheckEverydaySpend s env debit height = Except.ok s') :
    s'.authority.spending.used ≤ cap ∧ s.authority.spending.window ≤ s'.authority.spending.window := by
  rcases applyCheckEverydaySpend_ok hSpend with ⟨_, _, _, nextMeter, hM, rfl⟩
  have hCap := (spending_meter_enforces_window_cap s.authority.spending nextMeter height s.windowWidth debit cap hLim hM).1 hDebit
  have hWin := (spending_meter_window_monotone s.authority.spending nextMeter height s.windowWidth debit hM).2.2.1
  exact ⟨hCap, hWin⟩

/-! ## 7. R1 Wrap-Boundary Guard (`DepositWitness`) & Direct Deposit Exclusivity -/

/-- **Core Theorem 7 (`guarded_deposit_requires_root_witness`)**:
    When `FastPayGuard` is enabled on an account (`s.authority.guard.enabled = true`),
    `verifyDepositWitness` (`OwnedDeposit`) succeeds ONLY IF the witness carries
    a valid `SLH-DSA-SHA2-256s` root cosignature tail matching `rootPublicKeyHex`
    alongside a valid active everyday key signature at the current epoch. -/
theorem guarded_deposit_requires_root_witness (s s' : AccountState)
    (w : DepositWitness) (debit height : Nat)
    (hGuarded : s.authority.guard.enabled = true)
    (hOk : applyVerifyDepositWitness s w debit height = Except.ok s') :
    w.rootTailPresent = true ∧
    w.rootKeyHex = s.authority.rootPublicKeyHex ∧
    w.rootSigValid = true ∧
    w.everydaySigValid = true ∧
    w.epoch = s.authority.epoch := by
  rcases applyVerifyDepositWitness_ok hOk with ⟨_, _, _, _, hEp, hEvSig, _, hBranch⟩
  rcases hBranch with ⟨_, hTail, hRKey, hRSig, _⟩ | ⟨hFalse, _, _, _, _⟩
  · exact ⟨hTail, hRKey, hRSig, hEvSig, hEp⟩
  · rw [hGuarded] at hFalse; cases hFalse

/-- Fail-closed contrapositive: on a guarded account, any `OwnedDeposit` missing
    the root tail or carrying an invalid root signature is unconditionally rejected. -/
theorem guarded_deposit_without_root_fails_closed (s : AccountState)
    (w : DepositWitness) (debit height : Nat)
    (hGuarded : s.authority.guard.enabled = true)
    (hMissing : w.rootTailPresent = false ∨ w.rootSigValid = false ∨
      w.rootKeyHex ≠ s.authority.rootPublicKeyHex) :
    ∃ err, applyVerifyDepositWitness s w debit height = Except.error err := by
  cases hRes : applyVerifyDepositWitness s w debit height with
  | error e => exact ⟨e, rfl⟩
  | ok s' =>
    have hReq := guarded_deposit_requires_root_witness s s' w debit height hGuarded hRes
    rcases hMissing with hT | hSig | hKey
    · rw [hReq.1] at hT; cases hT
    · rw [hReq.2.2.1] at hSig; cases hSig
    · exact absurd hReq.2.1 hKey

/-- On an unguarded account, attaching a spurious root tail to `OwnedDeposit` is rejected. -/
theorem unguarded_deposit_rejects_spurious_root_tail (s : AccountState)
    (w : DepositWitness) (debit height : Nat)
    (hUnguarded : s.authority.guard.enabled = false)
    (hTail : w.rootTailPresent = true) :
    ∃ err, applyVerifyDepositWitness s w debit height = Except.error err := by
  cases hRes : applyVerifyDepositWitness s w debit height with
  | error e => exact ⟨e, rfl⟩
  | ok s' =>
    rcases applyVerifyDepositWitness_ok hRes with ⟨_, _, _, _, _, _, _, hBranch⟩
    rcases hBranch with ⟨hTrue, _, _, _, _⟩ | ⟨_, hTailFalse, _, _, _⟩
    · rw [hUnguarded] at hTrue; cases hTrue
    · rw [hTail] at hTailFalse; cases hTailFalse

/-- Direct ordered deposit exclusivity (`crates/execution/src/deposit_authority.rs`):
    at any height, dual everyday+root deposits (`mode = .dual`) succeed only
    when account recovery is NOT required, while root-only recovery deposits
    (`mode = .rootOnly`) succeed only when account recovery IS required. -/
theorem deposit_witness_dual_vs_recovery_exclusive (s s1 s2 : AccountState)
    (wDual wRoot : DirectDepositWitness) (height : Nat)
    (hDualMode : wDual.mode = .dual)
    (hRootMode : wRoot.mode = .rootOnly)
    (hDualOk : applyVerifyDirectDeposit s wDual height = Except.ok s1)
    (hRootOk : applyVerifyDirectDeposit s wRoot height = Except.ok s2) :
    False := by
  rcases applyVerifyDirectDeposit_ok hDualOk with ⟨_, _, _, _, _, _, hM1, _⟩
  rcases applyVerifyDirectDeposit_ok hRootOk with ⟨_, _, _, _, _, _, hM2, _⟩
  rcases hM1 with ⟨_, hNotRec⟩ | ⟨hContra, _⟩
  · rcases hM2 with ⟨hContra2, _⟩ | ⟨_, hRec⟩
    · rw [hRootMode] at hContra2; cases hContra2
    · rw [hNotRec] at hRec; cases hRec
  · rw [hDualMode] at hContra; cases hContra

/-! ## 8. Sequence Monotonicity & Replay Impossibility -/

/-- No single step ever decreases `rootSequence` or `everydaySequence`. -/
theorem sequences_monotone_step (s s' : AccountState) (act : AccountGovernanceAction)
    (hStep : step s act = Except.ok s') :
    s.authority.rootSequence ≤ s'.authority.rootSequence ∧
    s.authority.everydaySequence ≤ s'.authority.everydaySequence := by
  cases act with
  | appointEverydayKey env op height =>
    rcases applyAppointEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨Nat.le_succ _, Nat.le_refl _⟩
  | revokeEverydayKey env acct expectedEpoch height =>
    rcases applyRevokeEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨Nat.le_succ _, Nat.le_refl _⟩
  | editFastPayGuard env edit height =>
    rcases applyEditFastPayGuard_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨Nat.le_succ _, Nat.le_refl _⟩
  | checkEverydaySpend env debit height =>
    rcases applyCheckEverydaySpend_ok hStep with ⟨_, _, _, _, _, rfl⟩
    exact ⟨Nat.le_refl _, Nat.le_succ _⟩
  | verifyDepositWitness w debit height =>
    rcases applyVerifyDepositWitness_ok hStep with ⟨_, _, _, _, _, _, _, hB⟩
    rcases hB with ⟨_, _, _, _, rfl⟩ | ⟨_, _, _, _, rfl⟩ <;> exact ⟨Nat.le_refl _, Nat.le_succ _⟩
  | verifyDirectDeposit w height =>
    rcases applyVerifyDirectDeposit_ok hStep with ⟨_, _, _, _, _, _, _, rfl⟩
    exact ⟨Nat.le_succ _, Nat.le_refl _⟩

/-- Across any multi-step trace, both `rootSequence` and `everydaySequence` are monotone. -/
theorem sequences_monotone_steps (s s' : AccountState) (trace : List AccountGovernanceAction)
    (hSteps : steps s trace = Except.ok s') :
    s.authority.rootSequence ≤ s'.authority.rootSequence ∧
    s.authority.everydaySequence ≤ s'.authority.everydaySequence := by
  induction trace generalizing s with
  | nil =>
    simp only [steps] at hSteps; cases hSteps
    exact ⟨Nat.le_refl _, Nat.le_refl _⟩
  | cons act rest ih =>
    simp only [steps] at hSteps
    cases hOne : step s act with
    | error _ => rw [hOne] at hSteps; cases hSteps
    | ok s1 =>
      rw [hOne] at hSteps
      have h1 := sequences_monotone_step s s1 act hOne
      have h2 := ih s1 hSteps
      exact ⟨Nat.le_trans h1.1 h2.1, Nat.le_trans h1.2 h2.2⟩

/-- **Core Theorem 8 (`sequence_monotonicity_prevents_replay`)**:
    Once ANY governance or spend/deposit action `act` succeeds from state `s` to `s'`,
    replaying `act` in `s'` or in ANY subsequent reachable state `s''`
    (`steps s' trace = Except.ok s''`) unconditionally fails closed. -/
theorem sequence_monotonicity_prevents_replay (s s' s'' : AccountState)
    (act : AccountGovernanceAction) (trace : List AccountGovernanceAction)
    (hFirst : step s act = Except.ok s')
    (hTrace : steps s' trace = Except.ok s'') :
    ∃ err, step s'' act = Except.error err := by
  have hMono := sequences_monotone_steps s' s'' trace hTrace
  cases act with
  | appointEverydayKey env op height =>
    rcases applyAppointEverydayKey_ok hFirst with ⟨_, _, _, hSeq1, _, _, _, _, _, _, rfl⟩
    dsimp only at hMono
    cases hReplay : step s'' (.appointEverydayKey env op height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyAppointEverydayKey_ok hReplay with ⟨_, _, _, hSeq2, _, _, _, _, _, _, _⟩
      omega
  | revokeEverydayKey env acct expectedEpoch height =>
    rcases applyRevokeEverydayKey_ok hFirst with ⟨_, _, _, hSeq1, _, _, _, _, _, rfl⟩
    dsimp only at hMono
    cases hReplay : step s'' (.revokeEverydayKey env acct expectedEpoch height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyRevokeEverydayKey_ok hReplay with ⟨_, _, _, hSeq2, _, _, _, _, _, _⟩
      omega
  | editFastPayGuard env edit height =>
    rcases applyEditFastPayGuard_ok hFirst with ⟨_, _, _, hSeq1, _, _, _, _, _, _, _, _, _, _, rfl⟩
    dsimp only at hMono
    cases hReplay : step s'' (.editFastPayGuard env edit height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyEditFastPayGuard_ok hReplay with ⟨_, _, _, hSeq2, _, _, _, _, _, _, _, _, _, _, _⟩
      omega
  | checkEverydaySpend env debit height =>
    rcases applyCheckEverydaySpend_ok hFirst with ⟨_, _, hSeq1, _, _, rfl⟩
    dsimp only at hMono
    cases hReplay : step s'' (.checkEverydaySpend env debit height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyCheckEverydaySpend_ok hReplay with ⟨_, _, hSeq2, _, _, _⟩
      omega
  | verifyDepositWitness w debit height =>
    rcases applyVerifyDepositWitness_ok hFirst with ⟨_, _, _, _, _, _, hSeq1, hB⟩
    have hEvSeq : w.sequence = s'.authority.everydaySequence := by
      rcases hB with ⟨_, _, _, _, rfl⟩ | ⟨_, _, _, _, rfl⟩ <;> exact hSeq1
    cases hReplay : step s'' (.verifyDepositWitness w debit height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyVerifyDepositWitness_ok hReplay with ⟨_, _, _, _, _, _, hSeq2, _⟩
      omega
  | verifyDirectDeposit w height =>
    rcases applyVerifyDirectDeposit_ok hFirst with ⟨_, _, _, _, hSeq1, _, _, rfl⟩
    dsimp only at hMono
    cases hReplay : step s'' (.verifyDirectDeposit w height) with
    | error e => exact ⟨e, rfl⟩
    | ok s3 =>
      rcases applyVerifyDirectDeposit_ok hReplay with ⟨_, _, _, _, hSeq2, _, _, _⟩
      omega

/-! ## 9. Root Address & Root Public Key Binding Immutability -/

/-- Single-step immutability of the account's `RootAddress` and `rootPublicKeyHex`. -/
theorem root_address_binding_immutable_step (s s' : AccountState)
    (act : AccountGovernanceAction)
    (hStep : step s act = Except.ok s') :
    s'.address = s.address ∧
    s'.authority.rootPublicKeyHex = s.authority.rootPublicKeyHex := by
  cases act with
  | appointEverydayKey env op height =>
    rcases applyAppointEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨rfl, rfl⟩
  | revokeEverydayKey env acct expectedEpoch height =>
    rcases applyRevokeEverydayKey_ok hStep with ⟨_, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨rfl, rfl⟩
  | editFastPayGuard env edit height =>
    rcases applyEditFastPayGuard_ok hStep with ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, _, rfl⟩
    exact ⟨rfl, rfl⟩
  | checkEverydaySpend env debit height =>
    rcases applyCheckEverydaySpend_ok hStep with ⟨_, _, _, _, _, rfl⟩
    exact ⟨rfl, rfl⟩
  | verifyDepositWitness w debit height =>
    rcases applyVerifyDepositWitness_ok hStep with ⟨_, _, _, _, _, _, _, hB⟩
    rcases hB with ⟨_, _, _, _, rfl⟩ | ⟨_, _, _, _, rfl⟩ <;> exact ⟨rfl, rfl⟩
  | verifyDirectDeposit w height =>
    rcases applyVerifyDirectDeposit_ok hStep with ⟨_, _, _, _, _, _, _, rfl⟩
    exact ⟨rfl, rfl⟩

/-- **Core Theorem 9 (`root_address_binding_immutable`)**:
    No sequence of appointments, rotations, revocations, guard edits, everyday
    spends, or deposits can ever alter an account's canonical `RootAddress`
    or its bound `SLH-DSA-SHA2-256s` root public key. -/
theorem root_address_binding_immutable (s s' : AccountState)
    (trace : List AccountGovernanceAction)
    (hSteps : steps s trace = Except.ok s') :
    s'.address = s.address ∧
    s'.authority.rootPublicKeyHex = s.authority.rootPublicKeyHex := by
  induction trace generalizing s with
  | nil =>
    simp only [steps] at hSteps; cases hSteps; exact ⟨rfl, rfl⟩
  | cons act rest ih =>
    simp only [steps] at hSteps
    cases hOne : step s act with
    | error _ => rw [hOne] at hSteps; cases hSteps
    | ok s1 =>
      rw [hOne] at hSteps
      have h1 := root_address_binding_immutable_step s s1 act hOne
      have h2 := ih s1 hSteps
      exact ⟨Eq.trans h2.1 h1.1, Eq.trans h2.2 h1.2⟩

end AccountGovV1
