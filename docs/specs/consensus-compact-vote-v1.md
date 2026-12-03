# Consensus Compact Vote Format v1

**Status:** Part A (rules A1 to A12) describes code that exists at the commit below. Part B (rules B1 to B12) is **proposed, not implemented**: no line of it runs in a validator. The vote set of Section 4 exists as types with its encoder and decoder only (`CompactVoteSet` in `crates/types/src/compact_vote.rs`; tests `golden_vote_set_bytes` and `certificate_sizes_match_the_spec` fix its bytes and the sizes of Sections 2 and 4.4).
**Locked** on 3 December 2026 at the Text Improvement Harness full gate, scored without this paragraph: 88.83/100 (GPT-6 Astra Pro 86.80, Claude Fable 5.1 89.20, GLM 5.3 90.50 over four stored runs, its third run having failed three attempts with empty answers; run group `consensus-compact-vote-v1-r1`; scored content SHA-256 `bc8d029a6b3df9ce…`; Task Node task `task_d30c2707a24a6de556dde08c4e71bb5d`). The score checks the writing, not the design. The judges' common point is open: the certificate id preimage of B9 and a test vector of Section 4 are not written out byte by byte.
**Version scope:** `postfiatl1v2` `main` at `8564eb18d`. Every cited file, line, function, type and test is read at that commit.
**Component:** consensus; networking for the frame that carries a block.
**Answers:** open items O7 and O14 of the [signatures spec](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/signatures-multischeme-v1.md) (branch `superstructure/manifests`), and four of the "Bloat" checklist items of section 3 of the [Network P0s page](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/big_milestone/pillars/12-network-p0s.md). Rules named R7, R15, R16, R18 and R22 are that spec's rules. This spec does not change that spec.
**Measured with:** `scripts/block-byte-account`, `scripts/block-byte-account-local` and `scripts/compact-vote-size-model` (Section 11).

## 1. What this spec does, and its limits

A block with one transfer is 195,549 bytes at 6 validators and 768,198 bytes at 25 when every validator's vote is kept (Section 2). 92% of it is the three vote sets and 6% the signed proposal. This spec does three things.

- **It counts every byte of a block** and says which part of the 196 KB measured in issue #356 each vote set is.
- **Part A** records how votes are written, checked and carried today.
- **Part B** proposes one compact vote shape for every vote set: the signer named by its position in the committee, a one-byte scheme tag, the signature as bytes, no public key, and the fields that all votes of a certificate share written once. It is switched on by a genesis parameter of a new chain and changes nothing on a chain without it.

Section 8 states, without choosing, the facts for two decisions the owner keeps: keeping only the quorum's votes, and keeping one certificate per block.

### 1.1 Limits, stated first

- **Sizes are of the stored record, measured on one machine.** Section 2 counts JSON records written by `main` at `8564eb18d` on local chains of 6, 16 and 25 validators, one transfer per block, every vote kept, and one block of the live chain from its archive. Bytes sent over the network per block were not measured here.
- **ML-DSA-87 sizes are arithmetic.** No ML-DSA-87 vote was made. The model replaces each ML-DSA-65 key and signature with filler of the ML-DSA-87 length (2,592 and 4,627 bytes) and counts the record again. It reproduces the three measured ML-DSA-65 blocks to the byte.
- **Part B is a design.** No validator writes, checks or sends a compact vote. Ids, hashes and signed text are described in Section 6 from reading the code, not from a run.
- **The 4 MB question is answered for one message**, the certified send of Section 8.4. Catch-up reads and the RPC routes that return blocks were not checked.
- **SLH-DSA tags are reserved, not usable.** Nothing in the tree signs or verifies SLH-DSA.

## 2. Where the bytes of a block go today

Counted with `scripts/block-byte-account` as `serde_json` writes the record (`BlockRecord`, `crates/types/src/core_chain.rs:924-929`). On the local chains the counted record is a byte-for-byte substring of the stored line of `blocks.append.jsonl`; the line adds 148 to 237 bytes of authentication wrapper. The batch's transactions are stored apart, in the batch archive, and are not in the record.

