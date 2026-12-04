# Component KPI reference

Use an operating measurement to answer two questions about a component: what value did the source report, and how recently did it know that value? Each metric follows the same path from a manifest declaration through a read-only adapter to a timestamped batch. A component box reads the batch and declaration together to show the current value, a short history and any failure.

## Declare and check a metric

The superstructure directory holds the component manifests. Add a TOML array of tables in `superstructure/<component>/component.toml`. The product ID for these manifests is `postfiatl1v2`. For a component of another public product, use `integrations/<product>/superstructure/<component>/component.toml`.

Product, component and KPI name identify a metric. NAVCoin readings add the asset ID as a series key.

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

All seven fields are required. `name`, `unit`, `measurement` and `source` must be nonempty strings. Names must be unique within a component. `source` must be one of the adapter IDs below or the literal `no source yet`. In a manifest source field, `no source yet` means the KPI is unmeasurable with the registered sources.

`good` and `bad` must be distinct finite numbers in the declared unit. `max_age_seconds` must be a positive integer. Unknown fields fail validation. Run this from the repository root:

```sh
scripts/check-superstructure
```

Malformed declarations fail the command even without `--strict`.

| Component | Exact KPI name | Measurement | Source | Good | Bad | Max age |
| --- | --- | --- | --- | ---: | ---: | ---: |
| FastSwap | FastSwap latency | Submission to terminal confirmation of the latest completed swap | `no source yet` | ≤1,000 ms | ≥5,000 ms | 1 h |
| Solana bridge | Deposit to credit | Finalized Solana deposit to matching spendable L1 credit | `no source yet` | ≤300 s | ≥1,800 s | 1 h |
| NAVCoin | NAV epoch freshness | Per-asset reserve-proof freshness and prover availability | `rpc:nav-proof` | 1 | 0 | 1 h |
| pfUSDC bridge | pfUSDC bridged | Gross finalized Ethereum, Arbitrum and Arc vault deposits; later redemptions do not subtract from the total | `rpc:vault-deposits` | ≥0.000001 pfUSDC | 0 | 1 h |
| Consensus | Validator votes | Accepting certificate votes over explorer-timed blocks in the trailing 24 hours | `rpc:explorer-votes` | ≥1 vote | 0 | 1 h |
| Wallet | Wallet installs | Cumulative Post Fiat wallet installations | `no source yet` | ≥1 install | 0 | 24 h |
| Task Node tasks | Active task users | Distinct covered accounts that created a task in the snapshot’s trailing 24 hours | `command:activity-count` | ≥1 account | 0 | 1 h |

Both thresholds are inclusive. Infer direction from their order. For **FastSwap latency**, 1,000 ms is good, 3,000 ms is intermediate and 5,000 ms is bad. For **Validator votes**, zero in a fully observed window is bad and one is good.

FastSwap latency and Deposit to credit lack paired public timestamps. The wallet has no public installation counter. Those three therefore declare `no source yet`.

## Collect on a schedule

Use Python 3.11+ on Linux (or Python 3.10 with `tomli`). This command can run every 30 minutes under a scheduler with a writable persistent directory:

```sh
scripts/collect-component-kpis --output ./kpi-history
```

Add `--activity-reading FILE` to supply the Active task users aggregate. The default wall-clock deadline is 25 seconds per adapter, including all pages or assets. Override it with `--timeout N`, where `N` is from 1 to 60. Each HTTP request also has a six-second socket timeout and an 8,000,000-byte response limit.

Source IDs select fixed readers. A manifest cannot choose a host or shell command.

The collector takes a nonblocking exclusive lock on `<output>/.lock`. An overlapping run exits 0 without writing. A completed run writes and syncs a temporary JSON array, then publishes it by rename as:

```text
<output>/YYYY-MM-DD/<UTC timestamp with colons replaced by hyphens>-<unique suffix>.json
```

An interruption before publication leaves earlier batches readable. Consumers must ignore hidden temporary files. Source failures are recorded in the batch and exit 0 if publication succeeds. Invalid arguments, unreadable manifests and storage errors exit nonzero.

The collector has **no retention policy**: it does not delete, rotate or compact published batches. Operators must provide any required storage retention separately. A 30-minute schedule does not guarantee freshness; missed runs or old source observations can exceed a one-hour maximum age.

## Interpret a reading

Every row contains product, component, name, source, collection `timestamp`, status and value. Timestamps are UTC. Numeric readers also return `observed_at`.

An illustrative activity snapshot saved five minutes after its observation would produce this row:

```json
{"product":"example-product","component":"example-component","name":"Active task users","source":"command:activity-count","timestamp":"2025-01-01T12:05:00.000Z","observed_at":"2025-01-01T12:00:00.000Z","status":"ok","value":3}
```

| Latest observation | Component-box behavior |
| --- | --- |
| A live reader has never produced a row | Red; show `no reading`. |
| `failed`, value `null` | Red; show `failed`. Keep a gap in numeric history. |
| `no source yet`, value `null`, with manifest source `no source yet` | Show the permanent coverage gap. There is no freshness clock. |
| `no source yet`, value `null`, from a real reader with `observed_at` | Show an incomplete per-series observation. It can become stale using its observation time. |
| Observation age exceeds `max_age_seconds` | Red; show `stale`, even if the last numeric value met the good threshold. |
| Fresh good numeric value | Keep the normal appearance and show the current value. |
| Fresh intermediate numeric value | Keep the normal appearance, show the current value and label it `watch`. |
| Fresh bad numeric value | Show the current value and turn the box red. |

