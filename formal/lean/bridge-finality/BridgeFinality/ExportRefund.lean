/-
  Part B: Formal Verification of Cross-Chain Export/Refund Mutual Exclusion
  (`SourceDebited -> DestinationConsumed | SourceRefunded`) & Cross-Chain Cancellation Race

  Matches:
  - crates/bridge/src/lib.rs (lines 202-230, 2488-2621)
  - crates/execution/src/nav_vault_asset_execution.rs (lines 5889-6533)
  - crates/execution/src/pftl_uniswap_ethereum_verification.rs (lines 162-338)
  - crates/execution/src/nft_escrow_asset_execution.rs (lines 3162-3241)
  - crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol (lines 172-271)
  - crates/ethereum-contracts/src/PFTLUniswapHandoffController.sol (lines 1280-1315, 1667-1690)
-/

namespace BridgeFinality.ExportRefund

abbrev PacketHash := Nat
abbrev Nonce := Nat
abbrev BurnId := Nat
abbrev RouteId := Nat

/-- Packet lifecycle status (`crates/bridge/src/lib.rs:203-207`). -/
inductive PacketStatus where
  | sourceDebited
  | destinationConsumed
  | sourceRefunded
  deriving Repr, DecidableEq

/-- Route trust class (`pftl_uniswap_ethereum_verification.rs:51-73`). -/
inductive RouteTrustClass where
  | bftCheckpoint
  | controlled
  deriving Repr, DecidableEq

/-- L1 export packet record (`crates/bridge/src/lib.rs:216-230`). -/
structure ExportPacket where
  packetHash : PacketHash
  nonce : Nonce
  amountAtoms : Nat
  sourceHeight : Nat
  destinationDeadlineSeconds : Nat
  refundNotBeforeHeight : Nat
  status : PacketStatus
  deriving Repr, DecidableEq

/--
  Deterministic non-consumption commitment hash matching
  `pftl_uniswap_non_consumption_proof_hash` (`crates/types/src/market_nav_asset_types.rs:1617-1638`).
  Crucially, this depends ONLY on `(routeId, packetHash, refundNotBeforeHeight)` — it is
  locally computable by any party without observing Ethereum!
-/
def expectedNonConsumptionProofHash (routeId : RouteId) (p : PacketHash) (refundHeight : Nat) : Nat :=
  routeId * 131 + p * 17 + refundHeight

inductive BridgeErr where
  | duplicatePacket
  | duplicateNonce
  | invalidAmount
  | packetCapExceeded
  | routeSupplyCapExceeded
  | insufficientPftlSupply
  | unknownPacket
  | packetNotSourceDebited
  | nonConsumptionProofMismatch
  | refundBeforeWindow
  | belowFinality
  | missingEthConsumeProof
  | missingEthCancelProof
  | ethDeadlineExpired
  | ethCancelBeforeDeadline
  | ethPacketAlreadyConsumed
  | ethSupplyCapExceeded
  | duplicateReturnImport
  | insufficientEthSupply
  | ethBurnExceedsMinted
  | missingEthBurnProof
  deriving Repr, DecidableEq

/-- Joint L1 + Ethereum bridge state for a single route. -/
structure JointBridgeState where
  routeId : RouteId
  trustClass : RouteTrustClass
  allowUnverifiedReplay : Bool
  routeSupplyCap : Nat
  packetNotionalCap : Nat
  returnFinalityBlocks : Nat
  -- L1 accounting
  pftlSpendableSupply : Nat
  outstandingBridgeClaims : Nat
  ethereumSpendableSupply : Nat
  exportPackets : PacketHash → Option ExportPacket
  exportNonces : Nonce → Bool
  returnImports : BurnId → Bool
  -- Ethereum controller state (`PFTLUniswapPrimaryMarketV2.sol`)
  ethConsumed : PacketHash → Bool
  ethMinted : PacketHash → Bool
  ethCancelled : PacketHash → Bool
  ethCancelledAt : PacketHash → Nat
  ethTotalMinted : Nat
  ethTotalBurned : Nat
  ethReturnBurned : BurnId → Option Nat

def JointBridgeState.init
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat) :
    JointBridgeState where
  routeId := routeId
  trustClass := trustClass
  allowUnverifiedReplay := allowUnverifiedReplay
  routeSupplyCap := routeSupplyCap
  packetNotionalCap := packetNotionalCap
  returnFinalityBlocks := returnFinalityBlocks
  pftlSpendableSupply := initialPftlSupply
  outstandingBridgeClaims := 0
  ethereumSpendableSupply := 0
  exportPackets := fun _ => none
  exportNonces := fun _ => false
  returnImports := fun _ => false
  ethConsumed := fun _ => false
  ethMinted := fun _ => false
  ethCancelled := fun _ => false
  ethCancelledAt := fun _ => 0
  ethTotalMinted := 0
  ethTotalBurned := 0
  ethReturnBurned := fun _ => none

