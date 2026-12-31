use super::blocks::*;
use super::slots::{
    IncompleteMarkStatus, RuleCatalog, SettingRule, SlotsEngine, CHECK_INTERVAL_MS as STEP,
};
use super::slots_tests::Network;
use super::tests::{chain, frame, six, subset, uniform, view, Schedule};
use super::wire::*;
use postfiat_crypto_provider::{
    bytes_to_hex, sha3_256_bytes, sha3_384_bytes, ML_DSA_87_SIGNATURE_BYTES,
};
use std::collections::{BTreeMap, VecDeque};

const NOON: u64 = 12 * 60 * 60 * 1000;
const W: u64 = 120_000;
const D: u64 = 900_000;
const ID: Digest = Digest([7; 48]);

// As in the slot tests, the injected coin provider accepts only the fixture keys.
fn check(point: &[u8; 96]) -> bool {
    *point == [0x81; 96] || *point == [0x82; 96]
}

fn content(different: bool) -> StartContent {
    let ids = &six().ids;
    let common = subset(ids, 1, 5);
    let mut validators = Vec::new();
    for i in 0..6 {
        let mut v = uniform(i);
        if different {
            let peers: Vec<_> = ids
                .iter()
                .copied()
                .filter(|&id| id != ids[(i + 1) % 6])
                .collect();
            v = view(ids[i], vec![common.clone(), subset(&peers, 1, 4)]);
        }
        validators.push(StartValidator {
            cobalt_public_key: six().public[i],
            public_key_for_blocks: six().public[(i + 1) % 6],
            bridge_public_key: [i as u8 + 1; 64],
            ledger_name: format!("v{}", i + 1),
            first_view: v.sign(&six().keys[i]).unwrap(),
        });
    }
    validators.sort_by_key(StartValidator::validator_id);
    let coin_keys = [0x81, 0x82]
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            let public_key = CoinKey::new([b; 96], &check).unwrap();
            let mut subsets = vec![common.clone(), subset(&ids[..5], 1, 4)];
            subsets.sort_by_key(|s| s.digest(&chain()));
            StartCoinKey {
                dealer: ids[i],
                subsets: subsets
                    .into_iter()
                    .map(|subset| StartCoinSubset {
                        subset,
                        commitment: vec![
                            public_key.clone(),
                            CoinKey::new([0x82; 96], &check).unwrap(),
                        ],
                    })
                    .collect(),
                public_key,
            }
        })
        .collect();
    StartContent {
        chain: chain(),
        validators,
        coin_keys,
        w_ms: W,
        d_ms: D,
    }
}

fn start() -> StartBlock {
    StartBlock::new(NOON - 6 * STEP, ID, content(false)).unwrap()
}

fn catalog() -> RuleCatalog {
    RuleCatalog {
        switches: BTreeMap::from([("upgrade".into(), false)]),
        settings: BTreeMap::from([(
            "fee".into(),
            SettingRule {
                initial: 0,
                min: 0,
                max: 100,
                required_switch: None,
                widened: None,
            },
        )]),
    }
}

fn capable() -> ProgramCapabilities {
    ProgramCapabilities {
        rule_switches: ["upgrade".into()].into(),
        settings: [("fee".into(), (0, 100))].into(),
    }
}

fn engine(start: &StartBlock, i: usize) -> SlotsEngine<'static> {
    engine_with_check(start, i, &check)
}

fn engine_with_check<'a>(start: &StartBlock, i: usize, check: CheckCoinKey<'a>) -> SlotsEngine<'a> {
    let v = start
        .content
        .validators
        .iter()
        .find(|v| v.validator_id() == six().ids[i])
        .unwrap();
    SlotsEngine::new(
        v.first_view.view().clone(),
        &six().keys[i],
        &six().public,
        start.genesis(catalog()),
        check,
    )
    .unwrap()
}

fn state(start: &StartBlock) -> BlockReplayState {
    BlockReplayState::new(
        start.clone(),
        catalog().switches,
        [("fee".into(), 0)].into(),
    )
    .unwrap()
}

fn fee(value: u64) -> AmendmentBody {
    AmendmentBody::Setting {
        name: "fee".into(),
        value,
    }
}

fn switch(enabled: bool) -> AmendmentBody {
    AmendmentBody::RuleSwitch {
        name: "upgrade".into(),
        enabled,
    }
}

fn amendment(slot: u64, previous: Digest, body: AmendmentBody) -> Amendment {
    Amendment {
        chain: chain(),
        slot,
        previous,
        body,
    }
}

fn block(height: u64, x_ms: u64, z_ms: u64, listed: Vec<ListedAmendment>) -> CobaltBlock {
    CobaltBlock {
        height,
        x_ms,
        fields: CobaltBlockFields { z_ms, listed },
    }
}

fn entries(first: u64, changes: Vec<AmendmentBody>) -> Vec<ListedAmendment> {
    let mut previous = ID;
    changes
        .into_iter()
        .enumerate()
        .map(|(i, body)| {
            let amendment = amendment(i as u64 + 1, previous, body);
            previous = amendment.digest().unwrap();
            ListedAmendment {
                time_ms: first + i as u64 * STEP,
                amendment,
            }
        })
        .collect()
}

#[test]
fn appendix_a_exact_bytes_digests_and_embedded_objects() {
    let c = content(true);
    let mut bytes = chain().encode();
    bytes.extend([0, 6]);
    for v in &c.validators {
        assert_eq!(v.validator_id().0, sha3_256_bytes(&v.cobalt_public_key));
        bytes.extend(v.cobalt_public_key);
        bytes.extend(v.public_key_for_blocks);
        bytes.extend(v.bridge_public_key);
        bytes.push(2);
        bytes.extend(v.ledger_name.as_bytes());
        bytes.extend(v.first_view.encode());
    }
    bytes.extend([0, 2]);
    for k in &c.coin_keys {
        bytes.extend(k.dealer.0);
        bytes.extend(k.public_key.as_bytes());
        bytes.extend([0, 2]);
        for s in &k.subsets {
            bytes.extend(s.subset.encode());
            bytes.extend(k.public_key.as_bytes());
            bytes.extend([0x82; 96]);
        }
    }
    bytes.extend(W.to_be_bytes());
    bytes.extend(D.to_be_bytes());
    assert_eq!(bytes, c.encode().unwrap());
    let decoded = StartContent::decode(&bytes, &check).unwrap();
    assert_eq!(decoded, c);
    assert_eq!(decoded.digest(), c.digest());
    let genesis = StartBlock::new(NOON, ID, decoded)
        .unwrap()
        .genesis(catalog());
    assert_eq!(genesis.initial_coin_subsets.len(), c.coin_keys.len());
    for key in &c.coin_keys {
        assert!(genesis.initial_coin_subsets[&key.public_key]
            .iter()
            .eq(key.subsets.iter().map(|s| &s.subset)));
    }
    let tagged = [b"postfiat.cobalt.start-content.v2\0".as_slice(), &bytes].concat();
    assert_eq!(c.digest().0, sha3_384_bytes(&tagged));
    assert_eq!(
        StartContent::decode(&bytes, &|_| false),
        Err(Error::InvalidKey)
    );
    let end = bytes.len();
    let mut bad = bytes.clone();
    bad[end - 17] ^= 1;
    assert_eq!(StartContent::decode(&bad, &check), Err(Error::InvalidKey));
    assert!(StartContent::decode(&bytes[..end - 1], &check).is_err());
    bytes.push(0);
    assert_eq!(
        StartContent::decode(&bytes, &check),
        Err(Error::TrailingBytes)
    );

    let listed = entries(
        NOON,
        vec![
            switch(true),
            fee(1),
            AmendmentBody::Validator {
                id: six().ids[3],
                action: ValidatorAction::Remove,
            },
            AmendmentBody::RemoveCoinKey {
                dealer: c.coin_keys[0].dealer,
                key: c.coin_keys[0].public_key.clone(),
            },
        ],
    );
    let fields = CobaltBlockFields {
        z_ms: NOON + 3 * STEP,
        listed,
    };
    let mut bytes = fields.z_ms.to_be_bytes().to_vec();
    bytes.extend([0, 4]);
    for e in &fields.listed {
        bytes.extend(e.time_ms.to_be_bytes());
        bytes.extend(e.amendment.encode().unwrap());
    }
    assert_eq!(bytes, fields.encode().unwrap());
    assert_eq!(CobaltBlockFields::decode(&bytes, &check).unwrap(), fields);
    assert!(CobaltBlockFields::decode(&bytes[..bytes.len() - 1], &check).is_err());
    bytes.push(0);
    assert_eq!(
        CobaltBlockFields::decode(&bytes, &check),
        Err(Error::TrailingBytes)
    );
    let mut swapped = fields.clone();
    swapped.listed.swap(0, 1);
    assert_eq!(swapped.encode(), Err(Error::WrongSlot));
    let mut repeated = fields.z_ms.to_be_bytes().to_vec();
    repeated.extend([0, 2]);
    let first = &fields.listed[0];
    for _ in 0..2 {
        repeated.extend(first.time_ms.to_be_bytes());
        repeated.extend(first.amendment.encode().unwrap());
    }
    assert_eq!(
        CobaltBlockFields::decode(&repeated, &check),
        Err(Error::WrongSlot)
    );
}

#[test]
fn cob17_empty_amendment_list_votes_cover_the_count_without_z() {
    assert_eq!(encode_amendment_list(&[]).unwrap(), [0, 0]);
    assert!(decode_amendment_list(&[0, 0], &check).unwrap().is_empty());
    let expected = Digest(sha3_384_bytes(b"postfiat.cobalt.amendments.v2\0\0\0"));
    assert_eq!(bytes_to_hex(&expected.0), "e0232aebef5a7d50ade41e7dbbd9f733e8183d92414a5f7760432355b2f765e009c36d5fab8df17a08cc7cf0198ce1c7");
    assert_eq!(amendment_list_digest(&[]), Ok(expected));
    for z in [NOON, NOON + STEP] {
        let b = block(1, NOON + W + STEP, z, vec![]);
        assert_eq!(b.amendment_list_digest(), Ok(expected));
    }
}

#[test]
fn cob17_amendment_list_votes_cover_ordered_times_and_full_amendments_without_z() {
    let listed = entries(NOON, vec![switch(true), fee(17)]);
    let mut bytes = vec![0, 2];
    bytes.extend(NOON.to_be_bytes());
    bytes.extend(listed[0].amendment.encode().unwrap());
    bytes.extend((NOON + STEP).to_be_bytes());
    bytes.extend(listed[1].amendment.encode().unwrap());
    assert_eq!(encode_amendment_list(&listed).unwrap(), bytes);
    assert_eq!(decode_amendment_list(&bytes, &check).unwrap(), listed);
    let tagged = [b"postfiat.cobalt.amendments.v2\0".as_slice(), &bytes].concat();
    let expected = Digest(sha3_384_bytes(&tagged));
    assert_eq!(bytes_to_hex(&expected.0), "5d85732756e0169d3a2b9a27dae13e0493753742d71f8d9a5e1d1327c6bb1f0a5bfd3a1fe16fead3826137bde8a60539");
    for z in [NOON + STEP, NOON + 2 * STEP] {
        let b = block(1, NOON + W + 2 * STEP, z, listed.clone());
        assert_eq!(b.amendment_list_digest(), Ok(expected));
        assert_eq!(&b.fields.encode().unwrap()[8..], bytes);
    }
    let mut changed = listed;
    changed[1].time_ms += STEP;
    assert_ne!(amendment_list_digest(&changed).unwrap(), expected);
    changed.reverse();
    assert_eq!(amendment_list_digest(&changed), Err(Error::WrongSlot));
    assert!(decode_amendment_list(&bytes[..bytes.len() - 1], &check).is_err());
    bytes.push(0);
    assert_eq!(
        decode_amendment_list(&bytes, &check),
        Err(Error::TrailingBytes)
    );
}

#[test]
fn oversized_lists_fields_and_start_are_rejected_before_parsing() {
    let mut bytes = vec![0; MAX_MESSAGE_BYTES + 1];
    let reject_key = |_: &[u8; 96]| panic!("oversized input reached a key check");
    let large = Error::MessageTooLarge;
    assert_eq!(
        decode_amendment_list(&bytes, &reject_key),
        Err(large.clone())
    );
    // Removing Z leaves a list below the cap, so the outer check matters.
    assert_eq!(
        CobaltBlockFields::decode(&bytes, &reject_key),
        Err(large.clone())
    );
    let encoded = content(false).encode().unwrap();
    bytes[..encoded.len()].copy_from_slice(&encoded);
    postfiat_crypto_provider::take_signature_verifications();
    assert_eq!(StartContent::decode(&bytes, &reject_key), Err(large));
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
}

#[test]
fn start_checks_each_signed_view_once_and_rechecks_its_owner_on_reassembly() {
    use postfiat_crypto_provider::take_signature_verifications;
    let bytes = content(false).encode().unwrap();
    take_signature_verifications();
    let decoded = StartContent::decode(&bytes, &check).unwrap();
    assert_eq!(
        take_signature_verifications(),
        decoded.validators.len() as u64
    );
    let mut start = StartBlock::new(NOON, ID, decoded).unwrap();
    assert_eq!(take_signature_verifications(), 0);
    start.content.validators[0].first_view = start.content.validators[1].first_view.clone();
    assert_eq!(start.content.validate(NOON), Err(Error::WrongSigner));
    assert_eq!(
        StartBlock::new(NOON, ID, start.content),
        Err(Error::WrongSigner)
    );
}

