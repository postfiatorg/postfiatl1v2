# Post Fiat and the Internet of Value

Money can cross systems in one payment. Try sending a friend half of a hedged portfolio.

**[What runs today][status]** · On `postfiat-testnet-1`, payments and votes use post-quantum signatures while reserve and bridge proofs still use classical cryptography. The portfolio service is being built.

## 1. What has to travel with the money?

A broker holds the shares. Another venue holds a contract that gains when the shares fall. Cash backing that contract sits in a third account. Send half the shares alone and both people inherit a bet neither wanted.

Only the manager in this example sees all three accounts at once. Ask what half the portfolio is worth and you get a number. Ask why it owns these companies and you get an explanation written after the decision. Even a complete list of holdings leaves out the rejected alternatives.

An AI can make thousands of judgments in one run. If people must investigate each choice from scratch, faster selection simply moves the queue to the reviewer.

**Post Fiat is the internet of value rebuilt for the age of AI and quantum computers.** Its design puts a whole portfolio on one ledger as a coin, with a price the holder can calculate, a selection decision the holder can replay and keys designed to protect the record for years.

The promise of an internet of value is more than a decade old: money should move between ledgers as easily as a message. It was made for currencies moved by people. Portfolios are now moving onto ledgers, machines increasingly choose what goes in them, and quantum computers threaten the signatures protecting both. Those three changes are what this system is built for.

Follow Mira through the proposed service. She deposits USDC, a digital dollar token, in a vault on another blockchain called Solana. A bridge connects the two ledgers. It credits her with pfUSDC, a receipt she can spend on Post Fiat.

Mira buys 1,000 shares of a hedged portfolio at $1 each. Each share is a coin called a **NAVCoin**. She sends 500 to a friend in payment for research. Now each has half the exposure to both sides of the trade. The manager needn’t sell a single share of stock.

What backs the coins, and who chose those stocks? The portfolio sponsor sets the investment rule. An AI proposes the holdings. Task Node, a system for assigning and reviewing work, connects the proposal to its evidence through signed messages.

![A signed assignment leads to proposed holdings. Reserve evidence sets the share price. A deposit on Solana funds a wallet that can trade the shares. Validators certify the resulting ledger.][system]

## 2. What is a NAVCoin worth?

A NAVCoin represents a proportional claim on a portfolio reserve. Subtract debts from assets and divide by outstanding shares to get **net asset value** per share, or NAV.

Suppose the portfolio holds 100 shares of stock and a contract that gains as much as those shares lose and loses as much as they gain. If the stock rises $1, the shares gain $100 and the contract loses $100. That offset is the aim of a **market-neutral** portfolio. Contract payments, trading costs and differences between the two prices still affect NAV.

Buying from another holder changes who owns the shares. Subscribing directly adds money to the reserve and creates shares. Redeeming retires shares and records what the reserve owes the departing holder until payment settles.

![Subscription adds money and shares. Trading changes the owner without changing supply. Redemption retires shares and leaves a claim until the holder receives payment.][life]

### Who pays for a missing deposit?

Suppose $1 million backs a million shares. A dealer wants 50,000 more against $50,000 still on the way. If the dealer gets the shares and the money never arrives, each share is worth about $0.95238. Mira’s 500 shares lose $23.81.

For a subscription through a trading venue, the [ledger checks][account] that the reserve receives the deposit in the same transaction that creates the shares. An issuer can also deliver shares already included in the reserve report. They were counted when the price was set, so delivering them takes no second deposit.

### Check the price

A reserve report identifies the price sources, valuation rule, share count and observation period. Validators check a proof that the approved calculation ran on the reported figures. They also check those figures against the ledger.

Count in atoms, the smallest units. **A** means assets less reported debts plus eligible deposits recorded separately, counted once. **S** is supply in share atoms and **U** is share atoms per coin. For positive supply, round the price **F** down and required backing up.

```math
F = ⌊A × U / S⌋
⌈S × F / U⌉ ≤ A
```

Take a second portfolio. It reports $10,000 backing 3,000.5 coins, with a million atoms per dollar and per coin. Divide 10,000,000,000 × 1,000,000 by 3,000,500,000. The price rounds down to **$3.332777**. Required backing rounds up to 9,999,997,389 atoms. Quoting just one atom more per coin would leave the reserve 389 atoms short.