| Part | Live, block 2255, 6 validators, 5 votes per set | Local, 6, all votes | Local, 16, all votes | Local, 25, all votes |
| --- | ---: | ---: | ---: | ---: |
| Block certificate votes | 34,659 | 41,589 | 110,895 | 173,274 |
| Prepare certificate votes | 59,114 | 69,477 | 185,285 | 289,514 |
| Precommit certificate votes | 59,124 | 69,489 | 185,317 | 289,564 |
| Proposal, with its signature and key | 11,816 | 11,573 | 11,576 | 11,576 |
| Other fields of the three certificates | 3,059 | 2,573 | 3,016 | 3,421 |
| Every other header and record field | 1,096 | 848 | 849 | 849 |
| **Record** | **168,868** | **195,549** | **496,938** | **768,198** |
| Transactions, stored apart | 12,060 | 11,166 | 11,167 | 11,167 |

The live block is from the signed archive snapshot at height 2255 that `scripts/release-replay-check` replays, a copy on the work server unpacked on 2 December; no validator was contacted. The local blocks were made by `tx-latency-benchmark` with the `full` vote policy, as #356 was measured, and match #356's 196 KB, 497 KB and 768 KB.

**Shares of #356's 196 KB block (6 validators):** block certificate votes 21.3%, prepare votes 35.5%, precommit votes 35.5%, proposal 5.9%, everything else 1.7%.

**One vote of each kind** (local chain, 6 validators):

| Field | Block certificate vote | Prepare or precommit vote |
| --- | ---: | ---: |
| Signature, 3,309 bytes as hexadecimal | 6,636 | 6,636 |
| Public key, 1,952 bytes as hexadecimal | not carried | 3,923 |
| Domain: schema, chain, genesis hash, protocol, epoch, committee root | — | 348 |
| Round and phase | — | 35 or 37 |
| Block reference: height, id, parent, payload hash, state root | — | 459 |
| Vote id, registry root | 222 | — |
| Validator name, signer name, algorithm, accept, schema | 64 | 110 |
| Keys of nested objects, braces, commas | 7 | 66 |
| **Vote** | **6,929** | **11,577 or 11,579** |

**Where 30 KB per validator goes.** From 6 to 25 validators the record grows by 572,649 bytes, 30,139 per validator: 6,931 for a block certificate vote, 11,581 for a prepare vote, 11,583 for a precommit vote and 45 for the validator's name in the three certificates' validator lists. The Network P0s page counted the two consensus v2 votes (about 23 KB) and could not place the rest. The rest is the third vote set, the block certificate, which leaves out the key and so is smaller.

## 3. Rules

`n` is the number of validators in the committee, `q = floor(2n/3) + 1` the quorum (`bft_quorum_threshold`), `k` the number of votes in one certificate, and `S` the signature length of a scheme: 3,309 for ML-DSA-65, 4,627 for ML-DSA-87.

### 3.1 Part A: the code today

