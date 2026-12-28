/-
  Part D: a hand-written Lean 4 model of three post-cade001b bridge hardening
  and Option D changes:
  1. `#586` — Genesis-bound `compact_vote_activation_height` in the pfUSDC and
     Uniswap finality proof guests.
  2. `#608` — Single-registry-update governance batch payload exclusivity on
     committee transition blocks (including raw JSON key rejection for
     feature-gated `root_approval`, `validator_change`, `profile_approval`,
     and any unknown key).
  3. `#571` — `PFSOLRC2` 32-byte Option D root-account recipient encoding
     (`pf<64-hex>`) vs legacy 20-byte `PFSOLRC1` (`pf<40-hex>`), genesis-gated
     Solana deposit routing, and aggregated `(asset, recipient)` bridge hold
     value conservation.

  This is NOT a verification of the Rust code. It was written by hand from
  these sources at commit `2d80c1a98` and is not mechanically linked to them:
  - `crates/pfusdc_proofs/src/lib.rs` (`authenticated_compact_vote_activation_height`,
    `COMMITTEE_TRANSITION_PAYLOAD_KEYS`, `verify_committee_transition`)
  - `crates/pftl_uniswap_proofs/src/lib.rs` (`verify_checkpoint_finality`,
    `verify_receipt_witness`)
  - `crates/types/src/external_lane_egress_types.rs` (`Genesis::validated_hash`)
  - `crates/types/src/root_accounts/address.rs` (`RootAddress::is_canonical`)
  - `crates/types/src/solana_bridge.rs` (`SolanaDepositPublicValues::decode`)
  - `crates/execution/src/solana_bridge.rs` (`credit_verified`)
  - `crates/execution/src/issued_asset_ledger_helpers.rs` (`credit_bridge_hold`)
  - `crates/execution/src/nft_escrow_asset_execution.rs` (`BridgeHoldClaim`,
    `BridgeHoldReturn`)
  - `programs/pfusdc-sol-ingress/src/lib.rs` (`RECEIPT_MAGIC`, `RECEIPT_LEN`)
  - `solana/pfusdc-vault/src/lib.rs` (`RECEIPT_MAGIC`, `RECEIPT_LEN`,
    `DEPOSIT_ARGS_LEN`, `write_receipt_data`)

  Assumptions and abstractions:
  - `HashCollisionResistant hashGenesis` is an explicit cryptographic
    hypothesis for `Genesis::validated_hash` (SHA/domain-separated JSON hash).
  - Unbounded `Nat` is used for heights, amounts, batch IDs, and asset IDs.
  - Asset-gate eligibility predicates (`Allow`, `RouteToHold`, `AllowReturnOnly`)
    are represented directly as transition constructors in the hold state machine.
-/

namespace BridgeFinality.OptionDSolanaAndGenesis

/-! ## Section 1: Genesis-Bound `compact_vote_activation_height` (`#586`) -/

/--
  Modeled `Genesis` record carrying the fields bound by
  `authenticated_compact_vote_activation_height` (`crates/pfusdc_proofs/src/lib.rs`)
  and Option D routing (`crates/execution/src/solana_bridge.rs`).
-/
structure Genesis where
  chainId : Nat
  protocolVersion : Nat
  compactVoteActivationHeight : Option Nat
  rootAccountHash : Option Nat
  valid : Bool
  deriving Repr, DecidableEq

/-- The finality domain committed by a verifier / proof statement. -/
structure FinalityDomain where
  chainId : Nat
  genesisHash : Nat
  protocolVersion : Nat
  deriving Repr, DecidableEq

inductive GenesisBindErr where
  | invalidGenesis
  | genesisMismatch
  deriving Repr, DecidableEq

/-- Models `Genesis::validated_hash` (`crates/types/src/external_lane_egress_types.rs`). -/
def Genesis.validatedHash (hashGenesis : Genesis → Nat) (g : Genesis) : Option Nat :=
  if g.valid then some (hashGenesis g) else none

/--
  Models `authenticated_compact_vote_activation_height`
  (`crates/pfusdc_proofs/src/lib.rs:235-248`).
-/
def authenticatedCompactVoteActivationHeight
    (hashGenesis : Genesis → Nat)
    (domain : FinalityDomain)
    (witnessGenesis : Genesis) : Except GenesisBindErr (Option Nat) :=
  match witnessGenesis.validatedHash hashGenesis with
  | none => .error .invalidGenesis
  | some h =>
    if h != domain.genesisHash ||
       witnessGenesis.chainId != domain.chainId ||
       witnessGenesis.protocolVersion != domain.protocolVersion then
      .error .genesisMismatch
    else
      .ok witnessGenesis.compactVoteActivationHeight

/--
  Models `ConsensusV2ValidatorSet::compact_at`
  (`crates/ordering_fast/src/consensus_v2/compact.rs:15-18`).
-/
def usesCompactVotes (activationHeight : Option Nat) (blockHeight : Nat) : Bool :=
  match activationHeight with
  | none => false
  | some start => decide (blockHeight ≥ start)

/-- Cryptographic collision-resistance hypothesis for `Genesis::unvalidated_hash`. -/
def HashCollisionResistant (hashGenesis : Genesis → Nat) : Prop :=
  ∀ g₁ g₂ : Genesis, hashGenesis g₁ = hashGenesis g₂ → g₁ = g₂

/--
  Any accepted witness must be valid and match the finality domain's
  `genesisHash`, `chainId`, and `protocolVersion`, returning its own
  `compactVoteActivationHeight`.
-/
theorem authenticated_genesis_binds_fields
    (hashGenesis : Genesis → Nat)
    (domain : FinalityDomain)
    (witness : Genesis)
    (actHeight : Option Nat)
    (hok : authenticatedCompactVoteActivationHeight hashGenesis domain witness = .ok actHeight) :
    witness.valid = true ∧
    hashGenesis witness = domain.genesisHash ∧
    witness.chainId = domain.chainId ∧
    witness.protocolVersion = domain.protocolVersion ∧
    actHeight = witness.compactVoteActivationHeight := by
  unfold authenticatedCompactVoteActivationHeight Genesis.validatedHash at hok
  cases hv : witness.valid with
  | false => simp [hv] at hok
  | true =>
    simp only [hv, ↓reduceIte] at hok
    split at hok
    · simp at hok
    · rename_i hNotBad
      cases hok
      have hHash : hashGenesis witness = domain.genesisHash := by
        by_cases hEq : hashGenesis witness = domain.genesisHash
        · exact hEq
        · exfalso
          have h1 : (hashGenesis witness != domain.genesisHash) = true := by
            simp [bne_iff_ne, hEq]
          simp [h1] at hNotBad
      have hChain : witness.chainId = domain.chainId := by
        by_cases hEq : witness.chainId = domain.chainId
        · exact hEq
        · exfalso
          have h2 : (witness.chainId != domain.chainId) = true := by
            simp [bne_iff_ne, hEq]
          simp [h2] at hNotBad
      have hProto : witness.protocolVersion = domain.protocolVersion := by
        by_cases hEq : witness.protocolVersion = domain.protocolVersion
        · exact hEq
        · exfalso
          have h3 : (witness.protocolVersion != domain.protocolVersion) = true := by
            simp [bne_iff_ne, hEq]
          simp [h3] at hNotBad
      exact ⟨rfl, hHash, hChain, hProto, rfl⟩

/--
  Theorem (`#586`): Under collision resistance of `hashGenesis`, a proof only
  accepts a genesis witness that is identical to the committed genesis and
  whose hash, `chainId`, and `protocolVersion` match the committed finality
  domain.
-/
theorem genesis_hash_binding_unique
    (hashGenesis : Genesis → Nat)
    (hCR : HashCollisionResistant hashGenesis)
    (domain : FinalityDomain)
    (committed witness : Genesis)
    (hCommitHash : domain.genesisHash = hashGenesis committed)
    (actHeight : Option Nat)
    (hok : authenticatedCompactVoteActivationHeight hashGenesis domain witness = .ok actHeight) :
    witness = committed ∧
    witness.valid = true ∧
    hashGenesis witness = domain.genesisHash ∧
    witness.chainId = domain.chainId ∧
    witness.protocolVersion = domain.protocolVersion := by
  have ⟨hValid, hHash, hChain, hProto, _⟩ :=
    authenticated_genesis_binds_fields hashGenesis domain witness actHeight hok
  have hEq : witness = committed := hCR witness committed (hHash.trans hCommitHash)
  exact ⟨hEq, hValid, hHash, hChain, hProto⟩

/--
  Theorem (`#586`): No proof can accept a forged `compact_vote_activation_height`
  distinct from the committed genesis's activation height.
-/
theorem activation_height_determined_by_genesis
    (hashGenesis : Genesis → Nat)
    (hCR : HashCollisionResistant hashGenesis)
    (domain : FinalityDomain)
    (committed witness : Genesis)
    (hCommitHash : domain.genesisHash = hashGenesis committed)
    (actHeight : Option Nat)
    (hok : authenticatedCompactVoteActivationHeight hashGenesis domain witness = .ok actHeight) :
    actHeight = committed.compactVoteActivationHeight := by
  have ⟨_, _, _, _, hAct⟩ :=
    authenticated_genesis_binds_fields hashGenesis domain witness actHeight hok
  have ⟨hEq, _, _, _, _⟩ :=
    genesis_hash_binding_unique hashGenesis hCR domain committed witness hCommitHash actHeight hok
  rw [hAct, hEq]

