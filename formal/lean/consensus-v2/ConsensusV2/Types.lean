/-!
# Consensus v2 Core Data Types

Hand-written Lean 4 model of the Post Fiat Consensus v2 data structures (by name, at commit
`cade001b2`; no mechanical link to the Rust code). Certificate, block and validator ids are free
natural numbers here, not hashes, and signatures are not modelled (see `README.md`). From:
- `crates/types/src/consensus_v2_types.rs`
- `crates/ordering_fast/src/consensus_v2.rs`
- `crates/ordering_fast/src/lib.rs`
- `crates/node/src/vote_locks.rs`

Zero external dependencies (pure Lean 4.20.0 standard library).
-/

namespace ConsensusV2

instance [DecidableEq ε] [DecidableEq α] : DecidableEq (Except ε α) := fun a b =>
  match a, b with
  | .error e1, .error e2 =>
    if h : e1 = e2 then isTrue (by rw [h]) else isFalse (by intro heq; cases heq; exact h rfl)
  | .ok v1, .ok v2 =>
    if h : v1 = v2 then isTrue (by rw [h]) else isFalse (by intro heq; cases heq; exact h rfl)
  | .error _, .ok _ => isFalse (by intro h; cases h)
  | .ok _, .error _ => isFalse (by intro h; cases h)

abbrev ValidatorId := Nat
abbrev BlockId := Nat
abbrev CertId := Nat
abbrev ProposalHash := Nat
abbrev Height := Nat
abbrev View := Nat

/-- Models `postfiat_types::ConsensusV2Round` (`#[derive(PartialOrd, Ord)]` on `(height, view)`). -/
structure Round where
  height : Height
  view : View
  deriving DecidableEq, Repr, Inhabited

namespace Round

def lt (a b : Round) : Prop :=
  a.height < b.height ∨ (a.height = b.height ∧ a.view < b.view)

def le (a b : Round) : Prop :=
  a.height < b.height ∨ (a.height = b.height ∧ a.view ≤ b.view)

instance : LT Round := ⟨Round.lt⟩
instance : LE Round := ⟨Round.le⟩

instance (a b : Round) : Decidable (a < b) :=
  show Decidable (Round.lt a b) by unfold Round.lt; infer_instance

instance (a b : Round) : Decidable (a ≤ b) :=
  show Decidable (Round.le a b) by unfold Round.le; infer_instance

def blt (a b : Round) : Bool := decide (a < b)
def ble (a b : Round) : Bool := decide (a ≤ b)

theorem le_refl (a : Round) : a ≤ a :=
  Or.inr ⟨rfl, Nat.le_refl _⟩

theorem le_trans {a b c : Round} (hab : a ≤ b) (hbc : b ≤ c) : a ≤ c := by
  rcases hab with h1 | ⟨he1, hv1⟩ <;> rcases hbc with h2 | ⟨he2, hv2⟩
  · exact Or.inl (Nat.lt_trans h1 h2)
  · exact Or.inl (he2 ▸ h1)
  · exact Or.inl (he1 ▸ h2)
  · exact Or.inr ⟨he1.trans he2, Nat.le_trans hv1 hv2⟩

theorem le_antisymm {a b : Round} (hab : a ≤ b) (hba : b ≤ a) : a = b := by
  cases a; cases b
  rcases hab with h1 | ⟨he1, hv1⟩ <;> rcases hba with h2 | ⟨he2, hv2⟩
  · exact absurd (Nat.lt_trans h1 h2) (Nat.lt_irrefl _)
  · exact absurd (he2 ▸ h1) (Nat.lt_irrefl _)
  · exact absurd (he1 ▸ h2) (Nat.lt_irrefl _)
  · simp only [Round.mk.injEq] at *
    exact ⟨he1, Nat.le_antisymm hv1 hv2⟩

theorem lt_irrefl (a : Round) : ¬ (a < a) := by
  rintro (h | ⟨_, h⟩) <;> exact Nat.lt_irrefl _ h