### The $2,000 debt

A creditor produces a signed statement showing that this portfolio owed $2,000 when the manager reported zero debt. The proof and every line of arithmetic above can still pass if the loan appears nowhere in the evidence or ledger.

Now suppose the missing $2,000 was owed to holders who had already redeemed. Validators see those unpaid claims on the ledger and reject the report. A manager cannot erase that debt by leaving it off a statement.

Validators cannot see the outside loan, and they do not judge loans. The creditor takes the signed statement to the issuer, the party responsible for the coins. The issuer can pause new issues and redemptions and submit a corrected report. Validators then check the new proof, supply and backing.

With supply unchanged, $8,000 divided by 3,000.5 rounds down to **$2.666222**. Holders absorb the 20% loss in backing. They can keep their coins or request redemption once the route reopens.

### What does a holder own?

The ledger proves three things: how many shares Mira holds, the price from the last accepted report, and, once she redeems directly, the fixed amount of her claim. The issuer’s published terms say who must pay and in what order. The ledger cannot reach into a brokerage account, so Mira should read those terms as carefully as the price.

A recorded redemption claim keeps its original amount. If someone already left at the inflated price, the remaining holders bear the extra shortfall. Who reimburses them remains unresolved.

## 3. When can a holder rely on a payment?

Mira’s friend sees the transfer in a wallet. Is it safe to deliver the research?

Post Fiat uses **proof of authority**. A public roster names the validators entitled to vote. Each has one vote. A proposer orders transactions into a block. The other validators repeat the work and compare a fingerprint of the resulting ledger. They vote first on the proposal and then on committing it.

On the six-validator test network, [five matching votes][quorums] at each stage make the block final. A final block can contain a failed payment, so the friend checks the receipt and the 500-share credit before sending the report.

### Who chooses the voters?

The rules chosen at launch specify who can change the roster. One arrangement requires council approval. Another requires signatures from the current validators.

The design goes further with **Cobalt**, a method for validators who do not all trust the same people. Each keeps its own list of operators it relies on. Cobalt accepts a change to the roster only when enough of those lists agree and overlap. As long as the number of faulty validators stays within the stated bound, two conflicting changes cannot both pass. There is no fixed election day. Each approved change names the block at which it takes effect.

A [program on a general blockchain][compare] can enforce the same portfolio accounting. It inherits the chain’s voting rules. Running a separate chain is worth the cost when holders need a named group accountable for settlement and post-quantum signatures on both payments and votes from launch.

A small roster concentrates trust until independent operators join. If one operator controls two of six voters, a single outage at that operator can stop Mira’s withdrawal.

### Who pays the validators?

Most chains pay validators by printing new coins, which dilutes everyone who does not run one. Post Fiat prints none. The supply of its native coin, **PFT**, is fixed at [100 billion][supply] when the main network starts. A payment costs a small fee in PFT, and the ledger destroys it. Sending 5 PFT with a fee of 0.001 costs 5.001, and the supply falls by 0.001.

Validators receive no part of that fee. They run a machine because they need the ledger to be right: a desk that saves $1 of reconciliation on each of 2,000 orders a month can spend $2,000 on validating and break even. The XRP Ledger showed that a payment network can run without validator rewards. And because votes belong to named validators, buying coins buys no votes.

### Why set money aside?

An ordinary payment waits its turn because two payments can compete for the same balance. **FastPay** lets a payer set money aside in a finalized deposit. The deposit creates a coin with an owner and a version number.

Validators reserve that version before signing an order. With at most one faulty voter in six, two groups of five share an honest voter who refuses a conflicting order. A merchant can collect a certificate, the signed votes for that payment, in one round trip without waiting for unrelated payments. The recipient can spend once a certified block records settlement.

![An ordinary payment waits for ordering. FastPay reserves a previously funded coin and collects signatures directly. The recipient checks certified settlement before spending.][fastpay]

### How does Mira get her money back?

Mira swaps her remaining 500 coins for shares in a different portfolio. Both transfers succeed together or neither does. She wants cash today, so she sells the new shares for 490 pfUSDC. At a dollar per receipt and $500 of backing, selling now costs her $10 before fees.

