# Testnet r12 · fresh genesis for 25 validators

**HOLD.** This is an operator procedure for a separately approved window.
No reset has been performed. The measurement revision `2449b304b` lacks
fee schedule v1. Require a signed implementation and all evidence below
before changing public routing or retiring r11. Stop at any failed check.

Choose and record one domain before collecting registrations.

* Prefer `postfiat-testnet-2` with a separate fleet, endpoints and service
  namespaces. Keep Testnet-1 intact. Fence writes to the old route at handover.
* Reusing `postfiat-testnet-1` requires an announced outage and a new genesis
  hash. Prove every wallet, index, signer and retry queue distinguishes both
  histories before approval. Chain-ID-only storage must be separated first.
  Six retained hosts plus 19 new ones start as a single new roster.
* Neither path admits validator 8 on r11. Its genesis omits compact recovery.
  Never edit the old genesis or run the [r10 rolling apply](r10-rollout-runbook.md)
  across genesis hashes. Rehearsals use disposable keys and isolated data.

## 1. Admit the build and freeze the inputs

- [ ] Record chain `CHAIN`, deployment ID `RID`, protected tag `TAG`, full
  reviewed commit `REV`, admitted binary digest `SHA`, operator and UTC window.
  Create an empty protected evidence directory `E`. Use Bash with
  `set -euo pipefail` and `umask 077` throughout. Keep private material out of E.
