# FastPay committee epoch 2: add validator-5's rotated key

This runbook installs FastPay committee epoch 2 on `postfiat-wan-devnet-2`. Epoch 2
has the same six validators as epoch 1, each with its current registry key. It
puts validator-5's rotated key (`f55c35faf47fa84b…`) in place of its old key
(`e85c2c259acdf11d…`).

## What changes, and when

- **Today.** Epoch 1 has six members and needs five signatures. Validator-5's
  entry still holds its old key, so only validators 0 to 4 can sign. If any one
  of them is off, fast payments stop.
- **After this runbook.** Epoch 2 is installed now. It takes over at height
  **10001**, not at the block that installs it. A rotation must start exactly one
  block after the previous epoch's last order height. Epoch 1's last order
  height is 10000 (`crates/execution/src/owned_transfer_recovery.rs`,
  `execute_fastpay_recovery_governance_update_v1`).
- **From height 10001.** Five of six signatures are still needed, but any
  five will do. Any one validator can be off.
- **Until height 10001,** nothing changes for payments. Validators 0 to 4 must
  all stay up for FastPay.
- **If epoch 2 is not installed by block 10000,** FastPay accepts no new orders
  from height 10001.
- **All six validators must sign the install.** The FastPay governance amendment
  is unanimous (`crates/node/src/governance.rs`,
  `unsigned_fastpay_recovery_governance_batch`). If one validator is down, wait
  until it is back.

Nothing here touches balances, blocks, or the consensus validator set.

## Before you start

1. **Quiet chain.** Steps 4 to 6 sign for one block height. If any other
   transaction makes a block in between, start again from step 4. Pause other
   operator traffic for that window.

2. **Operator shell.** Run everything below from the operator machine that has
   root SSH to the six hosts. Hosts are in validator order, the same list as
   `ops/sol-live/live.py`.

   ```bash
   HOSTS=(64.176.220.75 95.179.184.122 66.42.48.39 149.28.63.106 95.179.179.206 45.32.110.170)
   VALIDATORS=validator-0,validator-1,validator-2,validator-3,validator-4,validator-5
   DIR() { echo /var/lib/postfiat/validator-$1; }
   W() { echo /var/lib/postfiat/validator-$1/fastpay-epoch2; }
   # Run a command as the postfiat user on host $1. The command goes on stdin,
   # so quotes inside it survive. Variables expand on the operator machine.
   pf() { ssh -o BatchMode=yes -o ConnectTimeout=10 root@${HOSTS[$1]} "runuser -u postfiat -- bash -s" <<< "$2"; }
   LOCAL=$HOME/fastpay-epoch2-$(date -u +%Y%m%dT%H%M%SZ); mkdir -p $LOCAL
   ```

3. **Binary and topology of the running release.** Run on each host.

   ```bash
   for i in 0 1 2 3 4 5; do
     ssh -o BatchMode=yes root@${HOSTS[$i]} \
       "tr '\0' ' ' < /proc/\$(pgrep -f '^/opt/postfiat/releases/[^ ]+/postfiat-node transport-validator-serve ')/cmdline" \
       | grep -oE '^/opt/postfiat/releases/[^ ]+/postfiat-node|--topology [^ ]+'
   done
   ```

   **Must show:** the same binary path and the same `--topology` path on all six.
   Set them:

   ```bash
   NODE=/opt/postfiat/releases/<release>/postfiat-node
   TOPO=/etc/postfiat/releases/<release>/topology.json
   ```

4. **Release.** All six validators must run a release built from a `main` commit
   that contains `fastpay-committee-check` and `fastpay-committee-prepare
   --verify-batch`. This must print `2` six times:

   ```bash
   for i in 0 1 2 3 4 5; do
     pf $i "$NODE help 2>&1 | grep -cE 'fastpay-committee-(check|prepare .*--verify-batch)'"
   done
   ```

## Step 1. Read the current state (read-only)

```bash
for i in 0 1 2 3 4 5; do
  echo "== validator-$i"
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-before-$i.json || true
  jq -c '{height, state, epoch: .active.committee_epoch, size: .active.size, quorum: .active.quorum,
          eligible: .active.eligible_signers, stale: .active.stale_key_members, spare: .spare_signers,
          latest: .latest.committee_epoch, through: .latest.new_orders_through_height}' $LOCAL/check-before-$i.json
  pf $i "jq -r '.validators[] | select(.node_id==\"validator-5\") | .public_key_hex[0:16]' $(DIR $i)/validator_registry.json"
done
```

