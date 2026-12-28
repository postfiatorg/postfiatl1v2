# Cobalt: adding a coin key

**Draft, not needed for the start.** Nobody builds this now. It is known to have gaps, listed at the end, and gets its own checks later. The [Cobalt specification](cobalt-v2.md) does not depend on it. It knows only the coin keys of the start block, less those removed (COB-9). Until this procedure is finished, no coin key can be added.

Words and formats are those of the Cobalt specification. n, t and q are the numbers of a subset S, d is the dealer and p the public key.

## 1. The way of a new key

The dealer deals shares of its secret (part 2) and pays for that (part 3). The members that got their share vouch for the key (part 4). Then it is added by an ordinary amendment (part 5). Each validator may get one coin key, once for its ID.

## 2. Dealing

The dealer draws a secret with a public key p. It shares the secret out in each of its subsets with n ≥ 3t + 1, with new random coefficients for each. The protocol is AVSS of [Cachin and others (2002)](https://eprint.iacr.org/2002/134) in the form of [Kate and Goldberg (2009)](https://cypherpunks.ca/~iang/pubs/DKG.pdf), figure 1. Its authors have proved it only against attackers who choose at the start which members to control.

1. The dealer chooses a random symmetric polynomial f in two variables, of degree t in each, with the secret as f(0, 0). The matrix C holds every coefficient times the base point, so C(0, 0) is p. Member i gets C and the polynomial f(i, y) in a DEAL.
2. There is **one sharing for each dealer and subset, ever.** Member i answers only the first DEAL of this dealer for this subset. It goes on only if the subset has sound numbers (COB-2) with n ≥ 3t + 1 and holds the member, C is symmetric, that is C(j, l) = C(l, j) for all j and l, the polynomial fits C, and the dealer has paid (part 3). Then it sends each member m an ECHO with C and the point f(i, m).
3. From each sender a member counts the first ECHO and the first READY for this dealer and subset, separately for each symmetric C, whatever key C(0, 0) is. This does not depend on which DEAL it answered. After ⌈(n + t + 1) / 2⌉ ECHOs with the same C and correct points, or t + 1 such READYs, it computes its polynomial from these points. It sends each member m a READY with C and the point for m, if it has not sent a READY for this dealer and subset yet.
4. After 2t + 1 such READYs, its share is f(i, 0). The commitment of COB-9 is the column C(0, 0) to C(t, 0).
5. On every new connection each side sends a HELP, right after GET-MESSAGES (COB-5). It names nothing. The other side then sends again what it has sent, or would have sent, to this member in every sharing that it still keeps and whose subset holds both: as a dealer the DEAL, as a member its ECHO, if it answered a DEAL, and its READY, if it sent one.
6. For each sharing a member keeps the C and the polynomial behind its ECHO, those behind its READY, and its share. The dealer keeps f. They drop all this once final blocks list another key of this dealer or the removal of this key, or when a holder leaves by COB-9 (d). For ever a member keeps only a mark that it has answered a DEAL of this dealer for this subset, and that it has sent a READY. It never does either a second time.

*Why:* of the 2t + 1 READYs, t + 1 come from honest members and so reach everybody. No two C can both get enough ECHOs, because every honest member sends only one. If a member counted only the C of its own DEAL, others could finish without it (`KeyFaults.Now.counting_each_c_holds`, an example).

## 3. Payment

A member takes part only if the dealer is on its own trusted list and has paid. For each subset it deals to, the dealer first sends an ordinary PFT payment. The receiver and the amount do not matter, because only the memo and the burned fee count. The fee contains, on top of the payment's own cost, F for every started 512 bytes of each of the n DEAL messages, counted with the signature but without the 4 bytes of the length. What counts is the F in force in the block that holds the payment. Members take part once the payment is in a final block. F would be a new setting (COB-11), starting at the chain's ordinary price for 512 bytes.

The data field of the memo holds the digest, with `postfiat.cobalt.deal.v2`, of Chain, dealer (32), public key (96) and digest of the subset (48). Type and format stay empty.

*Why:* the paper lets nodes charge "a modest fee" (paper 2).

## 4. Vouching

A member that has its share vouches in every slot anew. For its lowest slot k that it has not ratified, it sends ALLOW(d, p, S, a), where S is the subset to which its share was dealt and a is the digest of the commitment. It does so only if

1. S is one of its own essential subsets in its view for slot k,
2. its share fits the commitment, and the first point of that is p,
3. d has never had a key on the list, and p has never been on it, and
4. it has the proposal "add p for d" for slot k, as INIT from d or by weak support for its ECHO. In each slot it vouches for one key of d, the first such proposal it gets.

ALLOW counts for slot k only. A holder that wants to leave stops vouching. Besides what COB-9 (d) asks, it waits until final blocks list every slot up to the highest one for which it has sent ALLOW.

## 5. Adding

The dealer proposes the amendment "add p for d" for slot k by INIT. Only d can propose a key for d. A validator supports it without asking its operator, as an exception to COB-13 and COB-20 (1), if

1. 2t + 1 members of S have sent it ALLOW(d, p, S, a) for slot k, all with the same a, where S is one of its own essential subsets in its view for slot k,
2. it holds the commitment with digest a, with t + 1 points and p as the first, and
3. d itself has proposed it, d has never had a key on the list, and p has never been on it.

A validator without the commitment asks for it those that sent it the ALLOW (GET-COMMITMENT), and checks the digest. If another amendment wins the slot, the dealer proposes again for the next one, and the members vouch again. A key that is added counts from the next slot on.

*Why 2t + 1 with the same a:* at most t of them lie, so t + 1 honest members hold shares in that very slot (`Slots.ratified_has_holders`, over changes of views `Changing.support_has_holders`), and shares with one commitment give the signature. *Why each slot anew:* otherwise an old ALLOW could add a key long after its holders have gone.

*Where this differs from the paper* (appendix B):

- **One key for each ID, once.** The paper does not say whether a key can be replaced. So keys win at most one slot for each dealer (`Keys.slots_for_keys`, `one_slot_each`).
- **Vouching counts for one slot and needs 2t + 1.** In the paper t + 1 are enough, and for good.
- **Keys do not go first.** In the paper nothing else is supported until a key that has been accepted is in. We leave this out, because one liar could use it to stop everything (`Keys.open_for_others`). The price is that a new key can be kept out for as long as other amendments win.

Also proved: nobody honest vouches for a key that its dealer has not proposed for this slot (`Slots.allow_on_demand`), and in each slot only for one key of each dealer (`Slots.allow_one_key`). The theorems are in the package of the Cobalt specification.

## 6. Formats

| Type | Fields |
| --- | --- |
| 14 ALLOW | Dealer (32). Public key (96). Digest of the subset (48). Digest a of the commitment (48) |
| 17 DEAL | The subset, as in the view. C: k × k points (96 each) with k = t + 1, row by row. f(i, y): k numbers (32 each) |
| 18 DEAL-ECHO, 19 DEAL-READY | Dealer (32). The subset, as in the view. C as in type 17. The point f(i, m) (32) |
| 28 HELP | Nothing |
| 29 GET-COMMITMENT | Digest a (48) |
| 30 COMMITMENT | Number of points (u16), points (96 each) |

All but type 14 have slot 0. The amendment has kind 4 with the code 1 (add). The digest a is `postfiat.cobalt.commitment.v2` of Chain, the number of points (u16) and the points (96 each). A type 14 counts only if S is one of the receiver's own subsets in its view for that slot and the sender is a member of it, and only the first for each slot, dealer and subset. Types 17 to 19 carry secrets. Only their own sender sends them, to one member each, over an encrypted connection. From each sender a receiver counts the first of each of them for each dealer and subset. For the chain ID `postfiat-testnet-1`, a DEAL to six members with t = 1 has 5,385 bytes with its signature.

The polynomial a(y) of member i, with coefficients a_l from the lowest power up, fits C if a_l × G = Σ_j i^j × C(j, l) for every l. A point α from member m is correct for member i if α × G = Σ_j Σ_l m^j × i^l × C(j, l). Here G is the base point of G2, and j and l run from 0 to t. A receiver refuses a number that is not smaller than the order of the group.

## 7. Open points

1. **Messages that come too early are lost.** A member that does not have the final block with the payment yet, or does not have the dealer on its trusted list yet, refuses the messages of the sharing. HELP is sent only on a new connection, so they may never come again. Then this member gets no share, without any liar.
2. **A dealer outside its own subset** does not send its DEAL again on HELP, because the subset does not hold both sides.
3. **Invented subsets.** A liar can pay for many sharings in subsets that nobody has in a view. Members keep them for ever and send them again on every new connection.
4. **A dealer whose view changes** should be able to deal the same secret to its new subsets. How members outside the old subsets learn enough to vouch is not worked out.
5. **Not all members may trust the dealer.** A member takes part only if the dealer is on its own trusted list. In a subset with honest members that do not trust the dealer, fewer than 2t + 1 may be left to vouch.
6. **SHARE and later keys.** The SHARE of the core names no commitment, because the start block lists them. For a later key a receiver has to learn which commitment counts.
