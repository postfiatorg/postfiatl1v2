# Validator policy release and recovery

Use Bash with `set -euo pipefail` and `umask 077`. Use empty private work directories on encrypted storage. Examples use the reviewed binaries on PATH, a stopped full copy in `tip`, and zero-based positions in epoch order. Keep signing devices and authenticated transfers separate per seat.

## Before selecting H

1. Keep Solana deposits, burns and retire operations closed pending separate authorization. Check the route renewal deadline and allow time for a retry before expiry. Keep block voting and the Solana proof unchanged. Each seat generates one dedicated ML-DSA-87 key on a separately administered, disconnected device. Never transfer that secret, its journal or backups to a validator. Independently authenticate **all** seat IDs and public fingerprints with their operators before trusting any release signatures.

```bash
mkdir -m 700 policy
policy-operator keygen policy/secret > policy/public
sha256sum policy/public
```

2. Complete the backup and isolated restore drill below for all six seats. Verify possession against the authenticated public keys. With one lost policy key five of six still suffice. Replace a lost key through a new reviewed release endorsed by the remaining quorum. Preserve historical pins for replay and define the successor mapping from a new height. Never edit the activated mapping in place.
3. Compare full genesis replays of the same stopped archive under the reference build and the candidate with H unset. Inventory pending and superseded filings. On disposable copies of a stopped snapshot rehearse a test height, a full ranked-key renewal, restart, checkpoint and catch-up. Use isolated test signers. Require matching roots, receipts and balances plus successful post-switch replay. Never connect a test fork to peers or production signers.

```bash
postfiat-node verify-state --data-dir tip > replay.json
jq -e '.verified and .block_log.verified' replay.json
cmp <(jq -S .block_log reference.json) <(jq -S .block_log replay.json)
policy-operator inspect tip > state.json
jq '.governance | {amendments,amendment_supersession_records}' state.json
```

## Release

Choose a future H with a documented abort margin for full replay, upgrades and coordinated rollback. The source default selects no height. Review the exact chain and genesis predicate and set RELEASE in `crates/types/src/validator_profile.rs`. Compile `crates/node/src/policy-keys.json` with fields `chain`, `genesis`, numeric `switch` and `seats` containing ordered pairs of member ID and lowercase public key hex. Check each fingerprint and role independently. Reject reused keys. Freeze the roster through H.

Build independently from identical reviewed source, toolchain and build options. Compare the source archive, node, operator and timing file (including H, abort margin and view timeout). Use the same finalized ancestor copy on every device. Check candidate replay before signing. Release verification is an installation gate. The compiled rule takes effect even without local signature files.

```bash
cargo build --release --locked -p postfiat-node --features new-devnet-accounts --bin postfiat-node --bin policy-operator --bin route-renewer
sha256sum target/release/route-renewer >> timing.txt
inputs=(tip source.tar target/release/postfiat-node target/release/policy-operator timing.txt)
target/release/policy-operator release "${inputs[@]}" > release.json
jq . release.json
```

Each offline operator regenerates and compares the statement byte for byte. Check the renewal binary against its digest in timing.txt. Check artifact digests, chain, genesis, H, seat table digest, roster and ancestor. Set `pos` and `id` from the authenticated roster. Return only the detached vote. Gather distinct votes ordered by position.

```bash
policy-operator decode release.json "$pos" "$id"
cmp release.json proposed.json
policy-operator sign policy/secret release.json "$pos" "$id" > "$(printf '%04d' "$pos").vote"
policy-operator check-release "${inputs[@]}" release-votes/*.vote > checked.json
cmp release.json checked.json
```

Require five verified IDs of six. Before the abort margin, complete independent replays and compare the block logs. Upgrade each validator in turn and check the binary digest, tip, guard continuity and voting before continuing. Drain RPC, explorer, archive, indexer and relayer instances, replace binaries and verify the same finalized root before returning them to service. Require **all** validators and readers upgraded before H. If any check fails, fence signers before H and coordinate a common rollback. The first consensus signature for H is the point of no return. Preserve all marks and fix forward thereafter. Monitor certificates and roots through H. Audit full replay and the pending index afterward.

## Decisions

Use a verified snapshot at H−1 or later. Inspect the projected parent, pending IDs and next nonce. Prepare a normal unsigned governance batch in `terms.json`. For dismissal use only `{"batch_id":"","validator_decision_v2":{"reference":"PENDING_ID"}}`. A replacement needs fresh terms. For bridge controls put `bridge_control` inside `validator_decision_v2`. Leave approvals empty. The tool fills the ancestor and nonce. Choose an inclusive window allowing collection time. Solana route activation must be at or before first. Include the complete ranked table. Measure the final encoded batch against the 262,144 byte governance cap including other governance bytes. Each ML-DSA-87 signature uses 9,254 hex characters.

