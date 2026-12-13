// Called only on the transaction's scratch ledger. No funds are escrowed:
// authorization is for this NFT and one specific, expiring price.
fn apply_nft_offer(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    tx: &SignedNftTransaction,
    op: &postfiat_types::NftOfferOperation,
    height: u64,
) -> Result<(), (&'static str, String)> {
    use postfiat_types::{NftOffer, NftOfferAction::*};
    let actor = &tx.unsigned.source;
    let nft = ledger
        .nfts_by_id
        .get_mut(&op.nft_id)
        .ok_or(("missing_nft", "unknown NFT".into()))?;
    if nft.burned
        || nft.flags & NFT_FLAG_TRANSFERABLE == 0
        || nft.collection_flags & NFT_COLLECTION_FLAG_TRANSFER_LOCKED != 0
    {
        return Err(("nft_not_transferable", "NFT cannot trade".into()));
    }
    let seller = nft.owner.clone();
    let issuer = nft.issuer.clone();
    let royalty = if issuer == seller {
        0
    } else {
        nft.issuer_transfer_fee
    };
    nft.offers.retain(|o| o.expires > height);
    let find = |id: &str| {
        nft.offers
            .iter()
            .find(|o| o.id == id)
            .ok_or(("nft_offer_missing", "offer absent or expired".to_string()))
    };
    let (buyer, gross, commission) = match &op.action {
        Create {
            sell,
            price,
            expires,
        } => {
            if *sell != (*actor == seller)
                || *expires <= height
                || *expires - height > 100_000
                || *price <= royalty
                || nft.offers.iter().any(|o| &o.maker == actor)
                || (!sell && nft.offers.iter().filter(|o| !o.sell).count() >= 64)
            {
                return Err((
                    "invalid_nft_offer",
                    "side, price, expiry or capacity".into(),
                ));
            }
            nft.offers.push(NftOffer {
                id: nft_transaction_tx_id(tx),
                maker: actor.clone(),
                sell: *sell,
                price: *price,
                expires: *expires,
            });
            if !sell {
                let balance = ledger.account(actor).unwrap().balance;
                if balance
                    .checked_sub(*price)
                    .is_none_or(|b| account_reserve_violation(actor, b).is_some())
                {
                    return Err(("insufficient_funds", "bid exceeds spendable balance".into()));
                }
            }
            return Ok(());
        }
        Cancel { id } => {
            if &find(id)?.maker != actor {
                return Err(("nft_offer_unauthorized", "maker only".into()));
            }
            nft.offers.retain(|o| &o.id != id);
            return Ok(());
        }
        Accept { id } => {
            let order = find(id)?;
            if order.sell == (*actor == seller) {
                return Err(("nft_offer_unauthorized", "counterparty only".into()));
            }
            (
                if order.sell {
                    actor.clone()
                } else {
                    order.maker.clone()
                },
                order.price,
                0,
            )
        }
        Broker { bid, ask, fee } => {
            let buy = find(bid)?;
            let sell = find(ask)?;
            if buy.sell
                || !sell.sell
                || *actor == seller
                || actor == &buy.maker
                || buy
                    .price
                    .checked_sub(sell.price)
                    .is_none_or(|spread| *fee > spread)
            {
                return Err(("invalid_nft_cross", "sides or broker fee".into()));
            }
            (buy.maker.clone(), buy.price, *fee)
        }
    };
    let payer = ledger
        .account_mut(&buyer)
        .ok_or(("missing_buyer", "buyer absent".into()))?;
    check_guarded_debit(genesis, payer, height, gross.into(), true)
        .map_err(|code| (code, "NFT buyer spending policy".into()))?;
    payer.balance = payer
        .balance
        .checked_sub(gross)
        .ok_or(("insufficient_funds", "unfunded NFT bid".into()))?;
    if let Some(message) = account_reserve_violation(&buyer, payer.balance) {
        return Err(("below_account_reserve", message));
    }
    let proceeds = gross
        .checked_sub(commission)
        .and_then(|v| v.checked_sub(royalty))
        .ok_or(("invalid_nft_cross", "fees exceed payment".into()))?;
    for (address, amount) in [(&seller, proceeds), (&issuer, royalty), (actor, commission)] {
        if amount == 0 {
            continue;
        }
        let account = ledger
            .account_mut(address)
            .ok_or(("missing_recipient", "NFT payee absent".into()))?;
        account.balance = account
            .balance
            .checked_add(amount)
            .ok_or(("balance_overflow", "NFT payment overflow".into()))?;
    }
    let nft = ledger.nfts_by_id.get_mut(&op.nft_id).unwrap();
    nft.owner = buyer;
    nft.offers.clear();
    Ok(())
}
