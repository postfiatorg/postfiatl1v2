# Signed Validator Uptime Feed (`postfiat-validator-uptime-v1`)

**Status:** Phase 0 Contract C2
**JSON Schema:** [`schemas/postfiat-validator-uptime-v1.schema.json`](schemas/postfiat-validator-uptime-v1.schema.json)
**Pinned keyset schema:** [`schemas/postfiat-observer-keyset-v1.schema.json`](schemas/postfiat-observer-keyset-v1.schema.json)
**Fixtures:** [`feed`](schemas/postfiat-validator-uptime-v1.fixture.json), [`keyset`](schemas/postfiat-observer-keyset-v1.fixture.json) (signed with public test keys)
**Reference verifier and test:** [`scripts/test-validator-uptime-schema.py`](../../scripts/test-validator-uptime-schema.py)
**Related:** [`validator-rpc-profiles-v1.md`](validator-rpc-profiles-v1.md), [`tasknode-l1-validator-binding.md`](../runbooks/tasknode-l1-validator-binding.md), [`validator-registry.md`](../governance/validator-registry.md)

## 1. Purpose

Three independent observers watch the chain, count each validator's votes, and sign what they saw. Task Node, `postfiat-node top` and the public validator directory read the bundle of those three signed statements and act only on what at least two observers agree on.

The feed decides four things for a validator: Finance Hub access, research API keys, the monthly Task Node credit, and whether a removal proposal may be opened. It replaces the unsigned single-host projection in [`CONTRACT-l1-validators.md`](../../tools/tasknode-validator-binding/CONTRACT-l1-validators.md) and keeps that feed's way of measuring.

Observers only read. They hold no validator key and no governance key.

Where this text and the reference verifier differ, the verifier is right and this text has a bug.

## 2. What is measured

### 2.1 A day is a UTC day, dated by the observer

Block headers carry no time, and the chain makes a block only when there is something to order. A window counted in blocks would take a year on a quiet chain and an hour in a burst. So every window in this contract is counted in UTC days, and an observer dates blocks by when it saw them:

- An observer reads the finalized head at least every `max_observation_gap_seconds = 900`.
- Blocks that appear between two consecutive reads on the same UTC day belong to that day.
- If the head moved between two reads that straddle midnight, or two reads are more than 900 seconds apart, the observer cannot date those blocks. It marks the affected days `complete = false`.
- Dates before the observer started are never inferred.

This is `time_basis = "observer_brackets"`. Two honest observers can therefore differ by an incomplete day. Section 4 says how that is settled.

### 2.2 The score counts every accepted vote

`metric_version = "accepted-votes-observer-brackets-v1"`. For one validator and one UTC day:

- `committed_blocks`: blocks finalized that day while the validator was in the on-chain registry.
- `signed_blocks`: those blocks for which the validator cast an accepted vote. A vote counts when any one of the three `credit_sources` shows it:
  1. `precommit_certificate`: the validator's vote is in the block's `consensus_v2_commit.precommit_qc.votes`;
  2. `prepare_certificate`: it is in `consensus_v2_commit.prepare_qc.votes`;
  3. `proposer_vote_record`: the proposer's vote record for the block (`block_vote_records` RPC, schema `postfiat.block_vote_record.v1`) lists the validator with outcome `accepted` or `late_after_deadline`, for the same height and block hash.
- `participation_bps = floor(signed_blocks * 10000 / committed_blocks)` when the day is complete and `committed_blocks > 0`. Otherwise it is `null`.

Real votes are counted, never committee membership. A day counts as observed only when it is complete and had at least one block. A day on which the chain made no block says nothing about a validator and is not counted for or against it.

**Why the certificates alone are not enough.** A certificate closes as soon as a quorum of votes is in, so a healthy validator that answers a moment later is left out. Measured on `postfiat-wan-devnet-2` over its last 400 blocks on 27 November 2026, with all six validators healthy:

| Validator | In the precommit certificate | In either certificate | Accepted vote, proposer records (73 blocks with a record) |
| --- | ---: | ---: | ---: |
| validator-1 | 100.0% | 100.0% | 100.0% |
| validator-4 | 99.8% | 99.8% | 100.0% |
| validator-3 | 98.8% | 99.5% | 100.0% |
| validator-0 | 96.2% | 97.0% | 100.0% |
| validator-2 | 96.0% | 97.0% | 100.0% |
| validator-5 | 90.2% | 95.2% | 97.3% |

