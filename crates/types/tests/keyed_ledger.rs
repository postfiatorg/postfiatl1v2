#![cfg(feature = "keyed-ledger")]

use postfiat_types::keyed_ledger::{decode, entries, Mirror};
use postfiat_types::{Account, LedgerState};
use proptest::prelude::*;

proptest! {
    #[test]
    fn round_trip_by_address_and_net_changes(
        accounts in prop::collection::btree_map("[a-z]{0,8}", any::<u64>(), 0..32),
        fees in prop::collection::btree_map(".{0,8}", any::<u64>(), 0..12),
        activation in prop::option::of(any::<u64>()),
    ) {
        let mut ledger = LedgerState::empty();
        for (address, amount) in accounts {
            ledger.accounts.push(Account::new(address, amount, None));
        }
        ledger.collected_private_fees.extend(fees);
        ledger.fastswap_activation_height = activation;
        let before = entries(&ledger).unwrap();
        prop_assert_eq!(decode(&before).unwrap(), ledger.clone());
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        // Existing execution also works on clones and can discard a failed stage.
        let mut discarded = ledger.clone();
        discarded.accounts.push(Account::new("discarded", 7, None));
        if !ledger.accounts.is_empty() {
            ledger.accounts.swap_remove(0);
        }
        ledger.accounts.push(Account::new("#insert", 123, None));
        ledger.collected_private_fees.insert("insert".into(), 0);
        ledger.fastswap_activation_height = None;
        mirror.advance(&mut ledger).unwrap();
        prop_assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
        let mut expected = ledger.accounts.to_vec();
        expected.sort_by_key(|a| a.address.clone());
        let restored = decode(mirror.rows()).unwrap();
        prop_assert_eq!(restored.accounts.as_slice(),expected.as_slice());
    }
}

#[test]
fn background_checkpoint() {
    let mut ledger = LedgerState::empty();
    ledger.accounts.push(Account::new("parent", 12, None));
    let mut live = Mirror::new(&mut ledger).unwrap();
    let pinned = live.clone();
    assert!(pinned.rows().ptr_eq(live.rows()));
    ledger.accounts.push(Account::new("child", 3, None));
    live.advance(&mut ledger).unwrap();
    assert_eq!(decode(pinned.rows()).unwrap().accounts.len(), 1);
    assert_eq!(decode(live.rows()).unwrap().accounts.len(), 2);
    let mut rows = pinned.rows().clone();
    let key = [vec![1], b"parent".to_vec()].concat();
    let mut value = vec![b' '];
    value.extend_from_slice(&rows[&key]);
    rows.insert(key, value);
    assert!(decode(&rows).is_err());
}

#[test]
fn rejects_gaps_unknown_tags_and_noncanonical_values() {
    let mut ledger = LedgerState::empty();
    ledger.fastswap_activation_height = Some(7);
    ledger.accounts.push(Account::new("a", 9, None));
    let original = entries(&ledger).unwrap();
    for (key, value) in [
        (vec![], b"0".to_vec()),
        (vec![254], b"0".to_vec()),
        (vec![41, 0], b"7".to_vec()),
        (vec![41], b" 7".to_vec()),
        (vec![25, 255], b"0".to_vec()),
        (
            [&[1][..], &2u64.to_be_bytes()].concat(),
            original[&vec![1, b'a']].clone(),
        ),
    ] {
        let mut invalid = original.clone();
        invalid.insert(key, value);
        assert!(decode(&invalid).is_err());
    }
}

#[test]
fn replacing_maps_and_committing_an_old_speculative_branch_is_lossless() {
    let mut ledger = LedgerState::empty();
    ledger.collected_private_fees.insert("old".into(), 3);
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let mut other = ledger.clone();
    ledger.collected_private_fees = Default::default();
    ledger.used_nft_serials.insert("mint".into(), 5);
    ledger.accounts.push(Account::new("first", 2, None));
    assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 3);
    other.collected_private_fees.insert("new".into(), 0);
    other.accounts.push(Account::new("second", 2, None));
    assert_eq!(mirror.advance(&mut other).unwrap().len(), 5);
    assert_eq!(mirror.rows(), &entries(&other).unwrap());
    assert!(mirror.advance(&mut other).unwrap().is_empty());
}

