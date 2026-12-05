# Consensus Compact Vote Format v1

**Status:** Part A (rules A1 to A12) describes code that exists at the commit below. Part B (rules B1 to B18) is **proposed, not implemented**: no line of it runs in a validator. The vote set of Section 4 exists as types with its encoder and decoder only (`CompactVoteSet` in `crates/types/src/compact_vote.rs`; tests `golden_vote_set_bytes` and `certificate_sizes_match_the_spec` fix its bytes, the sizes of Section 4.4 and the prepare row of Section 2; they run in the repository's GitHub checks).
**Locked** on 3 December 2026 at the Text Improvement Harness full gate, scored without this paragraph: 88.83/100 (GPT-6 Astra Pro 86.80, Claude Fable 5.1 89.20, GLM 5.3 90.50 over four stored runs, its third run having failed three attempts with empty answers; run group `consensus-compact-vote-v1-r1`; scored content SHA-256 `bc8d029a6b3df9ce…`; Task Node task `task_d30c2707a24a6de556dde08c4e71bb5d`). The score checks the writing, not the design. The judges' common point, that the certificate id preimage of B9 and a test vector of Section 4 were not written out byte by byte, is answered by Sections 4.5 and 4.6. A fact-check and two code reads of 3 December led to the corrections listed in Section 12 (Changes after review); the corrected text was not scored again.
**Version scope:** `postfiatl1v2` `main` at `8564eb18d`. Every cited file, line, function, type and test is read at that commit, except `crates/types/src/compact_vote.rs` and its tests, which this change adds and which are cited as this branch holds them.
**Component:** consensus; networking for the frame that carries a block.
**Answers:** open items O7 and O14 of the [signatures spec](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/signatures-multischeme-v1.md) (branch `superstructure/manifests`), and four of the "Bloat" checklist items of section 3 of the [Network P0s page](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/big_milestone/pillars/12-network-p0s.md). Rules named R7, R10, R15, R16, R18 and R22 are that spec's rules. This spec does not change that spec.
**Measured with:** `scripts/block-byte-account` and `scripts/block-byte-account-local`. **Computed with:** `scripts/compact-vote-size-model` (Section 11).

## 1. What this spec does, and its limits

A block with one transfer is 195,549 bytes at 6 validators and 768,198 bytes at 25 when every validator's vote is kept (Section 2). At 6 validators, 92% of it is the three vote sets and 6% the signed proposal. This spec does three things.

- **It counts every byte of a block** and says which part of the 196 KB measured in issue #356 each vote set is.
- **Part A** records how votes are written, checked and carried today.
- **Part B** proposes one compact vote shape for every vote set: the signer named by its position in the committee, a one-byte scheme tag, the signature as bytes, no public key, and the fields that all votes of a certificate share written once. It is switched on by a genesis parameter of a new chain and changes nothing on a chain without it.

Section 8 states, without choosing, the facts for two decisions the owner keeps: keeping only the quorum's votes, and keeping one certificate per block.

### 1.1 Limits, stated first

- **Sizes are of the stored record, measured on one machine.** Section 2 counts JSON records written by `main` at `8564eb18d` on local chains of 6, 16 and 25 validators, one transfer per block, every vote kept, and one block of the live chain from its archive. Bytes sent over the network per block were not measured here.
- **ML-DSA-87 sizes are arithmetic.** No ML-DSA-87 vote was made. The model replaces each ML-DSA-65 key and signature with filler of the ML-DSA-87 length (2,592 and 4,627 bytes) and counts the record again. It reproduces the three measured ML-DSA-65 blocks to the byte.
- **Part B is a design.** No validator writes, checks or sends a compact vote. Ids, hashes and signed text are described in Section 6 from reading the code, not from a run. The id vectors of Section 4.6 were computed from this text, not by the node.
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

**Where 30 KB per validator goes.** From 6 to 25 validators the record grows by 572,649 bytes, 30,139.4 per added validator on average: 6,930.8 in block certificate votes, 11,580.9 in prepare votes, 11,582.9 in precommit votes, 44.6 in the three certificates' other fields (mostly the validator's name in their validator lists) and 0.2 elsewhere. These are averages over the 19 added validators, not the size of one vote: they include the 25-validator chain's longer chain id and two-digit names. The Network P0s page counted the two consensus v2 votes (about 23 KB) and could not place the rest. The rest is the third vote set, the block certificate, which leaves out the key and so is smaller.

## 3. Rules

`n` is the number of validators in the committee, `q = floor(2n/3) + 1` the quorum (`bft_quorum_threshold`), `k` the number of votes in one certificate, and `S` the signature length of a scheme: 3,309 for ML-DSA-65, 4,627 for ML-DSA-87.

### 3.1 Part A: the code today

| # | Rule | Where |
| --- | --- | --- |
| A1 | **A block carries three vote sets and a signed proposal.** `BlockHeader.certificate` (a `BlockCertificate`) and `BlockHeader.consensus_v2_commit`, whose `ConsensusV2Commit` holds `proposal`, `prepare_qc`, `precommit_qc`, and after a view change `timeout_certificate` and `prior_qcs`. | `crates/types/src/core_chain.rs:916-919`; `crates/types/src/consensus_v2_types.rs:154-166` |
| A2 | **A block certificate vote leaves the key out.** `BlockCertificateVote.public_key_hex` is skipped when empty and both writers leave it empty. The check takes the key from the registry record, requires the vote's `algorithm_id` to equal the record's, refuses a carried key that differs, recomputes `vote_id` from the signed message and verifies with ML-DSA-65, whatever `algorithm_id` says. | `core_chain.rs:869-879`; writers `crates/node/src/consensus_artifacts.rs:370-412`, `crates/node/src/block_finality.rs:2991-2998`; check `verify_block_certificate_vote_for_evidence`, `consensus_artifacts.rs:819-890` (verify at `:877`) |
| A3 | **A block certificate binds its committee by root.** `BlockCertificate.registry_root` is the hash of each validator's name, algorithm and key in the certificate's validator order; every vote repeats it. An empty root is still accepted on legacy blocks (`certificate_registry_root_or_legacy`). | `core_chain.rs:882-888`; `validator_registry_root`, `crates/node/src/storage_commit.rs:555-573`; `consensus_artifacts.rs:1181-1198` |
| A4 | **A consensus v2 vote carries the key.** `ConsensusV2Signature` has `algorithm_id`, `signer`, `public_key_hex` and `signature_hex`. The shape check requires `ML-DSA-65` and a 1,952-byte key; the check requires the carried key to equal the committee member's key and verifies with ML-DSA-65. | `consensus_v2_types.rs:70-75`; `validate_signature_shape` and `verify_signature`, `crates/ordering_fast/src/consensus_v2.rs:1280-1329` |
| A5 | **Each v2 vote repeats what its certificate already holds.** A quorum certificate holds `domain`, `round`, `phase` and `block` once, and each vote holds them again; the check refuses a vote whose target differs from the certificate's. | `consensus_v2_types.rs:95-120`; `verify_consensus_v2_qc`, `consensus_v2.rs:653-693` |
| A6 | **A certificate needs `q` votes, not `n`.** A v2 certificate is refused below `q` votes or with signers not in strictly ascending name order, which is committee order; a block certificate is refused below `q` or above `n` votes. | `consensus_v2.rs:664-686`; `consensus_artifacts.rs:755-766` |
| A7 | **What a vote signs has no key and no signature in it.** A v2 vote signs `canonical_consensus_v2_vote(vote, false)`: schema, domain, round, phase, block and the validator's name. A timeout vote signs `canonical_consensus_v2_timeout_vote(vote, false)`: schema, domain, round, phase, its high certificate reference `high_qc` (with that certificate's id) and the name. A proposal signs `canonical_consensus_v2_proposal(proposal, false)`: schema, domain, round, block, `valid_qc` (with a certificate id) and `timeout_certificate_id` when present, and `proposer`. A block certificate vote signs `block_certificate_vote_message`: chain, genesis, registry root, the header's fields, receipt ids, fast payment effects, the validator's name and `accept`. Each kind is signed under its own context string. | `consensus_v2_vote_signing_bytes`, `consensus_v2.rs:463-473, 1375-1426`; contexts `:19-21`; `consensus_artifacts.rs:1415-1450`; `BLOCK_CERTIFICATE_SIGNATURE_CONTEXT`, `crates/crypto_provider/src/lib.rs:29` |
| A8 | **Certificate ids hash every vote whole.** The v2 certificate id hashes the canonical votes with all four signature fields (`append_signature`); so does the timeout certificate id. The block certificate id hashes the JSON of the votes. | `consensus_v2_qc_id`, `consensus_v2.rs:1331-1350`; `consensus_v2_tc_id`, `:1352-1373`; `append_signature`, `:1505-1510`; `block_certificate_id`, `consensus_artifacts.rs:1661` |
| A9 | **On a consensus v2 chain no certificate id is in the block hash.** The block hash is the proposal's block id. Before v2 activation it hashes the block certificate id. | `crates/node/src/storage_commit.rs:2432, 2440`; `block_hash`, `consensus_artifacts.rs:76` |
| A10 | **Keys and signatures are hexadecimal text in JSON, everywhere a consensus vote is stored or sent.** The block log and the transactional store keep JSON records; validators exchange JSON lines. | `crates/storage/src/transactional.rs:1049-1052`; `write_json_line`, `crates/node/src/transport_protocol.rs:762-777` |
| A11 | **A scheme is named by text only.** `SignatureScheme` has four members, `ML-DSA-65`, `ML-DSA-87`, `SLH-DSA-SHA2-256s`, `SLH-DSA-SHAKE-256s`, named by `algorithm_id()`; there is no byte tag on the wire. | `crates/crypto_provider/src/signature.rs:56-88` |
| A12 | **A block's certificates travel in one frame with its batch.** The certified send puts the batch and the certificate file (`BlockCertificateFile`: block certificate, v2 commit, fast payment effects, block time, late votes) as two JSON strings into one `TransportBatchEnvelope`, one JSON line, refused above 4,194,304 bytes. | `crates/node/src/transport_cli.rs:186-197`; `crates/node/src/node_types.rs:4354-4381`; `crates/node/src/transport_runtime.rs:560-595`; `MAX_NODE_TRANSPORT_FRAME_BYTES`, `crates/node/src/lib.rs:308` |

