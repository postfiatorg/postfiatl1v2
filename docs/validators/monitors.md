# Monitors

Monitoring is covered by doctor reports and monitor snapshots.

## Monitor Snapshot

The monitor snapshot summarizes:

- endpoint health;
- height lag;
- validator service state;
- RPC method status;
- account-history index readiness;
- Orchard public pool counters when available;
- warnings and criticals.

## Monitoring Pipeline

```mermaid
flowchart LR
  Services[Validator and RPC services]
  Probes[Health probes<br/>process, port, RPC methods]
  Chain[Chain probes<br/>height, root, block tip,<br/>certificate freshness]
  Index[Data probes<br/>history index, receipts,<br/>Orchard pool counters]
  Snapshot[Monitor snapshot<br/>warnings and criticals]
  Doctor[Doctor report<br/>remediation hints]
  Operator[Operator action<br/>restart, resync, rotate key,<br/>or escalate]

  Services --> Probes
  Services --> Chain
  Services --> Index
  Probes --> Snapshot
  Chain --> Snapshot
  Index --> Snapshot
  Snapshot --> Doctor --> Operator
```

## Commands

```bash
scripts/testnet-validator-doctor-smoke
scripts/testnet-monitor-snapshot-smoke
scripts/testnet-rpc-doctor
```

## Chain Watch

`ops/chain-watch/` is a stall alarm for an operator's machine. A user systemd
timer runs it every two minutes. It reads `status` from each validator's read
service and fails its unit, firing the unit's `OnFailure` handler, in three
cases:

- a validator does not answer in two checks in a row;
- validators report different blocks in two checks in a row;
- no new block arrives for two heartbeat intervals (default 600 seconds for a
  300-second heartbeat), which alerts right away.

While a problem lasts it alerts again at most once an hour. On chains without
heartbeat blocks, pass `--heartbeat-seconds 0` (or set
`CHAIN_WATCH_HEARTBEAT_SECONDS=0`) to disable the stall-age check. This
includes `postfiat-wan-devnet-2`: its genesis sets no heartbeat height and its
release has no block loop, so its height can rest for days. You can also
pass `--rpc-endpoints` to probe TCP JSON-RPC directly and `--json` for
structured output. Install steps are in
[`ops/chain-watch/README.md`](https://github.com/postfiatorg/postfiatl1v2/blob/main/ops/chain-watch/README.md).

## Evidence

The commands write their reports under `reports/` (`testnet-validator-doctor`,
`testnet-monitor-snapshot`, `testnet-rpc-doctor`). That directory is not kept in
Git, and earlier reports were archived outside the repository
(`reports/README.md`).
