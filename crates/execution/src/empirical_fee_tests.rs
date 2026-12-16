use super::*;
use fee_measure::measure;
use postfiat_types::{NftOfferAction, NftOfferOperation};

fn bytes(state: &LedgerState) -> usize {
    serde_json::to_vec(state).unwrap().len()
}

#[test]
#[ignore = "opt-in fee sizing"]
fn transparent() {
    if root_fixture_enabled() {
        transfer_pair();
    }
    let _profile = pin_historical_fixture();
    transfer_pair();
}

fn transfer_pair() {
    let genesis = fixture_genesis("fee-sizing");
    let alice = ml_dsa_65_keygen_from_seed(&[1; 32]);
    let bob = ml_dsa_65_keygen_from_seed(&[2; 32]);
    let mut ledger = LedgerState::new(
        [&alice, &bob]
            .map(|key| {
                fixture_account(
                    fixture_address(&key.public_key),
                    10_000_000,
                    Some(fixture_public(key)),
                )
            })
            .to_vec(),
    );
    if root_fixture_enabled() {
        initialize_appointment_index(&mut ledger);
    }
    let to = fixture_address(&bob.public_key);
    let tx = signed_transfer(&genesis, &alice, to.clone(), 1000, 1000, 1);
    measure(
        if root_fixture_enabled() {
            "everyday"
        } else {
            "transparent"
        },
        serde_json::to_vec(&tx).unwrap().len(),
        minimum_transfer_fee_for_ledger(&ledger, &tx),
        |_| ledger.clone(),
        |state| {
            let r = crate::execute_transfer(&genesis, state, &tx);
            assert!(r.accepted, "{r:?}");
        },
        bytes,
    );
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        root_payment(&genesis, &ledger, &alice, to);
    }
}

#[cfg(feature = "new-devnet-accounts")]
fn root_payment(genesis: &Genesis, ledger: &LedgerState, alice: &MlDsa65KeyPair, to: String) {
    use postfiat_crypto_provider::{signature, TX_SIGNATURE_CONTEXT};
    use postfiat_types::root_accounts::{EVERYDAY, ROOT};
    let actor = appointed_fixture::actor(&alice.public_key);
    let root = signature::root_key_from_seeds(&actor.root_seeds);
    let digest = genesis_hash(genesis);
    let sequence = ledger
        .account(&actor.address)
        .unwrap()
        .root_authority
        .as_ref()
        .unwrap()
        .root_sequence()
        + 1;
    // Distinct signed messages keep verify_control_signature's positive cache cold.
    let payment = |index: usize| {
        let fee = 5000;
        let mut op = postfiat_types::RootPayment {
            account: actor.address.clone(),
            epoch: 1,
            recipient: to.clone(),
            amount: 1000 + index as u64,
            memos: vec![],
            everyday_approval: None,
        };
        let approval = op.approval_bytes(
            &genesis.chain_id,
            &digest,
            genesis.protocol_version,
            sequence,
            fee,
        );
        op.everyday_approval = Some(bytes_to_hex(
            &signature::sign(
                EVERYDAY,
                &actor.everyday.private_key,
                b"postfiat.account.payment.approval.v1",
                &approval,
            )
            .unwrap(),
        ));
        let operation = AssetTransactionOperation::RootPayment(op);
        let unsigned = UnsignedAssetTransaction {
            everyday_intent: None,
            root_business: None,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: digest.clone(),
            protocol_version: genesis.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.into(),
            transaction_kind: operation.transaction_kind().into(),
            signature_algorithm_id: ROOT.algorithm_id().into(),
            source: actor.address.clone(),
            fee,
            sequence,
            operation,
        };
        let sig = signature::sign(
            ROOT,
            &root.private_key,
            TX_SIGNATURE_CONTEXT,
            &unsigned.signing_bytes(),
        )
        .unwrap();
        SignedAssetTransaction {
            unsigned,
            algorithm_id: ROOT.algorithm_id().into(),
            public_key_hex: actor.root_public.clone(),
            signature_hex: bytes_to_hex(&sig),
        }
    };
    let tx = payment(0);
    measure(
        "root_payment",
        serde_json::to_vec(&tx).unwrap().len(),
        minimum_asset_transaction_fee_for_ledger(ledger, &tx),
        |i| (ledger.clone(), payment(i)),
        |(state, tx)| {
            let r = crate::execute_asset_transaction(genesis, state, tx, 1);
            assert!(r.accepted, "{r:?}");
        },
        |(state, _)| bytes(state),
    );
}

