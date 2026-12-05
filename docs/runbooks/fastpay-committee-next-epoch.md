# FastPay committee: the next epoch on postfiat-wan-devnet-2

This runbook installs the next FastPay committee epoch on
`postfiat-wan-devnet-2` and, optionally, activates the FastPay committee rules
v1 first.

## Where the live chain stands

Read on 2026-11-30 at height 2130 from the public read server
(`fastpay_recovery_committee`), and checked against the public signed
snapshot (see "Checked against the snapshot" at the end).

| Epoch | Orders admitted | Record | Members | Installed |
| --- | --- | --- | --- | --- |
| 1 | 11 to 10000 | schema 1, quorum 5 | validators 0 to 5, validator-5 with its old key `e85c2c259acdf11d…` | genesis lane bootstrap |
| 2 | 10001 to 19990 | schema 2, quorum 5 | validators 0 to 5, validator-5 with its current key `f55c35faf47fa84b…` | block 1123, signed by all six, receipt `fastpay_recovery_committee_rotated` |
| 3 | none | none | none | none |

What this means:

- **Until height 10000**, epoch 1 is in force. Validator-5's registry key is not
  its epoch-1 key, so it cannot sign. Five signers, quorum 5, no spare:
  validators 0 to 4 must all stay up for FastPay.
- **From height 10001**, epoch 2 is in force. All six registry keys match. The
  spare signer comes back by itself; nothing needs to be done.
- **The next deadline is block 19990.** Epoch 3 must start at exactly 19991 and
  be installed in a block at or below 19990.
- The schema-2 re-encoding of stored FastPay history already passed on the
  live ledger, when epoch 2 was installed at block 1123.

## Read this first: block 19990

- **If epoch 3 is not installed by block 19990, today's code can never install
  another committee.** The required start (19991) is then at or below the
  installing block, and every later rotation is refused
  (`execute_fastpay_recovery_governance_update_v1`,
  `crates/execution/src/owned_transfer_recovery.rs`). Signers then refuse every
  new order. The only way out of the owned lane is a certified v3 unwrap, which
  needs an active committee. So owned-lane balances are frozen until a protocol
  change.
- **Deposits keep flowing into the dead lane.** Today's `apply_owned_deposit`
  does not check for a committee.
- **The FastPay committee rules v1 (Part B) remove both traps.** Once active, a
  committee can be installed after a lapsed window, starting one block after its
  installing block. Owned deposits are refused while no committee admits
  orders now or later.
- **Today one validator can install a whole committee.** The protocol accepts
  whatever quorum the install amendment declares, even 1, and never compares
  member keys with the registry. With the rules v1, an install needs:
  - at least 5 of the 6 active validators;
  - member keys equal to the registry;
  - quorum 5 of 6 and at least 4 members;
  - an order window of 1000 to 1,000,000 blocks.
