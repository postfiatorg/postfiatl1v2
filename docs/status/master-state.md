# Master State

**21 December 2026.** The six `postfiat-testnet-1` validators run `r15`.
The [operator report](https://github.com/postfiatorg/postfiatl1v2/pull/841)
identifies [`d288ff67`](https://github.com/postfiatorg/postfiatl1v2/commit/d288ff67cc8d593c1287bb7af4970915d140f8b9)
as equivalent public source. See [Current State](chain-state-current.md)
for the restart and [Network Status](network-status.md) for current services.

The release, bridge and B24 records below cover devnet-2 through 2 December.

## The rule

There is one line of code: `main` in this repository.

- The six validators run code that is on `main`.
- A release is built from a commit on `main`, and from nowhere else.
- Work happens on a short-lived branch, goes into `main` by pull request, and the branch is
  deleted when it merges.
- A branch that will not merge is tagged into the archive and deleted. It does not stay in the
  branch list.

!!! note "2026-11-30: the observed release is built from main"

    All six validators report build `9f04bf2a`, whose binary hash matches
    [v0.5.0-devnet2](https://github.com/postfiatorg/postfiatl1v2/releases/tag/v0.5.0-devnet2).
    Its source `9f04bf2a22c7b0e74ce927d20c91e9d18def6c16` is an ancestor of
    the reviewed `main` at `f6fd31608`. This supersedes the 27 November
    `pq-r3` lineage exception, retained in [Current State](chain-state-current.md).
    Later commits on `main` are not deployment evidence.

!!! note "2026-11-25: the running build is on `main` again"

    On 25 November the validators ran `04600868`, the head of the release branch `release/sol-exit-r2`. It is
    `main` at `e5c4f6ceb` plus the release height (block 1890), a reviewer-installer fix and a
    rehearsal-test fix. From the rollout on 24 November until the merge it was not on `main`.
    It was merged into `main` on 25 November 2026 at 11:43 UTC as `26acd4639` (#234, which carries #228 and #230);
    `git merge-base --is-ancestor 04600868 origin/main` succeeds from that commit on, so the first
    rule above is met again.

## What the validators run

### Devnet-2 release history

Read on 2026-11-30, 04:23:40–04:24:51 UTC: `status` and `server_info`,
validators 0–4 through existing local forwards and validator 5 on its own
host's loopback. Per-read times and complete roots are in
[Current State](chain-state-current.md).

| Fact | Value |
| --- | --- |
| Chain | `postfiat-wan-devnet-2` |
| Release | `v0.5.0-devnet2`, release sequence 3; fleet label `train-a-r9` in the release notes |
| Build revision | `9f04bf2a`, profile `release` |
| Source lineage | `9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`, on reviewed `main` at `f6fd31608` |
| Binary SHA-256 | `318a18b32195913e3b8ef477b4a30aa1043fe31ae6ad75bcf41224fb7c418e89` |
| Deployment manifest SHA-256 | `9968477254718910a812305218f333e319c07be078925684a6afbf5fd760e056`; verified true on all six |
| Height | 2059, all six agreeing on tip and state root; empty mempools |
| Later source | A merge after the release source does not establish deployment of that change |

The release was published on 2026-11-28 at 19:36:29Z. Its notes distinguish
the script-based fleet rollout from `postfiat-node upgrade`, which was
qualified on a read replica and test-chain validators, not on a fleet
validator. The 28 November fleet rollout date is reported in the owner's
handoff; the fresh read above confirms the resulting binary, not the steps
of that rollout.

Releases since the join: `sol-exit-r1` (`71dbc9b3`, rules from block 1841, 2026-11-23), the
second Solana exit release (`04600868`, `release/sol-exit-r2`, rules from block 1890,
2026-11-24), `sol-exit-r3` (`2356caf1`, 2026-11-25) and `pq-r3` (`9dcb689e`, 2026-11-26,
PFSH03 from block 1910), followed by the Train A releases and the
`v0.5.0-devnet2` binary observed on 30 November. The first three were rolled one validator at a time
([Current State](chain-state-current.md)). The roll of `sol-exit-r3` was interrupted after three
validators; Solana withdrawals were closed from 21:03 to 21:32 UTC
([26 November handoff](handoff-2026-11-26.md)).

### Source changes after the observed release (2026-12-02)

Checked against `main` at `86ce9f3ed`. These merges are not a fleet rollout:
at this review no release had been cut from them, so `v0.5.0-devnet2` and the
30 November read above contain none of them. A rule behind a genesis field
applies only to a chain whose genesis sets it; `postfiat-wan-devnet-2`'s
genesis sets neither field below.

Validators make blocks themselves:

- #374 (`53a8e1ca6`): `postfiat-node transport-validator-node` runs the
  transport service and a block loop in one process, with no proxy or outside
  coordinator starting rounds. A transaction admitted on any validator is
  shared with every peer; the proposer for a height and view builds one block
  of up to 1,024 transactions (`--max-block-transactions`) and a byte cap
  (`--max-block-bytes`, default 2,000,000, at most 3,000,000). A validator
  that sees no block in time signs a timeout vote, and a timeout certificate
  moves the height to the next view (`--view-timeout-ms`, default 30 s,
  doubling up to `--max-view-timeout-ms`, default 300 s). While the loop runs
  on a data directory, `rpc-serve` finality submits admit the transaction and
  wait for the loop; `consensus_v2_timeout_vote`, `shield_batch_finality` and
  the proxy's view parameters are refused with `rpc_validator_loop_active`.
  The unit example is `systemd/postfiat-validator-node.service.example`.
- Behind a genesis field: with `heartbeat_block_activation_height` set
  (`init-consensus-v2 --heartbeat-activation-height N`), the proposer makes an
  empty heartbeat block after `--heartbeat-ms` (default 300,000) without a
  block. Without it, heartbeat batches are refused and genesis hashes, batch
  ids and blocks are unchanged.
- Follow-ups without a height: #419 (`1e13d6b32`) lets finality waits read a
  tip file instead of opening the store, so waiting submits no longer starve
  a second process's writer; #421 (`c3cf4670b`) makes voters refuse a fresh
  batch above the 3,000,000-byte cap before writing it, stops the process on
  a loop error or panic so systemd restarts it, and prunes old vote requests;
  #434 (`8348b9a39`) keeps proposed transactions in the mempool until their
  block commits, so a sender's next transaction is accepted meanwhile, and
  passes pending transactions to the next height's proposer; #424
  (`a3cf10fe9`) refuses `private_action_submit` while the loop runs and
  reports `admission_switch` off.
- #428 (`deb4a3222`), for every proposer: a block's batch stays within the
  1 MiB compact payload cap (`MAX_BATCH_PAYLOAD_BYTES`), the rest waits for the
  next block, and each sender's pending transactions are ordered by sequence
  before the dry run, so entries of one sender that sit in the pool out of
  order go into one block instead of failing with `bad_sequence`. Admission
  still accepts only a sender's next sequence.
- #425 (`fb9b57c00`) no longer resends a vote request on a fresh connection
  after a read timeout, only after the peer closed the stream; #427
  (`04b6acff8`) returns the refusal a signer sent before closing instead of
  reporting the signer unreachable.

Wallet proxy and clients:

- #415 (`33528b47d`): the wallet proxy only forwards. Proposer choice,
  parent-readiness parameters and proxy timeout votes are removed. Without
  `RPC_FLEET` it forwards to `RPC_HOST:RPC_PORT`; with it, it rotates over the
  listed validators and moves to the next only when a connection fails before
  any request byte is written. Finality submits wait up to
  `FINALITY_TCP_TIMEOUT_MS` (default 120,000 ms). The pull request says not to
  deploy this proxy for validators that do not run the block loop, which
  includes `postfiat-wan-devnet-2` today ([Web Wallet](../wallets/web-wallet.md#config)).
- #441 (`371d45949`) and #459 (`3af04936b`): the proxy, `postfiat-rpc-sdk`
  (`--committee-file`) and the Python wallet SDK take FastPay quorum and
  members from the governed committee (`fastpay_recovery_committee`), not from
  the list of validators they reach; only committee members' votes and
  acknowledgements count.
- #414 (`9d267a551`): `ops/chain-watch` also alerts when no new block arrives
  for two heartbeat intervals; on a chain without heartbeat blocks it must run
  with `--heartbeat-seconds 0` ([Monitors](../validators/monitors.md#chain-watch)).

Keys, signer and rollout:

- #418 (`6cb2e320f`): in release builds, `transfer`, `batch-transfer` and
  `mempool-submit-transfer` (and their local `rpc` forms) need `--key-file`
  outside the data directory and never read `<data-dir>/faucet_key.json`;
  `init` and `init-consensus-v2` refuse to run without a faucet target; the
  Python `request_faucet_pft` requires `faucet_key_file`
  ([faucet runbook](../runbooks/faucet-testnet-transactions.md)).
- #420 (`41afbb860`): the signer's FastSwap guard refuses a cancel-apply
  without a matching cancel lock and an object version another swap holds;
  `validator-signer-lower-marks` needs `--committed-height` and keeps the
  signer's floor ([move guide](../runbooks/validator-signer-move.md)).
- #423 (`60049c264`) and #432 (`3c2f07712`): `safe_rollout` installs a staged
  two-user signer unit and starts it before transport and RPC, and its roster
  check reads the key from the signer's directory on a two-user host
  ([rollout](../runbooks/safe-validator-rollout.md)).
- #402 (`042d575bf`) and #416 (`05ccbc30a`): new records in a node's
  `owned_locks.wal` use a v2 format that releases before #386 refuse, and a
  torn last line is cut off before the next record is appended.
- #408 (`86ce9f3ed`): a validator marks itself stranded, and logs the
  snapshot-restore instruction, only when f + 1 active validators report a tip
  above its own and no longer hold its next block. #405 (`238e5b999`, merged
  before the 1 December review and not listed there) checks each pulled
  block's certificate against the registry the earlier pulled blocks produced,
  so a pull crosses a key rotation or an admission
  ([rollout](../runbooks/quorum-delivery-rollout.md)).

Behind a governed height or a genesis field:

- #401 (`c0460b3e6`): from `governance_bft_quorum_v1_activation_height`, a
  validator registry update is refused while another one is pending, a
  governance batch carries at most one, and an update must be able to activate
  on the current registry within 100,000 blocks
  (`validator_registry_update_pending`,
  `validator_registry_update_cannot_activate`). A pending update cannot be
  cancelled ([activation runbook](../runbooks/governance-bft-quorum-v1-activation.md)).
- #371 (`d9027a8cf`): from `block_clock_activation_height`, set only in
  genesis, each block carries the proposer's time (`block_time_ms`) and signed
  late attendance votes; a voter refuses a block whose time is not after its
  parent's or is more than 10 s ahead of its own clock. `block-attendance` and
  the `block_attendance` RPC read attendance, and the uptime feed uses metric
  v2 on such chains ([spec](../specs/validator-uptime-feed-v1.md)). A chain
  without the field produces the same bytes as before.

Checks and proofs:

- #412 (`ba39bd9fa`): Rust CI runs the seeded `postfiat-fuzz` invariant suite
  (every target, 256 iterations) on pull requests and pushes to `main`.
- #426 (`b1f5eb74d`): the Lean check pins each listed theorem's statement and
  the definitions it refers to by SHA-256 fingerprint, so a weakened statement
  fails it. #430 (`52a15182a`) adds general proofs that the merged timeout
  certificate rule never refuses an honest timeout quorum with at most `f`
  faulty validators, a `verifyCommit` agreement theorem and non-vacuity
  examples. They remain hand-written models with no mechanical link to the
  Rust code.
- #433 (`a97859759`) records the lane-export identity of `main` at
  `c3cf4670b`; the hosted identity check passed on `main` at `a97859759`,
  `371d45949` and `8348b9a39` (read 2 December). The identity row on
  [Network Status](network-status.md) still shows the last run read.
- #422 and #407 change a test and a local check script; #431 moves the wallet
  proxy to `ws` 8.23.1 (advisory GHSA-37g9-w4hg-h9qr) and fixes a compile
  error between #371 and #425; #411, #413 and #417 are handoff documents.

### Source changes after the observed release (2026-12-01)

Checked against `main` at `6814cbc97`. These merges are not a fleet rollout:
at this review no release had been cut from them, and the 30 November read
above predates them. A consensus change below applies only from its own
governed activation height; where that height is unset, existing blocks
replay unchanged.

Behind an activation height:

- #386 (`7e7a9e2d0`): from `governance_bft_quorum_v1_activation_height`, every
  signed governance action needs at least ⌊2n/3⌋ + 1 of the `n` active
  validators ([activation runbook](../runbooks/governance-bft-quorum-v1-activation.md)).
  Without a height, the same merge makes a block's committee the governed
  active set with its registry keys, not the genesis validator names, and
  makes a FastPay vote lock an input version across committees.
- #367 (`0bbd1d07f`): from `consensus_v2_timeout_qc_merge_activation_height`,
  a timeout certificate whose top prepare QCs name one block takes the one
  with the smallest certificate ID instead of being refused; the change also
  moves the verifying keys of three SP1 guests
  ([runbook](../runbooks/consensus-v2-timeout-qc-merge.md)).
- #365 (`60d33747a`): `fastpay-committee-prepare` builds a committee of any
  size from the governed validator set, and `status` and
  `fastpay-committee-check` report committee health. From
  `fastpay_committee_rules_v1_activation_height`, an install needs the BFT
  quorum of the active validators, members equal to the active set with their
  registered keys, at least 4 members and an order window of 1000 to
  1,000,000 blocks ([next-epoch runbook](../runbooks/fastpay-committee-next-epoch.md)).
  #404 (`6814cbc97`) makes that health count only active validators as
  eligible signers.
- #366 (`9aa76b4c1`): from `fastpay_recovery_v2_activation_height`, a FastPay
  v3 cancellation needs a quorum of cancel attestations (`owned_cancel_attest_v3`)
  whenever a committee can still certify the inputs, and the reveal rules
  are fixed for certificates from different signer subsets and for a full
  reveal table.
- #368 (`9119f856e`): from `navcoin_vault_safety_v1_activation_height`,
  NAVCoin redemptions round the base value down, backing capacity and the
  alignment reserve requirement round up, and a B23 facility mint is refused
  while its route is paused or its live value disabled
  ([runbook](../runbooks/navcoin-vault-safety-v1-activation.md)).

Without an activation height:

- #377 (`3bd944ed4`): a proposer moves on once a quorum holds the blocks it
  owes, and a returning validator pulls the blocks it missed from its peers.
  While versions are mixed, an old-version proposer still waits for every
  peer ([rollout](../runbooks/quorum-delivery-rollout.md)).
- #364 (`c7ace243e`): `deployment-validator-units-stage` writes the
  separate-signer units by default, the signer keeps the node's cross-phase
  vote rule, and the release build runs chains of 11, 12, 16 and 25
  validators ([move guide](../runbooks/validator-signer-move.md)). #389
  (`ac6583234`) keeps signer-owned FastPay input reservations across
  committee changes and imports.
- #390 (`f07e0ef21`): chain creation writes no spendable faucet key into a
  validator data directory, and release builds have no `faucet` command or
  RPC method ([faucet runbook](../runbooks/faucet-testnet-transactions.md)).
- #391 (`6b45fa224`): a genesis can set its native supply
  (`--native-supply-atoms` or the genesis file), tested at 100 billion PFT;
  the default stays 1,000,000,000 atoms. The web wallet, extension, WASM
  module and wallet proxy keep such amounts exact.
- #387 (`c6a136886`): consensus v2 loads only the certificates it references
  instead of scanning the full history.
- #363 (`fbe1c32c7`) and #385 (`27b0df753`): the uptime feed accepts two fresh
  observers that agree, and treats first-active dates before the window as
  equal ([spec](../specs/validator-uptime-feed-v1.md)).
- #380 (`e14e6c95c`) and #388 (`30346158b`): the lane-export identity of
  `main` at `9119f856e` is recorded; the identity check fails on `main` and in
  the release build when it moves, and the refresh script checks its inputs.
  The identity row on [Network Status](network-status.md) still shows the
  last run read.
- #362 (`079263e60`): `ops/chain-watch`, a stall alarm for an operator's
  machine ([Monitors](../validators/monitors.md#chain-watch)).
- #369 (`816b6fa34`) adds a Lean 4 model checker and bridge models; #366,
  #367 and #368 add their own Lean packages. All are hand-written models with
  no mechanical link to the Rust code.
- #396, #397 and #400 change tests only.

### Source changes after the observed release (2026-11-30)

Checked against `main` at `64409caa6`; these merges are not a fleet rollout:

- #350 (`31aee26f4`) streams the canonical audit export under an 8 GiB
  aggregate bound. Signed full snapshot import and transactional rebuild,
  including `--verify-only`, can pass the old 512 MiB ceiling from the release
  after `v0.5.0-devnet2`. The published v0.5.0 binary still refuses the
  height-2059 snapshot; see [recovery](../runbooks/signed-validator-snapshot-recovery.md).
- #351 (`64409caa6`) makes the uptime observer halve oversized block pages,
  down to one block, without skipping history. This is a script update, not
  evidence of a new validator binary running.
- #347 (`85b8be101`) keeps an empty implicit source-series line for a pending
  Solana burn of its own family and bucket, rather than an unrelated bucket
  in that family. Family lines and series without a bucket retain the
  family-wide fallback; this corrects settle-first/refund-second cleanup.
- #346 (`0a25ebe37`) records the `RUSTSEC-2026-0620` exception in `deny.toml`
  for the nightly-only AVX-512 backend of curve25519-dalek 4.1.3. It is a
  dependency-policy change, not a cryptographic-library upgrade.

The Foundation's 30 November handoff reports two public read servers and a
six-hourly signed snapshot. [RPC Overview](../rpc/overview.md#public-devnet-2-reads-2026-11-30)
records access and availability limits. That deployment is separate from the
six-validator observation above.

### 21 November 2026, after the rollout

Read from all six validators on 2026-11-21 after the rollout.

| Fact | Value |
| --- | --- |
| Chain | `postfiat-wan-devnet-2` |
| Source commit | `674dbb18a29931d9ae749d28270e3c6cc508795a` |
| `main` at the join | `90c02da76` |
| Code difference between the two | None. They differ in seven documentation files only |
| Release name on the hosts | `main-r64-20261121` |
| Binary SHA-256 | `95d5b237c991f57a9ea122e110f6a2d0c017bf9ca0a85315b2359ecba3b017d1` |
| Signed manifest SHA-256 | `e4f2b8ff5781d4358f88c75c380f6c05ed121445f725d507d8c9383b5b388784` |
| Height when the rollout finished | 1738, all six agreeing on tip and state root |

On 21 November the validators reported build revision `674dbb18`. `main` reaches that commit through the merge
`90c02da76`, which adds documentation and changes no code.

## How this state was reached

From 28 September to 21 November 2026 the validators ran releases cut from private release
branches, while `main` moved separately. By 21 November the validators had 112 commits `main`
lacked and `main` had about 1,360 commits the validators had never run.

On 21 November 2026 the two were joined:

1. **Build.** The joined source (`674dbb18a`) was built into the binary above.
2. **Replay.** On an offline copy of a live validator's data, the new binary verified the
   finalized checkpoint, re-verified all 1,734 blocks from genesis, and passed the full state
   verification. Tip and state root equalled those of all six live validators.
3. **Rollback check.** The previous binary read the same data after the new one had used it,
   and again after the first upgraded validator had proposed a block.
4. **Rollout.** One validator at a time, in the order 1, 0, 2, 3, 4, 5, from 19:58 to 20:19 UTC.
   After each host all six agreed on height, tip and state root. The previous binary, units and
   manifest stay installed on every host.
5. **Mixed-fleet tests.** A test transaction was finalized with six accepted receipts at one
   new and five old (height 1735, proposed by the new version), at three and three (1736), with
   an old proposer and new voters (1737), and on the fully upgraded fleet (1738).
6. **Join.** The joined source was merged into `main` (`90c02da76`).

## The archive

Before any branch was deleted, every branch tip in the public repository and in the private
repository was tagged in the private repository under `archive/20261121/`. There are 345 such
tags, each verified to point at the identical commit. Nothing was discarded.

- `archive/20261121/public/<branch>`: a branch that was in this repository.
- `archive/20261121/private/<branch>`: a branch that was in the private repository.
- `archive/20261121/INDEX`: the inventory. One row per branch with its category, what it holds,
  and the evidence for that call.

To bring a line of work back:

```bash
git fetch <private-remote> tag archive/20261121/private/<branch>
git switch -c <new-branch> archive/20261121/private/<branch>
```

Then open a pull request against `main`.

Of the 345 archived branches, 106 were already contained in `main`, 3 were superseded, 103
were backup snapshots, and 133 hold code or documents that are **not** in `main` (111 code, 22
documents only). The 111 code branches reduce to 64 distinct lines of work. Each needs a decision: merge it or leave
it archived. The inventory lists them.

## Where the bridges run

For the replacement vault and verifier see [testnet-1 bridges](network-status.md#usdc-bridges). The service locations below are historical.

On 21 November 2026 every bridge service was moved to one checkout of `main`, at commit
`7e67fc292`, one at a time, each followed by a check.

!!! note "2026-11-25: not all services run unmodified `main`"

    At the 25 November handoff (state of 24 November, 22:30 UTC) the relay host ran local edits,
    recorded on the branch `ops/relay-host-live-edits-20261125` and in #229 and #230,
    and the Solana payout service ran a bundle of the second exit release plus a speed-up
    (`c033278b`). Moving them back to unmodified `main` was open in that handoff.
    Source check on 30 November: #229 is included through `473c90149`
    (25 November), and #230 through #234. No bridge checkout was re-read.

!!! note "2026-11-26: proofs only during a daily session"

    The proving machines that ran all day were stopped. A proving session runs during a daily
    window, planned for 17:00 to 19:00 UTC; outside it Solana deposits and both withdrawal paths
    (Solana and Ethereum) are closed on purpose. On 26 November the daily timers were not enabled
    and the window's launcher (#257) was not merged
    ([26 November handoff](handoff-2026-11-26.md)). At 17:13 UTC that day the window was not
    open: the Task Node showed Solana deposits and withdrawals closed. #257 was merged into `main`
    on 27 November at 00:41 UTC; by the 27 November handoff it is not deployed.

| Service | Before | Check after the move |
| --- | --- | --- |
| Solana deposit relay, wallet API, health, re-anchor, prover tunnel | A private branch | A real 0.02 USDC deposit from Phantom was credited in 122 seconds, with no relay restart |
| Ethereum deposit bridge and wallet proxy | A private branch from 13 November | The route reports ready on the new process; a wallet request through the Task Node relay returns the chain height |
| Withdrawal (payout) and faucet | A private branch from 16 November | Both listen and answer; the payout service reports ready. No real withdrawal was sent on 21 November |

The source for each deployed contract, Solana program and proof key is mapped in
[Bridge Audit Map](bridge-audit-map.md).

### Found during the move

- **Ethereum deposits had not been credited since 19 November.** The bridge built its claims
  with a validator binary four releases old, and the chain rejected them, while the bridge kept
  reporting ready. Two deposits of 10 USDC each were waiting, one for two days. The bridge now
  uses the current binary; both were credited at heights 1741 to 1745 and confirmed on the
  validators.
- **The daily price-reading job was failing.** It refused to run because the validator binary
  was not the one it pins. A B24 reading (epoch 9) was submitted at height 1842 on 23 November;
  none followed up to height 1897 (read-only read, 25 November). At that time the job pinned the
  `sol-exit-r1` node binary while the fleet ran `04600868`
  ([25 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-25.md)).
  Since #235 the job selects its release from the fleet; epoch 10 (NAV per unit 1.006077,
  submitted at height 1901) is finalized (read-only `nav_reserve_proof_status`, 26 November).
  On 30 November, `ops/b24-live/known-releases.txt` in reviewed `main`
  still lists only `sol-exit-r2` and `sol-exit-r3`, neither the observed
  `9f04bf2a` build. This checkout's release allowlist therefore does not
  authorize the observed fleet binary. The job host's allowlist was not read.
  The fresh `status.active_nav_profiles` reports B24 epoch 12 with
  `nav_per_unit=1009359`; this is not evidence of the job's current health.
- **Not checked:** a real Ethereum deposit and a real Ethereum withdrawal after the move; none is
  recorded up to 25 November. Real Solana withdrawals ran on 23 and 24 November
  ([Current State](chain-state-current.md)).

## B24 Schwab reading

Recorded 2026-11-23 from a live read of all six validators.

- **Fleet observed.** All six ran `sol-exit-r1`: binary `d46376ff131e941cd271632d79eb5cfe4a22269d31588bd24caddda962d3e39e`,
  source `71dbc9b3`, which is on `main`. This supersedes the table above for the binary. Its
  own record belongs to the Solana exit release.
- **Last reading.** B24 epoch 9, NAV 1.006419, finalized at height 1844 (submit 1842, finalize
  1843, pricing 1844, each accepted on all six).
- **Where the code is.** The TEE Schwab reader moved from the `navstrategies` repository into
  `tools/nav-reserve-proof/schwab-tee/`, and the pipeline in `ops/` uses only this repository
  ([PR #220](https://github.com/postfiatorg/postfiatl1v2/pull/220), not merged on 2026-11-23).
  Operating guide: [B24 Schwab NAV Reading](../runbooks/b24-schwab-nav-reading.md).
- **Still on the old path.** Until PR #220 is merged and a new proof profile for the moved
  enclave is qualified, the 17:55 UTC timer captures from the `navstrategies-now` checkout.
- **Validator outboxes.** Five validators had `certified-send-outbox` entries owned by `root`
  since 21 November 13:30, which blocked proposals through them. Ownership was corrected on
  2026-11-23; the cause is not established.
- Details: [handoff 2026-11-23](../handoffs/2026-11-23___claude__b24_schwab_reading_restored_and_reader_moved_into_l1.md).

## Keeping it true

Before a release, check that the commit being built is on `main`:

```bash
git merge-base --is-ancestor <commit> origin/main && echo on-main
```

After a release, compare every validator's `build_git_revision` with `main`, and update the
table above. If they differ, that is an incident, not a state to leave.
