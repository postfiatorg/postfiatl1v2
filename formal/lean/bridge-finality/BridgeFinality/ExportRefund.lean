/-
  Part B: a hand-written Lean 4 model of the PFTL <-> Ethereum export / refund / return
  lifecycle for ONE route (`SourceDebited -> DestinationConsumed | SourceRefunded`).

  This is NOT a verification of the Rust or Solidity code. It was written by hand from
  these sources at commit cade001b and is not mechanically linked to them:
  - crates/bridge/src/lib.rs (`PftlUniswapExportPacketStatus`, `pftl_uniswap_refund_source`)
  - crates/execution/src/nav_vault_asset_execution.rs (`apply_pftl_uniswap_export_debit`,
    `apply_pftl_uniswap_destination_consume`, `apply_pftl_uniswap_refund_source`,
    `apply_pftl_uniswap_return_import`)
  - crates/execution/src/pftl_uniswap_ethereum_verification.rs (`verify_destination_consume`,
    `verify_source_refund`, `verify_return_import`)
  - crates/execution/src/nft_escrow_asset_execution.rs (`allow_unverified_pftl_uniswap_bridge_replay`)
  - crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol (`consumeMintOnly`,
    `cancelExpiredPacket`, `burnForPftlReturn`)

  Built into the model as ASSUMPTIONS:
  - On BFT_CHECKPOINT routes, an Ethereum event proof seen by L1 is correct and final:
    L1 reads the Ethereum-side booleans (`ethMinted`, `ethCancelled`, `ethReturnBurned`)
    directly. The checkpoint/receipt-proof machinery is not modelled.
  - The Ethereum `isReceiptAccepted` check is reduced to "the L1 packet exists".
  Left out: the primary market's `mintPaused` flag; its separate `consumedSourcePacket`
  and `consumedSourceReceipt` replay keys (only one per-packet key is modelled); return
  nonces; byte-format checks; operator authorization on CONTROLLED routes; the
  `PFTLUniswapHandoffController` contracts. The live B24 contracts under
  `ops/b24-replacement/contracts` are a different contract set and are not covered.
  See formal/lean/bridge-finality/README.md for the full limits.
-/

namespace BridgeFinality.ExportRefund

abbrev PacketHash := Nat
abbrev Nonce := Nat
abbrev BurnId := Nat
abbrev RouteId := Nat

/-- Packet lifecycle status (`PftlUniswapExportPacketStatus`). -/
inductive PacketStatus where
  | sourceDebited
  | destinationConsumed
  | sourceRefunded
  deriving Repr, DecidableEq

/-- Route trust class (`ROUTE_TRUST_CLASS_BFT_CHECKPOINT` / `ROUTE_TRUST_CLASS_CONTROLLED`). -/
inductive RouteTrustClass where
  | bftCheckpoint
  | controlled
  deriving Repr, DecidableEq

/-- Subset of the L1 export packet record. -/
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
  Stand-in for `pftl_uniswap_non_consumption_proof_hash` (crates/types/src/market_nav_asset_types.rs).
  The real function is a hash; this is an arbitrary injective-looking formula. What matters
  is that it depends only on `(routeId, packetHash, refundNotBeforeHeight)`, so anyone can
  compute it without observing Ethereum.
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

/-- L1 `apply_pftl_uniswap_export_debit` (accounting only). -/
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
  Ethereum `consumeMintOnly`: requires the L1 export packet to exist (stand-in for
  `isReceiptAccepted`), `nowTimestamp <= packet.deadline`, `!consumedPacket` and the route cap.
  `mintPaused`, the packet notional cap and the source-packet/source-receipt keys are omitted.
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
  Ethereum `cancelExpiredPacket`: requires the L1 export packet to exist,
  `nowTimestamp > packet.deadline` and `!consumedPacket`; marks `consumedPacket = true`
  (the same key `consumeMintOnly` uses).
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
  L1 `verify_destination_consume` + `apply_pftl_uniswap_destination_consume`.
  On enforcing routes the Ethereum event proof is replaced by reading `ethMinted`.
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
  L1 `verify_source_refund` + `apply_pftl_uniswap_refund_source`.
  On enforcing routes the `PacketCancelled` proof is replaced by reading `ethCancelled`.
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

/--
  Ethereum `burnForPftlReturn`. The guard `ethTotalBurned + amount ≤ ethTotalMinted` stands
  in for the token balance check in `burnFromBridge`; return nonces are not modelled.
-/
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
  L1 `verify_return_import` + `apply_pftl_uniswap_return_import`.
  On enforcing routes the `ReturnBurned` proof is replaced by reading `ethReturnBurned`.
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
     and `l1RefundSource` fails on it.
  2. Once a packet is `SourceRefunded`, NO future state in any trace can have it `DestinationConsumed`,
     and `l1DestinationConsume` fails on it.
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
  /-- On enforcing routes, every L1 refund implies an Ethereum cancellation (in the model). -/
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
  **Theorem (L1 bookkeeping identity):** on every route,
  `pftlSpendableSupply + outstandingBridgeClaims + ethereumSpendableSupply = initialPftlSupply`.
  All three terms are L1 fields. `ethTotalMinted` does not appear, so this theorem alone does
  NOT rule out a cross-chain double spend (the CONTROLLED-route example in Section 6 satisfies
  it). The cross-chain statement is `bft_route_cross_chain_supply_bound` in Section 5.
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
  **Theorem (per-packet refund/mint exclusion on BFT_CHECKPOINT routes):**
  With `trustClass = .bftCheckpoint` and `allowUnverifiedReplay = false`, no reachable state
  has a packet both `SourceRefunded` on L1 and `ethMinted`; a refunded packet already has
  `ethConsumed p = true`. This is per packet. The supply-level statement is
  `bft_route_cross_chain_supply_bound`. Both rely on the model's assumption that Ethereum
  events read by L1 are correct and final.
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


