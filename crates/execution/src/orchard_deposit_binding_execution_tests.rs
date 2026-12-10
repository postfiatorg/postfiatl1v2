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

    /// The binding is part of the signature, a bound transfer never executes on
    /// its own (not even to the burn sink), only the atomic Orchard deposit
    /// funding entry point accepts it, and an unbound transfer executes exactly
    /// as before.
    #[test]
    fn transfer_orchard_deposit_binding_is_signed_and_rejected_standalone() {
        // Written for a chain without root accounts, also in the root-account fixture run.
        let _historical_fixture = crate::tests::pin_historical_fixture();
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
        // Standalone, a proposer could burn the victim's funds without creating
        // the signed note: every ordinary transfer path refuses it untouched,
        // and no rejected-transaction fee is claimed from the signer.
        let compatibility = AssetExecutionCompatibility::strict();
        let schemes = AllowedSchemes::default();
        let standalone: [&dyn Fn(&mut LedgerState) -> Receipt; 3] = [
            &|ledger| execute_transfer(&genesis, ledger, &funding),
            &|ledger| execute_transfer_with_allowed_schemes(&genesis, ledger, &funding, &schemes),
            &|ledger| execute_transfer_with_compatibility(&genesis, ledger, &funding, 3, compatibility),
        ];
        for execute in standalone {
            let mut standalone_ledger = ledger.clone();
            let receipt = execute(&mut standalone_ledger);
            assert_eq!(receipt.code, "orchard_deposit_binding_unexpected", "{receipt:?}");
            assert_eq!(standalone_ledger, ledger);
            let claimed = claim_rejected_transfer_fee(
                &genesis,
                &mut standalone_ledger,
                &funding,
                receipt.clone(),
                3,
                compatibility,
            );
            assert_eq!(claimed, receipt);
            assert_eq!(standalone_ledger, ledger);
        }

        // Atomic Orchard deposit application executes it through the dedicated
        // funding entry point, which still refuses a bound non-sink transfer.
        let mut funded_ledger = ledger.clone();
        let receipt = execute_orchard_deposit_funding_transfer(&genesis, &mut funded_ledger, &funding);
        assert!(receipt.accepted, "{receipt:?}");
        assert_ne!(funded_ledger, ledger);
        let mut stray_ledger = ledger.clone();
        let receipt = execute_orchard_deposit_funding_transfer(&genesis, &mut stray_ledger, &stray);
        assert_eq!(receipt.code, "orchard_deposit_binding_unexpected", "{receipt:?}");
        assert_eq!(stray_ledger, ledger);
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
            let receipt =
                execute_orchard_deposit_funding_transfer(&genesis, &mut forged_ledger, &forged);
            assert!(!receipt.accepted, "{receipt:?}");
            assert_eq!(forged_ledger, ledger);
        }
    }

    /// Delivery rules for an ingress burn on a chain without root accounts:
    /// refused while the gate is unset and at every height below a scheduled
    /// one (legacy), honoured from the activation height.
    #[test]
    fn ingress_burn_orchard_delivery_follows_orchard_deposit_binding_gate() {
        // Written for a chain without root accounts, also in the root-account fixture run.
        let _historical_fixture = crate::tests::pin_historical_fixture();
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
        let ingress_at = |genesis: &Genesis,
                          compatibility: AssetExecutionCompatibility,
                          transaction: &SignedAssetTransaction,
                          expected: Option<&str>,
                          block_height: u64| {
            execute_asset_orchard_ingress_burn_with_delivery(
                genesis,
                &mut ledger.clone(),
                transaction,
                block_height,
                compatibility,
                expected,
            )
            .code
        };
        let ingress = |genesis: &Genesis,
                       compatibility: AssetExecutionCompatibility,
                       transaction: &SignedAssetTransaction,
                       expected: Option<&str>| {
            ingress_at(genesis, compatibility, transaction, expected, 5)
        };
        let strict = AssetExecutionCompatibility::strict();
        const MISMATCH: &str = "orchard_delivery_mismatch";

        // Legacy: a signed delivery is refused and a plain burn is not.
        let bound = burn(&legacy, Some(delivery.clone()));
        let plain = burn(&legacy, None);
        assert_eq!(ingress(&legacy, strict, &bound, Some(&delivery)), MISMATCH);
        assert_ne!(ingress(&legacy, strict, &plain, None), MISMATCH);

        // Activated through genesis or governance: the signed delivery is honoured
        // from the height, and refused one block earlier as on a legacy validator.
        let governed = strict.with_orchard_deposit_binding_v1_activation_height(Some(5));
        for (genesis, compatibility) in [(&scheduled, strict), (&legacy, governed)] {
            let bound = burn(genesis, Some(delivery.clone()));
            let plain = burn(genesis, None);
            assert_eq!(ingress_at(genesis, compatibility, &bound, Some(&delivery), 4), MISMATCH);
            assert_eq!(
                ingress_at(genesis, compatibility, &plain, None, 4),
                ingress_at(&legacy, strict, &burn(&legacy, None), None, 4)
            );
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
                    5,
                    compatibility
                )
                .code,
                MISMATCH
            );
        }
    }