/-- Predicate: does L1 enforce Ethereum receipt verification on this route? -/
def JointBridgeState.enforcesEthProof (s : JointBridgeState) : Bool :=
  (s.trustClass == .bftCheckpoint) && !s.allowUnverifiedReplay

/-! ## Section 1: Executable L1 + Ethereum Transitions -/

/-- L1 `apply_pftl_uniswap_export_debit` (`nav_vault_asset_execution.rs:5889-6178`). -/
def l1ExportDebit
    (s : JointBridgeState)
    (packetHash : PacketHash) (nonce : Nonce) (amountAtoms : Nat)
    (blockHeight destinationDeadlineSeconds refundDelayBlocks : Nat) :
    Except BridgeErr JointBridgeState :=
  if (s.exportPackets packetHash).isSome then .error .duplicatePacket
  else if s.exportNonces nonce then .error .duplicateNonce
  else if amountAtoms == 0 then .error .invalidAmount
  else if amountAtoms > s.packetNotionalCap then .error .packetCapExceeded
  else if s.ethereumSpendableSupply + s.outstandingBridgeClaims + amountAtoms > s.routeSupplyCap then
    .error .routeSupplyCapExceeded
  else if amountAtoms > s.pftlSpendableSupply then .error .insufficientPftlSupply
  else
    let pkt : ExportPacket := {
      packetHash := packetHash
      nonce := nonce
      amountAtoms := amountAtoms
      sourceHeight := blockHeight
      destinationDeadlineSeconds := destinationDeadlineSeconds
      refundNotBeforeHeight := blockHeight + refundDelayBlocks
      status := .sourceDebited
    }
    .ok { s with
      pftlSpendableSupply := s.pftlSpendableSupply - amountAtoms
      outstandingBridgeClaims := s.outstandingBridgeClaims + amountAtoms
      exportPackets := fun p => if p == packetHash then some pkt else s.exportPackets p
      exportNonces := fun n => if n == nonce then true else s.exportNonces n }

/--
  Ethereum `consumeMintOnly` (`PFTLUniswapPrimaryMarketV2.sol:172-200, 277-322`):
  Requires finalized L1 export packet, `nowTimestamp <= packet.deadline`, and `!consumedPacket`.
-/
def ethConsumeMint
    (s : JointBridgeState) (packetHash : PacketHash) (nowTimestamp : Nat) :
    Except BridgeErr JointBridgeState :=
  match s.exportPackets packetHash with
  | none => .error .unknownPacket
  | some pkt =>
    if pkt.destinationDeadlineSeconds < nowTimestamp then .error .ethDeadlineExpired
    else if s.ethConsumed packetHash then .error .ethPacketAlreadyConsumed
    else if (s.ethTotalMinted - s.ethTotalBurned) + pkt.amountAtoms > s.routeSupplyCap then
      .error .ethSupplyCapExceeded
    else
      .ok { s with
        ethConsumed := fun p => if p == packetHash then true else s.ethConsumed p
        ethMinted := fun p => if p == packetHash then true else s.ethMinted p
        ethTotalMinted := s.ethTotalMinted + pkt.amountAtoms }

/--
  Ethereum `cancelExpiredPacket` (`PFTLUniswapPrimaryMarketV2.sol:213-237`):
  Requires finalized L1 export packet, `nowTimestamp > packet.deadline`, and `!consumedPacket`.
  Atomically marks `consumedPacket = true` (mutually exclusive with `consumeMintOnly`).
-/
def ethCancelExpired
    (s : JointBridgeState) (packetHash : PacketHash) (nowTimestamp : Nat) :
    Except BridgeErr JointBridgeState :=
  match s.exportPackets packetHash with
  | none => .error .unknownPacket
  | some pkt =>
    if nowTimestamp <= pkt.destinationDeadlineSeconds then .error .ethCancelBeforeDeadline
    else if s.ethConsumed packetHash then .error .ethPacketAlreadyConsumed
    else
      .ok { s with
        ethConsumed := fun p => if p == packetHash then true else s.ethConsumed p
        ethCancelled := fun p => if p == packetHash then true else s.ethCancelled p
        ethCancelledAt := fun p => if p == packetHash then nowTimestamp else s.ethCancelledAt p }

/--
  L1 `verify_destination_consume` + `apply_pftl_uniswap_destination_consume`
  (`nft_escrow_asset_execution.rs:3171-3194`, `nav_vault_asset_execution.rs:6289-6381`).
