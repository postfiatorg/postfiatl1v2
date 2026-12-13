# Consensus v2 and Cobalt admission

Consensus v2 finalizes blocks. Cobalt governs validator trust under the ordinary registry's
Cobalt-ratified authority mode. The root-key validator profile has its own council rules.
See [Finality](../architecture/finality.md) for block verification, quorum certificates and recovery.

## Mandatory transition witness

At proposal slot H, a Cobalt governance batch must contain exactly one authority transition
or exactly one registry update. Activation, reactivation, rollback and each ratified update
require a signed `cobalt_safety_witness` containing `challenge_state` and `report_hash`.
The authority transition ID commits to this object. The registry decision payload and outer
update authorizations also commit to it. The governance state commitment includes both fields.
A plain `authority_mode` amendment is forbidden. A `validator_set` amendment cannot replace
the roster while Cobalt is active.

[The node verifier](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/cobalt_handoff.rs) checks the live registry and
reconstructs both canonical graphs. Graph and view versions are 1. Each view has one identical
essential subset containing the full sorted roster, with quorum `q = floor(2n/3) + 1` and
fault budget `t = n − q`. This enforces full linkage within each graph under the declared bound.

| Action | Previous graph | Successor at H |
| --- | --- | --- |
| Activate Cobalt | Foundation committee projected at H−1 without a parent | Same committee, linked to that projection |
| Update the registry | Active graph bound to the current lock and decision certificate | Parent-linked graph of the roster after applying the single registry operation |
| Return to Foundation | Active graph and lock signed in the rollback | Parent-linked projection of the unchanged committee |

The node calls [`verify_cobalt_safety_witness`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/consensus_cobalt/src/trust_graph_governance.rs)
and requires an accepted report with the exact signed hash. It checks both registry roots, both
graph roots, parent linkage, increasing height, clearance and the complete two-row cover.
For every old/new pair, `max(0, q_old + q_new − |S_old ∪ S_new|) > B`. The node sets
`B = max(t_old, t_new)`. The checker also requires B to fit the weakest subset, so changing
the fault budget requires a separate protocol rule. Two 3-of-4 quorums on the same roster share
at least two identities. Replacing one identity leaves a guaranteed overlap of only one and
fails at B = 1. A key rotation retains its validator ID.

The builders propose `cleared`. Signers attest to that value. There is no independent on-chain
challenge adjudicator. Operators must check outstanding challenges and common control before signing.

## Preparing and replaying a transition

Use `postfiat-cobalt-shadow build-binding` with the exact activation height and block quorum.
Supply `--graph-parent foundation` for activation or `--graph-parent HASH` with the current
graph root for a registry successor. Omitting the flag builds the standalone shadow graph.
Regenerate the proposal, witness and signatures if the slot expires.

The rule changes consensus admission and requires coordinated rollout. Historical replay
recognizes only the seven original chain-bound WAN devnet batches at heights 916, 917 and
920–924. A changed payload or slot loses that recognition. Fresh admission always checks
the witness. The first witnessed successor can extend the archived unparented registry graph.

## Open protocol work

- A distributed common random source remains open. Live mode rejects both deterministic
  test and signed-beacon coins. Deterministic candidate selection gives no asynchronous
  termination guarantee.
- Governance still needs the current block committee to finalize its replacement. There is
  no independent rescue path for a halted committee.
- Exact slots can expire under withholding. Cooperative stamping and automatic rollover
  remain open. The shared sender set across stages and the 1 MiB certificate cap still
  constrain liveness and committee size.

## Appendix: Academic Literature & Standards

1. [Cobalt: BFT Governance in Open Networks](https://arxiv.org/pdf/1802.07240) — Ethan MacBrough (2018).
2. [Practical Byzantine Fault Tolerance (PBFT)](https://www.usenix.org/conference/osdi-99/practical-byzantine-fault-tolerance) — Miguel Castro, Barbara Liskov (1999).
3. [HotStuff: BFT Consensus with Linearity and Responsiveness](https://arxiv.org/pdf/1803.05069) — Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, Ittai Abraham (2019).
4. [The Stellar Consensus Protocol: A Federated Model for Internet-level Consensus](https://www.stellar.org/papers/stellar-consensus-protocol.pdf) — David Mazieres (2015).