### 3.2 Part B: the new chain (proposed, not implemented)

| # | Rule |
| --- | --- |
| B1 | **One vote shape.** A vote in a vote set is a record of three things: the signer's position in the committee list (B2), a one-byte scheme tag (Section 4.1) and the signature as bytes. Five vote sets use it, each with its own kind byte (B15): the block certificate's votes, the prepare and precommit certificates' votes, the timeout certificate's votes and the proposal's signature. No vote in a set carries a public key, a name, a vote id or a registry root. A certificate has this shape wherever it is stored or sent; a vote sent alone keeps today's shape (B13). |
| B2 | **The committee list is the verifier's.** Positions index the verifier's own committee list for the certificate's height, the list its expected root is computed from (B14). For a block certificate that is the active set at that height (`active_validator_ids` over `validator_set_state_for_block`, `crates/node/src/consensus_artifacts.rs:1105-1133`); for consensus v2 it is `ConsensusV2ValidatorSet::validator_ids()` of the committee at that height, however the caller builds it: a running validator takes the committee of the block after its tip (`live_consensus_v2_context`, `crates/node/src/consensus_v2_store.rs:28`), replay builds it for each block it replays (`verify_blocks_from_store`, `crates/node/src/block_replay_wallet.rs:346-358`) and snapshot import for the checkpoint block (`verify_finalized_checkpoint`, `crates/node/src/batch_snapshot.rs:1650-1669`). The vote set repeats the root the certificate binds (`registry_root` for the block certificate, `domain.committee_root` for v2 certificates and the proposal) and the list's length. That root must equal the root the verifier computes from its own list, as today (`certificate_registry_root`, `consensus_artifacts.rs:1200-1213`; `validate_domain_and_committee` with the domain check, `crates/ordering_fast/src/consensus_v2.rs:659, 1171-1180`). A vote set is refused when its 48 root bytes differ from that root's 96 lowercase hexadecimal characters decoded, or when `n` differs from the length of the verifier's list. A vote set certificate always carries a root: the empty legacy root of A3 has no 48-byte form and is refused. |
| B3 | **The key and the scheme are looked up.** The verifier reads the signer's name from its own list at the position (B2) and takes the key and the scheme from that name's committee record under the root, as A2 takes the key from the registry today. It verifies through the scheme-taking `verify` of `crates/crypto_provider/src/signature.rs` (R16), with the context string and signed text of the slot (B15). |
| B4 | **The scheme comes from the record; the tag must match it.** The verifier never takes the scheme from the tag. A vote whose tag differs from the scheme of the signer's committee record is refused before its signature is checked, as A2 refuses a differing `algorithm_id`. A set holds different tags only where the signers' records name different schemes; under R18, one scheme for all validators, every tag of a set is equal. The block certificate's root covers each record's scheme (A3); the v2 committee root does not (C6). Until C6 is closed every committee record names ML-DSA-65, as `validate_validator_registry` (`crates/node/src/storage_commit.rs:452`) and the SP1 guests' `consensus_committee` (`crates/pfusdc_proofs/src/lib.rs:373-396`) require today: closing C6 is a precondition for any validator on another scheme, the ML-DSA-87 of R10 and R18 included. The certificate id covers every tag (B9). |
| B5 | **Shared fields are written once.** Domain, round, phase and block reference stay in the certificate as today and are not repeated per vote. The verifier rebuilds each vote's signed text from them, the signer's name and the vote schema (B7). |
| B6 | **One canonical encoding.** A vote set has exactly the bytes of Section 4.2. Positions strictly increase. Every refusal of Section 4.3 and of B2, B4 and B14 to B18 applies before any signature is checked. |
| B7 | **Signed text keeps its fields.** Each vote signs the same fields as under A7, with the name read from the verifier's list at the position. A rebuilt prepare or precommit vote signs the schema `CONSENSUS_V2_VOTE_SCHEMA` (`postfiat-consensus-vote-v2`) and a rebuilt timeout vote `CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA` (`postfiat-consensus-timeout-vote-v2`), the values every such vote carries today (`crates/types/src/consensus_v2_types.rs:3, 5`) and the only ones the shape checks accept (`validate_vote_shape` and `validate_timeout_vote_shape`, `consensus_v2.rs:1213, 1227`). A block certificate vote's message has no vote schema: it starts with a message version chosen by the block's own fields, as today (`block_certificate_vote_message`). A compact block certificate vote signs `accept = true`, the only value the check accepts today (`consensus_artifacts.rs:827`). For block certificate, prepare and precommit votes the signed bytes do not change. A timeout vote and a proposal quote certificate ids in what they sign (A7); on the new chain they quote the ids of B9, so their signed bytes change with those ids. |
| B8 | **The JSON carries the vote set as one field.** `votes` becomes `vote_set`, the vote set in standard base64 with padding (RFC 4648, Section 4). A decoder accepts only the text this encoding gives for the vote set's bytes: padding present, unused bits zero, the standard alphabet, no whitespace or line break. Any other text is refused, as `CompactVoteSet::from_base64` already does (`crates/types/src/compact_vote.rs:354-362`). A timeout certificate adds `vote_high_qcs` (B17). The proposal's `signature` object becomes `signature_set`, a vote set of one vote (B18). |
| B9 | **Ids hash the vote set.** The quorum certificate id, the timeout certificate id and the block certificate id each hash a preimage that Section 4.6 writes out byte by byte, under a new domain string, with the vote set's raw bytes in a length-prefixed field. The kind byte, the committee root and every position, tag and signature are inside the vote set and so under the id; `validators` and `quorum` are hashed as today, and so is the timeout certificate's `vote_high_qcs`. The block certificate's vote ids are not stored; they are derived from the signed message, as the check already does. The Rust id functions arrive with the wiring and must reproduce the vectors of Section 4.6. |
| B10 | **The switch is a genesis parameter.** `compact_vote_activation_height`, absent by default, skipped from the genesis JSON when absent, positive when present, and allowed only with consensus v2 active at or before it. A new chain sets it to 1. Every writer, checker and reader picks the format by the height of the block it writes, checks or reads (Section 7). |
| B11 | **Absent, nothing changes.** With the parameter absent every byte, id, hash and root is as today: the genesis JSON and hash, every record, certificate id, block hash and state root. `a_chain_without_the_block_clock_makes_the_bytes_it_made_before` (`crates/node/src/block_format_golden_tests.rs:382`) keeps passing unchanged, and `scripts/release-replay-check` replays the live chain unchanged. This is R22's rule applied to votes. |
| B12 | **SLH-DSA tags are reserved.** The two SLH-DSA tags decode, so a later validator scheme needs no new format (O10). Their signatures have one length, 29,792 bytes, so the bytes alone do not tell the two apart: only B4 binds the tag. B4 refuses both while no committee record names an SLH-DSA scheme, and none may before C6 is closed. |
| B13 | **What changes and what stays.** On the new chain the five vote sets of B1 replace today's votes in every copy of a certificate or proposal, stored or sent. Votes sent alone, late votes and the older block timeout vote keep today's shape. Section 3.4 lists each type with the reason. |
| B14 | **The committee list, and a carried list.** The verifier's committee list for a height holds each name once, in byte order of the UTF-8 names. Today `ConsensusV2ValidatorSet::try_new` puts the v2 committee in that order (`crates/ordering_fast/src/consensus_v2.rs:64-81`), and `validate_active_validator_ids` refuses an active set in any other order (`crates/node/src/consensus_artifacts.rs:1155-1175`). A certificate that keeps its `validators` list (the block, quorum and timeout certificates all do) is refused unless the list equals the verifier's list and `quorum` equals `q` for that list. Today these checks are in `verify_consensus_v2_qc` (`consensus_v2.rs:664-669`), `verify_consensus_v2_timeout_certificate` (`:817-822`), `verify_block_certificate_evidence` (`consensus_artifacts.rs:739-754`), `verify_external_block_certificate_timed` (`:491-505`) and `verify_preverified_external_block_certificate_timed` (`:642-656`), the other branch of the same apply call (`crates/node/src/storage_commit.rs:2358-2376`); Part B keeps them. |
| B15 | **The kind byte is the slot's.** A vote set's kind must equal the slot it sits in: `0x01` in a block certificate; `0x02` in a quorum certificate whose `phase` is `prepare` and `0x03` where it is `precommit`; `0x04` in a timeout certificate; `0x05` in a proposal's `signature_set`. Any other kind is refused. The context string and the signed text are chosen by the slot, never by the byte. |
| B16 | **A certificate needs `q` votes.** A vote set of kind `0x01` to `0x04` with fewer than `q` votes is refused, `q` being the quorum of the verifier's committee. Today the same minimum is applied by the checks of B14 (`consensus_v2.rs:666`, `:819`; `consensus_artifacts.rs:755-757`, `:499`, `:650`) and by the writers `certify_consensus_v2_votes` (`consensus_v2.rs:629`) and `certify_consensus_v2_timeouts` (`:734`). On the new chain every path that stores a vote set, or forwards it to another validator, first applies this rule with B6, B14 and B15. Keeping only the quorum's votes stays the owner's decision C1; this rule sets only the minimum. |
| B17 | **The timeout certificate's high certificates.** `vote_high_qcs` has exactly `k` entries; entry `i` belongs to vote record `i`. Each entry is the high certificate reference that signer's timeout vote signed: a `ConsensusV2QcRef` object (`certificate_id`, `round`, `phase`, `block`; `crates/types/src/consensus_v2_types.rs:61-67`) or `null` where the vote carried none. A list of another length is refused. The verifier rebuilds each timeout vote's signed text with its entry, and the readers that take each vote's `high_qc` today (Section 8.1) read the entry. The timeout certificate id hashes every entry (B9). |
| B18 | **The proposal's signature set.** A proposal's `signature_set` is a kind `0x05` set whose one position indexes the committee list of the proposal's height (B2). The validator at that position must equal `proposal.proposer`, and `proposal.proposer` must be the leader for the proposal's view (`leader_for_view`, as `verify_consensus_v2_proposal` checks today, `consensus_v2.rs:510-517`). The set's root must equal `proposal.domain.committee_root` and its `n` the committee's size. `proposal.proposer` stays in the signed text. A set that breaks any of these is refused. The proposal id does not hash the signature (`consensus_v2_proposal_id`, `consensus_v2.rs:475-482`), so these checks alone tie the signature to the proposer. |

