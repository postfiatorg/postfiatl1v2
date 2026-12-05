# Component KPI reference

Component KPIs answer two questions: what value did a source report, and when was that value observed? A **component box** is the display that combines a manifest declaration with the latest published batch to render the value, history, freshness and failures.

- **Run the collector** [Quick start](#quick-start) · [Collection and publication](#collection-and-publication) · [Troubleshooting and tests](#troubleshooting-and-tests)
- **Declare a measurement** [Metric declarations](#metric-declarations)
- **Render a component box** [Read a batch](#read-a-batch) · [Select the current rows](#select-the-current-rows) · [Select one line for the box](#select-one-line-for-the-box)
- **Implement an adapter** [Registration and return contract](#implement-an-adapter) · [Existing sources](#where-values-come-from) · [Troubleshooting and tests](#troubleshooting-and-tests)

## What a first run can measure

| Input available to the collector | Expected result |
| --- | --- |
| Devnet read replica and public explorer | **pfUSDC bridged** and **Validator votes** can return numbers. A successful number can still be bad or stale. |
| NAV reserve packets, without GPU telemetry | **NAV epoch freshness** can confirm a stale proof (0), return a partial observation or record a read failure. No permitted source can establish a healthy 1 today. |
| Optional activity aggregate | **Active task users** returns the producer’s cohort count. Without the aggregate this reader fails and the other KPIs still run. |
| No paired timestamps or install counter | **FastSwap latency**, **Deposit to credit** and **Wallet installs** record `no source yet` and a null value. |

## Quick start

Run these commands from the repository root on Linux with Python 3.11+ (or 3.10 with `tomli`). The checker validates declarations before collection and exits nonzero on a malformed KPI. Set `OUT` to a writable, persistent directory.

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

The last command prints the newest published batch, including failed and missing readings. It skips temporary files.

## Metric declarations

Identify a metric by **product, component and KPI name**. Identify its readings by those three fields **plus source**. Changing a declaration to a different adapter starts a new history for display. Until that adapter produces its first row, the live KPI shows “no reading”. Earlier rows remain on disk with their original source. A NAVCoin’s asset ID further identifies its series.

L1 manifests are at `superstructure/<component>/component.toml` and have product ID `postfiatl1v2`. External declarations are at `integrations/<product>/superstructure/<component>/component.toml`. The last row below has product ID `tasknode`.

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

A count threshold of one detects zero observed activity. It is a presence check. These thresholds do not establish uptake targets or service-level agreements.

## Collection and publication

| Collector option | Meaning |
| --- | --- |
| `--output DIR` | Required writable, persistent directory for history. Created on first use. |
| `--activity-reading FILE` | Optional existing aggregate from the activity producer. Omission fails only the activity reader. |
| `--timeout N` | Total wall-clock seconds per adapter, including all pages or assets. Integer from 1 to 60, default 25. |
| `--help` | Show the command’s usage and exit. |

To include the activity count, pass the **producer’s** file. Its JSON contract appears under [Other sources](#other-sources). The collector reads only its aggregate count and observation time.

```sh
ACTIVITY_FILE=/path/to/producer/activity-count.json
scripts/collect-component-kpis --output "$OUT" --activity-reading "$ACTIVITY_FILE"
```

For example, the following crontab entry samples at :00 and :30 each hour. Substitute the absolute paths to your checkout, writable history directory and preexisting aggregate. Omit the final option when the aggregate is unavailable.

```cron
*/30 * * * * /opt/postfiat/repo/scripts/collect-component-kpis --output /var/lib/postfiat/kpi-history --activity-reading /var/lib/postfiat/activity-count.json
```

Source IDs select fixed readers. The chain ID and network endpoints are pinned in the collector. Manifests cannot select another URL or execute shell commands. Each HTTP request has a six-second socket timeout and an 8,000,000-byte response limit.

The collector takes a nonblocking exclusive lock at `<output>/.lock`. An overlapping invocation exits 0 without writing. A completed invocation writes and syncs a temporary JSON array, then atomically renames it to:

```text
<output>/YYYY-MM-DD/<UTC timestamp with colons replaced by hyphens>-<unique suffix>.json
```

For example, a batch completed at 12:05:02.017 UTC could appear as `2025-01-01/2025-01-01T12-05-02.017Z-q9m2x3we.json`. Fixed-width UTC fields sort chronologically.

Successful publication exits 0 even if an adapter failed. Invalid arguments, unreadable manifests and storage errors exit nonzero. An interruption before rename leaves earlier batches readable.

Consumers must consider only completed, nonhidden JSON files. Order them by filename timestamp, with the full filename as tie-breaker. Published files are not automatically expired; operators must archive or delete them. A 30-minute schedule does not guarantee freshness because runs can be missed and sources can return old observations.

## Read a batch

Each batch is a JSON array. Every row requires string fields `product`, `component`, `name`, `source`, `timestamp`, and `status`, plus `value`. `timestamp` is UTC RFC 3339 with milliseconds and is recorded after that KPI’s collection attempt.

`status` is exactly `ok`, `failed`, `partial` or `no source yet`. `value` is a finite number for `ok` and `null` otherwise.

| Additional key | Type | Present on |
| --- | --- | --- |
| `observed_at` | UTC RFC 3339 string with milliseconds | Every numeric row and every per-asset NAV row, including `partial` and per-asset failures. An undated partial row is invalid. |
| `reason` | String | Every failure and partial row, plus a NAV health value of 0. |
| `series` | 96 lowercase hexadecimal characters | Every per-asset NAV row. A whole-source failure carries no asset ID. |
| `height` | Nonnegative integer | Successful vote and vault deposit reads and every per-asset NAV row. It identifies the chain height used for that observation. |

Optional keys are omitted when inapplicable. A coverage-gap row carries `source: "no source yet"`, `status: "no source yet"` and `value: null`. It has no freshness clock.

### Interpret status, age and thresholds

| Term | Rule |
| --- | --- |
| Live source | Any registered adapter in the declaration. The literal `no source yet` instead emits a null coverage-gap row with no freshness clock. |
| Fresh or stale | Evaluate `current UTC time − observed_at`. An age at or below `max_age_seconds` is fresh. A greater age is stale. |
| Higher is better (`good > bad`) | Value ≥ `good` is good. Value ≤ `bad` is bad. Values strictly between are watch. |
| Lower is better (`good < bad`) | Value ≤ `good` is good. Value ≥ `bad` is bad. Values strictly between are watch. |

The freshness clock is measured in seconds. A NAVCoin profile separately limits proof age in blocks. A fresh observation can therefore report a stale reserve proof.

### Select the current rows

These rules apply to consumers that render component boxes. The twelve-batch limit bounds the visible history. The manifest age limit judges source freshness. For example, after twelve intervening collections without a matching source, a 24-hour KPI has no visible reading even if an older batch still exists on disk.

1. Read at most twelve completed batches, newest first. For each declared metric, match product, component, name and source. The newest matching batch supplies its current rows. A later failed read supersedes an earlier success. A batch’s filename determines recency.
2. For NAVCoin, the eligible assets are the series IDs in that metric’s current rows. A source-wide failure produces one row without an asset ID and one failed line. On recovery, rebuild the asset set from that collection. An asset that disappears has no current row.

**If a history file is unreadable**, keep its place in the twelve-file window. Unreadable JSON, a non-array batch, a row with an invalid value or a partial row without observation time produces a display-only failure for each visible declared KPI. A broken latest batch makes those boxes red with `failed`. An older broken batch leaves a history gap. The display records no new measurement, assumes no observation time and does not search for a thirteenth file.

### Select one line for the box

Classify each current metric or asset with the table below. Display the candidate with the **lowest priority number**. Equal numbers intentionally tie. Break ties by declaration order and then current-batch row order. The tooltip lists all current candidates with their observation times. This display decision never changes the published status or value.

| Priority | State | Line displays | Box |
|---:|---|---|---|
| 1 | Live source with no matching row in the twelve newest completed batches | `no reading` | red |
| 1 | Failed, for a whole source or one series | `failed` | red |
| 2 | Stale bad | value plus `stale` | red |
| 2 | Fresh bad | value plus `bad` | red |
| 3 | Stale partial | `stale` without a number | red |
| 3 | Stale good or watch | value plus `stale` | red |
| 4 | Fresh watch | value plus `watch` | normal |
| 5 | Fresh partial | `partial` | normal |
| 5 | `no source yet`, or a no-source declaration with no matching row | `no source yet` | normal |
| 6 | Fresh good | value | normal |

Plot the selected metric and asset from oldest to newest within the same twelve-batch window. Numeric values produce points. A failed source-wide NAV read leaves a gap in each returning asset’s series, just as a failed or partial per-asset row does.

The following synthetic batch excerpt illustrates a healthy numeric read, an uninstrumented source and a failed read.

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

### Two NAVCoins on one component

These synthetic rows share a replica height and observation time. The first asset has a provably stale reserve proof. The second has incomplete GPU evidence.

```json
[
  {
    "product": "postfiatl1v2",
    "component": "navcoin",
    "name": "NAV epoch freshness",
    "source": "rpc:nav-proof",
    "timestamp": "2025-01-01T12:05:00.000Z",
    "observed_at": "2025-01-01T12:04:59.000Z",
    "status": "ok",
    "value": 0,
    "reason": "stale reserve proof",
    "series": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "height": 1200
  },
  {
    "product": "postfiatl1v2",
    "component": "navcoin",
    "name": "NAV epoch freshness",
    "source": "rpc:nav-proof",
    "timestamp": "2025-01-01T12:05:00.000Z",
    "observed_at": "2025-01-01T12:04:59.000Z",
    "status": "partial",
    "value": null,
    "reason": "no source yet for prover GPU availability",
    "series": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
    "height": 1200
  }
]
```

| Collection | Current line | History of the first asset |
| --- | --- | --- |
| Both rows above, observed moments ago | 0, bad (first asset, red). The second asset’s “partial” reading is visible on hover. | 0 |
| The entire RPC read fails | Failed. The source returned no asset list. | Gap |
| Only the first asset returns, again with an over-age proof | The first asset shows 0, bad. The earlier second asset is absent from the current population. | 0, gap, 0 |

### Worked source-to-box incident

For Validator votes with `max_age_seconds = 3600`:

1. At `2025-01-01T11:59:59.999Z`, no batch has ever supplied the KPI: red `no reading`.
2. A successful read observed at `12:00:00.000Z` reports value `42`: `status: "ok"`, normal box.
3. It remains fresh at exactly `13:00:00.000Z`. At `13:00:00.001Z`, age exceeds one hour: the same successful row is red `stale`.
4. A collection attempt at `13:05:00.000Z` fails and publishes `status: "failed", "value": null`. The box reads `failed` in red. The history shows a gap for that attempt.

Sampling an old aggregate again produces a new collection `timestamp` with its original `observed_at`. Only the latter starts the freshness clock.

## Where values come from

The `/l1v2/rpc` path on the testnet hostname serves the devnet-2 read replica. Network readers check the chain ID `postfiat-wan-devnet-2`. RPC uses the `postfiat-local-rpc-v1` JSON envelope with HTTPS `POST` to `https://rpc.testnet.postfiat.org/l1v2/rpc`; see [RPC access and request format](../rpc/overview.md). Explorer requests use HTTPS `GET` under `https://postfiat-explorer-api.fly.dev/api/explorer/v1`.

Explorer reads require equal index and chain heights and:

```text
now - built_at + status_age <= 120 seconds
```

Here `built_at` is the explorer response generation time and `status_age` is the age of its chain status at generation. A lagging index or invalid response fails the read.

### Gross pfUSDC deposits

The `rpc:vault-deposits` adapter calls `vault_bridge_status` for the canonical pfUSDC asset pinned in the collector. It validates the response schema, asset ID, deposit count and unique deposit IDs, then sums finalized `amount_atoms` and divides by 1,000,000. Deposits later redeemed remain in this cumulative total.

The adapter asks the replica for its latest block (its tip). It requires the expected chain and `replica_ready: true`. It compares the replica tip with the public explorer before using the vault result.

| Replica height relative to the explorer | Result |
| --- | --- |
| Behind, and the explorer has the same block hash at the replica height | Keep the numeric value and replica height. Use the explorer’s time for that block as `observed_at`. Polling a replica two days behind cannot refresh the age of its deposit total. |
| Equal, same block hash | Keep the value and height. Use the read time as `observed_at`. |
| Ahead, different hash at the same height, or missing explorer evidence | Fail the read and store null. |
| Replica tip changes between the initial status check and the end of the vault read | Fail the read and store null. |

### Other sources

- **`rpc:explorer-votes`** pins the explorer summary tip and pages backward through consecutive undisputed blocks. Set T to collector wall-clock time immediately after fetching the explorer summary. Count accepting certificate votes on blocks observed in `(T − 24 hours, T]`. Gaps, missing timestamps or reversed time fail the read. Votes outside block certificates are excluded; `observed_at` is T.
- **`command:activity-count`** reads one aggregate JSON file of at most 1,024 bytes, such as `{"value":3,"as_of_unix":1735732800}`. The count must be a nonnegative integer and the timestamp finite, positive and no later than the read. The producer deduplicates accounts with task creation activity in the snapshot’s 24-hour window. Accounts outside the snapshot are outside this count. The producer’s `as_of_unix`, UTC Unix seconds, becomes `observed_at`.

### NAV epoch freshness

The `rpc:nav-proof` adapter discovers assets from the replica’s `active_nav_profiles` list. It uses the same ready-replica, chain ID and explorer block-hash checks as gross pfUSDC deposits. At equal heights, every per-asset row gets the read time as `observed_at`. If the replica is behind, every row gets the explorer time for the replica-tip block. A replica ahead of the explorer fails the read.

For each asset, query `nav_reserve_proof_status` at the discovery height. Match a finalized packet to the profile by both epoch and reserve-packet hash. Compute `replica height − submitted_at_height`. This is a lower bound on the underlying proof age. Exceeding the profile’s `max_snapshot_age_blocks` proves staleness. Equality does not establish a breach.

**Health requires a fresh reserve proof and an available prover GPU. A stale proof or an unavailable GPU is bad.** No permitted source currently measures GPU availability. The adapter can report 0 from proof evidence but cannot report a healthy 1 today.

| Source observation | Status | Value | Exact reason |
| --- | --- | --- | --- |
| Matching proof exceeds its block-age limit | `ok` | 0 | `stale reserve proof` |
| Matching proof at or inside the limit, GPU unknown | `partial` | null | `no source yet for prover GPU availability` |
| Packet absent from bounded history, GPU unknown | `partial` | null | `finalized proof missing from bounded history; no source yet for prover GPU availability` |
| An asset’s proof read fails or reports the wrong height | `failed` | null | `reserve proof read failed` |
| Profile discovery fails, including an empty or invalid asset list | `failed` | null | `source read failed` |
| Entire adapter exceeds its deadline | `failed` | null | `source deadline exceeded` |

The final two outcomes replace the whole asset set with one failure. All others carry a series ID, height and observation time. A fresh wall-clock reading can truthfully report an old proof. The two age limits answer different questions.

## Implement an adapter

Use `command:activity-count` as the smallest example. Register an adapter in two places.

1. Add its fixed ID to `SOURCES` in the [manifest contract](../../scripts/component_kpis.py). The checker and collector share this allowlist.
2. In the [collector](../../scripts/collect-component-kpis), map the ID to a callable accepting no arguments. Capture any CLI input in the callable. For example, the existing entry is `"command:activity-count": lambda: activity(activity_file)`.

An adapter returns a list of sample dictionaries. The collector supplies the identity fields, collection timestamp and a default status of `ok`. The adapter validates inputs and supplies the observation time.

| Helper in the collector | Return contract |
| --- | --- |
| `sample(value, observed, **extra)` | Returns `{"value": value, "observed_at": stamp(observed), **extra}`. `observed` is UTC Unix seconds. The caller validates the number before asking the helper to format it. |
| `rpc(method, **params)` | Returns the decoded `result` from the pinned RPC after checking that the envelope succeeded and its ID matches the request. |
| `explorer(path)` | Returns `(data, index_height)` after the index, chain height and freshness checks above. |

For example, the activity adapter is a complete single-value implementation:

```python
def activity(path):
    if path is None:
        raise ValueError("activity aggregate missing")
    with path.open("rb") as f:
        raw = f.read(1025)
    check(len(raw) <= 1024)
    d = json.loads(raw)
    return [sample(integer(d["value"]), instant(d["as_of_unix"]))]
```

A measured zero passes `integer()` and remains zero. An asset with incomplete evidence can instead return `sample(None, observed, series=asset, height=height, status="partial", reason=reason)`. The status and reason describe the missing input.

Both network helpers call `fetch()`, which rejects redirects and enforces the six-second socket timeout and 8,000,000-byte cap. The outer `deadline(timeout)` covers the whole call. Let `Deadline` escape to produce a source-wide timeout. `READ_ERRORS` covers `ValueError`, `LookupError`, `TypeError`, `OSError`, `OverflowError` and `HTTPException`. In a multi-asset adapter, catch those errors inside the asset loop to emit a failed row for that asset. A discovery error escapes the loop and fails the whole source.

Test the callable directly with a fixture file or a patched read helper. Exercise a numeric value (including a real zero where valid), its observation time, missing and malformed data, the deadline and failure isolation. Use the [focused collector tests](../../scripts/test-component-kpis.py) for examples.

## Troubleshooting and tests

| Symptom | First check |
| --- | --- |
| No new batch | Inspect the scheduler’s last exit status and output. “Collection already in progress.” means the process skipped an overlap. The lock file itself can remain after a successful run. Check write permissions on the output directory after a nonzero exit. |
| All boxes with KPIs suddenly read `failed` | If the tooltip says `unreadable history batch`, inspect the selected files for a storage or decoding error. Archive the damaged original outside the history directory for investigation. Verify the next published batch and its box readings. |
| Red with a number | Compare its observation time with the maximum age first, then compare the value with the bad threshold. For pfUSDC, inspect the recorded replica height. |
| Red with `failed` | Read the current row’s `reason`. A deadline covers the entire adapter, including pagination. Check the aggregate input if only the activity reader failed. |

Run the narrow local tests:

```sh
python3 scripts/test-component-kpis.py -v
python3 scripts/test-check-superstructure.py -v
```

Both suites run locally with fixtures and exercise the checker and collector without production calls.