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

`ops/chain-watch/` (on `main` since #362) is a stall alarm for an operator's
machine. A user systemd timer runs it every two minutes; it reads `status`
from each validator's read service and fails its unit, which fires the unit's
`OnFailure` handler, when a validator does not answer or validators report
different blocks in two checks in a row. While the problem lasts it alerts
again at most once an hour. It does not yet catch a chain that has stopped
while every validator agrees. Install steps are in
[`ops/chain-watch/README.md`](https://github.com/postfiatorg/postfiatl1v2/blob/main/ops/chain-watch/README.md).

## Evidence

The commands write their reports under `reports/` (`testnet-validator-doctor`,
`testnet-monitor-snapshot`, `testnet-rpc-doctor`). That directory is not kept in
Git, and earlier reports were archived outside the repository
(`reports/README.md`).
