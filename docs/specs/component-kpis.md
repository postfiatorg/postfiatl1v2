# Component KPI operations reference

The component map is the screen that shows how the product’s parts fit together, and each box represents one component with its latest KPI evidence. The collector gathers and records that evidence, while the renderer chooses what each box displays and colors it according to the declared settings.

At 01:01 UTC on December 5, 2026, the explorer had indexed block 2264 and the public read replica was serving height 2259. The first block the replica still lacked was [2260](https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/2260). The explorer had seen it 92,596 seconds before the replica check. That delay turned the **Release, replay and fleet operations** box (`release-and-ops`) red. The **pfUSDC bridge** box showed 5,994.29 pfUSDC in neutral because gross deposits are informational. The collector had just read that cumulative total, but the replica could report only deposits it already knew about.

A component box combines a declared measurement with its newest evidence. **Red** requires fresh evidence at or beyond the bad bound. **Normal** means fresh evidence is at or beyond the good bound. **Amber** applies only to fresh values strictly between two bounds. **Neutral** represents informational measurements, incomplete evidence, failures, stale observations and unavailable sources. A newer unsuccessful observation replaces an older alert because the collector can no longer establish the current condition.

Five declarations have readers. The remaining three describe measurements that still need a source.

- **Operate** — [run the collector](#quick-start), [read the screen](#viewing-the-display) or [troubleshoot](#troubleshooting).
- **Declare** — [review the sign-off table](#thresholds-awaiting-approval), [inspect declarations](#declared-metrics-and-sources) or [configure NAV expectations](#nav-eligibility-and-evidence).
- **Implement** — [consume batches](#manifest-and-batch-contracts), [render current state](#renderer-algorithm) or [extend a reader](#reader-extension-and-tests).

## Quick start

From the repository root on Linux with Python 3.11 or later:

```sh
scripts/check-superstructure
scripts/collect-component-kpis --output ./kpi-history
```

The checker validates declarations. The collector creates the output directory and publishes one immutable batch; it does not schedule itself.

Inspect the three chain readings from the newest batch:

```sh
python3 - ./kpi-history <<'PY'
import json
import sys
from pathlib import Path

files = sorted(Path(sys.argv[1]).glob("????-??-??/????-??-??T*.json"))
if not files:
    raise SystemExit("No completed batch")
for row in json.loads(files[-1].read_text()):
    if row["component"] in {"consensus", "pfusdc-bridge", "release-and-ops"}:
        print(row["name"], row["status"], row["value"], row.get("observed_at", "unknown time"), sep=" | ")
PY
```

Recorded output:

```text
Latest block signers | ok | 83.33333333333333 | 2026-12-05T01:01:22.469Z
All-time gross deposits | ok | 5994.286735 | 2026-12-05T01:01:26.126Z
Read replica delay | ok | 92596 | 2026-12-05T01:01:28.071Z
```

`status: "ok"` means the collector obtained a valid finite measurement. It does **not** mean the value is healthy: the replica row is `ok` as data but red because 92,596 seconds crosses its bad bound. Informational signer and bridge values remain neutral even when their status is `ok`.

The batch filename records publication time. `timestamp` records the collection attempt, `observed_at` records the sample or observation time, and a block’s own timestamp is source data. Do not substitute one for another.

Schedule collection every 30 minutes using absolute command and persistent output paths. Monitor advancement of the newest completed filename, not merely exit status: an overlap-skipped run exits zero and publishes nothing.

```cron
*/30 * * * * /opt/postfiat/repo/scripts/collect-component-kpis --output /var/lib/postfiat/kpi-history --activity-reading /var/lib/postfiat/task-activity.json
```

Options are:

- `--output PATH`: required append-only history directory.
- `--activity-reading FILE`: optional Tasks aggregate.
- `--timeout 1..60`: whole-reader deadline; default `25`.

## Thresholds awaiting approval

These are the values used by the implementation and the local preview. They are proposals for production. The founder can approve them as written or choose new bounds. Approving the table as written requires no code change. A different numeric limit changes the corresponding manifest or clock check. The two latency bands still lack paired observations for calibration.

| Setting to approve | Proposed value | Rationale | Actively measurable |
| --- | --- | --- | :---: |
| Latest block signers health bounds | Informational | The certificate describes one block. On a transaction-driven chain it may be the latest certificate for a whole quiet day and cannot establish current validator liveness. | Yes |
| All-time gross deposits health bounds | Informational | A cumulative total establishes volume, not current deposit-clearing health. Zero or a positive value is therefore neutral. | Yes |
| Read replica delay | Normal through 599 s; red at 600 s | Allows short indexing lag while flagging a replica that is at least ten minutes behind. | Yes |
| NAV epoch freshness | Normal at 1; red at 0 | The value is intentionally binary: 0 is established bad evidence; 1 requires both a fresh proof and confirmed prover availability. | Partly—0 is measurable; 1 is not currently establishable |
| Contributor task creators health bounds | Informational | The count reports activity in an operator snapshot; zero is a valid measured result, not automatically a service failure. | Yes, when an aggregate is supplied |
| FastSwap latency | Normal at or below 1,000 ms; red at or above 5,000 ms | Provisional response-time target and alert band for the latest completed swap, from submission to terminal confirmation. No paired timing data yet calibrates these values. | No source yet |
| Solana deposit to credit | Normal at or below 300 s; red at or above 1,800 s | Provisional allowance and alert band from finalized deposit to matching spendable L1 credit; no paired timings yet calibrate these values. | No source yet |
| Wallet installs health bounds | Informational | A cumulative installation counter describes adoption and should not determine runtime health. | No source yet |
| Maximum observation age | 3,600 s for all metrics except wallet installs | At a 30-minute cadence, one hour tolerates one missed collection while preventing old evidence from appearing current. | Yes where a reader exists |
| Wallet-install maximum age | 86,400 s | A daily limit fits a slow-moving cumulative adoption counter. | No source yet |
| Accepted future observation skew | Up to 60 s | Permits small producer clock differences without accepting materially future-dated evidence. | Yes |
| Explorer metadata age | At most 120 s | Prevents chain readers from treating an old explorer summary as current network evidence. | Yes |

Threshold ties belong to their named bounds. An observation exactly at its maximum age is fresh. Future skew greater than 60 seconds is neutral. Socket timeouts, response-size caps, reader deadlines and the twelve-file rendering window are implementation safety limits rather than health thresholds.

## Declared metrics and sources

The eight current declarations are:

| Component and manifest | Metric | Source |
| --- | --- | --- |
| [`consensus`](../../superstructure/consensus/component.toml) | Latest block signers | `rpc:tip-signers` |
| [`pfusdc-bridge`](../../superstructure/pfusdc-bridge/component.toml) | All-time gross deposits | `rpc:vault-deposits` |
| [`release-and-ops`](../../superstructure/release-and-ops/component.toml) | Read replica delay | `rpc:replica-delay` |
| [`navcoin`](../../superstructure/navcoin/component.toml) | NAV epoch freshness | `rpc:live-nav-proof` |
| [`tasks`](../../integrations/tasknode/superstructure/tasks/component.toml) | Contributor task creators | `command:activity-count` |
| [`fastswap`](../../superstructure/fastswap/component.toml) | FastSwap latency | `no source yet` |
| [`solana-bridge`](../../superstructure/solana-bridge/component.toml) | Deposit to credit | `no source yet` |
| [`wallet`](../../superstructure/wallet/component.toml) | Wallet installs | `no source yet` |

For signer participation, the collector reads the latest indexed height and then fetches that cross-checked block. It reports 100 × the number of distinct accepting signers divided by the number of validators in that block header (5 of 6 in the example). Gross deposits sum finalized canonical pfUSDC deposits, including deposits redeemed later, and divide atoms by 1,000,000. Tasks counts distinct repository-contributor accounts creating a task during the snapshot’s trailing 24 hours.

For replica delay, read the explorer tip first. If the replica is at or above that height, delay is zero even on an idle chain. Otherwise verify the first missing block is cross-checked and its parent matches the replica tip hash. Measure whole seconds since the explorer first saw it. Failure to establish the link or observation time leaves the box neutral. The gross-deposits response has no height of its own.

The collector pins:

- Product: `postfiatl1v2`
- Chain: `postfiat-wan-devnet-2`
- RPC: `https://rpc.testnet.postfiat.org/l1v2/rpc`
- Explorer: `https://postfiat-explorer-api.fly.dev/api/explorer/v1`
- Canonical pfUSDC asset: `02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b`

Redirects are rejected.

## Tasks input from an immutable snapshot

Use the activity aggregate exported alongside the authorized Tasks snapshot. Only the aggregate crosses into the collector.

To derive that aggregate from a stable snapshot:

1. Record the snapshot file’s modification time as `S` and check that its size and modification time stay unchanged while reading it.
2. Read repository-contributor membership from that same snapshot.
3. Read task-creation records and their authoritative creation timestamps from that snapshot.
4. Check that every task creator belongs to the matched contributor cohort and that every creation time is valid. A missing cohort, unknown creator or timestamp later than `S + 60 seconds` invalidates the snapshot.
5. Count distinct account IDs among tasks created strictly after `S − 24 hours`. Times in `(S, S + 60 seconds]` are included under the skew allowance.
6. Emit only `{"value": COUNT, "as_of_unix": S}`.

Events exactly at `S − 24 hours` are excluded; events exactly at `S` are included. Malformed or out-of-cohort records invalidate the aggregate to prevent a misleading undercount. Reprocessing the same immutable snapshot and membership data must produce the same aggregate.

The aggregate must be at most 1,024 bytes. `value` must be a nonnegative integer; `as_of_unix` must be Unix seconds. Up to 60 seconds of producer clock skew is accepted.

Pass the producer’s file through a configurable path:

```sh
OUT=/var/lib/postfiat/kpi-history
ACTIVITY_READING=/var/lib/postfiat/task-activity.json

scripts/collect-component-kpis \
  --output "$OUT" \
  --activity-reading "$ACTIVITY_READING" \
  --timeout 25
```

If a snapshot is more than one hour old, its count displays neutral with a stale label. Collecting it again preserves the original observation time. Omitting the file fails only `command:activity-count`; other rows still publish.

## NAV eligibility and evidence

Net asset value (NAV) monitoring checks whether each configured reserve asset has a recent finalized proof. The current default has no `expected_assets`, so no asset is required to be live and a healthy value of 1 cannot be produced.

**Discovery** is the replica’s list of NAV assets and their state. A **profile** is one asset’s rules, finalized epoch, proof hash and maximum proof age. A **packet** is the finalized reserve-proof record for that epoch and hash. A **bounded proof report** is the source response containing recent packets and its current chain height. **Prover availability** means an approved signal that the prover can currently operate; no permitted source currently supplies that signal, so proof freshness alone remains incomplete evidence rather than value 1.

Evaluate in this order:

1. When `expected_assets` is nonempty, sample the explorer tip first. Always read discovery from the replica, including when the list is empty.
2. Filter discovered profiles by expectation, halted state, finalized epoch and positive age limit. Compare the discovery replica height with the sampled explorer tip.
3. For each caught-up eligible expected profile, read the proof report and select the finalized packet matching that profile’s epoch and hash. Compute exactly `report.current_height - packet.observation_not_after`.
4. If any expected assets reached the proof-read step, sample the replica again. Keep a result only if the profile is unchanged and the report height is bracketed by the first and second replica heights.
5. Emit conditions not already represented. If there are no rows, emit the no-profile result.

| Condition | Result/status | Exact reason |
| --- | --- | --- |
| Eligible discovered asset is not expected | Neutral/`partial` | `no live expectation` |
| No result rows exist | Neutral/`partial` | `no eligible live profiles` |
| Expected asset is absent from discovery | Neutral/`partial` | `expected asset absent from replica` |
| Expected profile is halted | Neutral/`partial` | `excluded: profile halted` |
| Expected profile has no finalized epoch | Neutral/`partial` | `excluded: no finalized epoch` |
| Expected profile has zero maximum proof age | Neutral/`partial` | `excluded: proof age check disabled` |
| Expected eligible asset, but replica height trails the sampled explorer tip | Neutral/`partial` | `replica behind explorer` |
| Matching finalized packet is absent | Neutral/`partial` | `finalized proof missing from bounded history` |
| Profile changes or report height is not bracketed | Neutral/`partial` | `profile changed during observation` |
| Proof report cannot be read | Neutral/`failed` | `reserve proof read failed` |
| Limit 8, report 2260, packet end 2252: age 8 equals the limit | Neutral/`partial` | `prover availability unknown` |
| Limit 8, report 2260, packet end 2251: age 9 is strictly above the limit | Red/`ok`, value 0 | `stale reserve proof` |

The node skips its proof-age check when the limit is zero; see [the verifier](../../crates/execution/src/nav_sp1_verifier.rs). These values compare proof age in blocks; the separate one-hour observation limit determines how long the screen can use that finding. A source-wide failure omits `series` and replaces all NAV assets; a per-asset condition includes `series` and replaces only that asset.

## Manifest and batch contracts

Declarations live under `superstructure/<component>/component.toml` or `integrations/<product>/superstructure/<component>/component.toml`. Folder and manifest IDs must match.

Each KPI requires a nonblank `name` unique within the component, nonblank `unit` and `measurement`, registered `source` or `no source yet`, and positive signed 64-bit `max_age_seconds`. It declares either distinct finite `good` and `bad` values or `informational = true`, never both. NAV `expected_assets` entries are distinct 96-character lowercase hexadecimal strings. Unknown fields fail validation.

```toml
[[kpi]]
name = "Read replica delay"
unit = "s"
measurement = "Age of the first block still missing from the public read replica."
source = "rpc:replica-delay"
good = 599
bad = 600
max_age_seconds = 3600
```

This declaration contains the proposed 599/600-second bounds. Manifest text is never executed.

Every published file is one JSON array. Every row contains `product`, `component`, `name`, `source`, collection-attempt `timestamp`, `status`, and finite `value` or `null`. Numeric rows require `observed_at`. Partial and per-asset failed rows also require `observed_at`; per-asset NAV rows carry the asset ID in `series`. The optional `height` records the height identified by that source: proof report height for a completed packet read, discovery height for a per-asset read failure, or replica height for delay. The vault amount response has no height. Optional fields are omitted rather than set to null.

Statuses are:

- `ok`: valid finite measurement, including zero; health still depends on bounds.
- `partial`: incomplete evidence, neutral, with `reason`.
- `failed`: read, validation or deadline failure, neutral, with `reason`.
- `no source yet`: declared but unread, neutral and without a freshness clock.

NAV measured zero may also contain `reason: "stale reserve proof"`. Thus reasons are present in JSON rows for every `partial` or `failed` result and for that established NAV failure state. The display exposes them in the hover details. Deadlines use `source deadline exceeded`; other source failures use `source read failed`.

### Example batch

This offline example uses a fixed clock at noon UTC on January 1, 2025. Its fixture declares all three NAV assets as expected. The two completed proof reads report height 2260, while the failed proof row retains discovery height 2259 because no proof report arrived. The independent replica-delay sample at height 2260 records a normal zero delay. The fixture fixes every clock reading at noon, including separate reader calls. The deposits row is an informational neutral zero, and the wallet row is neutral because it has no source.

```json
[
  {"product": "postfiatl1v2", "component": "navcoin", "name": "NAV epoch freshness", "source": "rpc:live-nav-proof",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": 0,
   "observed_at": "2025-01-01T12:00:00.000Z", "height": 2260,
   "series": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
   "reason": "stale reserve proof", "status": "ok"},
  {"product": "postfiatl1v2", "component": "navcoin", "name": "NAV epoch freshness", "source": "rpc:live-nav-proof",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": null,
   "observed_at": "2025-01-01T12:00:00.000Z", "height": 2260,
   "series": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "status": "partial",
   "reason": "prover availability unknown"},
  {"product": "postfiatl1v2", "component": "navcoin", "name": "NAV epoch freshness", "source": "rpc:live-nav-proof",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": null,
   "observed_at": "2025-01-01T12:00:00.000Z", "height": 2259,
   "series": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc", "status": "failed",
   "reason": "reserve proof read failed"},
  {"product": "postfiatl1v2", "component": "pfusdc-bridge", "name": "All-time gross deposits", "source": "rpc:vault-deposits",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": 0,
   "observed_at": "2025-01-01T12:00:00.000Z", "status": "ok"},
  {"product": "postfiatl1v2", "component": "release-and-ops", "name": "Read replica delay", "source": "rpc:replica-delay",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": 0,
   "observed_at": "2025-01-01T12:00:00.000Z", "height": 2260, "status": "ok"},
  {"product": "postfiatl1v2", "component": "wallet", "name": "Wallet installs", "source": "no source yet",
   "timestamp": "2025-01-01T12:00:00.000Z", "value": null, "status": "no source yet"}
]
```

### Publication and locking

The collector holds advisory `flock` on the open `<output>/.lock` descriptor. The kernel releases the lock when its holder exits, including after a crash. Publication syncs a hidden temporary file and atomically renames it to:

```text
YYYY-MM-DD/YYYY-MM-DDTHH-MM-SS.mmmZ-<implementation-generated-suffix>.json
```

## Viewing the display

For a local view of the source evidence, run the [quick-start inspection command](#quick-start) against your history directory. In the component map, open the L1 product graph and hover over the KPI line on the **Release, replay and fleet operations** box to inspect replica delay. The component ID in the batch is `release-and-ops`. In the hover details:

1. confirm the exact metric and source;
2. compare `observed_at` with the freshness limit;
3. inspect every supporting series or gap;
4. read any reason attached to a neutral or NAV-zero row;
5. compare a fresh numeric value with its declared bounds.

The displayed line is selected from all current candidates; it is not necessarily the only reading. On the replica-delay line, for example, the tooltip identifies `rpc:replica-delay`, height 2259, delay 92,596 seconds and the sample time for that point.

## Renderer algorithm

Read the twelve newest completed filenames across UTC directories. An unreadable file still occupies its slot. If the newest selected file is unreadable, inject a neutral gap for every declaration rather than retaining an older red state.

Identity is `(product, component, name, source)`. The newest readable batch containing that identity exclusively determines its candidates. A rename or source change starts a new display history. Missing series in that batch are dropped rather than revived.

Compute age without rounding: a delay of 805 s observed at 12:00:00.800 remains red through 13:00:00.800, then becomes stale and neutral unless superseded. The declaration sets direction: lower is better when `good < bad`; higher is better when `good > bad`. For lower-is-better declarations, values at or below good are normal and at or above bad are red; reverse the inequalities when higher is better.

Fresh finite bad values render red; intermediate values render amber; good values render normal. Informational values remain neutral with their value. Missing, failed, partial, stale, invalid, unreadable and `no source yet` evidence is neutral. Before comparison, a NAV asset removed from `expected_assets` becomes neutral immediately.

Rank red first, amber second, neutral gaps third, and normal or informational readings fourth. Break ties by manifest order and then row order. Ranking selects the displayed line; it does not determine its color.

## Reader extension and tests

| Code source | Purpose |
| --- | --- |
| [Checker contract](../../scripts/component_kpis.py) | Registered source IDs and manifest validation |
| [Collector](../../scripts/collect-component-kpis) | Reader dispatch, deadlines and publication |
| [Checker tests](../../scripts/test-check-superstructure.py) | Declaration fixtures |
| [Collector tests](../../scripts/test-component-kpis.py) | Reader, failure and publication fixtures |

Readers return fragments; the collector adds identity and attempt time. Register a new source ID in `SOURCES` and add a callable to the collector’s dispatch table. The Tasks reader is a complete single-value example:

```python
def activity(path):
    if path is None:
        raise ValueError("activity aggregate missing")
    with path.open("rb") as f:
        raw = f.read(1025)
    check(len(raw) <= 1024)
    data = json.loads(raw)
    return [sample(integer(data["value"]), instant(data["as_of_unix"]))]
```

A successful return fragment is:

```json
{"value":7,"observed_at":"2026-12-05T01:00:00.000Z"}
```

Use fixture data only in tests, never as production activity:

```sh
python3 scripts/test-check-superstructure.py -v
python3 scripts/test-component-kpis.py -v
scripts/check-superstructure --json
```

Add successful, zero-value, malformed-input, incomplete-evidence, deadline and isolated-failure fixtures for a new reader. RPC uses the fixed `postfiat-local-rpc-v1` envelope and methods `status`, `vault_bridge_status` and `nav_reserve_proof_status`; explorer readers use `/summary` and `/block/<height>`. Explorer metadata age is elapsed time since `built_at` (floored at zero) plus reported `status_age`. Socket operations time out after six seconds, responses are capped at 8,000,000 bytes, and the outer reader deadline still applies.

## Troubleshooting

| Symptom | Action |
| --- | --- |
| No filename advance, overlap message | Inspect the running process or scheduler; another invocation holds the descriptor lock. |
| No filename advance, nonzero exit | Check declarations, permissions, storage and absolute paths. |
| Tasks alone failed | Validate the authorized snapshot aggregate, its size, fields and timestamp. |
| Red row has `status: ok` | The read succeeded; compare its fresh numeric value with the bad bound. |
| Red became neutral | Inspect the newest batch; newer gaps supersede older evidence. |
| NAV is neutral | Read the exact reason; fresh proof evidence alone cannot establish prover availability. |
| History has gaps | Inspect failed, partial and unreadable rows among the newest twelve files. |
| A NAV series disappeared | Check whether the newest valid batch omitted it or its identity changed. |

Published and overlap-skipped runs exit zero. Declaration and storage failures exit nonzero. Reader failures do not block publication; publication failures produce no batch. At a half-hour cadence, expect approximately 17,520 files per year. To preview a proposed 90-day retention window without deleting anything, run `find "$OUT" -mindepth 2 -maxdepth 2 -type f -name "????-??-??T*.json" -mtime +90 -print`. The collector does not prune history.
