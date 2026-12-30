# Release qualification and audit reference

Source revision `13a1affac19915333bf46854d352a5d45d9dff2f`. For installation and recovery use the [operator runbook](release-process.md).

## Release qualification

Release leads and signers use this section before publishing a tag’s artifacts. A manual workflow run can exercise qualification but cannot produce the verified tag bundle.

| Who decides | Evidence to require | Stop when |
|---|---|---|
| 1. Release lead tags | Reviewed `main` commit, exact-revision checks and recorded SP1 identity | A required check is missing, stale, skipped, neutral, cancelled or failed |
| 2. Signers approve | Verified provenance, second clean build, native replays, local chains and independently checked finalized checkpoint | Any digest, chain identity or checkpoint differs |
| 3. Release lead publishes | All admitted targets verified against the signed manifest and [publication checks](#publication-checks) passed | The public tree, release directory or signed hashes differ from review |
| 4. Operator installs | Independently authenticated keyset and [bootstrap verification](release-process.md#first-install) | The release server is the only source of trust |
| 5. Operator upgrades | [Upgrade preflight](release-process.md#upgrade-and-recovery), compatible backup and healthy canary | The sequence regresses, safety state is at risk or the fleet disagrees |
| 6. Mainnet promotion review | Evidence for [every promotion gate](#pre-mainnet-gates) | Any gate remains open |

## CI workflows and gates

The tag-only
`attest` job gets `id-token: write` and `attestations: write`. It downloads
the assembled files without checking out or running project code.
`actions/attest-build-provenance` records one signed SLSA v1 statement on
GitHub.

The earlier release policy records an unprotected `main` and permits author merge. Treat the
checks as the merger's responsibility. GitHub settings cannot be inferred from
workflow YAML. Request written review of consensus, state transitions, crypto,
custody, bridge, release and upgrade changes. Fix findings or list them as open
in the PR. Block publication on any open P0/P1.
See the [historical branch rules](https://github.com/postfiatorg/postfiatl1v2/blob/c845b063211e3fe728813d6d34cfa17b9f028632/docs/release-process.md#L220-L232)
and the closure-table check.

| Workflow and trigger | What to inspect |
|---|--- |
| `rust-ci` on PRs and pushes to `main` | `check` runs fmt, locked workspace checks, keyed-ledger tests and Clippy with warnings denied. `release-node` builds the default binary, tests bundle generation and exercises opt-in accounts separately. `collection-dependency` uses nightly-2026-10-27. |
| `rust-ci` test jobs | Read `test` together with `test-node-orchard`, `test-node-validator-loop`, `test-workspace`, `test-pq` and `test-pq-local-chain`. The workspace job checks the default split. With root accounts, `test-node-root` checks the split and runs the node tests except those matching `orchard`, `pq_` or `fastpay_account_epoch::`, which run in `test-node-root-orchard`. `seeded-fuzz-harness` runs 256 iterations. |
| `docs-build` on PRs and pushes to `main` | Python 3.12, hash-locked requirements, index, redaction, implementation boundary and link checks, strict MkDocs build and site upload. |
| `product-security-ci` on PRs, pushes to `main` and dispatch | `public-tree-hygiene` checks tracked text, artifacts, runtime defaults, RPC policy, determinism, crypto, redaction, closure coverage and vectors. `rust-supply-chain` runs cargo-deny, Halo2 checks and SBOM comparison. |
| Product regressions | `python-sdk` runs Python and ops tests including chain-watch. `wallet-and-proxy` tests the proxy and wallets. `open-reserve-proof-kit` tests, fuzzes and rebuilds reader and guest identities. |
| Contract checks | `evm-contracts` runs offline and token suites and expects the official fork test to fail without RPC. `official-mainnet-fork` excludes PRs. Without its RPC secret it warns and skips the actual test. |
| `pft-lane-export-identity` | PR, push to `main` or `token/phase3-base-half`, dispatch or reusable call. Check the comparison result even on a green PR. |
| `release-build` | A `v*` push or manual dispatch runs the read-only qualification jobs. Only a tag push proceeds from `bundle` to `attest` and `verify`. |

**Before tagging**, require the actual official fork test on the exact post-merge
revision. A green warning-only job is insufficient. Sign an annotated tag on
the reviewed `main` commit. The `source` job checks protected tag status and main ancestry. Confirm the required review and bypass settings independently. See the [publication policy, `docs/release-process.md`](https://github.com/postfiatorg/postfiatl1v2/blob/c845b063211e3fe728813d6d34cfa17b9f028632/docs/release-process.md#L252-L257).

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
  OPEN, PENDING or WAIVED.
- The candidate verifier requires a clean, non-shallow checkout, exact ref set,
  allowed symbolic HEAD and matching tree. It validates a private provider
  credential disposition record, including terminal action and UTC ordering.
  This record concerns provider credentials only.
- The verifier invokes `scripts/public-secret-scan` twice. Tree mode scans
  tracked text, skips directories and NUL-detected binaries, and flags oversized
  files. History mode checks added lines in `git log --all -p --text` diffs.
  Review evidence separately before publishing. Exclude keys, backups, node
  data, private notes and raw provider captures.

## Build determinism inventory

| Input or output | Release control | Boundary |
|---|---|---|
| Rust | The native jobs use the multi-architecture Rust 1.95.0 Bookworm OCI image pinned by SHA-256 in `release-build.yml`. The compiler matches `rust-toolchain.toml`. | Default features exclude Testnet-1's `new-devnet-accounts`. |
| Hosted runners | Each target builds twice on separate GitHub-hosted runners. Native `ubuntu-24.04` and `ubuntu-24.04-arm` jobs compare default builds before replay. Assembly compares both x86_64 Testnet-1 builds and their records. | The digest pins container userspace. Host kernel, CPU, orchestration and packaging runners can vary. Both builds share a provider. |
| Cargo resolution | `cargo fetch --locked` precedes `cargo build --frozen` with Docker networking disabled. SBOM generation uses locked offline metadata after a separate fetch. | The fetch relies on external availability. No complete dependency mirror is archived. |
| Vendored Halo2 | Compare with Zcash commit `f6200adaa6ca064d8d2eaa6fcc5e2671232d7249` under `LC_ALL=C`. Check the difference inventory, metadata, licenses and patch hash. | The regression clones upstream and exercises rejection of altered files. |
| Node identity | Check HEAD against the triggering SHA. Require `release-build-info` to report the correct short revision, architecture, release profile and `new_devnet_accounts` flag. | The short embedded revision alone cannot identify the approved bytes. Check the full SHA and signed subjects. |
| Tar metadata | USTAR, sorted repository-relative POSIX names, zero mtime/uid/gid, empty owner and group names, 0755 for Python and shell scripts, 0644 otherwise. | Assembly reads working-tree bytes. Use a clean checkout. |
| CycloneDX 1.5 | Locked Cargo metadata, relative local references, sorted components and dependency lists, available licenses and checksums, lock-derived serial and version, sorted JSON keys. | The SBOM regression compares bytes across checkout paths. It covers the Cargo graph, without certifying the OS or compiler. |

External actions use full commit pins. The local lane workflow comes from the same revision.

| Action | Commit |
|---|---|
| attest-build-provenance v4.2.2 | `4d101475d8b20a2381f78447822ac1eab6504dd8` |
| checkout v4.2.2 | `11bd71901bbe5b1630ceea73d27597364c9af683` |
| upload-artifact v4.6.2 | `ea165f8d65b6e75b540449e92b4886f43607fa02` |
| setup-python v5.6.0 | `a26af69be951a213d495a4c3e4e4022e16d87065` |
| download-artifact v4.3.0 | `d3f86a106a0bac45b974a628896c90dbdf5c8093` |
| setup-node v4.4.0, Node 20.20.2 | `49933ea5288caeca8642d1e84afbd3f7d6820020` |
| cargo-deny-action v2.1.1, cargo-deny 0.20.2 | `3c6349835b2b7b196a839186cb8b78e02f7b5f25` |
| foundry-toolchain v1.4.0, Foundry v1.7.1 | `82dee4ba654bd2146511f85f0d013af94670c4de` |

### Artifact coverage

Each native job computes the file hash and executes `release-build-info`.
Assembly checks ELF magic, 64-bit class, little-endian encoding and machine
number. `scripts/release-assemble` writes seven sorted entries to `SHA256SUMS`
covering three binaries, the Testnet-1 build record, both tar files and the SBOM.
Use the signed fields in `ReleaseManifestV3`.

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
Reproducing the host node alone would miss that change.

1. On `ubuntu-24.04`, install Rust 1.95.0 and SP1 6.3.1. Pull `ghcr.io/succinctlabs/sp1:v6.3.1` and compare its resolved repository
   digest to the egress record. The build command still uses the tag.
2. Export the same Git SHA twice into clean trees on that runner. Build
   twice with `cargo prove build --docker --tag v6.3.1 --locked`. Require
   matching SHA-256 and byte equality. Derive the program key with the CPU
   prover and check its ELF hash. This step generates no proof.
3. Compare the rebuilt hash and key with `program-info.json` and, on a match,
   compare the committed ELF bytes. A moved identity warns only on an
   unenforced PR with zero verifier pins. It fails on main, dispatch and
   release. Two unequal builds always fail. The report upload runs even on
   failure, with 30-day retention.

Read the identity at the approved revision from `programs/pft-lane-export/program-info.json`. The baseline below is a comparison point only.

| Baseline record | Value from `programs/pft-lane-export/program-info.json` |
|---|---|
| ELF SHA-256 | `895b4a6c9f9f760289bf557d08d1ade6df533ac0125fec0cc77e2a44777d6129` |
| Program verifying key | `0x000c3c40c03d2c6d543ed82fe6804313d86d74d31e5b4e0461bccfdd0ec84de9` |
| SP1 image digest | `sha256:0942a27dbe8e38f4b14f3732e779df4027b17bde93e9fbc9e8c773c15eb63400` |

`verifier_pins` is empty.
To record a move, use `scripts/refresh-pft-lane-export-identity` with two
distinct `--run` IDs and a `--reason`. It checks run origin, attempt, artifact
digest, checkout, inputs and agreement. Merge the record and check the merge
commit before tagging. Any verifier pin blocks refresh and requires governed
rotation.

### Replay devnet-2 from height 1

Run on each default native target with its own empty work directory. Set `ARCH` as
above. Assembly compares both replayed binary hashes to the candidates
and requires identical snapshot SHA-256 values. If the archive rotated
between downloads, repeat qualification against a common snapshot.
After verifying the files, restore the executable bit on the selected
binary. The Python replay script drives `snapshot-import-signed` and `verify-blocks`.

```sh
chmod +x "release/postfiat-node-$ARCH"
scripts/release-replay-check "release/postfiat-node-$ARCH" \
  --work-dir "$REPLAY_DIR"
```

- The default source is `https://archive.testnet.postfiat.org/l1v2/snapshot/latest.json`.
  Require a `postfiat-wan-devnet-2-h<height>-<UTC timestamp>.tar` matching the
  chain and height. Redirects must preserve scheme and authority. Check the
  length when announced and the listed SHA-256. Four attempts allow pauses
  of 1, 3 and 5 minutes.
- The default **snapshot publisher key file** SHA-256 is
  `67de1bf85c5a291526856ce55a6344db3118d4d5a87d15d7eede31361beb8cf7`.
  Never use this as a release keyset fingerprint. Match the publisher,
  restrict extraction to plain files and directories under one root and
  reject exports older than seven days. The candidate authenticates the
  signed snapshot during import.
- Match imported chain, height, block hash and state root to the listing.
  Require `verified`, block count equal to height, matching tip and root.
  The candidate applies its own historical receipt and root rules, including
  legacy exceptions. A pass covers only the history exercised. It cannot
  validate a future activation or independently check the verifier itself.

| Replay exit | Operator action, per `scripts/release-replay-check` |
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
the test harnesses separately.

- At 11, 12, 16 and 25 validators, check proposer rotation in text order.
  Finalize three transfers per size, require at least `floor(2n/3) + 1`
  distinct in-set signers and wait for every validator at the same tip.
- Six validators exercise separate signer processes, signer loss and restart,
  migration to a signer and back, and conflicting FastPay orders. CI skips
  the key-file latency measurement. It selects two FastSwap cases for conflict
  refusal after restart and moving a validator with its state.

This is one machine and a bounded workload. WAN latency, prolonged faults and
native Arm local chains remain outside this gate. The manual fixture workflow
`replay-profile-rotation` runs a different workload.

## Manifest and verification artifacts

The public format is `postfiat.release_manifest.v3`. Its signatures live in
the JSON and are detached from the binaries. Approving a new release does
not rewrite the ELF, so a rebuilder can compare the original bytes directly.
The post-quantum 2-of-3 ML-DSA-65 policy expresses release approval independently of a
classical builder signature or OIDC identity. A builder identity alone cannot
authorize a chain checkpoint. Release keys alone cannot attest to a build.

| Record | Fields and acceptance rules |
|---|--- |
| Identity and time | `schema`, nonempty `release_id`, positive `release_sequence`, `created_unix`, inclusive `valid_from_unix` and `valid_until_unix`, nonempty `chain_id`, 96 lowercase hex `genesis_hash`, 40 lowercase hex `git_revision` |
| Build and compatibility | `build_profile` is set to `release`, `rpc_schema` comes from the SDK. The creator supplies `build_features`, `protocol_version`, `min_compatible_protocol_version` and revision. |
| `rollout` | `mode=rolling` requires null `activation_height` and false `halt_if_missed`. Mode `activation_height` requires positive height and `advance_warning_blocks`, with `halt_if_missed=true`. |
| `checkpoint` | Positive `height`, 96 lowercase hex each for `block_hash`, `state_root`, `certificate_id`, plus `committee_epoch`. Signers must check finality independently. The field checks establish shape only. |
| `artifacts` | Each architecture has `binary_url`, `binary_sha256` and positive `binary_size_bytes`. All eight digests, including the six other fields in the coverage table, require 64 lowercase hex characters. |
| `signing_policy` | `keyset_id`, `threshold`, `total_signers`, `algorithm_id` and `signing_context` must match the pinned keyset. |
| `signatures[]` | Each entry has `signer_id`, `publisher`, `algorithm_id`, `public_key_hex`, `signed_at_unix` and `signature_hex`. Reject unknown, repeated, mismatched or invalid entries even after reaching threshold. |

Rust rejects unknown fields on these structures. Both implementations sign
or verify compact, sorted UTF-8 JSON with `signatures` replaced by `[]` under
`postfiat-l1-v2/release-manifest/v3`. Signature timestamps therefore fall
outside the signed payload. Each verified signer counts once.

### Create, sign and publish

Generate each offline signer with `postfiat-node release-key-create --signer-id ID --role ROLE
--out-file PATH`. It creates a new mode-0600 private file and prints the public
entry. Assemble only those entries into `postfiat.release_keyset.v1`. The
[operator profile](https://github.com/postfiatorg/postfiatl1v2/blob/c845b0632/docs/specs/validator-rpc-profiles-v1.md#L50-L80) names release lead,
independent builder and security custodian. The documented release had
**one holder for all three keys**. Two signatures establish two key uses.
They cannot establish two independent reviews.

Use threshold 2 and total 3. Rust permits larger sets with at least three
signers and a threshold from two through the total. It checks distinct
nonempty IDs, distinct valid ML-DSA-65 public keys, algorithm and context.

Complete the [provenance procedure](release-process.md#verify-build-provenance) before manifest creation. The commands below cover the default channel. For Testnet-1 create a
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
activation add `--activation-height H --advance-warning-blocks N`.

```sh
set -eu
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
node to check **both** binaries before publishing.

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

Check current validity for both files with the [bootstrap verifier](release-process.md#first-install). Publish the reviewed
files under `$BASE/$TAG/` and the identical manifest at
`$BASE/latest/release-manifest.json`. Record the keyset SHA-256, custody
limits and exact test coverage. The default channel is
`https://releases.postfiat.org/latest/release-manifest.json`.

## Audit reference

| Boundary | Implementation at `13a1affac` |
| --- | --- |
| Tagged bundle | `.github/workflows/release-build.yml` · `source`, `bundle`, `attest`, `verify` and `scripts/verify-release-provenance` · `verify` |
| Bootstrap | `scripts/verify-release` · `check_manifest`, `check_signatures`, `check_binary`, `install_verified` |
| Upgrade | `crates/node/src/release_upgrade.rs` · `verify_installed_release`, `execute_upgrade`, `verify_provenance`, `install_checked`, `provenance_failure_precedes_service_stop` |
| Fleet | `python/postfiat_ops/safe_rollout.py` · `verify_release_candidate`, `verify_local_stage`, `fleet_convergence`, `parser` |
| RPC startup | `ops/validator-rpc/postfiat-rpc-private.service` and `ops/validator-rpc/postfiat-rpc-public.service` · `ExecStartPre` |

## Release decision record

For each tag, check four separate statements for the **same artifact
digest**. Record the revision, target, workflow run, binary SHA-256, signed
manifest digest, checkpoint and decision for each target. A missing record
leaves that statement unverified.

| Question | Available evidence | Limit of the evidence |
| --- | --- | --- |
| Did the build platform attest the bytes? | Verified tag bundle and matching subject digest | No independent rebuild or execution guarantee. |
| Did the release keys approve these bytes for this chain? | `crates/node/src/release_upgrade.rs` · `ReleaseManifestV3`, `release_manifest_signing_bytes`, `verify_release_manifest_v3` and `verify_installed_release` | A valid threshold says nothing about independent key holders or builder identity. |
| Did this target execute the qualification workload? | `.github/workflows/release-build.yml` compares two native builds per target, replays both default candidates and checks their hashes and snapshot equality before assembly. | Local chains run on default x86_64 only. Testnet-1 needs separate qualification. Replay logs have no separate signed certification. |
| Can another builder reproduce it? | Compare the attested build manifests and subject digests with a fresh build using the pinned image and `scripts/release-assemble`. | CI compares node bytes within one provider. It cannot establish independent reproduction of all packages. |

## Historical archive

The following records describe prior trains. Commands and rollback assumptions belong to the named deployments only. They confer no current authorization.

### Devnet-2 train-a-r9

The 30 November 2026 observation links `v0.5.0-devnet2` (sequence 3, revision
`9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`) to six validators. Their binary
SHA-256 was `318a18b32195913e3b8ef477b4a30aa1043fe31ae6ad75bcf41224fb7c418e89`.
The **deployment manifest** SHA-256 was
`9968477254718910a812305218f333e319c07be078925684a6afbf5fd760e056`.
Never substitute that for a public manifest digest. The release notes qualify
`upgrade` on a replica and test-chain validators. The fleet used scripts.

- `stage.sh` compares 24 renamed unit and environment files, creates
  `postfiat.deployment_manifest.v2` and checks all six bindings, binary,
  topology and circuit files. The committed fields omit the public key and
  signature. The full manifest requires one trusted ML-DSA-65 publisher.
- `roll.sh` checks the shipped hash, saves units and runs the staged binary's
  publisher and binding checks before restart. Require two matching process
  hashes, the `--allow-private-action-admission` flag and six identical height, tip and state-root
  readings. Failure stops the loop. The recorded order was 5 through 0 with
  one transfer after each.
- For this train restore r8's saved units, reload systemd, restart validator
  then RPC. Compatibility was checked on four test validators only. The older `deployments/combined-devnet-20260921/rollback-one.sh` restores a
  host-specific data anchor and verifies a checkpoint. It belongs to a
  different deployment.

### Testnet-1 r9 install note (open at handoff)

The [11 December handoff](handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md) leaves `pq-testnet-1-r9` open.
For a manual comparison, **build on two clean hosts of the same architecture** from the same reviewed
`main` revision at or after `bdbb11942`. Compare both reports and SHA-256 values.
Stop on any difference. The handoff specifies the build, without recording a second build.

```sh
set -eu
git rev-parse HEAD
cargo build --release --locked -p postfiat-node --bin postfiat-node --features new-devnet-accounts
target/release/postfiat-node release-build-info
sha256sum target/release/postfiat-node
```

Public CI replay and local chains cover the default build. Its v3 approval
cannot transfer to different bytes.

1. **Deployment publisher.** Follow [manifest creation](runbooks/signed-deployment-manifest.md#create-a-manifest)
   with `--binary-file target/release/postfiat-node`, the actual revision,
   `new-devnet-accounts` included in `--build-features` and all six bindings.
   Verify the publisher, each binding and all four [runtime files](runbooks/signed-deployment-manifest.md#launch-contract).
2. **Fleet operator.** Compare height, tip and state root across all six twice, a few blocks apart.
   Verify each node sees five peers. Back up each host's r8 binary and units.
   For a compatible stage, after guarded preflight and signed backup, advance one host with
   `scripts/postfiat-safe-rollout apply-next --state-file "$STATE"`.
   Require the same verified r9 binary for both services and signer startup before node startup.
   Leave both transport settings unset.
3. **Before advancing**, check the running hash, catch-up, ten new committed
   blocks, all peer connections, default `v1` hello and `one-shot` relay, and no
   view change. Observe all six for an hour. Roll `POSTFIAT_VALIDATOR_SESSION_HELLO=v2`
   everywhere before `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`, one restart at a time.
4. **To reverse**, remove relay then hello across all six. Stop the affected
   node and signer, restore their r8 binary and units, restart and check catch-up
   on existing data. Mixed versions and live rollback were untested. The guarded
   tool has no rollback subcommand.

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
| Recovery | Normal rotation assumes a trustworthy quorum | Exercise the [compromise procedure](release-process.md#threat-model-and-compromise-revocation) with independent operators and retain redacted recovery evidence. |

For Build L3 require an in-toto Statement v1 binding each artifact name and SHA-256 to the
[SLSA Build Provenance v1 predicate](https://slsa.dev/spec/v1.2/build-provenance).
Check the predicate type `https://slsa.dev/provenance/v1`, `buildDefinition` including build type, external parameters
and resolved dependencies, and `runDetails` including builder ID and invocation.
Reject unexpected sources, parameters or identities. OIDC alone cannot prove
isolation. Assess [reproducibility](https://reproducible-builds.org/docs/definition/)
on the specified unsigned bytes, excluding timestamps and signatures added later.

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
4. Require builder-signed provenance and verify the [provenance policy](release-process.md#verify-build-provenance) against each exact subject digest. Bind the independent comparison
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
