# FastPay with epochs: model and proofs

Model of `docs/specs/fastpay-v2.md`, sections 2 to 7. The SHA-256 of the text is pinned in `lean-check.toml`.

| Rules | Theorem | File |
| --- | --- | --- |
| FPAY-7, 9 | `no_two_certificates` | Safety |
| FPAY-5, 20 | `no_coin_spent_twice`, `coin_leaves_only_by_certificate` | Safety |
| FPAY-15, 26 to 28 | `settled_survives` | Safety |
| FPAY-30 | `key_change_makes_no_second_certificate`, `replaced_key_is_dead`, `voted_key_counts` | Keys |
| FPAY-12, 17, 22 | `working_state_exists`, `parents_come_first`, `oldest_can_stand`, `same_payments_same_coins` | Working |
| FPAY-28 | `takes_back_only_unsettled` | Working |
| FPAY-3, 14, 31, 32 | `conservation`, `never_more_out_than_in`, `fund_covers`, and the example of section 9 | Money |
| FPAY-22 | `queue_never_grows_before`, `carried_out_gets_in` for certificates, `other_gets_in` for other transactions, `ahead_of_certificate`, `ahead_while_closing`, `certs_line`, `kind_turn_takes` for one kind of other transactions in a block, `queue_can_go_on` | Queue |
| FPAY-20 | `block_proves_votes`, `replayed_has_no_rival` | Replay |
| FPAY-11 | `certificate_stays_good` | Replay |
| FPAY-10, 20 | `all_judge_alike`: whether a block is valid depends on the committed blocks and the block alone. `votes_in_block`, `shortcut_splits`: with a shortcut for orders carried out before, validators would judge differently | Blocks |
| FPAY-24 | `closes_iff`, `same_closing`, `root_comes_back`, `closing_is_possible`, `words_inv`: one word per member per candidacy. A returning root starts empty and rejects old openings. Final heights model block IDs. Checkpoint eligibility is an input to the model, and closing assumes eligibility and valid signatures | Blocks |
| FPAY-27 | `only_handover`: after block H only the handover is valid, and it holds nothing else | Blocks |
| FPAY-4 | `same_price`, `quorum_is_willing`. Every member has one quote (`State.quote`) | Blocks |
| all | `block_is_history`: a valid block is a piece of the history of single entries | Blocks |
| FPAY-25 to 27 | `closing_epoch_ends`, `epochs_go_on` | EpochEnd, RunExists |
| FPAY-18, 28 | `locks_fall`, `honest_order_settles`, `stuck_coin_example` | Free, Example |

**How the model differs from the text.**

- All files but `Blocks.lean` have a history of single entries. A validator can stop between any two of them, *closing* may happen at any time, and certificates may enter until the handover. That allows more than the text does. `Blocks.lean` has blocks with Ready and End words, as in FPAY-20, 24 and 27. `block_is_history` shows that every valid block is a piece of a history of single entries, so the theorems about that history hold for blocks.
- Of the limits of a block (FPAY-20), only the queue model has something, the free condition `fits`. In `Blocks.lean` a block has no limit of size.
- A signature kind that is retired at some height (FPAY-23) is, in `Blocks.lean`, a decision at the end of the block that reaches this height. That no later decision accepts the kind again is not in the model.
- `block_is_history` takes the members of the next committee as known at the handover.
- Signatures are entries in lists that only their owner can add to. Digests do not collide. Agreement on blocks is assumed (A1 to A4).
- Sums, fee, price and signature kind are one condition `good e o` that does not change within an epoch (FPAY-23). The money itself is a separate model (`Money`). The two are not joined by a theorem.
- Coin IDs are given by a function `outs`. That two orders never make the same ID (FPAY-2) is not proved here.
- The queue model puts Ready and End words first, and certificates before other transactions while the epoch is closing. `carried_out_gets_in` takes as conditions that the validator's turns keep coming, that the words are finitely many and each stands in one block only, and that the first certificate can stand. `other_gets_in` needs turns that keep coming while an epoch is open. `queue_can_go_on` proves the last condition of `carried_out_gets_in` from the protocol model.
- `closing_epoch_ends` is about endless runs. It assumes three things (`Run`), and nothing about faulty members. A validator that is honest in the running epoch learns every committed entry in the end. It gives its End word in the end if it may. An entry that an honest validator has to bring in, and that stays valid, gets into a block in the end. Entries of this kind are a certificate on its list, its End word and the handover. The third point is what `carried_out_gets_in` proves for the queue model, but no theorem joins the two models. `fairRun` shows that such runs exist. In that run epochs end again and again, but it holds no payments.

**Not proved.** That enough members send a Ready word, how long the closing takes, the bound V (FPAY-13), that an order pays the price (FPAY-4 is part of `good`), the wallet's checks (FPAY-16, 34), the formats (Appendix A). There is no comparison between this model and Rust yet, because the Rust code does not exist.
