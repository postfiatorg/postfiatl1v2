# Lane export program

The SP1 guest for PFT exports from an external lane to Base. It reads the versioned CBOR `ExternalLaneExportProgramInputV1`, a `withdrawal` (one export) or a `checkpoint`. It runs `verify_external_lane_export_witness_v1` or `verify_external_lane_checkpoint_witness_v1` (`crates/pft_lane_proofs`) and commits `canonical_bytes_without_commitment()` of the result. The statement is in the design note, section "Base half, step 3" (`docs/specs/pft-erc20-base-bridge-phase3-export-design-20261105.md`).

It has its own key. The pfUSDC egress program (`programs/pfusdc-egress`) binds a burn receipt and the bridge-exit root, which a lane export does not have. That program and its key are unchanged.

## Release identity

`elf/pft-lane-export-program` and `program-info.json` are the program's identity:

- ELF sha256: `e675d665888dd3ba5879d4fca6a146364aa2116cf8c6c5949363a7160c81be98`
- Verifying key: `0x000797f05ed82e4e0b7069da4821224cd4f9e1bc068de72489fa5635bf3b83c3`

`releases.json` records how they were produced, the latest release last:

- **Refresh after #682 (`247b96904`):** `pft-lane-export-identity` runs [48664223679](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48664223679) (`push`) and [48751172908](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48751172908) (`workflow_dispatch`) at `247b96904`, main after #683. The guest's own statement did not change. The identity moved because #682 (`797bd1040`) adds fields to `crates/types/src/core_chain.rs`, which the guest links; #683 changes no crate the guest links. Both hosted builds produced the same ELF and key.
- **Refresh after the 9 and 10 December merges (`a8eeccdcf`, #675):** `pft-lane-export-identity` runs [48533985105](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48533985105) and [48533999274](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48533999274) (both `workflow_dispatch`) at `a8eeccdcf`, the head of #675 on main 9e06a5f97. The guest's own statement did not change. The identity moved because the merges #651 to #672 change crates the guest links (`crates/types`, `crates/ordering_fast`, `crates/pfusdc_proofs`, `crates/consensus_cobalt`), and #675 adds one accepted governance kind to `crates/consensus_cobalt` and formats code in the others. Both hosted builds produced the same ELF and key.
- **FastPay vote order refresh (`739d8b859`, #601):** `pft-lane-export-identity` runs [48283991443](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48283991443) and [48284007564](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48284007564) (both `workflow_dispatch`) at `739d8b859`, main after #601. The guest's own statement did not change. The identity moved because #601 changes `crates/types/src/fastpay_recovery_types.rs`, which the guest links: a FastPay certificate is now accepted whatever the order of its votes. Both hosted builds produced the same ELF and key.
- **Bridge transition refresh (`64ac92884`, #608):** `pft-lane-export-identity` runs [48076934928](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48076934928) and [48076955620](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48076955620) (both `workflow_dispatch`) at `64ac92884`, the branch of #608 with main `4b82ac966` merged in. The guest's own statement did not change. The identity moved because #608 changes `crates/pfusdc_proofs`, which the guest links through `pft_lane_proofs`: a committee transition payload with any top-level key beyond the one registry update and the action lists is now refused. Both hosted builds produced the same ELF and key.
- **Bridge proof refresh (`737c9433b`, #586):** `pft-lane-export-identity` runs [48023164178](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48023164178) and [48023179906](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48023179906) (both `workflow_dispatch`) at `737c9433b`, the branch of #586 with main `81c0a4587` merged in. The guest's own statement did not change. The identity moved because #586 changes `crates/pfusdc_proofs`, which the guest links through `pft_lane_proofs`: the bridge proofs now take the compact vote activation height from the authenticated genesis, and `Genesis::validated_hash` is shared with the lane export pins. Both hosted builds produced the same ELF and key.
- **Main refresh (`999cfb821`):** `pft-lane-export-identity` runs [48012258410](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48012258410) and [48012312884](https://github.com/postfiatorg/postfiatl1v2/actions/runs/48012312884) (both `workflow_dispatch`) at `999cfb821`. The guest's own statement did not change. The identity moved because merges after the last record changed crates the guest links, first seen on the push run for `911b06d22` (#567, `crates/types`). Both hosted builds produced the same ELF and key.

- **Main refresh (`1d01597dc`):** `pft-lane-export-identity` runs [47800595647](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47800595647) (`push`) and [47803252821](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47803252821) (`workflow_dispatch`) at `1d01597dc`. The guest's statement changed: #547 passes the genesis `compact_vote_activation_height` to the finality check (`verify_pftl_finality_segment_at` in `crates/pft_lane_proofs`), so the guest accepts compact certificates from that height. Linked crate merges #556, #571, #565 and #568 moved the ELF again; #565 also patches `imbl-sized-chunks` to `third_party/imbl-sized-chunks` in the guest's `Cargo.toml`. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`6f5704560`):** `pft-lane-export-identity` runs [47498814629](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47498814629) (`push`) and [47500554550](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47500554550) (`workflow_dispatch`) at `6f5704560`. The guest source did not change; linked crate merge (#530) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`4f405fce3`):** `pft-lane-export-identity` runs [47476015626](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47476015626) (`push`) and [47481189593](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47481189593) (`workflow_dispatch`) at `4f405fce3`. The guest source did not change; linked crate merge (#528) moved the ELF while the verifying key stayed unchanged. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`45d575c75`):** `pft-lane-export-identity` runs [47428033949](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47428033949) (`push`) and [47431721946](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47431721946) (`workflow_dispatch`) at `45d575c75`. The guest source did not change; linked crate merges (#514, #512, #517, #515) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`4bcc2aa46`):** `pft-lane-export-identity` runs [47318669091](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47318669091) (`push`) and [47321915935](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47321915935) (`workflow_dispatch`) at `4bcc2aa46`. The guest source did not change; linked crate merge (#490) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`e1bdf889e`):** `pft-lane-export-identity` runs [47205737460](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47205737460) (`push`) and [47210077746](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47210077746) (`workflow_dispatch`) at `e1bdf889e`. The guest source did not change; linked crate merge (#497) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`3ce49ad0a`):** `pft-lane-export-identity` runs [47052837201](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47052837201) (`push`) and [47055203248](https://github.com/postfiatorg/postfiatl1v2/actions/runs/47055203248) (`workflow_dispatch`) at `3ce49ad0a`. The guest source did not change; linked crate merge (#482) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`5bcbf38ab`):** `pft-lane-export-identity` runs [46990551017](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46990551017) (`push`) and [46993505353](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46993505353) (`workflow_dispatch`) at `5bcbf38ab`. The guest source did not change; linked crate merge (#481) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`c3cf4670b`):** `pft-lane-export-identity` runs [46774983347](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46774983347) (`push`) and [46775504232](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46775504232) (`workflow_dispatch`) at `c3cf4670b`. The guest source did not change; linked crate merges (#367, #386, #365, #391, #366, #404, #374, #371) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **Main refresh (`9119f856e`):** `pft-lane-export-identity` runs [46518384852](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46518384852) (`push`) and [46532476471](https://github.com/postfiatorg/postfiatl1v2/actions/runs/46532476471) (`workflow_dispatch`) at `9119f856e`. The guest source did not change; linked crate merges (#280, #295, #368) moved the ELF and key. All four clean-tree builds agreed byte-for-byte. No proof has been generated and no verifier pins any lane export key.

- **25 November:** The synchronized dependency tree and refreshed guest/prover lockfiles produced this identity. Each hosted run built two byte-identical ELFs in clean source trees and derived the key from the ELF. All four builds agreed. The release record lists the exact checkout and authenticated artifact digest for each run. [Branch build](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45697413500) · [Pull request merge build](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45697995032)

- **Joined line, 19 November:** `pft-lane-export-identity` runs 44420993427 at `8016e9cdc` and 44427701299 at `489e11707`. The guest source did not change; the B24 merge changed crates it links, so the ELF and key moved. No proof has been generated and no verifier constructed with any of these keys.

- **Workflow:** `pft-lane-export-identity`, runs 43226356342, 43227408081 and 43227528337 at `c1a8a7f7a`, `32c7db71b` and `2181cc42c`. The guest source did not change; the fence status merge `c1a8a7f7a` grew `crates/types`, which the guest links, and moved the ELF and the key. The first release (`e92f2004…`, key `0x000cef5b…0a81414`, run 42818337185 at `439803aaa`) is pinned by no verifier on any network; only the local fork rehearsal of 2026-11-10 used it.
- **Builds:** each run built the guest twice from two clean trees in the pinned SP1 image `ghcr.io/succinctlabs/sp1@sha256:0942a27d…3400`, with `cargo prove build --docker --tag v6.3.1 --locked`. All six ELFs were byte-identical, and all three runs derived the same key.
- **Rebuild check:** the workflow rebuilds the guest twice on every push and pull request and fails when the two builds differ. What happens when the ELF or the key differs from `program-info.json` is the identity policy below.

### Identity policy

The guest links `crates/types`, `crates/pfusdc_proofs`, `crates/pft_lane_proofs`, `crates/ordering_fast`, `crates/consensus_cobalt`, `crates/mempool_dag`, `crates/crypto_provider` and `third_party/fips204`. Most changes to those crates move the ELF and the key, with no change to the guest. Many open pull requests change them at once.

**While `verifier_pins` in `releases.json` is empty** (today), the identity is recorded on `main` and enforced at release:

- **Pull request:** the check builds the guest twice and fails if the two ELFs differ. A moved identity is a warning in the run summary; the check passes. Nothing to record in the pull request.
- **Push to `main`:** a moved identity fails the check, and the run summary gives the commands. Record it in a pull request of its own: run `gh workflow run pft-lane-export-identity.yml --ref main` for a second run on the same commit, then `scripts/refresh-pft-lane-export-identity --run PUSH_RUN_ID --run SECOND_RUN_ID --reason "..."`. Run it from the commit both workflows built. It verifies each archive by its GitHub artifact ID and digest, checks the reported source against the hosted run and local HEAD, confirms that both runs built the same ELF and key and writes the ELF, `program-info.json`, a `releases.json` entry, the proof inventory entry and the identity lines above. Add a dated bullet to the list above, run `scripts/test-proof-public-input-inventory`, and merge.
- **Release:** `release-build` runs this check on the tagged commit and builds no release directory when it fails. Before tagging, record the identity of the commit to be tagged as above (`docs/release-process.md`).

**Once `verifier_pins` lists any entry**, every pull request that moves the identity fails, and the refresh script refuses. An entry is added when a verifier contract on any network other than a local fork or a local Anvil chain is constructed with a lane export key that this repository committed, in the same change that records its deployment. It is removed only when that verifier is retired on chain. From then on a moved ELF is a governed key rotation: the change merges only with the new identity recorded in it and a governed plan to move the pinned verifier to the new key (a new verifier or a governed key change, whichever the contract allows). The old key stays recorded in `releases.json` next to the new one.

**No proof has been generated with this key yet.**

Before any verifier is constructed with this key, all of these must hold:

1. This committed identity, unchanged.
2. The program's entry in the proof public-input inventory (`docs/status/OPEN-SOURCE-PROOF-PUBLIC-INPUT-INVENTORY-20260716.json`).
3. The identity check green on the commit being deployed.
4. The verifier's `programVKey` taken from `program-info.json`, cross-checked in the deployment record, and the verifier added to `verifier_pins` in `releases.json`.
5. Before production: at least one real SP1 proof generated with this program and verified against the versioned SP1 verifier. None exists yet.
6. Before any verifier meant to last (anything beyond a rehearsal pair) is constructed with Succinct's `V6_1_0_SP1_VERIFIER_GROTH16` (`0xb69f2584CBcFf99a58C4e7002E8b89Af54a6f4e2` on Base Sepolia): one real proof of this program verified against that pinned verifier. It is the acceptance gate of the Base Sepolia dry run's `prove-and-release` stage. The repository's evidence that an SP1 6.3.1 Groth16 proof verifies against the v6.1.0 verifier (`docs/evidence/arc-mvp-20260828/deployments.md:107` and `conformance-test.log`) is for the Arc egress program only.

## Execute locally

Build the input with `postfiat-node external-lane-export-proof-input`, then build the guest (`cargo prove build`) and run it in SP1's CPU executor. No proof is generated:

```sh
SP1_PROVER=cpu tools/pft-lane-export-prover/target/release/pft-lane-export-prover execute \
  --elf PATH/pft-lane-export-program --input OUT/input.cbor --output-dir OUT/exec
```
