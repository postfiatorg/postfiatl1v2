# Approval rounds for normal payments

The coordinator builds one full vote payload per phase. Each destination still gets its own route, message ID and authentication. Precommit still carries the full proposal and prepare certificate. Both signed phases, quorum thresholds, distinct validators, durable signing locks and write order stay unchanged.

Before selecting targets, the coordinator checks the V2 proposal height against the block and loads the committee for that height. The same immutable committee serves both phases of that round. Signers still use live state.

The coordinator verifies each remote vote on arrival. Early quorum counting can reuse that result only for an identical signed vote in the same round instance. It still checks the voter, phase, block, round and duplicate set. The record holds at most one verified vote per validator per phase. Certificate construction and commit verification run the original ordering checks independently.

## Regression coverage

- `both_vote_phases_match_the_original_envelope_bytes` compares both phases with the original serializer, with and without envelope authentication. It also rejects a height mismatch before compact votes activate.
- `four_nodes_require_prepare_and_precommit_qcs_for_exact_block` checks height before lookup, signature reuse, changed signatures, views and domains, isolation between rounds and two-phase finality.
- `a_peer_still_preparing_is_asked_for_its_precommit_once_its_prepare_vote_lands` covers late prepares.
- `a_prepare_reply_without_a_consensus_v2_vote_counts_as_a_missing_vote` covers missing votes.

Local loopback timings do not establish distributed payment latency.
