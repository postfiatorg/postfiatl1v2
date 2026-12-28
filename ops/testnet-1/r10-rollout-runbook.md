# Testnet-1 r10 · operator runbook for Domagoj

**HOLD. No live validators, replica services or wallet proxy were touched.** The
[14 December rehearsal](../../docs/evidence/pq-testnet-1-r10-replay-rehearsal-20261214.md)
used disposable copies. No release was signed or deployed. Everything below
is for a separately authorized maintenance window. Stop at any failed gate.

## 1. Admit the exact build

* Chain `postfiat-testnet-1`, six validators, deployment ID `pq-testnet-1-r10`.
  Require explicit release approval of a reviewed full commit containing the
  [release workflow](../../.github/workflows/release-build.yml) and a protected
  `v*` tag on that commit. The rehearsal used
  `06d7ee0fab31cfcd266ad10e34277943a849d2f1`. Review the delta and repeat
  qualification on the tagged bytes. Never use the deployment ID as the tag.
* Accept only `postfiat-release-verified` from the successful tag push.
  Verify [the complete bundle](../../docs/release-process.md#verify-build-provenance)
  including `postfiat-node-testnet1-linux-x86_64` and
  `build-manifest-testnet1-linux-x86_64.txt`. Require identical candidate and
  rebuild bytes and records from the pinned Rust 1.95.0 container running
  `cargo build --frozen --release -p postfiat-node --bin postfiat-node --features new-devnet-accounts`.
  Default binaries fail Testnet-1 genesis and checkpoint loading.
* Require a separate threshold-signed v3 manifest for the same tag, full
  revision and chain. Pass the feature binary to `--binary-x86-64` and include
  `new-devnet-accounts` in `--build-features`. Only x86_64 is admitted.
  Stage those exact bytes as `postfiat-node` beside `release-manifest.json` and
  the original `provenance.json`. Never bypass
  [candidate authentication](../../python/postfiat_ops/safe_rollout.py).
* Require a [signed deployment stage](../../docs/runbooks/signed-deployment-manifest.md)
  for that same SHA-256, chain, genesis, topology, both circuits and all six
  RPC, transport and isolated signer bindings. Confirm the publisher and release
  keyset fingerprints independently. Reconcile r9-v2 transport settings
  (`POSTFIAT_VALIDATOR_SESSION_HELLO=v2`, `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`)
  in signed configuration. An outstanding drop-in, changed signer shape or
  activation during the window blocks this procedure. Resolve separately.
* Require a fresh full archived replay of the admitted bytes and a mixed r9/r10
  signing and catch-up test on a disposable fleet before live approval. Freeze
  submissions, check clocks, disk headroom and signer health. Keep all six
  online until they agree. Never take two validators down together.

## 2. Operator workstation

Run Bash from the reviewed checkout. Set `STAGE` to the absolute stage report,
`INV` to the approved Vultr inventory, `E` to a new evidence directory,
`VULTR_KEY` to the protected API key file, `SHA` to the approved feature digest,
`TAG` to the authenticated public tag, `REV` to its independently reviewed
40-character commit and `RELEASE` to the complete verified artifact directory.
Establish private localhost RPC
tunnels in validator order on 46000–46005 first. Use Python with the pinned
release dependencies and a GitHub CLI supporting attestation verification.

```bash
set -euo pipefail
umask 077
: "${STAGE:?}" "${INV:?}" "${E:?}" "${VULTR_KEY:?}" "${SHA:?}" "${TAG:?}" "${REV:?}" "${RELEASE:?}"
test "$(git rev-parse HEAD)" = "$REV"
test "$(git rev-parse "refs/tags/$TAG^{commit}")" = "$REV"
mkdir -m 700 "$E"
STATE=$E/rollout.json
RID=pq-testnet-1-r10
ROOT=$(jq -er --arg id "$RID" 'select(.release_id==$id) | .rootfs_dir' "$STAGE")
B=$ROOT/opt/postfiat/releases/$RID
gh attestation verify --help >/dev/null
scripts/verify-release-provenance "$RELEASE" --variant testnet1 --tag "$TAG" --commit "$REV" |
  tee "$E/provenance.txt"
cmp "$RELEASE/postfiat-node-testnet1-linux-x86_64" "$B/postfiat-node"
cmp "$RELEASE/provenance.json" "$B/provenance.json"
printf '%s  %s\n' "$SHA" "$B/postfiat-node" | sha256sum -c -
scripts/verify-release-provenance "$B" --candidate "$B/postfiat-node" \
  --variant testnet1 --arch linux-x86_64 --sha256 "$SHA" --tag "$TAG" --commit "$REV"
scripts/verify-release --keyset-file /etc/postfiat/release-keyset.json \
  --manifest-file "$B/release-manifest.json" --binary-file "$B/postfiat-node" |
  tee "$E/admission.json" | jq -e --arg s "$SHA" --arg r "$REV" --arg t "$TAG" \
  '.verified and .binary_sha256==$s and .git_revision==$r and
   .release_id==$t and .chain_id=="postfiat-testnet-1" and .architecture=="linux-x86_64"'
jq -e --arg sums "$(sha256sum "$RELEASE/SHA256SUMS" | cut -d' ' -f1)" \
  '.artifacts.checksums_sha256==$sums and (.build_features | index("new-devnet-accounts") != null)' \
  "$B/release-manifest.json"
"$B/postfiat-node" release-build-info | tee "$E/build-info.json" |
  jq -e --arg s "$SHA" --arg r "$(git rev-parse --short=8 HEAD)" \
  '.binary_sha256==$s and .build_git_revision==$r and .architecture=="linux-x86_64" and
   .build_profile=="release" and .new_devnet_accounts==true'
scripts/check-lean-formal-proofs --check-sources --strict-sources
fleet_check() {
  PYTHONPATH=python python3 - "$INV" <<'PY'
from pathlib import Path
import sys, json
from postfiat_ops.safe_rollout import parse_inventory, rpc_tunnel_endpoints, fleet_convergence
rows = parse_inventory(Path(sys.argv[1]))
report = fleet_convergence(rows, rpc_tunnel_endpoints(rows, 46000))
if not all(report.get(k) for k in ("verified","height","tip","state_root")):
    raise SystemExit("missing finalized identity")
print(json.dumps(report))
PY
}
fleet_check | tee "$E/before.json"
scripts/postfiat-safe-rollout preflight --stage-report "$STAGE" \
  --inventory-file "$INV" --vultr-api-key-file "$VULTR_KEY" \
  --state-file "$STATE" --canary-validator-id validator-1 --rpc-tunnel-base-port 46000
jq -e '.preflight.verified and .preflight.deletion_count==0 and
       (.order==["validator-1","validator-0","validator-2","validator-3","validator-4","validator-5"])' "$STATE"
jq '.preflight.diff' "$STATE"
```

Review the diff and every host identity. Require two matching six-way samples
at increasing heights, empty mempools and five connected peers per host.
The following backup step stages files on the canary and signs the export
on the workstation. Keep the snapshot publisher key off validators.

```bash
fleet_check | tee "$E/second.json" | jq -e --slurpfile a "$E/before.json" '.height > $a[0].height'
scripts/postfiat-safe-rollout backup --state-file "$STATE" --evidence-dir "$E/backup" \
  --snapshot-publisher-key-file /secure/snapshot-publisher.private.json \
  --snapshot-publisher-public-key-file /secure/snapshot-publisher.public.json
jq -e '.backup.verified and (.applied==[])' "$STATE"
```

## 3. One host at a time

Use the approved inventory and the pinned r9 digest `OLD_SHA`. On **each**
host as root before any apply, set `V` to its verified validator ID. Save the
three units and hash the retained, versioned r9 release. Preserve a protected
copy of this rollback packet off host. Keep the local signer state in place.

```bash
set -euo pipefail
umask 077
[[ ${V:?} =~ ^validator-[0-5]$ ]]
: "${OLD_SHA:?}"
U=postfiat-$V
OLD=/opt/postfiat/releases/pq-testnet-1-r9/postfiat-node
CFG=/etc/postfiat/releases/pq-testnet-1-r9
SAVE=/var/backups/pq-testnet-1-r10-$V
mkdir -m 700 "$SAVE"
printf '%s  %s\n' "$OLD_SHA" "$OLD" | sha256sum -c -
for unit in "$U.service" "$U-rpc.service" "$U-signer.service"; do
  systemctl is-active --quiet "$unit"
  test -z "$(systemctl show -p DropInPaths --value "$unit")"
  test "$(systemctl show -p FragmentPath --value "$unit")" = "/etc/systemd/system/$unit"
  pid=$(systemctl show -p MainPID --value "$unit")
  test "$(readlink /proc/$pid/exe)" = "$OLD"
  cp -a "/etc/systemd/system/$unit" "$SAVE/"
done
test -s "$CFG/deployment-manifest.json"
sha256sum "$OLD" "$SAVE"/*.service > "$SAVE/r9.sha256"
find "$CFG" -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum >> "$SAVE/r9.sha256"
sha256sum -c "$SAVE/r9.sha256"
```

On the workstation run this block **once** with `V=validator-1` first. Then
use validator-0, validator-2, validator-3, validator-4 and validator-5 in
order, with a separate decision after each host. Never loop over apply.

```bash
set -euo pipefail
test "$(jq -er '.order[.applied|length]' "$STATE")" = "${V:?}"
fleet_check | tee "$E/$V-before.json"
scripts/postfiat-safe-rollout apply-next --state-file "$STATE"
jq -e --arg v "$V" '.applied[-1]==$v and .apply_reports[$v].fleet_convergence.verified' "$STATE"
```

The [guarded tool](../../docs/runbooks/safe-validator-rollout.md) checks the
rosters, stages and verifies the signed deployment, stops RPC and transport
then signer, runs offline integrity migration and checkpoint verification,
and starts signer, transport and RPC in order. On the chosen host, using the
same `U` and approved `SHA`, check all running executables.

```bash
set -euo pipefail
: "${U:?}" "${SHA:?}"
for unit in "$U-signer.service" "$U.service" "$U-rpc.service"; do
  systemctl is-active --quiet "$unit"
  pid=$(systemctl show -p MainPID --value "$unit")
  printf '%s  %s\n' "$SHA" "/proc/$pid/exe" | sha256sum -c -
  systemctl show -p NRestarts -p ActiveEnterTimestamp "$unit"
  journalctl -u "$unit" --since '10 minutes ago' --no-pager -p warning
done
```

Check five connected peers, no new restarts, view changes, signer refusals,
storage errors or lag. After ten further commits, run this on the workstation.

```bash
fleet_check | tee "$E/$V-after.json" |
  jq -e --arg v "$V" --slurpfile st "$STATE" '.height >= ($st[0].apply_reports[$v].height + 10)'
```

Repeat the [read probes](../../docs/evidence/pq-testnet-1-r10-replay-rehearsal-20261214.md#local-reads)
through the approved read endpoint. Compare responses at a common height.
After the last host, observe all six for an hour, repeat convergence and
record the hashes, heights and restart counts before reopening traffic.

## 4. Stop and reverse

On a failure freeze the rollout immediately. A failed apply can have promoted
files before updating the state file. Inspect that host first. Keep the other
five healthy. Reverse changed hosts one at a time in reverse actual order.
The guarded tool has no rollback command. Preserve logs and the failed state
file. Never edit it or retry a partial apply blindly.

On the affected host as root, set `V` and `OLD_SHA` as above. Require an
unexpired, trusted r9 deployment and evidence the current finalized state
is r9-compatible. If r10 has finalized a new incompatible feature, hold the
host offline and escalate to the release lead. Never rewind signing marks,
restore replica data to a validator or replace validator keys.

```bash
set -euo pipefail
[[ ${V:?} =~ ^validator-[0-5]$ ]]
U=postfiat-$V
SAVE=/var/backups/pq-testnet-1-r10-$V
OLD=/opt/postfiat/releases/pq-testnet-1-r9/postfiat-node
CFG=/etc/postfiat/releases/pq-testnet-1-r9
DATA=/var/lib/postfiat/$V
printf '%s  %s\n' "${OLD_SHA:?}" "$OLD" | sha256sum -c -
sha256sum -c "$SAVE/r9.sha256"
systemctl stop "$U-rpc.service" "$U.service"
systemctl stop "$U-signer.service"
for unit in "$U.service" "$U-rpc.service" "$U-signer.service"; do
  test "$(systemctl show -p MainPID --value "$unit")" = 0
  install -m 0644 "$SAVE/$unit" "/etc/systemd/system/$unit"
done
systemctl daemon-reload
"$OLD" deployment-manifest-verify --manifest-file "$CFG/deployment-manifest.json" \
  --trusted-publisher-key-file "$CFG/deployment.public.json" --validator-id "$V" \
  --validator-bindings-file "$CFG/$V.bindings.json" --runtime-binary-file "$OLD" \
  --runtime-topology-file "$CFG/topology.json" \
  --runtime-swap-circuit-metadata-file "$CFG/swap.metadata.json" \
  --runtime-private-egress-circuit-metadata-file "$CFG/private-egress.metadata.json"
runuser -u postfiat -- "$OLD" verify-finalized-checkpoint --data-dir "$DATA"
runuser -u postfiat -- "$OLD" verify-blocks --data-dir "$DATA"
for unit in "$U-signer.service" "$U.service" "$U-rpc.service"; do
  systemctl start "$unit"
  systemctl is-active --quiet "$unit"
  pid=$(systemctl show -p MainPID --value "$unit")
  printf '%s  %s\n' "$OLD_SHA" "/proc/$pid/exe" | sha256sum -c -
done
```

If either offline check fails, keep services down. Validate the signed backup
in a fresh isolated directory and obtain a validator-specific recovery plan.
On success repeat the six-way checks at catch-up and ten blocks later, then
the peer, signer and read checks before reversing another host. Start any
future attempt with new preflight state and a new signed backup.
