# Release Process

**Operator runbook** · Source revision `13a1affac19915333bf46854d352a5d45d9dff2f`.

Operators start with the selector below. Release leads start at [Release qualification](release-qualification.md). A public release manifest approves bytes for a chain. A deployment manifest binds files to hosts. Keep both records when operating a fleet.

## Upgrade and recovery

The [21 December report](status/chain-state-current.md) records `r15` on all
six testnet-1 validators. Include both read replicas in the rollout and
verify [account history](runbooks/account-tx-index.md#testnet-1-read-replicas)
after catch-up. Check that NAV reading jobs accept the new release.

> **Historical r10 rehearsal.** For r10, stop here until the [r10 runbook](https://github.com/postfiatorg/postfiatl1v2/blob/13a1affac19915333bf46854d352a5d45d9dff2f/ops/testnet-1/r10-rollout-runbook.md) prerequisites and maintenance authorization are satisfied. The rehearsal used disposable copies.

Choose one row. The command identifies the path. Run the common checks first, then follow the linked steps in order. For suspected compromise, go directly to [containment](#threat-model-and-compromise-revocation).

| Situation | Command at the decision point | Qualification and next step |
| --- | --- | --- |
| No trusted installed node | `python3 scripts/verify-release --keyset-file "$KEYSET" --manifest-file "$MANIFEST" --arch "$ARCH" --binary-file "$CANDIDATE" --install-to /usr/local/bin/postfiat-node` | Local bootstrap verifier. Creates a new file only. Follow [First install](#first-install) before running this command. |
| Existing single host or replica using the standard manifest | `postfiat-node upgrade --check --json --manifest-file "$MANIFEST" --binary-file "$CANDIDATE"` | [Single-host upgrade](#single-host-upgrade) has replica and test-chain qualification. Fleet-validator qualification remains open. |
| Approved canary-first fleet stage | `scripts/postfiat-safe-rollout apply-next --state-file "$STATE"` | Only after [preflight and signed backup](#guarded-fleet-rollout). One host per invocation. Testnet-1 r10 requires `--variant testnet1` on the provenance check and remains on hold. |
| Deployment-specific train | `bash ops/devnet-2/train-a-r9/stage.sh` then `bash ops/devnet-2/train-a-r9/roll.sh` | [Historical archive](release-qualification.md#historical-archive) only. These paths hard-code an earlier deployment. Never use them for a new fleet. |

### Common inputs

1. Work in a protected directory in a trusted checkout. Use Python 3.10+, GitHub CLI and the independently authenticated public keyset. Obtain the approved release record separately from the downloaded files. Require the intended chain, genesis, checkpoint, release ID, sequence and keyset ID to match that record.
2. Stage the entire bundle under `release/`, including `provenance.json` and the intended signed v3 manifest as `release/release-manifest.json`. Set the inputs for your path. Stop if any required value is missing.

| Shell input | Source |
| --- | --- |
| `TAG`, `COMMIT` | Approved release tag and reviewed full 40-character commit |
| `ARCH`, `INSTALL_CHANNEL` | Host architecture and approved binary channel from the case list below |
| `EXPECTED_KEYSET_SHA256` | First install only, raw keyset digest from an independent record |
| `KEYSET`, `MANIFEST`, `CANDIDATE` | Installed public keyset, staged manifest and staged executable paths set below |
| `STAGE`, `INV`, `VULTR_KEY`, `STATE` | Fleet only, approved stage report, inventory, credential file and new protected state path |
| `EVIDENCE`, `PUBLISHER_KEY`, `PUBLISHER_PUBLIC_KEY` | Fleet only, backup evidence directory and snapshot publisher’s private and public key files |

3. Select the binary in the same shell. **INSTALL_CHANNEL selects what to install.** The provenance option `--variant testnet1` requires the entire current bundle for **both** channels. Never pass it to the installer or the node.

```sh
KEYSET=/etc/postfiat/release-keyset.json
MANIFEST=release/release-manifest.json
case "${INSTALL_CHANNEL:?}/${ARCH:?}" in
  default/linux-x86_64|default/linux-aarch64) CANDIDATE="release/postfiat-node-$ARCH" ;;
  testnet1/linux-x86_64) CANDIDATE=release/postfiat-node-testnet1-linux-x86_64 ;;
  *) echo "Unsupported channel or architecture" >&2; exit 1 ;;
esac
```

4. For Testnet-1 require the separate `postfiat-testnet-1` manifest with `new-devnet-accounts`. The bootstrap and upgrade tools select the subject from signed chain and feature fields. Complete [Verify build provenance](#verify-build-provenance) once before proceeding. Stop on any disagreement.

### Verify build provenance

Use only `postfiat-release-verified` from a successful tag run for offline
approval. Manual dispatch ends at `postfiat-release-unsigned`. Require the Sigstore bundle as `release/provenance.json` alongside
all ten subjects. These are the seven files in `SHA256SUMS`, the list itself
and `build-manifest-linux-{x86_64,aarch64}.txt`. The two default build
records remain separately attested. Only historical bundles may use the
original five-entry list with eight subjects. Pass `--variant testnet1` to
require all ten subjects, as the workflow does.

Use a trusted checkout and a current
[GitHub CLI](https://cli.github.com/manual/gh_attestation_verify).
Set `TAG` and `COMMIT` from the independently authenticated tag and reviewed
40-character commit. Unpack the entire candidate into `release/`.

```sh
scripts/verify-release-provenance release --variant testnet1 --tag "$TAG" --commit "$COMMIT"
```

Use this full-bundle command even for a current default-channel publication. It requires the feature pair alongside the defaults. For an explicitly historical default-only bundle the corresponding command is `scripts/verify-release-provenance release --variant default --tag "$TAG" --commit "$COMMIT"`. Never use that compatibility path to excuse a missing current artifact.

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

**Candidate verification.** The installer, single-host upgrade and guarded rollout all check the signed binary digest against the attested subject. This narrower check can run on a renamed candidate. It does not authenticate other files in the directory. The installed node embeds the provenance policy and rehashes before replacement. A local candidate requires its sibling bundle. Downloaded upgrades use online verification.

After verification continue to First install, Single-host upgrade or Guarded fleet rollout as selected above.

## First install

**Run nothing from the download.** Use the trusted checkout’s verifier with Python 3.10+ and `dilithium-py` 1.5.1 from `requirements-test.txt`. Require existing trusted directories `/usr/local/bin` and `/etc/postfiat`. The packaged RPC units use `/usr/local/bin/postfiat-node`. Stop if the binary, installed keyset or installed manifest already exists.

1. Obtain `release-keyset.json` independently. Confirm its ID, three distinct entries, threshold two and full raw-file SHA-256 with a trusted operator or offline record. Set `EXPECTED_KEYSET_SHA256` from that record. A digest from the same download cannot establish trust.
2. Authenticate the candidate without installing it. Keep all inputs in the protected directory throughout.

```sh
set -eu
printf '%s  release-keyset.json\n' "${EXPECTED_KEYSET_SHA256:?missing trusted digest}" | sha256sum --check -
python3 scripts/verify-release --keyset-file release-keyset.json \
  --manifest-file "$MANIFEST" --arch "$ARCH" --binary-file "$CANDIDATE"
```

3. Require exit zero and JSON `verified: true`. Require `keyset_sha256` to equal `EXPECTED_KEYSET_SHA256`, `threshold` to equal 2 and `verified_signers` to list at least two approved IDs. Match `chain_id`, `release_id` and `release_sequence` to the approved record, `git_revision` to `COMMIT`, `architecture` to `ARCH` and `binary_sha256` to the verified subject digest. Check genesis, publisher policy and finalized checkpoint independently. Python checks the supplied threshold, signatures, validity, size, digest and ELF machine. It cannot establish a local rollback floor or enforce all Rust keyset rules.
4. Match the raw checksum list to the signed `checksums_sha256` and its seven entries to [artifact coverage](release-qualification.md#artifact-coverage). Run `(cd release && sha256sum --check SHA256SUMS)`. Check signed archive, SBOM and both circuit digests before extraction or use.
5. With installation privileges, provision the keyset, repeat verification with installation enabled and provision the identical signed manifest. Use root-owned directories. On any failure keep services stopped and inspect which files exist before recovery.

```sh
set -eu
test ! -e "$KEYSET"
test ! -e /etc/postfiat/release-manifest.json
test ! -e /usr/local/bin/postfiat-node
install -o root -g root -m 0644 release-keyset.json "$KEYSET"
python3 scripts/verify-release --keyset-file "$KEYSET" --manifest-file "$MANIFEST" \
  --arch "$ARCH" --binary-file "$CANDIDATE" --install-to /usr/local/bin/postfiat-node
install -o root -g root -m 0644 "$MANIFEST" /etc/postfiat/release-manifest.json
sha256sum /usr/local/bin/postfiat-node
```

Compare the final hash to the approved digest before starting services. The installer rehashes a staged copy and links it without replacing an existing executable. Startup verifies the installed manifest at its own `valid_from_unix`. An expired installed release can restart. For any new install run the verifier again against the current clock.

### Interrupted first install

Leave services stopped. Preserve the staged files and identify which of the three destination paths now exist. Compare their digests against the independent keyset digest, verified executable and signed manifest. If all three match, repeat the final checks. For missing or different files, resolve the partial installation with the host owner before proceeding. The create-only verifier cannot repair an existing executable.

## Single-host upgrade

1. **Identify host paths.** Use the trusted installed node. Defaults name validator-0. The signer guard is persistent state that prevents conflicting signatures. Keep `--signer-guard-dir` separate from `--data-dir` and `--backup-dir`. Keep the same backup directory across upgrades. Override `--binary-path`, `--service-units`, `--rpc-host` and `--rpc-port` on both commands if defaults differ.
2. **Check without applying.** Capture the status even in a shell with `set -e`.

```sh
rc=0
postfiat-node upgrade --check --json --manifest-file "$MANIFEST" --binary-file "$CANDIDATE" || rc=$?
printf 'upgrade check exit %s\n' "$rc"
```

3. **Decide.** Require `check_only: true` and an `exit_code` matching the shell status. For a candidate compare `release_id`, `release_sequence` and `target_git_revision` to the approved release. Stop on mismatch or a missing report. Do not chain check mode to apply.

| Exit | Meaning | Immediate operator action |
| --- | --- | --- |
| 0 | `up_to_date` in check mode, success on normal apply | Skip replacement if current. Equal sequence and ID can return before checking installed bytes. Verify the installed digest independently. |
| 2 | Invalid arguments | Correct paths and flags and repeat check. |
| 3 | Security refusal | Stop and resolve the reported trust, rollback or chain mismatch. |
| 4 | Preflight failure or pending record | Inspect the error, journal and backup before recovery. |
| 5 | Rolled back | Freeze rollout until peer checks pass. |
| 6 | Rollback failed | Keep services stopped and escalate recovery. |
| 10 | `upgrade_available` | Review candidate and proceed only with approval. |
| 11 | `activation_imminent` | Review height and warning window with the release lead before applying. This warning cannot establish that the chain halted. |

4. **Apply once.** Require responding local RPC. Where a canary is designated, confirm its health first. Keep the same files and path overrides. Add `--yes` only for an approved noninteractive run.

```sh
postfiat-node upgrade --manifest-file "$MANIFEST" --binary-file "$CANDIDATE"
```

5. **Check the outcome.** Use the exit table above. On success compare the running revision and installed digest with the approved release and perform the [peer comparison](#configuration-and-observation). Stop on disagreement.

### What the tool enforces

| Step | Enforced behavior |
|---|--- |
| Serialize | Take a nonblocking lock. Check mode reports unfinished work. Apply recovers an existing journal first. |
| Anti-rollback | Verify the pinned keyset and current manifest. Lower `release_sequence` fails. Equal sequence with another ID fails. Equal sequence and ID returns up to date before the probe or file comparison. A missing `installed-release.json` supplies no floor. |
| Preflight | Reject chain or genesis mismatch. Apply requires a responding RPC. Check can continue without it. Isolate signer guard from data and backups. Require free space of twice data size plus candidate size plus 512 MiB. |
| Candidate | Enforce size, SHA-256 and SLSA verification for new candidates. Only apply downloads. |
| Replace | Journal, stop units, back up chain state, prior binary and any configured prior manifest. Write `backup-manifest.json` last. Replace binary and configured manifest in separate atomic operations, then restart. |
| Commit | Require active units, revision prefix of at least eight characters, height at least the prior height and protected socket signing if used before or after. Persist sequence before clearing the journal. |

### Journal recovery

**On failure**, freeze the roll. Retain the journal and backup. A durable
`record_pending` means health passed and the next apply finishes recording
the sequence. Re-run the same `postfiat-node upgrade` apply command for journal recovery. Other interrupted stages restore from the backup or restart
unchanged units if interrupted before backup completion.

Rollback refuses replacement under running units and verifies the backup
before restoring. It carries excluded entries, including vote records and
keys, forward from the failed installation. Never rewind the signer guard.
A partial restore leaves units stopped. With `--catch-up-source HOST:PORT`
the node attempts catch-up before restart. Even after exit 5, compare height,
tip and root with peers before continuing. Exit 6 requires operator intervention.

### Routine key rotation

1. Two current signers each use `postfiat-node release-keyset-rotation-sign --rotation-file FILE
--new-keyset-file NEW --prior-keyset-id OLD --key-file KEY`. The first
creates the rotation. Subsequent signers inspect the embedded replacement.
They sign canonical `new_keyset` under `postfiat-l1-v2/release-keyset-rotation/v1`.

2. Run `postfiat-node upgrade --rotate-keyset FILE`. The tool checks
`postfiat.release_keyset_rotation.v1`, both sets, matching prior ID, changed
new ID and the installed threshold. It saves a copy suffixed with the old ID,
atomically writes the new keyset and exits. Coordinate the next start with
a matching manifest.
3. Publish both keyset hashes and verify the installed keyset digest before restarting.

## Guarded fleet rollout

Use this path only for an approved signed deployment stage. Store the release manifest and provenance alongside the staged executable. Confirm the independent publisher, topology, host bindings, circuits and signer modes. Preserve the previous binary, units, signer state and a compatible backup. The tool has no rollback subcommand.

**Recovery prerequisite.** Before preflight require a stage-specific recovery record naming the operator, rollback files and hashes, storage compatibility boundary and restart order. Specify which finalized feature or schema changes forbid a downgrade. Stop if any item is missing. This is an operator check.

1. Run preflight with the fleet inputs above. The example uses validator-1 as canary.

```sh
scripts/postfiat-safe-rollout preflight --stage-report "$STAGE" \
  --inventory-file "$INV" --vultr-api-key-file "$VULTR_KEY" \
  --state-file "$STATE" --canary-validator-id validator-1
```

2. Require verified preflight. Review host identities, planned order and file changes. Stop on unexpected deletion, roster disagreement, pending transactions or unequal height, tip or state root.

```sh
scripts/postfiat-safe-rollout backup --state-file "$STATE" --evidence-dir "$EVIDENCE" \
  --snapshot-publisher-key-file "$PUBLISHER_KEY" \
  --snapshot-publisher-public-key-file "$PUBLISHER_PUBLIC_KEY"
```

3. Require verified signed backup and checkpoint import. Apply once. Before repeating, require the updated state to identify the expected host, the running hash to match the staged executable and validators to agree on height, tip and state root.

```sh
scripts/postfiat-safe-rollout apply-next --state-file "$STATE"
```

### Fleet failure recovery

1. Stop before another `apply-next`. Preserve state, signed backup, evidence, logs and running hashes. Identify the last completed host and any partial replacement.
2. Compare the latest finalized state and storage version with the approved recovery record. Keep affected services stopped if compatibility is uncertain. Do not rewind signer state or restore a binary across an incompatible migration.
3. For a compatible restore, use the stage’s recorded files and startup order. Verify the running hashes and signer continuity, then require peer agreement on height, tip and state root before authorizing another host.

## Configuration and observation

**Peer comparison.** On each validator host set `DATA` to its actual data directory and `NODE_BIN` to the verified installed executable. Set `REPORT` to a fresh protected output path. Use the corresponding trusted executable for a replica.

```sh
scripts/testnet-validator-doctor --no-build --node-bin "$NODE_BIN" \
  --data-dir "$DATA" --output "$REPORT"
```

Require exit zero and `validator_doctor_ok: true`. In each report inspect `validators[].status`. Require nonempty matching `block_height`, `block_tip_hash` and `state_root` at a common height, with the approved chain and genesis. Repeat if samples straddle a block. Stop on persistent disagreement, missing hosts or missing fields. One host alone cannot establish fleet agreement.

| Tool | Operator interpretation |
|---|--- |
| `scripts/testnet-config-bundle` | Set `POSTFIAT_NODE_BIN` to use the reviewed binary. Otherwise the script builds a debug node. It separates public state and topology from the faucet key and mode-0600 per-validator keys. It strips source MAC trailers for per-host migration, compares peers by ID and hashes the sorted file inventory and manifest body. |
| Bundle regression | CI uses the release binary. Default sizes are 12 and 25. A separate two-validator case runs the generated setup for validator-1 and verifies state. |
| `scripts/testnet-validator-doctor` | Use `--no-build --node-bin PATH --data-dir DIR` and `--validator-service node_id=unit`. It reads tagged node state for fallback identity without authenticating the MAC. Inspect permissions, state, metrics, history, index and services. An inactive configured validator is critical. Inactive RPC raises a warning. |
| Doctor report | Compare chain, genesis, protocol, roots, tips and height lag. Quorum is `floor(2n/3)+1`. Exit 0 covers the observed validators only. Check `quorum_observable` before claiming fleet health. |
| `postfiat-node top --once --json --release-manifest-file PATH` | Loopback by default. A verified manifest drives revision and activation warnings. Missing or invalid release evidence yields `UNCHECKED`. Never use the dashboard to authorize installation. |
| `chain-watch` | The two-minute timer schedules checks of reachability and height/tip agreement, without comparing state roots. Defaults are two bad checks, a 600-second stall and one hour between repeat alerts. A newly qualifying problem can alert during cooldown. Exit 1 signals an alert, 2 a configuration or state error. Exit 0 can include a suppressed repeat. |

## Threat model and compromise revocation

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

## Appendix: Academic Literature & Standards

1. [SLSA: Supply-chain Levels for Software Artifacts (v1.2)](https://slsa.dev/spec/v1.2/) — OpenSSF / SLSA Community (2025). See [Source requirements, Basics](https://slsa.dev/spec/v1.2/source-requirements#basics) and [Verifying artifacts, steps 1–2](https://slsa.dev/spec/v1.2/verifying-artifacts#how-to-verify).
2. [Reproducible Builds: Verifiable Paths from Source to Binary](https://reproducible-builds.org/docs/) — Reproducible Builds Project (2024).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Source history and builder-authenticated output | Protected release ref, OIDC SLSA v1, threshold approval and digest verification | `.github/workflows/release-build.yml` · `source/attest/verify`, `scripts/verify-release`, `crates/node/src/release_upgrade.rs` | External branch administration, live signing and independent builder assurance require separate evidence |
| [2] Independent parties can reproduce identical bytes from declared inputs | Pin dependencies, compare per-target binaries and isolate archive variation | `rust-toolchain.toml`, `Cargo.lock`, `crates/node/build.rs`, `scripts/release-assemble` | Independent rebuild certification and complete input archival remain open |
