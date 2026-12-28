import FeeScheduleV1.Safety

namespace FeeScheduleV1

/-- A single executable conformance vector comparing expected vs computed v1 minimum fee and proof units. -/
structure FeeVector where
  label : String
  metrics : TxMetrics
  expectedFee : Nat
  expectedProofUnits : Nat
  deriving DecidableEq, Repr

/-- Fee vectors for the calibrated families, certificate and signing boundaries, and two synthetic Section 3.4 FastLane vectors. -/
def canonicalVectors : List FeeVector :=
  [ { label := "transparent", metrics := benchPlain, expectedFee := 22, expectedProofUnits := 0 }
  , { label := "everyday", metrics := benchEveryday, expectedFee := 40, expectedProofUnits := 0 }
  , { label := "root_payment", metrics := benchRootPayment, expectedFee := 266, expectedProofUnits := 0 }
  , { label := "fastpay_cert_unpruned", metrics := benchFastPayCertUnpruned, expectedFee := 394, expectedProofUnits := 0 }
  , { label := "fastpay_cert_pruned", metrics := benchFastPayCertPruned, expectedFee := 221, expectedProofUnits := 0 }
  , { label := "fastpay_unwrap_unpruned", metrics := benchFastPayUnwrapUnpruned, expectedFee := 356, expectedProofUnits := 0 }
  , { label := "fastpay_unwrap_pruned", metrics := benchFastPayUnwrapPruned, expectedFee := 214, expectedProofUnits := 0 }
  , { label := "fastlane_certificate", metrics := mkBench .fastLaneCertificate .mlDsa65 65536 false 10 5 0 0 0 0 0 false, expectedFee := 219, expectedProofUnits := 0 }
  , { label := "fastlane_dual", metrics := mkBench .fastLaneCertificate .slhDsaRootWithEveryday 65536 false 10 5 0 0 0 0 0 false, expectedFee := 348, expectedProofUnits := 0 }
  , { label := "fastswap", metrics := benchFastSwap, expectedFee := 1055, expectedProofUnits := 0 }
  , { label := "nav_reserve", metrics := benchNavReserve, expectedFee := 35059, expectedProofUnits := 1000 }
  , { label := "nav_mint", metrics := benchNavMint, expectedFee := 79, expectedProofUnits := 0 }
  , { label := "orchard_native", metrics := benchOrchardNative, expectedFee := 14053, expectedProofUnits := 325 }
  , { label := "asset_orchard_swap", metrics := benchAssetOrchardSwap, expectedFee := 42058, expectedProofUnits := 1050 }
  , { label := "asset_orchard_split", metrics := { benchAssetOrchardSwap with proofCount := 2 }, expectedFee := 84058, expectedProofUnits := 2100 }
  , { label := "asset_orchard_egress", metrics := benchAssetOrchardEgress, expectedFee := 42034, expectedProofUnits := 1050 }
  , { label := "nft_mint", metrics := benchNftMint, expectedFee := 76, expectedProofUnits := 0 }
  , { label := "nft_offer", metrics := benchNftOffer, expectedFee := 42, expectedProofUnits := 0 }
  , { label := "governance_quorum", metrics := benchGovernance, expectedFee := 0, expectedProofUnits := 0 }
  , { label := "fastswap_two_quorums", metrics := { benchFastSwap with payloadBytes := 183355 }, expectedFee := 1056, expectedProofUnits := 0 }
  , { label := "fastpay_cert_quorum_17", metrics := { benchFastPayCertPruned with payloadBytes := 178635, quorumVotes := 17 }, expectedFee := 667, expectedProofUnits := 0 }
  , { label := "fastpay_unwrap_quorum_17", metrics := { benchFastPayUnwrapPruned with payloadBytes := 173498, quorumVotes := 17 }, expectedFee := 657, expectedProofUnits := 0 }
  , { label := "fastpay_eight_outputs", metrics := { benchFastPayCertPruned with payloadBytes := 76238, outputCount := 8 }, expectedFee := 7275, expectedProofUnits := 0 }
  , { label := "everyday_signed_payment", metrics := { benchEveryday with payloadBytes := 15376, createsNewAccount := true, creationReserve := 10 }, expectedFee := 52, expectedProofUnits := 0 }
  ]

def checkVector (v : FeeVector) : Bool :=
  minimumFee v1Params v.metrics == v.expectedFee &&
  txProofUnits v1Params v.metrics == v.expectedProofUnits

def checkAllCanonicalVectors : Bool :=
  canonicalVectors.all checkVector

/-- Parse a tab-separated external trace line: `label\tfee\tproofUnits` and compare against canonical vectors. -/
def checkTraceLine (line : String) : Bool :=
  let trimmed := line.trim
  if trimmed.isEmpty || trimmed.startsWith "#" then
    true
  else
    match trimmed.splitOn "\t" with
    | [lbl, feeStr, unitsStr] =>
        match feeStr.toNat?, unitsStr.toNat?, canonicalVectors.find? (fun v => v.label == lbl) with
        | some f, some u, some vec =>
            minimumFee v1Params vec.metrics == f && txProofUnits v1Params vec.metrics == u
        | _, _, _ => false
    | _ => false

def checkTraceText (content : String) : Bool :=
  (content.splitOn "\n").all checkTraceLine

/-- The first root-authorized SP1 proof and the ordinary proofs share one block. -/
theorem shared_sp1_budget :
    let cfg : ActivationConfig := ⟨some 1, none⟩
    let empty : BlockBudgetState := ⟨0, 0, 0, 0, 0, 0⟩
    let proof := (benchNavReserve, 0, minimumFee v1Params benchNavReserve)
    let root := admitBlockSeq cfg v1Params 1 empty [proof]
    let block := admitBlockSeq cfg v1Params 1 root (List.replicate 4 proof)
    root.usedProofUnits = 1000 ∧ block.usedProofUnits = 4000 := by
  decide

theorem canonical_vectors_exact : checkAllCanonicalVectors = true := by
  decide

end FeeScheduleV1
