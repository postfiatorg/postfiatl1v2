# Ledger transition experiments

See the [research specification](../../docs/specs/ledger-transitions-v1.md) for the two sample programs, the conditions for replacing a global check and the proposed comparison between current Rust, hand-written Rust and generated Rust. The Rust examples here measure existing validators on synthetic ledger fragments. One example signs a local test payment. A separate batch experiment translates one instruction to Rust. No sample runs a node or sends traffic.

## Reproduce

Use a full checkout of the catalog branch with the public main history available locally. The runner exports the source revision listed in [environment.json](sample/environment.json) and copies the three examples into a temporary build tree. It inserts two timing wrappers in that copy of the execution crate. It never edits the checkout. Use Python 3.11+, Git, tar, Rust 1.95.0 with Cargo dependency access and Lean 4.20.0 for the separate model. Run from the repository root.

```sh
b=benchmarks/ledger-transitions
python3 "$b/run.py" --check "$b/sample"
python3 "$b/run.py" --check "$b/repeat"
python3 "$b/loop_probe.py" --check "$b/loop"
python3 "$b/order_probe.py" --check "$b/order"
python3 "$b/batch_probe.py" --check "$b/batch"
python3 "$b/batch_probe.py" --check "$b/batch-repeat"
python3 "$b/archive_mix.py"
python3 -m unittest discover -s "$b" -p 'test_*.py'
python3 "$b/run.py" --run /tmp/ledger-transitions-trial-01
python3 "$b/loop_probe.py" --run /tmp/ledger-transitions-loop-01
python3 "$b/order_probe.py" --run /tmp/ledger-transitions-order-01
python3 "$b/batch_probe.py" --run /tmp/ledger-transitions-batch-01
lean +leanprover/lean4:v4.20.0 -DwarningAsError=true "$b/Effect.lean"
```

Use a new directory for every trial. The first [sample](sample/environment.json) was assembled in stages, with the signed example run separately. The [repeat](repeat/environment.json) used the integrated runner. Each has 320 measured rows. The nested timer adds 80 and the reversed order experiment adds 160 and the isolated batch adds 48 pairs twice, for 976 measured rows across 13 CSV files. All data came from the same shared host. The optional environment variable `CARGO_TARGET_DIR` can point at a reusable build directory.

The check command validates the source and raw data hashes, revision, row ordering, counts and positive durations. The hashes detect accidental changes. They cannot authenticate an external producer. Neither scores nor timings are CI thresholds.

| CSV | Mutation | Full check | Local subset |
|---|---|---|---|
| [lines](sample/lines.csv) | Two known slots, one atom | Asset and NAV state | Two trustlines |
| [keyed](sample/keyed.csv) | One owner by NFT ID | NFT state | One NFT |
| [default](sample/default.csv) | Same NFT operation on default collections | NFT state | One NFT |

### A one-instruction compiler experiment

[The input](move.ledger) transfers seven units between two existing balances. The [translator](batch_probe.py) accepts just that pair of fields and a positive unsigned 64-bit integer. It emits Rust for a standalone example and checks the hash of the copied validator loop before compilation. The [benchmark](batch.rs) fixes the reference amount at seven. Changing the instruction would also require changing the reference and fixture. Changing a called helper outside the loop would require a new review of the assumptions. The generator does not validate those dependencies.

Both arms time a parent clone and full asset validation, ten transfers and a final full asset validation. The reference rebuilds an asset lookup and runs the original trustline loop after every transfer. The generated function checks the two updated rows in ledger order. The example aborts on an invalid input. There is no recovery, persistence, fee or account processing. Both arms assume the slot numbers are known and the only asset is USD. The harness asserts equal final Rust states outside timing.

One process alternates which arm runs first, with one warmup pair followed by 12 measured pairs per size. [Measurements](batch/batch.csv) are in nanoseconds. The [metadata](batch/batch.json) pins sources, command and compiler. The ratio is the median of 12 reference times divided by their paired generated times. A ten-transfer batch can save ten of twelve scans. A different batch length changes that fraction.

