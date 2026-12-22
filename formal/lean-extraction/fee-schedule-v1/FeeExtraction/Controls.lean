import FeeExtraction.ProofUnits
import FeeExtraction.MinimumFee

/-! Worked examples: the theorems are not empty, and `None` does occur. -/

namespace postfiat_execution
open Aeneas Aeneas.Std Result fee_schedule_v1

/-- `TxMetrics::new` in Rust, with the family and payload chosen. -/
def metrics (family : TxFamily) (payload : U64) : TxMetrics :=
  { family, sig_scheme := .MlDsa65, payload_bytes := payload, creates_new_account := false
    creation_reserve := 0#u64, quorum_votes := 0#u64, input_count := 0#u64, output_count := 0#u64
    proof_count := 0#u64, orchard_action_count := 0#u64, governance_work := 0#u64
    amendment_count := 0#u64, fastpay_pruning_active := false, pq_multiplier_bps := 10000#u64 }

/-- A private primary with a 4,096-byte payload costs 84,024 atoms: two proofs, 8 payload and 16 state quanta. -/
example : ∃ f, minimum_fee_v1 (metrics .AssetOrchardPrivatePrimary 4096#u64) = ok (some f) ∧ f.val = 84024 := by
  have h := minimum_fee_v1_exact (metrics .AssetOrchardPrivatePrimary 4096#u64)
  have h1 : FeeScheduleV1.canonicalStateBytes (abs (metrics .AssetOrchardPrivatePrimary 4096#u64)) = 4096 := rfl
  have h2 : FeeScheduleV1.minimumFee FeeScheduleV1.v1Params (abs (metrics .AssetOrchardPrivatePrimary 4096#u64))
      = 84024 := by rfl
  rwa [h1, h2, ite_eq_left (by scalar_tac)] at h

/-- The model prices a governance quorum batch at 0, but the Rust refuses it when its state bytes pass `u64`. -/
example : minimum_fee_v1 { metrics .GovernanceQuorumBatch 0#u64 with amendment_count := 18446744073709551615#u64 }
    = ok none := by
  have h := minimum_fee_v1_exact { metrics .GovernanceQuorumBatch 0#u64 with amendment_count := 18446744073709551615#u64 }
  have h1 : FeeScheduleV1.canonicalStateBytes
      (abs { metrics .GovernanceQuorumBatch 0#u64 with amendment_count := 18446744073709551615#u64 })
      = 23296 * 18446744073709551615 := by rfl
  rwa [h1, ite_eq_right (by scalar_tac)] at h

end postfiat_execution
