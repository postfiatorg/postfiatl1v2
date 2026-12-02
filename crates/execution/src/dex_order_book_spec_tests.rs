    // Tests that pin the behaviour described in docs/specs/dex-order-book-v1.md.
    // Each test names the rule it checks. They run with `asset_gate_v1` not
    // active unless stated.

    struct DexSpecFixture {
        genesis: Genesis,
        ledger: LedgerState,
        usd: String,
    }

    fn dex_spec_fixture(parties: &[(&MlDsa65KeyPair, u64, u64)]) -> DexSpecFixture {
        let genesis = Genesis::new("postfiat-local");
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut accounts = Vec::new();
        let mut lines = Vec::new();
        for (key, pft, usd) in parties {
            let address = address_from_public_key(&key.public_key);
            accounts.push(Account::new(
                address.clone(),
                *pft,
                Some(bytes_to_hex(&key.public_key)),
            ));
            let mut line = TrustLine::new(address, issuer, asset.asset_id.clone(), 1_000_000, 10)
                .expect("line");
            line.balance = *usd;
            lines.push(line);
        }
        let usd = asset.asset_id.clone();
        DexSpecFixture {
            genesis,
            ledger: LedgerState::new_with_assets(accounts, vec![asset], lines),
            usd,
        }
    }

    /// Places `sell_amount` of `sell` for `buy_amount` of `buy` at `height`
    /// with the minimum fee. Returns the receipt and the fee paid.
    #[allow(clippy::too_many_arguments)]
    fn dex_spec_offer(
        fixture: &mut DexSpecFixture,
        key: &MlDsa65KeyPair,
        sell: &str,
        sell_amount: u64,
        buy: &str,
        buy_amount: u64,
        expiration_height: u64,
        height: u64,
    ) -> (Receipt, u64) {
        let owner = address_from_public_key(&key.public_key);
        let sequence = fixture.ledger.account(&owner).expect("owner").sequence + 1;
        let transaction = signed_offer_transaction_with_minimum_fee(
            &fixture.genesis,
            &fixture.ledger,
            key,
            OFFER_CREATE_TRANSACTION_KIND,
            sequence,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner,
                taker_gets_asset_id: sell.to_string(),
                taker_gets_amount: sell_amount,
                taker_pays_asset_id: buy.to_string(),
                taker_pays_amount: buy_amount,
                expiration_height,
            }),
            height,
        );
        let fee = transaction.unsigned.fee;
        let receipt =
            execute_offer_transaction(&fixture.genesis, &mut fixture.ledger, &transaction, height);
        (receipt, fee)
    }

    fn dex_spec_usd(fixture: &DexSpecFixture, key: &MlDsa65KeyPair) -> u64 {
        fixture
            .ledger
            .trustline_for_account_asset(&address_from_public_key(&key.public_key), &fixture.usd)
            .expect("line")
            .balance
    }

    fn dex_spec_pft(fixture: &DexSpecFixture, key: &MlDsa65KeyPair) -> u64 {
        fixture
            .ledger
            .account(&address_from_public_key(&key.public_key))
            .expect("account")
            .balance
    }

    /// R6, R8: a fill executes at the maker's price. A taker whose want is met
    /// for less than its limit gets the unspent sell side back and leaves no offer.
    #[test]
    fn dex_fill_executes_at_maker_price_and_refunds_unspent_taker_funds() {
        let maker = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[(&maker, 1_000, 500), (&taker, 1_000, 0)]);
        let usd = fixture.usd.clone();
        // Maker sells 50 USD for 25 PFT: 0.5 PFT per USD.
        assert!(dex_spec_offer(&mut fixture, &maker, &usd, 50, "PFT", 25, 0, 1).0.accepted);
        // Taker would pay up to 100 PFT for 50 USD: 2 PFT per USD.
        let (receipt, fee) = dex_spec_offer(&mut fixture, &taker, "PFT", 100, &usd, 50, 0, 2);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "filled");
        assert!(receipt.offer_id.is_none());
        assert_eq!(receipt.offer_fills.len(), 1);
        assert_eq!(receipt.offer_fills[0].maker_sends_amount, 50);
        assert_eq!(receipt.offer_fills[0].taker_sends_amount, 25);
        assert_eq!(dex_spec_usd(&fixture, &taker), 50);
        // 25 PFT spent, 75 PFT of the 100 locked came back, no reserve held.
        assert_eq!(dex_spec_pft(&fixture, &taker), 1_000 - fee - 25);
        // One fill, no stored offer: base fee 22 (an 11,2xx-byte transaction) plus one match fee.
        assert_eq!(receipt.state_expansion_fee, 0);
        assert_eq!(fee, 22 + OFFER_MATCH_CROSS_FEE);
        assert_eq!(receipt.fee_burned, fee);
    }

    /// R9: the stored remainder of a partly filled taker is what is left of
    /// each side, so its price is not the taker's original limit price.
    #[test]
    fn dex_residual_offer_price_differs_from_the_original_limit() {
        let maker = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[(&maker, 1_000, 500), (&taker, 1_000, 0)]);
        let usd = fixture.usd.clone();
        // Maker sells 50 USD for 25 PFT: 0.5 PFT per USD.
        assert!(dex_spec_offer(&mut fixture, &maker, &usd, 50, "PFT", 25, 0, 1).0.accepted);
        // Taker offers 100 PFT for 100 USD: limit 1 PFT per USD.
        let (receipt, fee) = dex_spec_offer(&mut fixture, &taker, "PFT", 100, &usd, 100, 0, 2);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "partially_filled");
        assert_eq!(receipt.offer_fills[0].maker_sends_amount, 50);
        assert_eq!(receipt.offer_fills[0].taker_sends_amount, 25);
        let residual = fixture
            .ledger
            .offer(receipt.offer_id.as_deref().expect("residual id"))
            .expect("residual")
            .clone();
        // 75 PFT for 50 USD: 1.5 PFT per USD, above the 1 PFT per USD limit.
        assert_eq!(residual.taker_gets_amount_remaining, 75);
        assert_eq!(residual.taker_pays_amount_remaining, 50);
        assert_eq!(residual.original_taker_gets_amount, 100);
        assert_eq!(residual.original_taker_pays_amount, 100);
        assert_eq!(
            dex_spec_pft(&fixture, &taker),
            1_000 - fee - 100 - OFFER_OBJECT_RESERVE
        );
        assert_eq!(receipt.state_expansion_fee, OFFER_STATE_EXPANSION_FEE);
        // Base fee 22, 10 for the stored remainder, 1 for the fill.
        assert_eq!(fee, 22 + OFFER_STATE_EXPANSION_FEE + OFFER_MATCH_CROSS_FEE);
    }

    /// R5: makers are taken best price first, then oldest first.
    #[test]
    fn dex_matching_takes_best_price_first_then_oldest() {
        let old_same = ml_dsa_65_keygen().expect("maker");
        let new_same = ml_dsa_65_keygen().expect("maker");
        let best = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[
            (&old_same, 1_000, 100),
            (&new_same, 1_000, 100),
            (&best, 1_000, 100),
            (&taker, 1_000, 0),
        ]);
        let usd = fixture.usd.clone();
        // 2 PFT per USD at height 1, the same price at height 2, 1 PFT per USD at height 3.
        assert!(dex_spec_offer(&mut fixture, &old_same, &usd, 10, "PFT", 20, 0, 1).0.accepted);
        assert!(dex_spec_offer(&mut fixture, &new_same, &usd, 10, "PFT", 20, 0, 2).0.accepted);
        assert!(dex_spec_offer(&mut fixture, &best, &usd, 10, "PFT", 10, 0, 3).0.accepted);
        let (receipt, _) = dex_spec_offer(&mut fixture, &taker, "PFT", 60, &usd, 30, 0, 4);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "filled");
        let owners: Vec<&str> = receipt
            .offer_fills
            .iter()
            .map(|fill| fill.maker_owner.as_str())
            .collect();
        assert_eq!(
            owners,
            vec![
                address_from_public_key(&best.public_key).as_str(),
                address_from_public_key(&old_same.public_key).as_str(),
                address_from_public_key(&new_same.public_key).as_str(),
            ]
        );
        // 10 + 20 + 20 PFT spent for 30 USD; 10 PFT of the 60 locked came back.
        assert_eq!(dex_spec_usd(&fixture, &taker), 30);
        let sent: Vec<u64> = receipt
            .offer_fills
            .iter()
            .map(|fill| fill.taker_sends_amount)
            .collect();
        assert_eq!(sent, vec![10, 20, 20]);
    }

    /// R7: a maker whose remaining amounts share no common factor fills whole
    /// or not at all. A taker too small for it skips it and trades at a worse price.
    #[test]
    fn dex_indivisible_maker_is_skipped_for_a_worse_price() {
        let coprime = ml_dsa_65_keygen().expect("maker");
        let divisible = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[
            (&coprime, 1_000, 100),
            (&divisible, 1_000, 100),
            (&taker, 1_000, 0),
        ]);
        let usd = fixture.usd.clone();
        // 7 USD for 13 PFT: about 1.857 PFT per USD, the better price. gcd(7, 13) = 1.
        assert!(dex_spec_offer(&mut fixture, &coprime, &usd, 7, "PFT", 13, 0, 1).0.accepted);
        // 10 USD for 20 PFT: 2 PFT per USD.
        assert!(dex_spec_offer(&mut fixture, &divisible, &usd, 10, "PFT", 20, 0, 1).0.accepted);
        // Taker wants 5 USD for up to 10 PFT.
        let (receipt, _) = dex_spec_offer(&mut fixture, &taker, "PFT", 10, &usd, 5, 0, 2);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "filled");
        assert_eq!(receipt.offer_fills.len(), 1);
        assert_eq!(
            receipt.offer_fills[0].maker_owner,
            address_from_public_key(&divisible.public_key)
        );
        assert_eq!(receipt.offer_fills[0].maker_sends_amount, 5);
        assert_eq!(receipt.offer_fills[0].taker_sends_amount, 10);
        // The better-priced offer is untouched.
        let coprime_offer_id = offer_id(
            &fixture.genesis.chain_id,
            &address_from_public_key(&coprime.public_key),
            1,
        )
        .expect("offer id");
        let resting = fixture.ledger.offer(&coprime_offer_id).expect("offer");
        assert_eq!(resting.state, OFFER_STATE_OPEN);
        assert_eq!(resting.taker_gets_amount_remaining, 7);
    }

    /// R10: one transaction fills at most 64 makers. The rest of the taker rests.
    #[test]
    fn dex_one_transaction_crosses_at_most_64_makers() {
        let maker = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[(&maker, 5_000, 500), (&taker, 5_000, 0)]);
        let usd = fixture.usd.clone();
        for _ in 0..65 {
            assert!(dex_spec_offer(&mut fixture, &maker, &usd, 1, "PFT", 1, 0, 1).0.accepted);
        }
        let taker_address = address_from_public_key(&taker.public_key);
        let transaction = signed_offer_transaction_with_minimum_fee(
            &fixture.genesis,
            &fixture.ledger,
            &taker,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: taker_address,
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 65,
                taker_pays_asset_id: usd.clone(),
                taker_pays_amount: 65,
                expiration_height: 0,
            }),
            2,
        );
        // R12: base fee, 10 for the stored remainder, 1 per fill.
        assert_eq!(
            transaction.unsigned.fee,
            minimum_offer_transaction_fee(&transaction)
                + OFFER_STATE_EXPANSION_FEE
                + 64 * OFFER_MATCH_CROSS_FEE
        );
        let receipt =
            execute_offer_transaction(&fixture.genesis, &mut fixture.ledger, &transaction, 2);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "partially_filled");
        assert_eq!(receipt.offer_fills.len(), MAX_DEX_CROSSES_PER_TRANSACTION);
        let residual = fixture
            .ledger
            .offer(receipt.offer_id.as_deref().expect("residual id"))
            .expect("residual");
        assert_eq!(residual.taker_gets_amount_remaining, 1);
        assert_eq!(residual.taker_pays_amount_remaining, 1);
        // The book is crossed after the transaction: the 65th maker still rests.
        assert_eq!(
            fixture
                .ledger
                .offers
                .iter()
                .filter(|offer| offer.state == OFFER_STATE_OPEN)
                .count(),
            2
        );
    }

    /// R11: an expired offer is not matched, and its funds stay locked until
    /// the owner cancels it. R3: a new offer that is already expired is refused.
    #[test]
    fn dex_expired_offer_is_not_matched_and_stays_locked_until_cancel() {
        let maker = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[(&maker, 1_000, 100), (&taker, 1_000, 0)]);
        let usd = fixture.usd.clone();
        // Expires at height 5: matchable through height 4.
        assert!(dex_spec_offer(&mut fixture, &maker, &usd, 40, "PFT", 80, 5, 1).0.accepted);
        assert_eq!(dex_spec_usd(&fixture, &maker), 60);
        let (receipt, _) = dex_spec_offer(&mut fixture, &taker, "PFT", 80, &usd, 40, 0, 5);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "accepted");
        assert!(receipt.offer_fills.is_empty());
        let maker_address = address_from_public_key(&maker.public_key);
        let maker_offer_id =
            offer_id(&fixture.genesis.chain_id, &maker_address, 1).expect("offer id");
        let expired = fixture.ledger.offer(&maker_offer_id).expect("offer").clone();
        assert_eq!(expired.state, OFFER_STATE_OPEN);
        assert_eq!(expired.reserve_paid, OFFER_OBJECT_RESERVE);
        assert_eq!(dex_spec_usd(&fixture, &maker), 60);

        // A new offer whose expiry is not above the block height is refused.
        let before = fixture.ledger.clone();
        let (refused, _) = dex_spec_offer(&mut fixture, &maker, &usd, 1, "PFT", 1, 9, 9);
        assert!(!refused.accepted);
        assert_eq!(refused.code, "offer_expired");
        assert_eq!(fixture.ledger, before);

        // The owner cancels after expiry and gets the 40 USD and the reserve back.
        let pft_before = dex_spec_pft(&fixture, &maker);
        let cancel = signed_offer_transaction_with_minimum_fee(
            &fixture.genesis,
            &fixture.ledger,
            &maker,
            OFFER_CANCEL_TRANSACTION_KIND,
            2,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                offer_id: maker_offer_id.clone(),
                owner: maker_address,
            }),
            9,
        );
        let receipt = execute_offer_transaction(&fixture.genesis, &mut fixture.ledger, &cancel, 9);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(dex_spec_usd(&fixture, &maker), 100);
        assert_eq!(
            dex_spec_pft(&fixture, &maker),
            pft_before - cancel.unsigned.fee + OFFER_OBJECT_RESERVE
        );
        // Before asset_gate_v1 a canceled offer keeps its remaining amounts on record.
        let canceled = fixture.ledger.offer(&maker_offer_id).expect("offer");
        assert_eq!(canceled.state, OFFER_STATE_CANCELED);
        assert_eq!(canceled.taker_gets_amount_remaining, 40);
        assert_eq!(canceled.taker_pays_amount_remaining, 80);
    }

    /// R13: an account can fill its own resting offer. Nothing prevents it.
    #[test]
    fn dex_an_account_can_cross_its_own_offer() {
        let owner = ml_dsa_65_keygen().expect("owner");
        let mut fixture = dex_spec_fixture(&[(&owner, 1_000, 100)]);
        let usd = fixture.usd.clone();
        let (first, first_fee) = dex_spec_offer(&mut fixture, &owner, &usd, 40, "PFT", 80, 0, 1);
        assert!(first.accepted, "{first:?}");
        let (second, second_fee) = dex_spec_offer(&mut fixture, &owner, "PFT", 80, &usd, 40, 0, 2);
        assert!(second.accepted, "{second:?}");
        assert_eq!(second.code, "filled");
        assert_eq!(second.offer_fills.len(), 1);
        assert_eq!(second.offer_fills[0].maker_owner, second.offer_fills[0].taker);
        // Only the two fees left the account.
        assert_eq!(dex_spec_usd(&fixture, &owner), 100);
        assert_eq!(dex_spec_pft(&fixture, &owner), 1_000 - first_fee - second_fee);
    }

    /// R14: before asset_gate_v1, a best-priced maker that can no longer
    /// receive its buy side makes every taker that would cross it fail.
    #[test]
    fn dex_frozen_maker_rejects_the_crossing_taker_before_asset_gate_v1() {
        let maker = ml_dsa_65_keygen().expect("maker");
        let taker = ml_dsa_65_keygen().expect("taker");
        let mut fixture = dex_spec_fixture(&[(&maker, 1_000, 0), (&taker, 1_000, 100)]);
        let usd = fixture.usd.clone();
        // Maker buys 40 USD with 80 PFT.
        assert!(dex_spec_offer(&mut fixture, &maker, "PFT", 80, &usd, 40, 0, 1).0.accepted);
        let maker_address = address_from_public_key(&maker.public_key);
        fixture
            .ledger
            .trustlines
            .iter_mut()
            .find(|line| line.account == maker_address)
            .expect("maker line")
            .frozen = true;
        let before = fixture.ledger.clone();
        let (receipt, _) = dex_spec_offer(&mut fixture, &taker, &usd, 40, "PFT", 80, 0, 2);
        assert!(!receipt.accepted);
        assert_eq!(receipt.code, "frozen_trustline");
        assert_eq!(fixture.ledger, before);
    }