### 3.3 Rule-to-evidence table

| Rule | Function | Test | Lean |
| --- | --- | --- | --- |
| A2 | `verify_block_certificate_vote_for_evidence` | `split_block_votes_reconstruct_certificate` (`crates/node/src/tests/consensus_history.rs:1268`) asserts the key is left empty (`:1351, :1376, :1535`); no test refuses a differing carried key | not modelled |
| A4, A5, A6 | `verify_consensus_v2_qc`, `verify_signature` | A4: no test (O9 of the signatures spec). A5: `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer` (`crates/ordering_fast/src/consensus_v2/tests.rs:338`), a wrong domain and a wrong phase. A6: `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary` (`:481`) refuses fewer than `q` votes and a duplicate at certification (`:779-803`); no test of an out-of-order carried certificate | `verifyQC` (`formal/lean/consensus-v2/ConsensusV2/StateMachine.lean:80-89`); signatures not modelled |
| A8, A9 | `consensus_v2_qc_id`, `block_certificate_id`, `block_hash` | `a_chain_without_the_block_clock_makes_the_bytes_it_made_before` fixes QC and TC ids, certificate votes and ids | certificate ids are free numbers in the model |
| A12 | `write_json_line`, `read_transport_line_detailed` | none for a block near the cap | not modelled |
| Section 4 | `CompactVoteSet::encode`, `decode`, `from_base64` | `golden_vote_set_bytes`, `certificate_sizes_match_the_spec`, `refusals_checked_on_values_also_hold_on_bytes`, `slh_dsa_tags_decode_with_their_length`, `a_set_with_mixed_tags_round_trips`, `the_largest_committee_decodes`, `non_canonical_base64_is_refused` and the refusal tests before them (`crates/types/src/compact_vote/tests.rs`) | not modelled |
| B1 to B18 | proposed | proposed | Section 9 |

### 3.4 What Part B changes, type by type (B13)

| Type | Where it is today | On the new chain | Why |
| --- | --- | --- | --- |
| `BlockCertificate` | block header; certificate file (`BlockCertificateFile`) | `votes` becomes `vote_set`, kind `0x01` | the block's vote sets are what Part B shrinks |
| `ConsensusV2QuorumCertificate` | the commit's `prepare_qc`, `precommit_qc` and `prior_qcs`; stored certificate files (`crates/node/src/consensus_v2_store.rs:314`); a precommit vote request (`TransportConsensusV2VoteRequest.prepare_qc`, `crates/node/src/transport_cli.rs:361-368`); timeout vote and certificate files (`consensus_v2_high_qc`, `consensus_v2_high_qcs`, `crates/node/src/node_types.rs:4396-4442`) | `votes` becomes `vote_set`, kind `0x02` or `0x03` | one type keeps one shape: its id (B9) is computed over the vote set, and signed text quotes that id |
| `ConsensusV2TimeoutCertificate` | the commit; a vote request; a timeout certificate file (`consensus_v2_certificate`) | `votes` becomes `vote_set` (kind `0x04`) and `vote_high_qcs` | as above |
| `ConsensusV2Proposal` | the commit; a vote request; the proposal response (`TransportBlockProposalResponseEnvelope.consensus_v2_proposal`, `transport_cli.rs:282-292`, and the payload built from it, `transport_block_proposal_response_payload`, `crates/node/src/transport_protocol.rs:621-637`) | `signature` becomes `signature_set` (kind `0x05`) | as above; B18 |
| `ConsensusV2Vote` and `ConsensusV2TimeoutVote` sent alone | a vote response (`TransportBlockVoteResponse.consensus_v2_vote`, `transport_cli.rs:405-422`); a timeout vote file (`BlockTimeoutVoteFile.consensus_v2_vote`) | unchanged | a vote sent alone has no certificate list to index and is not stored in a block; the validator that builds the certificate turns its name into a position |
| `BlockCertificateVote` sent alone | a block vote file (`BlockVoteFile`, `node_types.rs:4292-4305`, written at `crates/node/src/block_finality.rs:2982-3000`) | unchanged | as above |
| `BlockTimeoutVote`, `BlockTimeoutCertificate` | timeout vote and certificate files sent between validators (`node_types.rs:4384-4422`). On a consensus v2 chain the view change still signs one beside the v2 timeout vote (`create_block_timeout_vote`, `block_finality.rs:3296`, called by `send_timeout_vote`, `crates/node/src/validator_loop.rs:2192`) | unchanged | not stored in a block: a block keeps only the v2 timeout certificate (A1) |
| `LateBlockVote` | later blocks' `late_votes`; the certificate file | unchanged | a single attendance vote over its own message, not part of a certificate; C4 |

