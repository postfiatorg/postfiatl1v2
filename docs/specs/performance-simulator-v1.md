# Performance Simulator v1

**Status:** Built and exercised end to end in `LOCAL` mode on one shared Linux host. Raising `local-6` to 60 observations per step cleared the 40-observation minimum on every timing metric. However, the regression gate has not yet passed on unchanged code: on this busy host (load 5.35 to 13.25), two of three unchanged permutations returned false `FAIL`s on a single short-step 95th-percentile row and the third returned `NOT DECIDED`. `MACHINES` mode is unit-tested against a local loopback `sshd` and has never run on separate hosts. **No number here is a 25-machine benchmark baseline**: every result is a `LOCAL` run with `"counted": false`.

**Scope and sources:** Repository `postfiatl1v2`, branch `perf-sim/performance-simulator-v1` (from `main` at `bdf79d75d`). The simulator measures networking, consensus, and validator-service without changing chain code. Run numbers in Section 8 come from committed JSON files under `benchmarks/performance-simulator/samples/`; limits, exit codes, and advisory budgets come from configuration; external figures (such as the 186-second Solana proof time) come from [Network Benchmark v1](network-benchmark-v1.md).

**What works today:**
- **Repeatable single-command runs:** Builds verified release binaries, launches a disposable chain on `redb` transactional storage, runs payments, order-book swaps, and NAV reserve submits (without proof checks), stops every process it started, and writes one self-consistent `result.json`.
- **Fail-closed comparison engine:** Verifies binary provenance, exact template step coverage, distinct references (never letting a run compare against itself), equal-vote-count block sizes, clock uncertainty bounds, and measured-spread timing thresholds, publishing the final verdict atomically in `result.json`.
- **Signal and crash safety:** `SIGINT`, `SIGTERM`, `SIGHUP`, and post-crash `stop` verify process identity (PID, start time, session, and run-owner tag) immediately before every signal, preserving identity files and logs until cleanup succeeds.
- **Strong regression separation on medians and controls:** Across all three unchanged `local-6` permutations, zero regressions appeared across all 30 medians and rates or the 600-block long-run `p95` rows (false alarms occurred only on 1 short-step 60-observation `p95` row). Against the same references, an injected `+220 ms`/round slowdown triggered 40 deciding regressions (14 of 16 timing/rate rows in the calmer `nav-L0` and `long-run` steps), and a JSON-storage control tripped long-run check `C6` (+102% to +151%).

**What is not yet proven—and two chain findings already surfaced:**
- **No unchanged-code green KPI yet:** Neither the full comparison gate nor a clean quiet-host run has produced `PASS` (Section 8.2 tests candidate statistical fixes against the committed data and defines the quiet-host test).
- **`C6` errs in both directions on current limits:** On this busy host it failed 3 of 5 unchanged 600-block runs, yet passed two 1,800-block runs that measurably slowed (+10% to +16% per 1,000 blocks).
- **Two chain slowdowns surfaced for consensus engineering (Section 8.3):** Over 1,800 blocks, fresh-account apply time climbed `+10.18%` per 1,000 blocks (versus `+0.31%` for existing accounts), and proposer `outbox_resume` jumped from `51–63 ms` to `139–157 ms` near block 1,200 in both long runs.
- **Unexercised scope:** `MACHINES` mode has never run on rented hosts; four transaction types (fast payment, governance, Solana bridge in/out, private payment) remain stubbed pending block-loop support; NAV submits skip SP1 proof verification.

### Owner Decisions Waiting

Agents on this shared host have no cloud provisioning credentials, so hardware trials require owner authorization.

| Decision | Recommended option (default if deferred) | Consequence of deferring or rejecting |
| --- | --- | --- |
| **1. Long-run check `C6` limits** | Keep current limits (`20%` quarter step, `20%`/1,000-block trend) while trialing `20%` quarter / `5%`-per-1,000 trend over ≥1,500 blocks on a quiet host, keeping 600-block slopes visible as warnings. *(Default: current limits unchanged.)* | `C6` remains noisy on busy 600-block runs and blind to 10–16%/1,000-block slowdowns over longer runs. |
| **2. Quiet VM & first `MACHINES` hosts** | Provision one quiet 16-core Linux VM (~80 min, low single-digit USD hourly cost) for unchanged-code calibration, then six rented Linux hosts (~1 hr rehearsal) once consensus transport fix `#492` merges. *(Default: no new hardware.)* | Unchanged-code `PASS` stays unproven, and `MACHINES` mode stays unit-tested only. |
| **3. Command adoption & advisory budgets** | Accept `scripts/performance-simulation` as the benchmark command of Network Benchmark v1, and confirm or adjust the four advisory budgets in Section 6.3. *(Default: budgets stay non-gating.)* | No hard latency or block-size SLO gates; command name stays provisional. |
| **4. Stubbed senders & `default-25` NAV count** | Decide whether the block loop will propose governance and shielded batches (needed to unstub the four remaining types), and whether to raise `default-25`'s NAV step from 10 to 60 transactions. *(Default: four types stay stubbed; `default-25` keeps Network Benchmark v1's 10 NAV submits.)* | Four transaction types stay unmeasured; `default-25` comparisons remain `NOT DECIDED` on NAV timings. |

**Recommended order:** Run the quiet-host calibration first to settle unchanged-code `PASS` and `C6`, while handing the two 1,800-block chain slowdowns to consensus engineering. Next, confirm command adoption and budgets. Once transport fix `#492` merges, rehearse `MACHINES` mode at 6 validators before scaling to 25.

---

## Part I · Specification

### 1. Modes and Hard Limits

```bash
scripts/performance-simulation run --build
scripts/performance-simulation run --against runs/<ref-1> --against runs/<ref-2>
scripts/performance-simulation compare runs/<candidate> runs/<ref-1> --old-repeat runs/<ref-2>
```

| Mode | Execution | Default template | Status |
| --- | --- | --- | --- |
| `LOCAL` | *N* validator processes on the local host over loopback. | `local-6` (~20 min after build) | Exercised end to end on one shared host. |
| `MACHINES` | *N* validators on *N* inventory hosts over SSH, one per host. | `default-25` | Implemented and unit-tested against loopback `sshd`; never run on rented hosts. |