theorem lt_trans {a b c : Round} (hab : a < b) (hbc : b < c) : a < c := by
  rcases hab with h1 | ⟨he1, hv1⟩ <;> rcases hbc with h2 | ⟨he2, hv2⟩
  · exact Or.inl (Nat.lt_trans h1 h2)
  · exact Or.inl (he2 ▸ h1)
  · exact Or.inl (he1 ▸ h2)
  · exact Or.inr ⟨he1.trans he2, Nat.lt_trans hv1 hv2⟩

theorem lt_of_lt_of_le {a b c : Round} (hab : a < b) (hbc : b ≤ c) : a < c := by
  rcases hab with h1 | ⟨he1, hv1⟩ <;> rcases hbc with h2 | ⟨he2, hv2⟩
  · exact Or.inl (Nat.lt_trans h1 h2)
  · exact Or.inl (he2 ▸ h1)
  · exact Or.inl (he1 ▸ h2)
  · exact Or.inr ⟨he1.trans he2, Nat.lt_of_lt_of_le hv1 hv2⟩

theorem lt_of_le_of_lt {a b c : Round} (hab : a ≤ b) (hbc : b < c) : a < c := by
  rcases hab with h1 | ⟨he1, hv1⟩ <;> rcases hbc with h2 | ⟨he2, hv2⟩
  · exact Or.inl (Nat.lt_trans h1 h2)
  · exact Or.inl (he2 ▸ h1)
  · exact Or.inl (he1 ▸ h2)
  · exact Or.inr ⟨he1.trans he2, Nat.lt_of_le_of_lt hv1 hv2⟩

theorem le_of_lt {a b : Round} (h : a < b) : a ≤ b := by
  rcases h with h1 | ⟨he, hv⟩
  · exact Or.inl h1
  · exact Or.inr ⟨he, Nat.le_of_lt hv⟩

theorem not_lt {a b : Round} : ¬ (a < b) ↔ b ≤ a := by
  cases a with | mk ah av =>
  cases b with | mk bh bv =>
  change ¬ (ah < bh ∨ (ah = bh ∧ av < bv)) ↔ (bh < ah ∨ (bh = ah ∧ bv ≤ av))
  constructor
  · intro h
    by_cases hlt : bh < ah
    · exact Or.inl hlt
    · by_cases heq : bh = ah
      · refine Or.inr ⟨heq, ?_⟩
        by_cases hv : bv ≤ av
        · exact hv
        · exfalso; exact h (Or.inr ⟨heq.symm, Nat.lt_of_not_le hv⟩)
      · exfalso
        exact h (Or.inl (Nat.lt_of_le_of_ne (Nat.le_of_not_lt hlt) (Ne.symm heq)))
  · intro hle hlt
    exact lt_irrefl ⟨ah, av⟩ (lt_of_lt_of_le (b := ⟨bh, bv⟩) hlt hle)

theorem not_le {a b : Round} : ¬ (a ≤ b) ↔ b < a := by
  cases a with | mk ah av =>
  cases b with | mk bh bv =>
  change ¬ (ah < bh ∨ (ah = bh ∧ av ≤ bv)) ↔ (bh < ah ∨ (bh = ah ∧ bv < av))
  constructor
  · intro h
    by_cases hlt : bh < ah
    · exact Or.inl hlt
    · by_cases heq : bh = ah
      · refine Or.inr ⟨heq, ?_⟩
        by_cases hv : bv < av
        · exact hv
        · exfalso; exact h (Or.inr ⟨heq.symm, Nat.le_of_not_lt hv⟩)
      · exfalso
        exact h (Or.inl (Nat.lt_of_le_of_ne (Nat.le_of_not_lt hlt) (Ne.symm heq)))
  · intro hlt hle
    exact lt_irrefl ⟨bh, bv⟩ (lt_of_lt_of_le (b := ⟨ah, av⟩) hlt hle)

theorem le_total (a b : Round) : a ≤ b ∨ b ≤ a := by
  by_cases h : a ≤ b
  · exact Or.inl h
  · exact Or.inr (le_of_lt (not_le.mp h))

theorem lt_or_eq_of_le {a b : Round} (h : a ≤ b) : a < b ∨ a = b := by
  cases a with | mk ah av =>
  cases b with | mk bh bv =>
  by_cases heq : Round.mk ah av = Round.mk bh bv
  · exact Or.inr heq
  · refine Or.inl ?_
    rcases h with h1 | ⟨he, hv⟩
    · exact Or.inl h1
    · refine Or.inr ⟨he, ?_⟩
      dsimp at he hv
      have hne : av ≠ bv := fun h => heq (by rw [he, h])
      exact Nat.lt_of_le_of_ne hv hne

