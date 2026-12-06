// Compare the same signed fixture on its original and authenticated, reloaded parent.
fn reloaded_parent(ledger: &LedgerState) -> LedgerState {
    use postfiat_state_engine::{bare_root, wrap, Config, Engine, Limits, Origin};
    use postfiat_types::keyed_ledger::{decode, entries, Rows};
    let rows = entries(ledger).unwrap();
    let wrapped = wrap(b"fixture", &[0; 48], 1, &bare_root(&rows).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = Config::new(
        Origin {
            chain_id: b"fixture".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrapped,
        },
        Limits {
            record: 64 << 20,
            stage: 128 << 20,
            resident: 256 << 20,
            leases: 2,
            disk_reserve: 0,
        },
        &[0; 32],
    )
    .unwrap();
    let path = dir.path().join("engine");
    let unexpected_block = |_: &postfiat_state_engine::View, _: &[u8]| {
        Err(std::io::Error::other("unexpected block in fixture parent"))
    };
    drop(
        Engine::create(
            &path,
            config.clone(),
            rows.into_iter(),
            unexpected_block,
            None,
        )
        .unwrap(),
    );
    let db = Engine::open(&path, config, unexpected_block, None).unwrap();
    let view = db.view().unwrap();
    assert_eq!(view.wrapped(), wrapped);
    let mut restored = Rows::new();
    view.visit(|key, value| {
        restored.insert(key.to_vec(), value.to_vec());
        Ok(())
    })
    .unwrap();
    let parent = decode(&restored).unwrap();
    assert_eq!(
        postfiat_state_engine::bare_root(entries(&parent).unwrap()).unwrap(),
        view.root()
    );
    parent
}

macro_rules! audit_entry {
    ($name:ident, $tx:ty $(, $arg:ident: $ty:ty)*) => {
        fn $name(genesis: &Genesis, ledger: &mut LedgerState, tx: &$tx, $($arg: $ty),*) -> Receipt {
            use postfiat_types::keyed_ledger::entries;
            let mut restored = reloaded_parent(ledger);
            let expected = crate::$name(genesis, ledger, tx, $($arg),*);
            let actual = crate::$name(genesis, &mut restored, tx, $($arg),*);
            assert_eq!(expected, actual, "receipt at {}", stringify!($name));
            assert_eq!(postfiat_state_engine::bare_root(entries(ledger).unwrap()).unwrap(),
                       postfiat_state_engine::bare_root(entries(&restored).unwrap()).unwrap(),
                       "post-state at {}", stringify!($name));
            expected
        }
    };
}
audit_entry!(execute_transfer, SignedTransfer);
audit_entry!(execute_transfer_with_allowed_schemes, SignedTransfer, allowed: &AllowedSchemes);
audit_entry!(execute_transfer_with_compatibility, SignedTransfer, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_payment_v2, SignedPaymentV2);
audit_entry!(execute_payment_v2_with_compatibility, SignedPaymentV2, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_asset_transaction, SignedAssetTransaction, height: u64);
audit_entry!(execute_asset_transaction_with_compatibility, SignedAssetTransaction, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_asset_transaction_with_unverified_pftl_uniswap_fixture, SignedAssetTransaction, height: u64);
audit_entry!(execute_asset_transaction_with_replay_compatibility, SignedAssetTransaction, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_atomic_swap_transaction, SignedAtomicSwapTransaction, height: u64);
audit_entry!(execute_atomic_swap_transaction_with_compatibility, SignedAtomicSwapTransaction, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_escrow_transaction, SignedEscrowTransaction, height: u64);
audit_entry!(execute_escrow_transaction_with_compatibility, SignedEscrowTransaction, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_nft_transaction_with_compatibility, SignedNftTransaction, height: u64, rules: AssetExecutionCompatibility);
audit_entry!(execute_nft_transaction, SignedNftTransaction);
audit_entry!(execute_offer_transaction, SignedOfferTransaction, height: u64);

#[test]
fn reserve_overlay_survives_engine_reload_with_shared_backing() {
    let (mut ledger, asset) = nav_reserve_fixture();
    let bucket = &mut ledger.vault_bridge_bucket_states[0];
    bucket.gross_receipt_atoms = 100_000_000;
    bucket.counted_value_atoms = 100_000_000;
    bucket.outstanding_vault_bridge_atoms = 100_000_000;
    let route = &mut ledger.pftl_uniswap_routes[0];
    route.route_id = "pftl-route-z".into();
    route.settlement_reserve_atoms = 80_000_000;
    let mut second = route.clone();
    second.route_id = "pftl-route-a".into();
    ledger.pftl_uniswap_routes.push(second);
    ledger.validate_asset_state("postfiat-local").unwrap();
    ledger.validate_nav_state("postfiat-local").unwrap();
    let restored = reloaded_parent(&ledger);
    let overlay = |l: &LedgerState| {
        nav_subscription_reserve_overlay_for_asset(l, &asset)
            .unwrap()
            .unwrap()
    };
    assert_eq!(overlay(&ledger).source_root, overlay(&restored).source_root);
    assert_eq!(overlay(&restored).value_nav_units, 10_000_000_000);
}
