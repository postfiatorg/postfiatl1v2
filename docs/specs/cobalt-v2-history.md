# Cobalt: earlier documents, tests and checks

This page belongs to the [Cobalt specification](cobalt-v2.md), which is the only one for this repository. It says what happens to the older texts and what the tests of August 2026 showed. Where the older texts and the paper differ, the paper decides.

## Documents

| Document (August) | What still holds | What happens to it |
| --- | --- | --- |
| [Research specification](../governance/cobalt-research-spec.md) | Consensus orders blocks, Cobalt governs. Old rules check before new ones count. Undoing is a new step forward | Replaced, kept as history. Its limit to validators and trust graphs ends (COB-11) |
| [Live deployment](../governance/cobalt-live-deployment-research-spec.md), [activation](../governance/cobalt-activate-or-retire-research-spec.md) | A change is tried on a copy of the chain first | Replaced, kept as history |
| [Independent operators](../governance/cobalt-independent-operator-proposal-path-research-spec.md) | Nobody may claim independent operators before six separate ones run the validators and one of them has made a proposal without our help | Kept as the condition for that claim. Anybody proposes now, and COB-10 chooses, not a hash |
| [Cobalt](../governance/cobalt.md), [implementation](../governance/cobalt-implementation.md), [transition proof](../governance/cobalt-transition-safety-proof.md) | They describe the present code | History from block C on |
| [Consensus v2](consensus-v2.md), [Finality](../architecture/finality.md) | Everything about blocks, except that a stalled Cobalt never stops them (COB-17) | The parts on Cobalt end at block C. The overlap test between old and new committees goes: the paper has none, and no height belongs to both (COB-17) |
| [Adversarial tests](../governance/cobalt-adversarial-verification-research-spec.md) and [results](../governance/cobalt-adversarial-verification-results.md) | The attacks, as test cases for the new code. E1 supports COB-2 and COB-3 | Kept as history |

Three things differ from the older texts:

- **Scope.** They allowed Cobalt only validators and trust graphs. The paper speaks of protocol rules in general, so rule switches and settings belong to it too (COB-11).
- **Blocks.** They promised that a stalled Cobalt never stops the blocks. With the paper's protocol, blocks stop if an accepted proposal stays undecided for the longest lead time (COB-17).
- **Overlap of committees.** The old witness demanded that the old and new committees share more members than may lie. The paper has no such rule. No height belongs to both committees (COB-17).

## Tests of August 2026

They ran on local copies and on the old test network `postfiat-wan-devnet-2`, not on `postfiat-testnet-1`.

| Test | Result |
| --- | --- |
| E1 trust graphs | Three separate programs judged 10,240 graphs alike |
| E2 lying validator | No contradicting result in 442,368 message schedules |
| E3 recovery | 42 false histories refused, 6 interrupted recoveries completed |
| E4 load on governance | 500 blocks on local machines, no stop, 0.45% slower at the 95th percentile |
| E5 live handover | Nine forbidden attempts refused, one with a stolen key. One return was bound to a wrong graph and had to be repeated |
| E6 operators | A design only. One operator held all validators |

Their participant signs all its messages at once and does not wait for support. So E2 to E5 are no evidence for COB-7 to COB-16, and these rules have to be tested anew. E1 supports COB-2 and COB-3.

An earlier test, `six-divergent-local-quorums`, says nothing for Cobalt against XRP's protocol: two groups of three with no common member can also decide differently under the paper's Cobalt. The halt came from an extra check of our own.

The sources are the [test plan](../governance/cobalt-adversarial-verification-research-spec.md), the [results](../governance/cobalt-adversarial-verification-results.md) and `benchmarks/cobalt-adversarial-verification/`.

## Further examples

They continue part 8 of the specification.

**The start.** Block C has the time 12:00:07. Two minutes earlier is 11:58:07, so it names Z = 11:58:00. The first T is 12:00:15. A block at 12:00:10 needs a Z from 11:58:00 to 11:58:10 and names 11:58:00 again. No amendment can have such an early time. From 12:02:15 on, a block can name Z = 12:00:15.

