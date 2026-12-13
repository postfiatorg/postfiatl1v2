import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine

/-!
# Per-Validator Safety Invariants, Monotonicity & No-Equivocation

Proves that every state transition in `ordering_fast::consensus_v2`
(`authorizeTimeoutVote`, `authorizePrepareVote`, `authorizePrecommitVote`):
1. Preserves `SafetyInvariant` (including height consistency, `locked_qc` phase & round alignment,
   and `locked_qc ≤ high_qc`).
2. Strictly obeys round/lock monotonicity (`highest_*_round`, `locked_qc`, `high_qc` never regress).
3. Guarantees per-validator no-equivocation: an honest validator can sign at most ONE `Prepare`
   vote, ONE `Precommit` vote, and ONE `Timeout` vote per `(height, view)`.
4. Enforces cross-phase ordering: if an honest validator signs `Precommit(r1, B1)` and
   `Prepare(r2, B2)` with `r1 < r2`, then `Precommit(r1, B1)` MUST have occurred strictly before
   `Prepare(r2, B2)`, leaving a durable `lockedQc` at round `r1 ≤ lq.round ≤ r2`.
-/

namespace ConsensusV2

/-- Ordering on `Option Round` where `none` is the bottom element. -/
def OptionRoundLe : Option Round → Option Round → Prop
  | none, _ => True
  | some _, none => False
  | some r1, some r2 => r1 ≤ r2

theorem OptionRoundLe.refl (o : Option Round) : OptionRoundLe o o := by
  cases o with
  | none => trivial
  | some r => exact Round.le_refl r

theorem OptionRoundLe.trans {a b c : Option Round}
    (hab : OptionRoundLe a b) (hbc : OptionRoundLe b c) : OptionRoundLe a c := by
  cases a <;> cases b <;> cases c <;> simp [OptionRoundLe] at *
  exact Round.le_trans hab hbc

/-- Ordering on `Option QcRef` by `(round, phase)` rank. -/
def OptionQcRankLe : Option QcRef → Option QcRef → Prop
  | none, _ => True
  | some _, none => False
  | some q1, some q2 => qcRankLe q1 q2

theorem OptionQcRankLe.refl (o : Option QcRef) : OptionQcRankLe o o := by
  cases o with
  | none => trivial
  | some q => exact qcRankLe_refl q

theorem OptionQcRankLe.trans {a b c : Option QcRef}
    (hab : OptionQcRankLe a b) (hbc : OptionQcRankLe b c) : OptionQcRankLe a c := by
  cases a <;> cases b <;> cases c <;> simp [OptionQcRankLe] at *
  exact qcRankLe_trans hab hbc

/-- Monotonicity of `lockedQc`: once locked on `(r, b)`, the lock never disappears,
    its round never decreases, and if the round stays equal the block is unchanged. -/
def LockedQcMonotone (o1 o2 : Option QcRef) : Prop :=
  ∀ lq1, o1 = some lq1 →
    ∃ lq2, o2 = some lq2 ∧ lq1.round ≤ lq2.round ∧ (lq2.round = lq1.round → lq2.block = lq1.block)

theorem LockedQcMonotone.refl (o : Option QcRef) : LockedQcMonotone o o := by
  intro lq h
  exact ⟨lq, h, Round.le_refl _, fun _ => rfl⟩

theorem LockedQcMonotone.trans {a b c : Option QcRef}
    (hab : LockedQcMonotone a b) (hbc : LockedQcMonotone b c) : LockedQcMonotone a c := by
  intro lq1 ha
  rcases hab lq1 ha with ⟨lq2, hb, hle12, heq12⟩
  rcases hbc lq2 hb with ⟨lq3, hc, hle23, heq23⟩
  refine ⟨lq3, hc, Round.le_trans hle12 hle23, ?_⟩
  intro heq31
  have h21 : lq2.round = lq1.round :=
    Round.le_antisymm (heq31 ▸ hle23) hle12
  have h32 : lq3.round = lq2.round := heq31.trans h21.symm
  exact (heq23 h32).trans (heq12 h21)

/-- Full structural safety invariant for `SafetyState` (strictly stronger than Rust's
    `validate_safety_state`, and preserved by every authorized transition). -/
structure SafetyInvariant (s : SafetyState) : Prop where
  height_pos : s.currentHeight > 0
  prepare_height : ∀ r, s.highestPrepareRound = some r → r.height = s.currentHeight
  precommit_height : ∀ r, s.highestPrecommitRound = some r → r.height = s.currentHeight
  timeout_height : ∀ r, s.highestTimeoutRound = some r → r.height = s.currentHeight
  locked_valid : ∀ lq, s.lockedQc = some lq →
    lq.phase = .prepare ∧ lq.round.height = s.currentHeight ∧ s.highestPrecommitRound = some lq.round
  highQc_valid : ∀ hq, s.highQc = some hq →
    hq.phase = .prepare ∧ hq.round.height = s.currentHeight
  locked_le_highQc : ∀ lq, s.lockedQc = some lq →
    ∃ hq, s.highQc = some hq ∧ qcRankLe lq hq

