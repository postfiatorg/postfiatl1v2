# Component KPI fields

A component can declare one or more `[[kpi]]` tables in its `component.toml`. For example, the [read replica delay declaration](release-and-ops/component.toml) turns red when the first block missing from the replica was seen by the explorer at least ten minutes ago.

```toml
[[kpi]]
name = "Read replica delay"
unit = "s"
measurement = "Seconds since the explorer first saw the earliest block missing from the replica."
source = "rpc:replica-delay"
max_age_seconds = 3600
good = 599
bad = 600
```

| Fields | Rule |
| --- | --- |
| `name`, `unit`, `measurement` | Nonblank text. Names must be unique within the component after trimming whitespace. |
| `source` | A [registered reader ID](../scripts/component_kpis.py) or the literal `no source yet`. |
| `max_age_seconds` | Positive signed 64-bit integer, measured from the sample's `observed_at`. |
| `good`, `bad` or `informational` | Supply two distinct finite bounds for health, or `informational = true` for a neutral measurement. |
| `expected_assets` | Required only for `rpc:live-nav-proof`. List each expected asset once as 96 lowercase hexadecimal characters. The [NAV manifest](navcoin/component.toml) starts with an empty list. |

## Reading a state

A fresh numeric health reading is **normal** at the good bound or better, **red** at the bad bound or worse, and **amber** strictly between them. The order of the bounds sets the direction. Informational readings are always **neutral**, including zero.

Missing, partial, failed and unreadable evidence is neutral. So is a reading with an invalid observation time, one more than 60 seconds in the future, or one older than `max_age_seconds`. A newer failure can clear an earlier red alert. When a component has several current readings, the display shows red first, then amber, then gaps, then normal or informational readings.

## Running the collector

From the repository root on Linux with Python 3.11 or later, run

```sh
scripts/check-superstructure
scripts/collect-component-kpis --output ./kpi-history
```

Schedule the second command every 30 minutes with absolute paths. Each completed run writes one JSON array in a UTC date directory. Rows identify the product, component, KPI name and source. `timestamp` records the attempt. A numeric `value` has an `observed_at` time and status `ok`. A gap has a null value and status `partial`, `failed` or `no source yet`. NAV rows can identify the asset in `series`. Pass `--activity-reading FILE` for the optional Tasks aggregate (`{"value": 7, "as_of_unix": 1735689600}` illustrates the format).

## What to monitor outside the map in version one

| Area | What the display can miss and what to check separately |
| --- | --- |
| Read replica | An outage, HTTP errors, an unready replica or a chain mismatch can turn red delay neutral. Probe the public RPC independently for uptime, readiness and chain identity. |
| Collector | A stopped schedule, failed run or held lock can leave the last state visible until it ages out (one hour for live readers). A corrupt newest batch makes readings neutral immediately. Alert if the newest completed filename stops advancing or its JSON cannot be read. An overlapping run can exit successfully without publishing. |
| Consensus | A stalled chain and an idle chain can show the same signer share and zero replica delay. Monitor validator heartbeats or canary transaction finality. Track signer participation separately too, since a declining share stays neutral. |
| NAV coverage | Undeclared assets stay neutral even if proofs expire. Check the expected list against live assets. Alert separately if an expected profile disappears, halts, has no finalized epoch or disables its proof-age check. |
| NAV proofs and prover | Bounded RPC history can omit the matching finalized packet, including for pfUSDC. Listing the asset alone then leaves it neutral. Check the finalized epoch and packet hash against an independent reserve-proof source. With a matching packet, proof age strictly above the on-chain limit gives a zero. A proof within the limit leaves prover availability unknown. Monitor prover health directly. |
| pfUSDC bridge | Gross deposits include later redemptions. A lagging replica can return an old total with a fresh observation time and no height. Monitor deposit backlog, reserve impairment and replica delay. |
| Tasks | A stopped snapshot refresh or a broken snapshot leaves the creator count stale or unreadable. Check snapshot age and validity at the producer. |
| FastSwap, Solana bridge and Wallet | All three can be down while their declarations show `no source yet`. Check swap completion, deposit-to-credit completion and wallet availability independently. |
