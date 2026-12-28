# Consensus v2 and Cobalt admission

Consensus v2 finalizes blocks. Cobalt governs validator trust under the ordinary registry's
Cobalt-ratified authority mode. The root-key validator profile has its own council rules.
See [Finality](../architecture/finality.md) for block verification, quorum certificates and recovery.
The [Live Validator Set Changes transport and catch-up specification](validator-set-changes-live-v1.md)
covers live route/listener/topology reconciliation, per-committee catch-up without restarts, and
the six-validator acceptance harness.

## Two-phase finality and view change

Consensus v2 uses a deterministic rotating leader, Prepare and Precommit. Only a
verified non-nil Precommit QC commits. For n equally weighted members use
q = floor(2n/3) + 1 and f = n − q. Assume at most f faults and durable signing
state. The two-phase counterexample and the Δ-wait comparison in HotStuff
(Appendix [3], pp. 9–10 and §7.2) motivate the following local recovery rule
([#738](https://github.com/postfiatorg/postfiatl1v2/pull/738)).

* A timeout closes the view to subsequent phase votes. The signer reports its
  recorded high Prepare QC. The next proposal binds the immediately preceding
  Precommit TC at this height and must carry its elected block when present.
* A different block ordinarily needs a strictly newer Prepare QC. For a lone
  lock, permit this specific Prepare if the verified TC round is at least the
  lock round and its elected QC is absent or strictly below the lock. A commit
  at the lock round would intersect the timeout quorum in an honest signer
  who had to report at least that QC. Retain the lock and high watermark.
  A clock expiry or an unverified report grants no exception.
* With compact votes and different reported QCs, the aggregator resolves each
  input before constructing `postfiat-consensus-tc-v3`. Relay and commit carry
  the signed reports and exactly one full elected QC. Reject missing, extra or
  substituted ancestry. See [ordering §4](mempool-and-ordering-v1.md) for
  historical v2 verification and the separate equal-rank merge height.

See `crates/ordering_fast/src/consensus_v2.rs` (`apply_consensus_v2_prepare_vote_to_safety`)
and `crates/node/src/consensus_v2_delayed_certificate_tests.rs`
(`lone_lock_recovers_on_timeout_quorum_and_commits_after_restart`).

Under eventual synchrony (Appendix [3,5]), `validator_loop_view_timeout_ms`
doubles the view, transport and vote budgets independently until the u64
millisecond limit. An explicit `--max-view-timeout-ms` reinstates an operator
ceiling and requires a delay bound that fits it. A new height resets the view.
Progress also needs an honest leader, an available quorum, retrievable bytes
and sufficient service capacity. This is a conditional liveness argument.

## Governance during a stall

Cobalt governs trust changes only (Appendix [1]). Live admission excludes test
and signed-beacon coins (`abba_common_coin` in
`crates/consensus_cobalt/src/rbc_abba_mvba.rs`).
Without a distributed common coin, a stalled decision
leaves the current roster in force. Ordinary consensus v2 blocks and timeout
recovery continue. No time-based fallback can authorize a registry change.
A return to Foundation still requires the witnessed transition below.

If timeout reports remain below quorum at resend, the loop emits
`block_quorum_unavailable`. This signal cannot distinguish a partition from
permanent loss. Operators first try to restore the original quorum and locks.
If they elect to abandon the domain, `crates/node/src/halt_rescue.rs` defines
a separate offline governance procedure.

1. Independently verify the last finalized height, block ID, state root, chain
   and genesis. Pin that checkpoint, the expected recovery epoch and an
   independently provisioned ordered council of 4–128 distinct ML-DSA-65 keys.
2. Review the successor genesis and migration separately. Require a new chain ID.
   Each member signs `RescuePlan::signing_bytes` under
   `postfiat.governance.halt-rescue.v1`, binding council, checkpoint, recovery
   epoch and successor domain. Require strictly increasing member positions
   and more than two thirds valid signatures.
3. Run `RescuePlan::verify` against those local inputs. Without prior council
   provisioning or authorization, remain halted. A valid result authorizes
   operator review of a new network only. It neither imports state nor issues
   an old-chain commit. Clients must explicitly adopt the successor trust anchor.
   Never reuse a signing database across domains.

This separate trust assumption is a local policy. The quorum intersection
argument [2,4] applies within one council under its own fault bound. It cannot
prove that a partitioned old network stopped.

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

- Asynchronous Cobalt termination still requires a distributed common coin.
  The offline rescue procedure changes the trust domain and requires coordinated migration.
- Exact slots can expire under withholding. Cooperative stamping and automatic rollover
  remain open. The shared sender set across stages and the 1 MiB certificate cap still
  constrain liveness and committee size.

## Appendix: Academic Literature & Standards

1. [Cobalt: BFT Governance in Open Networks](https://arxiv.org/pdf/1802.07240) — Ethan MacBrough (2018).
2. [Practical Byzantine Fault Tolerance (PBFT)](https://www.usenix.org/conference/osdi-99/practical-byzantine-fault-tolerance) — Miguel Castro, Barbara Liskov (1999).
3. [HotStuff: BFT Consensus with Linearity and Responsiveness](https://arxiv.org/pdf/1803.05069) — Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, Ittai Abraham (2019).
4. [The Stellar Consensus Protocol: A Federated Model for Internet-level Consensus](https://www.stellar.org/papers/stellar-consensus-protocol.pdf) — David Mazieres (2015).
5. [Consensus in the Presence of Partial Synchrony](https://groups.csail.mit.edu/tds/papers/Lynch/jacm88.pdf) — Dwork, Lynch and Stockmeyer (1988).