| # | Rule | Where |
| --- | --- | --- |
| A1 | **A block carries three vote sets and a signed proposal.** `BlockHeader.certificate` (a `BlockCertificate`) and `BlockHeader.consensus_v2_commit`, whose `ConsensusV2Commit` holds `proposal`, `prepare_qc`, `precommit_qc`, and after a view change `timeout_certificate` and `prior_qcs`. | `crates/types/src/core_chain.rs:916-919`; `crates/types/src/consensus_v2_types.rs:154-166` |
| A2 | **A block certificate vote leaves the key out.** `BlockCertificateVote.public_key_hex` is skipped when empty and both writers leave it empty. The check takes the key from the registry record, requires the vote's `algorithm_id` to equal the record's, refuses a carried key that differs, recomputes `vote_id` from the signed message and verifies. | `core_chain.rs:869-879`; writers `crates/node/src/consensus_artifacts.rs:370-412`, `crates/node/src/block_finality.rs:2991-2998`; check `verify_block_certificate_vote_for_evidence`, `consensus_artifacts.rs:819-890` |
| A3 | **A block certificate binds its committee by root.** `BlockCertificate.registry_root` is the hash of each validator's name, algorithm and key in the certificate's validator order; every vote repeats it. | `core_chain.rs:882-888`; `validator_registry_root`, `crates/node/src/storage_commit.rs:555-573` |
| A4 | **A consensus v2 vote carries the key.** `ConsensusV2Signature` has `algorithm_id`, `signer`, `public_key_hex` and `signature_hex`. The shape check requires `ML-DSA-65` and a 1,952-byte key; the check requires the carried key to equal the committee member's key. | `consensus_v2_types.rs:70-75`; `validate_signature_shape` and `verify_signature`, `crates/ordering_fast/src/consensus_v2.rs:1280-1329` |
| A5 | **Each v2 vote repeats what its certificate already holds.** A quorum certificate holds `domain`, `round`, `phase` and `block` once, and each vote holds them again; the check refuses a vote whose target differs from the certificate's. | `consensus_v2_types.rs:95-120`; `verify_consensus_v2_qc`, `consensus_v2.rs:653-693` |
| A6 | **A certificate needs `q` votes, not `n`.** A v2 certificate is refused below `q` votes or with signers out of committee order; a block certificate is refused below `q` or above `n` votes. | `consensus_v2.rs:664-686`; `consensus_artifacts.rs:755-766` |
| A7 | **What a vote signs has no key and no signature in it.** A v2 vote signs `canonical_consensus_v2_vote(vote, false)`: schema, domain, round, phase, block and the validator's name. A block certificate vote signs `block_certificate_vote_message`: chain, genesis, registry root, the header's fields, receipt ids, fast payment effects, the validator's name and `accept`. | `consensus_v2_vote_signing_bytes`, `consensus_v2.rs:463-466, 1397-1409`; `consensus_artifacts.rs:1415-1450` |
| A8 | **Certificate ids hash every vote whole.** The v2 certificate id hashes the canonical votes with all four signature fields (`append_signature`); so does the timeout certificate id. The block certificate id hashes the JSON of the votes. | `consensus_v2_qc_id`, `consensus_v2.rs:1331-1350`; `consensus_v2_tc_id`, `:1352-1373`; `append_signature`, `:1505-1510`; `block_certificate_id`, `consensus_artifacts.rs:1661` |
| A9 | **On a consensus v2 chain no certificate id is in the block hash.** The block hash is the proposal's block id. Before v2 activation it hashes the block certificate id. | `crates/node/src/storage_commit.rs:2432, 2440`; `block_hash`, `consensus_artifacts.rs:76` |
| A10 | **Keys and signatures are hexadecimal text in JSON, everywhere.** The block log and the transactional store keep JSON records; validators exchange JSON lines. | `crates/storage/src/transactional.rs:1049-1052`; `write_json_line`, `crates/node/src/transport_protocol.rs:762-777` |
| A11 | **A scheme is named by text only.** `SignatureScheme` has four members, `ML-DSA-65`, `ML-DSA-87`, `SLH-DSA-SHA2-256s`, `SLH-DSA-SHAKE-256s`, named by `algorithm_id()`; there is no byte tag. | `crates/crypto_provider/src/signature.rs:56-88` |
| A12 | **A block's certificates travel in one frame with its batch.** The certified send puts the batch and the certificate file (`BlockCertificateFile`: block certificate, v2 commit, fast payment effects, block time, late votes) as two JSON strings into one `TransportBatchEnvelope`, one JSON line, refused above 4,194,304 bytes. | `crates/node/src/transport_cli.rs:186-197`; `crates/node/src/node_types.rs:4354-4381`; `crates/node/src/transport_runtime.rs:560-595`; `MAX_NODE_TRANSPORT_FRAME_BYTES`, `crates/node/src/lib.rs:308` |

### 3.2 Part B: the new chain (proposed, not implemented)