Hard limits every consumer must respect:

- **LOCAL is not a 25-machine baseline.** Validators share one machine's CPUs, RAM, and disk over loopback with zero network delay. Every `LOCAL` result says so in its label, sets `"counted": false`, and compares only against `LOCAL` runs of the same template and machine.
- **Strict binary provenance.** `--build` compiles `postfiat-node` and `postfiat-rpc-sdk` (`--release --locked`) and writes a build record with the checkout commit, clean-tree status, and both SHA-256 digests. Runs refuse dirty checkouts, revision mismatches, or missing build records. `--allow-mismatch` permits ad-hoc debugging runs, which `compare` refuses.
- **MACHINES starts as rehearsal.** Until run on separate hosts and all prerequisites merge (Section 6.3), `MACHINES` results set `"rehearsal": true`.
- **Three of eight transaction-type rows are measured.** Solana bridge in and out occupy separate rows. Every result, summary, and comparison prints `3 of 8 transaction types measured`.
- **NAV reserve submits skip SP1 proof checks.** The sender uses `ledger-transparent` and reports `measured_without_proof_check`, never `measured`.
- **Direct RPC and in-process signing.** Senders connect directly to validator RPCs (`sender i -> validator i mod N`), omitting wallet-proxy latency. Validators sign in-process with individual keys from a shared disposable chain key file rather than a separate signer service. Both deviations appear under `settings_changed_from_defaults`.

---

### 2. Measurements and Methodology

| Measurement | Benchmark v1 code | How the simulator reads it | Result field (per step) |
| --- | --- | --- | --- |
| Single-user confirmation time | M1 under L0 | One closed-loop sender; first try to confirmed final receipt. | `time_to_confirm_s` |
| Multi-user confirmation time | M1 under L1 | Concurrent closed-loop senders (20 transfers, 10 local swaps). | `time_to_confirm_s` |
| Time to finality | M2 | First try to proposer's `block` loop event for that block. | `time_until_final_s` |
| Block time and round phases | M3 | Inter-block gap under load, plus proposer `round_ms` and per-phase medians. | `blocks.gap_s`, `blocks.make_block_s`, `blocks.phase_median_ms` |
| Block size | M4 | Stored block bytes read over RPC, matching `scripts/block-byte-account` (all three vote sets). | `blocks.one_transaction_record_bytes_by_votes`, `blocks.record_bytes` |
| Throughput | M8 | Confirmed transactions divided by step wall duration (closed-loop). | `throughput_tps` |
| Unconfirmed transactions | M9 | Refused, abandoned, and unsent counts by error code. | `transactions.unconfirmed_by_code` |
| Memory per validator | M10 | Larger of kernel high-water mark and sampled RSS (with children) per service, summed across both services. | `validators[].memory_peak_kb`, `memory_per_validator_mb` |
| Long-run stability | W6 | Quarter-step and trend tests over the long-run step. | `long_run` |

Results also record CPU seconds per block, thread counts, open files, data-directory growth per block, failed proposals, and view changes.

**Measurement rules:**
- **Transaction outcomes:** `confirmed`, `refused` (finalized failure), `abandoned` (past step deadline, 180 s in `local-6`), or `not_sent` (signing failed). `time_to_confirm_s` includes all four states—unconfirmed sends enter at give-up time so heavy failure cannot look fast. Confirmed-only stats live in `time_to_confirm_confirmed_only_s`.
- **Percentiles:** Nearest-rank. `p95` requires ≥40 observations and `p99` requires ≥200; omitted values are `null` with `too_few_for` naming them.
- **Equal-vote-count block sizes:** Stored block size varies mainly by retained votes (+11.6 KB per extra prepare or precommit vote) and height digits (+27 B per digit at 6 validators), barely by payload (+99 B per extra transfer). One-transaction blocks are grouped by their `(certificate, prepare, precommit)` vote count tuple (e.g., `5/5/5`), and `compare` compares sizes strictly at a tuple present in every run.
- **Workload completeness:** Every claimed send must produce a record. Count targets require the exact count; block targets require reaching the requested height; time-only steps must run to their deadline. A sender exception records its claim, stops sibling senders, and fails the run.
- **Resource windows:** CPU seconds per block and data growth per block divide strictly by blocks produced between each validator's first and last sample (`cpu_window`, `data_dir_kb.window`). Memory reports both sum of service peaks (`both`) and largest simultaneous sum (`both_at_one_sample`).
- **Closed-loop throughput ≠ capacity:** Closed-loop senders wait for each confirmation, so `throughput_tps` tracks `senders / latency`, not open-loop capacity. Every summary states this explicitly.
- **Client overhead:** `client_before_submit_s` captures quote and signing time; `answer_return_s` captures proposer-finality to client-receipt delay. Durations use monotonic client clocks.
- **Not measured:** Bytes sent, vote spread, recovery time, wallet-proxy latency, open-loop capacity, non-long-run worst cases, and fast-payment state growth appear under `not_measured` with reasons. Missing or withheld numbers are always JSON `null`, never `0`.

**Differences from [Network Benchmark v1](network-benchmark-v1.md):**

| Area | Network Benchmark v1 | Performance Simulator v1 |
| --- | --- | --- |
| Command & files | `scripts/network-benchmark` (planned); folder with `manifest.json`, `tx.jsonl`, `validators/`, `blocks/`, `summary.md`. | `scripts/performance-simulation` (supports `--profile`, `--hosts`, `--size`, `--commit` aliases) plus `summary`, `compare`, `stop`, `plan`; adds `result.json` and `comparison.json`. |
| Modes & sizes | Rented machines only; sizes 6, 12, 16, 25, 35. | Adds `LOCAL` mode; templates for 4, 6, 20, 25, 30, plus `--validators N`. |
| Latency & percentiles | Confirmed-only confirmation time; p50/p95/p99 everywhere; proposal-to-certificate block time; cgroup CPU every 0.5 s. | Confirmation time includes unconfirmed at give-up; p95 ≥40 obs, p99 ≥200; block time uses `round_ms` with phase medians separated; `/proc` CPU at configured interval (2–5 s). |
| Long run & coverage | 60-min multi-user load with slopes; full load, worst-case, and transaction-type matrix; wallet proxy, separate signer, RTT matrix. | 60 min on machines, fixed block count in `LOCAL`, formal `C6` gate; single-user, multi-user, and long-run loads on transfers, swaps, and transparent NAV submits; direct RPC; in-process signing; SSH clock probes (no RTT matrix yet). |

