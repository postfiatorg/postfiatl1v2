# Cobalt core (cobalt-v2)

Lean 4.20 proofs for [`docs/specs/cobalt-v2.md`](../../../docs/specs/cobalt-v2.md), after [Cobalt: BFT Governance in Open Networks](https://arxiv.org/abs/1802.07240v1). No library beyond Lean, no `sorry`, warnings are errors. `CobaltV2/Axioms.lean` prints what every theorem rests on: only Lean's own `propext`, `Classical.choice` and `Quot.sound`.

These are proofs about the protocol of the specification. They are not proofs about the Rust code.

## The model

- **Views** (`Views.lean`). Every validator has its own list of subsets. Nothing is assumed about how the lists fit together. "Healthy" and "unblocked" are the smallest sets of the specification.
- **Liars** (`Machine.lean`). A liar can make any message arrive at anybody, something else at each receiver, and several contradicting ones.
- **Delivery.** A message of an honest validator arrives as it was sent, at any time, in any order, or never. An honest validator may stop at any time.
- **The end** (`Runs.lean`). Claims that something happens "in the end" are about endless runs. In them, working validators take every due step that stays allowed, and messages between working validators arrive. Decisions of operators are free. `exists_run` proves that such runs exist.

## What is proved

| Rule | Theorem | Paper |
| --- | --- | --- |
| COB-2 | `quorums_share_honest` | (2) |
| COB-3 | `linked_no_contradiction`, and in general form `Net.Linked.common` | lemma 2 |
| COB-3 | `Run.strong_gives_weak`, `fully_linked_senders` | lemma 1 |
| COB-4 | `Changing.one_order`, `Changing.times_rise`, `Changing.nothing_missing`, `Changing.no_due_change_missed`, `Changing.same_rules`: over changes of views. `Changing.meets_of_overlap` and `two_of_six`: how much may change at a time | not in the paper |
| COB-7 | `Broadcast.consistency` | proposition 3 |
| COB-7 | `Broadcast.reliability` | proposition 5 |
| COB-7 | `Broadcast.validity` | proposition 6 |
| COB-7 | `Broadcast.democracy` | proposition 9 |
| COB-7 | `Broadcast.censorship_resilience` | theorem 10 |
| COB-8 | `Binary.consistency` | proposition 11 |
| COB-8 | `Binary.validity`, `Binary.validity_healthy` | proposition 22 (strong validity) |
| COB-10 | `Value.consistency` | proposition 25 |
| COB-10 | `Value.validity` | theorem 30 |
| COB-7, COB-9 | `Broadcast.censorship_resilience_key`, for the addition of a coin key | theorem 10 |
| COB-9 | `Slots.same_below`: linked validators know the same coin keys for a slot. `Slots.key_vouched`: behind a ratified key stands an ALLOW | not in the paper |
| COB-9 | `Coin.same_coin`, `Coin.coin_agrees`, `Coin.rank_coin_agrees`: linked validators get the same coin | CRS consistency, 4.1 |
| COB-9 | `Coin.gets_signature`, `Coin.keys_answer`, `Coin.unblocked_gets_coin`: every unblocked validator gets the coin | CRS termination, 4.1 |
| COB-12, COB-15 | `Slots.one_order`, `Slots.ratify_same` | theorem 37, linearizability |
| COB-13 | `Slots.democracy`, in view of the same changes before | theorem 37, democracy |
| COB-11, COB-13 | `Slots.ratified_context`, `Slots.no_replay`, `Slots.supported_with_yes`, `Slots.operators_decide` | 4.4.1 |
| COB-14 | `Slots.valid_reaches_all`, `Slots.valid_finite` | proposition 31, lemma 34 |
| COB-15 | `Slots.times_rise`, `Blocks.effect_in_order` | not in the paper |
| COB-15 | `Slots.agreement`, provided that the runs of COB-10 end | theorem 37, agreement |
| COB-16 | `Slots.nothing_missing` | proposition 36 |
| COB-16, COB-17 | `Blocks.covers`, also with times that need no CHECKs | not in the paper |
| COB-17 | `Blocks.no_due_change_missed`, `Blocks.same_rules` for rule switches; `Blocks.one_per_slot`, `Blocks.slots_rise`, `Blocks.voter_knows`, `Blocks.not_before_wait` for all | not in the paper |
| COB-17, COB-21 | `Blocks.can_go_on`, `Blocks.start_leaves_time`: a next block is always possible until `Z + W + D` | not in the paper |
| COB-19 | `Slots.proof_agrees`, `Slots.proof_suffices`, `Coin.ratifier_signs` | not in the paper |
| COB-19 | `Replay.went_along`, `Replay.replay_right`, `Replay.replay_right_voted`: who applies the blocks from the start gets the same state at every height, and the right one | not in the paper |
| COB-17 | `Replay.not_its_own_admission`: the signature of a new validator never counts for the block that admits it, or an earlier one. `Replay.not_its_own_return`: the same for one that was removed and comes back | not in the paper |
| COB-20 | `Floods.honest_conts_fit`, `Floods.honest_all_count`, `Floods.restart_fits`: no CONT of an honest sender is dropped; `Binary.aux_once` and the other `*_once` for the types that count once | not in the paper |

`Example.lean` goes through all rules once with six validators, `t = 1` and `q = 5`, from the start block to an amendment in force in a block. One validator lies: its messages arrive first, differ between receivers and contradict each other. All five honest validators ratify the same (`all_ratify`), all five may vote for the block (`all_may_vote`), and nobody honest ever ratifies the liar's amendment (`liar_fails`). So the rules do not contradict each other. The honest messages all arrive in good order there, so it says nothing about delays.

The proofs follow the text whose SHA-256 is pinned in `lean-check.toml`.

## What is assumed

- **Signatures are safe.** A message that arrives from an honest validator was sent by it (`Step.deliver`).
- **Digests are safe.** The digest of an amendment stands for the amendment itself.
- **Messages arrive** between working validators, and working validators go on (`Run`). Only the claims about the end use this.
- **Views.** In all files but `Changing.lean` every validator has one view for all slots. `Changing.lean` allows another view for every slot (COB-4), under the condition `Changing.Stays`: in every slot a group that cannot be misled from outside and of which any two share a sound subset, and enough overlap from one slot to the next. Who lies and who works does not change.
- **A view names at least one subset** (`Net.some_subset`), as COB-2 demands. Its members stand in rising order, as the format of a view demands, so that equal subsets are equal lists.
- **The runs of COB-10 end** (`Slots.ValuesEnd`). Only `Slots.agreement` uses this. The paper proves it with probability 1. The conditions for it are proved. The number of validators is finite there.
- **A key has one valid signature on a tag** (`Coin.Scheme.unique`), as with BLS. From this and from the digest being a function, `Coin.coin_agrees` proves that linked validators get the same coins. Only `Coin.ratifier_signs` uses that.
- **`t + 1` good shares of one sharing give a signature** (`Coin.Scheme.combine`), and holders and dealers can sign (`Coin.Holders`). A sharing has a dealer, a key and a subset. Shares of two sharings do not mix.
- **The sharing works** (`Coin.Dealt`): if an unblocked validator vouches for a key, its share was dealt to one of its own subsets, and every working member of that subset has a share. This is what AVSS promises in the end; here the shares are there from the beginning. For the keys of the start block it is assumed directly that they answer.
- **The others take the coin too**: `Coin.unblocked_gets_coin` asks that every validator takes it that is reached through unblocked ones. A validator that already has its result no longer takes later coins. The messages for the coin run in a model of their own, joined to that of the slots only by the tag and by `Coin.Dealt`.
- **Behind every block stands the vote of a healthy validator** within reach (`Blocks.Voted`). Only the theorems on COB-17 and `Replay.replay_right_voted` use this.
- **The time does not fall from block to block** (`Replay.TimesRise`). Only the theorems on replay use this. It is a rule of the blocks.

**Nothing is assumed about secrecy or randomness of the coin.** For all theorems but those in `Coin.lean`, `Binary.finish_same` and `Slots.ratifier_signs`, every validator may even get another coin. COB-10 assumes nothing about COB-8 either: it contains its rules.

## What is not proved

- That COB-8 and COB-10 end with probability 1 (propositions 23 and 29).
- That the wait of COB-16 ends (proposition 35), and progress (theorem 37).
- That the coin is random and secret, that the sharing (AVSS) does what `Coin.Dealt` says, and the rules on pending and second keys (COB-9).
- That a coin still comes after validators have left or changed their views. The exact condition is `Coin.Answers`. It is proved only for a network that stays the same.
- Points 2 and 3 of COB-13 about the program, and the list of names and values (COB-11).
- That enough validators stay to hand out a proof (COB-19).
- Democracy, agreement in the end and the proofs of slots over changes of views. Democracy and agreement also speak about the slots below, so they need links there too.
- A network whose members are replaced one after another until none of the first ones is left. `Changing.Stays` asks for one group that is linked in every slot. A newcomer that checks an old slot with its own view (COB-19) may share no subset with those who decided it, and then no such group holds both. We know of no run in which this goes wrong, but it is not covered.
- That the Rust code follows these rules.

## Check it

```bash
cd formal/lean/cobalt-v2 && lake build
scripts/check-lean-formal-proofs   # from the root: pins, axioms, kernel replay
```