#[test]
fn fpay33_empty_ledger_name_is_rejected_on_wire_and_at_start() {
    let mut c = content(false);
    let mut bytes = c.encode().unwrap();
    let name = c.chain.encode().len() + 2 + 2 * c.validators[0].cobalt_public_key.len() + 64;
    bytes.splice(name..=name + c.validators[0].ledger_name.len(), [0]);
    assert_eq!(StartContent::decode(&bytes, &check), Err(Error::Length));
    c.validators[0].ledger_name.clear();
    assert_eq!(c.encode(), Err(Error::Length));
    assert_eq!(StartBlock::new(NOON, ID, c), Err(Error::Length));
}

#[test]
fn start_content_allows_identity_only_for_higher_coin_coefficients() {
    let mut bytes = [0; 96];
    bytes[0] = 0xc0;
    let identity = CoinKey::coefficient(bytes).unwrap();
    let mut c = content(false);
    c.coin_keys[0].subsets[0].commitment[1] = identity.clone();
    assert_eq!(
        StartContent::decode(&c.encode().unwrap(), &check).unwrap(),
        c
    );
    let key = c.coin_keys.last_mut().unwrap();
    key.public_key = identity.clone();
    for s in &mut key.subsets {
        s.commitment[0] = identity.clone();
    }
    assert_eq!(c.encode(), Err(Error::InvalidKey));
}

#[test]
fn cob21_start_content_accepts_255_and_rejects_256_distinct_validators() {
    use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87};

    let mut c = content(false);
    let common = c.coin_keys[0].subsets[0].subset.clone();
    let validator = |i: u8| {
        let signer = signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap();
        let owner = ValidatorId::from_public_key(&signer.public_key).unwrap();
        let public = signer.public_key.as_slice().try_into().unwrap();
        let mut bridge_key = [1u8; 64];
        bridge_key[0] = i;
        StartValidator {
            cobalt_public_key: public,
            public_key_for_blocks: public,
            bridge_public_key: bridge_key,
            ledger_name: format!("v{}", usize::from(i) + 1),
            first_view: view(owner, vec![common.clone(), subset(&[owner], 0, 1)])
                .sign(&signer)
                .unwrap(),
        }
    };
    c.validators.extend((6..255).map(validator));
    c.validators
        .sort_by_cached_key(StartValidator::validator_id);
    assert_eq!(c.validators.len(), 255);
    c.validate(NOON).unwrap();
    let mut bytes = c.encode().unwrap();
    assert_eq!(StartContent::decode(&bytes, &check).unwrap(), c);

    c.validators.push(validator(255));
    c.validators
        .sort_by_cached_key(StartValidator::validator_id);
    assert_eq!(c.validate(NOON), Err(Error::InvalidGenesis));
    assert_eq!(c.encode(), Err(Error::InvalidGenesis));
    let offset = c.chain.encode().len();
    for count in [0u16, 256] {
        bytes[offset..offset + 2].copy_from_slice(&count.to_be_bytes());
        assert_eq!(
            StartContent::decode(&bytes, &check),
            Err(Error::InvalidGenesis)
        );
    }
}

#[test]
fn cob21_rejects_noncanonical_content_bad_signatures_and_unsound_numbers() {
    let c = content(false);
    let first = &c.validators[0];
    let key = &c.coin_keys[0];
    let cases: &[fn(&mut StartContent)] = &[
        |c| c.validators.clear(),
        |c| c.validators.reverse(),
        |c| c.validators[1] = c.validators[0].clone(),
        |c| c.validators[1].public_key_for_blocks = c.validators[0].public_key_for_blocks,
        |c| c.validators[1].bridge_public_key = c.validators[0].bridge_public_key,
        |c| c.validators[0].bridge_public_key = [0; 64],
        |c| c.validators[0].ledger_name = "é".into(),
        |c| c.validators[0].ledger_name = "x".repeat(256),
        |c| c.coin_keys.clear(),
        |c| c.coin_keys.reverse(),
        |c| c.coin_keys[1] = c.coin_keys[0].clone(),
        |c| c.coin_keys[0].subsets.clear(),
        |c| c.coin_keys[0].subsets.reverse(),
        |c| c.coin_keys[0].subsets[0] = c.coin_keys[0].subsets[1].clone(),
        |c| c.coin_keys[0].subsets[0].commitment.clear(),
        |c| c.coin_keys[0].subsets[0].commitment.reverse(),
    ];
    for change in cases {
        let mut bad = c.clone();
        change(&mut bad);
        assert!(bad.validate(NOON).is_err());
        assert!(bad.encode().is_err());
    }
    let mut bad = c.clone();
    bad.coin_keys[0].dealer = ValidatorId([9; 32]);
    assert!(bad.validate(NOON).is_err());

    // COB-21 (3): every member of a coin subset or first view must be a start
    // validator, and each first view must contain a subset of each coin key.
    let outsider = ValidatorId([0xaa; 32]);
    let mut outsider_coin_members = six().ids[..5].to_vec();
    outsider_coin_members.push(outsider);
    let outsider_coin = subset(&outsider_coin_members, 1, 5);
    let mut bad_coin_member = c.clone();
    bad_coin_member.coin_keys[0].subsets.push(StartCoinSubset {
        subset: outsider_coin,
        commitment: c.coin_keys[0].subsets[0].commitment.clone(),
    });
    bad_coin_member.coin_keys[0]
        .subsets
        .sort_by_key(|s| s.subset.digest(&chain()));
    assert_eq!(bad_coin_member.validate(NOON), Err(Error::InvalidGenesis));
    let wire = bad_coin_member.encode().unwrap();
    postfiat_crypto_provider::take_signature_verifications();
    assert_eq!(
        StartContent::decode(&wire, &check),
        Err(Error::InvalidGenesis)
    );
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);

    let owner0 = six()
        .ids
        .iter()
        .position(|&id| id == first.validator_id())
        .unwrap();
    let mut bad_view_member = c.clone();
    bad_view_member.validators[0].first_view = view(
        six().ids[owner0],
        vec![
            c.coin_keys[0].subsets[0].subset.clone(),
            subset(&[six().ids[owner0], outsider], 0, 2),
        ],
    )
    .sign(&six().keys[owner0])
    .unwrap();
    assert_eq!(bad_view_member.validate(NOON), Err(Error::InvalidGenesis));
    let wire = bad_view_member.encode().unwrap();
    postfiat_crypto_provider::take_signature_verifications();
    assert_eq!(
        StartContent::decode(&wire, &check),
        Err(Error::InvalidGenesis)
    );
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);

    // Same members with different (t, q) numbers is a different subset (COB-1).
    let mut missing_coin_subset = c.clone();
    missing_coin_subset.validators[0].first_view =
        view(six().ids[owner0], vec![subset(&six().ids, 0, 6)])
            .sign(&six().keys[owner0])
            .unwrap();
    assert_eq!(
        missing_coin_subset.validate(NOON),
        Err(Error::InvalidGenesis)
    );
    let wire = missing_coin_subset.encode().unwrap();
    postfiat_crypto_provider::take_signature_verifications();
    assert_eq!(
        StartContent::decode(&wire, &check),
        Err(Error::InvalidGenesis)
    );
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
    for (w_ms, d_ms) in [
        (0, D),
        (W, 0),
        (W - 1, D),
        (W, D + 1),
        (NOON - D, D),
        (u64::MAX / STEP * STEP, STEP),
    ] {
        let bad = StartContent {
            w_ms,
            d_ms,
            ..c.clone()
        };
        assert_eq!(bad.validate(NOON), Err(Error::InvalidTime));
    }
    let i = six()
        .ids
        .iter()
        .position(|&id| id == first.validator_id())
        .unwrap();
    for mut v in [uniform(i), uniform((i + 1) % 6)] {
        let owner = six().ids.iter().position(|id| *id == v.owner).unwrap();
        if owner == i {
            v.first_slot = 2;
        }
        let mut bad = c.clone();
        bad.validators[0].first_view = v.sign(&six().keys[owner]).unwrap();
        assert!(bad.validate(NOON).is_err());
    }
    let mut bad = c.clone();
    let mut other = uniform(i);
    other.chain.protocol_version += 1;
    bad.validators[0].first_view = other.sign(&six().keys[i]).unwrap();
    assert_eq!(bad.validate(NOON), Err(Error::WrongChain));

    let bytes = c.encode().unwrap();
    let offset = chain().encode().len() + 2;
    let width = 2 * 2592 + 64 + 3 + first.first_view.encode().len();
    let mut bad = bytes.clone();
    bad[offset + width - ML_DSA_87_SIGNATURE_BYTES] ^= 1;
    assert!(matches!(
        StartContent::decode(&bad, &check),
        Err(Error::Signature(_))
    ));
    let mut bad = bytes.clone();
    bad.copy_within(offset..offset + width, offset + width);
    assert!(StartContent::decode(&bad, &check).is_err());
    let coin = offset + width * 6 + 2;
    let subset = coin + 32 + 96 + 2;
    let mut bad = bytes.clone();
    bad[subset + 2..subset + 4].copy_from_slice(&u16::MAX.to_be_bytes());
    assert!(StartContent::decode(&bad, &check).is_err());
    let mut bad = bytes.clone();
    let point = subset + key.subsets[0].subset.encode().len();
    bad[point..point + 96].fill(0x82);
    assert_eq!(StartContent::decode(&bad, &check), Err(Error::InvalidKey));
    for index in [offset - 2, coin - 2, subset - 2] {
        let mut bad = bytes.clone();
        bad[index..index + 2].fill(0);
        assert!(StartContent::decode(&bad, &check).is_err());
    }
}

#[test]
fn cob17_fastpay_settings_count_after_words_for_the_next_eligible_handover() {
    let start = start();
    let t = start.first_check_t_ms();
    let initial = [("max_bytes".into(), 2_000_000), ("fee".into(), 0)].into();
    let mut s = BlockReplayState::new(start.clone(), BTreeMap::new(), initial).unwrap();
    assert_eq!(s.fastpay_settings["max_bytes"], 2_000_000);
    assert!(!s.settings.contains_key("max_bytes"));
    let listed = entries(
        t,
        vec![
            AmendmentBody::Setting {
                name: "max_bytes".into(),
                value: 3_000_000,
            },
            fee(17),
        ],
    );
    let z = t + STEP;
    let b = block(1, z + W, z, listed.clone());
    let effects = s.apply_block(&b).unwrap();
    assert_eq!(effects.settings_at_start, listed[1..]);
    assert_eq!(effects.fastpay_settings_at_end, listed[..1]);
    assert_eq!(s.settings, [("fee".into(), 17)].into());
    assert_eq!(s.fastpay_settings, [("max_bytes".into(), 3_000_000)].into());
    assert_eq!(s.unknown_effective_changes(&capable())[0].slot, 1);
    assert_eq!(FastPayPhase::Open.epoch_for_end_changes(7), Some(8));
    assert_eq!(FastPayPhase::Closing.epoch_for_end_changes(7), Some(9));
    assert_eq!(FastPayPhase::Handover.epoch_for_end_changes(7), Some(9));
    assert_eq!(
        FastPayPhase::Handover.epoch_for_end_changes(u64::MAX - 1),
        None
    );
    assert_eq!(
        s.apply_block(&block(2, b.x_ms + 1, z, vec![])).unwrap(),
        AppliedBlockEffects::default()
    );
}

#[test]
fn cob15_fastpay_settings_wait_for_lower_switches_before_counting_at_end() {
    let start = start();
    let t = start.first_check_t_ms();
    let mut s = state(&start);
    let listed = entries(
        t,
        vec![
            switch(true),
            AmendmentBody::Setting {
                name: "max_work".into(),
                value: 8192,
            },
            fee(9),
        ],
    );
    let z = t + 2 * STEP;
    let blocks = [
        block(1, z + W, z, listed.clone()),
        block(2, t + W + D, z, vec![]),
    ];
    assert_eq!(
        s.apply_block(&blocks[0]).unwrap(),
        AppliedBlockEffects::default()
    );
    assert!(s.fastpay_settings.is_empty());
    let effects = s.apply_block(&blocks[1]).unwrap();
    assert_eq!(effects.rule_switches_at_start, listed[..1]);
    assert_eq!(effects.settings_at_start, listed[2..]);
    assert_eq!(effects.fastpay_settings_at_end, listed[1..2]);
    assert_eq!(s.fastpay_settings["max_work"], 8192);
    assert_eq!(
        s,
        replay_from_start(
            start,
            catalog().switches,
            [("fee".into(), 0)].into(),
            &blocks
        )
        .unwrap()
    );
}

