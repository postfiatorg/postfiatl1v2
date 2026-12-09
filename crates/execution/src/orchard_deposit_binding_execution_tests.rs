    fn orchard_binding_signed_transfer(
        genesis: &Genesis,
        key_pair: &MlDsa65KeyPair,
        to: &str,
        sequence: u64,
        binding: Option<String>,
    ) -> SignedTransfer {
        let mut transfer = signed_transfer(genesis, key_pair, to.to_string(), 40, 1, sequence);
        for _ in 0..8 {
            transfer.unsigned.orchard_deposit_binding = binding.clone();
            let signature = fixture_sign(key_pair, &transfer.unsigned.signing_bytes())
                .expect("sign bound transfer");
            transfer.signature_hex = bytes_to_hex(&signature);
            let minimum_fee = minimum_transfer_fee(&transfer)
                .saturating_add(TRANSFER_ACCOUNT_CREATION_FEE);
            if transfer.unsigned.fee >= minimum_fee {
                return transfer;
            }
            transfer.unsigned.fee = minimum_fee;
        }
        panic!("bound transfer fee did not converge");
    }

    /// The binding is part of the signature, is only valid on the burn-sink
    /// funding transfer, and an unbound transfer executes exactly as before.
    #[test]
    fn transfer_orchard_deposit_binding_is_signed_and_sink_only() {
        let genesis = fixture_genesis("postfiat-local");
        let key = ml_dsa_65_keygen().expect("sender keygen");
        let sender = fixture_address(&key.public_key);
        let recipient = fixture_address(&ml_dsa_65_keygen().expect("recipient keygen").public_key);
        let ledger = LedgerState::new(vec![
            fixture_account(sender.clone(), 100_000, Some(bytes_to_hex(&key.public_key))),
            fixture_account(FEE_COLLECTOR_ADDRESS.to_string(), ACCOUNT_RESERVE, None),
        ]);
        let binding = "5a".repeat(48);

        let plain = orchard_binding_signed_transfer(&genesis, &key, &recipient, 1, None);
        assert!(!serde_json::to_string(&plain)
            .expect("serialize plain transfer")
            .contains("orchard_deposit_binding"));
        let receipt = execute_transfer(&genesis, &mut ledger.clone(), &plain);
        assert!(receipt.accepted, "{receipt:?}");

        let stray =
            orchard_binding_signed_transfer(&genesis, &key, &recipient, 1, Some(binding.clone()));
        let mut stray_ledger = ledger.clone();
        let receipt = execute_transfer(&genesis, &mut stray_ledger, &stray);
        assert_eq!(receipt.code, "orchard_deposit_binding_unexpected", "{receipt:?}");
        assert_eq!(stray_ledger, ledger);

        let funding = orchard_binding_signed_transfer(
            &genesis,
            &key,
            FEE_COLLECTOR_ADDRESS,
            1,
            Some(binding.clone()),
        );
        let receipt = execute_transfer(&genesis, &mut ledger.clone(), &funding);
        assert!(receipt.accepted, "{receipt:?}");
        assert_ne!(
            transfer_tx_id(&funding),
            transfer_tx_id(&orchard_binding_signed_transfer(
                &genesis,
                &key,
                FEE_COLLECTOR_ADDRESS,
                1,
                None
            ))
        );

        // Re-pointing or stripping the signed binding breaks the signature.
        for swapped in [Some("6b".repeat(48)), None] {
            let mut forged = funding.clone();
            forged.unsigned.orchard_deposit_binding = swapped;
            let mut forged_ledger = ledger.clone();
            let receipt = execute_transfer(&genesis, &mut forged_ledger, &forged);
            assert!(!receipt.accepted, "{receipt:?}");
            assert_eq!(forged_ledger, ledger);
        }
    }

    /// Delivery rules for an ingress burn on a chain without root accounts:
    /// refused while the gate is unset (legacy), honoured once it is scheduled.
    #[test]
    fn ingress_burn_orchard_delivery_follows_orchard_deposit_binding_gate() {
        let legacy = fixture_genesis("postfiat-local");
        assert_eq!(legacy.root_account_hash, None);
        assert_eq!(legacy.orchard_deposit_binding_v1_activation_height, None);
        let mut scheduled = legacy.clone();
        scheduled.orchard_deposit_binding_v1_activation_height = Some(5);
        let key = ml_dsa_65_keygen().expect("owner keygen");
        let owner = fixture_address(&key.public_key);
        let ledger = LedgerState::new(vec![fixture_account(
            owner.clone(),
            100_000,
            Some(bytes_to_hex(&key.public_key)),
        )]);
        let delivery = "7c".repeat(48);
        let burn = |genesis: &Genesis, orchard_delivery: Option<String>| {
            signed_asset_transaction_with_minimum_fee(
                genesis,
                &ledger,
                &key,
                ASSET_BURN_TRANSACTION_KIND,
                1,
                AssetTransactionOperation::AssetBurn(AssetBurnOperation {
                    orchard_delivery,
                    owner: owner.clone(),
                    issuer: owner.clone(),
                    asset_id: "ab".repeat(ISSUED_ASSET_ID_HEX_LEN / 2),
                    amount: 1,
                }),
            )
        };
        let ingress = |genesis: &Genesis,
                       compatibility: AssetExecutionCompatibility,
                       transaction: &SignedAssetTransaction,
                       expected: Option<&str>| {
            execute_asset_orchard_ingress_burn_with_delivery(
                genesis,
                &mut ledger.clone(),
                transaction,
                3,
                compatibility,
                expected,
            )
            .code
        };
        let strict = AssetExecutionCompatibility::strict();
        const MISMATCH: &str = "orchard_delivery_mismatch";

        // Legacy: a signed delivery is refused and a plain burn is not.
        let bound = burn(&legacy, Some(delivery.clone()));
        let plain = burn(&legacy, None);
        assert_eq!(ingress(&legacy, strict, &bound, Some(&delivery)), MISMATCH);
        assert_ne!(ingress(&legacy, strict, &plain, None), MISMATCH);

        // Scheduled through genesis or governance: the signed delivery is honoured.
        let governed = strict.with_orchard_deposit_binding_v1_activation_height(Some(5));
        for (genesis, compatibility) in [(&scheduled, strict), (&legacy, governed)] {
            let bound = burn(genesis, Some(delivery.clone()));
            let plain = burn(genesis, None);
            assert_ne!(ingress(genesis, compatibility, &bound, Some(&delivery)), MISMATCH);
            // A plain burn cannot stand in where a delivery is required, a burn
            // signed for another note is refused, and a bound burn is never an
            // ordinary burn.
            assert_eq!(ingress(genesis, compatibility, &plain, Some(&delivery)), MISMATCH);
            let other = "8d".repeat(48);
            assert_eq!(ingress(genesis, compatibility, &bound, Some(&other)), MISMATCH);
            assert_eq!(ingress(genesis, compatibility, &bound, None), MISMATCH);
            assert_eq!(
                execute_asset_transaction_with_compatibility(
                    genesis,
                    &mut ledger.clone(),
                    &bound,
                    3,
                    compatibility
                )
                .code,
                MISMATCH
            );
        }
    }