A box plots up to twelve consecutive collection batches for a series. Failed or nonnumeric rows create gaps; they are not replaced with earlier values. A later failed row supersedes an earlier success as the current reading, although the earlier numeric sample may remain in history.

Use the current wall clock and `observed_at` for freshness. If a reading was observed at 12:00:00 UTC with a one-hour maximum age, it is fresh at 13:00:00 and stale one millisecond later. Rereading the same file does not refresh it.

Failure reasons are stable:

- A source deadline reports `source deadline exceeded`.
- Other source-level errors report `source read failed`.
- NAVCoin per-asset failures use the reason listed below.

To inspect the current batch, including failed and missing measurements, run the following from the collector's working directory.

```sh
python3 - <<'PYTHON'
import json
from pathlib import Path

latest = max(Path("kpi-history").glob("????-??-??/*.json"), default=None)
if latest is None:
    raise SystemExit("No completed collection yet")
print(json.dumps(json.loads(latest.read_text()), indent=2))
PYTHON
```

## Source contracts

Network adapters read `postfiat-wan-devnet-2`. The RPC accepts the `postfiat-local-rpc-v1` JSON POST envelope at `https://rpc.testnet.postfiat.org/l1v2/rpc`. The explorer accepts HTTPS GET at `https://postfiat-explorer-api.fly.dev/api/explorer/v1`. [RPC access and request format](../rpc/overview.md)

Explorer reads require equal index and chain heights. The **index height** is the highest block indexed for queries; the **chain height** is the node’s current block height. They also require:

```text
now - built_at + status_age <= 120 seconds
```

Here, `built_at` is when the status response was assembled, and `status_age` is the age already reported at that time. A lagging index or invalid response fails the read.

- **`rpc:vault-deposits`** reads `vault_bridge_status` for the pinned canonical pfUSDC asset. It verifies the asset, schema, deposit count and unique deposit IDs. It sums finalized deposit atoms and divides by 1,000,000. It reads the ready replica tip before and after and requires the same hash, then matches the explorer block to that tip hash. A ready replica serves a read-only copy of chain state and reports its latest block (the tip). If the explorer has advanced beyond that block, use the explorer’s observation time for the block as `observed_at`. At equal heights use the time of the read. Record the replica height.

- **`rpc:explorer-votes`** pins the explorer summary tip and pages backward over consecutive, undisputed blocks. For a window ending at T, it sums votes on blocks observed in `(T − 24 hours, T]`. It stops at the lower boundary or genesis. Missing timestamps, reversed time order or block gaps fail the read. The block times used inside the window come from explorer sightings or validator vote records. The aggregate’s `observed_at` is T, the time at which the collector evaluated that window. Votes outside block certificates are excluded.

- **`command:activity-count`** reads one aggregate JSON file of at most 1,024 bytes, for example `{"value":3,"as_of_unix":1735732800}`. It requires a nonnegative integer count and a finite positive UTC Unix time no later than the read. That time becomes `observed_at`. A missing or invalid file fails the source. The aggregate producer owns cohort coverage and deduplication.

- **`rpc:nav-proof`** enumerates active NAV profiles on the ready replica. For each 96-character asset ID, it matches the profile’s finalized epoch and hash to a finalized reserve packet in `nav_reserve_proof_status` at the same height. It computes `height - submitted_at_height`, a lower bound on proof age. Each series row records asset ID, height and replica observation time.

A stale reserve proof or unavailable prover GPU makes that NAVCoin unhealthy. If the GPU were known to be down, health would be `0`. GPU health is currently unobservable, so the adapter cannot establish a healthy value of `1`.

| Per-coin evidence | Status | Value | Reason |
| --- | --- | ---: | --- |
| Matched proof older than `max_snapshot_age_blocks` | `ok` | 0 | `stale reserve proof` |
| Matched proof at or within that limit | `no source yet` | null | `prover GPU availability unobserved` |
| Matching packet absent from bounded history | `no source yet` | null | `finalized proof missing from bounded history; prover GPU availability unobserved` |
| Malformed or failed per-coin response | `failed` | null | `reserve proof read failed` |

The `no source yet` status in this table does not mean the manifest lacks an adapter. It describes an incomplete, dated per-coin observation from the real `rpc:nav-proof` reader and therefore uses `observed_at` for freshness.

## Verify a change

Run:

```sh
python3 scripts/test-component-kpis.py -v
python3 scripts/test-check-superstructure.py -v
```

These tests cover sources, history, failure isolation and checker integration. Contributors do not need to call a production service to test timeout, missing-data or failure states; use the test fixtures and local activity files.

To add a source, register its ID in `scripts/component_kpis.py`, implement the read-only adapter in `scripts/collect-component-kpis`, and test its numeric, missing and failed outcomes before changing a declaration.