/-! ## Section 5: Cross-Chain Supply Bound on BFT_CHECKPOINT Routes

  Goal: on a route that enforces the Ethereum proof check, L1 spendable supply plus the
  wrapped supply still outstanding on Ethereum never exceeds the initial L1 supply:

    `pftlSpendableSupply + ethTotalMinted ≤ initialPftlSupply + ethTotalBurned`.

  The proof keeps two finite lists as witnesses (no change to the model): `L` enumerates the
  exported packets and `K` the Ethereum return burns. Sums over them tie the Ethereum totals
  to the L1 packet states.
-/

/-- Sum of `f` over a list. -/
def lsum (f : Nat → Nat) : List Nat → Nat
  | [] => 0
  | x :: xs => f x + lsum f xs

theorem lsum_congr {f g : Nat → Nat} :
    ∀ {l : List Nat}, (∀ x ∈ l, f x = g x) → lsum f l = lsum g l
  | [], _ => rfl
  | x :: xs, h => by
    simp only [lsum]
    rw [h x List.mem_cons_self, lsum_congr (fun y hy => h y (List.mem_cons_of_mem _ hy))]

theorem lsum_le {f g : Nat → Nat} :
    ∀ {l : List Nat}, (∀ x ∈ l, f x ≤ g x) → lsum f l ≤ lsum g l
  | [], _ => Nat.le_refl _
  | x :: xs, h => by
    simp only [lsum]
    have h1 := h x List.mem_cons_self
    have h2 := lsum_le (l := xs) (fun y hy => h y (List.mem_cons_of_mem _ hy))
    omega

/-- Changing `f` at one listed point `q` changes the sum by exactly that point's change. -/
theorem lsum_update {f g : Nat → Nat} {q : Nat} (hAgree : ∀ x, x ≠ q → f x = g x) :
    ∀ {l : List Nat}, l.Pairwise (· ≠ ·) → q ∈ l → lsum g l + f q = lsum f l + g q
  | [], _, hq => by simp at hq
  | x :: xs, hnd, hq => by
    simp only [lsum]
    have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hnd
    by_cases hx : x = q
    · subst hx
      have hEq : lsum f xs = lsum g xs :=
        lsum_congr (fun y hy => hAgree y (fun h => hHead y hy h.symm))
      omega
    · have hq' : q ∈ xs := by
        rcases List.mem_cons.mp hq with h | h
        · exact absurd h.symm hx
        · exact h
      have ih := lsum_update hAgree hTail hq'
      have := hAgree x hx
      omega

/-- Amount of packet `p` while it is still `SourceDebited` on L1. -/
def wDebited (s : JointBridgeState) (p : PacketHash) : Nat :=
  match s.exportPackets p with
  | some pkt => if pkt.status = .sourceDebited then pkt.amountAtoms else 0
  | none => 0

/-- Amount of packet `p` once it is `DestinationConsumed` on L1. -/
def wConsumed (s : JointBridgeState) (p : PacketHash) : Nat :=
  match s.exportPackets p with
  | some pkt => if pkt.status = .destinationConsumed then pkt.amountAtoms else 0
  | none => 0

/-- Amount of packet `p` if it is minted on Ethereum but not yet consumed on L1. -/
def wMintedPending (s : JointBridgeState) (p : PacketHash) : Nat :=
  match s.exportPackets p with
  | some pkt => if pkt.status = .sourceDebited ∧ s.ethMinted p = true then pkt.amountAtoms else 0
  | none => 0

/-- Amount burned on Ethereum under return burn id `b`. -/
def wBurned (s : JointBridgeState) (b : BurnId) : Nat := (s.ethReturnBurned b).getD 0

/-- Amount of burn `b` already imported back on L1. -/
def wImported (s : JointBridgeState) (b : BurnId) : Nat :=
  if s.returnImports b = true then (s.ethReturnBurned b).getD 0 else 0

/-- Ledger invariant for enforcing routes, with witness lists `L` (packets) and `K` (burns). -/
structure BftSupplyLedger (s : JointBridgeState) (L K : List Nat) : Prop where
  l_nodup : L.Pairwise (· ≠ ·)
  k_nodup : K.Pairwise (· ≠ ·)
  l_domain : ∀ p, (s.exportPackets p).isSome = true ↔ p ∈ L
  k_domain : ∀ b, (s.ethReturnBurned b).isSome = true ↔ b ∈ K
  claims_eq : s.outstandingBridgeClaims = lsum (wDebited s) L
  minted_eq : s.ethTotalMinted = lsum (wConsumed s) L + lsum (wMintedPending s) L
  burned_eq : s.ethTotalBurned = lsum (wBurned s) K
  eth_side_eq : s.ethereumSpendableSupply + lsum (wImported s) K = lsum (wConsumed s) L
  minted_has_packet : ∀ p, s.ethMinted p = true → (s.exportPackets p).isSome = true
  consumed_was_minted : ∀ p pkt, s.exportPackets p = some pkt →
    pkt.status = .destinationConsumed → s.ethMinted p = true
  imported_was_burned : ∀ b, s.returnImports b = true → (s.ethReturnBurned b).isSome = true

