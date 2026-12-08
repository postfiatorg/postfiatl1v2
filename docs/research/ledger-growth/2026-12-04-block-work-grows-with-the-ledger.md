# Why block work grows with the ledger, 4 December 2026

**Question.** Why does applying a block on `postfiat-wan-devnet-2` get slower as the
chain runs?

**Answer.** Every block decodes, hashes, encodes and writes the whole ledger, and that
work grows in a straight line with the ledger's size: from a median of 20 ms per
block early in the chain to 584 ms at the tip. The ledger grew ten times in one burst
of FastPay payments, and 87.8 % of it at the tip is `fastpay_version_fences`.

## What was measured

- **Code:** an opt-in per-block profile in the node's whole-chain replay
  (`postfiat-node verify-blocks`), added in `704888314` and `dd6082853` on branch
  `perf/ledger-growth-profile-20261204`, from `main` at `b55e4f0a2`. With the
  profile off, nothing changes.
- **Data:** all 2,259 blocks of the public snapshot
  `postfiat-wan-devnet-2-h2259-20261203T083010Z.tar`. Both runs matched every
  block's state root and receipts.
- **Machine:** one core of a 16 vCPU AMD EPYC-Genoa server with 31 GB of memory,
  shared with other work. Two runs; on the last 50 blocks every step of run 2 is
  within 5 % of run 1.

## Numbers

| Measure | Early in the chain | At the tip |
| --- | --- | --- |
| Ledger size | 4.4 MB at height 1,915 | 47.3 MB at height 2,259 |
| Decode, state root, encode and write of the four state records, median per block | 20 ms (blocks 100 to 150) | 584 ms (last 50 blocks) |
| Executing a block with one transaction and no FastPay effect, median | 1.0 ms (heights 1,700 to 1,900) | 14 ms (heights 2,100 to 2,259) |
| `fastpay_version_fences` | 39 records at height 1,000 | 777 records, 41.5 MB, 87.8 % of the ledger |

The 584 ms is run 1; run 2 gives 580 ms. Each fence keeps its whole payment
certificate, which is 40.8 of the 41.5 MB. On the validator's real path at the tip, adding up the parts
measured on the tip store gives about 3.0 to 3.3 s of whole-ledger work per block
for a voter and 3.4 to 4.2 s for the proposer.

## How to repeat

From a checkout of `dd6082853` or later, on Linux with `taskset` and GNU `time`:

```
cargo +1.95.0 build --locked --release -p postfiat-node --bin postfiat-node
cp target/release/postfiat-node ./node-profile
python3 scripts/release-replay-check ./node-profile --work-dir replay
benchmarks/ledger-growth-profile-20261204/runs.sh ./node-profile replay/store out 15
python3 benchmarks/ledger-growth-profile-20261204/summarise.py out/profile \
  --runs out/baseline.json out/profiled.json \
  --compare benchmarks/ledger-growth-profile-20261204/blocks.tsv
```

`release-replay-check` takes the snapshot that the archive's `latest.json` names when
it runs, so a later snapshot gives more rows. The packet's README has the details.

## Not measured

- The path was not timed on a live validator: the 3.0 to 4.2 s figures are parts
  measured on the tip store, multiplied by how often the code runs each part.
- One server core is not a live 2-vCPU machine.
- The ledger's size at 10 and 100 times today is arithmetic from the fitted lines.
- Why execution of the same kind of block also grew was not traced.

## Links

- [#506](https://github.com/postfiatorg/postfiatl1v2/pull/506) (draft): the profile,
  the packet `benchmarks/ledger-growth-profile-20261204/` and the proposal
  `docs/architecture/ledger-growth-and-consensus-state.md`, on its branch.
- The proposal's steps were then built on `main`:
  [#540](https://github.com/postfiatorg/postfiatl1v2/pull/540) reuses ledger reads and
  state roots across validator block stages,
  [#554](https://github.com/postfiatorg/postfiatl1v2/pull/554) adds the new chain's
  state engine as a standalone library,
  [#565](https://github.com/postfiatorg/postfiatl1v2/pull/565) keys the carried-over
  ledger by record identity and verifies FastPay replay, and
  [#572](https://github.com/postfiatorg/postfiatl1v2/pull/572) shares keyed FastPay
  certificate bodies and compacts the fence indexes.
- [Ledger State By Key v1](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/ledger-state-by-key-v1.md): the new chain's
  state stored by key.