- [ ] Follow [release provenance](../../docs/release-process.md#verify-build-provenance)
  and the [r10 admission checks](r10-rollout-runbook.md#2-operator-workstation)
  through build info, substituting the approved chain, tag and release directory.
  Require the verified tag bundle, identical rebuild, feature binary
  `new-devnet-accounts`, threshold-signed v3 release manifest, matching keyset,
  SHA-256 and revision. Verify the artifact is authorized for the chosen chain.
  Save `admission.json`, `provenance.txt` and `build-info.json`. Set `BIN` to that
  binary. Reject any tool or manifest still assuming six or the wrong chain.
- [ ] Require fee-schedule-v1 §§6–7 sign-off, Rust/Lean equality, strict proof
  inventory and T-1 through T-14 on this release. Replay r11 with activation
  absent on a disposable archive copy. Compare exact tip and state root.
  Check height-one floor, floor minus one, burn, v1 quotes and budget refusals.
  **Calibrated in `fee-schedule-v1`.** The [measurements](../../docs/status/fee-schedule-v1-provisional-measurements-20261215.md)
  cover 13 fixtures and 520 timed samples. Check 16 atoms per FastPay vote,
  native Orchard proof atoms `max(6000 × actions, 14000)` and units
  `max(125 × actions, 325)` per bundle, and 42,000 atoms / 1,050 units per
  AssetOrchard proof (84,000 / 2,100 for private primary). PQ Binius stays
  at 4,500 atoms / 250 units before fee scaling. Finish T-13 for the other
  six SP1 operations, dual-proof egress and larger-quorum FastSwap. Recheck
  signed v1 payloads, funded native bundles and 17-vote transport limits.
- [ ] Start from reviewed new-chain defaults. Require protocol 1,
  `validator_count = 25`, `replicated_state_v2_activation_height = 0`,
  `consensus_v2_activation_height = 1`, root account hash, independent account
  governance and a fresh validator profile nonce. Collect 25 distinct
  vote/emergency/link bindings and registration proofs over the final descriptor.
  Check governance thresholds, supply, public faucet account, fee policy,
  bridge and circuit pins. Include this exact fragment in `genesis.json`
  before registration and signing. Without ordered history v2 the services
  refuse to open a fresh store. Without heartbeat blocks an idle chain
  produces no empty block.

```json
{
  "ordered_history_v2_activation_height": 1,
  "heartbeat_block_activation_height": 1,
  "fee_schedule_v1_activation_height": 1,
  "fastpay_compact_recovery_activation_height": 1,
  "fastpay_pruning_v1_activation_height": 1,
  "compact_vote_activation_height": 1,
  "fastpay_recovery_v2_activation_height": 1,
  "orchard_resource_limits_v1": true
}
```

Set `G` to the complete genesis file. Supply the 25 private hosts in numeric
validator order as CSV `HOSTS` and approved port bases `P2P` and `RPC`. Check
the generated ID-to-host mapping individually. The emitted peer list uses
lexical order. Use the protocol digest `GENESIS_HASH` for clients. Record the
file checksums separately.

```bash
: "${BIN:?}" "${G:?}" "${E:?}" "${CHAIN:?}" "${HOSTS:?}" "${P2P:?}" "${RPC:?}"
jq -e --arg chain "$CHAIN" '
  .chain_id==$chain and .protocol_version==1 and .validator_count==25 and
  .replicated_state_v2_activation_height==0 and .consensus_v2_activation_height==1 and
  .ordered_history_v2_activation_height==1 and .heartbeat_block_activation_height==1 and
  .root_account_hash!=null and .account_governance!=null and
  .fee_schedule_v1_activation_height==1 and .fastpay_compact_recovery_activation_height==1 and
  .fastpay_pruning_v1_activation_height==1 and .compact_vote_activation_height==1 and
  .fastpay_recovery_v2_activation_height==1 and .orchard_resource_limits_v1==true and
  ([.validator_profile.validators[].binding.validator_id] | unique | length)==25' "$G"
"$BIN" topology --genesis-file "$G" --hosts "$HOSTS" --base-port "$P2P" \
  --rpc-base-port "$RPC" --output "$E/topology.json"
GENESIS_HASH=$(jq -er --slurpfile g "$G" '
  select(.chain_id==$g[0].chain_id and
    [.peers[].node_id]==[$g[0].validator_profile.validators[].binding.validator_id]) |
  .genesis_hash | select(test("^[0-9a-f]{96}$"))' "$E/topology.json")
sha256sum "$G" "$E/topology.json" "${FAUCET_PUBLIC:?}" > "$E/inputs.sha256"
```

- [ ] Compare the digest with an independent generation and require it differs
  from r11. Stage [signed deployment units](../../docs/runbooks/signed-deployment-manifest.md)
  for all 25 with isolated signers, identical binary, topology, both circuit
  metadata files, RPC schema, environment and service bindings. Pin
  `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and
  `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`. Reconcile every drop-in.
  Prestage the two replica and application configurations with writes disabled.
- [ ] Before signing, require each staged transport unit to run
  `transport-validator-node` to propose blocks. Reject the listener-only
  `transport-validator-serve`. Require `--timeout-ms 90000 --heartbeat-ms 60000`,
  `--view-timeout-ms 120000 --max-view-timeout-ms 300000` and
  `--poll-ms 250 --round-timeout-ms 60000`.
- [ ] Require each staged `validator-signer-serve` unit to pass the validator's
  registered link key with `--link-key-file`. Before first start, initialize
  the fresh guard once as the signer user. Run the unit's command with the
  same key files, `--state-dir`, `--chain-id` and `--genesis-hash`, substituting
  a private temporary `--socket` and adding `--initialize-state`. Stop it when
  ready. Never put `--initialize-state` in the unit.

## 2. Require all nine gates before cutover

Use [Domagoj's gate table](../../docs/handoffs/2026-12-15___dravlic__r11_checked_on_six_gates_for_25_fee_and_cobalt_review_and_live_round_times.md)
and the [network benchmark](../../docs/specs/network-benchmark-v1.md).
Agree the targets and client limits in advance. Clear 1–7 before 8–9.
Only gate 4 calls for separately authorized traffic on the old six. Never
inject faults or change membership there. Use the isolated candidate for
the other exercises. Keep gate logs, UTC windows, config hashes, receipts,
per-host measurements and full common-height headers under E.

| Gate | Required evidence |
| --- | --- |
| 1. r11 history | Signed release verified, 12/12 installed and running hashes, original 7,007/7,007 replay with exact tip and root, admission, rollout and six validator-after records, both replicas caught up. Resolve missing records and restart discrepancies before proceeding. |
| 2. Genesis | 25/25 agree on domain and active roster. Finalize with exactly 17 distinct eligible votes. Refuse 16. Verify the first block uses compact recovery and v1. |
| 3. Payment | One ordinary confirmation and a Task Node send and unwrap using two activated wallets, updated client, ≤16 inputs and 17/25 certificates. Reconcile fees, receipts and balances. Separately exercise 64 inputs, reject 65 and check compact recovery round-trip. |
| 4. Six-host baseline | With approval send 50 ordinary transfers from one sender through the chosen route. Require 50/50, zero loss or duplication and 6/6 matching state. Capture send and confirmation rates, retries, median/p95/p99 waits, block bytes, disk growth and CPU per block. |
| 5. Steady rounds | ≥20 minutes of 25/25 agreement, zero stalls, unexpected restarts or view changes. Repeat at 5 s heartbeat and report production settings separately. Collect ≥100 empty rounds for the baseline. |
| 6. Regional recovery | Lose two leaders in different regions in separate trials with production timers and payments running. Require next final block within 300 s each time. Reconnect a lagging validator, prove missing blocks came from peers, compare height, tip and root, require its first valid vote within 300 s of return and continued 25/25 agreement. Record longest client wait. |
| 7. Running admissions | On independent compact-enabled rehearsals add 6→7→8 and 24→25 under traffic. Check thresholds 5/6 → 5/7 → 6/8 and 17/24 → 17/25. Capture old/new rosters, last old and first new blocks, late old votes refused, same effective height everywhere and ten further matching blocks per change. Zero conflicting decisions. |
| 8. Load | 50 transfers from one sender then 1,000 from 20. ≥99% confirmed per step, p95 ≤7 s then ≤11 s, loaded p99 ≤12 s. Explain every refusal, zero lost or duplicate results, 25/25 agreement. Record median, maximum, retries and payments/s. |
| 9. Growth | ≤530,000 B for a comparable single-transfer block. Over 60 min steady load record bytes/block, disk growth/payment, median and p95 CPU seconds/block on all 25. Zero size refusals or growing queues. |

Time transfers from first submit through confirmation including retries.
Freeze proxy and request limits. Set the FastPay growth target from the
six-host comparison.

**Gate 3 fails if FastPay p50 exceeds 500 ms or p95 exceeds 1,000 ms.**
Run the [T2 L0 proxy test](../../docs/specs/network-benchmark-v1.md#8-what-passes)
on the isolated candidate. Time 50 consecutive sends from the first
`owned_sign_v3` request through the `owned_apply_v3` reply with 17 distinct
signed committee acknowledgements, including retries. Require 50/50.
Flag every send over 1 s as unacceptable. Record the maximum, convergence
wait, proxy apply timings and later block inclusion separately. Repeat
through Task Node and report each route separately. Never pool committee
sizes or substitute a certificate-only measurement.

For a FastLane `Redeem`, `AnchorCheckpoint`, `Control` or `IssuerControl`
filing on the isolated candidate, fund the sponsor's **32-byte fee address**
and [sign the primary JSON](../../docs/navcoins/pftl-tools.md#sign-the-fastlane-submission-fee)
before submission. Use the current ledger and a dedicated ML-DSA-65 key.

```bash
postfiat-node fastlane-submission-fee-sign --data-dir DIR --fastlane-primary-file primary.json \
  --sponsor-key-file sponsor.json --output-file signed.json
```

For independent reads use the [fleet reader](../../benchmarks/live-network/run)
with an approved private inventory including both replicas. Supply `SINCE`
as a UTC timestamp ending in Z. Verify the full RPC status and common-height
headers separately. The reader covers empty rounds.

```bash
python3 benchmarks/live-network/run --inventory "${READ_INV:?}" --since "${SINCE:?}" \
  --release "$TAG" --commit "$REV" --profile r12-25 --min-validators-up 25 \
  --max-replica-lag 0 --round-targets-ms 3000,3500 > "$E/empty-rounds.jsonl"
```

Use the r11 timer baseline for gate 6 unless a changed profile is approved and
requalified. Values in ms are timeout 90000, heartbeat 60000, view 120000,
max view 300000, poll 250 and round 60000. The recovery stopwatch starts
at loss or reconnection independently of the configured view timeout.

**Fee gate T-15.** Repeat 8–9 with ordinary traffic alongside uncached
full-proof blocks. Use fresh valid funded actions. Require actual block
contents and budget counters for every mix, including the 4,000 total /
3,000 discretionary boundary. A missing proof route or an unbuildable mix
keeps the gate open. Never substitute summed microbenchmarks.

* 4 SP1
* 2 AssetOrchard swaps + 2 two-action native bundles + 1 PQ Binius + 1 SP1
* 6 two-action native bundles + 1 AssetOrchard swap + 1 SP1
* 2 eight-action native bundles + 4 PQ Binius + 1 SP1
* 4 PQ Binius + 3 SP1
* 1 private primary redeem + 2 two-action native bundles + 1 PQ Binius + 1 SP1
* 8 two-action native bundles + 1 PQ Binius + 1 SP1 (3,850 units)
* 9 one-action native bundles + 1 SP1 (3,925 units)

The first six mixes use 4,000 units each. Separately check that the third
swap is refused at 3,150 discretionary units and that a swap after eight
two-action bundles is refused at 3,650. An SP1 proof must still fit after
either refusal.

Record proposer apply, round time, refusals, memory and backlog against
the empty baseline. Require **round p50 <3.0 s and p90 <3.5 s for every mix**.
The 350 ms apply target is diagnostic. T-14 compares sequential results
with 1/4/8 workers, cache on and off. On failure follow D-5 with reviewed
caps 3,000/2,000 then 2,000/1,000, updated Lean and a fresh qualification
at each step. Stop if the floor fails or a required operation no longer
fits. At 2,000 discretionary units a private primary is excluded. At
1,000 even one AssetOrchard proof is excluded.

## 3. Freeze and preserve r11

- [ ] Record all six hosts (`validator-0` through `validator-5`), both replica
  launchers (historical local RPC ports 39700 and 39701), service owners,
  unit names, environment paths and routing targets. Confirm current values.
  Announce the cutoff. Disable Task Node payouts, starter grants, wallet
  submissions, NAVCoin jobs and bridge intake. Drain in-flight work to final
  receipts or an explicitly reconciled hold. Stop retry workers, Solana
  relayer (r11 unit `pft-sol-testnet-1-relay.service`) and proof-submitter, `navcoin-relay` and `wallet-proxy`. Save
  outboxes, cursors, balances, pending claims, route, custody and nonce records.
  Do not abandon backed liabilities at reset.
- [ ] Require empty mempools, 6/6 common block hash and state root, 2/2
  replicas ready at zero lag. Save status, block headers and unit/restart
  records. For a replacement, stop replica followers, then stop RPC and
  transport on **all six**, then their signers. Confirm MainPID zero and
  fence automatic restarts. Record the final offline height, tip, root and
  signing high-water marks per host. Resolve any last heartbeat skew before
  retiring data. For parallel Testnet-2 use consistent r11 backups at a
  recorded common height and leave its separately routed readers intact.
- [ ] Preserve each host's complete data and block archive, r11 binary,
  `genesis.json`, topology, release and deployment manifests, bindings,
  circuits, units, drop-ins and protected configuration. Keep each signer
  store and key under its existing custody with current signing marks.
  Preserve both replica stores separately. Hash, copy off host, verify the
  checksums there and retain immutable originals. A checkpoint alone cannot
  replace historical blocks. No wipe or in-place initialization.
  Keep all six validator stores, their signer records and both replica stores
  untouched until the release lead approves the new network because they are
  the only way back to r11.

Export on a stopped validator or consistent isolated copy using the verified
r11 binary `OLD` and data path `DATA`. Copy the resulting `unsigned` directory
to the protected workstation. Keep the snapshot publisher key off validators.

```bash
"$OLD" snapshot-export-finalized-checkpoint --data-dir "$DATA" --snapshot-dir "$E/unsigned"
```

On the workstation set `V` to that source ID. Use fresh paths and the trusted
snapshot publisher pair. Set `PUB_KEY_FILE` to the publisher signing key
and `TRUSTED_PUBLIC` to its independently verified public key. Compare both
checkpoint reports with the frozen identity. Run the two archive replays
on **separate full copies**.

```bash
"$OLD" snapshot-import-finalized-checkpoint --snapshot-dir "$E/unsigned" \
  --data-dir "$E/source" --node-id "$V"
"$OLD" snapshot-export-signed-finalized-checkpoint --data-dir "$E/source" \
  --snapshot-dir "$E/signed" --publisher-key-file "${PUB_KEY_FILE:?}"
"$OLD" snapshot-import-signed-finalized-checkpoint --snapshot-dir "$E/signed" \
  --data-dir "$E/restore-test" --node-id "$V" --trusted-publisher-key-file "${TRUSTED_PUBLIC:?}"
"$OLD" verify-finalized-checkpoint --data-dir "$E/source" | tee "$E/source.json" | jq -e .verified
"$OLD" verify-finalized-checkpoint --data-dir "$E/restore-test" | tee "$E/restored.json" | jq -e .verified
"$OLD" verify-blocks --data-dir "${R11_COPY:?}" | tee "$E/r11-replay.json"
"$BIN" verify-blocks --data-dir "${R12_COPY_OF_R11:?}" | tee "$E/r12-legacy-replay.json"
```

- [ ] Require all blocks, exact final tip and root in both replays. Store
  signed backup, trust fingerprint and restore evidence off host. Require
  release lead approval of the archive before detaching any old volume.
  Mount fresh volumes for the new chain. Retain the r11 volumes for reversal.

## 4. Start the new domain behind closed ingress

- [ ] Install the admitted release and signed units on each of the 25 hosts.
  Verify staged files against the approved hashes. Assign the matching new
  isolated signer and a fresh, unique store per registration. No r11 WAL,
  checkpoint, lock, key or signing journal enters r12. Confirm clock, disk,
  private links and signer ownership. Set `V` to the local validator ID,
  `CFG` to its signed release config, `DATA` to its unused signed data path
  and `G` and `FAUCET_PUBLIC` to the identical reviewed public files.
  Run as the appropriate service owner with protected evidence output.

```bash
[[ ${V:?} =~ ^validator-([0-9]|1[0-9]|2[0-4])$ ]]
test ! -e "${DATA:?}"
printf '%s  %s\n' "${SHA:?}" "$BIN" | sha256sum -c -
"$BIN" deployment-manifest-verify --manifest-file "$CFG/deployment-manifest.json" \
  --trusted-publisher-key-file "$CFG/deployment.public.json" --validator-id "$V" \
  --validator-bindings-file "$CFG/$V.bindings.json" --runtime-binary-file "$BIN" \
  --runtime-topology-file "$CFG/topology.json" \
  --runtime-swap-circuit-metadata-file "$CFG/swap.metadata.json" \
  --runtime-private-egress-circuit-metadata-file "$CFG/private-egress.metadata.json"
"$BIN" init --genesis-file "$G" --node-id "$V" --data-dir "$DATA" \
  --faucet-account-file "$FAUCET_PUBLIC" | tee "$E/$V-init.json" |
  jq -e --arg g "$GENESIS_HASH" --arg v "$V" \
    '.genesis_hash==$g and .node_id==$v and .validator_count==25 and .block_height==0'
```

- [ ] Compare all 25 initial roots before signing. As root run
  `systemctl daemon-reload`. With `U=postfiat-$V` start
  `"$U-signer.service"` across the fleet, then `"$U.service"`
  (`transport-validator-node` with the §1 timers), then
  `"$U-rpc.service"` using `systemctl start`. Apply the
  [per-process checks](r10-rollout-runbook.md#3-one-host-at-a-time) on every
  host. Verify the deployment digest and verification flag, revision,
  genesis, 25-member roster and 17-signature quorum via RPC. Save
  `validator-N-after.json` and common-height `blocks` headers at block 1
  and ten commits later. Verify activation by behavior. Install and read
  back the governed FastPay policy and matching active committee before use.
- [ ] Initialize **two fresh read-only replicas** from a trusted signed r12
  checkpoint or the same genesis and public faucet. Give each its own store,
  work directory and source-tip file. Run `rpc-catch-up` against an approved
  private validator RPC and `rpc-replica-audit --data-dir "$REPLICA_DATA"`
  on each replica store. Follow the [catch-up example](../../docs/evidence/pq-testnet-1-r10-replay-rehearsal-20261214.md#local-reads)
  with the new source and paths and allow enough blocks to reach the tip. Start the followers and `private-replica` readers. Require
  `replica_ready=true`, zero lag and the same block hash and root as the 25.
  Keep stale or mismatched readers outside rotation.
- [ ] Update `wallet-proxy` with the approved `RPC_HOST`, `RPC_PORT` and explicit
  25-entry `RPC_FLEET` (`validator-N=host:port`, comma separated). Replace the
  six-host default, separate the `FASTPAY_CERTIFICATE_OUTBOX_PATH`, refresh
  committee caches and serve the rebuilt wallet via `WALLET_STATIC_DIR`.
  Verify current RPC read summaries and `rpc-serve --keep-alive` on each
  validator. Check the effective proxy settings
  `FASTPAY_ROUTE_WARMUP_ENABLED=true`, `ENABLE_UPSTREAM_KEEPALIVE=true`
  and `FASTPAY_CERTIFICATE_FINALITY_ENABLED=true`. Confirm background
  refresh completes within both cache lifetimes without stalling blocks.
  Check HTTP 200 for the app, domain, fee quotes and read/write routing.
- [ ] Repoint `navcoin-relay.service` and its authenticated upstreams. Refresh
  NAV issuer, asset IDs, proof profiles, finalized reserve packet and pricing
  epoch. Check a read and an approved submission against finalized receipts.
  Keep stale routes disabled.
- [ ] Hold Solana bridge writes. Reconcile old deposits, outstanding supply,
  exits and paid markers against custody. Require a separately approved new
  route and checkpoint binding, current finalized bank/epoch, committee,
  vault, verifier and proof pins. Follow the [bridge procedure](../sol-live/RUNBOOK-LIVE.md)
  only where qualified for the new roster. Read the new council nonce. Require
  accepted governance receipt and route read-back before starting the relayer
  and proof-submitter with fresh cursors and segregated queues. Confirm proof
  verification, public values and destination receipt. Never replay an r11
  deposit, burn, witness or proof. Keep the route closed on any uncertainty.
- [ ] Update Task Node wallet `src/features/wallet/l1/lib/utils.js`
  (`CHAIN_ID`, `GENESIS_HASH`, protocol). Build with `VITE_POSTFIAT_CHAIN_ID`
  and `VITE_POSTFIAT_GENESIS_HASH`. Refresh governed asset and Solana series
  IDs. Match server `POSTFIAT_CHAIN_ID`, `POSTFIAT_GENESIS_HASH`,
  `TASKNODE_L1_CHAIN_ID`, `TASKNODE_L1_RPC_URL` and `TASKNODE_FASTPAY_RPC_URL`.
  In `fastpay.js` require `FASTPAY_MAX_COMMITTEE_SIZE = 25` and
  `FASTPAY_MAX_INPUTS = 64`. Align `server/l1/fastpay-order.js` too. Its
  `FASTPAY_OPTION_D_MAX_COMMITTEE_SIZE`, `FASTPAY_OPTION_D_QUORUM` and
  `FASTPAY_OPTION_D_MAX_INPUTS` must allow 25, 17 and 64 respectively for
  this domain. Verify roster, 17 signatures, fee-v1 quote
  and signing parity in browser and payout worker. Check the certificate
  JSON transport separately from the 131,072 B compact filing limit. The
  old client checks that bound on JSON too. In the 17-vote fixtures, transfer
  and unwrap JSON are 178,635 and 173,498 B. Their compact reveals fit at
  88,967 and 86,442 B. Require successful send, merge and unwrap through
  the actual relay. Keep protocol filing bounds intact.
- [ ] Start a fresh index namespace and verify both old and new wallet
  histories remain distinguishable. Fund the starter faucet and FastPay
  reward pool from approved test allocations, including fees and reserve.
  Verify finalized balances and spendable owned objects. With public intake
  still closed, test one starter grant, link two wallets and enable
  `TASKNODE_FASTPAY_PAYOUTS_ENABLED` for a controlled **new** task. Existing
  tasks retain their route. Check one reward, send and unwrap against
  Activity, receipt IDs, fee burns and both final balances.
- [ ] Repeat common-height checks and inspect restarts and queues for an hour.
  Record 25/25 and 2/2 evidence in `rollout.json`. Release lead signs the
  decision before opening traffic. Publish the new domain, reset boundary
  and archive access. Keep unqualified integrations closed.

## 5. Stop and reverse

Freeze writes on mismatch, loss of quorum, unexplained lag, stale-domain
traffic or failed reconciliation. Stop payout and bridge workers first.
Save r12 headers, receipts, queues and logs. Stop r12 RPC and transport,
then signers. Fence all 25 before any old writer resumes.

* **Before public writes or external effects**, restore routing to the
  untouched six for parallel deployment. For replacement, remount each
  original r11 store on its own host. Restore verified r11 units, binary,
  config, genesis, topology and original signer with latest high-water marks.
  Reverify the trusted manifest, checkpoint and full history per host.
  Start signer, transport and RPC in that order. Restore both r11 replicas
  and their original upstreams. Require 6/6 and 2/2 agreement at two
  increasing heights. Restore old client pins, index and relay routes,
  reconcile paused work and approve reopening explicitly.
* **After any user or external effect**, preserve both histories. Hold
  traffic for a signed reconciliation and forward-repair or recovery
  decision. Never silently discard finalized work, rewind signing marks,
  import replica state into a signer or resubmit across domains. A failed
  restore test keeps the host offline. Any retry starts with fresh evidence.

### Optional Gate 3 transport trial

On an approved isolated proxy and then one validator at a time, record
`./fastpay-tcp-idle.sh check` per host **before** any change. Compare warm
and idle sends with identical payloads and placement. Run
`sudo ./fastpay-tcp-idle.sh apply` to set `net.ipv4.tcp_slow_start_after_idle = 0`
in the current network namespace. The script reads back the setting and
skips redundant writes. It changes no boot configuration. Monitor retransmits,
queue growth and signing before proceeding. Restore the original value with
`sudo ./fastpay-tcp-idle.sh restore "$saved"` and repeat the check after the
trial or on any regression. Do not infer a transport win from a sysctl read.

Follow [Payment latency v1](../../docs/specs/payment-latency-v1.md) for mixed
v1/v2 routing, required mutual TLS, rollback and separate CERT and APPLY runs.
