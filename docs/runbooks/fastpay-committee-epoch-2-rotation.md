# FastPay committee epoch 2 on postfiat-wan-devnet-2

This runbook installs FastPay committee epoch 2: the same six validators as
epoch 1, each with its current registry key. It puts validator-5's rotated key
(`f55c35faf47fa84b…`) in place of its old key (`e85c2c259acdf11d…`).

## Read this first: block 10000

- **Epoch 1 admits orders through height 10000.** Epoch 2 can start only at
  exactly 10001, in a block below 10001
  (`execute_fastpay_recovery_governance_update_v1`,
  `crates/execution/src/owned_transfer_recovery.rs`).
- **If epoch 2 is not installed by block 10000, today's code can never install
  another committee.** The required start (10001) is then at or below the
  installing block, and every later rotation is refused. Signers refuse every
  new order (`active_fastpay_recovery_committee`,
  `crates/node/src/fastpay_recovery_node.rs`). The only way out of the owned
  lane is a certified v3 unwrap, which needs an active committee. So owned-lane
  balances are frozen until a protocol change.
- **Deposits keep flowing into the dead lane.** Today's `apply_owned_deposit`
  does not check for a committee, so users can still wrap funds after 10000.
- **The FastPay committee rules v1 (Part B) remove both traps.** Once active, a
  committee can be installed after a lapsed window, starting one block after
  its installing block, and owned deposits are refused while no committee
  admits orders now or later. They also close the hole below.
- **Today one validator can install a whole committee.** The protocol only
  checks that the install amendment meets the quorum the amendment itself
  declares, and that can be 1. It never compares member keys with the
  registry. A batch with quorum 1, signed by validator-0 alone and listing keys
  validator-0 made, is accepted (test
  `fastpay_rules_v1_refuse_minority_or_foreign_committee_installs`). The tool
  builds amendments that need 5 of 6, but nothing enforces that before the
  rules v1. With them, an install needs at least 5 of the 6 active validators,
  member keys equal to the registry, quorum 5 of 6, and at least 4 members.
- **Epoch 2 takes over at height 10001, not when installed.** Until then epoch 1
  stays in force, and validators 0 to 4 must all stay up for FastPay. Part C is
  the only way to get a spare signer before 10001.

## What the live chain must do, and by when

| Step | By | Why |
| --- | --- | --- |
| Part A: all six run a release with this change | before Part B's activation height | The rules v1 and the new commands exist only there. A node without them would disagree with the others on a refused deposit or install. |
| Part B: activate the rules v1 | strongly recommended, before Part D | Closes the one-validator install and makes a missed block 10000 recoverable. |
| Part D: install epoch 2 | **by block 10000**, with margin | Without the rules v1, missing it freezes the owned lane. |
| Part C: rotate validator-5 back | optional | A spare signer before 10001; see its precondition. |

## Release and mode

This runbook is written for the live fleet as it is today: release
`train-a-r9`, key-file mode (`validator_keys.json` in each data directory), and
no validator block loop (blocks come only from certified rounds started by
hand or by the wallet proxy).

- **The commands need a newer release.** `train-a-r9` does not have
  `fastpay-committee-check`, `fastpay-committee-prepare --verify-batch`,
  `ratify-fastpay-committee-rules-v1-activation-height` or the rules v1. All
  six must first run a release built from a `main` commit that includes them
  (Part A).