On the way in, a deposit proof established that the designated Solana vault received the funds. Post Fiat credits that deposit once. On the way out, Mira burns her receipts. Solana verifies the finalized burn before releasing USDC. Payment and cancellation use the same one-time marker, so only one can succeed. Mira checks the credit on Solana before counting the money as hers.

## 4. Machine judgment and the right to challenge

Fiat money rests on judgment. A committee setting interest rates can publish minutes, forecasts and every vote while leaving the decisive judgment in the room. Give another committee the same papers and it has no procedure for reproducing the decision. That is what this paper means by fiat, and what the name Post Fiat answers: **judgment that can be run again.**

The same problem arises when someone judges which companies belong in a portfolio or which validators deserve trust. The project’s [first paper][old] asked the second question. Giving a machine that job changes little unless someone else can repeat the decision and challenge it.

**Replay means identical inputs produce identical output bytes.** Save the documents, instructions, model version, software, hardware settings and output format. A second operator repeats the run, compares every byte and applies the same rule to turn scores into holdings.

Signing the evidence list before trading lets Mira detect a later substitution. A challenger can identify a disputed line, supply contrary evidence and show which holding changes. The sponsor publishes the correction alongside the original so reviewers can replay both.

![A reviewer follows signed evidence through the model and compares the output byte for byte. A challenge sends disputed evidence back for correction. The authorized decision identifies the version used.][judgment]

### The portfolio that failed

[Researchers][studies] asked a model to score 1,000 companies against four investment themes. Two machines produced identical responses for all 4,000 decisions. Three themes became portfolios.

The fourth was Critical Minerals. The diversification rule needed at least five companies to fill the portfolio. Only three qualified, leaving 40% unfilled. The program rejected the index. To include two companies that scored below the threshold, the sponsor would have to change the published test. Mira could see the change before buying.

### The mistake that replay preserved

In a [second experiment][studies], a model scored the institutions behind 55 validators. Two independently owned machines ran the test twice each. All 165 comparisons against the first run matched. Yet 36 profiles scored zero, including all 20 Post Fiat profiles. A test of name recognition misses the work of an unfamiliar operator.

An earlier version had a deeper problem. **42 of 55 profiles disclosed validator list membership.** The model judging reputation could see whom others already trusted.

Researchers rebuilt the profiles using identity evidence alone. Two affiliations fell away because no primary source connected the institutions to those validators. Twelve scores fell and three rose. A perfect replay of the old inputs would have preserved the mistake.

### Who still decides?

The sponsor decides whether to trade. In a validator review, a model can flag a candidate for closer inspection. The existing authorities retain the vote.

Machine governance changes what people vote on. In the proposed system, authorities adopt a published test for admission. Validators enforce its result for every candidate. Changing the test requires a new authorization. Mira can ask whether the people choosing the rule changed it after seeing who passed.

## 5. Keys that last

**On the test network, public payments and validator votes already use signatures designed to resist quantum computers. The proofs behind reserves and bridges still rely on classical cryptography.**

Imagine the friend keeps the 500 coins for ten years. The old receipt shows who received them. If the account still accepts a vulnerable signature, a thief with a sufficiently powerful [quantum computer][nist] could forge a new payment for all 500 coins. The thief has no need to rewrite the old block.

Post Fiat separates control of the account from permission to spend. The owner uses a long-term key to appoint a daily signer. Replacing that signer preserves the address. Both signatures use [post-quantum methods][keys], with different mathematical foundations.

Protecting an old payment from disclosure takes a third key. Someone who saves an encrypted payment today can try to identify the recipient and amount years later. Changing the spending key leaves that copy untouched. The private payment design protects the contents with a separate secret shared with the recipient.

![The owner appoints a spending key without changing address. Separate signatures protect payments and votes. Encryption protects private notes. Reserve and bridge proofs still need separate upgrades.][quantum]

### What runs today

| Stage | Evidence on the controlled test network |
| --- | --- |
| [Live on testnet][evidence] | Payments, encrypted reward messages, validator votes and two-way transfers through Solana. Both reported portfolios had zero shares outstanding. |
| Being built | Mira’s full portfolio journey, private transfers and a public message browser. |
| Research | Binding machine selection of holdings and validators, and lending against portfolio shares. |

