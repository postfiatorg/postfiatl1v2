# Component KPI reference

Component KPIs answer two questions: what value did a source report, and when was that value observed? A **component box** is the display that combines a manifest declaration with the latest published batch to render the value, history, freshness and failures.

## Quick start

Run these three commands from the repository root. Set `OUT` to any writable, persistent output directory.

```sh
scripts/check-superstructure
```

```sh
OUT=./kpi-history
scripts/collect-component-kpis --output "$OUT"
```

```sh
python3 - "$OUT" <<'PY'
import json, sys
from pathlib import Path

root = Path(sys.argv[1])
files = [
    p for p in root.glob("????-??-??/*.json")
    if p.is_file() and not p.name.startswith(".")
]
if not files:
    raise SystemExit("No completed collection yet")
latest = max(files, key=lambda p: (p.parent.name, p.name))
print(f"# {latest}")
print(json.dumps(json.loads(latest.read_text()), indent=2))
PY
```

The explicit `not p.name.startswith(".")` filter prevents inspection of hidden temporary files.

## Metric declarations

The repository stores its declarations in `superstructure/<component>/component.toml` and external product declarations in `integrations/<product>/superstructure/<component>/component.toml`. The canonical product IDs are `postfiatl1v2` and `tasknode`. The first six metrics below use `postfiatl1v2`; Task Node uses `tasknode`.

| Component ID | Exact metric and manifest | Unit | Good / bad, inclusive | Maximum age | Measurement meaning | Source |
| --- | --- | --- | --- | --- | --- | --- |
| `fastswap` | [FastSwap latency](../../superstructure/fastswap/component.toml) | ms | ≤1,000 / ≥5,000 | 1 h | Submission of the latest completed swap to terminal confirmation | `no source yet` |
| `solana-bridge` | [Deposit to credit](../../superstructure/solana-bridge/component.toml) | s | ≤300 / ≥1,800 | 1 h | Finalized Solana deposit to matching spendable L1 credit | `no source yet` |
| `navcoin` | [NAV epoch freshness](../../superstructure/navcoin/component.toml) | healthy (0/1) | 1 / 0 | 1 h | Per-asset reserve-proof freshness and prover availability | `rpc:nav-proof` |
| `pfusdc-bridge` | [pfUSDC bridged](../../superstructure/pfusdc-bridge/component.toml) | pfUSDC | ≥0.000001 / 0 | 1 h | Gross finalized Ethereum, Arbitrum and Arc vault deposits; redemptions are not subtracted | `rpc:vault-deposits` |
| `consensus` | [Validator votes](../../superstructure/consensus/component.toml) | votes/24h | ≥1 / 0 | 1 h | Accepting certificate votes over explorer-timed blocks in the trailing 24 hours | `rpc:explorer-votes` |
| `wallet` | [Wallet installs](../../superstructure/wallet/component.toml) | installs | ≥1 / 0 | 24 h | Cumulative Post Fiat wallet installations | `no source yet` |
| `tasks` | [Active task users](../../integrations/tasknode/superstructure/tasks/component.toml) | users/24h | ≥1 / 0 | 1 h | Distinct covered accounts that created a task in the snapshot’s trailing 24 hours | `command:activity-count` |

Higher is better when `good > bad`. Otherwise lower is better. These bounds are initial operating thresholds. Intermediate values are `watch`: for FastSwap, 1,000 ms is good, 3,000 ms is watch and 5,000 ms is bad.

A declaration is a `[[kpi]]` table with exactly seven required fields:

```toml
[[kpi]]
name = "FastSwap latency"
unit = "ms"
measurement = "Elapsed milliseconds from submission of the latest completed swap to its terminal confirmation."
source = "no source yet"
good = 1000
bad = 5000
max_age_seconds = 3600
```

Names must be unique within a component. String fields must be nonempty; `good` and `bad` must be distinct finite numbers; `max_age_seconds` must be a positive integer. Unknown fields fail validation. A source is a registered adapter ID or the literal `no source yet`.

FastSwap, Solana bridge and Wallet lack the necessary public paired timestamps or counter. Their maximum age remains required by the manifest schema, but their manifest-level coverage gaps have no freshness clock.

## Collection and publication

Use Python 3.11+ on Linux, or Python 3.10 with `tomli`. Schedule the collection command above every 30 minutes against persistent storage.

