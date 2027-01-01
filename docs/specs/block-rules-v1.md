# What a block holds: shared rules of FastPay, Cobalt, private payments and the bridge

**Which entries go together?** A proposer can put a payment certificate and an End word in a transparent block. A private payment needs a separate shielded block.

**How much fits?** FastPay opens with 2,000,000 bytes and 4,096 signature units. Stop before the first eligible entry that would exceed either budget or a separate cap.

**Who signs the next block?** Voters check the committee authorized for each height. The outgoing committee signs the handover. Its successor signs the next block.

**What is missing today**

- The joined proposer and voter checks still need implementation.
- FastPay needs matching state vectors before validators may approve a start.
- The combined cost of a full block remains unmeasured.

FastPay calls a signed statement a *word* and a member’s index a *place*.

This page covers BLK-1, BLK-2, BLK-3 and BLK-8. [Chain state and start decisions](chain-state-v1.md) covers BLK-4 through BLK-7.

For the entries themselves, read the following texts.

| For | Read first |
| --- | --- |
| Orders, votes, epochs and binary objects | [FastPay §§3–8 and Appendix A](fastpay-v2.md#3-orders-and-coins) |
| Amendments, timing and start | [Cobalt §§5–7 and Appendix A](cobalt-v2.md#5-from-a-proposal-to-a-rule) |
| Older and newer private pools (PFSH03 and PFSH04) | [Private payments §§5, 7](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/pq-private-payments-v4-pfsh04.md) and [Fee v1](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/fee-schedule-v1.md) |
| Cross-chain actions and evidence | Bridge specification, especially Appendix A (not yet published) |

## Who signs

A **committee** consists of the validators whose votes count for a block. During a FastPay **epoch** the same committee signs every block. A **quorum** is the number of distinct members needed for a decision. The votes in BLK-3 make a block **final**. For n members the FastPay quorum q is floor(2n/3) + 1.

The **candidate** is the proposed next committee. A **candidacy** lasts from the opening of the epoch or a change of candidate until the next change or handover. A returning candidate starts a fresh candidacy. A **roster** here is the list of members’ bridge keys. A **bridge checkpoint** is a signed statement about a final block for a reader on the other chain.

A **Ready word** says a candidate member has the full ledger and can take over. It binds a price quote and two block IDs (the opening of this candidacy and the first qualifying final height e under FPAY-24). A quorum of Ready words fixes the candidate and begins closing. An **End word** is a running member’s signed statement that all certificates it carried out in this epoch now stand in blocks. A **handover** is the final block signed by the old committee.

A **start attempt** is the block at the height approved for opening FastPay. It **lapses** if the checks there fail. The block still stands and FastPay stays off. Cobalt changes rules by **amendments**. F is the successful FastPay opening height. C is the handover height that starts Cobalt. The closing height is where End reaches quorum. A switch enables or disables a rule.

Times are in milliseconds. X is the block time. Cobalt lists amendments through time Z.

## BLK-1. Kinds of block

A **certificate** is an owner’s signed order with a quorum of payment votes. A **batch** is a group submitted together. A bridge **piece** carries part or all of the evidence for an upload in an ordinary transaction. A bridge action batch has its own kind of block.

The proposer chooses one row. At the scheduled start height or the handover height the proposer must choose the corresponding empty row. Validators reject any other kind at that height. Execute entries in the order shown.

| Block | Entries in execution order |
| --- | --- |
| Transparent | Ready and End, then certificates of the running epoch, then ordinary transactions including bridge pieces |
| Governance | One governance batch alone |
| Shielded | One shielded batch alone. An atomic private payment group fills its own block |
| Bridge | One bridge action batch alone |
| Start attempt | No transactions, certificates or words |
| Handover at closing height + 1 | No transactions, certificates or words |

*Why.* Each validator must know which entries can supply inputs to later ones. In a transparent block a payment may spend a coin created by an earlier certificate. A private group succeeds or fails as a whole. Giving it a block of its own keeps an unrelated payment from changing its starting balances halfway through.

## BLK-2. Limits on bytes and work

From F the epoch settings fix two limits. Governance supplies these settings, through Cobalt from C. Initially `max_bytes` is 2,000,000 bytes and `max_work` is 4,096 signature units. They apply to every kind of block and replace the earlier entry, byte and signature limits.

For Cobalt votes require the [Appendix B floors](cobalt-v2.md#appendix-b-settings-and-switches) for 255 members. Before enabling any configuration, validators check that the largest certificate for that committee fits an empty block under **both** limits. If a route exists or the configuration creates one, make the same check at that time for the largest bridge piece including its outer signatures. A route identifies the crossing between the two chains. Refuse a configuration that fails either check.

**Bytes.** Count every byte of each binary certificate and word. Include the signer’s **place**, its index starting at zero in the committee ordered by member ID. For other entries add their lengths in the compact canonical JSON used for the batch ID. Count Base64 as written. For governance count the whole batch with approvals. For a private group add the compact JSON lengths of the actions alone. Leave out the wrapper, array brackets and separators between actions.

**Work.** Count each signature once. Include the guard (a second signature by the account root key), witnesses (signers attesting a fact) and relayers. Outer signatures authorize the transaction. Embedded votes authorize its contents. A possession proof shows control of a public key and counts separately. The table calls the outer signature cost *outer units*. For a private action, a is its signature cost and s is 1 for a Shield into a pool or 0 otherwise.

| Work | Shared signature units | Separate limits |
| --- | --- | --- |
| ML-DSA-65 or ML-DSA-87 | 1 | |
| SLH-DSA | 128 | |
| Other signature | 1 | |
| Ordinary transactions, Ready, End, certificates, governance and embedded quorums | Sum by kind, including owner and every vote | |
| First of several bridge pieces | outer units + q | |
| Middle piece | outer units | |
| Last piece | outer units plus one aggregate per evidence part | Completion limits below |
| Single piece | outer units + q plus one aggregate per evidence part | Same completion limits |
| Bridge checkpoint signature submitted | outer units + 128 | Charge for verifying the SLH-DSA signature separately from the outer fees |
| PFSH03 action | a = s + 2 | Private limits below |
| PFSH04 action | a = s plus custody signature count | Same private limits |
| Orchard, SP1, private proofs | 0 for proofs | [Fee v1](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/fee-schedule-v1.md) proof units 4,000 total, 3,000 discretionary, 250 per private proof, four private proofs initially |
| Block consensus and the mandatory fields of [COB-17](cobalt-v2.md#5-from-a-proposal-to-a-rule) | 0 | Outside both limits |

Across all routes, last and single pieces together allow at most two attempts, one completion and 4,000 possession proofs per block. The private pools together allow 4 proofs, 640,000 archive bytes and 1,024 verification units at launch. Count 240 + 5a verification units per private action.

[FPAY-22](fastpay-v2.md#5-from-the-certificate-into-a-block) puts certificates and ordinary transactions in one queue. While the epoch is open, a later certificate cannot pass an eligible ordinary transaction in selection. Only during closing do all queued certificates take priority. Execution order still follows BLK-1.

Stop before the first eligible entry that would exceed any limit. Keep its place for a later proposal. Validators refuse a block that exceeds even one limit.

Before raising the four-proof limit require sufficient epoch block limits and Fee v1 caps for the maximum group already in force. The conditions of [PFSH04 §7.2](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/pq-private-payments-v4-pfsh04.md#72-transport-and-dos-posture) also apply.

*Why.* Bytes bound what peers fetch. Units bound signature checks. Short proofs can still be costly, so proof work has separate caps. Completion limits bound simultaneous finishes. Archive limits bound retained private data. Mandatory fields must fit the transport even when entries fill a block. Otherwise a due amendment could stop the chain.

For 255 members q = 171. A single piece with two outer SLH-DSA signatures and two aggregates uses 256 + 171 + 2 = 429 shared units even at the possession limit.

## BLK-3. Header and votes

The header describes the block. The body holds the entries. A root is the digest of a collection.

**Bytes shared by both pages.** For a textual domain tag write its ASCII bytes and one NUL (hex 00) before the data. The exceptions `postfiat.finality.payload.v1`, `postfiat.governance.batch.v2` and `PFSH04-HEAD` have no NUL. Schema strings, scheme bytes and the single-byte tree tags in SBK1 (the keyed ledger) carry no terminator. Untagged hashes have no prefix. Pass signature contexts separately through the FIPS 204 or FIPS 205 context parameter. Never prepend them to the signing bytes.

**Consensus encoding for IDs and votes.** Write numbers as `name=value` in decimal. Write text as `name=length:value` with decimal byte length. End every field with LF. Digests are lowercase hexadecimal text. Each 48-byte digest therefore has length 96.

From the first scheduled FastPay attempt, even if it lapses, a proposer sends either the body or a [reference to it under §4.2, group B](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/mempool-and-ordering-v1.md#42-domains-block-references-and-canonical-signing-bytes). The transport must carry the largest encoded block including the mandatory Cobalt list. Before voting, fetch any missing body. Check it including the full certificates under [FPAY-10](fastpay-v2.md#43-carrying-it-out) and [FPAY-20](fastpay-v2.md#5-from-the-certificate-into-a-block). Recompute `payload_hash` even on [reproposal](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/mempool-and-ordering-v1.md#53-view-synchronization-and-reproposal). Refuse a mismatch.

Hash the top-level fields in table order using the historical positions and encodings active at that height, even in replay. Inactive fields contribute no bytes, tags or counts. Exclude local queues, private receipts and temporary results.

Widths count bytes before text encoding. U(1), U(2), U(4) and U(8) denote unsigned integers occupying that many bytes. Write binary integers most significant byte first.

| Field | Width | What it covers |
| --- | --- | --- |
| Signing domain | see below | Chain and committee signing this block |
| `height` | U(8) | Height of this block |
| `parent_block_id` | 48 | ID of the preceding block |
| `payload_hash` | 48 | Digest of the fields under `payload_hash` below, in order |
| `state_root` | 48 | After execution before FastPay stores X ([FPAY-19](fastpay-v2.md#5-from-the-certificate-into-a-block), BLK-4) |
| `bridge_exit_root` | 48 | This block's bridge settlements |
| `pftl_uniswap_receipt_root` | 48 | All PFTL Uniswap receipt hashes through this block, sorted |
| `external_lane_export_root` | 48 | This block's accepted export packets in execution order |
| `time_and_late_votes_root` | 48 | X and this block's ordered late votes |

The mandatory prefix ends at `state_root`. Append each active bridge, receipt and export root in table order. Call that combination the **base** below. The clock root is present whenever the clock is active, including before FastPay. The clock must be active by the first attempt and stays active even on lapse.

**Bridge settlements.** For `bridge_exit_root` take this block’s exits in receipt order, then deposit rejections by route binding and deposit ID, then Solana exclusions by deposit ID. A FastPay exit to an account is outside this tree. A single 48-byte leaf commitment is itself the root. Otherwise pair raw commitments left to right. Repeat an unpaired last child at each level. Digest each 96-byte pair under `postfiat.bridge_exit_tree.node.v1` until one root remains. With no leaves digest the empty string under `postfiat.bridge_exit_tree.empty.v1`.

*Why.* Earlier votes bind this order. Even swapping two roots of equal width would invalidate those votes and the next block’s parent link.

### Which committee signed

The signing domain identifies the chain and committee. It holds, in order, `domain.schema` (28 bytes, `postfiat-consensus-domain-v2`), `domain.chain_id` (1 to 64 ASCII bytes), `domain.genesis_hash` (48), `domain.protocol_version` (U(4)), `domain.committee_epoch` (U(8)) and `domain.committee_root` (48).

Through F use the old records and domain. Check the epoch separately because the old committee root omits it. After F use the signing epoch and its [Committee digest](fastpay-v2.md#appendix-a-formats) through its handover.

The ID and vote use the same header values and consensus encoding. Only the ID tag changes between ID formats. The vote also binds the ID and round, with the block labels prefixed as shown below.

**Compute the block ID**

1. Select the ID tag for this height from the rules and timeline below.
2. Write the tag as above followed by the ordered header.
3. Hash those bytes with SHA3-384. Voters reject a different ID.

**ID tags.** Before the clock use the first active root in priority order.

- Export uses `postfiat.consensus.block-id.external-lane-export-root.v1`.
- Receipt uses `postfiat.consensus.block-id.pftl-uniswap-receipt-root.v1`.
- Bridge uses `postfiat.consensus.block-id.bridge-exit-root.v1`.
- With none use `postfiat.consensus.block-id.v2`.

The clock tag is `postfiat.consensus.block-id.block-clock.v1`. The FastPay tag is `postfiat.consensus.block-id.fastpay.v2`. Validators reject votes unless the key kind matches the signer’s registration at that height. They refuse to schedule an attempt unless the root-key validator profile is active.

Here `roster_digest` commits the existing validator list and key scheme. It is distinct from the bridge roster.

| Height | ID tag | Roots | Signers | Vote identity | Next committee |
| --- | --- | --- | --- | --- | --- |
| Before clock | Priority above | Base | Legacy | Name | Absent |
| Clock through block before first attempt | Clock | Base + clock | Legacy | Name | Absent |
| First lapse until F exclusive | FastPay | Base + clock | Profile | Name | `roster_digest` |
| F | FastPay | Base + clock | Matched | Name | Epoch 1 |
| F + 1 until C exclusive | FastPay | Base + clock | Running | Former ID | Successor¹ |
| C | FastPay | Base + clock | Outgoing | Former ID | COB-21 |
| After C | FastPay | Base + clock | Running | Cobalt ID | Successor¹ |

¹ Use the running root except at handover, where the incoming root takes its place. The lapse row applies only if an attempt failed before F. There the existing rules determine the roster for the following height.

Name means the registered ASCII name. Former ID hashes that name. Cobalt ID hashes the Cobalt public key. Both use SHA3-256. Legacy validators use their registered keys. Profile means the root-key validator profile. At F the pre-opening committee must match the approved starters under FPAY-33. At F and thereafter only ML-DSA-87 block keys count.

**Keys and signature lengths**

| Kind | Tag | Public key bytes | Signature bytes | Use |
| --- | --- | ---: | ---: | --- |
| ML-DSA-65 | tag 1 (0x01) | 1,952 | 3,309 | Legacy votes only |
| ML-DSA-87 | tag 2 (0x02) | 2,592 | 4,627 | Block votes, start approvals and first start-proof signature |
| SLH-DSA-SHA2-256s | tag 3 (0x03) | 64 | 29,792 | Emergency block key before F and separate roles below |

Only validators on the emergency profile may still use an SLH-DSA-SHA2-256s block key. While registered before F they may sign block votes and approve a FastPay start decision. To start, each such member must register an ML-DSA-87 block key and prove both start keys before decision inclusion. Otherwise replace or remove the member before the start height. Without enough eligible members FastPay cannot open.

The profile council, which approves profile changes, separately uses tag 3 (0x03). The bridge key gives the second start-proof signature under that scheme. Neither role grants block votes. After F validators approve Cobalt decisions with their running block keys. From C use Cobalt for changes.

A vote ends with the scheme byte except for tag 1 (0x01), which adds nothing. BLK-5 approval messages include the tag. Start proofs use fixed signature positions without tags. Record them before the start height and never after F.

**Block ID example.** Height 11 on `demo` follows F and precedes C. Only the clock is active among optional roots. Use the FastPay tag. The 837 header bytes include the last LF. Each `96:` marks exactly 96 lowercase hex characters (48 bytes). In particular `state_root` is 48 copies of byte 0x44. All digest inputs except the computed payload hash below are synthetic.

```text
domain.schema=28:postfiat-consensus-domain-v2
domain.chain_id=4:demo
domain.genesis_hash=96:000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
domain.protocol_version=2
domain.committee_epoch=1
domain.committee_root=96:111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111
height=11
parent_block_id=96:222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222
payload_hash=96:6a4a220e5610206c8f11d50ee485fa86f5a33f3f9492abc3933c612ce5c1a7bfede7367da94ccddf5c091e8924dfe9d7
state_root=96:444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444
time_and_late_votes_root=96:555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555
```

The ID is `d43f476eeaa28d0c4e0ad606aa763917dc68074b3a1e5392b5326864363b200c59c7dde6228762a08d92f38c99e24f6f`.

### What the payload binds

From the first scheduled attempt, proposers and voters compute `payload_hash` as follows.

1. Compute the list and transaction digests described below. Assemble the fields in table order. The six digests, three single bytes and two times take 6 × 48 + 3 + 2 × 8 = 307 bytes.
2. Apply the domain tag `postfiat.fastpay.payload.v2` to the binary fields.
3. Hash the result with SHA3-384 under the [FastPay digest convention](fastpay-v2.md#appendix-a-formats).

| Field in order | Width | Value |
| --- | --- | --- |
| Next committee root | 48 | Root for the following block from the timeline, regardless of the candidate named by Ready |
| FastPay running, Cobalt running | U(1) each | After this block, 0 for no and 1 for yes. The Cobalt flag turns to 1 at the handover in [COB-21](cobalt-v2.md#7-start) |
| FastPay start result | U(1) | 0 for no attempt at this height, 1 for opened (epoch 1 begins), 2 for lapsed. See FPAY-33 |
| X, Z | U(8) each | Block time and the time through which amendments are known, in milliseconds. X is the same time the clock root covers. Z is zero before Cobalt starts |
| Ready root, End root | 48 each | Digests under `postfiat.fastpay.ready-list.v2` and `postfiat.fastpay.end-list.v2`. Each takes the count (U(1)), then for each word of that kind in block order the unsigned word body (without tag, place or signature), the member's place (U(1)) and the signature (4,627). An empty list is one zero byte. Both lists are empty in governance, shielded and bridge blocks (BLK-1) |
| Certificate contents | 48 | [Content digest](fastpay-v2.md#appendix-a-formats), also for zero pairs (including governance, shielded and bridge blocks) |
| Cobalt | 48 | 48 zero bytes before Cobalt starts. At its start use the start content digest. Thereafter digest the [amendment list](cobalt-v2.md#appendix-a-formats) under `postfiat.cobalt.amendments.v2`, including the count even for an empty list |
| Other transactions | 48 | Use the finality commitment below for the entries left after the words and certificates |

**Why sign the next root here?** A reader following headers must know whose votes can prove the next block without executing any transaction. The signed payload names that committee. A Ready word may name a candidate that never takes office.

For the [certificate contents](fastpay-v2.md#appendix-a-formats), write the count as a U(2) followed by the ordered pairs of 48-byte digests. The first digest of each pair covers the order and owner signature. The second covers the rest of the certificate. Even zero pairs have a digest.

Compute `batch_archive_payload_hash` over the other transactions alone. If there are none, use the empty batch for this height, called the heartbeat. Apply `finality_payload_commitment` as follows.

1. Form the compact JSON array `[batchHash, receipt_ids, pre_state_effects]`. The first element is the batch hash in hex. These are positional values, so the name `batchHash` adds no bytes.
2. For `receipt_ids` take only the other transactions’ `Receipt.tx_id` values in block order. Before F use the existing block pre-state effects. From F use `[]` so that neither list depends on FastPay v2 certificate votes.
3. Use the chain hash (SHA3-384 or SHA-384 as selected by `genesis.root_account_hash`) on `postfiat.finality.payload.v1` immediately followed by the JSON without a separator. Decode the resulting 96 hex digits to 48 bytes.

### Payload bytes at height 11

Take X = 165,000 and Z = 0. Keep the same committee. Both word lists are empty, so each hashes one zero byte under its own tag. The empty certificate list hashes two. The only batch is the heartbeat. Use SHA3-384 throughout.

1. Hash compact JSON `["demo",genesis,2,"heartbeat",11]` under `postfiat.mempool.heartbeat.payload.v1`. Here `genesis` is a string of 96 zeros. Hash the resulting lowercase hex followed by ASCII `:0` under `postfiat.mempool.heartbeat.batch.v1`. The batch ID is `25648c184ce88ad4747a08f89bfcc34133a9ddd1fd7839c1d942af01aefcedb10ab94d7b0bf3c1ddce2657938fb56d0d`.
2. Write `{"batch_id":ID,"transactions":[],"heartbeat_height":11}` as compact JSON with the ID as a string. Put that JSON **string** last in `["demo",genesis,2,"transparent",ID,string]`. Hash this compact array under `postfiat.batch_archive_payload.v1` to get `b32582a711ed3a2efb328cba0528c5f021fcc69d173460948f9b0974656841e61070ffdf7ebc439c59150c85916951f3`.
3. Use this hex string for `batchHash` with two empty lists above. The following 307 bytes are hex, wrapped for reading. Discard line breaks and decode before applying the payload tag.

```text
111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111
010000000000000002848800000000000000001d05c58a6156820faf8dd1c4cfb7291cfba42c7b8d6228298ee34e7051
2ee388d0b3ac73d77a35ca007584cb11e06c03452f1f4adf65c451ceea37f465082405e7321029c87c9c87cf68bc41cc
9b9fd413ec6ba7a04df11b7f4f1dd9ad869b465dc502d0684718574cbb33ae7e361299b3547bf6bdfc9cb8b88daa5c40
a3e9b2a10f1f83796dc53ed6a25e50b3e6f2550000000000000000000000000000000000000000000000000000000000
00000000000000000000000000000000000000fcf5370d9ef5e66ad39a4e2a4ce6257492ae70f8efbd181172280c03d9
5f51ff2a9e8c4b422bf62ad803987edf68450b
```

The result is `6a4a220e5610206c8f11d50ee485fa86f5a33f3f9492abc3933c612ce5c1a7bfede7367da94ccddf5c091e8924dfe9d7`, the header’s `payload_hash`.

### How to check the votes

A round is a height and an attempt number called the view.

With its block key and context `postfiat-l1-v2/consensus-vote/v2`, a voter signs these fields in order.

1. `schema` (`postfiat-consensus-vote-v2`), the signing domain, `round.height` and `round.view` (U(8) each), `phase` (`prepare` or `precommit`).
2. `block.present` (U(4), 1), `block.height` (U(8), same height), `block.block_id` (48), then the top-level table fields from `parent_block_id` on, with `block.` before each name.
3. `validator`, then the raw scheme suffix from the key table without label or trailing LF.

From F + 1 through C only `validator` uses the former ID (SHA3-256 of the registered name), while proposers and compact vote positions keep registered names. From C + 1 all three use the Cobalt ID (SHA3-256 of the Cobalt public key).

For example, name `a` gives `80084bf2fba02475726feb2cab2d8215eab14bc6bdd8bfb2c8151257032ecd8b`. A synthetic 2,592-byte key filled with byte `09` gives `85b7cdb65f4904b0ea76b80cf57c4fef73fb9bc0a62e47ed98b89e7497022c12`. Both IDs use 64 lowercase hex digits.

Only a quorum of distinct members of the signing committee voting `precommit` for the same block in the same round proves finality. A vote without a block cannot count.

### A precommit for that block

Member `a` votes in view 0. Take every line below as ASCII including the last LF, then append the raw byte for tag 2 (0x02). This gives 1161 bytes. Use the vote context above. The untagged SHA3-384 checksum for testing is `65f7a03dba1f77dce95754fbea81e890ee6b1cfc7634987d553414eded1357672f2423353e6d9ec309c8977c24d4ff53`. The member signs the bytes themselves.

```text
schema=26:postfiat-consensus-vote-v2
domain.schema=28:postfiat-consensus-domain-v2
domain.chain_id=4:demo
domain.genesis_hash=96:000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
domain.protocol_version=2
domain.committee_epoch=1
domain.committee_root=96:111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111
round.height=11
round.view=0
phase=9:precommit
block.present=1
block.height=11
block.block_id=96:d43f476eeaa28d0c4e0ad606aa763917dc68074b3a1e5392b5326864363b200c59c7dde6228762a08d92f38c99e24f6f
block.parent_block_id=96:222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222
block.payload_hash=96:6a4a220e5610206c8f11d50ee485fa86f5a33f3f9492abc3933c612ce5c1a7bfede7367da94ccddf5c091e8924dfe9d7
block.state_root=96:444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444444
block.time_and_late_votes_root=96:555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555555
validator=64:80084bf2fba02475726feb2cab2d8215eab14bc6bdd8bfb2c8151257032ecd8b
```

## A block that nearly fills the byte limit

Follow the proposer of block 9,003 on `postfiat-testnet-1`. Epoch 7 is closing. Of six members, two have already said End. The proposer has two more valid End words from different members, 70 eligible certificates and then one bridge piece. Suppose the preceding block contained no words or certificates. Cobalt is running and the amendment list is empty in both blocks.

**Choose the entries.** End goes first, so this is a transparent block. The chain ID takes 18 bytes. With its length, genesis hash and protocol version the Chain field takes 1 + 18 + 48 + 4 = 71. Add 8 for the epoch, 48 for the root, 1 for the place and 4,627 for the signature. Each End takes 4,755 bytes.

Each payment spends one coin, makes two outputs and has no memo. The [order](fastpay-v2.md#certificate-sizes) takes 251 bytes. Add 4,627 for the owner, 8 for the epoch, 48 for the root, 1 for the count and 5 × (1 + 4,627) for the votes. All six signatures use ML-DSA-87.

| What goes in | Bytes | Signature units |
| --- | ---: | ---: |
| Two Ends | 2 × 4,755 = 9,510 | 2 |
| Seventy certificates | 70 × 28,075 = 1,965,250 | 70 × 6 = 420 |
| Used | 1,974,760 | 422 |
| Limit | 2,000,000 | 4,096 |
| Left | 25,240 | 3,674 |

The next entry is a middle piece with one ML-DSA-87 outer signature. It needs one unit. Under bridge Appendix A, “Pieces”, its 393,216 bytes of chunk data alone need 524,288 Base64 characters, before the rest of the transaction. Stop here. Keep the piece in place for another proposal.

**Execute and sign.** The two words bring the tally to four, one short of q = 5. Check and execute the 70 certificates in order. The changed tally and coins change the state root. The End list takes 1 + 9,510 = 9,511 bytes. The certificate digest list takes 2 + 70 × 96 = 6,722 bytes. Both digests change. These lists are inputs to the header calculation, not another charge against the entries.

The Ready list stays empty. The signing and next committee roots stay the same. The Cobalt list digest stays the same. Use the heartbeat for the other transactions. Assume no settlements, new receipts for the cumulative receipt root or exports in either block. Those roots, where active, stay unchanged. The clock root changes with X. The payload hash and block ID change. The running committee checks the result and five matching precommits in one round make it final.

## BLK-8. Handover in three blocks

### The fifth End and the change of signers

All three following blocks carry X, Z and the mandatory Cobalt list even when empty. Allow W = 120,000 to learn a change and D = 900,000 to install it. Suppose the validators know all amendments through X − W. [COB-17](cobalt-v2.md#5-from-a-proposal-to-a-rule) allows X − W − D ≤ Z ≤ X − W. Here the proposer uses the latest allowed multiple of 15,000. Each row gives milliseconds on the same clock, with epoch 7 opening on a multiple of 15,000.

| Height | X | Earliest allowed by the two waits | Chosen Z |
| --- | ---: | ---: | ---: |
| 9,004 | 90,000,000 | 88,980,000 | 89,880,000 |
| 9,005 | 90,015,000 | 88,995,000 | 89,895,000 |
| 9,006 | 90,030,000 | 89,010,000 | 89,910,000 |

Checkpoint signatures follow block finality.

- At the closing height (9,004) the epoch 7 committee signs a block with the fifth End, old certificates and a final burn. Burning removes vouchers (tokens representing deposited assets) from circulation. Suppose the bridge checkpoint is due. After finality the same committee signs it including the burn.
- At the closing height + 1 (9,005) epoch 7 signs the handover without transactions. Its header names epoch 7 and gives epoch 8’s root for the next block. Membership changes listed here wait for epoch 9. Assume no checkpoint trigger.
- At the closing height + 2 (9,006) epoch 8 signs its first block, then the changed roster’s first bridge checkpoint.

*Why.* A committee cannot certify its own admission. The old committee signs the block that gives the next committee its authority. A reader checks that link before relying on the new committee’s signatures.

## What the checks cover

The proofs assume FastPay and Cobalt fault bounds, block agreement and connectivity. They cover models only. The joined implementation and matching vectors remain to build. Full-block cost remains unmeasured.

Paths start in `crates/`. Tests cover only the named pieces. Examples check arithmetic.

| Rule | Source | Code today | Test | Proof |
| --- | --- | --- | --- | --- |
| BLK-1 | FPAY-20, FPAY-27, private payments §7.2 | Combined selection to build | handover example | `only_handover` covers the empty handover. Batch separation is outside the model |
| BLK-2 | FPAY-20, FPAY-22, Fee v1, private payments §7.2, bridge | `node/src/account_block_budget.rs` has earlier limits. Combined limits to build | [Certificate sizes](fastpay-v2-checks.md), byte-limit example | The queue model assumes a fit test |
| BLK-3 | FPAY-33, FastPay Appendix A, COB-17, COB-21 | `ordering_fast/src/consensus_v2.rs` (`consensus_v2_block_ref_internal`, `canonical_consensus_v2_vote`), `crypto_provider/src/lib.rs` (`hash_bytes`), `types/src/compact_vote.rs`, `crypto_provider/src/signature.rs`. `mempool_dag/src/lib.rs` and `node/src/storage_commit.rs` cover the heartbeat and archive. Shared header to build | Payload, ID and vote examples, [digest pairs](fastpay-v2-checks.md) | `block_proves_votes` covers certificates only |
| BLK-8 | FPAY-27, FPAY-28, COB-17, bridge Appendix A “Pieces” | `node/src/block_clock.rs` has the clock. Joined handover to build | Both examples above | `settled_survives` covers payments. `Blocks.no_due_change_missed` covers due switches |

## Symbols

| Symbol | Meaning |
| --- | --- |
| n | Number of committee members |
| q | FastPay quorum, floor(2n/3) + 1 |
| start height | Opening height named by a FastPay start decision |
| F | Height where FastPay opens |
| C | Height of the handover where Cobalt starts |
| closing height | Height where End reaches quorum |
| candidacy height | Height where a candidacy opens |
| e | First final height at or after the candidacy height satisfying the checkpoint condition in [FPAY-24](fastpay-v2.md#6-the-epoch-and-its-end) |
| X | Block time |
| Z | Time through which the chain has listed all amendments |
| W | Time allowed to learn of a change |
| D | Waiting time allowed to install a change |
| outer units | Signature units of the transaction carrying a bridge submission |
| s | 1 for a Shield action that puts funds into a private pool, otherwise 0 |
| a | Signature units of one private action |
