# Testnet-1 r10 · snapshot rehearsal, 14 December 2026 UTC

**HOLD for signed feature-build provenance.** Replay and rollback passed. The default binary cannot open this chain. See the [operator runbook](https://github.com/postfiatorg/postfiatl1v2/blob/104d47ed5b07861af62e23b1cb7cf50c91bf707f/ops/testnet-1/r10-rollout-runbook.md).
No live validator, read service or wallet proxy was contacted or changed.
No deployment, release signing or network transaction took place.

## Snapshot identity

The user unit `pq1-read-replica.service` names a launcher under
`/home/postfiat/var/pq-testnet-1-replica`. Its **copy** selected
`pq-testnet-1-r9`, `private-replica` and that directory's `data` child.
The only source operations there were `cp -a` of `serve.sh` and `data`.
The data copy ran 00:48:46–00:48:58. This was a running replica copy, without
an atomic snapshot guarantee or a simultaneous validator quorum observation.

| Copied identity | Value |
| --- | --- |
| Network | `postfiat-testnet-1`, protocol 1, six validators |
| Genesis hash | `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98` |
| Height 5,484 block | `4ea278f8386f976f82e6b7c1117326568d33bd592bd0b30fbd329fd0cfe32c5bd2e35c13871a16b792869bc76343d51d` |
| Header state root | `f13436feceba005e837d60e0e07bbb2f4b48f3119e38c2329e6dc74cb65c69443cc8b221d155d18ebdd69ffbb8186d8e` |
| SHA-256 of all header identities | `4009ff0d2bf97bab8a1d922821b7cb8b0422e79fdea724a9ce8f7019bf724b81` |
| SHA-256 of original file inventory | `c85dacccb269a61de44e4fb0086eb38a3c720009b5f025fe35ade0d61a61e193` |

Independently checked `rpc_catchup/height-N/block.json` in numeric order,
including each height, parent link from `genesis` and agreement of the last
hash and root with `chain_tip_generation.v1`. The header digest covers ASCII
`height block_hash state_root` plus LF per block. There were 5,477 transparent
and seven governance batches. Genesis is the starting state at height zero.

Kept `pre` untouched under `/tmp/r10-rehearsal-snap`. No symlinks or special
files were present. Set aside the copied `chain_tip_generation.v1` and
`rpc_catchup/rpc-catch-up-preflight.json` on working copies because they
referenced live paths. The sidecar also recorded a different database length
and inode. No block, commitment or database was edited by hand. Landlock
restricted chain file access to scratch, denied outbound TCP from servers
and allowed each RPC server only its test port on loopback.

## Historical replay

**PASS for the feature build.** `verify-blocks` returned exit 0,
`verified=true`, `block_count=5484` in **113.81 s** wall time
(801,932 KiB peak RSS). Its `tip_hash` and `state_root` exactly equal the
full values above and the independent `status` result. The r9 reference
produced the same four verification fields in 91.82 s. Times include the
isolation launcher and concurrent local compilation. Use separate fleet measurements
for validator downtime.

Testnet-1 has a root account hash and ordered-history v2 from height 1.
[The verifier](https://github.com/postfiatorg/postfiatl1v2/blob/104d47ed5b07861af62e23b1cb7cf50c91bf707f/crates/node/src/block_replay_wallet.rs) initializes the
replay from genesis when there is no history checkpoint, checks block order,
certificates, archived payloads and receipts, and rejects a v2 root mismatch
at the offending height. This covers 1–5,484 inclusive. Height zero has no
separate certified block. `history-status` reported `block_log_verified=true`, local range 1–5,484,
5,484 archived and ordered batches, and 140 receipts. The JSON tip still read zero. The transactional store supplied the current height.

On a separate working copy, `storage-integrity-migrate-legacy --offline-confirmed`
returned the unchanged status identity. `verify-finalized-checkpoint` passed
in 16.88 s, basis `consensus-v2-finalized-checkpoint`, epoch 1, quorum 5 of 6,
certificate `bae981f3dea1ecd4c07ce918f138224258b4064e4be3da00a085dcd66c16fd60dae9c94b0a06fdc078f1c273c7bb04e7`.
No schema or migration warning appeared on stderr. The existing
store already contained an integrity key.

The main checks used these arguments under isolation. `WORK` and `MIG` are
separate disposable copies with the two path records removed. `NODE` is the
feature build. No command here takes a live data path.

```bash
"$NODE" status --data-dir "$WORK"
/usr/bin/time -f 'wall=%e rssKiB=%M exit=%x' "$NODE" verify-blocks --data-dir "$WORK"
"$NODE" history-status --data-dir "$WORK"
"$NODE" storage-integrity-migrate-legacy --data-dir "$MIG" --offline-confirmed
"$NODE" verify-finalized-checkpoint --data-dir "$MIG"
```

## Local reads

Sent newline-delimited `postfiat-local-rpc-v1` JSON over loopback with a
fresh connection per request. For example, the FastPay probe was
`{"version":"postfiat-local-rpc-v1","id":"probe","method":"owned_recovery_capabilities","params":{}}`.
No key, peer topology or submission flag was supplied.

With standard `rpc-serve`, the r9 and r10 responses matched across 17
requests except build revision and storage read counters. Each returned
16 successes and the same one application error. No orders, transfers,
proof submissions or private writes were attempted.

| Probe | Both standard servers at 5,484 |
| --- | --- |
| `status` before and after, `server_info`, `validators` | Stable finalized identity and matching registry |
| `owned_recovery_capabilities` | Current height 5,484, committee epoch 1 |
| `book_offers` | Zero offers for PFT against the second active NAV asset, and the first against the second, limit 5 |
| `nav_reserve_proof_status` | Queried all three `status.active_nav_profiles[].asset_id` values. Finalized epochs in status were 1, 2, 1 |
| `navcoin_bridge_routes` | One route |
| `private_pool_snapshot`, `private_pool_page` | `orchard-v1` and `asset-orchard-v1` complete but empty before ingress. Both commitments pages returned zero items, limit 2 |
| `asset_orchard_action_status` | `rpc_error` with “Asset-Orchard pool is not initialized” for synthetic 32-byte nullifiers 01/02 and commitments 03/04, each byte repeated 32 times |
| `private_readiness` | Query succeeded with `ready=false`. No signer, atomic shielded batch activation, pricing enforcement activation, sound circuit activation or A666/pfUSDC route |

The original `private-replica` profile with a five-block maximum lag served
health methods but refused other reads with `replica_lagging` once the
[120-second source record expired](https://github.com/postfiatorg/postfiatl1v2/blob/104d47ed5b07861af62e23b1cb7cf50c91bf707f/crates/node/src/rpc_read_cache.rs).
To test the actual profile, a second local copy served the same tip with
standard RPC. Only the catch-up client was allowed a TCP connection to the
chosen test port. The migrated copy ran the following with scratch paths.

```bash
"$NODE" rpc-catch-up --data-dir "$MIG" --source-host 127.0.0.1 \
  --source-rpc-port "$LOCAL_PORT" --work-dir "$SCRATCH/catchup" \
  --source-tip-file "$MIG/readiness/replica-source-tip.json" --max-blocks 1 --timeout-ms 15000
```

Result `up_to_date`, full audit verified once, zero applied, source and local
height 5,484. Both versions served the same 16 successes and one Orchard
error on that store under `private-replica`, lag zero. The same build and
counter differences remained. This demonstrates query compatibility on a
frozen tip. Populated Orchard actions, trading activity and follower progress
under new blocks remain untested.

## Rollback

**PASS on the frozen store.** Built the r9 reference from
`c845b063211e3fe728813d6d34cfa17b9f028632` with the feature enabled in a
disposable checkout. This is the [documented r9 source](../handoffs/2026-12-12___antigravity__overnight_hardening_speedup_conformance_sprint.md).
The live executable was never read or run. One working directory went through
r9 RPC, r10 offline migration and checkpoint verification, then r9 `status`,
`verify-finalized-checkpoint` and `verify-blocks`. The final replay passed in
**85.06 s** with all 5,484 blocks and identical hash and root. Independently
restored the original copy to an empty directory. `diff -qr` and sorted
inventories matched all 17,945 files before setting aside path metadata and
checking status. This does not test new r10-only writes, mixed-version votes
or signer rollback.

## Build and admission

Linux x86-64, Rust and Cargo 1.95.0, clean source
`06d7ee0fab31cfcd266ad10e34277943a849d2f1`. Both r10 builds used
`CARGO_TARGET_DIR=/tmp/cargo-onr10` and `CARGO_BUILD_JOBS=14`. Each executable
was copied and compared byte-for-byte before the next build.

```bash
cargo build --release --locked -p postfiat-node --bin postfiat-node --features new-devnet-accounts
cargo build --release --locked -p postfiat-node --bin postfiat-node
```

| Binary | Bytes | SHA-256 |
| --- | ---: | --- |
| r10 `postfiat-node` with `new-devnet-accounts` | 124449184 | `b240f0d6fc3e6e9759a4edf15230e6d49aff71b6e341b0f42ac46ee972f8257b` |
| r10 `postfiat-node-default` | 103062936 | `aeba569cd7ae8ad35b708629d8357d7e6b6812d5339823db4ce0dba1ceed07af` |
| r9 reference, temporary | 112399288 | `d66c742c765c266d4c3dcbd954bf3f7c94abc9d19eff32e8cacf56dbee7acdaa` |

**Default is incompatible.** On a separate copy `status` rejected unknown
genesis field `root_account_hash`. `verify-blocks` exited 1 after 0.05 s
before replay and standard `rpc-serve` failed before readiness. Both reported
`storage_integrity_failure: checkpoint format requires the engine profile`.
There is no default-build root verdict. r9 subsequently opened this directory
and verified the same checkpoint.

Staged only the two r10 executables, their `*.build.json` reports,
`LOCAL-PROVENANCE.json` and `SHA256SUMS` under
`/home/postfiat/outputs/r10-staged-20261214/` outside Git. Local checksum
file SHA-256 `b11390e75b8605b02475b58a818ffe881ed458eb9371fce68a7e7469c446d9e1`.
The local provenance records the tree, toolchain, commands and lock digest.

* `release-build-info`, SHA-256, size and the release verifier's ELF check
  agree for both variants. `sha256sum -c SHA256SUMS` passed all five entries.
* `scripts/verify-release` with pinned dilithium-py 1.5.1 exited 1 for the
  missing manifest. A separate unsigned fixture was refused at 0/2 signatures
  without installing either executable.
* `scripts/verify-release-provenance --candidate` exited 2 for deployment ID
  `pq-testnet-1-r10` because it requires a `v*` tag. A syntax-only negative
  control `v0.0.0-local-negative-control` with the actual candidate digest
  exited 1 for missing `provenance.json`. No authenticated tag or signed
  feature bundle was supplied. Local gh 2.45.0 also lacks `attestation`.
* `python3 -m pytest -q -p no:cacheprovider python/tests/test_release_provenance.py`
  passed 20 offline tests with simulated gh. These tests confer no release
  approval. `scripts/check-lean-formal-proofs --check-sources --strict-sources`
  matched 83/83 source pins in six suites.


## Cleanup

Rechecked the original file hashes from `pre` using
`find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum` for the
inventory. Removed and verified absence of `/tmp/r10-rehearsal-snap` and
`/tmp/cargo-onr10`, including r9 and all test stores. Available bytes on
the shared filesystem rose from 90,449,612,800 to 109,875,683,328 at cleanup.