## 4. The vote set, byte by byte

### 4.1 Scheme tags

| Tag | Scheme (`SignatureScheme`) | Signature bytes | State |
| --- | --- | ---: | --- |
| `0x00` | none | — | refused |
| `0x01` | `ML-DSA-65` (`MlDsa65`) | 3,309 | decodes; accepted when the signer's record names it (B4) |
| `0x02` | `ML-DSA-87` (`MlDsa87`) | 4,627 | decodes; accepted when the signer's record names it (B4) |
| `0x03` | `SLH-DSA-SHA2-256s` (`SlhDsaSha2_256s`) | 29,792 | decodes; reserved (B12) |
| `0x04` | `SLH-DSA-SHAKE-256s` (`SlhDsaShake256s`) | 29,792 | decodes; reserved (B12) |
| `0x05` to `0xFF` | unassigned | — | refused |

Lengths are `SignatureScheme::signature_len`. Each fits a two-byte length.

### 4.2 Layout

Integers are unsigned and big-endian.

| Offset | Bytes | Field | Rule |
| ---: | ---: | --- | --- |
| 0 | 1 | version | `0x01` |
| 1 | 1 | kind | `0x01` block certificate, `0x02` prepare, `0x03` precommit, `0x04` timeout certificate, `0x05` proposal signature |
| 2 | 48 | committee root | the 96 lowercase hexadecimal characters of B2's root, decoded to 48 bytes |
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

A decoder refuses, before any signature check: fewer than 54 bytes; a version other than `0x01`; an unknown kind; a committee size of 0 or above 1,024; a vote count of 0, above `n`, or other than 1 for a proposal signature; a position at or above `n`; a position not above the one before, which refuses a duplicate signer; tag `0x00` or `0x05` and above; a length that differs from the tag's; an input that ends before `k` records, or inside a record; any byte after the last record. Only the verdict is fixed: a decoder may check in any order, so which refusal it reports for an input that breaks two rules is not part of the format. Exactly one byte string decodes to a given vote set value, and encoding it again gives the same bytes. For a certificate this holds only with B2, B4, B14 and B15, which fix the root, the positions, the tags and the kind.

### 4.4 Sizes of one vote set

| Votes | ML-DSA-65 | ML-DSA-87 |
| ---: | ---: | ---: |
| 6 | 19,938 | 27,846 |
| 16 | 53,078 | 74,166 |
| 25 | 82,904 | 115,854 |
| 5 (`q` at 6) | 16,624 | 23,214 |
| 11 (`q` at 16) | 36,508 | 51,006 |
| 17 (`q` at 25) | 56,392 | 78,798 |

**1,024 is a decoding bound, not a committee size the frame can carry.** A full set at `n = k = 1,024` is 3,393,590 bytes on ML-DSA-65 (4,524,788 in base64, 1.08 times the 4,194,304-byte frame), 4,743,222 on ML-DSA-87 (6,324,296, 1.51 times) and 30,512,182 on SLH-DSA (40,682,912, 9.70 times). The largest set whose base64 alone fits the frame has 949, 679 and 105 votes, before any batch or other certificate. The committee size a block can carry is the smaller figure of Section 8.4.

### 4.5 A worked vote set

The vote set that `golden_vote_set_bytes` (`crates/types/src/compact_vote/tests.rs`) fixes: kind `0x02`, the committee root the 48 bytes `0x00` to `0x2f` in order, `n = 4`, votes at positions 0, 1 and 3, each ML-DSA-65 (tag `0x01`) with a 3,309-byte signature whose byte `i` is `(position + i) mod 256`.

| Part | Offset | Bytes, hexadecimal |
| --- | ---: | --- |
| Version, kind | 0 | `0102` |
| Committee root | 2 | `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f` |
| `n`, `k` | 50 | `0004` `0003` |
| First record's head | 54 | `0000010ced` |
| Second record's head | 3,368 | `0001010ced` |
| Third record's head | 6,682 | `0003010ced` |

The vote set is 9,996 bytes, with SHA-256 `33413232b7051de363f088cc13035948d2b6216413fa822578914d0d6327d1ef`. An encoder written from Sections 4.1 to 4.3 alone gives the same bytes.

### 4.6 Certificate ids (rule B9)

Each id is `hash_hex(domain, preimage)`: SHA3-384 over the domain string's bytes, one zero byte and the preimage, written as 96 lowercase hexadecimal characters (`crates/crypto_provider/src/lib.rs:234-244`). Every certificate id uses this hash today. The new domain strings are ASCII:

| Id | Domain string on the new chain | Today's |
| --- | --- | --- |
| Quorum certificate (prepare, precommit) | `postfiat.consensus.qc-id.compact-vote.v1` | `postfiat.consensus.qc-id.v2` |
| Timeout certificate | `postfiat.consensus.tc-id.compact-vote.v1` | `postfiat.consensus.tc-id.v2` |
| Block certificate | `postfiat.block_certificate.compact-vote.v1` | `postfiat.block_certificate.local.v3` and `.v4`, and `.local.v2` for a legacy empty root (`consensus_artifacts.rs:1713`), which B2 refuses on the new chain |

**Field encodings**, as `crates/ordering_fast/src/lib.rs:2081-2103` writes them today and `hash_canonical` (`:2024-2028`) hashes them:

- a text field (`append_str_field`): the label, `=`, the value's length in bytes as decimal digits, `:`, the value's bytes, a newline (`0x0a`);
- a number field (`append_u64_field`, also used for `u32` and `usize` values): the label, `=`, the value as decimal digits, a newline;
- the vote set field, new: a text field labelled `vote_set` whose value is the vote set's raw bytes: `vote_set=`, the byte length in decimal, `:`, the bytes, a newline. Not base64 text, not a JSON array.

**Quorum certificate id.** The preimage is, in order:

1. the domain, as `append_consensus_v2_domain` writes it (`consensus_v2.rs:1428-1435`): text `domain.schema`, text `domain.chain_id`, text `domain.genesis_hash`, number `domain.protocol_version`, number `domain.committee_epoch`, text `domain.committee_root`;
2. the round (`append_round`): number `round.height`, number `round.view`;
3. the phase (`append_phase`): text `phase`, `prepare` or `precommit`;
4. the block (`append_optional_block`): number `block.present`, 0 or 1; when 1, number `block.height`, text `block.block_id`, text `block.parent_block_id`, text `block.payload_hash`, text `block.state_root`, then a text `block.<name>` for each optional root present, in the order `bridge_exit_root`, `pftl_uniswap_receipt_root`, `external_lane_export_root`, `time_and_late_votes_root`;
5. number `validator_count`, then a text `validator` for each name of `validators`, in list order;
6. number `quorum`;
7. the vote set field.

Steps 1 to 6 are today's `consensus_v2_qc_id` (`consensus_v2.rs:1335-1344`). Step 7 replaces its `vote_count` and the votes' canonical text (`:1345-1348`).