| # | Rule |
| --- | --- |
| B1 | **One vote shape.** A vote is a record of three things: the signer's position in the committee list, a one-byte scheme tag (Section 4.1) and the signature as bytes. Block certificate votes, prepare and precommit votes, timeout votes and the proposal's signature all use it. No vote carries a public key, a name, a vote id or a registry root. |
| B2 | **The committee list is the certificate's.** Positions index the certificate's `validators` list, which is in text order today in all three sets. The vote set repeats the committee root the certificate binds (`registry_root` for the block certificate, `domain.committee_root` for v2) and the list's length; a vote set whose root or length differs from its certificate's is refused. |
| B3 | **The key is looked up, as A2 does today.** The verifier takes the signer's key from the registry record at the position's name. |
| B4 | **The tag must match the registry.** A vote whose tag differs from the scheme of the signer's registry record is refused, as A2 refuses a differing `algorithm_id`. On the new chain the committee root covers each member's scheme (R18), so the tag is bound by the root and by the certificate id (B9). |
| B5 | **Shared fields are written once.** Domain, round, phase and block reference stay in the certificate as today and are not repeated per vote. The verifier rebuilds each vote's signed text from them and the signer's name (B7). |
| B6 | **One canonical encoding.** A vote set has exactly the bytes of Section 4.2. Positions strictly increase. Every refusal of Section 4.3 applies before any signature is checked. |
| B7 | **Signed text does not change.** Each vote signs the same bytes as under A7, with the name read from the position. |
| B8 | **The JSON carries the vote set as one field.** `votes` becomes `vote_set`, the vote set in standard base64 with padding (RFC 4648, Section 4). A timeout certificate adds `vote_high_qcs`, one entry per vote in vote set order, because each timeout vote signs its own high certificate. The proposal's `signature` object becomes `signature_set`, a vote set of one vote. |
| B9 | **Ids hash the vote set.** A certificate id hashes the certificate's own fields, as A8 does, with the vote set's bytes in place of the votes, under a new domain string. The block certificate's vote ids are not stored; they are derived from the signed message, as the check already does. |
| B10 | **The switch is a genesis parameter.** `compact_vote_activation_height`, absent by default, skipped from the genesis JSON when absent, positive when present, and allowed only with consensus v2 active at or before it. A new chain sets it to 1. |
| B11 | **Absent, nothing changes.** With the parameter absent every byte, id, hash and root is as today: the genesis JSON and hash, every record, certificate id, block hash and state root. `a_chain_without_the_block_clock_makes_the_bytes_it_made_before` (`crates/node/src/block_format_golden_tests.rs:382`) keeps passing unchanged, and `scripts/release-replay-check` replays the live chain unchanged. This is R22's rule applied to votes. |
| B12 | **SLH-DSA tags are reserved.** The two SLH-DSA tags decode, so a later validator scheme needs no new format (O10), and B4 refuses them while no registry record names an SLH-DSA scheme. |

### 3.3 Rule-to-evidence table

| Rule | Function | Test | Lean |
| --- | --- | --- | --- |
| A2 | `verify_block_certificate_vote_for_evidence` | none names the empty-key path; covered by every block replay | not modelled |
| A4, A5, A6 | `verify_consensus_v2_qc`, `verify_signature` | `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer`, `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary` (`crates/ordering_fast/src/consensus_v2/tests.rs:338, 481`) | `verifyQC` (`formal/lean/consensus-v2/ConsensusV2/StateMachine.lean:80-89`); signatures not modelled |
| A8, A9 | `consensus_v2_qc_id`, `block_certificate_id`, `block_hash` | `a_chain_without_the_block_clock_makes_the_bytes_it_made_before` fixes QC and TC ids, certificate votes and ids | certificate ids are free numbers in the model |
| A12 | `write_json_line`, `read_transport_line_detailed` | none for a block near the cap | not modelled |
| B1 to B12 | proposed | proposed | Section 9 |

## 4. The vote set, byte by byte

### 4.1 Scheme tags

| Tag | Scheme (`SignatureScheme`) | Signature bytes | State |
| --- | --- | ---: | --- |
| `0x00` | none | — | refused |
| `0x01` | `ML-DSA-65` (`MlDsa65`) | 3,309 | usable |
| `0x02` | `ML-DSA-87` (`MlDsa87`) | 4,627 | usable |
| `0x03` | `SLH-DSA-SHA2-256s` (`SlhDsaSha2_256s`) | 29,792 | reserved (B12) |
| `0x04` | `SLH-DSA-SHAKE-256s` (`SlhDsaShake256s`) | 29,792 | reserved (B12) |
| `0x05` to `0xFF` | unassigned | — | refused |

Lengths are `SignatureScheme::signature_len`. Each fits a two-byte length.

### 4.2 Layout

Integers are unsigned and big-endian.