In the finished service, Mira’s friend receives half a portfolio with the hedge intact. The friend can [recompute the price][proof], see every claim recorded against the reserve, and rerun the judgment that chose the holdings. The manager’s word is no longer needed for the arithmetic, the recorded claims or the model run. The custodian must still hold the assets, the issuer must still disclose its debts and pay redemptions, and the price source must still tell the truth. A holder can now see exactly where trust begins.

---

## Annex

### A. Constants and accounting

| Parameter | Value and scope |
| --- | --- |
| Native currency | [100 billion PFT at mainnet genesis][supply]. One PFT contains 1,000,000 atoms. No inflationary block reward. |
| Reserve freshness | For the [SP1 reserve proof system with ledger adjustment][reserve], at most 100 blocks from the observation cutoff. A cutoff at 500 permits use through 600 at the latest. |
| Opening price | At zero supply the separate adjustment must be zero. The price is one valuation unit. At positive supply the price must be positive. |
| Testnet finality | Five matching votes from six validators in each voting stage. One arbitrary fault tolerated under the assumptions below. |

**Who receives the money?** At the [primary market example’s][primary] 0.5% fee, $1,005 buys $1,000 of new shares. The reserve receives $1,000. The $5 dealing fee stays separate. A sponsor can contract with an analyst to produce a replayable selection. Their agreement decides how the analyst gets paid. On resale the buyer pays the seller and a venue can charge for matching them.

PFT, the ledger’s native coin, pays for settlement. The [minimum transfer fee][fees] reflects encoded size and account creation. Sending 5 PFT with a fee of 1,000 atoms costs 5.001 PFT. The ledger burns the fee in full. Validators receive neither those fees nor newly issued coins. An operator spending $2,000 monthly and saving $1 per order on reconciliation breaks even at 2,000 orders. PFT promises no yield, appreciation, portfolio share or queue priority.

#### How a share enters the count

| Operation | Ledger check |
| --- | --- |
| Routed subscription | Under the [adjusted reserve rules][reserve], the recorded [increase in principal][accounting] must match the incoming reserve amount. A promise to pay fails this test. |
| Direct issue | [NavMintAtNav][mint] draws on supply already covered by the finalized report. It does not always require fresh principal. If it uses bridge settlement, the [matching allocation][allocation] must be unused and is retired at issuance. |
| Private issue | The adjusted [private path][privateguard] rejects an issue backed only by pooled settlement evidence. |
| Inventory | The [asset family][family] includes related series. [Issued supply][issued] includes balances, open escrows, locked offers and applicable route holdings. [Private balances][inventory] count too. |
| Direct redemption | Burn the shares and record a debt. [Pending debts][liability] set a minimum for reported liabilities. Adding them to inventory would count retired shares again. A [recorded claim][available] survives a price refresh and settles once. |

The [challenge test][dispute] and [transaction handler][correction] distinguish the waiting period from a right to challenge. The adjusted SP1 profile verifies the proof on submission and refuses the ordinary challenge transaction. The [issuer’s halt][halt] and a new report are separate actions. Transaction order records when a claim arose. It establishes no creditor ranking.

### B. Quorums and changes of authority

Fix one roster at one height. Assume authentic signatures, reliable fingerprints, identical execution and honest voters preserving votes and locks across restarts. For **n** validators, **f** counts tolerated faults and **q** is the minimum vote count.

```math
f = ⌊(n − 1) / 3⌋
q = ⌊2n / 3⌋ + 1
```

For six voters, f = 1 and q = 5. Two sets of five overlap by at least **2q − n = 4** voters. Conflicting certificates in one round would require four double votes, including at least three honest voters under these assumptions. Across rounds, [Consensus v2][consensus] also restricts what a validator can support after recording a lock. Two silent validators leave just four votes.

![Five Prepare votes support moving to Precommit. The five Precommit voters share at least four voters with the first group. The recipient checks the accepted payment receipt separately.][finality]

**How often can the roster change?** There is no periodic election. The founding configuration selects the procedure.

- In the [council profile][council], an admission, removal or key rotation must clear the approval threshold. It cannot displace a pending change. The first effective block must follow inclusion. A change included at 100 can first apply at 101.
- In the [registry][registry] with quorum enforcement active, the current roster signs by quorum. Only [one update can be pending][pending] through its activation block. It must activate [within 100,000 blocks][horizon] of inclusion. An activation at 100 leaves the old roster signing 100 and the new roster signing 101. [Cobalt authority][cobalt], where selected, adds agreement across trust lists and continuity checks. Active bridge rules can also constrain rotation.