proptest! {
    #[test]
    fn sorted_slots_match_vec_and_an_independent_fold(values in prop::collection::vec(0u8..10, 0..64)) {
        let mut ledger = LedgerState::empty();
        ledger.accounts.extend(values.iter().enumerate().map(|(i,v)| Account::new(i.to_string(), u64::from(*v), None)));
        let mut expected = ledger.accounts.to_vec();
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        expected.sort_by_key(|a| a.balance);
        ledger.accounts.sort_by_key(|a| a.balance);
        prop_assert_eq!(ledger.accounts.as_slice(),expected);
        mirror.advance(&mut ledger).unwrap();
        prop_assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
    }
}

// Vary one component of each actual domain identity. Other fields, including
// nested arrays and optional values, retain their typed fixture values.
fn variant(tag: u8, mut v: serde_json::Value, n: usize) -> serde_json::Value {
    let path = match tag {
        1 | 13 => "/address",
        2 | 7 | 15 | 22 | 24 => "/asset_id",
        3 => "/trustline_id",
        4 => "/escrow_id",
        5 => "/nft_id",
        6 => "/offer_id",
        8 => "/packet_id",
        9 | 21 => "/redemption_id",
        10 => "/profile_id",
        11 | 12 => "/registration_id",
        14 => "/activation_epoch",
        16 => "/packet/packet_hash",
        17 => "/reservation_id",
        18 => "/receipt_id",
        19 => "/bucket_id",
        20 => "/allocation_id",
        23 => "/route_id",
        26 => "/receipt_hash",
        27 => "/id",
        29 | 39 => "/committee_epoch",
        30 => "/certificate_digest",
        31 => "/lock_id",
        32 => "/asset_id/0",
        33 => "/deposit_id/0",
        34 => "/0",
        35 => "/valid_from_height",
        36 => "/permit_id/0",
        37 => "/policy_hash/0",
        38 => "/domain/committee_epoch",
        40 => "/votes/0/checkpoint/highest_wal_sequence",
        42 | 43 | 44 | 47 => "/route_epoch",
        48 => "/lane_id",
        _ => panic!("missing identity {tag}"),
    };
    let id = v.pointer_mut(path).unwrap();
    *id = if id.is_string() {
        format!("record-{n}").into()
    } else {
        n.into()
    };
    if tag == 31 {
        v["decision"]["confirmed"]["certificate_digest"] = format!("cert-{n}").into();
    }
    v
}

fn has_order(field: &str) -> bool {
    matches!(
        field,
        "vault_bridge_receipts"
            | "vault_bridge_bucket_states"
            | "vault_bridge_deposits"
            | "pftl_uniswap_routes"
            | "fastpay_recovery_committees"
            | "fastswap_committees"
            | "fast_lane_checkpoint_anchors"
            | "ethereum_arbitrum_finality_states"
            | "arc_finality_states"
            | "fast_ingress_campaigns"
    )
}

fn semantic_value(l: &LedgerState) -> serde_json::Value {
    let mut obj = serde_json::to_value(l).unwrap();
    for (field, value) in obj.as_object_mut().unwrap() {
        if let Some(rows) = value.as_array_mut().filter(|_| !has_order(field)) {
            rows.sort_by_cached_key(|v| v.to_string());
        }
    }
    obj
}