| Offset | Bytes | Field | Rule |
| ---: | ---: | --- | --- |
| 0 | 1 | version | `0x01` |
| 1 | 1 | kind | `0x01` block certificate, `0x02` prepare, `0x03` precommit, `0x04` timeout certificate, `0x05` proposal signature |
| 2 | 48 | committee root | the 96 hexadecimal characters of B2's root, as bytes |
| 50 | 2 | committee size `n` | 1 to 1,024 |
| 52 | 2 | vote count `k` | 1 to `n`; exactly 1 for kind `0x05` |
| 54 | — | `k` vote records | |

Each vote record:

| Offset | Bytes | Field | Rule |
| ---: | ---: | --- | --- |
| 0 | 2 | signer position | below `n`; above the previous record's |
| 2 | 1 | scheme tag | Section 4.1 |
| 3 | 2 | signature length `L` | equal to the tag's length |
| 5 | `L` | signature | |

A vote set is `54 + k·(5 + S)` bytes for one scheme: 3,314 bytes a vote on ML-DSA-65 and 4,632 on ML-DSA-87.

### 4.3 Refusals

A decoder refuses, before any signature check: fewer than 54 bytes; a version other than `0x01`; an unknown kind; a committee size of 0 or above 1,024; a vote count of 0, above `n`, or other than 1 for a proposal signature; a position at or above `n`; a position not above the one before, which refuses a duplicate signer; tag `0x00` or `0x05` and above; a length that differs from the tag's; fewer bytes than a record announces; any byte after the last record. Exactly one byte string decodes to a given vote set, and encoding it again gives the same bytes.

### 4.4 Sizes of one vote set

| Votes | ML-DSA-65 | ML-DSA-87 |
| ---: | ---: | ---: |
| 6 | 19,938 | 27,846 |
| 16 | 53,078 | 74,166 |
| 25 | 82,904 | 115,854 |
| 5 (`q` at 6) | 16,624 | 23,214 |
| 11 (`q` at 16) | 36,508 | 51,006 |
| 17 (`q` at 25) | 56,392 | 78,798 |

## 5. Encoding options

Three options, each counted as a whole record at 6, 16 and 25 validators with every vote kept:

- **(a) today:** A2 and A4 as they are.
- **(b) JSON, no key, base64 signature:** the same JSON objects, the v2 votes without `public_key_hex`, every signature in base64 instead of hexadecimal.
- **(c) binary vote set in one field:** Section 4, carried as B8 says.

| Scheme | Validators | (a) today | (b) | (c) | (c) against (a) |
| --- | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 6 | 195,549 | 102,623 | 88,667 | −54.7% |
| ML-DSA-65 | 16 | 496,938 | 259,352 | 221,677 | −55.4% |
| ML-DSA-65 | 25 | 768,198 | 400,418 | 341,386 | −55.6% |
| ML-DSA-87 | 6 | 262,273 | 136,063 | 122,055 | −53.5% |
| ML-DSA-87 | 16 | 668,342 | 345,592 | 307,781 | −53.9% |
| ML-DSA-87 | 25 | 1,033,814 | 534,178 | 474,938 | −54.1% |

Per vote, on the 6-validator chain:

| Vote | (a) ML-DSA-65 | (a) ML-DSA-87 | (b) ML-DSA-65 | (b) ML-DSA-87 | (c) ML-DSA-65 | (c) ML-DSA-87 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Block certificate vote | 6,929 | 9,565 | 4,723 | 6,483 | 3,314 binary, about 4,419 in base64 | 4,632 binary, about 6,176 in base64 |
| Prepare or precommit vote | 11,577 | 15,493 | 5,447 | 7,207 | the same | the same |

**Recommendation: (c).**

- It is the smallest: 88,667 bytes at 6 validators and 341,386 at 25 on ML-DSA-65, 10% to 15% below (b) on both schemes. On ML-DSA-87 it is below today's ML-DSA-65 block at every count.
- (b) changes the same ids as (c) (A8 hashes the key and the signature text) and still repeats about 950 bytes of schema, domain, round and block reference in every v2 vote.
- What (c) costs: one encoder and decoder, a base64 field that a person cannot read without a tool, and certificate ids over bytes (B9). Signed text does not change (B7).
- Storage and the wire carry JSON text (A10), so the vote set pays base64's third. If records ever become binary, (c) is carried as raw bytes and drops another quarter; (b) cannot.
- It names the scheme in every vote, which O14 and the page's validator-fallback proposal ask for.

