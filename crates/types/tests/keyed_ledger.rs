#![cfg(feature = "keyed-ledger")]

use postfiat_types::keyed_ledger::{decode, entries, Mirror};
use postfiat_types::{Account, LedgerState};
use proptest::prelude::*;

proptest! {
    #[test]
    fn preserves_order_duplicates_and_net_changes(
        accounts in prop::collection::vec(("[a-z]{0,8}", any::<u64>()), 0..32),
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
        ledger.accounts.push(Account::new("insert", 123, None));
        ledger.collected_private_fees.insert("insert".into(), 0);
        ledger.fastswap_activation_height = None;
        mirror.advance(&mut ledger).unwrap();
        prop_assert_eq!(mirror.rows(), &entries(&ledger).unwrap());
        prop_assert_eq!(decode(mirror.rows()).unwrap(), ledger);
    }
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
            original[&vec![1, 0, 0, 0, 0, 0, 0, 0, 0]].clone(),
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
    assert_eq!(mirror.advance(&mut other).unwrap().len(), 4);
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

proptest! {
    #[test]
    fn round_trip_every_namespace(
        multiplicity in prop::collection::vec(0..4usize, 53),
        map_key in ".{0,12}",
    ) {
        // Each seed row is a typed, synthetic storage value. Consensus validity
        // is deliberately irrelevant to the storage bijection.
        let mut doc: serde_json::Value = serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
        let object = doc.as_object_mut().unwrap();
        let full: LedgerState = serde_json::from_value(serde_json::Value::Object(object.clone())).unwrap();
        let full_rows = entries(&full).unwrap();
        for (tag,field,kind) in postfiat_types::keyed_ledger::FIELDS {
            prop_assert!(full_rows.keys().any(|k| k[0] == *tag), "missing fixture for {}",field);
            if *kind == "certificate" { continue; }
            let n = multiplicity[usize::from(*tag)-1];
            let seed = object.get_mut(*field).unwrap();
            match *kind {
                "vector" | "certified vector" => {
                    let row = seed.as_array().unwrap()[0].clone();
                    *seed = serde_json::Value::Array(vec![row; n]);
                }
                "map" => {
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
        prop_assert_eq!(decode(&encoded).unwrap(), ledger);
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
fn certificate_changes_do_not_rewrite_metadata_and_orphans_fail() {
    let mut ledger: LedgerState =
        serde_json::from_str(include_str!("fixtures/all_ledger_fields.json")).unwrap();
    let mut mirror = Mirror::new(&mut ledger).unwrap();
    let certificate = ledger.fastpay_version_fences[0].certificate.take().unwrap();
    let delta = mirror.advance(&mut ledger).unwrap();
    let index = 0u64.to_be_bytes();
    let cert_key = [&[55u8][..], &index].concat();
    assert_eq!(delta, [(cert_key.clone(), None)].into_iter().collect());
    let mut rows = mirror.rows().clone();
    rows.remove(&[&[31u8][..], &index].concat());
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
