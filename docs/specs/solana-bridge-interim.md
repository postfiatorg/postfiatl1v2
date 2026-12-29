# The Solana bridge across the start of FastPay

## 1. The problem and the plan

People can move USDC from Solana to the Post Fiat chain and back. A deposit goes into a vault on Solana, and the chain gives the depositor the same number of vouchers, called pfUSDC. Whoever gives vouchers up gets dollars back from the vault.

The vault pays only if a second program on Solana, the **verifier**, has checked a proof that the vouchers were really given up. Nobody can change the vault or the verifier. That protects the money, and it is also the problem. The verifier understands only the blocks that the chain makes today. [FastPay](fastpay-v2.md) changes the format of the blocks, and [Cobalt](cobalt-v2.md) later changes how the validators, who sign the blocks, are chosen. From the first block in the new format on, no withdrawal could be proved. Deposits would still be accepted, and the dollars would be stuck.

**The plan is to open a second bridge that understands both formats, move everybody's claims to it, and only then start FastPay.** The second bridge is today's bridge once more: the same limits, the same trust and largely the same code. Only the part that reads our blocks is new. Until the move is complete, the chain keeps today's block format.

**What this is not.** It is not the bridge for large sums. The limit is 100 USDC, as today, but it counts what is in the vault now and not everything that ever went in. A later bridge without an owner is meant for large sums. Its design is not finished, and it waits for work that others have to finish: a way to prove who Solana's next voters are, and a stronger kind of proof that Solana can check.

**Why it is worth the work.** There are two simpler ways, and both are worse. FastPay could wait for the later bridge, but nobody can say when that will be ready. Or the chain could close the first bridge and go without one for a while. Then nobody could bring dollars in or take them out, although buying with USDC is the main use of the chain. Little of the work is lost, because the later bridge needs the same program for reading our blocks.

### What it means for Alice

Alice has 8 vouchers. She has to do nothing. The company behind Post Fiat puts fresh dollars into the second vault, and in one block the chain exchanges her 8 old vouchers for 8 new ones. The old dollars stay behind in the first vault, where nobody can claim them any more. The company bears this cost, which is at most 100 USDC.

| Step | What Alice can do | Where her dollars are | If we stop here |
| --- | --- | --- | --- |
| 1. The company puts its dollars into the second vault. | Everything, on the first bridge. | In the first vault. | Nothing has changed for her. |
| 2. Both bridges are open. | Withdraw from either. Deposit into the first until it is full, and into the second where it has room. | In the first vault. | Both bridges go on working. |
| 3. The first vault takes no more deposits. | Withdraw from either. Deposit into the second where it has room. | In the first vault. | Both bridges go on working. |
| 4. The first bridge takes no new withdrawals. | Wait for the exchange, usually a short time. A withdrawal she has already begun is paid, or it is cancelled and she gets her vouchers back. | In the first vault. | Her claim stays covered. She has to wait until the work goes on. |
| 5. One block exchanges the vouchers. | Withdraw from the second vault. | In the second vault. | The move is complete, even if FastPay starts much later. |
| 6. FastPay starts, and later Cobalt. | The same as in step 5. | In the second vault. | The second bridge reads every one of these blocks. |

### Words used below

- A **block** is one numbered page of the chain's record. It is **final** when more than two thirds of the validators have signed it. With six validators that means five.
- The **committee** is the group of validators whose signatures count for a block.
- A **burn** is the transaction in which a holder gives up vouchers in order to withdraw.
- A **checkpoint** is the last block that the verifier has accepted. It is stored on Solana.
- A **root** is a short fingerprint of a whole list. If one entry changes, the root changes.
- A **marker** is the permanent record on Solana that says what became of one burn: paid or cancelled.
- The **company** is the business behind Post Fiat. It pays for the move and runs the services. The **operator** is the person at the company who holds the key for pausing the verifier.

## 2. The rules

Each rule gives the reason and an example. INT stands for interim.