**Two good proposals.** A and B are both proposed for slot 7, and all support both. Some send ELECT(A), others ELECT(B), so all send CONT({A, B}), and question 0 ends with 0. All take the coin, rank both values and enter round 1 with the one that ranks lower, say B. B is ratified for slot 7. A can be proposed again for slot 8, and the operators are asked again.

**A coin of the six.** Validator 1 is the dealer of a key with t = 1. The polynomial is a line, and validator i holds its value at i. For a coin, validators 2 and 5 sign the tag with their shares. From these two signatures anybody in the subset computes σ = (5σ₂ − 2σ₅) / 3, the signature of the key. If validator 1 is gone, nothing changes. The key is dead only if at most one other member is left as well.

## Programs that check the numbers

**Support (COB-2, COB-3) and the 102 validators.** The program tries every set of liars and every way to send in small subsets. The two facts of COB-3 fail exactly where COB-2 forbids the numbers.

```python
from itertools import combinations, product

def contradiction(n, t, q):
    """Can two receivers each count q members for contradicting messages?"""
    for liars in range(t + 1):                      # members 0 .. liars-1 tell both what they like
        for sent in product("AB-", repeat=n - liars):   # honest ones send A, B or nothing
            if liars + sent.count("A") >= q and liars + sent.count("B") >= q:
                return True
    return False

def too_weak(n, t, q):
    """Can q members have sent it, and q others work, with only t in common?"""
    groups = [set(g) for g in combinations(range(n), q)]
    return any(len(a & b) <= t for a in groups for b in groups)

for n in range(1, 7):
    for q in range(1, n + 1):
        for t in range(n + 1):
            allowed = t < 2 * q - n
            assert contradiction(n, t, q) == (not allowed) == too_weak(n, t, q), (n, t, q)

def sound(n, t, q): return t < 2 * q - n and 2 * t < q
assert sound(6, 1, 5) and sound(100, 33, 67) and not sound(100, 34, 67)
```

**Sizes of the messages (Appendix A)**, with the signature of 4,627 bytes, for the chain ID `postfiat-testnet-1`:

| Object | Bytes |
| --- | ---: |
| ECHO or READY | 4,819 |
| CHECK, empty / with one pair | 4,749 / 4,805 |
| AUX | 4,748 |
| Largest proposal (addressed add, longest chain ID) | 12,533 |
| Proof of a slot from one sender, decided in round 0, without the Cobalt key | 14,342 |
| Largest view (1,000 subsets of one member, longest chain ID) | 42,794 |

An empty CHECK from each of five others every 15 seconds makes 1.6 kB a second. All six validators' CHECKs of two minutes take 227,952 bytes. If Z stands still, they grow until the blocks stop, with D at two weeks to at most 2,297,984,112 bytes.

```python
def chain(id_bytes=18): return 1 + id_bytes + 48 + 4
SIG = 4627
head = chain() + 32 + 8 + 1
assert head + 32 + 48 + SIG == 4819                              # ECHO, READY
assert (head + 8 + 2 + SIG, head + 8 + 2 + 56 + SIG) == (4749, 4805)
assert head + 4 + 4 + 1 + SIG == 4748                            # AUX
largest_amendment = chain(64) + 8 + 48 + 1 + 1 + 32 + 2592 + 64 + 2 + 256 + SIG
assert largest_amendment == 7748
assert chain(64) + 32 + 8 + 1 + largest_amendment + SIG == 12533
view = lambda sizes: chain(64) + 32 + 8 + 2 + sum(6 + 32 * n for n in sizes) + SIG + 8
assert view([1] * 1000) == 42794 and all(view([n] * (1000 // n)) <= 42794 for n in range(1, 1001))
accept, answer, result = head + 48 + 8 + SIG, head + 4 + 4 + 1 + SIG, head + 4 + 56 + SIG
assert accept + answer + result == 14342                         # proof of a slot, round 0
assert (8 * 6 * 4749, (14 * 5760 + 8) * 6 * 4749) == (227_952, 2_297_984_112)
assert 5 * 5760 * 4749 == 136_771_200
```