Counting certificates only would put a healthy validator below the 95% rule. The proposer's vote record lists every validator it asked and what came back, including a vote that arrived after the quorum had closed, so it shows the votes the certificates leave out.

**What a vote record is worth.** It is the proposer's own statement, kept beside the block and never read by consensus. A proposer can only speak for the blocks it proposed, a share of 1/n. It could wrongly deny a vote there, which is the same power it already has over which votes enter its certificate; it could wrongly grant one, which lifts a dead validator's score by at most 1/n. A record is not signed, so where it comes from is the whole of its standing. An observer takes a record for a block only from that block's proposer: the observer is configured with each validator's own RPC by validator id (`--source validator-3=tcp://…`), asks that endpoint only about the blocks validator-3 proposed, and ignores a record any other endpoint offers. A source without a validator id gives blocks and certificates and never a vote record. For a block whose proposer the observer cannot reach, only the two certificates count. The bound of 1/n holds only under this rule; a record that carries each vote's signature, checkable by anyone, is the stronger form and is not in this version.

A block is scored against the validators of its own certificate (the `validators` list of its quorum certificate), not against the registry the observer read afterwards, so a registry change between two reads moves nobody's numerator or denominator for the blocks before it. Consumers refuse a `metric_version` they do not know.

### 2.3 The window

`window_end` is the UTC midnight that starts the evaluation day; `window_start` is 30 days earlier. Over the complete days with blocks in that window (after a recovery, only those on or after `recovery_floor_date`, see 5.4):

- `observed_days`: how many there are.
- `mean_daily_participation_bps`: `floor(sum of participation_bps / observed_days)`, or `null` when there are none. Every day weighs the same.
- `consecutive_passing_days`: the length of the run of days at or above 9500 that ends at the most recent one.
- `liveness_met`: the validator is in the registry, and one of: `observed_days` is 0; the mean is at least `liveness_threshold_bps = 9500`; or the validator is outside its ramp-in and outside a recovery and has fewer than `min_observed_days = 25` observed days. The last case is "too few days to judge": liveness is not failed on a handful of days. Inside the ramp-in or a recovery every observed day counts from the first.

All arithmetic is in whole basis points. 95% is exactly 9500.

### 2.4 Chains with the block clock: metric v2

Everything above is metric v1. It applies to every chain whose genesis does not set `block_clock_activation_height`, including `postfiat-wan-devnet-2`, which can never set it. Metric v2 applies only to a chain whose blocks carry a time. An observer picks the metric from the chain: v2 when the blocks it reads carry `block_time_ms`.

**What a block carries.** From the activation height on, every block has a time (`block_time_ms`) and a list of late votes (`late_votes`). Both are covered by the block id and by every vote for the block.

- A voter refuses a block whose time is not later than its parent's, or is more than 10 seconds ahead of the voter's own clock. There is no lower bound, so a later view can propose a locked block again with its original time.
- A validator whose clock runs 10 seconds or more behind the chain refuses every block and is scored absent. More than f such validators stop the chain. `status` and `top` warn from 5 seconds behind.

**What a late vote is.** When a validator voted for a block but its vote is in none of that block's certificates, it signs an attendance vote: a signature, under its own signing context, over the chain id, the genesis hash, the height and the block id. It sends the vote itself to every validator, and again after each later block it applies (pushed or caught up) until a block carries the vote or the window closes. Each receiver checks the signature before the vote enters its pool. A vote for a block just above the receiver's tip cannot be checked yet: it waits in a small buffer, from members of the active committee only, and is checked when that block arrives.

**When a late vote counts.** A later block may carry a late vote for block B if either is true:

- it is one of the f + 1 blocks after B, where f = (n − 1) / 3 for the n validators at B (2 blocks at 6 validators, 6 at 16, 9 at 25); or
- its time is at most the genesis `late_vote_window_ms` (30 seconds on a new chain) after B's time.

