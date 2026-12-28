# Post-Wave-C L1 local benchmark baseline

Measured on 14 December 2026 UTC from `06d7ee0fab31cfcd266ad10e34277943a849d2f1` with this branch's test instrumentation. All inputs were local fixtures. Only loopback connections, temporary stores and CPU computation were used.

## Measurements

Each row reports the median across five runs in fresh test processes. For batched work, each sample is the elapsed time divided by the operation count. The last column preserves the five timer readings in run order, before division. Round times are shown to the nearest nanosecond.

| Operation | Operations per sample | Median per operation | Recorded times |
| --- | ---: | ---: | --- |
| Consensus v2 certified round | 1 | 148.031871 ms | 167.309634, 126.629881, 145.422162, 192.698236, 148.031871 ms |
| Finality RPC client reply | 1 | 166.5 ms | 184.5, 138.7, 158.5, 209.7, 166.5 ms |
| Compact Prepare QC | 1,000 | 0.665728993 ms | 665728993, 655472881, 634247145, 703601688, 681199019 ns |
| FastPay v3 certification | 1 | 13.095625 ms | 16426580, 15909622, 12959630, 13095625, 7081832 ns |
| Permanent L1 redemption | 100 | 1.4062838 ms | 140628380, 145005645, 147780259, 125922944, 124270052 ns |
| DEX 64-fill match plan | 10,000 | 2.6679426 µs | 21417434, 30809144, 29034291, 21365135, 26679426 ns |
| Orchard block budget | 1,000,000 | 17.710583 ns | 18354673, 6915642, 17710583, 18054831, 6820288 ns |

The Asset Orchard swap benchmark verified two real Halo2 proofs in **75 ms** and **48 ms** in one process (K = 15, reported proof size 7,648 bytes). The first proving-key lookup took 328,868 ms. Proving took 7,892 and 7,324 ms. Both verifying-key lookups and the second proving-key lookup registered 0 ms at the harness's whole-millisecond resolution. These are two observations, with key lookup and proving outside the verification timers.

## What each timer covers

- **Consensus v2** uses the existing finality RPC test with six validators, one signed transfer at height 1, legacy JSON storage and early quorum. `certified_round_ms` includes local apply. `client_reply_ms` covers the request through the confirmed response. Certified sends are deferred, so these times overlap and exclude full peer convergence.
- **Compact verification** calls `verify_consensus_v2_qc` on one in-memory compact Prepare certificate with three ML-DSA-65 votes from a four-member committee. The fixture uses a nil block reference. Key creation, signing, assembly and wire decoding are outside the timer.
- **FastPay v3** starts with a signed order. Three sequential `owned_sign_v3` calls share one four-member fixture store. The timer includes vote parsing and ends after certificate JSON serialization, before apply and acknowledgement.
- **Permanent L1 redemption** runs a three-vote certificate through FastLane execution at height 1,000,000 with redemption active from 121 and the original recovery window closed at 120. Each iteration starts from a fresh in-memory ledger. Ledger cloning, block setup and checks for confirmation, recipient balance and the replay fence are outside the timer.
- **DEX matching** calls `plan_offer_matches` against 4,096 active 1:1 maker orders in reverse insertion order using the `imbl`-backed `OfferRows` index. Each plan fills 64 orders. Fill budgeting and price protection are enabled. Grid rules, eligibility gating, signing and settlement are excluded.
- **Orchard metering** calls `check_orchard_block_budget` on eight native bundles and four swaps (8 × 8 + 4 × 16 = 128 units). Empty payloads isolate the meter. The adjacent correctness test also rejects a thirteenth action. The separate proof benchmark generates and verifies real proofs.

## Reproduction

Ubuntu 24.04.3, Linux 6.8.0-55-generic, x86-64 KVM, AMD EPYC (16 reported cores, 32 logical CPUs), 122.8 GiB RAM, ext4 temporary storage. Rust and Cargo 1.95.0, locked release build, default features. The test processes used eight logical CPUs on distinct cores. The VM was shared. The proof run overlapped local crash tests. The table uses a separate run after those tests exited. Results describe this host, with no inference about WAN latency or sustained throughput.

Run in Bash at the repository root with a fresh target directory. The two node executables are the library and CLI test binaries. The batched tests discard one warm-up each. For a comparable run on another machine, adjust the CPU list to match its topology.

```bash
set -euo pipefail
export CARGO_TARGET_DIR=/tmp/cargo-onc3 CARGO_BUILD_JOBS=12
cargo test --locked --release -p postfiat-node -p postfiat-execution \
  -p postfiat-privacy-orchard -p postfiat-ordering-fast --lib --bin postfiat-node \
  --test wave_c_compact_prepare_qc --no-run
cd "$CARGO_TARGET_DIR/release/deps"
bins=(postfiat_{execution,node}-???????????????? wave_c_compact_prepare_qc-????????????????)
[[ ${#bins[@]} == 4 ]]
for run in {1..5}; do
  for bin in "${bins[@]}"; do
    taskset -c 0,2,4,6,8,10,12,14 "./$bin" --include-ignored --nocapture --test-threads=1 \
      wave_c_ finality_rpc_reports_each_step_around_the_certified_round \
      fastpay_v3_real_store_persists_certificate_effect_fence_before_signed_ack \
      orchard_new_chain_enforces_cutovers_and_mixed_block_budget_before_verification
  done
done
taskset -c 0,2,4,6,8,10,12,14 ./postfiat_privacy_orchard-???????????????? \
  --ignored --nocapture --test-threads=1 zk_prover_cached_key_benchmark
```
