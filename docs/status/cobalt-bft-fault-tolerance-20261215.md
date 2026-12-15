# Cobalt and block finality verification, 15 December 2026

All six local regression scenarios passed. The existing Cobalt tests cover
agreement and equivocation evidence. The network and mempool suites check
frame sizes, payload limits and batch identity. The node tests connect those
checks to block certificates, Consensus V2 recovery and admission decisions.

These runs used temporary stores and in-memory requests. They did not exercise
a live roster change, measure network timing or set production fees.

| Boundary | Local check |
| --- | --- |
| Quorum safety | With fixed Cobalt rosters, two quorums of five among six share at least four validators. Two quorums of 17 among 25 share at least nine. Both exceed the respective fault budgets of one and eight. |
| Conflicting votes | Two signed votes at one height and view produce verifiable evidence. The node refuses to certify votes for different proposals. The other five validators certify the original batch and the node commits it. |
| Request and batch limits | The RPC reader accepts a JSON line at the cap and consumes at most two extra bytes on overflow. Truncated JSON and an inconsistent batch ID produce no proposal or tip change. |
| Proof work and fees | The Orchard meter accepts 128 units and rejects an extra bundle before decoding the actions. Native and atomic batch builders check the resource fee before proof verification. The PQ rehearsal rejects a fifth proof and a fee one unit below the floor. A separate meter test checks verification-unit overflow. |
| Silent proposer | Three of four signers form a view-zero timeout certificate without the leader. They prepare and precommit the next leader’s block in view one. |
| Rejoin | Five of six validators certify three blocks. The returning validator replays archived payloads and certificates, matches height, tip hash and state root at every step, and signs at height four. |
| Governance and bridge | A stale council nonce or invalid signature leaves governance and ledger state unchanged. A bad witness signature or unknown route leaves bridge state unchanged. |

The Orchard change is confined to local batch construction. Execution retains
the verified-balance and state-dependent fee checks. The devnet-2 checks cover
historical compatibility fixtures, without a full archived-chain replay.

## Focused reproduction

Run from a checkout with the dependencies cached. Council signing uses the
validator profile feature.

```sh
cargo test --offline --lib -p postfiat-consensus-cobalt -p postfiat-network -p postfiat-mempool-dag
cargo test --offline -p postfiat-node --lib --bin postfiat-node -- cobalt_fault_tolerance block_vote_equivocation_evidence silent_view_zero oversized_json_stops cobalt_pq_block wan_devnet2_
cargo test --offline -p postfiat-node --lib --features new-devnet-accounts council_nonce_and_signature
```