proptest! {
    #[test]
    fn round_trip_every_namespace(
        multiplicity in prop::collection::vec(0..4usize, 63),
        map_key in ".{0,12}",
    ) {
        // Each seed row is a typed, synthetic storage value. Consensus validity
        // is deliberately irrelevant to the storage bijection.
        let mut doc: serde_json::Value = serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
        let object = doc.as_object_mut().unwrap();
        object.insert("nav_cutoff".into(), serde_json::json!({"k":postfiat_types::NavCutoffSnapshotRecordV1::default()}));
        object.insert("nav_flow".into(), serde_json::json!({"k":postfiat_types::NavAssetFlowStateV1::default()}));
        object.insert("nav_ancestors".into(), serde_json::json!({"k":postfiat_types::NavCutoffAncestorV1::default()}));
        #[cfg(feature = "new-devnet-accounts")]
        {
            object.insert("everyday_key_owners".into(), serde_json::json!({"k":{"owner":"owner","epoch":1}}));
            object.insert("everyday_retirement_height".into(), serde_json::json!(42));
            object.insert("account_parameters".into(), serde_json::json!({
                "nonce": 1,
                "successor": {"scheme": "SLH-DSA-SHAKE-256s", "effective_height": 42}
            }));
            object.insert("scheduled_lane_control".into(), serde_json::to_value(postfiat_types::root_accounts::ScheduledLaneControl {
                governance_nonce: 2,
                effective_height: 50,
                committee: postfiat_types::FastSwapCommitteeDomainV1 {
                    chain: postfiat_types::FastSwapChainDomainV1 {
                        chain_id: "pftl-test".into(),
                        genesis_hash: postfiat_types::FastSwapOpaqueHashV1([0x00; 48]),
                        protocol_version: 2,
                    },
                    fastswap_schema_version: 2,
                    committee_epoch: 1,
                    committee_root: postfiat_types::FastSwapCommitteeRootV1([0x11; 48]),
                    validator_count: 6,
                    quorum: 5,
                },
                action_digest: postfiat_types::FastSwapOpaqueHashV1([0x22; 48]),
            }).unwrap());
        }
        let full: LedgerState = serde_json::from_value(serde_json::Value::Object(object.clone())).unwrap();
        let full_rows = entries(&full).unwrap();
        let fields: Vec<_> = postfiat_types::keyed_ledger::FIELDS.iter()
            .filter(|(_, field, kind)| {
                (*field != "everyday_key_owners" && *kind != "root_scalar")
                    || cfg!(feature = "new-devnet-accounts")
            })
            .collect();
        let order = postfiat_types::keyed_ledger::ORDER_FIELDS;
        let known: std::collections::BTreeSet<_> = fields.iter().map(|x| x.0)
            .chain(order.iter().map(|x| x.0)).collect();
        prop_assert_eq!(known.len(), fields.len() + order.len());
        prop_assert_eq!(known, full_rows.keys().map(|k| k[0]).collect());
        for (tag,field,kind) in fields {
            prop_assert!(full_rows.keys().any(|k| k[0] == *tag), "missing fixture for {}",field);
            if *kind == "certificate" { continue; }
            let n = multiplicity[usize::from(*tag)-1];
            let seed = object.get_mut(*field).unwrap();
            match *kind {
                "vector" | "certified vector" => {
                    let row=seed.as_array().unwrap()[0].clone();
                    *seed=serde_json::Value::Array((0..n).rev().map(|i| variant(*tag,row.clone(),i)).collect());
                }
                "map" | "optional_map" => {
                    let rows = seed.as_object_mut().unwrap();
                    let value = rows.remove("k").unwrap();
                    for i in 0..n { rows.insert(format!("{map_key}{i}"),value.clone()); }
                }
                _ if n == 0 => { *seed = serde_json::Value::Null; }
                _ => {}
            }
        }
        let ledger: LedgerState = serde_json::from_value(doc).unwrap();
        let encoded = entries(&ledger).unwrap();
        prop_assert_eq!(semantic_value(&decode(&encoded).unwrap()),semantic_value(&ledger));
        let mut other = serde_json::to_value(&ledger).unwrap();
        for (field,v) in other.as_object_mut().unwrap() {
            if let Some(items)=v.as_array_mut().filter(|_| !has_order(field)) { items.reverse(); }
        }
        let other: LedgerState=serde_json::from_value(other).unwrap();
        let reordered = entries(&other).unwrap();
        prop_assert_eq!(&reordered, &encoded);
        prop_assert_eq!(postfiat_state_engine::bare_root(reordered).unwrap(),
                        postfiat_state_engine::bare_root(encoded).unwrap());
    }
}

#[test]
fn all_field_seed_round_trips_individually() {
    let object: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut errors = vec![];
    for (field, seed) in object {
        match serde_json::from_value::<LedgerState>(serde_json::json!({&field:seed})) {
            Ok(ledger) => assert_eq!(decode(&entries(&ledger).unwrap()).unwrap(), ledger),
            Err(e) => errors.push(format!("{field}: {e}")),
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn removing_certificate_updates_its_reference_and_orphans_fail() {
    let mut ledger: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let certificate = ledger.fastpay_version_fences[0].certificate.take().unwrap();
    let delta = mirror.advance(&mut ledger).unwrap();
    let cert_key = [&[55u8][..], b"body"].concat();
    assert_eq!(delta.len(), 2);
    assert_eq!(delta[&cert_key], None);
    let mut rows = mirror.rows().clone();
    rows.insert(cert_key, serde_json::to_vec(&certificate).unwrap());
    assert!(decode(&rows).is_err());
}

#[test]
fn failed_commit_keeps_parent_projection_and_candidate_journal_for_retry() {
    let mut ledger = LedgerState::empty();
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let mut child = ledger.clone();
    child.accounts.push(Account::new("recipient", 3, None));
    let preview = mirror.pending(&child).unwrap();
    let failure = mirror.advance_after(&mut child, |_| Err(std::io::Error::other("sync failed")));
    assert!(failure.is_err());
    assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
    assert_eq!(preview, mirror.pending(&child).unwrap());
    mirror
        .advance_after(&mut child, |delta| {
            assert_eq!(delta, &preview);
            Ok(())
        })
        .unwrap();
    assert!(mirror.pending(&child).unwrap().is_empty());
    assert_eq!(mirror.rows(), &entries(&child).unwrap());
}

#[test]
fn account_rows_ignore_arrival_order_and_middle_delete_writes_one_entry() {
    let mut ledger = LedgerState::empty();
    ledger
        .accounts
        .extend((0..8192).map(|n| Account::new(format!("account-{n}"), 5, None)));
    let mut reordered = ledger.clone();
    reordered.accounts.reverse();
    assert!(entries(&ledger).unwrap() == entries(&reordered).unwrap());
    let mirror = Mirror::new(&mut ledger).unwrap();
    ledger.accounts.remove(4096);
    assert_eq!(mirror.pending(&ledger).unwrap().len(), 1);
}

#[test]
fn retain_unwind_keeps_projection_consistent() {
    let mut ledger = LedgerState::empty();
    ledger
        .accounts
        .extend((0..8).map(|n| Account::new(n.to_string(), n, None)));
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ledger.accounts.retain(|row| {
            assert_ne!(row.balance, 3);
            row.balance > 0
        });
    }));
    assert!(panic.is_err());
    mirror.advance(&mut ledger).unwrap();
    assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
}

