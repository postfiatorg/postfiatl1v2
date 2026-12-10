# Network Status

**Rehearsal archive compatibility.** Rehearsal archives containing public-payer issued Internal or Exit actions require their original decoder. This includes rejected and mixed batches, historical commits and snapshot replay. Bare-schedule native payments and issued deposits retain base validation. The integration specification lists the affected relay and wallet records.

**Guidance reviewed 2026-12-02; latest fleet observation 2026-11-30.**
This page summarizes recorded observations and separately labels newer source
work. It is not a live query. The full, dated operating log is
[Current State](chain-state-current.md); when the two disagree, the log wins.

## In one paragraph

Post Fiat L1 runs one network today: `postfiat-wan-devnet-2`, a controlled
devnet (developer network) run by six Foundation-administered validators. The
source code is public; the 30 November review does not establish admission
of any outside voting validator. The [operator guide](https://postfiat.org/run-a-validator/)
labels public read servers and outside-operator admission as unavailable in
its 28 November status note. It is not a production mainnet, no public testnet is
open, and the software has not been externally audited. Do not put real value
on it. See [Security](../security/index.md) for the audit and release-gate
position.

PFSH03 post-quantum private payments run on this devnet: by the handoff of 27 November they were activated at block 1910 and used end to end from the signed Mac app, and blocks 1912 to 1914 hold one shielded deposit, one private payment and one exit (read on 27 November). Deposits and exits expose the public account and amount. A payment exposes its asset, fee, inclusion time and tree. Its sender account stays off the wire. [Private payments](../quantum/private-payments.md).

## Network facts

| Item | Value | Source |
| --- | --- | --- |
| Chain ID | `postfiat-wan-devnet-2` | [Current State](chain-state-current.md) |
| Genesis hash | `ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9` | [Current State](chain-state-current.md) |
| Validators | 6, all Foundation-administered in the 30 November observation; no outside voting admission established | [Cobalt](../governance/cobalt.md), [Public Operator Runbook](../runbooks/public-operator-runbook.md) |
| Block finality | Consensus v2 (prepare/precommit with a commit quorum certificate) | [Finality](../architecture/finality.md) |
| Quorum | 5 of 6 (`q = floor(2n/3) + 1`; tolerates `f = 1` faulty validator) | [Finality](../architecture/finality.md) |
| Validator-trust governance | Cobalt last verified at height 924; it ratifies validator-registry and trust-graph changes only and does not order or finalize blocks | [Cobalt](../governance/cobalt.md) |
| Signatures | ML-DSA-65 (FIPS 204) for accounts and validators | [Addresses, Keys And Signatures](../integrate/addresses-keys-signatures.md) |
| Native asset | PFT; 1 PFT = 1,000,000 atoms; fees burn | [Exchange Integration Guide](../integrate/exchange-guide.md#fees) |

## Last recorded release and height

<!-- component-observations -->

| Component and evidence | Chain / height | Last observed | Result |
| --- | --- | --- | --- |
| [Validator release](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/chain-state-current.md) | postfiat-wan-devnet-2 / 2059 | 2026-11-30 04:23:40–04:24:51 UTC | Six validators on v0.5.0-devnet2, one tip and state root |
| [Validator-trust authority](https://github.com/postfiatorg/postfiatl1v2/blob/003af00011c6af086f14f4d4017e450a11eaf45f/docs/governance/cobalt.md#current-controlled-devnet-state) | postfiat-wan-devnet-2 / 924 | 2026-08-26 06:35:50 UTC | Cobalt last verified active for validator trust |
| [Lane-export proof identity](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45938002025) | Source build / n/a | 2026-11-27T04:22:33Z | Unverified (workflow failure, comparison failure) |

[Observation records, source revisions, artifacts and observers](component-observations.json)

<!-- /component-observations -->



On 2026-11-30, read-only `status` and `server_info` agreed on all six
validators at height 2059. The observed binary matches the x86_64 asset of
[v0.5.0-devnet2](https://github.com/postfiatorg/postfiatl1v2/releases/tag/v0.5.0-devnet2),
published on 2026-11-28 at 19:36:29Z, release sequence 3.
[Current State](chain-state-current.md) records the complete values and
per-validator request times; [Master State](master-state.md) records lineage.

| Item | Value at the 2026-11-30 read |
| --- | --- |
| Running deployment | `v0.5.0-devnet2`; fleet label `train-a-r9` in the release notes; build `9f04bf2a`, profile `release` |
| Source | `9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`, an ancestor of reviewed `main` at `f6fd31608` |
| Node binary SHA-256 | `318a18b32195913e3b8ef477b4a30aa1043fe31ae6ad75bcf41224fb7c418e89`, all six |
| Deployment manifest SHA-256 | `9968477254718910a812305218f333e319c07be078925684a6afbf5fd760e056`, reported verified by all six |
| Latest observed height | 2059; state root `21cdfa5ce82d1…`, tip `8a7dbbf70a22…`, all six |
| Observation interval | 2026-11-30 04:23:40–04:24:51 UTC; empty mempools; validators 0–4 through local forwards, validator 5 through SSH to loopback |
| Earlier observations | `pq-r3` at 1915 (27 November), `sol-exit-r3` at 1906 (26 November); retained as dated history in Current State |

Source checked on 30 November: Train A merged as #295 on 27 November at
19:42:08Z and is included in the release. Its asset gate, NFT scaling and
FastPay fee rules activate separately by governed height; these two RPCs do
not expose their activation heights. Code inclusion is not proof of activation.

The release notes disclose that one person holds the three release keys;
2-of-3 signatures are not independent-operator approval. They also distinguish
the scripted fleet rollout from `postfiat-node upgrade` qualification on a
read replica and test-chain validators. The 28 November rollout date is
reported in the owner's handoff, not re-established by this read.

A merge is not deployment evidence. The latest lane-export identity result
retained in the observation table is the failed 27 November run at
`99e05d1dc`, not a claim about every later build. It was not re-run or
re-qualified by this docs pass. Since #380, `main` records its identity, and
the check fails on `main` and in the release build when the identity moves.
#433 recorded the identity of `main` at `c3cf4670b`; the hosted check passed
on `main` at `a97859759`, `371d45949` and `8348b9a39` (read 2 December).

The chain makes blocks only when there are transactions to order, so height
does not advance with wall-clock time. A height that has not moved for days is
normal on this devnet. On `main` since #374, validators running
`transport-validator-node` make blocks themselves and, on a chain whose
genesis sets `heartbeat_block_activation_height`, an empty heartbeat block
after five minutes (by default) without one. Neither applies to this devnet:
its genesis has no heartbeat height and `v0.5.0-devnet2` predates the block
loop.

## USDC bridges

**Evidence boundary, reviewed 2026-11-30.** The bridge observations below
are dated history from 23–27 November. This pass did not query bridge
readiness, prove a withdrawal, inspect Task Node configuration or run a
refund. A newer validator binary alone establishes none of those facts.

Both routes are part of this controlled devnet. The Solana route runs with
small caps, and its withdrawals have not been announced publicly.

**Proving-session reports, 26–27 November (not re-checked on 30 November).**
Reported in the owner's handoffs: the cost-saving plan was a daily
17:00–19:00 UTC proving session, with Solana deposits and Solana/Ethereum
withdrawals waiting outside an available session. The 26 November session
was not open at 17:13 UTC. The launcher #257 merged on 27 November at
00:41 UTC, including the earlier GPU request/alert and Vast fallback changes;
the 27 November handoff did not report its deployment. That handoff also
reported the opening-hours screens and `L1_PROVING_WINDOW_UTC` deployment
work outstanding. Those observations do not establish today's configuration
or guarantee a session every day.
[26 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-26.md);
[27 November handoff](../handoffs/2026-11-27___antigravity__pfsh03_merged_big_milestone_specs_and_wave1_to_dravlic.md).

- **Solana USDC, both directions.** Deposits mint pfUSDC through the Task Node;
  withdrawals burn pfUSDC and pay USDC on Solana. Withdrawals have run since the
  first exit release (rules from block 1841, 2026-11-23); since the second
  (block 1890, 2026-11-24) every Solana deposit batch can be withdrawn, a burn
  that cannot be paid has a refund path, and each validator reviews a
  settlement itself before it signs. Since `sol-exit-r3` (2026-11-25) a
  payout or refund settles with five of six validators. Real withdrawals of
  0.30, 0.30 and 4.00 USDC were paid and settled on 24 November. During the roll of
  `sol-exit-r3`, from 21:03 to 21:32 UTC on 25 November, withdrawals were
  closed.
  Limits reported in the owner's handoff of 26 November: one withdrawal spends one deposit batch; withdrawals below 0.30
  USDC were refused; the vault then accepted 25 USDC more; a withdrawal took about
  four minutes once a proving session is running; cancel is refused while the
  route is paused. Not yet run on the live chain: a cancel and refund, a
  settlement with one validator down, and a withdrawal proved in the daily
  session (26 November handoff). The services read Solana through free public
  endpoints.
- **Ethereum USDC.** The deposit bridge, wallet proxy and payout service were
  up at the 23 November handoff. Two deposits stuck since 19 November were
  credited at heights 1741–1745 after the 21 November move. No real Ethereum deposit or withdrawal is
  recorded since then.
- **Where the services run.** On 21 November every bridge service was moved to
  one checkout of `main` ([Master State](master-state.md#where-the-bridges-run)).
  At the 25 November handoff (state of 24 November, 22:30 UTC) the relay host
  ran local edits recorded on the branch `ops/relay-host-live-edits-20261125`
  and in #229 and #230, and the payout service ran a bundle of
  the second release plus a speed-up (`c033278b`, on `ops/sol-exit-r2-speed`).
  That handoff left moving both back to unmodified `main` open. Source
  check on 30 November: #229 is included through `473c90149` (25 November)
  and #230 through #234; this does not establish the bridge hosts' checkouts. The proving machines that ran
  all day were stopped on 26 November; proofs come from the daily session above.

Sources: the [26 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-26.md),
the [25 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-25.md),
the [23 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-23.md),
[Master State](master-state.md) and the [Bridge Audit Map](bridge-audit-map.md).

## This week's source and application changes

**Merges of 1 to 2 December, reviewed 2026-12-02 against `main` at
`86ce9f3ed`.** At this review no release had been cut from them, and the
30 November fleet read above predates them. Validators can now make blocks
themselves: `transport-validator-node` runs a block loop that shares
transactions with every peer, puts many in one block and changes view on its
own timer (#374, with follow-ups #419, #421, #424, #425, #428 and #434). The
wallet proxy only forwards and no longer chooses a proposer or skips rounds
(#415); its pull request says not to deploy it for this devnet's validators
before they run the loop. The proxy, the Rust SDK and the Python wallet SDK
take FastPay quorum from the governed committee (#441, #459). Release builds
need an explicit key file outside the data directory for transfers, and
`init` needs a faucet target (#418). Behind a genesis field: heartbeat blocks
(#374) and block time with late votes (#371). Behind the governance BFT
height: one pending validator registry update at a time (#401). Each item is
listed in
[Master State](master-state.md#source-changes-after-the-observed-release-2026-12-02).

**Merges of 30 November to 1 December, reviewed 2026-12-01 against `main` at
`6814cbc97`.** At this review no release had been cut from them, and the
30 November fleet read above predates them. Consensus changes wait behind their
own governed activation heights: a BFT quorum for every governance action
(#386), merged same-block QCs in timeout certificates (#367), the FastPay
committee rules v1 (#365), FastPay v3 recovery with cancel attestations (#366)
and NAVCoin vault rounding (#368). Without a height: a proposer moves on once a
quorum holds its blocks and a returning validator pulls what it missed (#377);
generated units default to the separate signer (#364); chain creation keeps
the spendable faucet key out of validator data directories and release builds
have no `faucet` command or RPC method (#390); a genesis can set its native
supply (#391). Each item, with its activation height and runbook, is listed in
[Master State](master-state.md#source-changes-after-the-observed-release-2026-12-01).

**Reviewed 2026-11-30.** #334's block-log and catch-up fixes are included in
`v0.5.0-devnet2`, but that release still refuses the height-2059 full snapshot
at its separate 512 MiB canonical-export bound. #350 (`31aee26f4`) fixes
signed import and transactional rebuild/verify-only from the release after
`v0.5.0-devnet2`. Pruned snapshot seeding remains open in
[#320](https://github.com/postfiatorg/postfiatl1v2/issues/320) (read 30 November).
See [snapshot recovery](../runbooks/signed-validator-snapshot-recovery.md).

The Foundation's 30 November deployment handoff reports two public read
servers using the release's replica profiles, plus a six-hourly signed full
snapshot. They do not admit outside voting validators. The earlier fleet
read did not test replica deployment or NFT-read performance. See
[RPC Overview](../rpc/overview.md) for addresses and limits.

Reported in the owner's handoff of 30 November: Task Node's Profile →
Portraits migration moved old-chain NFTs to this chain, while new portraits
still minted on the old chain and new-chain NFT transfer signing in the
browser remained incomplete. The same handoff reports a 29 November Hive
governance session and operator-run replay, not an independent replay or
on-chain policy activation.
[Owner's handoff](https://github.com/postfiatorg/postfiatl1v2/blob/e84092bd6ba2031c0faa354dd5fb6d8a5474b68d/big_milestone/STATUS-2026-11-30.md).

## Other running components

- **Storage.** The transactional `redb` storage engine has been active on the
  devnet since height 930 (2026-08-31). The storage-scaling milestone's offline
  qualification packet (gate G5) passed on 2026-10-23 for source `86706699`,
  binary `eea96ba6…`. G6 remains open; this packet does not automatically
  qualify later binaries. See [State And Storage](../architecture/state-and-storage.md).
- **FastPay and FastSwap.** FastPay's epoch-2 recovery committee was installed
  at height 1123 (2026-10-12). The FastSwap service ran at committee epoch 2
  on all six validators from 2026-10-21; it was not re-read for this review.
  These are certificate lanes beside
  block consensus; see [Settlement Lanes](../architecture/settlement-lanes.md).
  Validator 5 holds a FastPay certified payment without signing since its key
  rotation and answers with an unsigned held-effect receipt; #239, merged on
  25 November, makes the wallet proxy end the delivery on that receipt
  (26 November handoff).
- **Validator keys.** The recorded fleet uses software key files. Main now
  implements a separate signer process with a Unix socket, peer-UID checks and
  a durable double-sign guard. Unit generation for the signer, RPC and transport
  services is implemented; its qualified deployment under two users remains open. HSM
  custody is not implemented. See the
  [signer policy](../runbooks/public-rpc-operator-policy.md#validator-signer-process).
  File-signer mode needs `--unsafe-devnet-file-signer`. Services on JSON/JSONL
  or not-yet-activated storage need `--unsafe-devnet-json-storage`; that flag
  bypasses the startup check and does not select JSON storage. Past the
  storage activation height it changes nothing. Generated units now default
  to the separate signer and carry neither flag; the live six still run the
  key-file units ([move guide](../runbooks/validator-signer-move.md)).
- **Private wallet path.** PFSH03 payments were made end to end from the
  signed Mac app at blocks 1912 to 1914 (27 November handoff; the blocks were
  read on 27 November). The Task Node's private relay for them (tasknode #444)
  is merged and, by that handoff, not deployed. For the Orchard pool, public
  submission of shielded actions was off on every validator at the 23 November
  handoff. See [Private payments](../quantum/private-payments.md) and the
  [readiness milestone](../plans/active/user-proven-shielded-actions-milestone.md).

## Implementation and deployment boundaries (reviewed 2026-11-30)

The [PFT token on Base](../architecture/pft-token-on-base.md) and
[genesis external lane](../architecture/genesis-external-lanes.md) have contract,
release, checkpoint-source and watcher implementations. The November 5 record
demonstrates checkpoint observation/signing on Base Sepolia. On 2026-11-06 the
first real Base Sepolia Lock was released into native PFT on a local
six-validator fleet, refused on resubmission, and the watcher reported it
backed ([record](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/listings/coinbase/pft-erc20-release-path-qualification-20261103.md#base-sepolia-rehearsal-2026-11-06-part-2-the-release-on-a-local-fleet)). The
native half of the reverse route is implemented behind the genesis switch
`exports_enabled`, default off. The lane export proof program and its relay
were merged into `main` by 2026-11-11; the Base verifier deployment and any
deployment of the export prover and relay remain open. These are source/test results, not a Base mainnet
deployment or activation on `postfiat-wan-devnet-2`.

The [listing milestone](../plans/active/pft-erc20-base-listing-milestone.md)
leaves P2.5 open on the lock audit. That is the remaining Phase 2 qualification
item, not the only launch gate: token allocation and migration decisions, the
production Safe and contracts, the genesis plan and release qualification remain
separate. The [audit package](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/listings/coinbase/pft-token-audit-package-20261106.md)
is ready for quotes; no external audit report is recorded.

## Access

**Public reads, reported deployed 2026-11-30:** `postfiat-wan-devnet-2` is
served at `https://rpc.testnet.postfiat.org/l1v2/rpc` and
`https://archive.testnet.postfiat.org/l1v2/rpc`. Followers use raw TCP
`192.248.151.4:27700` or `96.30.195.78:27700`; these replicas serve read-only
methods, not transaction submission. See [RPC Overview](../rpc/overview.md#public-devnet-2-reads-2026-11-30)
for the protocol, shared-upstream and refresh limits. Validator RPC itself
remains loopback-bound ([operator policy](../runbooks/public-rpc-operator-policy.md)).

The bare `/` path on those hostnames still serves the separate, postfiatd
PFT Ledger. Use `/l1v2/rpc` for this chain; older governance references to
the root endpoint are unchanged. Public reads and snapshot seeding are not
admission to the voting committee. For local experiments see
[First Day](../start/first-day.md).

## What is still open

- **Gate Zero** (Z1–Z3) is open: no community-facing step starts until all three
  close. See [Testnet Path](testnet-path.md).
- **Release gates:** the [Release Gate Inventory](release-gate-inventory.md)
  records 4 done, 16 open and 1 unknown **on 2026-09-01**. It is a historical
  inventory, not a recomputed total for the current source or candidate.
- **External audit:** none is recorded in this repository. See
  [Security](../security/index.md).

## How to keep this page current

Update this page when a release is deployed or a fleet observation changes the
facts above. Copy fleet values from [Current State](chain-state-current.md)
or a newer dated operator handoff. Retain the observation date separately from
the documentation review date. Cite source changes to their existing milestones and keep implementation,
qualification and deployment claims separate. A docs refresh is not a fleet probe.