#[test]
fn each_setting_waits_for_exactly_the_lower_late_switches() {
    let start = start();
    let mut s = state(&start);
    let t = start.first_check_t_ms();
    let listed = entries(t, vec![switch(true), fee(1), switch(false), fee(2)]);
    let z = t + 3 * STEP;
    s.apply_block(&block(1, z + W, z, listed.clone())).unwrap();
    assert_eq!(s.waiting, listed);
    let due = t + W + D;
    let effects = s.apply_block(&block(2, due, z, vec![])).unwrap();
    assert_eq!(s.settings["fee"], 1);
    assert!(s.rule_switches["upgrade"]);
    assert_eq!(effects.settings_at_start, listed[1..2]);
    assert_eq!(s.waiting, listed[2..]);
    s.apply_block(&block(3, due + 2 * STEP, z, vec![])).unwrap();
    assert_eq!(s.settings["fee"], 2);
    assert!(!s.rule_switches["upgrade"]);
    assert!(s.waiting.is_empty());
}

// COB-19 proof arrival without participating in the original proposal.
fn proof(n: &mut SlotsEngine<'_>, entry: &ListedAmendment) {
    let a = &entry.amendment;
    n.receive(&frame(1, a.slot, MessageBody::Init(a.clone())))
        .unwrap();
    proof_without_text(n, entry);
}

fn proof_without_text(n: &mut SlotsEngine<'_>, entry: &ListedAmendment) {
    let a = &entry.amendment;
    let amendment_digest = a.digest().unwrap();
    let value = Value {
        amendment_digest,
        time: entry.time_ms,
    };
    for body in [
        MessageBody::Accept {
            amendment_digest,
            time: entry.time_ms,
        },
        MessageBody::ValueFinish { round: 0, value },
        MessageBody::BinaryFinish {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
    ] {
        for i in 1..5 {
            n.receive(&frame(i, a.slot, body.clone())).unwrap();
        }
    }
    assert_eq!(n.ratified()[&a.slot], value);
}

fn complete(n: &mut SlotsEngine<'_>, t: u64) {
    for i in 1..6 {
        n.receive(&frame(
            i,
            0,
            MessageBody::Check {
                time: t,
                pairs: vec![],
            },
        ))
        .unwrap();
    }
}

#[test]
fn voting_rejects_excess_and_wrong_entries_before_any_key_checks() {
    let start = start();
    let t = start.first_check_t_ms();
    let checks = std::cell::Cell::new(0);
    let count = |point: &[u8; 96]| {
        checks.set(checks.get() + 1);
        check(point)
    };
    let mut n = engine_with_check(&start, 0, &count);
    let s = state(&start);
    let key = &start.content.coin_keys[0];
    let removal = AmendmentBody::RemoveCoinKey {
        dealer: key.dealer,
        key: key.public_key.clone(),
    };
    let entry = entries(t, vec![removal]).pop().unwrap();
    let mut b = block(1, t + W, t, vec![entry.clone(); u16::MAX as usize]);
    let mismatch = VoteOutcome::Refuse(BlockVoteRefusal::ListMismatch);
    checks.set(0);
    assert_eq!(may_vote(&n, &s, &capable(), &b), mismatch);
    assert_eq!(checks.get(), 0);

    let list = entries(t, vec![fee(1), fee(2)]);
    for e in &list {
        proof(&mut n, e);
    }
    complete(&mut n, t);
    checks.set(0);
    // Two ratifications exist, but only one falls within this window.
    for len in [2, 1] {
        b.fields.listed.truncate(len);
        assert_eq!(may_vote(&n, &s, &capable(), &b), mismatch);
        assert_eq!(checks.get(), 0);
    }
    // The first entry really would invoke the provider during validation.
    state(&start).apply_checked(&b, Some(&count)).unwrap();
    assert_eq!(checks.get(), 1);
}

#[test]
fn removal_checks_the_active_key_and_dealer_before_vote_or_replay() {
    let start = start();
    let t = start.first_check_t_ms();
    let first = &start.content.coin_keys[0];
    let second = &start.content.coin_keys[1];
    let removal = |key: &StartCoinKey| AmendmentBody::RemoveCoinKey {
        dealer: key.dealer,
        key: key.public_key.clone(),
    };
    let missing = CoinKey::new([0x83; 96], &|_| true).unwrap();
    for changes in [
        vec![AmendmentBody::RemoveCoinKey {
            dealer: first.dealer,
            key: missing,
        }],
        vec![AmendmentBody::RemoveCoinKey {
            dealer: second.dealer,
            key: first.public_key.clone(),
        }],
        vec![removal(first), removal(first)],
        vec![removal(first), removal(second)],
    ] {
        let mut s = state(&start);
        let z = t + STEP;
        let bad = block(1, z + W, z, entries(t, changes));
        // Reach the key checks with a complete, exactly matching proof
        // list, even for a text we would reject on receipt.
        let mut n = engine(&start, 0);
        for entry in &bad.fields.listed {
            proof_without_text(&mut n, entry);
        }
        complete(&mut n, t);
        complete(&mut n, z);
        assert_eq!(
            may_vote(&n, &s, &capable(), &bad),
            VoteOutcome::Refuse(BlockVoteRefusal::InvalidBlock(
                BlockApplyError::InvalidCoinKey
            ))
        );
        assert_eq!(s.apply_block(&bad), Err(BlockApplyError::InvalidCoinKey));
        assert_eq!(s, state(&start));
    }
    // A final block can arrive before the local slot proof.
    let mut s = state(&start);
    s.apply_block(&block(1, t + W, t, entries(t, vec![removal(first)])))
        .unwrap();
    assert_eq!(s.coin_keys, [second.public_key.clone()].into());
    for key in [first, second] {
        let mut list = entries(t, vec![removal(first), removal(key)]);
        let bad = block(2, t + STEP + W, t + STEP, list.split_off(1));
        assert_eq!(s.apply_block(&bad), Err(BlockApplyError::InvalidCoinKey));
        assert_eq!(s.last_height, 1);
        assert_eq!(s.coin_keys, [second.public_key.clone()].into());
    }
}

#[test]
fn replay_rejects_empty_and_duplicate_start_key_books() {
    let mut duplicate = start();
    duplicate.content.coin_keys[1] = duplicate.content.coin_keys[0].clone();
    let mut empty = start();
    empty.content.coin_keys.clear();
    for bad in [duplicate, empty] {
        assert!(replay_history(bad.clone(), BTreeMap::new(), BTreeMap::new(), &[]).is_err());
        assert!(replay_from_start(bad, BTreeMap::new(), BTreeMap::new(), &[]).is_err());
    }
}

#[test]
fn pending_requires_current_prefix_coverage_and_ratifications_through_z() {
    let start = start();
    let s = state(&start);
    let t = start.first_check_t_ms();
    let mut n = engine(&start, 0);
    complete(&mut n, t);
    let mut cache = ReproposalCache::default();
    let old = cache.propose_block(&n, &s, 1, t + W).unwrap();
    assert_eq!(old.fields.z_ms, t);
    assert!(old.fields.listed.is_empty());
    let list = entries(t, vec![fee(1), fee(2)]);
    proof(&mut n, &list[0]);
    let fresh = cache.propose_block(&n, &s, 1, t + W + 1).unwrap();
    assert_eq!(fresh.fields.listed, list[..1]);
    assert_eq!(may_vote(&n, &s, &capable(), &fresh), VoteOutcome::Vote);
    proof(&mut n, &list[1]);
    complete(&mut n, t + STEP);
    assert_eq!(cache.propose_block(&n, &s, 1, t + W + STEP).unwrap(), fresh);

    // A restored cache cannot supply CHECKs the receiving engine lacks.
    let behind = engine(&start, 0);
    let mut restored = ReproposalCache::restore(old);
    let lower = restored.propose_block(&behind, &s, 1, t + W).unwrap();
    assert_eq!(lower.fields.z_ms, t - STEP);
    let mut wrong = s.clone();
    wrong.start.id = Digest([42; 48]);
    assert_eq!(
        cache.propose_block(&n, &wrong, 1, t + W),
        Err(BlocksStopped)
    );
    assert!(cache.pending().is_none());
}

#[test]
fn incomplete_mark_counts_distinct_signers_and_names_the_lowest_unratified_pair() {
    let start = StartBlock::new(NOON, ID, content(true)).unwrap();
    let mut n = engine(&start, 0);
    let t = start.first_check_t_ms();
    let first = entries(t, vec![fee(1)]).remove(0);
    proof(&mut n, &first);
    n.mark_block_final(t, [(1, n.ratified()[&1])]).unwrap();
    let time = t + STEP;
    complete(&mut n, time + STEP);
    let check = frame(
        1,
        0,
        MessageBody::Check {
            time,
            pairs: vec![(1, ID), (7, ID), (9, ID)],
        },
    );
    n.receive(&check).unwrap();
    n.receive(&check).unwrap();
    let gap = IncompleteMarkStatus {
        time_ms: time,
        check_signers: 1,
        blocking_slot: Some(7),
    };
    assert_eq!(n.first_incomplete_mark(), Some(gap));
    for i in 2..6 {
        n.receive(&frame(
            i,
            0,
            MessageBody::Check {
                time,
                pairs: vec![],
            },
        ))
        .unwrap();
    }
    // Five CHECKs, but only four usable by the six-member subset.
    assert_eq!(
        n.first_incomplete_mark(),
        Some(IncompleteMarkStatus {
            check_signers: 5,
            ..gap
        })
    );
    n.tick(time).unwrap();
    // Now each subset can omit the signer with the unratified pairs.
    assert_eq!(n.first_incomplete_mark().unwrap().time_ms, time + 2 * STEP);
}

#[test]
fn only_verified_future_checks_identify_a_peer_for_diagnostics() {
    let start = start();
    let mut n = engine(&start, 0);
    let time = start.first_check_t_ms() + 1_200_000;
    let mut bytes = frame(
        1,
        0,
        MessageBody::Check {
            time,
            pairs: vec![],
        },
    );
    let relay = six().ids[2];
    let msg = n.discarded_gossip(relay, &bytes).unwrap();
    assert_eq!(msg.sender, six().ids[1]);
    assert!(matches!(msg.body, MessageBody::Check { time: t, .. } if t == time));
    n.receive(&bytes).unwrap();
    assert_eq!(n.check_times_since(time).count(), 0);
    *bytes.last_mut().unwrap() ^= 1;
    assert!(n.discarded_gossip(relay, &bytes).is_none());
}

#[test]
fn remaining_time_tracks_the_proposal_limit_final_floor_and_signed_deadline() {
    let start = start();
    let mut s = state(&start);
    let mut n = engine(&start, 0);
    let t = start.first_check_t_ms();
    complete(&mut n, t);
    complete(&mut n, t + 2 * STEP);
    let gap = n.first_incomplete_time();
    assert_eq!(gap, Some(t + STEP));
    for x in [t + W - 1, t + W, t + W + D] {
        let z = propose_block(&n, &s, 1, x).unwrap().fields.z_ms;
        assert_eq!(s.remaining_time_ms(x, gap), i128::from(z + W + D - x));
    }
    assert_eq!(s.remaining_time_ms(t + W + D + 1, gap), -1);
    assert_eq!(
        s.remaining_time_ms(u64::MAX, gap),
        i128::from(t + W + D) - i128::from(u64::MAX)
    );
    s.apply_block(&block(1, t + W, t, vec![])).unwrap();
    assert_eq!(s.remaining_time_ms(0, gap), i128::from(t + W + D));
    let top = (u64::MAX - W) / STEP * STEP;
    assert_eq!(
        s.remaining_time_ms(u64::MAX, None),
        i128::from(top + W) + i128::from(D) - i128::from(u64::MAX)
    );
}

#[test]
fn cob17_exact_window_start_rounding_and_checked_time_arithmetic() {
    let start = StartBlock::new(NOON + STEP - 1, ID, content(false)).unwrap();
    assert_eq!(start.z_ms, NOON - W);
    assert_eq!(start.first_check_t_ms(), NOON + STEP);
    assert_eq!(
        StartBlock::new(u64::MAX, ID, content(false)),
        Err(Error::InvalidTime)
    );
    let mut s = state(&start);
    let n = engine(&start, 0);
    let latest = propose_block(&n, &s, 1, NOON + 2 * STEP).unwrap();
    assert_eq!(latest.fields.z_ms, NOON + 2 * STEP - W);
    let valid = block(1, NOON + D, start.z_ms, vec![]);
    assert_eq!(may_vote(&n, &s, &capable(), &valid), VoteOutcome::Vote);
    use BlockApplyError::*;
    for (h, x, z, error) in [
        (2, NOON + D, start.z_ms, WrongHeight),
        (1, start.x_ms, start.z_ms, StaleTime),
        (1, NOON + D, start.z_ms + 1, InvalidZ),
        (1, NOON + STEP, start.z_ms - STEP, DecreasingZ),
        (1, NOON + STEP, start.z_ms + 2 * STEP, BeforeWindow),
        (1, NOON + D + 1, start.z_ms, AfterWindow),
        (1, u64::MAX, u64::MAX / STEP * STEP, BeforeWindow),
    ] {
        let b = block(h, x, z, vec![]);
        assert_eq!(
            may_vote(&n, &s, &capable(), &b),
            VoteOutcome::Refuse(BlockVoteRefusal::InvalidBlock(error.clone()))
        );
        assert_eq!(s.apply_block(&b), Err(error));
        assert_eq!(s, state(&start));
    }
    let top = (u64::MAX - W) / STEP * STEP;
    let mut high = state(&StartBlock::new(top - STEP, ID, content(false)).unwrap());
    high.apply_block(&block(1, u64::MAX, top, entries(top, vec![switch(true)])))
        .unwrap();
    assert_eq!(high.waiting.len(), 1);
    assert!(!high.rule_switches["upgrade"]);
}

#[test]
fn prefix_coverage_requires_matching_proofs_and_never_jumps_a_hole() {
    let start = start();
    let mut s = state(&start);
    let mut n = engine(&start, 0);
    let t = start.first_check_t_ms();
    let list = entries(t, vec![fee(1), fee(2)]);
    let b = block(1, t + W + STEP, t + STEP, list.clone());
    let mut empty = s.clone();
    empty.apply_block(&block(1, t + W, t, vec![])).unwrap();
    s.apply_block(&b).unwrap();
    let next = block(2, b.x_ms + 1, b.fields.z_ms, vec![]);
    let refuses = |n: &SlotsEngine<'_>, s: &BlockReplayState| {
        assert!(matches!(
            may_vote(n, s, &capable(), &next),
            VoteOutcome::Refuse(BlockVoteRefusal::ChainDivergence { .. })
        ))
    };
    refuses(&n, &s);
    for e in &list {
        proof(&mut n, e);
    }
    refuses(&n, &empty);
    for change in [false, true] {
        let mut wrong = state(&start);
        let mut altered = b.clone();
        let e = &mut altered.fields.listed[0];
        if change {
            e.time_ms += STEP;
        } else {
            e.amendment.body = fee(3);
        }
        wrong.apply_block(&altered).unwrap();
        refuses(&n, &wrong);
        assert_eq!(propose_block(&n, &wrong, 2, next.x_ms), Err(BlocksStopped));
    }
    assert_eq!(may_vote(&n, &s, &capable(), &next), VoteOutcome::Vote);
    assert_eq!(
        s.apply_block(&block(2, next.x_ms, t + STEP, list.clone())),
        Err(BlockApplyError::SlotOrder)
    );
    let mut initial = state(&start);
    complete(&mut n, t + STEP);
    assert_eq!(
        may_vote(&n, &initial, &capable(), &b),
        VoteOutcome::Refuse(BlockVoteRefusal::Incomplete { time_ms: t })
    );
    let mut cache = ReproposalCache::default();
    let first = cache.propose_block(&n, &initial, 1, b.x_ms).unwrap();
    assert_eq!(first.fields.z_ms, t - STEP);
    complete(&mut n, t);
    assert_eq!(
        cache.propose_block(&n, &initial, 1, b.x_ms + 100).unwrap(),
        first
    );
    assert_eq!(propose_block(&n, &initial, 1, b.x_ms).unwrap(), b);
    assert_eq!(
        may_vote(&n, &initial, &capable(), &first),
        VoteOutcome::Vote
    );
    for change in 0..5 {
        let mut bad = b.clone();
        match change {
            0 => {
                bad.fields.listed.pop();
            }
            1 => bad.fields.listed.swap(0, 1),
            2 => bad.fields.listed[0].amendment.body = fee(11),
            3 => bad.fields.listed[0].time_ms += STEP,
            _ => bad.fields.listed[1].amendment.chain.protocol_version += 1,
        }
        assert!(matches!(
            may_vote(&n, &initial, &capable(), &bad),
            VoteOutcome::Refuse(_)
        ));
    }
    initial.apply_block(&b).unwrap();
    assert_eq!(initial, s);
}

