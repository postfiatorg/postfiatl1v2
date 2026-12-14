# Post Fiat: A Buy-Side Internet of Value

A fund reports ten million dollars in net assets and 100,000 shares. Each share appears to be worth $100. Now suppose the fund has issued another 1,000 shares on a second ledger and left them off the register. The same assets back only $99.01 per share, rounded to cents. A perfectly accurate proof of the ten million dollars would still support the wrong price.

Post Fiat is a ledger where authorized validators check transfers of financial claims. The “buy side” means investors and the managers who invest on their behalf. The goal is for them to carry evidence of ownership, valuation and settlement between venues. What should a fund manager require before accepting the next order?

**The ledger can reject an order that would leave reported backing below required claims. It cannot discover the missing 1,000 shares on its own.** A manager needs an independent register of claims across venues before relying on that price. This paper separates the checks implemented today from that proposed reconciliation and shows what each would catch.

## 1. Scope, guarantees and trust boundaries

A **NAVCoin** represents a unit of exposure under an issuer's valuation rules. Net asset value (NAV) is the value of assets less liabilities per unit. The issuer defines the rights attached to the unit, including who may redeem it and on what terms. Validators check the ledger rules that govern it. A custodian still controls any securities held outside the ledger.

**CODE** describes an implementation at `117110071`. The numbered rules summarize acceptance conditions for the stated profiles. **SPEC ONLY** describes an economic model or proposed extension. **LIVE** would require separate evidence of deployment, configuration and operation. This paper makes no such claim. See [Network Status](status/network-status.md) for operational reporting.

| A holder asks | What the ledger can establish | What the holder must establish separately |
| --- | --- | --- |
| What backs my units? | A specified calculation used the committed inputs and matched the configured proof and accounting rules. | The custodian controls the assets, recorded all debts and avoided pledging the same assets elsewhere. |
| Can I leave? | A claim was recorded, or a particular settlement actually executed. | There is enough accessible cash and the issuer can honor any remaining obligation. |
| Who can see the trade? | A shielded exchange can verify both legs without publishing the note openings. | Timing, public entry and exit, counterparties or network records may identify the trader. |
| Is the payment final? | A particular committee certified a block or a particular payment order. | Which evidence makes the output usable, who controls the validators and whether recovery remains available. |

The analysis assumes an authentic starting ledger, secure keys, correct implementations and the stated bounds on dishonest validators. A corrupt price source can mislead honest validators. A committee that stops signing can interrupt settlement even if every balance is correct.

### 1.1 Follow a redemption through the ledger

Use a hypothetical fund with $7 million in equities, $3.2 million in cash and $200,000 in liabilities. Of the cash, $700,000 is available for immediate on-ledger settlement. The resulting $10 million is an illustrative balance sheet, independent of any deployed issuer.

Each unit needs four records. The **asset** identifies the exposure. The **methodology** specifies how to value it. The **custody record** identifies who holds the backing. The **settlement record** identifies where the unit can move. Separating these records lets an auditor ask whether a token changed hands, a new claim was created, or a custodian actually paid cash.

Consider an investor redeeming **50 shares at $100** with no fees. Follow the ordinary public path under the reserve and ordering profiles below.

1. **Set the price.** The issuer submits a reserve proof. Validators combine its net assets with eligible ledger deposits. Once finalized, the resulting price can support orders within its time and volume limits (R1–R3). The manager separately reconciles the external register (R4).
2. **Record the claim.** The investor authorizes a redemption. In a block containing that request, execution checks the price and remaining capacity. With the full $10,000 allowance available, the debit consumes $5,000 of it and creates a $5,000 obligation (R5).
3. **Verify the record.** A holder checks the Consensus v2 certificate for the block and verifies the execution result. A certified block can contain a rejected request. If the committee changed, the holder also needs an authenticated membership history. Cobalt checks proposed changes to trust relationships (R9–R10).
4. **Collect payment.** The investor still needs evidence that the cash leg settled. For a bridge release, reconcile the ledger settlement with the credit at the destination. Until then the investor has a claim.

Other paths answer different questions. Asset-Orchard lets holders exchange private notes (R7–R8). FastPay certifies transfers of eligible coins and FastSwap coordinates a swap decision (R11–R12). None is a required stage in this public redemption or evidence of a custodian's payout.

### 1.2 How a reserve observation becomes a price