/-- Corollary: any witness carrying a forged activation height is rejected. -/
theorem forged_activation_height_rejected
    (hashGenesis : Genesis → Nat)
    (hCR : HashCollisionResistant hashGenesis)
    (domain : FinalityDomain)
    (committed witness : Genesis)
    (hCommitHash : domain.genesisHash = hashGenesis committed)
    (hForged : witness.compactVoteActivationHeight ≠ committed.compactVoteActivationHeight) :
    ∀ actHeight,
      authenticatedCompactVoteActivationHeight hashGenesis domain witness ≠ .ok actHeight := by
  intro actHeight hok
  have ⟨_, _, _, _, hAct⟩ :=
    authenticated_genesis_binds_fields hashGenesis domain witness actHeight hok
  have hDet :=
    activation_height_determined_by_genesis hashGenesis hCR domain committed witness hCommitHash
      actHeight hok
  exact hForged (hAct.symm.trans hDet)

/--
  Corollary: the compact-vote certificate format chosen at every block height
  is uniquely determined by the committed genesis.
-/
theorem certificate_format_determined_by_committed_genesis
    (hashGenesis : Genesis → Nat)
    (hCR : HashCollisionResistant hashGenesis)
    (domain : FinalityDomain)
    (committed witness : Genesis)
    (hCommitHash : domain.genesisHash = hashGenesis committed)
    (actHeight : Option Nat)
    (hok : authenticatedCompactVoteActivationHeight hashGenesis domain witness = .ok actHeight)
    (blockHeight : Nat) :
    usesCompactVotes actHeight blockHeight =
      usesCompactVotes committed.compactVoteActivationHeight blockHeight := by
  rw [activation_height_determined_by_genesis hashGenesis hCR domain committed witness
    hCommitHash actHeight hok]

/-! ## Section 2: Governance Batch Payload Exclusivity (`#608`) -/

/--
  Models `RegistryAuthorizationEpoch` (`crates/pfusdc_proofs/src/lib.rs:268-276`).
-/
inductive RegistryAuthorizationEpoch where
  | blockDomainEpoch
  | activatedBelowProposal
  deriving Repr, DecidableEq

/--
  Models `COMMITTEE_TRANSITION_PAYLOAD_KEYS` (`crates/pfusdc_proofs/src/lib.rs:582-593`).
-/
def committeeTransitionAllowedKeys : List String :=
  [ "batch_id"
  , "validator_registry_updates"
  , "amendments"
  , "cobalt_authority_transitions"
  , "governance_agent_dry_runs"
  , "fastswap_bootstraps"
  , "fastpay_recovery_bootstraps"
  , "vault_bridge_route_profile_activations"
  , "storage_commitment_activations"
  , "storage_commitment_cancellations"
  ]

def isAllowedTransitionPayloadKey (k : String) : Bool :=
  committeeTransitionAllowedKeys.contains k

/--
  Models a signed `GovernanceActionBatch` payload presented to
  `verify_committee_transition`, including both typed fields and feature-gated
  / unknown raw JSON object keys (`root_approval`, `validator_change`,
  `profile_approval`, `extraPayloadKeys`).
-/
structure CommitteeTransitionPayload where
  batchId : Nat
  validatorRegistryUpdates : List Nat
  amendments : List Nat
  cobaltAuthorityTransitions : List Nat
  governanceAgentDryRuns : List Nat
  fastswapBootstraps : List Nat
  fastpayRecoveryBootstraps : List Nat
  vaultBridgeRouteProfileActivations : List Nat
  storageCommitmentActivations : List Nat
  storageCommitmentCancellations : List Nat
  rootApproval : Option Nat
  validatorChange : Option Nat
  profileApproval : Option Nat
  extraPayloadKeys : List String
  deriving Repr, DecidableEq

/--
  Raw JSON keys present in the signed governance payload text.
  Even when a build without `new-devnet-accounts` skips `root_approval`,
  `validator_change`, and `profile_approval` during typed deserialization,
  those keys remain present in the signed JSON map checked by `only_known_keys`.
-/
def rawSignedPayloadKeys (p : CommitteeTransitionPayload) : List String :=
  ["batch_id", "validator_registry_updates"]
  ++ (if p.rootApproval.isSome then ["root_approval"] else [])
  ++ (if p.validatorChange.isSome then ["validator_change"] else [])
  ++ (if p.profileApproval.isSome then ["profile_approval"] else [])
  ++ p.extraPayloadKeys

inductive CommitteeTransitionErr where
  | notEpochAdvancingGovernanceBlock
  | mustContainSingleRegistryUpdate
  deriving Repr, DecidableEq

/--
  Models the governance batch exclusivity checks in `verify_committee_transition`
  (`crates/pfusdc_proofs/src/lib.rs:595-646`).