- **Signer mode (PR #364) is not supported by this runbook.** There,
  `validator_keys.json` is not in the data directory, and
  `transport-peer-certified-batch-round` has no signer option, so steps D5 and
  D6 cannot run as written.
- **The validator loop (PR #374) is not supported by this runbook.** With it,
  the node's own loop also proposes at height H, so a hand-started round for H
  would collide with it.
- Do not run this runbook on a fleet in either mode. Both PRs were open, not
  merged, when this was written.

## Operator shell (all parts)

Run from the operator machine that has root SSH to the six hosts. Hosts are in
validator order, the same list as `ops/sol-live/live.py`.

```bash
HOSTS=(64.176.220.75 95.179.184.122 66.42.48.39 149.28.63.106 95.179.179.206 45.32.110.170)
VALIDATORS=validator-0,validator-1,validator-2,validator-3,validator-4,validator-5
DIR() { echo /var/lib/postfiat/validator-$1; }
# Work files live outside the live data directory.
W=/var/tmp/fastpay-epoch2
# Run a command as the postfiat user on host $1. The command goes on stdin,
# so quotes inside it survive. Variables expand on the operator machine.
pf() { ssh -o BatchMode=yes -o ConnectTimeout=10 root@${HOSTS[$1]} "runuser -u postfiat -- bash -s" <<< "$2"; }
# Copy a local file to host $1 as the postfiat user.
put() { ssh -o BatchMode=yes root@${HOSTS[$1]} "runuser -u postfiat -- bash -c 'mkdir -p -m 700 $W && cat > $2'" < "$3"; }
LOCAL=$HOME/fastpay-epoch2-$(date -u +%Y%m%dT%H%M%SZ); mkdir -p $LOCAL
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
Then this must print `5` six times (the five commands this runbook needs):

```bash
for i in 0 1 2 3 4 5; do
  pf $i "$NODE help 2>&1 | grep -cE 'fastpay-committee-check|fastpay-committee-prepare .*--verify-batch|ratify-fastpay-committee-rules-v1-activation-height|fastpay-recovery-governance-bootstrap |governance-authorization-sign'"
done
```

## Part B. Activate the FastPay committee rules v1

The rules take effect at a height `HA` that you choose, strictly after the
block that carries the amendment. Every node must run the Part A release
before `HA`. Pick `HA` a few blocks after the expected amendment block. Once
scheduled, the rules cannot be postponed or switched off: the earliest
unpaused height wins.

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

Epoch 1 still lists validator-5's first key, `e85c2c259acdf11d…`. If
validator-5's registry key is rotated back to that key, validator-5 can sign
epoch-1 orders again: six signers, quorum 5, one spare. The registry rules
allow rotating to any different key (`crates/consensus_cobalt/src/internal_validation.rs`,
rotate-key check). The in-process test
`fastpay_rotating_a_key_back_restores_the_epoch_one_spare` rotates
validator-5 away and back. The rotation is accepted, validator-5 is eligible
again, and an epoch-1 payment completes with validator-0 off.

**Precondition: the first private key still exists on validator-5's host and
was never exposed.** If validator-5 was rotated because that key was lost or
exposed, do not do this. Note that a rotated-out key keeps counting toward
epoch-1 certificates until height 10000 anyway: if the old key was exposed,
whoever holds it can already contribute an epoch-1 vote. I did not find the
reason for the rotation at height 917.

The rotation itself follows
[validator emergency key rotation](validator-emergency-key-rotation.md) with
`--operation rotate_key --subject-node-id validator-5`, the current record
(`f55c35fa…`) as `--previous-record-file`, and a record with the first key as
`--new-record-file`. Validator-5's `validator_keys.json` must then hold the
first key again. After it activates, the Part D step D1 check must show
epoch 1 with `eligible_signers` 6 and `spare_signers` 1.

**If you do Part C, epoch 2 in Part D lists validator-5's first key**, because
the prepare command uses current registry keys. Validator-5 then stays on its
first key for epoch 2 too, or it rotates again and epoch 3 follows.

This was not run on the live chain.

## Part D. Install epoch 2

### D1. Read the current state (read-only)

```bash
MARGIN=500                       # blocks of margin before 10000; an operator choice
for i in 0 1 2 3 4 5; do
  echo "== validator-$i"
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-before-$i.json || true
  jq -c '{height, state, severity, epoch: .active.committee_epoch, size: .active.size, quorum: .active.quorum,
          eligible: .active.eligible_signers, stale: .active.stale_key_members, spare: .spare_signers,
          through: .orders_admitted_through_height, upcoming: [(.upcoming // [])[].committee_epoch]}' $LOCAL/check-before-$i.json
done
```

The check exits non-zero unless the state is `ok`; that is expected here.

**Must show, on all six:**

- `epoch` 1, `size` 6, `quorum` 5, `eligible` 5, `stale` `["validator-5"]`,
  `spare` 0, `through` 10000, `upcoming` `[]`. With Part C done: `eligible` 6,
  `stale` `[]`, `spare` 1.
- `height` at most `10000 - MARGIN`. If it is higher and Part B is not active,
  stop and do Part B first, so that a miss is recoverable.

Compare the committee keys with the registry, on validator-0:

```bash
pf 0 "$NODE rpc --method fastpay_recovery_committee --epoch 1 --data-dir $(DIR 0)" \
  | jq -r '.result.committee.validators[] | "\(.validator_id) \(.public_key_hex[0:16])"' > $LOCAL/epoch1-keys.txt
pf 0 "jq -r '.validators[] | \"\(.node_id) \(.public_key_hex[0:16])\"' $(DIR 0)/validator_registry.json" > $LOCAL/registry-keys.txt
diff $LOCAL/epoch1-keys.txt $LOCAL/registry-keys.txt
```

**Must show:** one difference only, validator-5: `e85c2c259acdf11d` in epoch 1
and `f55c35faf47fa84b` in the registry. Validators 0 to 4 must be identical.
With Part C done: no difference.

### D2. Prepare epoch 2 (read-only) on every host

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
- `previous.committee_epoch` 1, `previous.new_orders_through_height` 10000,
  `previous.record_schema` 1.
- `from` and `start` 10001, `lapsed` false, `through` 19990 (epoch 1's length).
  To choose another end, add `--new-orders-through H` to every
  `fastpay-committee-prepare` in Part D. The command refuses a window shorter
  than 1000 blocks.
- `replaced` `["validator-5"]` (empty with Part C), `size` 6, `quorum` 5,
  `f` 1, `signers` 5, `schema` 2.
- `members`: validator-5 `f55c35faf47fa84b` (with Part C, `e85c2c259acdf11d`),
  validators 0 to 4 as in `epoch1-keys.txt`.
- `dry_run` `fastpay_recovery_committee_rotated` and `after` `"ok"`.

**The schema pre-check is the dry run.** Epoch 1 is a schema-1 record
(`deployments/combined-release-20260915/fastpay-root-comparison.json`); epoch
2 is built as schema 2. Installing a schema-2 record re-encodes every stored
FastPay reveal and version fence, and fails if any cannot be encoded. The dry
run executes that install against the node's ledger. If the command refuses
with an encoding error, run every Part D prepare with `--commitment-version 1`
added. That builds a schema-1 epoch 2, which needs no re-encoding. Check that
`schema` is then 1 and `dry_run` passes. Report the failure either way.

Write the payload:

```bash
jq .payload $LOCAL/prepare-0.json > $LOCAL/payload.json
ROOT=$(jq -r .record.registry_root $LOCAL/prepare-0.json); echo $ROOT
put 0 $W/payload.json $LOCAL/payload.json
```

### D3. The unsigned amendment

`SIGNERS` are the validators that will sign. Use all six if all are up. If one
is down, list the other five: five is the minimum.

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

**Must show:** `signed` for every signer. A refusal naming the registry on
validator-5 means its key file is not its registered key; stop.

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
`--verify-batch` refuses a slot that is not the next block, an expired
authorization, a duplicate amendment, and any batch that breaks the rules v1,
even before they are active.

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
  pf $i "$NODE rpc --method fastpay_recovery_committee --epoch 2 --data-dir $(DIR $i)" \
    | jq -c '.result | {active, epoch: .committee.committee_epoch, from: .committee.valid_from_height, quorum: .committee.quorum, root: .committee.registry_root}'
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-installed-$i.json || true
  jq -c '{state, severity, through: .orders_admitted_through_height, upcoming: [(.upcoming // [])[] | {committee_epoch, matches_validator_set, stalled}]}' $LOCAL/check-installed-$i.json
done
fleet
```

**Must show, on all six:**

- `{"accepted":true,"code":"fastpay_recovery_committee_rotated"}`
- `"active":false`, `"epoch":2`, `"from":10001`, `"quorum":5`, `root` equal to `$ROOT`
- `through` 19990 (or your end) and `upcoming` with epoch 2,
  `matches_validator_set` true, `stalled` false
- `fleet`: one line, count 6, at height `H` or above.

Until height 10001, `state` stays `drift` and `severity` `critical`: epoch 1 still
has no spare signer (with Part C done, `ok`).

### D8. At height 10001 and after

1. **The check.** On every host,
   `$NODE fastpay-committee-check --data-dir $(DIR $i)` must exit 0 and show
   `state` `ok`, `active.committee_epoch` 2, `active.eligible_signers` 6,
   `spare_signers` 1.
2. **Wallets.** A wallet that pins the committee must take the epoch-2 pin:
   [Web wallet, FastPay Committee Pin](../wallets/web-wallet.md#fastpay-committee-pin).
3. **Payments with any one validator off.** Do this once per validator, one at
   a time. Stop only that validator's RPC unit, which serves FastPay signing.
   Do not stop `transport-validator-serve`: with today's code one validator
   down stops blocks. While the RPC unit is down, the wallet proxy cannot route
   a block to that validator when it is proposer, so keep the window to one
   payment.

   ```bash
   for i in 0 1 2 3 4 5; do ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl list-units --no-legend 'postfiat*' | grep -i rpc"; done
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl stop $RPC_UNIT; systemctl is-active $RPC_UNIT || true"
   ```

   The payment itself uses the operator wallet tool `pft`, which is **not in
   this repository** (it is the wallet host's tool, also used in
   [FastPay recovery](fastpay-committee-recovery.md#client-recovery)):
   `pft fastpay send SENDER --to RECIPIENT --amount 1000 --operation-id ID`,
   then `pft op status ID`.

   ```bash
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl start $RPC_UNIT && sleep 3 && systemctl is-active $RPC_UNIT"
   ```

   **Must show:** `inactive` after the stop; the payment completes with five
   signed apply acknowledgements, a spent input and the exact recipient
   output; `active` after the restart; step 1's check `ok` on all six before
   the next validator. Pass means six payments, one with each validator's
   RPC unit stopped, all complete.

## If something goes wrong

- **Before D6's submit:** nothing is on chain. Delete `$W` on the hosts and
  start again.
- **The round fails, or the receipt is not accepted:** read the receipt's
  `code`. A refused batch changes nothing. Fix the cause and start again from
  D4 with a new slot.
- **A wrong epoch 2 was accepted:** it cannot be removed, and it governs its
  whole window, 10001 through its last order height. Only epoch 3, starting one
  block after that, replaces it. The prepare and verify checks exist to stop
  this before signing.
- **Block 10000 passed without epoch 2:**
  - Without the rules v1, nothing can be installed: owned-lane funds are frozen
    until a protocol change. Stop wallet deposits into the owned lane.
  - With the rules v1, run Part D again. `fastpay-committee-prepare` then shows
    `lapsed` true and `from` one block after the installing block.