**Settlement.** For a native [FastPay order][fast], inputs = payment + change + burned fee. In atoms, 10,000,000 = 6,000,000 + 3,998,000 + 2,000. The spending rule in the paper describes accounts with a long-term root key. FastSwap exchanges prefunded balances on reciprocal signed terms. An exit claim returns value to the main ledger. The [Solana bridge][bridge] checks deposit identity and finality. The destination credit confirms payout.

### C. Five ways to hold value

The first two rows describe products. The other rows separate application design from settlement. Compare the Ethereum vault and the NAVCoin using the same custodian, valuation inputs and replay procedure.

| Example | Application rules | Ledger rules |
| --- | --- | --- |
| [Franklin OnChain fund][fund] | Shareholders transfer fund shares. The fund [calculates NAV][fundnav] under [board oversight][board]. The transfer agent keeps the official record. | The selected network checks signatures and orders transfers. |
| [USDC on Ethereum][usdc] | Dollar redemption target and [reserve reporting][reserves]. A [contract administrator][circle] can upgrade the implementation. | Ethereum orders transfers. Validators do not audit reserve accounts. |
| [Ethereum vault][vault] | A transferable vault can check deposits, price inputs and redemptions. Its code determines [upgrade rights][upgrade]. | Validators repeat execution. [Finality weight tracks staked ETH][stake]. The chain does not select holdings. |
| [XRP Ledger token][xrpl] | An issuer can represent a share and publish its valuation and selection method. | Trusted validators vote on [amendments][amend]. Account signatures use [classical keys][xrkeys]. |
| Post Fiat NAVCoin | The sponsor chooses the investment rule. Holders can replay it with the evidence. | Covered [reserve checks][reserve] are native to block execution. Each named validator has one vote. |

**Application choice.** A shared Ethereum vault can refuse the dealer’s unfunded subscription just as Post Fiat does. An additional vault must implement or reuse the rule. Both depend on [external prices][oracle] and honest custody. Either application can publish a model run. Neither network’s validators judge whether the stocks are good investments.

**The ten-year holder.** On Ethereum, an upgradeable [smart account][smart] can change its signature checks. An ordinary account still using classical authorization needs to migrate before a forgery becomes possible. Account upgrades alone leave [validator signatures][bls] unchanged. Ethereum’s [public roadmap][ethkeys] describes new wallet signature options, a switch to post-quantum validator signatures and work to combine many signatures into compact proofs. Moving the 500 coins to a protected account secures the owner’s permission to spend. Changing how the chain certifies that transfer takes a network upgrade. Applications and bridges need their own upgrades.

Post Fiat’s testnet already uses post-quantum signatures for public payments and validator votes. It must still replace classical reserve and bridge proofs. If a bridge with $1,000 in custody issued 1,000 valid receipts and another 1,000 against a forged deposit, only 50 cents would back each receipt. A smaller roster also exposes holders to correlated outages. A team that accepts Ethereum’s consensus and migration plan can implement the portfolio there without recruiting an independent validator network.

### D. Keys and remaining risks

The [account profile][root] uses a hash-based SLH-DSA-SHA2-256s root to appoint a consenting signer. A root signature takes 29,792 bytes. The lattice-based ML-DSA-87 signature for everyday payments and profile votes takes 4,627 bytes. Five occupy 23,135 bytes before metadata. The larger root signature is needed only for infrequent account decisions.

In [PFSH03][notes], a private payment protocol, ML-KEM-1024 establishes a shared secret and AES-256-GCM encrypts and authenticates the private record of value. Each input carries an ML-DSA-65 signature. A one-use tag prevents duplicate spending. Independent cryptographic review remains necessary.

| Source of risk | What the design checks | What remains |
| --- | --- | --- |
| Custodian | Reconcile principal, shares and redemption debts | Missing assets or undisclosed debts |
| Price source | Approved calculation and cutoff | False inputs can pass correct arithmetic |
| Validators | Quorum signatures, locks and authorized succession | Common control or two silent voters in six |
| Bridge | Finality, deposit identity and one-use payout marker | Source chain assumptions and availability of withdrawals |
| Model | Signed inputs, replay and a challenge before adoption | Biased evidence and bad objectives |
| Thief with a spending key | Root can replace signer | Valid spending before replacement stands |
| Future quantum computer | Post-quantum account and vote signatures. Separate encryption for new private notes. | Reserve and bridge proofs use the classical Groth16 system. The older privacy protocol is Orchard. Orchard uses classical signatures and note encryption. Its action batch has no account-level ML-DSA outer envelope. |

