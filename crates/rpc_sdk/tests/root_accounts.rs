#![cfg(feature = "new-devnet-accounts")]
use postfiat_crypto_provider::signature::{keygen_from_seed, SignatureScheme};
use postfiat_execution::root_accounts::{AccountBlock, BlockWindow, Prices, WorkBudget};
use postfiat_rpc_sdk::root_accounts::{sign_control, RootBackup};
use postfiat_types::root_accounts::{Account, ChainHash, Domain, Envelope, Operation, RootAddress};

#[test]
fn spec_address_vectors_and_strict_text() {
    let pk = std::array::from_fn(|i| i as u8);
    for (hash, display) in [
        (
            ChainHash::Sha3_384,
            "pff54F911E2b54A71D9B15DFB45D82BEDEBad415dC727c3A9905C7bB36982E75D8",
        ),
        (
            ChainHash::Sha384,
            "pf3a0038e4445346Bc99542119ceA6F02958d59B39B139a444C6F361CC71CEDADC",
        ),
    ] {
        let id = RootAddress::derive(hash, &pk);
        assert_eq!(id.checksummed(), display);
        for valid in [display.to_string(), display.to_lowercase()] {
            assert_eq!(valid.parse(), Ok(id));
        }
        for bad in [
            display.to_uppercase(),
            format!(" {display}"),
            format!("{display}0"),
            display.replacen('F', "f", 1),
        ] {
            assert!(bad.parse::<RootAddress>().is_err());
        }
    }
}

#[test]
fn root_controls_restore_bind_and_replay() {
    let domain = Domain {
        chain_id: "pftl-test-1".into(),
        genesis: [42; 48],
        protocol_version: 2,
    };
    let backup = RootBackup::from_entropy(
        &domain,
        ChainHash::Sha3_384,
        std::array::from_fn(|i| i as u8),
    )
    .unwrap();
    let key = keygen_from_seed(SignatureScheme::MlDsa87, &[7; 32]).unwrap();
    let signed = sign_control(
        &backup,
        &domain,
        Operation::Appoint(key.public_key.clone()),
        1,
        0,
        80,
    )
    .unwrap();
    assert_eq!(signed.len(), 32649);
    let mut row = Account::funded(180);
    let mut block = AccountBlock {
        domain: &domain,
        hash: ChainHash::Sha3_384,
        prices: Prices {
            max_transaction_bytes: 33000,
            root_verify_fee: 10,
            everyday_verify_fee: 4,
            bind_expansion: 6,
            creation_expansion: 5,
            reserve: 10,
        },
        budget: WorkBudget {
            bytes: 200000,
            verifications: 20,
        },
        window: BlockWindow {
            height: 1,
            length: 100,
        },
    };
    let mut bad = signed.clone();
    let end = bad.len();
    bad[end - 2] ^= 1;
    assert!(block
        .apply_appointment(&mut row, backup.address, &bad)
        .is_err());
    assert_eq!(row, Account::funded(180));
    let receipt = block
        .apply_appointment(&mut row, backup.address, &signed)
        .unwrap();
    assert_eq!(
        (
            row.balance,
            row.root_seq,
            row.key_epoch,
            row.spend_seq,
            receipt.fee_burned
        ),
        (100, 1, 1, 0, 80)
    );
    assert_eq!(row.everyday_key(), Some(key.public_key.as_slice()));
    assert_eq!(Account::decode(&row.encode().unwrap()).unwrap(), row);
    assert!(block
        .apply_appointment(&mut row, backup.address, &signed)
        .is_err());
    // Every numbered BV2 business tag uses exactly the same outer authorization.
    // The opaque body here exercises the signing domain, not business acceptance.
    use postfiat_types::root_accounts::{sign, Intent};
    let intent = Intent {
        sender: backup.address,
        sequence: 1,
        epoch: 1,
        fee: 24,
    };
    for tag in (1..=3).chain(6..=19) {
        let op = Operation::Business {
            tag,
            fields: vec![0; 40],
        };
        let wire = sign(&domain, intent, &op, &key).unwrap();
        let business = Envelope::decode(&wire, 33000).unwrap();
        business
            .verify_everyday(&row, backup.address, &domain)
            .unwrap();
        if tag == 1 {
            assert_eq!(wire.len(), 7426)
        }
        let wrong = &mut domain.clone();
        wrong.genesis[0] ^= 1;
        assert!(business
            .verify_everyday(&row, backup.address, wrong)
            .is_err());
    }
    let transfer = Operation::Business {
        tag: 1,
        fields: [&[9u8; 32][..], &10u64.to_be_bytes()].concat(),
    };
    let native = sign(&domain, intent, &transfer, &key).unwrap();
    let mut rows = std::collections::BTreeMap::from([(backup.address, row.clone())]);
    let payment = block.apply_native_transfer(&mut rows, &native).unwrap();
    assert_eq!(payment.fee_burned, 24);
    assert_eq!(rows[&backup.address].balance, 66);
    assert_eq!(rows[&backup.address].used, 34);
    assert_eq!(rows[&backup.address].spend_seq, 1);
    assert_eq!(rows[&backup.address].root_seq, 1);
    assert_eq!(rows[&RootAddress([9; 32])], Account::funded(10));
    let before = rows.clone();
    assert!(block.apply_native_transfer(&mut rows, &native).is_err());
    assert_eq!(before, rows);

    let next = keygen_from_seed(SignatureScheme::MlDsa87, &[8; 32]).unwrap();
    let replace = sign_control(
        &backup,
        &domain,
        Operation::Replace(next.public_key),
        2,
        1,
        0,
    )
    .unwrap();
    assert_eq!(replace.len(), 32648);
    let env = Envelope::decode(&replace, 33000).unwrap();
    let rotated = env
        .verify_root_control(
            &rows[&backup.address],
            backup.address,
            &domain,
            ChainHash::Sha3_384,
        )
        .unwrap();
    assert_eq!(
        (
            rotated.root_seq,
            rotated.key_epoch,
            rotated.spend_seq,
            rotated.used
        ),
        (2, 2, 1, 34)
    );
    let old = Envelope::decode(&native, 8000).unwrap();
    assert!(old
        .verify_everyday(&rotated, backup.address, &domain)
        .is_err());
    assert!(env
        .verify_root_control(&rotated, backup.address, &domain, ChainHash::Sha3_384)
        .is_err());
    assert!(Envelope::decode(&replace[..replace.len() - 1], 33000).is_err());
}
