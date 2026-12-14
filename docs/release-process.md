# Release Process

**Historical line references · db159c4e1**

**Scope** — Post Fiat L1 public Linux releases, devnet-2 and Testnet-1 operations

Use the public release manifest to decide **which bytes the release keys approved**.
Use the deployment manifest to check **which files a fleet host should run**.
Use [build provenance](#verify-build-provenance) to tie those bytes to a reviewed commit and workflow.
Replay tests whether the candidate can process the archived chain under its own rules.

| Who decides | Evidence to require | Stop when |
|---|---|---|
| 1. Release lead tags | Reviewed `main` commit, exact-revision checks and recorded SP1 identity | A required check is missing, stale, skipped, neutral, cancelled or failed |
| 2. Signers approve | Verified provenance, second clean build, native replays, local chains and independently checked finalized checkpoint | Any digest, chain identity or checkpoint differs |
| 3. Release lead publishes | Both binaries verified against the signed manifest and [publication checks](#publication-checks) passed | The public tree, release directory or signed hashes differ from review |
| 4. Operator installs | Independently authenticated keyset and [bootstrap verification](#first-install) | The release server is the only source of trust |
| 5. Operator upgrades | [Upgrade preflight](#upgrade-and-recovery), compatible backup and healthy canary | The sequence regresses, safety state is at risk or the fleet disagrees |
| 6. Mainnet promotion review | Evidence for [every promotion gate](#pre-mainnet-gates) | Any gate remains open |

For **Testnet-1 r10**, use the [feature artifact](#artifact-coverage) and
[operator runbook](https://github.com/postfiatorg/postfiatl1v2/blob/main/ops/testnet-1/r10-rollout-runbook.md).
The [r9 install note](#testnet-1-r9-install-note) describes the earlier train.

The table assigns operator responsibilities. Workflow dependencies define the automated checks.
Except for explicitly linked historical material, `file:line` references use the [baseline tree](https://github.com/postfiatorg/postfiatl1v2/tree/db159c4e1ab2c84f4ade3bad07a0671ba6effac1).
Dated observations describe those runs only.

## CI workflows and gates

The earlier release policy records an unprotected `main` and permits author merge. Treat the
checks as the merger's responsibility. GitHub settings cannot be inferred from
workflow YAML. Request written review of consensus, state transitions, crypto,
custody, bridge, release and upgrade changes. Fix findings or list them as open
in the PR. Block publication on any open P0/P1.
See the [baseline branch rules, `docs/release-process.md:220-232`](https://github.com/postfiatorg/postfiatl1v2/blob/c845b063211e3fe728813d6d34cfa17b9f028632/docs/release-process.md#L220-L232)
and `scripts/test-productionization-closure-table:43-57`.

| Workflow and trigger | What to inspect | Definition |
|---|---|---|
| `rust-ci` on PRs and pushes to `main` | `check` runs fmt, locked workspace checks, keyed-ledger tests and Clippy with warnings denied. `release-node` builds the default binary, tests bundle generation and exercises opt-in accounts separately. `collection-dependency` uses nightly-2026-10-27. | `.github/workflows/rust-ci.yml:3-9`, `.github/workflows/rust-ci.yml:18-75`, `.github/workflows/rust-ci.yml:77-106` |
| `rust-ci` test jobs | Read `test` together with `test-node-orchard`, `test-node-validator-loop`, `test-workspace`, `test-pq` and `test-pq-local-chain`. The workspace job checks test allocation. `seeded-fuzz-harness` runs 256 iterations. | `.github/workflows/rust-ci.yml:151-169`, `.github/workflows/rust-ci.yml:177-216`, `.github/workflows/rust-ci.yml:223-268`, `.github/workflows/rust-ci.yml:311-337`, `.github/workflows/rust-ci.yml:344-461` |
| `docs-build` on PRs and pushes to `main` | Python 3.12, hash-locked requirements, index, redaction, implementation boundary and link checks, strict MkDocs build and site upload. | `.github/workflows/docs-build.yml:3-9`, `.github/workflows/docs-build.yml:17-39` |
| `product-security-ci` on PRs, pushes to `main` and dispatch | `public-tree-hygiene` checks tracked text, artifacts, runtime defaults, RPC policy, determinism, crypto, redaction, closure coverage and vectors. `rust-supply-chain` runs cargo-deny, Halo2 checks and SBOM comparison. | `.github/workflows/product-security-ci.yml:3-10`, `.github/workflows/product-security-ci.yml:19-87` |
| Product regressions | `python-sdk` runs Python and ops tests including chain-watch. `wallet-and-proxy` tests the proxy and wallets. `open-reserve-proof-kit` tests, fuzzes and rebuilds reader and guest identities. | `.github/workflows/product-security-ci.yml:90-125`, `.github/workflows/product-security-ci.yml:127-161`, `.github/workflows/product-security-ci.yml:163-235`, `.github/workflows/product-security-ci.yml:236-268`, `.github/workflows/product-security-ci.yml:418-482` |
| Contract checks | `evm-contracts` runs offline and token suites and expects the official fork test to fail without RPC. `official-mainnet-fork` excludes PRs. Without its RPC secret it warns and skips the actual test. | `.github/workflows/product-security-ci.yml:484-509`, `.github/workflows/product-security-ci.yml:511-535` |
| `pft-lane-export-identity` | PR, push to `main` or `token/phase3-base-half`, dispatch or reusable call. Check the comparison result even on a green PR. | `.github/workflows/pft-lane-export-identity.yml:20-36`, `.github/workflows/pft-lane-export-identity.yml:135-162` |
| `release-build` | A `v*` push or manual dispatch runs the read-only qualification jobs. Only a tag push proceeds from `bundle` to `attest` and `verify`. | `.github/workflows/release-build.yml` and `python/tests/test_release_provenance.py` |

**Before tagging**, require the actual official fork test on the exact post-merge
revision. A green warning-only job is insufficient. Sign an annotated tag on
the reviewed `main` commit. The `source` job checks protected tag status and main ancestry. Confirm the required review and bypass settings independently. See the [publication policy, `docs/release-process.md:252-257`](https://github.com/postfiatorg/postfiatl1v2/blob/c845b063211e3fe728813d6d34cfa17b9f028632/docs/release-process.md#L252-L257).

### Publication checks

Run these against the exact public candidate. Supply the reviewed **tree** ID
from a trusted record, use absolute paths and repeat `--allow-ref` for every intended ref.
The provider record stays outside the clone.

```sh
set -eu
cd "$PUBLIC_CLONE"
scripts/test-public-artifact-policy
scripts/test-productionization-closure-table --require-closed
scripts/verify-publication-candidate --repository . \
  --expected-tree "$REVIEWED_TREE" --allow-ref refs/heads/main \
  --provider-revocation-record "$PRIVATE_RECORD"
```

- The artifact policy compares tracked media outside archived prefixes with
  a digest inventory, checks wallet WASM equality and checks generated bindings.
  CI checks closure coverage. Only `--require-closed` rejects rows marked
  OPEN, PENDING or WAIVED (`scripts/test-public-artifact-policy:151-186`, `.github/workflows/product-security-ci.yml:60-61`, `scripts/test-productionization-closure-table:43-57`).
- The candidate verifier requires a clean, non-shallow checkout, exact ref set,
  allowed symbolic HEAD and matching tree. It validates a private provider
  credential disposition record, including terminal action and UTC ordering.
  This record concerns provider credentials only. See `scripts/verify-publication-candidate:76-126` and `scripts/verify-publication-candidate:129-192`.
- The verifier invokes `scripts/public-secret-scan` twice. Tree mode scans
  tracked text, skips directories and NUL-detected binaries, and flags oversized
  files. History mode checks added lines in `git log --all -p --text` diffs.
  Review evidence separately before publishing. Exclude keys, backups, node
  data, private notes and raw provider captures. See `scripts/public-secret-scan:134-156`, `scripts/public-secret-scan:159-201`
  and `scripts/verify-publication-candidate:169-170`.

## Build determinism inventory

| Input or output | Release control | Boundary |
|---|---|---|
| Rust | The native jobs use the multi-architecture Rust 1.95.0 Bookworm OCI image pinned by SHA-256 in `release-build.yml`. The compiler matches `rust-toolchain.toml`. | Default features exclude Testnet-1's `new-devnet-accounts`. |
| Hosted runners | Each target builds twice on separate GitHub-hosted runners. Native `ubuntu-24.04` and `ubuntu-24.04-arm` jobs compare default builds before replay. Assembly compares both x86_64 Testnet-1 builds and their records. | The digest pins container userspace. Host kernel, CPU, orchestration and packaging runners can vary. Both builds share a provider. |
| Cargo resolution | `cargo fetch --locked` precedes `cargo build --frozen` with Docker networking disabled. SBOM generation uses locked offline metadata after a separate fetch. | The fetch relies on external availability. No complete dependency mirror is archived. |
| Vendored Halo2 | Compare with Zcash commit `f6200adaa6ca064d8d2eaa6fcc5e2671232d7249` under `LC_ALL=C`. Check the difference inventory, metadata, licenses and patch hash (`scripts/verify-vendored-halo2:3-10`, `scripts/verify-vendored-halo2:24-31`, `scripts/verify-vendored-halo2:34-97`). | The regression clones upstream and exercises rejection of altered files (`scripts/test-verify-vendored-halo2:6-30`). |
| Node identity | Check HEAD against the triggering SHA. Require `release-build-info` to report the correct short revision, architecture, release profile and `new_devnet_accounts` flag. | The short embedded revision alone cannot identify the approved bytes. Check the full SHA and signed subjects. |
| Tar metadata | USTAR, sorted repository-relative POSIX names, zero mtime/uid/gid, empty owner and group names, 0755 for Python and shell scripts, 0644 otherwise (`scripts/release-assemble:34-45`). | Assembly reads working-tree bytes. Use a clean checkout (`scripts/release-assemble:64-67`, `scripts/release-assemble:87-89`). |
| CycloneDX 1.5 | Locked Cargo metadata, relative local references, sorted components and dependency lists, available licenses and checksums, lock-derived serial and version, sorted JSON keys (`scripts/generate-cargo-sbom:22-51`, `scripts/generate-cargo-sbom:52-86`, `scripts/generate-cargo-sbom:88-110`). | The SBOM regression compares bytes across checkout paths. It covers the Cargo graph, without certifying the OS or compiler (`scripts/test-generate-cargo-sbom:15-46`). |

External actions use full commit pins. The local lane workflow comes from the same revision.

| Action | Commit |
|---|---|
| attest-build-provenance v4.2.2 | `4d101475d8b20a2381f78447822ac1eab6504dd8` |
| checkout v4.2.2 | `11bd71901bbe5b1630ceea73d27597364c9af683` |
| upload-artifact v4.6.2 | `ea165f8d65b6e75b540449e92b4886f43607fa02` |
| setup-python v5.6.0 | `a26af69be951a213d495a4c3e4e4022e16d87065` |
| download-artifact v4.3.0 | `d3f86a106a0bac45b974a628896c90dbdf5c8093` |
| setup-node v4.4.0, Node 20.20.2 | `49933ea5288caeca8642d1e84afbd3f7d6820020` (`.github/workflows/product-security-ci.yml:25-30`) |
| cargo-deny-action v2.1.1, cargo-deny 0.20.2 | `3c6349835b2b7b196a839186cb8b78e02f7b5f25` (`.github/workflows/product-security-ci.yml:74-78`) |
| foundry-toolchain v1.4.0, Foundry v1.7.1 | `82dee4ba654bd2146511f85f0d013af94670c4de` (`.github/workflows/product-security-ci.yml:487-490`) |

### Artifact coverage

Each native job computes the file hash and executes `release-build-info`.
Assembly checks ELF magic, 64-bit class, little-endian encoding and machine
number. `scripts/release-assemble` writes seven sorted entries to `SHA256SUMS`
covering three binaries, the Testnet-1 build record, both tar files and the SBOM.
The signed fields below come from `crates/node/src/release_upgrade.rs:132-153` and `crates/node/src/release_upgrade.rs:992-1004`.

| File | Signed field under `artifacts` | Release coverage |
|---|---|---|
| `postfiat-node-linux-x86_64` | `linux-x86_64` | Machine 62, native self-report, full snapshot replay and local chains |
| `postfiat-node-linux-aarch64` | `linux-aarch64` | Machine 183, native self-report and full snapshot replay. Local chains remain x86_64 only |
| `postfiat-node-testnet1-linux-x86_64` | `linux-x86_64` in the separate Testnet-1 manifest | Machine 62, `--features new-devnet-accounts`, native self-report and byte comparison. Require separate Testnet-1 replay |
| `build-manifest-testnet1-linux-x86_64.txt` | Via `checksums_sha256` | Pinned image, revision, feature selection, toolchain, flags and hashes |
| `postfiat-units.tar` | `systemd_bundle_sha256` | Tracked files under `ops/validator-rpc`, `ops/validator-uptime-observer` and `systemd`, plus two observer scripts |
| `postfiat-docker-profiles.tar` | `docker_profiles_sha256` | Empty tar with zero members. No container image is delivered here |
| `postfiat-cargo-sbom.cdx.json` | `sbom_sha256` | Generated from this checkout's locked Cargo metadata |
| `SHA256SUMS` | `checksums_sha256` | The manifest authenticates the list itself. The list excludes itself and the manifest |
| Swap and private-egress circuit metadata | `swap_circuit_metadata_sha256`, `private_egress_circuit_metadata_sha256` | Two additional files supplied to manifest creation, outside the checksum list |

### Verify build provenance

Use only `postfiat-release-verified` from a successful tag run for offline
approval. Manual dispatch ends at `postfiat-release-unsigned`. The tag-only
`attest` job gets `id-token: write` and `attestations: write`. It downloads
the assembled files without checking out or running project code.
`actions/attest-build-provenance` records one signed SLSA v1 statement on
GitHub. Publish its Sigstore bundle as `$BASE/$TAG/provenance.json` alongside
all ten subjects. These are the seven files in `SHA256SUMS`, the list itself
and `build-manifest-linux-{x86_64,aarch64}.txt`. The two default build
records remain separately attested. Only historical bundles may use the
original five-entry list with eight subjects. Pass `--variant testnet1` to
require all ten subjects, as the workflow does.

The read-only `verify` job runs the same check required before signing,
first install and upgrade. Use a trusted checkout and a current
[GitHub CLI](https://cli.github.com/manual/gh_attestation_verify).
Set `TAG` and `COMMIT` from the independently authenticated tag and reviewed
40-character commit. Unpack the entire candidate into `release/`.

```sh
scripts/verify-release-provenance release --tag "$TAG" --commit "$COMMIT"
```

The script reconstructs the exact list from local bytes, then calls
`gh attestation verify` on `SHA256SUMS` with the supplied bundle. It requires
GitHub Actions OIDC, a GitHub-hosted runner, the source tag, source and
signer commit, and `postfiatorg/postfiatl1v2/.github/workflows/release-build.yml`.
It checks the verified in-toto statement for the exact set of names and digests,
the push event, builder, invocation and source dependency. Stop on any
failure. Match the printed run to the qualification logs. Require the same
revision, tag and hashes in the separately approved v3 manifest.

For offline verification, run `gh attestation trusted-root > trusted_root.jsonl`
on a trusted connected machine. Transfer this file through an authenticated
channel separate from the release and refresh it on trust-root changes.
Append `--trusted-root /trusted/trusted_root.jsonl` to the command above.
The Sigstore trust root and the ML-DSA release keyset have separate lifecycles.

### Repeat the public build before signing

On each clean native builder use a standalone Git checkout of the reviewed
commit. Repeat the `node` job's Docker commands from that revision with
`ARCH` set to `linux-x86_64` or `linux-aarch64`, `GITHUB_SHA` set to `COMMIT`
and a fresh `RUNNER_TEMP`. Set `TARGET=$ARCH` for each default build. Repeat
on x86_64 with `TARGET=testnet1-linux-x86_64` and a fresh target directory.
Use the job's exact `BUILD_IMAGE` and `RUSTFLAGS`.
The job takes `SOURCE_DATE_EPOCH` from `git show -s --format=%ct HEAD`, sets
`CARGO_INCREMENTAL=0`, `LC_ALL=C`, `TZ=UTC` and umask 022, and remaps
source, Cargo home, target and Rust sysroot paths with `--remap-path-prefix`.

Collect all three rebuilt executables and their build records in a fresh
`rebuild/` directory. Compare
the full assembly with the previously verified candidate.

```sh
set -eu
cargo fetch --locked
CARGO_NET_OFFLINE=true scripts/release-assemble rebuild
(cd rebuild && sha256sum --check SHA256SUMS)
cmp release/SHA256SUMS rebuild/SHA256SUMS
```

Stop on disagreement and retain both lists and build records. CI's binary
comparison leaves independent cross-provider certification and complete
package reproduction to reviewers.

## Consensus and proof checks

### SP1 lane export identity

The proof verifier depends on a particular guest program. A change in a linked
crate can change its ELF and verifying key without touching the guest source.
Reproducing the host node alone would miss that change (`.github/workflows/pft-lane-export-identity.yml:3-10`).

1. On `ubuntu-24.04`, install Rust 1.95.0 and SP1 6.3.1. Pull `ghcr.io/succinctlabs/sp1:v6.3.1` and compare its resolved repository
   digest to the egress record. The build command still uses the tag. See `.github/workflows/pft-lane-export-identity.yml:45-51` and
   `.github/workflows/pft-lane-export-identity.yml:59-90`.
2. Export the same Git SHA twice into clean trees on that runner. Build
   twice with `cargo prove build --docker --tag v6.3.1 --locked`. Require
   matching SHA-256 and byte equality. Derive the program key with the CPU
   prover and check its ELF hash. This step generates no proof. See `.github/workflows/pft-lane-export-identity.yml:81-106` and
   `.github/workflows/pft-lane-export-identity.yml:108-134`.
3. Compare the rebuilt hash and key with `program-info.json` and, on a match,
   compare the committed ELF bytes. A moved identity warns only on an
   unenforced PR with zero verifier pins. It fails on main, dispatch and
   release. Two unequal builds always fail. The report upload runs even on
   failure, with 30-day retention. See `.github/workflows/pft-lane-export-identity.yml:135-162`, `.github/workflows/pft-lane-export-identity.yml:189-207` and
   `.github/workflows/release-build.yml:73-78`.

**Which identity applies?** Commit `b899c317f` (#685) recorded ELF
`e675d665…be98` and key `0x000797f0…83c3` after #682.
The later #604 record supersedes it at this baseline. Runs 48792068771 and
48795496625 used source `3521e5105`. Their evidence is in `programs/pft-lane-export/releases.json:612-637` and `programs/pft-lane-export/releases.json:639-669`.
See `docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:89`.

| Baseline record | Value from `programs/pft-lane-export/program-info.json:4-15` |
|---|---|
| ELF SHA-256 | `e6fc89f558e168ae2b80cf1c10080bb83132a02a7497dc13c4b6d2e03de7f6db` |
| Program verifying key | `0x00c4b9084cc2c884f8cf96613cb6eb689ce68a249bcebcab0017fadace713941` |
| SP1 image digest | `sha256:0942a27dbe8e38f4b14f3732e779df4027b17bde93e9fbc9e8c773c15eb63400` |

`verifier_pins` is empty (`programs/pft-lane-export/releases.json:5`).
To record a move, use `scripts/refresh-pft-lane-export-identity` with two
distinct `--run` IDs and a `--reason`. It checks run origin, attempt, artifact
digest, checkout, inputs and agreement. Merge the record and check the merge
commit before tagging. Any verifier pin blocks refresh and requires governed
rotation (`scripts/refresh-pft-lane-export-identity:89-136`, `scripts/refresh-pft-lane-export-identity:154-186`, `scripts/refresh-pft-lane-export-identity:195-227`).

### Replay devnet-2 from height 1

Run on each default native target with its own empty work directory. Set `ARCH` as
above. Assembly compares both replayed binary hashes to the candidates
and requires identical snapshot SHA-256 values. If the archive rotated
between downloads, repeat qualification against a common snapshot.
After verifying the files, restore the executable bit on the selected
binary. The Python replay script drives `snapshot-import-signed` and `verify-blocks` (`scripts/release-replay-check:282-293`, `scripts/release-replay-check:333-354`).

```sh
chmod +x "release/postfiat-node-$ARCH"
scripts/release-replay-check "release/postfiat-node-$ARCH" \
  --work-dir "$REPLAY_DIR"
```

- The default source is `https://archive.testnet.postfiat.org/l1v2/snapshot/latest.json`.
  Require a `postfiat-wan-devnet-2-h<height>-<UTC timestamp>.tar` matching the
  chain and height. Redirects must preserve scheme and authority. Check the
  length when announced and the listed SHA-256. Four attempts allow pauses
  of 1, 3 and 5 minutes (`scripts/release-replay-check:61-76`, `scripts/release-replay-check:114-143`, `scripts/release-replay-check:223-262`, `scripts/release-replay-check:296-304`).
- The default **snapshot publisher key file** SHA-256 is
  `67de1bf85c5a291526856ce55a6344db3118d4d5a87d15d7eede31361beb8cf7`.
  Never use this as a release keyset fingerprint. Match the publisher,
  restrict extraction to plain files and directories under one root and
  reject exports older than seven days. The candidate authenticates the
  signed snapshot during import (`scripts/release-replay-check:63-73`, `scripts/release-replay-check:202-220`, `scripts/release-replay-check:266-279`,
  `scripts/release-replay-check:306-337`).
- Match imported chain, height, block hash and state root to the listing.
  Require `verified`, block count equal to height, matching tip and root.
  The candidate applies its own historical receipt and root rules, including
  legacy exceptions. A pass covers only the history exercised. It cannot
  validate a future activation or independently check the verifier itself (`scripts/release-replay-check:338-355`, `crates/node/src/block_replay_wallet.rs:61-65`,
  `crates/node/src/block_replay_wallet.rs:520-549`, `crates/node/src/block_replay_wallet.rs:2804-2829`, `crates/node/src/block_replay_wallet.rs:2966-3036`).

| Replay exit | Operator action, per `scripts/release-replay-check:22-39` |
|---|---|
| 0 | Record export time, height, tip, root and candidate hash |
| 1, 2 | Correct setup or usage |
| 3, 4, 9 | Stop for refused archive content, publisher mismatch or stale export respectively |
| 5, 6, 10 | Stop for import or tip mismatch, failed replay or candidate crash respectively |
| 7, 8 | Retry download failure or runner failure with a fresh directory. Investigate repeated 8s for resource pressure |

### Local chains

The short loopback soak catches failures in chain creation, proposer order
and signer recovery that a byte comparison cannot expose. CI sets
`POSTFIAT_LOCAL_CHAIN_NODE` to the downloaded x86_64 executable and compiles
the test harnesses separately (`.github/workflows/release-build.yml:98-126`).

- At 11, 12, 16 and 25 validators, check proposer rotation in text order.
  Finalize three transfers per size, require at least `floor(2n/3) + 1`
  distinct in-set signers and wait for every validator at the same tip (`crates/node/tests/large_validator_chains.rs:28-73`, `crates/node/tests/large_validator_chains.rs:103-117`).
- Six validators exercise separate signer processes, signer loss and restart,
  migration to a signer and back, and conflicting FastPay orders. CI skips
  the key-file latency measurement. It selects two FastSwap cases for conflict
  refusal after restart and moving a validator with its state (`crates/node/tests/validator_signer_six_chain.rs:1-18`, `crates/node/tests/validator_signer_six_chain.rs:674-689`,
  `crates/node/tests/validator_signer_six_chain.rs:1190-1198`, `.github/workflows/release-build.yml:113-126`).

This is one machine and a bounded workload. WAN latency, prolonged faults and
native Arm local chains remain outside this gate. The manual fixture workflow
`replay-profile-rotation` runs a different workload (`.github/workflows/replay-profile-rotation.yml:3-13`, `.github/workflows/replay-profile-rotation.yml:26-45`).

## Manifest and verification artifacts

The public format is `postfiat.release_manifest.v3`. Its signatures live in
the JSON and are detached from the binaries. Approving a new release does
not rewrite the ELF, so a rebuilder can compare the original bytes directly.
The post-quantum 2-of-3 ML-DSA-65 policy expresses release approval independently of a
classical builder signature or OIDC identity. A builder identity alone cannot
authorize a chain checkpoint. Release keys alone cannot attest to a build.

| Record | Fields and acceptance rules | Rust definition or check |
|---|---|---|
| Identity and time | `schema`, nonempty `release_id`, positive `release_sequence`, `created_unix`, inclusive `valid_from_unix` and `valid_until_unix`, nonempty `chain_id`, 96 lowercase hex `genesis_hash`, 40 lowercase hex `git_revision` | `crates/node/src/release_upgrade.rs:176-198`, `crates/node/src/release_upgrade.rs:1115-1147` |
| Build and compatibility | `build_profile` is set to `release`, `rpc_schema` comes from the SDK. The creator supplies `build_features`, `protocol_version`, `min_compatible_protocol_version` and revision. | `crates/node/src/release_upgrade.rs:975-991`, `crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3503-3524` |
| `rollout` | `mode=rolling` requires null `activation_height` and false `halt_if_missed`. Mode `activation_height` requires positive height and `advance_warning_blocks`, with `halt_if_missed=true`. | `crates/node/src/release_upgrade.rs:113-120`, `crates/node/src/release_upgrade.rs:1148-1171` |
| `checkpoint` | Positive `height`, 96 lowercase hex each for `block_hash`, `state_root`, `certificate_id`, plus `committee_epoch`. Signers must check finality independently. The field checks establish shape only. | `crates/node/src/release_upgrade.rs:122-130`, `crates/node/src/release_upgrade.rs:1172-1178` |
| `artifacts` | Each architecture has `binary_url`, `binary_sha256` and positive `binary_size_bytes`. All eight digests, including the six other fields in the coverage table, require 64 lowercase hex characters. | `crates/node/src/release_upgrade.rs:132-153`, `crates/node/src/release_upgrade.rs:1179-1217` |
| `signing_policy` | `keyset_id`, `threshold`, `total_signers`, `algorithm_id` and `signing_context` must match the pinned keyset. | `crates/node/src/release_upgrade.rs:155-163`, `crates/node/src/release_upgrade.rs:1218-1232` |
| `signatures[]` | Each entry has `signer_id`, `publisher`, `algorithm_id`, `public_key_hex`, `signed_at_unix` and `signature_hex`. Reject unknown, repeated, mismatched or invalid entries even after reaching threshold. | `crates/node/src/release_upgrade.rs:165-174`, `crates/node/src/release_upgrade.rs:1234-1293` |

Rust rejects unknown fields on these structures. Both implementations sign
or verify compact, sorted UTF-8 JSON with `signatures` replaced by `[]` under
`postfiat-l1-v2/release-manifest/v3`. Signature timestamps therefore fall
outside the signed payload. Each verified signer counts once (`crates/node/src/release_upgrade.rs:23-25`, `crates/node/src/release_upgrade.rs:911-917`,
`crates/crypto_provider/src/lib.rs:1-2`, `crates/node/src/validator_uptime.rs:63-89`, `crates/node/src/release_upgrade.rs:1026-1051`, `scripts/verify-release:52-54`, `scripts/verify-release:85-110`).

### Create, sign and publish

Generate each offline signer with `postfiat-node release-key-create --signer-id ID --role ROLE
--out-file PATH`. It creates a new mode-0600 private file and prints the public
entry. Assemble only those entries into `postfiat.release_keyset.v1`. The
[operator profile](https://github.com/postfiatorg/postfiatl1v2/blob/c845b0632/docs/specs/validator-rpc-profiles-v1.md#L50-L80) names release lead,
independent builder and security custodian. The documented release had
**one holder for all three keys**. Two signatures establish two key uses.
They cannot establish two independent reviews (`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3410-3455`,
`docs/specs/validator-rpc-profiles-v1.md:50-79`, `docs/status/chain-state-current.md:64-68`).

Use threshold 2 and total 3. Rust permits larger sets with at least three
signers and a threshold from two through the total. It checks distinct
nonempty IDs, distinct valid ML-DSA-65 public keys, algorithm and context (`crates/node/src/release_upgrade.rs:93-111`, `crates/node/src/release_upgrade.rs:1053-1112`).

The commands below cover the default channel. For Testnet-1 create a
separate v3 manifest with `--chain-id postfiat-testnet-1`, include
`new-devnet-accounts` in `--build-features` and pass
`--binary-x86-64 release/postfiat-node-testnet1-linux-x86_64`.
The creator uses the feature URL for that slot. The v3 schema still
requires the default aarch64 file. It cannot run Testnet-1. For this
manifest verify and admit only the feature x86_64 binary. Keep the
Testnet-1 manifest separate from the default channel's `latest` manifest.
The bootstrap verifier and upgraded node select the feature subject from
the signed chain and features even when staged as `postfiat-node`.

Choose the next sequence for this chain and verify the checkpoint on trusted
nodes. Supply the actual build features. The creator accepts an HTTPS base
without a trailing slash, defaults to 90 days of validity (allowed 1–366),
hashes the supplied files and refuses an existing output. For a scheduled
activation add `--activation-height H --advance-warning-blocks N` (`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3475-3552`, `crates/node/src/release_upgrade.rs:949-1023`).

```sh
set -eu
scripts/verify-release-provenance release --tag "$TAG" --commit "$COMMIT"
postfiat-node release-manifest-create --keyset-file "$KEYSET" \
  --release-id "$TAG" --release-sequence "$NEXT" --git-revision "$COMMIT" \
  --chain-id "$CHAIN" --genesis-hash "$GENESIS" --build-features "$FEATURES" \
  --protocol-version "$PROTOCOL" --min-compatible-protocol-version "$MIN_PROTOCOL" \
  --checkpoint-height "$HEIGHT" --checkpoint-block-hash "$BLOCK" \
  --checkpoint-state-root "$ROOT" --checkpoint-certificate-id "$CERT" \
  --checkpoint-committee-epoch "$EPOCH" --url-base "$BASE" \
  --binary-x86-64 release/postfiat-node-linux-x86_64 \
  --binary-aarch64 release/postfiat-node-linux-aarch64 \
  --systemd-bundle release/postfiat-units.tar \
  --docker-profiles release/postfiat-docker-profiles.tar \
  --sbom release/postfiat-cargo-sbom.cdx.json --checksums release/SHA256SUMS \
  --swap-circuit-metadata "$SWAP" --private-egress-circuit-metadata "$EGRESS" \
  --output release/release-manifest.json
```

Each signer reviews the same unsigned payload and appends one signature
to the accumulating manifest. Keep the signing keys offline. Use a trusted
node to check **both** binaries before publishing (`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3554-3595`,
`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3379-3408`).

```sh
postfiat-node release-manifest-sign --manifest-file release/release-manifest.json \
  --key-file "$SIGNER_KEY"
```

```sh
set -eu
for arch in linux-x86_64 linux-aarch64; do
  postfiat-node release-manifest-verify --manifest-file release/release-manifest.json \
    --keyset-file "$KEYSET" --arch "$arch" --runtime-binary-file "release/postfiat-node-$arch"
done
```

Check current validity for both files with the [bootstrap verifier](#first-install). Publish the reviewed
files under `$BASE/$TAG/` and the identical manifest at
`$BASE/latest/release-manifest.json`. Record the keyset SHA-256, custody
limits and exact test coverage. The default channel is
`https://releases.postfiat.org/latest/release-manifest.json` (`crates/node/src/release_upgrade.rs:28-30`, `crates/node/src/release_upgrade.rs:964-973`).

## First install

**Run nothing from the download.** Use `scripts/verify-release` from a checkout
whose revision you already trust, plus Python 3.10+ and `dilithium-py`. The repository
pins 1.5.1 with hashes (`scripts/verify-release:2-21`, `requirements-test.txt:582-584`).
This zero-execution bootstrap check calls `ML_DSA_65.verify` in Python. It never asks
the candidate to authenticate itself (`scripts/verify-release:143-181`).

**Authenticate the keyset.** Obtain the public keyset outside the download host. Confirm its ID, three
public entries, threshold 2 and **full raw-file SHA-256** through a previously
authenticated operator contact or an existing trusted offline record.
If neither is available, stop. Do not infer a release fingerprint from the snapshot pin.
Compare with the release notes too. A matching digest served alongside the
keyset cannot establish trust. The script prints the digest for comparison (`scripts/verify-release:19-21`, `scripts/verify-release:169-181`).

**Verify the download.** Set `EXPECTED_KEYSET_SHA256` from that independent record. Set `ARCH` to
`linux-x86_64` or `linux-aarch64`. Run from the trusted checkout with the
separately obtained keyset outside `release/`. Stop on any failure.

```sh
set -eu
printf '%s  release-keyset.json\n' "${EXPECTED_KEYSET_SHA256:?missing trusted digest}" | sha256sum --check -
scripts/verify-release-provenance release --tag "$TAG" --commit "$COMMIT"
python3 scripts/verify-release --keyset-file release-keyset.json \
  --manifest-file release/release-manifest.json --arch "$ARCH" \
  --binary-file "release/postfiat-node-$ARCH"
```

1. Require exit 0, `verified: true`, the expected keyset digest, signer IDs,
   release ID, sequence, chain, revision, architecture and binary hash. Confirm the
   current sequence independently to exclude an older, still-valid release. Check
   genesis and checkpoint in the signed payload against trusted chain records.
   Python checks schema, current validity, distinct signer IDs and keys, the
   supplied threshold, signature context, file size, SHA-256, ELF magic and
   machine. It does **not** enforce Rust's three-signer minimum, publisher and
   policy equality, local chain identity or an installed sequence floor (`scripts/verify-release:40-45`, `scripts/verify-release:67-118`,
   `scripts/verify-release:121-140`, `python/tests/test_release_flow.py:114-161`).
2. Before extracting anything, compare the raw `SHA256SUMS` digest to the
   authenticated `checksums_sha256`. Check its seven names against the coverage
   table, run `(cd release && sha256sum --check SHA256SUMS)` and compare each
   selected artifact to its signed field. Check both circuit files separately before use.
   The bootstrap script checks one binary only (`scripts/verify-release:159-165`, `crates/node/src/release_upgrade.rs:992-1004`).
3. Install the verified keyset as root-owned mode 0644 at
   `/etc/postfiat/release-keyset.json`. Keep the manifest at
   `/etc/postfiat/release-manifest.json` with the matching installed binary.
   Both packaged RPC units run `release-manifest-verify` before startup (`docs/specs/validator-rpc-profiles-v1.md:50`, `ops/validator-rpc/postfiat-rpc-private.service:13-16`,
   `ops/validator-rpc/postfiat-rpc-public.service:13-16`).

**Startup differs from admission.** Rust verifies the installed manifest at
its own `valid_from_unix` and checks the selected file's hash and size.
An expired installed release can restart. This command cannot establish
current validity or sequence freshness (`crates/node/src/release_upgrade.rs:847-884`).

## Upgrade and recovery

**Required candidate verification.** Use a trusted Python 3 and GitHub CLI on the upgrade host. Supply `--binary-file` for `--check` and put `provenance.json` beside the local binary. For a downloaded binary, apply fetches attestation evidence through GitHub CLI. Missing tools, absent evidence and policy failures stop candidate admission before service shutdown. An already installed release can return current without admitting a candidate.

Appendix [1], [Source requirements, Basics and Level 1](https://slsa.dev/spec/v1.2/source-requirements#basics), guides the source gate. `.github/workflows/release-build.yml` · `source` checks the protected tag, peeled commit and ancestry. Only `attest` has OIDC and attestation write permissions. It requires `source` and `bundle` and runs `actions/attest-build-provenance@4d101475d8b20a2381f78447822ac1eab6504dd8`. The read-only `verify` job checks the ten subjects before publication. These checks do not certify a SLSA level.

For Appendix [1], [Verifying artifacts, steps 1 and 2](https://slsa.dev/spec/v1.2/verifying-artifacts#how-to-verify), require both the v3 threshold ML-DSA-65 signatures and platform-signed provenance for the same SHA-256. The signed release ID and full revision select the expected tag and commit. `scripts/verify-release-provenance` calls `gh attestation verify` with the GitHub OIDC issuer, repository, signer workflow, source and signer revisions, tagged push and hosted runner policy. It checks the verified in-toto statement, builder, invocation and architecture-specific subject.

* `scripts/verify-release` invokes that policy after signature and ELF validation. For first installation add `--install-to /opt/postfiat/bin/postfiat-node` with a trusted existing parent directory. The installer rehashes a private staged copy and links it without overwriting a node.
* `crates/node/src/release_upgrade.rs` · `execute_upgrade` invokes `UpgradeSystemHooks::verify_provenance` with the embedded policy, then `install_checked` rehashes before replacement. See `provenance_failure_precedes_service_stop` and `python/tests/test_release_provenance.py`.
* `python/postfiat_ops/safe_rollout.py` · `verify_release_candidate` authenticates the binary before local execution, canary backup and copy. Stage the public `release-manifest.json` and `provenance.json` beside it. Provision the independent `/etc/postfiat/release-keyset.json` on the rollout host. `ops/devnet-2/train-a-r9/{stage,roll}.sh` applies the same admission check. Retain deployment bindings separately.

Use the trusted installed node. Check the actual data, guard, binary, unit,
RPC and backup paths first. Defaults name validator-0. Keep the same backup directory across upgrades. Use the same manifest and candidate for both steps.

```sh
postfiat-node upgrade --check --json --manifest-file "$MANIFEST" --binary-file "$CANDIDATE"
```

Read the report before applying. For a healthy canary with the reviewed
defaults, run `postfiat-node upgrade --manifest-file "$MANIFEST" --binary-file "$CANDIDATE"`.
Noninteractive apply requires `--yes`. Without local inputs the node can fetch
over HTTPS with at most five HTTPS redirects. The manifest limit is 1 MiB. See `crates/node/src/main_parts/cli_dispatch.rs:1118-1145`,
`crates/node/src/release_upgrade.rs:80-90`, `crates/node/src/release_upgrade.rs:1457-1499` and `crates/node/src/release_upgrade.rs:2248-2327`.

| Step | Enforced behavior | Source |
|---|---|---|
| Serialize | Take a nonblocking lock. Check mode reports unfinished work. Apply recovers an existing journal first. | `crates/node/src/release_upgrade.rs:585-616`, `crates/node/src/release_upgrade.rs:2184-2225` |
| Anti-rollback | Verify the pinned keyset and current manifest. Lower `release_sequence` fails. Equal sequence with another ID fails. Equal sequence and ID returns up to date before the probe or file comparison. A missing `installed-release.json` supplies no floor. | `crates/node/src/release_upgrade.rs:563-582`, `crates/node/src/release_upgrade.rs:2316-2370` |
| Preflight | Reject chain or genesis mismatch. Apply requires a responding RPC. Check can continue without it. Isolate signer guard from data and backups. Require free space of twice data size plus candidate size plus 512 MiB. | `crates/node/src/release_upgrade.rs:2376-2413`, `crates/node/src/release_upgrade.rs:1354-1375`, `crates/node/src/release_upgrade.rs:2423-2474` |
| Candidate | Enforce size, SHA-256 and SLSA verification for new candidates. Only apply downloads. | `crates/node/src/release_upgrade.rs` · `execute_upgrade`, `verify_provenance` |
| Replace | Journal, stop units, back up chain state, prior binary and any configured prior manifest. Write `backup-manifest.json` last. Replace binary and configured manifest in separate atomic operations, then restart. | `crates/node/src/release_upgrade.rs:2627-2699`, `crates/node/src/release_upgrade.rs:1819-1873`, `crates/node/src/release_upgrade.rs:2747-2778` |
| Commit | Require active units, revision prefix of at least eight characters, height at least the prior height and protected socket signing if used before or after. Persist sequence before clearing the journal. | `crates/node/src/release_upgrade.rs:535-537`, `crates/node/src/release_upgrade.rs:2784-2859` |

**Exit codes** are 0 for success or current, 2 for usage, 3 for security
refusal, 4 for preflight or pending record, 5 for rollback, 6 for failed
rollback, 10 for available and 11 for activation warning. A warning calls
for an activation decision. Do not infer an automatic chain halt from exit 11 (`crates/node/src/release_upgrade.rs:83-90`, `crates/node/src/release_upgrade.rs:2566-2589`).

**On failure**, freeze the roll. Retain the journal and backup. A durable
`record_pending` means health passed and the next apply finishes recording
the sequence. Re-run the same `postfiat-node upgrade` apply command for journal recovery. Other interrupted stages restore from the backup or restart
unchanged units if interrupted before backup completion (`crates/node/src/release_upgrade.rs:2879-2911`, `crates/node/src/release_upgrade.rs:2923-3005`).

Rollback refuses replacement under running units and verifies the backup
before restoring. It carries excluded entries, including vote records and
keys, forward from the failed installation. Never rewind the signer guard.
A partial restore leaves units stopped. With `--catch-up-source HOST:PORT`
the node attempts catch-up before restart. Even after exit 5, compare height,
tip and root with peers before continuing. Exit 6 requires operator intervention (`crates/node/src/release_upgrade.rs:58-78`, `crates/node/src/release_upgrade.rs:2163-2182`,
`crates/node/src/release_upgrade.rs:2019-2100`, `crates/node/src/release_upgrade.rs:3056-3119`, `crates/node/src/release_upgrade.rs:3121-3177`).

### Routine key rotation

Two current signers use `postfiat-node release-keyset-rotation-sign --rotation-file FILE
--new-keyset-file NEW --prior-keyset-id OLD --key-file KEY`. The first
creates the rotation. Subsequent signers inspect the embedded replacement.
They sign canonical `new_keyset` under `postfiat-l1-v2/release-keyset-rotation/v1` (`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3597-3648`,
`crates/node/src/release_upgrade.rs:47-48`, `crates/node/src/release_upgrade.rs:725-751`).

`postfiat-node upgrade --rotate-keyset FILE` checks
`postfiat.release_keyset_rotation.v1`, both sets, matching prior ID, changed
new ID and the installed threshold. It saves a copy suffixed with the old ID,
atomically writes the new keyset and exits. Coordinate the next start with
a matching manifest. Publish both keyset hashes (`crates/node/src/main_parts/cli_dispatch.rs:1293-1313`,
`crates/node/src/release_upgrade.rs:755-845`, `docs/specs/validator-rpc-profiles-v1.md:99-102`).

## Fleet operations

Retain the previous binary and a schema-compatible snapshot through observation.
Stop on unexpected receipts, roster changes, divergent roots or failed conservation checks.
A storage migration can make binary-only rollback unsafe (`docs/runbooks/public-operator-runbook.md:475-480`).

### Devnet-2 train-a-r9

The 30 November 2026 observation links `v0.5.0-devnet2` (sequence 3, revision
`9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`) to six validators. Their binary
SHA-256 was `318a18b32195913e3b8ef477b4a30aa1043fe31ae6ad75bcf41224fb7c418e89`.
The **deployment manifest** SHA-256 was
`9968477254718910a812305218f333e319c07be078925684a6afbf5fd760e056`.
Never substitute that for a public manifest digest. The release notes qualify
`upgrade` on a replica and test-chain validators. The fleet used scripts (`docs/status/chain-state-current.md:50-68`, `docs/runbooks/public-operator-runbook.md:465-468`).

- `stage.sh` compares 24 renamed unit and environment files, creates
  `postfiat.deployment_manifest.v2` and checks all six bindings, binary,
  topology and circuit files. The committed fields omit the public key and
  signature. The full manifest requires one trusted ML-DSA-65 publisher (`ops/devnet-2/train-a-r9/stage.sh:15-33`, `ops/devnet-2/train-a-r9/manifest-fields.json:2-35`,
  `ops/devnet-2/train-a-r9/manifest-fields.json:113-117`, `crates/node/src/batch_snapshot.rs:3534-3630`, `crates/node/src/batch_snapshot.rs:3747-3840`).
- `roll.sh` checks the shipped hash, saves units and runs the staged binary's
  publisher and binding checks before restart. Require two matching process
  hashes, the `--allow-private-action-admission` flag and six identical height, tip and state-root
  readings. Failure stops the loop. The recorded order was 5 through 0 with
  one transfer after each (`ops/devnet-2/train-a-r9/roll.sh:12-25`, `ops/devnet-2/train-a-r9/roll.sh:44-79`, `ops/devnet-2/train-a-r9/roll.sh:91-107`,
  `ops/devnet-2/train-a-r9/README.md:3-9`).
- For this train restore r8's saved units, reload systemd, restart validator
  then RPC. Compatibility was checked on four test validators only. The older `deployments/combined-devnet-20260921/rollback-one.sh:1-37` restores a
  host-specific data anchor and verifies a checkpoint. It belongs to a
  different deployment (`ops/devnet-2/train-a-r9/README.md:11`).

The separate `scripts/postfiat-safe-rollout:5-10` entrypoint requires verified
preflight, signed backup and strict canary-first order. It checks rosters,
verifies a signed checkpoint import, checks incoming file hashes and records
convergence. It requires empty mempools, matching height, tip and root, and
agreement between staged and live signer modes (`python/postfiat_ops/safe_rollout.py:467-482`,
`python/postfiat_ops/safe_rollout.py:959-988`, `python/postfiat_ops/safe_rollout.py:303-325`, `python/postfiat_ops/safe_rollout.py:1048-1079`, `python/postfiat_ops/safe_rollout.py:1118-1139`,
`python/postfiat_ops/safe_rollout.py:1319-1346`, `python/postfiat_ops/safe_rollout.py:1422-1443`).

### Testnet-1 r9 install note

The [11 December handoff](handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md) (#687) leaves `pq-testnet-1-r9` open.
For a manual comparison, **build on two clean hosts of the same architecture** from the same reviewed
`main` revision at or after `bdbb11942`. Compare both reports and SHA-256 values.
Stop on any difference. The handoff specifies the build, without recording a second build
(`docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:49-51`,
`docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:115-118`).

```sh
set -eu
git rev-parse HEAD
cargo build --release --locked -p postfiat-node --bin postfiat-node --features new-devnet-accounts
target/release/postfiat-node release-build-info
sha256sum target/release/postfiat-node
```

Public CI replay and local chains cover the default build. Its v3 approval
cannot transfer to different bytes (`.github/workflows/release-build.yml:35-49`,
`.github/workflows/release-build.yml:64-71`, `.github/workflows/release-build.yml:98-110`,
`crates/node/src/release_upgrade.rs:869-883`).

1. **Deployment publisher.** Follow [manifest creation](runbooks/signed-deployment-manifest.md#create-a-manifest)
   with `--binary-file target/release/postfiat-node`, the actual revision,
   `new-devnet-accounts` included in `--build-features` and all six bindings.
   Verify the publisher, each binding and all four [runtime files](runbooks/signed-deployment-manifest.md#launch-contract)
   (`crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3112-3139`,
   `crates/node/src/batch_snapshot.rs:3655-3690`, `crates/node/src/batch_snapshot.rs:3699-3743`, `crates/node/src/batch_snapshot.rs:3747-3840`).
2. **Fleet operator.** Compare height, tip and state root across all six twice, a few blocks apart.
   Verify each node sees five peers. Back up each host's r8 binary and units.
   For a compatible stage, after guarded preflight and signed backup, advance one host with
   `scripts/postfiat-safe-rollout apply-next --state-file "$STATE"` (`python/postfiat_ops/safe_rollout.py:1337-1364`,
   `python/postfiat_ops/safe_rollout.py:1376-1395`, `python/postfiat_ops/safe_rollout.py:1478-1480`).
   Require the same verified r9 binary for both services and signer startup before node startup.
   Leave both transport settings unset.
3. **Before advancing**, check the running hash, catch-up, ten new committed
   blocks, all peer connections, default `v1` hello and `one-shot` relay, and no
   view change. Observe all six for an hour. Roll `POSTFIAT_VALIDATOR_SESSION_HELLO=v2`
   everywhere before `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`, one restart at a time.
4. **To reverse**, remove relay then hello across all six. Stop the affected
   node and signer, restore their r8 binary and units, restart and check catch-up
   on existing data. Mixed versions and live rollback were untested. The guarded
   tool has no rollback subcommand (`python/postfiat_ops/safe_rollout.py:1447-1480`,
   `docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:55-71`,
   `docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:140-143`).

### Configuration and observation

| Tool | Operator interpretation | Implementation |
|---|---|---|
| `scripts/testnet-config-bundle` (#594) | Set `POSTFIAT_NODE_BIN` to use the reviewed binary. Otherwise the script builds a debug node. It separates public state and topology from the faucet key and mode-0600 per-validator keys. It strips source MAC trailers for per-host migration, compares peers by ID and hashes the sorted file inventory and manifest body. | `scripts/testnet-config-bundle:69-81`, `scripts/testnet-config-bundle:91-102`, `scripts/testnet-config-bundle:125-140`, `scripts/testnet-config-bundle:178-211`, `scripts/testnet-config-bundle:294-303`, `scripts/testnet-config-bundle:352-370`, `scripts/testnet-config-bundle:426-455` |
| Bundle regression | CI uses the release binary. Default sizes are 12 and 25. A separate two-validator case runs the generated setup for validator-1 and verifies state. | `.github/workflows/rust-ci.yml:35-40`, `scripts/test-testnet-config-bundle:150-190`, `scripts/test-testnet-config-bundle:552-567` |
| `scripts/testnet-validator-doctor` (#592) | Use `--no-build --node-bin PATH --data-dir DIR` and `--validator-service node_id=unit`. It reads tagged node state for fallback identity without authenticating the MAC. Inspect permissions, state, metrics, history, index and services. An inactive configured validator is critical. Inactive RPC raises a warning. | `scripts/testnet-validator-doctor:92-100`, `scripts/testnet-validator-doctor:240-251`, `scripts/testnet-validator-doctor:534-609`, `scripts/testnet-validator-doctor:611-636`, `scripts/testnet-validator-doctor:993-1018` |
| Doctor report | Compare chain, genesis, protocol, roots, tips and height lag. Quorum is `floor(2n/3)+1`. Exit 0 covers the observed validators only. Check `quorum_observable` before claiming fleet health. | `scripts/testnet-validator-doctor:196-199`, `scripts/testnet-validator-doctor:919-942`, `scripts/testnet-validator-doctor:965-989`, `scripts/testnet-validator-doctor:1070-1089` |
| `postfiat-node top --once --json --release-manifest-file PATH` | Loopback by default. A verified manifest drives revision and activation warnings. Missing or invalid release evidence yields `UNCHECKED`. Never use the dashboard to authorize installation. | `crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3789-3804`, `crates/node/src/validator_top.rs:197-217`, `crates/node/src/validator_top.rs:653-730`, `crates/node/src/validator_top.rs:742-778` |
| `chain-watch` (#495) | The two-minute timer schedules checks of reachability and height/tip agreement, without comparing state roots. Defaults are two bad checks, a 600-second stall and one hour between repeat alerts. A newly qualifying problem can alert during cooldown. Exit 1 signals an alert, 2 a configuration or state error. Exit 0 can include a suppressed repeat. | `ops/chain-watch/postfiat-chain-watch.timer:4-7`, `ops/chain-watch/postfiat-chain-watch.service:3-9`, `ops/chain-watch/chain_watch.py:22-26`, `ops/chain-watch/chain_watch.py:292-351`, `ops/chain-watch/chain_watch.py:381-417`, `ops/chain-watch/chain_watch.py:546-583` |

## Pre-mainnet gates

**Out of scope for Testnet-1. Non-waivable before mainnet.** These are
promotion requirements. No row below records a completed control or drill.

Use [SLSA v1.2 Build](https://slsa.dev/spec/v1.2/build-requirements) and
[Source](https://slsa.dev/spec/v1.2/source-requirements) for assessment.
[SLSA v1.0](https://slsa.dev/spec/v1.0/) is retired. Tagged releases target **SLSA Build L2** through
[GitHub artifact attestations](https://docs.github.com/en/actions/concepts/security/artifact-attestations).
Require the actual verified bundle for each release. Historical unsigned
builds retain their original Build L0 assessment. No Source or Build L3
level is claimed. The repository controls the signing workflow. Build L3
requires isolation and signing controls beyond a network-disabled compile
or a change to self-hosted runners.

### Testnet-1 reality vs pre-mainnet promotion gates

| Area | Baseline limit | Evidence required for promotion |
|---|---|---|
| Source | Protected tag and main ancestry gate | Protect `main` and release refs, enforce required checks and independent review, prevent bypass and verify a Source Verification Summary Attestation (VSA) issued by source control for the exact revision, including history, provenance and continuous controls. |
| Build L3 | Repository-controlled attestation job | Require an isolated, ephemeral builder and trusted control plane. Bind OIDC identity to the approved issuer, repository, workflow and ref. Keep signing authority and provenance generation outside tenant steps. Check every subject at release approval, first install and upgrade. Reject unsigned or untrusted provenance. |
| Custody | One holder can satisfy quorum | Demonstrate hardware-backed 2-of-3 signing across three independent holders and separate devices. Exercise rotation and loss of one holder. |
| Build environment | Container pinned for node compilation only | Archive all inputs and record compiler, LLVM, linker, sysroot, flags, features, dependency hashes and exact invocation. |
| Reproduction | Same-provider binary comparison and path-tested SBOM | Vary paths, clock, locale, timezone and umask across independent builders. Require byte equality for all seven listed files and `SHA256SUMS`, with signed rebuild results tied to the revision and environment digest. Publish the signed results with the tag. |
| Consensus | Both default targets replay, only default x86_64 runs local chains | Require native aarch64 local-chain parity. Compare roots and receipts with a separately trusted reference. |
| Deployment | Public candidate check and separate fleet publisher | Qualify `postfiat-node upgrade` on fleet validators with the same v3 and provenance checks. Retain host binding checks. Prove canary recovery, signer continuity, snapshot migration and fleet convergence. |
| Recovery | Normal rotation assumes a trustworthy quorum | Exercise the compromise procedure below with independent operators and retain redacted recovery evidence. |

For Build L3 require an in-toto Statement v1 binding each artifact name and SHA-256 to the
[SLSA Build Provenance v1 predicate](https://slsa.dev/spec/v1.2/build-provenance).
Check the predicate type `https://slsa.dev/provenance/v1`, `buildDefinition` including build type, external parameters
and resolved dependencies, and `runDetails` including builder ID and invocation.
Reject unexpected sources, parameters or identities. OIDC alone cannot prove
isolation. Assess [reproducibility](https://reproducible-builds.org/docs/definition/)
on the specified unsigned bytes, excluding timestamps and signatures added later.

### Threat model and compromise revocation

| Suspected compromise | Immediate containment | Evidence required to resume |
|---|---|---|
| Mirror or release channel | Freeze installs and quarantine `latest/release-manifest.json` and affected versions. Preserve hashes and access records. | Reauthenticate the keyset and last good sequence independently. Verify restored files against a trusted signed manifest. |
| One release key | Suspend signing and identify every exposed key and release. | Only if two unaffected keys remain trustworthy, rotate with them, publish old and new fingerprints independently and confirm operator adoption. |
| Quorum or sole custodian | Distrust releases and rotations since the last known good event. Notify operators over independently authenticated channels. | Re-establish trust out of band with fresh hardware keys. Require independent confirmation of the new keyset and sequence floor before accepting a newly signed release. |
| Runner, workflow or builder identity | Disable affected jobs, revoke access, withdraw trust in affected builder identities and quarantine outputs, caches and attestations for the exposure window. | Review source and workflow history, rebuild on clean infrastructure, verify fresh provenance and independent hashes, repeat both consensus suites and issue a higher sequence. |

Identify affected hosts by installed digest. Resume one canary at a time only
after operators confirm the replacement trust anchors and agree on finalized
height, tip and state root. Preserve vote records throughout recovery. Keep
external cryptography, circuit, contract and protocol review and production
storage qualification as separate release requirements.

## Release decision record

For each tag, check three separate statements for the **same artifact
digest**. Record the revision, target, workflow run, binary SHA-256, signed
manifest digest, checkpoint and decision for each target. A missing record
leaves that statement unverified.

| Question | Available evidence | Limit of the evidence |
| --- | --- | --- |
| Did the release keys approve these bytes for this chain? | `crates/node/src/release_upgrade.rs` · `ReleaseManifestV3`, `release_manifest_signing_bytes`, `verify_release_manifest_v3` and `verify_installed_release` | A valid threshold says nothing about independent key holders or builder identity. |
| Did this target execute the qualification workload? | `.github/workflows/release-build.yml` compares two native builds per target, replays both default candidates and checks their hashes and snapshot equality before assembly. | Local chains run on default x86_64 only. Testnet-1 needs separate qualification. Replay logs have no separate signed certification. |
| Can another builder reproduce it? | Compare the attested build manifests and subject digests with a fresh build using the pinned image and `scripts/release-assemble`. | CI compares node bytes within one provider. It cannot establish independent reproduction of all packages. |

### Acceptance procedure for stronger assurance

This procedure is a qualification target. The installer does not enforce it.

1. Verify the signed release ref against an independent trust root. Resolve
   its full commit, workflow revision and reviewed build parameters. Check
   branch and tag protections at release time. A workflow trigger cannot
   prove either setting.
2. Pin a builder image by digest for each target. Preserve compiler, linker,
   libraries, vendored dependency checksums, build flags and any guest images.
   Supply the same verified revision to both builds. Fail on an unknown
   revision. Set `SOURCE_DATE_EPOCH` from a declared source timestamp, normalize
   locale, timezone, file order and ownership, and remap absolute source paths.
3. Rebuild independently in a fresh, network-isolated environment with a
   different work directory and clock. Compare unpacked binaries first, then
   archives. Preserve both hashes and a structural diff on mismatch. Equal
   source revisions alone cannot resolve a disagreement.
4. Require builder-signed provenance and verify the policy in the preceding
   section against each exact subject digest. Bind the independent comparison
   and target-specific replay result to that digest before signing. Withhold
   qualification for any missing target. Recheck the installed digest even
   on the fleet path and after rollback.

For a negative control, substitute a second binary from the same commit but
with different bytes. A matching revision cannot compensate for a failed
digest check. The tests `a_manifest_built_from_the_artifacts_and_signed_by_two_is_a_release`,
`the_pre_start_check_ties_the_running_binary_to_a_signed_manifest` and
`the_installed_manifest_follows_the_binary_forward_and_back` in
`crates/node/src/release_upgrade.rs` cover the local artifact lifecycle.
They supply no build-platform attestation.

## Appendix: Academic Literature & Standards

1. [SLSA: Supply-chain Levels for Software Artifacts (v1.2)](https://slsa.dev/spec/v1.2/) — OpenSSF / SLSA Community (2025). See [Source requirements, Basics](https://slsa.dev/spec/v1.2/source-requirements#basics) and [Verifying artifacts, steps 1–2](https://slsa.dev/spec/v1.2/verifying-artifacts#how-to-verify).
2. [Reproducible Builds: Verifiable Paths from Source to Binary](https://reproducible-builds.org/docs/) — Reproducible Builds Project (2024).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Source history and builder-authenticated output | Protected release ref, OIDC SLSA v1, threshold approval and digest verification | `.github/workflows/release-build.yml` · `source/attest/verify`, `scripts/verify-release`, `crates/node/src/release_upgrade.rs:395-435` | External branch administration, live signing and independent builder assurance require separate evidence |
| [2] Independent parties can reproduce identical bytes from declared inputs | Pin dependencies, compare per-target binaries and isolate archive variation | `rust-toolchain.toml`, `Cargo.lock`, `crates/node/build.rs`, `scripts/release-assemble` | Independent rebuild certification and complete input archival remain open |