#[test]
fn replay_rejects_slot_gaps_and_vote_checks_every_unlisted_time() {
    let start = start();
    let mut s = state(&start);
    let t = start.first_check_t_ms();
    let mut list = entries(t, vec![fee(1), fee(2), fee(3)]);
    let gap = block(1, t + W + STEP, t + STEP, list[1..2].to_vec());
    assert_eq!(s.apply_block(&gap), Err(BlockApplyError::SlotOrder));
    assert_eq!(s.last_listed_slot(), 0);

    // Earlier proof times may not be inferred from the last slot alone.
    // Here slot 2 lies beyond Z but the later slot 3 was omitted at Z.
    list[1].time_ms = t + 2 * STEP;
    list[2].time_ms = t + STEP;
    let mut n = engine(&start, 0);
    for e in &list {
        proof(&mut n, e);
    }
    let z = t + STEP;
    s.apply_block(&block(1, z + W, z, list[..1].to_vec()))
        .unwrap();
    let next = block(2, z + W + 1, z, vec![]);
    assert_eq!(
        may_vote(&n, &s, &capable(), &next),
        VoteOutcome::Refuse(BlockVoteRefusal::ChainDivergence { slot: 3 })
    );
    assert_eq!(propose_block(&n, &s, 2, next.x_ms), Err(BlocksStopped));
}