**Timeout certificate id.** Steps 1 to 3 as above; 4. the certificate's `high_qc` as `append_optional_qc_ref` writes it (`consensus_v2.rs:1480-1492`): number `qc.present`, 0 or 1; when 1, text `qc.certificate_id`, the round, the phase, and the block as `append_block` writes it, without `block.present`; 5 and 6 as above; 7. number `vote_high_qc_count`, equal to `k`, then each entry of `vote_high_qcs` in order, written as in step 4; 8. the vote set field. Steps 1 to 6 are today's `consensus_v2_tc_id` (`:1358-1367`).

**Block certificate id.** The preimage is the bytes `serde_json::to_vec` writes for the nested tuple `((chain_id, genesis_hash, protocol_version, registry_root), (height, view, parent_hash, proposer, batch_kind, batch_id, state_root, receipt_ids, fastpay_pre_state_effects), (validators, quorum))`, immediately followed by the vote set field. Each field keeps the encoding today's `block_certificate_id` gives it (`consensus_artifacts.rs:1667-1691`): compact JSON arrays, strings as JSON strings, numbers in decimal, and `fastpay_pre_state_effects` as the JSON of its `Vec<FastPayVersionFenceV1>`, `[]` when empty. Against today's version 4 tuple, the leading version string and `votes` are left out and the effects are always present. `genesis_hash` is `genesis_hash(genesis)` (`crates/execution/src/tx_hashing.rs:55-58`); the other fields are the block's, as `BlockEvidence` holds them (`crates/node/src/storage_commit.rs:3458-3474`).

**Worked vectors.** Each vector's vote set is the one of Section 4.5 with byte 1 set to the kind of its slot: the committee root the 48 bytes `0x00` to `0x2f` in order, `n = 4`, votes at positions 0, 1 and 3, each tag `0x01` with a 3,309-byte signature whose byte `i` is `(position + i) mod 256`, 9,996 bytes in all. The other inputs:

- domain: schema `postfiat-consensus-domain-v2`, chain id `postfiat-compact-vote-vector`, genesis hash 96 × `a`, protocol version 1, committee epoch 1, committee root `000102…2f` (the same 48 bytes as hexadecimal);
- validators `validator-0` to `validator-3`, quorum 3; round: height 3, view 0;
- block: height 3, id 96 × `c`, parent 96 × `d`, payload hash 96 × `e`, state root 96 × `f`, no optional root.

| Id | Inputs beyond the list above | Preimage bytes |
| --- | --- | ---: |
| Quorum certificate | phase `prepare`; the block present; vote set kind `0x02` | 11,073 |
| Timeout certificate | phase `precommit`; `high_qc` the reference to the quorum certificate above (its id, round 3 and 0, phase `prepare`, the block); `vote_high_qcs` that reference, `null`, that reference; vote set kind `0x04` | 12,594 |
| Block certificate | chain id, genesis hash and protocol version as above; registry root `000102…2f`; height 3, view 0, parent hash 96 × `d`, proposer `validator-3`, batch kind `transparent`, batch id 96 × `4`, state root 96 × `f`, receipt ids one entry of 96 × `6`, no fast payment effects; vote set kind `0x01` | 10,742 |

```text
quorum certificate  1d595a73f042c9acaa1d92a4773807bc98b99335c6d4eed2493be9a1b7cc029bd4e2febd295bb14ab956a53819ca2720
timeout certificate a8b3d8df05d38bb48d335c0d757ad50dc2572747c9391df79ed18939e495d7bf42dd597e184b67bbaa958e1854b34ab7
block certificate   7bea885d5cd99fc171c204663e317d10f7d3fa2a36be4cf087a2f9d32f26ca9720b7b4b5c61ece7908c70ce7999678fa
```

The quorum certificate's preimage before the vote set's bytes is these 1,076 bytes. Every line but the last ends in a newline; the 9,996 bytes of the vote set follow `vote_set=9996:` directly, then one newline:

```text
domain.schema=28:postfiat-consensus-domain-v2
domain.chain_id=28:postfiat-compact-vote-vector
domain.genesis_hash=96:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
domain.protocol_version=1
domain.committee_epoch=1
domain.committee_root=96:000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f
round.height=3
round.view=0
phase=7:prepare
block.present=1
block.height=3
block.block_id=96:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
block.parent_block_id=96:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd
block.payload_hash=96:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee
block.state_root=96:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff
validator_count=4
validator=11:validator-0
validator=11:validator-1
validator=11:validator-2
validator=11:validator-3
quorum=3
vote_set=9996:
```

The timeout certificate's preimage has the same lines up to `round.view=0`, then `phase=9:precommit`, the `high_qc` reference (`qc.present=1`, `qc.certificate_id=96:` and the quorum certificate id above, `round.height=3`, `round.view=0`, `phase=7:prepare` and the five block lines without `block.present`), `validator_count=4`, the four `validator` lines and `quorum=3`, then `vote_high_qc_count=3`, the reference again, `qc.present=0`, the reference a third time, and `vote_set=9996:` with the bytes. The block certificate's preimage starts with the JSON `[["postfiat-compact-vote-vector","aaa…",1,"000102…2f"],[3,0,"ddd…","validator-3","transparent","444…","fff…",["666…"],[]],[["validator-0","validator-1","validator-2","validator-3"],3]]`, every elided hash 96 characters, then `vote_set=9996:` with the bytes.

The same computation reproduces today's ids of stored certificates: the two v2 certificates of `benchmarks/cobalt-adversarial-verification/e5/h924-block-certificate.json`, and the block certificate and both v2 certificates of the 12 blocks in `deployments/a666-mainnet-20260727/*/finality.responses.json`. The Rust id functions arrive with the wiring and must reproduce the three vectors.

## 5. Encoding options

Three options, each counted as a whole record at 6, 16 and 25 validators with every vote kept:

- **(a) today:** A2 and A4 as they are.
- **(b) JSON, no key, base64 signature:** the same JSON objects, the v2 votes and the proposal without `public_key_hex`, every signature in base64 instead of hexadecimal.
- **(c) binary vote set in one field:** Section 4, carried as B8 says, the proposal's under the key `signature_set`.

| Scheme | Validators | (a) today | (b) | (c) | (c) against (a) |
| --- | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 6 | 195,549 | 102,623 | 88,671 | −54.7% |
| ML-DSA-65 | 16 | 496,938 | 259,352 | 221,681 | −55.4% |
| ML-DSA-65 | 25 | 768,198 | 400,418 | 341,390 | −55.6% |
| ML-DSA-87 | 6 | 262,273 | 136,063 | 122,059 | −53.5% |
| ML-DSA-87 | 16 | 668,342 | 345,592 | 307,785 | −53.9% |
| ML-DSA-87 | 25 | 1,033,814 | 534,178 | 474,942 | −54.1% |

Per vote, on the 6-validator chain:

| Vote | (a) ML-DSA-65 | (a) ML-DSA-87 | (b) ML-DSA-65 | (b) ML-DSA-87 | (c) ML-DSA-65 | (c) ML-DSA-87 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Block certificate vote | 6,929 | 9,565 | 4,723 | 6,483 | 3,314 binary, about 4,419 in base64 | 4,632 binary, about 6,176 in base64 |
| Prepare or precommit vote | 11,577 | 15,493 | 5,447 | 7,207 | the same | the same |

**Recommendation: (c).**

- It is the smallest: 88,671 bytes at 6 validators and 341,390 at 25 on ML-DSA-65, 10% to 15% below (b) on both schemes. On ML-DSA-87 it is below today's ML-DSA-65 block at every count.
- (b) changes the same ids as (c) (A8 hashes the key and the signature text) and still repeats about 925 bytes of schema, domain, round and block reference in every v2 vote.
- What (c) costs: one encoder and decoder, a base64 field that a person cannot read without a tool, and certificate ids over bytes (B9). The signed bytes of block certificate, prepare and precommit votes do not change; those of a timeout vote and a view-change proposal change with the ids they quote (B7).
- Storage and the wire carry JSON text (A10), so the vote set pays base64's third. If records ever become binary, (c) is carried as raw bytes and drops another quarter; (b) cannot.
- It names the scheme in every vote, which O14 and the page's validator-fallback proposal ask for.