-/
def l1DestinationConsume
    (s : JointBridgeState) (packetHash : PacketHash) (consumedHeight finalizedHeight : Nat) :
    Except BridgeErr JointBridgeState :=
  match s.exportPackets packetHash with
  | none => .error .unknownPacket
  | some pkt =>
    if s.enforcesEthProof && !s.ethMinted packetHash then .error .missingEthConsumeProof
    else if pkt.status != .sourceDebited then .error .packetNotSourceDebited
    else if finalizedHeight < consumedHeight + s.returnFinalityBlocks then .error .belowFinality
    else if s.outstandingBridgeClaims < pkt.amountAtoms then .error .invalidAmount
    else
      let pkt' : ExportPacket := { pkt with status := .destinationConsumed }
      .ok { s with
        outstandingBridgeClaims := s.outstandingBridgeClaims - pkt.amountAtoms
        ethereumSpendableSupply := s.ethereumSpendableSupply + pkt.amountAtoms
        exportPackets := fun p => if p == packetHash then some pkt' else s.exportPackets p }

/--
  L1 `verify_source_refund` + `apply_pftl_uniswap_refund_source`
  (`nft_escrow_asset_execution.rs:3203-3220`, `nav_vault_asset_execution.rs:6180-6287`,
   `pftl_uniswap_ethereum_verification.rs:235-277`).
-/
def l1RefundSource
    (s : JointBridgeState) (packetHash : PacketHash)
    (nonConsumptionProofHash : Nat) (blockHeight : Nat) :
    Except BridgeErr JointBridgeState :=
  match s.exportPackets packetHash with
  | none => .error .unknownPacket
  | some pkt =>
    if s.enforcesEthProof &&
       !(s.ethCancelled packetHash && s.ethCancelledAt packetHash > pkt.destinationDeadlineSeconds) then
      .error .missingEthCancelProof
    else if pkt.status != .sourceDebited then .error .packetNotSourceDebited
    else if nonConsumptionProofHash !=
        expectedNonConsumptionProofHash s.routeId packetHash pkt.refundNotBeforeHeight then
      .error .nonConsumptionProofMismatch
    else if blockHeight < pkt.refundNotBeforeHeight then .error .refundBeforeWindow
    else if s.outstandingBridgeClaims < pkt.amountAtoms then .error .invalidAmount
    else
      let pkt' : ExportPacket := { pkt with status := .sourceRefunded }
      .ok { s with
        outstandingBridgeClaims := s.outstandingBridgeClaims - pkt.amountAtoms
        pftlSpendableSupply := s.pftlSpendableSupply + pkt.amountAtoms
        exportPackets := fun p => if p == packetHash then some pkt' else s.exportPackets p }

/-- Ethereum `burnForPftlReturn` (`PFTLUniswapPrimaryMarketV2.sol:239-271`). -/
def ethBurnForReturn
    (s : JointBridgeState) (burnId : BurnId) (amountAtoms : Nat) :
    Except BridgeErr JointBridgeState :=
  if amountAtoms == 0 then .error .invalidAmount
  else if (s.ethReturnBurned burnId).isSome then .error .duplicateReturnImport
  else if s.ethTotalBurned + amountAtoms > s.ethTotalMinted then .error .ethBurnExceedsMinted
  else
    .ok { s with
      ethTotalBurned := s.ethTotalBurned + amountAtoms
      ethReturnBurned := fun b => if b == burnId then some amountAtoms else s.ethReturnBurned b }

/--
  L1 `verify_return_import` + `apply_pftl_uniswap_return_import`
  (`nft_escrow_asset_execution.rs:3229-3240`, `nav_vault_asset_execution.rs:6383-6533`).
-/
def l1ReturnImport
    (s : JointBridgeState) (burnId : BurnId) (amountAtoms burnHeight finalizedHeight : Nat) :
    Except BridgeErr JointBridgeState :=
  if s.returnImports burnId then .error .duplicateReturnImport
  else if amountAtoms == 0 then .error .invalidAmount
  else if s.enforcesEthProof && s.ethReturnBurned burnId != some amountAtoms then
    .error .missingEthBurnProof
  else if finalizedHeight < burnHeight + s.returnFinalityBlocks then .error .belowFinality
  else if amountAtoms > s.ethereumSpendableSupply then .error .insufficientEthSupply
  else
    .ok { s with
      ethereumSpendableSupply := s.ethereumSpendableSupply - amountAtoms
      pftlSpendableSupply := s.pftlSpendableSupply + amountAtoms
      returnImports := fun b => if b == burnId then true else s.returnImports b }


/-! ## Section 2: Joint Transition Relation & Trace Closure -/

inductive JointStep : JointBridgeState → JointBridgeState → Prop where
  | exportDebit {s s'} (p n amt h dl dly : Nat) :
      l1ExportDebit s p n amt h dl dly = .ok s' → JointStep s s'
  | ethMint {s s'} (p t : Nat) :
      ethConsumeMint s p t = .ok s' → JointStep s s'
  | ethCancel {s s'} (p t : Nat) :
      ethCancelExpired s p t = .ok s' → JointStep s s'
  | destConsume {s s'} (p ch fh : Nat) :
      l1DestinationConsume s p ch fh = .ok s' → JointStep s s'
  | refundSource {s s'} (p proofHash h : Nat) :
      l1RefundSource s p proofHash h = .ok s' → JointStep s s'
  | ethBurn {s s'} (b amt : Nat) :
      ethBurnForReturn s b amt = .ok s' → JointStep s s'
  | returnImport {s s'} (b amt bh fh : Nat) :
      l1ReturnImport s b amt bh fh = .ok s' → JointStep s s'

inductive JointTrace : JointBridgeState → JointBridgeState → Prop where
  | refl (s : JointBridgeState) : JointTrace s s
  | tail {s1 s2 s3 : JointBridgeState} :
      JointTrace s1 s2 → JointStep s2 s3 → JointTrace s1 s3

def JointReachable (s0 s : JointBridgeState) : Prop :=
  JointTrace s0 s


/-! ## Section 3: L1 Terminal Absorption & Mutual Exclusion -/

/--
  Helper: once a packet has a terminal status (`destinationConsumed` or `sourceRefunded`),
  no single `JointStep` can change its L1 `exportPackets` entry.
-/
theorem joint_step_terminal_packet_preserved
    {s s' : JointBridgeState} (hStep : JointStep s s')
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hTerm : pkt.status ≠ .sourceDebited) :
    s'.exportPackets p = some pkt := by
  cases hStep with
  | exportDebit q n amt h dl dly hok =>
    unfold l1ExportDebit at hok
    split at hok; · simp at hok
    rename_i hFresh
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    cases hok
    have hNe : p ≠ q := by
      intro hEq; subst hEq; simp [hSome] at hFresh
    have hBeq : (p == q) = false := beq_false_of_ne hNe
    simp [hBeq, hSome]
  | ethMint q t hok =>
    unfold ethConsumeMint at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hok; exact hSome
  | ethCancel q t hok =>
    unfold ethCancelExpired at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hok; exact hSome
  | destConsume q ch fh hok =>
    unfold l1DestinationConsume at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i hStat
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hok
      have hNe : p ≠ q := by
        intro hEq; subst hEq
        rw [hSome] at hq; cases hq
        have : pkt.status = .sourceDebited := by simpa [bne, beq_iff_eq] using hStat
        exact hTerm this
      have hBeq : (p == q) = false := beq_false_of_ne hNe
      simp [hBeq, hSome]
  | refundSource q proofHash h hok =>
    unfold l1RefundSource at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i hStat
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      cases hok
      have hNe : p ≠ q := by
        intro hEq; subst hEq
        rw [hSome] at hq; cases hq
        have : pkt.status = .sourceDebited := by simpa [bne, beq_iff_eq] using hStat
        exact hTerm this
      have hBeq : (p == q) = false := beq_false_of_ne hNe
      simp [hBeq, hSome]
  | ethBurn b amt hok =>
    unfold ethBurnForReturn at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    cases hok; exact hSome
  | returnImport b amt bh fh hok =>
    unfold l1ReturnImport at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    cases hok; exact hSome

theorem joint_trace_terminal_packet_preserved
    {s s' : JointBridgeState} (hTrace : JointTrace s s')
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hTerm : pkt.status ≠ .sourceDebited) :
    s'.exportPackets p = some pkt := by
  induction hTrace with
  | refl => exact hSome
  | tail _ hStep ih => exact joint_step_terminal_packet_preserved hStep ih hTerm

/-- **Theorem (L1 `DestinationConsumed` Absorbing):** Once consumed, forever consumed. -/
theorem l1_destination_consumed_absorbing
    {s s' : JointBridgeState} (hTrace : JointTrace s s')
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hCons : pkt.status = .destinationConsumed) :
    ∃ pkt', s'.exportPackets p = some pkt' ∧ pkt'.status = .destinationConsumed := by
  have hPres := joint_trace_terminal_packet_preserved hTrace hSome (by rw [hCons]; decide)
  exact ⟨pkt, hPres, hCons⟩

/-- **Theorem (L1 `SourceRefunded` Absorbing):** Once refunded, forever refunded. -/
theorem l1_source_refunded_absorbing
    {s s' : JointBridgeState} (hTrace : JointTrace s s')
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hRef : pkt.status = .sourceRefunded) :
    ∃ pkt', s'.exportPackets p = some pkt' ∧ pkt'.status = .sourceRefunded := by
  have hPres := joint_trace_terminal_packet_preserved hTrace hSome (by rw [hRef]; decide)
  exact ⟨pkt, hPres, hRef⟩

/--
  **Theorem (L1 Export/Refund Mutual Exclusion):**
  1. Once a packet is `DestinationConsumed`, NO future state in any trace can have it `SourceRefunded`,
     and `l1RefundSource` MUST fail on it.
  2. Once a packet is `SourceRefunded`, NO future state in any trace can have it `DestinationConsumed`,
     and `l1DestinationConsume` MUST fail on it.
-/
theorem l1_export_refund_mutual_exclusion
    {s s' : JointBridgeState} (hTrace : JointTrace s s')
    {p : PacketHash} {pkt pkt' : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hSome' : s'.exportPackets p = some pkt') :
    (pkt.status = .destinationConsumed → pkt'.status ≠ .sourceRefunded) ∧
    (pkt.status = .sourceRefunded → pkt'.status ≠ .destinationConsumed) := by
  constructor
  · intro hCons hRef
    have ⟨pkt2, hEq2, hStat2⟩ := l1_destination_consumed_absorbing hTrace hSome hCons
    rw [hSome'] at hEq2; cases hEq2
    rw [hStat2] at hRef; exact PacketStatus.noConfusion hRef
  · intro hRef hCons
    have ⟨pkt2, hEq2, hStat2⟩ := l1_source_refunded_absorbing hTrace hSome hRef
    rw [hSome'] at hEq2; cases hEq2
    rw [hStat2] at hCons; exact PacketStatus.noConfusion hCons


/-! ## Section 4: Joint Cross-Chain Invariant, Supply Conservation & Double-Spend Freedom -/

/-- Master invariant for joint L1 + Ethereum bridge executions. -/
structure JointInvariant (s0 s : JointBridgeState) : Prop where
  config_immutable :
    s.routeId = s0.routeId ∧
    s.trustClass = s0.trustClass ∧
    s.allowUnverifiedReplay = s0.allowUnverifiedReplay
  supply_conserved :
    s.pftlSpendableSupply + s.outstandingBridgeClaims + s.ethereumSpendableSupply =
    s0.pftlSpendableSupply + s0.outstandingBridgeClaims + s0.ethereumSpendableSupply
  eth_mint_implies_consumed : ∀ p, s.ethMinted p = true → s.ethConsumed p = true
  eth_cancel_implies_consumed : ∀ p, s.ethCancelled p = true → s.ethConsumed p = true
  eth_mint_cancel_disjoint : ∀ p, ¬ (s.ethMinted p = true ∧ s.ethCancelled p = true)
  /-- On verified `BFT_CHECKPOINT` routes, every L1 refund implies an Ethereum cancellation! -/
  bft_refund_implies_eth_cancelled :
    s.enforcesEthProof = true →
    ∀ p pkt, s.exportPackets p = some pkt → pkt.status = .sourceRefunded →
      s.ethCancelled p = true

theorem joint_invariant_init
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat) :
    let s0 := JointBridgeState.init routeId trustClass allowUnverifiedReplay
      initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks
    JointInvariant s0 s0 where
  config_immutable := ⟨rfl, rfl, rfl⟩
  supply_conserved := rfl
  eth_mint_implies_consumed := by intro p h; simp [JointBridgeState.init] at h
  eth_cancel_implies_consumed := by intro p h; simp [JointBridgeState.init] at h
  eth_mint_cancel_disjoint := by intro p h; simp [JointBridgeState.init] at h
  bft_refund_implies_eth_cancelled := by intro _ p pkt h; simp [JointBridgeState.init] at h

theorem joint_invariant_step
    {s0 s s' : JointBridgeState}
    (hInv : JointInvariant s0 s)
    (hStep : JointStep s s') :
    JointInvariant s0 s' := by
  cases hStep with
  | exportDebit q n amt h dl dly hok =>
    unfold l1ExportDebit at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    rename_i hFresh _ _ _ _ hLePftl
    cases hok
    have hLe : amt ≤ s.pftlSpendableSupply := Nat.le_of_not_lt hLePftl
    have hSup := hInv.supply_conserved
    refine {
      config_immutable := hInv.config_immutable
      supply_conserved := by simp only []; omega
      eth_mint_implies_consumed := hInv.eth_mint_implies_consumed
      eth_cancel_implies_consumed := hInv.eth_cancel_implies_consumed
      eth_mint_cancel_disjoint := hInv.eth_mint_cancel_disjoint
      bft_refund_implies_eth_cancelled := ?_
    }
    intro hEnf p pkt hSome hRef
    by_cases hEq : p = q
    · subst hEq; simp at hSome; cases hSome; simp at hRef
    · have hBeq : (p == q) = false := beq_false_of_ne hEq
      simp [hBeq] at hSome
      exact hInv.bft_refund_implies_eth_cancelled hEnf p pkt hSome hRef
  | ethMint q t hok =>
    unfold ethConsumeMint at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i _ hNotCons
      split at hok; · simp at hok
      cases hok
      have hConsFalse : s.ethConsumed q = false := by
        cases hc : s.ethConsumed q <;> simp_all
      have hCancelFalse : s.ethCancelled q = false := by
        cases hcan : s.ethCancelled q with
        | false => rfl
        | true =>
          have := hInv.eth_cancel_implies_consumed q hcan
          rw [hConsFalse] at this; exact Bool.noConfusion this
      refine {
        config_immutable := hInv.config_immutable
        supply_conserved := hInv.supply_conserved
        eth_mint_implies_consumed := ?_
        eth_cancel_implies_consumed := ?_
        eth_mint_cancel_disjoint := ?_
        bft_refund_implies_eth_cancelled := hInv.bft_refund_implies_eth_cancelled
      }
      · intro p hp
        by_cases hEq : p = q
        · subst hEq; simp
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq] at hp ⊢
          exact hInv.eth_mint_implies_consumed p hp
      · intro p hp
        by_cases hEq : p = q
        · subst hEq; simp
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq]
          exact hInv.eth_cancel_implies_consumed p hp
      · intro p ⟨hm, hc⟩
        by_cases hEq : p = q
        · subst hEq; rw [hCancelFalse] at hc; exact Bool.noConfusion hc
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq] at hm
          exact hInv.eth_mint_cancel_disjoint p ⟨hm, hc⟩
  | ethCancel q t hok =>
    unfold ethCancelExpired at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i _ hNotCons
      cases hok
      have hConsFalse : s.ethConsumed q = false := by
        cases hc : s.ethConsumed q <;> simp_all
      have hMintFalse : s.ethMinted q = false := by
        cases hm : s.ethMinted q with
        | false => rfl
        | true =>
          have := hInv.eth_mint_implies_consumed q hm
          rw [hConsFalse] at this; exact Bool.noConfusion this
      refine {
        config_immutable := hInv.config_immutable
        supply_conserved := hInv.supply_conserved
        eth_mint_implies_consumed := ?_
        eth_cancel_implies_consumed := ?_
        eth_mint_cancel_disjoint := ?_
        bft_refund_implies_eth_cancelled := ?_
      }
      · intro p hp
        by_cases hEq : p = q
        · subst hEq; simp
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq]
          exact hInv.eth_mint_implies_consumed p hp
      · intro p hp
        by_cases hEq : p = q
        · subst hEq; simp
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq] at hp ⊢
          exact hInv.eth_cancel_implies_consumed p hp
      · intro p ⟨hm, hc⟩
        by_cases hEq : p = q
        · subst hEq; rw [hMintFalse] at hm; exact Bool.noConfusion hm
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq] at hc
          exact hInv.eth_mint_cancel_disjoint p ⟨hm, hc⟩
      · intro hEnf p pkt hSome hRef
        by_cases hEq : p = q
        · subst hEq; simp
        · have hBeq : (p == q) = false := beq_false_of_ne hEq
          simp [hBeq]
          exact hInv.bft_refund_implies_eth_cancelled hEnf p pkt hSome hRef
  | destConsume q ch fh hok =>
    unfold l1DestinationConsume at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i _ _ _ hClaimsGe
      cases hok
      have hGe : qPkt.amountAtoms ≤ s.outstandingBridgeClaims := Nat.le_of_not_lt hClaimsGe
      have hSup := hInv.supply_conserved
      refine {
        config_immutable := hInv.config_immutable
        supply_conserved := by simp only []; omega
        eth_mint_implies_consumed := hInv.eth_mint_implies_consumed
        eth_cancel_implies_consumed := hInv.eth_cancel_implies_consumed
        eth_mint_cancel_disjoint := hInv.eth_mint_cancel_disjoint
        bft_refund_implies_eth_cancelled := ?_
      }
      intro hEnf p pkt hSome hRef
      by_cases hEq : p = q
      · subst hEq; simp at hSome; cases hSome; simp at hRef
      · have hBeq : (p == q) = false := beq_false_of_ne hEq
        simp [hBeq] at hSome
        exact hInv.bft_refund_implies_eth_cancelled hEnf p pkt hSome hRef
  | refundSource q proofHash h hok =>
    unfold l1RefundSource at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      rename_i hEthOk
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i _ _ _ hClaimsGe
      cases hok
      have hGe : qPkt.amountAtoms ≤ s.outstandingBridgeClaims := Nat.le_of_not_lt hClaimsGe
      have hSup := hInv.supply_conserved
      refine {
        config_immutable := hInv.config_immutable
        supply_conserved := by simp only []; omega
        eth_mint_implies_consumed := hInv.eth_mint_implies_consumed
        eth_cancel_implies_consumed := hInv.eth_cancel_implies_consumed
        eth_mint_cancel_disjoint := hInv.eth_mint_cancel_disjoint
        bft_refund_implies_eth_cancelled := ?_
      }
      intro hEnf p pkt hSome hRef
      by_cases hEq : p = q
      · subst hEq
        have hEnfS : s.enforcesEthProof = true := hEnf
        simp [hEnfS] at hEthOk
        exact hEthOk.1
      · have hBeq : (p == q) = false := beq_false_of_ne hEq
        simp [hBeq] at hSome
        exact hInv.bft_refund_implies_eth_cancelled hEnf p pkt hSome hRef
  | ethBurn b amt hok =>
    unfold ethBurnForReturn at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    cases hok
    exact {
      config_immutable := hInv.config_immutable
      supply_conserved := hInv.supply_conserved
      eth_mint_implies_consumed := hInv.eth_mint_implies_consumed
      eth_cancel_implies_consumed := hInv.eth_cancel_implies_consumed
      eth_mint_cancel_disjoint := hInv.eth_mint_cancel_disjoint
      bft_refund_implies_eth_cancelled := hInv.bft_refund_implies_eth_cancelled
    }
  | returnImport b amt bh fh hok =>
    unfold l1ReturnImport at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    rename_i _ _ _ _ hEthGe
    cases hok
    have hGe : amt ≤ s.ethereumSpendableSupply := Nat.le_of_not_lt hEthGe
    have hSup := hInv.supply_conserved
    exact {
      config_immutable := hInv.config_immutable
      supply_conserved := by simp only []; omega
      eth_mint_implies_consumed := hInv.eth_mint_implies_consumed
      eth_cancel_implies_consumed := hInv.eth_cancel_implies_consumed
      eth_mint_cancel_disjoint := hInv.eth_mint_cancel_disjoint
      bft_refund_implies_eth_cancelled := hInv.bft_refund_implies_eth_cancelled
    }

theorem joint_invariant_reachable
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId trustClass allowUnverifiedReplay
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s) :
    JointInvariant
      (JointBridgeState.init routeId trustClass allowUnverifiedReplay
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s := by
  induction hReach with
  | refl =>
    exact joint_invariant_init routeId trustClass allowUnverifiedReplay
      initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks
  | tail _ hStep ih => exact joint_invariant_step ih hStep

/--
  **Theorem (Ethereum Mint/Cancel Mutual Exclusion):**
  In every reachable joint state, no packet can be both minted (`ethMinted`) and
  cancelled (`ethCancelled`) on Ethereum.
-/
theorem eth_mint_cancel_mutual_exclusion
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId trustClass allowUnverifiedReplay
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s)
    (p : PacketHash) :
    ¬ (s.ethMinted p = true ∧ s.ethCancelled p = true) :=
  (joint_invariant_reachable routeId trustClass allowUnverifiedReplay
    initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks hReach).eth_mint_cancel_disjoint p

/--
  **Theorem (L1 Total Supply Conservation):**
  Across all `export_debit`, `destination_consume`, `refund_source`, and `return_import` steps,
  `pftlSpendableSupply + outstandingBridgeClaims + ethereumSpendableSupply = initialPftlSupply`.
-/
theorem l1_supply_conservation
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId trustClass allowUnverifiedReplay
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s) :
    s.pftlSpendableSupply + s.outstandingBridgeClaims + s.ethereumSpendableSupply =
      initialPftlSupply := by
  have h := (joint_invariant_reachable routeId trustClass allowUnverifiedReplay
    initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks hReach).supply_conserved
  simpa [JointBridgeState.init] using h

/--
  **Theorem (Cross-Chain Double-Spend Freedom on Verified `BFT_CHECKPOINT` Routes):**
  When Ethereum `PacketCancelled` verification is enforced (`trustClass = .bftCheckpoint`,
  `allowUnverifiedReplay = false`), NO reachable state can EVER have a packet both
  `SourceRefunded` on L1 AND `ethMinted` on Ethereum — AND any refunded packet already
  has `ethConsumed p = true`, permanently blocking any future Ethereum mint!
-/
theorem bft_route_no_refund_and_eth_mint
    (routeId initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId .bftCheckpoint false
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s)
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hRef : pkt.status = .sourceRefunded) :
    s.ethMinted p = false ∧ s.ethConsumed p = true := by
  have hInv := joint_invariant_reachable routeId .bftCheckpoint false
    initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks hReach
  have hEnf : s.enforcesEthProof = true := by
    unfold JointBridgeState.enforcesEthProof
    rw [hInv.config_immutable.2.1, hInv.config_immutable.2.2]
    rfl
  have hCan := hInv.bft_refund_implies_eth_cancelled hEnf p pkt hSome hRef
  have hCons := hInv.eth_cancel_implies_consumed p hCan
  have hNotMint : s.ethMinted p = false := by
    cases hm : s.ethMinted p with
    | false => rfl
    | true => exact False.elim (hInv.eth_mint_cancel_disjoint p ⟨hm, hCan⟩)
  exact ⟨hNotMint, hCons⟩

theorem bft_route_refund_blocks_future_eth_mint
    (routeId initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId .bftCheckpoint false
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s)
    {p : PacketHash} {pkt : ExportPacket}
    (hSome : s.exportPackets p = some pkt)
    (hRef : pkt.status = .sourceRefunded)
    (nowTimestamp : Nat) :
    ∀ s', ethConsumeMint s p nowTimestamp ≠ .ok s' := by
  intro s' hok
  have ⟨_, hCons⟩ := bft_route_no_refund_and_eth_mint routeId initialPftlSupply
    routeSupplyCap packetNotionalCap returnFinalityBlocks hReach hSome hRef
  unfold ethConsumeMint at hok
  rw [hSome] at hok; dsimp at hok
  split at hok; · simp at hok
  simp [hCons] at hok


/-! ## Section 5: Cross-Chain Timing Race Counterexample When Eth Proof Is Bypassed -/

/--
  **Theorem (Cross-Chain Timing Race When Ethereum Cancellation Proof Is Bypassed):**
  In `apply_pftl_uniswap_refund_source` (`nav_vault_asset_execution.rs:6180-6287`) and
  `bridge::pftl_uniswap_refund_source` (`bridge/src/lib.rs:2552-2621`), `non_consumption_proof_hash`
  is purely a deterministic local hash of `(route_id, packet_hash, refund_not_before_height)`, and
  `refund_not_before_height` (PFTL block height) is NOT synchronized with Ethereum's Unix timestamp
  `destination_deadline_seconds`.
  Therefore, whenever `verify_source_refund` is bypassed (`trustClass = .controlled` at
  `pftl_uniswap_ethereum_verification.rs:243-247` OR `allow_unverified_pftl_uniswap_bridge_replay = true`
  at `nft_escrow_asset_execution.rs:3203`), there exists a concrete reachable trace where the
  SAME packet is BOTH `SourceRefunded` on L1 (restoring PFTL spendable supply) AND `ethMinted`
  on Ethereum (minting wrapped tokens)!
-/
theorem unverified_refund_allows_cross_chain_double_spend :
    let s0 := JointBridgeState.init 1 .controlled false 100 100 50 12
    ∃ s1 s2 s3 pkt,
      l1ExportDebit s0 42 7 10 10 50 5 = .ok s1 ∧
      -- PFTL reaches height 15 >= refundNotBeforeHeight (10 + 5 = 15),
      -- while Ethereum clock is only 40 <= deadline (50):
      l1RefundSource s1 42 (expectedNonConsumptionProofHash 1 42 15) 15 = .ok s2 ∧
      ethConsumeMint s2 42 40 = .ok s3 ∧
      s3.exportPackets 42 = some pkt ∧
      pkt.status = .sourceRefunded ∧
      s3.ethMinted 42 = true ∧
      s3.pftlSpendableSupply = 100 ∧
      s3.ethTotalMinted = 10 := by
  intro s0
  let pkt1 : ExportPacket := {
    packetHash := 42, nonce := 7, amountAtoms := 10,
    sourceHeight := 10, destinationDeadlineSeconds := 50,
    refundNotBeforeHeight := 15, status := .sourceDebited
  }
  let s1 : JointBridgeState := { s0 with
    pftlSpendableSupply := 90
    outstandingBridgeClaims := 10
    exportPackets := fun p => if p == 42 then some pkt1 else s0.exportPackets p
    exportNonces := fun n => if n == 7 then true else s0.exportNonces n }
  let pkt2 : ExportPacket := { pkt1 with status := .sourceRefunded }
  let s2 : JointBridgeState := { s1 with
    outstandingBridgeClaims := 0
    pftlSpendableSupply := 100
    exportPackets := fun p => if p == 42 then some pkt2 else s1.exportPackets p }
  let s3 : JointBridgeState := { s2 with
    ethConsumed := fun p => if p == 42 then true else s2.ethConsumed p
    ethMinted := fun p => if p == 42 then true else s2.ethMinted p
    ethTotalMinted := 10 }
  refine ⟨s1, s2, s3, pkt2, ?_, ?_, ?_, rfl, rfl, rfl, rfl, rfl⟩
  · simp [l1ExportDebit, s0, s1, pkt1, JointBridgeState.init]
  · simp [l1RefundSource, s1, s2, s0, pkt1, pkt2, JointBridgeState.init,
          JointBridgeState.enforcesEthProof, expectedNonConsumptionProofHash]
  · simp [ethConsumeMint, s2, s3, s1, s0, pkt1, pkt2, JointBridgeState.init]

end BridgeFinality.ExportRefund
