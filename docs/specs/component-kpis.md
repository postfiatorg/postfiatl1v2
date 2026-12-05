# Component KPIs

On the component map, **Read replica delay · 805 s** turns the operations box red. A reader verified that the explorer saw a block over thirteen minutes ago and the replica still lacks it. On the same screen, **All-time gross deposits · 5,994 pfUSDC** is a neutral bridge statistic. The amount tells you how much came in over the life of the bridge. It cannot tell you whether the next deposit will clear.

Each component manifest names its measurements. A scheduled collector reads their sources and writes one JSON file per run. The map uses the newest evidence to choose one line for each box, with a short history and details on hover.

- **Operate:** [Quick start](#quick-start), [diagnose an incident](#diagnose-an-incident), [rollout and retention](#publication-rollout-and-retention)
- **Declare:** [Metric catalog](#metric-catalog), [manifest contract](#manifest-contract), [NAV evidence](#nav-eligibility-and-evidence)
- **Implement:** [Batch and row contract](#batch-and-row-contract), [renderer contract](#renderer-contract), [source and reader contracts](#source-and-reader-contracts)

## Quick start

From the repository root on Linux with Python 3.11 or later:

```sh
scripts/check-superstructure
scripts/collect-component-kpis --output ./kpi-history
```

The collector creates the output directory. The first command validates declarations; the second publishes one immutable batch. Omitting `--activity-reading` causes **Contributor task creators** to fail; the remaining rows are still collected and published.

For normal operation, run every 30 minutes from a scheduler using absolute command and persistent output paths. The collector never schedules itself.

| Collector option | Contract |
| --- | --- |
| `--output PATH` | Required append-only history directory. |
| `--activity-reading FILE` | Optional Tasks aggregate; omission fails only `command:activity-count`. |
| `--timeout 1..60` | Whole-reader deadline in seconds; default `25`. |

A completed run prints its UTC publication timestamp and row-status counts. An overlapping run prints `Collection already in progress.`, exits zero and publishes nothing.

### Inspect the latest batch

```sh
latest=$(
  find ./kpi-history -mindepth 2 -maxdepth 2 -type f \
    -name '????-??-??T*.json' -print |
  LC_ALL=C sort |
  tail -n 1
)
test -n "$latest" && python3 -m json.tool "$latest"
```

Files are under `kpi-history/YYYY-MM-DD/`. Inspect each row’s `status`, `reason`, `observed_at`, `height` and optional `series`.

To include Tasks:

```sh
scripts/collect-component-kpis \
  --output ./kpi-history \
  --activity-reading ./activity-reading.json \
  --timeout 25
```

The activity file is at most 1,024 bytes and contains only a nonnegative integer `value` and Unix-seconds `as_of_unix`. Its producer deduplicates repository-contributor accounts over `(snapshot time - 24 hours, snapshot time]`; up to 60 seconds of future source skew is accepted.

## Metric catalog

These are proposed operating settings; linked declarations are authoritative. Maximum age is one hour except **Wallet installs**, whose declaration uses one day. A `no source yet` row has no active freshness clock.

| Component ID · exact metric name | Source | Measurement and result |
| --- | --- | --- |
| [`consensus`](../../superstructure/consensus/component.toml) · **Latest block signers** | `rpc:tip-signers` | Distinct accepting signers divided by validators in the same latest indexed block header. The summary height is followed by that exact block. Informational at every percentage, including after a day without transactions; it describes only that certificate. |
| [`pfusdc-bridge`](../../superstructure/pfusdc-bridge/component.toml) · **All-time gross deposits** | `rpc:vault-deposits` | Sum of finalized canonical pfUSDC deposits on the replica, including subsequently redeemed deposits; 1,000,000 atoms per token. Informational at every value. The amount response has no height. |
| [`release-and-ops`](../../superstructure/release-and-ops/component.toml) · **Read replica delay** | `rpc:replica-delay` | Compare explorer tip with the subsequently sampled replica. If behind, verify the first missing block extends the replica tip and has an explorer observation time. Whole seconds since that time: `0` when caught up or ahead; good through `599 s`; red at `600 s` or more. |
| [`navcoin`](../../superstructure/navcoin/component.toml) · **NAV epoch freshness** | `rpc:live-nav-proof` | Per-asset finalized-proof freshness and prover availability. Good at `1`; red at `0`. A confirmed stale proof or unavailable prover gives `0`; `1` requires both a fresh proof and confirmed available prover. No permitted prover-availability feed exists, so the current adapter cannot produce `1`; fresh proof evidence is partial and neutral. |
| [`tasks`](../../integrations/tasknode/superstructure/tasks/component.toml) · **Contributor task creators** | `command:activity-count` | Distinct repository-contributor accounts creating a task during the snapshot’s trailing 24 hours. Informational, including zero. |
| [`fastswap`](../../superstructure/fastswap/component.toml) · **FastSwap latency** | `no source yet` | Latest completed swap from submission to terminal Confirm, milliseconds. Neutral until a source supplies both timestamps for one operation. Proposed good `≤1,000 ms`; bad `≥5,000 ms`; strictly intermediate measurements would be amber. |
| [`solana-bridge`](../../superstructure/solana-bridge/component.toml) · **Deposit to credit** | `no source yet` | Finalized Solana deposit to matching spendable L1 credit, seconds. Neutral until one source supplies both timestamps. Proposed good `≤300 s`; bad `≥1,800 s`; strictly intermediate measurements would be amber. |
| [`wallet`](../../superstructure/wallet/component.toml) · **Wallet installs** | `no source yet` | Cumulative installations. Informational; no installation counter exists. Maximum declared age is one day. |

## Network and asset identifiers

| Identity | Value |
| --- | --- |
| Root-superstructure product | `postfiatl1v2` |
| Chain ID | `postfiat-wan-devnet-2` |
| RPC destination | `https://rpc.testnet.postfiat.org/l1v2/rpc` |
| Explorer base | `https://postfiat-explorer-api.fly.dev/api/explorer/v1` |
| Canonical pfUSDC asset ID | `02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b` |

Redirects are not followed because they could expand the allowed destination set.

## Diagnose an incident

A replica-delay incident illustrates current-state supersession and history gaps:

| Batch | Evidence | Current display |
| --- | --- | --- |
| 12:00 | Delay `805`, observed 12:00:00.800, status `ok` | Fresh and red because `805 ≥ 600`. |
| 12:30 | `value: null`, status `failed`, reason `source read failed` | Neutral evidence gap immediately supersedes red; the plotted sample is a gap. |
| 13:00 | Delay `0`, status `ok` | Fresh and normal; collection recovered. |

If the 12:00 batch had been the last collection, it would remain red through 13:00:00.800. One millisecond later the same 805-second measurement would be stale and neutral.

For NAV, `ASSET_ID` below denotes the exact 96-character lowercase hexadecimal ID from `expected_assets`, not literal output:

```json
{
  "product": "postfiatl1v2", "component": "navcoin",
  "name": "NAV epoch freshness", "source": "rpc:live-nav-proof",
  "timestamp": "2026-12-04T12:00:00.900Z",
  "observed_at": "2026-12-04T12:00:00.800Z",
  "series": "ASSET_ID", "height": 2259,
  "value": 0, "status": "ok",
  "reason": "stale reserve proof"
}
```

A later partial row with reason `prover availability unknown` supersedes this red row and becomes neutral; it does not convert absent evidence into health.

| Stored status | Meaning and action |
| --- | --- |
| `ok` | Finite measurement; zero is valid. Check freshness and thresholds. |
| `partial` | Incomplete evidence or a profile outside live monitoring. Read `reason`; neutral. |
| `failed` | Read, validation or deadline failure. Inspect `source` and `reason`; neutral. |
| `no source yet` | Declared coverage without a reader or freshness clock; neutral. |

## Manifest contract

Declarations are in `superstructure/<component>/component.toml` or `integrations/<product>/superstructure/<component>/component.toml`. Integration product and component IDs come from folder names. The checker requires the manifest ID to match the component folder and the title to be nonblank. A component may declare several measurements.

```toml
[[kpi]]
name = "Read replica delay"
unit = "s"
measurement = "Age of the first block still missing at the public read replica."
source = "rpc:replica-delay"
good = 599
bad = 600
max_age_seconds = 3600
```

Each entry requires unique nonblank `name`; nonblank `unit`, `measurement` and `source`; and a positive signed 64-bit integer `max_age_seconds`. It must have either distinct finite numeric `good` and `bad`, or `informational = true` with neither bound. `rpc:live-nav-proof` additionally requires distinct 96-character lowercase hexadecimal `expected_assets`.

Unknown fields, unregistered sources, duplicate names and invalid bounds fail validation. Use the source IDs in the catalog. The collector never executes manifest text.

## NAV eligibility and evidence

A profile is an active NAV configuration discovered from replica status. Eligible profiles are not halted, have a nonzero finalized epoch, and have a nonzero `max_snapshot_age_blocks`; the [node verifier](../../crates/execution/src/nav_sp1_verifier.rs) likewise applies its snapshot limit only when nonzero.

| Condition | Emitted evidence |
| --- | --- |
| Empty `expected_assets` | Eligible profiles get partial `no live expectation`; if none exist, one partial `no eligible live profiles`. Neutral. |
| Eligible profile not expected | Per-asset partial `no live expectation`. |
| Expected asset absent from discovery | Partial `expected asset absent from replica`. Halted, never-finalized and age-disabled profiles are excluded entirely. |
| Replica behind sampled explorer | Partial `replica behind explorer`. |
| Matching finalized epoch or packet hash absent from bounded history | Partial `finalized proof missing from bounded history`. |
| Profile changes, or report height falls outside replica heights sampled around the read | Partial `profile changed during observation`. |
| Packet age exceeds limit | Measured `0`, reason `stale reserve proof`; red. |
| Packet age equals or is below limit | Partial `prover availability unknown`; neutral. |
| Individual packet read fails | Per-asset failed `reserve proof read failed`. |
| Source-wide NAV read fails | Failed row without `series`; supersedes all prior NAV series. |

Packet age is `current_height - observation_not_after`. Another block arriving is acceptable when the active/finalized profile remains unchanged.

## Batch and row contract

The lock is `<output>/.lock`. Publication uses a hidden temporary file in the UTC date directory, then flushes, syncs and atomically renames it to `YYYY-MM-DDTHH-MM-SS.mmmZ-<implementation-generated-suffix>.json`.

Each file is one JSON array. Every row has string `product`, `component`, `name`, `source`, UTC collection-attempt `timestamp`, `status`, and either finite numeric `value` or `null`. Measured rows require `observed_at`; per-asset rows use `series`; chain observations may use `height`; partial and failed rows use `reason` as described above. JSON publication rejects non-finite numbers.

Freshly queried totals and certificate shares use sampling time as `observed_at`, not the underlying deposit or block time. Snapshot counts retain the producer’s time.

A reader returns one or more fragments:

| Result | Required fragment |
| --- | --- |
| Measured | finite `value`, `observed_at`; optional `height`, `series`, `reason`; omitted `status` defaults to `ok` |
| Unmeasured | `value: null`, explicit `status` and `reason`, except literal `no source yet`; partial evidence includes `observed_at` when observed |

The collector adds identity fields and `timestamp`.

## Renderer contract

Read the twelve newest completed visible JSON files across UTC directories, ordered by filename; at 30-minute cadence this is about six hours. An unreadable file still occupies a position and supplies a display-only neutral gap.

Match rows by `product`, `component`, `name` and `source`; renaming any identity starts new history. The newest matching batch supplies the current series set. A source-wide NAV failure supersedes prior asset series.

Before applying thresholds, compute age in seconds from `observed_at`. At exactly `max_age_seconds` the observation is still fresh. Older data, an invalid timestamp or a source clock more than 60 seconds ahead gives a neutral line. Informational declarations and NAV assets removed from the live list remain neutral at every value.

Thresholds apply only to fresh finite health values. Bounds are inclusive: when good is smaller, `value >= bad` is red and `value <= good` normal; when good is larger, `value <= bad` is red and `value >= good` normal. Only strictly intermediate values are amber. Current NAV and delay readers cannot produce amber.

Display precedence within a component box is:

1. measured red;
2. measured amber;
3. evidence gap: failed, partial, stale, missing, invalid or unreadable evidence;
4. normal or informational reading.

Break ties by declaration order, then row order. Plot oldest first; failed and partial samples are gaps. Tooltips include the full measurement, source, observation times and other candidates. A separate specification-score indicator does not determine KPI state.

## Source and reader contracts

RPC POST bodies are `{"version":"postfiat-local-rpc-v1","id":"kpi","method":"METHOD","params":{}}`; valid responses contain `{"ok":true,"id":"kpi","result":{}}`. Fixed methods are `status`, `vault_bridge_status` and `nav_reserve_proof_status`.

Explorer uses `/summary` and `/block/<height>`. Responses require `ok: true`, valid indexed height, matching chain and summary height, and metadata age no greater than 120 seconds, calculated as elapsed time since `built_at` plus reported `status_age`.

Each socket operation times out after six seconds; responses are capped at 8,000,000 bytes. A reader deadline emits `source deadline exceeded`; other source failures emit `source read failed`.

To add a reader, register its literal source in [the checker contract](../../scripts/component_kpis.py), implement and dispatch it in [the collector](../../scripts/collect-component-kpis), and add successful-read and incomplete-evidence fixtures.

```sh
python3 scripts/test-check-superstructure.py -v
python3 scripts/test-component-kpis.py -v
scripts/check-superstructure --json
```

## Publication, rollout and retention

Published and overlap-skipped runs exit zero. Invalid declarations or publication/output errors exit nonzero. Reader failures do not block publication; storage failures publish no batch.

| Symptom | Check |
| --- | --- |
| No file; overlap message | Another process holds `<output>/.lock`; wait or diagnose it. |
| No file; nonzero exit | Validate declarations, permissions, storage and scheduler paths. |
| Neutral declaration | `no source yet`, missing, failed, partial, stale and invalid evidence are intentionally neutral. |
| Tasks alone failed | Supply a valid `--activity-reading` file. |
| NAV has no measurement | Check expectation, eligibility and bounded proof history; fresh proof remains partial. |
| History disappeared | Check product, component ID, metric name and source for renames. |
| State became neutral after red | Inspect the newest batch; newer failed or partial evidence supersedes immediately. |
| History has gaps | Inspect failed/partial rows and unreadable files among the newest twelve. |

At half-hour cadence, plan for 17,520 batches yearly. For a proposed 90-day local window, preview by file modification time:

```sh
find ./kpi-history -mindepth 2 -maxdepth 2 -type f \
  -name '????-??-??T*.json' -mtime +90 -print
```

Review or archive the list before replacing `-print` with `-delete`. Run deletion only against the dedicated history directory. Retention changes available plot history; absent files do not become component failures.