### E. Evidence for the experiments

**Portfolio selection.** The [index experiment][index] used the Qwen3.8-27B-FP8 model with fixed SGLang software settings and batches of 32 on two H200 computers. Four themes × 1,000 companies gave 4,000 byte comparisons. For Critical Minerals the three qualifying scores were 100, 92 and 92 against a threshold of 70. At one fifth apiece the three names filled 60%.

**Validator recognition.** The [identity-only study][identity] used the same model on two independently owned H200-class machines. Two runs on each machine produced three comparisons with the reference run for each of 55 profiles. The 165 scoring comparisons and 27 padding comparisons all matched. The report documents the earlier membership clues and the changed scores.

**Admission.** In an [evidence trial][trial], three wallets lacked required links to validator identities and signed work. Both runs held all three. The [admission policy][admission] separates screening from authorization. The [original paper][old], [delegation proposal][delegation] and [selection rule][direction] describe the path from advice to a binding test.

**Messages.** FastPay rewards paid by Task Node on testnet carry a [`pf.ptr` memo][messages] that points to an encrypted [reward notice][reward]. The public explorer does not show memos yet. The [node][rows] returns them in the [account_tx method][rpc]. The wider message profile, for exchange between independent clients, is still a specification. Verification checks the message fingerprint, signature and connection between signer and payer.

### F. What the proofs establish

[Lean][lean] checks mathematical arguments under stated assumptions. The declaration links open the exact source lines. The adjacent tests cover implementations.

| Claim and public record | Lean declaration and implementation test | Outside the proof |
| --- | --- | --- |
| [NAV floor fits backing][nav] | [`NavcoinVault.computeNavFloor_satisfies_backing_invariant`][floor] · [Floor test][floor-test] · [Price expiry][expiry] | Assumes full backing. Excludes hidden debts and the SP1 reserve proof system. |
| [Five-of-six quorum block][votes] | [`ConsensusV2.bft_quorum_intersection_honest`][overlap] · [Four and six voters][quorum-test] | One roster. Operator independence needs separate evidence. |
| [One committed block per height][final] | [`ConsensusV2.bft_commit_agreement`][agreement] · [Delayed votes][delay] · [Receipt][receipt] | Assumes authentic certificates and signer discipline. No deadline for progress. |
| [Fees leave supply][fees] | [`FeeScheduleV1.v1_fee_burn_conservation`][fees-lean] · [Genesis and transfers][supply-test] | Covers one fee operation. Genesis sets the initial quantity separately. |
| [FastPay conserves value][conservation] | [`FastPayV3.applyOwnedTransferCertV3At_conserves`][pay-lean] · [Transfer conservation][pay-test] · [Single burn][once] | Assumes successful application. A certificate alone leaves settlement open. |
| [One credit per Solana deposit][bridge] | [`BridgeFinality.SolanaBridge.solana_no_duplicate_deposit_credit`][duplicate] · [Duplicate deposit][deposit-test] | Assumes sound handoffs between validator sets. A deposit proof says nothing about future payout. |
| [Root and appointee consent][root] | [`AccountGovV1.appoint_requires_valid_root_signature_and_consent`][consent] · [Appointment and replacement][key-test] | Signature validity is an input. The theorem does not establish algorithm security. |
| [Public balance, unspent notes and burns stay within supply][private] | [`PFSH02.ValueConservation.theorem3b_joint_conservation_burned`][joint] · [Wallet reconciliation][wallet] | Earlier private payment model. Assumes collision freedom and consistent accounting. Excludes secrecy. |
| [Cobalt continuity][cobalt] and [FastSwap decisions][fast] | No matching Lean theorem. [Rotation check][rotate] · [Swap balances][balances] · [Final decision][decision] | These tests cover particular transitions. |
| [Message binding][messages] and [judgment replay][identity] | No matching Lean theorem. [Envelope vectors][vectors] · [Compare runs][compareruns] | A signature cannot prove agreement by another party. Reproducibility leaves policy quality open. |