- **The rules v1 do not close the one-validator path on their own.** They take
  member keys from the registry, and today one validator can also rewrite the
  registry. Any governance amendment and any registry update is accepted with
  whatever quorum it declares (issue #382). A single validator can rotate
  other validators' registry keys to keys it holds, one block at a time, and
  then install a committee of those keys. The governance BFT-quorum change
  closes that: it is on `main` since #386, behind its own height
  `governance_bft_quorum_v1_activation_height`
  ([activation runbook](governance-bft-quorum-v1-activation.md)).
  Until both are active, the protection is the six operators, not the
  protocol.

## What the live chain must do, and by when

| Step | By | Why |
| --- | --- | --- |
| Part A: all six run a release with this change | before Part B's activation height | The rules v1 and the new commands exist only there. A node without them would disagree with the others on a refused deposit or install. |
| Part B: activate the rules v1 | strongly recommended, well before 19990 | Makes a missed 19990 recoverable and refuses minority or foreign-key installs. |
| Part D: install epoch 3 | **by block 19990**, with margin | Without the rules v1, missing it freezes the owned lane. |
| Height 10001: confirm the spare signer | when the chain reaches 10001 | Epoch 2 takes over; checks only. |
| Part C: rotate validator-5's key back | optional, only before 10001 | A spare signer before 10001; it costs two key rotations. |

## Release and mode

This runbook is written for the live fleet as it is today: release
`train-a-r9`, key-file mode (`validator_keys.json` in each data directory), and
no validator block loop. Blocks come only from certified rounds started by
hand or by the wallet proxy. This assumes the deployed proxy: the wallet proxy
on `main` since #415 no longer routes a request to the validator whose turn it
is, and its pull request says not to deploy it for validators without the
block loop.

- **The commands need a newer release.** `train-a-r9` lacks:
  - `fastpay-committee-check`;
  - `fastpay-committee-prepare --verify-batch`;
  - `ratify-fastpay-committee-rules-v1-activation-height`;
  - the rules v1 themselves.

  All six must first run a release built from a `main` commit that includes
  them (Part A).
- **Signer mode (PR #364) is not supported by this runbook.** There,
  `validator_keys.json` is not in the data directory, and
  `transport-peer-certified-batch-round` has no signer option.
- **The validator loop (PR #374) is not supported by this runbook.** With it,
  the node's own loop also proposes at height H, so a hand-started round for H
  would collide with it.

## Operator shell (all parts)

Run from the operator machine that has root SSH to the six hosts. Hosts are in
validator order, the same list as `ops/sol-live/live.py`.

```bash
HOSTS=(64.176.220.75 95.179.184.122 66.42.48.39 149.28.63.106 95.179.179.206 45.32.110.170)
VALIDATORS=validator-0,validator-1,validator-2,validator-3,validator-4,validator-5
DIR() { echo /var/lib/postfiat/validator-$1; }
# Work files live outside the live data directory.
W=/var/tmp/fastpay-next-epoch
# Run a command as the postfiat user on host $1. The command goes on stdin,
# so quotes inside it survive. Variables expand on the operator machine.
pf() { ssh -o BatchMode=yes -o ConnectTimeout=10 root@${HOSTS[$1]} "runuser -u postfiat -- bash -s" <<< "$2"; }
# Copy a local file to host $1 as the postfiat user.
put() { ssh -o BatchMode=yes root@${HOSTS[$1]} "runuser -u postfiat -- bash -c 'mkdir -p -m 700 $W && cat > $2'" < "$3"; }
LOCAL=$HOME/fastpay-next-epoch-$(date -u +%Y%m%dT%H%M%SZ); mkdir -p $LOCAL
for i in 0 1 2 3 4 5; do pf $i "mkdir -p -m 700 $W"; done
```

Binary and topology of the running release, on each host:

```bash
for i in 0 1 2 3 4 5; do
  ssh -o BatchMode=yes root@${HOSTS[$i]} \
    "tr '\0' ' ' < /proc/\$(pgrep -f '^/opt/postfiat/releases/[^ ]+/postfiat-node transport-validator-serve ')/cmdline" \
    | grep -oE '^/opt/postfiat/releases/[^ ]+/postfiat-node|--topology [^ ]+'
done
```

**Must show:** the same binary and `--topology` path on all six. Set them:

```bash
NODE=/opt/postfiat/releases/<release>/postfiat-node
TOPO=/etc/postfiat/releases/<release>/topology.json
```

The fleet status line used below. It must print one line with count 6:

```bash
fleet() { for i in 0 1 2 3 4 5; do
  pf $i "$NODE rpc --method status --data-dir $(DIR $i)" | jq -r '.result | "\(.block_height) \(.block_tip_hash[0:16]) \(.state_root[0:16])"'
done | sort | uniq -c; }
```

## Part A. Release

Roll the release out with [the safe rollout runbook](safe-validator-rollout.md).
Then this must print `5` six times, one count per host for the five commands
this runbook needs:

```bash
for i in 0 1 2 3 4 5; do
  pf $i "$NODE help 2>&1 | grep -cE 'fastpay-committee-check|fastpay-committee-prepare .*--verify-batch|ratify-fastpay-committee-rules-v1-activation-height|fastpay-recovery-governance-bootstrap |governance-authorization-sign'"
done
```

## Part B. Activate the FastPay committee rules v1

The rules take effect at a height `HA` that you choose, strictly after the
block that carries the amendment. Every node must run the Part A release
before `HA`. Once scheduled, the rules cannot be postponed or switched off:
the earliest scheduled height wins.

**All six must sign this amendment.** The `ratify-*` command builds it with
every validator as a required signer, so one validator down blocks it. Once
the governance BFT-quorum change is active, five of six will do.

Note that today a single validator could schedule this height itself (issue
#382). Scheduling it earlier only switches on stricter rules, so that is not
harmful.

```bash
fleet                                     # one line, count 6; note the height
TIP=<height>; H=$((TIP + 1)); P=$((H % 6)); HA=$((H + 10)); echo "slot $H proposer validator-$P rules from $HA"
pf 0 "$NODE ratify-fastpay-committee-rules-v1-activation-height --data-dir $(DIR 0) --validators $VALIDATORS --height $HA --amendment-file $W/rules-amendment.json > /dev/null && cat $W/rules-amendment.json" > $LOCAL/rules-amendment.json
jq '{kind, value, quorum, support}' $LOCAL/rules-amendment.json
```

**Must show:** `kind` `fastpay_committee_rules_v1_activation_height`, `value` equal to `HA`.

Sign on every host, assemble, build the batch and submit on the proposer:

```bash
for i in 0 1 2 3 4 5; do
  put $i $W/rules-amendment.json $LOCAL/rules-amendment.json
  pf $i "$NODE governance-authorization-sign --data-dir $(DIR $i) --amendment-file $W/rules-amendment.json \
    --validator validator-$i --validator-key-file $(DIR $i)/validator_keys.json \
    --proposal-slot $H --expires-at-height $((H + 30)) --authorization-file $W/rules-auth-$i.json > /dev/null" \
    && echo "signed validator-$i" || echo "FAILED validator-$i"
  pf $i "cat $W/rules-auth-$i.json" > $LOCAL/rules-auth-$i.json
done
for i in 0 1 2 3 4 5; do put 0 $W/rules-auth-$i.json $LOCAL/rules-auth-$i.json; done
AUTHS=$(for i in 0 1 2 3 4 5; do printf '%s/rules-auth-%s.json,' $W $i; done | sed 's/,$//')
pf 0 "$NODE governance-amendment-assemble --data-dir $(DIR 0) --amendment-file $W/rules-amendment.json \
  --authorization-files $AUTHS --proposal-slot $H --output $W/rules-amendment.signed.json > /dev/null"
pf 0 "$NODE governance-batch --data-dir $(DIR 0) --amendment-file $W/rules-amendment.signed.json --batch-file $W/rules-batch.json > /dev/null"
pf 0 "cat $W/rules-batch.json" > $LOCAL/rules-batch.json
RTX=$(jq -r .amendment_id $LOCAL/rules-amendment.json); echo $RTX
fleet                                     # height must still be TIP
put $P $W/rules-batch.json $LOCAL/rules-batch.json
pf $P "$NODE transport-peer-certified-batch-round --data-dir $(DIR $P) --topology $TOPO \
  --batch-kind governance --batch-file $W/rules-batch.json \
  --key-file $(DIR $P)/validator_keys.json --proposal-key-file $(DIR $P)/validator_keys.json \
  --require-local-proposer --quorum-early-full-propagation --local-apply-before-certified-send \
  --artifact-dir $W/rules-round-$H --height $H --view 0 --timeout-ms 60000 \
  --send-retries 16 --retry-backoff-ms 250" > $LOCAL/rules-round.stdout 2> $LOCAL/rules-round.stderr
echo "round exit $?"
for i in 0 1 2 3 4 5; do pf $i "$NODE rpc --method tx --tx-id $RTX --data-dir $(DIR $i)" | jq -c '.result.receipt | {accepted, code}'; done
```

**Must show:** six `signed`, `round exit 0`, and six `{"accepted":true,...}`.
If the height moved before submission, start Part B again with a new slot.

## Part C (optional). A spare signer before height 10001

Epoch 1 lists validator-5's first key, `e85c2c259acdf11d…`. Epoch 2 lists its
current key, `f55c35faf47fa84b…`. A validator can sign for an epoch only while
its registry key equals its entry in that epoch. So:

- Rotating validator-5's registry key back to `e85c2c25…` before 10001 makes
  it an epoch-1 signer: six signers, one spare.
- It must then rotate to `f55c35fa…` again before 10001. Otherwise it cannot
  sign for epoch 2, and from 10001 the chain is back to five signers.

The registry rules allow rotating to any different key, including an earlier
one (`crates/consensus_cobalt/src/internal_validation.rs`, rotate-key check).
The in-process test `fastpay_rotating_a_key_back_restores_the_epoch_one_spare`
rotates a key away and back, and an epoch-1 payment then completes with one
validator off.

**Precondition: the first private key still exists on validator-5's host and
was never exposed.** A rotated-out key keeps counting toward epoch-1
certificates until height 10000 anyway. I did not find why validator-5 was
rotated at height 917.

Each rotation follows
[validator emergency key rotation](validator-emergency-key-rotation.md) with
`--operation rotate_key --subject-node-id validator-5`. Validator-5's
`validator_keys.json` must hold the key the registry names after each
rotation. Given the cost and the precondition, skip Part C unless a spare
before 10001 is essential. This was not run on the live chain.

## Part D. Install epoch 3

Epoch 3 starts at exactly 19991 and must be installed in a block at or below
19990. It can be installed any time before that.

### D1. Read the current state (read-only)

```bash
for i in 0 1 2 3 4 5; do
  echo "== validator-$i"
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-before-$i.json || true
  jq -c '{height, state, severity, epoch: .active.committee_epoch, eligible: .active.eligible_signers,
          stale: .active.stale_key_members, spare: .spare_signers, through: .orders_admitted_through_height,
          latest: .latest.committee_epoch, latest_through: .latest.new_orders_through_height,
          upcoming: [(.upcoming // [])[] | {committee_epoch, matches_validator_set, stalled}]}' $LOCAL/check-before-$i.json
done
```

The check exits non-zero unless the state is `ok`; that is expected before
10001.

**Must show, on all six:**

- below height 10001: `epoch` 1, `eligible` 5, `stale` `["validator-5"]`,
  `spare` 0, `upcoming` epoch 2 with `matches_validator_set` true and `stalled`
  false;
- from height 10001: `epoch` 2, `eligible` 6, `stale` `[]`, `spare` 1;
- `through` and `latest_through` 19990, `latest` 2;
- a height well below 19990. If it is close and Part B is not active, do Part B
  first, so that a miss is recoverable.

If `latest` is 3, epoch 3 is already installed; go to D7.

Compare epoch 2's keys with the registry, on validator-0:

```bash
pf 0 "$NODE rpc --method fastpay_recovery_committee --epoch 2 --data-dir $(DIR 0)" \
  | jq -r '.result.committee.validators[] | "\(.validator_id) \(.public_key_hex[0:16])"' > $LOCAL/epoch2-keys.txt
pf 0 "jq -r '.validators[] | \"\(.node_id) \(.public_key_hex[0:16])\"' $(DIR 0)/validator_registry.json" > $LOCAL/registry-keys.txt
diff $LOCAL/epoch2-keys.txt $LOCAL/registry-keys.txt && echo "epoch 2 matches the registry"
```

**Must show:** `epoch 2 matches the registry`. A difference means a key
changed after block 1123; epoch 3 will use the new key, and D2 lists it under
`replaced`.

### D2. Prepare epoch 3 (read-only) on every host

```bash
for i in 0 1 2 3 4 5; do
  pf $i "$NODE fastpay-committee-prepare --data-dir $(DIR $i) > $W/prepare.json && cat $W/prepare.json" > $LOCAL/prepare-$i.json
  jq -r '.record.registry_root' $LOCAL/prepare-$i.json
done | sort | uniq -c

jq '{tip: .chain_tip_height, installing: .installing_height, rules_v1: .committee_rules_v1_active,
     previous: .previous_committee, start: .earliest_valid_from_height, lapsed: .window_lapsed,
     replaced: .replaced_member_keys, size: .committee_size, quorum: .quorum, f: .fault_tolerance,
     schema: .record_schema, signers: .governance_signers_required, dry_run: .dry_run,
     from: .record.valid_from_height, through: .record.new_orders_through_height,
     members: [.record.validators[] | {id: .validator_id, key: .public_key_hex[0:16]}],
     after: .health_after_rotation.state}' $LOCAL/prepare-0.json
```

**Must show:**

- `6 <root>`: one registry root on all six.
- `previous.committee_epoch` 2, `previous.new_orders_through_height` 19990,
  `previous.record_schema` 2.
- `from` and `start` 19991, `lapsed` false, `through` 29980 (epoch 2's
  length). To choose another end, add `--new-orders-through H` to every
  `fastpay-committee-prepare` in Part D. The command refuses a window shorter
  than 1000 blocks; with the rules v1 active it also refuses one longer than
  1,000,000.
- `replaced` `[]` unless a key changed, `size` 6, `quorum` 5, `f` 1,
  `signers` 5, `schema` 2.
- `members` equal to `epoch2-keys.txt`.
- `dry_run` `fastpay_recovery_committee_rotated` and `after` `"ok"`.

Write the payload:

```bash
jq .payload $LOCAL/prepare-0.json > $LOCAL/payload.json
ROOT=$(jq -r .record.registry_root $LOCAL/prepare-0.json); echo $ROOT
put 0 $W/payload.json $LOCAL/payload.json
```

### D3. The unsigned amendment

`SIGNERS` are the validators that will sign. Use all six if all are up; five
is the minimum.

```bash
SIGNERS=0,1,2,3,4,5
SUPPORT=$(for i in ${SIGNERS//,/ }; do printf 'validator-%s,' $i; done | sed 's/,$//')
pf 0 "$NODE fastpay-recovery-governance-bootstrap --data-dir $(DIR 0) --validators $VALIDATORS --support $SUPPORT \
  --payload-file $W/payload.json --amendment-file $W/amendment.json --batch-file $W/batch-unsigned.json > /dev/null"
pf 0 "$NODE fastpay-committee-prepare --data-dir $(DIR 0) --verify-batch $W/batch-unsigned.json" | jq '.batch_verification'
pf 0 "cat $W/amendment.json" > $LOCAL/amendment.json
```

**Must show:** `payload_matches_prepared` true, `amendment_quorum` 5,
`signatures` 0, `signatures_required` 5, `dry_run`
`fastpay_recovery_committee_rotated`.

### D4. Fix the slot

```bash
fleet                                     # one line, count 6
TIP=<height>; H=$((TIP + 1)); P=$((H % 6)); echo "slot $H proposer validator-$P"
```

The proposer `P` must be one of the signers and up. If not, wait for the next
block and fix the slot again.

### D5. Sign

```bash
for i in ${SIGNERS//,/ }; do
  put $i $W/amendment.json $LOCAL/amendment.json
  pf $i "$NODE governance-authorization-sign --data-dir $(DIR $i) --amendment-file $W/amendment.json \
    --validator validator-$i --validator-key-file $(DIR $i)/validator_keys.json \
    --proposal-slot $H --expires-at-height $((H + 30)) --authorization-file $W/auth-$i.json > /dev/null" \
    && echo "signed validator-$i" || echo "FAILED validator-$i"
  pf $i "cat $W/auth-$i.json" > $LOCAL/auth-$i.json
done
```

**Must show:** `signed` for every signer. A refusal naming the registry means
that validator's key file is not its registered key; stop.

### D6. Assemble, verify, submit

```bash
for i in ${SIGNERS//,/ }; do put 0 $W/auth-$i.json $LOCAL/auth-$i.json; done
AUTHS=$(for i in ${SIGNERS//,/ }; do printf '%s/auth-%s.json,' $W $i; done | sed 's/,$//')
pf 0 "$NODE governance-amendment-assemble --data-dir $(DIR 0) --amendment-file $W/amendment.json \
  --authorization-files $AUTHS --proposal-slot $H --output $W/amendment-signed.json > /dev/null"
pf 0 "$NODE fastpay-recovery-governance-bootstrap-assemble --data-dir $(DIR 0) --payload-file $W/payload.json \
  --signed-amendment-file $W/amendment-signed.json --proposal-slot $H --batch-file $W/batch-signed.json > /dev/null"
pf 0 "$NODE fastpay-committee-prepare --data-dir $(DIR 0) --verify-batch $W/batch-signed.json --proposal-slot $H" \
  | jq '.batch_verification'
pf 0 "cat $W/batch-signed.json" > $LOCAL/batch-signed.json
TXID=$(pf 0 "jq -r .amendment_id $W/amendment-signed.json"); echo $TXID
```

**Must show:** `payload_matches_prepared` true, `signatures` equal to the
number of signers (at least 5), `signatures_required` 5, `signatures_checked`
true, `proposal_slot` `H`, and `dry_run` `fastpay_recovery_committee_rotated`.
`--verify-batch` refuses:

- a slot that is not the next block;
- an expired authorization;
- a duplicate amendment;
- any batch that breaks the rules v1, even before they are active.

Run `fleet` again: the height must still be `TIP`. If it moved, discard the
signatures and go back to D4. Then submit on the proposer:

```bash
put $P $W/batch-signed.json $LOCAL/batch-signed.json
pf $P "$NODE transport-peer-certified-batch-round --data-dir $(DIR $P) --topology $TOPO \
  --batch-kind governance --batch-file $W/batch-signed.json \
  --key-file $(DIR $P)/validator_keys.json --proposal-key-file $(DIR $P)/validator_keys.json \
  --require-local-proposer --quorum-early-full-propagation --local-apply-before-certified-send \
  --artifact-dir $W/round-$H --height $H --view 0 --timeout-ms 60000 \
  --send-retries 16 --retry-backoff-ms 250" > $LOCAL/round-$H.stdout 2> $LOCAL/round-$H.stderr
echo "round exit $?"; tail -c 600 $LOCAL/round-$H.stderr
```

**Must show:** `round exit 0`.

### D7. Confirm the install on all six

A committed block is not proof of success: a refused batch also commits. Check
the receipt.

```bash
for i in 0 1 2 3 4 5; do
  echo "== validator-$i"
  pf $i "$NODE rpc --method tx --tx-id $TXID --data-dir $(DIR $i)" | jq -c '.result.receipt | {accepted, code}'
  pf $i "$NODE rpc --method fastpay_recovery_committee --epoch 3 --data-dir $(DIR $i)" \
    | jq -c '.result | {active, epoch: .committee.committee_epoch, from: .committee.valid_from_height, quorum: .committee.quorum, root: .committee.registry_root}'
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-installed-$i.json || true
  jq -c '{state, severity, through: .orders_admitted_through_height, upcoming: [(.upcoming // [])[] | {committee_epoch, matches_validator_set, stalled}]}' $LOCAL/check-installed-$i.json
done
fleet
```

**Must show, on all six:**

- `{"accepted":true,"code":"fastpay_recovery_committee_rotated"}`
- `"active":false`, `"epoch":3`, `"from":19991`, `"quorum":5`, `root` equal to `$ROOT`
- `through` 29980 (or your end), and `upcoming` listing epoch 3 with
  `matches_validator_set` true and `stalled` false
- `fleet`: one line, count 6, at height `H` or above.

## At height 10001: confirm the spare signer

Nothing to install: epoch 2 takes over by itself.

1. **The check.** On every host,
   `$NODE fastpay-committee-check --data-dir $(DIR $i)` must exit 0 and show
   `state` `ok`, `active.committee_epoch` 2, `active.eligible_signers` 6,
   `spare_signers` 1. Before epoch 3 is installed, a later run shows an
   expiry warning as 19990 approaches; that is the reminder for Part D.
2. **Wallets.** A wallet that pins the committee must take the epoch-2 pin:
   [Web wallet, FastPay Committee Pin](../wallets/web-wallet.md#fastpay-committee-pin).
3. **Payments with any one validator off.** Do this once per validator, one at
   a time:
   - Stop only that validator's RPC unit, which serves FastPay signing.
   - Do not stop `transport-validator-serve`: with today's code, one validator
     down stops blocks.
   - While the RPC unit is down, the wallet proxy cannot route a block to that
     validator when it is proposer, so keep the window to one payment.

   ```bash
   for i in 0 1 2 3 4 5; do ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl list-units --no-legend 'postfiat*' | grep -i rpc"; done
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl stop $RPC_UNIT; systemctl is-active $RPC_UNIT || true"
   ```

   The payment itself uses the operator wallet tool `pft`. It is **not in this
   repository**; it is the wallet host's tool, also used in
   [FastPay recovery](fastpay-committee-recovery.md#client-recovery).
   Run `pft fastpay send SENDER --to RECIPIENT --amount 1000 --operation-id ID`,
   then `pft op status ID`.

   ```bash
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl start $RPC_UNIT && sleep 3 && systemctl is-active $RPC_UNIT"
   ```

   **Must show:**
   - `inactive` after the stop;
   - the payment completes with five signed apply acknowledgements, a spent
     input and the exact recipient output;
   - `active` after the restart;
   - step 1's check `ok` on all six before the next validator.

   Pass means six payments, one with each validator's RPC unit stopped, all
   complete.

## If something goes wrong

- **Before D6's submit:** nothing is on chain. Delete `$W` on the hosts and
  start again.
- **The round fails, or the receipt is not accepted:** read the receipt's
  `code`. A refused batch changes nothing. Fix the cause and start again from
  D4 with a new slot.
- **A wrong epoch 3 was accepted:** it cannot be removed. It governs its whole
  window, 19991 through its last order height, and only epoch 4, starting one
  block after that, replaces it. The prepare and verify checks exist to stop
  this before signing.
- **Block 19990 passed without epoch 3:**
  - Without the rules v1, nothing can be installed: owned-lane funds are frozen
    until a protocol change. Stop wallet deposits into the owned lane.
  - With the rules v1, run Part D again. `fastpay-committee-prepare` then shows
    `lapsed` true and `from` one block after the installing block.

## Checked against the snapshot

The table at the top was read from the public read server at height 2130
(`fastpay_recovery_committee` for epochs 1, 2 and 3; block 1123's header shows a
governance batch). It was cross-checked by importing the public signed
snapshot with a release build of this change (`scripts/release-replay-check`)
and reading the imported store. The results are in pull request #365.