#[test]
fn sorting_a_new_exit_claim_writes_only_the_new_identity() {
    use postfiat_types::FastSwapExitClaimIdV1;
    let claim = |n: u64| {
        let mut digest = [0; 48];
        digest[..8].copy_from_slice(&n.to_be_bytes());
        FastSwapExitClaimIdV1(digest)
    };
    for size in [32, 8192] {
        let mut ledger = LedgerState::empty();
        ledger
            .redeemed_fast_lane_exit_claims
            .extend((1..=size).map(claim));
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        ledger.redeemed_fast_lane_exit_claims.push(claim(0));
        ledger.redeemed_fast_lane_exit_claims.sort();
        assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 1);
        assert!(mirror.rows() == &entries(&ledger).unwrap());
    }
}

#[test]
fn duplicate_identities_fail_full_and_incremental_projection() {
    let mut ledger = LedgerState::empty();
    ledger.accounts.push(Account::new("a", 1, None));
    let mirror = Mirror::new(&mut ledger).unwrap();
    ledger.accounts.push(Account::new("a", 2, None));
    assert!(entries(&ledger).is_err());
    assert!(mirror.pending(&ledger).is_err());
}

#[test]
fn committee_predecessors_restore_execution_order_and_reject_broken_links() {
    let mut ledger: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut other = ledger.fastswap_committees[0].clone();
    other.domain.committee_epoch += 1;
    ledger.fastswap_committees.push(other);
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    ledger.fastswap_committees.reverse();
    let delta = mirror.advance(&mut ledger).unwrap();
    assert_eq!(delta.len(), 2);
    assert!(delta.keys().all(|k| k[0] == 166));
    assert_eq!(
        ledger.fastswap_committees,
        decode(mirror.rows()).unwrap().fastswap_committees
    );
    let mut broken = mirror.rows().clone();
    broken.remove(delta.keys().next().unwrap());
    assert!(decode(&broken).is_err());
}

#[test]
fn swap_remove_out_of_bounds_preserves_pending_writes() {
    let mut ledger = LedgerState::empty();
    ledger.accounts.push(Account::new("a", 1, None));
    ledger.accounts.push(Account::new("b", 2, None));
    let mirror = Mirror::new(&mut ledger).unwrap();
    ledger.accounts[1].balance = 3;
    let expected = mirror.pending(&ledger).unwrap();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ledger.accounts.swap_remove(99);
    }))
    .is_err());
    assert_eq!(mirror.pending(&ledger).unwrap(), expected);
}

#[test]
fn complete_row_codec_matches_frozen_fixture() {
    use sha3::{Digest, Sha3_384};
    let ledger: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut hash = Sha3_384::new();
    for (k, v) in entries(&ledger).unwrap() {
        for field in [k, v] {
            hash.update((field.len() as u32).to_be_bytes());
            hash.update(field);
        }
    }
    assert_eq!(
        postfiat_crypto_provider::bytes_to_hex(&hash.finalize()),
        "ff1545f72f9f03271902c64a471cfaa463f0fdb35f883321e9ad4b6e6ca19cf32b54d47aba7966db7851e12bb96b83bc"
    );
}