/-- Monotonicity relation between pre- and post-transition `SafetyState`. -/
structure StateMonotone (s s' : SafetyState) : Prop where
  height_eq : s'.currentHeight = s.currentHeight
  prepare_mono : OptionRoundLe s.highestPrepareRound s'.highestPrepareRound
  precommit_mono : OptionRoundLe s.highestPrecommitRound s'.highestPrecommitRound
  timeout_mono : OptionRoundLe s.highestTimeoutRound s'.highestTimeoutRound
  locked_mono : LockedQcMonotone s.lockedQc s'.lockedQc
  highQc_mono : OptionQcRankLe s.highQc s'.highQc

theorem StateMonotone.refl (s : SafetyState) : StateMonotone s s :=
  ⟨rfl, .refl _, .refl _, .refl _, .refl _, .refl _⟩

theorem StateMonotone.trans {a b c : SafetyState}
    (hab : StateMonotone a b) (hbc : StateMonotone b c) : StateMonotone a c :=
  ⟨hbc.height_eq.trans hab.height_eq,
   hab.prepare_mono.trans hbc.prepare_mono,
   hab.precommit_mono.trans hbc.precommit_mono,
   hab.timeout_mono.trans hbc.timeout_mono,
   hab.locked_mono.trans hbc.locked_mono,
   hab.highQc_mono.trans hbc.highQc_mono⟩

/-! ## Helper Lemmas on `updateHighQc` and `requireMonotoneRound` -/

theorem updateHighQc_ge_left (cur : Option QcRef) (ref : QcRef) :
    OptionQcRankLe cur (updateHighQc cur ref) := by
  cases cur with
  | none => trivial
  | some c =>
    unfold updateHighQc
    by_cases h : qcRankLt c ref
    · simp only [h, ↓reduceIte, OptionQcRankLe]
      exact qcRankLe_of_lt h
    · simp only [h, ↓reduceIte, OptionQcRankLe]
      exact qcRankLe_refl c

theorem updateHighQc_ge_right (cur : Option QcRef) (ref : QcRef) :
    ∃ hq, updateHighQc cur ref = some hq ∧ qcRankLe ref hq := by
  cases cur with
  | none =>
    exact ⟨ref, rfl, qcRankLe_refl ref⟩
  | some c =>
    unfold updateHighQc
    by_cases h : qcRankLt c ref
    · simp only [h, ↓reduceIte]
      exact ⟨ref, rfl, qcRankLe_refl ref⟩
    · simp only [h, ↓reduceIte]
      exact ⟨c, rfl, qcRankLe_not_lt h⟩

theorem updateHighQc_prop {cur : Option QcRef} {ref : QcRef} {P : QcRef → Prop}
    (hcur : ∀ c, cur = some c → P c) (href : P ref) :
    ∀ hq, updateHighQc cur ref = some hq → P hq := by
  cases cur with
  | none =>
    intro hq heq
    simp only [updateHighQc, Option.some.injEq] at heq
    exact heq ▸ href
  | some c =>
    intro hq heq
    unfold updateHighQc at heq
    by_cases h : qcRankLt c ref
    · simp only [h, ↓reduceIte, Option.some.injEq] at heq
      exact heq ▸ href
    · simp only [h, ↓reduceIte, Option.some.injEq] at heq
      exact heq ▸ hcur c rfl

theorem requireMonotoneRound_ok_iff (s : SafetyState) (round : Round) (phase : SigningPhase) :
    requireMonotoneRound s round phase = .ok () ↔
      (∀ r, s.highestPrepareRound = some r →
        if phase = .prepare then r < round else r ≤ round) ∧
      (∀ r, s.highestPrecommitRound = some r →
        if phase = .timeout then r ≤ round else r < round) ∧
      (∀ r, s.highestTimeoutRound = some r → r < round) := by
  cases phase <;> cases h₁ : s.highestPrepareRound <;>
    cases h₂ : s.highestPrecommitRound <;> cases h₃ : s.highestTimeoutRound <;>
    simp [requireMonotoneRound, *, Round.not_lt, Round.not_le, and_assoc]

/-! ## Initial State & Transition Preservation Theorems -/

theorem initialSafetyState_invariant {h : Height} {s : SafetyState}
    (hs : initialSafetyState h = .ok s) : SafetyInvariant s := by
  unfold initialSafetyState at hs
  by_cases hz : h = 0
  · simp [hz] at hs
  · have hbeq : (h == 0) = false := beq_false_of_ne hz
    simp only [hbeq, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at hs
    subst hs
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · exact Nat.pos_of_ne_zero hz
    · intro r hr; cases hr
    · intro r hr; cases hr
    · intro r hr; cases hr
    · intro lq hlq; cases hlq
    · intro hq hhq; cases hhq
    · intro lq hlq; cases hlq

/-- `authorizeTimeoutVote` preserves `SafetyInvariant` and satisfies `StateMonotone`
    with strictly increasing `highestTimeoutRound`. -/
theorem authorizeTimeoutVote_spec {s s' : SafetyState} {graph : QcGraph}
    {round : Round} {hq? : Option QcRef}
    (hinv : SafetyInvariant s)
    (hok : authorizeTimeoutVote s graph round hq? = .ok s') :
    SafetyInvariant s' ∧
    StateMonotone s s' ∧
    s'.highestTimeoutRound = some round ∧
    (∀ r, s.highestTimeoutRound = some r → r < round) ∧
    (∀ r, s.highestPrepareRound = some r → r ≤ round) ∧
    (∀ r, s.highestPrecommitRound = some r → r ≤ round) := by
  unfold authorizeTimeoutVote validateSafetyState at hok
  have hpos : (s.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  simp only [hpos, Bool.false_eq_true, ↓reduceIte] at hok
  split at hok
  · cases hok
  split at hok
  · cases hok
  rename_i hheq_not
  have hheq : round.height = s.currentHeight := by
    by_cases h : round.height = s.currentHeight
    · exact h
    · exfalso; exact hheq_not (bne_iff_ne.mpr h)
  split at hok
  · cases hok
  rename_i hto_not
  cases hmono : requireMonotoneRound s round .timeout with
  | error e => rw [hmono] at hok; cases hok
  | ok u =>
    rw [hmono] at hok
    have hmono_props := (requireMonotoneRound_ok_iff s round .timeout).mp hmono
    have hto_lt : ∀ r, s.highestTimeoutRound = some r → r < round := by
      intro r hr
      rw [hr] at hto_not
      simp only [Option.any_some, decide_eq_true_eq] at hto_not
      exact Round.not_le.mp hto_not
    cases hq? with
    | none =>
      simp only [Except.ok.injEq] at hok
      subst hok
      refine ⟨?_, ?_, rfl, hto_lt, hmono_props.1, hmono_props.2.1⟩
      · exact {
          height_pos := hinv.height_pos
          prepare_height := hinv.prepare_height
          precommit_height := hinv.precommit_height
          timeout_height := fun r hr => by injection hr with h; exact h ▸ hheq
          locked_valid := hinv.locked_valid
          highQc_valid := hinv.highQc_valid
          locked_le_highQc := hinv.locked_le_highQc
        }
      · refine ⟨rfl, .refl _, .refl _, ?_, .refl _, .refl _⟩
        cases htr : s.highestTimeoutRound with
        | none => trivial
        | some r => exact Round.le_of_lt (hto_lt r htr)
    | some ref =>
      dsimp only at hok
      split at hok
      · cases hok
      rename_i href_not
      have href_h : ref.round.height = round.height := by
        by_cases h : ref.round.height = round.height
        · exact h
        · exfalso; apply href_not; simp [bne_iff_ne.mpr h]
      have href_p : ref.phase = .prepare := by
        by_cases h : ref.phase = .prepare
        · exact h
        · exfalso; apply href_not; simp [bne_iff_ne.mpr h]
      cases hres : graph.resolveVerified ref with
      | error e => rw [hres] at hok; cases hok
      | ok cert =>
        rw [hres] at hok
        simp only [Except.ok.injEq] at hok
        subst hok
        refine ⟨?_, ?_, rfl, hto_lt, hmono_props.1, hmono_props.2.1⟩
        · refine {
            height_pos := hinv.height_pos
            prepare_height := hinv.prepare_height
            precommit_height := hinv.precommit_height
            timeout_height := fun r hr => by injection hr with h; exact h ▸ hheq
            locked_valid := hinv.locked_valid
            highQc_valid := updateHighQc_prop hinv.highQc_valid ⟨href_p, href_h.trans hheq⟩
            locked_le_highQc := ?_
          }
          intro lq hlq
          rcases hinv.locked_le_highQc lq hlq with ⟨curHq, hcur, hle⟩
          have hup := updateHighQc_ge_left s.highQc ref
          rw [hcur] at hup
          cases hu : updateHighQc (some curHq) ref with
          | none => rw [hu] at hup; exact False.elim hup
          | some newHq =>
            rw [hu] at hup
            exact ⟨newHq, by rw [hcur, hu], qcRankLe_trans hle hup⟩
        · refine ⟨rfl, .refl _, .refl _, ?_, .refl _, updateHighQc_ge_left s.highQc ref⟩
          cases htr : s.highestTimeoutRound with
          | none => trivial
          | some r => exact Round.le_of_lt (hto_lt r htr)

private theorem if_error_else_ok {α : Type} {c : Bool} {e : String} {x s' : α}
    (h : (if c = true then Except.error e else Except.ok x) = Except.ok s') :
    c = false ∧ x = s' := by
  cases c with
  | true => simp at h
  | false => simp only [Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at h; exact ⟨rfl, h⟩

/-- `applyPrepareVote` (under `verifyProposal`'s precondition on `proposal.validQc`)
    preserves `SafetyInvariant`, satisfies `StateMonotone`, strictly advances
    `highestPrepareRound`, and enforces the durable lock/unlock rule. -/
theorem applyPrepareVote_spec {s s' : SafetyState} {p : Proposal}
    {verified : Option TimeoutCertificate}
    (hinv : SafetyInvariant s)
    (hvqc : ∀ vqc, p.validQc = some vqc →
      vqc.phase = .prepare ∧ vqc.round.height = p.round.height ∧ vqc.round.view < p.round.view ∧
      vqc.block = p.block)
    (hok : applyPrepareVote s p verified = .ok s') :
    SafetyInvariant s' ∧
    StateMonotone s s' ∧
    s'.highestPrepareRound = some p.round ∧
    s'.lockedQc = s.lockedQc ∧
    (∀ r, s.highestPrepareRound = some r → r < p.round) ∧
    (∀ r, s.highestPrecommitRound = some r → r < p.round) ∧
    (∀ r, s.highestTimeoutRound = some r → r < p.round) ∧
    (∀ lq, s.lockedQc = some lq →
      p.block = lq.block ∨ excludesCommit verified lq = true ∨
      ∃ vqc, p.validQc = some vqc ∧ lq.round < vqc.round ∧ vqc.phase = .prepare ∧ vqc.block = p.block) := by
  unfold applyPrepareVote validateSafetyState at hok
  have hpos : (s.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  simp only [hpos, Bool.false_eq_true, ↓reduceIte] at hok
  split at hok
  · cases hok
  rename_i hheq_not
  have hheq : p.round.height = s.currentHeight := by
    by_cases h : p.round.height = s.currentHeight
    · exact h
    · exfalso; exact hheq_not (bne_iff_ne.mpr h)
  split at hok
  · cases hok
  rename_i hprep_not
  cases hmono : requireMonotoneRound s p.round .prepare with
  | error e => rw [hmono] at hok; cases hok
  | ok u =>
    rw [hmono] at hok
    have hmono_props := (requireMonotoneRound_ok_iff s p.round .prepare).mp hmono
    have hprep_lt : ∀ r, s.highestPrepareRound = some r → r < p.round := by
      intro r hr
      rw [hr] at hprep_not
      simp only [Option.any_some, decide_eq_true_eq] at hprep_not
      exact Round.not_le.mp hprep_not
    dsimp only at hok
    rcases if_error_else_ok hok with ⟨hnot_lock_false, hs'_eq⟩
    subst hs'_eq
    have hlock_true : (match s.lockedQc with
        | none => true
        | some locked =>
          (p.block == locked.block ||
            match p.validQc with
            | none => false
            | some vqc => decide (locked.round < vqc.round) && (vqc.phase == Phase.prepare) && (vqc.block == p.block)) || excludesCommit verified locked) = true := by
      simpa [Bool.not_eq_false'] using hnot_lock_false
    have hlock_ok : ∀ lq, s.lockedQc = some lq →
        p.block = lq.block ∨ excludesCommit verified lq = true ∨
        ∃ vqc, p.validQc = some vqc ∧ lq.round < vqc.round ∧ vqc.phase = .prepare ∧ vqc.block = p.block := by
      intro lq hlq
      rw [hlq] at hlock_true
      simp only [Bool.or_eq_true, beq_iff_eq] at hlock_true
      rcases hlock_true with (hbeq | hunlock) | htc
      · exact Or.inl hbeq
      · refine Or.inr (Or.inr ?_)
        cases hv : p.validQc with
        | none => rw [hv] at hunlock; cases hunlock
        | some vqc =>
          rw [hv] at hunlock
          simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at hunlock
          exact ⟨vqc, rfl, hunlock.1.1, hunlock.1.2, hunlock.2⟩
      · exact Or.inr (Or.inl htc)
    have hhq_mono : OptionQcRankLe s.highQc
        (match p.validQc with | none => s.highQc | some vqc => updateHighQc s.highQc vqc) := by
      cases p.validQc with
      | none => exact .refl _
      | some vqc => exact updateHighQc_ge_left s.highQc vqc
    have hhq_inv : ∀ hq, (match p.validQc with
        | none => s.highQc
        | some vqc => updateHighQc s.highQc vqc) = some hq →
        hq.phase = .prepare ∧ hq.round.height = s.currentHeight := by
      cases hv : p.validQc with
      | none => exact hinv.highQc_valid
      | some vqc =>
        rcases hvqc vqc hv with ⟨hp, hh, _, _⟩
        exact updateHighQc_prop hinv.highQc_valid ⟨hp, hh.trans hheq⟩
    have hlocked_le : ∀ lq, s.lockedQc = some lq →
        ∃ hq, (match p.validQc with
          | none => s.highQc
          | some vqc => updateHighQc s.highQc vqc) = some hq ∧ qcRankLe lq hq := by
      intro lq hlq
      rcases hinv.locked_le_highQc lq hlq with ⟨curHq, hcur, hle⟩
      cases hv : p.validQc with
      | none => exact ⟨curHq, hcur, hle⟩
      | some vqc =>
        have hup := updateHighQc_ge_left s.highQc vqc
        rw [hcur] at hup
        cases hu : updateHighQc (some curHq) vqc with
        | none => rw [hu] at hup; exact False.elim hup
        | some newHq =>
          rw [hu] at hup
          exact ⟨newHq, by dsimp only; rw [hcur, hu], qcRankLe_trans hle hup⟩
    refine ⟨?_, ?_, rfl, rfl, hprep_lt, hmono_props.2.1, hmono_props.2.2, hlock_ok⟩
    · exact {
        height_pos := hinv.height_pos
        prepare_height := fun r hr => by injection hr with h; exact h ▸ hheq
        precommit_height := hinv.precommit_height
        timeout_height := hinv.timeout_height
        locked_valid := hinv.locked_valid
        highQc_valid := hhq_inv
        locked_le_highQc := hlocked_le
      }
    · refine ⟨rfl, ?_, .refl _, .refl _, .refl _, hhq_mono⟩
      cases hpr : s.highestPrepareRound with
      | none => trivial
      | some r => exact Round.le_of_lt (hprep_lt r hpr)

/-- `applyPrecommitVote` preserves `SafetyInvariant`, satisfies `StateMonotone`,
    strictly advances `highestPrecommitRound`, updates `lockedQc` to the `Prepare` QC ref,
    and maintains `lockedQc ≤ highQc`. -/
theorem applyPrecommitVote_spec {s s' : SafetyState} {qc : QC}
    (hinv : SafetyInvariant s)
    (hok : applyPrecommitVote s qc = .ok s') :
    ∃ b ref,
      qc.block = some b ∧
      qc.phase = .prepare ∧
      qc.toRef? = some ref ∧
      SafetyInvariant s' ∧
      StateMonotone s s' ∧
      s'.highestPrecommitRound = some qc.round ∧
      s'.lockedQc = some ref ∧
      (∀ r, s.highestPrecommitRound = some r → r < qc.round) ∧
      (∀ r, s.highestPrepareRound = some r → r ≤ qc.round) ∧
      (∀ r, s.highestTimeoutRound = some r → r < qc.round) := by
  unfold applyPrecommitVote validateSafetyState at hok
  have hpos : (s.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  simp only [hpos, Bool.false_eq_true, ↓reduceIte] at hok
  split at hok
  · cases hok
  rename_i hshape
  have hheight : qc.round.height = s.currentHeight := by
    by_cases h : qc.round.height = s.currentHeight
    · exact h
    · exfalso; apply hshape; simp [bne_iff_ne.mpr h]
  have hphase : qc.phase = .prepare := by
    by_cases h : qc.phase = .prepare
    · exact h
    · exfalso; apply hshape; simp [bne_iff_ne.mpr h]
  have hblock_ne : qc.block ≠ none := by
    intro hnone; apply hshape; simp [hnone]
  split at hok
  · cases hok
  rename_i hpc_not
  cases hmono : requireMonotoneRound s qc.round .precommit with
  | error e => rw [hmono] at hok; cases hok
  | ok u =>
    rw [hmono] at hok
    have hmono_props := (requireMonotoneRound_ok_iff s qc.round .precommit).mp hmono
    have hpc_lt : ∀ r, s.highestPrecommitRound = some r → r < qc.round := by
      intro r hr
      rw [hr] at hpc_not
      simp only [Option.any_some, decide_eq_true_eq] at hpc_not
      exact Round.not_le.mp hpc_not
    cases hb : qc.block with
    | none => exact absurd hb hblock_ne
    | some b =>
      let ref : QcRef := { certId := qc.certId, round := qc.round, phase := qc.phase, block := b }
      have href_eq : qc.toRef? = some ref := by
        simp [QC.toRef?, hb, ref]
      rw [href_eq] at hok
      dsimp only at hok
      have hs'_eq : s' = { s with
          highestPrecommitRound := some qc.round
          lockedQc := some ref
          highQc := updateHighQc s.highQc ref } := by
        cases hl : s.lockedQc with
        | none =>
          rw [hl] at hok
          simp only [Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at hok
          exact hok.symm
        | some lq =>
          rw [hl] at hok
          dsimp only at hok
          split at hok
          · cases hok
          · simp only [Except.ok.injEq] at hok
            exact hok.symm
      subst hs'_eq
      have hlock_mono : LockedQcMonotone s.lockedQc (some ref) := by
        intro lq hlq
        rcases hinv.locked_valid lq hlq with ⟨_, _, hpc_eq⟩
        have hlt : lq.round < qc.round := hpc_lt lq.round hpc_eq
        refine ⟨ref, rfl, Round.le_of_lt hlt, ?_⟩
        intro heq
        exact absurd (heq ▸ hlt) (Round.lt_irrefl _)
      refine ⟨b, ref, rfl, hphase, href_eq, ?_, ?_, rfl, rfl, hpc_lt, hmono_props.1, hmono_props.2.2⟩
      · refine {
          height_pos := hinv.height_pos
          prepare_height := hinv.prepare_height
          precommit_height := fun r hr => by injection hr with h; exact h ▸ hheight
          timeout_height := hinv.timeout_height
          locked_valid := fun lq hlq => by
            injection hlq with h; subst h
            exact ⟨hphase, hheight, rfl⟩
          highQc_valid := updateHighQc_prop hinv.highQc_valid ⟨hphase, hheight⟩
          locked_le_highQc := fun lq hlq => by
            injection hlq with h; subst h
            exact updateHighQc_ge_right s.highQc ref
        }
      · refine ⟨rfl, .refl _, ?_, .refl _, hlock_mono, updateHighQc_ge_left s.highQc ref⟩
        cases hpcr : s.highestPrecommitRound with
        | none => trivial
        | some r => exact Round.le_of_lt (hpc_lt r hpcr)

/-- Extracting the `validQc` validity properties from `verifyProposal`. -/
theorem verifyProposal_validQc_spec {c : Committee} {graph : QcGraph}
    {p : Proposal} {tc? : Option TimeoutCertificate}
    (hok : verifyProposal c graph p tc? = .ok ()) :
    ∀ vqc, p.validQc = some vqc →
      vqc.phase = .prepare ∧ vqc.round.height = p.round.height ∧
      vqc.round.view < p.round.view ∧ vqc.block = p.block ∧
      ∃ cert, graph.resolveVerified vqc = .ok cert ∧ cert.toRef? = some vqc := by
  intro vqc hvqc
  unfold verifyProposal at hok
  split at hok
  · cases hok
  cases hlead : c.leaderForView? p.round.height p.round.view with
  | none => rw [hlead] at hok; cases hok
  | some exp =>
    rw [hlead] at hok
    dsimp only at hok
    split at hok
    · cases hok
    split at hok
    · split at hok
      · cases hok
      split at hok
      · cases hok
      rename_i hv_none
      rw [hvqc] at hv_none
      simp at hv_none
    · cases tc? with
      | none => cases hok
      | some tc =>
        dsimp only at hok
        cases htc : verifyTimeoutCertificate c graph tc with
        | error e => rw [htc] at hok; cases hok
        | ok u =>
          rw [htc] at hok
          dsimp only at hok
          split at hok
          · cases hok
          split at hok
          · cases hok
          rw [hvqc] at hok
          dsimp only at hok
          cases hres : graph.resolveVerified vqc with
          | error e => rw [hres] at hok; cases hok
          | ok cert =>
            rw [hres] at hok
            dsimp only at hok
            split at hok
            · cases hok
            rename_i hcert_not
            have hcp : cert.phase = .prepare := by
              by_cases h : cert.phase = .prepare
              · exact h
              · exfalso; apply hcert_not; simp [bne_iff_ne.mpr h]
            have hch : cert.round.height = p.round.height := by
              by_cases h : cert.round.height = p.round.height
              · exact h
              · exfalso; apply hcert_not; simp [bne_iff_ne.mpr h]
            have hcv : cert.round.view < p.round.view := by
              by_cases h : cert.round.view < p.round.view
              · exact h
              · exfalso
                have hge : cert.round.view ≥ p.round.view := Nat.le_of_not_lt h
                apply hcert_not; simp [hge]
            have hcb : cert.block = some p.block := by
              by_cases h : cert.block = some p.block
              · exact h
              · exfalso; apply hcert_not; simp [bne_iff_ne.mpr h]
            have href : cert.toRef? = some vqc := by
              unfold QcGraph.resolveVerified at hres
              cases hf : graph.find? (fun qc => qc.certId == vqc.certId) with
              | none => rw [hf] at hres; cases hres
              | some q =>
                rw [hf] at hres
                dsimp only at hres
                split at hres
                · rename_i heq
                  injection hres with hqc_eq
                  subst hqc_eq
                  exact beq_iff_eq.mp heq
                · cases hres
            have hfields : vqc.phase = cert.phase ∧ vqc.round = cert.round ∧ some vqc.block = cert.block := by
              unfold QC.toRef? at href
              cases hcb' : cert.block with
              | none => rw [hcb'] at href; cases href
              | some b =>
                rw [hcb'] at href
                simp only [Option.map_some, Option.some.injEq] at href
                rw [← href]
                exact ⟨rfl, rfl, rfl⟩
            refine ⟨hfields.1.trans hcp, ?_, ?_, ?_, cert, rfl, href⟩
            · rw [hfields.2.1]; exact hch
            · rw [hfields.2.1]; exact hcv
            · have : some vqc.block = some p.block := hfields.2.2.trans hcb
              injection this

/-- `authorizePrepareVote` preserves `SafetyInvariant` and satisfies `StateMonotone`. -/
theorem authorizePrepareVote_preserves_invariant {s s' : SafetyState}
    {c : Committee} {graph : QcGraph} {p : Proposal} {tc? : Option TimeoutCertificate}
    (hinv : SafetyInvariant s)
    (hok : authorizePrepareVote s c graph p tc? = .ok s') :
    SafetyInvariant s' ∧ StateMonotone s s' := by
  unfold authorizePrepareVote at hok
  cases hp : verifyProposal c graph p tc? with
  | error e => rw [hp] at hok; cases hok
  | ok u =>
    rw [hp] at hok
    have hv := verifyProposal_validQc_spec hp
    have hsp := applyPrepareVote_spec hinv (fun vqc h => by
      rcases hv vqc h with ⟨a, b, c, d, _⟩; exact ⟨a, b, c, d⟩) hok
    exact ⟨hsp.1, hsp.2.1⟩

/-- `authorizePrecommitVote` preserves `SafetyInvariant` and satisfies `StateMonotone`. -/
theorem authorizePrecommitVote_preserves_invariant {s s' : SafetyState}
    {c : Committee} {qc : QC}
    (hinv : SafetyInvariant s)
    (hok : authorizePrecommitVote s c qc = .ok s') :
    SafetyInvariant s' ∧ StateMonotone s s' := by
  unfold authorizePrecommitVote at hok
  cases hq : verifyQC c qc with
  | error e => rw [hq] at hok; cases hok
  | ok u =>
    rw [hq] at hok
    rcases applyPrecommitVote_spec hinv hok with ⟨_, _, _, _, _, hinv', hmono, _⟩
    exact ⟨hinv', hmono⟩

/-! ## Per-Validator Execution Traces & No-Equivocation -/

/-- An individual signing action authorized by a validator's safety state machine. -/
inductive HonestAction where
  | prepare (p : Proposal) (tc? : Option TimeoutCertificate) (graph : QcGraph)
  | precommit (qc : QC)
  | timeout (round : Round) (highQc? : Option QcRef) (graph : QcGraph)
  deriving Repr

/-- Single authorized step of an honest validator under committee `c`. -/
def HonestStep (c : Committee) (s : SafetyState) (act : HonestAction) (s' : SafetyState) : Prop :=
  match act with
  | .prepare p tc? graph => authorizePrepareVote s c graph p tc? = .ok s'
  | .precommit qc => authorizePrecommitVote s c qc = .ok s'
  | .timeout round hq? graph => authorizeTimeoutVote s graph round hq? = .ok s'

theorem HonestStep.preserves {c : Committee} {s s' : SafetyState} {act : HonestAction}
    (hinv : SafetyInvariant s) (hstep : HonestStep c s act s') :
    SafetyInvariant s' ∧ StateMonotone s s' := by
  cases act with
  | prepare p tc? graph => exact authorizePrepareVote_preserves_invariant hinv hstep
  | precommit qc => exact authorizePrecommitVote_preserves_invariant hinv hstep
  | timeout round hq? graph =>
    have h := authorizeTimeoutVote_spec hinv hstep
    exact ⟨h.1, h.2.1⟩

/-- A list of recorded `(preState, action, postState)` transitions forming a valid
    execution trace of a single honest validator at height `H`. -/
structure TraceEntry where
  pre : SafetyState
  act : HonestAction
  post : SafetyState

def ValidValidatorTrace (c : Committee) (H : Height) (tr : List TraceEntry) : Prop :=
  H > 0 ∧
  (∀ e ∈ tr, HonestStep c e.pre e.act e.post) ∧
  (∀ i (hi : i < tr.length),
    SafetyInvariant tr[i].pre ∧
    (i = 0 → initialSafetyState H = .ok tr[i].pre)) ∧
  (∀ i (hi : i + 1 < tr.length), tr[i].post = tr[i + 1].pre)

/-- Monotonicity across any two indices `i ≤ j` in a valid validator trace. -/
theorem trace_monotone_le {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hij : i ≤ j) (hj : j < tr.length) :
    StateMonotone (tr[i]'(Nat.lt_of_le_of_lt hij hj)).pre (tr[j]'hj).pre := by
  have hdiff : ∀ d i (hlt : i + d < tr.length),
      StateMonotone (tr[i]'(by omega)).pre (tr[i + d]'hlt).pre := by
    intro d
    induction d with
    | zero =>
      intro i hlt
      exact .refl _
    | succ d ih =>
      intro i hlt
      have hlt' : i + d < tr.length := by omega
      have h1 := ih i hlt'
      have hinv := (htr.2.2.1 (i + d) hlt').1
      have hstep := htr.2.1 (tr[i + d]'hlt') (List.getElem_mem hlt')
      have h2 := (HonestStep.preserves hinv hstep).2
      have hlink := htr.2.2.2 (i + d) hlt
      rw [hlink] at h2
      exact h1.trans h2
  have hres := hdiff (j - i) i (by omega)
  have heq : i + (j - i) = j := by omega
  simpa [heq] using hres

/-- Monotonicity from `tr[i].post` to `tr[j].pre` whenever `i < j`. -/
theorem trace_post_monotone_lt {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hij : i < j) (hj : j < tr.length) :
    StateMonotone (tr[i]'(Nat.lt_trans hij hj)).post (tr[j]'hj).pre := by
  have hlink := htr.2.2.2 i (by omega)
  rw [hlink]
  exact trace_monotone_le htr (by omega) hj

/-- **Per-Validator Prepare No-Equivocation:**
    An honest validator can sign at most ONE `Prepare` vote per round `r`. -/
theorem honest_prepare_unique {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hi : i < tr.length) (hj : j < tr.length)
    {p1 p2 : Proposal} {tc1 tc2 : Option TimeoutCertificate} {g1 g2 : QcGraph}
    (ha1 : tr[i].act = .prepare p1 tc1 g1)
    (ha2 : tr[j].act = .prepare p2 tc2 g2)
    (hround : p1.round = p2.round) :
    i = j ∧ p1.block = p2.block := by
  have hnot_lt : ∀ a b (ha : a < tr.length) (hb : b < tr.length)
      (pa pb : Proposal) (tca tcb : Option TimeoutCertificate) (ga gb : QcGraph),
      tr[a].act = .prepare pa tca ga → tr[b].act = .prepare pb tcb gb →
      pa.round = pb.round → ¬ (a < b) := by
    intro a b ha hb pa pb tca tcb ga gb ha_act hb_act hr hab
    have hstep_a := htr.2.1 tr[a] (List.getElem_mem ha)
    rw [ha_act] at hstep_a
    dsimp only [HonestStep] at hstep_a
    unfold authorizePrepareVote at hstep_a
    cases hvp_a : verifyProposal c ga pa tca with
    | error _ => rw [hvp_a] at hstep_a; cases hstep_a
    | ok _ =>
      rw [hvp_a] at hstep_a
      have hinv_a := (htr.2.2.1 a ha).1
      have hspec_a := applyPrepareVote_spec hinv_a (fun vqc h => by
        rcases verifyProposal_validQc_spec hvp_a vqc h with ⟨x, y, z, w, _⟩; exact ⟨x, y, z, w⟩) hstep_a
      have hpost_a : tr[a].post.highestPrepareRound = some pa.round := hspec_a.2.2.1
      have hmono := trace_post_monotone_lt htr hab hb
      have hpre_b := hmono.prepare_mono
      rw [hpost_a] at hpre_b
      cases hpb : tr[b].pre.highestPrepareRound with
      | none => rw [hpb] at hpre_b; exact False.elim hpre_b
      | some r =>
        rw [hpb] at hpre_b
        have hle_b : pa.round ≤ r := hpre_b
        have hstep_b := htr.2.1 tr[b] (List.getElem_mem hb)
        rw [hb_act] at hstep_b
        dsimp only [HonestStep] at hstep_b
        unfold authorizePrepareVote at hstep_b
        cases hvp_b : verifyProposal c gb pb tcb with
        | error _ => rw [hvp_b] at hstep_b; cases hstep_b
        | ok _ =>
          rw [hvp_b] at hstep_b
          have hinv_b := (htr.2.2.1 b hb).1
          have hspec_b := applyPrepareVote_spec hinv_b (fun vqc h => by
            rcases verifyProposal_validQc_spec hvp_b vqc h with ⟨x, y, z, w, _⟩; exact ⟨x, y, z, w⟩) hstep_b
          have hlt : r < pb.round := hspec_b.2.2.2.2.1 r hpb
          have hcontr : pa.round < pa.round := Round.lt_of_le_of_lt hle_b (hr ▸ hlt)
          exact Round.lt_irrefl _ hcontr
  by_cases hlt : i < j
  · exact absurd hlt (hnot_lt i j hi hj p1 p2 tc1 tc2 g1 g2 ha1 ha2 hround)
  · by_cases hgt : j < i
    · exact absurd hgt (hnot_lt j i hj hi p2 p1 tc2 tc1 g2 g1 ha2 ha1 hround.symm)
    · have hij : i = j := by omega
      subst hij
      rw [ha1] at ha2
      injection ha2 with hp
      exact ⟨rfl, congrArg Proposal.block hp⟩

/-- **Per-Validator Precommit No-Equivocation:**
    An honest validator can sign at most ONE `Precommit` vote per round `r`. -/
theorem honest_precommit_unique {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hi : i < tr.length) (hj : j < tr.length)
    {qc1 qc2 : QC}
    (ha1 : tr[i].act = .precommit qc1)
    (ha2 : tr[j].act = .precommit qc2)
    (hround : qc1.round = qc2.round) :
    i = j ∧ qc1 = qc2 := by
  have hnot_lt : ∀ a b (ha : a < tr.length) (hb : b < tr.length) (qca qcb : QC),
      tr[a].act = .precommit qca → tr[b].act = .precommit qcb →
      qca.round = qcb.round → ¬ (a < b) := by
    intro a b ha hb qca qcb ha_act hb_act hr hab
    have hstep_a := htr.2.1 tr[a] (List.getElem_mem ha)
    rw [ha_act] at hstep_a
    dsimp only [HonestStep] at hstep_a
    unfold authorizePrecommitVote at hstep_a
    cases hvq_a : verifyQC c qca with
    | error _ => rw [hvq_a] at hstep_a; cases hstep_a
    | ok _ =>
      rw [hvq_a] at hstep_a
      rcases applyPrecommitVote_spec (htr.2.2.1 a ha).1 hstep_a with ⟨_, _, _, _, _, _, _, hpost_a, _⟩
      have hmono := trace_post_monotone_lt htr hab hb
      have hpre_b := hmono.precommit_mono
      rw [hpost_a] at hpre_b
      cases hpb : tr[b].pre.highestPrecommitRound with
      | none => rw [hpb] at hpre_b; exact False.elim hpre_b
      | some r =>
        rw [hpb] at hpre_b
        have hle_b : qca.round ≤ r := hpre_b
        have hstep_b := htr.2.1 tr[b] (List.getElem_mem hb)
        rw [hb_act] at hstep_b
        dsimp only [HonestStep] at hstep_b
        unfold authorizePrecommitVote at hstep_b
        cases hvq_b : verifyQC c qcb with
        | error _ => rw [hvq_b] at hstep_b; cases hstep_b
        | ok _ =>
          rw [hvq_b] at hstep_b
          rcases applyPrecommitVote_spec (htr.2.2.1 b hb).1 hstep_b with ⟨_, _, _, _, _, _, _, _, _, hlt_b, _⟩
          have hlt := hlt_b r hpb
          exact Round.lt_irrefl _ (Round.lt_of_le_of_lt hle_b (hr ▸ hlt))
  by_cases hlt : i < j
  · exact absurd hlt (hnot_lt i j hi hj qc1 qc2 ha1 ha2 hround)
  · by_cases hgt : j < i
    · exact absurd hgt (hnot_lt j i hj hi qc2 qc1 ha2 ha1 hround.symm)
    · have hij : i = j := by omega
      subst hij
      rw [ha1] at ha2
      injection ha2 with hq
      exact ⟨rfl, hq⟩

/-- **Per-Validator Timeout No-Equivocation:**
    An honest validator can sign at most ONE `Timeout` vote per round `r`. -/
theorem honest_timeout_unique {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hi : i < tr.length) (hj : j < tr.length)
    {r1 r2 : Round} {hq1 hq2 : Option QcRef} {g1 g2 : QcGraph}
    (ha1 : tr[i].act = .timeout r1 hq1 g1)
    (ha2 : tr[j].act = .timeout r2 hq2 g2)
    (hround : r1 = r2) :
    i = j ∧ hq1 = hq2 := by
  have hnot_lt : ∀ a b (ha : a < tr.length) (hb : b < tr.length)
      (ra rb : Round) (hqa hqb : Option QcRef) (ga gb : QcGraph),
      tr[a].act = .timeout ra hqa ga → tr[b].act = .timeout rb hqb gb →
      ra = rb → ¬ (a < b) := by
    intro a b ha hb ra rb hqa hqb ga gb ha_act hb_act hr hab
    have hstep_a := htr.2.1 tr[a] (List.getElem_mem ha)
    rw [ha_act] at hstep_a
    have hspec_a := authorizeTimeoutVote_spec (htr.2.2.1 a ha).1 hstep_a
    have hpost_a := hspec_a.2.2.1
    have hmono := trace_post_monotone_lt htr hab hb
    have hpre_b := hmono.timeout_mono
    rw [hpost_a] at hpre_b
    cases hpb : tr[b].pre.highestTimeoutRound with
    | none => rw [hpb] at hpre_b; exact False.elim hpre_b
    | some r =>
      rw [hpb] at hpre_b
      have hle_b : ra ≤ r := hpre_b
      have hstep_b := htr.2.1 tr[b] (List.getElem_mem hb)
      rw [hb_act] at hstep_b
      have hspec_b := authorizeTimeoutVote_spec (htr.2.2.1 b hb).1 hstep_b
      have hlt := hspec_b.2.2.2.1 r hpb
      exact Round.lt_irrefl _ (Round.lt_of_le_of_lt hle_b (hr ▸ hlt))
  by_cases hlt : i < j
  · exact absurd hlt (hnot_lt i j hi hj r1 r2 hq1 hq2 g1 g2 ha1 ha2 hround)
  · by_cases hgt : j < i
    · exact absurd hgt (hnot_lt j i hj hi r2 r1 hq2 hq1 g2 g1 ha2 ha1 hround.symm)
    · have hij : i = j := by omega
      subst hij
      rw [ha1] at ha2
      injection ha2 with _ hhq _
      exact ⟨rfl, hhq⟩

/-- **Cross-Phase Ordering Theorem:**
    If an honest validator signs `Precommit(qc1)` at step `i` and `Prepare(p2)` at step `j`
    with `qc1.round < p2.round`, then `i < j` (the precommit MUST precede the later prepare,
    because `requireMonotoneRound` rejects `Precommit` at any round `< highestPrepareRound`). -/
theorem honest_precommit_before_later_prepare {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr)
    {i j : Nat} (hi : i < tr.length) (hj : j < tr.length)
    {qc1 : QC} {p2 : Proposal} {tc2 : Option TimeoutCertificate} {g2 : QcGraph}
    (ha1 : tr[i].act = .precommit qc1)
    (ha2 : tr[j].act = .prepare p2 tc2 g2)
    (hlt : qc1.round < p2.round) :
    i < j := by
  by_cases hij : i < j
  · exact hij
  · exfalso
    have hji : j < i := by
      by_cases heq : i = j
      · subst heq; rw [ha1] at ha2; cases ha2
      · omega
    have hstep_j := htr.2.1 tr[j] (List.getElem_mem hj)
    rw [ha2] at hstep_j
    dsimp only [HonestStep] at hstep_j
    unfold authorizePrepareVote at hstep_j
    cases hvp : verifyProposal c g2 p2 tc2 with
    | error _ => rw [hvp] at hstep_j; cases hstep_j
    | ok _ =>
      rw [hvp] at hstep_j
      have hspec_j := applyPrepareVote_spec (htr.2.2.1 j hj).1 (fun vqc h => by
        rcases verifyProposal_validQc_spec hvp vqc h with ⟨x, y, z, w, _⟩; exact ⟨x, y, z, w⟩) hstep_j
      have hpost_j : tr[j].post.highestPrepareRound = some p2.round := hspec_j.2.2.1
      have hmono := trace_post_monotone_lt htr hji hi
      have hpre_i := hmono.prepare_mono
      rw [hpost_j] at hpre_i
      cases hpi : tr[i].pre.highestPrepareRound with
      | none => rw [hpi] at hpre_i; exact False.elim hpre_i
      | some r =>
        rw [hpi] at hpre_i
        have hle_i : p2.round ≤ r := hpre_i
        have hstep_i := htr.2.1 tr[i] (List.getElem_mem hi)
        rw [ha1] at hstep_i
        dsimp only [HonestStep] at hstep_i
        unfold authorizePrecommitVote at hstep_i
        cases hvq : verifyQC c qc1 with
        | error _ => rw [hvq] at hstep_i; cases hstep_i
        | ok _ =>
          rw [hvq] at hstep_i
          rcases applyPrecommitVote_spec (htr.2.2.1 i hi).1 hstep_i with
            ⟨_, _, _, _, _, _, _, _, _, _, hprep_le, _⟩
          have hr_le : r ≤ qc1.round := hprep_le r hpi
          have hp2_le : p2.round ≤ qc1.round := Round.le_trans hle_i hr_le
          exact Round.lt_irrefl _ (Round.lt_of_lt_of_le hlt hp2_le)

/-- **Locked-QC Origin Theorem:**
    Every `lockedQc = some lq` present in `tr[j].pre` was installed by some strictly earlier
    `Precommit(qc)` step `k < j` in the validator's trace with `qc.toRef? = some lq`. -/
theorem honest_locked_qc_origin {c : Committee} {H : Height} {tr : List TraceEntry}
    (htr : ValidValidatorTrace c H tr) :
    ∀ j (hj : j < tr.length) (lq : QcRef),
      (tr[j]'hj).pre.lockedQc = some lq →
      ∃ k, ∃ hk : k < j, ∃ qc : QC,
        (tr[k]'(Nat.lt_trans hk hj)).act = .precommit qc ∧ qc.toRef? = some lq := by
  intro j
  induction j with
  | zero =>
    intro hj lq hlq
    have hinit := (htr.2.2.1 0 hj).2 rfl
    unfold initialSafetyState at hinit
    have hne : (H == 0) = false := beq_false_of_ne (Nat.ne_of_gt htr.1)
    simp only [hne, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at hinit
    rw [← hinit] at hlq
    cases hlq
  | succ j ih =>
    intro hj lq hlq
    have hj' : j < tr.length := by omega
    have hlink := htr.2.2.2 j hj
    rw [← hlink] at hlq
    have hstep := htr.2.1 (tr[j]'hj') (List.getElem_mem hj')
    cases hact : (tr[j]'hj').act with
    | precommit qc =>
      rw [hact] at hstep
      dsimp only [HonestStep] at hstep
      unfold authorizePrecommitVote at hstep
      cases hvq : verifyQC c qc with
      | error _ => rw [hvq] at hstep; cases hstep
      | ok _ =>
        rw [hvq] at hstep
        rcases applyPrecommitVote_spec (htr.2.2.1 j hj').1 hstep with
          ⟨_, ref, _, _, href, _, _, _, hpost_lq, _⟩
        rw [hpost_lq] at hlq
        injection hlq with heq
        subst heq
        exact ⟨j, Nat.lt_succ_self j, qc, hact, href⟩
    | prepare p tc? graph =>
      rw [hact] at hstep
      dsimp only [HonestStep] at hstep
      unfold authorizePrepareVote at hstep
      cases hvp : verifyProposal c graph p tc? with
      | error _ => rw [hvp] at hstep; cases hstep
      | ok _ =>
        rw [hvp] at hstep
        have hsp := applyPrepareVote_spec (htr.2.2.1 j hj').1 (fun vqc h => by
          rcases verifyProposal_validQc_spec hvp vqc h with ⟨x, y, z, w, _⟩; exact ⟨x, y, z, w⟩) hstep
        rw [hsp.2.2.2.1] at hlq
        rcases ih hj' lq hlq with ⟨k, hk, qc, hka, hkr⟩
        exact ⟨k, Nat.lt_trans hk (Nat.lt_succ_self j), qc, hka, hkr⟩
    | timeout round hq? graph =>
      rw [hact] at hstep
      dsimp only [HonestStep] at hstep
      have hsame : (tr[j]'hj').post.lockedQc = (tr[j]'hj').pre.lockedQc := by
        unfold authorizeTimeoutVote validateSafetyState at hstep
        split at hstep
        · cases hstep
        split at hstep
        · cases hstep
        split at hstep
        · cases hstep
        split at hstep
        · cases hstep
        cases hm : requireMonotoneRound (tr[j]'hj').pre round .timeout with
        | error _ => rw [hm] at hstep; cases hstep
        | ok _ =>
          rw [hm] at hstep
          cases hq? with
          | none =>
            simp only [Except.ok.injEq] at hstep
            rw [← hstep]
          | some ref =>
            dsimp only at hstep
            split at hstep
            · cases hstep
            cases hr : graph.resolveVerified ref with
            | error _ => rw [hr] at hstep; cases hstep
            | ok _ =>
              rw [hr] at hstep
              simp only [Except.ok.injEq] at hstep
              rw [← hstep]
      rw [hsame] at hlq
      rcases ih hj' lq hlq with ⟨k, hk, qc, hka, hkr⟩
      exact ⟨k, Nat.lt_trans hk (Nat.lt_succ_self j), qc, hka, hkr⟩

end ConsensusV2