The check exits non-zero while the committee differs from the validator set.
That is expected here, hence `|| true`.

**Must show, on all six:**

- `"state":"drift"`, `"epoch":1`, `"size":6`, `"quorum":5`, `"eligible":5`
- `"stale":["validator-5"]`, `"spare":0`
- `"latest":1`, `"through":10000`, and `height` below 10000
- validator-5's registered key `f55c35faf47fa84b`

Stop if any host differs. If `latest` is already 2, epoch 2 is installed; go to
step 7.

## Step 2. Prepare epoch 2 (read-only)

Prepare on every host. Each host derives the record from its own state, so all
six must agree.

```bash
for i in 0 1 2 3 4 5; do
  pf $i "mkdir -p $(W $i) && $NODE fastpay-committee-prepare --data-dir $(DIR $i) > $(W $i)/prepare.json"
  pf $i "cat $(W $i)/prepare.json" > $LOCAL/prepare-$i.json
  jq -r '.record.registry_root' $LOCAL/prepare-$i.json
done | sort | uniq -c

jq '{tip: .chain_tip_height, previous: .previous_committee, start: .earliest_valid_from_height,
     replaced: .replaced_member_keys, size: .committee_size, quorum: .quorum, f: .fault_tolerance,
     signers: .governance_signers_required, epoch: .record.committee_epoch,
     from: .record.valid_from_height, through: .record.new_orders_through_height,
     root: .record.registry_root,
     members: [.record.validators[] | {id: .validator_id, key: .public_key_hex[0:16]}],
     after: .health_after_rotation.state, after_spare: .health_after_rotation.spare_signers}' \
  $LOCAL/prepare-0.json
```

**Must show:**

- `6 <root>`: one registry root, the same on all six.
- `previous.committee_epoch` 1 and `previous.new_orders_through_height` 10000.
- `epoch` 2, `start` and `from` 10001. `through` is 10001 plus epoch 1's
  length. Pass `--new-orders-through H` to every `fastpay-committee-prepare` in
  this runbook if you want a different end.
- `replaced` `["validator-5"]`, `size` 6, `quorum` 5, `f` 1, `signers` 6.
- `members`: validator-5 with key `f55c35faf47fa84b`. Validators 0 to 4 with the
  same keys as in epoch 1 (`rpc --method fastpay_recovery_committee --epoch 1`).
- `after` `"ok"` and `after_spare` 1.

The command refuses, and prints why, if the window is closed (tip at or above
10000), if a key is not the current registry key, or if the quorum differs from
the validator set's quorum.

Write the payload on validator-0:

```bash
pf 0 "jq .payload $(W 0)/prepare.json > $(W 0)/payload.json"
ROOT=$(jq -r .record.registry_root $LOCAL/prepare-0.json); echo $ROOT
```

## Step 3. Build the unsigned amendment and check it

```bash
pf 0 "$NODE fastpay-recovery-governance-bootstrap --data-dir $(DIR 0) --validators $VALIDATORS \
  --payload-file $(W 0)/payload.json --amendment-file $(W 0)/amendment.json \
  --batch-file $(W 0)/batch-unsigned.json > /dev/null"
pf 0 "$NODE fastpay-committee-prepare --data-dir $(DIR 0) --verify-batch $(W 0)/batch-unsigned.json" \
  | jq '.batch_verification'
pf 0 "cat $(W 0)/amendment.json" > $LOCAL/amendment.json
```

**Must show:** `"payload_matches_prepared": true`, `"signatures": 0`,
`"signatures_required": 6`, `"dry_run": "CommitteeRotated"`.

## Step 4. Fix the proposal slot

```bash
for i in 0 1 2 3 4 5; do
  pf $i "$NODE rpc --method status --data-dir $(DIR $i)" | jq -r '.result | "\(.block_height) \(.block_tip_hash[0:16]) \(.state_root[0:16])"'
done | sort | uniq -c
```

**Must show:** one line with count 6. Then set the slot and the proposer:

```bash
TIP=<block_height from that line>
H=$((TIP + 1)); P=$((H % 6)); echo "slot $H proposer validator-$P"
```

## Step 5. All six sign