It may never be more than 64 blocks after B. A vote that arrives after that is lost; it is not counted. The f + 1 rule means one dishonest proposer cannot hide a rival's vote: f + 1 leaders in a row include an honest one.

**What this costs on a quiet chain.** With a heartbeat block every 5 minutes, a late vote can arrive up to f + 1 heartbeats after its block and still count. So up to f + 1 heartbeat intervals of absence are counted as present: 10 minutes at 6 validators, 30 minutes at 16. The node signs an attendance vote only for a block it voted for. An operator who changes the code can sign for blocks it never saw, within the same bound.

**What every voter checks.** A voter refuses a block unless every late vote it carries:

- is for a block it may carry under the rule above;
- names that block's id;
- comes from a validator in the committee at that block, signed with its key at that block (a later key rotation or removal changes nothing);
- is not already carried by a block in between;
- appears once, in height and validator order.

A block carries at most (validators outside a quorum) times 64 late votes: the f + 1 blocks and the time window never reach past 64 blocks. A late vote may repeat a vote that is already in one node's copy of the block's certificate; it is still valid, and counts once.

**The score.** `metric_version = "accepted-votes-observer-brackets-v2"`, with `credit_sources` `precommit_certificate`, `prepare_certificate`, `block_certificate` and `late_vote_on_chain`. A vote counts when it is in one of the block's certificates or a later block carries it as a late vote. No vote record is read. The 95% rule uses this present share (founder decision D2).

**The on-time share.** Each day also states `on_time_blocks`: blocks whose own certificate holds the validator's vote. It is published beside `signed_blocks` and has no threshold of its own. It is on every day under v2 and on none under v1.

**When a day is whole.** A block counts only once no later block can carry a late vote for it: both its f + 1 blocks exist and the tip's time is the window or more after it, or 64 blocks have passed. A day is incomplete until every one of its blocks is settled. The observer reads the window from the chain (`late_vote_window_ms` in `status`).

**What differs between sources.** Late votes and their carrying blocks are the same on every node. Which votes a node's copy of a certificate holds can differ when a block was committed at a different view on different nodes. A validator in one copy and in no late vote can then be present for one observer and absent for another. The two-of-three rule absorbs such a block.

**Attendance read.** `postfiat-node block-attendance --from-height H [--to-height H]` and the `block_attendance` RPC give, per height and validator: in the certificate, late on chain (with the carrying height), pending (a later block may still carry a late vote for it: until both the f + 1 blocks and the time window have passed) or absent, and per validator the present share and the on-time share over heights whose window has closed.

## 3. What an observer signs

Each observer has its own ML-DSA-65 key (pure FIPS 204, never prehash; public key 1,952 bytes, signature 3,309 bytes). It signs with the context string

```text
postfiat-l1-v2/validator-uptime-feed/v1
```

over the canonical JSON (sorted keys, `,` and `:` separators, no whitespace, UTF-8) of this claim body:

```json
{
  "chain": { "network": "...", "chain_id": "...", "genesis_hash": "..." },
  "committee_epoch": 12,
  "finalized_block_hash": "...",
  "finalized_height": 6600,
  "observed_at": "2026-11-27T01:38:00Z",
  "observer_id": "observer-us-east-1",
  "operator_group": "...",
  "quorum_policy": { ... },
  "region": "us-east",
  "registry_root": "...",
  "schema": "postfiat-validator-uptime-v1",
  "schema_version": 1,
  "validator_claims": [ ... ],
  "window_spec": { ... }
}
```

`claim_digest_sha256` is the SHA-256 of those bytes; it is a convenience for logs and is checked, but the signature is what counts.

Each entry of `validator_claims` is a full validator row: its key, registry status, state, reason, dates, entitlements, and every day of the window. **Every field a consumer acts on is inside the signature.** There is no field that only the party serving the feed controls.

Two things the earlier draft carried are deliberately absent, because an observer cannot know them from the chain: the operator identity and the public RPC URL. Task Node keys "one grant per operator" on its own binding records (section 7), and the directory takes an RPC URL from the operator's own signed binding.

### 3.1 The pinned keyset

