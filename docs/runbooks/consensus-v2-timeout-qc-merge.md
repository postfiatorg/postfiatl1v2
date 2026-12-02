# Consensus v2 Timeout-QC Merge Activation

This runbook switches on the merged timeout-QC rule (`ConsensusV2TimeoutQcRule::MergeSameBlock`, PR #367) on a running network.

## What changes at the activation height

A timeout certificate names one high QC: the highest prepare QC its votes report. The released rule (`Strict`) refuses a certificate whose votes report two QCs of the same rank that differ in any field, the certificate ID included. Two prepare QCs for the **same block** from different signer subsets have different IDs. An honest leader builds one QC per view, so this needs one faulty leader (it aggregates two QCs, hands them to different validators and goes silent) or a manual re-certification. Once the validators that time out hold both, no timeout certificate can be formed and the height cannot leave the view.

From the activation height, the merged rule picks the QC with the smallest certificate ID when all top-rank QCs name one block. Two different blocks at the top rank are still refused. Wherever the released rule accepts a certificate, the merged rule accepts it with the same high QC. It also accepts the certificates above, which the released rule refuses. Below the height every binary applies the released rule unchanged, so the existing chain replays byte for byte.

## New chain

Set the genesis field `consensus_v2_timeout_qc_merge_activation_height` to `1`. Nothing else is needed. Leave it out and the chain uses the released rule until governance sets a height.

## Who must upgrade, and when

**Step 1 — every process built from `crates/node`, before the amendment is proposed.** That means validator nodes, observers and full nodes that run `verify-blocks` or verify finalized checkpoints, RPC nodes, and `pftl-swapd`. Until activation, the new build behaves exactly like the old one. An old build does not know the amendment kind `consensus_v2_timeout_qc_merge_activation_height`. Do not propose the amendment while any validator or observer still runs one.

**Step 2 — the SP1 guests, before the activation height.** Three guests verify a full consensus v2 commit, timeout certificate included, for their target block (`verify_pftl_finality_segment_v1` → `verify_consensus_v2_commit` in `crates/pfusdc_proofs`):

| Guest | Path to the check |
|---|---|
| `programs/pfusdc-egress` | `verify_egress_witness_v1`, `verify_checkpoint_witness_v1` |
| `programs/pft-lane-export` | `crates/pft_lane_proofs` → `verify_pftl_finality_segment_v1`, `verify_checkpoint_witness_v1` |
| `programs/pftl-uniswap-receipt` | `crates/pftl_uniswap_proofs` → `verify_pftl_finality_segment_v1` |

Ancestry blocks are checked through their precommit QC only, so only the target block's certificate matters. The ingress guests do not link `crates/ordering_fast`.

This change moves the compiled bytes, and so the verifying key, of all three guests. A guest built from this source applies the merged rule at every height. That proves every block the previous guest proves, because the merged rule accepts all the certificates the released rule accepts, with the same QC. It also proves blocks after activation whose certificate merged two same-block QCs. The public values do not change, only the program key.

Order:

1. Build each guest from the release commit in the pinned SP1 Docker image, twice from clean trees (the `pft-lane-export-identity` and `arc-proof-identities` workflows do this). Commit the new `elf/`, `program-info.json` and `releases.json` entry.
2. For each verifier contract that pins one of these keys on this chain, register the new key through that route's usual rotation (a new route epoch or a successor verifier, as recorded in its deployment manifest). Keep the old key valid for proofs already in flight.
3. Switch the provers and relays (`tools/pfusdc-tier4-prover`, `tools/pft-lane-export-prover`, `tools/pftl-uniswap-prover`) to the new ELF.
4. Check that a proof of a recent block verifies against every new key.

**Step 3 — activation.** Propose and ratify the amendment with a height well after the ratification block:

```bash
postfiat-node ratify-consensus-v2-timeout-qc-merge-activation-height \
  --validators CSV --height H --amendment-file amendment.json
```

Sign, assemble and submit it like any other governance amendment. A height at or before the amendment's own block is refused with `invalid_consensus_v2_timeout_qc_merge_activation_height`. The governed height is the lowest unpaused amendment value: a later amendment can bring it forward but cannot postpone or cancel it. Before the amendment's block you can still hold it back with `--paused` or a veto window.

## If a merged certificate appears before everyone has upgraded

A merged certificate can only appear at or after `H`; below `H` the new build refuses one exactly as the old build does.

- **A validator or observer still on the old build** refuses the view-change proposal and the commit that carries such a certificate. It stops at that height and does not accept another block there: a stall, not a fork. Upgrade it and it verifies the commit and catches up. If old validators hold more than `f` votes, the merged certificate's proposal cannot reach a quorum. The height then moves on through a later view whose certificate both rules accept.
- **A guest that was not rotated** cannot prove a target block whose commit carries such a certificate. A withdrawal whose burn is in that block waits until the new key is registered. No funds are lost, and the old key can never prove anything wrong. A checkpoint can use a later target block.

## Known cost not changed here

A validator may sign a timeout with no QC and then precommit at the same view. If `f + 1` validators do so, the next view fails and the view after it re-proposes the locked block. That costs one extra view, not a deadlock (test `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`). Timer-driven view changes make it more frequent; on `main` since #374 the validator block loop changes view on its own timer. It is tracked in issue #375.

## Evidence

- `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs`: the released rule is kept verbatim and compared with a copy of the `cade001b2` function on 200,000 random vote sets, accepted and refused, error text included. The merged rule returns the same QC wherever the released rule accepts. The two faulty-leader cases (`n = 4`, `n = 6`) are refused before activation and certified from it.
- `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean`: general Lean proofs of the merged rule's properties and that it extends the released rule (hand-written model, see its `README.md`).
- `formal/lean/consensus-v2/ConsensusV2/ViewChangeLiveness.lean` (#430): for any committee size `n` and quorum `q` with `2q > n + f` and at most `f` faulty validators, the merged rule never refuses a timeout quorum whose prepare QCs are authentic (`highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`, `verifyTimeoutCertificate_ok_of_authentic_votes`). Since #426 the Lean check pins these statements by SHA-256 fingerprint in `lean-check.toml`.
- Archived-chain replay: `scripts/release-replay-check` replays devnet-2 from its first block with every release candidate.