#[test]
fn previously_overwritten_unknown_values_remain_reported_in_slot_order() {
    let start = start();
    let t = start.first_check_t_ms();
    let mut s = state(&start);
    let mut n = engine(&start, 0);
    let list = entries(t, vec![fee(30), fee(1), fee(30), fee(10), switch(true)]);
    for e in &list {
        proof(&mut n, e);
    }
    let z = t + 4 * STEP;
    s.apply_block(&block(1, z + W, z, list)).unwrap();
    let old = ProgramCapabilities {
        settings: [("fee".into(), (2, 10))].into(),
        ..Default::default()
    };
    assert_eq!(s.settings["fee"], 10);
    assert_eq!(
        s.unknown_effective_changes(&old)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let next = block(2, z + W + D, z, vec![]);
    assert!(
        matches!(may_vote(&n,&s,&old,&next), VoteOutcome::AbstainUnknownChange(reports)
        if reports.iter().map(|r| r.slot).collect::<Vec<_>>() == [1, 2, 3, 5])
    );
    assert_eq!(may_vote(&n, &s, &capable(), &next), VoteOutcome::Vote);
    s.apply_block(&next).unwrap();
    assert_eq!(s.unknown_effective_changes(&old).len(), 4);
    assert!(s.unknown_effective_changes(&capable()).is_empty());
}

#[test]
fn cob15_cob18_delayed_unknown_changes_never_invalidate_replay() {
    let start = start();
    let mut s = state(&start);
    let mut n = engine(&start, 0);
    let t = start.first_check_t_ms();
    let id = six().ids[1];
    let key = start.content.coin_keys[0].clone();
    let list = entries(
        t,
        vec![
            switch(true),
            fee(11),
            AmendmentBody::Validator {
                id,
                action: ValidatorAction::Remove,
            },
            AmendmentBody::RemoveCoinKey {
                dealer: key.dealer,
                key: key.public_key,
            },
        ],
    );
    for entry in &list {
        proof(&mut n, entry);
        complete(&mut n, entry.time_ms);
    }
    let old = ProgramCapabilities {
        settings: [("fee".into(), (0, 10))].into(),
        ..Default::default()
    };
    let due = t + W + D;
    let z = t + 3 * STEP;
    let history = [
        block(1, z + W, z, list.clone()),
        block(2, due - 1, z, vec![]),
        block(3, due, z, vec![]),
        block(4, due + 1, z, vec![]),
    ];
    let late_listing = block(1, due, z, list.clone());
    assert!(
        matches!(may_vote(&n,&s,&old,&late_listing), VoteOutcome::AbstainUnknownChange(r) if r.len()==2)
    );
    for b in &history {
        assert_eq!(may_vote(&n, &s, &capable(), b), VoteOutcome::Vote);
        if b.height < 3 {
            assert_eq!(may_vote(&n, &s, &old, b), VoteOutcome::Vote);
        } else {
            assert!(
                matches!(may_vote(&n,&s,&old,b),VoteOutcome::AbstainUnknownChange(r) if r.iter().map(|e|e.slot).collect::<Vec<_>>()==[1,2])
            );
        }
        let effects = s.apply_block(b).unwrap();
        assert!(!s.validators.contains_key(&id));
        if b.height == 1 {
            assert_eq!(effects.validator_changes_at_end, list[2..3]);
        }
        if b.height < 3 {
            assert_eq!(s.waiting, list[..2]);
            assert_eq!(s.settings["fee"], 0);
            assert!(!s.rule_switches["upgrade"]);
            assert!(s.unknown_effective_changes(&old).is_empty());
        } else {
            assert!(s.waiting.is_empty());
            assert_eq!(s.settings["fee"], 11);
            assert!(s.rule_switches["upgrade"]);
            assert_eq!(s.unknown_effective_changes(&old).len(), 2);
            if b.height == 3 {
                assert_eq!(effects.rule_switches_at_start, list[..1]);
                assert_eq!(effects.settings_at_start, list[1..2]);
            } else {
                assert_eq!(effects, AppliedBlockEffects::default());
            }
        }
        assert_eq!(
            s,
            replay_from_start(
                start.clone(),
                catalog().switches,
                [("fee".into(), 0)].into(),
                &history[..b.height as usize]
            )
            .unwrap()
        );
    }
}

fn network(start: &StartBlock) -> Network {
    let mut net = Network::new();
    net.nodes = (0..6).map(|i| engine(start, i)).collect();
    net
}

fn restart(net: &mut Network, start: &StartBlock, i: usize) {
    let snapshot = net.nodes[i].stored_state();
    let (node, sends) = SlotsEngine::from_stored_state(
        start.genesis(catalog()),
        &six().keys[i],
        &six().public,
        &snapshot,
        &check,
    )
    .unwrap();
    assert_eq!(node.ratified(), net.nodes[i].ratified());
    net.nodes[i] = node;
    net.send(i, sends);
}

#[test]
fn blocks_wait_for_cobalt_slot_seven() {
    let start = start();
    let mut s = state(&start);
    let mut net = network(&start);
    let mut previous = ID;
    for slot in 1..=6 {
        let a = amendment(slot, previous, fee(slot));
        net.propose(0, &a);
        net.drain();
        for i in 0..6 {
            net.tick(i, start.x_ms + slot * STEP);
        }
        net.settle(slot, false, false);
        previous = a.digest().unwrap();
    }
    let a = amendment(7, previous, switch(true));
    let t = NOON + STEP;
    net.propose(0, &a);
    net.drain();
    for i in 0..6 {
        net.tick(i, t);
    }
    // v6 equivocates. Its first CHECK names the same pair as the others.
    for i in 0..5 {
        for pairs in [vec![(7, a.digest().unwrap())], vec![]] {
            net.lie(i, 0, MessageBody::Check { time: t, pairs });
        }
    }
    // 12:00:16. Hold v5's ELECT and later traffic. Only v1..v4
    // can now reach the other voters. Network suppresses v6's broadcasts.
    let mut delayed = VecDeque::new();
    while let Some((to, bytes)) = net.queue.pop_front() {
        let msg = ParsedFrame::parse(&bytes, &check).unwrap().message;
        if msg.sender == six().ids[4] && msg.body.type_code() >= 6 {
            delayed.push_back((to, bytes));
        } else {
            let out = net.nodes[to].receive(&bytes).unwrap();
            net.send(to, out);
        }
    }
    assert!(!delayed.is_empty());
    assert!(net.nodes[0].is_valid(
        7,
        Value {
            time: t,
            amendment_digest: a.digest().unwrap()
        }
    ));
    assert!(!net.nodes[0].is_complete_up_to(t));
    for x in [NOON + W, NOON + W + STEP, NOON + W + D] {
        let b = propose_block(&net.nodes[0], &s, s.last_height + 1, x).unwrap();
        assert_eq!(b.fields.z_ms, NOON);
        for n in &net.nodes {
            assert_eq!(may_vote(n, &s, &capable(), &b), VoteOutcome::Vote);
        }
        s.apply_block(&b).unwrap();
        assert!(!s.rule_switches["upgrade"]);
        assert!(x < t + W + D);
    }
    let stopped = NOON + W + D + 1000;
    assert_eq!(
        propose_block(&net.nodes[0], &s, 4, stopped),
        Err(BlocksStopped)
    );
    assert!(matches!(
        may_vote(
            &net.nodes[0],
            &s,
            &capable(),
            &block(4, stopped, NOON, vec![])
        ),
        VoteOutcome::Refuse(_)
    ));
    restart(&mut net, &start, 0);
    net.queue.extend(delayed);
    net.settle(7, false, false);
    for i in 0..6 {
        net.tick(i, NOON + 1_200_000);
    }
    net.drain();
    let b = propose_block(&net.nodes[0], &s, 4, NOON + 1_205_000).unwrap();
    assert_eq!(b.fields.z_ms, NOON + 1_080_000);
    assert_eq!(
        b.fields.listed,
        [ListedAmendment {
            time_ms: t,
            amendment: a
        }]
    );
    for n in &net.nodes {
        assert_eq!(may_vote(n, &s, &capable(), &b), VoteOutcome::Vote);
    }
    let effects = s.apply_block(&b).unwrap();
    assert_eq!(effects.rule_switches_at_start, b.fields.listed);
    assert!(s.rule_switches["upgrade"]);
}

// Independent reference for Replay.replay_right: find the last effective
// assignment per thing over the entire prefix, without using waiting.
fn assert_effective(s: &BlockReplayState) {
    let mut expected = state(&s.start);
    let delay = s.start.content.w_ms + s.start.content.d_ms;
    for (&k, e) in s.listed() {
        let lower_late = s.listed().range(..k).any(|(_, f)| {
            matches!(f.amendment.body, AmendmentBody::RuleSwitch { .. })
                && f.time_ms + delay > s.last_x_ms
        });
        match &e.amendment.body {
            AmendmentBody::RuleSwitch { name, enabled } if e.time_ms + delay <= s.last_x_ms => {
                expected.rule_switches.insert(name.clone(), *enabled);
            }
            AmendmentBody::Setting { name, value } if !lower_late => {
                expected.settings.insert(name.clone(), *value);
            }
            AmendmentBody::Validator { id, action } => match action {
                ValidatorAction::Add {
                    block_key,
                    bridge_key,
                }
                | ValidatorAction::Replace {
                    block_key,
                    bridge_key,
                } => {
                    expected.validators.insert(
                        *id,
                        ValidatorKeys {
                            block_key: block_key.clone(),
                            bridge_key: *bridge_key,
                        },
                    );
                }
                ValidatorAction::Remove => {
                    expected.validators.remove(id);
                }
            },
            AmendmentBody::RemoveCoinKey { key, .. } => {
                assert!(expected.coin_keys.remove(key));
            }
            _ => expected.waiting.push(e.clone()),
        }
    }
    assert_eq!(s.validators, expected.validators);
    assert_eq!(s.coin_keys, expected.coin_keys);
    assert_eq!(s.rule_switches, expected.rule_switches);
    assert_eq!(s.settings, expected.settings);
    assert_eq!(s.waiting, expected.waiting);
}

#[test]
fn all_judge_alike_and_replay_right_on_fixed_seed_mixed_schedule() {
    let start = StartBlock::new(
        NOON,
        ID,
        StartContent {
            w_ms: STEP,
            d_ms: 4 * STEP,
            ..content(true)
        },
    )
    .unwrap();
    let mut net = network(&start);
    let mut rng = Schedule(0xc0ba17);
    let mut live = vec![state(&start); 6];
    let mut blocks = vec![];
    let mut history = vec![state(&start)];
    let id = six().ids[3];
    let coin = &start.content.coin_keys[0];
    let mut prev = ID;
    let fresh_key: PublicKey = postfiat_crypto_provider::signature::keygen_from_seed(
        postfiat_crypto_provider::SignatureScheme::MlDsa87,
        &[99; 32],
    )
    .unwrap()
    .public_key
    .as_slice()
    .try_into()
    .unwrap();
    let changes = [
        switch(true),
        fee(2),
        AmendmentBody::Validator {
            id,
            action: ValidatorAction::Remove,
        },
        AmendmentBody::RemoveCoinKey {
            dealer: coin.dealer,
            key: coin.public_key.clone(),
        },
        AmendmentBody::Validator {
            id,
            action: ValidatorAction::Add {
                block_key: Box::new(six().public[4]),
                bridge_key: [0xaa; 64],
            },
        },
        fee(6),
        switch(false),
        AmendmentBody::Validator {
            id,
            action: ValidatorAction::Replace {
                block_key: Box::new(fresh_key),
                bridge_key: [0xbb; 64],
            },
        },
        fee(9),
    ];
    for (i, body) in changes.into_iter().enumerate() {
        let k = i as u64 + 1;
        let t = start.x_ms + (3 * k - 2) * STEP;
        for j in 0..6 {
            net.tick(j, t - STEP);
        }
        net.drain();
        let a = amendment(k, prev, body);
        let competing = matches!(a.body, AmendmentBody::Setting { .. });
        for j in 0..5 {
            for pairs in [vec![(k + 100, Digest([0; 48]))], vec![]] {
                net.lie(j, 0, MessageBody::Check { time: t, pairs });
            }
        }
        net.propose(0, &a);
        if competing {
            net.propose(1, &amendment(k, prev, fee(k + 20)));
        }
        while let Some((j, bytes)) = net.queue.remove(rng.next() % net.queue.len().max(1)) {
            let out = net.nodes[j].receive(&bytes).unwrap();
            net.send(j, out);
        }
        restart(&mut net, &start, rng.next() % 6);
        net.tick(2, t + STEP);
        assert!(net.nodes[2].tick(t - STEP).unwrap().is_empty());
        for j in [0, 1, 3, 5] {
            net.tick(j, t);
        }
        net.drain();
        net.tick(4, t);
        net.settle(k, competing, false);
        prev = net.nodes[0].ratified()[&k].amendment_digest;
        assert!(
            prev == a.digest().unwrap()
                || (competing && prev == amendment(k, a.previous, fee(k + 20)).digest().unwrap())
        );
        let proposer = rng.next() % 6;
        let b = propose_block(&net.nodes[proposer], &live[proposer], k, t + STEP).unwrap();
        assert_eq!(b.fields.z_ms, t);
        blocks.push(b.clone());
        for (n, s) in net.nodes.iter_mut().zip(&mut live) {
            assert_eq!(may_vote(n, s, &capable(), &b), VoteOutcome::Vote);
            let mut wrong = b.clone();
            wrong.fields.listed.clear();
            assert_eq!(
                may_vote(n, s, &capable(), &wrong),
                VoteOutcome::Refuse(BlockVoteRefusal::ListMismatch)
            );
            s.apply_block(&b).unwrap();
            let listed = b.fields.listed.iter().map(|entry| {
                (
                    entry.amendment.slot,
                    Value {
                        amendment_digest: entry.amendment.digest().unwrap(),
                        time: entry.time_ms,
                    },
                )
            });
            n.mark_block_final(t, listed).unwrap();
            assert_eq!(n.stored_state().listed_amendments[&k], n.ratified()[&k]);
            assert_effective(s);
        }
        restart(&mut net, &start, rng.next() % 6);
        let replay = replay_from_start(
            start.clone(),
            catalog().switches,
            [("fee".into(), 0)].into(),
            &blocks,
        )
        .unwrap();
        assert!(live.iter().all(|s| *s == replay));
        history.push(replay);
    }
    assert_eq!(
        history,
        replay_history(
            start,
            catalog().switches,
            [("fee".into(), 0)].into(),
            &blocks
        )
        .unwrap()
    );
}

#[test]
fn cob_11_start_block_rejects_duplicate_block_keys() {
    let mut bad = content(false);
    let duplicate = bad.validators[0].public_key_for_blocks;
    bad.validators[1].public_key_for_blocks = duplicate;
    assert_eq!(
        StartBlock::new(NOON - 6 * STEP, ID, bad),
        Err(Error::InvalidGenesis)
    );
}

#[test]
fn start_content_decode_orders_cheap_checks_before_deduped_points_and_signatures() {
    use postfiat_crypto_provider::take_signature_verifications;
    use std::cell::Cell;

    let c = content(false);
    let wire = c.encode().unwrap();
    let point_checks = Cell::new(0usize);
    let counting = |point: &[u8; 96]| {
        point_checks.set(point_checks.get() + 1);
        check(point)
    };
    take_signature_verifications();
    let decoded = StartContent::decode(&wire, &counting).unwrap();
    assert_eq!(decoded, c);
    // Two coin keys share only two distinct non-identity G2 points (0x81, 0x82)
    // across 10 wire positions; decode checks each distinct point once.
    assert_eq!(point_checks.get(), 2);
    assert_eq!(take_signature_verifications(), 6);

    let reject_early = |bad: &[u8], expected: Error| {
        point_checks.set(0);
        take_signature_verifications();
        assert_eq!(StartContent::decode(bad, &counting), Err(expected));
        assert_eq!(point_checks.get(), 0, "point check ran before cheap check");
        assert_eq!(
            take_signature_verifications(),
            0,
            "ML-DSA verify ran before cheap check"
        );
    };

    // Trailing byte rejected before any point or signature check.
    let mut trailing = wire.clone();
    trailing.push(0);
    reject_early(&trailing, Error::TrailingBytes);

    // Bad W and D (0, non-multiple of 15s, sum overflow) rejected in decode
    // before any point or signature check.
    let tail = wire.len() - 16;
    for (w_ms, d_ms) in [
        (0, D),
        (W, 0),
        (W + 1, D),
        (W, D + 1),
        (u64::MAX / STEP * STEP, STEP),
    ] {
        let mut bad = wire.clone();
        bad[tail..tail + 8].copy_from_slice(&w_ms.to_be_bytes());
        bad[tail + 8..].copy_from_slice(&d_ms.to_be_bytes());
        reject_early(&bad, Error::InvalidTime);
    }

    // Duplicate ledger_name rejected in validate, encode and decode (COB-21 (3)).
    let mut dup_name = c.clone();
    dup_name.validators[1].ledger_name = dup_name.validators[0].ledger_name.clone();
    assert_eq!(dup_name.validate(NOON), Err(Error::InvalidGenesis));
    assert_eq!(dup_name.encode(), Err(Error::InvalidGenesis));
    let mut dup_name_wire = wire.clone();
    let v0_offset = chain().encode().len() + 2;
    let v_width = 2 * 2592 + 64 + 3 + c.validators[0].first_view.encode().len();
    let name_pos_0 = v0_offset + 2 * 2592 + 64 + 1;
    let name_pos_1 = v0_offset + v_width + 2 * 2592 + 64 + 1;
    dup_name_wire.copy_within(name_pos_0..name_pos_0 + 2, name_pos_1);
    reject_early(&dup_name_wire, Error::InvalidGenesis);

    // Identity coin public key (on the last key so sorted order holds): mutate
    // BOTH public_key AND every subset's commitment[0] so commitment[0] == public_key
    // passes and the identity-point check itself rejects it before any point check.
    let mut bad_id_key = c.clone();
    let mut id_point = [0u8; 96];
    id_point[0] = 0xc0;
    let id_key = CoinKey::coefficient(id_point).unwrap();
    let last_key = bad_id_key.coin_keys.last_mut().unwrap();
    last_key.public_key = id_key.clone();
    for s in &mut last_key.subsets {
        s.commitment[0] = id_key.clone();
    }
    assert_eq!(bad_id_key.validate(NOON), Err(Error::InvalidKey));
    let mut identity_wire = wire.clone();
    let needle = [
        c.coin_keys[1].dealer.0.as_slice(),
        c.coin_keys[1].public_key.as_bytes().as_slice(),
    ]
    .concat();
    let last_pk_offset = identity_wire
        .windows(needle.len())
        .position(|w| w == needle.as_slice())
        .unwrap()
        + 32;
    identity_wire[last_pk_offset..last_pk_offset + 96].copy_from_slice(&id_point);
    // Advance past public_key (96) + subset count (2) and mutate commitment[0] in every subset.
    let mut cursor = last_pk_offset + 96 + 2;
    for s in &c.coin_keys[1].subsets {
        cursor += s.subset.encode().len();
        identity_wire[cursor..cursor + 96].copy_from_slice(&id_point);
        cursor += s.commitment.len() * 96;
    }
    reject_early(&identity_wire, Error::InvalidKey);

    // Higher commitment coefficient with bad header bits (non-canonical identity or
    // uncompressed flag) rejected BEFORE validating the first G2 point (c_0).
    let mut bad_higher_wire = wire.clone();
    let mut higher_cursor =
        last_pk_offset + 96 + 2 + c.coin_keys[1].subsets[0].subset.encode().len() + 96;
    bad_higher_wire[higher_cursor] = 0x00; // missing compression bit
    reject_early(&bad_higher_wire, Error::InvalidKey);
    bad_higher_wire[higher_cursor] = 0xc0;
    bad_higher_wire[higher_cursor + 1] = 0x01; // non-canonical infinity
    reject_early(&bad_higher_wire, Error::InvalidKey);
    let _ = &mut higher_cursor;

    // Bad first_slot rejected in decode before any point or signature check.
    let mut bad_slot = c.clone();
    let i0 = six()
        .ids
        .iter()
        .position(|&id| id == c.validators[0].validator_id())
        .unwrap();
    let mut v = uniform(i0);
    v.first_slot = 2;
    bad_slot.validators[0].first_view = v.sign(&six().keys[i0]).unwrap();
    let bad_slot_wire = bad_slot.encode().unwrap();
    reject_early(&bad_slot_wire, Error::InvalidView);
}

#[test]
fn check_block_rejects_wrong_chain_and_invalid_listed_times() {
    let start = start();
    let t = start.first_check_t_ms();
    let z = t + 2 * STEP;
    let x = z + W;

    let mut wrong_chain = amendment(1, ID, fee(1));
    wrong_chain.chain.protocol_version += 1;
    let b = block(
        1,
        x,
        z,
        vec![ListedAmendment {
            time_ms: t,
            amendment: wrong_chain,
        }],
    );
    assert_eq!(
        state(&start).apply_block(&b),
        Err(BlockApplyError::WrongChain)
    );

    // Non-multiple of 15s, earlier than first_check_t_ms, and later than Z.
    for bad_time in [t + 1, t - STEP, z + STEP] {
        let b = block(
            1,
            x,
            z,
            vec![ListedAmendment {
                time_ms: bad_time,
                amendment: amendment(1, ID, fee(1)),
            }],
        );
        assert_eq!(
            state(&start).apply_block(&b),
            Err(BlockApplyError::InvalidListedTime)
        );
    }

    // Decreasing time between slot 1 and slot 2 in the same block.
    let a1 = amendment(1, ID, fee(1));
    let a2 = amendment(2, a1.digest().unwrap(), fee(2));
    let decreasing = block(
        1,
        x,
        z,
        vec![
            ListedAmendment {
                time_ms: t + STEP,
                amendment: a1,
            },
            ListedAmendment {
                time_ms: t,
                amendment: a2,
            },
        ],
    );
    assert_eq!(
        state(&start).apply_block(&decreasing),
        Err(BlockApplyError::InvalidListedTime)
    );
}

#[test]
fn check_prefix_rejects_mismatched_first_time_and_chain() {
    let s = start();
    let e = engine(&s, 0);
    let z = s.z_ms;
    let b = block(1, z + W + STEP, z, vec![]);

    // Mismatched first_time (different start block x_ms shifts first_check_t_ms).
    let other_start = StartBlock::new(s.x_ms + STEP, s.id, s.content.clone()).unwrap();
    let other_state = state(&other_start);
    let b2 = block(1, other_start.z_ms + W + STEP, other_start.z_ms, vec![]);
    assert_eq!(
        may_vote(&e, &other_state, &capable(), &b2),
        VoteOutcome::Refuse(BlockVoteRefusal::WrongStart)
    );

    // Mismatched chain on engine vs replay state.
    let mut other_chain = chain();
    other_chain.protocol_version += 1;
    let other_view = TrustView::new(
        other_chain,
        six().ids[0],
        1,
        1,
        vec![subset(&six().ids, 1, 5)],
    )
    .unwrap();
    let mut other_genesis = s.genesis(catalog());
    other_genesis.start_digest = s.id;
    let other_engine = SlotsEngine::new(
        other_view,
        &six().keys[0],
        &six().public,
        other_genesis,
        &check,
    )
    .unwrap();
    assert_eq!(
        may_vote(&other_engine, &state(&s), &capable(), &b),
        VoteOutcome::Refuse(BlockVoteRefusal::WrongStart)
    );
}

#[test]
fn proof_without_text_blocks_proposal_and_verifies_supplied_text_by_digest() {
    let s = start();
    let t = s.first_check_t_ms();
    let a = amendment(1, ID, fee(7));
    let other = amendment(1, ID, fee(8));
    let mut net = network(&s);
    net.propose(0, &a);
    net.drain();
    for i in 0..6 {
        net.tick(i, t);
    }
    net.settle(1, false, false);

    // Build a fresh validator that receives ONLY the ratified proof (ACCEPT + FINISH)
    // and the CHECKs for T, WITHOUT the amendment text.
    let mut proof_only = engine(&s, 5);
    proof_only.advance_time(t);
    let _ = proof_only.tick(t).unwrap();
    for frame in &net.nodes[0].slot_proof(1).unwrap().frames {
        let _ = proof_only.receive(frame);
    }
    for frame in net.nodes[0].stored_messages() {
        let code = frame[4 + chain().encode().len() + 40];
        if code == 4 {
            let _ = proof_only.receive(frame);
        }
    }
    assert!(proof_only.is_complete_at_t(t));
    assert!(proof_only.ratified().contains_key(&1));
    assert!(proof_only.amendment(a.digest().unwrap()).is_none());

    let replay = state(&s);
    // Cannot propose without the amendment text.
    assert_eq!(
        propose_block(&proof_only, &replay, 1, t + W),
        Err(BlocksStopped)
    );
    // Voting still authenticates a proposal carrying the matching text by digest.
    let good = block(
        1,
        t + W,
        t,
        vec![ListedAmendment {
            time_ms: t,
            amendment: a,
        }],
    );
    assert_eq!(
        may_vote(&proof_only, &replay, &capable(), &good),
        VoteOutcome::Vote
    );
    // Voting refuses a proposal carrying a different text whose digest does not match.
    let mismatched = block(
        1,
        t + W,
        t,
        vec![ListedAmendment {
            time_ms: t,
            amendment: other,
        }],
    );
    assert_eq!(
        may_vote(&proof_only, &replay, &capable(), &mismatched),
        VoteOutcome::Refuse(BlockVoteRefusal::ListMismatch)
    );
}

#[test]
fn is_fastpay_setting_matches_all_fourteen_spec_names_only() {
    let expected = [
        "storage_price",
        "V",
        "load_limit",
        "max_bytes",
        "max_work",
        "order_min_fee",
        "fee_bytes_per_unit",
        "order_ml_dsa_87_fee",
        "order_slh_dsa_fee",
        "deposit_min_fee",
        "deposit_new_coin_fee",
        "deposit_ml_dsa_87_fee",
        "deposit_slh_dsa_fee",
        "accepted_signature_kinds",
    ];
    assert_eq!(expected.len(), 14);
    for name in expected {
        assert!(is_fastpay_setting(name), "missing FastPay setting {name}");
    }
    for non_fastpay in ["fee", "reference_price", "upgrade", "v", ""] {
        assert!(
            !is_fastpay_setting(non_fastpay),
            "unexpected FastPay setting {non_fastpay}"
        );
    }
}

#[test]
fn built_in_capabilities_block_replay_and_block_c_quota_carryover() {
    use super::slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING};
    use postfiat_types::pq_proof_quota::{PqBlockQuota, PqQuotaError};

    let s = start();
    let built_in_caps = ProgramCapabilities::built_in();
    assert_eq!(built_in_caps, RuleCatalog::built_in().capabilities());
    assert!(built_in_caps.rule_switches.is_empty());
    assert_eq!(built_in_caps.settings.len(), 2);
    assert_eq!(built_in_caps.settings[PQ_MAX_PROOFS_SETTING], (1, 16));
    assert_eq!(
        built_in_caps.settings[PQ_MAX_VERIFY_UNITS_SETTING],
        (256, 4_096)
    );

    // Every FastPay setting name, unknown setting, and rule switch is refused as unknown.
    for unknown_setting in [
        "storage_price",
        "V",
        "load_limit",
        "max_bytes",
        "max_work",
        "order_min_fee",
        "fee_bytes_per_unit",
        "order_ml_dsa_87_fee",
        "order_slh_dsa_fee",
        "deposit_min_fee",
        "deposit_new_coin_fee",
        "deposit_ml_dsa_87_fee",
        "deposit_slh_dsa_fee",
        "accepted_signature_kinds",
        "fee",
    ] {
        let a = amendment(
            1,
            ID,
            AmendmentBody::Setting {
                name: unknown_setting.into(),
                value: 1,
            },
        );
        assert!(
            !built_in_caps.is_known_for_activation(&a),
            "built-in capabilities must refuse unknown setting {unknown_setting}"
        );
    }
    let unknown_switch = amendment(
        1,
        ID,
        AmendmentBody::RuleSwitch {
            name: "upgrade".into(),
            enabled: true,
        },
    );
    assert!(!built_in_caps.is_known_for_activation(&unknown_switch));
    // Out-of-bounds PQ quota values are also refused by built-in capabilities.
    for (name, bad) in [
        (PQ_MAX_PROOFS_SETTING, 0),
        (PQ_MAX_PROOFS_SETTING, 17),
        (PQ_MAX_VERIFY_UNITS_SETTING, 255),
        (PQ_MAX_VERIFY_UNITS_SETTING, 4_097),
    ] {
        assert!(!built_in_caps.is_known_for_activation(&amendment(
            1,
            ID,
            AmendmentBody::Setting {
                name: name.into(),
                value: bad,
            },
        )));
    }

    // Carry over a pre-C quota (8, 2_040) into Block C via StartBlock::genesis_built_in
    // and RuleCatalog::built_in_from_pq_quota, and verify capabilities match built_in().
    let carryover = PqBlockQuota::new(8, 2_040).unwrap();
    let cat = RuleCatalog::built_in_from_pq_quota(carryover).unwrap();
    assert_eq!(cat.capabilities(), built_in_caps);
    let built_in_genesis = s.genesis_built_in(carryover).unwrap();
    assert_eq!(built_in_genesis.catalog, cat);
    let mut replay =
        BlockReplayState::new(s.clone(), cat.switches.clone(), cat.initial_settings()).unwrap();
    assert_eq!(replay.pq_block_quota().unwrap(), carryover);
    assert!(replay.fastpay_settings.is_empty());

    let listed = entries(
        s.first_check_t_ms(),
        vec![
            AmendmentBody::Setting {
                name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
                value: 4_080,
            },
            AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 16,
            },
        ],
    );
    let b1 = block(
        1,
        s.first_check_t_ms() + STEP + W,
        s.first_check_t_ms() + STEP,
        listed,
    );
    let eff = replay.apply_block(&b1).unwrap();
    assert_eq!(eff.settings_at_start.len(), 2);
    assert!(eff.fastpay_settings_at_end.is_empty());
    assert_eq!(
        replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(16, 4_080).unwrap()
    );
    assert!(replay.unknown_effective_changes(&built_in_caps).is_empty());

    // An unknown FastPay setting AND an out-of-bounds PQ quota setting activated in blocks
    // are both flagged by unknown_effective_changes and refused by may_vote with built_in().
    let prev = b1.fields.listed.last().unwrap().amendment.digest().unwrap();
    let b2 = block(
        2,
        b1.x_ms + STEP,
        b1.fields.z_ms + STEP,
        vec![ListedAmendment {
            time_ms: b1.fields.z_ms + STEP,
            amendment: amendment(
                3,
                prev,
                AmendmentBody::Setting {
                    name: "V".into(),
                    value: 100,
                },
            ),
        }],
    );
    let prev2 = b2.fields.listed[0].amendment.digest().unwrap();
    let b3 = block(
        3,
        b2.x_ms + STEP,
        b2.fields.z_ms + STEP,
        vec![ListedAmendment {
            time_ms: b2.fields.z_ms + STEP,
            amendment: amendment(
                4,
                prev2,
                AmendmentBody::Setting {
                    name: PQ_MAX_PROOFS_SETTING.into(),
                    value: 32,
                },
            ),
        }],
    );
    replay.apply_block(&b2).unwrap();
    replay.apply_block(&b3).unwrap();
    let unknowns = replay.unknown_effective_changes(&built_in_caps);
    assert_eq!(unknowns.len(), 2);
    assert_eq!(unknowns[0].slot, 3);
    assert_eq!(unknowns[1].slot, 4);

    // Simulate a newer binary ratifying an unknown FastPay setting ("V") or a future
    // setting, then feed its real SlotProof + CHECKs to a validator running
    // `ProgramCapabilities::built_in()` and verify `may_vote` returns `AbstainUnknownChange`.
    for (perm_cat, bad_body) in [
        (
            RuleCatalog {
                switches: BTreeMap::new(),
                settings: BTreeMap::from([(
                    "V".into(),
                    SettingRule {
                        initial: 1,
                        min: 1,
                        max: 1_000,
                        required_switch: None,
                        widened: None,
                    },
                )]),
            },
            AmendmentBody::Setting {
                name: "V".into(),
                value: 100,
            },
        ),
        (
            RuleCatalog {
                switches: BTreeMap::new(),
                settings: BTreeMap::from([(
                    "pq_future_setting".into(),
                    SettingRule {
                        initial: 1,
                        min: 1,
                        max: 64,
                        required_switch: None,
                        widened: None,
                    },
                )]),
            },
            AmendmentBody::Setting {
                name: "pq_future_setting".into(),
                value: 32,
            },
        ),
    ] {
        let mut replay_check =
            BlockReplayState::new(s.clone(), cat.switches.clone(), cat.initial_settings()).unwrap();
        let bad_a = amendment(1, ID, bad_body);
        let t = s.first_check_t_ms();
        let mut net = Network::new();
        net.nodes = (0..6)
            .map(|i| {
                let v = s
                    .content
                    .validators
                    .iter()
                    .find(|v| v.validator_id() == six().ids[i])
                    .unwrap();
                SlotsEngine::new(
                    v.first_view.view().clone(),
                    &six().keys[i],
                    &six().public,
                    s.genesis(perm_cat.clone()),
                    &check,
                )
                .unwrap()
            })
            .collect();
        net.propose(0, &bad_a);
        net.drain();
        for i in 0..6 {
            net.tick(i, t);
        }
        net.settle(1, false, false);

        let mut eng = SlotsEngine::new(
            s.content
                .validators
                .iter()
                .find(|v| v.validator_id() == six().ids[5])
                .unwrap()
                .first_view
                .view()
                .clone(),
            &six().keys[5],
            &six().public,
            s.genesis_built_in(carryover).unwrap(),
            &check,
        )
        .unwrap();
        eng.advance_time(t);
        let _ = eng.tick(t).unwrap();
        for f in &net.nodes[0].slot_proof(1).unwrap().frames {
            let _ = eng.receive(f);
        }
        for f in net.nodes[0].stored_messages() {
            let code = f[4 + chain().encode().len() + 40];
            if code == 4 {
                let _ = eng.receive(f);
            }
        }
        assert!(eng.is_complete_at_t(t));
        assert!(eng.ratified().contains_key(&1));

        let proposed = block(
            1,
            t + W,
            t,
            vec![ListedAmendment {
                time_ms: t,
                amendment: bad_a.clone(),
            }],
        );
        assert_eq!(
            may_vote(&eng, &replay_check, &built_in_caps, &proposed),
            VoteOutcome::AbstainUnknownChange(vec![UnknownAmendmentReport {
                slot: 1,
                time_ms: t,
                change: bad_a.body.clone(),
            }])
        );
        // Apply succeeds for replay, and unknown_effective_changes flags slot 1.
        replay_check.apply_block(&proposed).unwrap();
        assert_eq!(
            replay_check.unknown_effective_changes(&built_in_caps).len(),
            1
        );
    }

    // A replay state without PQ quota settings fails closed.
    let empty_replay = BlockReplayState::new(s, BTreeMap::new(), BTreeMap::new()).unwrap();
    assert_eq!(
        empty_replay.pq_block_quota(),
        Err(PqQuotaError::LocalUnavailable)
    );
}

