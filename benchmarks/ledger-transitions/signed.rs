// Test-only deterministic identities. Neither the private keys nor the ledger leave this process.
use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, ml_dsa_65_keygen_from_seed,
    ml_dsa_65_sign_with_context_seed, ML_DSA_65_ALGORITHM,
};
use postfiat_execution::{execute_asset_transaction, genesis_hash, measure_validation_ns};
use postfiat_types::{
    Account, AssetDefinition, AssetTransactionOperation, Genesis, IssuedPaymentOperation,
    LedgerState, SignedAssetTransaction, TrustLine, UnsignedAssetTransaction, ADDRESS_NAMESPACE,
    ISSUED_PAYMENT_TRANSACTION_KIND,
};
fn main() {
    let g = Genesis::new("postfiat-local");
    let key = ml_dsa_65_keygen_from_seed(&[1; 32]);
    let from = address_from_public_key(&key.public_key);
    let to = address_from_public_key(&ml_dsa_65_keygen_from_seed(&[2; 32]).public_key);
    let issuer = address_from_public_key(&ml_dsa_65_keygen_from_seed(&[3; 32]).public_key);
    let asset = AssetDefinition::new(&g.chain_id, &issuer, "USD", 1, 6).unwrap();
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: g.chain_id.clone(),
        genesis_hash: genesis_hash(&g),
        protocol_version: g.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: ISSUED_PAYMENT_TRANSACTION_KIND.into(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.into(),
        source: from.clone(),
        fee: 100000,
        sequence: 1,
        operation: AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: from.clone(),
            to: to.clone(),
            issuer: issuer.clone(),
            asset_id: asset.asset_id.clone(),
            amount: 7,
        }),
    };
    let signature = ml_dsa_65_sign_with_context_seed(
        &key.private_key,
        &unsigned.signing_bytes(),
        postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
        &[4; 32],
    )
    .unwrap();
    let tx = SignedAssetTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.into(),
        public_key_hex: bytes_to_hex(&key.public_key),
        signature_hex: bytes_to_hex(&signature),
    };
    println!("rows,iteration,total_ns,asset_ns,nav_ns");
    for n in [100, 1000, 10000, 50000] {
        let mut parent = LedgerState::new(vec![
            Account::new(from.clone(), 10000000, Some(tx.public_key_hex.clone())),
            Account::new(to.clone(), 10000000, None),
            Account::new(issuer.clone(), 10000000, None),
        ]);
        parent.asset_definitions.push(asset.clone());
        for i in 0..n {
            let account = match i {
                0 => from.clone(),
                1 => to.clone(),
                _ => format!("pf{i:040x}"),
            };
            if i >= 2 {
                parent
                    .accounts
                    .push(Account::new(account.clone(), 1000, None));
            }
            let mut line = TrustLine::new(account, &issuer, &asset.asset_id, 1000, 0).unwrap();
            line.authorized = true;
            line.balance = if i == 1 { 98 } else { 100 };
            parent.trustlines.push(line);
        }
        parent.validate_asset_state(&g.chain_id).unwrap();
        parent.validate_nav_state(&g.chain_id).unwrap();
        for i in 0..=20 {
            let mut ledger = parent.clone();
            measure_validation_ns();
            let start = std::time::Instant::now();
            let receipt = execute_asset_transaction(&g, &mut ledger, &tx, 1);
            let total = start.elapsed().as_nanos();
            let [asset_ns, nav_ns] = measure_validation_ns();
            assert!(receipt.accepted, "{receipt:?}");
            assert!(asset_ns > 0 && nav_ns > 0 && asset_ns + nav_ns <= total);
            assert_eq!(
                (ledger.trustlines[0].balance, ledger.trustlines[1].balance),
                (93, 105)
            );
            assert_eq!(ledger.account(&from).unwrap().sequence, 1);
            if i > 0 {
                println!("{n},{i},{total},{asset_ns},{nav_ns}");
            }
        }
    }
}
