# Latency Evidence

!!! note "Recorded evidence"
    The `reports/` files named on this page are archived outside this repository
    (see `reports/README.md`); most are from May 2026, when the network had five
    validators. Paths under `benchmarks/` and `docs/` are in the repository.
    Checked on 25 November 2026.

Latency evidence is attached to a specific workload, validator count, and
controlled environment.

## Current Numbers

| Evidence | Result |
| --- | --- |
| Local 5-validator 20-round benchmark (14 May 2026) | submit-to-finality p50 1.563s, p95 1.709s, p99 1.753s |
| Remote 5-validator normal-run smoke (14 May 2026) | certified round p50 1.032s, p95 1.116s, p99 1.139s |

## Evidence Paths

- `reports/testnet-tx-finality-latency-benchmark/local-gate-20round-20260514T142731Z/testnet-tx-finality-latency-benchmark.json`
- `reports/testnet-remote-ssh-smoke/optimized-latency-20260514T143534Z/testnet-remote-ssh-smoke.json`

## Note

These are controlled finality numbers. Public TPS claims need separate benchmark
packets with workload, hardware, validator count, RPC posture, and measurement
conditions attached.

## Production soak

Run on Linux with a Rust release build. The wrapper prints one SOAK JSON object
to stdout, writes it atomically to the requested path, and sends per-height
apply measurements and Cargo output to stderr.

```bash
scripts/run-prod-soak --output reports/soak.json
scripts/run-prod-soak --full --output reports/soak-full.json
PF_SOAK_BLOCKS=60 scripts/run-prod-soak --output reports/soak-smoke.json
```

The fast and full defaults are 120 and 1,000 blocks. `PF_SOAK_BLOCKS` overrides
either. Four loopback validators use separate transactional stores and ML-DSA-65
keys. Each block must finalize one signed faucet transfer with an accepted
receipt. Halfway through, the harness kills one validator's RPC and transport
processes. Three validators must finalize two more blocks while its store stays
at the old height. Its restarted services must catch up from that store, agree
on height, block hash and state root, and successfully propose another block.

The p50 and p95 use nearest ranks of the certified proposers' `local_apply_ms`
over every height. The slope is the least-squares change in those milliseconds
per additional block of height. The early and late windows cover heights
10–30 and 150–200 on runs of at least 200 blocks. Shorter runs report their
actual window bounds, using up to the final 21 blocks for the late window.
The RSS fields sum Linux resident memory in MiB across the four RPC and four
transport processes after startup and after final convergence.

The command exits nonzero on incomplete finality, failed recovery, or a
measurement above `PF_SOAK_MAX_P95_MS` (default 500) or
`PF_SOAK_MAX_SLOPE_MS_PER_BLOCK` (default 1). The JSON records the thresholds
used. Supply the output file directly to the SOAK stage consumer.

Local reference runs on the same release build include the
[60-block smoke](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/prod-soak/smoke-60.json) and
[200-block height comparison](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/prod-soak/height-200.json).