#[test]
fn detached_candidate_cannot_submit_or_publish_until_replayed_on_its_parent() {
    let mut ledger = LedgerState::empty();
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    ledger.accounts.push(Account::new("pending", 4, None));
    let mut detached: LedgerState =
        serde_json::from_value(serde_json::to_value(&ledger).unwrap()).unwrap();
    assert!(mirror
        .advance_after(&mut detached, |_| panic!("detached submission"))
        .is_err());
    assert_eq!(mirror.pending_attached(&ledger).unwrap().len(), 1);
}

#[test]
fn rule_content_and_framed_composite_ids_distinguish_records() {
    use postfiat_types::keyed_ledger::LedgerRecord;
    let l: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let rule = &l.fast_lane_asset_rules[0];
    let mut other = rule.clone();
    other.valid_through_height += 1;
    assert_ne!(rule.identity().unwrap(), other.identity().unwrap());
    let mut ab_c = l.pftl_uniswap_source_custody[0].clone();
    ab_c.route_id = "ab".into();
    ab_c.asset_id = "c".into();
    let mut a_bc = ab_c.clone();
    a_bc.route_id = "a".into();
    a_bc.asset_id = "bc".into();
    assert_ne!(ab_c.identity().unwrap(), a_bc.identity().unwrap());
}

proptest! {
    #[test]
    fn journals_follow_splices_and_identity_changes(ops in prop::collection::vec((0u8..8, any::<usize>()), 1..60)) {
        let mut ledger: LedgerState = serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
        let seed = ledger.fastswap_committees[0].clone();
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        for (step,(op,x)) in ops.into_iter().enumerate() {
            let n = ledger.fastswap_committees.len();
            let i = x % n.max(1);
            let epoch = (step + 1) as u64;
            match op {
                0 if n>0 => { ledger.fastswap_committees.remove(i); },
                1 if n>0 => { ledger.fastswap_committees.swap_remove(i); },
                2 if n>0 => { ledger.fastswap_committees[i].domain.committee_epoch=epoch; },
                3 => ledger.fastswap_committees.reverse(),
                4 => ledger.fastswap_committees.sort_by_key(|v| v.domain.committee_epoch),
                5 => ledger.fastswap_committees.retain(|r|r.domain.committee_epoch%3 != (i%3) as u64),
                _ => {
                    let mut item=seed.clone(); item.domain.committee_epoch=epoch;
                    ledger.fastswap_committees.push(item);
                }
            }
            let mut expected=mirror.rows().clone();
            for (k,v) in mirror.pending(&ledger).unwrap() {
                match v {None=>{expected.remove(&k);}, Some(b)=>{expected.insert(k,b);} }
            }
            prop_assert!(expected==entries(&ledger).unwrap());
            if step%5==4 {
                mirror.advance(&mut ledger).unwrap();
                let restored=decode(mirror.rows()).unwrap();
                prop_assert_eq!(restored.fastswap_committees.as_slice(),ledger.fastswap_committees.as_slice());
            }
        }
    }
}

#[test]
fn a_speculative_copy_only_detaches_the_collection_it_writes() {
    let mut parent = LedgerState::empty();
    parent.accounts.push(Account::new("first", 7, None));
    parent.accounts.push(Account::new("second", 8, None));
    parent.collected_private_fees.insert("fees".into(), 3);
    let mirror = Mirror::new(&mut parent).unwrap();
    let mut child = parent.clone();

    assert_eq!(child.accounts.as_ptr(), parent.accounts.as_ptr());
    child.collected_private_fees.insert("fees".into(), 4);
    assert_eq!(child.accounts.as_ptr(), parent.accounts.as_ptr());
    child.accounts[1].balance = 4;
    assert_ne!(child.accounts.as_ptr(), parent.accounts.as_ptr());
    assert_eq!(parent.accounts[1].balance, 8);
    assert_eq!(parent.collected_private_fees["fees"], 3);
    assert!(mirror.pending_attached(&parent).unwrap().is_empty());
    assert_eq!(mirror.pending_attached(&child).unwrap().len(), 2);
}

#[test]
fn changed_account_totals_preserve_the_full_supply_difference() {
    let mut base = LedgerState::new(vec![
        Account::new("z", 100, None),
        Account::new("a", 71, None),
        Account::new("unchanged", 900, None),
    ]);
    let mirror = Mirror::new(&mut base).unwrap();
    let mut before = base.clone();
    before.accounts[0].balance = 80;
    before.accounts.push(Account::new("temporary", 20, None));
    let mut after = base.clone();
    after.accounts.remove(1);
    after.accounts.push(Account::new("new", 71, None));
    let changes = |ledger: &LedgerState| mirror.pending_attached(ledger).unwrap();
    // z reverted, a disappeared, one temporary row disappeared and one was created.
    assert_eq!(
        mirror
            .changed_account_totals(&changes(&before), &changes(&after))
            .unwrap(),
        (171, 171)
    );
    after.accounts[0].balance -= 6;
    assert_eq!(
        mirror
            .changed_account_totals(&changes(&before), &changes(&after))
            .unwrap(),
        (171, 165)
    );
}

