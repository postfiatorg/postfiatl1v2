# Chain state and start decisions

**What does a node recover?** A saved checkpoint must reproduce the signed state root and support checking the next block.

**Who can start FastPay?** More than two thirds of the validators in office must approve a future opening. At that height the committee and keys must still match. A failed attempt lapses and FastPay stays off.

**When does Cobalt take over?** Validators name a digest and payer, then approve the complete content. The handover installing it is block C.

**What is missing today**

- Independent Rust and Python state vectors must agree before FastPay can start.
- For start-key proofs and Cobalt parts the transaction envelope is fixed at the join.
- The series freeze still needs implementation and a switch to enable it.

FastPay calls a signed statement a *word*, a member’s index a *place* and a request to recover a coin a *wish*.

[Block rules](block-rules-v1.md#blk-3-header-and-votes) covers BLK-1 through BLK-3 and BLK-8. Its tag and signature conventions apply here. The voting committee serves one epoch and signs its last block, the handover. Ready supports a successor. End reports the signer’s certificates in blocks. F is the FastPay opening height. A quorum is the minimum number of members needed for a decision.

## Reading the bytes

Times are milliseconds. Widths count bytes. U(k) denotes a k-byte unsigned integer, B(k) exactly k bytes and B(*) variable bytes. Binary integers are big-endian. JSON preserves integer ranges. For a textual domain tag follow BLK-3, including its exceptions. Supply signature contexts through the FIPS context parameter.

> **What is still missing before anybody may start FastPay**
>
> At the join, independent Rust and Python authors must each produce `state-vectors.json`. Test both formats against Appendix A for keys, values, order, omissions, roots and checkpoint recovery. Cover extensions absent, individually present and present together.
>
> Compare files byte for byte. Pin the SHA-256 here only on agreement. **SHA-256 pending.** Until then validators must refuse every FastPay start decision.

## BLK-4. State and test vectors

Validators compute the root after execution and before voting. A node recovering a checkpoint repeats the calculation. Both reject a mismatch with the signed `state_root`.

**Compute the state root**

1. Select version 1, 2 or 3 as active at this height. Start a SHA3-384 input with the ASCII domain tag `postfiat.replicated_state.v1`, `postfiat.replicated_state.v2` or `postfiat.replicated_state.v3` respectively.
2. Append the chain fields `chain_id` and `genesis_hash` as text, then `protocol_version` as a U(4) number line.
3. Append governance, including pending accounts, validator records and amendments.
4. Append the labelled ledger in versions 1 and 2. In version 3 append only the byte commitment labelled `ledger_engine_root` to the raw 48-byte SBK1 root. SBK1 stores the ledger by key.
5. Append ordered history. For version 1 write `ordered_batch_count` as a number, then each `ordered_batch` as text. Versions 2 and 3 write `ordered_history_schema` as text, `ordered_history_count` as a U(8) number line and `ordered_history_accumulator` as text.
6. Append shielded state, including the private pools.
7. Append the existing bridge section. The new bridge row belongs inside the ledger in step 4.
8. Finish the hash and apply the pricing rule below.

Governance and shielded labels stay in place in all versions. Never renumber tags.

Use the [appendix](#appendix-a-state-rows) for new rows. Keep all older bytes unchanged.

**Labels.** Write ASCII labels. Write `name=value` for unsigned integers and `name=length:value` for text, including JSON. End each line with LF. Use decimal byte lengths. Count UTF-8 bytes. For a byte commitment to value `v` write two lines. Write the byte count as a number under `label.len`, then hash v under tag `postfiat.state-root.bytes.v1` with SHA3-384. Write the lowercase hex digest as text under `label.sha3_384`.

**Values.** Use compact UTF-8 JSON without whitespace outside strings, BOM or trailing newline. In both forms write unsigned integers in shortest decimal, including zero as `0`. Forbid floats. Write byte strings as lowercase hex strings unless explicitly encoded otherwise. Preserve text without normalization. Inside double quotes escape quote and backslash as `\"` and `\\`. Use `\b`, `\t`, `\n`, `\f`, `\r` for those controls and `\u00xx` with lowercase hex for other U+0000–001F. Write all other Unicode scalars literally.

Write records as objects in listed field order with exactly the named keys. Use arrays for lists, tuples and sets. Keep list order. Separate elements or members by commas and each object key from its value by a colon. Use no trailing commas. Except for the pool map identified in the appendix, write maps as arrays of two-element arrays, key first. Sort maps by key and sets by element, strictly increasing, comparing numbers numerically, strings by unsigned UTF-8 bytes and tuples componentwise. Inside records retain empty arrays and use `null` for absent optional values.

**SBK1.** The raw key is one tag byte followed only by the specified suffix. The value is the JSON itself. Each row must round-trip byte for byte. Reject duplicate keys or unknown fields. Add no lengths. In raw key order tag 69 (0x45) follows tag 68 (0x44). The byte 0x45 is not tag 45 (0x2d). For the tree, apply [SBK1 R4](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/ledger-state-by-key-v1.md#3-compute-the-commitment) in hashed path order.

Omit absent top-level rows and empty extension groups entirely, even counts. Here a nonce rises from zero to one. The writer commits eight big-endian bytes. Validator changes and FastPay remain absent. Lines end with LF.

Before

```text
governance.active_validator_count=4
```

After

```text
profile_governance_nonce.v2.len=8
profile_governance_nonce.v2.sha3_384=96:03380a6e546c156f99cd941da7a3dcc1ed2d00268ebd07b3ce2f7e49b20f88128fa8490b6801a18b539bf6acdee72f9f
governance.active_validator_count=4
```

**Finish the root.** The digest from step 8 is the inner root. If private proof pricing is inactive, the node returns the inner root directly. Otherwise advance the recovered parent pricing state (the counters and price used to charge for private proofs) once with this block’s accepted verification units and inner root. Return the result without wrapping it again.

Keep authenticated IDs for heights a checkpoint references. When a field needs the current block’s own ID, use its height alone until the next block. At F and handover save block time X alongside the ledger until recorded next block ([FPAY-19](fastpay-v2.md#5-from-the-certificate-into-a-block)).

*Why.* Forgetting a pending change can alter the next block. Even one extra byte for an absent group breaks historical checkpoints.

## BLK-5. Start decisions and keys

### The FastPay decision

[FPAY-33](fastpay-v2.md#8-start-and-questions-to-validators) requires more than two thirds of running validators at recording (**inclusion**). Recheck eligibility at opening.

**Batch IDs for BLK-5–7.** In `GovernanceActionBatch` insert `fastpay_start`, `cobalt_name`, `cobalt_start`, `pq_freeze` in that order before `root_approval`, then `batch_id`. Keep `profile_approval` after `batch_id`. Include exactly one action. In step 2 `decision` always means its bare JSON value without the field name or enclosing batch. Use BLK-4 JSON. Quote substituted hex and Base64 strings. Reject mismatched IDs.

1. Write `{"height":<height>,"settings":<settings bytes>,"price":<price>,"bridge":<key list>}`. Write height and price as decimal U(8) values. The epoch 1 reference price must be positive, fit the FPAY-4 bound for the approved settings and count atoms, the smallest PFT units. Write `settings` as a JSON array of decimal integers from 0 to 255, one per [Settings byte](fastpay-v2.md#appendix-a-formats) in order. Give 4–255 `[formerID,key]` pairs in strictly increasing ID order. Encode the 32-byte former ID (SHA3-256 of the registered ASCII name) and 64-byte bridge key in lowercase hex. Keys must be distinct and nonzero even with no routes. Validators refuse malformed or unproved lists at inclusion.
2. Write `[chain_id,genesis_hash,protocol_version,"governance",decision]` with 96 lowercase genesis hex digits and U(4) version. The ID is SHA3-384 of this JSON under the decision’s tag (`postfiat.fastpay.start.batch.v2` here), in lowercase hex.
3. For BLK-5 and BLK-6 hash `{"fastpay_start":decision,"batch_id":ID}` without `profile_approval`, substituting the applicable field name. Use untagged `genesis.root_account_hash` (SHA3-384 or SHA-384).

**BLK-5 and BLK-6 approvals.** Check distinct signers against the running block validators at inclusion. Never use the council’s `profile.verify_approvals`. Reject insufficient approvals. Each signs the concatenation below with its registered block key under context `postfiat-l1-v2/validator-governance/v2`.

- ASCII `postfiat.governance.batch.v2`, then the raw genesis hash (48). The batch ID already binds the chain ID.
- `profile_governance_nonce + 1` (U(8)), inclusion height (U(8)) and raw batch digest (48).
- Registered ASCII name length (U(4)), name bytes and scheme tag (U(1)). Supply the registered scheme as input (BLK-3). ML-DSA-87 takes tag 2 (0x02).

**Decision example.** Use chain `demo`, genesis hash of 96 zero digits and protocol version 2. For names `a`, `b`, `c`, `d` use synthetic key bytes for encoding only. The 55 settings bytes give storage price 100, certificate limit 310, initial block limits, fees and both owner kinds. The complete decision is one line without LF.

```json
{"height":10,"settings":[0,0,0,0,0,0,0,100,0,0,1,54,0,30,132,128,0,0,16,0,0,0,0,25,0,0,2,0,0,0,0,16,0,0,0,128,0,0,0,22,0,0,0,10,0,0,0,10,0,0,0,128,2,1,2],"price":100,"bridge":[["263ab762270d3b73d3e2cddf9acc893bb6bd41110347e5d5e4bd1d3c128ea90a","03030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303"],["4ce8765e720c576f6f5a34ca380b3de5f0912e6e3cc5355542c363891e54594b","04040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404040404"],["80084bf2fba02475726feb2cab2d8215eab14bc6bdd8bfb2c8151257032ecd8b","01010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101"],["b039179a8a4ce2c252aa6f2f25798251c19b75fc1508d9d511a191e0487d64a7","02020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202020202"]]}
```

Step 2 gives batch ID `cfe7352befc014a22a1fcb8c37281f95e63baecdf5c28da279a8b7c590012c3c2e94af2651017b1fecbf5538a1641d12`. The decision alone is insufficient for admission.

### Proof of both keys

Registered names contain 1–255 ASCII bytes. Changing keys preserves the former ID.

Before inclusion submit one ordinary transaction per pair. Sign these fields with both keys.

1. Write the [FastPay Chain](fastpay-v2.md#appendix-a-formats) field. It gives the chain ID length in one byte, the ASCII ID of at most 64 bytes, genesis hash (48) and protocol version (U(4)).
2. Append the start height (U(8)), former ID (32), block public key (2,592) and bridge public key (64).

Use the ASCII tag `postfiat.fastpay.start-key.v2` and the fields themselves as the signed message with context `postfiat.fastpay.v2`. Submit the fields followed first by the registered ML-DSA-87 block signature and then by the proposed key’s SLH-DSA-SHA2-256s signature. Encode the whole sequence in padded Base64.

Validators reject zero keys. They refuse proofs after F or for a start height at or below the block recording the proof. Accept at most one proof for each combination of start height, former ID and bridge key. A member may prove several choices. For a given start height reject either key if it is shared by different members. When checking for that conflict ignore proofs for other opening heights.

The decision’s key list selects one proof per member. At inclusion record the corresponding block keys alongside the list. Exclude a member without a proof by an ordinary validator change effective before the start height. For every decision count the full running committee when finding the threshold. At least four members must start. Excluded members can rejoin in the ordinary way.

### Ordinary transactions carrying evidence

The two proof signatures travel together. A part carries a chunk of proposed Cobalt start content. A checkpoint signature attests to a final block for another chain.

| Purpose | Transaction and fields |
| --- | --- |
| Start-key proof | Envelope fixed at the join. The body is the padded Base64 sequence above, including both signatures |
| Start part | Envelope fixed at the join. The named payer submits the padded Base64 digest, index, count and chunk from BLK-6 as one string |
| Checkpoint signature | Defined in the bridge specification, which is not published yet |

After each attempt, successful or lapsed, discard proofs and approvals for heights up to and including that height. Keep those for later heights.

*Why.* Signing with both keys prevents one member from supplying a key for another. Choosing among recorded proofs lets the committee proceed despite a missing member without reducing the approval threshold.

## BLK-6. Parts of the Cobalt start

**Name one digest.** Only after F and before C, accept `cobalt_name` with `{"digest":<B(48)>,"payer":<B(32)>}` and tag `postfiat.cobalt.name.batch.v2`. This names the sole uploader. Require more than two thirds of running validators at inclusion.

Both Cobalt decisions follow BLK-5 for approvals, nonce and ID. Index `profile_approval.signatures` by zero-based FastPay place in rising former-ID order at inclusion. Sign with the registered ASCII name and tag 2 (0x02).

Naming authorizes uploads, never installation. Validators refuse a naming decision for a completed digest or one without the required signatures. A newer naming decision can replace the payer immediately, even for the same digest. It discards the old decision and all staged chunks.

**Send parts.** Before start approval the payer submits [initial Cobalt content](cobalt-v2.md#appendix-a-formats). It includes the validators, their network addresses, whom they trust, the keys for Cobalt’s shared random choices and the waits W to learn a change and D to install it. Validators accept parts only for the currently named digest in blocks after naming. They refuse parts at or before F, at or after C, or for an already completed digest. Each ordinary part transaction carries these bytes in padded standard Base64.

| Field | Bytes |
| --- | --- |
| Start content digest | 48 |
| Index from zero, count | U(2) each |
| Chunk | 393,216 except the last, which takes 1 to 393,216 |

Validators require consecutive indices starting at zero and a fixed count from 1 to 171. When the last part arrives, they check only that the assembled content is at most 64 MiB and has the stated start content digest. If either check fails, refuse that part without changing any state. Earlier parts remain.

**Restart.** Validators accept parts only from the named payer. The chain holds at most one unfinished copy of at most 64 MiB. Only that payer may restart by submitting index zero again. On acceptance, replace the staged chunks with the new first chunk and use its declared total part count. Keep the original first height. A rejected replacement leaves the old sequence intact.

**Expiry.** On every naming decision, even for the same digest, validators set `progress_height` to the inclusion height and `maximum` to zero. This resets the count of accepted parts under this naming, even if the payer stays the same. The maximum tracks the longest consecutive prefix yet accepted under this decision. Only an accepted part increasing that maximum advances the progress height to the current height. Restarting cannot reduce the maximum. Before processing entries at the progress height plus 1,024, discard the naming decision and its staged chunks. A fresh decision can name the digest again.

**Completion.** When the last part succeeds, validators store the content by digest. Clear the naming decision and the staged chunks. Completed content survives subsequent naming decisions. At C clear the naming decision, parts and content after installation.

**Approve the start.** Use `cobalt_start` with the lowercase hex digest and tag `postfiat.cobalt.start.batch.v2`. [COB-21](cobalt-v2.md#7-start) checks complete matching content once at inclusion. Check the addresses at this step, never on part arrival. The digest covers the address list after D. Handover installs it. An already approved older digest keeps its original content.

*Why.* A new payer starts with a fresh progress count even if the previous payer sent unusable parts. Resending the same prefix cannot keep a decision alive. A bad last part costs the payer only that part. Checking the whole proposal at inclusion lets voters judge it against the committee it would actually start.

## What the checks cover

The proofs assume FastPay and Cobalt fault bounds, block agreement and connectivity. They cover models only. The joined implementation and matching vectors remain to build. Full-block cost remains unmeasured.

Paths start in `crates/`. Tests cover only the named pieces. Examples check arithmetic.

| Rule | Source | Code today | Test | Proof |
| --- | --- | --- | --- | --- |
| BLK-4 | SBK1 R4, FPAY-19, FPAY-30, FastPay Appendix A, COB-21, Cobalt Appendix A, private payments §5, bridge Appendix A | `node/src/state_commitment.rs` (append functions), `storage/src/ordered_history.rs`, `node/src/keyed_ledger.rs`, `types/src/keyed_ledger/mod.rs`. Joined extensions to build | `fixed_sbk1_root_for_utf8_fee_and_activation_height` checks existing fold. The examples below check rows and both complete roots. Vectors pending | None for joined root |
| BLK-5 | FPAY-13, FPAY-33, Settings in FastPay Appendix A | `types/src/validator_profile/changes.rs` fixes `GovernanceBatchApproval::signing_message` to emergency tag 3 (0x03). Its `profile.verify_approvals` checks the council. Neither implements BLK-5/6 | Decision example, [FastPay §9 start cases](fastpay-v2.md#9-worked-examples). Admission tests to build | `conservation` includes starting coins only |
| BLK-6 | COB-21, BLK-5 | Part admission to build | Restart and renaming model only. Integration tests to build | `start_leaves_time` covers timing only |
| BLK-7 | COB-11, COB-15, private payments §5.5 | `types/src/root_accounts/governance.rs` provides `governance_body` and `GovernanceRelayFee`. Freeze admission to build | Encoding examples below. Settlement tests pending | None for kind 5 |

## Appendix A. State rows

Read down each table in field order. Repeat grouped fields together for each item. A question mark denotes an optional value. Flags are U(1), 0 false or 1 true. Tag annotations are outside the JSON. A tag number is decimal with the hex byte in parentheses.

### Governance

After pending accounts keep `policy_cutover.v2`, `validator_decisions.v1`, nonzero `profile_governance_nonce.v2` and `validator_changes.v2` in that order. Keep their existing byte commitments (compact JSON except the big-endian U(8) nonce). These preserve authority and prevent repeats.

Insert each present group before `governance.active_validator_count`.

| Group | Labels in both forms | Purpose |
| --- | --- | --- |
| Header | `fastpay.header.from` U(8) | First scheduled attempt height, recorded from first decision inclusion even on lapse |
| Signing | `fastpay.signing.height` U(8), `fastpay.signing.root` B(48) text | F and current committee root |
| Latest handover | `fastpay.handover.height` U(8), `fastpay.handover.epoch` U(8), `fastpay.handover.previous` B(48) text | Boundary, incoming epoch and outgoing root |

### Ledger

Insert after the last governance amendment (after `governance.amendment_count` if none), before `ledger.fastpay_mint_version` or the first present older ledger field. For versions 1 and 2 write JSON as text unless specified. For version 3 use the tags below. Omit a row if all its fields are absent or empty. Keep zero counters in present records.

| Tag | Label | What survives restart |
| --- | --- | --- |
| tag 64 (0x40) | `ledger.fastpay_v2.coin`, `ledger.fastpay_v2.p` | Spendable coin and refundable payment |
| tag 65 (0x41) | `ledger.fastpay_v2` | Epochs, fees and tallies |
| tag 66 (0x42) | `fastpay.extra` | Start authority, candidacy and recovery |
| tag 67 (0x43) | `cobalt.state` | Uploads and rule changes |
| tag 68 (0x44) | `cobalt.freeze` | Replay protection |

**Coin.** In increasing coin ID order write coin `[id:B(32),version:U(8),owner:B(32),value:U(8)]` then payment p as a U(8) number line. In SBK1 append the 64 ASCII hex digits of id to the tag and store `[version,owner,value,p]`. From F move all unspent PFT coins out of `ledger.owned_object` (tag 27 (0x1b)) into tag 64 (0x40) only.

**Records.** Write one object per tag except for the separate content and chunk rows below. Type names add no JSON fields. Lists use square brackets, maps use braces and tuples use parentheses. The field tables also specify the order within nested objects.

`Committee` and `Settings` are hex strings of complete [FastPay Appendix A](fastpay-v2.md#appendix-a-formats) bytes. Committee gives Chain, epoch (U(8)), count (U(1)), then members in ID order (ID B(32), block key (2,592 bytes), bridge key B(64)) and settings digest B(48).

Settings give storage price (U(8)), certificate, byte and work limits (U(4) each), eight fee parameters (U(4) each), owner kind count (U(1)) and ascending kinds (U(1) each).

#### Epoch state, tag 65 (0x41)

| Field | Type | What it holds | When written |
| --- | --- | --- | --- |
| `first_attempt` | `U(8)` | First scheduled height | First decision inclusion, retained even on lapse |
| `lapsed` | `flag` | Latest lapse indicator | Start attempt |
| `height` | `U(8)` | Latest scheduled or attempted start | Decision inclusion |
| `settings` | `Settings` | Approved settings | Same inclusion |
| `price` | `U(8)` | Approved price | Same inclusion |
| `previous` | `Epoch?` | The outgoing `running` record, unchanged | Handover |
| `running` | `Epoch?` | Committee in office and tallies | F and each epoch |
| `next` | `Pair?` | Candidate | Opening or candidate change |
| `retirement_heights` | `{U(1):U(8)}` | Settings owner kind to retirement height | Include active tag 57 (0x39) retirement for kind 1 at F |
| `deferred_retirements` | `[U(1)]` | Sorted set of deferred kinds | Retirement while closing |
| `storage_fund` | `U(8)` | Storage balance | Fund change |
| `history` | `{U(8):(U(8),B(48))}` | Handover height to outgoing epoch and root | Each handover |

`Pair` holds `committee:Committee` then `settings:Settings`. The nested `Epoch` fields follow.

#### Epoch within that row

| Field | Type | What it holds | When written |
| --- | --- | --- | --- |
| `number` | `U(8)` | Epoch number | Opening |
| `pair` | `Pair` | Committee and settings | Opening |
| `price` | `U(8)` | Reference price | Opening |
| `start_height` | `U(8)` | Opening block | Opening |
| `start_time_ms` | `U(8)?` | Opening block time X | Null until the next block under FPAY-19 |
| `day_ended` | `flag` | Day over | Day boundary |
| `closing` | `flag` | 0 open, 1 closing | Ready quorum |
| `handover` | `flag` | End quorum reached | Closing height |
| `ready` | `{U(1):U(8)}` | Candidate places to quotes | Ready admission, cleared on candidacy change |
| `ends` | `[U(1)]` | Sorted set of End places | End admission |

#### Extra records, tag 66 (0x42)

| Field | Type | What it holds | When written |
| --- | --- | --- | --- |
| `proofs` | `{(U(8),B(32),B(64)):Proof}` | Start height, former ID and bridge key to proof | BLK-5 proof |
| `approvals` | `{U(8):Approval}` | Start height to approval | Decision inclusion |
| `deferred` | `Pair?` | Following candidate | Change deferred during closing |
| `candidacy_height` | `U(8)?` | Height when this candidate first stood in this candidacy | FPAY-24 opening or change |
| `e` | `U(8)?` | First qualifying final height | When FPAY-24 permits Ready evidence |
| `quotes` | `{B(32):U(8)}` | Member ID to last signed quote that took effect, before the FPAY-4 bound | Handover |
| `wishes` | `[(B(32),U(8))]` | Sorted set of coin IDs and versions | Request for recovery at handover |
| `keys` | `{(B(32),U(8)):(U(8),U(8)?)}` | Account and key number to first and replacement epochs | F and key changes (FPAY-30) |

`Proof` contains `block:B(2592)`, `block_signature:B(4627)`, `bridge_signature:B(29792)`. `Approval` contains `inclusion:U(8)`, `batch:B(*)`, `blocks:{B(32):B(2592)}` by former ID. Store the complete signed batch as hex of compact JSON.

```text
{"fastpay_start":<decision>,"batch_id":<B(48)>,"profile_approval":{"nonce":<U(8)>,"inclusion_height":<U(8)>,"signatures":[{"position":<U(2)>,"signature":<bytes>}]}}
```

Order signatures by increasing zero-based position in the FastPay start decision’s inclusion registry. Use lowercase hex of the raw signature without a scheme tag. A wish requests root-key recovery of an unspent coin at handover. At F enter each existing account’s present everyday key as `[1,null]` and omit all earlier keys.

#### Cobalt, tag 67 (0x43)

| Field | Type | What it holds | When written |
| --- | --- | --- | --- |
| `named` | `Naming?` | Digest, payer and progress | Each naming, then progress |
| `parts` | `{(B(32),B(48)):Upload}` | Payer and digest to upload | Accepted part |
| `complete` | `{B(48):B(*)}` | Digest to raw content | Successful last part |
| `next` | `B(48)?` | Next start digest | Approval for next committee |
| `deferred` | `B(48)?` | Deferred start digest | Approval for following committee |
| `active` | `Active?` | Installed state below | From C |

`Naming` contains `digest:B(48)`, `payer:B(32)`, `progress_height:U(8)`, `maximum:U(2)`. `Upload` contains `first_height:U(8)`, `count:U(2)`, `chunks:[B(*)]`. BLK-6 governs their replacement and removal.

#### Active within that row

| Field | Type | What it holds | When written |
| --- | --- | --- | --- |
| `start_height` | `U(8)` | C | At C |
| `first_time` | `U(8)` | First Cobalt time | At C |
| `W` | `U(8)` | Learning interval | At C |
| `D` | `U(8)` | Installation interval | At C |
| `Z` | `U(8)` | Time through which amendments are listed | Each block |
| `last_slot` | `U(8)` | Last listed slot (amendment number) | Zero at C, then at listing |
| `predecessor` | `B(48)?` | Digest for next slot | After C and at listing |
| `pending` | `{U(8):(U(8),B(*))}` | Slot to time and amendment bytes | Listed until applied |
| `switches` | `{text:U(1)}` | Switches by ASCII name | Applied kind 2 |
| `settings` | `{text:U(8)}` | Settings by ASCII name | Applied kind 3 |
| `coins` | `{B(96):Coin}` | Keys for shared randomness | Installation and removal |
| `validators` | `{B(32):Validator}` | Start validators by Cobalt ID | Fixed at installation |
| `addresses` | `Routes` | Running member addresses | C and each handover |
| `next_addresses` | `Routes` | Candidate addresses | At opening and open changes |
| `deferred_addresses` | `Routes?` | Following candidate’s addresses | Changes deferred during closing |

```text
Coin(dealer:B(32),subsets:{B(48):Subset})
Subset(body:B(*),points:[B(96)])
Validator(name:text,cobalt:B(2592),block:B(2592),bridge:B(64),view:B(*))
Routes = {B(32):text}
```

**Member addresses.** Each entry pairs a Cobalt ID with its exact [R1 address](networking-v1.md#r1-build-the-address-list) text. At C copy the approved list into both running and next maps. Leave the deferred map null. Apply kind 1 in slot order after Ready and End. While open update the next map. From the block that closes the epoch through H + 1, write changes to the deferred map, copying the frozen next map on the first change. Add or replace the addressed entry, preserve it on key replacement and erase it on removal. At the end of H + 1 promote the frozen map to running, use the deferred map if present (otherwise a copy of running) for next and clear deferred. A route alone can be deferred even when the committee bytes are unchanged.

Keep exactly the IDs of each corresponding roster except for legacy members still without addresses. For a historical start without the list, omit all three new keys in both encodings until the first addressed amendment. Then initialize from empty maps for the corresponding rosters, write all three keys from then on and allow a legacy ID to acquire an entry by action 5. Never commit a local fallback, DNS answer or connection status. These maps enter the state root. Committee and Settings bytes stay unchanged.

In labelled form retain chunks in index order and raw content by digest. For bounded SBK1 values, give each completed content and staged chunk its own tag 67 (0x43) key and JSON hex value. Append the digest (96 hex digits) for completed content. For chunks append payer (64 hex digits), digest (96) and zero-based index (4). Use lowercase ASCII hex, most significant digit first, padded with leading zeros. Leave `Upload.chunks` and `complete` empty in the unsuffixed record. Omit that record if otherwise empty. Remove superseded chunks on restart, replacement, expiry or completion.

From block C’s time `X_C` compute `Z = floor((X_C − W)/15,000) × 15,000` and `first_time` (first_T), the first multiple of 15,000 strictly after `X_C` (COB-21). Include both in C’s root even though FastPay records the opening time one block later. Leave the predecessor null at C. Fill in C’s ID before executing the next block. Keep that ID until a listing replaces it with the last listed amendment digest. Map listed but unapplied slots to time and amendment bytes.

At C initialize `switches` and `settings` as empty maps. Record each applied kind-2 or kind-3 amendment under its ASCII name and keep entries set to 0. Index coins by key, subsets by digest and start validators by Cobalt ID (SHA3-256 of the Cobalt public key). Keep installed validator records unchanged. Pairs in tag 65 (0x41) and tag 66 (0x42) track subsequent committee changes. For `Subset.body` write the Cobalt View subset bytes (member count, fault allowance t and quorum q as U(2) each, then ascending B(32) member IDs) without Chain or signing tag. Follow Cobalt Appendix A for commitment point order, signed initial views (view bytes followed by signature) and amendments. Exclude signing tags.

`Freeze(records:{(U(8),B(48),U(8),B(48)):(U(8),B(*))})`

In tag 68 (0x44) map slot, predecessor, epoch and root to recording height and complete BLK-7 batch bytes. Encode the following compact JSON in hex. Omit absent optional authorization fields and empty witnesses, as in the signed batch. This is the field order of `GovernanceActionBatch`. Use the canonical `pf` address for payer and the registered scheme name.

```text
{"pq_freeze":<record>,"root_approval":{"relay_fee":{"payer":<text>,"epoch":<U(8)>,"sequence":<U(8)>,"fee":<U(8)>,"scheme":<text>,"public_key_hex":<bytes>,"signature_hex":<bytes>},"nonce":<U(8)>,"inclusion_height":<U(8)>},"batch_id":<B(48)>}
```

### Bridge

| Versions 1 and 2 | Version 3 |
| --- | --- |
| Between primary and additional routes commit to `ledger.bridge4.v1` JSON bytes | Use tag 69 (0x45) alone, same JSON value |

Bridge Appendix A gives the complete field table. Apply BLK-4 to those fields in both forms. Keep tag 45 (0x2d) and tag 46 (0x2e).

### Shielded pools

Insert these groups after `ordered_batch` history in v1 or `ordered_history_accumulator` in v2/v3, before `pq_pool.v1.pairs`. Sort each collection by its ID. PFSH03 and PFSH04 are the old and new private pools. Series denotes the asset sharing an exit limit. For each item repeat the fields after its count in order. Every U(8) here uses a decimal number line. Every B(48) uses a hex text line.

| Label in both forms | Type and meaning | When absent |
| --- | --- | --- |
| `pq.freeze.orders` | U(8) order count | Omit all three ruling counts only if all three collections are empty. Otherwise write zero for each empty collection |
| `pq.freeze.order` | B(48) order ID | Omit |
| `pq.routes.count` | U(8) route count | Same ruling count rule |
| `pq.routes.series` | B(48) series ID | Omit |
| `pq.routes.policy` | B(48) policy hash | Omit |
| `pq.dismissed.count` | U(8) dismissal count | Same ruling count rule |
| `pq.dismissed.packet` | B(48) packet ID | Omit |
| `pq.limits.count` | U(8) series count | Omit whole group if empty |
| `pq.limits.series` | B(48) series ID | Omit only with its record |
| `pq.limits.window` | U(8) window index | Same |
| `pq.limits.reserve03` | U(8) old reserve | Same |
| `pq.limits.reserve04` | U(8) new reserve | Same |
| `pq.limits.floor` | U(8) window floor | Same |
| `pq.limits.consumed` | U(8) used allowance | Same |
| `pq.limits.next_floor` | U(8) next floor | Same |
| `pq.limits.ceiling` | U(8) ceiling | Same |
| `pq.limits.start` | U(8) freeze start | Same |
| `pq.limits.end` | U(8) freeze end | Same |
| `pq.limits.renewed` | U(8) renewal, 0 or 1 | Same |
| `pq.limits.cooldown_end` | U(8) cooldown end | Same |
| `pq.wind_down.count` | U(8) series count | Omit whole group if empty |
| `pq.wind_down.series` | B(48) series ID | Omit |
| `pq.wind_down.state` | Text `EXIT_ONLY`, `DRAINING` or `CLOSED` | Omit |
| `pq_pool.v2.head` | B(48) head digest | Omit if pool absent |
| Map exception inside head | `assets` is a JSON object keyed by ascending series hex to preserve the PFSH04 digest | Write `{}` for no assets in a present pool |

Write every field of a present record, including zeros. An unset freeze has four zeros.

Write the first 48 bytes of SHAKE256 over ASCII `PFSH04-HEAD` immediately followed by JSON `[2,Head]` as hex text. Initially unset hashes use the empty string.

```text
Head(pairs:U(8),last_page:B(48),serial_index_root:B(48),commitment_index_root:B(48),
     output_index_root:B(48),assets:{B(48):Asset})
Asset(epoch:U(8),reserve:U(8),ingress:U(16),exits:U(16),fees:U(16),
      frozen_epochs_root:B(48),writable:Tree)
Tree(count:U(4),frontier:[B(48)?],anchors:[B(48)])
```

Keep all 24 frontier slots from the bottom up and anchors oldest first.

### How to check the bytes

These eight examples show the bytes a writer produces. Read literal UTF-8, replacing `\n` by LF. The SHA3-384 checksum below each governance or shielded sample is for testing only. For ledger and bridge the three lines after each tag annotation give key (hex), value and SBK1 leaf. These are isolated encoding tests. Each bridge sample ends with its labelled commitment. Neither bridge value is admissible.

```text
fastpay.header.from=10\n
0979f48efaed4773ebac5378409ba3e2d70a28368da7ffaf98dccce759f98bd9fafea3102a09f1c61198df7cb798a868

fastpay.signing.root=96:222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222\n
7f2b8cc268e9c3799c2c342ccb3c8d791dfe47bb2fb6b21ba62a3dfdded7843e06030efa2dd5b5dedc6865e3db27fe10

tag 64 (0x40)
4030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030303030
[1,"1111111111111111111111111111111111111111111111111111111111111111",100,4]
42fc670a3a17a682e1483b0e16492abd9f661eb44e872d471026b721845353320859861a4b8a5becf670a7f455fe7964

tag 67 (0x43)
43
{"named":null,"parts":[],"complete":[],"next":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff","deferred":null,"active":null}
68ed458af2a61b872e35145a1c408b7ca9a265ef9f2f95471e264d0527115334821ef0a8cfa3dde4ae5e44c90e177a7f

tag 69 (0x45)
45
{}
d35bccbe1e8dc26af83956b54f4e59b57e72e8bceffc04b9437f842032f675d4a0922cd25d7fe938717b90ef48e3caaf
ledger.bridge4.v1.len=2\nledger.bridge4.v1.sha3_384=96:1162c9c47f5b7f1e445a86147ea08907c84788e1189cba883f403c7e0c098dd6f5f729cd97005dd73a9e3a975466b074\n

tag 69 (0x45)
45
[]
bab9498598d71bec2cb6cf1ac83da71ab910ee2a2961fae23c5328147bb171ce3ab884e2944f99341b0a432015546d06
ledger.bridge4.v1.len=2\nledger.bridge4.v1.sha3_384=96:f570d53ada862fdef27800d6b19754bc84636fd503db1ea3d9858086a4fd1debc409e0f46b035f01fb9788aebcc22868\n

pq.wind_down.state=8:DRAINING\n
318008990c58eda09962ca00b64d4c695280aea619aa616b3182c938063a44edc023be944b4af7f1075a4fb0d24e11f1

pq_pool.v2.head=96:15d725fafdcc1891fe77687d72a6e1b6a1c10d5062e5f62cf648078c1fd569bc6ace92fc26484eaf440e473cf09c6328\n
49cd3c7cdcbef2a0bf1ea0f6c5434dd85790cabc855a6b6975c9a3b269451f9ece9323ebe1377780c4b8348c9bd9b0da
```

The pool example hashes `[2,{"pairs":0,"last_page":"","serial_index_root":"","commitment_index_root":"","output_index_root":"","assets":{}}]`.

### One state in both formats

This synthetic encoding test uses the coin from tag 64 (0x40) above and one wind-down record. Omit all other extensions and disable pricing. This tests encoding only.

The existing scalar and list both write `governance.active_validator_count`. Keep both lines. The existing Orchard boolean uses literal `false`. For the history accumulator start at genesis and append the height 11 example’s heartbeat ID once under `storage/src/ordered_history.rs`.

**Labelled form.** After the version 2 tag, hash these 1607 UTF-8 bytes including every LF. The result is `6b1d4fe8e2bf6ce1f2cd120dc7880399118b0802c6405a428acb9043c5d5b99eccefc487d6ba033b1c3e520a7f62d0cc`.

```text
chain_id=4:demo
genesis_hash=96:000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
protocol_version=2
governance.active_validator_count=4
governance.active_validator_count=4
governance.active_validator=1:a
governance.active_validator=1:b
governance.active_validator=1:c
governance.active_validator=1:d
governance.crypto_policy_version=1
governance.bridge_witness_epoch=0
governance.validator_registry_update_count=0
governance.activation_record_count=0
governance.supersession_record_count=0
governance.rollback_record_count=0
governance.amendment_count=0
ledger.fastpay_v2.coin=141:["0000000000000000000000000000000000000000000000000000000000000000",1,"1111111111111111111111111111111111111111111111111111111111111111",100]
ledger.fastpay_v2.p=4
ledger.account_count=0
ledger.asset_count=0
ledger.trustline_count=0
ledger.escrow_count=0
ledger.nft_count=0
ledger.offer_count=0
ledger.nav_asset_count=0
ledger.nav_reserve_packet_count=0
ledger.nav_redemption_count=0
ordered_history_schema=27:postfiat-ordered-history-v2
ordered_history_count=1
ordered_history_accumulator=96:8686403af0ecbdd41fcf34796ed59cb40148b6c391c144e6834b253ec1facf17dbfce84ba5906650f6af3793bcac9d9e
pq.wind_down.count=1
pq.wind_down.series=96:777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777
pq.wind_down.state=8:DRAINING
shielded.next_note_position=0
shielded.note_count=0
shielded.nullifier_count=0
shielded.turnstile_event_count=0
shielded.orchard.present=false
bridge.domain_count=0
bridge.transfer_count=0
bridge.replay_cache_count=0
```

**Keyed form.** The only raw ledger key and value are the coin pair above. Its leaf `42fc670a3a17a682e1483b0e16492abd9f661eb44e872d471026b721845353320859861a4b8a5becf670a7f455fe7964` is the bare root. Wrap it under SBK1 R4 with chain `demo`, the zero genesis hash and protocol version 2 to get `f78c93da64e8d285b47e282cd882b0556116eb1409cf9440afd59e263b9aa5c43b11f993f15c30c67d674f8a947d6c48`. The byte commitment covers those 48 raw bytes. After the version 3 tag, hash these 1350 bytes including the last LF. The result is `bbf2fb49f6ee65de55c49f7c6a6aa9c15f9554ef65278b6ffc42a6d39d2a0f1fdea138860b5f699db57b4bcab868b0d1`.

```text
chain_id=4:demo
genesis_hash=96:000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
protocol_version=2
governance.active_validator_count=4
governance.active_validator_count=4
governance.active_validator=1:a
governance.active_validator=1:b
governance.active_validator=1:c
governance.active_validator=1:d
governance.crypto_policy_version=1
governance.bridge_witness_epoch=0
governance.validator_registry_update_count=0
governance.activation_record_count=0
governance.supersession_record_count=0
governance.rollback_record_count=0
governance.amendment_count=0
ledger_engine_root.len=48
ledger_engine_root.sha3_384=96:71f9c837d61b39265478f8e5226d674745c5db63748ae26ce16ab1889f2b62a9d2650e04c394d939c3cad43a32cc2508
ordered_history_schema=27:postfiat-ordered-history-v2
ordered_history_count=1
ordered_history_accumulator=96:8686403af0ecbdd41fcf34796ed59cb40148b6c391c144e6834b253ec1facf17dbfce84ba5906650f6af3793bcac9d9e
pq.wind_down.count=1
pq.wind_down.series=96:777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777777
pq.wind_down.state=8:DRAINING
shielded.next_note_position=0
shielded.note_count=0
shielded.nullifier_count=0
shielded.turnstile_event_count=0
shielded.orchard.present=false
bridge.domain_count=0
bridge.transfer_count=0
bridge.replay_cache_count=0
```

## Symbols

| Name | Meaning |
| --- | --- |
| n | Size of the signing committee |
| F | Block that opens FastPay |
| C | Handover that installs Cobalt |
| X | Block time |
| X_C | Time of block C |
| W | Time to learn a change |
| D | Time to install it |
| Z | Time through which the chain has listed amendments |
| first_T | First Cobalt time after C under COB-21 |
| t | Fault allowance in a Cobalt subset |
| q | Quorum size of that subset |
| candidacy height | Block opening this attempt by a candidate committee |
| e | First final height from that opening satisfying [FPAY-24](fastpay-v2.md#6-the-epoch-and-its-end) |
| closing height | Height where End reaches quorum |
| p | Storage payment for a coin |

## Appendix B. Series freeze (disabled)

### BLK-7. Extensions to the amendment list

Cobalt puts one change in each numbered **slot**. [COB-11](cobalt-v2.md#5-from-a-proposal-to-a-rule) assigns kind 1 to a validator change, 2 to a rule switch, 3 to a setting and 4 to removal of a coin key. Reserve kind 6 for the bridge. Here n counts block signers and the closing height is the block where End reaches quorum.

**Kind 5 is disabled.** A freeze temporarily stops exits for one series. The [COB-11 table](cobalt-v2.md#appendix-b-settings-and-switches) reserves `pq_series_exit_freeze_v2` for the enabling switch. Its only allowed value today is off. If enabled, the entire amendment is the [Cobalt prefix](cobalt-v2.md#appendix-a-formats) through kind 5, followed by exactly 56 bytes. Write recording height U(8), then recording block ID B(48). Reject a reference unless its height precedes listing and its ID matches that final block.

**Record.** A relayer submits `pq_freeze` with this record in padded standard Base64. Use BLK-5 step 2 with tag `postfiat.cobalt.freeze.batch.v2` and Appendix A’s `cobalt.freeze` batch order.

1. Write the intent. Start with that same prefix of Chain, slot (U(8)), predecessor digest (48) and kind (U(1)). Append the asset ID (48), action (U(1), 1 start, 2 renew, 3 lift), blocks (U(4)), signing epoch (U(8)) and committee root (48). Use 1–604,800 blocks to start or renew and 1 to lift.
2. Append approval count U(1), then each zero-based FastPay place U(1) and block signature B(4627) in increasing place order. Sign the intent under tag `postfiat.cobalt.freeze.v2` and context `postfiat.cobalt.v2`.

**Fee payer.** Require exactly `relay_fee`, `nonce=0` and `inclusion_height` equal to recording height in `root_approval`. Omit council approvals and validator decisions. Never read or advance `profile_governance_nonce` or `account_governance_nonce`.

Compute `governance_body` with the chain hash under tag `postfiat.account-governance.batch.v1`. Concatenate raw genesis hash, the first JSON below, one NUL, tag `postfiat.governance.fee-terms.v1` and the second JSON. Keep the computed batch ID and recording height. Each line is compact JSON after substitution, without LF.

```plain
[0,height,null,["ML-DSA-87",null],{"pq_freeze":record,"batch_id":ID}]
[payer,epoch,sequence,fee,scheme,public_key_hex]
```

Sign the raw digest under tag `postfiat.account.governance-relay-fee.v1` with context ASCII `postfiat.account.everyday.v1/` followed by payer epoch U(8).

**Checks.** Reject duplicate (slot, predecessor, epoch, root) before checking signatures, including repeats within the block. Require all three conditions at admission, support and listing.

- The switch is enabled.
- The action is legal under [private payments §5.5](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/pq-private-payments-v4-pfsh04.md#55-reformed-emergency-exit-freeze), including the duration, renewal and cooldown rules.
- At least ⌈5n/6⌉ distinct members approved under the registry of block signers with matching epoch and root. With six members this takes five.

At admission verify Fee v1 payer authority, signature, next spend sequence, fee including approvals and reserve. Before all checks pass, even pending submissions reserve no ID, sequence or slot. Reject failures without effect. Atomically record once, consume the payer sequence and burn the fee. Changing payer never permits replay. Require that authenticated record and matching prefix for support and effect.

**Effect.** Recording approvals leaves exits unchanged. At listing check the record against the signing registry without charging again for signatures. Apply a valid amendment at listing without waiting for unrelated switches. If the switch is off or settlement fails, leave the slot listed without effect. Keep the record through settlement at the closing height + 1. Prune it at the end of that block. Require fresh approvals from closing height + 2.

*Why.* Members can leave office while a proposal waits. Recording the signed intent shows who approved what. Checking the registry again prevents the old committee from freezing exits for the new one.

#### Three encoding examples

Use BLK-5’s `demo` chain and SHA3-384. Keys and signatures are synthetic. In hex, `11×48` repeats byte 11 forty-eight times. Substitute strings with quotes.

**Batch ID.** Encode this record in order. Field widths follow the intent above. For each place repeat its indicated signature byte 4,627 times.

```plain
slot=7 previous=11×48 kind=5 asset=22×48 action=1 blocks=60 epoch=1 root=33×48
count=5 places=0,1,2,3,4 signature_bytes=01,02,03,04,05
```

Base64-encode all 23364 bytes. BLK-5 step 2 hashes 31309 bytes including the tag. The ID is `9e81fa5f7d3bff6b493acdff2f15ea2b4da199e3d71173c040c26aa60f8ea10b41d6e2d4e21c254fed496f8870979ab0`.

**Payer.** Use that record and ID with `height=90` and these terms.

```plain
payer="pf"+hex(55×32) epoch=3 sequence=8 fee=100000 scheme=ML-DSA-87 public_key_hex=hex(66×2592)
```

The 36708 input bytes give digest `2109fc0b994c410e5d4561bb59b502d88690ba9526ce14ebe514291552b31ef5cc27a9adcbb01a2c7e627034af7246ee`. The message and separate context in hex follow.

```plain
706f7374666961742e6163636f756e742e676f7665726e616e63652d72656c61792d6665652e7631002109fc0b994c410e5d4561bb59b502d88690ba9526ce14ebe514291552b31ef5cc27a9adcbb01a2c7e627034af7246ee
706f7374666961742e6163636f756e742e65766572796461792e76312f0000000000000003
```

**Amendment.** List at 91 with recording ID `44×48`. Hash these 170 bytes under `postfiat.cobalt.amendment.v2` to obtain `bc1cedd924d02a446d981005ea94b96567eb895794a5ceaca909da5f8d864b1f3fe90e72ab251c9f0b1190dd3e5fde4d`.

```plain
0464656d6f00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000002000000000000000711111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111105000000000000005a444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444
```