A consumer installs a `postfiat.observer_keyset.v1` file out of band. It names the chain and exactly three observers, each with `observer_id`, `region`, `operator_group` and `public_key_hex`. An attestation counts only if its `observer_id` is in that file and its key, region and operator group equal the pinned ones byte for byte. A key that arrives inside a feed is never trusted. The three observers have three different regions and three different operator groups.

## 4. How a consumer reads the feed

A consumer does these steps in order. **Only the rows the consumer rebuilds in step 5 may be read, acted on or shown.** The top-level `validators` array that comes with the feed is checked in step 6 and never used: a feed can pass while that array still holds a row the consumer does not have, for example a row that only a stale observer made agree.

Before anything else, the consumer checks its pinned keyset file. It has exactly the fields of `postfiat-observer-keyset-v1.schema.json` and no others, at the top, in `chain` and in each observer entry, each of its type: `threshold` and `total_observers` are whole numbers, not text, booleans or fractions. The schema is `postfiat.observer_keyset.v1`, `threshold` is 2 and `total_observers` is 3. There are exactly three observers with distinct ids, regions, operator groups and ML-DSA-65 keys, each key 3,904 lowercase hex digits. Any other keyset is refused, with every feed read under it.

Every timestamp, in the feed and in the consumer's own memory, has exactly one form, `YYYY-MM-DDTHH:MM:SSZ`, with a year from 1970 to 9999: no fraction, no offset, no date alone. Every date is `YYYY-MM-DD` in the same years.

1. Validate the feed against the JSON Schema. Refuse a feed for another chain than the pinned keyset, a window that is not 30 whole UTC days, or one observer listed twice.
2. Check each attestation on its own. It counts only if all of these hold. The first group is about the attestation itself:
   - the observer is pinned and its key, region and operator group match (3.1);
   - the digest matches and the ML-DSA-65 signature verifies over the claim body;
   - `observed_at` is a timestamp of the one form and falls on the evaluation day, `window_end <= observed_at < window_end + 24h`;
   - `finalized_height` is not zero and `validator_claims` holds at least one claim;
   - the claims are sorted by `validator_id` with no id twice, and no two validators share one `ml_dsa_public_key`;
   - every claim row follows from its own facts (section 5.5);
   - if the consumer holds a last accepted `observed_at` for this observer, it is a timestamp of the one form. An unreadable entry drops the attestation outright, as a wrong observer, and step 6 never excuses it.

   The last two are about when it is read. They depend on the consumer's clock and memory:
   - `observed_at` is at most 3600 seconds old and at most 60 seconds ahead of the consumer's clock;
   - `observed_at` is not earlier than the last attestation the consumer accepted from that observer. An older statement never replaces a newer one from the same observer.

   Before any attestation is read, the feed's `chain` and `quorum_policy.observer_keyset_id` must equal the pinned keyset's `chain` and `keyset_id`. A feed under another keyset id is refused whole, also when the observer keys are the same.

   An attestation that fails any check is dropped. **One wrong or stale observer does not stop the feed.** A dropped attestation never counts towards a quorum, whatever the reason.
3. If fewer attestations count than the keyset's `threshold` (two), the feed is **indeterminate**: the consumer blocks new validator bindings and new credit grants, and changes nothing else. It never revokes access on an indeterminate feed. An observer outage or a partition cannot mass-revoke healthy operators.

   Replays: a feed replayed after its attestations are an hour old is indeterminate, because none of them counts. A feed older than what the consumer already accepted is indeterminate only when at least two of its observers have newer accepted statements. If only one has moved on, the feed is still read on the other two, which are fresh and no older than anything accepted from them.
