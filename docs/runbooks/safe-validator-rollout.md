# Safe validator fleet rollout

!!! note "2026-11-25: how the November releases were rolled"

    The releases of 19 to 24 November were not rolled with this tool, and
    [Current State](../status/chain-state-current.md) records no deployment
    receipt for them; the last one is from 2026-10-30. The Solana exit releases
    were rolled one validator at a time from a release kit:
    `ops/sol-live/exit_release_kit.py` stages it in the style of the
    `main-r64-20261121` release, and `ops/sol-live/exit_roll.py` plans the
    release and guards each host restart, requiring six matching finalized
    statuses. After each host an accepted transfer and six-way agreement on
    height, tip and state root were checked (working rules of the
    [23 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-23.md)).
    Whether this tool stays the supported entrypoint is the owner's decision.

`scripts/postfiat-safe-rollout` is the only supported controlled-testnet fleet
deployment entrypoint. It consumes the canonical
`deployment-validator-units-stage` report and never accepts an operator-chosen
remote destination, an rsync option, or a deletion operation.

## Safety contract

- `--delete`, every `--delete*` spelling, `/`, `host:/`, destination flags,
  target-root flags, and rsync passthrough flags fail before argument parsing.
- Final destinations are derived from the signed release ID and validator ID.
  The only allowed destinations are the two release directories and that
  validator's named systemd units (`postfiat-<validator>.service`,
  `postfiat-<validator>-rpc.service`, and, when the stage report row includes
  `signer_unit_file`, `postfiat-<validator>-signer.service` plus
  `<validator>.signer.env` in the release config directory). Host-local
  `/etc/postfiat/signer/<validator>.env` is never staged or overwritten.
- Preflight verifies all six signed validator bindings locally, freezes hashes
  of the stage report and inventory, reconciles every instance ID/IP/region
  against the owning Vultr account, obtains six converged live RPC statuses,
  verifies every node's split local signer against the same complete active
  public validator registry, and records an exact create/update/unchanged
  diff. Deletions are not a valid diff action.
- Fleets whose RPC listeners are intentionally private may pass
  `--rpc-tunnel-base-port PORT` after establishing six localhost tunnels at
  `PORT..PORT+5`. Cloud reconciliation and SSH checks continue to use the
  canonical inventory hosts; only read-only convergence RPC uses the tunnels.
- Backup is a mandatory state transition. It exports from the canary without
  stopping services, explicitly copies the snapshot locally, signs it without
  moving the publisher private key to a validator, re-imports it under the
  trusted public key, and runs `verify-state`.
- `apply-next` accepts no validator argument. The state file selects the
  canary first and then a strict one-node-at-a-time order. It refuses to run
  without the verified preflight and signed backup, and rechecks all six
  mutable committee rosters immediately before each host mutation.
- Files are copied to deterministic `.incoming-safe-rollout` names inside
  their allowed filesystems. Every incoming SHA-256 is checked before atomic
  rename, signed-manifest verification, and a one-node service restart.
- When a validator's stage report row includes `signer_unit_file`,
  `apply-next` installs `postfiat-<validator>-signer.service` and
  `<validator>.signer.env`, stops RPC and transport first, runs
  `systemctl daemon-reload`, stops `postfiat-<validator>-signer.service`, runs
  the offline storage migration and finalized-checkpoint check, enables all
  three units, starts `postfiat-<validator>-signer.service`, and checks
  `systemctl is-active` before starting transport and RPC. If the signer fails
  to become active, transport and RPC do not start and rollout state does not
  advance. Hosts whose row omits `signer_unit_file` keep the two-unit key-file
  sequence unchanged, and one stage report may mix key-file and signer-unit
  hosts (see [Run a validator with a separate signer](validator-signer-move.md)).
- The remote committee-roster check supports key-file hosts, already-migrated
  two-user hosts, and mixed fleets. On a key-file host, it requires
  `/var/lib/postfiat/<validator>/validator_keys.json` with
  `postfiat-<validator>-signer.service` inactive, runs
  `postfiat-node validate-local-keys --local-only`, and matches the key against
  the active validator registry. On a two-user host, it requires no
  `validator_keys.json` under `/var/lib/postfiat/<validator>`, checks
  `postfiat-signer` ownership and permissions on
  `/var/lib/postfiat-signer/<validator>` (`0700`),
  `/var/lib/postfiat-signer/<validator>/validator_keys.json` (`0600`), and
  `/run/postfiat-signer/<validator>/signer.sock` (`0660`), verifies that
  `postfiat-<validator>-signer.service` is active on a release binary, checks
  the node's `node_id`, queries the live signer `describe` RPC as `postfiat`,
  and matches the on-disk signer key file and live signer vote/proposal keys
  against the active validator registry. It never prints or transmits private
  key material, and fails closed if both key files exist or neither exists.
- A successful apply records local health and six-node RPC convergence. A
  failed copy, manifest check, restart, or convergence check does not advance
  rollout state.
- A release that changes replicated-state encoding additionally requires the
  versioned activation and pre/post-transition evidence in
  [Replicated State V2 Activation](replicated-state-v2-activation.md). The
  generic rolling deploy is not sufficient for a consensus migration.

## Commands

Create a fresh read-only preflight state:

```bash
scripts/postfiat-safe-rollout preflight \
  --stage-report /release/validator-stage/stage-report.json \
  --inventory-file /secure/wan-vultr-all-fleet.txt \
  --vultr-api-key-file /secure/vultr-api-key \
  --state-file /evidence/rollout-state.json \
  --canary-validator-id validator-1
```

Create and verify the mandatory signed backup:

```bash
scripts/postfiat-safe-rollout backup \
  --state-file /evidence/rollout-state.json \
  --evidence-dir /evidence/pre-rollout-backup \
  --snapshot-publisher-key-file /secure/snapshot-publisher.private.json \
  --snapshot-publisher-public-key-file /secure/snapshot-publisher.public.json
```

Apply exactly one validator. Repeat only after the command returns zero; the
tool derives the next validator from durable state:

```bash
scripts/postfiat-safe-rollout apply-next \
  --state-file /evidence/rollout-state.json
```

Never edit rollout state by hand. A changed stage report or inventory invalidates
the recorded hashes and requires a new preflight packet.