```bash
policy-operator inspect tip > state.json
jq '.governance | {policy_cutover,profile_governance_nonce}' state.json
first=$(jq '.height+1' state.json)
last=$((first+10))
policy-operator decision tip terms.json "$first" "$last" > decision.json
policy-operator decode decision.json "$pos" "$id"
cmp decision.json proposed-decision.json
policy-operator sign policy/secret decision.json "$pos" "$id" > "$(printf '%04d' "$pos").vote"
policy-operator decision tip terms.json "$first" "$last" decision-votes/*.vote > signed.json
policy-operator check tip signed.json
test "$(wc -c < signed.json)" -le 262144
```

Every voter must review the terms and independently reproduce the statement. Preserve the journal beside the secret. A nonce commits to one statement across all windows. Never clear a slot to retry. If quorum signed a window that expires without inclusion, stop and coordinate a reviewed recovery. Reassemble on a refreshed stopped tip for the proposal slot. Check the printed voter IDs and give the batch to the selected proposer. Check `postfiat-node receipts --data-dir tip`, the nonce and the effect on a fresh snapshot.

## Approval device

Read the [JSON examples](policy-examples/). Each file contains the request in `input`, the target `member` and `position`, and the expected `decoded` sentence, ML-DSA context and exact message in lowercase hex. These small encoding vectors use example values and abbreviated committees. They carry no approvals. Verify them with the same operator binary used for signing.

```bash
for example in docs/runbooks/policy-examples/*.json; do
  jq .input "$example" > request.json
  policy-operator decode request.json 0 validator-0 > display.json
  cmp <(jq -S .decoded "$example") <(jq -S . display.json)
done
```

A device must reconstruct the sentence and message. Reject unknown fields, duplicate keys, unsupported roles, a different seat mapping or any mismatch. Treat user-provided labels as data. Review the complete normalized payload including amounts, recipients, program identities, fee and reference alongside the sentence. Pin the chain hash algorithm. For execution the payload is a two-element array containing a normalized batch and the optional bridge control. Hash the ASCII domain `postfiat.policy.terms.v2` followed by compact UTF-8 JSON in the field order of `policy::normalized` with no whitespace or floating point. Check against `statement.action.terms`. A release has null payload and hash. Check the four file digests independently.

Use `Statement::message` in `crates/node/src/policy.rs`. Integers use unsigned big-endian 64-bit encoding, strings use a four-byte big-endian UTF-8 byte length, digests use 48 raw bytes. Start with the literal context, chain string, genesis, protocol, switch, one mode byte 1, epoch, roster digest, policy key digest, ancestor height and ancestor digest. Append either byte 2 and the four release hashes in source, binary, operator, timing order, or nonce, one action byte (1 decision, 3 automatic renewal, 4 disable), terms, one reference-presence byte, optional reference digest, first and last heights. Finish with position and member string. Supply the context separately to ML-DSA-87 as well. The offline signer must refuse byte 3.

## Automatic Solana renewal

Run `route-renewer` beside each block signer as a protected timer job under the signer account. Restrict its configuration, journal and observer stores to trusted writers. It accepts only its local configuration path. No caller provides a message or a route batch. Each validator needs its own two independent finalized Solana observers. Each publishes a certificate-checked bank's binary `validators` (little-endian 128-bit total stake, 32-bit count, then 48-byte keys and 64-bit stakes in rank order) and `finalized.json` with numeric `finalized_slot` and `pins` in `SolanaRoutePins` format. Use the first slot of the new epoch. Publish complete snapshots atomically. The observers establish finality and freshness. The signer checks both local files, the epoch schedule, both commitments, total stake and every key. Never use snapshots from the proposer for these checks.

Use a consistent local finalized store with the switch already committed. By default the signer takes the next height from its own tip. Trigger the job at a common finalized height. A collector can supply the same optional numeric `first` across a moving window. Keep the journal across restarts. This example shows one invocation and the collector commands.

```bash
mkdir -m 700 -p renewal-journal
jq -n '{store:"tip",vote_key:"vote.json",journal:"renewal-journal",sources:["bank-a","bank-b"]}' > renewal-config.json
route-renewer renewal-config.json > local.json
jq .batch local.json > renewal.json
jq .vote local.json > "$(printf '%04d' "$pos").vote"
# The collector compares all five batches before using the ordered votes.
for f in collected/*.json; do cmp renewal.json <(jq .batch "$f"); done
first=$(jq .validator_decision_v2.first renewal.json)
last=$(jq .validator_decision_v2.last renewal.json)
policy-operator decision tip renewal.json "$first" "$last" renewal-votes/*.vote > renewed.json
policy-operator check tip renewed.json
```

