# Run a validator with a separate signer

A validator signs with one key. With a separate signer, that key lives with
its own process, `postfiat-node validator-signer-serve`, under its own Unix
user. The node asks the signer for each signature over a Unix socket. The
node cannot read the key.

This is the required setup for every validator (decision 10 of the
network-scaling milestone). `deployment-validator-units-stage` writes it by
default. The key-file setup (`--signer-shape key-file`) is kept for local test
networks only.

This page has five parts:

1. [What the signer protects](#what-the-signer-protects)
2. [Before any live move: run these by hand](#before-any-live-move-run-these-by-hand)
3. [Set up the signer on a fresh machine](#set-up-the-signer-on-a-fresh-machine)
4. [Move a running validator from the key file to the signer](#move-a-running-validator-from-the-key-file-to-the-signer), with [rollback](#rollback)
5. [Check the two users by hand](#check-the-two-users-by-hand)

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
- The socket is `/run/postfiat-signer/<v>/signer.sock`, mode `0660`, group
  `postfiat-signer-clients`, in the signer unit's own runtime directory
  (two validators on one host do not share it). The signer answers only the
  uid in `/etc/postfiat/signer/<v>.env` (`postfiat`). Anyone else is refused
  before the request is read.
- The signer signs only block votes, timeout votes, proposals, consensus-v2
  votes and proposals, the transport envelope, a current Task Node challenge,
  FastPay and owned-lane votes, apply acknowledgements and fence statuses,
  and FastSwap (FastLane) votes. It never returns the key.
- **One signer per key, ever.** Its record is the key's whole signing
  history. Never run two signers for one key, never copy or restore the
  guard directory, and after restoring a host from a backup, make a new key.
  A node refuses to start against a signer whose highest signed height is
  more than 64 below what the node's own records show
  (`validator_signer_state_behind`).
- The signer keeps its own record of what it signed
  (`/var/lib/postfiat-signer/<v>/guard`): `state.json` for consensus,
  `lanes.wal` for FastPay and FastSwap. Each has its own lock, so consensus
  signing never waits for a FastPay disk sync; transport and Task Node
  signatures take neither. It writes and syncs the record before it signs,
  and refuses:
  - a second, different message for a round it already signed
    (`validator_signer_double_sign`);
  - a round below one it already signed in the same phase
    (`validator_signer_stale_round`);
  - a consensus-v2 vote below a round any other vote phase already signed,
    and a second timeout vote for one round (`validator_signer_stale_round`,
    `validator_signer_double_sign`);
  - any other chain (`validator_signer_domain_refused`);
  - anything below the floor (`--min-height`, or the node's records imported
    at the move);
  - a round further above the highest one signed than its allowance
    (`validator_signer_advance_refused`). The allowance is 28,800 steps
    (heights climbed plus the view at the new height) and refills at 8 a
    second, so a chain slower than 8 blocks a second never meets it, and a
    validator back from a downtime of up to an hour catches up at once.
    After a longer downtime, stop the signer unit, run its `ExecStart=` line
    once by hand as `postfiat-signer` with `--min-height` at the chain's
    height plus one added (a restart may raise the floor, never lower it),
    stop it at the ready line, and start the unit.
- If `lanes.wal` is missing the signer does not start
  (`lanes.wal is missing`): it is created once, when the record is created.
- The signer reads version 1 lane records and checks their input reservations
  across registry roots. Conflicting or ambiguous historical input records
  stop startup and require operator investigation. New owned-input
  reservations use version 2 (`postfiat.validator-signer.fastpay.v2`).
  Upgrading to version 2 is one-way: older signer binaries refuse to reopen
  a journal containing a version 2 record. Never truncate, edit, or strip
  lines from `lanes.wal` to force a downgrade, and never copy or restore the
  guard directory from a backup (make a new key instead).
- For FastPay and the owned lane, the signer gets the order, acknowledgement
  or status as JSON beside the bytes, encodes it again itself and refuses
  unless the bytes match. It then refuses (`validator_signer_double_sign`):
  - a vote for an order on an owned input version `(object id, version)` it
    has already voted on for another order, across committees. This is
    stricter than the key-file node's lock table (`reserve_owned_input_locks`,
    which scopes locks by `registry_id`); owned-lane v2 and FastPay v3
    transfers and unwraps share it. A v3 order's lock id must be the order's
    own;
  - an apply acknowledgement or a confirmed fence status that names another
    order than the one it voted for under that lock. Certificates are not
    compared: any quorum of votes makes a different certificate digest, and a
    block may anchor another certificate than the one applied first;
  - two different terminal fence statuses for one lock (confirmed for one
    order, or cancelled). An acknowledgement is not a terminal answer: an
    acknowledged effect that a block rolls back may still be cancelled;
  - a new vote or an acknowledgement for a lock it has signed cancelled;
  - a "not terminal" fence status at or above the height where it signed a
    terminal fence status for that lock.
- For FastSwap (the FastLane service) the record holds the node's FastSwap
  store rules (`apply_record` in `crates/storage/src/fastswap_store.rs`), per
  key and swap (a swap id names one committee epoch), and the signer refuses:
  - a round-zero prepare whose swap already has other effects, or that
    reserves an object version another swap or exit holds, or that comes
    after a recovery round, a new-round vote, a cancel or a supersede;
  - a precommit vote at or below a round already precommitted for the swap,
    before its prepare, or for a superseded or terminal swap;
  - a commit vote below the highest precommit round, below its lock, at
    the lock's round with the other decision, or opposite to a terminal
    answer already signed;
  - a new-round vote at or below the last target it signed (the same vote
    again is signed), at or below the highest precommit round, that
    understates this validator's highest round, lock or terminal answer, or
    for a superseded swap;
  - a cancel-apply vote before prepare, for a superseded swap, with other
    effects, or without a matching `cancel` decision lock at the vote's
    round;
  - an effects vote for a superseded swap, at or below a `cancel` decision
    lock round, or over an object version another swap or exit already
    holds;
  - a second terminal answer for a swap (effects confirm vs cancel-apply);
  - a second exit vote for an exit with other effects, or over an object a
    swap holds;
  - a checkpoint vote below a WAL sequence already signed for the same
    previous checkpoint, or a different checkpoint at the same sequence;
  - a control vote (`fastswap-control-vote-sign --signer-socket`) for a
    different action at the same (committee epoch, kind, target).

  The signer does not verify committee certificates. Once a swap or exit
  reserves an object version, cancel-apply and effects votes never release
  it, an effects vote cannot supersede another swap's reservation, and an
  import cannot move an existing object reservation to another holder.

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
  What that means at n = 6, quorum q = 5: two precommit certificates for
  different blocks at one height share at least 2q − n = 4 validators, and
  each of those must have precommitted both. Honest validators never do. So
  finalizing two blocks at one height needs 4 compromised nodes; safety
  holds with up to 3. Liveness is weaker: a quorum of 5 needs 5 of 6, so one
  stopped or misbehaving validator is all the chain tolerates. That is the
  same bound as validators whose keys are stolen. What the signer adds is
  that the key cannot be taken away and used elsewhere, and that no two
  different votes for one round ever exist.
- **Liveness through the floor.** Ask for votes far ahead. The allowance
  bounds it to what the wall clock has earned: at most 28,800 steps at once,
  then 8 a second. This validator then stops voting until the chain gets
  there. Readiness shows `signer_highest_signed_height`; far above the
  chain's height, this has happened. Repair, with the signer stopped, as
  `postfiat-signer`:

  ```sh
  sudo -u postfiat-signer "$B" validator-signer-lower-marks \
    --state-dir /var/lib/postfiat-signer/<v>/guard \
    --committed-height <committed height> \
    --to-height <committed height + 1 or higher> \
    --reason "<why>"
  ```

  Pass `--consensus-export <file>` (from `postfiat-node
  consensus-signer-export`) together with `--key-file <path>` (and
  `--proposal-key-file <path>` when split) to cross-check the node's own
  committed height and recorded marks before lowering. The command checks
  that the key file matches the guard's recorded keys and that the export
  belongs to a vote key held by this signer.

  The command lowers every mark above `--to-height` to `--to-height` (that
  height itself stays refused), journals what it changed in
  `guard/lowered.journal`, and refuses while the signer runs. It requires
  `--to-height` to be at least `committed height + 1` because lowering to
  `committed height` reopens `committed height + 1`, where the key may
  already have signed. It never lowers a configured `min_height` floor
  (refusing if `to-height + 1` falls below it), and with
  `--consensus-export` refuses `--to-height` below
  `max(export committed height + 1, highest exported mark)`. The real fix is
  the signer accepting a jump only with a certificate for the height below;
  it is not built (issue #383).
- **FastPay.** For every owned input version this key has not voted on, get
  a vote on any order spending it. The signer does not check the owner's
  signature, balances or the admission window; the certificate's owner
  signature is checked when it is applied. The input reservation survives
  changes of committee and registry root. It can also
  get one false terminal answer for a lock this key has not answered yet,
  or a false "not terminal" for a lock it has not signed terminal.
- **FastSwap.** For every swap round and object this key has not signed
  yet, get the vote the protocol allows next, for any intent: the signer
  checks rounds, locks and object reservations, not the intent's owners,
  policy or balances (the node does; certificates need a quorum). Because
  the signer does not verify committee certificates, an unchecked
  cancel-apply or effects vote cannot free or steal a reserved object
  version: cancel-apply requires prepare and a matching `cancel` decision
  lock, effects cannot supersede another swap's reservation, and reserved
  objects stay bound to their first holder. An effects vote can still sign
  catch-up confirmation on unreserved objects.
- **Transport and Task Node.** Sign any transport envelope as this
  validator, and bind this validator to a Task Node account with a current
  challenge.
- Root, or anyone who becomes `postfiat-signer`, can read the key.

Limits of the record:

- **It is not pruned yet.** One FastPay payment adds about 1 KB on disk (the
  vote, 652 bytes for one input, plus the acknowledgement and fence status)
  and about 1.3 to 1.5 KB in memory, until the key is rotated. One request
  adds at most one entry per input plus one (2,049 for the largest order
  the protocol allows); a FastSwap request at most 64. Issue #384 proposes
  pruning by each order's recovery-close height. **Do not drop the input
  entries that way:** once redemption v1 is active a certificate stays
  payable after the close, and a key that forgot the input would sign a
  second order for it. It could also sign the cancellation of a payment that
  is still payable: under redemption v1 a cancel attestation counts as
  another lock on the same inputs, a case the proof below does not cover.
  Keep the input entries as they are and refuse every
  order that closes at or below the pruned height (step 2 of the issue). For
  votes and cancel attestations that is enough
  ([proof](../../formal/lean/fastpay-v3/FastPayV3/SignerRecord.lean)).
  Acknowledgements and fence statuses are outside the proof. They name only
  the lock id, so the signer could not tell that a pruned lock had closed.
  Unless those requests start to carry the order, as the issue assumes, keep
  the lock's `ord|`, `term|` and `termh|` entries as long as its input entry.
  A key can also hold `term|` and `termh|` for a lock it never voted for.
  Such a lock has no input entry, so its entries stay.
  v2 owned-lane orders have no expiry and would never be pruned.
- **One sync per new order.** The signer writes and syncs its lane record
  before every new FastPay or FastSwap entry, one request at a time, so one
  validator signs at most about one new order per disk sync (about 1.3 ms
  here, so roughly 800 new orders a second). Grouping several requests into
  one sync would lift that; it is not built.

What does not go through the signer (operator commands that take
`--validator-key-file`; a process in signer mode refuses to read a key file):

- governance amendment and validator-registry update authorizations
  (`governance-authorization-sign`, `validator-registry-authorization-sign`),
  Cobalt authority transitions (`cobalt-authority-transition-sign`),
  Ethereum and external-lane checkpoint votes (`ethereum-checkpoint-vote-sign`,
  `external-lane-checkpoint-sign`), the key-rotation receipt (signed with
  the new key), and `tools/tasknode-validator-binding` (a standalone tool;
  rpc-serve's own binding signs through the signer). Run those as root
  against the signer's key file, then put nothing back in the data
  directory. The checkpoint-vote commands keep their one-vote records in the
  node's data directory, where the node user can delete them; run them only
  from the operator's shell, never from a node process.
- `fastswap-control-vote-sign` takes `--signer-socket` instead and signs
  through the signer. It must run as the `postfiat` user (the signer answers
  only that uid): `sudo -u postfiat "$B" fastswap-control-vote-sign ...
  --signer-socket /run/postfiat-signer/<v>/signer.sock`.

### Rotating a key that has a signer

`validator-key-stage` writes the new key into the data directory it is
given (`<data-dir>/validator_keys.json`). Never run it against
`/var/lib/postfiat/<v>` on a validator with a signer: the node user could
read the key there. Instead:

1. Keep the new key file root-only (mode `0600`, owned by root) outside
   `/var/lib/postfiat`.
2. Sign and publish the registry update and the rotation receipt (operator
   commands above, as root).
3. Create a new signer record for the new key (`--initialize-state`, with
   `--min-height` at the height the rotation takes effect, and the node's
   consensus marks imported) in a new guard directory, and keep the old one.
4. Install the new key as `/var/lib/postfiat-signer/<v>/validator_keys.json`
   and restart the signer with the new `--state-dir`.

A record belongs to one key: the signer refuses a record created for
another key set.

## Order of moving the live six

First run [the checks by hand](#before-any-live-move-run-these-by-hand) on
one host. Then:

FastPay and FastSwap sign through the signer, so a moved validator keeps
signing both. What limits the order is the time a validator is stopped.

1. **validator-5 first.** It is not in the FastPay committee (its new key was
   never added), so its move cannot affect FastPay.
2. **Then 4, 3, 2, 1, 0, one at a time.** Until height 10000 the FastPay
   committee in force (epoch 1) signs with validators 0 to 4 and needs all
   five. While one of them is stopped (steps 3 to 6 of the move), FastPay
   makes no payment. Once it is back on the signer it signs again. Epoch 2,
   installed at block 1123, carries validator-5's current key and admits
   orders from height 10001; from then on one stopped validator no longer
   stops FastPay ([FastPay committee: the next epoch](fastpay-committee-next-epoch.md),
   merged as #365).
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

## Before any live move: run these by hand

The automated tests run every process as one Unix user, without systemd.
Before the first live validator moves, on one real host with the units
installed (a spare host, or the first validator to move), run and keep the
output of each:

1. **The root-only two-user test** (two real users, the signer and
   rpc-serve under different uids):

    ```sh
    sudo POSTFIAT_TWO_USER_SIGNER=<signer uid>:<serving uid>:<shared gid> \
      cargo test --locked -p postfiat-node --test validator_signer_process -- \
      --ignored --exact rpc_serve_under_another_user_signs_through_the_group_socket
    ```

2. **[Check the two users by hand](#check-the-two-users-by-hand)**, all five
   checks.
3. **A signer restart with the node up.** `systemctl restart
   postfiat-<v>-signer.service`; the transport and RPC units keep running
   (or restart once and come back: `Requires=`), and `<v>` votes in the next
   two blocks (step 7). `journalctl -u postfiat-<v>-signer.service` shows the
   ready line.
4. **A host reboot with the nodes up.** Reboot; the signer starts first
   (`Type=notify`, the node units wait for it), all three units are active,
   `ls -l /run/postfiat-signer/<v>/signer.sock` shows the socket, and `<v>`
   votes again.
5. **The node user has no way to the key.** `sudo -l -U postfiat` lists no
   commands, `getent passwd postfiat` ends in `/usr/sbin/nologin` (or
   `/bin/false`), and `id postfiat` shows no group but `postfiat` and
   `postfiat-signer-clients`.

If any of these fails, do not move a live validator.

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

3. Create the signer's record once. A key for a chain that is already
   running starts with a floor: add `--min-height <the chain's height + 1>`
   (otherwise its first vote would climb further than the allowance, and is
   refused).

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
#377 removes that stall: once every validator runs a release that includes it,
a proposer needs only a quorum to hold its blocks
([Quorum delivery rollout](quorum-delivery-rollout.md)).

This move, the rollback and a second move are rehearsed on a local chain of
six validators that starts in today's key-file setup:
`moving_one_validator_to_its_signer_and_back_keeps_the_chain_going` in
`crates/node/tests/validator_signer_six_chain.rs`. It runs on consensus v2
with FastPay, runs the export commands of step 4 as written here, imports
them at initialization and again, add-only, on the second move, checks the
signer refuses a conflicting FastPay order for inputs voted before the move
and during the rollback, and makes a FastPay vote through the signer. It
does not run systemd, two Unix users or the signed deployment manifest (see
[Before any live move](#before-any-live-move-run-these-by-hand)).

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
/run/postfiat-signer/validator-0/signer.sock` in place of both `--finality-key-file`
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

### 4. Export what the node signed

The key has already signed. The signer must know every round and every
FastPay and FastSwap answer the node signed with it. With both node units
stopped, as root:

```sh
D=/var/lib/postfiat/<v>
I=/var/lib/postfiat-signer/<v>/import
install -d -o postfiat-signer -g postfiat-signer -m 0700 "$I"

# Consensus: the committed height, the rounds of the node's vote locks and
# the highest prepare, precommit and timeout rounds of its consensus-v2
# safety files.
sudo -u postfiat "$B" consensus-signer-export --data-dir "$D" --validator-id <v> \
  --output "$D/consensus-signer-export.json"
install -o postfiat-signer -m 0600 "$D/consensus-signer-export.json" "$I/consensus.json"

# FastPay: a copy of the node's lock table.
for f in owned_locks.json owned_locks.wal; do
  [ -e "$D/$f" ] && install -o postfiat-signer -m 0600 "$D/$f" "$I/$f"
done

# FastSwap (skip on a validator with no $D/fastswap-v1): swaps, exits,
# object reservations, control votes and the WAL sequence (no checkpoint
# below it is signed after the move).
sudo -u postfiat "$B" fastswap-signer-export --data-dir "$D" \
  --validator-id <v> --output "$D/fastswap-signer-export.json"
install -o postfiat-signer -m 0600 "$D/fastswap-signer-export.json" "$I/fastswap.json"
```

Write down what the two export commands print: the committed height and
marks, and the FastSwap counts (swaps, exits, reservations, controls).
Count the FastPay locks:

```sh
python3 - "$D" <<'EOF2'
import json, sys, os
d = sys.argv[1]; locks = {}
if os.path.exists(f"{d}/owned_locks.json"):
    locks.update(json.load(open(f"{d}/owned_locks.json")))
if os.path.exists(f"{d}/owned_locks.wal"):
    for line in open(f"{d}/owned_locks.wal"):
        if line.strip(): locks.update(json.loads(line)["entries"])
print("owned locks:", len(locks))
EOF2
```

The marks carry the exact rounds: the signer refuses the round the node
signed in and allows the next view at the same height, so the moved
validator can vote in the very next round. Everything at or below the
committed height is refused (the node keeps no record of a vote on a stored
block or a legacy timeout vote there).

### 5. Move the key and create the signer's record

Search first for other copies of the key that `postfiat` can read
([deploy sheet](validator-signer-two-user-deploy-sheet.md), step 3). Then:

```sh
install -o postfiat-signer -g postfiat-signer -m 0600 \
  /var/lib/postfiat/<v>/validator_keys.json /var/lib/postfiat-signer/<v>/validator_keys.json
cmp /var/lib/postfiat/<v>/validator_keys.json /var/lib/postfiat-signer/<v>/validator_keys.json
shred -u /var/lib/postfiat/<v>/validator_keys.json

sudo -u postfiat-signer "$B" validator-signer-serve \
  --key-file /var/lib/postfiat-signer/<v>/validator_keys.json \
  --state-dir /var/lib/postfiat-signer/<v>/guard \
  --chain-id <chain-id> --genesis-hash <genesis-hash> \
  --initialize-state \
  --import-consensus-marks "$I/consensus.json" \
  --import-owned-locks "$I" \
  --import-fastswap-state "$I/fastswap.json" \
  --socket /var/lib/postfiat-signer/<v>/initialize.sock \
  --allow-peer-uid "$(id -u postfiat)"
# wait for the ready line, then Ctrl-C
```

Leave out `--import-fastswap-state` on a validator without FastSwap. Every
import file is read and checked before the record is created: a wrong path,
a damaged file, or an export for another validator creates nothing. The
signer prints one line per import before the ready line. Compare them with
step 4:

- `consensus marks: read N families, raised M (committed height H)`: `H` is
  the committed height the export printed.
- `owned locks: L in the copy`: `L` is the count above.
- `FastSwap: S swaps, E exits, R reservations, C controls in the export`:
  the export's counts.

If a number differs, stop, keep the record, find the cause, and run the
same `validator-signer-serve` line again without `--initialize-state`
(imports are add-only on an existing record).

Checks:

- `ls /var/lib/postfiat/<v>/validator_keys.json` finds nothing.
- `sudo -u postfiat cat /var/lib/postfiat-signer/<v>/validator_keys.json`
  fails with `Permission denied`.
- `ls -l /var/lib/postfiat-signer/<v>/guard` shows `lock`, `state.json` and
  `lanes.wal`, owned by `postfiat-signer`, mode `600`.

If the guard directory already exists from an earlier attempt, do not
initialize again and do not delete it: run the line above without
`--initialize-state` (the imports then add what is missing). Go to step 6.

### 6. Install the new units and start them, signer first

```sh
cp <stage>/rootfs/etc/systemd/system/postfiat-<v>-signer.service \
   <stage>/rootfs/etc/systemd/system/postfiat-<v>.service \
   <stage>/rootfs/etc/systemd/system/postfiat-<v>-rpc.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now postfiat-<v>-signer.service
systemctl is-active postfiat-<v>-signer.service
ls -l /run/postfiat-signer/<v>/signer.sock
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

Rollback is safe for consensus double signing: the node writes its own vote
locks, consensus-v2 safety files, FastPay locks and FastSwap store before it
asks the signer, in both setups, so the key-file node knows everything the
signer signed. Note that two signer rules are stricter than the key-file
node's: FastPay input locks are scoped across all registries
(`reserve_owned_input_locks` scopes by `registry_id`), and FastSwap object
reservations are never released by cancel-apply or effects and cannot be
moved to another holder by import. If a committee or registry change happens
while rolled back and the key-file node signs a conflicting vote on an
already-voted FastPay input version, or reuses a cancelled or superseded
FastSwap object version for another swap, re-importing into the signer on
move-back will refuse with `validator_signer_state_invalid`. Keep
`/var/lib/postfiat-signer/<v>/guard`. Never delete it while the key can
sign.

The other direction does not hold: everything the key-file node signs while
rolled back never reaches the signer's record. So when you move again:

1. Steps 1 to 3 as before.
2. Step 4 again: export from the node now. The exports include what the
   key-file node signed during the rollback.
3. Step 5 without `--initialize-state`: the same `validator-signer-serve`
   line imports into the existing record. Imports are add-only: rounds are
   raised, never lowered; entries already recorded are kept; one that
   conflicts with the record refuses the whole import before anything is
   written. Compare the printed counts with step 4.
4. Steps 6 and 7.

Skipping the imports on a second move leaves the signer behind the node.
If the node's records are more than 64 heights ahead of the signer's, the
node refuses to start (`validator_signer_state_behind`); fewer than that,
the signer could be asked for a different vote in a round the key-file node
already signed. Always import.

The signed deployment manifest binds every unit file and the staged
environment files, the signer's included (`signer` in
`<release>/<v>.bindings.json`); the host's `/etc/postfiat/signer/<v>.env`
holds only the node user's uid and is not bound. Rolling back the units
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
sudo -u nobody python3 -c 'import socket; s=socket.socket(socket.AF_UNIX); s.connect("/run/postfiat-signer/<v>/signer.sock")'
#    PermissionError

# 5. A user in the group but not allowed is refused by the signer.
useradd --system --no-create-home pf-probe && usermod -aG postfiat-signer-clients pf-probe
sudo -u pf-probe python3 - <<'EOF'
import json, socket, struct
s = socket.socket(socket.AF_UNIX); s.connect("/run/postfiat-signer/<v>/signer.sock")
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