#[test]
fn identity_lookup_and_custody_follow_splices_in_independent_candidates() {
    let mut ledger = LedgerState::new(
        (0..200)
            .map(|n| Account::new(n.to_string(), n, None))
            .collect(),
    );
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let parent = ledger.clone();
    ledger.accounts.remove(17);
    ledger.accounts.swap_remove(26);
    ledger.account_mut("100").unwrap().address = "renamed".into();
    ledger.ensure_account("new").balance = 1234;
    assert!(ledger.account("100").is_none());
    assert_eq!(ledger.account("renamed").unwrap().balance, 100);
    for state in [&ledger, &parent] {
        assert_eq!(
            state.accounts.native_total(),
            Some(state.accounts.iter().map(|a| u128::from(a.balance)).sum())
        );
        for (slot, row) in state.accounts.iter().enumerate() {
            assert_eq!(state.account_position(&row.address), Some(slot));
        }
    }
    mirror.advance(&mut ledger).unwrap();
    assert_eq!(ledger.accounts.native_total(), Some(19900 - 17 - 27 + 1234));
    assert_eq!(parent.accounts.native_total(), Some(19900));
    for (slot, row) in ledger.accounts.iter().enumerate() {
        assert_eq!(ledger.account_position(&row.address), Some(slot));
    }
    let mut duplicate = ledger.clone();
    duplicate.accounts[3].address = "new".into();
    assert!(duplicate.accounts.native_total().is_none());
    assert!(mirror.pending_attached(&duplicate).is_err());
}

#[test]
fn owner_index_tracks_candidate_changes_across_removals_and_commits() {
    let mut ledger = LedgerState::empty();
    for n in 0..75 {
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: format!("{n:064x}"),
            version: 1,
            owner_pubkey_hex: format!("owner{}", n % 3),
            asset: "PFT".into(),
            value: n as u64,
        });
    }
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let parent = ledger.clone();
    let check = |state: &LedgerState| {
        for owner in ["owner0", "owner1", "owner2", "other"] {
            assert_eq!(
                state.owned_count_for(owner),
                state
                    .owned_objects
                    .iter()
                    .filter(|row| row.owner_pubkey_hex == owner)
                    .count()
            );
        }
        for (pos, row) in state.owned_objects.iter().enumerate() {
            assert_eq!(state.owned_object_position(&row.id), Some(pos));
        }
    };
    ledger.owned_objects.remove(0);
    ledger.owned_objects.swap_remove(31);
    ledger.owned_objects[4].owner_pubkey_hex = "other".into();
    ledger.owned_objects.pop();
    check(&ledger);
    check(&parent);
    mirror.advance(&mut ledger).unwrap();
    check(&ledger);
    ledger
        .owned_objects
        .retain(|row| row.owner_pubkey_hex != "owner1");
    check(&ledger);
    mirror.advance(&mut ledger).unwrap();
    check(&ledger);
    check(&parent);
}