**INT-1. The first bridge finishes its work before the block format changes.** The chain may start FastPay only after the exchange in INT-4 is complete. Until the new format begins, the committee and its keys stay as they are.

*Why.* The first verifier accepts proofs from one fixed program only. This program goes from block to block and expects today's format, today's kind of signature and the original committee. It cannot pass a block that differs. It does not help to save the last old block, because a burn made later is in a later block.

*Example.* The checkpoint is block 700. Alice burns 2 vouchers in block 799. One proof can cover at most 65 blocks, so somebody first moves the checkpoint to 765 and then proves the burn in 799. Alice gets 2 USDC. If block 800 has the new format, a burn in block 800 can never be proved to the first verifier.

**INT-2. The second bridge has its own vault, verifier and vouchers, and otherwise follows the first.** The [specification of the first bridge](solana-bridge-v1.md) applies, with these differences:

1. **It reads the new blocks.** The program that proves burns can read today's blocks and those of FastPay and Cobalt (INT-3). The verifier accepts only this program, and the vault obeys only this verifier. So all three are new.
2. **It is kept apart.** It has its own name, its own kind of voucher and its own records. A deposit or a burn on one bridge never counts on the other.
3. **The limit counts what is in the vault now.** The vault keeps a running balance: deposits minus payments. It refuses a deposit that would bring the balance above 100 USDC, and one deposit can have at most 25. In the first vault the 100 counts everything ever deposited, so that vault fills up for good. On the chain the same 100 USDC hold for credits minus recorded payments, in place of the first bridge's limits on all credits and on credits per period. Money that somebody sends to the vault without a deposit counts nowhere.
4. **More than two thirds of the validators record what happened on Solana,** from the first day on (INT-5). On the first bridge the council does this.
5. **No deposit gets stuck.** If the named account cannot receive vouchers, the chain credits them once to a fixed account of the company, which can always receive. The company gives them back to the depositor. The second vault itself refuses a deposit with an expiry date, and the chain never lets a deposit expire.

After a withdrawal the vault has room at once, but the chain has room only when the payment is recorded. If a new deposit arrives in between, its credit waits and is tried again. It is never refused for good, also not when the list of Solana's voters is renewed in the meantime.

The operator can pause the verifier, as today. During a pause nothing is paid and nothing is cancelled. Deposits cannot be paused, so the company then also takes the deposit page down. A burn that has not been paid can be cancelled, either by the owner of the wallet it names or by the operator. The holder gets the vouchers back when the chain has recorded this. The operator can hold withdrawals up in this way, but can never send the money to somebody else.

*Why.* The trust is the same as in the first bridge, apart from the company's promise to give back deposits that could not be credited. The largest known danger is also the same. The proofs rest on a mathematical curve called BN254, and the [Ethereum Foundation said on 6 December 2026](https://blog.ethereum.org/2026/12/06/bn254-security-warning) that it should be treated as insecure. No attack has been published. Somebody who could forge a proof could take everything in the vault, and that is why the limit stays at 100 USDC. In one respect the danger is greater than today: the vault can fill up again after a theft and be emptied again. So the company watches the vault, and the operator pauses it as soon as money leaves without a burn.

*Example.* The second vault holds 98 USDC. Alice wants to deposit 4, and the vault refuses. Bob withdraws 2, which leaves 96. Now Alice's 4 fit, and the vault is full at 100. Her 4 vouchers arrive when the chain has recorded Bob's withdrawal.

**INT-3. The verifier learns each new committee from the one before it.** It starts from a block of today's format. The number, the ID and the committee of this block are published before the opening, so that anybody with a copy of the chain can check them.

A proof moves the checkpoint forward by 1 to 65 blocks. It always begins at the latest checkpoint. For each block it shows that the block belongs to this chain, that it directly follows the one before, and that more than two thirds of the committee then in office signed it. Anybody can hand in a proof, and the company runs a service that does so all the time.

**In the new format** the signatures also cover the following fields. FastPay and Cobalt share one block header, and their specifications have to contain these fields before this bridge can be built.