def BftSupplyInv (s : JointBridgeState) : Prop := ∃ L K, BftSupplyLedger s L K

theorem wDebited_congr {s t : JointBridgeState} {x : PacketHash}
    (h : s.exportPackets x = t.exportPackets x) : wDebited s x = wDebited t x := by
  unfold wDebited; rw [h]

theorem wConsumed_congr {s t : JointBridgeState} {x : PacketHash}
    (h : s.exportPackets x = t.exportPackets x) : wConsumed s x = wConsumed t x := by
  unfold wConsumed; rw [h]

theorem wMintedPending_congr {s t : JointBridgeState} {x : PacketHash}
    (h1 : s.exportPackets x = t.exportPackets x) (h2 : s.ethMinted x = t.ethMinted x) :
    wMintedPending s x = wMintedPending t x := by
  unfold wMintedPending; rw [h1, h2]

theorem wBurned_congr {s t : JointBridgeState} {x : BurnId}
    (h : s.ethReturnBurned x = t.ethReturnBurned x) : wBurned s x = wBurned t x := by
  unfold wBurned; rw [h]

theorem wImported_congr {s t : JointBridgeState} {x : BurnId}
    (h1 : s.returnImports x = t.returnImports x) (h2 : s.ethReturnBurned x = t.ethReturnBurned x) :
    wImported s x = wImported t x := by
  unfold wImported; rw [h1, h2]

theorem bft_supply_inv_init
    (routeId : RouteId) (trustClass : RouteTrustClass) (allowUnverifiedReplay : Bool)
    (initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat) :
    BftSupplyInv (JointBridgeState.init routeId trustClass allowUnverifiedReplay
      initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) := by
  refine ⟨[], [], ?_⟩
  constructor <;> simp [JointBridgeState.init, lsum]