## 6. What the format changes in ids, hashes and signed text

| Item | Today | With the parameter set | Where |
| --- | --- | --- | --- |
| What a vote signs | A7 | unchanged for block certificate, prepare and precommit votes; a timeout vote's and a view-change proposal's signed bytes change where they quote a certificate id (B7, B9) | `consensus_v2.rs:463-473, 1375-1426`; `consensus_artifacts.rs:1415` |
| v2 certificate id, timeout certificate id | hash of the votes with their four signature fields | hash over the vote set (B9, Section 4.6) | `consensus_v2.rs:1331-1373, 1505-1510` |
| Ids that quote a certificate id | `valid_qc` and `timeout_certificate_id` in a proposal's signed text; `high_qc` in a timeout vote's signed text; `locked_qc`, `high_qc` and `last_signed_timeout_digest` in the safety state; the stored certificate's file name | same fields, new values | `consensus_v2.rs:1375-1395, 1411-1425, 1636-1650`; `consensus_v2_types.rs:171-189`; `crates/node/src/consensus_v2_store.rs:314` |
| Block certificate id | hash of the votes' JSON | hash over the vote set (B9, Section 4.6) | `consensus_artifacts.rs:1661` |
| Records that quote the block certificate id, outside consensus | the history handoff proof root, the snapshot checkpoint, private-action inclusion proofs and finality reports | same fields, new values | `crates/node/src/history.rs:2225-2226`; `crates/node/src/batch_snapshot.rs:1741`; `crates/node/src/private_action_admission.rs:997-1000`; `transport_cli.rs:3631`; `crates/node/src/orchard_policy_actions.rs:2946` |
| Block certificate vote id | stored | derived, not stored, as the check already derives it | `consensus_artifacts.rs:868` |
| Block hash | proposal block id on a v2 chain | unchanged | `storage_commit.rs:2432` |
| Proposal id | hash of the proposal's signed text | unchanged at view 0; a proposal that carries `valid_qc` or `timeout_certificate_id` gets a new id, because the certificate ids it signs change (B9) | `consensus_v2_proposal_id`, `consensus_v2.rs:475-482` |
| State root, receipt ids, genesis hash | — | unchanged; the genesis hash changes only on the chain that sets the parameter | `crates/execution/src/tx_hashing.rs:55-58` |
| SP1 guest input | `BlockRecord` with JSON votes | `pfusdc-egress`, `pft-lane-export` and `pftl-uniswap-receipt`, which check certificates through `verify_pftl_finality_segment_v1`, must decode the vote set; their program ids change | `crates/pfusdc_proofs/src/lib.rs:224, 330-371, 398-447`; `crates/pftl_uniswap_proofs/src/lib.rs:177, 216`; `programs/pftl-uniswap-receipt/src/main.rs:3-22` |

## 7. The switch

