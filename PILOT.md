# BMNRC · Internal test. Sponsor funds only.

**Keep closed until approved.** Both release heights are unset. Pin the voting switch first and a strictly later NATIVE_MARKET_RELEASE in the same signed build. Record both heights in the signed timing file. Route creation and opening are issuer transactions. This is a single, irreversible lifetime allowance. The issuer controls the external account. An attestation does not give the buyer control of that portfolio. The full $10 of sponsor cash can be lost. There is no public invitation, transferable coin, guaranteed conversion to external USDC or Ethereum leg.

## Founder decisions

1. Approve the validator release and height on the pinned testnet genesis, the wallet build, the replacement BMNRC publication path and the named operators. Require an independent check of the release and fresh proofs before funding.
2. Confirm the existing BMNRC issuer, one distinct sponsor wallet, the current Solana PFUSDC series and an opening window short enough for two proofs. Approve the $8 junior contribution and $2 wallet funding, $1 launch price, 50 bp buy fee, 5 bp ordinary exit fee, fee-free return at cost and public-first losses.
3. Set a separate cap for PFT, Solana fees, proof generation and any account data charges. Decide who stops publication and reconciles losses if cash or a proof expires. No other assets or customers.

## Preparing an action

Use a verified read-only replica on `postfiat-testnet-1`. Compare finalized height, block hash and root with a second replica. Verify genesis `ded9fc1113e6ca7325091d51277fd6a9b79ceb92a20c6aef633f5b86cce45db5bae4079ca309df20efa3691f5e55d5f1` and the full BMNRC and PFUSDC IDs pinned in [bmnrc_pilot.py](ops/b24-live/bmnrc_pilot.py). Verify the route class and source independently. The wallet and issuer need PFT for fees and receiving limits. Use the approved nonfixture binaries. Never take addresses, balances or signing material from the local scenario.

From the L1 checkout, set `REPLICA`, `WALLET`, `SERIES`, `ACTION` and `PRICE_DIR` to the approved inputs. Use a new private work directory for each intent. Refresh the inspection before **every** action. The two preparation commands below are alternatives and emit unsigned JSON.

```sh
policy-operator inspect "$REPLICA" > state.json
python3 ops/b24-live/bmnrc_pilot.py "$ACTION" state.json "$WALLET" "$SERIES" > action.json
"$BMNRC_PRICE" state.json "$PRICE_DIR/proof-calldata.bin" "$PRICE_DIR/public-values.bin" > price.json
```

`BMNRC_PRICE` is the built `postfiat-execution` example `bmnrc_price`. Feed only a successful, inspected intent to the approved issuer signer. Use the existing fee quote, also check the active mempool floor, then sign and submit once. Record the transaction ID, require a confirmed accepted receipt, compare all six finalized states and check the effect below. On a timeout look up the transaction and sequence before doing anything else. Never replay a paid step on a missing browser response.

## Live sequence after the upgrade