**R1 · Authenticate the observation (CODE).** Under the SP1 NAV reserve profile, an issuer or reserve operator submits a packet for one epoch, a numbered valuation period. SP1 proves execution of a designated program. The ledger verifies its Groth16 proof against the configured program key. The 584-byte public statement begins with `PFNAV001` and big-endian version 1.

The statement binds the genesis, asset, proof profile, valuation policy, source list, unit, epoch and observation interval. It classifies quantity evidence separately from valuation evidence. A verified holding can still have an estimated price. Each classification must account for all 1–64 sources. Net assets must equal gross assets less liabilities. A profile excluding issuer-controlled sources rejects any controlled quantity count, valuation count or value.

**R2 · Reconcile supply and backing (CODE).** The proof reports a base value. The ledger adds an **overlay** for eligible backing received outside that base. Use the observation's start height b and end height c. Read the saved ledger at c. Include subscription allocations retired for issuance after b and principal credited after b on eligible settlement routes. A route specifies how value moves between assets or ledgers.

For b = 90 and c = 100, a credit at 90 stays out of the overlay. A qualifying credit at 91 enters it. A credit at 101 is absent from the snapshot. The issuer must exclude the credit at 91 from the base or the same money could count twice. The packet binds the proof and the ledger adjustment. The adjustment cannot exceed 10% of base net assets or 100,000 whole valuation units, whichever is smaller. Its increase over the preceding adjustment cannot exceed 10,000 units.

Let A be the combined assets in valuation atoms, S the authorized share atoms and U the number of share atoms in one NAVCoin. An atom is the smallest integer unit. For S greater than zero, the price F in valuation atoms per whole share must satisfy

```text
F = floor(A × U / S) > 0
issued inventory ≤ S
ceil(S × F / U) ≤ A
```

For zero supply the overlay must be zero and F must equal one whole valuation unit in atoms. For the example fund at six decimals on both sides, A = 10,000,000,000,000 and S = 100,000,000,000. With U = 1,000,000 the result is F = 100,000,000, or $100. If the extra 1,000 shares in the opening example are visible in issued inventory, the packet fails the inventory check. If nobody reports them and no connected record exposes them, the check cannot discover them.

**R3 · Limit reuse of a price (CODE).** The executor reads the saved ledger projection at cutoff c. Submission must follow by 1–10 blocks. Finalization requires an eligible submitted packet and expiry of any challenge window. A priced write must match the finalized packet and still have sufficient backing. Block c + 100 is the last possible use under the hard age limit. A profile or route can expire earlier.

The executor checks the trial state after each write. It adjusts authorized supply for shares created and retired, deducts redemption obligations from available assets and counts both purchases and redemptions toward a gross limit of 10,000 whole valuation units. A direct mint uses existing authorized capacity. A route subscription can expand it. Switching routes cannot refresh the limit.

Take a separate one-dollar fixture. The ledger starts with 101,000 units, adds 5,000, redeems 2,000 and adds another 3,000. It now owes 107,000 units. The gross movement is 10,000. A further redemption of 10 lowers the net obligation but fails `nav_epoch_flow_exceeded`. This protects the price boundary at the cost of immediate access.

### 1.3 Supply perimeter, cohort-segregated redemptions, and the cash leg

**R4 · Count each claim once (SPEC ONLY reconciliation model).** At a common cutoff, classify each unit by its current economic owner and location. In this model a locked unit backing a foreign token counts only through that token. An uncompleted transfer occupies the in-flight category until the destination credit or source refund is confirmed.

```text
native + shielded + external + in flight = authorized claims
70,000 +   12,000 +   15,000 +     3,000 = 100,000
```

The overlay includes matching shielded inventory. A bridge receipt verifier can authenticate a specific receipt against a finalized block. Neither proves completeness of this four-way register across every external venue. Reconcile identifiers as well as totals. One missing claim and one duplicate of equal size can cancel numerically.

**R5 · Distinguish a redemption from payment (CODE).** A direct redemption debits the owner's balance and records the amount, price and epoch. The overlay accounts for that obligation immediately. A later refresh must preserve the claim. A retired allocation is a record of backing already used for issuance. Settlement against it checks the amount, prior releases and available receipt capacity. Replaying a settled claim must fail. An outstanding claim can therefore coexist with an updated NAV.