---

### 3. Templates and Transaction Types

Templates live in `benchmarks/performance-simulator/templates/` and fix validator count, mode, storage, ordered steps, unconfirmed limits, and `C6` thresholds. Results embed the template and its SHA-256; `compare` refuses mismatched templates. Wrong-mode runs require `--force-template`.

| Template | Validators | Mode | Steps |
| --- | ---: | --- | --- |
| `local-6` | 6 | `LOCAL` (default) | `transfer-L0`: 60 tx (1 sender); `transfer-L1`: 60 blocks (20 senders, max 600 s); `swap-L0`: 60 tx (1 sender); `swap-L1`: 60 blocks (10 senders, max 600 s); `nav-L0`: 60 tx (1 sender); `long-run`: 600 blocks (4 senders, fresh accounts). |
| `local-4-smoke` | 4 | `LOCAL` | Small counts of each supported type (~1–2 min). Tool smoke check; no `C6` step. |
| `local-4-json-control` | 4 | `LOCAL` | JSON storage for 260 blocks (~10 min). Positive control expected to fail `C6`. |
| `default-25` | 25 | `MACHINES` (default) | `transfer-L0` 50 tx; `transfer-L1` 1,000 tx / 600 s (20 senders); `swap-L0` 50 tx; `swap-L1` 1,000 tx / 600 s (20 senders); `nav-L0` 10 tx; `long-run` 60 min (20 senders). |
| `validators-20`, `validators-30` | 20, 30 | `MACHINES` | Same steps as `default-25`. |

In `local-6`, 60 transactions on single-sender steps and 60 blocks on multi-sender steps ensure ≥60 transactions, ≥60 blocks, and ≥59 inter-block gaps per step, clearing the 40-observation floor on every timing metric. Its `long-run` step creates one account per transfer and does not build fast-payment state (the live slowdown cause analyzed in PR `#506`).

| Transaction type | Status | Implementation or blocker |
| --- | --- | --- |
| Normal payment | `measured` | `transfer_fee_quote` → `postfiat-node wallet-sign-transfer` → `mempool_submit_signed_transfer_finality`. |
| Order-book swap | `measured` | Creates two assets and one resting offer; taker submits `offer_create` via `offer_fee_quote` and `mempool_submit_signed_offer_transaction_finality`, passing `--quote-request` (compatible with both pre- and post-`#523` offer signers). Verifies exact fill (`C7`). |
| NAVCoin reserve proof | `measured_without_proof_check` | One NAV asset per sender on `ledger-transparent`; submits sequential epochs via `asset_fee_quote` and `mempool_submit_signed_asset_transaction_finality`. Checks reserve balance, not an SP1 proof. |
| Fast payment | `stubbed` | Needs a governance-created recovery committee; block loop proposes transparent batches only. |
| Governance | `stubbed` | No RPC submit path; manual certified rounds collide with the block loop. |
| Solana bridge in / out | `stubbed` (2 rows) | Needs a governance-activated route, real vault deposit, and GPU proof (~186 s each). |
| Private payment | `stubbed` | RPC rejects `private_action_submit` and `shield_batch_finality` while the block loop runs. |

Templates naming any stubbed type are refused before start. On chain refusals (e.g., stale fee quote), senders re-quote and re-sign; on connection failures, they resend identical signed bytes. Retries remain inside `time_to_confirm_s`.

---

### 4. Execution Lifecycle, `MACHINES` Safety, and Recovery

**Execution flow:**
1. Verify binary identity (node revision, clean checkout, `--build` record SHA-256 for both node and SDK).
2. Create a unique timestamped run folder under `--out` (concurrent runs launched together receive distinct folder names) and reserve a locked local port range below 32768. Persist `run-state.json` atomically at each state transition.
3. Run read-only `MACHINES` preflight; any failure aborts before modifying any remote host.
4. Generate a disposable consensus-v2 genesis keeping the faucet key on the client. Deploy snapshot, topology, and validator key file into user-only directories, verify remote binary SHA-256, and import the snapshot.
5. Start validator and RPC services in isolated sessions under template-bounded timeouts (2 h 35 m for `default-25`). Unless `"storage": "json"`, advance block 1 on JSON files, rebuild and activate `redb` transactional storage at block 2, verify `transactional_active` on every validator, and advance 5 warm-up blocks.
6. Run each template step (setup outside step bounds; block ranges bound from first to last confirmed transaction height, falling back to timestamps if none confirmed).
7. Wait for shared tip and state-root agreement, stop samplers, fetch logs and RPC blocks, run cleanup, evaluate checks and optional `--against` comparison, and write `result.json` atomically.

**`MACHINES` preflight, host pins, and clocks:**
- **Strict SSH host-key pinning:** Every host requires an explicit `host_key`. All SSH, SCP, and tunnel clients ignore user/system SSH configs and global known-hosts files, enforce strict host-key verification against a per-run pin file, forbid connection multiplexing overrides, and validate `p2p_address` as a hostname or IP.
- **Read-only fail-closed preflight:** Verifies reachability, distinct machine IDs (matching inventory `machine_id_sha256` if set), zero running `postfiat-node` processes, required tools, ≥2,000,000 KB free disk on the nearest existing ancestor directory, free TCP ports, and no existing `work_dir` (even an empty pre-existing folder is refused). Every remote probe checks its own exit status and emits `unknown` on failure—never turning a failed command into `0`. Verified preflight machine IDs are preserved for comparison.
- **Peer reachability:** After start, every validator probes every peer's P2P port; every directed pair (600 pairs at 25 nodes) must answer and succeed.
- **Clocks and strict JSON:** Start/end SSH probes bracket each host's wall time (uncertainty = half RTT, `clocks.error_ms_at_most`). If any host's `|offset| + uncertainty > 50 ms` or any clock is unreadable, finality time and `answer_return_s` are withheld (`null` with reason). Unreadable clocks emit strict JSON `null`, never `Infinity` or `NaN`.
- **Clock accuracy gates:** `C1` requires `< 1 s` clock error; `C6` gap requires single-bound clock error `≤ 10%` of first-quarter median gap (`make_block` and `apply` remain judgeable on single hosts); data growth requires `< 0.5 s`; `compare` propagates `clock_error_ms_at_most` via interval bounds.