#[test]
fn collection_dependency() {
    let mut ledger = LedgerState::new(
        (0..192)
            .map(|n| Account::new(n.to_string(), n, None))
            .collect(),
    );
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let original = ledger.clone();
    ledger.accounts.remove(0);
    ledger.accounts.retain(|row| row.balance % 3 == 1);
    ledger
        .accounts
        .sort_by_key(|row| std::cmp::Reverse(row.balance));
    let expected: Vec<_> = (0..192).rev().filter(|n| n % 3 == 1).collect();
    assert_eq!(
        ledger
            .accounts
            .iter()
            .map(|row| row.balance)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(original.accounts[0].balance, 0);
    assert_eq!(original.accounts.len(), 192);
    mirror.advance(&mut ledger).unwrap();
    assert_eq!(
        entries(&decode(mirror.rows()).unwrap()).unwrap(),
        entries(&ledger).unwrap()
    );
}

#[test]
fn root_account_row_is_profile_bound() {
    let mut account = Account::new("A", 7, None);
    let key = vec![1, b'A'];
    let old = entries(&LedgerState::new(vec![account.clone()])).unwrap();
    assert_eq!(
        old[&key],
        br#"{"address":"A","balance":7,"sequence":0,"public_key_hex":null}"#
    );
    account.root_authority = Some(postfiat_types::RootAuthority {
        epochs: vec![],
        free_edit: true,
        protection_fees: u64::MAX,
        root_public_key_hex: "01".into(),
        everyday_scheme: String::new(),
        epoch: 0,
        root_sequence: None,
        spending: Default::default(),
    });
    let mut ledger = LedgerState::new(vec![account]);
    let mirror = Mirror::new(&mut ledger).unwrap();
    let expected = if cfg!(feature = "new-devnet-accounts") {
        7 + u128::from(u64::MAX)
    } else {
        7
    };
    assert_eq!(ledger.accounts.native_total(), Some(expected));
    let mut spent = ledger.clone();
    spent.accounts.clear();
    assert_eq!(
        mirror
            .changed_account_totals(&Default::default(), &mirror.pending(&spent).unwrap())
            .unwrap(),
        (expected, 0),
    );
    let rows = entries(&ledger).unwrap();
    if cfg!(feature = "new-devnet-accounts") {
        assert_eq!(decode(&rows).unwrap(), ledger);
        let value: serde_json::Value = serde_json::from_slice(&rows[&key]).unwrap();
        assert_eq!(value["root_authority"]["root_public_key_hex"], "01");
    } else {
        assert_eq!(rows, old);
        let mut root_rows = rows;
        root_rows.insert(vec![56, 0xff], vec![]);
        assert!(decode(&root_rows).is_err());
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn appointment_changes_preserve_absent_empty_and_populated_states() {
    use postfiat_types::root_accounts::KeyAppointment;
    let mut ledger = LedgerState::empty();
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    assert!(mirror.rows().is_empty());
    ledger.everyday_key_owners = Some(Default::default());
    assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 1);
    let marker = vec![56, 0xff];
    assert_eq!(mirror.rows()[&marker], Vec::<u8>::new());
    assert_eq!(decode(mirror.rows()).unwrap(), ledger);
    for key in ["second", "first"] {
        ledger.everyday_key_owners.as_mut().unwrap().insert(
            key.into(),
            KeyAppointment {
                owner: "A".into(),
                epoch: 1,
            },
        );
        assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 1);
    }
    assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
    assert_eq!(decode(mirror.rows()).unwrap(), ledger);
    let mut orphan = mirror.rows().clone();
    orphan.remove(&marker);
    assert!(decode(&orphan).is_err());
    ledger.everyday_key_owners = None;
    assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 3);
    assert!(mirror.rows().is_empty());
}

#[test]
fn root_account_policy_scalar_tags_round_trip_and_refuse_without_feature() {
    use postfiat_types::root_accounts::{
        EverydaySuccessor, ScheduledAccountParameters, ScheduledLaneControl, SUCCESSOR,
    };
    use postfiat_types::{
        FastSwapChainDomainV1, FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1,
        FastSwapOpaqueHashV1,
    };
    let mut ledger = LedgerState::empty();
    let empty_rows = entries(&ledger).unwrap();
    assert!(empty_rows.is_empty());

    let params = ScheduledAccountParameters {
        nonce: 3,
        successor: EverydaySuccessor {
            scheme: SUCCESSOR.algorithm_id().into(),
            effective_height: 99,
        },
    };
    let lane = ScheduledLaneControl {
        governance_nonce: 4,
        effective_height: 120,
        committee: FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: "pftl-root".into(),
                genesis_hash: FastSwapOpaqueHashV1([0x11; 48]),
                protocol_version: 2,
            },
            fastswap_schema_version: postfiat_types::FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1([0x22; 48]),
            validator_count: 6,
            quorum: 5,
        },
        action_digest: FastSwapOpaqueHashV1([0x33; 48]),
    };

    if cfg!(feature = "new-devnet-accounts") {
        let mut mirror = Mirror::new(&mut ledger).unwrap();
        ledger.everyday_retirement_height = Some(99);
        ledger.account_parameters = Some(params.clone());
        ledger.scheduled_lane_control = Some(lane.clone());
        let delta = mirror.advance(&mut ledger).unwrap();
        assert_eq!(delta.len(), 3);
        assert!(mirror.rows().contains_key(&vec![57]));
        assert!(mirror.rows().contains_key(&vec![58]));
        assert!(mirror.rows().contains_key(&vec![59]));
        assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
        assert_eq!(decode(mirror.rows()).unwrap(), ledger);

        // Non-empty suffix or non-canonical JSON must be refused.
        for tag in [57u8, 58, 59] {
            let mut bad_suffix = mirror.rows().clone();
            bad_suffix.insert(vec![tag, 0], mirror.rows()[&vec![tag]].clone());
            assert!(decode(&bad_suffix).is_err(), "tag {tag} accepted suffix");

            let mut padded = mirror.rows().clone();
            let mut noncanon = vec![b' '];
            noncanon.extend_from_slice(&mirror.rows()[&vec![tag]]);
            padded.insert(vec![tag], noncanon);
            assert!(
                decode(&padded).is_err(),
                "tag {tag} accepted noncanonical JSON"
            );
        }

        // Clearing back to None removes all three rows cleanly.
        ledger.everyday_retirement_height = None;
        ledger.account_parameters = None;
        ledger.scheduled_lane_control = None;
        assert_eq!(mirror.advance(&mut ledger).unwrap().len(), 3);
        assert!(mirror.rows().is_empty());
    } else {
        // Default profile: encoding populated root-scalar fields or decoding tags 57/58/59 refuses.
        ledger.everyday_retirement_height = Some(99);
        assert!(entries(&ledger).is_err());
        ledger.everyday_retirement_height = None;
        ledger.account_parameters = Some(params.clone());
        assert!(entries(&ledger).is_err());
        ledger.account_parameters = None;
        ledger.scheduled_lane_control = Some(lane.clone());
        assert!(entries(&ledger).is_err());

        for (tag, bytes) in [
            (57u8, serde_json::to_vec(&99u64).unwrap()),
            (58u8, serde_json::to_vec(&params).unwrap()),
            (59u8, serde_json::to_vec(&lane).unwrap()),
        ] {
            let mut rows = empty_rows.clone();
            rows.insert(vec![tag], bytes);
            assert!(
                decode(&rows).is_err(),
                "default profile must refuse tag {tag}"
            );
        }
    }
}