**Cash reconciliation.** Suppose a bridge holds 1,000 cash tokens. The register shows 850 outstanding, 100 deposited but awaiting credit and 50 burned but awaiting release. All 1,000 are spoken for. Paying the 50 reduces both custody and pending releases. Cancelling the burn and restoring 50 outstanding instead leaves custody unchanged. Counting the restored balance and the pending release together would overstate the liability.

**Who pays for an illiquid exit? (SPEC ONLY)** Suppose holders of 10,000 shares request a total of $1 million. This is a queue. At $100 a share, R3 admits at most 100 shares per fresh $10,000 allowance, even with no subscriptions. Processing the queue would require at least 100 such allowances at a constant price. For the cost comparison alone, hold the mark fixed and aggregate the sales. Suppose selling their proportional portfolio yields $990,000 after costs. Spreading the $10,000 shortfall across all shares charges continuing holders $9,000. A segregated redemption would lock the departing shares, assign the realized proceeds to that group and retire the shares upon settlement. They receive $99 each. The remaining $9 million still backs 90,000 shares at $100. This requires enforceable segregation, an agreed allocation of costs and a procedure for failed sales. The ledger claim alone supplies none of those terms.

### 1.4 Liquidity, stale prices and the cost of dealing

**How much cash can leave? (SPEC ONLY)** Consider a policy that counts equities at 80% for liquidity and at full market value for NAV. Cash counts at par. The fund's liquidity measure is `0.8 × $7m + $3.2m − $0.2m = $8.6m`. Require at least 85% of net assets after each withdrawal. For cash payment r,

```text
8,600,000 − r ≥ 0.85 × (10,000,000 − r)
0.15 × r ≤ 100,000
```

The policy permits at most $666,666.66 in whole cents, or 6,666 whole shares at $100. Paying out the full $700,000 would leave $7.9 million against $9.3 million, about 84.95%. Even the smaller policy limit is only an upper bound. R3 can restrict an actual transaction much sooner. Starting again from the original balance sheet, adding equities worth x consumes five cents of liquidity headroom per dollar. The same policy caps that addition at $2 million.

**What if the market moves first? (illustrative)** Suppose the true price rises to $102 while the last verified price remains $100. Assume the route admits a subscriber who buys 100 shares for $10,000 before fees, using the entire gross allowance. The combined fund is worth $10,210,000 across 100,100 shares. The original holders lose about $199.80 in aggregate relative to their pre-trade mark. That amount accrues to the new subscriber. An age limit reduces the time available for this trade. It cannot bound a price jump.

An alternative issuer policy could commit orders before the next observation and settle only at the new price within each buyer's limit. Buyers would bear more price uncertainty. A missed valuation would delay execution. This forward-pricing proposal is **SPEC ONLY**.

**Route arithmetic (CODE).** After vault-safety activation the base inflow rounds up and the base outflow rounds down before the route multiplier. One share valued at 901,031.13 settlement atoms costs at least 901,032 base atoms to subscribe. A redemption at 9,995 basis points pays `floor(901,031 × 9,995 / 10,000) = 900,580`. A minimum of 900,581 rejects the trade. This single atom matters when an order can be split repeatedly.

### 1.5 What an independent observer can challenge

A proof can preserve the privacy of a calculation while the public learns its totals. The observer's harder problem is identifying what was left out. Consider two issuers presenting the same $1 million custody balance. Each statement can be authentic. Two separately valid proofs can still leave $2 million of claims backed by only $1 million.

**What can a creditor check?** Reconcile three records at the same cutoff, in the same units for each asset.

1. **Asset attestation (CODE).** Verify the source signatures or attested transcript against the governed route, observation window and reserve proof public values. The route check excludes reuse of a registered custody source across issuers. It cannot discover an undisclosed lien, an unregistered alias or a liability outside the submitted records.
2. **Public liabilities (CODE).** Reconcile issued supply to outstanding units across public balances, escrow and other custody, including each shielded reserve and collected fees exactly once. Deposits and exits reclassify backing. Only authorized creation and retirement change issued supply. Count unpaid redemption obligations against available assets even after the shares have been retired. Check the per-asset turnstiles in R8 separately. A surplus in one asset cannot cover a shortfall in another.
3. **Creditor inclusion (ROADMAP).** A Provisions-style extension would publish a signed Merkle-sum root per issuer, asset and cutoff. Each leaf commits to a unique blinded creditor identifier and a nonnegative balance. Internal hashes bind both child hashes and checked sums. Give each creditor its opening and ordered sibling hashes and sums to recompute the root and total. Require range and no-overflow proofs for hidden amounts, reconcile the root total against the public register without double counting, and compare eligible controlled assets against all included claims. A missing creditor must be able to dispute omission. Even a valid path proves inclusion of only that claim. The current reserve proof issues no such receipt.