The parameter follows `block_clock_activation_height` (#371): an optional genesis field skipped when absent, so every existing genesis file and hash is unchanged (`crates/types/src/core_chain.rs:410-416`, with its checks at `:578-591`). At heights below it, or when it is absent, every writer and checker of Part A runs as today. At and above it, writers emit vote sets and checkers accept only vote sets. The live chain does not set it. Two checks show that nothing changed: the golden digest of B11, and `scripts/release-replay-check` on the live chain's history.

**Readers pick the format by the height of the block they read.** A node reads blocks below the activation height long after it, and those blocks keep their JSON votes. Every reader takes the format from the height of the block it reads, never from the chain's current height:

- attendance (`counted_in_certificate`, `crates/node/src/block_clock.rs:86-106`) and the late-vote pool that relies on it (`:816-818`);
- the uptime metrics and observer, the Task Node registry export, the status and RPC counters, the client finality checks and the test and release tools of Section 8.1;
- replay (`verify_blocks_from_store`, `crates/node/src/block_replay_wallet.rs:71`) and snapshot import (`verify_finalized_checkpoint`, `crates/node/src/batch_snapshot.rs:1505`);
- the SP1 finality check, whose ancestry walk (`verify_pftl_finality_segment_v1`, `crates/pfusdc_proofs/src/lib.rs:224-328`) can cross the activation height. It needs `compact_vote_activation_height` as an input, which its inputs do not hold today.

**No certificate reference crosses a height.** Every certificate a v2 artifact quotes is one of the same height: a proposal's `valid_qc` (`crates/ordering_fast/src/consensus_v2.rs:565-575`), a timeout vote's `high_qc` (`:782-791`, `:902-910`), the proposal's timeout certificate (`:550-559`), the commit's `prior_qcs` (`:1088-1097`), and the lock and high certificate of the safety state, which advance only at the state's own height (`:953-962`, `:1010-1021`). The safety state is one file per height (`consensus_v2_safety_path`, `crates/node/src/consensus_v2_store.rs:872-877`), and a height without a file starts from an empty state (`read_consensus_v2_safety_state`, `:188`). The block hash on a v2 chain is the proposal's block id and hashes no certificate id (A9). So no id computed under Part A is ever quoted under Part B. Part B keeps this as an invariant: a change that lets a reference cross a height must also say which id rule the quoted certificate follows.

**At the activation height itself.** The block at the activation height `H` is the first written and checked with vote sets and B9 ids. The block at `H − 1` and its certificates are checked under Part A. No checker converts a certificate from one format to the other.

## 8. Decisions for the owner

Facts only. Sizes are format (c), record bytes, from `scripts/compact-vote-size-model`.

### 8.1 Quorum-only votes in a certificate

- **The checks already accept `q` votes** (A6), and so does the Lean model: `verifyQC` asks for at least `quorum` votes in strictly ascending order (`formal/lean/consensus-v2/ConsensusV2/StateMachine.lean:80-89`). The safety theorems need only `q` votes per certificate: they assume honest locking and `2q > n + f` (`Safety.lean:535-538`), never `n` votes.
- **The live chain already stores fewer than `n` votes.** Of its 2,255 blocks in the archive, 401 carry 5, 5 and 5 votes (block, prepare, precommit), 1,788 carry 5, 5 and 6, and 66 carry 6 in each. The benchmark's `full` vote policy keeps every vote, and a certified round refuses fewer than `n` votes unless `quorum_early_full_propagation` or `allow_peer_failures` is set (`crates/node/src/transport_runtime.rs:5180-5190`).
- **Readers of the votes beyond the quorum:**
  - attendance under the block clock: `counted_in_certificate` (`crates/node/src/block_clock.rs:86-106`) counts a validator present when its vote is in any of the three sets; `block_attendance` (`:1201`, row at `:1289`) reports it, the late-vote pool skips it (`:818`), and a validator does not sign its own attendance vote for such a block (`:912`);
  - the uptime metrics: v1 credits a vote in the prepare or precommit certificate, and v2 adds the block certificate (`UPTIME_CREDIT_SOURCES` and `UPTIME_CREDIT_SOURCES_V2`, `crates/node/src/validator_uptime.rs:32-46`); `scripts/validator-uptime-observer.py` reads the votes (`certificate_voters`, `:279-287`; `all_certificate_voters`, `:233-240`);
  - the Task Node registry export, `tools/tasknode-validator-binding/registry.py`: `block_summary` (`:67-95`) reads each block's `precommit_qc.votes`, requires each vote's `signature_hex` and 3,904-character `public_key_hex`, and records the signers; `daily_participation` (`:98-153`) turns them into each validator's daily share of signed blocks over the last 30 days and marks a validator not eligible, `below_participation_threshold`, when its mean daily share is under 0.95 (`:141, :150`). It reads the precommit certificate alone and no late vote. With quorum-only votes (C1) a validator that voted but was left out of the stored quorum counts as absent for that block, and one left out often enough falls below the 0.95 line. Of the readers here, this is the one for which C1 matters most: it decides eligibility, not a counter;
  - this node's share of the last 128 block certificates, `local_recent_certificate_participation_ppm` (`crates/node/src/lifecycle_queries.rs:2018-2035`), exported in the status report (`node_types.rs:2491`) and read by `scripts/testnet-monitor-snapshot:420`: a validator outside the quorum shows low participation;
  - counters: `block_certificate_vote_count` and the recent-window counts in the status report (`lifecycle_queries.rs:1992-2016`), `certificate_vote_count` in RPC answers (`crates/node/src/rpc_cli.rs:5363, 5440`), `vote_count` in round reports (`transport_runtime.rs:5204`; `block_finality.rs:4370`), `certificate_votes` in the view-change event (`validator_loop.rs:2168`) and the last block's vote count in `scripts/testnet-validator-doctor:413`.
- **Readers of the vote lists themselves,** which format (c) changes whatever the quorum choice:
  - client finality checks that count the accepting votes of the block certificate against its quorum: `snapshot` in `python/postfiat_rpc/pq_wallet.py:84`, `receipt` in `python/postfiat_rpc/pq_browser.py:243` and `decode_tx_finality_summary_result` in `crates/rpc_sdk/src/protocol_response_helpers.rs:618-642`. They also break without a block certificate (C2);
  - the readers of each timeout vote's `high_qc`, which rebuild `prior_qcs` and the certificate graph (`assemble_consensus_v2_commit`, `crates/node/src/consensus_v2_finality.rs:359-364`; `consensus_v2_store.rs:428-436, 603-608, 629-633`; `block_finality.rs:3892-3900`). On the new chain they read `vote_high_qcs` (B17);
  - the Task Node registry export above: `block_summary` reads `votes` and each vote's key, which format (c) removes, so it breaks until it decodes the vote set, takes each signer's name from the committee list at its position (B2) and looks the key up in the registry it already reads (`registry_rows`, `:50-64`);
  - test and release tools: `under_quorum` and the `bad_mldsa_signature_or_context` case of `tools/pfusdc-tier4-prover/src/egress_audit.rs` (`:194-210`, `:64-69`) cut and change the egress witness's `precommit_qc.votes`; `write_certificate_metrics` in `scripts/testnet-readiness-gate` (`:32-93`) counts the votes of each block certificate file and requires a registry root and no key on each, so with no `votes` field it would pass while counting nothing; `certify_and_apply` in `benchmarks/storage-scaling/run_migration_rehearsal.py` (`:726-739`) requires as many block certificate votes as applied validators, which quorum-only votes also break in a round where all validators apply the block.
- **What changes for them:** a validator whose vote is in no set is not "in certificate" and needs a late vote (`LateBlockVote`, `crates/types/src/block_clock_types.rs:53-60`) in a later block to count as present. A late vote carries a name, an algorithm and a 6,618-character signature, so the bytes move to later blocks for each such validator. The counters report smaller numbers; none of them decides validity.

### 8.2 One certificate per block

| Set | What it proves | Code that relies on it | Lean |
| --- | --- | --- | --- |
| Block certificate | Votes over `block_certificate_vote_message` (A7): the only signature in the stored block over `receipt_ids` and the fast payment effects. The SP1 lane export check, which reads the v2 commit and not the block certificate, says so: "The block's `receipt_ids` are not checked: no signed value covers them." (`crates/pft_lane_proofs/src/lib.rs:26-27`) | on apply, `verify_external_block_certificate_timed` (`consensus_artifacts.rs:435`), or, when the caller passes a certificate already verified (`read_commit_certificate_material`, `storage_commit.rs:1792-1816`), `verify_preverified_external_block_certificate_timed` (`consensus_artifacts.rs:586`), which repeats the list and quorum checks (`:642-656`), checks each vote's registry root (`:679-686`) and takes the certificate id from the file (`:692`); both through `prepare_ordered_commit_timed` (`storage_commit.rs:2358-2376`); `verify_block_certificate_evidence` (`consensus_artifacts.rs:724`) on snapshot import (`crates/node/src/batch_snapshot.rs:1657`), replay (`crates/node/src/block_replay_wallet.rs:291`) and for a second certificate of a block already applied (`verify_consensus_v2_already_applied_certificate`, `block_finality.rs:3816`); `reconstruct_block_certificate_from_archive` (`block_finality.rs:3242, 3284`); `verify_governance_replay_package` (`crates/node/src/governance.rs:1376, 1594`); private-action inclusion proofs that return the certificate (`private_action_admission.rs:997-1000`); the history handoff proof root (`history.rs:2225-2226`); the client finality checks, attendance and uptime (8.1); the block hash before v2 activation (A9) | not modelled |
| Prepare certificate | The proposal was locked: "the only evidence that can update a lock" (`consensus_v2_types.rs:27-28`) | `verify_consensus_v2_commit` requires it (`consensus_v2.rs:1068-1122`), and so does the SP1 check of the target block (`verify_finalized_block`, `crates/pfusdc_proofs/src/lib.rs:398-447`, which calls it at `:426`): dropping it changes every guest | `verifyCommit` requires it (`StateMachine.lean:434-459`). The safety theorems do not: `precommit_qc_implies_prepare_qc` (`Safety.lean:447-461`) derives an authentic prepare QC from an authentic precommit QC, and `bft_commit_agreement` (`:539-551`) takes precommit QCs only |
| Precommit certificate | Commit authority | `consensus_v2_commit_from_precommit_qc` (`consensus_v2.rs:1051`); the SP1 finality check of ancestry blocks reads it alone (`crates/pfusdc_proofs/src/lib.rs:353-357`) | `bft_commit_agreement` (`Safety.lean:539`), `verifyCommit_implies_commitFromPrecommitQC` (`:553`) |

### 8.3 Bytes saved

| Scheme | `n` | `q` | (c), all votes | (c), quorum only | (c), no block certificate | (c), precommit only | (c), quorum and precommit only |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 6 | 5 | 88,671 | 75,423 | 61,716 | 33,954 | 29,538 |
| ML-DSA-65 | 16 | 11 | 221,681 | 155,405 | 150,391 | 78,293 | 56,201 |
| ML-DSA-65 | 25 | 17 | 341,390 | 235,346 | 230,197 | 118,196 | 82,848 |
| ML-DSA-87 | 6 | 5 | 122,059 | 103,531 | 84,560 | 46,254 | 40,078 |
| ML-DSA-87 | 16 | 11 | 307,785 | 215,145 | 208,379 | 108,165 | 77,285 |
| ML-DSA-87 | 25 | 17 | 474,942 | 326,718 | 319,817 | 163,884 | 114,476 |

"Precommit only" keeps the proposal and the precommit certificate and drops the block and prepare certificates. The page's proposed budget, a one-transfer block under 250 KB at 16 validators on the new formats, is not met by (c) alone on ML-DSA-87 (307,785 bytes); each cut in this table meets it (215,145 bytes or fewer).

### 8.4 The 4 MB message

- **A block's certificates must fit one message with its batch** (A12). The sender checks the batch and the certificate file against 4,194,304 bytes each (`transport_cli.rs:1822-1830`) and the line writer and reader check the whole frame (`transport_protocol.rs:654-700, 762-775`).
- **The batch is capped apart:** `DEFAULT_MAX_BLOCK_BYTES` 2,000,000 (`crates/node/src/validator_loop.rs:96`), configurable to `MAX_VALIDATOR_LOOP_BLOCK_BYTES` 3,000,000 (`:99`). The certificates, the fast payment effects and the late votes are outside that cap.
- **First validator count at which the certificate file, a full batch and 16 KiB for the envelope pass 4,194,304 bytes** (no view change, no fast payment effects; the envelope's ML-DSA-65 authentication is about 10.5 KB of hexadecimal today). The certificate file is counted as the code writes and sends it: pretty-printed by `write_block_certificate_file` (`crates/node/src/storage_commit.rs:1733-1738`), read as it is by `read_transport_payload_file` (`transport_protocol.rs:532-547`) and escaped as one JSON string of the envelope (`transport_runtime.rs:564-591`). Formats (b) and (c) are counted with the same writer:

| Scheme | Batch | (a) all votes | (a) quorum | (b) all votes | (b) quorum | (c) all votes | (c) quorum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 2,000,000 | 70 | 104 | 130 | 194 | 163 | 243 |
| ML-DSA-65 | 3,000,000 | 38 | 56 | 70 | 104 | 88 | 131 |
| ML-DSA-87 | 2,000,000 | 52 | 77 | 99 | 147 | 117 | 174 |
| ML-DSA-87 | 3,000,000 | 28 | 41 | 53 | 78 | 63 | 93 |

- **Three things move these counts down.** A view change adds a timeout certificate of up to `n` more votes (live block 1941 carries one of 56,250 bytes) and up to `n` earlier prepare certificates (`prior_qcs`, bounded at `n` by `verify_consensus_v2_commit`, `consensus_v2.rs:1081-1085`), each of at least `q` votes. The certificate file carries the block's late votes (`node_types.rs:4379-4380`). Fast payment effects ride in the same frame: live block 1941 carries 1,713,362 bytes of them, which is why the largest record in the archive copy to height 2255 is 1,938,606 bytes.

### 8.5 How this lines up with the signatures spec

| Rule there | Here |
| --- | --- |
| R7: each consensus vote carries the signer's key and signature | true today for v2 votes (A4); B1 and B3 drop the key on the new chain |
| R15: the signed text names the scheme | not for votes today (A7) nor under B7; open item C8 |
| R16: one verification function takes the scheme | B3 and B4: the verifier passes the committee record's scheme to R16's function; the tag must equal it |
| R18: validators sign with one scheme; the committee root covers each member's scheme | B4 relies on it; today's v2 committee root does not cover the scheme (C6), and B4 makes closing C6 a precondition for any scheme but ML-DSA-65 |
| R22: with one scheme allowed nothing changes | B11 applies the same rule to the vote format |
| O7 and O14 | answered by Sections 4 and 5 |

## 9. Proofs

| Package | Models votes or certificates | Touched by Part B |
| --- | --- | --- |
| `formal/lean/consensus-v2` | Yes: `Vote` (round, phase, block, validator), `QC` with a vote list and a free certificate id, `TimeoutVote`, `TimeoutCertificate`, `Commit`, `Committee` (`ConsensusV2/Types.lean:262-340`). Signatures are not modelled (`Types.lean:4-6`). | No. Keys, signatures, schemes, encodings and id hashing are not modelled. The checks it models (at least `quorum` votes, signers strictly ascending, members of the committee, each vote on the certificate's target) are kept: ascending positions are ascending names because the verifier's list is in byte order of names (B14), and a target written once cannot differ per vote. |
| `formal/lean/fastpay-v3` | Fast payment certificates, not block votes | No |
| `formal/lean/bridge-finality` | The Solidity receipt verifier, the export and refund flow (`ExportRefund`) and the Solana bridge (`SolanaBridge`); the SP1 proof is an abstract predicate | No. A guest's input format changes; the contract does not |
| `formal/lean/navcoin-vault`, `formal/lean/PFSH02` | No | No |

Block certificates and attendance are not modelled: no file under `formal/` names them.

## 10. Open items

| # | Item | Whose decision |
| --- | --- | --- |
| C1 | Quorum-only votes (8.1). A validator whose vote is left out counts as absent wherever only the stored votes are read. In the Task Node registry export, which reads the precommit certificate alone, that can put a validator that voted below its 0.95 eligibility line. | owner |
| C2 | One certificate per block, and which (8.2). | owner |
| C3 | Closed, decided by B8, B15, B18 and Section 3.4: on the new chain the proposal's signature is a kind `0x05` vote set under `signature_set`, not today's object, and the timeout certificate carries `vote_high_qcs` (B17). | engineering, decided |
| C4 | Late votes keep their hexadecimal signature (`LateBlockVote`). The same vote record would cut each from about 6.8 KB to about 4.6 KB in base64. | engineering |
| C5 | The fast payment effects in the certificate file have no cap of their own in the frame (8.4). | engineering |
| C6 | The v2 committee root does not cover the scheme today: `consensus_v2.rs:83-89` hashes the count, the quorum, the names and the keys, no scheme. Closing it is a precondition for any validator on a scheme other than ML-DSA-65 (B4, B12). | engineering, with R18 |
| C7 | The three SP1 guests that read PFTL finality (Section 6) need the decoder, `compact_vote_activation_height` as an input (Section 7) and new program ids. | engineering |
| C8 | R15 asks that the signed text name the scheme. A vote's signed text does not (A7), and B7 adds nothing to it; the scheme is bound through the committee record and the certificate id (B4, B9). Putting the tag into the signed text would change A7 on the new chain. | engineering, with R15 |
| C9 | No id vector covers fast payment effects. The block certificate id's preimage writes `fastpay_pre_state_effects` as the JSON of `Vec<FastPayVersionFenceV1>` (`crates/types/src/fastpay_recovery_types.rs:1501`), which only that type's serde layout fixes, and the vectors of Section 4.6 carry none. The first implementation adds a vector with one effect. | engineering |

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

# Section 4: the vote set's bytes and sizes
cargo test -p postfiat-types compact_vote

# B11 today: the golden bytes of a chain without the block clock
cargo test -p postfiat-node --lib a_chain_without_the_block_clock_makes_the_bytes_it_made_before
```

## 12. Changes after review

| What changed | Where |
| --- | --- |
| Rules B1 to B4, B6 to B10 and B12 made exact; B13 to B18 added: what changes by type, the committee list and its order, the kind byte bound to its slot, the quorum minimum, `vote_high_qcs`, and the proposal's signature set tied to the proposer | 3.2, 3.4 |
| The three certificate ids written byte by byte, with worked vectors | 4.6 |
| Canonical base64 required; the scheme taken from the committee record; C6 a precondition for any scheme but ML-DSA-65 | B4, B8, B12, 10 |
| Readers pick the format by block height; no certificate reference crosses a height; the activation height itself | 7 |
| What a vote signs and the proposal id change where a certificate id is quoted; a third SP1 guest; more records that quote the block certificate id | 6, 10 |
| Part A: the legacy empty root, signer order, the timeout vote's and the proposal's signed text, the scope of A10 and A11 | 3.1 |
| Tests named correctly in the evidence table and the status line | 3.3, header |
| More readers of votes listed: the uptime observer, the participation counter and the client finality checks; the apply path of the block certificate; the SP1 target-block check of the prepare certificate; the Lean theorems stated exactly | 8.1, 8.2, 9 |
| `prior_qcs` and late votes in the frame; the 1,024 cap stated as a decoding bound | 4.4, 8.4 |
| The decoder's refusals, root encoding and canonical claim stated exactly | 4.2, 4.3 |
| The per-validator average of Section 2 adds up; "measured" and "computed" told apart | 2, header |
| The frame counts redone with the certificate file as the code writes it, pretty-printed; the counts fall by up to 10 validators | 8.4 |
| Format (c) records are 4 bytes larger: the proposal's vote set is under the key `signature_set` that B8 names | 5, 8.3 |
| A worked vote set whose root is the bytes `0x00` to `0x2f`, so the root's byte order shows; decode tests on bytes for the refusals tested only on values, the SLH-DSA tags, mixed tags, `n = 1,024` and non-canonical base64 | 4.5, 3.3 |
| Confirming read of 3 December: one missed reader of votes added, the Task Node registry export, and the readers a search outside `crates/` for `precommit_qc`, `prepare_qc`, `consensus_v2_commit` and `votes` found; citations corrected; the committee at a height, the second apply branch, the proposal response and the vote schema named; C3 closed and C9 added | header, 3.2, 3.4, 4.6, 7, 8.1, 8.2, 10 |

## Scope of the SBK1 binary profile

For a successor genesis that selects the [SBK1 block format](block-and-vote-format-v1.md), §§4.1–4.5 here specify the inner CompactVoteSet only. That profile activates at height 1, verifies q through n distinct signers (one for a proposal), uses its versioned binary proposal, vote, timeout and late-vote messages and v3 certificate IDs, and omits the legacy BlockCertificate. B7/B9/B10/B13/B15, §4.6 and the legacy certificate vectors apply to the earlier enclosing dialect. Never select a dialect by trying both verifiers. Each reader derives it from the trusted chain and height.