## 6. What the format changes in ids, hashes and signed text

| Item | Today | With the parameter set | Where |
| --- | --- | --- | --- |
| What a vote signs | A7 | unchanged (B7) | `consensus_v2.rs:463-466, 1397-1409`; `consensus_artifacts.rs:1415` |
| v2 certificate id, timeout certificate id | hash of the votes with their four signature fields | hash over the vote set (B9) | `consensus_v2.rs:1331-1373, 1505-1510` |
| Ids that quote a certificate id | `valid_qc` and `timeout_certificate_id` in a proposal's signed text; `high_qc` in a timeout vote's signed text; `locked_qc` and `high_qc` in the safety state; the stored certificate's file name | same fields, new values | `consensus_v2.rs:1375-1395, 1411-1425`; `consensus_v2_types.rs:171-189`; `crates/node/src/consensus_v2_store.rs:314` |
| Block certificate id | hash of the votes' JSON | hash over the vote set (B9) | `consensus_artifacts.rs:1661` |
| Block certificate vote id | stored | derived, not stored, as the check already derives it | `consensus_artifacts.rs:868` |
| Block hash | proposal block id on a v2 chain | unchanged | `storage_commit.rs:2432` |
| Proposal id | hash of the proposal's signed text | unchanged | `consensus_v2_proposal_id`, `consensus_v2.rs:475-482` |
| State root, receipt ids, genesis hash | — | unchanged; the genesis hash changes only on the chain that sets the parameter | `crates/execution/src/tx_hashing.rs:55-58` |
| SP1 guest input | `BlockRecord` with JSON votes | `pfusdc-egress` and `pft-lane-export`, which check precommit certificates through `verify_pftl_finality_segment_v1`, must decode the vote set; their program ids change | `crates/pfusdc_proofs/src/lib.rs:224, 330-371` |

## 7. The switch