| Field in the signed header of a block | What the verifier learns from it |
| --- | --- |
| Committee root | Who had the right to sign this block |
| Next committee root | Who has the right to sign the very next block |
| Bridge exits root | Which burns the chain accepted in this block |

**In today's format** only the last field exists. For these blocks the verifier uses the committee stored at the start, which does not change until the new format begins (INT-1).

**The change of format** needs no announcement. The first block of the new format is signed by the same committee as the block before. The program recognises the format from the signed bytes. The two formats are signed under different labels, so that a block of one can never pass as a block of the other. Once the verifier has accepted a block of the new format, it stores this on Solana and accepts no block of the old one any more. If the planned start of FastPay fails, the new format stays and names the same committee again. When a committee changes later, the outgoing committee signs the block that names its successor, and the successor signs from the following block on. The start of Cobalt is such a change too.

**Withdrawals from older blocks.** For every proof that moves the checkpoint, the verifier stores one permanent root over the blocks in it, with their numbers and their bridge exits roots. A withdrawal or a cancellation proves that the burn is in a block under one of these stored roots. It checks no signatures of validators and does not move the checkpoint. So a burn can be proved long after the checkpoint has moved on, a new checkpoint never spoils a withdrawal that is under way, and nobody can use an old block to start a branch of their own.

Before the second bridge opens, the chain must require the signatures of more than two thirds of the validators in office for three decisions: to start FastPay, to start Cobalt and to change the committee.