-/
def verifyCommitteeTransitionPayload
    (authEpoch : RegistryAuthorizationEpoch)
    (headerBatchId : Nat)
    (headerBatchKind : String)
    (committeeEpoch nextCommitteeEpoch : Nat)
    (p : CommitteeTransitionPayload) : Except CommitteeTransitionErr Nat :=
  if headerBatchKind != "governance" || nextCommitteeEpoch != committeeEpoch + 1 then
    .error .notEpochAdvancingGovernanceBlock
  else
    let onlyKnownKeys := (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey
    let onlyRegistryUpdate :=
      match authEpoch with
      | .blockDomainEpoch => true
      | .activatedBelowProposal =>
        p.cobaltAuthorityTransitions.isEmpty &&
        p.storageCommitmentActivations.isEmpty &&
        p.storageCommitmentCancellations.isEmpty
    if p.batchId != headerBatchId ||
       !onlyKnownKeys ||
       p.validatorRegistryUpdates.length != 1 ||
       !onlyRegistryUpdate ||
       !p.amendments.isEmpty ||
       !p.governanceAgentDryRuns.isEmpty ||
       !p.fastswapBootstraps.isEmpty ||
       !p.fastpayRecoveryBootstraps.isEmpty ||
       !p.vaultBridgeRouteProfileActivations.isEmpty then
      .error .mustContainSingleRegistryUpdate
    else
      match p.validatorRegistryUpdates with
      | [u] => .ok u
      | _ => .error .mustContainSingleRegistryUpdate

theorem root_approval_key_disallowed :
    isAllowedTransitionPayloadKey "root_approval" = false := by
  decide

theorem validator_change_key_disallowed :
    isAllowedTransitionPayloadKey "validator_change" = false := by
  decide

theorem profile_approval_key_disallowed :
    isAllowedTransitionPayloadKey "profile_approval" = false := by
  decide

/--
  Helper: if `rawSignedPayloadKeys p` passes `all isAllowedTransitionPayloadKey`,
  then `rootApproval`, `validatorChange`, `profileApproval` are all `none` and
  every key in `extraPayloadKeys` is allowed.
-/
theorem only_known_keys_implies_no_extra_fields
    (p : CommitteeTransitionPayload)
    (hAll : (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey = true) :
    p.rootApproval = none ∧
    p.validatorChange = none ∧
    p.profileApproval = none ∧
    (∀ k ∈ p.extraPayloadKeys, isAllowedTransitionPayloadKey k = true) := by
  have hMem : ∀ k ∈ rawSignedPayloadKeys p, isAllowedTransitionPayloadKey k = true := by
    intro k hk
    exact List.all_eq_true.mp hAll k hk
  have hRoot : p.rootApproval = none := by
    cases hr : p.rootApproval with
    | none => rfl
    | some v =>
      have hin : "root_approval" ∈ rawSignedPayloadKeys p := by
        simp [rawSignedPayloadKeys, hr]
      have hbad := hMem "root_approval" hin
      rw [root_approval_key_disallowed] at hbad
      exact Bool.noConfusion hbad
  have hVal : p.validatorChange = none := by
    cases hv : p.validatorChange with
    | none => rfl
    | some v =>
      have hin : "validator_change" ∈ rawSignedPayloadKeys p := by
        simp [rawSignedPayloadKeys, hv]
      have hbad := hMem "validator_change" hin
      rw [validator_change_key_disallowed] at hbad
      exact Bool.noConfusion hbad
  have hProf : p.profileApproval = none := by
    cases hp : p.profileApproval with
    | none => rfl
    | some v =>
      have hin : "profile_approval" ∈ rawSignedPayloadKeys p := by
        simp [rawSignedPayloadKeys, hp]
      have hbad := hMem "profile_approval" hin
      rw [profile_approval_key_disallowed] at hbad
      exact Bool.noConfusion hbad
  have hExtra : ∀ k ∈ p.extraPayloadKeys, isAllowedTransitionPayloadKey k = true := by
    intro k hk
    apply hMem
    simp [rawSignedPayloadKeys, hk]
  exact ⟨hRoot, hVal, hProf, hExtra⟩

/--
  Elimination lemma for `verifyCommitteeTransitionPayload` returning `.ok u`.
-/
theorem verifyCommitteeTransitionPayload_ok_elim
    {authEpoch : RegistryAuthorizationEpoch}
    {headerBatchId : Nat}
    {headerBatchKind : String}
    {committeeEpoch nextCommitteeEpoch u : Nat}
    {p : CommitteeTransitionPayload}
    (hok : verifyCommitteeTransitionPayload authEpoch headerBatchId headerBatchKind
      committeeEpoch nextCommitteeEpoch p = .ok u) :
    headerBatchKind = "governance" ∧
    nextCommitteeEpoch = committeeEpoch + 1 ∧
    p.batchId = headerBatchId ∧
    p.validatorRegistryUpdates = [u] ∧
    p.rootApproval = none ∧
    p.validatorChange = none ∧
    p.profileApproval = none ∧
    (∀ k ∈ p.extraPayloadKeys, isAllowedTransitionPayloadKey k = true) ∧
    p.amendments = [] ∧
    p.governanceAgentDryRuns = [] ∧
    p.fastswapBootstraps = [] ∧
    p.fastpayRecoveryBootstraps = [] ∧
    p.vaultBridgeRouteProfileActivations = [] ∧
    (authEpoch = .activatedBelowProposal →
      p.cobaltAuthorityTransitions = [] ∧
      p.storageCommitmentActivations = [] ∧
      p.storageCommitmentCancellations = []) := by
  unfold verifyCommitteeTransitionPayload at hok
  split at hok
  · simp at hok
  · rename_i hHdrNotBad
    dsimp only at hok
    have hKind : headerBatchKind = "governance" := by
      by_cases hEq : headerBatchKind = "governance"
      · exact hEq
      · exfalso
        have h1 : (headerBatchKind != "governance") = true := by simp [bne_iff_ne, hEq]
        simp [h1] at hHdrNotBad
    have hNext : nextCommitteeEpoch = committeeEpoch + 1 := by
      by_cases hEq : nextCommitteeEpoch = committeeEpoch + 1
      · exact hEq
      · exfalso
        have h2 : (nextCommitteeEpoch != committeeEpoch + 1) = true := by simp [bne_iff_ne, hEq]
        simp [h2] at hHdrNotBad
    cases hAuth : authEpoch <;> rw [hAuth] at hok <;> dsimp only at hok
    · split at hok
      · simp at hok
      · rename_i hBodyNotBad
        have hBatchId : p.batchId = headerBatchId := by
          by_cases hEq : p.batchId = headerBatchId
          · exact hEq
          · exfalso
            have h1 : (p.batchId != headerBatchId) = true := by simp [bne_iff_ne, hEq]
            simp [h1] at hBodyNotBad
        have hKnown : (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey = true := by
          cases hK : (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey with
          | true => rfl
          | false => simp [hK] at hBodyNotBad
        have ⟨hRoot, hVal, hProf, hExtra⟩ := only_known_keys_implies_no_extra_fields p hKnown
        have hUpd : p.validatorRegistryUpdates = [u] := by
          cases hList : p.validatorRegistryUpdates with
          | nil => simp [hList] at hok
          | cons x xs =>
            cases xs with
            | nil =>
              simp [hList] at hok
              cases hok
              rfl
            | cons y ys => simp [hList] at hok
        have hAmend : p.amendments = [] := by
          cases hA : p.amendments with
          | nil => rfl
          | cons _ _ => simp [hA] at hBodyNotBad
        have hDry : p.governanceAgentDryRuns = [] := by
          cases hD : p.governanceAgentDryRuns with
          | nil => rfl
          | cons _ _ => simp [hD] at hBodyNotBad
        have hSwap : p.fastswapBootstraps = [] := by
          cases hS : p.fastswapBootstraps with
          | nil => rfl
          | cons _ _ => simp [hS] at hBodyNotBad
        have hFp : p.fastpayRecoveryBootstraps = [] := by
          cases hF : p.fastpayRecoveryBootstraps with
          | nil => rfl
          | cons _ _ => simp [hF] at hBodyNotBad
        have hVb : p.vaultBridgeRouteProfileActivations = [] := by
          cases hV : p.vaultBridgeRouteProfileActivations with
          | nil => rfl
          | cons _ _ => simp [hV] at hBodyNotBad
        exact ⟨hKind, hNext, hBatchId, hUpd, hRoot, hVal, hProf, hExtra,
               hAmend, hDry, hSwap, hFp, hVb, fun hContra => by cases hContra⟩
    · split at hok
      · simp at hok
      · rename_i hBodyNotBad
        have hBatchId : p.batchId = headerBatchId := by
          by_cases hEq : p.batchId = headerBatchId
          · exact hEq
          · exfalso
            have h1 : (p.batchId != headerBatchId) = true := by simp [bne_iff_ne, hEq]
            simp [h1] at hBodyNotBad
        have hKnown : (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey = true := by
          cases hK : (rawSignedPayloadKeys p).all isAllowedTransitionPayloadKey with
          | true => rfl
          | false => simp [hK] at hBodyNotBad
        have ⟨hRoot, hVal, hProf, hExtra⟩ := only_known_keys_implies_no_extra_fields p hKnown
        have hUpd : p.validatorRegistryUpdates = [u] := by
          cases hList : p.validatorRegistryUpdates with
          | nil => simp [hList] at hok
          | cons x xs =>
            cases xs with
            | nil =>
              simp [hList] at hok
              cases hok
              rfl
            | cons y ys => simp [hList] at hok
        have hAmend : p.amendments = [] := by
          cases hA : p.amendments with
          | nil => rfl
          | cons _ _ => simp [hA] at hBodyNotBad
        have hDry : p.governanceAgentDryRuns = [] := by
          cases hD : p.governanceAgentDryRuns with
          | nil => rfl
          | cons _ _ => simp [hD] at hBodyNotBad
        have hSwap : p.fastswapBootstraps = [] := by
          cases hS : p.fastswapBootstraps with
          | nil => rfl
          | cons _ _ => simp [hS] at hBodyNotBad
        have hFp : p.fastpayRecoveryBootstraps = [] := by
          cases hF : p.fastpayRecoveryBootstraps with
          | nil => rfl
          | cons _ _ => simp [hF] at hBodyNotBad
        have hVb : p.vaultBridgeRouteProfileActivations = [] := by
          cases hV : p.vaultBridgeRouteProfileActivations with
          | nil => rfl
          | cons _ _ => simp [hV] at hBodyNotBad
        have hCob : p.cobaltAuthorityTransitions = [] := by
          cases hC : p.cobaltAuthorityTransitions with
          | nil => rfl
          | cons _ _ => simp [hC] at hBodyNotBad
        have hStA : p.storageCommitmentActivations = [] := by
          cases hSA : p.storageCommitmentActivations with
          | nil => rfl
          | cons _ _ => simp [hSA] at hBodyNotBad
        have hStC : p.storageCommitmentCancellations = [] := by
          cases hSC : p.storageCommitmentCancellations with
          | nil => rfl
          | cons _ _ => simp [hSC] at hBodyNotBad
        exact ⟨hKind, hNext, hBatchId, hUpd, hRoot, hVal, hProf, hExtra,
               hAmend, hDry, hSwap, hFp, hVb, fun _ => ⟨hCob, hStA, hStC⟩⟩

/--
  Predicate expressing that a committee transition payload carries an extra
  disallowed field (`root_approval`, `validator_change`, `profile_approval`,
  an unknown raw key, or any non-empty secondary action list under `authEpoch`).
-/
def HasExtraTransitionPayloadField
    (authEpoch : RegistryAuthorizationEpoch)
    (p : CommitteeTransitionPayload) : Prop :=
  p.rootApproval.isSome = true ∨
  p.validatorChange.isSome = true ∨
  p.profileApproval.isSome = true ∨
  (∃ k ∈ p.extraPayloadKeys, isAllowedTransitionPayloadKey k = false) ∨
  p.amendments ≠ [] ∨
  p.governanceAgentDryRuns ≠ [] ∨
  p.fastswapBootstraps ≠ [] ∨
  p.fastpayRecoveryBootstraps ≠ [] ∨
  p.vaultBridgeRouteProfileActivations ≠ [] ∨
  (authEpoch = .activatedBelowProposal ∧
    (p.cobaltAuthorityTransitions ≠ [] ∨
     p.storageCommitmentActivations ≠ [] ∨
     p.storageCommitmentCancellations ≠ []))

/--
  Theorem (`#608`): Any validator-set transition batch carrying `root_approval`,
  `validator_change`, `profile_approval`, any unknown raw JSON key, or any
  non-empty secondary action list fails closed.
-/
theorem validator_update_rejects_extra_payload_fields
    (authEpoch : RegistryAuthorizationEpoch)
    (headerBatchId : Nat)
    (headerBatchKind : String)
    (committeeEpoch nextCommitteeEpoch : Nat)
    (p : CommitteeTransitionPayload)
    (hExtra : HasExtraTransitionPayloadField authEpoch p) :
    ∀ u,
      verifyCommitteeTransitionPayload authEpoch headerBatchId headerBatchKind
        committeeEpoch nextCommitteeEpoch p ≠ .ok u := by
  intro u hok
  have ⟨_, _, _, _, hRoot, hVal, hProf, hKeys, hAmend, hDry, hSwap, hFp, hVb, hLater⟩ :=
    verifyCommitteeTransitionPayload_ok_elim hok
  rcases hExtra with h | h | h | h | h | h | h | h | h | ⟨hRule, hSub⟩
  · rw [hRoot] at h; simp at h
  · rw [hVal] at h; simp at h
  · rw [hProf] at h; simp at h
  · rcases h with ⟨k, hkMem, hkFalse⟩
    have hkTrue := hKeys k hkMem
    rw [hkTrue] at hkFalse; exact Bool.noConfusion hkFalse
  · exact h hAmend
  · exact h hDry
  · exact h hSwap
  · exact h hFp
  · exact h hVb
  · have ⟨hCob, hStA, hStC⟩ := hLater hRule
    rcases hSub with hc | hsa | hsc
    · exact hc hCob
    · exact hsa hStA
    · exact hsc hStC

/--
  Theorem (`#608`): Under the chain's transition rule (`activatedBelowProposal`),
  a committee transition payload is accepted only when it contains strictly one
  validator registry update, no `root_approval` / `validator_change` /
  `profile_approval` / unknown raw keys, and every secondary action list is empty.
-/
theorem only_single_registry_update_accepted
    (headerBatchId : Nat)
    (headerBatchKind : String)
    (committeeEpoch nextCommitteeEpoch u : Nat)
    (p : CommitteeTransitionPayload)
    (hok : verifyCommitteeTransitionPayload .activatedBelowProposal headerBatchId headerBatchKind
      committeeEpoch nextCommitteeEpoch p = .ok u) :
    headerBatchKind = "governance" ∧
    nextCommitteeEpoch = committeeEpoch + 1 ∧
    p.batchId = headerBatchId ∧
    p.validatorRegistryUpdates = [u] ∧
    p.rootApproval = none ∧
    p.validatorChange = none ∧
    p.profileApproval = none ∧
    (∀ k ∈ p.extraPayloadKeys, isAllowedTransitionPayloadKey k = true) ∧
    p.amendments = [] ∧
    p.cobaltAuthorityTransitions = [] ∧
    p.governanceAgentDryRuns = [] ∧
    p.fastswapBootstraps = [] ∧
    p.fastpayRecoveryBootstraps = [] ∧
    p.vaultBridgeRouteProfileActivations = [] ∧
    p.storageCommitmentActivations = [] ∧
    p.storageCommitmentCancellations = [] := by
  have ⟨hKind, hNext, hBatchId, hUpd, hRoot, hVal, hProf, hKeys,
        hAmend, hDry, hSwap, hFp, hVb, hLater⟩ :=
    verifyCommitteeTransitionPayload_ok_elim hok
  have ⟨hCob, hStA, hStC⟩ := hLater rfl
  exact ⟨hKind, hNext, hBatchId, hUpd, hRoot, hVal, hProf, hKeys,
         hAmend, hCob, hDry, hSwap, hFp, hVb, hStA, hStC⟩

/-! ## Section 3: `PFSOLRC2` 32-Byte Option D Recipient & Route Gating (`#571`) -/

/-- Lowercase hex digit encoder for a 4-bit nibble (`0..15`). -/
def lowerHexNibble (n : Nat) : Char :=
  match n with
  | 0  => '0' | 1  => '1' | 2  => '2' | 3  => '3'
  | 4  => '4' | 5  => '5' | 6  => '6' | 7  => '7'
  | 8  => '8' | 9  => '9' | 10 => 'a' | 11 => 'b'
  | 12 => 'c' | 13 => 'd' | 14 => 'e' | 15 => 'f'
  | _  => '0'

/-- Lowercase hex digit parser (`'0'..'9'`, `'a'..'f'`). -/
def parseLowerHexNibble (c : Char) : Option Nat :=
  match c with
  | '0' => some 0  | '1' => some 1  | '2' => some 2  | '3' => some 3
  | '4' => some 4  | '5' => some 5  | '6' => some 6  | '7' => some 7
  | '8' => some 8  | '9' => some 9  | 'a' => some 10 | 'b' => some 11
  | 'c' => some 12 | 'd' => some 13 | 'e' => some 14 | 'f' => some 15
  | _   => none

def isLowerHexChar (c : Char) : Bool :=
  (parseLowerHexNibble c).isSome

theorem parseLowerHexNibble_lowerHexNibble (n : Nat) (hn : n < 16) :
    parseLowerHexNibble (lowerHexNibble n) = some n := by
  match n with
  | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 => rfl
  | n + 16 => omega

theorem isLowerHexChar_lowerHexNibble (n : Nat) (hn : n < 16) :
    isLowerHexChar (lowerHexNibble n) = true := by
  unfold isLowerHexChar
  rw [parseLowerHexNibble_lowerHexNibble n hn]
  rfl

def decodeByteHex (hi lo : Char) : Option UInt8 :=
  match parseLowerHexNibble hi, parseLowerHexNibble lo with
  | some h, some l => some (UInt8.ofNat (h * 16 + l))
  | _, _ => none

/-- Lowercase hex encoding of a byte list (2 chars per byte). -/
def encodeBytesHex : List UInt8 → List Char
  | [] => []
  | b :: rest =>
    lowerHexNibble (b.toNat / 16) ::
    lowerHexNibble (b.toNat % 16) ::
    encodeBytesHex rest

/-- Inverse lowercase hex decoding of a character list. -/
def decodeBytesHex : List Char → Option (List UInt8)
  | [] => some []
  | hi :: lo :: rest =>
    match decodeByteHex hi lo, decodeBytesHex rest with
    | some b, some bs => some (b :: bs)
    | _, _ => none
  | [_] => none

theorem encodeBytesHex_length (bs : List UInt8) :
    (encodeBytesHex bs).length = 2 * bs.length := by
  induction bs with
  | nil => rfl
  | cons b rest ih =>
    simp only [encodeBytesHex, List.length_cons, ih]
    omega

theorem encodeBytesHex_all_lowerHex (bs : List UInt8) :
    (encodeBytesHex bs).all isLowerHexChar = true := by
  induction bs with
  | nil => rfl
  | cons b rest ih =>
    have hb : b.toNat < 256 := b.toBitVec.isLt
    have hhi : b.toNat / 16 < 16 := by omega
    have hlo : b.toNat % 16 < 16 := by omega
    simp only [encodeBytesHex, List.all_cons, isLowerHexChar_lowerHexNibble _ hhi,
      isLowerHexChar_lowerHexNibble _ hlo, ih, Bool.and_self]

theorem decodeBytesHex_length {cs : List Char} {bs : List UInt8}
    (h : decodeBytesHex cs = some bs) :
    cs.length = 2 * bs.length := by
  match cs with
  | [] =>
    simp only [decodeBytesHex, Option.some.injEq] at h
    subst h; rfl
  | [_] => simp [decodeBytesHex] at h
  | hi :: lo :: rest =>
    simp only [decodeBytesHex] at h
    cases hd : decodeByteHex hi lo with
    | none => simp [hd] at h
    | some b =>
      cases hr : decodeBytesHex rest with
      | none => simp [hd, hr] at h
      | some bs' =>
        simp only [hd, hr, Option.some.injEq] at h
        subst h
        have ih := decodeBytesHex_length hr
        simp only [List.length_cons]
        omega

theorem decodeBytesHex_encodeBytesHex (bs : List UInt8) :
    decodeBytesHex (encodeBytesHex bs) = some bs := by
  induction bs with
  | nil => rfl
  | cons b rest ih =>
    have hb : b.toNat < 256 := b.toBitVec.isLt
    have hhi : b.toNat / 16 < 16 := by omega
    have hlo : b.toNat % 16 < 16 := by omega
    have hByteEq : UInt8.ofNat (b.toNat / 16 * 16 + b.toNat % 16) = b := by
      have hArith : b.toNat / 16 * 16 + b.toNat % 16 = b.toNat := by omega
      rw [hArith]
      exact UInt8.ofNat_toNat
    simp only [encodeBytesHex, decodeBytesHex, decodeByteHex,
      parseLowerHexNibble_lowerHexNibble _ hhi,
      parseLowerHexNibble_lowerHexNibble _ hlo,
      hByteEq, ih]

/-- 32-byte Option D root-account recipient payload carried in `PFSOLRC2` / `PFSOLDP3` / `PFSOLDP4`. -/
structure OptionDRecipientBytes where
  bytes : List UInt8
  len_eq : bytes.length = 32
  deriving Repr, DecidableEq

/-- Legacy 20-byte recipient payload carried in `PFSOLRC1` / `PFSOLDP1` / `PFSOLDP2`. -/
structure LegacyRecipientBytes where
  bytes : List UInt8
  len_eq : bytes.length = 20
  deriving Repr, DecidableEq

/-- `format!("pf{}", bytes_to_lower_hex(&row[64..96]))` for 32-byte Option D recipients. -/
def encodeOptionDRecipient (r : OptionDRecipientBytes) : String :=
  String.mk ('p' :: 'f' :: encodeBytesHex r.bytes)

/-- `format!("pf{}", bytes_to_lower_hex(&row[64..84]))` for legacy 20-byte recipients. -/
def encodeLegacyRecipient (r : LegacyRecipientBytes) : String :=
  String.mk ('p' :: 'f' :: encodeBytesHex r.bytes)

/-- Inverse decoder for canonical `pf<64-lower-hex>` Option D recipients. -/
def decodeOptionDRecipient (s : String) : Option OptionDRecipientBytes :=
  match s.toList with
  | 'p' :: 'f' :: digits =>
    if hLen : digits.length = 64 then
      match hDec : decodeBytesHex digits with
      | none => none
      | some bs =>
        have hBsLen : bs.length = 32 := by
          have h2 := decodeBytesHex_length hDec
          omega
        some ⟨bs, hBsLen⟩
    else
      none
  | _ => none

/-- Models `RootAddress::is_canonical` (`crates/types/src/root_accounts/address.rs:47-54`). -/
def isCanonicalOptionDAddress (s : String) : Bool :=
  match s.toList with
  | 'p' :: 'f' :: digits => digits.length == 64 && digits.all isLowerHexChar
  | _ => false

/-- Models legacy 20-byte `pf<40-lower-hex>` address recognition. -/
def isCanonicalLegacyAddress (s : String) : Bool :=
  match s.toList with
  | 'p' :: 'f' :: digits => digits.length == 40 && digits.all isLowerHexChar
  | _ => false

/--
  Theorem (`#571`): `PFSOLRC2` 32-byte Option D `pf<64-hex>` recipient encoding
  round-trips exactly, produces a canonical Option D address, is injective, and
  is disjoint from every legacy 20-byte `pf<40-hex>` recipient.
-/
theorem pfsolrc2_recipient_roundtrip (r : OptionDRecipientBytes) :
    decodeOptionDRecipient (encodeOptionDRecipient r) = some r ∧
    isCanonicalOptionDAddress (encodeOptionDRecipient r) = true ∧
    isCanonicalLegacyAddress (encodeOptionDRecipient r) = false ∧
    (∀ r₂ : OptionDRecipientBytes,
      encodeOptionDRecipient r = encodeOptionDRecipient r₂ → r = r₂) ∧
    (∀ leg : LegacyRecipientBytes,
      encodeOptionDRecipient r ≠ encodeLegacyRecipient leg) := by
  have hHexLen : (encodeBytesHex r.bytes).length = 64 := by
    rw [encodeBytesHex_length, r.len_eq]
  have hDec : decodeOptionDRecipient (encodeOptionDRecipient r) = some r := by
    unfold decodeOptionDRecipient encodeOptionDRecipient
    simp only [String.toList, hHexLen, ↓reduceDIte]
    cases r with
    | mk bytes len_eq =>
      split
      · rename_i hNone
        rw [decodeBytesHex_encodeBytesHex] at hNone
        cases hNone
      · rename_i bs hSome
        rw [decodeBytesHex_encodeBytesHex] at hSome
        cases hSome
        rfl
  have hCanon : isCanonicalOptionDAddress (encodeOptionDRecipient r) = true := by
    unfold isCanonicalOptionDAddress encodeOptionDRecipient
    simp only [String.toList, hHexLen, beq_self_eq_true, encodeBytesHex_all_lowerHex, Bool.and_self]
  have hNotLegacy : isCanonicalLegacyAddress (encodeOptionDRecipient r) = false := by
    unfold isCanonicalLegacyAddress encodeOptionDRecipient
    simp [String.toList, hHexLen]
  have hInj : ∀ r₂ : OptionDRecipientBytes,
      encodeOptionDRecipient r = encodeOptionDRecipient r₂ → r = r₂ := by
    intro r₂ hEq
    have hD1 := hDec
    have hD2 : decodeOptionDRecipient (encodeOptionDRecipient r₂) = some r₂ := by
      unfold decodeOptionDRecipient encodeOptionDRecipient
      have hLen₂ : (encodeBytesHex r₂.bytes).length = 64 := by
        rw [encodeBytesHex_length, r₂.len_eq]
      simp only [String.toList, hLen₂, ↓reduceDIte]
      cases r₂ with
      | mk bytes₂ len_eq₂ =>
        split
        · rename_i hNone
          rw [decodeBytesHex_encodeBytesHex] at hNone
          cases hNone
        · rename_i bs hSome
          rw [decodeBytesHex_encodeBytesHex] at hSome
          cases hSome
          rfl
    rw [hEq] at hD1
    rw [hD2] at hD1
    injection hD1 with hR
    exact hR.symm
  have hDisjoint : ∀ leg : LegacyRecipientBytes,
      encodeOptionDRecipient r ≠ encodeLegacyRecipient leg := by
    intro leg hEq
    have hListEq : (encodeOptionDRecipient r).toList = (encodeLegacyRecipient leg).toList :=
      congrArg String.toList hEq
    unfold encodeOptionDRecipient encodeLegacyRecipient at hListEq
    simp only [String.toList] at hListEq
    have hLenEq := congrArg List.length hListEq
    simp only [List.length_cons, encodeBytesHex_length, r.len_eq, leg.len_eq] at hLenEq
    omega
  exact ⟨hDec, hCanon, hNotLegacy, hInj, hDisjoint⟩

/-- Legacy `pf<40-hex>` addresses are never canonical Option D addresses. -/
theorem legacy_recipient_not_canonical_option_d (leg : LegacyRecipientBytes) :
    isCanonicalOptionDAddress (encodeLegacyRecipient leg) = false := by
  unfold isCanonicalOptionDAddress encodeLegacyRecipient
  have hHexLen : (encodeBytesHex leg.bytes).length = 40 := by
    rw [encodeBytesHex_length, leg.len_eq]
  simp [String.toList, hHexLen]

/--
  Receipt and journal format tags (`solana/pfusdc-vault/src/lib.rs`,
  `programs/pfusdc-sol-ingress/src/lib.rs`, `crates/types/src/solana_bridge.rs`).
-/
inductive SolanaReceiptMagic where
  | pfsolRC1 -- Legacy 132-byte receipt (20-byte recipient)
  | pfsolRC2 -- Option D 144-byte receipt (32-byte recipient)
  deriving Repr, DecidableEq

def SolanaReceiptMagic.receiptByteLen : SolanaReceiptMagic → Nat
  | .pfsolRC1 => 132
  | .pfsolRC2 => 144

def SolanaReceiptMagic.depositArgsByteLen : SolanaReceiptMagic → Nat
  | .pfsolRC1 => 60
  | .pfsolRC2 => 72

def SolanaReceiptMagic.recipientByteLen : SolanaReceiptMagic → Nat
  | .pfsolRC1 => 20
  | .pfsolRC2 => 32

theorem pfsolrc2_receipt_layout_disjoint_from_pfsolrc1 :
    SolanaReceiptMagic.pfsolRC2.receiptByteLen = 144 ∧
    SolanaReceiptMagic.pfsolRC1.receiptByteLen = 132 ∧
    SolanaReceiptMagic.pfsolRC2.depositArgsByteLen = 72 ∧
    SolanaReceiptMagic.pfsolRC1.depositArgsByteLen = 60 ∧
    SolanaReceiptMagic.pfsolRC2.recipientByteLen = 32 ∧
    SolanaReceiptMagic.pfsolRC1.recipientByteLen = 20 := by
  decide

inductive SolanaDepositJournalMagic where
  | pfsolDP1 -- Legacy v1 (20-byte recipient, direct slot)
  | pfsolDP2 -- Legacy v2 (20-byte recipient, ancestry)
  | pfsolDP3 -- Option D v3 (32-byte recipient, direct slot)
  | pfsolDP4 -- Option D v3 (32-byte recipient, ancestry)
  deriving Repr, DecidableEq

def SolanaDepositJournalMagic.rootRecipientFormat : SolanaDepositJournalMagic → Bool
  | .pfsolDP1 => false
  | .pfsolDP2 => false
  | .pfsolDP3 => true
  | .pfsolDP4 => true

def SolanaDepositJournalMagic.receiptRowLen (m : SolanaDepositJournalMagic) : Nat :=
  if m.rootRecipientFormat then 168 else 156

structure SolanaDepositJournal where
  magic : SolanaDepositJournalMagic
  recipients : List String
  deriving Repr, DecidableEq

inductive OptionDSolanaRouteErr where
  | requiresOptionDRootJournal
  | unexpectedOptionDRootJournal
  | emptyReceipts
  | invalidOptionDRecipient
  | invalidLegacyRecipient
  deriving Repr, DecidableEq

/--
  Models Option D vs legacy genesis recipient gating in
  `crates/execution/src/solana_bridge.rs` (`credit_verified`, lines 129-141 and
  176-184) and `crates/types/src/solana_bridge.rs` (`SolanaDepositPublicValues::decode`).
-/
def validateSolanaDepositForGenesis
    (genesis : Genesis)
    (journal : SolanaDepositJournal) : Except OptionDSolanaRouteErr Unit :=
  if genesis.rootAccountHash.isSome && !journal.magic.rootRecipientFormat then
    .error .requiresOptionDRootJournal
  else if !genesis.rootAccountHash.isSome && journal.magic.rootRecipientFormat then
    .error .unexpectedOptionDRootJournal
  else if journal.recipients.isEmpty then
    .error .emptyReceipts
  else if genesis.rootAccountHash.isSome then
    if journal.recipients.all isCanonicalOptionDAddress then .ok ()
    else .error .invalidOptionDRecipient
  else
    if journal.recipients.all isCanonicalLegacyAddress then .ok ()
    else .error .invalidLegacyRecipient

/--
  Theorem (`#571`): On an Option D root-account route (`genesis.rootAccountHash.isSome`),
  both legacy deposit journals (`PFSOLDP1`/`PFSOLDP2`) and any deposit batch
  containing a legacy 20-byte `pf<40-hex>` recipient are rejected.
-/
theorem pfsolrc2_rejects_legacy_recipient_on_option_d_route
    (genesis : Genesis)
    (hOptionD : genesis.rootAccountHash.isSome = true)
    (journal : SolanaDepositJournal)
    (hLegacy :
      journal.magic.rootRecipientFormat = false ∨
      (∃ leg : LegacyRecipientBytes, encodeLegacyRecipient leg ∈ journal.recipients)) :
    validateSolanaDepositForGenesis genesis journal ≠ .ok () := by
  intro hok
  unfold validateSolanaDepositForGenesis at hok
  rcases hLegacy with hMag | ⟨leg, hIn⟩
  · simp [hOptionD, hMag] at hok
  · cases hMag : journal.magic.rootRecipientFormat with
    | false => simp [hOptionD, hMag] at hok
    | true =>
      simp only [hOptionD, hMag, Bool.not_true, Bool.and_false, Bool.false_eq_true,
        ↓reduceIte, Bool.not_false] at hok
      split at hok
      · simp at hok
      · cases hAll : journal.recipients.all isCanonicalOptionDAddress with
        | false =>
          simp only [hAll, Bool.false_eq_true, ↓reduceIte] at hok
          split at hok <;> simp at hok
        | true =>
          have hIsCanon := List.all_eq_true.mp hAll (encodeLegacyRecipient leg) hIn
          rw [legacy_recipient_not_canonical_option_d leg] at hIsCanon
          exact Bool.noConfusion hIsCanon

/--
  Symmetrically, a legacy genesis (`genesis.rootAccountHash = none`) rejects
  Option D `PFSOLDP3`/`PFSOLDP4` journals.
-/
theorem legacy_route_rejects_option_d_journal
    (genesis : Genesis)
    (hLegacyGen : genesis.rootAccountHash = none)
    (journal : SolanaDepositJournal)
    (hOptDJournal : journal.magic.rootRecipientFormat = true) :
    validateSolanaDepositForGenesis genesis journal = .error .unexpectedOptionDRootJournal := by
  unfold validateSolanaDepositForGenesis
  simp [hLegacyGen, hOptDJournal]

/-! ## Section 4: Aggregated `(asset, recipient)` Bridge Hold Conservation (`#571`) -/

/-- Aggregation key `(assetId, recipient)` modeling `asset_bridge_hold_key(asset_id, recipient)`. -/
structure HoldKey where
  assetId : Nat
  recipient : String
  deriving Repr, DecidableEq

/-- One aggregated bridge hold record (`AssetBridgeHoldV1`). -/
structure BridgeHoldEntry where
  key : HoldKey
  amount : Nat
  creditCount : Nat
  deriving Repr, DecidableEq

/-- One recipient trustline balance for `(assetId, recipient)`. -/
structure TrustlineEntry where
  key : HoldKey
  balance : Nat
  deriving Repr, DecidableEq

def sumHolds : List BridgeHoldEntry → Nat
  | [] => 0
  | e :: rest => e.amount + sumHolds rest

def sumTrustlines : List TrustlineEntry → Nat
  | [] => 0
  | e :: rest => e.balance + sumTrustlines rest

def getHoldAmount (holds : List BridgeHoldEntry) (k : HoldKey) : Nat :=
  match holds with
  | [] => 0
  | e :: rest => if e.key == k then e.amount else getHoldAmount rest k

/--
  Models `credit_bridge_hold` aggregation (`crates/execution/src/issued_asset_ledger_helpers.rs:486-523`):
  increments the existing `(asset, recipient)` hold or inserts a new entry.
-/
def upsertHold (holds : List BridgeHoldEntry) (k : HoldKey) (amount : Nat) : List BridgeHoldEntry :=
  match holds with
  | [] => [{ key := k, amount := amount, creditCount := 1 }]
  | e :: rest =>
    if e.key == k then
      { e with amount := e.amount + amount, creditCount := e.creditCount + 1 } :: rest
    else
      e :: upsertHold rest k amount

/--
  Models hold release in `BridgeHoldClaim` and `BridgeHoldReturn`
  (`crates/execution/src/nft_escrow_asset_execution.rs:4248-4316`, `4351-4401`):
  fails if missing or `amount > held`, and prunes the entry when the balance hits 0.
-/
def decrementHold (holds : List BridgeHoldEntry) (k : HoldKey) (amount : Nat) :
    Option (List BridgeHoldEntry) :=
  match holds with
  | [] => none
  | e :: rest =>
    if e.key == k then
      if amount > e.amount then none
      else if e.amount == amount then some rest
      else some ({ e with amount := e.amount - amount } :: rest)
    else
      match decrementHold rest k amount with
      | none => none
      | some rest' => some (e :: rest')

/-- Credits `amount` to the recipient's trustline for `(asset, recipient)`. -/
def upsertTrustline (tls : List TrustlineEntry) (k : HoldKey) (amount : Nat) :
    List TrustlineEntry :=
  match tls with
  | [] => [{ key := k, balance := amount }]
  | e :: rest =>
    if e.key == k then
      { e with balance := e.balance + amount } :: rest
    else
      e :: upsertTrustline rest k amount

theorem sumHolds_upsertHold (holds : List BridgeHoldEntry) (k : HoldKey) (amount : Nat) :
    sumHolds (upsertHold holds k amount) = sumHolds holds + amount := by
  induction holds with
  | nil =>
    simp [upsertHold, sumHolds]
  | cons e rest ih =>
    simp only [upsertHold]
    split
    · simp only [sumHolds]; omega
    · simp only [sumHolds, ih]; omega

theorem sumTrustlines_upsertTrustline (tls : List TrustlineEntry) (k : HoldKey) (amount : Nat) :
    sumTrustlines (upsertTrustline tls k amount) = sumTrustlines tls + amount := by
  induction tls with
  | nil =>
    simp [upsertTrustline, sumTrustlines]
  | cons e rest ih =>
    simp only [upsertTrustline]
    split
    · simp only [sumTrustlines]; omega
    · simp only [sumTrustlines, ih]; omega

theorem sumHolds_decrementHold {holds holds' : List BridgeHoldEntry} {k : HoldKey} {amount : Nat}
    (h : decrementHold holds k amount = some holds') :
    amount ≤ sumHolds holds ∧ sumHolds holds' + amount = sumHolds holds := by
  induction holds generalizing holds' with
  | nil => simp [decrementHold] at h
  | cons e rest ih =>
    simp only [decrementHold] at h
    split at h
    · split at h
      · simp at h
      · rename_i hNotGt
        split at h
        · rename_i hEq
          cases h
          have hEq' : e.amount = amount := beq_iff_eq.mp hEq
          simp only [sumHolds]
          omega
        · cases h
          simp only [sumHolds]
          omega
    · cases hr : decrementHold rest k amount with
      | none => simp [hr] at h
      | some rest' =>
        simp only [hr, Option.some.injEq] at h
        subst h
        have ⟨hLe, hSum⟩ := ih hr
        simp only [sumHolds]
        omega

theorem upsertHold_mem_keys (holds : List BridgeHoldEntry) (k : HoldKey) (amount : Nat) (x : HoldKey) :
    x ∈ (upsertHold holds k amount).map (·.key) ↔ x = k ∨ x ∈ holds.map (·.key) := by
  induction holds with
  | nil => simp [upsertHold]
  | cons e rest ih =>
    simp only [upsertHold]
    split
    · rename_i hEq
      have hEq' : e.key = k := beq_iff_eq.mp hEq
      simp only [List.map_cons, List.mem_cons, hEq']
      constructor
      · intro h
        rcases h with rfl | h
        · exact Or.inl rfl
        · exact Or.inr (Or.inr h)
      · intro h
        rcases h with rfl | h
        · exact Or.inl rfl
        · rcases h with rfl | h
          · exact Or.inl rfl
          · exact Or.inr h
    · simp only [List.map_cons, List.mem_cons, ih]
      constructor
      · intro h
        rcases h with rfl | (rfl | h)
        · exact Or.inr (Or.inl rfl)
        · exact Or.inl rfl
        · exact Or.inr (Or.inr h)
      · intro h
        rcases h with rfl | (rfl | h)
        · exact Or.inr (Or.inl rfl)
        · exact Or.inl rfl
        · exact Or.inr (Or.inr h)

theorem upsertHold_keys_pairwise {holds : List BridgeHoldEntry} {k : HoldKey} {amount : Nat}
    (hPair : (holds.map (·.key)).Pairwise (· ≠ ·)) :
    ((upsertHold holds k amount).map (·.key)).Pairwise (· ≠ ·) := by
  induction holds with
  | nil => simp [upsertHold]
  | cons e rest ih =>
    simp only [List.map_cons, List.pairwise_cons] at hPair
    obtain ⟨hNotInRest, hRestPair⟩ := hPair
    simp only [upsertHold]
    split
    · simp only [List.map_cons, List.pairwise_cons]
      exact ⟨hNotInRest, hRestPair⟩
    · rename_i hNe
      have hNe' : e.key ≠ k := fun hEq => hNe (beq_iff_eq.mpr hEq)
      simp only [List.map_cons, List.pairwise_cons]
      refine ⟨?_, ih hRestPair⟩
      intro x hx
      rw [upsertHold_mem_keys] at hx
      rcases hx with rfl | hxRest
      · exact hNe'
      · exact hNotInRest x hxRest

theorem upsertHold_positive {holds : List BridgeHoldEntry} {k : HoldKey} {amount : Nat}
    (hPos : ∀ e ∈ holds, e.amount > 0) (hAmt : amount > 0) :
    ∀ e ∈ upsertHold holds k amount, e.amount > 0 := by
  induction holds with
  | nil =>
    intro e he
    simp only [upsertHold, List.mem_singleton] at he
    subst he; exact hAmt
  | cons hd rest ih =>
    intro e he
    simp only [upsertHold] at he
    split at he
    · simp only [List.mem_cons] at he
      rcases he with hEq | hInRest
      · subst hEq
        have hHd := hPos hd List.mem_cons_self
        dsimp only; omega
      · exact hPos e (List.mem_cons_of_mem hd hInRest)
    · simp only [List.mem_cons] at he
      rcases he with hEq | hInUp
      · rw [hEq]; exact hPos hd List.mem_cons_self
      · exact ih (fun x hx => hPos x (List.mem_cons_of_mem hd hx)) e hInUp

theorem decrementHold_mem_keys_subset {holds holds' : List BridgeHoldEntry}
    {k : HoldKey} {amount : Nat}
    (h : decrementHold holds k amount = some holds') :
    ∀ x ∈ holds'.map (·.key), x ∈ holds.map (·.key) := by
  induction holds generalizing holds' with
  | nil => simp [decrementHold] at h
  | cons e rest ih =>
    simp only [decrementHold] at h
    split at h
    · split at h
      · simp at h
      · split at h
        · cases h
          intro x hx
          exact List.mem_cons_of_mem e.key hx
        · cases h
          intro x hx
          exact hx
    · cases hr : decrementHold rest k amount with
      | none => simp [hr] at h
      | some rest' =>
        simp only [hr, Option.some.injEq] at h
        subst h
        intro x hx
        simp only [List.map_cons, List.mem_cons] at hx ⊢
        rcases hx with rfl | hx'
        · exact Or.inl rfl
        · exact Or.inr (ih hr x hx')

theorem decrementHold_keys_pairwise {holds holds' : List BridgeHoldEntry}
    {k : HoldKey} {amount : Nat}
    (hPair : (holds.map (·.key)).Pairwise (· ≠ ·))
    (h : decrementHold holds k amount = some holds') :
    (holds'.map (·.key)).Pairwise (· ≠ ·) := by
  induction holds generalizing holds' with
  | nil => simp [decrementHold] at h
  | cons e rest ih =>
    simp only [List.map_cons, List.pairwise_cons] at hPair
    obtain ⟨hNotInRest, hRestPair⟩ := hPair
    simp only [decrementHold] at h
    split at h
    · split at h
      · simp at h
      · split at h
        · cases h; exact hRestPair
        · cases h
          simp only [List.map_cons, List.pairwise_cons]
          exact ⟨hNotInRest, hRestPair⟩
    · cases hr : decrementHold rest k amount with
      | none => simp [hr] at h
      | some rest' =>
        simp only [hr, Option.some.injEq] at h
        subst h
        simp only [List.map_cons, List.pairwise_cons]
        refine ⟨?_, ih hRestPair hr⟩
        intro x hx
        exact hNotInRest x (decrementHold_mem_keys_subset hr x hx)

theorem decrementHold_positive {holds holds' : List BridgeHoldEntry}
    {k : HoldKey} {amount : Nat}
    (hPos : ∀ e ∈ holds, e.amount > 0)
    (h : decrementHold holds k amount = some holds') :
    ∀ e ∈ holds', e.amount > 0 := by
  induction holds generalizing holds' with
  | nil => simp [decrementHold] at h
  | cons hd rest ih =>
    simp only [decrementHold] at h
    split at h
    · split at h
      · simp at h
      · rename_i hNotGt
        split at h
        · cases h
          intro e he
          exact hPos e (List.mem_cons_of_mem hd he)
        · rename_i hNeEq
          cases h
          intro e he
          simp only [List.mem_cons] at he
          rcases he with hEq | hInRest
          · subst hEq
            have hNe : hd.amount ≠ amount := fun hEq' => hNeEq (beq_iff_eq.mpr hEq')
            dsimp only; omega
          · exact hPos e (List.mem_cons_of_mem hd hInRest)
    · cases hr : decrementHold rest k amount with
      | none => simp [hr] at h
      | some rest' =>
        simp only [hr, Option.some.injEq] at h
        subst h
        intro e he
        simp only [List.mem_cons] at he
        rcases he with hEq | hInRest'
        · rw [hEq]; exact hPos hd List.mem_cons_self
        · exact ih (fun x hx => hPos x (List.mem_cons_of_mem hd hx)) hr e hInRest'

/-- Ledger state tracking aggregated `(asset, recipient)` bridge holds and released trustlines. -/
structure BridgeHoldLedgerState where
  holds : List BridgeHoldEntry
  trustlines : List TrustlineEntry
  totalBackedDeposits : Nat
  totalReleasedToTrustlines : Nat
  totalReturnedOrBurned : Nat
  issuerOf : Nat → String

def BridgeHoldLedgerState.init (issuerOf : Nat → String) : BridgeHoldLedgerState where
  holds := []
  trustlines := []
  totalBackedDeposits := 0
  totalReleasedToTrustlines := 0
  totalReturnedOrBurned := 0
  issuerOf := issuerOf

inductive BridgeHoldErr where
  | zeroAmount
  | issuerTargetForbidden
  | missingOrInsufficientHold
  deriving Repr, DecidableEq

/-- Verified inbound bridge deposit routed to an aggregated `(asset, recipient)` hold. -/
def applyDepositToHold
    (s : BridgeHoldLedgerState) (assetId : Nat) (recipient : String) (amount : Nat) :
    Except BridgeHoldErr BridgeHoldLedgerState :=
  if amount == 0 then .error .zeroAmount
  else if recipient == s.issuerOf assetId then .error .issuerTargetForbidden
  else
    .ok { s with
      holds := upsertHold s.holds ⟨assetId, recipient⟩ amount
      totalBackedDeposits := s.totalBackedDeposits + amount
    }

/-- Verified inbound bridge deposit credited directly to a recipient trustline (`asset_gate = Allow`). -/
def applyDepositDirectToTrustline
    (s : BridgeHoldLedgerState) (assetId : Nat) (recipient : String) (amount : Nat) :
    Except BridgeHoldErr BridgeHoldLedgerState :=
  if amount == 0 then .error .zeroAmount
  else if recipient == s.issuerOf assetId then .error .issuerTargetForbidden
  else
    .ok { s with
      trustlines := upsertTrustline s.trustlines ⟨assetId, recipient⟩ amount
      totalBackedDeposits := s.totalBackedDeposits + amount
      totalReleasedToTrustlines := s.totalReleasedToTrustlines + amount
    }

/-- `BridgeHoldClaim`: release held balance into the recipient's trustline (`asset_gate = Allow`). -/
def applyClaimHoldToTrustline
    (s : BridgeHoldLedgerState) (assetId : Nat) (recipient : String) (amount : Nat) :
    Except BridgeHoldErr BridgeHoldLedgerState :=
  if amount == 0 then .error .zeroAmount
  else
    match decrementHold s.holds ⟨assetId, recipient⟩ amount with
    | none => .error .missingOrInsufficientHold
    | some holds' =>
      .ok { s with
        holds := holds'
        trustlines := upsertTrustline s.trustlines ⟨assetId, recipient⟩ amount
        totalReleasedToTrustlines := s.totalReleasedToTrustlines + amount
      }

/-- `BridgeHoldReturn`: return held balance to issuer or burn it out of circulation. -/
def applyReturnOrBurnHold
    (s : BridgeHoldLedgerState) (assetId : Nat) (recipient : String) (amount : Nat) :
    Except BridgeHoldErr BridgeHoldLedgerState :=
  if amount == 0 then .error .zeroAmount
  else
    match decrementHold s.holds ⟨assetId, recipient⟩ amount with
    | none => .error .missingOrInsufficientHold
    | some holds' =>
      .ok { s with
        holds := holds'
        totalReturnedOrBurned := s.totalReturnedOrBurned + amount
      }

/-- Single valid state transition of the aggregated bridge-hold ledger. -/
inductive BridgeHoldStep : BridgeHoldLedgerState → BridgeHoldLedgerState → Prop where
  | depositToHold (s s' : BridgeHoldLedgerState) (a : Nat) (r : String) (amt : Nat)
      (h : applyDepositToHold s a r amt = .ok s') : BridgeHoldStep s s'
  | depositDirect (s s' : BridgeHoldLedgerState) (a : Nat) (r : String) (amt : Nat)
      (h : applyDepositDirectToTrustline s a r amt = .ok s') : BridgeHoldStep s s'
  | claimHold (s s' : BridgeHoldLedgerState) (a : Nat) (r : String) (amt : Nat)
      (h : applyClaimHoldToTrustline s a r amt = .ok s') : BridgeHoldStep s s'
  | returnOrBurn (s s' : BridgeHoldLedgerState) (a : Nat) (r : String) (amt : Nat)
      (h : applyReturnOrBurnHold s a r amt = .ok s') : BridgeHoldStep s s'

/-- Reflexive-transitive closure of `BridgeHoldStep`. -/
inductive BridgeHoldTrace : BridgeHoldLedgerState → BridgeHoldLedgerState → Prop where
  | refl (s : BridgeHoldLedgerState) : BridgeHoldTrace s s
  | tail {s1 s2 s3 : BridgeHoldLedgerState}
      (h12 : BridgeHoldTrace s1 s2) (h23 : BridgeHoldStep s2 s3) :
      BridgeHoldTrace s1 s3

def BridgeHoldReachable (issuerOf : Nat → String) (s : BridgeHoldLedgerState) : Prop :=
  BridgeHoldTrace (BridgeHoldLedgerState.init issuerOf) s

/-- Inductive invariant of the aggregated `(asset, recipient)` bridge hold ledger. -/
structure BridgeHoldInvariant (s : BridgeHoldLedgerState) : Prop where
  holds_unique : (s.holds.map (·.key)).Pairwise (· ≠ ·)
  holds_positive : ∀ e ∈ s.holds, e.amount > 0
  trustlines_eq_released : sumTrustlines s.trustlines = s.totalReleasedToTrustlines
  value_conserved :
    sumHolds s.holds + s.totalReleasedToTrustlines + s.totalReturnedOrBurned =
      s.totalBackedDeposits

theorem bridge_hold_invariant_init (issuerOf : Nat → String) :
    BridgeHoldInvariant (BridgeHoldLedgerState.init issuerOf) := by
  exact {
    holds_unique := by simp [BridgeHoldLedgerState.init]
    holds_positive := by intro e he; simp [BridgeHoldLedgerState.init] at he
    trustlines_eq_released := by simp [BridgeHoldLedgerState.init, sumTrustlines]
    value_conserved := by simp [BridgeHoldLedgerState.init, sumHolds]
  }

theorem bridge_hold_invariant_step
    {s s' : BridgeHoldLedgerState}
    (hInv : BridgeHoldInvariant s)
    (hStep : BridgeHoldStep s s') :
    BridgeHoldInvariant s' := by
  cases hStep with
  | depositToHold a r amt h =>
    unfold applyDepositToHold at h
    split at h; · simp at h
    rename_i hAmtNe
    split at h; · simp at h
    cases h
    have hAmtPos : amt > 0 := by
      have hNe : amt ≠ 0 := fun h0 => hAmtNe (beq_iff_eq.mpr h0)
      omega
    exact {
      holds_unique := upsertHold_keys_pairwise hInv.holds_unique
      holds_positive := upsertHold_positive hInv.holds_positive hAmtPos
      trustlines_eq_released := hInv.trustlines_eq_released
      value_conserved := by
        simp only [sumHolds_upsertHold]
        have hc := hInv.value_conserved
        omega
    }
  | depositDirect a r amt h =>
    unfold applyDepositDirectToTrustline at h
    split at h; · simp at h
    split at h; · simp at h
    cases h
    exact {
      holds_unique := hInv.holds_unique
      holds_positive := hInv.holds_positive
      trustlines_eq_released := by
        simp only [sumTrustlines_upsertTrustline, hInv.trustlines_eq_released]
      value_conserved := by
        simp only []
        have hc := hInv.value_conserved
        omega
    }
  | claimHold a r amt h =>
    unfold applyClaimHoldToTrustline at h
    split at h; · simp at h
    cases hDec : decrementHold s.holds ⟨a, r⟩ amt with
    | none => simp [hDec] at h
    | some holds' =>
      simp only [hDec, Except.ok.injEq] at h
      subst h
      have ⟨_, hSum⟩ := sumHolds_decrementHold hDec
      exact {
        holds_unique := decrementHold_keys_pairwise hInv.holds_unique hDec
        holds_positive := decrementHold_positive hInv.holds_positive hDec
        trustlines_eq_released := by
          simp only [sumTrustlines_upsertTrustline, hInv.trustlines_eq_released]
        value_conserved := by
          simp only []
          have hc := hInv.value_conserved
          omega
      }
  | returnOrBurn a r amt h =>
    unfold applyReturnOrBurnHold at h
    split at h; · simp at h
    cases hDec : decrementHold s.holds ⟨a, r⟩ amt with
    | none => simp [hDec] at h
    | some holds' =>
      simp only [hDec, Except.ok.injEq] at h
      subst h
      have ⟨_, hSum⟩ := sumHolds_decrementHold hDec
      exact {
        holds_unique := decrementHold_keys_pairwise hInv.holds_unique hDec
        holds_positive := decrementHold_positive hInv.holds_positive hDec
        trustlines_eq_released := hInv.trustlines_eq_released
        value_conserved := by
          simp only []
          have hc := hInv.value_conserved
          omega
      }

theorem bridge_hold_invariant_reachable
    {issuerOf : Nat → String} {s : BridgeHoldLedgerState}
    (hReach : BridgeHoldReachable issuerOf s) :
    BridgeHoldInvariant s := by
  induction hReach with
  | refl => exact bridge_hold_invariant_init issuerOf
  | tail _ hStep ih => exact bridge_hold_invariant_step ih hStep

/--
  Theorem (`#571` / Pillar 8 M1): Over every reachable sequence of bridge
  deposits (to hold or trustline), hold claims, and hold returns/burns:
  1. Total locked holds + circulating trustlines + returned/burned value equals
     total proven backed deposits (exact conservation);
  2. Total locked holds + circulating trustlines never exceeds total proven
     backed deposits (never mints unbacked supply);
  3. Aggregated hold keys `(asset, recipient)` remain unique and strictly positive.
-/
theorem bridge_hold_conservation
    {issuerOf : Nat → String} {s : BridgeHoldLedgerState}
    (hReach : BridgeHoldReachable issuerOf s) :
    sumHolds s.holds + sumTrustlines s.trustlines + s.totalReturnedOrBurned =
      s.totalBackedDeposits ∧
    sumHolds s.holds + sumTrustlines s.trustlines ≤ s.totalBackedDeposits ∧
    (s.holds.map (·.key)).Pairwise (· ≠ ·) ∧
    (∀ e ∈ s.holds, e.amount > 0) := by
  have hInv := bridge_hold_invariant_reachable hReach
  have hCons :
      sumHolds s.holds + sumTrustlines s.trustlines + s.totalReturnedOrBurned =
        s.totalBackedDeposits := by
    rw [hInv.trustlines_eq_released]
    exact hInv.value_conserved
  exact ⟨hCons, by omega, hInv.holds_unique, hInv.holds_positive⟩

/--
  Single-step conservation on `BridgeHoldClaim`: releasing `amount` from an
  aggregated hold into the recipient's trustline leaves `sumHolds + sumTrustlines`
  and `totalBackedDeposits` strictly unchanged.
-/
theorem bridge_hold_release_preserves_total
    {s s' : BridgeHoldLedgerState} {a : Nat} {r : String} {amt : Nat}
    (hok : applyClaimHoldToTrustline s a r amt = .ok s') :
    sumHolds s'.holds + sumTrustlines s'.trustlines =
      sumHolds s.holds + sumTrustlines s.trustlines ∧
    s'.totalBackedDeposits = s.totalBackedDeposits := by
  unfold applyClaimHoldToTrustline at hok
  split at hok; · simp at hok
  cases hDec : decrementHold s.holds ⟨a, r⟩ amt with
  | none => simp [hDec] at hok
  | some holds' =>
    simp only [hDec, Except.ok.injEq] at hok
    subst hok
    have ⟨_, hSum⟩ := sumHolds_decrementHold hDec
    constructor
    · simp only [sumTrustlines_upsertTrustline]; omega
    · rfl

theorem decrementHold_none_of_gt {holds : List BridgeHoldEntry} {k : HoldKey} {amount : Nat}
    (hPair : (holds.map (·.key)).Pairwise (· ≠ ·))
    (hGt : amount > getHoldAmount holds k) :
    decrementHold holds k amount = none := by
  induction holds with
  | nil => rfl
  | cons e rest ih =>
    simp only [List.map_cons, List.pairwise_cons] at hPair
    obtain ⟨_, hRestPair⟩ := hPair
    simp only [getHoldAmount, decrementHold] at hGt ⊢
    split at hGt
    · rename_i hEq
      simp only [hEq, ↓reduceIte, hGt]
    · rename_i hNe
      simp only [hNe, ↓reduceIte, ih hRestPair hGt, Bool.false_eq_true]

/--
  Claiming more than the aggregated held balance for `(asset, recipient)`
  is rejected fail-closed.
-/
theorem bridge_hold_overclaim_rejected
    {s : BridgeHoldLedgerState} {a : Nat} {r : String} {amt : Nat}
    (hUnique : (s.holds.map (·.key)).Pairwise (· ≠ ·))
    (hGt : amt > getHoldAmount s.holds ⟨a, r⟩) :
    applyClaimHoldToTrustline s a r amt = .error .missingOrInsufficientHold := by
  unfold applyClaimHoldToTrustline
  have hAmtPos : (amt == 0) = false := by
    have : amt ≠ 0 := by omega
    simp [beq_iff_eq, this]
  rw [if_neg (by simp [hAmtPos])]
  rw [decrementHold_none_of_gt hUnique hGt]

end BridgeFinality.OptionDSolanaAndGenesis