| Rows | Reference ms | Generated ms | Median ratio | Reference first | Generated first |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 2.0835 | 0.4134 | 5.006 | 5.355 | 5.000 |
| 1,000 | 24.6457 | 4.2425 | 5.813 | 5.908 | 5.787 |
| 10,000 | 273.8344 | 46.3657 | 6.004 | 6.079 | 5.951 |
| 50,000 | 1502.9488 | 255.7593 | 5.874 | 5.807 | 5.917 |

A [repeat build](batch-repeat/batch.csv) gave a median ratio of 6.030 at 50,000 rows. Both samples used the same host. See the [repeat configuration](batch-repeat/batch.json).

### Archive context

[Count the transaction kinds](archive_mix.py) in the pinned [archive measurements](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/benchmarks/ledger-engine/blocks.csv). The script counts exact occurrences of `issued_payment` in the pipe-separated block lists. It finds 37 across 36 of 2,259 blocks. Four of those blocks also changed route state. Neither the list of changed collections nor the transaction kind establishes that a particular payment changed only two balances.

### Signed payment

[The signed trace](sample/signed.csv) times the native execution handler with its checks enabled. [The timing wrappers](instrument.py) bracket the two existing validation calls, returning the original results. [The fixture](signed.rs) resets the parent before each measurement, replays the same signed transaction, then checks acceptance, sender sequence and balances. All seeds are public test constants. Never fund the derived addresses. Do not use the fixture outside this process.

The CSV gives whole-handler nanoseconds and the two disjoint intervals inside the handler. The summary takes the median of per-trial percentages. These intervals are included in the total. The surrounding script omits the outer fixture reset, key generation, signing, persistence, consensus and networking. No timer subtraction or outlier removal is applied.

[The loop measurement](loop/loop.csv) adds a timer around ID set construction and the trustline loop in another disposable copy. The timer stops before the next validation step and excludes the later destruction of the set. At 50,000 lines the loop took a median 116.98 ms of a 120.09 ms handler. This is nested inside asset validation. The [loop metadata](loop/loop.json) records the revision, toolchain, command and hashes.

### Isolated checks

Each trial starts from a prechecked parent. The line index is iteration × 7,919 modulo size. The recipient is half a table away. The token uses the same index in mint order. There is one warmup then 20 measurements at each of four sizes. Each CSV has 80 measured pairs. Timers use elapsed nanoseconds. Copy plus edit excludes disposal. Odd iterations check the local subset first and even iterations check it second. Compare medians by order before drawing conclusions about caches. Separate builds and one shared host do not isolate a layout effect.

Both isolated probes check a valid candidate and a broken touched record outside the timing result. Warmups demonstrate cases that the subset misses, including duplicate identities and a malformed unrelated balance. An unexpected outcome stops the run. A local check that accepts corrupted state is a counterexample to using it without a valid parent and an enforced write boundary.

[Effect.lean](Effect.lean) proves abstract one- and two-key equivalences under explicit assumptions. It is a standalone example outside the release proof inventory. No published theorem links it to the Rust code.

### Order control

[The paired experiment](order_probe.py) builds the [original](order/original.csv) and [reversed](order/reverse.csv) versions of the balance check from the same source, changing only the order condition in a disposable copy. The original process runs first. For each size and trial index, the same two slots receive identical writes in both processes. Compare the local check immediately after mutation with that check following a full scan.

| Trustlines | Local first µs | Local second µs | Pairs slower second |
| ---: | ---: | ---: | ---: |
| 100 | 7.421 | 7.091 | 2/20 |
| 1,000 | 4.316 | 4.697 | 15/20 |
| 10,000 | 4.748 | 17.9325 | 19/20 |
| 50,000 | 5.193 | 105.994 | 20/20 |

Each timing is a median. Holding the slots fixed leaves a strong order effect at the larger sizes. Cache eviction, allocator activity and scheduling remain possible explanations. The local checks omit global obligations and cannot establish a speedup.