**R6 · Determine whether a challenge can halt the asset (CODE).** The active SP1 reserve profile in R1 verifies the proof on submission. A challenge transaction against that packet fails with `nav_packet_consensus_verified`. A manager who finds missing shares cannot rely on this transaction to stop trading.

On a profile that permits challenges, a holder can instead risk a bond to halt the asset before a disputed price takes effect. The challenger must meet the profile minimum and maintain the account reserve after paying. The executor marks the packet challenged and halts the asset. A second challenge to that packet fails.

At finalization the executor resolves nonzero challenge bonds for that asset through the finalized epoch. If a different packet wins **in the same epoch**, the challenger gets the bond back. Otherwise the issuer receives it, even if the issuer skipped the disputed epoch. The executor clears each bond after crediting it. The potential benefit to the holder is preventing a bad trade. There is no bounty for detecting an omission.

### 1.6 What a private exchange proves

A shielded note is a claim whose details can be opened by its holder. A public commitment fixes those details. A nullifier marks a note as spent without publishing the opening. **Asset-Orchard** uses these records to exchange two assets in one action.

**R7 · Verify both legs (CODE).** Select the circuit for the execution height. Check the chain domain, spend authorizations, pinned verification key and proof. The node requires zero swap action fee, a retained tree root, unused nullifiers and fresh output commitments. It checks accounting records against the verified action and requires equal input and output commitment sums. A bad proof or a failed check prevents the swap from applying.

The pricing circuit has a useful counterexample. In this test, pfUSDC and pNOK are the two asset identifiers. At a ratio of 21/2,000,000, 20,000,000 pfUSDC atoms exchange for 210 pNOK atoms. Changing both sides of the pNOK transfer to 211 still conserves each asset. It fails the price constraint. This mock-prover example separates a correctly priced exchange from a merely balanced exchange.

**R8 · Keep public inventory by asset (CODE).** For ordinary entry and exit, the pool adds deposits and subtracts withdrawals independently for each asset. Start with 1,000 atoms of A and 500 of B. After withdrawing 400 A, a request for 601 A fails `asset_orchard_accounting_underflow` and leaves both balances unchanged. A withdrawal of 600 A passes this check. Surplus B cannot pay a claim on A.

This cap limits public extraction. If a proof system failed, a counterfeit note could still consume real inventory before a legitimate holder exits. Amounts, timing and destination accounts can also identify thinly traded flows. One holder's disclosure proves nothing about all other positions.