#[test]
fn followup_956_1_may_vote_abstains_on_pq_quota_coupling_violation() {
    use super::slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING};
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let s = start();
    let carryover = PqBlockQuota::new(4, 1_024).unwrap();
    let cat = RuleCatalog::built_in_from_pq_quota(carryover).unwrap();
    let built_in_caps = ProgramCapabilities::built_in();

    // Helper: deliver quorum proofs directly (simulating a foreign-catalog network) to a
    // built-in-catalog engine and run `may_vote`.
    let build_and_vote = |bodies: Vec<AmendmentBody>| {
        let replay =
            BlockReplayState::new(s.clone(), cat.switches.clone(), cat.initial_settings()).unwrap();
        let t0 = s.first_check_t_ms();
        let mut eng = SlotsEngine::new(
            s.content
                .validators
                .iter()
                .find(|v| v.validator_id() == six().ids[0])
                .unwrap()
                .first_view
                .view()
                .clone(),
            &six().keys[0],
            &six().public,
            s.genesis_built_in(carryover).unwrap(),
            &check,
        )
        .unwrap();
        let mut prev = ID;
        let mut listed = Vec::new();
        let mut last_t = t0;
        for (idx, body) in bodies.into_iter().enumerate() {
            let slot = (idx + 1) as u64;
            let t = t0 + (idx as u64) * STEP;
            last_t = t;
            let a = amendment(slot, prev, body);
            let v = Value {
                amendment_digest: a.digest().unwrap(),
                time: t,
            };
            prev = v.amendment_digest;
            let _ = eng.receive(&frame(1, slot, MessageBody::Init(a.clone())));
            for msg_body in [
                MessageBody::ValueFinish { round: 1, value: v },
                MessageBody::BinaryFinish {
                    cob10_round: 1,
                    round: 0,
                    bit: true,
                },
                MessageBody::BinaryFinish {
                    cob10_round: 0,
                    round: 0,
                    bit: false,
                },
                MessageBody::Accept {
                    amendment_digest: v.amendment_digest,
                    time: v.time,
                },
            ] {
                for i in 1..=4 {
                    let _ = eng.receive(&frame(i, slot, msg_body.clone()));
                }
            }
            // Deliver complete CHECK quorum at t so first_missing passes.
            for i in 0..6 {
                let _ = eng.receive(&frame(
                    i,
                    0,
                    MessageBody::Check {
                        time: t,
                        pairs: vec![],
                    },
                ));
            }
            listed.push(ListedAmendment {
                time_ms: t,
                amendment: a,
            });
        }
        eng.advance_time(last_t);
        let _ = eng.tick(last_t);
        let proposed = block(1, last_t + W, last_t, listed);
        let outcome = may_vote(&eng, &replay, &built_in_caps, &proposed);
        (outcome, replay, proposed)
    };

    // Case 1: P = 8 while U_cap = 1_024 -> violates U_cap >= 255 * P -> MUST abstain!
    let (outcome, mut replay, proposed) = build_and_vote(vec![AmendmentBody::Setting {
        name: PQ_MAX_PROOFS_SETTING.into(),
        value: 8,
    }]);
    assert!(
        matches!(outcome, VoteOutcome::AbstainUnknownChange(ref r) if r.len() == 1 && r[0].slot == 1),
        "expected AbstainUnknownChange for (8, 1024), got {outcome:?}"
    );
    // Applying the foreign block makes pq_block_quota fail AND unknown_effective_changes flags it.
    replay.apply_block(&proposed).unwrap();
    assert!(replay.pq_block_quota().is_err());
    assert!(!replay.unknown_effective_changes(&built_in_caps).is_empty());

    // Case 2: U_cap = 512 while P = 4 -> violates 512 >= 1_020 -> MUST abstain!
    let (outcome, _, _) = build_and_vote(vec![AmendmentBody::Setting {
        name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
        value: 512,
    }]);
    assert!(
        matches!(outcome, VoteOutcome::AbstainUnknownChange(ref r) if r.len() == 1 && r[0].slot == 1),
        "expected AbstainUnknownChange for (4, 512), got {outcome:?}"
    );

    // Case 3: Raising U_cap = 2_040 then P = 8 in the same block is valid -> MUST Vote!
    let (outcome, mut replay, proposed) = build_and_vote(vec![
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    ]);
    assert_eq!(outcome, VoteOutcome::Vote);
    replay.apply_block(&proposed).unwrap();
    assert_eq!(
        replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(8, 2_040).unwrap()
    );

    // Case 4 (COB-17 (4) / B.3.4): Raising P = 8 AND U_cap = 2_040 in the SAME block from
    // (4, 1024) applies together -> end-of-block pair (8, 2040) is valid -> MUST Vote!
    let (outcome, mut replay, proposed) = build_and_vote(vec![
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    ]);
    assert_eq!(
        outcome,
        VoteOutcome::Vote,
        "simultaneous [P->8, U->2040] in one block from (4, 1024) must be allowed"
    );
    replay.apply_block(&proposed).unwrap();
    assert_eq!(
        replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(8, 2_040).unwrap()
    );
    assert!(replay.unknown_effective_changes(&built_in_caps).is_empty());

    // Case 4b (Point 4a): Same-value no-op amendment 4 -> 4 changes nothing -> MUST Vote!
    let (outcome, mut replay, proposed) = build_and_vote(vec![AmendmentBody::Setting {
        name: PQ_MAX_PROOFS_SETTING.into(),
        value: 4,
    }]);
    assert_eq!(
        outcome,
        VoteOutcome::Vote,
        "same-value 4 -> 4 amendment changes nothing and must not abstain"
    );
    replay.apply_block(&proposed).unwrap();
    assert!(replay.unknown_effective_changes(&built_in_caps).is_empty());

    // Case 5 (GLM-5.4 audit): Out-of-range P = 32, U_cap = 8_160 MUST abstain before voting
    // and stay flagged in unknown_effective_changes after replay.
    let (outcome, mut replay, proposed) = build_and_vote(vec![
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 8_160,
        },
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 32,
        },
    ]);
    assert!(
        matches!(outcome, VoteOutcome::AbstainUnknownChange(ref r) if r.len() == 2 && r[0].slot == 1 && r[1].slot == 2),
        "expected AbstainUnknownChange for out-of-range (32, 8160), got {outcome:?}"
    );
    replay.apply_block(&proposed).unwrap();
    assert_eq!(replay.unknown_effective_changes(&built_in_caps).len(), 2);
}