theorem same_height_lt_iff {h : Height} {v1 v2 : View} :
    (Round.mk h v1 < Round.mk h v2) ↔ v1 < v2 := by
  constructor
  · rintro (hlt | ⟨_, hv⟩)
    · exact absurd hlt (Nat.lt_irrefl _)
    · exact hv
  · intro hv
    exact Or.inr ⟨rfl, hv⟩

theorem same_height_le_iff {h : Height} {v1 v2 : View} :
    (Round.mk h v1 ≤ Round.mk h v2) ↔ v1 ≤ v2 := by
  constructor
  · rintro (hlt | ⟨_, hv⟩)
    · exact absurd hlt (Nat.lt_irrefl _)
    · exact hv
  · intro hv
    exact Or.inr ⟨rfl, hv⟩

end Round

/-- Models `postfiat_types::ConsensusV2Phase` (`Prepare < Precommit`). -/
inductive Phase where
  | prepare
  | precommit
  deriving DecidableEq, Repr, Inhabited

namespace Phase

def toNat : Phase → Nat
  | .prepare => 0
  | .precommit => 1

def lt (a b : Phase) : Prop := a.toNat < b.toNat
def le (a b : Phase) : Prop := a.toNat ≤ b.toNat

instance : LT Phase := ⟨Phase.lt⟩
instance : LE Phase := ⟨Phase.le⟩

instance (a b : Phase) : Decidable (a < b) :=
  show Decidable (Phase.lt a b) by unfold Phase.lt; infer_instance

instance (a b : Phase) : Decidable (a ≤ b) :=
  show Decidable (Phase.le a b) by unfold Phase.le; infer_instance

end Phase

/-- Models `postfiat_types::ConsensusV2QcRef`. -/
structure QcRef where
  certId : CertId
  round : Round
  phase : Phase
  block : BlockId
  deriving DecidableEq, Repr, Inhabited

/-- Models `qc_rank` in `crates/ordering_fast/src/consensus_v2.rs`:
    `(reference.round.height, reference.round.view, reference.phase)`. -/
def qcRankLt (a b : QcRef) : Prop :=
  a.round < b.round ∨ (a.round = b.round ∧ a.phase < b.phase)

def qcRankLe (a b : QcRef) : Prop :=
  a.round < b.round ∨ (a.round = b.round ∧ a.phase ≤ b.phase)

def qcRankEq (a b : QcRef) : Prop :=
  a.round = b.round ∧ a.phase = b.phase

instance (a b : QcRef) : Decidable (qcRankLt a b) := by unfold qcRankLt; infer_instance
instance (a b : QcRef) : Decidable (qcRankLe a b) := by unfold qcRankLe; infer_instance
instance (a b : QcRef) : Decidable (qcRankEq a b) := by unfold qcRankEq; infer_instance

theorem qcRankLe_refl (a : QcRef) : qcRankLe a a :=
  Or.inr ⟨rfl, Nat.le_refl _⟩

theorem qcRankLe_of_lt {a b : QcRef} (h : qcRankLt a b) : qcRankLe a b := by
  rcases h with h1 | ⟨he, hp⟩
  · exact Or.inl h1
  · exact Or.inr ⟨he, Nat.le_of_lt hp⟩

theorem qcRankLe_trans {a b c : QcRef} (hab : qcRankLe a b) (hbc : qcRankLe b c) :
    qcRankLe a c := by
  rcases hab with h1 | ⟨he1, hp1⟩ <;> rcases hbc with h2 | ⟨he2, hp2⟩
  · exact Or.inl (Round.lt_trans h1 h2)
  · exact Or.inl (he2 ▸ h1)
  · exact Or.inl (he1 ▸ h2)
  · exact Or.inr ⟨he1.trans he2, Nat.le_trans hp1 hp2⟩

