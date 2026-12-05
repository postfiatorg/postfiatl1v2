# New chain: state of the work

Updated 2026-12-05 UTC. This page says where each piece of the new chain stands. It is a status record, not a design. It is rewritten when a piece changes state.

The new chain replaces full-ledger reads with state held by key, carries more than one signature scheme, and uses compact consensus votes. The target is a block in 250 ms with 21 million ledger entries.

| Piece | State | What exists | What is missing |
|---|---|---|---|
| Ledger state by key | **Design not approved. Nothing built.** | Draft pull request [#520](https://github.com/postfiatorg/postfiatl1v2/pull/520): a proposed spec with 44 numbered rules and a storage prototype with measurements. | Three independent reviews said do not merge and do not build on it. The prototype measured 1.9 to 4.8 seconds for a block of 1,000 updates at 11 million entries, against the 250 ms target. Six rules need correcting before any node code is written. Eight design questions are open. |
| Signature schemes | **First part merged, switched off.** | The scheme-identified key and signature formats are on `main` behind a feature that is off ([#511](https://github.com/postfiatorg/postfiatl1v2/pull/511) and the pull requests before it). | The choice of schemes besides ML-DSA-65. Four design items before activation. Validator voting, wallet, proxy, SDK and Task Node support. A replay of the existing chain and a transfer under each scheme on a multi-machine test chain. Measurements at 25 validators. |
| Compact consensus votes | **Not started in the node.** | The vote format work in earlier pull requests. | Wiring through the node, and measurements. |
| Performance simulator | **In review. Not yet trusted.** | Pull request [#521](https://github.com/postfiatorg/postfiatl1v2/pull/521): one command that runs a local network, sends transactions and compares runs. | The third review found a case where a damaged reference file gave a pass without comparing any time. It has never been run on more than one machine. |
| Validator scaling plan and baseline | **Not started.** | Signature verification measurements from the signature work. | The plan for 6, 10, 16 and 25 validators in three regions, and a baseline run. It waits for the simulator. |
| NAVCoin on the new chain | **Waits for the chain.** | Vault and reserve specs ([#478](https://github.com/postfiatorg/postfiatl1v2/pull/478), [#474](https://github.com/postfiatorg/postfiatl1v2/pull/474)). The Ethereum receipt verifier is merged and not deployed ([#530](https://github.com/postfiatorg/postfiatl1v2/pull/530)). | Issuance with vault safety and mint backing from genesis. The mint backing design ([#477](https://github.com/postfiatorg/postfiatl1v2/pull/477)) is a draft. No real proof has been generated for the receipt verifier's final key. |
| Task Node switch to the new chain | **Not started.** | Nothing. | It waits for a chain to switch to. |

## Order of work

1. Settle the ledger state design: answer the open questions, correct the rules, pick a storage layout that can be measured against the target on a dedicated machine.
2. Finish the simulator so that a change can be measured with one command.
3. Signature choices, then activation work.
4. Compact votes, then the scaling baseline.
5. Genesis with NAVCoin rules in force, then the Task Node switch.

The order is the project owner's to set. This list records the dependencies as they stand.