| Step | Action and money exposed | Check and way back |
|---|---|---|
| 1 | $0. Verify the agreed height has passed, the voting rule and NAV overlay are active, the release supports the native tuple, and all six validators agree. Stop the older zero-supply publisher for BMNRC. | Require zero inventory, no competing routes or pending packets and no halt. Verify a dry run of the new publisher. If any check fails stay closed. |
| 2 | Up to $10 plus fees. Establish receiving limits and fund $8 to the issuer and $2 to the sponsor from the same fresh, counted Solana series. | Before funding require **at least 80 blocks left** for the entire bucket. Verify the active unsuperseded profile, all unreleased deposits, counted allocations and free balances. Use the calculation below. Allow enough receiving room for both repayments. Before locking cash, return free balances through the approved bridge exit if available. A PFUSDC transfer alone does not recover external USDC. |
| 3 | $10 on chain. Obtain a fresh BMNRC SP1 observation excluding route cash. Prepare `price.json`, check its epoch, proof, roots, portfolio and zero supply at $1, then submit. | Match all six submitted packets. Send `nav_epoch_finalize` using exactly the submitted issuer, asset_id, epoch and reserve_packet_hash. Check finalized status. On mismatch leave the route unopened. |
| 4 | $10 on chain. Run `init`, check disabled `NATIVE_ONLY-<WALLET>` with no bridge bindings, then `open` with just `SERIES`. Run `fund` once. | Check the one-coin limit, $8 principal and locked supply equal to the verified portfolio plus $8 at $1. If interrupted check the funding sequence and pause. After funding run `pause`, verify paused, settle any outstanding hold or coin, then `close` and `withdraw` in order. |
| 5 | $8 junior plus a $1.005 hold. In Task Node open NAVCoins → BMNRC → Buy → Review purchase. Check the internal label, price, fees, expiry and wallet. Confirm once. | Check +1 BMNRC, 0.995 PFUSDC remaining, $9 principal and $0.005 outside NAV. If interrupted reopen Market → BMNRC. Review release only for a matching unused on-chain hold, even after expiry. Pay the separately quoted fee. An accepted purchase must be sold back. |
| 6 | Same $10 exposed. Run `pause`. Keep buying paused. Take the next genuine observation after the sale. Wait for its committed cutoff. Prepare and finalize as in step 3, then `roll`. | Check one public coin, unchanged locked supply, same $9 principal counted once and price floored to six decimals from (portfolio + principal) / total coins. Never manufacture a market move. Stop and investigate a fall over 5% below the opening portfolio, missing evidence or a discrepancy. For an incident use `nav_halt` with issuer, asset_id, halted=true and a reason. A halt enables the fee-free return. |
| 7 | $9.005 in custody. At a current price select Cash in BMNRC at NAV, enter 1 and review. At $1 expect $0.9995. If the price window has passed, trading is halted or bridge evidence has aged out, select Return 1 BMNRC → Review return. Expect $1 from the pool with no exit fee. | Check the exact payout and any shortfall. Cancel before signing or accept the loss of any unpaid amount. Get the fee quote, sign once and verify the receipt, zero public balance and credited PFUSDC. The buyer needs no operator action, new proof or pause to return the coin. |
| 8 | $8.0055 remains after a flat sale or $8.005 after return at cost. Verify paused and no holds or public coins, run `close`, verify disabled, then `withdraw` with the empty source list. | Require zero inventory, principal and fees, issuer credited last and lifetime usage still one. The sale is permanently retired. Reconcile both wallets and verify any approved bridge exits separately. For later BMNRC updates use a new observation after withdrawal and repeat step 3 with zero supply and zero route cash. Resolve any halt first. Check the new finalized epoch on all six. Stop on mismatch. |

## Timing and risk

At finalized height H take the earlier of profile expiry minus one and the oldest unreleased deposit’s creation height plus the profile’s maximum snapshot age. Omit the deposit bound only for an unlimited age. Require that last usable block to be at least H + 80 before funding, even when the oldest deposit belongs to someone else. This operating minimum budgets one price window. If two proofs and settlement need longer, require that larger budget. Recheck before locking cash. A new price cannot extend bridge evidence.

Ordinary pricing ends at the earliest of the signed policy end, finalization plus at most 80 blocks, observation end plus 100 blocks and applicable profile or backing limits. A rejected packet cannot record a halt. **Small withdrawals cannot be distinguished from market moves.** The rule compares each proof’s external portfolio with the opening value excluding the $8 contribution. Exactly 95% passes. Repeated small falls cannot reset the floor.

The buyer can wait out a fall and return at cost, effectively a put option with no separate premium. The buyer still spends the 0.005 purchase fee and network fees. **The sponsor pays at most 1 PFUSDC once**, limited to principal in custody. Even if the coin becomes worthless, the extra payout over its value cannot exceed that dollar. A return retires the whole coin. The sponsor bears any loss on the outside portfolio separately. PFUSDC can lose value or become impossible to bridge out.

## Cost

A flat round trip costs the wallet 0.0055 PFUSDC plus network fees, or 0.005 plus network fees after a full return at cost. Retained fees go to the owner last. The combined sponsor retains 10 PFUSDC before external costs if fully paid. Check current PFT fees including a possible 0.001 PFT key appointment, and budget separately for proofs, bridge and account charges.