**Process identity, cleanup, and crash recovery:**
- **Verified identity before every signal:** Each service runs in its own session tagged with a run-specific owner marker and records its PID, process start time, and session ID. Immediately before every `SIGTERM` and `SIGKILL`, cleanup re-verifies start time, session membership, and the owner marker. If a PID has been reused by another process, cleanup exits cleanly without scanning or signalling that session.
- **SSH forward teardown:** Both normal cleanup and `stop` re-verify each tunnel's process identity before signalling, wait for exit, and verify that the local TCP port closes.
- **Folder ownership and preserved evidence:** Folder setup records run ownership inside `work_dir` and marks parent-directory creation only if this run created the parent. Removal verifies run ownership, never removes a pre-existing parent directory, and skips remote deletion whenever stop or fetch failed on that host—preserving PID files, logs, and ownership markers for retry.
- **Lost acknowledgements and `stop`:** Transport or timeout errors during remote folder creation or service launch record uncertain ownership in `run-state.json` so recovery still attempts verified cleanup. After `SIGKILL` or controller loss, `stop <run_folder> [--remove-remote]` stops verified services and forwards, removes verified folders only if all stops succeeded, and clears removed ownership flags in `run-state.json`.
- **Local hygiene:** Chain keys and wallet seeds are always deleted. Validator data folders are deleted after passing `LOCAL` runs and kept after failed runs (or `--keep-data`). Any cleanup failure fails `C10`.

---

### 5. Result Schema and KPI Rules

Each run writes `result.json` (`schema: "postfiat-performance-simulator-result-v1"`) alongside `manifest.json`, `tx.jsonl`, `validators/`, `blocks/`, `run-state.json`, `summary.md` (rendered strictly from `result.json`), and `comparison.json` (with `--against`). With `--against`, the comparison runs first and attaches to `result.json` before a single atomic write, so no reader or crash observes an intermediate raw `PASS`.

Top-level sections: run identity (`label`, `types_headline`, `mode`, `counted`, `rehearsal`), gate fields (`outcome`, `undecidable`, `pass`, `error`, `interrupted`, `clean_up`, `comparison`), provenance (`build`, `template`, `chain`, `settings_changed_from_defaults`), host and clocks (`client`, `clocks`, `transaction_types`), measurements (`steps[]`, `validators[]`, `memory_per_validator_mb`, `long_run`, `chain_end`), and evaluations (`checks[]`, `budgets_proposed[]`, `not_measured[]`).

**KPI view mapping (treat JSON `null` as missing/withheld, never `0`):**

| KPI color | Required condition on `result.json` |
| --- | --- |
| **Green** | `outcome == "PASS"`, `pass == true`, `comparison.verdict == "PASS"`, `comparison.times_judged_against_a_measured_spread == true`, expected reference IDs match, and every `steps[].workload.complete == true`. Display `counted` separately so `LOCAL` runs never masquerade as 25-machine baselines. |
| **Red (regression)** | `comparison.verdict == "FAIL"` with `comparison.worse_that_decide > 0` (or missing/mismatched workload). |
| **Red (run / `C6` failure)** | `pass == false` on a completed run (`interrupted == null`, i.e., finished without a signal interrupt); display failing check IDs (e.g., `C5`, `C6`, `C8`). |
| **Amber / Unavailable** | `outcome` is `NOT DECIDED`, `NOT COMPARABLE`, or `INTERRUPTED`; or `comparison` is absent (bare run without `--against`); or `result_problems()` rejects the file. |

---

### 6. Checks, Long-Run Gate, and Comparison

A bare run exits `0` (`PASS`) only when uninterrupted, error-free, all applicable checks pass, and zero checks are undecidable; otherwise `1` (`FAIL`), `3` (`NOT DECIDED`), or `130` (`INTERRUPTED`). All checks recompute from raw logs and blocks.

#### 6.1 Correctness Checks (`C1`–`C10`)

| Check | Rule |
| --- | --- |
| `C1` | Inter-block gaps, start-to-first-block, and last-block-to-end waits stay below view timeouts (30 s view 0, doubling per view) + 15 s round timeout. Undecidable if clock error ≥ 1 s. |
| `C2` | Every confirmed tx has an ID, appears once in its reported block, and each sender's readable chain sequence advances by exactly its confirmed count. |
| `C3` | All validators report identical final height and identical non-empty state root. |
| `C4` | No service stopped at run end, expected loop-start count, and every sample reports both services `up` (absent or non-boolean status is `unknown` and fails `C4`). |
| `C5` | Every template step completes its requested workload and confirms at least one transaction. |
| `C6` | Long-run stability (Section 6.2). |
| `C7` | Swap resting offer filled by exactly the confirmed swap amount. |
| `C8` | Unconfirmed share within `max_unconfirmed_pct` (`0%` single-sender, `1%` multi-sender). |
| `C9` | Logs and samples present, non-empty, and complete; every loop log has a start event; every block has an event; end state and all blocks read; samples cover all steps against configured `sample_interval_s` (edge tolerance `max(2*interval+2s, 4s)`, max gap `max(5*interval+2s, 7s)`) with usable memory, CPU, data-size, and status fields per validator. |
| `C10` | Cleanup succeeded (emitted only on cleanup failure). |

#### 6.2 Long-Run Check (`C6`)

`C6` evaluates three per-block series over `long-run` (`make_block` from `round_ms`, `apply`, and inter-block `gap`) using two tests:
1. **Quarter step:** last-quarter median exceeds first-quarter median by `> 20%`.
2. **Trend:** up to 60 block windows; Mann-Kendall rising trend (`p < 0.01`) AND Theil-Sen slope `> 20%` of first-quarter median per 1,000 blocks.

