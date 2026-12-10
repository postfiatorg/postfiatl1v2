use postfiat_types::LedgerState;
// Compare the same signed fixture on its original and authenticated, reloaded parent.
pub(super) fn reloaded_parent(ledger: &LedgerState) -> LedgerState {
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
            resident: 8usize << 30,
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

// Exercise the opposite of canonical key order even when fixture insertion was sorted.
// Checking this list against the schema makes a new namespace a deliberate audit decision.
fn reverse_unordered(ledger: &mut LedgerState) {
    use postfiat_types::keyed_ledger::{FIELDS, ORDER_FIELDS};
    use std::collections::BTreeSet;
    macro_rules! reverse {
        ($($field:ident),+ $(,)?) => {{
            let expected: BTreeSet<_> = FIELDS.iter()
                .filter(|(_, name, kind)| matches!(*kind, "vector" | "certified vector")
                    && !ORDER_FIELDS.iter().any(|(_, ordered)| ordered == name))
                .map(|(_, name, _)| *name)
                .collect();
            assert_eq!(expected, BTreeSet::from([$(stringify!($field)),+]));
            $(ledger.$field.reverse();)+
        }};
    }
    reverse!(
        accounts,
        asset_definitions,
        beacon_finality_states,
        escrows,
        external_lanes,
        fast_lane_asset_rules,
        fast_lane_deposit_receipts,
        fast_lane_holder_permits,
        fast_lane_prepare_fences,
        fast_lane_reserves,
        fastpay_recovery_reveals,
        fastpay_version_fences,
        fastswap_policy_snapshots,
        fx_fix_reservations,
        fx_fix_states,
        market_ops_envelopes,
        market_ops_policies,
        nav_assets,
        nav_attestors,
        nav_proof_profiles,
        nav_redemptions,
        nav_reserve_packets,
        nfts,
        offers,
        owned_objects,
        pftl_uniswap_receipts,
        pftl_uniswap_source_custody,
        redeemed_fast_lane_exit_claims,
        trustlines,
        vault_bridge_allocations,
        vault_bridge_redemptions,
        yolo_target_receipts,
        yolo_target_registrations,
    );
}

pub(super) fn compare<T: Eq + std::fmt::Debug>(
    ledger: &mut LedgerState,
    kind: &str,
    run: impl Fn(&mut LedgerState) -> T,
) -> Option<T> {
    use std::cell::Cell;
    thread_local! { static REENTERED: Cell<bool> = const { Cell::new(false) }; }
    if REENTERED.with(|flag| flag.replace(true)) {
        return None;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            REENTERED.with(|flag| flag.set(false));
        }
    }
    let _reset = Reset;
    let mut restored = reloaded_parent(ledger);
    let mut reversed = restored.clone();
    reverse_unordered(&mut reversed);
    let mut restored_mirror = postfiat_types::keyed_ledger::Mirror::new(&mut restored).unwrap();
    let mut reversed_mirror = postfiat_types::keyed_ledger::Mirror::new(&mut reversed).unwrap();
    let original = run(ledger);
    assert_eq!(original, run(&mut restored), "outcome for {kind}");
    assert_eq!(
        original,
        run(&mut reversed),
        "opposite key order for {kind}"
    );
    restored_mirror.advance(&mut restored).unwrap();
    reversed_mirror.advance(&mut reversed).unwrap();
    let root = |l: &LedgerState| {
        postfiat_state_engine::bare_root(postfiat_types::keyed_ledger::entries(l).unwrap()).unwrap()
    };
    assert_eq!(root(ledger), root(&restored), "post-state for {kind}");
    assert_eq!(
        root(ledger),
        root(&reversed),
        "opposite order post-state for {kind}"
    );
    eprintln!("ENGINE_FIXTURE_KIND {kind}");
    Some(original)
}

pub(super) fn operation_label(prefix: &str, value: serde_json::Value) -> String {
    format!("{prefix}.{}", value["kind"].as_str().unwrap())
}

#[test]
fn migrate_existing_collection_after_authenticated_reload() {
    let mut ledger = LedgerState::empty();
    for serial in [17, 4] {
        let token = postfiat_types::NftDefinition::new(
            "fixture",
            "issuer",
            "collection",
            serial,
            "owner",
            "42",
        )
        .unwrap();
        ledger.nfts.push(token);
    }
    crate::migrate_nfts_to_keyed_state_if_needed(
        &mut ledger,
        2,
        crate::AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(2)),
    );
    assert!(ledger.nfts.is_empty());
    assert_eq!(ledger.nfts_by_id.len(), 2);
    assert_eq!(ledger.nft_collection_policies.len(), 1);
}
