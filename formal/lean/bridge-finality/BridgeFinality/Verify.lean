import BridgeFinality.VerifierV2
import BridgeFinality.ExportRefund
import BridgeFinality.SolanaBridge

/-!
  Axiom Audit Module: verifies that EVERY theorem in Parts A, B, and C depends ONLY
  on standard Lean 4 axioms (`propext`, `Classical.choice`, `Quot.sound`) —
  zero `sorryAx`, zero custom `axiom`.
-/

-- Part A: PFTLReceiptFinalityVerifierV2 (and V1 P0-01 Counterexample)
#print axioms BridgeFinality.VerifierV2.v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee
#print axioms BridgeFinality.VerifierV2.v2_rejects_unauthenticated_committee
#print axioms BridgeFinality.VerifierV2.v2_non_advancing_does_not_record_checkpoint
#print axioms BridgeFinality.VerifierV2.v2_inductive_committee_ancestry_soundness
#print axioms BridgeFinality.VerifierV2.v2_tip_height_monotone
#print axioms BridgeFinality.VerifierV2.v2_advanceCheckpoint_strictly_increases_tip
#print axioms BridgeFinality.VerifierV2.v2_pinned_tip_is_canonical
#print axioms BridgeFinality.VerifierV2.v2_no_receipt_replay
#print axioms BridgeFinality.VerifierV2.v2_no_nullifier_replay
#print axioms BridgeFinality.VerifierV2.v2_verifyAndAccept_increments_consumed_count
#print axioms BridgeFinality.VerifierV2.v2_canonical_height_overwrite_without_height_uniqueness
#print axioms BridgeFinality.VerifierV2.v2_canonical_height_immutable_under_height_uniqueness
#print axioms BridgeFinality.VerifierV2.v2_verifyAndAccept_can_advance_from_non_tip_prior

-- Part B: Cross-Chain Export/Refund Mutual Exclusion
#print axioms BridgeFinality.ExportRefund.l1_destination_consumed_absorbing
#print axioms BridgeFinality.ExportRefund.l1_source_refunded_absorbing
#print axioms BridgeFinality.ExportRefund.l1_export_refund_mutual_exclusion
#print axioms BridgeFinality.ExportRefund.eth_mint_cancel_mutual_exclusion
#print axioms BridgeFinality.ExportRefund.l1_supply_conservation
#print axioms BridgeFinality.ExportRefund.bft_route_no_refund_and_eth_mint
#print axioms BridgeFinality.ExportRefund.bft_route_refund_blocks_future_eth_mint
#print axioms BridgeFinality.ExportRefund.unverified_refund_allows_cross_chain_double_spend

-- Part C: Solana Bridge Deposit & Cap Bound
#print axioms BridgeFinality.SolanaBridge.solana_single_receipt_cap_bound
#print axioms BridgeFinality.SolanaBridge.solana_batch_cap_bound
#print axioms BridgeFinality.SolanaBridge.solana_batch_fails_atomically_when_supply_exceeds_cap
#print axioms BridgeFinality.SolanaBridge.solana_no_duplicate_deposit_credit
#print axioms BridgeFinality.SolanaBridge.solana_epoch_authenticated_validator_binding