Sources select fixed read-only adapters. Manifests cannot execute shell commands or select URLs. Use `--activity-reading FILE` to provide the Task Node aggregate. Without a valid supplied file, that source fails. `--timeout N` sets each adapter’s total deadline from 1–60 seconds; the default is 25 seconds. Individual HTTP requests have a six-second socket timeout and an 8,000,000-byte response limit.

The collector takes a nonblocking exclusive lock at `<output>/.lock`. An overlapping invocation exits 0 without writing. A completed invocation writes and syncs a temporary JSON array, then atomically renames it to:

```text
<output>/YYYY-MM-DD/<UTC timestamp with colons replaced by hyphens>-<unique suffix>.json
```

Successful publication exits 0 even if readers failed. Invalid arguments, unreadable manifests and storage errors exit nonzero. An interruption before rename leaves earlier batches readable.

Consumers must consider only completed, nonhidden JSON files. Order them by filename timestamp, with the full filename as tie-breaker. Published files are not automatically expired; operators must archive or delete them. A 30-minute schedule does not guarantee freshness because runs can be missed and sources can return old observations.

## Read a batch

Each batch is a JSON array. Every row requires string fields `product`, `component`, `name`, `source`, `timestamp`, and `status`, plus `value`. `timestamp` is UTC RFC 3339 with milliseconds and is recorded after that KPI’s collection attempt.

`status` is exactly `ok`, `failed`, `partial` or `no source yet`. `value` is a finite number for `ok` and `null` otherwise.

Optional fields are:

- `observed_at`: UTC RFC 3339 with milliseconds; required for numeric reads and dated NAVCoin per-asset rows.
- `reason`: required for failures and dated NAVCoin partial observations; also present for NAVCoin value `0`.
- `series`: only for NAVCoin per-asset rows; a 96-character lowercase hexadecimal asset ID.
- `height`: a nonnegative integer on successful vault/vote rows and every NAVCoin per-asset row.

The following matrix is authoritative. **Red is a display state, not a wire status.** In particular, `status: "ok"` means the numeric read succeeded even when its value is bad or its observation is old.

| Latest row kind | Status and value | Optional fields | Age behavior | Box presentation |
| --- | --- | --- | --- | --- |
| No row for a live KPI or current series | No row | None | No observation | Red, `no reading` |
| Manifest literal coverage gap | `no source yet`, `null`; source is literal `no source yet` | No `observed_at`; no clock | Never becomes stale | Normal, `no source yet` |
| Fresh numeric good | `ok`, number | `observed_at`; source-specific `height` | Fresh through the exact cutoff | Normal, value |
| Fresh numeric intermediate | `ok`, number | As above | Fresh through cutoff | Normal, value plus `watch` |
| Fresh numeric bad | `ok`, number | As above; NAVCoin `0` has reason `stale reserve proof` | Fresh through cutoff | Red, value |
| Old numeric read | `ok`, number | `observed_at` | Stale only when age exceeds maximum | Red, `stale` |
| Source-wide read failure | `failed`, `null` | `reason`; omit `series`, `height`, `observed_at` | Failure overrides age | Red, `failed`; history gap |
| NAVCoin dated partial observation | `partial`, `null` | `series`, `height`, `observed_at`, `reason` | Normal while fresh; stale after cutoff | Normal `partial`, then red `stale` |
| NAVCoin per-series failure | `failed`, `null` | `series`, `height`, `observed_at`, `reason` | Failure overrides age | Red, `failed`; history gap |

A source-wide NAVCoin failure applies to every series. Select the latest observation for each (product, component, name). For a per-asset KPI use the series present in its latest observation. A failed observation supersedes the previous success. Earlier values may remain in history, but failures and nonnumeric rows create gaps. Plot at most twelve consecutive collection batches per series.

Three synthetic rows illustrate a successful read, an uninstrumented source and a failed read.

```json
[
  {
    "product":"postfiatl1v2","component":"consensus",
    "name":"Validator votes","source":"rpc:explorer-votes",
    "timestamp":"2025-01-01T12:05:00.000Z",
    "observed_at":"2025-01-01T12:04:59.000Z",
    "status":"ok","value":42,"height":900
  },
  {
    "product":"postfiatl1v2","component":"fastswap",
    "name":"FastSwap latency","source":"no source yet",
    "timestamp":"2025-01-01T12:05:01.000Z",
    "status":"no source yet","value":null
  },
  {
    "product":"tasknode","component":"tasks",
    "name":"Active task users","source":"command:activity-count",
    "timestamp":"2025-01-01T12:05:02.000Z",
    "status":"failed","value":null,"reason":"source read failed"
  }
]
```