The parameter follows `block_clock_activation_height` (#371): an optional genesis field skipped when absent, so every existing genesis file and hash is unchanged (`crates/types/src/core_chain.rs:410-416`, with its checks at `:578-591`). At heights below it, or when it is absent, every writer and checker of Part A runs as today. At and above it, writers emit vote sets and checkers accept only vote sets. The live chain does not set it. Two checks show that nothing changed: the golden digest of B11, and `scripts/release-replay-check` on the live chain's history.

## 8. Decisions for the owner

Facts only. Sizes are format (c), record bytes, from `scripts/compact-vote-size-model`.

### 8.1 Quorum-only votes in a certificate

- **The checks already accept `q` votes** (A6), and so does the Lean model: `verifyQC` asks for at least `quorum` votes in strictly ascending order (`formal/lean/consensus-v2/ConsensusV2/StateMachine.lean:80-89`). The safety theorems use quorum intersection only.
- **The live chain already stores fewer than `n` votes.** Of its 2,255 blocks in the archive, 401 carry 5, 5 and 5 votes (block, prepare, precommit), 1,788 carry 5, 5 and 6, and 66 carry 6 in each. The benchmark's `full` vote policy keeps every vote, and a certified round refuses fewer than `n` votes unless `quorum_early_full_propagation` or `allow_peer_failures` is set (`crates/node/src/transport_runtime.rs:5180-5190`).
- **Readers of the votes beyond the quorum:**
  - attendance under the block clock: `counted_in_certificate` (`crates/node/src/block_clock.rs:86-106`) counts a validator present when its vote is in any of the three sets; `block_attendance` (`:1201`, row at `:1289`) reports it, the late-vote pool skips it (`:818`), and a validator does not sign its own attendance vote for such a block (`:912`);
  - the uptime metric v2, which credits `precommit_certificate`, `prepare_certificate` and `block_certificate` (`crates/node/src/validator_uptime.rs:41-45`);
  - counters: `block_certificate_vote_count` and the recent-window counts in the status report (`crates/node/src/lifecycle_queries.rs:1992-2016`), `certificate_vote_count` in RPC answers (`crates/node/src/rpc_cli.rs:5363, 5440`), `vote_count` in round reports (`transport_runtime.rs:5204`; `block_finality.rs:4370`).
- **What changes for them:** a validator whose vote is in no set is not "in certificate" and needs a late vote (`LateBlockVote`, `crates/types/src/block_clock_types.rs:53-60`) in a later block to count as present. A late vote carries a name, an algorithm and a 6,618-character signature, so the bytes move to later blocks for each such validator. The counters report smaller numbers; none of them decides validity.

### 8.2 One certificate per block

| Set | What it proves | Code that relies on it | Lean |
| --- | --- | --- | --- |
| Block certificate | Votes over `block_certificate_vote_message` (A7): the only signed value over `receipt_ids` and the fast payment effects (`crates/pft_lane_proofs/src/lib.rs:26-27` notes the v2 block id does not cover the receipt ids) | `verify_block_certificate_evidence` (`consensus_artifacts.rs:724`), called on apply (`block_finality.rs:3816`), snapshot import (`crates/node/src/batch_snapshot.rs:1657`) and replay (`crates/node/src/block_replay_wallet.rs:291`); attendance and uptime (8.1); the block hash before v2 activation (A9) | not modelled |
| Prepare certificate | The proposal was locked: "the only evidence that can update a lock" (`consensus_v2_types.rs:27-28`) | `verify_consensus_v2_commit` requires it (`consensus_v2.rs:1068-1120`) | `verifyCommit` requires it (`StateMachine.lean:434-459`); `precommit_qc_implies_prepare_qc` (`Safety.lean:450`) |
| Precommit certificate | Commit authority | `consensus_v2_commit_from_precommit_qc` (`consensus_v2.rs:1051`); the SP1 finality check of ancestry blocks reads it alone (`crates/pfusdc_proofs/src/lib.rs:353-357`) | `bft_commit_agreement` (`Safety.lean:539`), `verifyCommit_implies_commitFromPrecommitQC` (`:553`) |

### 8.3 Bytes saved

| Scheme | `n` | `q` | (c), all votes | (c), quorum only | (c), no block certificate | (c), precommit only | (c), quorum and precommit only |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 6 | 5 | 88,667 | 75,419 | 61,712 | 33,950 | 29,534 |
| ML-DSA-65 | 16 | 11 | 221,677 | 155,401 | 150,387 | 78,289 | 56,197 |
| ML-DSA-65 | 25 | 17 | 341,386 | 235,342 | 230,193 | 118,192 | 82,844 |
| ML-DSA-87 | 6 | 5 | 122,055 | 103,527 | 84,556 | 46,250 | 40,074 |
| ML-DSA-87 | 16 | 11 | 307,781 | 215,141 | 208,375 | 108,161 | 77,281 |
| ML-DSA-87 | 25 | 17 | 474,938 | 326,714 | 319,813 | 163,880 | 114,472 |

"Precommit only" keeps the proposal and the precommit certificate and drops the block and prepare certificates. The page's proposed budget, a one-transfer block under 250 KB at 16 validators on the new formats, is not met by (c) alone on ML-DSA-87 (307,781 bytes); each cut in this table meets it (215,141 bytes or fewer).

### 8.4 The 4 MB message

- **A block's certificates must fit one message with its batch** (A12). The sender checks the batch and the certificate file against 4,194,304 bytes each (`transport_cli.rs:1822-1830`) and the line writer and reader check the whole frame (`transport_protocol.rs:654-700, 762-775`).
- **The batch is capped apart:** `DEFAULT_MAX_BLOCK_BYTES` 2,000,000 (`crates/node/src/validator_loop.rs:96`), configurable to `MAX_VALIDATOR_LOOP_BLOCK_BYTES` 3,000,000 (`:99`). The certificates, the fast payment effects and the late votes are outside that cap.
- **First validator count at which the certificates, a full batch and 16 KiB for the envelope pass 4,194,304 bytes** (no view change, no fast payment effects; the envelope's ML-DSA-65 authentication is about 10.5 KB of hexadecimal today):

| Scheme | Batch | (a) all votes | (a) quorum | (b) all votes | (b) quorum | (c) all votes | (c) quorum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 2,000,000 | 72 | 107 | 137 | 204 | 164 | 243 |
| ML-DSA-65 | 3,000,000 | 39 | 57 | 74 | 110 | 88 | 131 |
| ML-DSA-87 | 2,000,000 | 53 | 78 | 103 | 153 | 117 | 174 |
| ML-DSA-87 | 3,000,000 | 29 | 42 | 56 | 83 | 63 | 93 |

- **Two things move these counts down.** A view change adds a timeout certificate of up to `n` more votes (live block 1941 carries one of 56,250 bytes). Fast payment effects ride in the same frame: live block 1941 carries 1,713,362 bytes of them, which is why the largest live record is 1,938,606 bytes.

### 8.5 How this lines up with the signatures spec

| Rule there | Here |
| --- | --- |
| R7: each consensus vote carries the signer's key and signature | true today for v2 votes (A4); B1 and B3 drop the key on the new chain |
| R15: the signed text names the scheme | not for votes today (A7) nor under B7; open item C8 |
| R16: one verification function takes the scheme | B4's tag maps to one `SignatureScheme`, the argument R16's function takes |
| R18: validators sign with one scheme; the committee root covers each member's scheme | B4 relies on it; today's v2 committee root does not (C6) |
| R22: with one scheme allowed nothing changes | B11 applies the same rule to the vote format |
| O7 and O14 | answered by Sections 4 and 5 |

## 9. Proofs

| Package | Models votes or certificates | Touched by Part B |
| --- | --- | --- |
| `formal/lean/consensus-v2` | Yes: `Vote` (round, phase, block, validator), `QC` with a vote list and a free certificate id, `TimeoutVote`, `TimeoutCertificate`, `Commit`, `Committee` (`ConsensusV2/Types.lean:262-340`). Signatures are not modelled (`Types.lean:4-6`). | No. Keys, signatures, schemes, encodings and id hashing are not modelled. The checks it models (at least `quorum` votes, signers strictly ascending, members of the committee, each vote on the certificate's target) are kept: ascending positions are ascending names because the list is in text order, and a target written once cannot differ per vote. |
| `formal/lean/fastpay-v3` | Fast payment certificates, not block votes | No |
| `formal/lean/bridge-finality` | The Solidity receipt verifier; the SP1 proof is an abstract predicate | No. A guest's input format changes; the contract does not |
| `formal/lean/navcoin-vault`, `formal/lean/PFSH02` | No | No |

Block certificates and attendance are not modelled: no file under `formal/` names them.

## 10. Open items

| # | Item | Whose decision |
| --- | --- | --- |
| C1 | Quorum-only votes (8.1). | owner |
| C2 | One certificate per block, and which (8.2). | owner |
| C3 | The proposal's `signature_set` and the timeout certificate's `vote_high_qcs` change two more JSON shapes (B8). Whether the proposal keeps today's object until a later version. | engineering |
| C4 | Late votes keep their hexadecimal signature (`LateBlockVote`). The same vote record would cut each from about 6.8 KB to about 4.6 KB in base64. | engineering |
| C5 | The fast payment effects in the certificate file have no cap of their own in the frame (8.4). | engineering |
| C6 | The v2 committee root does not cover the scheme today (`consensus_v2.rs:83-89` hashes names and keys only); B4 relies on R18. | engineering, with R18 |
| C7 | The SP1 guests that read a precommit certificate need the decoder and new program ids (Section 6). | engineering |
| C8 | R15 asks that the signed text name the scheme. A vote's signed text does not (A7), and B7 keeps it unchanged; the scheme is bound through the registry and the certificate id (B4, B9). Putting the tag into the signed text would change A7 on the new chain. | engineering, with R15 |

## 11. How to check this spec

```bash
# Section 2: one block of a store, and local chains made as #356 made them
scripts/block-byte-account PATH/TO/postfiat-wan-devnet-2-h2255-20261202T135331Z --height 2255
scripts/block-byte-account-local --bin target/release/postfiat-node --validators 6
scripts/block-byte-account-local --bin target/release/postfiat-node --validators 16
scripts/block-byte-account-local --bin target/release/postfiat-node --validators 25
python3 -m pytest -q python/tests/test_block_byte_account.py

# Sections 4.4, 5 and 8: the model, from the three local stores; its first lines
# repeat each measured size to show the model reproduces it
scripts/compact-vote-size-model WORK6/validator-0 WORK16/validator-0 WORK25/validator-0

# B11 today: the golden bytes of a chain without the block clock
cargo test -p postfiat-node --lib a_chain_without_the_block_clock_makes_the_bytes_it_made_before
```
