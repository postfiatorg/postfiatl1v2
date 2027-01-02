//! Same deterministic pre-switch payment and SBK1 state root on public main.
#![cfg(all(feature = "new-devnet-accounts", feature = "keyed-ledger"))]
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_execution::{
    execute_transfer_with_compatibility, genesis_hash, AssetExecutionCompatibility,
};
use postfiat_types::{root_accounts::*, *};
use sha2::{Digest, Sha256};

#[test]
fn unchanged_payment_and_ledger() {
    let mut g = Genesis::new("demo");
    g.root_account_hash = Some(ChainHash::Sha3_384);
    let key = signature::keygen_from_seed(EVERYDAY, &[5; 32]).unwrap();
    let owner = RootAddress::derive(ChainHash::Sha3_384, &[17; 64]).to_string();
    let to = RootAddress([3; 32]).to_string();
    let public = bytes_to_hex(&key.public_key);
    let mut a = Account::new(&owner, 10000, Some(public.clone()));
    a.root_authority = Some(RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        free_edit: true,
        protection_fees: 0,
        root_public_key_hex: "11".repeat(64),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
        epochs: vec![EverydayEpoch {
            rotated_root: None,
            epoch: 1,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: public.clone(),
            guard: false,
            active_from_height: 1,
            superseded_at_height: None,
        }],
    });
    let mut ledger = LedgerState::new(vec![a, Account::new(&to, 10000, None)]);
    ledger.everyday_key_owners = Some(
        [(
            everyday_key_fingerprint(&key.public_key),
            KeyAppointment {
                owner: owner.clone(),
                epoch: 1,
            },
        )]
        .into_iter()
        .collect(),
    );
    let unsigned = UnsignedTransfer {
        everyday_intent: Some(EverydayIntent::default()),
        chain_id: g.chain_id.clone(),
        genesis_hash: genesis_hash(&g),
        protocol_version: g.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: owner,
        to,
        amount: 1000,
        fee: 40,
        sequence: 1,
        orchard_deposit_binding: None,
    };
    let sig = signature::sign_with_seed(
        EVERYDAY,
        &key.private_key,
        &everyday_context(1),
        &unsigned.signing_bytes(),
        &[0; 32],
    )
    .unwrap();
    let t = SignedTransfer {
        unsigned,
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: public,
        signature_hex: bytes_to_hex(&sig),
    };
    let r = execute_transfer_with_compatibility(
        &g,
        &mut ledger,
        &t,
        90,
        AssetExecutionCompatibility::strict().with_fee_schedule_v1_activation_height(Some(1)),
    );
    assert!(r.accepted, "{}", r.code);
    let bytes = serde_json::to_vec(&(t, r, &ledger)).unwrap();
    let root = postfiat_state_engine::bare_root(keyed_ledger::entries(&ledger).unwrap()).unwrap();
    // acb8932a9, the signed payment, receipt and entire serialized ledger.
    assert_eq!(
        bytes_to_hex(&Sha256::digest(&bytes)),
        "a9ed027711deee6734fffcaf42b3c76a042dcdb6629a7265bb859ac805df00d6"
    );
    assert_eq!(bytes_to_hex(&root), "034beb13b89d2d822607c5055b5d3e8b161ab3672f0b45c7ba4444a9c2f937f995b69a8aa59d43bfc73ca4f5090c77ff");
}
