# Why Cobalt: it has a way out where the XRP Ledger protocol has none

Example 9 of [Chase and MacBrough](https://arxiv.org/abs/1802.07242) has 102 validators and no liar. The first 51 listen to P1 to P101, the others to P2 to P102, so any two lists share at least 99 percent. The first group validates a ledger L, the second a ledger L′. This package proves two things about these 102 validators:

- **XRP Ledger protocol, as the paper describes it:** from that state no validator ever changes sides, and no new ledger is ever fully validated, whatever happens later.
- **Cobalt:** with the same lists and the same split, there is always a way to go on in which all 102 get the same result.

Lean 4.20, no library, no `sorry`, no axioms of our own.

| Claim | Theorem | File |
| --- | --- | --- |
| The split can be reached without a lie | `Xrp.split_reached` | Xrp |
| Nobody ever switches | `Xrp.never_switches` | Xrp |
| No new ledger is ever fully validated | `Xrp.never_validated` | Xrp |
| Both together, from the start | `Xrp.xrp_can_get_stuck` | Xrp |
| COB-8 is never stuck, in any finite, strongly connected network | `cobalt_binary_not_stuck` | Cobalt |
| COB-10 is never stuck, in the same networks | `cobalt_not_stuck` | Cobalt |
| Without a coin nobody gets a result | `no_coin_no_result` | Cobalt |
| The 102 validators: the lists are the same ones | `Example9.same_lists` | Cobalt |
| The 102 validators: never two different results | `Example9.one_result` | Cobalt |
| The 102 validators: never stuck | `Example9.not_stuck`, `Example9.split_not_stuck` | Cobalt |

## The XRP model

It follows algorithms 1 to 3 of the paper. A validator walks from a common ancestor of the ledgers last validated by those it listens to. It goes on to a child only if that child leads every other one by more than the uncommitted support. It switches to the ledger that it finds, unless that is an ancestor of its own. A ledger is fully validated with 80 percent, which is 81 of 101.

*Why it is stuck:* each side sees 51 of 101 on its own branch and 50 on the other. To switch, somebody would have to see the other branch ahead.

**Where the model is simpler than the paper**

- Deliberation is left open: a validator may build any child of its ledger at any time. That allows more. It also means that the split is reached by a free choice, not by a run of algorithm 1. The paper assumes the split too.
- In the split, every validator has heard the newest validation of everybody it listens to. The paper assumes this without saying so. Later validations may be late, or never arrive.

`five_switches` checks the rule itself: with one common list, a validator on the weaker side does switch.

**Compared with rippled 3.1.3** (commit `46b241ace`; `LedgerTrie.h` · `getPreferred`, `Validations.h` · `getPreferred`, `ValidatorList.cpp` · `calculateQuorum`). The rule in the code is the one of the paper. Differences:

- The code starts its walk at the root of its tree, the paper at the last common ancestor. The model allows both.
- The code drops a validation about three minutes after it was signed. The model keeps the last one for ever. So the proof does **not** cover a rippled network in which messages are lost for minutes. There a validator could see one side vanish, and switch.
- An operator can set another quorum by hand, and a list of unreliable validators can lower it to 60 percent. That would be 61, still more than 51. The model has 80 percent only.

## The Cobalt model

`CobaltV2/` holds six files of `../cobalt-v2`, byte for byte, because a package here may not depend on another. Each validator has two essential subsets: the 100 validators that both lists share (t = 33, q = 67), and its whole list from the XRP example (t = 33, q = 68).

"Not stuck" means: **from every state that the protocol can reach, there is a continuation in which every unblocked validator gets a result.** In that continuation

- only unblocked validators act, each by its rule, and only messages really sent arrive, at those who listen,
- whoever has a result has stopped, up to a FINISH that it still owes,
- in COB-10, only values that a healthy validator held for valid become valid for others.

Before that state, liars may have done anything.

**What it needs**

- **Messages arrive and working validators go on.** The theorem says that a way out exists, not that it is taken. If messages never arrive, nothing is decided.
- **Coins come.** A coin that nobody has drawn yet may be anything in the model, and in COB-8 it falls well. If a coin key is dead, no coin comes and nothing is decided (`no_coin_no_result`, and the limits in the specification).
- **Linked validators get the same coin** in a round (COB-9). Without this two validators could send different FINISH messages, each sends only one, and COB-8 could stay open. That is an argument by hand, not a theorem.
- **Two values never have the same rank** (COB-10). This is the safety of the digest.
- **Some healthy validator holds a value for valid** (COB-10). In COB-14, `Slots.valid_reaches_all` of `../cobalt-v2` gives this to all.

**Not proved:** that the end comes with probability 1, how long it takes, and anything about the Rust code. The two protocols also decide different things: the XRP Ledger protocol decides ledgers, Cobalt decides amendments to the rules.

## Check it

```bash
cd formal/lean/cobalt-not-stuck && lake build
```
