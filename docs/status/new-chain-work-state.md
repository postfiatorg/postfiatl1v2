# New chain: state of the work

Updated 2026-12-05 UTC. This page says where each piece of the new chain stands. It is a status record, not a design. It is rewritten when a piece changes state.

The new chain replaces full-ledger reads with state held by key, carries more than one signature scheme, and uses compact consensus votes. The proposed target, not yet approved, is a 1,000-update block in 250 ms at the median with 21 million ledger entries.

| Piece | State | What exists | What is missing |
|---|---|---|---|
| Ledger state by key | **Design not approved. Nothing built in the node.** | Draft pull request [#520](https://github.com/postfiatorg/postfiatl1v2/pull/520): a proposed spec with 44 numbered rules and a storage prototype with measurements. Pull request [#540](https://github.com/postfiatorg/postfiatl1v2/pull/540) (open, not merged) cuts repeated whole-ledger work on the present chain; it does not remove growth with ledger size. | Independent review blocked merging #520 and building the node on it. The prototype measured 1.9 to 4.8 seconds for a block of 1,000 updates at 11 million entries, and 2.7 to 9.6 seconds with pruning counted, against the proposed 250 ms. Six rules break consensus as written and others contradict each other. The prototype's authentication of stored tree links has a gap. Eight design questions about consensus are open, four more were raised in review, and 19 further decisions are listed. The spec scored 72 against a bar of 86. |
| Signature schemes | **First part merged. Not active.** | ML-DSA-87 is chosen as the default and SLH-DSA as the second account family ([#511](https://github.com/postfiatorg/postfiatl1v2/pull/511)). ML-DSA-87 is compiled in and held back by the scheme allowlist. SLH-DSA is behind a build feature that is off. A replay of the existing 2,259 blocks passed for the merged part. | The SLH-DSA parameter set and the validator fallback choice. Scheme-identified addresses on `main`. The remaining activation work. Validator voting, wallet, proxy, SDK and Task Node support. A replay after the activation changes and a transfer under each scheme on a multi-machine test chain. Measurements at 25 validators. |
| Compact consensus votes | **Not started in the node.** | The vote format work in earlier pull requests. | Wiring through the node, and measurements. |
| Performance simulator | **In review. Not yet trusted.** | Pull request [#521](https://github.com/postfiatorg/postfiatl1v2/pull/521): one command that runs a local network, sends transactions and compares runs. | Review still blocks merging #521: a damaged reference file can still turn a regression into a pass, one run copied under new IDs can count as three, recovery can still target a replacement process or directory or report stopped while a service is still running, and unchanged six-validator runs have not yet passed a comparison against each other. It has never been run on more than one machine. |
| Validator scaling plan and baseline | **Plan merged. Counted baseline not run.** | The benchmark plan and the validator set size spec are on `main` ([#504](https://github.com/postfiatorg/postfiatl1v2/pull/504)), for 6, 12, 16, 25 and 35 validators. Uncounted runs up to 35 validators exist. | The counted baseline run. It waits for the simulator and for the repairs the plan lists. |
| NAVCoin on the new chain | **Waits for the chain.** | Vault and reserve specs ([#478](https://github.com/postfiatorg/postfiatl1v2/pull/478), [#474](https://github.com/postfiatorg/postfiatl1v2/pull/474)), on the `superstructure/manifests` branch and not yet on `main`. The Ethereum receipt verifier is merged and not deployed ([#530](https://github.com/postfiatorg/postfiatl1v2/pull/530)). | Issuance with vault safety and mint backing from genesis. The mint backing design ([#477](https://github.com/postfiatorg/postfiatl1v2/pull/477)) is a draft. No real proof has been generated for the receipt verifier's final key. |
| Task Node switch to the new chain | **Not started.** | Nothing. | It waits for a chain to switch to. |

## Order of work

1. Settle the ledger state design: answer the open questions, correct the rules, pick a storage layout that can be measured against the target on a dedicated machine.
2. Finish the simulator so that a change can be measured with one command.
3. Signature choices, then activation work.
4. Compact votes, then the scaling baseline.
5. Genesis with NAVCoin rules in force, then the Task Node switch.

The order is the project owner's to set. This list records the dependencies as they stand.