`C6` fails (`rises`) if any series trips either test or second-half failed proposals exceed first-half by `> 2`; returns `too_few_blocks` below 200 blocks; returns `undecidable` if no measured series rises but gap clock error exceeds `10%` of first-quarter median gap. Only `holds` passes. Data-directory growth per block is reported without gating `C6`. Every result notes in `long_run.scope_note` that `C6` covers only run-created state (not fast-payment state). Limits remain unchanged in v1 (see Owner Decision 1 and Section 8.3).

#### 6.3 Budgets and Comparison (`compare` and `run --against`)

**Proposed non-gating budgets** (`"gating": false`, inherited from Network Benchmark v1's 16-validator near-term target, while `default-25` tests the 25-validator template):
- Transfer confirmation `p95 ≤ 6 s`
- Block creation `p95 ≤ 1.5 s`
- One-transfer block `< 250 KB`
- Validator traffic `< 350 GB/month` *(unmeasured in v1 because bytes sent is not collected; reported as `not_measured`)*

**Comparison row categories:**

| Row verdict | Meaning |
| --- | --- |
| `same` | Judged against its limit (or exact count) and within tolerance; does not fail the comparison. |
| `worse` | Judged and exceeded its limit (or disappeared / changed workload); turns the comparison `FAIL`. |
| `not decided` | Required metric lacked enough evidence (too few observations, spread `> 50%`, or clock overlap); prevents `PASS` and yields `NOT DECIDED` if no row is `worse`. |
| `listed` (`info`) | Informational row only (e.g., non-gating summaries, stubbed types, or optional multi-sender one-tx block sizes); never blocks `PASS`. |

**Overall verdicts (identical from `compare` and `run --against`):** `PASS` (`0`, all required rows `same` with `times_judged_against_a_measured_spread == true`), `FAIL` (`1`, any deciding `worse` row or failed candidate check), `NOT DECIDED` (`3`, zero `worse` rows with ≥1 `not decided` row or only undecidable candidate own checks such as `C1`), `NOT COMPARABLE` (`4`, incompatible inputs), and exit `2` for invalid JSON (`result_problems()`).

**Integrity and comparability invariants:**
- `result_problems()` rejects missing, extra, or duplicate template steps, incomplete workloads, contradictory check flags, or `comparison.verdict == "PASS"` without `times_judged_against_a_measured_spread == true`.
- Runs must match on mode, template SHA-256, validator count, and machine identity (`machine_id_sha256` in `LOCAL`; identical ordered non-empty list in `MACHINES`).
- Both binaries must be proven (`identity_ok == true`) and identical across repeats on each side; every reference must pass; and every run must be distinct (**a candidate cannot serve as its own reference**).
- `compare` takes its step list from the embedded template (never from the first reference's `steps`), never returns `PASS` unless times were judged against a measured spread, and handles partial candidate repeats cleanly (`not decided`, no `TypeError`).

**Decision rules:**

| Metric class | When it decides | Limit | Details |
| --- | --- | --- | --- |
| One-tx block size (common vote tuple) | Whenever a vote tuple exists in every run. | `1%` | Multi-sender steps without a common one-tx block are `listed` (`info`). Single-sender absence is `not decided`. |
| Median memory / validator | Always. | `5%` | |
| Fixed-count workload | Always. | Exact count | Mismatched sent count fails. |
| Failed proposals, view changes, unconfirmed tx | Always. | `0 → >0` | Any increase from zero fails. |
| Time / rate (measured spread) | ≥2 distinct passing references, ≥40 observations per run, operative limit `≤ 50%`. | `max(10%, 4 × max(row_noise, global_noise))` | `row_noise` = ref % range / *d₂* (`1.128` for 2 refs, `1.693` for 3). `global_noise` = median `row_noise` across eligible ref metrics. Baseline = nearest-rank `p50` of refs. **Two-ref asymmetry:** for `n=2`, nearest-rank `p50` is the lower value—stricter for latencies and laxer for throughput rates; passing 3+ references removes this asymmetry. |
| Time / rate (gross-change fallback) | ≥10 obs per run when measured spread cannot decide (1 ref, 10–39 obs, or limit `> 50%`). | `> 100%` (time) / `≤ 50%` (rate) | Median fails if candidate median `> 2×` worst ref median AND candidate lower quartile `>` worst ref median. `p95` fails if candidate `p95 > 2×` worst ref `p95` AND candidate median `>` worst ref `p95`. Rate fails if candidate `≤ 0.5×` **lowest** ref rate. |
| Time / rate (`< 10` obs) | Never. | — | Reported `not decided`. |
| Clock uncertainty | Whenever `clock_error_ms_at_most > 0`. | Interval check | Must exceed limit under worst-case clock shift; boundary overlap yields `not decided`. |

A metric present in references and absent in the candidate fails (`missing`), except legitimately omitted percentiles, explicitly withheld values (`not decided`), or optional multi-sender one-tx sizes (`listed`).

**Worked example (passing `local-6` references `ref-1` and `ref-2`, `e6f6b7d0`):**
Across 48 eligible timing/rate rows of `ref-1` and `ref-2` (`samples/local-6-e6f6b7d0/`), `global_noise = 2.21%`, *d₂* = `1.128`, and the 2-reference baseline is the lower value:

| Regime | Row | `ref-1` / `ref-2` | Range → `row_noise` | Operative limit | Candidate verdict |
| --- | --- | --- | --- | ---: | --- |
| **10% floor** | `transfer-L0` make-block median | `0.678` / `0.691 s` | `1.92%` → `1.70%` (`< 2.21%`) | `10.0%` (`4×2.21% = 8.84%`, floored) | `run-3`: `0.690 s` (`+1.77%`) → `same` |
| **Row spread** | `nav-L0` make-block `p95` | `0.857` / `0.815 s` | `5.15%` → `4.57%` (`> 2.21%`) | `18.26%` (`4×4.57%`) | `run-3`: `0.775 s` (`−4.91%`) → `same`; `slow20`: `1.166 s` (`+43.07%`) → **worse** |
| **>50% ceiling** | `transfer-L0` make-block `p95` | `0.931` / `0.798 s` | `16.67%` → `14.78%` | `59.11%` (`> 50%`) | `run-3`: `0.811 s` (`+1.63%`) → **not decided** |
| **Gross catch** | `transfer-L0` make-block `p95` | `0.931` / `0.798 s` | `16.67%` → `14.78%` | `> 100%` gross rule | `slow20`: `4.326 s` (`> 2×0.931`, median `3.478 > 0.931`) → **worse** |

**What counts:** `LOCAL` runs never count. A `MACHINES` run counts only after consensus transport fix `#492`, snapshot read summary `#491`, wallet-proxy queue `#505`, RPC submit limits, this command, and owner acceptance all land. Until `#492` merges, `default-25` in `MACHINES` mode is expected to fail `C1` on `main`.

---

### 7. CLI Reference

```bash
scripts/performance-simulation run [--template NAME] [--mode local|machines] [--validators N]
                                   [--inventory FILE] [--build | --bin PATH] [--out DIR]
                                   [--against RESULT]... [--label TEXT] [--commit HASH]
                                   [--allow-mismatch] [--force-template] [--keep-data] [--keep-remote]
scripts/performance-simulation summary RUN
scripts/performance-simulation compare NEW OLD [--old-repeat RUN]... [--new-repeat RUN]... [--json]
scripts/performance-simulation stop RUN_FOLDER [--remove-remote]
scripts/performance-simulation templates
scripts/performance-simulation plan --inventory FILE [--template NAME] [--validators N]
```

- `RUN`, `NEW`, and `OLD` accept a run folder or `result.json`. Aliases: `--profile` (`--template`), `--hosts` (`--inventory`), `--size` (`--validators`). `--commit` requires an exact checkout match.
- `plan` prints the ordered `MACHINES` command sequence without contacting hosts, showing `<free local port>` for SSH forwards.
- `inventory.json` lists ordered hosts (`name`, `address`, `host_key`, `provider`, `place`, `cpu_class`; see `benchmarks/performance-simulator/inventory.example.json`). SSH credentials come from the operator's agent or key path; hosting credentials are never read or logged.
- Implementation: `python/postfiat_perfsim/` (standard library + `python/postfiat_rpc` + release binaries).

---

## Part II · Local Evidence and Open Work

### 8. Verification and Empirical Evidence (`LOCAL` Only)

#### 8.1 Automated Tests, Signal Tests, and Controls

- **Test suite:** `python/tests/test_performance_simulator.py` runs **159 tests** (~70 s on this host), covering checks `C1`–`C10` from raw records, comparison integrity (missing/duplicate steps, candidate-as-reference, no `PASS` without judged times, mixed repeats, clock intervals, aligned `compare`/`run --against`, atomic `result.json` write), strict JSON, fail-closed preflight probes, verified process stop/KILL and reused-PID safety, SSH forward close checks, parent-dir ownership, lost-ack recovery, a loopback `sshd` wrong-host-key test, and `plan` order equality.
- **Signals & crash recovery (`local-4-smoke`):** Mid-step `SIGTERM`, `SIGINT`, and `SIGHUP` each stopped all 27–28 run processes (0 survivors, exit `130`, `INTERRUPTED`, zero cleanup issues). After `SIGKILL`, `stop <run_folder>` cleanly terminated all 28 remaining processes (exit `0`).
- **Smoke comparison & tampering (`samples/smoke/`):** Three `local-4-smoke` runs (`8ca52426c`) compare as `NOT DECIDED` (exit `3`, 68 rows = 17 `same` + 26 `listed` + 25 `not decided`, 0 `worse`; memory delta `0.17%`; `3/3/3` block sizes byte-identical in four steps and 19 B smaller below height 10 in one). Scaling times 3× fails (`FAIL`, exit `1`, 8 gross regressions). Dropping 15 of 16 raw records fails `C5` on replay (`FAIL`, exit `1`); hand-edited counts are rejected on load (exit `2`).
- **`C6` positive control (`samples/2026-12-05-local-4-json-control-42e73bcf.expected-fail.result.json`):** Four validators on JSON storage for 261 blocks (load 7.33→11.01) failed `C6` alone (`FAIL`, exit `1`) across all three series under both tests: make-block `770 → 1,568 ms` (`+103.64%`, trend `+496.56%/1,000`), apply `238.164 → 598.163 ms` (`+151.16%`, trend `+756.01%/1,000`), gap `1,149 → 2,321 ms` (`+102.0%`, trend `+499.73%/1,000`).

#### 8.2 Current `local-6` Runs, Slowdown Controls, and Counterfactual Analysis (`e6f6b7d0`)

Four consecutive `local-6` runs ran on 5 December 2026 on one shared AMD EPYC host (32 vCPUs, 123 GB RAM, Linux 6.8, Python 3.12, ML-DSA-65, `postfiat-consensus-vote-v2`, `redb` store from block 2; committed under `benchmarks/performance-simulator/samples/local-6-e6f6b7d0/`). Three used clean-checkout binaries (`e6f6b7d0`). The fourth (`54c49f52`) was built in a throwaway scratch worktree—deleted afterward to keep Rust code untouched—by inserting `std::thread::sleep(Duration::from_millis(220));` immediately after `let started = Instant::now();` in `crates/node/src/validator_loop.rs` (~20–30% on ~0.7–1.0 s blocks), reproducible with that one-line patch on `e6f6b7d0`.

| Run | Binary | Load (start → end) | Duration | Blocks | Own checks | `C6` (`make` / `apply` / `gap` step %) | Median RAM |
| --- | --- | --- | ---: | ---: | --- | --- | ---: |
| `ref-1` | `e6f6b7d0` (clean) | 5.35 → 13.25 | 19.8 m | 992 | PASS | `holds` (−3.33 / −2.48 / −1.04) | 340.4 MB |
| `ref-2` | `e6f6b7d0` (clean) | 9.00 → 12.21 | 19.6 m | 989 | PASS | `holds` (−2.57 / −0.01 / +0.97) | 337.3 MB |
| `run-3` | `e6f6b7d0` (clean) | 10.73 → 7.92 | 19.5 m | 991 | PASS | `holds` (+4.26 / +7.02 / +4.17) | 342.2 MB |
| `slow20` | `54c49f52` (+220 ms/round) | 14.40 → 15.29 | 29.6 m | 988 | PASS | `holds` (+3.59 / +9.41 / +2.73) | 356.5 MB |

All four runs cleared the 40-observation floor on every metric: 60 tx / 60 blocks / 59 gaps on single-sender steps, 61–64 blocks / 60–63 gaps (256–574 tx) on multi-sender steps, and 602–603 blocks / 601–602 gaps (1,130–1,172 tx) on `long-run`.

**All comparisons on committed data (81 total rows per comparison):**

| Comparison | `global_noise` | Verdict (exit) | `same` | `listed` | `not decided` | `worse` | Key detail |
| --- | ---: | --- | ---: | ---: | ---: | ---: | --- |
| `run-3` vs `[ref-1, ref-2]` | 2.21% | **FAIL** (1) | 60 | 17 | 3 | 1 | False alarm on `swap-L0` finality `p95` (`+11.29%` vs `10.0%` floor; refs agreed to `0.22%`). |
| `ref-2` vs `[ref-1, run-3]` | 4.90% | **NOT DECIDED** (3) | 61 | 17 | 3 | 0 | Zero regressions; 3 short-step `p95` rows exceeded `50%` limit. |
| `ref-1` vs `[ref-2, run-3]` | 2.24% | **FAIL** (1) | 62 | 17 | 1 | 1 | False alarm on `transfer-L0` make-block `p95` (`+16.67%` vs `10.0%` floor; refs agreed to `1.63%`). |
| `slow20` vs `[ref-1, ref-2]` | 2.21% | **FAIL** (1) | 23 | 17 | 1 | **40** | 38 measured-spread + 2 gross-change regressions (`times_judged_against_a_measured_spread = true`). |
| `slow20` vs `[ref-1, ref-2, run-3]` *(3 refs)* | 3.48% | **FAIL** (1) | 29 | 17 | 1 | **34** | Removes 2-ref baseline asymmetry (floor `13.92%`); still flags 8/8 `nav-L0` rows and `long-run` medians. |

- **Where unchanged code passed vs. tripped:** Across all three unchanged permutations, **all 30 medians and rates (4 latency medians + 1 throughput rate across 6 steps) and all 3 `long-run` `p95` rows** judged `same`. Every undecided row and false alarm came from short-step `p95` rows (60–64 observations, where nearest-rank `p95` of 60 is rank 57—the 4th from maximum).
- **Confound and clean steps in `slow20`:** Competing host jobs drove load to `14.40–17.56` during `slow20`'s opening steps (`transfer-L0`, `transfer-L1`, `swap-L0`), inflating `transfer-L0` make-block median to `3.478 s` (~5× baseline) and stretching wall time from `19.6 m` to `29.6 m`. The calmer later steps isolate the `+220 ms`/round injection cleanly: `nav-L0` failed **8 of 8** timing/rate rows (`+19.76%` to `+43.07%`, TPS `−17.67%`), and `long-run` failed **6 of 8** (`+10.11%` to `+18.85%`).
- **Offline `1.20×` sensitivity envelope:** Scaling `run-3` latencies by `1.20` and dividing rates by `1.20` against `[ref-1, ref-2]` returns **FAIL** (exit 1), flagging **34 of 48** timing/rate rows (all 8 `long-run` rows and all 6 `transfer-L0`/`transfer-L1` medians). The 14 non-failing rows comprise 3 `not decided` (`>50%` limit), 7 `same` where `run-3` ran faster than references under lower load (`+0.95%` to `+14.12%` after scaling), and 4 `same` where reference noise limits exceeded `20%` (`30.99%–42.62%`) or the `16.67%` rate drop (`swap-L0` TPS `−16.67%` vs `16.74%`).
- **Counterfactual on committed data (`p95` floor raised to ≥200 observations):** Keeping the 11 short-step `p95` rows (`<200` observations) advisory instead of gating immediately eliminates **both** unchanged-code false alarms (`0` false alarms in all 3 permutations; `ref-1 vs [ref-2, run-3]` becomes `PASS`, while `run-3` and `ref-2` each keep 1 undecided `p95` row on a 256–573 tx multi-sender step whose spread reached `14.5%–17.0%` under host load), while `slow20` still fails across **29 rows** and exact `1.20×` still fails across **28 rows**.
- **Resolution test on a quiet host:** Both shared-host load (moving even 500-tx multi-sender tails) and short-step 60-sample `p95` fragility contributed. Running three unchanged `local-6` runs + one control (~80 min) on a quiet dedicated Linux x86-64 host (≥16 physical cores, ≥16 GB RAM, ≥20 GB local NVMe/SSD, idle load `< 0.5`) will determine whether an idle host passes as-is or whether gating `p95` rows should require 3 references or ≥200 observations.

#### 8.3 Earlier Five-Run `C6` Study and 1,800-Block Diagnostics (`42e73bcf`, `b1fba588`)

Five earlier `local-6` runs (`42e73bcf`, prior 50/400/30/200/10 template, load 7.53→21.22) and four long-run diagnostics (`b1fba588`, identical node source, load 6.27→13.55) are committed under `samples/` and `samples/diagnostics/`:

- **600-block `C6` variability (`42e73bcf`):** Runs 2 and 4 passed (`holds`); runs 1, 3, and 5 failed `C6` solely on late apply-time trends (`+21.81%`, `+25.36%`, `+26.69%`/1,000 blocks, `p = 0.0024–0.0063`), with step rises (`7.69%–12.66%`) under `20%` and deciles jumping 8–10 ms in tenths 8–10. Comparing `run-4` vs `run-2` gives `NOT DECIDED` (exit 3, 81 rows = 19 `same` + 20 `listed` + 42 `not decided`: 32 single-ref, 9 `<40` obs, 1 `<10` obs; memory delta `1.01%`; `5/5/5` sizes byte-identical). Gap counts equal **blocks minus one** (not transactions minus one): `run-4`'s 20-sender transfer sent 400 tx in 47 blocks → 46 gaps.
- **Block sizes and resources (`run-4`):** Over `transfer-L0`'s 50 blocks (heights 9–58): `5/5/5` = `165,734 B` (height 9), `165,761 B` (38 blocks at 2-digit heights; `165,788 B` at 3-digit heights); `5/5/6` = `177,364 B` (7); `6/6/5` = `184,292 B` (3); `6/6/6` = `195,895 B` (1) — `+11,603 B` (2-digit) or `+11,605 B` (3-digit) per extra vote, matching Network Benchmark v1's 6-machine count (`165,424 B`) within `0.2%`. Validator CPU: `0.2605–0.2671 s/block` over an 864-block sample window (871 total blocks); data growth `724.13–727.94 KB/block`; median RAM `320.9 MB` (validator `267.9–277.0 MB`, RPC `40.9–61.6 MB`, simultaneous peak `302.9–316.0 MB`).

**Four long-run diagnostics (`b1fba588`, all returned `C6: holds`):**

| Diagnostic | Blocks | Apply (step / trend per 1,000, *p*) | Make-block (step / trend per 1,000, *p*) | Median RAM | Finding |
| --- | ---: | --- | --- | ---: | --- |
| Existing accounts (2 runs) | 600 | `+2.40%` / `+6.22%` (*p*=0.28); `+5.89%` / `+9.80%` (*p*=0.10) | `+2.85%` / `+3.47%`; `+2.20%` / `+0.84%` | 303.6 / 307.2 MB | Both flat within noise. |
| Fresh accounts | 1,800 | `75.642→84.315 ms` (`+11.47%` / `+10.18%`, *p*<1e-5) | `816→931 ms` (`+14.09%` / `+11.48%`, *p*<1e-5) | 474.1 MB | Real account-growth apply drift missed by 20% `C6` limit. |
| Existing accounts | 1,800 | `67.001→68.446 ms` (`+2.16%` / `+0.31%`, *p*=0.41) | `759→898 ms` (`+18.31%` / `+15.84%`, *p*<1e-5) | 451.0 MB | Apply stays flat; make-block still climbs. |

Phase breakdown (`benchmarks/performance-simulator/tools/round-phases`, `samples/diagnostics/2026-12-05-diag-round-phases.json`) isolates the make-block rise in both 1,800-block runs to one phase: proposer `outbox_resume` jumped from `51–63 ms` before block ~1,200 to `139–157 ms` afterward while all other phases stayed flat.

#### 8.4 Not Yet Exercised

- `MACHINES` mode on real separate hosts (image preflight, cross-host SSH clocks, 600-pair P2P reachability at 25 nodes, network recovery).
- `default-25`, `validators-20`, or `validators-30` in either mode.
- Quiet-host unchanged-code `local-6` `PASS` and `C6` stability.
- Alternate signature-scheme binaries on a live chain, duplicate signed-tx landing, and real-chain failure injections for `C1`, `C7`, `C8`, and `C10`.

---

### 9. Open Work

**Waiting on owner or hardware:**
1. Quiet-host calibration (unchanged `local-6` repeats + consecutive `--keep-data` runs to test post-run disk deletion effects, separate host noise from `p95` threshold calibration, and settle `C6` limits).
2. Consensus engineering investigation of the two 1,800-block chain slowdowns (new-account apply drift and block-1,200 `outbox_resume` jump).
3. First `MACHINES` rehearsal at 6 rented hosts (after `#492`), then 25.
4. Owner sign-off on command adoption, non-gating budgets, stubbed transaction types, and `default-25` NAV count.

**Engineering backlog:**
5. Separate signer service per validator.
6. Implement fast payment, governance, Solana bridge, and private payment senders (once block loop supports them) plus mixed load.
7. Add open-loop capacity load, remaining worst cases, bytes-sent measurement, and wallet-proxy path.
8. NAVCoin proofs on `sp1-groth16` with pre-generated proofs.
9. Central result storage for KPI ingestion.
10. Lower-uncertainty cross-host clock reading (SSH RTT can exceed the 50 ms finality gate across regions).
11. Pre-populate fast-payment state before `C6` long-run measurement (`#506`).
12. Test duplicate landing when a refused tx and its replacement both confirm.
13. Reopen dropped SSH forwards instead of failing the run.
14. Inter-host RTT matrix and cgroup CPU counters.
15. Automatic pruning of old run folders; UDP port, target ABI, and disk-scaling checks in `MACHINES` preflight.
16. Multi-validator height polling for block-target steps; repo-relative paths in `build.binaries`; per-phase `C6` trend detection (currently post-run via `benchmarks/performance-simulator/tools/round-phases`).

---

### 10. How to Verify This Document

Run from a clean checkout on Linux (Python 3.10+, Rust toolchain for `--build`):

```bash
# 1. List templates and stubbed transaction types
scripts/performance-simulation templates

# 2. Run the 159-test suite (~70 s; wrong-host-key test skipped if user cannot start sshd)
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=python python3 -m pytest -p no:cacheprovider python/tests/test_performance_simulator.py -q

# 3. Reproduce current local-6 unchanged-code comparison (FAIL, exit 1; 60 same, 3 undecided, 1 p95 false alarm)
scripts/performance-simulation compare \
  benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.run-3.result.json \
  benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.ref-1.result.json \
  --old-repeat benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.ref-2.result.json

# 4. Reproduce real injected-slowdown comparison (FAIL, exit 1; 40 deciding regressions)
scripts/performance-simulation compare \
  benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-54c49f52.injected-220ms-slowdown.result.json \
  benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.ref-1.result.json \
  --old-repeat benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.ref-2.result.json

# 5. Reproduce smoke comparison (NOT DECIDED, exit 3) and earlier single-ref local-6 comparison (NOT DECIDED, exit 3)
scripts/performance-simulation compare \
  benchmarks/performance-simulator/samples/smoke/2026-12-05-local-4-smoke-8ca52426c.run-3.result.json \
  benchmarks/performance-simulator/samples/smoke/2026-12-05-local-4-smoke-8ca52426c.run-1.result.json \
  --old-repeat benchmarks/performance-simulator/samples/smoke/2026-12-05-local-4-smoke-8ca52426c.run-2.result.json
scripts/performance-simulation compare \
  benchmarks/performance-simulator/samples/2026-12-05-local-6-42e73bcf.run-4.result.json \
  benchmarks/performance-simulator/samples/2026-12-05-local-6-42e73bcf.run-2.result.json

# 6. Inspect any committed sample or run a fresh LOCAL measurement (~20 min after build)
scripts/performance-simulation summary benchmarks/performance-simulator/samples/local-6-e6f6b7d0/2026-12-05-local-6-e6f6b7d0.ref-1.result.json
scripts/performance-simulation run --build
```