At [revision 0418f0bea][revision], `scripts/check-lean-formal-proofs --check-sources` finds seven changed source references out of 100 across account governance, bridge finality and NAVCoin accounting. This compares fingerprints. The [proof builds][lean] run separately.

### G. Network evidence

The [explorer][explorer] shows the controlled, unaudited testnet live. The [network report][network] of 21 December describes its launch and still lists the earlier signature size. At the 22 December 2026 snapshot through block 6,500, the [B24 brokerage portfolio][b24] reported $423,447.73 and the [BMNRC hedged portfolio][reading] $651.43, rounded to cents. [Both][coins] showed zero supply and a $1 opening price. Both valuations had expired.

[FastSwap activation][swap] is recorded. A completed swap is unverified. The Solana route needs renewal each Solana epoch. Ethereum USDC is unavailable on this testnet. Cobalt authority and private PFSH03 payments ran on an earlier test network.

[Archive of earlier papers][archive]

[status]: https://postfiat.org/whitepaper/#what-runs-today
[system]: https://postfiat.org/whitepaper/figures/system.svg
[life]: https://postfiat.org/whitepaper/figures/life.svg
[account]: https://postfiat.org/whitepaper/#a-constants-and-accounting
[quorums]: https://postfiat.org/whitepaper/#b-quorums-and-changes-of-authority
[compare]: https://postfiat.org/whitepaper/#c-five-ways-to-hold-value
[fastpay]: https://postfiat.org/whitepaper/figures/fastpay.svg
[judgment]: https://postfiat.org/whitepaper/figures/judgment.svg
[studies]: https://postfiat.org/whitepaper/#e-evidence-for-the-experiments
[nist]: https://www.nist.gov/cybersecurity-and-privacy/what-post-quantum-cryptography
[keys]: https://postfiat.org/whitepaper/#d-keys-and-remaining-risks
[quantum]: https://postfiat.org/whitepaper/figures/quantum.svg
[evidence]: https://postfiat.org/whitepaper/#g-network-evidence
[proof]: https://postfiat.org/whitepaper/#f-what-the-proofs-establish
[supply]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/types/src/core_chain.rs#L12
[reserve]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/specs/navcoin-vault-v1.md
[primary]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/navcoins/primary-market-accounting.md
[fees]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/specs/transparent-transaction-envelope.md
[accounting]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay.rs#L1677-L1800
[mint]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nft_escrow_asset_execution.rs#L3893-L4037
[allocation]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_vault_asset_execution.rs#L1263-L1364
[privateguard]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay.rs#L1951-L1991
[family]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/issued_asset_ledger_helpers.rs#L1720-L1761
[issued]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/issued_asset_ledger_helpers.rs#L1422-L1715
[inventory]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay.rs#L70-L110
[liability]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay.rs#L910
[available]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay_tests.rs#L1162
[dispute]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay_tests.rs#L740
[correction]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nft_escrow_asset_execution.rs#L3174-L3232
[halt]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nft_escrow_asset_execution.rs#L4167-L4195
[consensus]: https://postfiat.org/docs/l1/architecture/finality/
[finality]: https://postfiat.org/whitepaper/figures/finality.svg
[council]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/types/src/validator_profile/changes.rs#L109-L515
[registry]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/governance/validator-registry.md
[pending]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/governance_bft_quorum.rs#L1755
[horizon]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/execution_actions.rs#L3585
[cobalt]: https://postfiat.org/docs/l1/governance/cobalt/
[fast]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/specs/fast-lanes-v1.md
[bridge]: https://postfiat.org/docs/l1/architecture/settlement-lanes/#solana-usdc-route
[fund]: https://www.franklintempleton.com/press-releases/news-room/2024/franklin-templeton-announces-availability-of-peer-to-peer-transfers-for-franklin-onchain-u.s.-government-money-fund
[fundnav]: https://www.franklintempleton.com/investments/options/money-market-funds/products/29386
[board]: https://www.sec.gov/Archives/edgar/data/1786958/000113322826014598/fougmf-efp28350_ncsrs.htm
[usdc]: https://developers.circle.com/stablecoins/what-is-usdc
[reserves]: https://www.circle.com/transparency
[circle]: https://github.com/circlefin/stablecoin-evm/blob/master/README.md
[vault]: https://eips.ethereum.org/EIPS/eip-4626
[upgrade]: https://ethereum.org/en/developers/docs/smart-contracts/upgrading/
[stake]: https://ethereum.org/en/developers/docs/consensus-mechanisms/pos/
[xrpl]: https://xrpl.org/docs/concepts/tokens
[amend]: https://xrpl.org/docs/concepts/networks-and-servers/amendments
[xrkeys]: https://xrpl.org/docs/concepts/accounts/cryptographic-keys
[oracle]: https://ethereum.org/en/developers/docs/oracles/
[smart]: https://eips.ethereum.org/EIPS/eip-4337
[bls]: https://ethereum.org/en/developers/docs/consensus-mechanisms/pos/keys/
[ethkeys]: https://ethereum.org/roadmap/security/quantum-resistance/
[root]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/specs/signatures-multischeme-v1.md
[notes]: https://postfiat.org/docs/l1/quantum/private-payments/
[index]: https://postfiat.org/blog/agentic-indexing/
[identity]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/governance/institution-reputation-packets-h200-results-20260904.md
[trial]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/governance/tasknode-unl-shadow-run-20260904.md
[admission]: https://postfiat.org/docs/l1/governance/validator-registry/
[old]: https://postfiat.org/whitepaper/legacy-governance/
[delegation]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/governance/deterministic-governance-agent-plan.md
[direction]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/governance/ai-governance-direction-20260903.md
[messages]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/specs/message-protocol-v1.md
[reward]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/wallet-proxy/message-protocol.js#L1308
[rows]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/block_finality.rs#L1151-L1189
[rpc]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/docs/rpc/methods.md#L34
[lean]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/README.md
[nav]: https://postfiat.org/docs/l1/navcoins/
[floor]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean#L205
[floor-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/types/src/tests.rs#L2367
[expiry]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/nav_overlay_tests.rs#L835
[votes]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/6485
[overlap]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/consensus-v2/ConsensusV2/Quorum.lean#L259
[quorum-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/ordering_fast/src/consensus_v2/tests.rs#L607
[final]: https://postfiat.org/docs/l1/architecture/finality/
[agreement]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/consensus-v2/ConsensusV2/Safety.lean#L553
[delay]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs#L357
[receipt]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/consensus_history.rs#L38
[fees-lean]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/fee-schedule-v1/FeeScheduleV1/Safety.lean#L167
[supply-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/genesis_native_supply_100b_tests.rs#L54
[conservation]: https://postfiat.org/docs/l1/architecture/settlement-lanes/
[pay-lean]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/fastpay-v3/FastPayV3/Conservation.lean#L313
[pay-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/owned_transfer_recovery.rs#L3733
[once]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/fastpay_account_epoch.rs#L141
[duplicate]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/bridge-finality/BridgeFinality/SolanaBridge.lean#L945
[deposit-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/solana_bridge_tests.rs#L110
[consent]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/account-gov-v1/AccountGovV1/Safety.lean#L1216
[key-test]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/fastpay_account_epoch.rs#L110
[private]: https://postfiat.org/docs/l1/quantum/private-payments/
[joint]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/formal/lean/PFSH02/ValueConservation.lean#L401
[wallet]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/node/src/tests/pq_payment_accounting.rs#L520
[rotate]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/consensus_cobalt/src/tests.rs#L263
[balances]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/atomic_swap_execution_tests.rs#L380
[decision]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/crates/execution/src/fastswap_decision.rs#L581
[vectors]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/python/tests/test_message_protocol.py#L320
[revision]: https://github.com/postfiatorg/postfiatl1v2/tree/0418f0bea52b2c75d9751a0c95c0434aa92e54c0
[network]: https://postfiat.org/docs/l1/status/network-status/
[explorer]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/summary
[b24]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/5364
[reading]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/5770
[coins]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/coins
[swap]: https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/2501
[archive]: https://postfiat.org/whitepaper/archive/
[compareruns]: https://github.com/postfiatorg/postfiatl1v2/blob/0418f0bea52b2c75d9751a0c95c0434aa92e54c0/benchmarks/ai-governance/institution-reputation-packets-20260904/compare_runs.py
