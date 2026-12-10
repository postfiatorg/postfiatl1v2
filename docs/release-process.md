# Release Process

!!! note "Release record checked 2026-11-30"
    [v0.5.0-devnet2](https://github.com/postfiatorg/postfiatl1v2/releases/tag/v0.5.0-devnet2)
    was published on 28 November at 19:36:29Z from `main` at
    `9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`, release sequence 3.
    All six validators report its x86_64 binary hash in the
    [30 November read](status/chain-state-current.md). The fleet label is
    `train-a-r9` and its rollout uses the script in `ops/devnet-2/train-a-r9/`,
    not `postfiat-node upgrade`. The release notes qualify that command on
    a read replica and test-chain validators, not a fleet validator.
    The public release manifest and the fleet deployment manifest are
    distinct artifacts; their hashes must not be substituted for one another.

PostFiat L1 is currently controlled pre-testnet software. A tagged release is
an immutable engineering artifact, not a mainnet-readiness claim.

Since 21 November 2026 a release is built from a commit on `main` only
([Master State](status/master-state.md)). A short-lived release branch cut from
`main` may set an activation height (for example `release/sol-exit-r2`); until
it is merged back, the running build is not on `main`. Validators are rolled
one at a time with the release kit, and after each host an accepted transfer
and six-way agreement on height, tip and state root are checked (working rules
of the [23 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/handoff-2026-11-23.md)).

1. Start from a clean, reviewed commit with no open P0/P1 publication blocker.
2. Run formatting, locked workspace check/test/Clippy, wallet/proxy tests,
   offline and explicitly configured fork contract suites, strict docs build,
   dependency/license policy, vendored-source verification, and tracked-tree
   plus full-public-history secret scans.
3. Generate the CycloneDX SBOM, signed deployment manifest, checksums, and
   reproducible-build records. A second clean builder must reproduce the node
   hash before promotion.
4. Exercise snapshot migration, rollback compatibility, and a rolling canary.
   Stop on state-root divergence, rejected expected receipts, committee-roster
   mismatch, or any failed conservation/security invariant.
5. Sign the annotated tag and release checksums. Publish only redacted evidence;
   never upload node data, keys, wallet backups, private notes, or raw provider
   captures.
6. Retain the staged prior binary and schema-compatible snapshot until the
   post-release observation window closes.

Production/mainnet promotion additionally requires external cryptography,
circuits, contracts, and protocol review plus HSM/remote-signer custody and a
production storage engine. Those are not implied by this process.

## Public release, signed by two of three

A release that outside operators install is described by one manifest
(`postfiat.release_manifest.v3`) that two of three release signers have signed.
`postfiat-node upgrade` and the pre-start check of the packaged units accept
nothing else. The format and the rules are in
[`validator-rpc-profiles-v1.md`](specs/validator-rpc-profiles-v1.md).

**Who holds the keys today.** The format is two of three signers: release lead,
independent builder, security custodian. Post Fiat is one developer today, and
all three keys are held by that one person. The two signatures on a devnet
release therefore show that the release came from the key holder and was not
altered; they do not show that two people checked it. Release notes say so.
When there are separate people, each makes a key on a machine of its own, and
the keyset is replaced by a rotation (below).

**Once: the keys.** A signer makes a key and hands over only the public entry
the command prints:

```sh
postfiat-node release-key-create --signer-id release-lead-1 --role release_lead --out-file release-lead-1.key.json
```

The three entries, with `threshold: 2`, are the keyset file
(`postfiat.release_keyset.v1`) that operators install at
`/etc/postfiat/release-keyset.json`. The private halves never leave the
key holder's machine and are never in this repository.

**Every release:**

1. Record the lane export guest identity first. If the
   `pft-lane-export-identity` run on the commit to be tagged warns or fails
   that the identity moved, run `scripts/refresh-pft-lane-export-identity`
   on that commit, merge the result and tag the merge commit instead. The
   `lane export guest identity` job of `release-build` rebuilds the guest at
   the tag and the release directory is not assembled when it differs.
   Tag the commit on `main`. The `release-build` workflow builds
   `postfiat-node` for `linux-x86_64` and `linux-aarch64` and assembles the
   release directory with `scripts/release-assemble`: the unit bundle, the
   SBOM and `SHA256SUMS`. Each binary is built on a runner of its own
   architecture and run there once (`release-build-info`); the assembly
   refuses a binary whose ELF machine is not the one its name says. It signs
   nothing and publishes nothing.
2. Build the same tag a second time on a clean machine and compare
   `postfiat-node release-build-info` with `SHA256SUMS`. A different hash stops
   the release. (With one developer this is a second clean build, not a second
   person.)
3. **Before signing, replay devnet-2 from its first block.** The candidate
   imports the public signed full snapshot of `postfiat-wan-devnet-2` into an
   empty folder and re-executes every block from height 1; each header's state
   root and receipt ids must match. The `replay` job of `release-build` runs
   it on the x86_64 binary before the release directory is assembled; the
   release lead runs it again on the binary that will be signed:

   ```sh
   scripts/release-replay-check release/postfiat-node-linux-x86_64 --work-dir /tmp/replay-check
   ```

   It fetches only a tar named `postfiat-wan-devnet-2-h<height>-<time>Z.tar`
   from the snapshot URL's host (no redirect to another host), checks its size
   against the announced `Content-Length` and its SHA-256 against
   `latest.json`, retries a cut-off download three times over 9 minutes (the
   archive pauses about 8 minutes every 6 hours to export), and trusts only the
   publisher key whose SHA-256 it pins (`67de1bf8…8cf7`, publisher
   `pfd4d86c…3d3f`). It prints the signed manifest's export time and height
   and refuses a snapshot exported more than 7 days ago.

   | Exit | Meaning | Whose fault |
   |---|---|---|
   | 0 | every block matched | — |
   | 1 | setup: candidate not executable, work directory not empty, URL not https, key file unreadable | the command line |
   | 2 | usage | the command line |
   | 3 | the archive serves something else: another SHA-256, a name outside the pattern, a redirect to another host, a tar that does not unpack safely | the archive, not the candidate; ask its operator |
   | 4 | the publisher key is not the pinned one | the archive or the pin, not the candidate; stop |
   | 5 | the candidate refused the import (its `error:` line) or imported another tip | the candidate |
   | 6 | the candidate's replay failed; the first differing height when it names one | the candidate |
   | 7 | download cut off or failed four times | archive or network: **re-run** |
   | 8 | candidate killed by SIGKILL/SIGTERM (the OOM killer, a cancelled job), disk or memory full on its error line, output not JSON | the runner: **re-run**; a second exit 8 in a row points at the candidate's memory use |
   | 9 | snapshot older than 7 days | the archive's exporter has stopped, not the candidate (an idle chain is re-exported at the same height; the PASS line shows the height) |
   | 10 | the candidate crashed (another signal, or exited without an `error:` line) | the candidate |

   Only 7 and 8 mean "re-run, not the code" (Re-run failed jobs keeps the node
   builds); 5, 6 and 10 stop the release. Limits: the candidate judges its own
   replay, so a release that weakens `verify-blocks` or its devnet-2
   tolerances passes; only code paths devnet-2 used are exercised; rules that
   switch on at a future height are not tested; the aarch64 binary is not
   replayed. The replay is the node's own `verify-blocks`, not the history
   checkpoint builder, which is a separate replay and fails at block 12
   ([#320](https://github.com/postfiatorg/postfiatl1v2/issues/320)).
   On 30 November it took 18 minutes for 2,059 blocks on the build machine
   (import 13 minutes at 2.5 GiB, replay 6 minutes at 1.6 GiB); the job's
   limit is 90 minutes.

   The `local-chains` job runs real chains with the x86_64 candidate on one
   machine, over loopback. It creates chains of 11, 12, 16 and 25 validators
   and finalizes three transfer blocks on each; every validator must reach the
   same tip, and the proposers must take turns in the validator set's text
   order. Chains above ten validators could not be created before
   [#353](https://github.com/postfiatorg/postfiatl1v2/pull/353); with that fix
   reverted the test fails at once with `required validator keys must be
   sorted unique`. Then six validators run from the generated units, each
   signing through its own signer process, finalize blocks, lose one signer
   and get it back. A failure in either stops the release. To run them by hand
   on the binary that will be signed:

   ```sh
   POSTFIAT_LOCAL_CHAIN_NODE=$PWD/release/postfiat-node-linux-x86_64 \
     cargo test --locked -p postfiat-node --test large_validator_chains -- --ignored --nocapture
   POSTFIAT_LOCAL_CHAIN_NODE=$PWD/release/postfiat-node-linux-x86_64 \
     cargo test --locked -p postfiat-node --test validator_signer_six_chain -- --ignored --nocapture
   ```

   Limits: one machine, so no network distance; three blocks per size; the
   aarch64 binary is not run.
4. The release lead builds the unsigned manifest from the release directory.
   `--release-sequence` is one more than the last release of the chain; the
   checkpoint is a finalized block the signers have checked on their own nodes.

   ```sh
   postfiat-node release-manifest-create --keyset-file release-keyset.json \
     --release-id v0.3.0-testnet --release-sequence 7 \
     --chain-id ... --genesis-hash ... --git-revision <40 hex> \
     --build-features privacy,rpc,transport --protocol-version 2 --min-compatible-protocol-version 1 \
     --checkpoint-height ... --checkpoint-block-hash ... --checkpoint-state-root ... \
     --checkpoint-certificate-id ... --checkpoint-committee-epoch ... \
     --url-base https://releases.postfiat.org \
     --binary-x86-64 release/postfiat-node-linux-x86_64 --binary-aarch64 release/postfiat-node-linux-aarch64 \
     --systemd-bundle release/postfiat-units.tar --docker-profiles release/postfiat-docker-profiles.tar \
     --sbom release/postfiat-cargo-sbom.cdx.json --checksums release/SHA256SUMS \
     --swap-circuit-metadata ... --private-egress-circuit-metadata ... \
     --output release/release-manifest.json
   ```

   For a release that activates at a height, add `--activation-height H
   --advance-warning-blocks N`.
5. Sign with two of the three keys, after checking the manifest against what
   was built and verified:

   ```sh
   postfiat-node release-manifest-sign --manifest-file release-manifest.json --key-file release-lead-1.key.json
   ```

6. Check the result, then publish the release directory under
   `<url-base>/<release-id>/` and the manifest also as
   `<url-base>/latest/release-manifest.json`:

   ```sh
   postfiat-node release-manifest-verify --manifest-file release-manifest.json --keyset-file release-keyset.json \
     --runtime-binary-file release/postfiat-node-linux-x86_64 --arch linux-x86_64
   ```

**A first install** has no trusted `postfiat-node` yet, and a binary must not be
the one to say it is genuine. The operator checks the download with
`scripts/verify-release` (Python and `dilithium-py`; it runs nothing from the
release): the two signatures against the keyset, and the binary against the
manifest. The keyset comes from somewhere other than the download, and its
SHA-256 is published with the release.

After that, an operator runs `postfiat-node upgrade --check` and `postfiat-node
upgrade`: the installed binary checks the next one. A manifest with a lower `release_sequence` than the installed release
is refused.

**Replacing a key.** Two signers of the current keyset sign the new keyset
(`release-keyset-rotation-sign`), and operators apply it with `postfiat-node
upgrade --rotate-keyset`. A manifest signed under the new keyset is refused
until then.

`python/tests/test_release_flow.py` runs these commands end to end.

## Branch rules as they are

This section describes what is enforced today, not a target.

- `postfiatorg/postfiatl1v2` `main` has no branch protection. A pull request
  can be merged by its author without review. With one developer there is no
  second reviewer; the checks below are the gate, and a written review (an
  agent or an outside reader) is requested for changes to consensus, state
  transitions, cryptography, custody, bridge, release or upgrade code. **Every
  finding of such a review is fixed, or named as open in the pull request,
  before the merge.**
- Pull-request jobs that must be green before a merge: `rust-ci / check`,
  `rust-ci / test`, `docs-build / build`, the `product-security-ci` jobs
  (`public-tree-hygiene`, `rust-supply-chain`, `python-sdk`,
  `wallet-and-proxy`, `evm-contracts`) and
  `pft-lane-export-identity / build-lane-export-identity`. GitHub does not
  enforce this on `main`; the person merging does.
- Lane export guest identity. The SP1 guest `programs/pft-lane-export` links
  `crates/types`, `crates/consensus_cobalt` and other crates, so most changes
  there move its ELF and key. While `verifier_pins` in
  `programs/pft-lane-export/releases.json` is empty:
    - on a pull request `build-lane-export-identity` fails only when its two
      builds differ; a moved identity is a warning, and nothing is recorded in
      the pull request;
    - on `main` a moved identity fails the check. Record it in a pull request
      of its own with `scripts/refresh-pft-lane-export-identity`;
    - `release-build` fails when the tagged commit does not build the
      committed identity (step 1 of every release).

    Once `verifier_pins` lists any entry, that is once a verifier contract on
    any network other than a local fork or a local Anvil chain has been
    constructed with a lane export key this repository committed and not
    retired on chain, a moved identity fails every pull request, the refresh
    script refuses, and the move is a governed key rotation. The rules are in
    `programs/pft-lane-export/README.md`, "Identity policy".

The secret-backed `product-security-ci / official-mainnet-fork` job is required
on the exact post-merge release revision before tagging; it is deliberately not
treated as an offline PR success. Publication also requires the exact clean
candidate to pass `scripts/verify-publication-candidate` and
`scripts/test-productionization-closure-table --require-closed`. A skipped,
neutral, cancelled or stale check is not release evidence.