theorem qcRankLe_not_lt {a b : QcRef} (h : ¬ qcRankLt a b) : qcRankLe b a := by
  by_cases hlt : b.round < a.round
  · exact Or.inl hlt
  · have hle : a.round ≤ b.round := Round.not_lt.mp hlt
    rcases Round.lt_or_eq_of_le hle with hlt' | heq
    · exfalso; exact h (Or.inl hlt')
    · refine Or.inr ⟨heq.symm, ?_⟩
      by_cases hp : b.phase ≤ a.phase
      · exact hp
      · exfalso
        apply h
        refine Or.inr ⟨heq, ?_⟩
        change a.phase.toNat < b.phase.toNat
        change ¬ (b.phase.toNat ≤ a.phase.toNat) at hp
        omega

/-- Models `postfiat_types::ConsensusV2Vote` (with cryptographic signature validity modeled explicitly). -/
structure Vote where
  round : Round
  phase : Phase
  block : Option BlockId
  validator : ValidatorId
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::ConsensusV2QuorumCertificate`. -/
structure QC where
  round : Round
  phase : Phase
  block : Option BlockId
  votes : List Vote
  certId : CertId
  deriving DecidableEq, Repr, Inhabited

/-- Models `consensus_v2_qc_ref` (`consensus_v2.rs`). -/
def QC.toRef? (qc : QC) : Option QcRef :=
  qc.block.map fun b =>
    { certId := qc.certId, round := qc.round, phase := qc.phase, block := b }

/-- Models `postfiat_types::ConsensusV2TimeoutVote`. -/
structure TimeoutVote where
  round : Round
  phase : Phase
  highQc : Option QcRef
  validator : ValidatorId
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::ConsensusV2TimeoutCertificate`. -/
structure TimeoutCertificate where
  round : Round
  phase : Phase
  highQc : Option QcRef
  votes : List TimeoutVote
  certId : CertId
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::ConsensusV2Proposal`. -/
structure Proposal where
  round : Round
  block : BlockId
  validQc : Option QcRef
  tcId : Option CertId
  proposer : ValidatorId
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::ConsensusV2SafetyState`. -/
structure SafetyState where
  currentHeight : Height
  highestPrepareRound : Option Round
  highestPrecommitRound : Option Round
  highestTimeoutRound : Option Round
  lockedQc : Option QcRef
  highQc : Option QcRef
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::ConsensusV2Commit`. -/
structure Commit where
  proposal : Proposal
  priorQcs : List QC
  tc : Option TimeoutCertificate
  prepareQc : QC
  precommitQc : QC
  deriving DecidableEq, Repr, Inhabited

/-- Models `bft_fault_tolerance` in `crates/ordering_fast/src/lib.rs`. -/
def bftFaultTolerance (n : Nat) : Nat := (n - 1) / 3

/-- Models `bft_quorum_threshold` in `crates/ordering_fast/src/lib.rs`. -/
def bftQuorumThreshold (n : Nat) : Nat := (2 * n) / 3 + 1

/-- Models `ConsensusV2ValidatorSet` in `crates/ordering_fast/src/consensus_v2.rs`. -/
structure Committee where
  validators : List ValidatorId
  quorum : Nat
  deriving DecidableEq, Repr, Inhabited

def Committee.mkBft (validators : List ValidatorId) : Committee :=
  { validators := validators, quorum := bftQuorumThreshold validators.length }

/-- Models `leader_for_view` in `crates/ordering_fast/src/lib.rs`. -/
def Committee.leaderForView? (c : Committee) (h : Height) (v : View) : Option ValidatorId :=
  if _hne : c.validators.length = 0 then
    none
  else
    let count := c.validators.length
    let idx := ((h % count) + (v % count)) % count
    c.validators[idx]?

/-- Models `BlockProposalVoteLock` map in `crates/node/src/vote_locks.rs` (consensus v2 mode:
    one `proposalHash` per `(height, view, validator)` slot). -/
abbrev VoteLockStore := List (Height × View × ValidatorId × ProposalHash)

def VoteLockStore.lookup (store : VoteLockStore) (h : Height) (v : View) (val : ValidatorId) :
    Option ProposalHash :=
  (store.find? fun entry => entry.1 == h && entry.2.1 == v && entry.2.2.1 == val).map
    fun entry => entry.2.2.2

end ConsensusV2