*Why.* A committee that could approve its own appointment could approve any withdrawal. So the right to sign always comes from the committee before, as in the [light clients of IBC](https://github.com/lfdt-ibc/ibc/blob/88ffc05c25168dc19d630fd8e1b3296b5b3eb056/spec/client/ics-007-tendermint-client/README.md), a published standard for bridges between chains. IBC also freezes a bridge when two different blocks were signed for the same place. We do not build this in, because nobody could lift such a freeze and all the money would be locked. The company watches for two such blocks, and the operator can pause. We therefore rely on more than two thirds of the validators being honest, and on former validators destroying their old keys. At present one operator runs all six validators of the test network, so this is trust in one operator. The same is true of the first bridge.

*Example.* Dana is to join the committee. The outgoing committee has six members, and five of them sign block 991, which names the new committee with Dana in it. Dana's signature on block 991 would not count. In block 992 it counts. A former member who signs a different block 700 today achieves nothing, because the checkpoint is far beyond 700.

**INT-4. The company pays first, then the chain exchanges the vouchers.** Only a holder can burn vouchers, and some holders may never come back. So the chain does not wait for them. The steps are these:

1. **Pay in.** When the second vault is set up, the amount to be paid in is fixed. Until it has arrived, the vault accepts deposits only from the company, and then it opens to everybody by itself. The company deposits as much as the first vault can still owe: 100 USDC minus everything the first vault has paid out so far, in portions of at most 25. The vouchers go to one locked account that belongs to the chain and has no key. Nothing can leave it before the exchange, not even by a right of the issuer. If somebody else names it in a deposit, the vouchers go to the company's account of INT-2, number 5. The locked money counts towards the limit of 100, so at first the second vault has only as much room as the first has already paid out. Until the first vault is full, people can go on depositing there.
2. **End the deposits into the first vault.** The first vault has no switch for this. It stops only when 100 USDC have been deposited over its lifetime. So the chain first lowers the smallest withdrawal to one millionth of a USDC. Then the company deposits, withdraws and repeats until the limit is reached. The money comes back each time, so this costs only fees.
3. **Settle the deposits.** Every deposit into the first vault that can be proved is credited. Then the chain ends credits on the first bridge for good. Only after that does the company compare all receipts in the vault with the credits. If one was never credited, for example because its proof is lost, it is written down by name and the company pays the depositor. In this order no deposit can be paid twice.
4. **Settle the withdrawals.** The chain accepts no new burns on the first bridge. Each burn already made is paid, because anybody can hand in its proof. If it cannot be paid, for example because the receiving account is frozen, the operator cancels it. The chain records each result, and after a cancellation it returns the vouchers. No burn may be left open.
5. **Exchange.** More than two thirds of the validators sign a statement about the first vault as it stands in one final block of Solana: all deposits, the sum of all recorded payments, and that the vault holds at least the difference. The statement names the chain, the committee, both bridges and the block. The chain checks that this block is not older than the last deposit, payment or cancellation, and that the difference covers all old vouchers. Then the chain replaces, in one block, every old voucher with a new one from the locked account, and the first bridge ends. What is left in the locked account goes to an account of the company named beforehand.

Each step begins only when the one before is complete. If something interrupts the work, it goes on from the final records on both chains, and never from the assumption that a payment failed because no answer came.

*Why.* The money is there before the claims move, so every voucher is covered at every moment. Steps 3 and 4 make sure that nobody can be paid twice, once by each vault. The exchange happens in a single block, so it either happens completely or not at all. A deposit that cannot be credited must not stop everybody else, and that is why the company takes it over.

*Example.* The first vault has taken in 98 USDC and paid out 90, so it owes 8. The company puts 10 into the second vault. Then it deposits the last 2 into the first vault and withdraws them again. The first vault now owes the same 8: 5 to Alice and 3 to Bob. In the exchange both get new vouchers, and 8 of the 10 locked ones are used. The other 2 go back to the company. The 8 old dollars stay in the first vault for good.

**INT-5. More than two thirds of the validators record what happened on Solana.** The chain cannot look at Solana itself. On the first bridge today a small council tells it what was paid or cancelled, and the council also renews the list of Solana's voters that deposits are checked against. The council loses its power when Cobalt starts. On the second bridge the validators in office do both from the first day on, so nothing has to be changed over later.

- **Payment.** Before it signs, a validator checks in a final block of Solana that the marker says paid, and that the right amount went from the vault to the right wallet.
- **Refund.** It checks that the marker says cancelled and that no money left the vault for this burn.
- **What a signature covers.** The chain, the committee, the bridge, the burn, the result, and the block and transaction on Solana. If the committee changes before enough signatures are there, they are collected anew.
- **What the chain checks.** The burn belongs to this bridge and is still open, and the transaction on Solana has not been used for another burn. Then it closes the burn once. After a refund it returns the vouchers, even if the account has to be set up again.

*Why.* The validators already decide about every burn, so this adds no new trust. Proving each marker instead would need another program, and it would gain little. If more than two thirds of the validators were dishonest, they could record a false result.

*Example.* Bob burns 3 vouchers shortly before Cobalt starts, and then cancels on Solana. Three validators have signed when the committee changes. Their signatures no longer count. Five of the six members of the new committee check the marker and sign. Bob gets his 3 vouchers back, once.

**INT-6. The whole move is rehearsed on copies first.** The second bridge opens to the public only when all six points have been shown.

| What must be true | How it is shown |
| --- | --- |
| The installed programs are the published ones, and nobody can change them. | Build them from the published source, compare them byte by byte, and check that no key for changes exists. |
| Both bridges work side by side and never mix. | Deposit and withdraw on both. Offer each one the receipts and burns of the other. |
| The limits hold. | Try 25 and 26 USDC in one deposit. Fill the vault to 100, pay out, and fill it again before the payment is recorded. Deposit to an account that cannot receive. |
| The exchange survives an interruption. | Stop after each step of INT-4 and go on. Include a holder who never answers, a deposit whose proof is lost and a cancelled burn. |
| Both starts and a change of committee work. | Carry an open deposit and an open withdrawal through each. Include a start that fails. |
| A computer that replays everything gets the same result. | Replay from the first block and from a checkpoint, and compare balances, markers and roots. |

*Why.* The programs on Solana cannot be repaired afterwards.

*Example.* In the rehearsal the proof of Alice's deposit of 9 is handed in twice, and so is the proof of Bob's withdrawal of 4. Alice gets 9 vouchers and Bob gets 4 USDC, each once.

## 3. The order of work

1. The shared block header of FastPay and Cobalt is specified with the fields of INT-3.
2. The proof program, the verifier and the vault are built. They cannot be changed later, so the header, the signatures and the rules for the committee have to be final in both specifications by then. If one of these rules changes afterwards, a new pair is needed and the exchange is done again.
3. The rehearsal passes.
4. The second bridge opens, and the exchange takes place.
5. FastPay starts.
6. Cobalt starts at a later change of committee.

If a step takes longer, the steps before it stay in force and the bridge goes on working. If the later bridge without an owner is ready one day, new deposits go there, and this one stays open for withdrawals.

## 4. Statements to be proved in Lean

These are statements about the rules, not about the code. They assume that proofs cannot be forged and that more than two thirds of each committee are honest. The proofs are still to be written.

1. Every block that the verifier accepts was signed by the committee that the block before it named, or, before the new format begins, by the committee stored at the start.
2. Each deposit is credited at most once, and only on its own bridge.
3. No burn is both paid and refunded.
4. The exchange gives every holder the same number of vouchers as before, and after it no old voucher can be paid by the first vault.
5. At every moment each vault holds at least what its open claims add up to.

## 5. Sources, code and tests

| Rule | Where it comes from | Code to extend | First test |
| --- | --- | --- | --- |
| INT-1 | First bridge, section 10 | `crates/pfusdc_proofs` | A proof across the first new block is refused by the old program. |
| INT-2 | First bridge, sections 2 to 8 | `solana/pfusdc-vault`, `solana/pfusdc-egress-verifier/src/vault.rs`, `crates/execution/src/solana_bridge.rs` | Pay 2 out of a vault with 98, then accept 4. |
| INT-3 | IBC light clients (ICS-02 and ICS-07). FastPay, rules FPAY-23 to 27 and 33. Cobalt, rules COB-15 to 21. Not to freeze is our own choice, and so are the stored roots. | `programs/pfusdc-egress`, `solana/pfusdc-egress-verifier` | Dana's signature on block 991 does not count. |
| INT-4 | Our own rule, built on the accounting of the first bridge, section 8 | `crates/execution/src/issued_asset_ledger_helpers.rs`, `crates/node/src/solana_exit_governance.rs` | Pay in 10, exchange 8, give back 2. |
| INT-5 | First bridge, sections 7 and 10, with the validators in place of the council | `crates/node/src/solana_exit_governance.rs`, `crates/node/src/policy/renewal.rs` | Bob's refund is recorded once, across a change of committee. |
| INT-6 | Ours | The test network of the node | The replay gives the same roots. |

## Appendix. What the exchange has to move

The exchange block runs before all ordinary transactions. It first checks again that steps 1 to 4 of INT-4 are complete, that the first vault holds at least what the old vouchers add up to, and that the locked vouchers are enough.

Old vouchers can be in several places. Each keeps its owner and its conditions, also a freeze:

- **Ordinary accounts.** The balance is replaced. If the account cannot hold the new voucher yet, the block sets it up.
- **Open offers** that sell or ask for old vouchers. They are cancelled, and what they held goes back to the owners before the replacement.
- **Vouchers that are held back**, for example until a check of the recipient or a condition of a payment is complete. They are replaced where they are, and the condition stays.
- **Fees, reserves and market pools of the chain**, and vouchers in older forms of coins. They are replaced in the same way.
- **The private pool.** Its owners are hidden, so the chain cannot replace their vouchers one by one. From the opening of the second bridge on, no old vouchers can go into the pool. If some are still inside at the exchange, the chain knows their sum and keeps as many new vouchers aside for them. The old kind of voucher then exists only for taking it out of the pool, and whoever does so gets new ones from this store. In the books these claims count once.

At the end the block removes the old claims from the books and records that the exchange has happened, so that it can never run twice.
