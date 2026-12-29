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
| COB-4, COB-19 | `Changing.newcomer_not_misled`: a newcomer ratifies for an old slot what the first ones did, or nothing, if a line of linked ratifiers leads to it | not in the paper |
| COB-9 | `Coin.same_coin`, `Coin.coin_agrees`, `Coin.rank_coin_agrees`: linked validators get the same coin | CRS consistency, 4.1 |
| COB-9 | `Coin.gets_signature`, `Coin.keys_answer`, `Coin.unblocked_gets_coin`: every unblocked validator gets the coin | CRS termination, 4.1 |
| COB-9 | `Coin.start_key_answers`: when a key of the start block answers | not in the paper |
| COB-9 | `Keys.book_same`, `Slots.same_below`: linked validators have the same coin keys for a slot. `Keys.removed_key_never_returns`, `Keys.last_key_stays`. `Keys.leaving_is_safe`: once final blocks list all slots up to a removal, no later slot needs the removed key | not in the paper |
| COB-12, COB-15 | `Slots.one_order`, `Slots.ratify_same` | theorem 37, linearizability |
| COB-13 | `Slots.democracy`, in view of the same changes before | theorem 37, democracy |
| COB-11, COB-13 | `Slots.ratified_context`, `Slots.no_replay`, `Slots.supported_with_yes`, `Slots.operators_decide` | 4.4.1 |
| COB-14 | `Slots.valid_reaches_all`, `Slots.valid_finite` | proposition 31, lemma 34 |
| COB-15 | `Slots.times_rise`. `Blocks.effect_in_order`: validators among themselves, and rule switches and settings all together, take effect in the order of their slots | not in the paper |
| COB-15 | `Slots.agreement`, provided that the runs of COB-10 end | theorem 37, agreement |
| COB-16 | `Slots.nothing_missing` | proposition 36 |
| COB-16, COB-17 | `Blocks.covers`, also with times that need no CHECKs | not in the paper |
| COB-17 | `Blocks.no_due_change_missed`, `Blocks.same_rules` for rule switches; `Blocks.one_per_slot`, `Blocks.slots_rise`, `Blocks.voter_knows`, `Blocks.not_before_wait` for all | not in the paper |
| COB-17 | `Blocks.all_judge_alike`: if one healthy validator may vote for a block, every other one may, as soon as it is complete up to its `Z`. `Blocks.vote_uses_only`: a vote depends on the block, the chain, the ratified slots and the CHECKs alone | not in the paper |
| COB-17, COB-21 | `Blocks.can_go_on`, `Blocks.start_leaves_time`: a next block is always possible until `Z + W + D` | not in the paper |
| COB-19 | `Slots.proof_agrees`, `Slots.proof_suffices`, `Coin.ratifier_signs` | not in the paper |
| COB-19 | `Replay.went_along`, `Replay.replay_right`, `Replay.replay_right_voted`: who applies the blocks from the start gets the same state at every height, and the right one | not in the paper |
| COB-17 | `Replay.not_its_own_admission`: the signature of a new validator never counts for the block that admits it, or an earlier one. `Replay.not_its_own_return`: the same for one that was removed and comes back | not in the paper |
| COB-20 | `Floods.honest_conts_fit`, `Floods.honest_all_count`, `Floods.restart_fits`: no CONT of an honest sender is dropped; `Binary.aux_once` and the other `*_once` for the types that count once | not in the paper |

`Example.lean` goes through all rules once with six validators, `t = 1` and `q = 5`, from the start block to an amendment in force in a block. One validator lies: its messages arrive first, differ between receivers and contradict each other. All five honest validators ratify the same (`all_ratify`), all five may vote for the block (`all_may_vote`), and nobody honest ever ratifies the liar's amendment (`liar_fails`). So the rules do not contradict each other. The honest messages all arrive in good order there, so it says nothing about delays.

`KeyFaults.lean` keeps the faults of earlier rules for coin keys as small examples. `SettingFaults.lean` shows why a setting waits for every rule switch of a lower slot (COB-15).

The proofs follow the text whose SHA-256 is pinned in `lean-check.toml`.

## What is assumed