Submit the checked batch to the proposer. Require an accepted receipt, the next route epoch and the observed commitments on each reader. The existing ingress window sets the minimum spacing in blocks since the previous authorization. The inclusion window lasts at most 64 blocks and ends before the current expiry. Activation equals the first height and expiry equals that height plus 4,096. Both epochs advance exactly once. A second renewal in the same window, a skipped epoch or any change beyond route epoch, anchor epoch and first slot, ranked keys and stakes and their commitments, activation and expiry must be refused. Keep custody, asset, programs, verifier, limits and all other fields identical. A missed window, observer disagreement or any other route change needs an offline decision. To disable automatic renewal, follow the decision procedure with `{"batch_id":"","validator_decision_v2":{"route_action":"disable_renewal"}}` and check `policy_cutover.renewal_disabled`. This release has no automatic re-enable action.

A dishonest voting quorum already controls finality. It could withhold renewal, censor the disable decision or attest to a fabricated Solana validator set. A false anchor can make false deposit evidence appear valid within the unchanged issuance limits. Honest observers check the source independently. Consensus checks the witness and immutable fields and cannot establish external truth from signatures alone.

## Back up and restore

Fence and stop the signer. Preserve all role keys and durable state. Run the two backup commands on their respective devices with different passphrases and media. Omit separate role files and flags only where those roles use the default key. Keep current authenticated journals independently of backups.

```bash
tar cf - policy | gpg --no-symkey-cache --cipher-algo AES256 --symmetric -o policy.gpg
tar cf - vote.json link.json proposal.json committee.json vote-guard | gpg --no-symkey-cache --cipher-algo AES256 --symmetric -o signer.gpg
```

On each isolated replacement verify the authenticated archive fingerprint, then decrypt twice, first for integrity. Compare the inventory, public keys, permissions and latest marks before use. Never run two copies.

```bash
mkdir -m 700 restore
gpg --no-symkey-cache --decrypt "$archive" | tar tf -
gpg --no-symkey-cache --decrypt "$archive" | tar xf - -C restore
```

Use a private 0700 directory under protected ancestors. Reconcile the latest nonempty guard including state.json and lanes.wal with consensus marks, unresolved locks and lane records. An export alone cannot reconstruct missing signer-only votes. Stop if freshness is uncertain. With all rounds through R finalized and higher locks reconciled, raise the floor on restart. Use the restored policy journal only after a separate freshness check.

```bash
postfiat-node consensus-signer-export --data-dir frozen --validator-id "$id" --output marks.json
postfiat-node fastswap-signer-export --data-dir frozen --validator-id "$id" --output swap.json
postfiat-node validator-signer-serve --key-file vote.json --link-key-file link.json \
  --proposal-key-file proposal.json --committee-key-file committee.json \
  --state-dir vote-guard --min-height "$((R+1))" --import-consensus-marks marks.json \
  --import-owned-locks frozen --import-fastswap-state swap.json --socket vote.sock --allow-peer-uid "$node_uid"
```

Verify stale-round refusal and the next authorized signature. Never initialize an existing guard.

## Two lost block-voting keys

Fence every writer and signer. Resolve higher certificates, signed rounds and locks. Require independent full replays of the same highest finalized R with five verified precommits, equal roots, receipts and balances. Preserve every journal and the original chain. Four block votes cannot authorize a child. This exceptional fork requires explicit out-of-band agreement on the checkpoint, manifest, source, binaries and restart time. Obtain independent policy quorum endorsement of those artifacts. The ordinary pre-H release command does not authorize a recovery.

Generate two fresh ML-DSA-87 block keys on isolated replacements under the original member IDs. Preserve link keys. Authenticate and back up the replacements. Prepare public `recovery.json` with numeric `height` R, finalized `block` hash, `genesis` digest and two `replacements` entries containing `member`, `old` and `new` public hex keys. Review the generated source diff against the activated tree.

```bash
policy-operator inspect frozen > before.json
mkdir successor
tar xf source.tar -C successor
scripts/prepare-policy-recovery successor recovery.json
(cd successor && cargo build --release --locked -p postfiat-node --features new-devnet-accounts --bin postfiat-node --bin policy-operator --bin route-renewer)
new=$PWD/successor/target/release
"$new/postfiat-node" transport-certified-send-outbox-verify --data-dir frozen
"$new/postfiat-node" verify-state --data-dir frozen > replay-new.json
"$new/policy-operator" inspect frozen > restored.json
cmp <(jq -S .ledger before.json) <(jq -S .ledger restored.json)
```

Rehearse first. Retain the four surviving guards. On each replacement use the signer command above with a fresh guard, add `--initialize-state --chain-id "$chain" --genesis-hash "$genesis"`, omit the predecessor's consensus marks import, retain both lane imports and enforce R+1. Keep committee operations fenced until their independent keys and all rights are verified. A changed block roster requires a compatible Solana SP1 guest and verifier before reopening withdrawals. The epoch-one verifier in `crates/pfusdc_proofs/src/lib.rs` cannot authenticate the replacement roster.

Upgrade every participant. The first replacement signature commits the recovery. Verify five precommits on the child of R, reconcile balances including any payments, compare all replicas and verify a fresh policy decision before reopening traffic.
