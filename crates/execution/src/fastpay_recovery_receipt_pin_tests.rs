// Receipts of FastPay orders confirmed by ordered recovery, pinned byte for
// byte. Included inside `recovery_v2`.
mod receipt_pins {
    use super::*;

    const ISSUED: &str = "recovery-pin-issued";
    const FEE_OBJECT: &str = "recovery-pin-fee";
    const MIXED: &str = r#"{"tx_id":"","accepted":false,"code":"fastpay_recovery_decision_rejected","message":"FastPay recovery decision rejected: MixedAssets","fee_charged":0,"fee_burned":0,"minimum_fee":0,"account_reserve":0,"state_expansion_fee":0}"#;
    const ISSUED_ONLY: &str = r#"{"tx_id":"","accepted":true,"code":"fastpay_recovery_confirmed","message":"FastPay recovery confirmed certified payment","fee_charged":0,"fee_burned":0,"minimum_fee":0,"account_reserve":0,"state_expansion_fee":0}"#;

    fn object(net: &Net, id: &str, asset: &str, value: u64) -> postfiat_types::OwnedObject {
        postfiat_types::OwnedObject {
            owner_address: None,
            id: id.to_string(),
            version: 1,
            owner_pubkey_hex: net.alice.1.clone(),
            value,
            asset: asset.to_string(),
        }
    }

    fn input(id: &str) -> postfiat_types::OwnedObjectRef {
        postfiat_types::OwnedObjectRef {
            id: id.to_string(),
            version: 1,
        }
    }

    /// Reveals at 111 and decides at 120 the transfer `order`, signed by Alice.
    /// Returns the decision receipt encoded with its transaction id cleared:
    /// the id hashes hedged ML-DSA signatures, so it is checked, not pinned.
    fn decide_transfer(
        net: &Net,
        ledger: &mut LedgerState,
        order: &postfiat_types::OwnedTransferOrderV3,
    ) -> String {
        let revealed = run(
            ledger,
            &reveal_tx(&net.certificate(order, 0..5)),
            111,
            post(),
        );
        assert!(revealed.accepted, "{revealed:?}");
        let decision = decision_tx(&net.signed(order, &net.alice.0), 120, Vec::new());
        let mut receipt = run(ledger, &decision, 120, post());
        assert_eq!(receipt.tx_id, bytes_to_hex(&decision.tx_id().unwrap().0));
        receipt.tx_id.clear();
        serde_json::to_string(&receipt).unwrap()
    }

    /// An issued-asset transfer (first output issued) paying `fee`, from a
    /// native input when the fee is not zero.
    fn issued_order(
        net: &Net,
        ledger: &mut LedgerState,
        fee: u64,
    ) -> postfiat_types::OwnedTransferOrderV3 {
        ledger.owned_objects.push(object(net, ISSUED, "WRP", 100));
        let mut order = net.order(&net.bob, 2, 100, 110, 120);
        order.inputs = vec![input(ISSUED)];
        if fee > 0 {
            ledger
                .owned_objects
                .push(object(net, FEE_OBJECT, "PFT", fee));
            order.inputs.push(input(FEE_OBJECT));
        }
        order.outputs = vec![
            postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: net.bob.clone(),
                value: 80,
                asset: "WRP".to_string(),
            },
            postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: net.alice.1.clone(),
                value: 20,
                asset: "WRP".to_string(),
            },
        ];
        order.fee = fee;
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        order
    }

    /// Issued-asset transfers on a ledger without root-key owners: with fee
    /// 1027 from a native input, and with fee 0 from the issued input alone.
    #[test]
    fn recovery_issued_transfer_receipts_without_root_key_are_pinned() {
        for (fee, pinned) in [(1027, MIXED), (0, ISSUED_ONLY)] {
            let net = net(6);
            let mut ledger = net.ledger.clone();
            let order = issued_order(&net, &mut ledger, fee);
            assert_eq!(
                decide_transfer(&net, &mut ledger, &order),
                pinned,
                "fee {fee}"
            );
        }
    }
}