4. For each validator, group the counted claims by `(ml_dsa_public_key, registry_active, liveness_met, access_state, reward_eligible, grace_started_at)`: who the validator is, where it stands, and everything a consumer acts on (access follows from `access_state`; the credit and the date grace runs from are named). Two observers that share a state and differ on the credit or on the grace date do not agree. A group of at least `threshold` (two or three) is agreement, with one more condition for a group of two: both claims must also agree on `first_active_date` and have the same `recovery_floor_date`, where two `first_active_date` values that both fall on or before `window_start` count as equal (both are past the ramp-in and span the same window days). Without agreement, that validator has no quorum and is treated as in step 3: no new access or credit for it, and nobody revoked. Other validators are unaffected. Two fresh observers that agree are enough, also when the third is stale or disagrees.
5. The validator's row is one observer's signed claim, copied whole. With three agreeing observers it is the one with the middle `mean_daily_participation_bps`; with two, the lower one. Ties go to the lower `observer_id`; an unknown score sorts lowest. The top-level row adds `source_observer_id` and `agreeing_observer_ids`. The consumer rebuilds the rows this way from the counted attestations and acts on those rows only.
6. The consumer then checks the served `validators` array. It must equal, byte for byte, the rows rebuilt from the counted attestations, or the rows rebuilt from the counted attestations together with some that were dropped only for when they are read (the last two checks of step 2). Otherwise the feed is refused. This keeps a feed readable after one of its observers goes stale: it was bundled while all three were fresh, so its served rows name the third observer. The served array is checked, never used. A stale attestation therefore never helps a validator reach agreement and never picks a row.

This is the only rule for disagreement. With three agreeing observers, copying the middle row whole means a single odd observer can move neither the score nor any date.

With a group of two, the row is the lower scorer's, copied whole. The two agreed on the key, on `recovery_floor_date`, and on `first_active_date` (treating any two dates on or before `window_start` as equal, since both are outside the ramp-in and span the same window days), so one observer alone still sets the score, `days` and the counts, but never a ramp-in or recovery date. A stale or disagreeing third leaves a group of two, so this case is common. The score is deliberately not agreed: honest observers count slightly different polls, and requiring the same score would leave most validators without a row.

## 5. Access lifecycle

```mermaid
stateDiagram-v2
    [*] --> pending
    pending --> active: ratified into the registry
    active --> lapsed: removed from the registry, or liveness not met
    lapsed --> active: in the registry and 3 passing days in a row
    lapsed --> revoked: 14 days of grace ran out
    revoked --> active: in the registry and 3 passing days in a row
```

### 5.1 What each state gives

| `access_state` | Finance Hub and research API keys | Monthly credit | Removal proposal may be opened |
| --- | --- | --- | --- |
| `pending` | no | no | no |
| `active` | yes | yes, see 5.2 | no |
| `lapsed` | yes, for the 14 days of grace | no | no |
| `revoked` | no; existing API keys are invalidated | no | yes while still in the registry |

A removal proposal is only made possible here. The validators still ratify it explicitly.

### 5.2 Active

A validator becomes `active` the day it is ratified; `first_active_date` is that UTC day. It stays active while `liveness_met` holds. The reason says which case applies, in this order:

- `day0_ramp_in`: the first 30 days after `first_active_date`. Credit is paid from day 0, before any day has been observed; that is the meaning of the ramp-in. A validator whose score in the ramp-in is below the threshold lapses like any other.
- `recovered_3day_streak`: the 30 days after a recovery (5.4). Credit is paid.
- `healthy_liveness`: at least `min_observed_days = 25` observed days. Credit is paid.
- `insufficient_observed_days`: fewer than 25 observed days, for example because the chain made no block on six days of the window. Access stays; the credit waits. Nobody loses access because the chain was quiet or an observer had gaps, and no grace starts on fewer than 25 observed days (`liveness_met` above).

**Who is new.** `first_active_date` is the day of ratification. An observer that sees a validator enter the registry dates it from that day. An observer that starts and finds a validator already in the registry did not see it ratified: it takes the date from its activation file (`--activation-file`, the ratification dates, read once on the first run), and for a validator not named there it uses a date older than the ramp-in. A new or restarted observer therefore never grants a ramp-in of its own; without the dates it reports `insufficient_observed_days` until it has observed 25 days, and the other two observers carry the row.

**What this does to a group of two.** An observer started without the activation file dates every validator it found in the registry from its first run minus 30 days, which is on or before `window_start`. An observer that saw the ratification, or had the file, keeps the real date. For any validator past its ramp-in, both dates fall on or before `window_start`, so step 4 treats them as equal and a group of two still forms a row when the third observer is stale or out. Disagreement on `first_active_date` only drops a validator from a group of two when at least one observer places `first_active_date` after `window_start` (inside its ramp-in, where an observer without the activation file already disagrees on `reward_eligible` until it has 25 observed days). **Run every observer with the activation file** so newly ratified validators carry exact dates across restarts as well.

