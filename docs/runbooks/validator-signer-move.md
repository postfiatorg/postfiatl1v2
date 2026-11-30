# Run a validator with a separate signer

A validator signs with one key. With a separate signer, that key lives with
its own process, `postfiat-node validator-signer-serve`, under its own Unix
user. The node asks the signer for each signature over a Unix socket. The
node cannot read the key.

This is the required setup for every validator (decision 10 of the
network-scaling milestone). `deployment-validator-units-stage` writes it by
default. The key-file setup (`--signer-shape key-file`) is kept for local test
networks only.

This page has four parts:

1. [What the signer protects](#what-the-signer-protects)
2. [Set up the signer on a fresh machine](#set-up-the-signer-on-a-fresh-machine)
3. [Move a running validator from the key file to the signer](#move-a-running-validator-from-the-key-file-to-the-signer), with [rollback](#rollback)
4. [Check the two users by hand](#check-the-two-users-by-hand)

Names used below: `<v>` is the validator id (for example `validator-5`),
`<release>` the release id, `<chain-id>` and `<genesis-hash>` the chain's.
`B=/opt/postfiat/releases/<release>/postfiat-node`.

## What the signer protects

| Process | Unix user | Reads the key | Can ask for a signature |
| --- | --- | --- | --- |
| `postfiat-<v>-signer.service` (`validator-signer-serve`) | `postfiat-signer` | yes | — |
| `postfiat-<v>.service` (transport validator) | `postfiat` | no | yes, over the socket |
| `postfiat-<v>-rpc.service` (rpc-serve) | `postfiat` | no | yes, over the socket |

- The key file is `/var/lib/postfiat-signer/<v>/validator_keys.json`, mode
  `0600`, in a `0700` directory owned by `postfiat-signer`.
- The socket is `/run/postfiat-signer/<v>.sock`, mode `0660`, group
  `postfiat-signer-clients`. The signer answers only the uid in
  `/etc/postfiat/signer/<v>.env` (`postfiat`). Anyone else is refused before
  the request is read.
- The signer signs only block votes, timeout votes, proposals, consensus-v2
  votes and proposals, the transport envelope, a current Task Node challenge,
  and FastPay and owned-lane votes, apply acknowledgements and fence
  statuses. It never returns the key.
- The signer keeps its own record of what it signed
  (`/var/lib/postfiat-signer/<v>/guard`). It writes the record to disk
  before it signs. It refuses:
  - a second, different message for a round it already signed
    (`validator_signer_double_sign`);
  - a round below one it already signed in the same phase
    (`validator_signer_stale_round`);
  - a consensus-v2 vote below a round any other vote phase already signed,
    and a second timeout vote for one round (`validator_signer_stale_round`,
    `validator_signer_double_sign`);
  - any other chain (`validator_signer_domain_refused`);
  - anything below the floor set when the record was created.
- For FastPay and the owned lane the record is `guard/lanes.wal`. The
  signer gets the order, acknowledgement or status as JSON beside the bytes,
  encodes it again itself and refuses unless the bytes match. It then
  refuses (`validator_signer_double_sign`):
  - a vote for an order on an owned input version (object id, version,
    registry) it has already voted on for another order. This is the node's
    own rule (`reserve_owned_input_locks`); owned-lane v2 and FastPay v3
    transfers and unwraps share it. A v3 order's lock id must be the order's
    own;
  - a second, different terminal answer for one FastPay lock (an apply
    acknowledgement or a fence status), or a confirmation of an order other
    than the one it voted for under that lock;
  - a new vote for a lock it has signed cancelled;
  - a "not terminal" fence status at or above the height where it signed
    that lock terminal.
- For FastSwap (the FastLane service) the same record holds the node's
  FastSwap store rules (`apply_record` in `crates/storage/src/fastswap_store.rs`),
  per key and committee epoch, and the signer refuses:
  - a round-zero prepare whose swap already has other effects, or that
    reserves an object version another swap or exit holds (a swap signed
    cancelled releases its objects), or that comes after a recovery round, a
    new-round vote or a cancel;
  - a precommit vote at or below a round already precommitted for the swap,
    or before its prepare;
  - a commit vote below the highest precommit round, below its lock, or at
    the lock's round with the other decision;
  - a new-round vote that is not the next round, or that understates this
    validator's highest round, lock or terminal answer;
  - a second terminal answer for a swap (effects confirm vs cancel-apply);
  - a second exit vote for an exit with other effects, or over an object a
    swap holds;
  - a checkpoint vote below a WAL sequence already signed for the same
    previous checkpoint, or a different checkpoint at the same sequence;
  - a control vote (`fastswap-control-vote-sign --signer-socket`) for a
    different action at the same (committee epoch, kind, target).

What it does not protect against. An attacker who controls the node (the
`postfiat` user) but not the key can still:

- **Consensus.** In every round (height, view) and phase this key has not
  signed yet, at or above every round it has signed, get one prepare vote,
  one precommit vote, one timeout vote and one block vote, for a block of its
  choosing (and one proposal per round, as proposer). The signer does not
  check that the block is valid, that a precommit follows a prepare
  certificate, or that a prepare respects the lock: after this validator
  precommitted block B at (h, v), the attacker can get a prepare and a
  precommit for B' at (h, v+1). That is the "amnesia" fault. Two signatures
  in different views do not prove the fault by themselves; showing it needs
  the certificates of that height.
  What that means: to finalize two different blocks at one height, two
  precommit certificates must share at least 2q − n validators (4 of 6 at
  quorum 5) that each precommitted both. Honest validators never do. So with
  one compromised node the chain stays safe; with two or more it does not.
  That is the same bound as a validator whose key is stolen. What the signer
  adds is that the key cannot be taken away and used elsewhere, and that no
  two different votes for one round ever exist.
- **FastPay.** For every owned input version this key has not voted on, get
  a vote on any order spending it. The signer does not check the owner's
  signature, balances or the admission window; the certificate's owner
  signature is checked when it is applied. It can also get one false terminal
  answer for a lock this key has not answered yet, or a false "not terminal"
  for a lock it has not signed terminal.
- **Liveness.** Ask for a vote at a very high height. Every later vote below
  it is refused, so this validator stops voting until the chain gets there.
  The fix is a new key. Readiness shows `signer_highest_signed_height`; far
  above the chain's height, this has happened.
  A cheap bound does not work: a window above the last signed height is
  climbed in steps, one request each; a limit per second of wall clock only
  slows the climb. The real bound is the signer accepting a large jump only
  with a finality certificate for the height below, which needs the signer
  to know the validator set through every rotation. That is not built.
- **FastSwap.** For every swap round and object this key has not signed
  yet, get the vote the protocol allows next, for any intent: the signer
  checks rounds, locks and object reservations, not the intent's owners,
  policy or balances (the node does; certificates need a quorum).
- **Transport and Task Node.** Sign any transport envelope as this
  validator, and bind this validator to a Task Node account with a current
  challenge.
- Root, or anyone who becomes `postfiat-signer`, can read the key.

Limits of the record:

- **It is never pruned.** A one-input FastPay vote adds 652 bytes on disk
  (measured over 300 votes), and the same entries in memory; its
  acknowledgement and fence status add a little more (not measured). Pruning needs the signer to know
  which input versions are final on the chain, and only the node can tell it
  that; a node that lies could then get a second vote for an input. So the
  record grows with use until the key is rotated.
- **One sync per new order.** The signer writes and syncs its record before
  every new FastPay or FastSwap entry, one request at a time, so one
  validator signs at most about one new order per disk sync (about 1.3 ms
  here, so roughly 800 new orders a second). Grouping several requests into one sync
  would lift that; it is not built.

What does not go through the signer (operator commands that take
`--validator-key-file`; a process in signer mode refuses to read a key file):

- governance amendment and validator-registry update authorizations
  (`governance-authorization-sign`, `validator-registry-authorization-sign`), Cobalt
  authority transitions (`cobalt-authority-transition-sign`), Ethereum and
  external-lane checkpoint votes (`ethereum-checkpoint-vote-sign`,
  `external-lane-checkpoint-sign`), and the key-rotation receipt (signed with
  the new key). Run those
  as root against the signer's key file, then put nothing back in the data
  directory. They keep their own one-vote records where they have one.
- `fastswap-control-vote-sign` takes `--signer-socket` instead and signs
  through the signer.

## Order of moving the live six

FastPay and FastSwap sign through the signer, so a moved validator keeps
signing both. What limits the order is the time a validator is stopped.

1. **validator-5 first.** It is not in the FastPay committee (its new key was
   never added), so its move cannot affect FastPay.
2. **Then 4, 3, 2, 1, 0, one at a time.** The FastPay committee is validators
   0 to 4 and needs all five. While one of them is stopped (steps 3 to 6 of
   the move), FastPay makes no payment. Once it is back on the signer it signs
   again. Do the committee rotation that adds validator-5's key first
   (`scale/fastpay-committee-any-size`, the validator-5 rotation runbook) and
   any one stopped validator no longer stops FastPay.
3. **validator-0 last.** Its RPC unit has a drop-in (step 1 of the move).
4. **FastSwap.** Its committee needs 5 of 6 (check `quorum` in
   `/var/lib/postfiat/<v>/fastswap-v1/committee.json`). While one validator
   is stopped the other five still make a quorum, so one move at a time
   keeps FastSwap running.

### FastPay checks after each move

After step 7 of the move, with all six agreeing:

```sh
# 1. A small payment completes.
pft fastpay send SENDER --to RECIPIENT --amount 1000 --operation-id move-<v>
pft op status move-<v>          # completed, with the lock id
```

```sh
# 2. The moved validator signed it: a signed fence status for that lock,
#    confirmed once the next block anchors it.
echo '{"version":"postfiat-local-rpc-v1","id":"f","method":"owned_fence_status","params":{"lock_id":"LOCK_ID"}}' \
  | nc -q1 127.0.0.1 <rpc-port>
#    "decision": {"confirmed": ...} and a non-empty "signature_hex".
#    An error naming fastpay_fence_status_signer_unavailable means the signer refused or is down.
#    validator-5, while it holds no committee key, answers fastpay_fence_status_not_a_signer
#    before and after the move; for it, check 1 is the FastPay check.

# 3. The signer recorded it (root): the record grew.
wc -l /var/lib/postfiat-signer/<v>/guard/lanes.wal
```

### FastSwap checks after each move

```sh
# 1. The moved validator signs FastSwap through its signer: a checkpoint
#    status carries its signed checkpoint vote.
echo '{"version":"postfiat-local-rpc-v1","id":"c","method":"fastswap_checkpoint_status","params":{}}' \
  | nc -q1 127.0.0.1 <rpc-port>
#    "vote": {"validator_id": "<v>", "signature": [...non-empty...]}.
#    fastswap_unavailable naming validator_signer_ means the signer refused or is down.

# 2. If FastSwap is in use, settle one swap as usual and check that its
#    status on the moved validator is "applied":
echo '{"version":"postfiat-local-rpc-v1","id":"s","method":"fastswap_status","params":{"swap_id":"SWAP_ID"}}' \
  | nc -q1 127.0.0.1 <rpc-port>

# 3. The signer recorded it (root): the record grew.
wc -l /var/lib/postfiat-signer/<v>/guard/lanes.wal
```

If the moved validator is one of 0 to 4 and the payment does not complete,
look in `journalctl -u postfiat-<v>-rpc.service` for `validator_signer_`. A
`validator_signer_double_sign` there for a new payment is the signer refusing
an order on an input it has already voted on: that is the rule working, not
a fault of the move.

## Set up the signer on a fresh machine

For a new validator whose key has never signed.

1. Create the users, the group and the directories.

    ```sh
    useradd --system --no-create-home postfiat 2>/dev/null || true
    useradd --system --no-create-home postfiat-signer
    groupadd --system postfiat-signer-clients
    usermod -aG postfiat-signer-clients postfiat-signer
    usermod -aG postfiat-signer-clients postfiat
    install -d -m 0755 /etc/postfiat/signer
    echo "POSTFIAT_SIGNER_ALLOW_PEER_UID=$(id -u postfiat)" > /etc/postfiat/signer/<v>.env
    install -d -o postfiat-signer -g postfiat-signer-clients -m 0700 /var/lib/postfiat-signer/<v>
    ```

    Check: `stat -c '%U:%G %a' /var/lib/postfiat-signer/<v>` prints
    `postfiat-signer:postfiat-signer-clients 700`.

2. Put the key in the signer's directory, and nowhere else.

    ```sh
    install -o postfiat-signer -g postfiat-signer -m 0600 <new-key.json> \
      /var/lib/postfiat-signer/<v>/validator_keys.json
    shred -u <new-key.json>
    ```

    Check: `sudo -u postfiat cat /var/lib/postfiat-signer/<v>/validator_keys.json`
    fails with `Permission denied`. `ls /var/lib/postfiat/<v>/validator_keys.json`
    finds nothing.

3. Create the signer's record once. A new key starts with no floor.

    ```sh
    sudo -u postfiat-signer "$B" validator-signer-serve \
      --key-file /var/lib/postfiat-signer/<v>/validator_keys.json \
      --state-dir /var/lib/postfiat-signer/<v>/guard \
      --chain-id <chain-id> --genesis-hash <genesis-hash> \
      --initialize-state \
      --socket /var/lib/postfiat-signer/<v>/initialize.sock \
      --allow-peer-uid "$(id -u postfiat)"
    ```

    It prints a ready line. Stop it with Ctrl-C. Never run
    `--initialize-state` again for this key.

4. Install the three units from the release packet
   (`deployment-validator-units-stage`, default shape):
   `postfiat-<v>-signer.service`, `postfiat-<v>.service`,
   `postfiat-<v>-rpc.service`. Then start the signer first.

    ```sh
    systemctl daemon-reload
    systemctl enable --now postfiat-<v>-signer.service
    systemctl enable --now postfiat-<v>.service postfiat-<v>-rpc.service
    ```

5. Run the checks in [After the move](#7-check-the-validator).

## Move a running validator from the key file to the signer

One validator at a time. The validator is stopped from step 3 to step 6.
While it is stopped the chain may not make blocks (issue #357: one validator
down stops the chain). Keep that window short and make no transfers in it.

This move, the rollback and a second move are rehearsed on a local chain of
six validators that starts in today's key-file setup:
`moving_one_validator_to_its_signer_and_back_keeps_the_chain_going` in
`crates/node/tests/validator_signer_six_chain.rs`. It runs the floor
commands of step 4 exactly as written here. It does not run systemd, two
Unix users or the signed deployment manifest. A FastPay payment with all six
on the signer is tested separately
(`six_signer_validators_complete_a_fastpay_payment_and_refuse_a_conflicting_order`);
a FastPay payment during a move is not.

### 1. Stage a packet that moves this validator only

Stage the release with every validator that has not moved yet in
`--key-file-validators`. Their units come out byte for byte as today. Only
`<v>` gets the three signer-shape units.

```sh
"$B" deployment-validator-units-stage --release-id <release> \
  --topology-file topology.json --binary-file "$B" \
  --swap-circuit-metadata-file swap.metadata.json \
  --private-egress-circuit-metadata-file private-egress.metadata.json \
  --output-dir <stage> \
  --key-file-validators validator-0,validator-1,validator-2,validator-3,validator-4
```

Then create and verify the signed deployment manifest from this packet as for
any release (`ops/devnet-2/train-a-r9/stage.sh` shows the steps). For the
moving validator, install the units from the packet, not copies of the
previous release's.

Check: in `<stage>/rootfs/etc/systemd/system/`, only `postfiat-<v>-signer.service`
exists as a signer unit, and
`grep -c -- '--unsafe-devnet' postfiat-<v>.service postfiat-<v>-rpc.service`
prints `0` for both.

validator-0 has a drop-in, `postfiat-validator-0-rpc.service.d/20-request-timeout.conf`,
that replaces the RPC start line. When validator-0 moves, rewrite the drop-in
from the new RPC unit's `ExecStart=`: `--finality-signer-socket
/run/postfiat-signer/validator-0.sock` in place of both `--finality-key-file`
and `--finality-proposal-key-file`, and no `--unsafe-devnet-json-storage`.

### 2. Before you stop anything

On the validator's host:

```sh
# The store is the transactional one, past its activation height. Without
# this, the new units (which drop --unsafe-devnet-json-storage) refuse to start.
"$B" status --data-dir /var/lib/postfiat/<v> \
  | python3 -c 'import json,sys; s=json.load(sys.stdin)["storage"]; print(s["backend"], s["transactional_active"], s["finalized_height"], s["scheduled_activation_height"])'
```

Expect `redb True <height> <activation>` with `<height>` at or above
`<activation>`. If it prints `False`, stop: keep `--unsafe-devnet-json-storage`
in both units for this validator and say so in the release notes.

Create the users and directories (step 1 of the fresh-machine setup). Then,
from the machine you roll releases from (as `check_six_way` in
`ops/devnet-2/train-a-r9/roll.sh`), check all six validators agree:

```sh
for p in 39650 39651 39652 39653 39654 39655; do
  echo '{"version":"postfiat-local-rpc-v1","id":"s","method":"status","params":{}}' \
    | nc -q1 127.0.0.1 $p | python3 -c 'import sys,json;r=json.load(sys.stdin)["result"];print(r["block_height"],r["state_root"][:16])'
done
```

All six lines must be the same.

### 3. Stop the validator's two services

```sh
systemctl stop postfiat-<v>.service postfiat-<v>-rpc.service
install -d -m 0755 /etc/postfiat/releases/<release>/rollback-units
cp -a /etc/systemd/system/postfiat-<v>.service /etc/systemd/system/postfiat-<v>-rpc.service \
  /etc/postfiat/releases/<release>/rollback-units/
```

Check: `systemctl is-active postfiat-<v>.service postfiat-<v>-rpc.service`
prints `inactive` twice.

### 4. Choose the floor

The key has already signed. The signer must refuse every round the node may
have voted in. Take the highest of: the finalized height, the highest height
in the vote locks, and the highest height in the consensus-v2 safety files.
Add one.

```sh
D=/var/lib/postfiat/<v>
FIN=$("$B" status --data-dir "$D" | python3 -c 'import json,sys;print(json.load(sys.stdin)["block_height"])')
LOCK=$(ls "$D/block_proposal_vote_locks" | sed -n 's/^\([0-9][0-9]*\)\..*/\1/p' | sort -n | tail -1)
SAFE=$(ls "$D/consensus-v2-safety" 2>/dev/null | sed -n 's/.*height-\([0-9][0-9]*\)\.json$/\1/p' | sort -n | tail -1)
N=$(( $(printf '%s\n' "$FIN" "${LOCK:-0}" "${SAFE:-0}" | sort -n | tail -1) + 1 ))
echo "finalized=$FIN lock=$LOCK safety=$SAFE floor=$N"
```

Write `N` down. A floor too high only delays this validator's votes until the
chain passes it. A floor too low can let it vote twice. When in doubt, add one.

### 5. Move the key and create the signer's record

Search first for other copies of the key that `postfiat` can read
([deploy sheet](validator-signer-two-user-deploy-sheet.md), step 3). Then:

```sh
install -o postfiat-signer -g postfiat-signer -m 0600 \
  /var/lib/postfiat/<v>/validator_keys.json /var/lib/postfiat-signer/<v>/validator_keys.json
cmp /var/lib/postfiat/<v>/validator_keys.json /var/lib/postfiat-signer/<v>/validator_keys.json
shred -u /var/lib/postfiat/<v>/validator_keys.json

# The FastPay votes the key made before the move: a copy of the node's lock
# table, imported into the signer's record so they count.
install -d -o postfiat-signer -g postfiat-signer -m 0700 /var/lib/postfiat-signer/<v>/import
for f in owned_locks.json owned_locks.wal; do
  [ -e /var/lib/postfiat/<v>/$f ] && install -o postfiat-signer -m 0600 \
    /var/lib/postfiat/<v>/$f /var/lib/postfiat-signer/<v>/import/$f
done

# The FastSwap votes it made before the move (skip on a validator with no
# /var/lib/postfiat/<v>/fastswap-v1). Run as the node user, units stopped.
sudo -u postfiat "$B" fastswap-signer-export --data-dir /var/lib/postfiat/<v> \
  --validator-id <v> --output /var/lib/postfiat/<v>/fastswap-signer-export.json
install -o postfiat-signer -m 0600 /var/lib/postfiat/<v>/fastswap-signer-export.json \
  /var/lib/postfiat-signer/<v>/import/fastswap.json

sudo -u postfiat-signer "$B" validator-signer-serve \
  --key-file /var/lib/postfiat-signer/<v>/validator_keys.json \
  --state-dir /var/lib/postfiat-signer/<v>/guard \
  --chain-id <chain-id> --genesis-hash <genesis-hash> \
  --initialize-state --min-height "$N" \
  --import-owned-locks /var/lib/postfiat-signer/<v>/import \
  --import-fastswap-state /var/lib/postfiat-signer/<v>/import/fastswap.json \
  --socket /var/lib/postfiat-signer/<v>/initialize.sock \
  --allow-peer-uid "$(id -u postfiat)"
# wait for the ready line, then Ctrl-C
```

`--import-owned-locks` refuses a damaged lock table rather than skip it.
`--import-fastswap-state` takes the export's swaps (rounds, locks, terminal
answers), the objects they reserve or consumed, and the control votes
`fastswap-control-vote-sign` recorded. Leave it out on a validator without
FastSwap.
Without it, the signer would not know about FastPay votes from before the
move, and a compromised node could get a vote for a different order on an
input this key already voted on.

Checks:

- `ls /var/lib/postfiat/<v>/validator_keys.json` finds nothing.
- `sudo -u postfiat cat /var/lib/postfiat-signer/<v>/validator_keys.json`
  fails with `Permission denied`.
- `ls -l /var/lib/postfiat-signer/<v>/guard` shows `lock`, `state.json` and
  `lanes.wal`, owned by `postfiat-signer`, mode `600`.
- `wc -l /var/lib/postfiat-signer/<v>/guard/lanes.wal` is at least 1 when
  the node had FastPay locks.

If the guard directory already exists from an earlier attempt, do not
initialize again and do not delete it. Go to step 6.

### 6. Install the new units and start them, signer first

```sh
cp <stage>/rootfs/etc/systemd/system/postfiat-<v>-signer.service \
   <stage>/rootfs/etc/systemd/system/postfiat-<v>.service \
   <stage>/rootfs/etc/systemd/system/postfiat-<v>-rpc.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now postfiat-<v>-signer.service
systemctl is-active postfiat-<v>-signer.service
ls -l /run/postfiat-signer/<v>.sock
systemctl start postfiat-<v>.service
systemctl start postfiat-<v>-rpc.service
```

Checks:

- The socket shows `srw-rw---- postfiat-signer postfiat-signer-clients`.
- `journalctl -u postfiat-<v>.service -n 20` has no `validator_signer_`
  error. `validator_signer_key_mismatch` means the wrong key file;
  `validator_signer_unreachable` means the signer is not running.
- The RPC unit's ready file `/var/lib/postfiat/<v>/readiness/rpc.ready.json`
  exists.

If any check fails, [roll back](#rollback).

### 7. Check the validator

```sh
echo '{"version":"postfiat-local-rpc-v1","id":"r","method":"private_readiness","params":{}}' \
  | nc -q1 127.0.0.1 <rpc-port> | python3 -c '
import json,sys; c=json.load(sys.stdin)["result"]["custody"]
print(c["validator_signer"], c["signer_uid"], c["serving_uid"], c["signer_key_matches"],
      c["signer_double_sign_protection"], c["data_dir_key_files"])'
```

Expect: `socket <uid of postfiat-signer> <uid of postfiat> True True []`.
The two uids must differ.

Then run the deployment check from the
[operator page](public-rpc-operator-policy.md#validator-signer-process)
(`python -m postfiat_ops.validator_signer_check ... --search-root /var/lib/postfiat`)
and keep its `report.json`.

Then make one small transfer. Check that all six validators agree (step 2),
and that `<v>` voted for the new block. The proposer of that block records
who answered its vote requests; ask its RPC (`H` is the new height):

```sh
echo '{"version":"postfiat-local-rpc-v1","id":"v","method":"block_vote_records","params":{"from_height":H,"limit":1}}' \
  | nc -q1 127.0.0.1 <proposer-rpc-port>
```

The entry for `<v>` must say `"outcome":"accepted"`. A `refused` entry with a
`refusal_class` that starts `validator_signer_` comes from the signer. If `<v>`
has not voted in two blocks in a row, roll back.

## Rollback

Use this if the new units do not start, or `<v>` does not vote.

```sh
systemctl stop postfiat-<v>-rpc.service postfiat-<v>.service postfiat-<v>-signer.service
systemctl disable postfiat-<v>-signer.service
install -o postfiat -g postfiat -m 0600 \
  /var/lib/postfiat-signer/<v>/validator_keys.json /var/lib/postfiat/<v>/validator_keys.json
cp -a /etc/postfiat/releases/<release>/rollback-units/postfiat-<v>.service \
      /etc/postfiat/releases/<release>/rollback-units/postfiat-<v>-rpc.service /etc/systemd/system/
systemctl daemon-reload
systemctl start postfiat-<v>.service
systemctl start postfiat-<v>-rpc.service
```

Then check all six agree (step 2).

Rollback is safe for double signing: the node writes its own vote locks in
its data directory in both setups, so the key-file node still knows what the
signer signed. Keep `/var/lib/postfiat-signer/<v>/guard`. Never delete it
while the key can sign. When you try the move again, start from step 3 and
skip the initialization in step 5: the record already exists.

The signed deployment manifest binds the unit files. Rolling back the units
means the manifest of the release you roll back to must name them (the
previous release's manifest does).

## Check the two users by hand

The automated six-validator test runs every process as one Unix user. It
checks file modes and that no data directory, command line or open file
holds the key. It cannot check that another user is refused. Do this once on
a real host after step 6:

```sh
# 1. The node user cannot read the key or list the signer's directory.
sudo -u postfiat cat /var/lib/postfiat-signer/<v>/validator_keys.json   # Permission denied
sudo -u postfiat ls /var/lib/postfiat-signer/<v>                         # Permission denied

# 2. The processes run as two users.
ps -o user=,pid=,args= -C postfiat-node | grep -E 'validator-signer-serve|transport-validator-serve|rpc-serve'
#    validator-signer-serve under postfiat-signer, the other two under postfiat.

# 3. Neither node process has the key file open.
for pid in $(pgrep -u postfiat -f 'postfiat-node (transport-validator-serve|rpc-serve)'); do
  ls -l /proc/$pid/fd 2>/dev/null | grep -c validator_keys.json
done                                                                     # 0 for each

# 4. A user outside the group cannot connect to the socket.
sudo -u nobody python3 -c 'import socket; s=socket.socket(socket.AF_UNIX); s.connect("/run/postfiat-signer/<v>.sock")'
#    PermissionError

# 5. A user in the group but not allowed is refused by the signer.
useradd --system --no-create-home pf-probe && usermod -aG postfiat-signer-clients pf-probe
sudo -u pf-probe python3 - <<'EOF'
import json, socket, struct
s = socket.socket(socket.AF_UNIX); s.connect("/run/postfiat-signer/<v>.sock")
body = json.dumps({"schema": "postfiat.validator_signer.request.v1", "method": "describe"}).encode()
s.sendall(struct.pack(">I", len(body)) + body)
n = struct.unpack(">I", s.recv(4))[0]; print(s.recv(n).decode())
EOF
#    {"...","ok":false,"error":{"code":"validator_signer_peer_refused",...}}
userdel pf-probe
```

The repository also has a test that runs the signer and rpc-serve under two
users. It needs root and two existing users:

```sh
sudo POSTFIAT_TWO_USER_SIGNER=<signer uid>:<serving uid>:<shared gid> \
  cargo test --locked -p postfiat-node --test validator_signer_process -- \
  --ignored --exact rpc_serve_under_another_user_signs_through_the_group_socket
```