**Two pools, two risk limits.** The genesis PQ pool identity is `PFT-PQ-SHIELDED-POOL-V1` in `crates/types/src/pq_payment.rs`. Chain, genesis and protocol version bind its payment context. Domain eligibility, governance activation and freezes still govern use. This Binius pool uses PFSH03, ML-DSA spend authorizations and ML-KEM delivery. Its transparent proof relies on the [conditional masked-code analysis](specs/pq-private-payments-v4-pfsh04.md#round-34-sampling-and-masked-reedsolomon-distance). PFSH04 remains a proposal.

Orchard and Binius keep separate roots, spent-note indexes, verifiers and per-asset backing. Neither accepts the other's notes or debits its inventory. In Binius, `reserve′ = reserve + mint − exit − inner_fee` must fit an unsigned 64-bit amount. Orchard enforces its own turnstile. A quantum break of Orchard could expose old ciphertexts or allow counterfeit withdrawals up to its remaining inventory. It gives no direct authority to mint Binius notes. A withdrawn unit can still circulate publicly, so isolation cannot compensate an injured holder.

**Sunset policy (ROADMAP).** Announce a governance cutoff for new Orchard deposits, allow a monitored withdrawal window while verification is still credible, then reconcile remaining claims and retire the pool only after resolution. Migration requires a finalized Orchard exit to a public balance and a separately authorized Shield of an eligible asset into Binius. Amount and timing can link the two actions. If classical soundness is already in doubt, suspend automatic exits for reconciliation. No private conversion proof or automatic sunset height is assumed.

### 1.7 Market design for private exchange

**Does crossing orders hide trading intent? (SPEC ONLY)** Imagine a sealed auction in which limit orders cross at one price. At that price buyers want 900 units and sellers offer 800. The auction can match 800 on each side, leaving 100 to buy. A report of the 100-unit residual alone omits the 1,700 units of gross interest. It can still reveal the most informative part of the trade.

Suppose an informed buyer supplied the last 100 units and all other interest balanced. A dealer receiving only the residual faces entirely informed flow. If the dealer sells at $100 and the next independent mark is $102, the dealer loses $200 on those units before fees or hedging. Small residual volume gives no guarantee of small price impact.

A defensible experiment would commit orders before the cutoff, require a stated price limit and leave unmatched orders unfilled unless the trader separately approved external execution. Compare signed price changes after equal time intervals for crossed, unmatched and routed orders. Group related orders by participant. Report fill rates and trading costs alongside any reduction in disclosed volume. R7 verifies bilateral settlement. It implements no auction or automatic external routing.

## 2. When can a holder rely on settlement?

### 2.1 Ordered blocks and changes of authority

**R9 · Certify the same block (CODE).** Consensus v2 uses a registry of authorized validators. For n members, the quorum is `floor(2n / 3) + 1`. A quorum certificate is a set of authenticated votes for a common statement. The commit verifier checks the proposal, its justification and both prepare and precommit certificates. They must certify the same proposal block and round in their respective phases. Duplicate votes, a foreign domain and a certificate encoded for the wrong activation height fail verification.

For seven validators, two groups of five share at least three members. If at most two are dishonest, at least one honest signer lies in the intersection. Agreement across rounds also depends on retaining voting locks through restarts. With only four validators available, a new quorum cannot form.

**Two-phase view change (CODE).** [HotStuff §7.2](https://arxiv.org/pdf/1803.05069) motivates the local recovery rule. A timeout closes the view for fresh votes. Its signer must report a verified Prepare certificate covering any durable precommit. A later proposal quotes the previous view's quorum timeout certificate and follows its elected high certificate, if present. A conflicting Prepare requires either a newer verified Prepare certificate for the proposed block or a timeout quorum at or above the local lock whose highest report is absent or strictly below the lock. The latter excludes a commit at that lock under honest intersection. It authorizes that Prepare only. The signer retains its durable lock and voting history. Compact bounded timeout evidence authenticates the reports and carries the elected certificate. Historical evidence still resolves every referenced certificate. See `authorize_consensus_v2_prepare_vote` and `verify_consensus_v2_timeout_certificate` in `crates/ordering_fast/src/consensus_v2.rs`.

**R10 · Check a change of membership (CODE).** The Cobalt safety check compares the groups on which the old and new configurations rely. For a group of size n, threshold q and declared fault budget t, require `t < 2q − n` and `2t < q`. For every covered old/new pair, compute

```text
minimum overlap = max(0, old threshold + new threshold − distinct IDs in the union)
```

Require that minimum to exceed the declared number of potentially dishonest identities across the transition. Also check registry and trust-graph roots, parent linkage, a strictly later activation height, coverage and any required challenge clearance.

Replace G with H in the set A through G. The union now has eight IDs. Hold the fault budget at two. Thresholds of five on both sides guarantee only two common signers. Both could be dishonest. Thresholds of six guarantee four, so at least two must be honest. Both thresholds meet the local inequalities. Only the six-vote threshold passes this transition check. The second configuration needs six available validators and tolerates only one absence. The tighter bound costs availability.

The six-vote example illustrates the inequality. The ordinary [Cobalt admission profile](specs/consensus-v2.md) fixes the threshold at `floor(2n/3)+1`. An operator cannot raise it ad hoc. At a designated slot the incumbent orders one witnessed transition or one registry operation. Each successor must independently pass the parent, graph and honest-overlap checks. A missed slot requires a new proposal and signatures. Multiple identities may share one operator.

**What if progress stops?** Live asynchronous binary Byzantine agreement (ABBA) has no approved common random source. The implementation rejects both simulation coins in live mode. The deterministic fallback in `build_mvba_valid_input_set` sorts valid candidate IDs, removes duplicates and chooses the least. Equal input sets yield equal choices. Different views need not converge. This rule supplies neither unpredictable randomness nor asynchronous termination.

A governance stall leaves the last authorized roster in force. If its block quorum still responds, validators can change views and finalize ordinary work. If the incumbent loses quorum, halt at the last certified state. Recover its quorum with intact signing history and verified state before resuming. A timer, minority vote or unilateral rollback cannot install a replacement. A missing quorum cannot distinguish a partition from permanent loss.

**Offline halt rescue (SPEC ONLY for this revision).** To abandon the old domain, independently verify and pin the last finalized chain ID, genesis, height, block ID and state root. Require an expected nonzero recovery epoch and a previously provisioned, ordered council of 4–128 distinct ML-DSA-65 keys. Under `postfiat.governance.halt-rescue.v1`, more than two thirds must sign the council, checkpoint, epoch, new chain ID and successor genesis in strictly increasing member order. Without those pins and signatures, remain halted.

This separate governance decision authorizes review of a successor. It cannot certify that the old chain has stopped, commit an old-chain block, reset a lock or import balances. Review migration independently. Clients must opt into the successor trust anchor and operators must start separate signing databases.

### 2.2 Fast payments and swaps

**R11 · Separate certification, application and recovery (CODE).** FastPay lets an owner request signatures on specific versions of owned coins before ordering an individual payment in a block. The recipient should distinguish three events.

1. **Certificate.** Verify the owner, input versions, order, committee epoch, recovery window and quorum. The [updated wallet](specs/transparent-transaction-envelope.md) also signs an input digest, required by the new opt-in genesis rule after this baseline. A missing reply leaves the outcome uncertain.
2. **Application.** A validator's acknowledgement binds the order, certificate and resulting state to that validator. It does not tell a disconnected replica which effects it missed. Check the destination's eligibility for issued assets.
3. **Ordered recovery.** Under recovery v2, a valid decision at or after the recovery close can apply a revealed certificate or cancel an eligible order. The ledger records the decision against the input versions so they cannot be used again. This replay protection is called a fence. A conflicting revealed spend blocks cancellation.

In a four-validator test an order uses version 1, expires at height 101 and closes recovery at 102. With no revealed certificate, three valid cancellation attestations suffice at 102. Two signatures or one duplicated vote fail. Cancellation advances the object to version 2. Replaying the same owner's decision leaves state unchanged. A different owner cannot replay it.

Rotation can force a wait. A committee remains relevant through its last order height plus the maximum validity and recovery intervals. In the rotation fixture the old committee accepts orders through 110 and the new committee starts at 111. Both are relevant at 120, so cancellation returns `NotYetValid`. After the old horizon expires the old quorum is refused and the new quorum can authorize cancellation. The owner still needs evidence and block space.

**R12 · Preserve a swap decision (CODE).** FastSwap uses a separate state machine. It locks a certified precommit for the swap ID and effects digest. A commit must match the locked decision at the same or a later round. A conflicting terminal decision fails. Without both owners' abort, objective cancellation requires finalized primary height **strictly greater** than expiry. At expiry 500, height 500 fails and 501 satisfies this condition. A local clock cannot decide the swap.

### 2.3 What post-quantum authentication costs

The root account profile separates an SLH-DSA-SHA2-256s identity key from an appointed ML-DSA-87 spending key. The legacy account path uses ML-DSA-65. The peer session uses ephemeral ML-KEM-1024 key establishment. Session authentication, account authorization and proof verification protect different data.

| Profile | Public key bytes | Signature bytes | Use |
| --- | ---: | ---: | --- |
| ML-DSA-65 | 1,952 | 3,309 | Legacy accounts |
| ML-DSA-87 | 2,592 | 4,627 | Everyday authority and active profile votes |
| SLH-DSA-SHA2-256s | 64 | 29,792 | Root control |

A compact v2 vote set carries a 55-byte header and five bytes of metadata per signature. Five ML-DSA-87 votes require 23,215 bytes. Seventeen require 78,799 bytes. Those are sizes for one set, before enclosing certificates, transmission or retransmission. In the compact FastPay profile a recovery filing with 64 inputs and 17 of 25 votes fits the 131,072-byte budget. Including all 25 votes at that input count exceeds it.

Asset-Orchard spends use classical RedPallas authorizations and Halo 2 proofs, and the batch that carries them has no account-level ML-DSA outer envelope. Recorded note ciphertexts remain exposed to future decryption advances. SP1's Groth16 wrapper also relies on classical cryptography and setup assumptions. Replacing account keys cannot restore historical confidentiality.

## 3. When would a manager switch?

A fund administrator can test whether a shared register reduces the work of matching investor balances to custody records. The appropriate comparison is the same portfolio, size, cutoff and usable exit on the incumbent system. Count unresolved breaks, elapsed settlement time and total cost, including proving, data licenses, independent observation, support for failed exits and key custody.

| Operating model for the same fund | What the manager can compare | Work that remains |
| --- | --- | --- |
| One transfer agent maintains the register | A single source of issued balances and redemption status | Reconcile broker copies and custody statements |
| Tokens on independent venues with separate registers | Local settlement receipts at each venue | Match transfers, locks and refunds across registers |
| Post Fiat with the reserve overlay | A common price, inventory check and gross limit across covered routes | Audit external claims, pay for proof production and queue excess orders |

If one agent already sees every claim, adding a proof may cost more than the errors it prevents. The strongest case for sharing state is two distributors that could each accept the last $5,000 of capacity. With R3, execution of the first order exhausts that capacity and the second fails. Measure both the avoided overissue and the cost of delaying the second client.

A simple illustrative spread schedule charges 50 basis points on subscription and five on redemption. On $1 million of subscriptions and $1 million of redemptions that produces $5,500 gross on **$2 million of combined volume** before costs. It predicts neither demand nor net income. A token trading below reported NAV offers no assured arbitrage when redemptions are delayed or closed.

Native PFT pays ledger fees. The replay code totals the amounts actually burned in receipts. Burned fees provide no income to the issuer or validators. Consider a validator spending $3,000 per month on operations and saving $2 per reconciled order. It would need 1,500 such orders a month to break even without other compensation. These are illustrative inputs. A validator that bears the costs while another firm captures the savings needs a separate funding agreement. A shortfall that takes three of seven validators offline would stop new certificates under R9.

The mainnet supply constant is 10^17 atoms, or 100 billion PFT at six decimals. The separate genesis default is 10^9 atoms. Read the selected genesis for a chain's actual starting value.

For the example fund, the critical decision is whether an independent party can reconcile the extra 1,000 shares **before** the next subscription. If it cannot, the administrator should withhold the quote. Neither faster certification nor a private trade repairs an incomplete register.

## 4. Rule → code → test

To reproduce the gross limit and overlap examples, use a checkout of [revision 117110071](https://github.com/postfiatorg/postfiatl1v2/tree/117110071ef4c5d02be62879de93528f64d82955) with the Rust build dependencies installed. Run from the repository root and check that each filter runs one passing test.

```bash
cargo test --locked --release -p postfiat-execution --lib n15_gross_equality_recovery_and_no_route_reset
cargo test --locked --release -p postfiat-consensus-cobalt --lib cobalt_quorum_overlap_property_matches_minimum_possible_quorum_intersection
```

Paths start at `crates/`. The cases below establish specific behaviors in source fixtures. They provide no network performance measurement or custody audit.

| Rule | Implementation | Focused evidence |
| --- | --- | --- |
| R1–R3 | `execution/src/nav_overlay.rs` · `submit`, `bind_submission`, `projected` | `execution/src/market_nav_execution_tests.rs` · `ar07_wrong_supply_fails_closed`, `ar07_stale_proof_fails_closed`. `execution/src/nav_overlay_tests.rs` · `n15_gross_equality_recovery_and_no_route_reset` tests accounting after proof verification |
| R4 | `execution/src/nav_overlay.rs` · `issued` and `pftl_uniswap_proofs/src/lib.rs` · `verify_receipt_witness` | `execution/src/nav_overlay_tests.rs` · `n10_shared_bucket_order_and_orchard_capacity`, `pftl_uniswap_proofs/src/tests.rs` · `disagreeing_route_rejected` cover parts of the reconciliation model |
| R5–R6 | `execution/src/nft_escrow_asset_execution.rs` · `NavReserveChallenge`, `execution/src/nav_vault_asset_execution.rs` · `apply_nav_redeem_vault_bridge_settlement`, `resolve_nav_challenge_bonds` | `execution/src/nav_overlay_tests.rs` · `n22_claim_survives_refresh_settles_once`, `execution/src/navcoin_vault_safety_tests.rs` · `public_redeem_rounding_follows_activation_height`, `execution/src/bridge_governance_execution_tests.rs` · `nav_bonded_challenge_resolves_refund_and_forfeit_paths` |
| R7–R8 | `privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_swap_action_for_execution`, `node/src/orchard_state_application.rs` · `validate_asset_orchard_swap_accounting`, `debit_asset_orchard_balance` | `privacy_orchard/src/asset_orchard_circuit_tests.rs` · `pricing_binding_rejects_one_atom_pnok_demo_fix_deviation`, `node/src/tests/asset_orchard_ingress_binding_tests.rs` · `debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow` |
| R9 | `ordering_fast/src/consensus_v2.rs` · `verify_consensus_v2_commit` | `ordering_fast/src/consensus_v2/tests.rs` · `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary` |
| R10 | `consensus_cobalt/src/trust_graph_governance.rs` · `verify_cobalt_safety_witness`, `consensus_cobalt/src/internal_validation.rs` · `safety_witness_intersections` | `consensus_cobalt/src/tests.rs` · `cobalt_safety_witness_accepts_bounded_single_rotation`, `cobalt_safety_witness_rejects_rotation_without_honest_quorum_overlap`, `unauthenticated_signed_beacon_cannot_select_a_live_coin` |
| R11 | `execution/src/owned_transfer_recovery.rs` · `execute_fastpay_recovery_decision_v2` | `execution/src/fastpay_recovery_v2_tests.rs` · `honest_cancel_of_unvoted_order_succeeds_with_attestations`, `cancel_waits_while_two_committees_can_certify_the_inputs` |
| R12 | `execution/src/fastswap_decision.rs` · `accept_decision_qc`, `objective_cancel_valid` | Same file · `terminal_decision_cannot_change`, `cancellation_uses_primary_height_not_wall_clock` |

For the byte counts see `crypto_provider/src/signature/tests.rs` · `scheme_metadata_matches_standards_and_cnsa_policy`, `types/src/compact_vote.rs` · `compact_vote_set_v2_len` and `types/src/fastpay_recovery_types.rs`. For PFT accounting see `types/src/core_chain.rs` and `node/src/block_replay_wallet.rs` · `native_pft_fee_burn_total`.

## Appendix: Academic Literature & Standards

1. [FastPay: High-Performance Byzantine Fault Tolerant Settlement](https://arxiv.org/pdf/2003.11506) — Mathieu Baudet, George Danezis, Alberto Sonnino (2020).
2. [Cobalt: BFT Governance in Open Networks](https://arxiv.org/pdf/1802.07240) — Ethan MacBrough (2018).
3. [Provisions: Privacy-Preserving Proofs of Solvency for Bitcoin Exchanges](https://eprint.iacr.org/2015/1008) — Gaby G. Dagher, Benedikt Bunz, Joseph Bonneau, Jeremy Clark, Dan Boneh (2015).
4. [Ethereum Foundation Post-Quantum Roadmap](https://pq.ethereum.org/) — Ethereum Foundation Post-Quantum Research (2025).
5. [Continuous Auctions and Insider Trading](https://www.edegan.com/pdfs/Kyle%20%281985%29%20-%20Continuous%20Auctions%20and%20Insider%20Trader.pdf) — Albert S. Kyle (1985).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A single-owner transfer needs exclusive authorization, replay protection and a path to redemption | Distinguish apply acknowledgements from ordered recovery and version fencing | `crates/execution/src/owned_transfer_recovery.rs` · `execute_fastpay_recovery_decision_v2` | Eligibility, inclusion, committee availability and capacity can delay spendability |
| [2] Local subset thresholds and honest linkage protect agreement | Check the declared cover and cross-registry minimum intersection | `validate_essential_subset`, `verify_cobalt_safety_witness` and `safety_witness_intersections` | No proof of independent operators or live ABBA common randomness |
| [3] Solvency relates controlled assets to included liabilities | Verify the submitted reserve context and supply | `crates/execution/src/nav_sp1_verifier.rs` · `validate_nav_reserve_public_values_context_v2` | Registered routes exclude duplicate sources. Off-register claims and creditor inclusion remain open |
| [4] Migration must cover each vulnerable primitive and operational dependency | Separate account, transport, proof and note assumptions | `crates/node/src/transport_session.rs` and `crates/types/src/compact_vote.rs` | Classical Orchard and Groth16 remain. Device support and archive confidentiality require separate review |
| [5] Informed trading affects price via observed order flow | Model net imbalance and adverse selection in §1.7 | `crates/privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_swap_action_for_execution` | Bilateral verification supplies no batch matcher, measured price impact or guaranteed liquidity |