**Leaving the feed.** A validator that is out of the registry, `revoked`, and has been out for more than 30 days is dropped from an observer's claims.

### 5.3 Lapsed and revoked

An active validator becomes `lapsed` when it leaves the registry (`removed_from_registry`) or `liveness_met` fails (`below_liveness_threshold`). `grace_started_at` is the UTC midnight that starts the day the observer first saw it, and `grace_expires_at` is exactly 14 days later. The operator is warned at once in `postfiat-node top` and Task Node.

Grace runs by the clock. When `observed_at >= grace_expires_at` without a recovery, the validator becomes `revoked` (`grace_expired`, or `removed_from_registry` if it is no longer in the registry). A quiet chain does not pause the grace clock and does not count as recovery.

### 5.4 Recovery

A lapsed or revoked validator that is in the registry and has `consecutive_passing_days >= 3` becomes `active` at once. `recovery_floor_date` is the date of the first of those three days. For 30 days from that date the score is taken over days on or after it, so the outage that caused the lapse cannot push a recovered operator straight back into grace. After those 30 days the floor is dropped and the full window counts again.

### 5.5 Every row is recomputed

The facts in a row are: the key, `registry_active`, `access_state`, `first_active_date`, `grace_started_at`, `recovery_floor_date` and `days`. Every other field (the counts, the mean, the streak, `liveness_met`, the reason, `grace_expires_at`, and the four entitlements) follows from them and is recomputed by the consumer (`derive_row` and `check_row` in the reference verifier). A signed row whose derived fields are wrong is treated as a wrong observer. `days` lists every UTC day of the window from `first_active_date` on, once and in order.

An observer keeps its own previous row per validator; `next_row` in the reference verifier is the transition it applies.

## 6. Publishing

Any party may bundle the three attestations and serve the feed; it needs no key. It sets `generated_at`, which is unsigned and used for nothing. Attestations with different windows cannot be bundled together, because the window is inside each signature. In the minutes after UTC midnight a bundle may hold fewer than two attestations for the new day; step 3 covers that.

## 7. Task Node binding

- `postfiat-node tasknode-bind`, shipped in the signed release, signs a single-use challenge over `(account_id, chain_id, node_id, nonce, expiry)` with FIPS 204 context `postfiat-l1-v2/tasknode-validator-binding/v1`.
- The monthly credit and the research entitlements are granted per operator, not per node, and once across the old and the new chain. Task Node decides who the operator is from its own verified account and binding records, and from the Pillar 6 identity once that is live. The feed does not carry it.
- Running an active validator and ranking in the Task Node top 30 remain two separate ways to qualify for Finance Hub.

## 8. Conformance

```bash
python3 scripts/test-validator-uptime-schema.py
```

It needs `jsonschema` and `dilithium-py` from `requirements-test.txt` and runs in the `python-sdk` CI job. It rebuilds the fixture byte for byte, verifies the three ML-DSA-65 signatures against the pinned keyset, and runs the rejection cases (swapped, zeroed, self-signed and invented signers; a changed field in a claim and in a served row; replay; stale; disagreement) and the lifecycle cases. It also builds and runs the freshness vectors in `docs/specs/schemas/postfiat-validator-uptime-v1.freshness-vectors.json`: two fresh observers that agree beside a stale, future-dated or disagreeing third, a stale observer that would complete a quorum, bundles replayed after an hour or after newer statements, unreadable memory entries and dates outside 1970 to 9999, keyset files with extra, missing or mistyped fields or uppercase keys, and the date rule for a group of two (treating two `first_active_date` values on or before `window_start` as equal, while still rejecting disagreement after `window_start`, across the `window_start` boundary, or on `recovery_floor_date`). Each vector pins the outcome, the served bytes, and for a read feed the source observer of each row and the bytes of the rows acted on. The node's checker reads the same file in `cargo test -p postfiat-node --lib validator_uptime`. Every producer and consumer, in any language, accepts and rejects the same feeds as this script.