#[test]
fn shared_body_survives_owner_replacement_and_preserves_each_vote_order() {
    use postfiat_types::{FastPayCertificateV1, FastPayRecoveryDecisionV1, OwnedTransferVote};
    let mut ledger: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut reveal = ledger.fastpay_recovery_reveals.pop().unwrap();
    let mut fence = ledger.fastpay_version_fences.pop().unwrap();
    let FastPayRecoveryDecisionV1::Confirmed {
        certificate_digest, ..
    } = &mut fence.decision
    else {
        unreachable!()
    };
    *certificate_digest = reveal.certificate_digest.clone();
    let FastPayCertificateV1::Transfer(cert) = &mut reveal.certificate else {
        unreachable!()
    };
    cert.votes = ["b", "a", "c"]
        .map(|id| OwnedTransferVote {
            validator_id: id.into(),
            signature_hex: id.into(),
        })
        .to_vec();
    fence.certificate = Some(reveal.certificate.clone());
    let Some(FastPayCertificateV1::Transfer(cert)) = &mut fence.certificate else {
        unreachable!()
    };
    cert.votes.rotate_left(1);
    ledger.fastpay_recovery_reveals.push(reveal.clone());
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    ledger.fastpay_version_fences = vec![fence.clone()].into();
    assert!(mirror
        .advance(&mut ledger)
        .unwrap()
        .keys()
        .all(|k| k[0] != 55));
    assert_eq!(decode(mirror.rows()).unwrap(), ledger);
    let mut conflict = ledger.clone();
    let Some(FastPayCertificateV1::Transfer(cert)) =
        &mut conflict.fastpay_version_fences[0].certificate
    else {
        unreachable!()
    };
    cert.owner_signature_hex.push('x');
    assert!(mirror.pending(&conflict).is_err());
    assert!(entries(&conflict).is_err());
    let mut missing = mirror.rows().clone();
    let body = missing.keys().find(|k| k[0] == 55).unwrap().clone();
    missing.remove(&body);
    assert!(decode(&missing).is_err());
    for remove_fence in [false, true] {
        let mut child = ledger.clone();
        let mut projection = mirror.clone();
        if remove_fence {
            child.fastpay_version_fences = Default::default();
        } else {
            child.fastpay_recovery_reveals = Default::default();
        }
        assert!(projection
            .advance(&mut child)
            .unwrap()
            .keys()
            .all(|k| k[0] != 55));
        assert_eq!(decode(projection.rows()).unwrap(), child);
        child.fastpay_version_fences = Default::default();
        child.fastpay_recovery_reveals = Default::default();
        assert_eq!(projection.advance(&mut child).unwrap()[&body], None);
        assert_eq!(projection.rows(), &entries(&child).unwrap());
    }
}
