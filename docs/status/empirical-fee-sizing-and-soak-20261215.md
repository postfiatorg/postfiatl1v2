# Empirical fee sizing and transaction soak

15 December 2026 · Local release build · Governance review

**Price reserve verification separately from minting.** The NAVCoin reserve submission took 325.36 ms at the median, 1,499× a transparent transfer, yet its floor was only 37 atoms versus 22. The FastPay certificate added the most serialized state at 49,436 bytes. Each measured Orchard path accepted zero fees.

For governance review, use the median ratios as starting work weights and p95 to check block budgets. Price payload bytes and positive retained state separately. Calibrate those rates against storage and retention costs before choosing atom amounts. Any future schedule should use deterministic transaction fields and an activation height. This benchmark changes no fee, consensus or replay rule.

| Transaction family | Payload (B) | State Δ (B) | p50 (ms) | p95 (ms) | Floor (atoms) | Relative cost | Proposed tier and rationale |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Transparent · ML-DSA-65 | 11,022 | -1 | 0.217 | 0.240 | 22 | 1.00× | Base · existing recipient, one signature |
| Transparent · everyday ML-DSA-87 | 14,986 | +48 | 0.294 | 0.324 | 30 | 1.35× | Base · weight the larger signature |
| Transparent · root payment | 69,684 | +17 | 1.734 | 1.771 | 266 | 7.99× | Dual signature · SLH-DSA root plus everyday approval |
| FastPay v3 · certificate | 48,577 | +49,436 | 1.486 | 1.578 | 35 | 6.85× | Quorum · meter owner and five votes plus fence |
| FastPay v3 · unwrap | 44,696 | +41,600 | 1.333 | 1.358 | 28 | 6.14× | Quorum · meter votes and account credit |
| FastSwap · certified settlement | 183,049 | +9,405 | 19.541 | 23.173 | 2 | 90.04× | Settlement · meter both quorums, object writes and bytes |
| NAVCoin · reserve submission | 14,801 | +4,965 | 325.363 | 328.150 | 37 | 1,499.19× | Reserve proof · charge Groth16 verification once per packet |
| NAVCoin · mint at NAV | 11,465 | +3,901 | 0.654 | 0.710 | 23 | 3.01× | Base plus state · finalized reserve and first key binding |
| Orchard · native action | 18,929 | +4,010 | 19.866 | 33.455 | 0 | 91.54× | Proof · meter Halo2 and two outputs even at zero balance |
| AssetOrchard · swap v5 | 20,999 | +4,063 | 77.690 | 95.089 | 0 | 357.97× | Proof · charge for swap circuit and two encrypted outputs |
| AssetOrchard · private egress v3 | 16,488 | +67 | 77.478 | 82.943 | 0 | 357.00× | Proof · meter exit circuit and nullifier |
| NFT · mint | 11,264 | +892 | 0.243 | 0.287 | 32 | 1.12× | Object · add keyed NFT storage to signature cost |
| NFT · atomic `nft_offer` acceptance | 11,205 | -207 | 0.264 | 0.421 | 22 | 1.22× | Base · meter payment and ownership change, retire ask |
| Governance · signed amendment batch | 22,538 | +23,160 | 1.478 | 3.118 | 0 | 6.81× | Governance budget · bound signer work and retained history |

## What the numbers cover

Each row times **verification and application together** on one machine. The multiplier divides each unrounded median by the ML-DSA-65 transfer median. It measures local elapsed work, including state checks, and cannot isolate cryptography or predict WAN finality, saturated throughput or tail latency on larger ledgers.

- **Payload** is compact JSON for the signed transaction, certificate, action or batch. FastSwap includes the signed intent and both certificates in a tuple. RPC framing, compression, and outer block envelopes are excluded. Consensus fee weights use their own preimages.
- **State Δ** is serialized post-state minus parent size in bytes, including changes in decimal widths. It covers the affected ledger, pool or governance state. FastSwap uses CBOR for structured map keys. All other rows use compact JSON. The baseline sender balance loses one decimal digit. The NFT purchase removes the outstanding ask. This omits history, receipts, indexes and disk write amplification.
- **Floor** is the minimum under the fixture's rules. Signed fees can exceed it. Transfers use existing recipients. FastPay uses the v1 signing-byte and object schedule with five of six votes. FastSwap requires a positive burn on each side. Its catch-up path verifies two five-vote certificates, persists them, settles and signs an effects vote. This row includes local storage and signing latency.
- **Proof paths** use the qualified AR-07 SP1 packet and a separate B23 mint against finalized NAV. Native Orchard uses a zero-balance bundle with two actions. Its zero floor does not extend to deposits or positive exits, which use the Orchard resource schedule. AssetOrchard verifies current circuits and applies pool changes without archive exceptions. The swap omits price lookup and governance policy checks. Governance verifies one signed amendment with three validators and no relay fee.

