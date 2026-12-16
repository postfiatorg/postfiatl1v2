    #[test]
    fn offer_transactions_create_cancel_and_lock_pft() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let owner = fixture_address(&key_pair.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let trustline =
            TrustLine::new(owner.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        let mut ledger = LedgerState::new_with_assets(
            vec![fixture_account(
                owner.clone(),
                200,
                Some(bytes_to_hex(&key_pair.public_key)),
            )],
            vec![asset.clone()],
            vec![trustline],
        );
        let create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key_pair,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: owner.clone(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 40,
                taker_pays_asset_id: asset.asset_id,
                taker_pays_amount: 25,
                expiration_height: 20,
            }),
            1,
        );
        let create_fee = create.unsigned.fee;
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &create, 1);
        assert!(receipt.accepted, "{}: {}", receipt.code, receipt.message);
        assert_eq!(receipt.tx_id, offer_transaction_tx_id(&create));
        assert_eq!(receipt.state_expansion_fee, OFFER_STATE_EXPANSION_FEE);
        assert_eq!(
            200 - create_fee - OFFER_OBJECT_RESERVE - 40,
            ledger.account(&owner).expect("owner").balance
        );
        assert_eq!(1, ledger.account(&owner).expect("owner").sequence);
        let created_offer_id = offer_id(&genesis.chain_id, &owner, 1).expect("offer id");
        let offer = ledger.offer(&created_offer_id).expect("created offer");
        assert_eq!(OFFER_STATE_OPEN, offer.state);
        assert_eq!(OFFER_OBJECT_RESERVE, offer.reserve_paid);
        assert_eq!(40, offer.taker_gets_amount_remaining);

        #[cfg(feature = "new-devnet-accounts")]
        if root_fixture_enabled() {
            let actor = appointed_fixture::by_address(&owner).unwrap();
            // The root and everyday sequences can have the same number.
            let mut quote = create.clone();
            quote.algorithm_id = postfiat_types::root_accounts::ROOT.algorithm_id().into();
            quote.unsigned.signature_algorithm_id.clone_from(&quote.algorithm_id);
            quote.unsigned.root_business = Some(postfiat_types::RootBusinessAuthorization {
                epoch: 1,
                everyday_approval: None,
            });
            quote.public_key_hex.clone_from(&actor.root_public);
            let intent_id = quote.account_intent().unwrap().object_id(b"postfiat.offer.v2").unwrap();
            assert_ne!(intent_id, created_offer_id);
            let rules = AssetExecutionCompatibility::strict().with_fee_schedule_v1_activation_height(Some(2));
            let expansion = |height| {
                offer_fee_estimate_with_compatibility(&genesis, &ledger, &quote, height, rules)
                    .state_expansion_fee
            };
            assert_eq!(expansion(1), 0);
            assert_eq!(expansion(2), OFFER_STATE_EXPANSION_FEE);
        }

        let replay = execute_offer_transaction(&genesis, &mut ledger.clone(), &create, 1);
        assert!(!replay.accepted);
        assert_eq!("bad_sequence", replay.code);

        let cancel = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key_pair,
            OFFER_CANCEL_TRANSACTION_KIND,
            2,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                offer_id: created_offer_id.clone(),
                owner: owner.clone(),
            }),
            2,
        );
        let cancel_fee = cancel.unsigned.fee;
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &cancel, 2);
        assert!(receipt.accepted, "{}: {}", receipt.code, receipt.message);
        assert_eq!(
            200 - create_fee - cancel_fee,
            ledger.account(&owner).expect("owner").balance
        );
        assert_eq!(2, ledger.account(&owner).expect("owner").sequence);
        let offer = ledger.offer(&created_offer_id).expect("canceled offer");
        assert_eq!(OFFER_STATE_CANCELED, offer.state);
        assert_eq!(0, offer.reserve_paid);
    }

    #[test]
    fn offer_transactions_lock_and_refund_issued_sell_side_without_supply_drift() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let owner = fixture_address(&key_pair.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut trustline =
            TrustLine::new(owner.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        trustline.balance = 100;
        let mut ledger = LedgerState::new_with_assets(
            vec![fixture_account(
                owner.clone(),
                200,
                Some(bytes_to_hex(&key_pair.public_key)),
            )],
            vec![asset.clone()],
            vec![trustline],
        );
        assert_eq!(
            100,
            issued_asset_supply(&ledger, &asset.asset_id).expect("initial supply")
        );

        let create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key_pair,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: owner.clone(),
                taker_gets_asset_id: asset.asset_id.clone(),
                taker_gets_amount: 40,
                taker_pays_asset_id: "PFT".to_string(),
                taker_pays_amount: 25,
                expiration_height: 20,
            }),
            1,
        );
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &create, 1);
        assert!(receipt.accepted, "{}: {}", receipt.code, receipt.message);
        assert_eq!(
            60,
            ledger
                .trustline_for_account_asset(&owner, &asset.asset_id)
                .expect("line")
                .balance
        );
        assert_eq!(
            100,
            issued_asset_supply(&ledger, &asset.asset_id).expect("locked supply")
        );

        let created_offer_id = offer_id(&genesis.chain_id, &owner, 1).expect("offer id");
        let cancel = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key_pair,
            OFFER_CANCEL_TRANSACTION_KIND,
            2,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                offer_id: created_offer_id,
                owner: owner.clone(),
            }),
            2,
        );
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &cancel, 2);
        assert!(receipt.accepted, "{}: {}", receipt.code, receipt.message);
        assert_eq!(
            100,
            ledger
                .trustline_for_account_asset(&owner, &asset.asset_id)
                .expect("line")
                .balance
        );
        assert_eq!(
            100,
            issued_asset_supply(&ledger, &asset.asset_id).expect("refunded supply")
        );
    }

    #[test]
    fn offer_create_fully_crosses_best_maker_and_emits_fill_receipt() {
        let genesis = fixture_genesis("postfiat-local");
        let maker_key = ml_dsa_65_keygen().expect("maker keygen");
        let taker_key = ml_dsa_65_keygen().expect("taker keygen");
        let maker = fixture_address(&maker_key.public_key);
        let taker = fixture_address(&taker_key.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut maker_line =
            TrustLine::new(maker.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        maker_line.balance = 100;
        let taker_line =
            TrustLine::new(taker.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        let mut ledger = LedgerState::new_with_assets(
            vec![
                fixture_account(
                    maker.clone(),
                    200,
                    Some(bytes_to_hex(&maker_key.public_key)),
                ),
                fixture_account(
                    taker.clone(),
                    300,
                    Some(bytes_to_hex(&taker_key.public_key)),
                ),
            ],
            vec![asset.clone()],
            vec![maker_line, taker_line],
        );
        let maker_create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &maker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: maker.clone(),
                taker_gets_asset_id: asset.asset_id.clone(),
                taker_gets_amount: 40,
                taker_pays_asset_id: "PFT".to_string(),
                taker_pays_amount: 80,
                expiration_height: 20,
            }),
            1,
        );
        let maker_fee = maker_create.unsigned.fee;
        let maker_receipt = execute_offer_transaction(&genesis, &mut ledger, &maker_create, 1);
        assert!(maker_receipt.accepted, "{maker_receipt:?}");
        let maker_offer_id = offer_id(&genesis.chain_id, &maker, 1).expect("maker offer id");

        let taker_create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &taker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: taker.clone(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 80,
                taker_pays_asset_id: asset.asset_id.clone(),
                taker_pays_amount: 40,
                expiration_height: 20,
            }),
            2,
        );
        let taker_fee = taker_create.unsigned.fee;
        let taker_receipt = execute_offer_transaction(&genesis, &mut ledger, &taker_create, 2);
        assert!(taker_receipt.accepted, "{taker_receipt:?}");
        assert_eq!(taker_receipt.code, "filled");
        assert!(taker_receipt.offer_id.is_none());
        assert_eq!(taker_receipt.offer_fills.len(), 1);
        assert_eq!(taker_receipt.offer_fills[0].maker_offer_id, maker_offer_id);
        assert_eq!(taker_receipt.offer_fills[0].maker_sends_amount, 40);
        assert_eq!(taker_receipt.offer_fills[0].taker_sends_amount, 80);
        if root_fixture_enabled() {
            let maker_auth = ledger.account(&maker).unwrap().root_authority.as_ref().unwrap();
            let taker_auth = ledger.account(&taker).unwrap().root_authority.as_ref().unwrap();
            assert_eq!(maker_auth.spending.used, u128::from(maker_fee) + u128::from(OFFER_OBJECT_RESERVE));
            assert_eq!(taker_auth.spending.used, u128::from(taker_fee) + 80);
        }
        assert_eq!(
            taker_receipt.offer_fills[0].terminal_maker_state.as_deref(),
            Some(OFFER_STATE_FILLED)
        );
        let maker_offer = ledger.offer(&maker_offer_id).expect("maker offer");
        assert_eq!(maker_offer.state, OFFER_STATE_FILLED);
        assert_eq!(maker_offer.reserve_paid, 0);
        assert!(ledger
            .offer(&offer_id(&genesis.chain_id, &taker, 1).expect("taker offer"))
            .is_none());
        assert_eq!(
            ledger.account(&maker).expect("maker").balance,
            200 - maker_fee + 80
        );
        assert_eq!(
            ledger.account(&taker).expect("taker").balance,
            300 - taker_fee - 80
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&maker, &asset.asset_id)
                .expect("maker line")
                .balance,
            60
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&taker, &asset.asset_id)
                .expect("taker line")
                .balance,
            40
        );
        assert_eq!(
            100,
            issued_asset_supply(&ledger, &asset.asset_id).expect("supply")
        );
    }

    // Unsigned planner fixtures. The ledger order is reversed so the assertions
    // also require candidate selection by book priority rather than storage order.
    fn offer_planner_fixture(
        quotes: &[(u64, u64)],
        taker_amount: u64,
    ) -> (LedgerState, OfferCreateOperation) {
        let asset = AssetDefinition::new("test", "issuer", "USD", 1, 0).unwrap();
        let taker = OfferCreateOperation {
            owner: "taker".into(),
            taker_gets_asset_id: "PFT".into(),
            taker_gets_amount: taker_amount,
            taker_pays_asset_id: asset.asset_id.clone(),
            taker_pays_amount: taker_amount,
            expiration_height: 0,
        };
        let mut ledger = LedgerState::new_with_assets(vec![], vec![asset.clone()], vec![]);
        for (index, &(gets, pays)) in quotes.iter().enumerate().rev() {
            ledger.offers.push(
                Offer::new(
                    "test",
                    "maker",
                    index as u64 + 1,
                    &asset.asset_id,
                    gets,
                    "PFT",
                    pays,
                    1,
                    0,
                )
                .unwrap(),
            );
        }
        (ledger, taker)
    }

    #[test]
    #[ignore = "local release timing"]
    fn wave_c_active_offer_rows() {
        let (ledger, taker) = offer_planner_fixture(&[(1, 1); 4096], 64);
        let rules = DexMatchRules { fill_budget: true, limit_price: true, grid: None };
        let plan = || plan_offer_matches(std::hint::black_box(&ledger), &taker, 2, false, rules).unwrap();
        let (expected, cancellations) = plan();
        assert_eq!(expected.fills.len(), 64);
        assert_eq!(expected.fills[0].maker_offer_index, 4095);
        assert_eq!(expected.taker_pays_remaining, 0);
        assert!(cancellations.is_empty());
        let start = std::time::Instant::now();
        for _ in 0..10_000 {
            std::hint::black_box(plan());
        }
        eprintln!("active_offer_rows n=10000 total_ns={}", start.elapsed().as_nanos());
    }

    #[test]
    fn offer_fill_budget_replays_legacy_plan_until_activation() {
        let legacy_json = "{\n  \"chain_id\": \"test\",\n  \"protocol_version\": 1,\n  \"validator_count\": 1\n}\n";
        let legacy = Genesis::from_json(legacy_json).unwrap();
        assert_eq!(legacy.to_json().unwrap(), legacy_json);
        let strict = AssetExecutionCompatibility::strict();
        let mut scheduled = legacy.clone();
        scheduled.dex_fill_budget_v1_activation_height = Some(10);
        let governed = strict.with_dex_fill_budget_v1_activation_height(Some(10));
        let new_chain = Genesis::for_new_chain("test", 1);

        let mut quotes = vec![(3, 2); 64];
        quotes.push((1, 1));
        let (ledger, mut taker) = offer_planner_fixture(&quotes, 1);
        let key = ml_dsa_65_keygen().unwrap();
        taker.owner = fixture_address(&key.public_key);
        let resting = OfferMatchPlan {
            fills: vec![],
            taker_gets_remaining: 1,
            taker_pays_remaining: 1,
            taker_sell_refund: 0,
        };
        let filled = OfferMatchPlan {
            fills: vec![OfferFillPlan {
                maker_offer_index: 0,
                maker_sends_amount: 1,
                taker_sends_amount: 1,
            }],
            taker_gets_remaining: 0,
            taker_pays_remaining: 0,
            taker_sell_refund: 0,
        };
        for (genesis, rules, height, expected) in [
            (&legacy, strict, 10, &resting),
            (&scheduled, strict, 9, &resting),
            (&scheduled, strict, 10, &filled),
            (&legacy, governed, 9, &resting),
            (&legacy, governed, 10, &filled),
            (&new_chain, governed, 1, &filled),
        ] {
            let tx = signed_offer_transaction(
                genesis,
                &key,
                OFFER_CREATE_TRANSACTION_KIND,
                100,
                1,
                OfferTransactionOperation::OfferCreate(taker.clone()),
            );
            let estimate =
                offer_fee_estimate_with_compatibility(genesis, &ledger, &tx, height, rules);
            let residual = expected.taker_gets_remaining > 0;
            assert_eq!(estimate.estimated_cross_count, expected.fills.len());
            assert_eq!(estimate.will_create_residual_offer, residual);
            assert_eq!(
                estimate.state_expansion_fee,
                if residual {
                    OFFER_STATE_EXPANSION_FEE
                } else {
                    0
                }
            );
            assert_eq!(
                estimate.match_fee,
                expected.fills.len() as u64 * OFFER_MATCH_CROSS_FEE
            );

            for gate_active in [false, true] {
                let activation = DexMatchRules::at(genesis, rules, height);
                let (plan, cancellations) =
                    plan_offer_matches(&ledger, &taker, height, gate_active, activation).unwrap();
                assert_eq!(
                    &plan, expected,
                    "height={height}, activation={activation:?}"
                );
                assert!(cancellations.is_empty());
            }
        }
    }

    #[test]
    fn offer_legacy_cross_budget_counts_the_integer_skip_once() {
        // One better-priced maker cannot fill an integer lot. Exactly the next
        // 63 makers filled before activation, leaving the final maker untouched.
        let mut quotes = [(1, 1); 65];
        quotes[0] = (65, 64);
        let (ledger, taker) = offer_planner_fixture(&quotes, 64);
        let expected = OfferMatchPlan {
            fills: (1..=63)
                .rev()
                .map(|maker_offer_index| OfferFillPlan {
                    maker_offer_index,
                    maker_sends_amount: 1,
                    taker_sends_amount: 1,
                })
                .collect(),
            taker_gets_remaining: 1,
            taker_pays_remaining: 1,
            taker_sell_refund: 0,
        };
        for gate_active in [false, true] {
            let (plan, cancellations) =
                plan_offer_matches(&ledger, &taker, 9, gate_active, DexMatchRules::default())
                    .unwrap();
            assert_eq!(plan, expected);
            assert!(cancellations.is_empty());
        }
    }

    #[test]
    fn offer_planner_integer_skips_preserve_fill_budget_within_scan_window() {
        use postfiat_types::MAX_DEX_OFFER_SCAN_PER_TRANSACTION as SCAN_LIMIT;

        for (skips, should_fill) in [
            (SCAN_LIMIT - 1, true),
            (SCAN_LIMIT, false),
            (2 * SCAN_LIMIT, false),
        ] {
            let mut quotes = vec![(3, 2); skips];
            quotes.push((1, 1));
            let (ledger, taker) = offer_planner_fixture(&quotes, 1);
            for gate_active in [false, true] {
                let (plan, cancellations) = plan_offer_matches(
                    &ledger,
                    &taker,
                    2,
                    gate_active,
                    DexMatchRules {
                        fill_budget: true,
                        limit_price: false,
                        grid: None,
                    },
                )
                .unwrap();
                assert!(cancellations.is_empty());
                let expected_fills = if should_fill {
                    vec![OfferFillPlan {
                        maker_offer_index: 0,
                        maker_sends_amount: 1,
                        taker_sends_amount: 1,
                    }]
                } else {
                    vec![]
                };
                assert_eq!(
                    plan.fills, expected_fills,
                    "skips={skips}, gate={gate_active}"
                );
                assert_eq!(plan.taker_gets_remaining, u64::from(!should_fill));
                assert_eq!(plan.taker_pays_remaining, u64::from(!should_fill));
            }
        }
    }

    #[test]
    fn offer_planner_stops_after_64_filled_makers() {
        let (ledger, taker) = offer_planner_fixture(&[(1, 1); 65], 65);
        for gate_active in [false, true] {
            let (plan, cancellations) = plan_offer_matches(
                &ledger,
                &taker,
                2,
                gate_active,
                DexMatchRules {
                    fill_budget: true,
                    limit_price: false,
                    grid: None,
                },
            )
            .unwrap();
            assert!(cancellations.is_empty());
            assert_eq!(plan.fills.len(), 64);
            assert_eq!(plan.fills.first().unwrap().maker_offer_index, 64);
            assert_eq!(plan.fills.last().unwrap().maker_offer_index, 1);
            assert_eq!(
                (plan.taker_gets_remaining, plan.taker_pays_remaining),
                (1, 1)
            );
        }
    }

    #[test]
    fn offer_improved_entry_preserves_submitted_limit() {
        let (ledger, mut bid) = offer_planner_fixture(&[(22, 198)], 100);
        bid.taker_gets_amount = 1_000;
        let rules = AssetExecutionCompatibility::strict()
            .with_dex_limit_price_v1_activation_height(Some(10));
        let genesis = Genesis::new("test");
        let plan_at = |height| {
            plan_offer_matches(
                &ledger,
                &bid,
                height,
                false,
                DexMatchRules::at(&genesis, rules, height),
            )
            .unwrap()
            .0
        };
        let old = plan_at(9);
        assert_eq!(
            (old.taker_gets_remaining, old.taker_pays_remaining),
            (802, 78)
        );
        assert_eq!(old.taker_sell_refund, 0);
        let plan = plan_at(10);
        assert_eq!(plan.taker_sell_refund, 22);
        assert_eq!(plan.fills[0].maker_sends_amount, 22);
        assert_eq!(plan.fills[0].taker_sends_amount, 198);
        assert_eq!(
            (plan.taker_gets_remaining, plan.taker_pays_remaining),
            (780, 78)
        );
    }

    #[test]
    fn offer_limit_price_refunds_surplus_and_protects_later_fills() {
        let genesis = fixture_genesis("postfiat-local");
        let rules = AssetExecutionCompatibility::strict()
            .with_dex_limit_price_v1_activation_height(Some(10));
        let seller = ml_dsa_65_keygen().unwrap();
        let buyer = ml_dsa_65_keygen().unwrap();
        let seller_id = fixture_address(&seller.public_key);
        let buyer_id = fixture_address(&buyer.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).unwrap();
        let usd = asset.asset_id.as_str();
        // Exercise both the native refund and the issued trustline refund.
        for (x, y) in [(usd, "PFT"), ("PFT", usd)] {
            let line = |owner: &str, balance| {
                let mut line = TrustLine::new(owner, issuer, usd, 2_000, 10).unwrap();
                line.balance = balance;
                line
            };
            let mut ledger = LedgerState::new_with_assets(
                vec![
                    fixture_account(seller_id.clone(), 5_000, Some(fixture_public(&seller))),
                    fixture_account(buyer_id.clone(), 5_000, Some(fixture_public(&buyer))),
                ],
                vec![asset.clone()],
                vec![line(&seller_id, 100), line(&buyer_id, 1_000)],
            );
            let create = |key: &MlDsa65KeyPair, seq, sell: &str, gets, buy: &str, pays| {
                signed_offer_transaction(
                    &genesis,
                    key,
                    OFFER_CREATE_TRANSACTION_KIND,
                    100,
                    seq,
                    OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                        owner: fixture_address(&key.public_key),
                        taker_gets_asset_id: sell.into(),
                        taker_gets_amount: gets,
                        taker_pays_asset_id: buy.into(),
                        taker_pays_amount: pays,
                        expiration_height: 0,
                    }),
                )
            };
            let execute = |state: &mut LedgerState, tx: &SignedOfferTransaction, height| {
                let receipt = execute_offer_transaction_with_compatibility(
                    &genesis, state, tx, height, rules,
                );
                assert!(receipt.accepted, "{receipt:?}");
                receipt
            };
            // A partial entry whose residual cannot fund one atom releases all
            // unspent inventory. No taker object, reserve or expansion charge.
            let mut dust = ledger.clone();
            execute(&mut dust, &create(&seller, 1, x, 2, y, 1), 9);
            let receipt = execute(&mut dust, &create(&buyer, 1, y, 2, x, 3), 10);
            assert_eq!(receipt.code, "filled");
            assert_eq!(receipt.state_expansion_fee, 0);
            assert!(receipt.offer_id.is_none());
            assert!(dust
                .offers
                .iter()
                .all(|o| !o.is_open() && o.reserve_paid == 0));
            assert_offer_conservation(&genesis, &dust, usd, 1_100, 9_800);

            execute(&mut ledger, &create(&seller, 1, x, 22, y, 198), 7);
            let bid = create(&buyer, 1, y, 1_000, x, 100);
            let mut legacy = ledger.clone();
            let old_id = execute(&mut legacy, &bid, 8).offer_id.unwrap();
            let old = legacy.offer(&old_id).unwrap().clone();
            assert_eq!(
                (
                    old.taker_gets_amount_remaining,
                    old.taker_pays_amount_remaining
                ),
                (802, 78)
            );
            let take = create(&seller, 2, x, 39, y, 401);
            let old_fill = execute(&mut legacy.clone(), &take, 9).offer_fills.remove(0);
            assert_eq!(
                (old_fill.maker_sends_amount, old_fill.taker_sends_amount),
                (401, 39)
            );
            assert!(401 * old.original_taker_pays_amount > 39 * old.original_taker_gets_amount);

            // The very same signed take cannot consume the old bid at activation.
            let estimate =
                offer_fee_estimate_with_compatibility(&genesis, &legacy, &take, 10, rules);
            assert_eq!(estimate.estimated_cross_count, 0);
            assert!(execute(&mut legacy, &take, 10).offer_fills.is_empty());
            assert_eq!(legacy.offer(&old_id), Some(&old));

            let id = execute(&mut ledger, &bid, 10).offer_id.unwrap();
            let standing = ledger.offer(&id).unwrap();
            assert_eq!(
                (
                    standing.original_taker_gets_amount,
                    standing.original_taker_pays_amount
                ),
                (1_000, 100)
            );
            assert_eq!(
                (
                    standing.taker_gets_amount_remaining,
                    standing.taker_pays_amount_remaining
                ),
                (780, 78)
            );
            if y == "PFT" {
                assert_eq!(
                    ledger.account(&buyer_id).unwrap().balance,
                    5_000 - 100 - 978 - OFFER_OBJECT_RESERVE
                );
            } else {
                assert_eq!(
                    ledger
                        .trustline_for_account_asset(&buyer_id, usd)
                        .unwrap()
                        .balance,
                    22
                );
            }
            assert_offer_conservation(&genesis, &ledger, usd, 1_100, 9_800);
            for (seq, remaining) in [(2, 39), (3, 0)] {
                let tx = create(&seller, seq, x, 39, y, 390);
                let receipt = execute(&mut ledger, &tx, 9 + seq);
                let fill = &receipt.offer_fills[0];
                assert_eq!(fill.maker_offer_id, id);
                assert_eq!(
                    (fill.maker_sends_amount, fill.taker_sends_amount),
                    (390, 39)
                );
                assert_eq!(
                    (
                        fill.maker_taker_gets_remaining,
                        fill.maker_taker_pays_remaining
                    ),
                    (10 * remaining, remaining)
                );
                assert_offer_conservation(&genesis, &ledger, usd, 1_100, 9_800 - 100 * (seq - 1));
            }
            assert_eq!(ledger.offer(&id).unwrap().reserve_paid, 0);
        }
    }

    #[test]
    fn offer_limit_price_dust_quote_matches_planner() {
        // Buy 3 for 2. Spending 1 for 2 leaves a target of 1 worth <1 sell atom.
        let genesis = fixture_genesis("test");
        let (ledger, mut bid) = offer_planner_fixture(&[(2, 1)], 3);
        let key = ml_dsa_65_keygen().unwrap();
        bid.owner = fixture_address(&key.public_key);
        bid.taker_gets_amount = 2;
        let tx = signed_offer_transaction(
            &genesis,
            &key,
            OFFER_CREATE_TRANSACTION_KIND,
            100,
            1,
            OfferTransactionOperation::OfferCreate(bid.clone()),
        );
        let rules = AssetExecutionCompatibility::strict()
            .with_dex_limit_price_v1_activation_height(Some(10));
        for (height, residual) in [(9, true), (10, false)] {
            let quote =
                offer_fee_estimate_with_compatibility(&genesis, &ledger, &tx, height, rules);
            assert_eq!(quote.estimated_cross_count, 1);
            assert_eq!(quote.will_create_residual_offer, residual);
            assert_eq!(
                quote.state_expansion_fee,
                if residual {
                    OFFER_STATE_EXPANSION_FEE
                } else {
                    0
                }
            );
            let (plan, _) = plan_offer_matches(
                &ledger,
                &bid,
                height,
                false,
                DexMatchRules::at(&genesis, rules, height),
            )
            .unwrap();
            assert_eq!(plan.taker_sell_refund, u64::from(!residual));
            assert_eq!(offer_create_has_residual(&plan), residual);
        }
    }

    #[test]
    fn offer_limit_price_rounds_once_after_multiple_entry_fills() {
        let rules = DexMatchRules {
            fill_budget: true,
            limit_price: true,
            grid: None,
        };
        for (budget, target, quotes) in [
            (7, 5, vec![(1, 1), (1, 1)]),
            (u64::MAX, u64::MAX - 1, vec![(2, 1), (1, 1)]),
            (u64::MAX - 1, u64::MAX, vec![(3, 1), (2, 1)]),
        ] {
            let (ledger, mut bid) = offer_planner_fixture(&quotes, target);
            bid.taker_gets_amount = budget;
            let (plan, _) = plan_offer_matches(&ledger, &bid, 2, false, rules).unwrap();
            assert_eq!(plan.fills.len(), 2);
            let sell = plan.taker_gets_remaining;
            let buy = plan.taker_pays_remaining;
            assert_eq!(sell + plan.taker_sell_refund, budget - 2);
            let bound = u128::from(buy) * u128::from(budget);
            assert!(u128::from(sell) * u128::from(target) <= bound);
            assert!((u128::from(sell) + 1) * u128::from(target) > bound);
        }
    }

    #[test]
    fn offer_limit_price_small_atom_pairs_preserve_every_executable_lot() {
        let rules = DexMatchRules {
            fill_budget: true,
            limit_price: true,
            grid: None,
        };
        let (mut ledger, mut bid) = offer_planner_fixture(&[(1, 1)], 1);
        for budget in 1..=12 {
            for target in 2..=12 {
                bid.taker_gets_amount = budget;
                bid.taker_pays_amount = target;
                for received in 1..target {
                    for spent in 1..=budget {
                        if spent * target > received * budget {
                            continue;
                        }
                        let maker = &mut ledger.offers[0];
                        maker.taker_gets_amount_remaining = received;
                        maker.original_taker_gets_amount = received;
                        maker.taker_pays_amount_remaining = spent;
                        maker.original_taker_pays_amount = spent;
                        let (plan, _) = plan_offer_matches(&ledger, &bid, 2, false, rules).unwrap();
                        let sell = plan.taker_gets_remaining;
                        let buy = plan.taker_pays_remaining;
                        assert_eq!(sell + plan.taker_sell_refund + spent, budget);
                        assert_eq!(buy + received, target);
                        assert_eq!(sell, buy * budget / target);
                        if sell == 0 {
                            assert!(!offer_create_has_residual(&plan));
                            continue;
                        }
                        let mut resting = ledger.offers[0].clone();
                        resting.original_taker_gets_amount = budget;
                        resting.original_taker_pays_amount = target;
                        resting.taker_gets_amount_remaining = sell;
                        resting.taker_pays_amount_remaining = buy;
                        assert!(offer_respects_maker_limit(&resting));
                        let divisor = gcd_u64(sell, buy);
                        for lots in 1..=divisor {
                            let size = lots * (sell / divisor);
                            let (sent, paid) = integer_offer_fill_amounts(&resting, buy, size, None).unwrap();
                            assert_eq!(sent, size);
                            assert!(sent * target <= paid * budget);
                            assert!((sell - sent) * target <= (buy - paid) * budget);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn offer_create_partial_cross_leaves_residual_offer() {
        let genesis = fixture_genesis("postfiat-local");
        let maker_key = ml_dsa_65_keygen().expect("maker keygen");
        let taker_key = ml_dsa_65_keygen().expect("taker keygen");
        let maker = fixture_address(&maker_key.public_key);
        let taker = fixture_address(&taker_key.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut maker_line =
            TrustLine::new(maker.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        maker_line.balance = 100;
        let taker_line =
            TrustLine::new(taker.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        let mut ledger = LedgerState::new_with_assets(
            vec![
                fixture_account(
                    maker.clone(),
                    200,
                    Some(bytes_to_hex(&maker_key.public_key)),
                ),
                fixture_account(
                    taker.clone(),
                    300,
                    Some(bytes_to_hex(&taker_key.public_key)),
                ),
            ],
            vec![asset.clone()],
            vec![maker_line, taker_line],
        );
        let maker_create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &maker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: maker.clone(),
                taker_gets_asset_id: asset.asset_id.clone(),
                taker_gets_amount: 20,
                taker_pays_asset_id: "PFT".to_string(),
                taker_pays_amount: 40,
                expiration_height: 20,
            }),
            1,
        );
        assert!(execute_offer_transaction(&genesis, &mut ledger, &maker_create, 1).accepted);
        let maker_offer_id = offer_id(&genesis.chain_id, &maker, 1).expect("maker offer id");

        let taker_create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &taker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: taker.clone(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 80,
                taker_pays_asset_id: asset.asset_id.clone(),
                taker_pays_amount: 40,
                expiration_height: 20,
            }),
            2,
        );
        let taker_fee = taker_create.unsigned.fee;
        let taker_receipt = execute_offer_transaction(&genesis, &mut ledger, &taker_create, 2);
        assert!(taker_receipt.accepted, "{taker_receipt:?}");
        assert_eq!(taker_receipt.code, "partially_filled");
        let taker_offer_id = offer_id(&genesis.chain_id, &taker, 1).expect("taker offer id");
        assert_eq!(
            taker_receipt.offer_id.as_deref(),
            Some(taker_offer_id.as_str())
        );
        assert_eq!(taker_receipt.offer_fills.len(), 1);
        assert_eq!(taker_receipt.offer_fills[0].maker_offer_id, maker_offer_id);
        let taker_offer = ledger.offer(&taker_offer_id).expect("residual taker offer");
        assert_eq!(taker_offer.state, OFFER_STATE_OPEN);
        assert_eq!(taker_offer.taker_gets_amount_remaining, 40);
        assert_eq!(taker_offer.taker_pays_amount_remaining, 20);
        assert_eq!(taker_offer.reserve_paid, OFFER_OBJECT_RESERVE);
        assert_eq!(
            ledger.account(&taker).expect("taker").balance,
            300 - taker_fee - 80 - OFFER_OBJECT_RESERVE
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&taker, &asset.asset_id)
                .expect("taker line")
                .balance,
            20
        );
        assert_eq!(
            100,
            issued_asset_supply(&ledger, &asset.asset_id).expect("supply")
        );
    }

    #[test]
    fn offer_transactions_conserve_native_and_issued_assets_through_partial_fill_cancel_and_reject()
    {
        let genesis = fixture_genesis("postfiat-local");
        let maker_key = ml_dsa_65_keygen().expect("maker keygen");
        let taker_key = ml_dsa_65_keygen().expect("taker keygen");
        let maker = fixture_address(&maker_key.public_key);
        let taker = fixture_address(&taker_key.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut maker_line =
            TrustLine::new(maker.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        maker_line.balance = 100;
        let taker_line =
            TrustLine::new(taker.clone(), issuer, asset.asset_id.clone(), 200, 10).expect("line");
        let mut ledger = LedgerState::new_with_assets(
            vec![
                fixture_account(
                    maker.clone(),
                    500,
                    Some(bytes_to_hex(&maker_key.public_key)),
                ),
                fixture_account(
                    taker.clone(),
                    600,
                    Some(bytes_to_hex(&taker_key.public_key)),
                ),
            ],
            vec![asset.clone()],
            vec![maker_line, taker_line],
        );
        let initial_native_pft = native_pft_account_offer_total(&ledger);
        let initial_issued_supply =
            issued_asset_supply(&ledger, &asset.asset_id).expect("initial issued supply");
        let mut burned_fees = 0_u64;

        let maker_create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &maker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: maker.clone(),
                taker_gets_asset_id: asset.asset_id.clone(),
                taker_gets_amount: 60,
                taker_pays_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                taker_pays_amount: 120,
                expiration_height: 20,
            }),
            1,
        );
        let maker_create_fee = maker_create.unsigned.fee;
        let maker_receipt = execute_offer_transaction(&genesis, &mut ledger, &maker_create, 1);
        assert!(maker_receipt.accepted, "{maker_receipt:?}");
        assert_eq!(maker_receipt.code, "accepted");
        burned_fees = burned_fees
            .checked_add(maker_create_fee)
            .expect("fee total");
        let maker_offer_id = offer_id(&genesis.chain_id, &maker, 1).expect("maker offer id");
        assert_eq!(
            ledger.offer(&maker_offer_id).expect("maker offer").state,
            OFFER_STATE_OPEN
        );
        assert_offer_conservation(
            &genesis,
            &ledger,
            &asset.asset_id,
            initial_issued_supply,
            initial_native_pft - burned_fees,
        );

        let taker_exact_fill = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &taker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: taker.clone(),
                taker_gets_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                taker_gets_amount: 80,
                taker_pays_asset_id: asset.asset_id.clone(),
                taker_pays_amount: 40,
                expiration_height: 20,
            }),
            2,
        );
        let taker_exact_fee = taker_exact_fill.unsigned.fee;
        let taker_exact_receipt =
            execute_offer_transaction(&genesis, &mut ledger, &taker_exact_fill, 2);
        assert!(taker_exact_receipt.accepted, "{taker_exact_receipt:?}");
        assert_eq!(taker_exact_receipt.code, "filled");
        assert!(taker_exact_receipt.offer_id.is_none());
        assert_eq!(taker_exact_receipt.offer_fills.len(), 1);
        assert_eq!(
            taker_exact_receipt.offer_fills[0].maker_offer_id,
            maker_offer_id
        );
        assert_eq!(taker_exact_receipt.offer_fills[0].maker_sends_amount, 40);
        assert_eq!(taker_exact_receipt.offer_fills[0].taker_sends_amount, 80);
        let maker_offer = ledger.offer(&maker_offer_id).expect("maker offer");
        assert_eq!(maker_offer.state, OFFER_STATE_OPEN);
        assert_eq!(maker_offer.taker_gets_amount_remaining, 20);
        assert_eq!(maker_offer.taker_pays_amount_remaining, 40);
        burned_fees = burned_fees.checked_add(taker_exact_fee).expect("fee total");
        assert_offer_conservation(
            &genesis,
            &ledger,
            &asset.asset_id,
            initial_issued_supply,
            initial_native_pft - burned_fees,
        );

        let taker_partial_fill = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &taker_key,
            OFFER_CREATE_TRANSACTION_KIND,
            2,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: taker.clone(),
                taker_gets_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                taker_gets_amount: 100,
                taker_pays_asset_id: asset.asset_id.clone(),
                taker_pays_amount: 50,
                expiration_height: 20,
            }),
            3,
        );
        let taker_partial_fee = taker_partial_fill.unsigned.fee;
        let taker_partial_receipt =
            execute_offer_transaction(&genesis, &mut ledger, &taker_partial_fill, 3);
        assert!(taker_partial_receipt.accepted, "{taker_partial_receipt:?}");
        assert_eq!(taker_partial_receipt.code, "partially_filled");
        assert_eq!(taker_partial_receipt.offer_fills.len(), 1);
        assert_eq!(
            taker_partial_receipt.offer_fills[0]
                .terminal_maker_state
                .as_deref(),
            Some(OFFER_STATE_FILLED)
        );
        burned_fees = burned_fees
            .checked_add(taker_partial_fee)
            .expect("fee total");
        let taker_residual_offer_id =
            offer_id(&genesis.chain_id, &taker, 2).expect("taker residual offer id");
        assert_eq!(
            taker_partial_receipt.offer_id.as_deref(),
            Some(taker_residual_offer_id.as_str())
        );
        let maker_offer = ledger.offer(&maker_offer_id).expect("maker offer");
        assert_eq!(maker_offer.state, OFFER_STATE_FILLED);
        assert_eq!(maker_offer.reserve_paid, 0);
        let taker_offer = ledger
            .offer(&taker_residual_offer_id)
            .expect("taker residual offer");
        assert_eq!(taker_offer.state, OFFER_STATE_OPEN);
        assert_eq!(taker_offer.taker_gets_amount_remaining, 60);
        assert_eq!(taker_offer.taker_pays_amount_remaining, 30);
        assert_eq!(taker_offer.reserve_paid, OFFER_OBJECT_RESERVE);
        assert_offer_conservation(
            &genesis,
            &ledger,
            &asset.asset_id,
            initial_issued_supply,
            initial_native_pft - burned_fees,
        );

        let cancel_residual = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &taker_key,
            OFFER_CANCEL_TRANSACTION_KIND,
            3,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                offer_id: taker_residual_offer_id.clone(),
                owner: taker.clone(),
            }),
            4,
        );
        let cancel_fee = cancel_residual.unsigned.fee;
        let cancel_receipt = execute_offer_transaction(&genesis, &mut ledger, &cancel_residual, 4);
        assert!(cancel_receipt.accepted, "{cancel_receipt:?}");
        assert_eq!(cancel_receipt.code, "accepted");
        burned_fees = burned_fees.checked_add(cancel_fee).expect("fee total");
        let taker_offer = ledger
            .offer(&taker_residual_offer_id)
            .expect("canceled taker offer");
        assert_eq!(taker_offer.state, OFFER_STATE_CANCELED);
        assert_eq!(taker_offer.reserve_paid, 0);
        assert_eq!(
            ledger.account(&maker).expect("maker").balance,
            500 - maker_create_fee + 120
        );
        assert_eq!(
            ledger.account(&taker).expect("taker").balance,
            600 - taker_exact_fee - 80 - taker_partial_fee - 40 - cancel_fee
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&maker, &asset.asset_id)
                .expect("maker line")
                .balance,
            40
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&taker, &asset.asset_id)
                .expect("taker line")
                .balance,
            60
        );
        assert_offer_conservation(
            &genesis,
            &ledger,
            &asset.asset_id,
            initial_issued_supply,
            initial_native_pft - burned_fees,
        );

        let reject_cancel_filled_maker = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &maker_key,
            OFFER_CANCEL_TRANSACTION_KIND,
            2,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                offer_id: maker_offer_id,
                owner: maker,
            }),
            5,
        );
        let before_reject = ledger.clone();
        let reject_receipt =
            execute_offer_transaction(&genesis, &mut ledger, &reject_cancel_filled_maker, 5);
        assert!(!reject_receipt.accepted);
        assert_eq!(reject_receipt.code, "offer_not_open");
        assert_eq!(ledger, before_reject);
        assert_offer_conservation(
            &genesis,
            &ledger,
            &asset.asset_id,
            initial_issued_supply,
            initial_native_pft - burned_fees,
        );
    }

    #[test]
    fn offer_create_rejects_issued_buy_capacity_over_limit() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let owner = fixture_address(&key_pair.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let mut trustline =
            TrustLine::new(owner.clone(), issuer, asset.asset_id.clone(), 50, 10).expect("line");
        trustline.balance = 30;
        let mut ledger = LedgerState::new_with_assets(
            vec![fixture_account(
                owner.clone(),
                200,
                Some(bytes_to_hex(&key_pair.public_key)),
            )],
            vec![asset.clone()],
            vec![trustline],
        );
        let create = signed_offer_transaction(
            &genesis,
            &key_pair,
            OFFER_CREATE_TRANSACTION_KIND,
            100,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner,
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 10,
                taker_pays_asset_id: asset.asset_id,
                taker_pays_amount: 30,
                expiration_height: 20,
            }),
        );
        let receipt = execute_offer_transaction(&genesis, &mut ledger, &create, 1);
        assert!(!receipt.accepted);
        assert_eq!("trustline_limit_exceeded", receipt.code);
        assert!(ledger.offers.is_empty());
    }

    #[test]
    fn offer_create_rejection_does_not_lock_partial_reserve() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let owner = fixture_address(&key_pair.public_key);
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).expect("asset");
        let trustline =
            TrustLine::new(owner.clone(), issuer, asset.asset_id.clone(), 100, 10).expect("line");
        let mut ledger = LedgerState::new_with_assets(
            vec![fixture_account(
                owner.clone(),
                200,
                Some(bytes_to_hex(&key_pair.public_key)),
            )],
            vec![asset.clone()],
            vec![trustline],
        );
        let create = signed_offer_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key_pair,
            OFFER_CREATE_TRANSACTION_KIND,
            1,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: owner.clone(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 1,
                taker_pays_asset_id: asset.asset_id,
                taker_pays_amount: 10,
                expiration_height: 20,
            }),
            1,
        );
        ledger.account_mut(&owner).expect("owner").balance =
            ACCOUNT_RESERVE + OFFER_OBJECT_RESERVE + create.unsigned.fee;
        let before = ledger.clone();

        let receipt = execute_offer_transaction(&genesis, &mut ledger, &create, 1);
        assert!(!receipt.accepted);
        assert_eq!("below_account_reserve", receipt.code);
        assert_eq!(ledger, before);
        assert!(ledger.offers.is_empty());
    }

    #[test]
    fn transfer_charges_state_expansion_fee_only_for_new_recipient_accounts() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);
        let existing = fixture_destination("pfexistingrecipient000000000000000000000");
        let new_recipient = fixture_destination("pfnewrecipient0000000000000000000000000");
        let mut ledger = LedgerState::new(vec![
            fixture_account(from.clone(), 200, Some(public_key_hex.clone())),
            fixture_account(existing.clone(), ACCOUNT_RESERVE, None),
        ]);

        let underpriced_new = signed_transfer(
            &genesis,
            &key_pair,
            new_recipient.clone(),
            ACCOUNT_RESERVE,
            MIN_TRANSFER_FEE,
            1,
        );
        let base_fee = minimum_transfer_fee(&underpriced_new);
        let underpriced_new = signed_transfer(
            &genesis,
            &key_pair,
            new_recipient.clone(),
            ACCOUNT_RESERVE,
            base_fee,
            1,
        );
        let underpriced_receipt = execute_transfer(&genesis, &mut ledger.clone(), &underpriced_new);
        assert!(!underpriced_receipt.accepted);
        assert_eq!(underpriced_receipt.code, "fee_too_low");
        assert_eq!(
            underpriced_receipt.state_expansion_fee,
            TRANSFER_ACCOUNT_CREATION_FEE
        );
        assert_eq!(
            underpriced_receipt.minimum_fee,
            minimum_transfer_fee(&underpriced_new) + TRANSFER_ACCOUNT_CREATION_FEE
        );

        let funded_new = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            new_recipient,
            ACCOUNT_RESERVE,
            1,
        );
        let funded_new_receipt = execute_transfer(&genesis, &mut ledger, &funded_new);
        assert!(funded_new_receipt.accepted, "{funded_new_receipt:?}");
        assert_eq!(
            funded_new_receipt.state_expansion_fee,
            TRANSFER_ACCOUNT_CREATION_FEE
        );

        let existing_probe = signed_transfer(
            &genesis,
            &key_pair,
            existing.clone(),
            1,
            MIN_TRANSFER_FEE,
            2,
        );
        let existing_minimum = minimum_transfer_fee_for_ledger(&ledger, &existing_probe);
        let existing_transfer =
            signed_transfer(&genesis, &key_pair, existing, 1, existing_minimum, 2);
        let existing_receipt = execute_transfer(&genesis, &mut ledger, &existing_transfer);
        assert!(existing_receipt.accepted, "{existing_receipt:?}");
        assert_eq!(existing_receipt.state_expansion_fee, 0);
    }

    #[test]
    fn first_spend_binds_funded_account_public_key() {
        let genesis = fixture_genesis("postfiat-local");
        let faucet_key_pair = ml_dsa_65_keygen().expect("faucet keygen");
        let faucet_public_key_hex = bytes_to_hex(&faucet_key_pair.public_key);
        let faucet = fixture_address(&faucet_key_pair.public_key);
        let wallet_key_pair = ml_dsa_65_keygen().expect("wallet keygen");
        let wallet_public_key_hex = bytes_to_hex(&wallet_key_pair.public_key);
        let wallet = fixture_address(&wallet_key_pair.public_key);
        let mut ledger =
            LedgerState::new(vec![fixture_account(faucet, 150, Some(faucet_public_key_hex))]);

        let funding =
            signed_transfer_with_minimum_fee(&genesis, &faucet_key_pair, wallet.clone(), 70, 1);
        let funding_receipt = execute_transfer(&genesis, &mut ledger, &funding);
        assert!(funding_receipt.accepted, "{funding_receipt:?}");
        assert_eq!(ledger.account(&wallet).unwrap().balance, 70);
        assert_eq!(ledger.account(&wallet).unwrap().public_key_hex, None);

        let spend = signed_transfer_with_minimum_fee(
            &genesis,
            &wallet_key_pair,
            fixture_destination("pfwalletrecipient0000000000000000000001"),
            15,
            1,
        );
        let spend_receipt = execute_transfer(&genesis, &mut ledger, &spend);

        if root_fixture_enabled() {
            assert_eq!(spend_receipt.code, "sender_mismatch");
            assert_eq!(ledger.account(&wallet).unwrap().sequence, 0);
            return;
        }
        assert!(spend_receipt.accepted, "{spend_receipt:?}");
        assert_eq!(
            ledger.account(&wallet).unwrap().public_key_hex.as_deref(),
            Some(wallet_public_key_hex.as_str())
        );
        assert_eq!(ledger.account(&wallet).unwrap().sequence, 1);
    }

    #[test]
    fn transfer_rejects_missing_fee() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);
        let mut ledger = LedgerState::new(vec![fixture_account(
            from.clone(),
            100,
            Some(public_key_hex.clone()),
        )]);

        let transfer = signed_transfer(
            &genesis,
            &key_pair,
            fixture_destination("bridge-recipient-000000000000000000000000"),
            25,
            0,
            1,
        );

        let receipt = execute_transfer(&genesis, &mut ledger, &transfer);

        assert!(!receipt.accepted);
        assert_eq!(receipt.code, "fee_too_low");
    }

    #[test]
    fn transfer_rejects_sender_or_recipient_below_reserve() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);

        let mut sender_reserve_ledger = LedgerState::new(vec![fixture_account(
            from.clone(),
            100,
            Some(public_key_hex.clone()),
        )]);
        let sender_reserve_transfer = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            fixture_destination("bridge-recipient-000000000000000000000000"),
            25,
            1,
        );
        sender_reserve_ledger.accounts[0].balance =
            ACCOUNT_RESERVE + 25 + sender_reserve_transfer.unsigned.fee - 1;
        let sender_receipt = execute_transfer(
            &genesis,
            &mut sender_reserve_ledger,
            &sender_reserve_transfer,
        );
        assert!(!sender_receipt.accepted);
        assert_eq!(sender_receipt.code, "below_account_reserve");

        let mut recipient_reserve_ledger =
            LedgerState::new(vec![fixture_account(from, 100, Some(public_key_hex))]);
        let recipient_reserve_transfer = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            fixture_destination("pfdustrecipient000000000000000000000000"),
            ACCOUNT_RESERVE - 1,
            1,
        );
        let recipient_receipt = execute_transfer(
            &genesis,
            &mut recipient_reserve_ledger,
            &recipient_reserve_transfer,
        );
        assert!(!recipient_receipt.accepted);
        assert_eq!(recipient_receipt.code, "below_account_reserve");
    }

    #[test]
    fn transfer_to_fee_collector_keeps_amount_and_burns_fee() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);
        let mut ledger = LedgerState::new(vec![fixture_account(
            from.clone(),
            100,
            Some(public_key_hex.clone()),
        )]);

        let transfer = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            FEE_COLLECTOR_ADDRESS.to_string(),
            25,
            1,
        );

        let receipt = execute_transfer(&genesis, &mut ledger, &transfer);

        if root_fixture_enabled() {
            assert_eq!(receipt.code, "invalid_recipient_address");
            assert!(ledger.account(FEE_COLLECTOR_ADDRESS).is_none());
            return;
        }
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.account(FEE_COLLECTOR_ADDRESS).unwrap().balance, 25);
        assert_eq!(receipt.fee_burned, transfer.unsigned.fee);
    }

    #[test]
    fn transfer_rejects_wrong_signed_domain_fields() {
        let genesis = fixture_genesis("postfiat-local");
        let key_pair = ml_dsa_65_keygen().expect("keygen");
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);
        let ledger = LedgerState::new(vec![fixture_account(
            from.clone(),
            100,
            Some(public_key_hex.clone()),
        )]);
        let transfer = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            fixture_destination("bridge-recipient-000000000000000000000000"),
            25,
            1,
        );

        let mut wrong_genesis = transfer.clone();
        wrong_genesis.unsigned.genesis_hash = "e".repeat(96);
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &wrong_genesis).code,
            "wrong_genesis"
        );

        let mut wrong_protocol = transfer.clone();
        wrong_protocol.unsigned.protocol_version += 1;
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &wrong_protocol).code,
            "wrong_protocol_version"
        );

        let mut wrong_namespace = transfer.clone();
        wrong_namespace.unsigned.address_namespace = "wrong".to_string();
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &wrong_namespace).code,
            "wrong_address_namespace"
        );

        let mut wrong_kind = transfer.clone();
        wrong_kind.unsigned.transaction_kind = "wrong".to_string();
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &wrong_kind).code,
            "wrong_transaction_kind"
        );

        let mut mismatched_algorithm = transfer;
        mismatched_algorithm.algorithm_id = "wrong".to_string();
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &mismatched_algorithm).code,
            "signature_algorithm_mismatch"
        );

        let mut malformed_domain = signed_transfer_with_minimum_fee(
            &genesis,
            &key_pair,
            fixture_destination("bridge-recipient-000000000000000000000000"),
            25,
            1,
        );
        malformed_domain.unsigned.chain_id = " postfiat-local".to_string();
        assert_eq!(
            execute_transfer(&genesis, &mut ledger.clone(), &malformed_domain).code,
            "bad_transfer_envelope"
        );
    }

    fn signed_transfer_for_scheme(
        genesis: &Genesis,
        key_pair: &postfiat_crypto_provider::SignatureKeyPair,
        to: String,
        amount: u64,
        sequence: u64,
    ) -> SignedTransfer {
        let algorithm_id = key_pair.scheme.algorithm_id().to_string();
        let public_key_hex = bytes_to_hex(&key_pair.public_key);
        let from = fixture_address(&key_pair.public_key);
        let mut fee = MIN_TRANSFER_FEE;
        for _ in 0..8 {
            let unsigned = UnsignedTransfer {
                everyday_intent: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: algorithm_id.clone(),
                from: from.clone(),
                to: to.clone(),
                amount,
                fee,
                sequence,
                orchard_deposit_binding: None,
            };
            let signature = postfiat_crypto_provider::signature::sign_with_seed(
                key_pair.scheme,
                &key_pair.private_key,
                postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
                &unsigned.signing_bytes(),
                &[0x19u8; 32],
            )
            .expect("sign scheme transfer");
            let transfer = SignedTransfer {
                unsigned,
                algorithm_id: algorithm_id.clone(),
                public_key_hex: public_key_hex.clone(),
                signature_hex: bytes_to_hex(&signature),
            };
            let state_expansion_fee = if transfer.unsigned.to != transfer.unsigned.from {
                TRANSFER_ACCOUNT_CREATION_FEE
            } else {
                0
            };
            let minimum_fee = minimum_transfer_fee(&transfer).saturating_add(state_expansion_fee);
            if fee >= minimum_fee {
                return transfer;
            }
            fee = minimum_fee;
        }
        panic!("minimum transfer fee did not converge");
    }

    // Offline §7.4 probe with the existing transfer codec and v1 addresses.
    // The node never passes this experimental allowlist to block execution.
    #[cfg(feature = "experimental-slh")]
    #[test]
    fn slh_transfer_checks_scheme_context_lengths_and_fees() {
        use postfiat_crypto_provider::{signature, SignatureScheme, TX_SIGNATURE_CONTEXT};
        let genesis = fixture_genesis("postfiat-local");
        for scheme in [
            SignatureScheme::SlhDsaSha2_256s,
            SignatureScheme::SlhDsaShake256s,
        ] {
            let pair = signature::keygen(scheme).unwrap();
            let from = fixture_address(&pair.public_key);
            let funded = LedgerState::new(vec![fixture_account(from.clone(), 1_000, None)]);
            let unsigned = UnsignedTransfer {
                everyday_intent: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.into(),
                transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
                signature_algorithm_id: scheme.algorithm_id().into(),
                from: from.clone(),
                to: format!("pf{}", "ab".repeat(20)),
                amount: 25,
                fee: 250,
                sequence: 1,
                orchard_deposit_binding: None,
            };
            let sig = signature::sign(
                scheme,
                &pair.private_key,
                TX_SIGNATURE_CONTEXT,
                &unsigned.signing_bytes(),
            )
            .unwrap();
            let original = SignedTransfer {
                unsigned,
                algorithm_id: scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&pair.public_key),
                signature_hex: bytes_to_hex(&sig),
            };
            let encoded = serde_json::to_vec(&original).unwrap();
            let transfer: SignedTransfer = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(transfer, original);
            let mut ledger = funded.clone();
            assert_eq!(
                execute_transfer(&genesis, &mut ledger, &transfer).code,
                "bad_transfer_envelope"
            );
            assert_eq!(ledger, funded);

            let policy = AllowedSchemes::new(SignatureScheme::MlDsa87, &[scheme]).unwrap();
            let other = if scheme == SignatureScheme::SlhDsaSha2_256s {
                SignatureScheme::SlhDsaShake256s
            } else {
                SignatureScheme::SlhDsaSha2_256s
            };
            let other_policy = AllowedSchemes::new(SignatureScheme::MlDsa87, &[other]).unwrap();
            let refusal =
                execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &transfer, &other_policy);
            assert_eq!(refusal.code, "unsupported_signature_algorithm");
            assert_eq!(refusal.message, format!("unsupported algorithm `{scheme}`"));
            assert_eq!(ledger, funded);
            // A legacy-sized envelope reaches the legacy algorithm check.
            let mut short = transfer.clone();
            short.signature_hex.truncate(2);
            assert_eq!(
                execute_transfer(&genesis, &mut ledger, &short).code,
                "unsupported_signature_algorithm"
            );
            let mut wrong_context = transfer.clone();
            wrong_context.signature_hex = bytes_to_hex(
                &signature::sign(
                    scheme,
                    &pair.private_key,
                    postfiat_crypto_provider::BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                    &transfer.unsigned.signing_bytes(),
                )
                .unwrap(),
            );
            assert_eq!(
                execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &wrong_context, &policy)
                    .code,
                "bad_signature"
            );
            assert_eq!(ledger, funded);
            assert_eq!(transfer.public_key_hex.len(), 128);
            assert_eq!(transfer.signature_hex.len(), 59_584);
            for trailing in [false, true] {
                let mut bad_key = transfer.clone();
                let mut bad_sig = transfer.clone();
                if trailing {
                    bad_key.public_key_hex.push_str("00");
                    bad_sig.signature_hex.push_str("00");
                } else {
                    bad_key.public_key_hex.truncate(126);
                    bad_sig.signature_hex.truncate(59_582);
                }
                assert_eq!(
                    execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &bad_key, &policy)
                        .code,
                    "sender_mismatch"
                );
                let code = if trailing {
                    "bad_transfer_envelope"
                } else {
                    "bad_signature"
                };
                assert_eq!(
                    execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &bad_sig, &policy)
                        .code,
                    code
                );
                assert_eq!(ledger, funded);
            }
            let mut mismatched = transfer.clone();
            mismatched.algorithm_id = SignatureScheme::MlDsa87.algorithm_id().into();
            assert_eq!(
                execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &mismatched, &policy).code,
                "signature_algorithm_mismatch"
            );
            let mut changed = transfer.clone();
            changed.unsigned.amount += 1;
            assert_eq!(
                execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &changed, &policy).code,
                "bad_signature"
            );
            assert_eq!(ledger, funded);
            let receipt =
                execute_transfer_with_allowed_schemes(&genesis, &mut ledger, &transfer, &policy);
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(receipt.minimum_fee, 128); // 118 byte fee + 10 account creation
            assert_eq!(receipt.fee_charged, 250);
            let account = ledger.account(&from).unwrap();
            assert_eq!(account.balance, 725);
            assert_eq!(account.sequence, 1);
            assert_eq!(
                account.public_key_hex.as_deref(),
                Some(transfer.public_key_hex.as_str())
            );
        }
    }

    #[test]
    fn transfer_default_allowed_schemes_refuses_ml_dsa_87_and_unknown_algorithms() {
    let _historical_fixture = crate::tests::pin_historical_fixture();
        let genesis = fixture_genesis("postfiat-local");
        let recipient = fixture_destination("bridge-recipient-000000000000000000000000");

        // Envelope within default hex caps naming ML-DSA-87 reaches scheme parsing
        // and is refused with unsupported_signature_algorithm.
        let kp65 = postfiat_crypto_provider::signature::keygen_from_seed(
            postfiat_crypto_provider::SignatureScheme::MlDsa65,
            &[0x41u8; 32],
        )
        .expect("65 keygen");
        let from65 = fixture_address(&kp65.public_key);
        let base_ledger = LedgerState::new(vec![fixture_account(from65.clone(), 500, None)]);
        let valid_65 = signed_transfer_for_scheme(&genesis, &kp65, recipient.clone(), 25, 1);

        let mut claim_87 = valid_65.clone();
        claim_87.unsigned.signature_algorithm_id =
            postfiat_crypto_provider::ML_DSA_87_ALGORITHM.to_string();
        claim_87.algorithm_id = postfiat_crypto_provider::ML_DSA_87_ALGORITHM.to_string();
        let rejected_87 = execute_transfer(&genesis, &mut base_ledger.clone(), &claim_87);
        assert!(!rejected_87.accepted);
        assert_eq!(rejected_87.code, "unsupported_signature_algorithm");
        assert_eq!(rejected_87.message, "unsupported algorithm `ML-DSA-87`");

        let mut claim_unknown = valid_65.clone();
        claim_unknown.unsigned.signature_algorithm_id = "Ed25519".to_string();
        claim_unknown.algorithm_id = "Ed25519".to_string();
        let rejected_unknown = execute_transfer(&genesis, &mut base_ledger.clone(), &claim_unknown);
        assert!(!rejected_unknown.accepted);
        assert_eq!(rejected_unknown.code, "unsupported_signature_algorithm");

        // A real ML-DSA-87 transfer exceeds the unchanged default 4,096 / 8,192 hex caps.
        let kp87 = postfiat_crypto_provider::signature::keygen_from_seed(
            postfiat_crypto_provider::SignatureScheme::MlDsa87,
            &[0x42u8; 32],
        )
        .expect("87 keygen");
        let from87 = fixture_address(&kp87.public_key);
        let ledger87 = LedgerState::new(vec![fixture_account(from87, 500, None)]);
        let real_87 = signed_transfer_for_scheme(&genesis, &kp87, recipient, 25, 1);
        let rejected_cap = execute_transfer(&genesis, &mut ledger87.clone(), &real_87);
        assert!(!rejected_cap.accepted);
        assert_eq!(rejected_cap.code, "bad_transfer_envelope");

        // Default AllowedSchemes matches execute_transfer identically.
        let mut ledger_default = base_ledger.clone();
        let mut ledger_explicit = base_ledger;
        let receipt_default = execute_transfer(&genesis, &mut ledger_default, &valid_65);
        let receipt_explicit = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut ledger_explicit,
            &valid_65,
            &postfiat_crypto_provider::AllowedSchemes::default(),
        );
        assert!(receipt_default.accepted);
        assert_eq!(receipt_default, receipt_explicit);
        assert_eq!(ledger_default, ledger_explicit);
    }

    #[test]
    fn transfer_verifies_ml_dsa_87_when_allowed_and_rejects_cross_scheme_confusion() {
    let _historical_fixture = crate::tests::pin_historical_fixture();
        let genesis = fixture_genesis("postfiat-local");
        let recipient = fixture_destination("bridge-recipient-000000000000000000000000");

        let kp87 = postfiat_crypto_provider::signature::keygen_from_seed(
            postfiat_crypto_provider::SignatureScheme::MlDsa87,
            &[0x87u8; 32],
        )
        .expect("87 keygen");
        let from87 = fixture_address(&kp87.public_key);
        let base_ledger = LedgerState::new(vec![fixture_account(from87.clone(), 500, None)]);
        let transfer_87 = signed_transfer_for_scheme(&genesis, &kp87, recipient.clone(), 25, 1);

        let allow_both = postfiat_crypto_provider::AllowedSchemes::new(
            postfiat_crypto_provider::SignatureScheme::MlDsa87,
            &[postfiat_crypto_provider::SignatureScheme::MlDsa65],
        )
        .expect("allow 65 and 87");
        let allow_87_only = postfiat_crypto_provider::AllowedSchemes::new(
            postfiat_crypto_provider::SignatureScheme::MlDsa87,
            &[],
        )
        .expect("allow 87 only");

        let mut ledger_both = base_ledger.clone();
        let receipt = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut ledger_both,
            &transfer_87,
            &allow_both,
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.fee_burned, transfer_87.unsigned.fee);
        assert_eq!(ledger_both.account(&recipient).unwrap().balance, 25);
        assert_eq!(
            ledger_both.account(&from87).unwrap().balance,
            500 - 25 - transfer_87.unsigned.fee
        );
        assert_eq!(ledger_both.account(&from87).unwrap().sequence, 1);

        let mut ledger_only = base_ledger.clone();
        let receipt_only = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut ledger_only,
            &transfer_87,
            &allow_87_only,
        );
        assert!(receipt_only.accepted, "{receipt_only:?}");
        assert_eq!(receipt_only, receipt);

        // Tampered ML-DSA-87 signature is rejected with bad_signature.
        let mut tampered_87 = transfer_87.clone();
        let first_byte = if tampered_87.signature_hex.starts_with('0') {
            "1"
        } else {
            "0"
        };
        tampered_87.signature_hex.replace_range(0..1, first_byte);
        let rejected_tampered = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut base_ledger.clone(),
            &tampered_87,
            &allow_87_only,
        );
        assert!(!rejected_tampered.accepted);
        assert_eq!(rejected_tampered.code, "bad_signature");

        // Cross-scheme confusion: ML-DSA-65 key/sig labelled as ML-DSA-87 fails verification.
        let kp65 = postfiat_crypto_provider::signature::keygen_from_seed(
            postfiat_crypto_provider::SignatureScheme::MlDsa65,
            &[0x65u8; 32],
        )
        .expect("65 keygen");
        let from65 = fixture_address(&kp65.public_key);
        let ledger65 = LedgerState::new(vec![fixture_account(from65, 500, None)]);
        let transfer_65 = signed_transfer_for_scheme(&genesis, &kp65, recipient, 25, 1);

        // ML-DSA-65 transfer is refused when only ML-DSA-87 is allowed.
        let rejected_65 = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut ledger65.clone(),
            &transfer_65,
            &allow_87_only,
        );
        assert!(!rejected_65.accepted);
        assert_eq!(rejected_65.code, "unsupported_signature_algorithm");

        // Re-signing or re-tagging ML-DSA-65 key/signature as ML-DSA-87 is rejected.
        let mut confused = transfer_65;
        confused.unsigned.signature_algorithm_id =
            postfiat_crypto_provider::ML_DSA_87_ALGORITHM.to_string();
        confused.algorithm_id = postfiat_crypto_provider::ML_DSA_87_ALGORITHM.to_string();
        let rejected_confused = execute_transfer_with_allowed_schemes(
            &genesis,
            &mut ledger65.clone(),
            &confused,
            &allow_both,
        );
        assert!(!rejected_confused.accepted);
        assert_eq!(rejected_confused.code, "bad_signature");
    }

    #[test]
    fn nav_sp1_groth16_submit_rejects_missing_proof_and_accepts_known_good_fixture() {
        const FIXTURE_DIR: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/sp1-aggregate-regen-monero-crypto"
        );
        let public_values =
            std::fs::read(format!("{FIXTURE_DIR}/aggregate-public-values.bin")).expect("pv");
        let proof =
            std::fs::read(format!("{FIXTURE_DIR}/aggregate-proof-calldata.bin")).expect("proof");
        let verified_net_assets = 2_364_869_341_670u64;
        let circulating_supply = 4_000u64;
        let nav_per_unit =
            nav_per_unit_floor(verified_net_assets, circulating_supply).expect("floor nav");
        assert_eq!(nav_per_unit, 591_217_335);
        assert!(verified_net_assets > circulating_supply * nav_per_unit);

        let genesis = fixture_genesis("postfiat-local");
        let issuer_key = ml_dsa_65_keygen().expect("issuer keygen");
        let issuer = fixture_address(&issuer_key.public_key);
        let mut ledger = LedgerState::new(vec![fixture_account(
            issuer.clone(),
            10_000,
            Some(bytes_to_hex(&issuer_key.public_key)),
        )]);

        let register_profile = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_PROFILE_REGISTER_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::NavProfileRegister(NavProfileRegisterOperation {
                registrant: issuer.clone(),
                verifier_kind: NAV_PROFILE_VERIFIER_SP1_GROTH16.to_string(),
                source_class: "stakehub-pol-v2".to_string(),
                min_attestations: 0,
                tolerance_bp: 0,
                bridge_observer_min_confirmations: 0,
                valuation_policy_hash:
                    "8fcf3cd44c8180744563e85579ed91b7fd3882e560dc41ea4dc0c18cb01f289d".to_string(),
                vault_bridge_route_policy_hash: String::new(),
                max_snapshot_age_blocks: 100_000,
                challenge_window_blocks: 1,
                max_epoch_gap_blocks: 100_000,
                settle_deadline_blocks: 0,
                min_challenge_bond: 0,
                sp1_program_vkey:
                    "0x004d1cd3f36e6ea60662af428edbea9d3aba45f04fe496da909d6bbe9fbf9258".to_string(),
                sp1_proof_encoding: "groth16".to_string(),
                max_proof_bytes: 0,
                max_public_values_bytes: 0,
                public_values_schema: String::new(),
                source_manifest_hash: String::new(),
                valuation_unit_id: String::new(),
                max_observation_span_blocks: 0,
                allow_controlled_sources: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &register_profile, 1).accepted);
        let profile_id = ledger.nav_proof_profiles[0].profile_id.clone();

        let create_asset = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            ASSET_CREATE_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: issuer.clone(),
                code: "a651".to_string(),
                version: 1,
                precision: 6,
                display_name: "a651 sp1 test".to_string(),
                max_supply: Some(4_000_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &create_asset, 1).accepted);
        let asset_id = ledger.asset_definitions[0].asset_id.clone();

        let register_nav = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_ASSET_REGISTER_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: issuer.clone(),
                asset_id: asset_id.clone(),
                reserve_operator: issuer.clone(),
                proof_profile: profile_id.clone(),
                valuation_unit: "usd_1e8".to_string(),
                redemption_account: issuer.clone(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &register_nav, 1).accepted);

        let missing_proof = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            4,
            AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                source_provenance: Vec::new(),
                issuer: issuer.clone(),
                submitter: issuer.clone(),
                asset_id: asset_id.clone(),
                epoch: 1,
                nav_per_unit,
                circulating_supply: circulating_supply,
                verified_net_assets,
                proof_profile: profile_id.clone(),
                source_root: "01".repeat(48),
                attestor_root: "02".repeat(48),
                reserve_packet_hash: "03".repeat(48),
                reserve_accounts: Vec::new(),
                sp1_proof_bytes: Vec::new(),
                sp1_public_values: Vec::new(),
            }),
        );
        let missing = execute_asset_transaction(&genesis, &mut ledger, &missing_proof, 2);
        assert!(!missing.accepted);
        assert_eq!(missing.code, "missing_sp1_proof");

        let submit = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            4,
            AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                source_provenance: Vec::new(),
                issuer: issuer.clone(),
                submitter: issuer.clone(),
                asset_id: asset_id.clone(),
                epoch: 1,
                nav_per_unit,
                circulating_supply,
                verified_net_assets,
                proof_profile: profile_id.clone(),
                source_root: "01".repeat(48),
                attestor_root: "02".repeat(48),
                reserve_packet_hash: "04".repeat(48),
                reserve_accounts: Vec::new(),
                sp1_proof_bytes: proof.clone(),
                sp1_public_values: public_values.clone(),
            }),
        );
        let submit_receipt = execute_asset_transaction(&genesis, &mut ledger, &submit, 2);
        assert!(
            submit_receipt.accepted,
            "submit rejected: code={} message={}",
            submit_receipt.code,
            submit_receipt.message
        );
        assert_eq!(ledger.nav_reserve_packets[0].sp1_proof_bytes.len(), 356);
        assert_eq!(
            ledger.nav_reserve_packets[0].verified_net_assets,
            verified_net_assets
        );

        let create_settlement_asset = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            ASSET_CREATE_TRANSACTION_KIND,
            5,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: issuer.clone(),
                code: "PFUSDC".to_string(),
                version: 1,
                precision: 6,
                display_name: "pfUSDC test".to_string(),
                max_supply: None,
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &create_settlement_asset, 3).accepted);
        let settlement_asset_id = ledger.asset_definitions[1].asset_id.clone();

        let register_settlement_nav = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_ASSET_REGISTER_TRANSACTION_KIND,
            6,
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: issuer.clone(),
                asset_id: settlement_asset_id.clone(),
                reserve_operator: issuer.clone(),
                proof_profile: "vault-bridge-test".to_string(),
                valuation_unit: "USDC".to_string(),
                redemption_account: issuer.clone(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &register_settlement_nav, 4).accepted);

        let evidence = vault_bridge_evidence(5_082_364, "77");
        let policy_hash =
            "853b8c0478fbfdf488a48f48ca58c4dde5decef53a68c260aa44ebdc44eeb9fffdee81431370c2b091d9819042655daa".to_string();
        let mut receipt = VaultBridgeReceipt::new(
            &genesis.chain_id,
            settlement_asset_id.clone(),
            evidence.source_domain(),
            evidence.source_asset_ref(),
            VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
            evidence.amount_atoms,
            evidence.source_tx_or_attestation(),
            evidence.finality_ref(),
            evidence.vault_id(),
            policy_hash.clone(),
            5,
            1_000_000,
            Some(evidence),
        )
        .expect("receipt");
        receipt.status = VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.to_string();
        receipt.haircut_bps = 0;
        receipt.counted_value_atoms = 5_082_364;
        receipt.allocated_value_atoms = 5_082_364;
        receipt.finalized_at_height = 5;
        receipt.counted_at_height = 5;
        receipt.validate_for_chain(&genesis.chain_id).expect("valid receipt");

        let mut bucket = VaultBridgeBucketState::new(
            settlement_asset_id.clone(),
            receipt.source_domain.clone(),
            policy_hash,
            6,
        )
        .expect("bucket");
        bucket.gross_receipt_atoms = 5_082_364;
        bucket.counted_value_atoms = 5_082_364;
        bucket.nav_subscription_allocations_atoms = 5_082_364;
        bucket.validate().expect("valid bucket");

        let mut allocation = VaultBridgeAllocation::new(
            &genesis.chain_id,
            receipt.receipt_id.clone(),
            settlement_asset_id.clone(),
            bucket.bucket_id.clone(),
            5_082_364,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
            nav_subscription_consumer_id(&asset_id),
            6,
        )
        .expect("allocation");
        allocation.retired_at_height = 7;
        allocation.validate_for_chain(&genesis.chain_id).expect("valid allocation");

        ledger.vault_bridge_bucket_states.push(bucket);
        ledger.vault_bridge_receipts.push(receipt);
        ledger.vault_bridge_allocations.push(allocation);

        let nav_asset = ledger.nav_asset(&asset_id).expect("nav asset").clone();
        let profile = ledger.nav_proof_profile(&profile_id).expect("profile").clone();
        let overlay = nav_subscription_reserve_overlay(&ledger, &nav_asset)
            .expect("overlay")
            .expect("overlay present");
        assert_eq!(overlay.value_nav_units, 508_236_400);
        let decoded = verify_sp1_groth16(&profile, verified_net_assets, &proof, &public_values)
            .expect("base sp1 proof verifies");
        let composite_source_root = nav_sp1_subscription_source_root(
            &nav_asset,
            &profile,
            &decoded,
            &public_values,
            &overlay,
        )
        .expect("composite source root");
        let verified_with_subscription = verified_net_assets + overlay.value_nav_units;
        let nav_per_unit_with_subscription =
            nav_per_unit_floor(verified_with_subscription, circulating_supply)
                .expect("subscription floor nav");
        assert_eq!(verified_with_subscription, 2_365_377_578_070);
        assert_eq!(nav_per_unit_with_subscription, 591_344_394);

        let bad_source_root = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            7,
            AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                source_provenance: Vec::new(),
                issuer: issuer.clone(),
                submitter: issuer.clone(),
                asset_id: asset_id.clone(),
                epoch: 2,
                nav_per_unit: nav_per_unit_with_subscription,
                circulating_supply,
                verified_net_assets: verified_with_subscription,
                proof_profile: profile_id.clone(),
                source_root: "01".repeat(48),
                attestor_root: "02".repeat(48),
                reserve_packet_hash: "05".repeat(48),
                reserve_accounts: Vec::new(),
                sp1_proof_bytes: proof.clone(),
                sp1_public_values: public_values.clone(),
            }),
        );
        let bad_receipt = execute_asset_transaction(&genesis, &mut ledger, &bad_source_root, 8);
        assert!(!bad_receipt.accepted);
        assert_eq!(bad_receipt.code, "nav_subscription_source_root_mismatch");

        let submit_with_subscription = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            7,
            AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                source_provenance: Vec::new(),
                issuer: issuer.clone(),
                submitter: issuer.clone(),
                asset_id: asset_id.clone(),
                epoch: 2,
                nav_per_unit: nav_per_unit_with_subscription,
                circulating_supply,
                verified_net_assets: verified_with_subscription,
                proof_profile: profile_id,
                source_root: composite_source_root,
                attestor_root: "02".repeat(48),
                reserve_packet_hash: "06".repeat(48),
                reserve_accounts: Vec::new(),
                sp1_proof_bytes: proof,
                sp1_public_values: public_values,
            }),
        );
        let overlay_receipt =
            execute_asset_transaction(&genesis, &mut ledger, &submit_with_subscription, 8);
        assert!(
            overlay_receipt.accepted,
            "overlay submit rejected: code={} message={}",
            overlay_receipt.code,
            overlay_receipt.message
        );
        assert_eq!(
            ledger.nav_reserve_packets[1].verified_net_assets,
            verified_with_subscription
        );
    }

    #[test]
    fn legacy_nav_profile_register_block_3_receipt_id_matches_committed() {
        use std::path::Path;
        use postfiat_types::TransactionBatch;

        // Use the canonical tracked catch-up fixture rather than the operator-only
        // report tree, so the legacy receipt vector is reproducible in a clean clone.
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../node/testdata/wan-devnet-catchup-block-3/batch.json");
        let batch_json = std::fs::read_to_string(&fixture).unwrap_or_else(|error| {
            panic!(
                "read block-3 batch fixture at {}: {error}",
                fixture.display()
            )
        });
        let batch: TransactionBatch =
            serde_json::from_str(&batch_json).expect("parse block-3 nav profile batch");
        let transaction = batch
            .asset_transactions
            .first()
            .expect("block-3 batch includes nav profile register");
        assert_eq!(
            asset_transaction_tx_id(transaction),
            "c652ae315cd2b5b7664ebd5a3c3b3143456c9dd36158b02f4e2c1cb265c48bbb90230f6345d2e5871ef6f183e561a613"
        );
    }

    fn vault_bridge_stage1_fixture(
        source_domain: String,
        policy_hash: String,
    ) -> (LedgerState, String, String) {
        let issuer = "stage1-issuer".to_string();
        let profile = postfiat_types::NavProofProfile::new(
            issuer.clone(),
            NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
            format!("vault_bridge:{source_domain}"),
            100,
            0,
            100,
            0,
            0,
            1,
            0,
            policy_hash.clone(),
            String::new(),
            String::new(),
            0,
            0,
        )
        .expect("stage1 profile");
        let profile_id = profile.profile_id.clone();
        let asset_id = "51".repeat(48);
        let nav_asset = NavTrackedAsset::new(
            asset_id.clone(),
            issuer.clone(),
            issuer.clone(),
            profile_id,
            "SOURCE_UNIT",
            issuer,
        )
        .expect("stage1 nav asset");
        let mut ledger = LedgerState::new(Vec::new());
        ledger.nav_proof_profiles.push(profile);
        ledger.nav_assets.push(nav_asset);
        (ledger, asset_id, policy_hash)
    }

    fn vault_bridge_stage1_propose_operation(
        asset_id: String,
        policy_hash: String,
        evidence: VaultBridgeDepositEvidence,
    ) -> VaultBridgeDepositProposeOperation {
        let evidence_root =
            vault_bridge_deposit_evidence_root(&evidence).unwrap_or_else(|_| "f1".repeat(48));
        VaultBridgeDepositProposeOperation {
            proposer: "stage1-proposer".to_string(),
            asset_id,
            evidence_root,
            evidence,
            policy_hash,
            source_proof_kind: String::new(),
            source_proof_hash: String::new(),
            source_public_values_hash: String::new(),
            source_proof_bytes: Vec::new(),
            source_public_values: Vec::new(),
            expires_at_height: 1_000,
        }
    }

    fn vault_bridge_stage2_fixture(
        min_attestations: u64,
        min_confirmations: u64,
    ) -> (LedgerState, String, String, VaultBridgeDepositEvidence, String) {
        let evidence = vault_bridge_evidence(1_000_000, "d1");
        let policy_hash = "42".repeat(48);
        let issuer = "stage2-issuer".to_string();
        let profile = postfiat_types::NavProofProfile::new_with_bridge_observer_min_confirmations(
            issuer.clone(),
            NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
            format!("vault_bridge:{}", evidence.source_domain()),
            100,
            0,
            100,
            0,
            0,
            min_attestations,
            0,
            min_confirmations,
            policy_hash.clone(),
            String::new(),
            String::new(),
            0,
            0,
        )
        .expect("stage2 vault bridge profile");
        let profile_id = profile.profile_id.clone();
        let asset = AssetDefinition::new("postfiat-local", &issuer, "pfUSDC", 1, 6)
            .expect("stage2 vault bridge asset");
        let asset_id = asset.asset_id.clone();
        let nav_asset = NavTrackedAsset::new(
            asset_id.clone(),
            issuer.clone(),
            issuer.clone(),
            profile_id,
            "SOURCE_UNIT",
            issuer,
        )
        .expect("stage2 nav asset");
        let evidence_root = vault_bridge_deposit_evidence_root(&evidence)
            .expect("stage2 evidence root");
        let mut ledger = LedgerState::new(Vec::new());
        ledger.asset_definitions.push(asset);
        ledger.nav_proof_profiles.push(profile);
        ledger.nav_assets.push(nav_asset);
        ledger.nav_attestors.push(NavAttestor {
            address: "stage2-observer".to_string(),
            domain: "stage2.local".to_string(),
            bond: 0,
            registered_at_height: 1,
        });
        (ledger, asset_id, policy_hash, evidence, evidence_root)
    }

    fn vault_bridge_stage2_attest_operation(
        asset_id: String,
        evidence_root: String,
        observation: VaultBridgeDepositObservation,
    ) -> VaultBridgeDepositAttestOperation {
        let observation_root =
            vault_bridge_deposit_observation_root(&observation).expect("observation root");
        VaultBridgeDepositAttestOperation {
            attestor: "stage2-observer".to_string(),
            asset_id,
            evidence_root,
            pass: true,
            observation_root,
            observation: Some(observation),
        }
    }

    #[test]
    fn vault_bridge_stage2_deposit_observation_quorum_finalizes() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        let attest = vault_bridge_stage2_attest_operation(
            asset_id.clone(),
            evidence_root.clone(),
            observation,
        );
        apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2)
            .expect("stage2 attest");
        apply_vault_bridge_deposit_finalize(
            &mut ledger,
            &VaultBridgeDepositFinalizeOperation {
                finalizer: "stage2-finalizer".to_string(),
                asset_id: asset_id.clone(),
                evidence_root: evidence_root.clone(),
            },
            3,
        )
        .expect("stage2 finalize");
        assert_eq!(ledger.vault_bridge_deposits[0].status, VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED);
    }

    #[test]
    fn vault_bridge_stage2_deposit_observation_mismatch_rejected() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let mut observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        observation.amount_atoms += 1;
        let attest = vault_bridge_stage2_attest_operation(asset_id, evidence_root, observation);
        let err = apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2)
            .expect_err("mismatched observation");
        assert_eq!(err.0, "vault_bridge_deposit_observation_mismatch");
    }

    #[test]
    fn vault_bridge_stage2_deposit_confirmation_depth_enforced() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 5);
        let attest = vault_bridge_stage2_attest_operation(asset_id, evidence_root, observation);
        let err = apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2)
            .expect_err("shallow observation");
        assert_eq!(err.0, "vault_bridge_deposit_confirmation_depth_too_low");
    }

    #[test]
    fn vault_bridge_stage2_deposit_unregistered_observer_rejected() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        ledger.nav_attestors.clear();
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        let attest = vault_bridge_stage2_attest_operation(asset_id, evidence_root, observation);
        let err = apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2)
            .expect_err("unregistered observer");
        assert_eq!(err.0, "unregistered_nav_attestor");
    }

    #[test]
    fn vault_bridge_stage2_deposit_duplicate_observer_rejected() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        let attest = vault_bridge_stage2_attest_operation(
            asset_id,
            evidence_root,
            observation,
        );
        apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2)
            .expect("first observer");
        let err = apply_vault_bridge_deposit_attest(&mut ledger, &attest, 3)
            .expect_err("duplicate observer");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_attestation");
    }

    #[test]
    fn vault_bridge_stage1_finality_ref_chain_id_mismatch_rejected() {
        let evidence = vault_bridge_evidence(1_000_000, "b1");
        let mismatched_source_domain = format!(
            "erc20_bridge_vault:1:{}:{}",
            evidence.vault_address, evidence.token_address
        );
        let (mut ledger, asset_id, policy_hash) =
            vault_bridge_stage1_fixture(mismatched_source_domain, "42".repeat(48));
        let operation = vault_bridge_stage1_propose_operation(asset_id, policy_hash, evidence);

        let err =
            apply_vault_bridge_deposit_propose(&mut ledger, &operation, 1).expect_err("mismatch");
        assert_eq!(err.0, "vault_bridge_finality_ref_chain_id_mismatch");
    }

    #[test]
    fn vault_bridge_stage1_evidence_policy_mismatch_rejected() {
        let evidence = vault_bridge_evidence(1_000_000, "b2");
        let mismatched_source_domain = format!(
            "erc20_bridge_vault:{}:{}:{}",
            evidence.source_chain_id,
            evidence.vault_address,
            "0xbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
        let (mut ledger, asset_id, policy_hash) =
            vault_bridge_stage1_fixture(mismatched_source_domain, "42".repeat(48));
        let operation = vault_bridge_stage1_propose_operation(asset_id, policy_hash, evidence);

        let err =
            apply_vault_bridge_deposit_propose(&mut ledger, &operation, 1).expect_err("mismatch");
        assert_eq!(err.0, "vault_bridge_evidence_policy_mismatch");
    }

    #[test]
    fn vault_bridge_stage1_zero_amount_rejected() {
        let mut evidence = vault_bridge_evidence(1_000_000, "b3");
        evidence.amount_atoms = 0;
        evidence.deposit_id = "f2".repeat(32);
        let (mut ledger, asset_id, policy_hash) =
            vault_bridge_stage1_fixture(evidence.source_domain(), "42".repeat(48));
        let operation = vault_bridge_stage1_propose_operation(asset_id, policy_hash, evidence);

        let err = apply_vault_bridge_deposit_propose(&mut ledger, &operation, 1).expect_err("zero");
        assert_eq!(err.0, "vault_bridge_zero_amount");
    }

    #[test]
    fn vault_bridge_stage1_deposit_id_replay_rejected() {
        let first = vault_bridge_evidence(1_000_000, "b5");
        let mut replay = first.clone();
        replay.block_hash = "66".repeat(32);
        let replay_root = vault_bridge_deposit_evidence_root(&replay).expect("replay evidence root");
        let (mut ledger, asset_id, policy_hash) =
            vault_bridge_stage1_fixture(first.source_domain(), "42".repeat(48));
        let first_operation =
            vault_bridge_stage1_propose_operation(asset_id.clone(), policy_hash.clone(), first);
        apply_vault_bridge_deposit_propose(&mut ledger, &first_operation, 1).expect("first propose");

        let mut replay_operation = vault_bridge_stage1_propose_operation(asset_id, policy_hash, replay);
        replay_operation.evidence_root = replay_root;
        let err = apply_vault_bridge_deposit_propose(&mut ledger, &replay_operation, 2)
            .expect_err("deposit_id replay");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
    }

    fn vault_bridge_propose_with_liveness_gate(
        ledger: &mut LedgerState,
        operation: &VaultBridgeDepositProposeOperation,
        block_height: u64,
        activation_height: Option<u64>,
    ) -> Result<(), (&'static str, String)> {
        apply_vault_bridge_deposit_propose_with_genesis(
            &Genesis::new("postfiat-execution-test"),
            ledger,
            operation,
            block_height,
            AssetExecutionCompatibility::strict()
                .with_vault_bridge_deposit_liveness_v1_activation_height(activation_height),
        )
    }

    #[test]
    fn vault_bridge_expired_unclaimed_deposit_is_renewed_in_place_from_the_liveness_gate() {
        let evidence = vault_bridge_evidence(1_000_000, "b6");
        let (mut ledger, asset_id, policy_hash) =
            vault_bridge_stage1_fixture(evidence.source_domain(), "42".repeat(48));
        let first =
            vault_bridge_stage1_propose_operation(asset_id.clone(), policy_hash.clone(), evidence.clone());
        apply_vault_bridge_deposit_propose(&mut ledger, &first, 1).expect("first propose");
        let expired_height = first.expires_at_height + 1;
        let mut renewal = first.clone();
        renewal.proposer = "stage1-renewer".to_string();
        renewal.expires_at_height = 2_000;

        // Historical rule: unset, or scheduled for a later height.
        for activation in [None, Some(0), Some(expired_height + 1)] {
            let before = ledger.clone();
            let err = vault_bridge_propose_with_liveness_gate(
                &mut ledger,
                &renewal,
                expired_height,
                activation,
            )
            .expect_err("expired record still blocks its deposit_id before the gate");
            assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
            assert_eq!(ledger, before);
        }

        // A record that can still be claimed is an active duplicate.
        let err = vault_bridge_propose_with_liveness_gate(&mut ledger, &renewal, 50, Some(2))
            .expect_err("active duplicate");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");

        // The renewal must carry the recorded evidence. The deposit_id already
        // commits the recipient and amount; the rest may not change either.
        let mut changed = renewal.clone();
        changed.evidence.block_hash = "66".repeat(32);
        changed.evidence_root =
            vault_bridge_deposit_evidence_root(&changed.evidence).expect("changed evidence root");
        let before = ledger.clone();
        let err =
            vault_bridge_propose_with_liveness_gate(&mut ledger, &changed, expired_height, Some(2))
                .expect_err("changed evidence under a used deposit_id");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
        assert_eq!(ledger, before);

        vault_bridge_propose_with_liveness_gate(&mut ledger, &renewal, expired_height, Some(2))
            .expect("expired unclaimed deposit is renewed");
        assert_eq!(ledger.vault_bridge_deposits.len(), 1, "replaced in place");
        let record = ledger
            .vault_bridge_deposit(&asset_id, &first.evidence_root)
            .expect("renewed record keeps its identity");
        assert_eq!(record.evidence, evidence);
        assert_eq!(record.status, VAULT_BRIDGE_DEPOSIT_STATUS_PENDING);
        assert_eq!(record.proposer, "stage1-renewer");
        assert_eq!(record.submitted_at_height, expired_height);
        assert_eq!(record.expires_at_height, 2_000);

        // Renewed, it is an active record again.
        let err = vault_bridge_propose_with_liveness_gate(
            &mut ledger,
            &renewal,
            expired_height + 1,
            Some(2),
        )
        .expect_err("renewed record blocks a second renewal");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
    }

    #[test]
    fn vault_bridge_finalized_expired_or_snapshot_stale_deposit_is_renewable_but_challenged_is_not() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose =
            vault_bridge_stage1_propose_operation(asset_id.clone(), policy_hash, evidence.clone());
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1).expect("propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        let attest =
            vault_bridge_stage2_attest_operation(asset_id.clone(), evidence_root.clone(), observation);
        apply_vault_bridge_deposit_attest(&mut ledger, &attest, 2).expect("attest");
        apply_vault_bridge_deposit_finalize(
            &mut ledger,
            &VaultBridgeDepositFinalizeOperation {
                finalizer: "stage2-finalizer".to_string(),
                asset_id: asset_id.clone(),
                evidence_root: evidence_root.clone(),
            },
            3,
        )
        .expect("finalize");
        assert_eq!(ledger.vault_bridge_deposits[0].status, VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED);
        let max_snapshot_age = ledger.nav_proof_profiles[0].max_snapshot_age_blocks;
        assert!(max_snapshot_age > 0 && 1 + max_snapshot_age < propose.expires_at_height);

        // The claim path refuses a record older than the profile snapshot age
        // even before `expires_at_height`, so that record is renewable too.
        let snapshot_stale_height = 1 + max_snapshot_age + 1;
        let mut renewal = propose.clone();
        renewal.expires_at_height = 5_000;
        let err = vault_bridge_propose_with_liveness_gate(
            &mut ledger.clone(),
            &renewal,
            snapshot_stale_height - 1,
            Some(2),
        )
        .expect_err("finalized record that is still claimable");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
        for height in [snapshot_stale_height, propose.expires_at_height + 1] {
            let mut renewed = ledger.clone();
            vault_bridge_propose_with_liveness_gate(&mut renewed, &renewal, height, Some(2))
                .expect("finalized, unclaimed, no longer claimable");
            assert_eq!(renewed.vault_bridge_deposits.len(), 1);
            let record = &renewed.vault_bridge_deposits[0];
            assert_eq!(record.status, VAULT_BRIDGE_DEPOSIT_STATUS_PENDING);
            assert_eq!(record.finalized_at_height, 0);
            assert!(record.attestations.is_empty(), "a renewal is verified again");
            assert_eq!(record.evidence, evidence);
            assert_eq!(record.submitted_at_height, height);
        }

        let mut challenged = ledger.clone();
        {
            let record = &mut challenged.vault_bridge_deposits[0];
            record.status = VAULT_BRIDGE_DEPOSIT_STATUS_CHALLENGED.to_string();
            record.finalized_at_height = 0;
            record.challenger = "stage2-challenger".to_string();
            record.challenge_hash = "c7".repeat(48);
            record.validate().expect("challenged record");
        }
        let err = vault_bridge_propose_with_liveness_gate(
            &mut challenged,
            &renewal,
            propose.expires_at_height + 1,
            Some(2),
        )
        .expect_err("a challenged record is not renewed");
        assert_eq!(err.0, "duplicate_vault_bridge_deposit_id");
    }

    #[test]
    fn vault_bridge_stage1_duplicate_receipt_rejected_without_mutation() {
        let (genesis, mut ledger, _, issuer, _, asset_id, _) =
            vault_bridge_profiled_asset_fixture();
        let evidence = vault_bridge_evidence(1_000_000, "c1");
        let operation = VaultBridgeReceiptSubmitOperation {
            operator: issuer,
            asset_id,
            source_domain: evidence.source_domain(),
            source_asset: evidence.source_asset_ref(),
            claim_type: VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT.to_string(),
            amount_atoms: evidence.amount_atoms,
            source_tx_or_attestation: evidence.source_tx_or_attestation(),
            finality_ref: evidence.finality_ref(),
            vault_id: evidence.vault_id(),
            policy_hash: "42".repeat(48),
            expires_at_height: 1_000,
            bridge_deposit_evidence: Some(evidence),
        };
        apply_vault_bridge_receipt_submit(&genesis, &mut ledger, &operation, 1)
            .expect("first receipt");
        assert_eq!(ledger.vault_bridge_receipts.len(), 1);
        let before = ledger.clone();

        let err = apply_vault_bridge_receipt_submit(&genesis, &mut ledger, &operation, 1)
            .expect_err("duplicate receipt");
        assert_eq!(err.0, "duplicate_vault_bridge_receipt");
        assert_eq!(ledger, before);
    }

    #[test]
    fn vault_bridge_stage2_stale_deposit_attestation_rejected() {
        let (mut ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash,
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut ledger, &propose, 1)
            .expect("stage2 propose");
        let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
        let attest = vault_bridge_stage2_attest_operation(asset_id, evidence_root, observation);
        let stale_height = propose.expires_at_height + 1;
        let err = apply_vault_bridge_deposit_attest(&mut ledger, &attest, stale_height)
            .expect_err("stale deposit");
        assert_eq!(err.0, "stale_vault_bridge_deposit");
        assert_eq!(ledger.vault_bridge_deposits[0].status, VAULT_BRIDGE_DEPOSIT_STATUS_PENDING);
    }

    fn vault_bridge_profiled_asset_fixture() -> (
        Genesis,
        LedgerState,
        MlDsa65KeyPair,
        String,
        String,
        String,
        String,
    ) {
        let genesis = fixture_genesis("postfiat-local");
        let issuer_key = ml_dsa_65_keygen().expect("issuer keygen");
        let issuer = fixture_address(&issuer_key.public_key);
        let holder = fixture_destination("stage1-holder");
        let evidence = vault_bridge_evidence(1_000_000, "c1");
        let policy_hash = "42".repeat(48);
        let profile = postfiat_types::NavProofProfile::new(
            issuer.clone(),
            NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
            format!("vault_bridge:{}", evidence.source_domain()),
            100,
            0,
            100,
            0,
            0,
            1,
            0,
            policy_hash,
            String::new(),
            String::new(),
            0,
            0,
        )
        .expect("vault bridge profile");
        let profile_id = profile.profile_id.clone();
        let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "PFU", 1, 6)
            .expect("vault bridge profiled asset");
        let asset_id = asset.asset_id.clone();
        let mut holder_line =
            TrustLine::new(holder.clone(), issuer.clone(), asset_id.clone(), 100_000_000, 0)
                .expect("holder trustline");
        holder_line.authorized = true;
        holder_line.validate().expect("holder trustline valid");
        let reserve_packet_hash = "aa".repeat(48);
        let mut nav_asset = NavTrackedAsset::new(
            asset_id.clone(),
            issuer.clone(),
            issuer.clone(),
            profile_id,
            "SOURCE_UNIT",
            issuer.clone(),
        )
        .expect("vault bridge nav asset");
        nav_asset.finalized_epoch = 1;
        nav_asset.nav_per_unit = 1_000_000;
        nav_asset.circulating_supply = 100_000_000;
        nav_asset.finalized_reserve_packet_hash = reserve_packet_hash.clone();
        nav_asset.finalized_at_height = 1;
        nav_asset.validate().expect("vault bridge nav asset valid");
        let mut ledger = LedgerState::new_with_assets(
            vec![
                fixture_account(
                    issuer.clone(),
                    10_000,
                    Some(bytes_to_hex(&issuer_key.public_key)),
                ),
                fixture_account(holder.clone(), 10_000, None),
            ],
            vec![asset],
            vec![holder_line],
        );
        ledger.nav_proof_profiles.push(profile);
        ledger.nav_assets.push(nav_asset);
        (
            genesis,
            ledger,
            issuer_key,
            issuer,
            holder,
            asset_id,
            reserve_packet_hash,
        )
    }

    #[test]
    fn vault_bridge_stage1_issuer_payment_direct_mint_rejected() {
        let (genesis, mut ledger, issuer_key, issuer, holder, asset_id, _) =
            vault_bridge_profiled_asset_fixture();
        let direct_mint = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
                from: issuer.clone(),
                to: holder,
                issuer,
                asset_id,
                amount: 1,
            }),
        );
        let receipt = execute_asset_transaction(&genesis, &mut ledger, &direct_mint, 2);
        assert!(!receipt.accepted);
        assert_eq!(receipt.code, "vault_bridge_out_of_lane_issuance");
    }

    #[test]
    fn bridge_verification_activation_gates_out_of_lane_issuer_payment() {
        let (genesis, ledger, issuer_key, issuer, holder, asset_id, _) =
            vault_bridge_profiled_asset_fixture();
        let direct_mint = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
                from: issuer.clone(),
                to: holder.clone(),
                issuer: issuer.clone(),
                asset_id: asset_id.clone(),
                amount: 1,
            }),
        );
        let bridge_verification_at_10 =
            AssetExecutionCompatibility::strict().with_bridge_verification_activation_height(Some(10));
        let mut pre_activation_ledger = ledger.clone();
        let pre_activation_receipt = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut pre_activation_ledger,
            &direct_mint,
            9,
            bridge_verification_at_10,
        );
        assert!(
            pre_activation_receipt.accepted,
            "direct bridge-asset issuer payment should replay before activation: {pre_activation_receipt:?}"
        );
        let mut activation_ledger = ledger;
        let activation_receipt = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut activation_ledger,
            &direct_mint,
            10,
            bridge_verification_at_10,
        );
        assert!(!activation_receipt.accepted);
        assert_eq!(activation_receipt.code, "vault_bridge_out_of_lane_issuance");
    }

    #[test]
    fn vault_bridge_stage1_nav_mint_at_nav_rejected_for_bridge_asset() {
        let (genesis, mut ledger, issuer_key, issuer, holder, asset_id, reserve_packet_hash) =
            vault_bridge_profiled_asset_fixture();
        let nav_mint = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_MINT_AT_NAV_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::NavMintAtNav(NavMintAtNavOperation {
                issuer,
                to: holder,
                asset_id,
                amount: 1,
                epoch: 1,
                reserve_packet_hash,
                settlement_asset_id: String::new(),
                settlement_bucket_id: String::new(),
                settlement_allocation_id: String::new(),
                settlement_amount_atoms: 0,
            }),
        );
        let receipt = execute_asset_transaction(&genesis, &mut ledger, &nav_mint, 2);
        assert!(!receipt.accepted);
        assert_eq!(receipt.code, "vault_bridge_out_of_lane_issuance");
    }

    #[test]
    fn bridge_verification_activation_gates_deposit_observation_requirement() {
        let (mut pre_activation_ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(
            asset_id.clone(),
            policy_hash.clone(),
            evidence.clone(),
        );
        apply_vault_bridge_deposit_propose(&mut pre_activation_ledger, &propose, 1)
            .expect("pre-activation propose");
        let attest_without_observation = VaultBridgeDepositAttestOperation {
            attestor: "stage2-observer".to_string(),
            asset_id: asset_id.clone(),
            evidence_root: evidence_root.clone(),
            pass: true,
            observation_root: evidence_root.clone(),
            observation: None,
        };
        let bridge_verification_at_10 =
            AssetExecutionCompatibility::strict().with_bridge_verification_activation_height(Some(10));
        apply_vault_bridge_deposit_attest_with_compatibility(
            &mut pre_activation_ledger,
            &attest_without_observation,
            9,
            bridge_verification_at_10,
        )
        .expect("pre-activation attestation without observation replays");

        let (mut activation_ledger, asset_id, policy_hash, evidence, evidence_root) =
            vault_bridge_stage2_fixture(1, 6);
        let propose = vault_bridge_stage1_propose_operation(asset_id, policy_hash, evidence);
        apply_vault_bridge_deposit_propose(&mut activation_ledger, &propose, 1)
            .expect("activation propose");
        let attest_without_observation = VaultBridgeDepositAttestOperation {
            attestor: "stage2-observer".to_string(),
            asset_id: propose.asset_id,
            evidence_root,
            pass: true,
            observation_root: propose.evidence_root,
            observation: None,
        };
        let err = apply_vault_bridge_deposit_attest_with_compatibility(
            &mut activation_ledger,
            &attest_without_observation,
            10,
            bridge_verification_at_10,
        )
        .expect_err("activation requires observed EVM receipt facts");
        assert_eq!(err.0, "vault_bridge_deposit_observation_missing");
    }

    #[test]
    fn bridge_verification_activation_rejects_zero_confirmation_asset_profile() {
        let genesis = fixture_genesis("postfiat-local");
        let issuer_key = ml_dsa_65_keygen().expect("issuer keygen");
        let issuer = fixture_address(&issuer_key.public_key);
        let evidence = vault_bridge_evidence(1_000_000, "d2");
        let policy_hash = "43".repeat(48);
        let legacy_profile =
            postfiat_types::NavProofProfile::new_with_bridge_observer_min_confirmations(
                issuer.clone(),
                NAV_PROFILE_VERIFIER_MULTI_FETCH,
                format!("vault_bridge:{}", evidence.source_domain()),
                100,
                0,
                100,
                0,
                0,
                1,
                0,
                0,
                policy_hash.clone(),
                "",
                "",
                0,
                0,
            )
            .expect("legacy vault bridge profile");
        let observed_profile =
            postfiat_types::NavProofProfile::new_with_bridge_observer_min_confirmations(
                issuer.clone(),
                NAV_PROFILE_VERIFIER_MULTI_FETCH,
                format!("vault_bridge:{}", evidence.source_domain()),
                100,
                0,
                100,
                0,
                0,
                1,
                0,
                6,
                policy_hash,
                "",
                "",
                0,
                0,
            )
            .expect("observed vault bridge profile");
        let asset = AssetDefinition::new(&genesis.chain_id, issuer.clone(), "PFUSDC", 94, 6)
            .expect("vault bridge asset");
        let asset_id = asset.asset_id.clone();
        let mut initial_ledger = LedgerState::new(vec![fixture_account(
            issuer.clone(),
            10_000,
            Some(bytes_to_hex(&issuer_key.public_key)),
        )]);
        initial_ledger.asset_definitions.push(asset);
        initial_ledger
            .nav_proof_profiles
            .push(legacy_profile.clone());
        initial_ledger
            .nav_proof_profiles
            .push(observed_profile.clone());
        let register = |ledger: &LedgerState, profile_id: String| {
            signed_asset_transaction_with_minimum_fee(
                &genesis,
                ledger,
                &issuer_key,
                NAV_ASSET_REGISTER_TRANSACTION_KIND,
                1,
                AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                    issuer: issuer.clone(),
                    asset_id: asset_id.clone(),
                    reserve_operator: issuer.clone(),
                    proof_profile: profile_id,
                    valuation_unit: "USDC".to_string(),
                    redemption_account: issuer.clone(),
                }),
            )
        };
        let bridge_verification_at_10 =
            AssetExecutionCompatibility::strict().with_bridge_verification_activation_height(Some(10));

        let mut pre_activation_ledger = initial_ledger.clone();
        let pre_activation_registration =
            register(&pre_activation_ledger, legacy_profile.profile_id.clone());
        let pre_activation = execute_asset_transaction_with_replay_compatibility(
            &genesis,
            &mut pre_activation_ledger,
            &pre_activation_registration,
            9,
            bridge_verification_at_10,
        );
        assert!(
            pre_activation.accepted,
            "legacy history before activation must remain replayable: {pre_activation:?}"
        );

        let mut activation_ledger = initial_ledger.clone();
        let activation_registration =
            register(&activation_ledger, legacy_profile.profile_id);
        let activation = execute_asset_transaction_with_replay_compatibility(
            &genesis,
            &mut activation_ledger,
            &activation_registration,
            10,
            bridge_verification_at_10,
        );
        assert!(!activation.accepted);
        assert_eq!(
            activation.code,
            "vault_bridge_observer_policy_not_configured"
        );

        let migrated_registration = register(&initial_ledger, observed_profile.profile_id);
        let migrated = execute_asset_transaction_with_replay_compatibility(
            &genesis,
            &mut initial_ledger,
            &migrated_registration,
            10,
            bridge_verification_at_10,
        );
        assert!(
            migrated.accepted,
            "explicit observer confirmation policy must remain registerable: {migrated:?}"
        );
    }

    fn h94_fabricated_evidence_for_stage2_flip() -> VaultBridgeDepositEvidence {
        let pftl_recipient = "pf323cfe884291b17844024b43ac44962c468b51b4".to_string();
        let pftl_recipient_hash =
            vault_bridge_pftl_recipient_hash(&pftl_recipient).expect("recipient hash");
        let mut evidence = VaultBridgeDepositEvidence {
            source_chain_id: 42_161,
            vault_address: "0x6a700337663d7c4143e26a3a172077415d90e7d7".to_string(),
            token_address: "0xaf88d065e77c8cc2239327c5edb3a432268e5831".to_string(),
            depositor: "0x1455bd7fbfbf92a171ef36025e13959e3b0ad8c0".to_string(),
            pftl_recipient,
            pftl_recipient_hash,
            amount_atoms: 20_000_000,
            // The W6 evidence pack preserved the fake h94 block/tx/log, but not the
            // nonce needed to rederive the exact historical deposit id. Keep the
            // fabricated source-chain facts and use a validate-consistent deposit id.
            nonce: "94".repeat(32),
            route_binding: String::new(),
            deposit_id: "00".repeat(32),
            block_hash: "88a720e1028d2720694246bcc74ff1a1951b574bd5f5b39d685804734495ec06".to_string(),
            tx_hash: "906c0952e3abcfeb5ce47d62c6b48aff33a72e3a08a9f251fb4bfb0350377367".to_string(),
            log_index: 28_676,
        };
        evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("deposit id");
        evidence
    }

    #[test]
    fn h94_fabricated_block_admission_stage2_must_flip() {
        let _historical_fixture = pin_historical_fixture();
        // Stage 2 flips the Stage 1 documentation vector: a structurally valid
        // but fabricated EVM source claim cannot collect an observer-confirmed
        // receipt quorum, so it must not mint.
        let genesis = fixture_genesis("postfiat-local");
        let issuer_key = ml_dsa_65_keygen().expect("issuer keygen");
        let holder_key = ml_dsa_65_keygen().expect("holder keygen");
        let issuer = fixture_address(&issuer_key.public_key);
        let holder = fixture_address(&holder_key.public_key);
        let evidence = h94_fabricated_evidence_for_stage2_flip();
        evidence
            .validate()
            .expect("h94 evidence is structurally valid");
        let recipient = evidence.pftl_recipient.clone();
        let source_domain = evidence.source_domain();
        let policy_hash =
            "15afdae7a9e68a261daa6ea7593739b8d8d5c71b47239d2459ff20fc2dd515f7c4fc2f78748246ef0c79d53daa9134a0"
                .to_string();
        let evidence_root = vault_bridge_deposit_evidence_root(&evidence).expect("h94 evidence root");
        let mut ledger = LedgerState::new(vec![
            fixture_account(
                issuer.clone(),
                10_000,
                Some(bytes_to_hex(&issuer_key.public_key)),
            ),
            fixture_account(
                holder.clone(),
                10_000,
                Some(bytes_to_hex(&holder_key.public_key)),
            ),
            fixture_account(recipient.clone(), 10_000, None),
        ]);

        let profile_register = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_PROFILE_REGISTER_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::NavProfileRegister(NavProfileRegisterOperation {
                registrant: issuer.clone(),
                verifier_kind: NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
                source_class: format!("vault_bridge:{source_domain}"),
                max_snapshot_age_blocks: 10_000,
                challenge_window_blocks: 0,
                max_epoch_gap_blocks: 100,
                settle_deadline_blocks: 0,
                min_challenge_bond: 0,
                min_attestations: 1,
                tolerance_bp: 0,
                bridge_observer_min_confirmations: 6,
                valuation_policy_hash: policy_hash.clone(),
                vault_bridge_route_policy_hash: String::new(),
                sp1_program_vkey: String::new(),
                sp1_proof_encoding: String::new(),
                max_proof_bytes: 0,
                max_public_values_bytes: 0,
                public_values_schema: String::new(),
                source_manifest_hash: String::new(),
                valuation_unit_id: String::new(),
                max_observation_span_blocks: 0,
                allow_controlled_sources: false,
            }),
        );
        assert!(
            execute_asset_transaction(&genesis, &mut ledger, &profile_register, 1).accepted
        );
        let profile_id = ledger.nav_proof_profiles[0].profile_id.clone();

        let create_asset = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            ASSET_CREATE_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: issuer.clone(),
                code: "PFUSDC".to_string(),
                version: 94,
                precision: 6,
                display_name: "h94 pfUSDC vector".to_string(),
                max_supply: Some(100_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &create_asset, 2).accepted);
        let asset_id = ledger.asset_definitions[0].asset_id.clone();

        let register_asset = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &issuer_key,
            NAV_ASSET_REGISTER_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: issuer.clone(),
                asset_id: asset_id.clone(),
                reserve_operator: issuer.clone(),
                proof_profile: profile_id,
                valuation_unit: "SOURCE_UNIT".to_string(),
                redemption_account: issuer.clone(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &register_asset, 3).accepted);

        let attestor_register = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &holder_key,
            NAV_ATTESTOR_REGISTER_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::NavAttestorRegister(NavAttestorRegisterOperation {
                attestor: holder.clone(),
                domain: "h94.local".to_string(),
                bond: 0,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &attestor_register, 4).accepted);

        let propose = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &holder_key,
            VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::VaultBridgeDepositPropose(VaultBridgeDepositProposeOperation {
                proposer: holder.clone(),
                asset_id: asset_id.clone(),
                evidence_root: evidence_root.clone(),
                evidence: evidence.clone(),
                policy_hash: policy_hash.clone(),
                source_proof_kind: String::new(),
                source_proof_hash: String::new(),
                source_public_values_hash: String::new(),
                source_proof_bytes: Vec::new(),
                source_public_values: Vec::new(),
                expires_at_height: 1_000,
            }),
        );
        let propose_receipt = execute_asset_transaction(&genesis, &mut ledger, &propose, 5);
        assert!(
            propose_receipt.accepted,
            "current admission should accept the h94 well-formed lie before Stage 2: {propose_receipt:?}"
        );

        let attest = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &holder_key,
            VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::VaultBridgeDepositAttest(VaultBridgeDepositAttestOperation {
                attestor: holder.clone(),
                asset_id: asset_id.clone(),
                evidence_root: evidence_root.clone(),
                pass: true,
                observation_root: evidence_root.clone(),
                observation: None,
            }),
        );
        let attest_receipt = execute_asset_transaction(&genesis, &mut ledger, &attest, 6);
        assert!(!attest_receipt.accepted);
        assert_eq!(
            attest_receipt.code,
            "vault_bridge_deposit_observation_missing"
        );

        let finalize = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &holder_key,
            VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::VaultBridgeDepositFinalize(
                VaultBridgeDepositFinalizeOperation {
                    finalizer: holder.clone(),
                    asset_id: asset_id.clone(),
                    evidence_root: evidence_root.clone(),
                },
            ),
        );
        let finalize_receipt = execute_asset_transaction(&genesis, &mut ledger, &finalize, 7);
        assert!(!finalize_receipt.accepted);
        assert_eq!(
            finalize_receipt.code,
            "vault_bridge_deposit_attestation_quorum_not_met"
        );

        let claim = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &holder_key,
            VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::VaultBridgeDepositClaim(VaultBridgeDepositClaimOperation {
                claimer: holder,
                asset_id,
                evidence_root,
                policy_hash,
                route_epoch: 0,
                recipient,
                amount_atoms: evidence.amount_atoms,
            }),
        );
        let claim_receipt = execute_asset_transaction(&genesis, &mut ledger, &claim, 8);
        assert!(!claim_receipt.accepted);
        assert_eq!(claim_receipt.code, "vault_bridge_deposit_not_finalized");
    }

    #[test]
    fn rotated_route_uses_pinned_profile_for_in_flight_deposit_challenge() {
        let genesis = fixture_genesis("postfiat-local");
        let issuer = "rotation-issuer";
        let challenger = "rotation-challenger";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "pfUSDC", 1, 6)
            .expect("bridge asset");
        let mut evidence = vault_bridge_evidence(5, "71");
        evidence.route_binding = "72".repeat(32);
        evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("v2 deposit id");
        let source_domain = evidence.source_domain();
        let old_policy_hash = "31".repeat(48);
        let current_policy_hash = "32".repeat(48);
        let old_profile = NavProofProfile::new(
            issuer,
            NAV_PROFILE_VERIFIER_MULTI_FETCH,
            format!("vault_bridge:{source_domain}"),
            100,
            10,
            100,
            100,
            1,
            1,
            0,
            old_policy_hash.clone(),
            "",
            "",
            0,
            0,
        )
        .expect("old profile");
        let current_profile = NavProofProfile::new(
            issuer,
            NAV_PROFILE_VERIFIER_MULTI_FETCH,
            format!("vault_bridge:{source_domain}"),
            100,
            1,
            100,
            100,
            100,
            1,
            0,
            current_policy_hash,
            "",
            "",
            0,
            0,
        )
        .expect("current profile");
        let nav_asset = NavTrackedAsset::new(
            asset.asset_id.clone(),
            issuer,
            issuer,
            current_profile.profile_id.clone(),
            "USDC",
            issuer,
        )
        .expect("NAV asset");
        let mut ledger = LedgerState::new_with_assets(
            vec![fixture_account(challenger, ACCOUNT_RESERVE + 10, None)],
            vec![asset.clone()],
            Vec::new(),
        );
        ledger.nav_proof_profiles = postfiat_types::ledger_vec(vec![old_profile, current_profile.clone()]);
        ledger.nav_assets.push(nav_asset);
        let evidence_root =
            vault_bridge_deposit_evidence_root(&evidence).expect("deposit root");
        ledger.vault_bridge_deposits.push(
            VaultBridgeDepositRecord::new(
                asset.asset_id.clone(),
                evidence_root.clone(),
                evidence,
                old_policy_hash,
                "",
                "",
                "",
                issuer,
                1,
                100,
            )
            .expect("pinned deposit"),
        );
        let operation = VaultBridgeDepositChallengeOperation {
            challenger: challenger.to_string(),
            asset_id: asset.asset_id,
            evidence_root,
            challenge_hash: "73".repeat(48),
            bond: 1,
        };
        apply_vault_bridge_deposit_challenge(&mut ledger, &operation, 2)
            .expect("old pinned challenge policy must remain usable after rotation");
        assert_eq!(
            VAULT_BRIDGE_DEPOSIT_STATUS_CHALLENGED,
            ledger.vault_bridge_deposits[0].status
        );
        assert_eq!(ACCOUNT_RESERVE + 9, ledger.account(challenger).unwrap().balance);

        let mut missing_historical = ledger.clone();
        missing_historical.vault_bridge_deposits[0].status =
            VAULT_BRIDGE_DEPOSIT_STATUS_PENDING.to_string();
        missing_historical.vault_bridge_deposits[0].challenger.clear();
        missing_historical.vault_bridge_deposits[0].challenge_hash.clear();
        missing_historical.vault_bridge_deposits[0].challenge_bond = 0;
        missing_historical.nav_proof_profiles = postfiat_types::ledger_vec(vec![current_profile]);
        let before = missing_historical.clone();
        let error = apply_vault_bridge_deposit_challenge(&mut missing_historical, &operation, 2)
            .expect_err("unregistered current profile must fail closed");
        assert_eq!("missing_vault_bridge_pinned_profile", error.0);
        assert_eq!(before, missing_historical, "failed lookup mutated state");
    }

    #[test]
    #[ignore = "release rehearsal at height 1760"]
    fn exit_review5_issuer_payment_requires_deposit_even_before_registration() {
        let mut g = Genesis::new_with_validator_count("postfiat-wan-devnet-2", 6);
        g.consensus_v2_activation_height = Some(1);
        let series = postfiat_types::solana_source_series_id(
            &g.chain_id,
            postfiat_types::solana_exit::FAMILY,
            postfiat_types::solana_exit::BUCKET,
        );
        let mut asset = AssetDefinition::new(&g.chain_id, "issuer", "PFUSDC", 1, 6).unwrap();
        asset.asset_id = series.clone();
        let mut ledger =
            LedgerState::new_with_assets(vec![fixture_account("holder", 200, None)], vec![asset], vec![]);
        let pay = IssuedPaymentOperation {
            from: "issuer".into(),
            to: "holder".into(),
            issuer: "issuer".into(),
            amount: 1,
            asset_id: series,
        };
        let compat = AssetExecutionCompatibility::strict()
            .with_bridge_verification_activation_height(None)
            .with_governed_solana_exit(&g, &postfiat_types::GovernanceState::new(6));
        apply_issued_payment(&g, &mut ledger, &pay, 1759, compat).unwrap();
        assert_eq!(
            apply_issued_payment(&g, &mut ledger, &pay, 1760, compat)
                .unwrap_err()
                .0,
            "solana_exit_issuer_payment_disabled"
        );
    }

    #[test]
    #[ignore = "release rehearsal at height 1760"]
    fn exit_review6_unregistered_series_refuses_unmatched_destruction_at_release() {
        use postfiat_types::{solana_exit, IssuedPaymentV2Operation};
        let mut g = Genesis::new_with_validator_count("postfiat-wan-devnet-2", 6);
        g.consensus_v2_activation_height = Some(1);
        let issuer_key = ml_dsa_65_keygen().unwrap();
        let holder_key = ml_dsa_65_keygen().unwrap();
        let issuer = fixture_address(&issuer_key.public_key);
        let holder = fixture_address(&holder_key.public_key);
        // A local issuer with clawback enabled exercises even the permissioned path.
        let mut family = AssetDefinition::new(&g.chain_id, &issuer, "PFUSDC", 1, 6).unwrap();
        family.clawback_enabled = true;
        let series = AssetDefinition::new_source_series(
            &family,
            solana_exit::SERIES,
            solana_exit::BUCKET,
            "Solana pfUSDC",
        )
        .unwrap();
        let mut line = TrustLine::new(&holder, &issuer, &series.asset_id, 10, 0).unwrap();
        line.balance = 10;
        line.authorized = true;
        let ledger = LedgerState::new_with_assets(
            vec![
                fixture_account(&issuer, 1_000_000, None),
                fixture_account(&holder, 1_000_000, None),
            ],
            vec![family, series],
            vec![line],
        );
        let compat = AssetExecutionCompatibility::strict()
            .with_require_memo_activation_height(Some(1))
            .with_governed_solana_exit(&g, &postfiat_types::GovernanceState::new(6));
        let pay = IssuedPaymentV2Operation {
            from: holder.clone(),
            to: issuer.clone(),
            issuer: issuer.clone(),
            asset_id: solana_exit::SERIES.into(),
            amount: 1,
            memos: vec![],
        };
        for (key, operation) in [
            (
                &holder_key,
                AssetTransactionOperation::IssuedPayment(pay.payment()),
            ),
            (&holder_key, AssetTransactionOperation::IssuedPaymentV2(pay)),
            (
                &holder_key,
                AssetTransactionOperation::AssetBurn(AssetBurnOperation {
                    orchard_delivery: None,
                    owner: holder.clone(),
                    issuer: issuer.clone(),
                    asset_id: solana_exit::SERIES.into(),
                    amount: 1,
                }),
            ),
            (
                &issuer_key,
                AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
                    owned_inputs: Vec::new(),
                    owner: holder.clone(),
                    issuer: issuer.clone(),
                    asset_id: solana_exit::SERIES.into(),
                    amount: 1,
                    offer_ids: Vec::new(),
                    escrow_ids: Vec::new(),
                    include_bridge_hold: false,
                }),
            ),
        ] {
            let kind = operation.transaction_kind();
            let tx = signed_asset_transaction_with_minimum_fee(&g, &ledger, key, kind, 1, operation);
            let mut before_release = ledger.clone();
            let receipt = execute_asset_transaction_with_compatibility(
                &g,
                &mut before_release,
                &tx,
                1759,
                compat,
            );
            assert!(receipt.accepted, "{kind}: {}", receipt.message);
            assert_eq!(before_release.trustlines[0].balance, 9);
            for height in [1760, 1761] {
                let mut after_release = ledger.clone();
                let refusal = execute_asset_transaction_with_compatibility(
                    &g,
                    &mut after_release,
                    &tx,
                    height,
                    compat,
                );
                assert_eq!(
                    refusal.code, "solana_exit_unmatched_supply_change",
                    "{kind}: {}",
                    refusal.message
                );
                assert!(after_release == ledger, "{kind} mutated the ledger");
            }
        }
    }

    #[test]
    fn dex_grid_rejects_dust_before_lock_and_replays_identical_signed_offers_below_height() {
        let genesis = fixture_genesis("postfiat-local");
        let maker = ml_dsa_65_keygen().unwrap();
        let taker = ml_dsa_65_keygen().unwrap();
        let issuer = "pfissuer000000000000000000000000000000000";
        let asset = AssetDefinition::new(&genesis.chain_id, issuer, "USD", 1, 6).unwrap();
        let mut ledger = LedgerState::new_with_assets(vec![], vec![asset.clone()], vec![]);
        for key in [&maker, &taker] {
            let owner = fixture_address(&key.public_key);
            ledger.accounts.push(fixture_account(
                owner.clone(),
                5_000,
                Some(fixture_public(key)),
            ));
            let mut line = TrustLine::new(owner, issuer, &asset.asset_id, 5_000, 10).unwrap();
            line.balance = 1_000;
            ledger.trustlines.push(line);
        }
        let mut pair = ["PFT", asset.asset_id.as_str()];
        pair.sort();
        let [base, quote] = pair;
        let mut governance = genesis.initial_governance();
        governance
            .amendments
            .push(postfiat_types::GovernanceAmendment {
                kind: format!("dex_tick_lot_v1:{base}:{quote}:10:2"),
                value: 10,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                amendment_id: "grid".into(),
                instance_id: "instance".into(),
                proposal_id: "proposal".into(),
                certificate_id: "certificate".into(),
                proposer: "validator".into(),
                validators: vec!["validator".into()],
                quorum: 1,
                support: vec!["validator".into()],
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                votes: vec![],
                signed_authorizations: vec![],
            });
        let old = AssetExecutionCompatibility::strict();
        let governed = old.with_governance_bindings(&governance);
        let create = |key: &MlDsa65KeyPair, seq, sell: &str, gets, buy: &str, pays| {
            signed_offer_transaction(
                &genesis,
                key,
                OFFER_CREATE_TRANSACTION_KIND,
                100,
                seq,
                OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                    owner: fixture_address(&key.public_key),
                    taker_gets_asset_id: sell.into(),
                    taker_gets_amount: gets,
                    taker_pays_asset_id: buy.into(),
                    taker_pays_amount: pays,
                    expiration_height: 0,
                }),
            )
        };
        for (b, q, code) in [
            (1, 1, "offer_invalid_lot"),
            (9, 10, "offer_invalid_lot"),
            (11, 10, "offer_invalid_lot"),
            (10, 1, "offer_invalid_tick"),
            (10, 9, "offer_invalid_tick"),
            (20, 17, "offer_invalid_tick"),
        ] {
            for tx in [
                create(&maker, 1, base, b, quote, q),
                create(&maker, 1, quote, q, base, b),
            ] {
                let mut legacy = ledger.clone();
                let mut replay = ledger.clone();
                let run = |l: &mut LedgerState, h, rules: AssetExecutionRules<'_>| {
                    crate::execute_offer_transaction_with_compatibility(&genesis, l, &tx, h, rules)
                };
                let receipt = run(&mut legacy, 9, old);
                assert!(receipt.accepted, "{receipt:?}");
                assert_eq!(run(&mut replay, 9, governed), receipt);
                assert_eq!(
                    serde_json::to_vec(&legacy).unwrap(),
                    serde_json::to_vec(&replay).unwrap()
                );
                let mut rejected = ledger.clone();
                let receipt = run(&mut rejected, 10, governed);
                assert!(!receipt.accepted);
                assert_eq!(receipt.code, code);
                assert_eq!(rejected, ledger);
            }
        }
        let run = |l: &mut LedgerState, tx| {
            let receipt =
                crate::execute_offer_transaction_with_compatibility(&genesis, l, &tx, 10, governed);
            assert!(receipt.accepted, "{receipt:?}");
            receipt
        };
        run(&mut ledger, create(&maker, 1, base, 30, quote, 18));
        let bid = create(&taker, 1, quote, 16, base, 20);
        let fee = offer_fee_estimate_with_compatibility(&genesis, &ledger, &bid, 10, governed);
        assert_eq!(fee.estimated_cross_count, 1);
        assert!(!fee.will_create_residual_offer);
        let fill = run(&mut ledger, bid).offer_fills.remove(0);
        assert_eq!((fill.maker_sends_amount, fill.taker_sends_amount), (20, 12));
        assert_eq!(ledger.offers.book(base, quote, 10).collect::<Vec<_>>(), [0]);
        assert_eq!(ledger.offers[0].taker_gets_amount_remaining, 10);
        let result = run(&mut ledger, create(&taker, 2, quote, 16, base, 20));
        assert_eq!(result.code, "partially_filled");
        assert_eq!(ledger.offers.book(base, quote, 10).count(), 0);
        assert_eq!(ledger.offers.book(quote, base, 10).collect::<Vec<_>>(), [1]);
        assert_eq!(
            (
                ledger.offers[1].taker_gets_amount_remaining,
                ledger.offers[1].taker_pays_amount_remaining
            ),
            (8, 10)
        );
        assert_offer_conservation(&genesis, &ledger, &asset.asset_id, 2_000, 9_700);
    }

    #[test]
    fn dex_grid_excludes_128_legacy_dust_quotes_before_window_and_refunds_sub_lot_residual() {
        let mut quotes = vec![(1, 1); 128];
        quotes.push((10, 20));
        let (ledger, mut bid) = offer_planner_fixture(&quotes, 10);
        bid.taker_gets_amount = 20;
        let mut pair = [
            bid.taker_gets_asset_id.as_str(),
            bid.taker_pays_asset_id.as_str(),
        ];
        pair.sort();
        let kind = format!("dex_tick_lot_v1:{}:{}:10:2", pair[0], pair[1]);
        let grid = postfiat_types::DexGrid::parse(&kind).unwrap().2;
        let rules = DexMatchRules {
            grid: Some(grid),
            ..Default::default()
        };
        let (plan, _) = plan_offer_matches(&ledger, &bid, 10, false, rules).unwrap();
        assert_eq!(plan.fills.len(), 1);
        assert_eq!(plan.fills[0].maker_offer_index, 0);
        let (mut ledger, mut ask) = offer_planner_fixture(&[(20, 10)], 20);
        // Sell two base lots for 12 quote each. A bid pays 20 for the first
        // lot, leaving only four quote atoms of target, below one signed lot.
        if ask.taker_gets_asset_id > ask.taker_pays_asset_id {
            std::mem::swap(&mut ask.taker_gets_asset_id, &mut ask.taker_pays_asset_id);
            let maker = &mut ledger.offers[0];
            std::mem::swap(
                &mut maker.taker_gets_asset_id,
                &mut maker.taker_pays_asset_id,
            );
        }
        ask.taker_pays_amount = 24;
        let (plan, _) = plan_offer_matches(&ledger, &ask, 10, false, rules).unwrap();
        assert_eq!(plan.fills[0].taker_sends_amount, 10);
        assert_eq!(plan.taker_sell_refund, 10);
        assert!(!offer_create_has_residual(&plan));
    }

    #[test]
    fn fee_schedule_v1_sp1_cutover_rejects_before_signature_and_burns_exact_floor() {
        let _pin = pin_historical_fixture();
        let f = ar07_reserve_fixture();
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(5));
        let sign = |fee| {
            signed_asset_transaction(
                &f.genesis,
                &f.operator_key,
                NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
                fee,
                f.ledger.account(&f.operator).unwrap().sequence + 1,
                AssetTransactionOperation::NavReserveSubmit(f.operation.clone()),
            )
        };
        let run = |tx, height| {
            crate::execute_asset_transaction_with_compatibility(
                &f.genesis,
                &mut f.ledger.clone(),
                tx,
                height,
                rules,
            )
        };
        let legacy = sign(37);
        assert_eq!(
            crate::minimum_asset_transaction_fee_for_ledger_with_compatibility(
                &f.ledger, &legacy, 4, rules
            ),
            37
        );
        assert_eq!(run(&legacy, 4).minimum_fee, 37);
        let mut cheap = sign(35_058);
        cheap.signature_hex = "00".repeat(cheap.signature_hex.len() / 2);
        crate::verification::CALLS.set(0);
        let rejected = run(&cheap, 5);
        assert_eq!(crate::verification::CALLS.get(), 0);
        assert_eq!(rejected.code, "fee_too_low", "{rejected:?}");
        assert_eq!(rejected.minimum_fee, 35_059);
        assert_eq!(rejected.fee_burned, 0);
        let accepted = run(&sign(35_059), 5);
        assert!(accepted.accepted, "{accepted:?}");
        assert_eq!(
            (accepted.fee_charged, accepted.fee_burned),
            (35_059, 35_059)
        );
    }

    #[test]
    fn fee_schedule_v1_tec_invalid_proof_requires_exact_signed_proof_and_consumes_sequence_once() {
        let _pin = pin_historical_fixture();
        let f = ar07_reserve_fixture();
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(5));
        let sequence = f.ledger.account(&f.operator).unwrap().sequence + 1;
        let sign = |op| {
            signed_asset_transaction(
                &f.genesis,
                &f.operator_key,
                NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
                40_000,
                sequence,
                AssetTransactionOperation::NavReserveSubmit(op),
            )
        };
        let mut altered = sign(f.operation.clone());
        let AssetTransactionOperation::NavReserveSubmit(op) = &mut altered.unsigned.operation else {
            unreachable!()
        };
        op.sp1_proof_bytes[8] ^= 1;
        let authorized = sign(op.clone());
        let mut ledger = f.ledger.clone();
        let run = |state: &mut LedgerState, tx: &SignedAssetTransaction| {
            let rejected =
                crate::execute_asset_transaction_with_compatibility(&f.genesis, state, tx, 5, rules);
            assert!(!rejected.accepted);
            crate::claim_rejected_asset_transaction_fee(&f.genesis, state, tx, rejected, 5, rules)
        };
        assert_eq!(run(&mut ledger, &altered).fee_burned, 0);
        assert_eq!(ledger, f.ledger);
        let receipt = run(&mut ledger, &authorized);
        assert_eq!(receipt.code, "tec_invalid_proof", "{receipt:?}");
        assert_eq!((receipt.fee_charged, receipt.fee_burned), (40_000, 40_000));
        let mut expected = f.ledger.clone();
        let payer = expected.account_mut(&f.operator).unwrap();
        payer.balance -= 40_000;
        payer.sequence = sequence;
        assert_eq!(ledger, expected);
        assert_eq!(run(&mut ledger, &authorized).fee_burned, 0);
        assert_eq!(ledger, expected);
    }

    #[test]
    fn fee_schedule_v1_transfer_reprices_against_pre_transaction_state() {
        let _pin = pin_historical_fixture();
        let g = Genesis::new("fee-schedule");
        let key = ml_dsa_65_keygen_from_seed(&[9; 32]);
        let payee = fixture_address(&ml_dsa_65_keygen_from_seed(&[10; 32]).public_key);
        let mut ledger = LedgerState::new(vec![fixture_account(
            fixture_address(&key.public_key),
            1_000_000,
            Some(fixture_public(&key)),
        )]);
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(8));
        let tx = signed_transfer(&g, &key, payee.clone(), 1_000, 100, 1);
        let legacy = crate::execute_transfer_with_compatibility(&g, &mut ledger.clone(), &tx, 7, rules);
        assert_eq!(
            legacy.minimum_fee,
            crate::minimum_transfer_fee_for_ledger(&ledger, &tx)
        );
        let first = crate::execute_transfer_with_compatibility(&g, &mut ledger, &tx, 8, rules);
        assert!(first.accepted, "{first:?}");
        let second = signed_transfer(&g, &key, payee, 1_000, 100, 2);
        let next = crate::execute_transfer_with_compatibility(&g, &mut ledger, &second, 8, rules);
        assert!(next.accepted, "{next:?}");
        assert_eq!(first.minimum_fee, next.minimum_fee + 11);
    }

    #[test]
    fn fee_schedule_v1_nft_mint_and_offer_work_before_authentication() {
        let _pin = pin_historical_fixture();
        let mut genesis = Genesis::new("fee-nft");
        genesis.fee_schedule_v1_activation_height = Some(8);
        let key = ml_dsa_65_keygen_from_seed(&[19; 32]);
        let owner = fixture_address(&key.public_key);
        let ledger = LedgerState::new(vec![fixture_account(
            owner.clone(),
            1_000_000,
            Some(fixture_public(&key)),
        )]);
        let run = |tx, h| {
            crate::execute_nft_transaction_with_compatibility(
                &genesis,
                &mut ledger.clone(),
                tx,
                h,
                crate::AssetExecutionCompatibility::strict(),
            )
        };
        let mint = signed_nft_transaction(
            &genesis,
            &key,
            postfiat_types::NFT_MINT_TRANSACTION_KIND,
            100,
            1,
            nft_mint_operation(owner.clone(), owner, 1, NFT_FLAG_TRANSFERABLE),
        );
        assert_eq!(
            run(&mint, 7).minimum_fee,
            crate::minimum_nft_transaction_fee_for_ledger(&ledger, &mint)
        );
        let receipt = run(&mint, 8);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(
            receipt.minimum_fee,
            54 + (serde_json::to_vec(&mint).unwrap().len() as u64).div_ceil(512)
        );
        let accept = signed_nft_transaction(
            &genesis,
            &key,
            "nft_offer",
            30,
            1,
            NftTransactionOperation::NftOffer(postfiat_types::NftOfferOperation {
                nft_id: "11".repeat(48),
                action: postfiat_types::NftOfferAction::Accept {
                    id: "22".repeat(48),
                },
            }),
        );
        crate::verification::CALLS.set(0);
        let rejected = run(&accept, 8);
        assert_eq!(rejected.code, "fee_too_low", "{rejected:?}");
        assert_eq!(crate::verification::CALLS.get(), 0);
        assert_eq!(
            rejected.minimum_fee,
            20 + (serde_json::to_vec(&accept).unwrap().len() as u64).div_ceil(512)
        );
    }

    #[test]
    fn fee_schedule_v1_reserve_checks_terms_before_proof_and_meters_only_the_fee_due() {
        let mut f = ar07_reserve_fixture();
        let payer = f.ledger.account_mut(&f.operator).unwrap();
        let mismatch = if let Some(auth) = &mut payer.root_authority {
            auth.spending.used = 3;
            auth.spending.limit = Some(40_003);
            // The qualified proof is bound to the historical genesis.
            "nav_reserve_genesis_mismatch"
        } else {
            payer.public_key_hex = None;
            "nav_reserve_source_root_mismatch"
        };
        let sequence = payer.sequence + 1;
        let sign = |op| signed_asset_transaction(
            &f.genesis, &f.operator_key, NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            40_000, sequence, AssetTransactionOperation::NavReserveSubmit(op),
        );
        let mut price = ar07_supply_nav_context_operation(&f);
        price.nav_per_unit -= 1;
        let mut context = ar07_supply_nav_context_operation(&f);
        context.source_root = "11".repeat(48);
        let mut invalid = ar07_supply_nav_context_operation(&f);
        let mut values = postfiat_types::NavReservePublicValuesV1::decode(&invalid.sp1_public_values).unwrap();
        values.pftl_genesis_hash = genesis_hash(&f.genesis);
        values.nav_asset_id.clone_from(&invalid.asset_id);
        values.proof_profile_id.clone_from(&invalid.proof_profile);
        invalid.sp1_public_values = values.encode().unwrap();
        invalid.sp1_proof_bytes[8] ^= 1;
        let (price, context, invalid) = (sign(price), sign(context), sign(invalid));
        for claims in [None, Some(1)] {
            let rules = fee_claim_rules(claims).with_fee_schedule_v1_activation_height(Some(5));
            let mut ledger = f.ledger.clone();
            crate::SP1_VERIFY_CALLS.set(0);
            for (tx, code) in [(&price, "nav_reserve_nav_floor_mismatch"), (&context, mismatch)] {
                let skipped = asset_in_block(&f.genesis, &mut ledger, tx, 5, rules);
                assert_eq!(skipped.code, code);
                assert_eq!((skipped.fee_charged, skipped.fee_burned), (0, 0));
                assert_eq!(skipped.minimum_fee, 0);
                assert_eq!(crate::SP1_VERIFY_CALLS.get(), 0);
                assert_eq!(ledger, f.ledger);
            }
            if !root_fixture_enabled() {
                let stale = sign(f.operation.clone());
                let skipped = asset_in_block(&f.genesis, &mut ledger, &stale, 10_005, rules);
                assert_eq!(skipped.code, "nav_reserve_observation_stale");
                assert_eq!((skipped.fee_burned, crate::SP1_VERIFY_CALLS.get()), (0, 0));
                assert_eq!(ledger, f.ledger);
            }
            let receipt = asset_in_block(&f.genesis, &mut ledger, &invalid, 5, rules);
            assert_eq!(receipt.code, "tec_invalid_proof");
            assert_eq!((receipt.fee_charged, receipt.fee_burned), (40_000, 40_000));
            let mut expected = f.ledger.clone();
            let payer = expected.account_mut(&f.operator).unwrap();
            payer.balance -= invalid.unsigned.fee;
            payer.sequence = sequence;
            if let Some(auth) = &mut payer.root_authority {
                auth.spending.used += u128::from(invalid.unsigned.fee);
                let actual = ledger.account(&f.operator).unwrap().root_authority.as_ref().unwrap();
                assert_eq!(actual.spending, auth.spending);
            }
            assert_eq!(ledger, expected);
            let replay = asset_in_block(&f.genesis, &mut ledger, &invalid, 5, rules);
            assert_eq!(replay.fee_burned, 0);
            assert_eq!(crate::SP1_VERIFY_CALLS.get(), 1);
            assert_eq!(ledger, expected);
        }
    }