### Worked source-to-box incident

For Validator votes with `max_age_seconds = 3600`:

1. At `2025-01-01T11:59:59.999Z`, no batch has ever supplied the KPI: red `no reading`.
2. A successful read observed at `12:00:00.000Z` reports value `42`: `status: "ok"`, normal box.
3. It remains fresh at exactly `13:00:00.000Z`. At `13:00:00.001Z`, age exceeds one hour: the same successful row is red `stale`.
4. A collection attempt at `13:05:00.000Z` fails and publishes `status: "failed", "value": null`. The box is red `failed`, not stale; the failed batch remains a history gap.

Rereading a file never refreshes its observation.

## Adapter contracts

Network adapters read `postfiat-wan-devnet-2`. RPC uses the `postfiat-local-rpc-v1` JSON envelope with HTTPS `POST` to `https://rpc.testnet.postfiat.org/l1v2/rpc`; see [RPC access and request format](../rpc/overview.md). Explorer requests use HTTPS `GET` under `https://postfiat-explorer-api.fly.dev/api/explorer/v1`.

Explorer reads require equal index and chain heights and:

```text
now - built_at + status_age <= 120 seconds
```

Here `built_at` is the explorer response generation time and `status_age` is the age of its chain status at generation. A lagging index or invalid response fails the read.

- **`rpc:vault-deposits`** calls `vault_bridge_status` for the pinned canonical pfUSDC asset. It validates schema, asset, deposit count and unique IDs, sums finalized deposit atoms, and divides by 1,000,000 atoms per pfUSDC. This is gross volume before redemption. It requires an unchanged ready-replica tip hash across the read and a matching explorer block. `observed_at` is the explorer observation time when the explorer is beyond the replica block; at equal heights it is read time. The row records replica height.
- **`rpc:explorer-votes`** pins the explorer summary tip and pages backward through consecutive undisputed blocks. For evaluation time T, it counts accepting certificate votes on blocks observed in `(T − 24 hours, T]`. Gaps, missing timestamps or reversed time fail the read. Votes outside block certificates are excluded; `observed_at` is T.
- **`command:activity-count`** reads one aggregate JSON file of at most 1,024 bytes, such as `{"value":3,"as_of_unix":1735732800}`. The count must be a nonnegative integer and the timestamp finite, positive and no later than the read. Coverage is only the producer’s covered account cohort; the producer owns deduplication and does not imply all accounts are covered.
- **`rpc:nav-proof`** covers active NAV profiles only. For each asset, it matches the finalized profile epoch and hash to a finalized packet in the bounded `nav_reserve_proof_status` response and compares `height - submitted_at_height` with that profile’s `max_snapshot_age_blocks`. A NAVCoin is bad if **the reserve proof is stale or the prover GPU is unavailable**. A matched proof older than the profile limit emits numeric `0`, even with no GPU observation. A malformed per-asset read fails. A matched proof at or inside the limit, or a missing packet in the bounded history, yields `partial` with a null value because prover GPU availability is unobservable. Missing GPU evidence never implies health, so the adapter cannot currently establish value `1`.

Deadline failures use `source deadline exceeded`; other source errors use `source read failed`. NAVCoin additionally uses `stale reserve proof`, `no source yet for prover GPU availability`, `finalized proof missing from bounded history; no source yet for prover GPU availability`, and `reserve proof read failed`.

## Troubleshooting and tests

Check, in order: collector exit status, overlap via `.lock`, output-directory permissions, newest nonhidden batch, row `reason`, `observed_at`, source freshness, and scheduler history. Do not diagnose an outage by substituting an older success.

Run the narrow local tests:

```sh
python3 scripts/test-component-kpis.py -v
python3 scripts/test-check-superstructure.py -v
```

They cover sources, history, failure isolation and checker integration without production calls. To add a source, register it in `scripts/component_kpis.py`, implement the read-only adapter in `scripts/collect-component-kpis`, and test numeric, missing and failed outcomes before changing a declaration.