Fee rules are in `crates/execution/src/fees_offer_planning.rs`, `owned_transfer.rs`, `fastswap.rs` and `crates/node/src/orchard_state_application.rs`. The PQ quota in `pq_proof_quota.rs` applies to a separate payment mode. These measurements do not set its limits.

## Reproduce

From the repository root with the pinned Rust toolchain, run

```bash
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export TMPDIR="$CARGO_TARGET_DIR/track1b-tmp"
mkdir -p "$TMPDIR"
benchmarks/fee-sizing/run > fee-sizing.jsonl
```

The runner uses locked release builds, the execution crate's `new-devnet-accounts` feature and default node features. All measurement tests are ignored by default. The capture used Rust 1.95.0 (59807616e, LLVM 22.1.2), Linux 6.8.0-55-generic x86-64 under KVM, AMD EPYC family 25 model 1, one virtual socket, 16 cores and 32 logical CPUs. The shared host ran one benchmark test at a time with eight Rayon workers configured. Allow several minutes for cold proof setup.

Each of 14 cases resets to its own small parent for three warm-ups and 40 timed successes (560 observations). The nearest-rank p50 and p95 are samples 20 and 38. Fixture creation, input signing, proving, parent reset and size measurement are outside the timer. Root payments vary the amount to avoid cached verification. Fixture seeds and amounts are fixed in the tests. For example, the transfer keys derive from repeated bytes 1 and 2. Proof and signature randomness, generated governance keys and timings can vary. The payload sizes, state deltas and floors matched separate runs of all 14 cases. Raw sorted nanoseconds are in `benchmarks/fee-sizing/baseline-20261215.jsonl`.

## Processor time

In a separate Linux run with `RAYON_NUM_THREADS=8` (the default), both zero-fee AssetOrchard cases used more processor time than NAVCoin reserve submission. Private exit had the largest gap at 383 ms of processor time in 77 ms elapsed. The per-thread `schedstat` totals in `benchmarks/fee-sizing/processor-time-20261215.jsonl` include active waiting, can miss threads that start and finish between readings and do not measure throughput under load.

| Transaction family | Clock median (ms) | Processor median (ms) | Processor time vs plain payment | Minimum fee (atoms) |
| --- | ---: | ---: | ---: | ---: |
| Transparent · ML-DSA-65 | 0.219 | 0.223 | 1.00× | 22 |
| Transparent · everyday ML-DSA-87 | 0.315 | 0.319 | 1.43× | 30 |
| Transparent · root payment | 1.738 | 1.748 | 7.84× | 266 |
| FastPay v3 · certificate | 1.556 | 1.563 | 7.01× | 35 |
| FastPay v3 · unwrap | 1.427 | 1.432 | 6.42× | 28 |
| FastSwap · certified settlement | 15.062 | 5.806 | 26.03× | 2 |
| NAVCoin · reserve submission | 330.488 | 330.429 | 1,481.52× | 37 |
| NAVCoin · mint at NAV | 0.683 | 0.694 | 3.11× | 23 |
| Orchard · native action | 20.139 | 87.188 | 390.92× | 0 |
| AssetOrchard · swap v5 | 81.339 | 381.113 | 1,708.77× | 0 |
| AssetOrchard · private egress v3 | 77.281 | 382.565 | 1,715.28× | 0 |
| NFT · mint | 0.677 | 0.688 | 3.08× | 32 |
| NFT · atomic `nft_offer` acceptance | 0.238 | 0.242 | 1.09× | 22 |
| Governance · signed amendment batch | 1.517 | 1.521 | 6.82× | 0 |