Each host signs with its own `validator_keys.json`. Validator-5's file holds its
rotated key.

```bash
for i in 0 1 2 3 4 5; do
  pf $i "mkdir -p $(W $i)"
  ssh -o BatchMode=yes root@${HOSTS[$i]} "runuser -u postfiat -- tee $(W $i)/amendment.json > /dev/null" < $LOCAL/amendment.json
  pf $i "$NODE governance-authorization-sign --data-dir $(DIR $i) --amendment-file $(W $i)/amendment.json \
    --validator validator-$i --validator-key-file $(DIR $i)/validator_keys.json \
    --proposal-slot $H --expires-at-height $((H + 30)) --authorization-file $(W $i)/auth-$i.json > /dev/null" \
    && echo "signed validator-$i" || echo "FAILED validator-$i"
  pf $i "cat $(W $i)/auth-$i.json" > $LOCAL/auth-$i.json
done
```

**Must show:** `signed validator-0` through `signed validator-5`. If validator-5
fails with a message about the registry, its key file is not the rotated key;
stop.

## Step 6. Assemble, verify, submit

```bash
for i in 0 1 2 3 4 5; do
  ssh -o BatchMode=yes root@${HOSTS[0]} "runuser -u postfiat -- tee $(W 0)/auth-$i.json > /dev/null" < $LOCAL/auth-$i.json
done
AUTHS=$(for i in 0 1 2 3 4 5; do printf '%s/auth-%s.json,' $(W 0) $i; done | sed 's/,$//')
pf 0 "$NODE governance-amendment-assemble --data-dir $(DIR 0) --amendment-file $(W 0)/amendment.json \
  --authorization-files $AUTHS --proposal-slot $H --output $(W 0)/amendment-signed.json > /dev/null"
pf 0 "$NODE fastpay-recovery-governance-bootstrap-assemble --data-dir $(DIR 0) --payload-file $(W 0)/payload.json \
  --signed-amendment-file $(W 0)/amendment-signed.json --proposal-slot $H --batch-file $(W 0)/batch-signed.json > /dev/null"
pf 0 "$NODE fastpay-committee-prepare --data-dir $(DIR 0) --verify-batch $(W 0)/batch-signed.json --proposal-slot $H" \
  | jq '.batch_verification'
pf 0 "cat $(W 0)/batch-signed.json" > $LOCAL/batch-signed.json
TXID=$(pf 0 "jq -r .amendment_id $(W 0)/amendment-signed.json"); echo $TXID
```

**Must show:** `"payload_matches_prepared": true`, `"signatures": 6`,
`"signatures_required": 6`, `"signatures_checked": true`,
`"proposal_slot": <H>`, `"dry_run": "CommitteeRotated"`.

Repeat step 4's status loop. The height must still be `TIP`. If it moved,
discard the signatures and go back to step 4.

Submit on the proposer for slot `H`:

```bash
ssh -o BatchMode=yes root@${HOSTS[$P]} "runuser -u postfiat -- bash -c 'mkdir -p $(W $P) && tee $(W $P)/batch-signed.json > /dev/null'" < $LOCAL/batch-signed.json
pf $P "$NODE transport-peer-certified-batch-round --data-dir $(DIR $P) --topology $TOPO \
  --batch-kind governance --batch-file $(W $P)/batch-signed.json \
  --key-file $(DIR $P)/validator_keys.json --proposal-key-file $(DIR $P)/validator_keys.json \
  --require-local-proposer --quorum-early-full-propagation --local-apply-before-certified-send \
  --artifact-dir $(W $P)/round-$H --height $H --view 0 --timeout-ms 60000 \
  --send-retries 16 --retry-backoff-ms 250" > $LOCAL/round-$H.stdout 2> $LOCAL/round-$H.stderr
echo "round exit $?"; tail -c 600 $LOCAL/round-$H.stderr
```

**Must show:** `round exit 0`.

## Step 7. Confirm the install on all six

A committed block is not proof of success: a refused batch also commits. Check
the receipt.