#[test]
#[ignore = "opt-in fee sizing"]
fn reserve() {
    let _profile = pin_historical_fixture();
    let f = ar07_reserve_fixture();
    let tx = signed_asset_transaction_with_minimum_fee(
        &f.genesis,
        &f.ledger,
        &f.operator_key,
        NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
        f.ledger.account(&f.operator).unwrap().sequence + 1,
        AssetTransactionOperation::NavReserveSubmit(f.operation),
    );
    measure(
        "nav_reserve",
        serde_json::to_vec(&tx).unwrap().len(),
        minimum_asset_transaction_fee_for_ledger(&f.ledger, &tx),
        |_| f.ledger.clone(),
        |state| {
            let r = crate::execute_asset_transaction(&f.genesis, state, &tx, 5);
            assert!(r.accepted, "{r:?}");
            assert_eq!(state.nav_reserve_packets.len(), 1);
        },
        bytes,
    );
}

#[test]
#[ignore = "opt-in fee sizing"]
fn nft() {
    let _profile = pin_historical_fixture();
    let genesis = fixture_genesis("fee-sizing");
    let issuer = ml_dsa_65_keygen_from_seed(&[41; 32]);
    let buyer = ml_dsa_65_keygen_from_seed(&[42; 32]);
    let mut ledger = LedgerState::new(
        [&issuer, &buyer]
            .map(|key| {
                fixture_account(
                    fixture_address(&key.public_key),
                    10_000_000,
                    Some(fixture_public(key)),
                )
            })
            .to_vec(),
    );
    let owner = fixture_address(&issuer.public_key);
    let rules =
        AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(1));
    let apply = |state: &mut LedgerState, tx: &SignedNftTransaction| {
        let r = crate::execute_nft_transaction_with_compatibility(&genesis, state, tx, 10, rules);
        assert!(r.accepted, "{r:?}");
    };
    let mint = signed_nft_transaction_with_minimum_fee(
        &genesis,
        &ledger,
        &issuer,
        NFT_MINT_TRANSACTION_KIND,
        1,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: owner.clone(),
            collection_id: "ART".into(),
            serial: 1,
            owner,
            metadata_hash: "11".repeat(48),
            metadata_uri: "ipfs://art-1".into(),
            flags: postfiat_types::NFT_FLAG_TRANSFERABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    );
    measure(
        "nft_mint",
        serde_json::to_vec(&mint).unwrap().len(),
        minimum_nft_transaction_fee_for_ledger(&ledger, &mint),
        |_| ledger.clone(),
        |s| apply(s, &mint),
        bytes,
    );
    apply(&mut ledger, &mint);
    let id = ledger.nfts_by_id.keys().next().unwrap().clone();
    let offer = |state: &LedgerState, key, sequence, action| {
        signed_nft_transaction_with_minimum_fee(
            &genesis,
            state,
            key,
            "nft_offer",
            sequence,
            NftTransactionOperation::NftOffer(NftOfferOperation {
                nft_id: id.clone(),
                action,
            }),
        )
    };
    let ask = offer(
        &ledger,
        &issuer,
        2,
        NftOfferAction::Create {
            sell: true,
            price: 500,
            expires: 15,
        },
    );
    apply(&mut ledger, &ask);
    let take = offer(
        &ledger,
        &buyer,
        1,
        NftOfferAction::Accept {
            id: nft_transaction_tx_id(&ask),
        },
    );
    measure(
        "nft_offer",
        serde_json::to_vec(&take).unwrap().len(),
        minimum_nft_transaction_fee_for_ledger(&ledger, &take),
        |_| ledger.clone(),
        |s| apply(s, &take),
        bytes,
    );
    apply(&mut ledger, &take);
    assert_eq!(
        ledger.nft(&id).unwrap().owner,
        fixture_address(&buyer.public_key)
    );
}

#[test]
#[ignore = "opt-in fee sizing, same-host ML-DSA-65 control"]
fn provisional_shapes_plain() {
    let _profile = pin_historical_fixture();
    transfer_pair();
}
