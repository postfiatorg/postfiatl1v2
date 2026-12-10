# Validator Overview

Validators are known infrastructure operators. They verify transactions, vote on
blocks, publish certificates, serve read RPC, retain role-appropriate history,
and participate in Cobalt governance.

## Operator Responsibilities

- run validator and RPC services;
- keep keys and private launch material secure;
- monitor state, height, service health, and account-history indexes;
- participate in restart, outage, and recovery drills;
- preserve enough history for the configured role;
- handle emergency key rotation through the runbook.

## Operation Flow

```mermaid
flowchart TD
  Startup[Startup<br/>load config, data dir, and keys]
  Registry[Load active registry<br/>validator set<br/>trust graph root<br/>governed parameters]
  Peers[Peer discovery<br/>connect to configured topology<br/>exchange height and root]
  Consensus[Consensus loop<br/>propose, validate, vote,<br/>collect certificates]
  Commit[Block commit<br/>apply deterministic execution<br/>persist state root and receipts]
  Serve[Serve read RPC<br/>status, account history,<br/>receipts, finality records]
  Monitor[Operator monitoring<br/>height, root, service health,<br/>history retention]

  Startup --> Registry --> Peers --> Consensus --> Commit --> Serve --> Monitor
  Monitor -->|healthy| Consensus
  Monitor -->|fault or outage| Recovery[Restart, restore, or escalation runbook]
  Recovery --> Startup
```

## Key Rotation Flow

```mermaid
sequenceDiagram
  participant O as Operator
  participant Old as Old validator key
  participant New as New validator key
  participant C as Cobalt governance
  participant R as Validator registry
  participant V as Peers

  O->>New: Generate and protect new key material
  O->>Old: Sign key-continuity evidence
  O->>C: Submit registry update packet with old-new binding
  C->>C: Verify evidence, safety rules, and quorum certificate
  C->>R: Activate new key at governed height
  R->>V: Publish updated registry root
  New->>V: Sign proposals and votes after activation
  Old--xV: Old key rejected after activation height
```

## Releases

**Reviewed 2026-11-30.** All six observed validators run the binary published
as [v0.5.0-devnet2](https://github.com/postfiatorg/postfiatl1v2/releases/tag/v0.5.0-devnet2),
built from `main` at `9f04bf2a2` (release sequence 3), fleet label
`train-a-r9`. [Master State](../status/master-state.md) records the
read and lineage; older release exceptions remain dated history.
The release notes distinguish the scripted fleet rollout from
`postfiat-node upgrade`, tested on a read replica and test-chain validators.
See [Release Process](../release-process.md) and
[Safe Validator Rollout](../runbooks/safe-validator-rollout.md).

As of the 30 November source review, the release contains #334's larger
block-log bound, RPC profiles and packaged catch-up/audit units. Its separate
512 MiB canonical-export bound still refuses the height-2059 full snapshot;
#350 fixes that from the release after `v0.5.0-devnet2`. The Foundation's
30 November handoff reports public read servers and a signed full snapshot.
Pruned seeding is still tracked in #320; neither seeding a reader nor
publishing a release admits an outside voting validator. See
[snapshot recovery](../runbooks/signed-validator-snapshot-recovery.md)
and [RPC Overview](../rpc/overview.md).

## Current Tooling

Main includes `postfiat-node validator-signer-serve` and
`rpc-serve --finality-signer-socket`: the software key stays in a separate
process, with Unix-socket peer-UID checks and no key-file fallback in socket
mode, and a durable double-sign guard. Since #364,
`deployment-validator-units-stage` writes the separate-signer units by
default, with the key outside the node's data directory; `--signer-shape
key-file` keeps key-file units for local test networks
([move guide](../runbooks/validator-signer-move.md)). Its deployment under two
users remains open. This does not establish deployment on the recorded fleet.
Since #423 and #432, `safe_rollout` installs a staged signer unit, starts it
before transport and RPC, and checks the roster of a two-user host from the
signer's own directory ([Safe Validator Rollout](../runbooks/safe-validator-rollout.md)).
On a chain whose genesis sets `fastpay_compact_recovery_activation_height`,
start the signer with `--genesis-file` (the chain's genesis); without it the
signer's FastPay guard keeps the 16-input limit after that height. The guard
does not read the chain: it takes the next height from its highest signed
round (or its floor) plus one. A signer that signed an uncommitted proposal
at the height before activation allows up to 64 inputs one block early, and
one that missed rounds keeps 16 until it signs again; node admission uses the
real tip, so this affects liveness only.
Since #390, chain creation writes no spendable faucet key into a validator
data directory, and release builds have no `faucet` command or RPC method;
since #418, `init` needs an explicit faucet target and release transfers an
explicit key file outside the data directory
([faucet runbook](../runbooks/faucet-testnet-transactions.md)). Since #374,
`postfiat-node transport-validator-node` runs the transport service with a
block loop, so validators propose blocks and change view on their own timers
([Public Operator Runbook](../runbooks/public-operator-runbook.md)); the
recorded fleet's release predates it. Use the
[signer policy](../runbooks/public-rpc-operator-policy.md#validator-signer-process)
and [readiness milestone](../plans/active/user-proven-shielded-actions-milestone.md)
for the remaining checks.

- `scripts/testnet-validator-doctor-smoke`
- `scripts/testnet-live-validator-doctor` *(archived outside this repository; see `scripts/README.md`)*
- `scripts/testnet-monitor-snapshot-smoke`
- `scripts/testnet-remote-restart-drill` *(archived outside this repository; see `scripts/README.md`)*
- `scripts/testnet-remote-snapshot-drill` *(archived outside this repository; see `scripts/README.md`)*
- `scripts/testnet-remote-emergency-key-rotation-rehearsal` *(archived outside this repository; see `scripts/README.md`)*