theorem bft_supply_inv_step
    {s0 s s' : JointBridgeState}
    (hJ : JointInvariant s0 s)
    (hEnf : s.enforcesEthProof = true)
    (hI : BftSupplyInv s)
    (hStep : JointStep s s') :
    BftSupplyInv s' := by
  obtain ⟨L, K, h⟩ := hI
  cases hStep with
  | exportDebit q n amt bh dl dly hok =>
    unfold l1ExportDebit at hok
    split at hok; · simp at hok
    rename_i hFresh
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    injection hok with hs'
    have hNone : s.exportPackets q = none := by
      cases hq : s.exportPackets q with
      | none => rfl
      | some _ => simp [hq] at hFresh
    have hqL : q ∉ L := fun hm => by
      have := (h.l_domain q).mpr hm
      rw [hNone] at this; simp at this
    have hMintQ : s.ethMinted q = false := by
      cases hm : s.ethMinted q with
      | false => rfl
      | true =>
        have := h.minted_has_packet q hm
        rw [hNone] at this; simp at this
    have hNeL : ∀ x ∈ L, x ≠ q := fun x hx hEq => hqL (hEq ▸ hx)
    have hEPx : ∀ x, x ≠ q → s'.exportPackets x = s.exportPackets x := by
      intro x hx; rw [← hs']; simp [hx]
    have hEPq : (s'.exportPackets q).isSome = true := by rw [← hs']; simp
    have hDq : wDebited s' q = amt := by rw [← hs']; simp [wDebited]
    have hCq : wConsumed s' q = 0 := by rw [← hs']; simp [wConsumed]
    have hMq : wMintedPending s' q = 0 := by rw [← hs']; simp [wMintedPending, hMintQ]
    have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims + amt := by rw [← hs']
    have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
    have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
    have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
    have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply := by rw [← hs']
    have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
    have hRI : s'.returnImports = s.returnImports := by rw [← hs']
    have eD : lsum (wDebited s') L = lsum (wDebited s) L := lsum_congr (fun x hx =>
      wDebited_congr (hEPx x (hNeL x hx)))
    have eC : lsum (wConsumed s') L = lsum (wConsumed s) L := lsum_congr (fun x hx =>
      wConsumed_congr (hEPx x (hNeL x hx)))
    have eM : lsum (wMintedPending s') L = lsum (wMintedPending s) L := lsum_congr (fun x hx =>
      wMintedPending_congr (hEPx x (hNeL x hx)) (by rw [hM]))
    have eB : lsum (wBurned s') K = lsum (wBurned s) K := by
      unfold wBurned; rw [hRB]
    have eI : lsum (wImported s') K = lsum (wImported s) K := by
      unfold wImported; rw [hRB, hRI]
    have hc := h.claims_eq
    have hm := h.minted_eq
    have hb := h.burned_eq
    have he := h.eth_side_eq
    refine ⟨q :: L, K, ?_⟩
    constructor
    · exact List.Pairwise.cons (fun y hy hEq => hqL (hEq ▸ hy)) h.l_nodup
    · exact h.k_nodup
    · intro p
      by_cases hp : p = q
      · subst hp; simp [hEPq]
      · rw [hEPx p hp, h.l_domain p]; simp [hp]
    · intro b; rw [hRB]; exact h.k_domain b
    · simp only [lsum]; omega
    · simp only [lsum]; omega
    · omega
    · simp only [lsum]; omega
    · intro p hp
      by_cases hpq : p = q
      · subst hpq; exact hEPq
      · rw [hEPx p hpq]; rw [hM] at hp; exact h.minted_has_packet p hp
    · intro p pkt hSome hStat
      by_cases hpq : p = q
      · subst hpq
        rw [← hs'] at hSome
        simp at hSome
        rw [← hSome] at hStat
        simp at hStat
      · rw [hEPx p hpq] at hSome; rw [hM]; exact h.consumed_was_minted p pkt hSome hStat
    · intro b hb; rw [hRI] at hb; rw [hRB]; exact h.imported_was_burned b hb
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
      injection hok with hs'
      have hConsFalse : s.ethConsumed q = false := by
        cases hc : s.ethConsumed q <;> simp_all
      have hMintFalse : s.ethMinted q = false := by
        cases hm : s.ethMinted q with
        | false => rfl
        | true =>
          have := hJ.eth_mint_implies_consumed q hm
          rw [hConsFalse] at this; exact Bool.noConfusion this
      have hStat : qPkt.status = .sourceDebited := by
        cases hs : qPkt.status with
        | sourceDebited => rfl
        | destinationConsumed =>
          have := h.consumed_was_minted q qPkt hq hs
          rw [hMintFalse] at this; exact Bool.noConfusion this
        | sourceRefunded =>
          have hCan := hJ.bft_refund_implies_eth_cancelled hEnf q qPkt hq hs
          have := hJ.eth_cancel_implies_consumed q hCan
          rw [hConsFalse] at this; exact Bool.noConfusion this
      have hqL : q ∈ L := (h.l_domain q).mp (by simp [hq])
      have hEP : s'.exportPackets = s.exportPackets := by rw [← hs']
      have hMx : ∀ x, x ≠ q → s'.ethMinted x = s.ethMinted x := by
        intro x hx; rw [← hs']; simp [hx]
      have hMq : s'.ethMinted q = true := by rw [← hs']; simp
      have hTM : s'.ethTotalMinted = s.ethTotalMinted + qPkt.amountAtoms := by rw [← hs']
      have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
      have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims := by rw [← hs']
      have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply := by rw [← hs']
      have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
      have hRI : s'.returnImports = s.returnImports := by rw [← hs']
      have uM := lsum_update (f := wMintedPending s) (g := wMintedPending s') (q := q)
        (fun x hx => (wMintedPending_congr (by rw [hEP]) (hMx x hx)).symm) h.l_nodup hqL
      have hOld : wMintedPending s q = 0 := by simp [wMintedPending, hq, hMintFalse]
      have hNew : wMintedPending s' q = qPkt.amountAtoms := by
        simp [wMintedPending, hEP, hq, hStat, hMq]
      have eD : lsum (wDebited s') L = lsum (wDebited s) L := by unfold wDebited; rw [hEP]
      have eC : lsum (wConsumed s') L = lsum (wConsumed s) L := by unfold wConsumed; rw [hEP]
      have eB : lsum (wBurned s') K = lsum (wBurned s) K := by unfold wBurned; rw [hRB]
      have eI : lsum (wImported s') K = lsum (wImported s) K := by
        unfold wImported; rw [hRB, hRI]
      have hc := h.claims_eq
      have hm := h.minted_eq
      have hb := h.burned_eq
      have he := h.eth_side_eq
      refine ⟨L, K, ?_⟩
      constructor
      · exact h.l_nodup
      · exact h.k_nodup
      · intro p; rw [hEP]; exact h.l_domain p
      · intro b; rw [hRB]; exact h.k_domain b
      · omega
      · omega
      · omega
      · omega
      · intro p hp
        rw [hEP]
        by_cases hpq : p = q
        · subst hpq; simp [hq]
        · rw [hMx p hpq] at hp; exact h.minted_has_packet p hp
      · intro p pkt hSome hSt
        rw [hEP] at hSome
        by_cases hpq : p = q
        · subst hpq; exact hMq
        · rw [hMx p hpq]; exact h.consumed_was_minted p pkt hSome hSt
      · intro b hb; rw [hRI] at hb; rw [hRB]; exact h.imported_was_burned b hb
  | ethCancel q t hok =>
    unfold ethCancelExpired at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      injection hok with hs'
      have hEP : s'.exportPackets = s.exportPackets := by rw [← hs']
      have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
      have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
      have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
      have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims := by rw [← hs']
      have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply := by rw [← hs']
      have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
      have hRI : s'.returnImports = s.returnImports := by rw [← hs']
      have eD : lsum (wDebited s') L = lsum (wDebited s) L := by unfold wDebited; rw [hEP]
      have eC : lsum (wConsumed s') L = lsum (wConsumed s) L := by unfold wConsumed; rw [hEP]
      have eM : lsum (wMintedPending s') L = lsum (wMintedPending s) L := by
        unfold wMintedPending; rw [hEP, hM]
      have eB : lsum (wBurned s') K = lsum (wBurned s) K := by unfold wBurned; rw [hRB]
      have eI : lsum (wImported s') K = lsum (wImported s) K := by
        unfold wImported; rw [hRB, hRI]
      have hc := h.claims_eq
      have hm := h.minted_eq
      have hb := h.burned_eq
      have he := h.eth_side_eq
      refine ⟨L, K, ?_⟩
      constructor
      · exact h.l_nodup
      · exact h.k_nodup
      · intro p; rw [hEP]; exact h.l_domain p
      · intro b; rw [hRB]; exact h.k_domain b
      · omega
      · omega
      · omega
      · omega
      · intro p hp; rw [hEP]; rw [hM] at hp; exact h.minted_has_packet p hp
      · intro p pkt hSome hSt; rw [hEP] at hSome; rw [hM]
        exact h.consumed_was_minted p pkt hSome hSt
      · intro b hb; rw [hRI] at hb; rw [hRB]; exact h.imported_was_burned b hb
  | destConsume q ch fh hok =>
    unfold l1DestinationConsume at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      rename_i hEthOk
      split at hok; · simp at hok
      rename_i hStatNe
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i hClaimsGe
      injection hok with hs'
      have hMinted : s.ethMinted q = true := by simpa [hEnf] using hEthOk
      have hStat : qPkt.status = .sourceDebited := by simpa [bne, beq_iff_eq] using hStatNe
      have hGe : qPkt.amountAtoms ≤ s.outstandingBridgeClaims := Nat.le_of_not_lt hClaimsGe
      have hqL : q ∈ L := (h.l_domain q).mp (by simp [hq])
      have hEPx : ∀ x, x ≠ q → s'.exportPackets x = s.exportPackets x := by
        intro x hx; rw [← hs']; simp [hx]
      have hEPq : s'.exportPackets q = some { qPkt with status := .destinationConsumed } := by
        rw [← hs']; simp
      have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
      have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
      have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
      have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims - qPkt.amountAtoms := by
        rw [← hs']
      have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply + qPkt.amountAtoms := by
        rw [← hs']
      have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
      have hRI : s'.returnImports = s.returnImports := by rw [← hs']
      have uD := lsum_update (f := wDebited s) (g := wDebited s') (q := q)
        (fun x hx => (wDebited_congr (hEPx x hx)).symm) h.l_nodup hqL
      have uC := lsum_update (f := wConsumed s) (g := wConsumed s') (q := q)
        (fun x hx => (wConsumed_congr (hEPx x hx)).symm) h.l_nodup hqL
      have uM := lsum_update (f := wMintedPending s) (g := wMintedPending s') (q := q)
        (fun x hx => (wMintedPending_congr (hEPx x hx) (by rw [hM])).symm) h.l_nodup hqL
      have d0 : wDebited s q = qPkt.amountAtoms := by simp [wDebited, hq, hStat]
      have d1 : wDebited s' q = 0 := by simp [wDebited, hEPq]
      have c0 : wConsumed s q = 0 := by simp [wConsumed, hq, hStat]
      have c1 : wConsumed s' q = qPkt.amountAtoms := by simp [wConsumed, hEPq]
      have m0 : wMintedPending s q = qPkt.amountAtoms := by
        simp [wMintedPending, hq, hStat, hMinted]
      have m1 : wMintedPending s' q = 0 := by simp [wMintedPending, hEPq]
      have eB : lsum (wBurned s') K = lsum (wBurned s) K := by unfold wBurned; rw [hRB]
      have eI : lsum (wImported s') K = lsum (wImported s) K := by
        unfold wImported; rw [hRB, hRI]
      have hc := h.claims_eq
      have hm := h.minted_eq
      have hb := h.burned_eq
      have he := h.eth_side_eq
      refine ⟨L, K, ?_⟩
      constructor
      · exact h.l_nodup
      · exact h.k_nodup
      · intro p
        by_cases hpq : p = q
        · subst hpq; simp [hEPq, hqL]
        · rw [hEPx p hpq]; exact h.l_domain p
      · intro b; rw [hRB]; exact h.k_domain b
      · omega
      · omega
      · omega
      · omega
      · intro p hp
        by_cases hpq : p = q
        · subst hpq; simp [hEPq]
        · rw [hEPx p hpq]; rw [hM] at hp; exact h.minted_has_packet p hp
      · intro p pkt hSome hSt
        rw [hM]
        by_cases hpq : p = q
        · subst hpq; exact hMinted
        · rw [hEPx p hpq] at hSome; exact h.consumed_was_minted p pkt hSome hSt
      · intro b hb; rw [hRI] at hb; rw [hRB]; exact h.imported_was_burned b hb
  | refundSource q proofHash bh hok =>
    unfold l1RefundSource at hok
    cases hq : s.exportPackets q with
    | none => simp [hq] at hok
    | some qPkt =>
      rw [hq] at hok; dsimp at hok
      split at hok; · simp at hok
      rename_i hEthOk
      split at hok; · simp at hok
      rename_i hStatNe
      split at hok; · simp at hok
      split at hok; · simp at hok
      split at hok; · simp at hok
      rename_i hClaimsGe
      injection hok with hs'
      have hCancelled : s.ethCancelled q = true := by
        simp [hEnf] at hEthOk; exact hEthOk.1
      have hMintFalse : s.ethMinted q = false := by
        cases hm : s.ethMinted q with
        | false => rfl
        | true => exact False.elim (hJ.eth_mint_cancel_disjoint q ⟨hm, hCancelled⟩)
      have hStat : qPkt.status = .sourceDebited := by simpa [bne, beq_iff_eq] using hStatNe
      have hGe : qPkt.amountAtoms ≤ s.outstandingBridgeClaims := Nat.le_of_not_lt hClaimsGe
      have hqL : q ∈ L := (h.l_domain q).mp (by simp [hq])
      have hEPx : ∀ x, x ≠ q → s'.exportPackets x = s.exportPackets x := by
        intro x hx; rw [← hs']; simp [hx]
      have hEPq : s'.exportPackets q = some { qPkt with status := .sourceRefunded } := by
        rw [← hs']; simp
      have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
      have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
      have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
      have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims - qPkt.amountAtoms := by
        rw [← hs']
      have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply := by rw [← hs']
      have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
      have hRI : s'.returnImports = s.returnImports := by rw [← hs']
      have uD := lsum_update (f := wDebited s) (g := wDebited s') (q := q)
        (fun x hx => (wDebited_congr (hEPx x hx)).symm) h.l_nodup hqL
      have uC := lsum_update (f := wConsumed s) (g := wConsumed s') (q := q)
        (fun x hx => (wConsumed_congr (hEPx x hx)).symm) h.l_nodup hqL
      have uM := lsum_update (f := wMintedPending s) (g := wMintedPending s') (q := q)
        (fun x hx => (wMintedPending_congr (hEPx x hx) (by rw [hM])).symm) h.l_nodup hqL
      have d0 : wDebited s q = qPkt.amountAtoms := by simp [wDebited, hq, hStat]
      have d1 : wDebited s' q = 0 := by simp [wDebited, hEPq]
      have c0 : wConsumed s q = 0 := by simp [wConsumed, hq, hStat]
      have c1 : wConsumed s' q = 0 := by simp [wConsumed, hEPq]
      have m0 : wMintedPending s q = 0 := by simp [wMintedPending, hq, hMintFalse]
      have m1 : wMintedPending s' q = 0 := by simp [wMintedPending, hEPq]
      have eB : lsum (wBurned s') K = lsum (wBurned s) K := by unfold wBurned; rw [hRB]
      have eI : lsum (wImported s') K = lsum (wImported s) K := by
        unfold wImported; rw [hRB, hRI]
      have hc := h.claims_eq
      have hm := h.minted_eq
      have hb := h.burned_eq
      have he := h.eth_side_eq
      refine ⟨L, K, ?_⟩
      constructor
      · exact h.l_nodup
      · exact h.k_nodup
      · intro p
        by_cases hpq : p = q
        · subst hpq; simp [hEPq, hqL]
        · rw [hEPx p hpq]; exact h.l_domain p
      · intro b; rw [hRB]; exact h.k_domain b
      · omega
      · omega
      · omega
      · omega
      · intro p hp
        by_cases hpq : p = q
        · subst hpq; simp [hEPq]
        · rw [hEPx p hpq]; rw [hM] at hp; exact h.minted_has_packet p hp
      · intro p pkt hSome hSt
        rw [hM]
        by_cases hpq : p = q
        · subst hpq; rw [hEPq] at hSome; cases hSome; simp at hSt
        · rw [hEPx p hpq] at hSome; exact h.consumed_was_minted p pkt hSome hSt
      · intro b hb; rw [hRI] at hb; rw [hRB]; exact h.imported_was_burned b hb
  | ethBurn b amt hok =>
    unfold ethBurnForReturn at hok
    split at hok; · simp at hok
    split at hok; · simp at hok
    rename_i hFresh
    split at hok; · simp at hok
    injection hok with hs'
    have hNone : s.ethReturnBurned b = none := by
      cases hb : s.ethReturnBurned b with
      | none => rfl
      | some _ => simp [hb] at hFresh
    have hbK : b ∉ K := fun hm => by
      have := (h.k_domain b).mpr hm
      rw [hNone] at this; simp at this
    have hImpFalse : s.returnImports b = false := by
      cases hi : s.returnImports b with
      | false => rfl
      | true =>
        have := h.imported_was_burned b hi
        rw [hNone] at this; simp at this
    have hNeK : ∀ x ∈ K, x ≠ b := fun x hx hEq => hbK (hEq ▸ hx)
    have hRBx : ∀ x, x ≠ b → s'.ethReturnBurned x = s.ethReturnBurned x := by
      intro x hx; rw [← hs']; simp [hx]
    have hRBb : s'.ethReturnBurned b = some amt := by rw [← hs']; simp
    have hEP : s'.exportPackets = s.exportPackets := by rw [← hs']
    have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
    have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
    have hTB : s'.ethTotalBurned = s.ethTotalBurned + amt := by rw [← hs']
    have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims := by rw [← hs']
    have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply := by rw [← hs']
    have hRI : s'.returnImports = s.returnImports := by rw [← hs']
    have eD : lsum (wDebited s') L = lsum (wDebited s) L := by unfold wDebited; rw [hEP]
    have eC : lsum (wConsumed s') L = lsum (wConsumed s) L := by unfold wConsumed; rw [hEP]
    have eM : lsum (wMintedPending s') L = lsum (wMintedPending s) L := by
      unfold wMintedPending; rw [hEP, hM]
    have eB : lsum (wBurned s') K = lsum (wBurned s) K := lsum_congr (fun x hx =>
      wBurned_congr (hRBx x (hNeK x hx)))
    have eI : lsum (wImported s') K = lsum (wImported s) K := lsum_congr (fun x hx =>
      wImported_congr (by rw [hRI]) (hRBx x (hNeK x hx)))
    have bq : wBurned s' b = amt := by simp [wBurned, hRBb]
    have iq : wImported s' b = 0 := by simp [wImported, hRI, hImpFalse]
    have hc := h.claims_eq
    have hm := h.minted_eq
    have hb := h.burned_eq
    have he := h.eth_side_eq
    refine ⟨L, b :: K, ?_⟩
    constructor
    · exact h.l_nodup
    · exact List.Pairwise.cons (fun y hy hEq => hbK (hEq ▸ hy)) h.k_nodup
    · intro p; rw [hEP]; exact h.l_domain p
    · intro x
      by_cases hx : x = b
      · subst hx; simp [hRBb]
      · rw [hRBx x hx, h.k_domain x]; simp [hx]
    · omega
    · omega
    · simp only [lsum]; omega
    · simp only [lsum]; omega
    · intro p hp; rw [hEP]; rw [hM] at hp; exact h.minted_has_packet p hp
    · intro p pkt hSome hSt; rw [hEP] at hSome; rw [hM]
      exact h.consumed_was_minted p pkt hSome hSt
    · intro x hx
      rw [hRI] at hx
      by_cases hxb : x = b
      · subst hxb; simp [hRBb]
      · rw [hRBx x hxb]; exact h.imported_was_burned x hx
  | returnImport b amt bh fh hok =>
    unfold l1ReturnImport at hok
    split at hok; · simp at hok
    rename_i hNotImp
    split at hok; · simp at hok
    split at hok; · simp at hok
    rename_i hEthOk
    split at hok; · simp at hok
    split at hok; · simp at hok
    rename_i hEthGe
    injection hok with hs'
    have hImpFalse : s.returnImports b = false := by
      cases hi : s.returnImports b <;> simp_all
    have hBurned : s.ethReturnBurned b = some amt := by
      simpa [hEnf] using hEthOk
    have hGe : amt ≤ s.ethereumSpendableSupply := Nat.le_of_not_lt hEthGe
    have hbK : b ∈ K := (h.k_domain b).mp (by simp [hBurned])
    have hRIx : ∀ x, x ≠ b → s'.returnImports x = s.returnImports x := by
      intro x hx; rw [← hs']; simp [hx]
    have hRIb : s'.returnImports b = true := by rw [← hs']; simp
    have hEP : s'.exportPackets = s.exportPackets := by rw [← hs']
    have hM : s'.ethMinted = s.ethMinted := by rw [← hs']
    have hTM : s'.ethTotalMinted = s.ethTotalMinted := by rw [← hs']
    have hTB : s'.ethTotalBurned = s.ethTotalBurned := by rw [← hs']
    have hO : s'.outstandingBridgeClaims = s.outstandingBridgeClaims := by rw [← hs']
    have hE : s'.ethereumSpendableSupply = s.ethereumSpendableSupply - amt := by rw [← hs']
    have hRB : s'.ethReturnBurned = s.ethReturnBurned := by rw [← hs']
    have eD : lsum (wDebited s') L = lsum (wDebited s) L := by unfold wDebited; rw [hEP]
    have eC : lsum (wConsumed s') L = lsum (wConsumed s) L := by unfold wConsumed; rw [hEP]
    have eM : lsum (wMintedPending s') L = lsum (wMintedPending s) L := by
      unfold wMintedPending; rw [hEP, hM]
    have eB : lsum (wBurned s') K = lsum (wBurned s) K := by unfold wBurned; rw [hRB]
    have uI := lsum_update (f := wImported s) (g := wImported s') (q := b)
      (fun x hx => (wImported_congr (hRIx x hx) (by rw [hRB])).symm) h.k_nodup hbK
    have i0 : wImported s b = 0 := by simp [wImported, hImpFalse]
    have i1 : wImported s' b = amt := by simp [wImported, hRIb, hRB, hBurned]
    have hc := h.claims_eq
    have hm := h.minted_eq
    have hb := h.burned_eq
    have he := h.eth_side_eq
    refine ⟨L, K, ?_⟩
    constructor
    · exact h.l_nodup
    · exact h.k_nodup
    · intro p; rw [hEP]; exact h.l_domain p
    · intro x; rw [hRB]; exact h.k_domain x
    · omega
    · omega
    · omega
    · omega
    · intro p hp; rw [hEP]; rw [hM] at hp; exact h.minted_has_packet p hp
    · intro p pkt hSome hSt; rw [hEP] at hSome; rw [hM]
      exact h.consumed_was_minted p pkt hSome hSt
    · intro x hx
      rw [hRB]
      by_cases hxb : x = b
      · subst hxb; simp [hBurned]
      · rw [hRIx x hxb] at hx; exact h.imported_was_burned x hx

theorem bft_supply_inv_reachable
    (routeId initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId .bftCheckpoint false
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s) :
    BftSupplyInv s := by
  induction hReach with
  | refl =>
    exact bft_supply_inv_init routeId .bftCheckpoint false
      initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks
  | @tail sMid _ hTrace hStep ih =>
    have hJ := joint_invariant_reachable routeId .bftCheckpoint false
      initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks hTrace
    have hEnf : sMid.enforcesEthProof = true := by
      unfold JointBridgeState.enforcesEthProof
      rw [hJ.config_immutable.2.1, hJ.config_immutable.2.2]
      rfl
    exact bft_supply_inv_step hJ hEnf ih hStep

/--
  **Theorem (cross-chain supply bound on BFT_CHECKPOINT routes).**
  In every state reachable from a BFT_CHECKPOINT route with `allowUnverifiedReplay = false`,
  L1 spendable supply plus the wrapped supply still outstanding on Ethereum is at most the
  initial L1 supply:

    `pftlSpendableSupply + ethTotalMinted ≤ initialPftlSupply + ethTotalBurned`, hence
    `pftlSpendableSupply + (ethTotalMinted - ethTotalBurned) ≤ initialPftlSupply`.

  This is the statement that excludes a refund-and-mint double spend at the supply level.
  It holds inside the model only: it assumes Ethereum event proofs read by L1 are correct
  and final (Part B header), and it says nothing about CONTROLLED routes (see Section 6).
-/
theorem bft_route_cross_chain_supply_bound
    (routeId initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks : Nat)
    {s : JointBridgeState}
    (hReach : JointReachable
      (JointBridgeState.init routeId .bftCheckpoint false
        initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks) s) :
    s.pftlSpendableSupply + s.ethTotalMinted ≤ initialPftlSupply + s.ethTotalBurned ∧
    s.pftlSpendableSupply + (s.ethTotalMinted - s.ethTotalBurned) ≤ initialPftlSupply := by
  have hCons := l1_supply_conservation routeId .bftCheckpoint false
    initialPftlSupply routeSupplyCap packetNotionalCap returnFinalityBlocks hReach
  obtain ⟨L, K, h⟩ := bft_supply_inv_reachable routeId initialPftlSupply routeSupplyCap
    packetNotionalCap returnFinalityBlocks hReach
  have hMPle : lsum (wMintedPending s) L ≤ lsum (wDebited s) L := lsum_le (fun x _ => by
    unfold wMintedPending wDebited
    cases s.exportPackets x with
    | none => exact Nat.le_refl _
    | some pkt =>
      dsimp only
      by_cases hc : pkt.status = .sourceDebited ∧ s.ethMinted x = true
      · simp [hc]
      · simp only [hc, if_false]; exact Nat.zero_le _)
  have hImple : lsum (wImported s) K ≤ lsum (wBurned s) K := lsum_le (fun x _ => by
    unfold wImported wBurned
    split
    · exact Nat.le_refl _
    · exact Nat.zero_le _)
  have hM := h.minted_eq
  have hB := h.burned_eq
  have hE := h.eth_side_eq
  have hO := h.claims_eq
  constructor <;> omega

/-! ## Section 6: Without the Ethereum Proof Check the Bound Fails (worked example) -/

/--
  **Worked example (CONTROLLED route, model only).** On a route where L1 does not read the
  Ethereum side (`trustClass = .controlled`), one concrete trace refunds a packet on L1 and
  mints it on Ethereum: L1 spendable returns to 100 while 10 wrapped tokens exist, so
  `pftlSpendableSupply + ethTotalMinted = 110 > 100 + ethTotalBurned`.
  This shows only that `bft_route_cross_chain_supply_bound` depends on the Ethereum proof
  check. It says nothing about the real CONTROLLED route: the Rust treats those routes as
  rehearsal-only and operator-attested (`verify_live_route_initialization` forbids live value;
  `verify_destination_consume` / `verify_source_refund` defer to operator authorization),
  and this model has no operator at all.
-/
theorem controlled_route_model_without_eth_check_breaks_supply_bound :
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
      s3.ethTotalMinted = 10 ∧
      s3.ethTotalBurned = 0 ∧
      s3.pftlSpendableSupply + s3.ethTotalMinted > 100 + s3.ethTotalBurned := by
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
  refine ⟨s1, s2, s3, pkt2, ?_, ?_, ?_, rfl, rfl, rfl, rfl, rfl, rfl, by decide⟩
  · simp [l1ExportDebit, s0, s1, pkt1, JointBridgeState.init]
  · simp [l1RefundSource, s1, s2, s0, pkt1, pkt2, JointBridgeState.init,
          JointBridgeState.enforcesEthProof, expectedNonConsumptionProofHash]
  · simp [ethConsumeMint, s2, s3, s1, s0, pkt1, pkt2, JointBridgeState.init]

end BridgeFinality.ExportRefund

namespace BridgeFinality.ExportRefund

/-- Hardened verified routes. The proof oracle still supplies authenticated
    events and matching packet, receipt, route, sender and asset commitments.
    The route creation height determines which event version is admissible. -/
structure CancellationEvidence where
  cancelled : Nat
  finalized : Nat
  tree : Nat
  checkpointBlock : Nat
  checkpointHead : Nat
  eventV2 : Bool
  eventBlock : Nat
  weighted : Bool
  refundAmount : Nat
  settlementValue : Nat

def verifiedRefund (s : JointBridgeState) (p proofHash height : Nat)
    (upgraded : Bool) (settlement : Option Nat) (ev : CancellationEvidence) :
    Except BridgeErr JointBridgeState :=
  match s.exportPackets p with
  | none => .error .unknownPacket
  | some pkt =>
    if s.enforcesEthProof ∧ ev.cancelled = ev.checkpointBlock ∧
        ev.finalized = ev.checkpointHead ∧ ev.cancelled + s.returnFinalityBlocks ≤ ev.finalized ∧
        pkt.sourceHeight ≤ ev.tree ∧ ev.tree < height ∧ ev.eventV2 = upgraded ∧
        (upgraded = true → ev.weighted = true ∧ ev.eventBlock = ev.cancelled ∧
          ev.refundAmount = pkt.amountAtoms ∧ ev.settlementValue > 0 ∧
          settlement = some ev.settlementValue) then
      l1RefundSource s p proofHash height
    else .error .missingEthCancelProof

theorem verified_refund_is_final_step {s t : JointBridgeState} {p proofHash height : Nat}
    {upgraded : Bool} {settlement : Option Nat} {ev : CancellationEvidence}
    (h : verifiedRefund s p proofHash height upgraded settlement ev = .ok t) :
    JointStep s t ∧ ev.cancelled + s.returnFinalityBlocks ≤ ev.finalized ∧
    ev.tree < height ∧ ev.eventV2 = upgraded ∧
    (upgraded = true → ev.weighted = true ∧ ev.eventBlock = ev.cancelled) := by
  unfold verifiedRefund at h
  split at h
  · cases h
  · split at h
    · next guards =>
      rcases guards with ⟨_, _, _, finality, _, tree, version, extra⟩
      exact ⟨.refundSource p proofHash height h, finality, tree, version,
        fun active => ⟨(extra active).1, (extra active).2.1⟩⟩
    · cases h

end BridgeFinality.ExportRefund