#[test]
fn followup_956_2_sequential_4_to_8_to_16_applies_identically_in_one_or_two_blocks() {
    use super::slots::PQ_MAX_PROOFS_SETTING;
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let s = start();
    let carryover = PqBlockQuota::new(4, 4_080).unwrap();
    let cat = RuleCatalog::built_in_from_pq_quota(carryover).unwrap();
    let built_in_caps = ProgramCapabilities::built_in();

    // Ratify slot 1 (P = 8) and slot 2 (P = 16) 15s apart on a network that does not wait
    // for block finality between steps.
    let mut replay =
        BlockReplayState::new(s.clone(), cat.switches.clone(), cat.initial_settings()).unwrap();
    let t1 = s.first_check_t_ms();
    let t2 = t1 + STEP;
    let a1 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    let a2 = amendment(
        2,
        a1.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );

    let mut foreign_cat = RuleCatalog::default();
    foreign_cat.settings.insert(
        PQ_MAX_PROOFS_SETTING.into(),
        SettingRule {
            initial: 4,
            min: 1,
            max: 16,
            required_switch: None,
            widened: None,
        },
    );
    foreign_cat.settings.insert(
        super::slots::PQ_MAX_VERIFY_UNITS_SETTING.into(),
        SettingRule {
            initial: 4_080,
            min: 256,
            max: 4_096,
            required_switch: None,
            widened: None,
        },
    );
    // Ratify slot 1 and slot 2 using foreign catalog nodes (no mark_block_final in between).
    let mut net = Network::new();
    net.nodes = (0..6)
        .map(|i| {
            let v = s
                .content
                .validators
                .iter()
                .find(|v| v.validator_id() == six().ids[i])
                .unwrap();
            SlotsEngine::new(
                v.first_view.view().clone(),
                &six().keys[i],
                &six().public,
                s.genesis(foreign_cat.clone()),
                &check,
            )
            .unwrap()
        })
        .collect();
    // Deliver slot 1 (4 -> 8) directly.
    net.propose(0, &a1);
    net.drain();
    for i in 0..6 {
        net.tick(i, t1);
    }
    net.settle(1, false, false);
    // Advance mark_block_final on foreign nodes only so foreign nodes ratify slot 2 (8 -> 16)
    // for our test proof, simulating a foreign catalog that chained 4 -> 8 -> 16 in 15s.
    let v1 = net.nodes[0].ratified()[&1];
    for n in &mut net.nodes {
        n.mark_block_final(t1, [(1, v1)]).unwrap();
    }
    net.propose(0, &a2);
    net.drain();
    for i in 0..6 {
        net.tick(i, t2);
    }
    net.settle(2, false, false);

    let mut eng = SlotsEngine::new(
        s.content
            .validators
            .iter()
            .find(|v| v.validator_id() == six().ids[5])
            .unwrap()
            .first_view
            .view()
            .clone(),
        &six().keys[5],
        &six().public,
        s.genesis_built_in(carryover).unwrap(),
        &check,
    )
    .unwrap();
    eng.advance_time(t2);
    let _ = eng.tick(t2).unwrap();
    for slot in [1u64, 2] {
        for f in &net.nodes[0].slot_proof(slot).unwrap().frames {
            let _ = eng.receive(f);
        }
    }
    for f in net.nodes[0].stored_messages() {
        let code = f[4 + chain().encode().len() + 40];
        if code == 4 {
            let _ = eng.receive(f);
        }
    }

    // 1. Single block landing 4 -> 8 -> 16 applies each due change in slot order
    //    (4 -> 8, then 8 -> 16) without COB-18 abstention and yields (16, 4_080).
    let combined = block(
        1,
        t2 + W,
        t2,
        vec![
            ListedAmendment {
                time_ms: t1,
                amendment: a1.clone(),
            },
            ListedAmendment {
                time_ms: t2,
                amendment: a2.clone(),
            },
        ],
    );
    assert_eq!(
        may_vote(&eng, &replay, &built_in_caps, &combined),
        VoteOutcome::Vote
    );
    let mut combined_replay = replay.clone();
    combined_replay.apply_block(&combined).unwrap();
    assert_eq!(
        combined_replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(16, 4_080).unwrap()
    );
    assert!(combined_replay
        .unknown_effective_changes(&built_in_caps)
        .is_empty());

    // 2. Two separate blocks: Block 1 puts 8 in force, then Block 2 steps 8 -> 16 -> both Vote!
    let b1 = block(
        1,
        t1 + W,
        t1,
        vec![ListedAmendment {
            time_ms: t1,
            amendment: a1,
        }],
    );
    assert_eq!(
        may_vote(&eng, &replay, &built_in_caps, &b1),
        VoteOutcome::Vote
    );
    replay.apply_block(&b1).unwrap();
    assert_eq!(
        replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(8, 4_080).unwrap()
    );
    let b2 = block(
        2,
        t2 + W,
        t2,
        vec![ListedAmendment {
            time_ms: t2,
            amendment: a2,
        }],
    );
    assert_eq!(
        may_vote(&eng, &replay, &built_in_caps, &b2),
        VoteOutcome::Vote
    );
    replay.apply_block(&b2).unwrap();
    assert_eq!(
        replay.pq_block_quota().unwrap(),
        PqBlockQuota::new(16, 4_080).unwrap()
    );
}