```bash
for i in 0 1 2 3 4 5; do
  echo "== validator-$i"
  pf $i "$NODE rpc --method tx --tx-id $TXID --data-dir $(DIR $i)" | jq -c '.result.receipt | {accepted, code}'
  pf $i "$NODE rpc --method fastpay_recovery_committee --epoch 2 --data-dir $(DIR $i)" \
    | jq -c '.result | {active, epoch: .committee.committee_epoch, from: .committee.valid_from_height, quorum: .committee.quorum, root: .committee.registry_root}'
  pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" > $LOCAL/check-installed-$i.json || true
  jq -c '{state, active: .active.committee_epoch, latest: .latest.committee_epoch, matches: .latest.matches_validator_set, warning}' $LOCAL/check-installed-$i.json
done
```

**Must show, on all six:**

- `{"accepted":true,"code":"fastpay_recovery_committee_rotated"}`
- `"active":false`, `"epoch":2`, `"from":10001`, `"quorum":5`, and `"root"` equal to `$ROOT`
- `"state":"drift"`, `"active":1`, `"latest":2`, `"matches":true`, and a warning
  ending `Epoch 2 matches the validator set and admits orders from height 10001.`

Also repeat step 4's status loop: one line with count 6, at height `H` or above.

`top` keeps showing `FASTPAY_COMMITTEE_DRIFT` as critical until height 10001,
because epoch 1 still has no spare signer.

## Step 8. At height 10001 and after

1. **The check is clean.**

   ```bash
   for i in 0 1 2 3 4 5; do
     pf $i "$NODE fastpay-committee-check --data-dir $(DIR $i)" \
       | jq -c '{height, state, epoch: .active.committee_epoch, eligible: .active.eligible_signers, quorum: .active.quorum, spare: .spare_signers}'
   done
   ```

   **Must show, on all six:** height 10001 or above, `"state":"ok"`,
   `"epoch":2`, `"eligible":6`, `"quorum":5`, `"spare":1`. The command exits 0.

2. **Re-pin wallets.** A wallet that pins the committee must take the epoch-2
   pin. See [Web wallet, FastPay Committee Pin](../wallets/web-wallet.md#fastpay-committee-pin)
   (`fastpay-admission-export`). The wallet proxy and the Rust SDK read the
   committee from `owned_recovery_capabilities` and need no change.

3. **Payments with any one validator off.** Do this once per validator, one at
   a time. Stop only that validator's RPC unit, which serves FastPay signing.
   Do **not** stop `transport-validator-serve`: with today's code, one validator
   down stops blocks (section 1 of the scaling plan). While the RPC unit is down,
   the proxy cannot route a block to that validator when it is proposer. Keep the
   window to one payment.

   Find the RPC unit name on each host once:

   ```bash
   for i in 0 1 2 3 4 5; do ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl list-units --no-legend 'postfiat*' | grep -i rpc"; done
   ```

   Then, for validator `i` and its unit `RPC_UNIT`:

   ```bash
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl stop $RPC_UNIT && systemctl is-active $RPC_UNIT || true"
   # on the wallet host:
   pft fastpay send SENDER --to RECIPIENT --amount 1000 --operation-id fp-epoch2-off-v$i-$(date +%s)
   pft op status <that operation id>
   ssh -o BatchMode=yes root@${HOSTS[$i]} "systemctl start $RPC_UNIT && sleep 3 && systemctl is-active $RPC_UNIT"
   ```

   **Must show:** `inactive` after the stop. The payment completes with five
   signed apply acknowledgements, a spent input and the exact recipient output.
   `active` after the restart. Before the next validator, run the step 8.1 loop.
   It must show `"state":"ok"` on all six.

   Pass means: six payments, one with each validator's RPC unit stopped, all
   complete.

## If something goes wrong

- **Before step 6's submit:** nothing is on chain. Delete the
  `fastpay-epoch2` folders and start again.
- **The round fails or the receipt is not accepted:** read the receipt's
  `code`. Fix the cause and start again from step 4 with a new slot. A refused
  batch changes nothing.
- **After an accepted install:** epoch 2 cannot be removed. A wrong epoch 2 can
  only be followed by epoch 3, starting one block after epoch 2's last order
  height. The prepare and verify checks exist to stop a wrong record before
  signing.
- **A validator stays down at step 8.3:** start its RPC unit. FastPay still
  works on the other five.

## What this does not fix

- Epoch 2 is a fixed list like epoch 1. A later key rotation or validator-set
  change needs the same steps again. `status`, `top` and
  `fastpay-committee-check` now report the difference as soon as it exists.
- FastPay cannot switch committees before the current epoch's last order height.
  An earlier switch needs a protocol change and its own review.