- **Signatures are safe.** A message that arrives from an honest validator was sent by it (`Step.deliver`).
- **Digests are safe.** The digest of an amendment stands for the amendment itself.
- **Messages arrive** between working validators, and working validators go on (`Run`). Only the claims about the end use this.
- **Views.** In all files but `Changing.lean` every validator has one view for all slots. `Changing.lean` allows another view for every slot (COB-4), under the condition `Changing.Stays`: in every slot a group that cannot be misled from outside and of which any two share a sound subset, and enough overlap from one slot to the next. Who lies and who works does not change.
- **A view names at least one subset** (`Net.some_subset`), as COB-2 demands. Its members stand in rising order, as the format of a view demands, so that equal subsets are equal lists.
- **The runs of COB-10 end** (`Slots.ValuesEnd`). Only `Slots.agreement` uses this. The paper proves it with probability 1. The conditions for it are proved. The number of validators is finite there.
- **A key has one valid signature on a tag** (`Coin.Scheme.unique`), as with BLS. From this and from the digest being a function, `Coin.coin_agrees` proves that linked validators get the same coins. Only `Coin.ratifier_signs` uses that.
- **`t + 1` good shares give a signature** (`Coin.Scheme.combine`), if they go with the same public shares of the same key and subset. ALLOW and every signed share name these public shares by their digest. Who counts signed shares can check them, so it knows the public shares.
- **Holders and dealers can sign** (`Coin.Holders`). That a dealer can sign alone is used only for a key that answers through its dealer.
- **Who vouches holds a good share** (`Coin.Truthful`), one that goes with the public shares it names, and it keeps answering while it works. That enough others hold theirs is proved from the number of ALLOWs. Nothing is assumed about how the shares came about, or that every member gets one.
- **The keys of the start block answer.** `Coin.start_key_answers` says when: `2t + 1` members of one subset show shares with the same public shares, and the honest ones among them do hold them.
- **The others take the coin too**: `Coin.unblocked_gets_coin` asks that every validator takes it that is reached through unblocked ones. A validator that already has its result no longer takes later coins. The messages for the coin run in a model of their own, joined to that of the slots only by the tag and by `Coin.Truthful`.
- **Behind every block stands the vote of a healthy validator** within reach (`Blocks.Voted`). Only the theorems on COB-17 and `Replay.replay_right_voted` use this.

**Nothing is assumed about secrecy or randomness of the coin.** For all theorems but those in `Coin.lean`, `Binary.finish_same` and `Slots.ratifier_signs`, every validator may even get another coin. COB-10 assumes nothing about COB-8 either: it contains its rules.

## For the draft on adding a coin key

These belong to [`docs/specs/cobalt-coin-dealing-v1.md`](../../../docs/specs/cobalt-coin-dealing-v1.md). The specification itself only removes coin keys. That is a special case of this model, so all theorems hold for it.

- `Slots.ratified_has_holders`, over changes of views `Changing.support_has_holders`: behind a ratified key stand `t + 1` unblocked holders in one own subset of an unblocked validator, who said so for this very slot.
- `Slots.allow_on_demand`: nobody honest vouches for a key that its dealer has not proposed for this slot. `Slots.allow_one_key`: and for one key of each dealer in each slot.
- `Keys.open_for_others`: a key stands in the way of no other change. `Keys.slots_for_keys`, `Keys.one_slot_each`: one key for each dealer, once, so keys win at most one slot for each dealer.
- `KeyFaults.lean`: faults of earlier forms of these rules, as small examples.

## What the model leaves out

Some limits on honest validators are not in the model: the counts and sizes of Appendix A, the checks of COB-11 and, in the draft, that a validator supports a key only if the dealer itself proposed it. The model allows honest validators more than the text does there. So what holds in every run holds for the text too. This is not so for what happens "in the end": a stricter rule could keep a validator from a step that such a theorem relies on.

Messages are values here, not bytes. How they are encoded, and that no two different ones have the same bytes, is not in the model.

## What is not proved

- That COB-8 and COB-10 end with probability 1 (propositions 23 and 29).
- That the wait of COB-16 ends (proposition 35), and progress (theorem 37).
- That the coin is random and secret, and how a dealer deals its key. `KeyFaults.Now.counting_each_c_holds` is one example of a sharing with two commitments, not a proof.
- That holders leave only as COB-9 (d) says. If they do, `Keys.leaving_is_safe` shows that no coin that is still open needs them, but only for views that stay the same.
- That a new coin key gets on the list in the end (the draft). It does not hold: other amendments can win slot after slot.
- That a coin still comes after validators have left or changed their views. The exact condition is `Coin.Answers`. It is proved only for a network that stays the same.
- Points 2 and 3 of COB-13 about the program, and the list of names and values (COB-11). These checks belong to the support of a proposal only. A voter that applied them to an amendment in a block could refuse for ever what the others accept.
- COB-18: a validator whose program cannot apply a change stops voting. That is a reason not to vote. It never makes a block invalid.
- That enough validators stay to hand out a proof (COB-19).
- Democracy, agreement in the end and the proofs of slots over changes of views. Democracy and agreement also speak about the slots below, so they need links there too.
- A network whose members are replaced one after another until none of the first ones is left. `Changing.Stays` asks for one group that is linked in every slot. A newcomer that checks an old slot with its own view (COB-19) may share no subset with those who decided it, and then no such group holds both. What a slot decided is safe even then (`Changing.newcomer_not_misled`). Times, full knowledge and the blocks are not covered, and neither is that the newcomer finds its proofs.
- That the Rust code follows these rules.

## Check it

```bash
cd formal/lean/cobalt-v2 && lake build
scripts/check-lean-formal-proofs   # from the root: pins, axioms, kernel replay
```