#[test]
fn review_964_point3_illegal_pq_step_and_pair_remembered_across_later_blocks_and_replay() {
    use super::slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING};
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let s = start();
    let built_in_caps = ProgramCapabilities::built_in();
    let t1 = s.first_check_t_ms();
    let t2 = t1 + STEP;

    // Subcase A: Block 1 jumps 4 -> 16 (illegal step, even with U = 4080), then Block 2 sets
    // P back to 4 (making current value look valid again). Validator MUST keep abstaining both
    // live and after full replay_from_start!
    let cat_a = RuleCatalog::built_in_from_pq_quota(PqBlockQuota::new(4, 4_080).unwrap()).unwrap();
    let a1 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    let a2 = amendment(
        2,
        a1.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    );
    let b1 = block(
        1,
        t1 + W,
        t1,
        vec![ListedAmendment {
            time_ms: t1,
            amendment: a1,
        }],
    );
    let b2 = block(
        2,
        t2 + W,
        t2,
        vec![ListedAmendment {
            time_ms: t2,
            amendment: a2,
        }],
    );
    let mut replay_a =
        BlockReplayState::new(s.clone(), cat_a.switches.clone(), cat_a.initial_settings()).unwrap();
    replay_a.apply_block(&b1).unwrap();
    assert_eq!(
        replay_a
            .unknown_effective_changes(&built_in_caps)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        vec![1],
        "illegal 4 -> 16 step must be recorded in unknown_effective_changes after Block 1"
    );
    replay_a.apply_block(&b2).unwrap();
    assert_eq!(
        replay_a.pq_block_quota().unwrap(),
        PqBlockQuota::new(4, 4_080).unwrap()
    );
    assert_eq!(
        replay_a
            .unknown_effective_changes(&built_in_caps)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        vec![1],
        "later valid P = 4 block must NOT clear previously unapplicable 4 -> 16 step"
    );
    let replayed_a = replay_from_start(
        s.clone(),
        cat_a.switches.clone(),
        cat_a.initial_settings(),
        &[b1, b2],
    )
    .unwrap();
    assert_eq!(
        replayed_a
            .unknown_effective_changes(&built_in_caps)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        vec![1],
        "replaying blocks from start must preserve unapplicable 4 -> 16 step"
    );

    // Subcase B: Block 1 breaks coupling (4, 1024) -> (8, 1024), then Block 2 sets U = 2040.
    // Validator MUST still report slot 1 live and after replay!
    let cat_b = RuleCatalog::built_in();
    let c1 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    let c2 = amendment(
        2,
        c1.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    );
    let cb1 = block(
        1,
        t1 + W,
        t1,
        vec![ListedAmendment {
            time_ms: t1,
            amendment: c1,
        }],
    );
    let cb2 = block(
        2,
        t2 + W,
        t2,
        vec![ListedAmendment {
            time_ms: t2,
            amendment: c2,
        }],
    );
    let replayed_b = replay_from_start(
        s,
        cat_b.switches.clone(),
        cat_b.initial_settings(),
        &[cb1, cb2],
    )
    .unwrap();
    assert_eq!(
        replayed_b
            .unknown_effective_changes(&built_in_caps)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        vec![1],
        "later U = 2040 block must NOT clear Block 1's invalid (8, 1024) coupling state"
    );
}

#[test]
fn review_964_r3_point1_two_pq_changes_same_result_in_one_or_two_blocks_and_next_ten_votes() {
    use super::slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING};
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let s = start();
    let built_in_caps = ProgramCapabilities::built_in();
    let t1 = s.first_check_t_ms();
    let t2 = t1 + STEP;

    let ratify = |engine: &mut SlotsEngine<'_>, a: &Amendment, t: u64| {
        let v = Value {
            amendment_digest: a.digest().unwrap(),
            time: t,
        };
        engine
            .receive(&frame(1, a.slot, MessageBody::Init(a.clone())))
            .unwrap();
        for body in [
            MessageBody::ValueFinish { round: 1, value: v },
            super::binary::BinaryMessage::Finish { bit: true }.into_body(1),
            super::binary::BinaryMessage::Finish { bit: false }.into_body(0),
            MessageBody::Accept {
                amendment_digest: v.amendment_digest,
                time: v.time,
            },
        ] {
            for i in 1..=4 {
                let _ = engine.receive(&frame(i, a.slot, body.clone())).unwrap();
            }
        }
    };
    let check_all = |engine: &mut SlotsEngine<'_>, t: u64| {
        for i in 0..6 {
            let _ = engine
                .receive(&frame(
                    i,
                    0,
                    MessageBody::Check {
                        time: t,
                        pairs: Vec::new(),
                    },
                ))
                .unwrap();
        }
    };

    // Subcase A: Two `pq_max_proofs_per_block_v1` changes ([P -> 8, P -> 16] from (4, 4_080)),
    // ratified by others (node 0 never supported them), once in ONE block and once in TWO blocks.
    // Both validators must end with identical `(16, 4_080)` values and vote on the next 10 blocks,
    // including after cold restart (replaying from stored state & blocks).
    let cat_p = RuleCatalog::built_in_from_pq_quota(PqBlockQuota::new(4, 4_080).unwrap()).unwrap();
    let p1 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    let p2 = amendment(
        2,
        p1.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    let mut eng_one = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        s.genesis(cat_p.clone()),
        &|_| true,
    )
    .unwrap();
    let mut eng_two = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        s.genesis(cat_p.clone()),
        &|_| true,
    )
    .unwrap();
    for eng in [&mut eng_one, &mut eng_two] {
        ratify(eng, &p1, t1);
        ratify(eng, &p2, t2);
        check_all(eng, t1);
        check_all(eng, t2);
    }

    let mut replay_one =
        BlockReplayState::new(s.clone(), cat_p.switches.clone(), cat_p.initial_settings()).unwrap();
    let mut replay_two =
        BlockReplayState::new(s.clone(), cat_p.switches.clone(), cat_p.initial_settings()).unwrap();

    // Validator 1 receives both changes in ONE block (height 1, z = t2).
    let b_one = block(
        1,
        t2 + W,
        t2,
        vec![
            ListedAmendment {
                time_ms: t1,
                amendment: p1.clone(),
            },
            ListedAmendment {
                time_ms: t2,
                amendment: p2.clone(),
            },
        ],
    );
    assert_eq!(
        may_vote(&eng_one, &replay_one, &built_in_caps, &b_one),
        VoteOutcome::Vote
    );
    replay_one.apply_block(&b_one).unwrap();
    eng_one
        .mark_block_final_at(
            b_one.x_ms,
            b_one.fields.z_ms,
            [
                (
                    1,
                    Value {
                        amendment_digest: p1.digest().unwrap(),
                        time: t1,
                    },
                ),
                (
                    2,
                    Value {
                        amendment_digest: p2.digest().unwrap(),
                        time: t2,
                    },
                ),
            ],
        )
        .unwrap();

    // Validator 2 receives the same two changes across TWO blocks (heights 1 and 2).
    let b_two_1 = block(
        1,
        t1 + W,
        t1,
        vec![ListedAmendment {
            time_ms: t1,
            amendment: p1.clone(),
        }],
    );
    assert_eq!(
        may_vote(&eng_two, &replay_two, &built_in_caps, &b_two_1),
        VoteOutcome::Vote
    );
    replay_two.apply_block(&b_two_1).unwrap();
    eng_two
        .mark_block_final_at(
            b_two_1.x_ms,
            b_two_1.fields.z_ms,
            [(
                1,
                Value {
                    amendment_digest: p1.digest().unwrap(),
                    time: t1,
                },
            )],
        )
        .unwrap();

    let b_two_2 = block(
        2,
        t2 + W,
        t2,
        vec![ListedAmendment {
            time_ms: t2,
            amendment: p2.clone(),
        }],
    );
    assert_eq!(
        may_vote(&eng_two, &replay_two, &built_in_caps, &b_two_2),
        VoteOutcome::Vote
    );
    replay_two.apply_block(&b_two_2).unwrap();
    eng_two
        .mark_block_final_at(
            b_two_2.x_ms,
            b_two_2.fields.z_ms,
            [(
                2,
                Value {
                    amendment_digest: p2.digest().unwrap(),
                    time: t2,
                },
            )],
        )
        .unwrap();

    // Both end with identical values and zero COB-18 unknown changes.
    let expected_quota = PqBlockQuota::new(16, 4_080).unwrap();
    assert_eq!(replay_one.pq_block_quota().unwrap(), expected_quota);
    assert_eq!(replay_two.pq_block_quota().unwrap(), expected_quota);
    assert_eq!(replay_one.settings, replay_two.settings);
    assert!(replay_one
        .unknown_effective_changes(&built_in_caps)
        .is_empty());
    assert!(replay_two
        .unknown_effective_changes(&built_in_caps)
        .is_empty());

    // Vote on the next 10 blocks both live and after a cold restart.
    let mut blocks_one = vec![b_one];
    let mut blocks_two = vec![b_two_1, b_two_2];
    for step in 1..=10u64 {
        let z = t2 + step * STEP;
        let x = z + W;
        check_all(&mut eng_one, z);
        check_all(&mut eng_two, z);
        let next_one = block(1 + step, x, z, vec![]);
        let next_two = block(2 + step, x, z, vec![]);
        assert_eq!(
            may_vote(&eng_one, &replay_one, &built_in_caps, &next_one),
            VoteOutcome::Vote,
            "one-block validator must vote on subsequent block {step}/10"
        );
        assert_eq!(
            may_vote(&eng_two, &replay_two, &built_in_caps, &next_two),
            VoteOutcome::Vote,
            "two-block validator must vote on subsequent block {step}/10"
        );
        replay_one.apply_block(&next_one).unwrap();
        replay_two.apply_block(&next_two).unwrap();
        eng_one.mark_block_final_at(x, z, []).unwrap();
        eng_two.mark_block_final_at(x, z, []).unwrap();
        blocks_one.push(next_one);
        blocks_two.push(next_two);

        if step == 5 {
            // Cold restart midpoint: reload both engines from stored state and replay blocks.
            let (rec_one, _) = SlotsEngine::from_stored_state_at(
                s.genesis(cat_p.clone()),
                &six().keys[0],
                &six().public,
                &eng_one.stored_state(),
                &|_| true,
                x,
            )
            .unwrap();
            let (rec_two, _) = SlotsEngine::from_stored_state_at(
                s.genesis(cat_p.clone()),
                &six().keys[0],
                &six().public,
                &eng_two.stored_state(),
                &|_| true,
                x,
            )
            .unwrap();
            eng_one = rec_one;
            eng_two = rec_two;
            replay_one = replay_from_start(
                s.clone(),
                cat_p.switches.clone(),
                cat_p.initial_settings(),
                &blocks_one,
            )
            .unwrap();
            replay_two = replay_from_start(
                s.clone(),
                cat_p.switches.clone(),
                cat_p.initial_settings(),
                &blocks_two,
            )
            .unwrap();
            assert_eq!(replay_one.pq_block_quota().unwrap(), expected_quota);
            assert_eq!(replay_two.pq_block_quota().unwrap(), expected_quota);
        }
    }

    // Subcase B: Two `pq_max_verify_units_per_block_v1` changes ([U -> 2_040, U -> 4_080]
    // from (4, 1_024)) in one block vs two blocks also produce identical `(4, 4_080)` with no abstention.
    let cat_u = RuleCatalog::built_in();
    let u1 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    );
    let u2 = amendment(
        2,
        u1.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 4_080,
        },
    );
    let replayed_u_one = replay_from_start(
        s.clone(),
        cat_u.switches.clone(),
        cat_u.initial_settings(),
        &[block(
            1,
            t2 + W,
            t2,
            vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: u1.clone(),
                },
                ListedAmendment {
                    time_ms: t2,
                    amendment: u2.clone(),
                },
            ],
        )],
    )
    .unwrap();
    let replayed_u_two = replay_from_start(
        s.clone(),
        cat_u.switches.clone(),
        cat_u.initial_settings(),
        &[
            block(
                1,
                t1 + W,
                t1,
                vec![ListedAmendment {
                    time_ms: t1,
                    amendment: u1,
                }],
            ),
            block(
                2,
                t2 + W,
                t2,
                vec![ListedAmendment {
                    time_ms: t2,
                    amendment: u2,
                }],
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        replayed_u_one.pq_block_quota().unwrap(),
        PqBlockQuota::new(4, 4_080).unwrap()
    );
    assert_eq!(replayed_u_one.settings, replayed_u_two.settings);
    assert!(replayed_u_one
        .unknown_effective_changes(&built_in_caps)
        .is_empty());
    assert!(replayed_u_two
        .unknown_effective_changes(&built_in_caps)
        .is_empty());

    // Subcase C: Illegal step (`8 -> 4 -> 16`, where slot 2 jumps 4 -> 16) STILL triggers
    // COB-18 abstention on slot 2 because `4 -> 16` cannot be applied.
    let cat_bad =
        RuleCatalog::built_in_from_pq_quota(PqBlockQuota::new(8, 4_080).unwrap()).unwrap();
    let b_p4 = amendment(
        1,
        ID,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    );
    let b_p16 = amendment(
        2,
        b_p4.digest().unwrap(),
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    let bad_replayed = replay_from_start(
        s,
        cat_bad.switches.clone(),
        cat_bad.initial_settings(),
        &[block(
            1,
            t2 + W,
            t2,
            vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: b_p4,
                },
                ListedAmendment {
                    time_ms: t2,
                    amendment: b_p16,
                },
            ],
        )],
    )
    .unwrap();
    assert_eq!(
        bad_replayed
            .unknown_effective_changes(&built_in_caps)
            .iter()
            .map(|r| r.slot)
            .collect::<Vec<_>>(),
        vec![2],
        "illegal 4 -> 16 step in slot 2 must still trigger COB-18 abstention"
    );
}
