use super::broadcast::*;
use super::view::*;
use super::wire::*;
use postfiat_crypto_provider::{
    hex_to_bytes, sha3_256_bytes, sha3_384_bytes, signature, SignatureKeyPair,
    SignatureScheme::MlDsa87,
};
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(super) fn chain() -> Chain {
    Chain::new("postfiat-testnet-1", [0x70; 48], 0x01020304).unwrap()
}

fn change(value: u64) -> Amendment {
    Amendment {
        chain: chain(),
        slot: 7,
        previous: Digest([0x55; 48]),
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value,
        },
    }
}

pub(super) fn subset(ids: &[ValidatorId], t: u16, q: u16) -> EssentialSubset {
    let mut members = ids.to_vec();
    members.sort();
    EssentialSubset::new(members, t, q).unwrap()
}

pub(super) fn view(owner: ValidatorId, subsets: Vec<EssentialSubset>) -> TrustView {
    TrustView::new(chain(), owner, 4, 1, subsets).unwrap()
}

fn id(i: u8) -> ValidatorId {
    ValidatorId([i; 32])
}

// bls12_381 0.8.0, g2_compressed_valid_test_vectors.dat, element 1 (generator).
fn generator() -> [u8; 96] {
    hex_to_bytes(concat!(
        "93e02b6052719f607dacd3a088274f65596bd0d09920b61ab5da61bbdc7f5049",
        "334cf11213945d57e5ac7d055d042b7e024aa2b2f08f0a91260805272dc51051",
        "c6e47ad4fa403b02b4510b647ae3d1770bac0326a805bbefd48056c8c121bdb8"
    ))
    .unwrap()
    .try_into()
    .unwrap()
}

fn fixture_key(key: &[u8; 96]) -> bool {
    key == &generator()
}

pub(super) struct Six {
    pub keys: Vec<SignatureKeyPair>,
    pub public: Vec<PublicKey>,
    pub ids: Vec<ValidatorId>,
}

pub(super) fn six() -> &'static Six {
    static SIX: OnceLock<Six> = OnceLock::new();
    SIX.get_or_init(|| {
        let keys: Vec<_> = (0..6)
            .map(|i| signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap())
            .collect();
        let public = keys
            .iter()
            .map(|k| k.public_key.as_slice().try_into().unwrap())
            .collect();
        let ids = keys
            .iter()
            .map(|k| ValidatorId::from_public_key(&k.public_key).unwrap())
            .collect();
        Six { keys, public, ids }
    })
}

pub(super) fn uniform(i: usize) -> TrustView {
    view(six().ids[i], vec![subset(&six().ids, 1, 5)])
}

fn ballot(i: usize, a: &Amendment) -> Ballot {
    Ballot {
        proposer: six().ids[i],
        slot: a.slot,
        amendment_digest: a.digest().unwrap(),
    }
}

fn node(i: usize) -> BroadcastEngine<'static> {
    BroadcastEngine::new(uniform(i), &six().keys[i], &six().public, &fixture_key).unwrap()
}

pub(super) fn frame(i: usize, slot: u64, body: MessageBody) -> Vec<u8> {
    Message {
        chain: chain(),
        sender: six().ids[i],
        slot,
        body,
    }
    .encode(Some(&six().keys[i]))
    .unwrap()
}

fn vote(i: usize, b: Ballot, ready: bool) -> Vec<u8> {
    let Ballot {
        proposer,
        slot,
        amendment_digest,
    } = b;
    frame(
        i,
        slot,
        if ready {
            MessageBody::Ready {
                proposer,
                amendment_digest,
            }
        } else {
            MessageBody::Echo {
                proposer,
                amendment_digest,
            }
        },
    )
}

pub(super) fn read(i: usize, bytes: &[u8]) -> Message {
    Message::decode(bytes, Some(&six().public[i]), &fixture_key).unwrap()
}

pub(super) fn codes(out: &[Outbound]) -> Vec<u8> {
    out.iter()
        .map(|o| {
            ParsedFrame::parse(&o.frame, &fixture_key)
                .unwrap()
                .message
                .body
                .type_code()
        })
        .collect()
}

#[test]
fn cob_6_pure_modules_have_no_io_clocks_or_block_dependencies() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/v2");
    let mut checked = BTreeSet::new();
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.ends_with("tests.rs")
            || path.ends_with("binary_tests.rs")
            || path.ends_with("blocks_tests.rs")
            || path.ends_with("handover_tests.rs")
            || path.ends_with("value_tests.rs")
            || path.ends_with("slots_tests.rs")
            || path.ends_with("sync_tests.rs")
            || path.ends_with("coin_tests.rs")
        {
            continue;
        }
        assert_eq!(path.extension().unwrap(), "rs");
        let source = std::fs::read_to_string(&path).unwrap();
        let code: String = source
            .lines()
            .map(|l| l.split("//").next().unwrap())
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect();
        for banned in [
            "::fs",
            "::io",
            "::net",
            "::time",
            "::thread",
            "SystemTime",
            "Instant",
            "chrono",
            "tokio",
            "async_std",
            "std::{",
            "std::process",
            "std::os",
            "std::env",
            "TcpStream",
            "UdpSocket",
            "reqwest",
            "socket2",
            "File::",
            "OpenOptions",
            "read_to_string(",
            "sleep(",
            "now(",
            "clock",
            "timestamp",
            "include!(",
            "include_str!(",
            "include_bytes!(",
        ] {
            assert!(!code.contains(banned), "{path:?} contains {banned}");
        }
        // Only the block, start-state and handover modules may reference blocks
        // or block_key fields. Pure agreement modules remain independent of blocks.
        let is_block_layer = path.ends_with("blocks.rs")
            || path.ends_with("start_state.rs")
            || path.ends_with("handover.rs");
        let code = if path.ends_with("slots.rs") || path.ends_with("sync.rs") {
            code.replace("mark_block_final", "")
                .replace("final_block_z", "")
                .replace("block_key", "")
        } else if path.ends_with("wire.rs") {
            code.replace("block_key", "")
        } else {
            code
        };
        if !is_block_layer {
            assert!(!code.contains("block_"), "{path:?} contains block_");
            let code = if path.ends_with("wire.rs") {
                code.replace("CobaltBlockFields", "")
            } else if path.ends_with("mod.rs") {
                code.replace("modblocks;", "")
                    .replace("modblocks_tests;", "")
                    .replace("modhandover;", "")
                    .replace("modhandover_tests;", "")
                    .replace("modstart_state;", "")
            } else {
                code
            };
            for banned in ["Block", "block::", "blocks::", "modblock"] {
                assert!(!code.contains(banned), "{path:?} contains {banned}");
            }
        }
        checked.insert(path.file_name().unwrap().to_str().unwrap().to_owned());
    }
    assert_eq!(
        checked,
        [
            "binary.rs",
            "blocks.rs",
            "broadcast.rs",
            "coin.rs",
            "handover.rs",
            "mod.rs",
            "slots.rs",
            "start_state.rs",
            "sync.rs",
            "value.rs",
            "view.rs",
            "wire.rs"
        ]
        .map(str::to_owned)
        .into()
    );
}

fn chain_bytes() -> Vec<u8> {
    let mut bytes = b"\x12postfiat-testnet-1".to_vec();
    bytes.extend_from_slice(&[0x70; 48]);
    bytes.extend_from_slice(&[1, 2, 3, 4]);
    bytes
}

#[test]
fn appendix_a_view_and_signed_view_exact_bytes_and_member_limits() {
    let owner = six().ids[0];
    let key = &six().keys[0];
    let v = TrustView::new(
        chain(),
        owner,
        0x0102030405060708,
        0x1020304050607080,
        vec![
            subset(&[id(1), id(2), id(3), id(4)], 1, 3),
            subset(&[id(5)], 0, 1),
        ],
    )
    .unwrap();
    let mut header = chain_bytes();
    header.extend_from_slice(&owner.0);
    header.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    header.extend_from_slice(&[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80]);
    let mut raw = header.clone();
    raw.extend_from_slice(&[0, 2, 0, 4, 0, 1, 0, 3]);
    for i in 1..=4 {
        raw.extend_from_slice(&[i; 32]);
    }
    raw.extend_from_slice(&[0, 1, 0, 0, 0, 1]);
    raw.extend_from_slice(&[5; 32]);
    assert_eq!(v.encode(), raw);
    assert_eq!(TrustView::decode(&raw).unwrap(), v);
    let signed = v.sign(key).unwrap().encode();
    assert_eq!(signed.len(), raw.len() + 4627);
    assert_eq!(&signed[..raw.len()], raw);
    signature::verify(
        MlDsa87,
        &key.public_key,
        b"postfiat.cobalt.v2",
        &[b"postfiat.cobalt.view.v2\0".as_slice(), &raw].concat(),
        &signed[raw.len()..],
    )
    .unwrap();

    for count in [0u16, 1001] {
        let mut bytes = header.clone();
        bytes.extend_from_slice(&count.to_be_bytes());
        assert_eq!(TrustView::decode(&bytes), Err(Error::InvalidView));
    }
    // Each subset is sound on its own. Repeated members count in both.
    let mut large = vec![0x01, 0xf5, 0, 0, 0, 251];
    for i in 0..501u16 {
        large.extend_from_slice(&[0; 30]);
        large.extend_from_slice(&i.to_be_bytes());
    }
    assert_eq!(
        EssentialSubset::decode(&large).unwrap().members().len(),
        501
    );
    header.extend_from_slice(&[0, 2]);
    header.extend_from_slice(&large);
    header.extend_from_slice(&large);
    assert_eq!(TrustView::decode(&header), Err(Error::InvalidView));
}

#[test]
fn appendix_a_amendment_field_order_action_codes_and_switch_bytes() {
    let a = change(0);
    let mut header = chain_bytes();
    header.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 7]);
    header.extend_from_slice(&[0x55; 48]);
    let check = |body, fields: Vec<u8>| {
        let amendment = Amendment { body, ..a.clone() };
        let mut expected = header.clone();
        expected.extend(fields);
        assert_eq!(amendment.encode().unwrap(), expected);
        assert_eq!(
            Amendment::decode(&expected, &fixture_key).unwrap(),
            amendment
        );
    };
    let key = six().public[2];
    let bridge = [0x42u8; 64];
    for (code, action) in [
        (
            1,
            ValidatorAction::Add {
                block_key: Box::new(key),
                bridge_key: bridge,
            },
        ),
        (
            2,
            ValidatorAction::Replace {
                block_key: Box::new(key),
                bridge_key: bridge,
            },
        ),
        (3, ValidatorAction::Remove),
    ] {
        let mut fields = vec![1, code];
        fields.extend_from_slice(&[7; 32]);
        fields.extend_from_slice(if code == 3 { &[0; 2592] } else { &key });
        fields.extend_from_slice(if code == 3 { &[0; 64] } else { &bridge });
        check(AmendmentBody::Validator { id: id(7), action }, fields);
    }
    for (enabled, flag) in [(false, 0), (true, 1)] {
        check(
            AmendmentBody::RuleSwitch {
                name: "ab".into(),
                enabled,
            },
            vec![2, 2, b'a', b'b', flag],
        );
    }
    let mut fields = vec![4, 2];
    fields.extend_from_slice(&[9; 32]);
    fields.extend_from_slice(&generator());
    check(
        AmendmentBody::RemoveCoinKey {
            dealer: id(9),
            key: CoinKey::new(generator(), &fixture_key).unwrap(),
        },
        fields,
    );
}

#[test]
fn appendix_a_chain_lengths_and_zero_slot_constraints() {
    for len in [0, 64] {
        let c = Chain::new("x".repeat(len), [0; 48], 1).unwrap();
        assert_eq!(c.encode()[0] as usize, len);
        assert_eq!(Chain::decode(&c.encode()).unwrap(), c);
    }
    assert_eq!(Chain::new("x".repeat(65), [0; 48], 1), Err(Error::Length));
    let mut too_long = vec![65];
    too_long.extend_from_slice(&[0; 65 + 48 + 4]);
    assert_eq!(Chain::decode(&too_long), Err(Error::Length));

    let a = change(9);
    let mut bytes = a.encode().unwrap();
    let slot = chain_bytes().len();
    bytes[slot..slot + 8].fill(0);
    assert_eq!(
        Amendment::decode(&bytes, &fixture_key),
        Err(Error::WrongSlot)
    );
    let zero = Amendment {
        slot: 0,
        ..a.clone()
    };
    assert_eq!(zero.encode(), Err(Error::WrongSlot));

    let b = ballot(0, &a);
    for (mut raw, wrong_slot) in [
        (frame(0, 7, MessageBody::Init(a.clone())), 0),
        (vote(0, b, false), 0),
        (vote(0, b, true), 0),
        (
            frame(0, 0, MessageBody::GetAmendment(b.amendment_digest)),
            1,
        ),
        (frame(0, 0, MessageBody::Amendment(a.clone())), 1),
    ] {
        let mut msg = read(0, &raw);
        msg.slot = wrong_slot.into();
        assert_eq!(msg.encode(Some(&six().keys[0])), Err(Error::WrongSlot));
        raw[4 + slot + 32 + 7] = wrong_slot;
        assert_eq!(
            Message::decode(&raw, Some(&six().public[0]), &fixture_key),
            Err(Error::WrongSlot)
        );
    }
    let mut msg = Message {
        chain: chain(),
        sender: six().ids[0],
        slot: 0,
        body: MessageBody::Amendment(a),
    };
    let mut raw = msg.encode(Some(&six().keys[0])).unwrap();
    msg.chain.protocol_version += 1;
    assert_eq!(msg.payload(), Err(Error::WrongChain));
    raw[4 + slot - 1] ^= 1;
    assert_eq!(
        Message::decode(&raw, Some(&six().public[0]), &fixture_key),
        Err(Error::WrongChain)
    );
}

#[test]
fn appendix_a_rejects_an_oversized_frame_even_when_its_length_prefix_matches() {
    let mut bytes = vec![0; MAX_MESSAGE_BYTES + 5];
    bytes[..4].copy_from_slice(&((MAX_MESSAGE_BYTES + 1) as u32).to_be_bytes());
    assert_eq!(
        Message::decode(&bytes, Some(&six().public[0]), &fixture_key),
        Err(Error::Length)
    );
}

#[test]
fn appendix_a_sizes_domains_and_signed_round_trips() {
    let key = &six().keys[0];
    let sender = six().ids[0];
    assert_eq!(sender.0, sha3_256_bytes(&key.public_key));
    assert_eq!(key.public_key.len(), 2592);
    let c = chain();
    assert_eq!(c.encode(), chain_bytes());
    assert_eq!(&c.encode()[67..], &[1, 2, 3, 4]);
    assert_eq!(Chain::decode(&c.encode()).unwrap(), c);
    let a = change(0x0102030405060708);
    let d = a.digest().unwrap();
    let mut expected = chain_bytes();
    expected.extend_from_slice(&7u64.to_be_bytes());
    expected.extend_from_slice(&[0x55; 48]);
    expected.extend_from_slice(b"\x03\x03fee\x01\x02\x03\x04\x05\x06\x07\x08");
    assert_eq!(a.encode().unwrap(), expected);
    let digest =
        |tag: &[u8], payload: &[u8]| Digest(sha3_384_bytes(&[tag, &[0], payload].concat()));
    assert_eq!(d, digest(b"postfiat.cobalt.amendment.v2", &expected));
    for ready in [false, true] {
        let bytes = vote(0, ballot(1, &a), ready);
        assert_eq!(bytes.len() - 4, 4819);
        assert_eq!(bytes[..4], 4819u32.to_be_bytes());
        let mut payload = chain_bytes();
        payload.extend_from_slice(&sender.0);
        payload.extend_from_slice(&7u64.to_be_bytes());
        payload.push(if ready { 3 } else { 2 });
        payload.extend_from_slice(&six().ids[1].0);
        payload.extend_from_slice(&d.0);
        assert_eq!(&bytes[4..4 + payload.len()], payload);
        let message = read(0, &bytes);
        assert_eq!(
            message.digest().unwrap(),
            digest(b"postfiat.cobalt.message.v2", &payload)
        );
        let signed_again = message.encode(Some(key)).unwrap();
        assert_ne!(signed_again, bytes);
        assert_eq!(read(0, &signed_again), message);
        signature::verify(
            MlDsa87,
            &key.public_key,
            b"postfiat.cobalt.v2",
            &[b"postfiat.cobalt.message.v2\0".as_slice(), &payload].concat(),
            &bytes[4 + payload.len()..],
        )
        .unwrap();
    }

    let longest = Chain::new("x".repeat(64), [3; 48], 1).unwrap();
    let largest = Amendment {
        chain: longest.clone(),
        body: AmendmentBody::Validator {
            id: sender,
            action: ValidatorAction::Add {
                block_key: Box::new(six().public[2]),
                bridge_key: [0x11; 64],
            },
        },
        ..a
    };
    assert_eq!(largest.encode().unwrap().len(), MAX_AMENDMENT_BYTES);
    assert_eq!(MAX_AMENDMENT_BYTES, 2_863);
    let init = Message {
        chain: longest.clone(),
        sender,
        slot: 7,
        body: MessageBody::Init(largest),
    };
    let bytes = init.encode(Some(key)).unwrap();
    assert_eq!(bytes.len() - 4, 7648);
    assert_eq!(read(0, &bytes), init);

    let one = subset(&[sender], 0, 1);
    assert_eq!(EssentialSubset::decode(&one.encode()).unwrap(), one);
    assert_eq!(
        EssentialSubset::decode(&[one.encode(), vec![0]].concat()),
        Err(Error::TrailingBytes)
    );
    let mut s = longest.encode();
    s.extend_from_slice(&[0, 1, 0, 0, 0, 1]);
    s.extend_from_slice(&sender.0);
    assert_eq!(
        one.digest(&longest),
        digest(b"postfiat.cobalt.subset.v2", &s)
    );
    let v = TrustView::new(longest.clone(), sender, 9, 12, vec![one.clone(); 1000]).unwrap();
    assert_eq!(v.digest(), digest(b"postfiat.cobalt.view.v2", &v.encode()));
    let signed = v.clone().sign(key).unwrap();
    let bytes = signed.encode();
    assert_eq!(bytes.len(), 42794);
    assert_eq!(bytes.len() - v.encode().len(), 4627);
    assert_eq!(
        SignedTrustView::decode(&bytes, &key.public_key).unwrap(),
        signed
    );
    let split = bytes.len() - 4627;
    signature::verify(
        MlDsa87,
        &key.public_key,
        b"postfiat.cobalt.v2",
        &[b"postfiat.cobalt.view.v2\0".as_slice(), &bytes[..split]].concat(),
        &bytes[split..],
    )
    .unwrap();
    assert!(TrustView::new(longest, sender, 0, 1, vec![one; 1001]).is_err());
    assert!(SignedTrustView::decode(&bytes, &six().public[1]).is_err());
    let mut bad = bytes;
    bad[split] ^= 1;
    assert!(SignedTrustView::decode(&bad, &key.public_key).is_err());
}

#[test]
fn appendix_a_amendments_canonical_actions_and_lengths() {
    let key = Box::new(six().public[1]);
    let bridge = [0x33u8; 64];
    let a = change(42);
    let offset = a.chain.encode().len() + 8 + 48;
    for body in [
        AmendmentBody::Validator {
            id: id(8),
            action: ValidatorAction::Add {
                block_key: key.clone(),
                bridge_key: bridge,
            },
        },
        AmendmentBody::Validator {
            id: id(9),
            action: ValidatorAction::Replace {
                block_key: key,
                bridge_key: bridge,
            },
        },
        AmendmentBody::Validator {
            id: id(9),
            action: ValidatorAction::Remove,
        },
        AmendmentBody::RuleSwitch {
            name: "x".repeat(255),
            enabled: false,
        },
        AmendmentBody::RuleSwitch {
            name: "x".into(),
            enabled: true,
        },
        a.body.clone(),
        AmendmentBody::RemoveCoinKey {
            dealer: id(2),
            key: CoinKey::new(generator(), &fixture_key).unwrap(),
        },
    ] {
        let obj = Amendment { body, ..a.clone() };
        let mut bytes = obj.encode().unwrap();
        assert_eq!(Amendment::decode(&bytes, &fixture_key).unwrap(), obj);
        assert!(Amendment::decode(&bytes[..bytes.len() - 1], &fixture_key).is_err());
        bytes.push(0);
        assert_eq!(
            Amendment::decode(&bytes, &fixture_key),
            Err(Error::TrailingBytes)
        );
        bytes.pop();
        match bytes[offset] {
            1 => {
                if bytes[offset + 1] == 3 {
                    assert_eq!(bytes[offset + 34..offset + 34 + 2592], [0; 2592]);
                    assert_eq!(bytes[offset + 34 + 2592..], [0; 64]);
                    bytes[offset + 34] = 1;
                    assert!(Amendment::decode(&bytes, &fixture_key).is_err());
                    bytes[offset + 34] = 0;
                    bytes[offset + 34 + 2592] = 1;
                    assert!(Amendment::decode(&bytes, &fixture_key).is_err());
                } else {
                    // Zero bridge key is refused on add and replace (COB-11).
                    let saved = bytes[offset + 34 + 2592..].to_vec();
                    bytes[offset + 34 + 2592..].fill(0);
                    assert_eq!(
                        Amendment::decode(&bytes, &fixture_key),
                        Err(Error::InvalidKey)
                    );
                    bytes[offset + 34 + 2592..].copy_from_slice(&saved);
                }
                bytes[offset + 1] = 0;
            }
            2 => *bytes.last_mut().unwrap() = 2,
            3 => bytes[offset + 2] = 128,
            4 => {
                assert_eq!(bytes[offset + 1], 2);
                assert_eq!(
                    Amendment::decode(&bytes, &|_| false),
                    Err(Error::InvalidKey)
                );
                bytes[offset + 1] = 1;
            }
            _ => unreachable!(),
        }
        assert!(Amendment::decode(&bytes, &fixture_key).is_err());
        bytes[offset] = 5;
        assert!(Amendment::decode(&bytes, &fixture_key).is_err());
    }
    for name in ["é".to_owned(), "z".repeat(256)] {
        assert!(Amendment {
            body: AmendmentBody::Setting { name, value: 0 },
            ..a.clone()
        }
        .encode()
        .is_err());
    }
    for name in ["x".repeat(65), "☂".into()] {
        assert!(Chain::new(name, [0; 48], 1).is_err());
    }
    let mut infinity = [0; 96];
    infinity[0] = 0xc0;
    for invalid in [[0; 96], infinity] {
        assert_eq!(CoinKey::new(invalid, &|_| true), Err(Error::InvalidKey));
    }
}

#[test]
fn appendix_a_refuses_malformed_views_frames_signatures_and_reserved_types() {
    assert!(ValidatorId::from_public_key(&[0; 2591]).is_err());
    assert!(EssentialSubset::new(vec![id(1), id(1)], 0, 2).is_err());
    assert!(EssentialSubset::new(vec![id(2), id(1)], 0, 2).is_err());
    assert!(TrustView::new(chain(), id(1), 1, 1, vec![]).is_err());
    let v = uniform(0);
    let mut raw = v.encode();
    let start = raw.len() - 6 * 32;
    raw.copy_within(start..start + 32, start + 32);
    assert_eq!(TrustView::decode(&raw), Err(Error::InvalidSubset));
    let mut raw = v.encode();
    raw[start - 6..start - 4].copy_from_slice(&u16::MAX.to_be_bytes());
    assert!(TrustView::decode(&raw).is_err());
    assert!(TrustView::decode(&[v.encode(), vec![0]].concat()).is_err());
    assert!(v.sign(&six().keys[1]).is_err());

    let bytes = vote(0, ballot(0, &change(12)), false);
    let type_pos = 4 + chain().encode().len() + 32 + 8;
    for kind in [0, 14, 17, 18, 19, 28, 29, 30, 32, 255] {
        let mut bad = bytes.clone();
        bad[type_pos] = kind;
        assert_eq!(
            Message::decode(&bad, Some(&six().public[0]), &fixture_key),
            Err(Error::UnsupportedType(kind))
        );
    }
    let mut receiver = node(1);
    for len in [0, 1, 3, 4, 5, 40, type_pos, bytes.len() - 1] {
        assert!(receiver.receive(&bytes[..len]).is_err());
    }
    let mut bad = bytes.clone();
    bad[..4].copy_from_slice(&((MAX_MESSAGE_BYTES + 1) as u32).to_be_bytes());
    assert!(receiver.receive(&bad).is_err());
    let mut bad = bytes.clone();
    bad.push(1);
    assert!(receiver.receive(&bad).is_err());
    bad[..4].copy_from_slice(&4820u32.to_be_bytes());
    assert_eq!(receiver.receive(&bad), Err(Error::TrailingBytes));
    let mut tampered = bytes.clone();
    tampered[type_pos + 1] ^= 1;
    assert!(matches!(
        receiver.receive(&tampered),
        Err(Error::Signature(_))
    ));
    let mut bad_sig = bytes.clone();
    *bad_sig.last_mut().unwrap() ^= 1;
    assert!(receiver.receive(&bad_sig).is_err());
    assert!(receiver.stored_messages().is_empty());
    assert_eq!(
        Message::decode(&bytes, Some(&six().public[2]), &fixture_key),
        Err(Error::WrongSigner)
    );
    assert!(Message::decode(&bytes, None, &fixture_key).is_err());
    let mut msg = read(0, &bytes);
    assert!(msg.encode(Some(&six().keys[1])).is_err());
    msg.slot = 0;
    assert_eq!(msg.payload(), Err(Error::WrongSlot));
    msg.body = MessageBody::Init(change(2));
    msg.slot = 6;
    assert_eq!(msg.payload(), Err(Error::WrongSlot));
    msg.slot = 7;
    msg.chain.protocol_version += 1;
    assert_eq!(msg.payload(), Err(Error::WrongChain));
    msg.body = MessageBody::GetAmendment(Digest([1; 48]));
    assert_eq!(msg.payload(), Err(Error::WrongSlot));
    msg.slot = 0;
    assert_eq!(msg.encode(None), Err(Error::WrongSigner));
    assert_eq!(
        receiver.receive(&msg.encode(Some(&six().keys[0])).unwrap()),
        Err(Error::WrongChain)
    );
}

#[test]
fn cob_2_cob_3_small_subsets_n_1_to_6_quorum_overlap_and_support() {
    // Independent enumeration from cobalt-v2-history.md. The two support
    // counterexamples test overlap. Liveness additionally needs 2*t < q.
    for n in 1..=6usize {
        let members: Vec<_> = (0..n as u8).map(id).collect();
        let sets: Vec<Validators> = (0..1usize << n)
            .map(|bits| {
                (0..n)
                    .filter(|i| bits & (1 << i) != 0)
                    .map(|i| members[i])
                    .collect()
            })
            .collect();
        for q in 1..=n {
            let groups: Vec<_> = sets.iter().filter(|g| g.len() == q).collect();
            for t in 0..=n {
                let overlap = n + t < 2 * q;
                let sound = overlap && 2 * t < q;
                let s = EssentialSubset::new(members.clone(), t as u16, q as u16);
                assert_eq!(s.is_ok(), sound, "{n} {t} {q}");
                let local = s.ok().map(|s| view(id(0), vec![s]));
                let mut contradiction = false;
                for liars in 0..=t {
                    for mut schedule in 0..3usize.pow((n - liars) as u32) {
                        let mut a: Validators = members[..liars].iter().copied().collect();
                        let mut b = a.clone();
                        for &member in &members[liars..] {
                            match schedule % 3 {
                                0 => {
                                    a.insert(member);
                                }
                                1 => {
                                    b.insert(member);
                                }
                                _ => {}
                            }
                            schedule /= 3;
                        }
                        contradiction |= a.len() >= q && b.len() >= q;
                        if let Some(v) = &local {
                            assert!(!(v.has_strong_support(&a) && v.has_strong_support(&b)));
                        }
                    }
                }
                assert_eq!(contradiction, !overlap);
                let mut too_weak = false;
                for a in &groups {
                    for working in &groups {
                        let common = *a & *working;
                        too_weak |= common.len() <= t;
                        if let Some(v) = &local {
                            assert!(v.has_strong_support(a));
                            assert!(v.has_weak_support(&common));
                        }
                    }
                }
                assert_eq!(too_weak, !overlap);
                if let Some(v) = &local {
                    for senders in &sets {
                        assert_eq!(v.has_strong_support(senders), senders.len() >= q);
                        assert_eq!(v.has_weak_support(senders), senders.len() > t);
                    }
                }
            }
        }
        assert!(!EssentialSubset::sound(n, 0, 0));
        assert!(!EssentialSubset::sound(n, 0, n as u16 + 1));
        assert!(!EssentialSubset::sound(n, n as u16 + 1, n as u16));
    }
}

#[test]
fn cob_1_cob_2_the_102_validators_share_100() {
    let shared: Vec<_> = (2..=101).map(id).collect();
    let common = subset(&shared, 33, 67);
    assert!(EssentialSubset::new(shared.clone(), 34, 67).is_err());
    assert!(!EssentialSubset::sound(102, 33, 67));
    let views = (1..=102).map(|i| {
        view(
            id(i),
            vec![
                common.clone(),
                subset(&[id(if i <= 51 { 1 } else { 102 })], 0, 1),
            ],
        )
    });
    let graph = TrustGraph::new(
        views,
        (2..35).map(id).collect(),
        (1..=102).filter(|i| !(2..35).contains(i)).map(id).collect(),
    )
    .unwrap();
    for i in 1..=102 {
        for j in 1..=102 {
            assert!(graph.are_fully_linked(id(i), id(j)));
        }
    }
    let graph = TrustGraph::new(
        (1..=102).map(|i| view(id(i), vec![common.clone()])),
        (2..36).map(id).collect(),
        Validators::new(),
    )
    .unwrap();
    assert!(!graph.are_linked(id(1), id(102)));
}

#[test]
fn cob_3_views_lean_health_reach_and_fault_fixed_points() {
    let ids = &six().ids;
    let honest: Validators = ids[..5].iter().copied().collect();
    let graph = TrustGraph::new((0..6).map(uniform), [ids[5]].into(), honest.clone()).unwrap();
    assert_eq!(graph.healthy_validators(), honest);
    assert_eq!(graph.unblocked_validators(), honest);
    assert!(graph.is_strongly_connected(ids[0]) && graph.is_weakly_connected(ids[0]));
    let two = TrustGraph::new(
        (0..6).map(uniform),
        [ids[4], ids[5]].into(),
        Validators::new(),
    )
    .unwrap();
    assert!(two.healthy_validators().is_empty());
    let stopped = TrustGraph::new(
        (0..6).map(uniform),
        [ids[5]].into(),
        ids[..4].iter().copied().collect(),
    )
    .unwrap();
    assert_eq!(stopped.healthy_validators(), honest);
    assert!(stopped.unblocked_validators().is_empty());
    assert!(stopped.are_linked(ids[0], ids[1]));
    assert!(!stopped.are_fully_linked(ids[0], ids[1]));

    // 0 -> 1 -> 2 -> 3. Reach follows stopped honest 1 but stops at liar 2.
    let path = (0..4).map(|i| view(id(i), vec![subset(&[id((i + 1).min(3))], 0, 1)]));
    let graph = TrustGraph::new(path, [id(2)].into(), [id(0), id(3)].into()).unwrap();
    assert_eq!(graph.reachable_validators(id(0)), [id(1), id(2)].into());
    assert_eq!(graph.healthy_validators(), [id(3)].into());
    let all: Vec<_> = (0..6).map(id).collect();
    let strict = subset(&all, 1, 6);
    let normal = subset(&all, 1, 5);
    let graph = TrustGraph::new(
        (0..6).map(|i| {
            view(
                id(i),
                vec![if i == 0 {
                    normal.clone()
                } else {
                    strict.clone()
                }],
            )
        }),
        Validators::new(),
        all.iter().copied().collect(),
    )
    .unwrap();
    assert!(!graph.are_linked(id(0), id(1))); // same members, different numbers
    assert!(graph.are_linked(id(1), id(2)));
    assert!(!graph.are_fully_linked(id(1), id(2))); // t > n - q
    assert!(!graph.is_strongly_connected(id(0)));
    assert!(!graph.is_weakly_connected(id(0)));
}

#[test]
fn cob_3_asymmetric_multi_subset_linked_no_contradiction_and_strong_gives_weak() {
    let all: Vec<_> = (0..6).map(id).collect();
    let common = subset(&all[..4], 1, 3);
    let left = view(id(0), vec![common.clone(), subset(&all[1..5], 1, 3)]);
    let right = view(id(1), vec![common.clone(), subset(&all[2..], 1, 3)]);
    let graph = TrustGraph::new(
        [left.clone(), right.clone()]
            .into_iter()
            .chain((2..6).map(|i| view(id(i), vec![common.clone()]))),
        [id(3)].into(),
        [id(0), id(1), id(2), id(4), id(5)].into(),
    )
    .unwrap();
    assert!(graph.are_fully_linked(id(0), id(1)));
    assert_eq!(left.trusted_list(), all[..5].iter().copied().collect());
    assert!(!left.has_strong_support(&[id(0), id(1), id(2), id(5)].into()));
    assert!(!left.has_weak_support(&[id(1), id(5)].into()));
    assert!(left.has_weak_support(&[id(0), id(1)].into()));
    for bits in 0..64 {
        let senders: Validators = (0..6).filter(|i| bits & (1 << i) != 0).map(id).collect();
        if left.has_strong_support(&senders) {
            let working = &senders - &[id(3)].into();
            let contradict = &right.trusted_list() - &working;
            assert!(right.has_weak_support(&working));
            assert!(!right.has_strong_support(&contradict));
        }
    }
}

#[test]
fn cob_6_cob_7_echo_once_ready_once_and_late_rules() {
    use Action::*;
    let me = six().ids[0];
    let p = six().ids[1];
    let mut run = BroadcastRun::new(uniform(0), p);
    let events = [
        (Init(six().ids[2]), 0),
        (Init(id(77)), 0),
        (Echo(id(77)), 0),
        (Ready(p), 0),
        (Ready(p), 1),
        (Ready(six().ids[2]), 0),
        (Echo(p), 0),
        (Echo(p), 1),
        (Support, 0),
        (Init(p), 0),
        (Support, 1),
        (Init(p), 1),
        (Ready(six().ids[3]), 0),
        (Ready(six().ids[4]), 0),
    ];
    let mut sent = Vec::new();
    for (i, &(action, value)) in events.iter().enumerate() {
        let step = run.apply(action, value).unwrap();
        assert_eq!(step.changed, !matches!(i, 0..=2 | 4 | 7 | 11));
        sent.extend(step.sent.iter().map(|m| (i, *m, value)));
        assert_eq!(step.accepted, i == events.len() - 1);
    }
    assert_eq!(sent, [(5, Ready(me), 0), (9, Echo(me), 0)]);
    assert_eq!(run.echo(p), Some(&0));
    assert_eq!(run.ready(p), Some(&0));
    assert_eq!(run.accepted(), Some(&0));

    let single = view(me, vec![subset(&[me], 0, 1)]);
    let mut run = BroadcastRun::new(single, me);
    run.apply(Support, 0).unwrap();
    let step = run.apply(Propose, 0).unwrap();
    assert_eq!(step.sent, [Init(me), Echo(me), Ready(me)]);
    assert!(step.accepted);
    let mut run = BroadcastRun::new(uniform(0), me);
    run.apply(Propose, 0).unwrap();
    assert_eq!(run.apply(Propose, 1), Err(Error::ConflictingProposal));
}

fn restore(
    i: usize,
    frames: &[Vec<u8>],
    supported: &[Amendment],
) -> (BroadcastEngine<'static>, Vec<Outbound>) {
    BroadcastEngine::from_stored_messages(
        uniform(i),
        &six().keys[i],
        &six().public,
        frames,
        supported,
        &fixture_key,
    )
    .unwrap()
}

#[test]
fn cob_1_unknown_trusted_key_or_bad_signature_never_changes_state() {
    let mut receiver = BroadcastEngine::new(uniform(1), &six().keys[1], &[], &fixture_key).unwrap();
    let a = change(12);
    let b = ballot(0, &a);
    let mut known = node(1);
    for mut bytes in [
        frame(0, 7, MessageBody::Init(a.clone())),
        vote(0, b, false),
        vote(0, b, true),
        frame(0, 0, MessageBody::GetAmendment(b.amendment_digest)),
        frame(0, 0, MessageBody::Amendment(a.clone())),
    ] {
        assert_eq!(receiver.receive(&bytes), Err(Error::WrongSigner));
        *bytes.last_mut().unwrap() ^= 1;
        assert!(matches!(known.receive(&bytes), Err(Error::Signature(_))));
    }
    for n in [&receiver, &known] {
        assert!(n.stored_messages().is_empty());
        assert!(n.amendment(b.amendment_digest).is_none());
        assert!(n.requested_slots(b.amendment_digest).is_none());
    }
    let (mut restored, due) = restore(1, receiver.stored_messages(), std::slice::from_ref(&a));
    assert!(due.is_empty() && restored.stored_messages().is_empty());
    let init = frame(0, 7, MessageBody::Init(a));
    assert_eq!(codes(&restored.receive(&init).unwrap()), [2]);
}

#[test]
fn cob_6_get_amendment_checks_digest_and_slot_and_does_not_count_as_init() {
    let mut source = node(0);
    let mut receiver = node(1);
    let a = change(21);
    let b = ballot(0, &a);
    source.support(a.clone()).unwrap();
    let proposal = source.propose(a.clone()).unwrap();
    assert_eq!(codes(&proposal), [1, 2]);
    let request = receiver.receive(&proposal[1].frame).unwrap();
    assert_eq!(codes(&request), [22]);
    assert_eq!(request[0].recipient, Some(b.proposer));
    assert_eq!(
        read(1, &request[0].frame).body,
        MessageBody::GetAmendment(b.amendment_digest)
    );
    let answer = source.receive(&request[0].frame).unwrap();
    assert_eq!(codes(&answer), [23]);
    assert_eq!(answer[0].recipient, Some(six().ids[1]));
    assert_eq!(
        read(0, &answer[0].frame).body,
        MessageBody::Amendment(a.clone())
    );
    assert_eq!(
        receiver.receive(&frame(0, 0, MessageBody::Amendment(change(22)))),
        Err(Error::WrongAmendment)
    );
    let mut other = node(2);
    other
        .receive(&vote(0, Ballot { slot: 8, ..b }, false))
        .unwrap();
    assert_eq!(other.receive(&answer[0].frame), Err(Error::WrongAmendment));
    // Restart while the text is still missing re-requests GET-AMENDMENT from
    // the trusted peer without storing the request.
    let (mut receiver, due) = restore(1, receiver.stored_messages(), &[]);
    assert_eq!(codes(&due), [22]);
    assert_eq!(due[0].recipient, Some(b.proposer));
    assert_eq!(
        read(1, &due[0].frame).body,
        MessageBody::GetAmendment(b.amendment_digest)
    );
    assert_eq!(
        receiver.stored_messages(),
        std::slice::from_ref(&proposal[1].frame)
    );
    // Receiving the signed AMENDMENT stores it once; a second copy is ignored.
    assert!(receiver.receive(&answer[0].frame).unwrap().is_empty());
    assert!(receiver.receive(&answer[0].frame).unwrap().is_empty());
    assert_eq!(
        receiver.stored_messages(),
        &[proposal[1].frame.clone(), answer[0].frame.clone()]
    );
    // Restarting after storing AMENDMENT preserves the text in any frame order
    // and emits no further GET-AMENDMENT.
    let mut reversed = receiver.stored_messages().to_vec();
    reversed.reverse();
    let (mut receiver, due) = restore(1, &reversed, &[]);
    assert!(due.is_empty());
    assert_eq!(receiver.stored_messages(), reversed);
    assert_eq!(source.stored_messages().len(), 2);
    assert!(receiver.requested_slots(b.amendment_digest).is_none());
    assert_eq!(receiver.amendment(b.amendment_digest), Some(&a));
    assert!(receiver.support(a).unwrap().is_empty());
    assert_eq!(codes(&receiver.receive(&proposal[0].frame).unwrap()), [2]);
}

#[test]
fn cob_6_cob_20_runs_separate_slots_proposers_and_ballots() {
    let a = change(1);
    let b = change(2);
    let mut n = node(0);
    n.support(a.clone()).unwrap();
    n.support(b.clone()).unwrap();
    let first = frame(5, 7, MessageBody::Init(a.clone()));
    assert_eq!(codes(&n.receive(&first).unwrap()), [2]);
    assert!(n.receive(&first).unwrap().is_empty());
    let other = n
        .receive(&frame(5, 7, MessageBody::Init(b.clone())))
        .unwrap();
    assert_eq!(codes(&other), [2]);
    assert_eq!(
        codes(
            &n.receive(&frame(4, 7, MessageBody::Init(a.clone())))
                .unwrap()
        ),
        [2]
    );
    let next = Amendment {
        slot: 8,
        ..a.clone()
    };
    let init = frame(5, 8, MessageBody::Init(next.clone()));
    assert!(n.receive(&init).unwrap().is_empty());
    assert_eq!(codes(&n.support(next.clone()).unwrap()), [2]);

    let good = ballot(5, &a);
    let evil = ballot(5, &b);
    assert!(n.receive(&vote(1, good, true)).unwrap().is_empty());
    assert!(n.receive(&vote(1, good, true)).unwrap().is_empty());
    assert!(n.receive(&vote(2, ballot(4, &a), true)).unwrap().is_empty());
    assert!(n
        .receive(&vote(2, ballot(5, &next), true))
        .unwrap()
        .is_empty());
    assert!(n.receive(&vote(2, evil, true)).unwrap().is_empty());
    assert_eq!(codes(&n.receive(&vote(2, good, true)).unwrap()), [3]);
    assert_eq!(codes(&n.receive(&vote(1, evil, true)).unwrap()), [3]);
    assert!(!n.accepted(good) && !n.accepted(evil));
}

#[test]
fn cob_7_untrusted_proposer_joins_on_weak_echo_in_asymmetric_views() {
    let ids = &six().ids;
    let common = subset(&ids[1..], 1, 4);
    let views: Vec<_> = (0..6)
        .map(|i| {
            let mut subsets = vec![common.clone()];
            if i < 4 {
                subsets.push(subset(ids, 1, 5));
            }
            view(ids[i], subsets)
        })
        .collect();
    let graph = TrustGraph::new(
        views.clone(),
        Validators::new(),
        ids.iter().copied().collect(),
    )
    .unwrap();
    assert!(graph.is_strongly_connected(ids[0]));
    let mut nodes: Vec<_> = views
        .into_iter()
        .enumerate()
        .map(|(i, v)| BroadcastEngine::new(v, &six().keys[i], &six().public, &fixture_key).unwrap())
        .collect();
    let a = change(5);
    for n in &mut nodes {
        n.support(a.clone()).unwrap();
    }
    let mut packets = nodes[0].propose(a.clone()).unwrap();
    let init = packets[0].clone();
    for (i, node) in nodes.iter_mut().enumerate().skip(1) {
        let sent = node.receive(&init.frame).unwrap();
        if i >= 4 {
            assert!(sent.is_empty());
        } else {
            assert_eq!(codes(&sent), [2]);
        }
        packets.extend(sent);
    }
    // 4 and 5 listen to 1 and 2. The first ECHO alone is insufficient.
    for n in &mut nodes[4..] {
        assert!(n.receive(&packets[2].frame).unwrap().is_empty());
        let out = n.receive(&packets[3].frame).unwrap();
        assert_eq!(codes(&out), [2]);
        packets.extend(out);
    }
    while let Some(packet) = packets.pop() {
        for n in &mut nodes {
            packets.extend(n.receive(&packet.frame).unwrap());
        }
    }
    assert!(nodes.iter().all(|n| n.accepted(ballot(0, &a))));
}

// A reproducible ordering of test events. Every queued delivery is eventually drained.
pub(super) struct Schedule(pub u64);

impl Schedule {
    pub fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 32) as usize
    }

    pub fn pop<T>(&mut self, queue: &mut Vec<T>) -> Option<T> {
        if queue.is_empty() {
            return None;
        }
        Some(queue.swap_remove(self.next() % queue.len()))
    }
}

enum Input {
    Propose(Amendment),
    Support(Amendment),
    Frame(Vec<u8>),
}

/// Five honest validators. The sixth signs its own contradictory messages.
/// Only the test controls delivery order and interruptions.
struct Example {
    nodes: Vec<BroadcastEngine<'static>>,
    views: Vec<TrustView>,
    queue: Vec<(usize, Input)>,
    crash: bool,
    sent: Vec<(usize, MessageBody)>,
}

impl Example {
    fn new() -> Self {
        Self::with_views((0..5).map(uniform).collect())
    }

    fn with_views(views: Vec<TrustView>) -> Self {
        let nodes = views
            .iter()
            .enumerate()
            .map(|(i, v)| {
                BroadcastEngine::new(v.clone(), &six().keys[i], &six().public, &fixture_key)
                    .unwrap()
            })
            .collect();
        Self {
            nodes,
            views,
            queue: vec![],
            crash: false,
            sent: vec![],
        }
    }

    fn step(&mut self, i: usize, input: Input) {
        let n = &mut self.nodes[i];
        let output = match input {
            Input::Propose(a) => n.propose(a),
            Input::Support(a) => n.support(a),
            Input::Frame(bytes) => n.receive(&bytes),
        }
        .unwrap();

        if self.crash {
            let mut frames = n.stored_messages().to_vec();
            frames.reverse();
            let supported: Vec<_> = n.supported_amendments().cloned().collect();
            let (restored, due) = BroadcastEngine::from_stored_messages(
                self.views[i].clone(),
                &six().keys[i],
                &six().public,
                &frames,
                &supported,
                &fixture_key,
            )
            .unwrap();
            for req in due {
                let msg = read(i, &req.frame);
                assert_eq!(msg.slot, 0);
                assert!(matches!(
                    msg.body,
                    MessageBody::GetAmendment(d) if restored.amendment(d).is_none()
                ));
                assert!(!restored.stored_messages().contains(&req.frame));
            }
            assert_eq!(restored.stored_messages(), frames);
            *n = restored;
        }
        for out in output {
            let msg = read(i, &out.frame);
            if msg.slot != 0 {
                // An honest validator sends each message once per ballot,
                // including across crashes and changes of signature randomness.
                assert!(!self
                    .sent
                    .iter()
                    .any(|(from, m)| *from == i && *m == msg.body));
                assert!(n.stored_messages().contains(&out.frame));
                self.sent.push((i, msg.body));
            } else {
                assert!(!n.stored_messages().contains(&out.frame));
            }
            for j in 0..5 {
                if j != i && out.recipient.is_none_or(|id| id == six().ids[j]) {
                    self.queue.push((j, Input::Frame(out.frame.clone())));
                }
            }
        }
    }

    fn drain(&mut self, seed: u64) {
        let mut order = Schedule(seed);
        while let Some((to, input)) = order.pop(&mut self.queue) {
            self.step(to, input);
        }
    }

    fn decisions(&self, b: Ballot) -> usize {
        self.nodes.iter().filter(|n| n.accepted(b)).count()
    }

    fn senders(&self, kind: u8) -> BTreeSet<usize> {
        self.sent
            .iter()
            .filter_map(|(i, m)| (m.type_code() == kind).then_some(*i))
            .collect()
    }
}

#[test]
fn cob_7_example_lean_six_validator_scenario() {
    let mut e = Example::new();
    let a = change(0);
    let evil = change(1);
    let b = ballot(0, &a);
    let lie = ballot(5, &evil);
    // Example.lies, restricted to COB-7, before any honest steps.
    for i in [0, 1] {
        e.step(
            i,
            Input::Frame(frame(5, 7, MessageBody::Init(evil.clone()))),
        );
    }
    e.step(0, Input::Frame(vote(5, lie, true)));
    e.step(2, Input::Frame(vote(5, lie, false)));
    assert!(e.sent.is_empty());
    for i in 0..5 {
        e.step(i, Input::Support(a.clone()));
    }
    e.step(0, Input::Propose(a.clone()));
    e.drain(0x925);
    assert_eq!(e.decisions(b), 5);
    assert_eq!(e.decisions(lie), 0);
    assert_eq!(e.decisions(ballot(0, &evil)), 0);
    assert_eq!(e.senders(1), [0].into());
    assert_eq!(e.senders(2), (0..5).collect());
    assert_eq!(e.senders(3), (0..5).collect());
    for (_, msg) in e.sent {
        match msg {
            MessageBody::Init(x) => assert_eq!(x, a),
            MessageBody::Echo {
                proposer,
                amendment_digest,
            }
            | MessageBody::Ready {
                proposer,
                amendment_digest,
            } => assert_eq!(
                (proposer, amendment_digest),
                (b.proposer, b.amendment_digest)
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn cob_7_democracy_non_supporter_sends_ready_on_strong_echo_or_weak_ready() {
    let a = change(0);
    let b = ballot(0, &a);
    for strong_echo in [true, false] {
        let mut e = Example::new();
        let supporters: BTreeSet<_> = (0..4).collect();
        for &i in &supporters {
            e.step(i, Input::Support(a.clone()));
        }
        e.step(0, Input::Propose(a.clone()));
        // Four honest ECHOs, plus the liar at 0 and 1. At 4 arrange for
        // exactly the selected READY condition to become true first.
        for i in [0, 1] {
            e.step(i, Input::Frame(vote(5, b, false)));
        }
        if strong_echo {
            for i in 1..4 {
                e.step(i, Input::Frame(frame(0, 7, MessageBody::Init(a.clone()))));
            }
            for i in 0..4 {
                e.step(4, Input::Frame(vote(i, b, false)));
            }
            assert!(!e.senders(3).contains(&4));
            e.step(4, Input::Frame(vote(5, b, false)));
            assert!(e.senders(3).contains(&4));
        }
        e.drain(9);
        assert_eq!(e.senders(2), supporters);
        assert_eq!(e.senders(3), (0..5).collect());
        assert_eq!(e.decisions(b), 5);
        let v = uniform(4);
        let s = &v.subsets()[0];
        assert!(supporters.len() >= s.q() - s.t());
        assert!(5 - supporters.len() <= s.members().len() - s.q());
    }
}

#[test]
fn cob_7_cob_12_per_ballot_24_signed_equivocating_proposer_schedules() {
    let values = [change(0), change(1)];
    let ballots = values.each_ref().map(|a| ballot(5, a));
    let inits = values
        .each_ref()
        .map(|a| frame(5, 7, MessageBody::Init(a.clone())));
    let echoes = ballots.map(|b| vote(5, b, false));
    let readies = ballots.map(|b| vote(5, b, true));
    for seed in 0..24 {
        let mut e = Example::new();
        for i in 0..5 {
            let value = usize::from(i >= 2);
            // The liar splits INITs by recipient. In half the schedules
            // everyone supports both independent ballots.
            for bytes in [
                &inits[value],
                &echoes[value],
                &echoes[1 - value],
                &readies[1 - value],
                &readies[value],
            ] {
                e.queue.push((i, Input::Frame(bytes.clone())));
            }
            e.queue.push((i, Input::Support(values[0].clone())));
            if seed % 2 == 1 {
                e.queue.push((i, Input::Support(values[1].clone())));
                e.queue.push((i, Input::Frame(inits[1 - value].clone())));
            }
        }
        e.drain(0xc0ba17 + seed);
        let results = ballots.map(|b| e.decisions(b));
        let expected = if seed % 2 == 0 { [5, 0] } else { [5, 5] };
        assert_eq!(results, expected, "seed {seed}");
    }
}

#[test]
fn cob_7_asymmetric_views_partial_support_and_restart_with_an_equivocating_proposer() {
    let ids = &six().ids;
    let common = subset(&ids[..5], 1, 4);
    let views: Vec<_> = (0..6)
        .map(|i| {
            let mut subsets = vec![common.clone()];
            if i < 3 {
                subsets.push(subset(ids, 1, 5));
            }
            view(ids[i], subsets)
        })
        .collect();
    let working: Validators = ids[..5].iter().copied().collect();
    let graph = TrustGraph::new(views.clone(), [ids[5]].into(), working.clone()).unwrap();
    assert_eq!(graph.unblocked_validators(), working);
    assert!(graph.is_strongly_connected(ids[0]));
    assert!(views[0].trusts(ids[5]) && !views[4].trusts(ids[5]));

    let a = change(9);
    let b = change(10);
    let first = ballot(5, &a);
    let second = ballot(5, &b);
    for seed in 0..4 {
        let mut e = Example::with_views(views[..5].to_vec());
        e.crash = seed % 2 == 1;
        for i in 0..5 {
            // Only 0 and 1 get INIT(a). The others must join via weak ECHO.
            let chosen = if i < 2 { &a } else { &b };
            for bytes in [
                frame(5, 7, MessageBody::Init(chosen.clone())),
                vote(5, first, false),
                vote(5, second, false),
                vote(5, if i < 2 { first } else { second }, true),
            ] {
                e.queue.push((i, Input::Frame(bytes)));
            }
            if i < 4 {
                e.queue.push((i, Input::Support(a.clone())));
            }
            if i >= 2 {
                e.queue.push((i, Input::Support(b.clone())));
            }
        }
        e.drain(0x926 + seed);
        assert_eq!(e.decisions(first), 5);
        assert_eq!(e.decisions(second), 0);
        assert_eq!(e.senders(3), (0..5).collect());
        let echoed: BTreeSet<_> = e.sent.iter().filter_map(|(i, m)| {
            matches!(m, MessageBody::Echo { amendment_digest, .. } if *amendment_digest == first.amendment_digest).then_some(*i)
        }).collect();
        assert_eq!(echoed, (0..4).collect());
        // Every honest validator — including non-supporting validator 4 that
        // never saw INIT(a) and restarted mid-run — preserves the fetched text.
        for node in &e.nodes {
            assert_eq!(node.amendment(first.amendment_digest), Some(&a));
        }
    }
}

#[test]
fn cob_7_broadcast_consistency_reliability_200_pure_byzantine_schedules() {
    use Action::*;
    let liar = six().ids[5];
    let mut decisions = [0, 0];
    for seed in 0..200u64 {
        let mut schedule = Schedule(925 + seed);
        let mut nodes: Vec<_> = (0..5)
            .map(|i| BroadcastRun::new(uniform(i), liar))
            .collect();
        let mut events = Vec::new();
        for i in 0..5 {
            let x = usize::from(i < 2);
            events.extend([
                (i, Init(liar), x),
                (i, Echo(liar), 1 - x),
                (i, Ready(liar), x),
                (i, Echo(liar), x),
                (i, Ready(liar), 1 - x),
                (i, Support, (seed % 2) as usize),
            ]);
            if seed % 4 >= 2 {
                events.extend([
                    (i, Init(liar), 1 - x),
                    (i, Support, 1 - (seed % 2) as usize),
                ]);
            }
        }
        let mut sent = BTreeSet::new();
        while let Some((to, action, x)) = schedule.pop(&mut events) {
            let step = nodes[to].apply(action, x).unwrap();
            for msg in step.sent {
                assert!(sent.insert((to, matches!(msg, Ready(_)))));
                for j in 0..5 {
                    if j != to {
                        events.push((j, msg, x));
                    }
                }
            }
        }
        let first = nodes[0].accepted();
        assert!(nodes.iter().all(|n| n.accepted() == first), "seed {seed}");
        if let Some(&x) = first {
            decisions[x] += 1;
            assert!(nodes.iter().filter(|n| n.supports(&x)).count() >= 4);
            assert!(nodes.iter().all(|n| n.ready(n.self_id()) == Some(&x)));
        }
    }
    assert!(decisions.iter().all(|&count| count >= 50));
}

#[test]
fn cob_6_cob_7_crash_every_wire_transition_late_support_and_no_self_contradiction() {
    let mut e = Example::new();
    let a = change(17);
    let b = ballot(0, &a);
    e.crash = true;
    e.step(0, Input::Support(a.clone()));
    e.step(0, Input::Propose(a.clone()));
    // A local yes after INIT, as well as one after ECHOs have accumulated.
    e.step(1, Input::Frame(frame(0, 7, MessageBody::Init(a.clone()))));
    e.step(1, Input::Support(a.clone()));
    e.step(2, Input::Support(a.clone()));
    e.step(3, Input::Support(a.clone()));
    e.drain(0xfeed);
    assert_eq!(e.decisions(b), 0);
    assert_eq!(e.senders(2).len(), 4);
    e.step(4, Input::Support(a.clone()));
    e.drain(0xbeef);
    assert_eq!(e.decisions(b), 5);
    assert_eq!(e.senders(2).len(), 5);
    assert_eq!(e.senders(3).len(), 5);
    for n in &mut e.nodes {
        assert!(n.support(a.clone()).unwrap().is_empty());
        assert!(n
            .receive(&frame(0, 7, MessageBody::Init(a.clone())))
            .unwrap()
            .is_empty());
        assert!(n.accepted(b));
    }
}

#[test]
fn appendix_a_removal_uses_the_same_key_check_on_local_and_received_inputs() {
    let a = Amendment {
        body: AmendmentBody::RemoveCoinKey {
            dealer: six().ids[3],
            key: CoinKey::new(generator(), &fixture_key).unwrap(),
        },
        ..change(1)
    };
    let mut receiver =
        BroadcastEngine::new(uniform(1), &six().keys[1], &six().public, &|_| false).unwrap();
    assert_eq!(receiver.support(a.clone()), Err(Error::InvalidKey));
    assert_eq!(receiver.propose(a.clone()), Err(Error::InvalidKey));
    let bytes = frame(0, a.slot, MessageBody::Init(a.clone()));
    assert_eq!(receiver.receive(&bytes), Err(Error::InvalidKey));
    assert!(receiver.stored_messages().is_empty());
    let mut with_key = node(1);
    with_key.support(a).unwrap();
    assert_eq!(codes(&with_key.receive(&bytes).unwrap()), [2]);
}

#[test]
fn cob_6_ready_before_text_still_requests_and_echoes_after_acceptance() {
    let mut n = node(4);
    let a = change(555);
    let b = ballot(0, &a);
    // Validator 4 accepts without the text. Its own READY is the fifth.
    for (index, i) in [1, 2, 3, 5].into_iter().enumerate() {
        let out = n.receive(&vote(i, b, true)).unwrap();
        assert_eq!(codes(&out), if index == 1 { vec![3, 22] } else { vec![22] });
        assert_eq!(out.last().unwrap().recipient, Some(six().ids[i]));
        assert_eq!(n.accepted(b), index == 3);
    }
    assert!(n.amendment(b.amendment_digest).is_none());
    assert_eq!(n.stored_messages().len(), 5);
    for ready in [false, true] {
        let bytes = vote(0, b, ready);
        for _ in 0..2 {
            let out = n.receive(&bytes).unwrap();
            assert_eq!(codes(&out), [22]);
            assert_eq!(out[0].recipient, Some(b.proposer));
            assert_eq!(
                read(4, &out[0].frame).body,
                MessageBody::GetAmendment(b.amendment_digest)
            );
        }
    }
    assert_eq!(n.stored_messages().len(), 7);
    let init = frame(0, 7, MessageBody::Init(a.clone()));
    assert!(n.receive(&init).unwrap().is_empty());
    assert_eq!(codes(&n.support(a.clone()).unwrap()), [2]);
    assert!(n.accepted(b));
    let (mut restored, missing) = restore(4, n.stored_messages(), std::slice::from_ref(&a));
    assert!(missing.is_empty() && restored.accepted(b));
    assert_eq!(restored.amendment(b.amendment_digest), Some(&a));
    assert!(restored.receive(&init).unwrap().is_empty());
    assert!(restored.support(a).unwrap().is_empty());
}

#[test]
fn cob_6_slots_lean_distinct_ballots_can_both_complete() {
    let mut n = node(0);
    let a = change(41);
    let b = change(42);
    for amendment in [&a, &b] {
        n.support(amendment.clone()).unwrap();
        let sent = n.propose(amendment.clone()).unwrap();
        assert_eq!(codes(&sent), [1, 2]);
    }
    for i in 1..=4 {
        for amendment in [&a, &b] {
            let out = n.receive(&vote(i, ballot(0, amendment), false)).unwrap();
            assert_eq!(codes(&out), if i == 4 { vec![3] } else { vec![] });
        }
    }
    for i in 1..=4 {
        for amendment in [&a, &b] {
            n.receive(&vote(i, ballot(0, amendment), true)).unwrap();
        }
    }
    let (restored, missing) = restore(0, n.stored_messages(), &[a.clone(), b.clone()]);
    assert!(missing.is_empty());
    for amendment in [&a, &b] {
        assert!(restored.accepted(ballot(0, amendment)));
    }
}

#[test]
fn cob_1_all_untrusted_and_looped_back_messages_are_inert_and_requests_are_transient() {
    let ids = &six().ids;
    let partial = view(ids[1], vec![subset(&ids[1..5], 1, 3)]);
    let mut receiver =
        BroadcastEngine::new(partial, &six().keys[1], &six().public[1..], &fixture_key).unwrap();
    let a = change(77);
    let known = change(78);
    let digest = known.digest().unwrap();
    receiver.support(known.clone()).unwrap();
    // 0 has no known key, 5 has a known key but is outside the view,
    // and 1 is the owner. None can affect agreement state or store anything.
    for i in [0, 5, 1] {
        let b = ballot(i, &a);
        for mut bytes in [
            frame(i, 7, MessageBody::Init(a.clone())),
            vote(i, b, false),
            vote(i, b, true),
            frame(i, 0, MessageBody::Amendment(a.clone())),
        ] {
            assert!(receiver.receive(&bytes).unwrap().is_empty());
            *bytes.last_mut().unwrap() ^= 1;
            assert!(receiver.receive(&bytes).unwrap().is_empty());
            assert!(receiver.stored_messages().is_empty());
            assert!(receiver.amendment(b.amendment_digest).is_none());
            assert!(receiver.requested_slots(b.amendment_digest).is_none());
        }
    }
    // GET-AMENDMENT from an unknown key (0) or looped back from owner (1) is
    // ignored without changing state.
    for i in [0, 1] {
        let mut req = frame(i, 0, MessageBody::GetAmendment(digest));
        assert!(receiver.receive(&req).unwrap().is_empty());
        *req.last_mut().unwrap() ^= 1;
        assert!(receiver.receive(&req).unwrap().is_empty());
        assert!(receiver.stored_messages().is_empty());
    }
    // GET-AMENDMENT from an untrusted validator whose signature can be checked
    // (5) is answered statelessly without storing anything; a bad signature is
    // rejected without mutating state.
    let mut untrusted_req = frame(5, 0, MessageBody::GetAmendment(digest));
    let answer = receiver.receive(&untrusted_req).unwrap();
    assert_eq!(codes(&answer), [23]);
    assert_eq!(answer[0].recipient, Some(ids[5]));
    assert_eq!(
        read(1, &answer[0].frame).body,
        MessageBody::Amendment(known.clone())
    );
    assert!(receiver.stored_messages().is_empty());
    *untrusted_req.last_mut().unwrap() ^= 1;
    assert!(matches!(
        receiver.receive(&untrusted_req),
        Err(Error::Signature(_))
    ));
    assert!(receiver.stored_messages().is_empty());
    let untrusted_unknown = frame(5, 0, MessageBody::GetAmendment(a.digest().unwrap()));
    assert!(receiver.receive(&untrusted_unknown).unwrap().is_empty());
    assert!(receiver.stored_messages().is_empty());
    let request = frame(2, 0, MessageBody::GetAmendment(digest));
    for _ in 0..3 {
        let answer = receiver.receive(&request).unwrap();
        assert_eq!(codes(&answer), [23]);
        assert_eq!(answer[0].recipient, Some(ids[2]));
        assert_eq!(
            read(1, &answer[0].frame).body,
            MessageBody::Amendment(known.clone())
        );
        assert!(receiver.stored_messages().is_empty());
    }
    let unknown = frame(2, 0, MessageBody::GetAmendment(a.digest().unwrap()));
    assert!(receiver.receive(&unknown).unwrap().is_empty());
    assert!(receiver.stored_messages().is_empty());
}

#[test]
fn cob_3_unblocked_propagates_across_multiple_hops_after_a_stop() {
    // Ascending iteration visits 0 and 1 before either depends on a
    // blocked member. Removing 2 must cascade to 1 and then to 0.
    let views = [1, 2, 3, 3, 4]
        .into_iter()
        .enumerate()
        .map(|(i, next)| view(id(i as u8), vec![subset(&[id(next)], 0, 1)]));
    let working = [id(0), id(1), id(2), id(4)].into();
    let graph = TrustGraph::new(views, Validators::new(), working).unwrap();
    assert_eq!(graph.healthy_validators(), (0..5).map(id).collect());
    assert_eq!(graph.unblocked_validators(), [id(4)].into());
}

#[test]
fn cob_3_connectivity_uses_only_distinct_healthy_reachable_validators() {
    // 0 reaches only 1. Validator 1 reaches itself but has stopped,
    // so it cannot be fully linked even with itself.
    let views = [1, 1, 2]
        .into_iter()
        .enumerate()
        .map(|(i, next)| view(id(i as u8), vec![subset(&[id(next)], 0, 1)]));
    let graph = TrustGraph::new(views, Validators::new(), [id(0), id(2)].into()).unwrap();
    assert!(!graph.are_fully_linked(id(1), id(1)));
    assert_eq!(graph.reachable_validators(id(0)), [id(1)].into());
    assert!(!graph.is_weakly_connected(id(0)));
    assert!(graph.is_strongly_connected(id(0)));
    assert!(graph.is_weakly_connected(id(1)));
    assert!(graph.is_strongly_connected(id(1)));
}

#[test]
fn cob_1_untrusted_init_and_ready_and_proposer_outside_own_view() {
    use Action::*;
    let me = id(0);
    let other = id(1);
    let v = view(me, vec![subset(&[other], 0, 1)]);
    let mut run = BroadcastRun::new(v.clone(), id(2));
    run.apply(Support, 9).unwrap();
    for action in [Init(id(2)), Ready(id(2)), Echo(id(2)), Init(other)] {
        assert_eq!(run.apply(action, 9).unwrap(), Transition::default());
    }
    assert_eq!(run.init(), None);
    assert_eq!(run.ready(id(2)), None);

    assert!(!v.trusts(me));
    let mut run = BroadcastRun::new(v.clone(), me);
    run.apply(Support, 9).unwrap();
    assert_eq!(run.apply(Propose, 9).unwrap().sent, [Init(me)]);
    assert_eq!(run.init(), None);
    assert_eq!(run.apply(Init(me), 9).unwrap(), Transition::default());
    assert_eq!(
        run.apply(Echo(other), 9).unwrap().sent,
        [Echo(me), Ready(me)]
    );
    assert_eq!(run.accepted(), None);
    assert!(run.apply(Ready(other), 9).unwrap().accepted);
    let (restored, due) = BroadcastRun::from_stored_messages(
        v,
        me,
        &[
            (Ready(me), 9),
            (Echo(other), 9),
            (Ready(other), 9),
            (Init(me), 9),
            (Echo(me), 9),
        ],
        &[9],
    )
    .unwrap();
    assert_eq!(restored, run);
    assert!(due.is_empty());
}

#[test]
fn cob_6_cob_7_first_init_wins_and_acceptance_is_reported_once() {
    use Action::*;
    let ids = &six().ids;
    let me = ids[0];
    let p = ids[1];
    let mut run = BroadcastRun::new(uniform(0), p);
    assert!(run.apply(Init(p), 1).unwrap().changed);
    run.apply(Support, 2).unwrap();
    assert_eq!(run.apply(Init(p), 2).unwrap(), Transition::default());
    assert_eq!(run.init(), Some(&1));
    for (i, &peer) in ids[1..5].iter().enumerate() {
        assert_eq!(run.apply(Ready(peer), 1).unwrap().accepted, i == 3);
    }
    assert_eq!(run.apply(Propose, 1), Err(Error::WrongSigner));
    for action in [Echo(ids[5]), Ready(ids[5]), Support] {
        let step = run.apply(action, 1).unwrap();
        assert!(step.changed && !step.accepted);
        if action == Support {
            assert_eq!(step.sent, [Echo(me)]);
        }
    }
    assert_eq!(run.accepted(), Some(&1));
    assert_eq!(run.ready(ids[5]), Some(&1));
    assert_eq!(run.echo(ids[5]), Some(&1));

    let mut own = BroadcastRun::new(uniform(0), me);
    for &peer in &ids[1..5] {
        own.apply(Ready(peer), 1).unwrap();
    }
    assert_eq!(own.accepted(), Some(&1));
    assert_eq!(own.apply(Propose, 1).unwrap().sent, [Init(me)]);
    assert_eq!(own.apply(Propose, 2), Err(Error::ConflictingProposal));
    assert_eq!(own.apply(Propose, 1).unwrap(), Transition::default());
}

#[test]
fn cob_7_unordered_run_restore_honors_own_votes_and_rejects_conflicts() {
    use Action::*;
    let ids = &six().ids;
    let me = ids[0];
    let stored = [
        (Ready(ids[1]), 1),
        (Echo(ids[1]), 1),
        (Init(me), 2),
        (Echo(ids[2]), 1),
        (Ready(ids[2]), 1),
        (Echo(me), 2),
        (Ready(me), 2),
    ];
    // Weak support for value 1 must never trigger replacement of our votes.
    let (mut run, due) =
        BroadcastRun::from_stored_messages(uniform(0), me, &stored, &[1, 2]).unwrap();
    assert!(due.is_empty());
    assert_eq!(run.echo(me), Some(&2));
    assert_eq!(run.ready(me), Some(&2));
    assert_eq!(run.apply(Propose, 1), Err(Error::ConflictingProposal));
    for action in [
        Init(me),
        Echo(me),
        Ready(me),
        Init(ids[1]),
        Echo(id(77)),
        Support,
        Propose,
    ] {
        let mut bad = stored.to_vec();
        bad.push((action, 1));
        assert_eq!(
            BroadcastRun::from_stored_messages(uniform(0), me, &bad, &[1, 2]),
            Err(Error::InconsistentLog)
        );
    }
    let (r, due) = BroadcastRun::from_stored_messages(
        uniform(0),
        ids[1],
        &[(Ready(ids[2]), 7), (Init(ids[1]), 7), (Ready(ids[1]), 7)],
        &[7],
    )
    .unwrap();
    assert_eq!(due, [(Echo(me), 7), (Ready(me), 7)]);
    assert_eq!(r.ready(me), Some(&7));
}

#[test]
fn cob_3_cob_7_strong_support_requires_both_subsets_for_ready_and_acceptance() {
    use Action::*;
    let ids = &six().ids;
    let me = ids[0];
    let v = view(me, vec![subset(&ids[..4], 1, 3), subset(&ids[2..], 1, 3)]);
    let mut run = BroadcastRun::new(v.clone(), ids[1]);
    let mut n = BroadcastEngine::new(v, &six().keys[0], &six().public, &fixture_key).unwrap();
    let a = change(23);
    let b = ballot(1, &a);
    n.support(a).unwrap();
    run.apply(Support, ()).unwrap();
    for i in [1, 2, 3, 4] {
        let step = run.apply(Echo(ids[i]), ()).unwrap();
        let out = n.receive(&vote(i, b, false)).unwrap();
        // At 2, subset A has 0,1,2 but subset B has only 2.
        assert_eq!(step.sent.contains(&Ready(me)), i == 4);
        assert_eq!(codes(&out).contains(&3), i == 4);
        assert_eq!(run.ready(me).is_some(), i == 4);
    }
    for i in [1, 2, 3, 4] {
        let step = run.apply(Ready(ids[i]), ()).unwrap();
        assert!(n.receive(&vote(i, b, true)).unwrap().is_empty());
        assert_eq!(step.accepted, i == 4);
        assert_eq!(n.accepted(b), i == 4);
    }
}

#[test]
fn cob_6_rejects_known_cross_slot_votes_and_clears_all_requests_on_init() {
    let mut n = node(1);
    let a = change(101);
    let b = ballot(0, &a);
    let digest = b.amendment_digest;
    for slot in [7, 8, 9] {
        let out = n.receive(&vote(2, Ballot { slot, ..b }, false)).unwrap();
        assert_eq!(codes(&out), [22]);
    }
    // Add a second peer ECHO on wrong slot 8 so weak support exists on slot 8.
    // Learning or supporting A (slot 7) must never leak support into slot 8.
    let out = n.receive(&vote(3, Ballot { slot: 8, ..b }, false)).unwrap();
    assert_eq!(codes(&out), [22]);
    assert_eq!(n.requested_slots(digest), Some(&[7, 8, 9].into()));
    let before_init = n.stored_messages().to_vec();

    // Supporting A directly (without INIT) must not emit an ECHO for slot 8.
    let (mut supported_without_init, due) = restore(1, &before_init, &[]);
    assert_eq!(codes(&due), [22, 22]);
    assert!(supported_without_init
        .support(a.clone())
        .unwrap()
        .is_empty());
    // Restoring with A in supported_amendments must also skip wrong slot 8.
    let (restored_supported, due) = restore(1, &before_init, std::slice::from_ref(&a));
    assert!(due.is_empty());
    assert_eq!(restored_supported.amendment(digest), Some(&a));

    assert!(n
        .receive(&frame(0, 7, MessageBody::Init(a.clone())))
        .unwrap()
        .is_empty());
    assert_eq!(n.requested_slots(digest), None);
    let before = n.stored_messages().to_vec();
    for ready in [false, true] {
        assert_eq!(
            n.receive(&vote(4, Ballot { slot: 8, ..b }, ready)),
            Err(Error::WrongSlot)
        );
    }
    assert_eq!(n.stored_messages(), before);
    assert_eq!(n.requested_slots(digest), None);

    // A peer could have sent stale wrong-slot votes before we learned the text.
    // Their presence cannot leak into slot 8 or prevent slot 7 from resuming.
    let mut reversed = before;
    reversed.reverse();
    let (mut recovered, due) = restore(1, &reversed, &[]);
    assert!(due.is_empty());
    assert_eq!(recovered.requested_slots(digest), None);
    assert_eq!(recovered.stored_messages(), reversed);
    let echoed = recovered.support(a).unwrap();
    assert_eq!(codes(&echoed), [2]);
    assert_eq!(read(1, &echoed[0].frame).slot, 7);
    assert_eq!(
        recovered.receive(&vote(4, Ballot { slot: 9, ..b }, true)),
        Err(Error::WrongSlot)
    );
}

#[test]
fn cob_20_duplicate_echo_and_hedged_resignatures_count_and_store_once() {
    let mut n = node(0);
    let a = change(7);
    let b = ballot(1, &a);
    n.support(a).unwrap();
    let echo = vote(1, b, false);
    let resigned = vote(1, b, false);
    assert_ne!(echo, resigned);
    for frame in [&echo, &echo, &resigned] {
        assert!(n.receive(frame).unwrap().is_empty());
        assert_eq!(n.stored_messages(), std::slice::from_ref(&echo));
    }
    assert_eq!(codes(&n.receive(&vote(2, b, false)).unwrap()), [2]);
    assert_eq!(n.stored_messages().len(), 3);
}

#[test]
fn cob_6_recover_scrambled_hedged_broadcasts_with_more_keys_and_only_missing_sends() {
    let mut n = BroadcastEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public[1..5],
        &fixture_key,
    )
    .unwrap();
    let a = change(140);
    let b = ballot(0, &a);
    let supported = std::slice::from_ref(&a);
    n.support(a.clone()).unwrap();
    let proposal = n.propose(a.clone()).unwrap();
    assert_eq!(codes(&proposal), [1, 2]);
    let init = &proposal[0].frame;
    let echo = &proposal[1].frame;
    assert_ne!(*init, frame(0, 7, MessageBody::Init(a.clone())));
    let mut ready = Vec::new();
    for i in 1..=4 {
        ready.extend(n.receive(&vote(i, b, false)).unwrap());
    }
    assert_eq!(codes(&ready), [3]);
    let ready = &ready[0].frame;
    for i in 1..=4 {
        assert!(n.receive(&vote(i, b, true)).unwrap().is_empty());
    }
    assert!(n.accepted(b));
    assert_eq!(n.stored_messages().len(), 11);
    let mut reversed = n.stored_messages().to_vec();
    reversed.reverse();
    let (mut restored, due) = restore(0, &reversed, supported);
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), reversed);
    assert!(restored.accepted(b));
    assert_eq!(restored.amendment(b.amendment_digest), Some(&a));
    assert!(restored.propose(a.clone()).unwrap().is_empty());
    assert!(restored.support(a.clone()).unwrap().is_empty());
    // Validator 5's key was deliberately absent before the restart.
    assert!(restored.receive(&vote(5, b, true)).unwrap().is_empty());
    assert!(restored.accepted(b));

    // A crash may leave either, both or neither of the due votes on disk.
    // The recovered send must be appended exactly once and reused verbatim.
    for (skip_echo, skip_ready, expected) in [
        (false, false, vec![]),
        (true, false, vec![2]),
        (false, true, vec![3]),
        (true, true, vec![2, 3]),
    ] {
        let mut order = Schedule(0x926);
        let mut pool = reversed.clone();
        let mut frames = Vec::new();
        while let Some(bytes) = order.pop(&mut pool) {
            if !(skip_echo && bytes == *echo || skip_ready && bytes == *ready) {
                frames.push(bytes);
            }
        }
        let (restored, due) = restore(0, &frames, supported);
        assert_eq!(codes(&due), expected);
        assert!(restored.accepted(b));
        for out in due {
            assert_eq!(out.recipient, None);
            let msg = read(0, &out.frame);
            let original = if msg.body.type_code() == 2 {
                echo
            } else {
                ready
            };
            assert_eq!(msg, read(0, original));
            assert_ne!(&out.frame, original);
            frames.push(out.frame);
        }
        assert_eq!(restored.stored_messages(), frames);
        let (again, due) = restore(0, &frames, supported);
        assert!(again.accepted(b) && due.is_empty());
        assert_eq!(again.stored_messages(), frames);
    }

    // Without a stored INIT, recovery can act on weak ECHO but cannot propose.
    let frames = [vote(1, b, false), vote(2, b, false)];
    let (_, due) = restore(0, &frames, supported);
    assert_eq!(codes(&due), [2]);
    let (mut again, due) = restore(0, std::slice::from_ref(init), &[]);
    assert!(due.is_empty());
    assert!(again.propose(a.clone()).unwrap().is_empty());
    assert_eq!(codes(&again.support(a).unwrap()), [2]);
}

#[test]
fn cob_6_recovery_authenticates_even_duplicates_and_refuses_non_broadcasts() {
    let a = change(90);
    let b = ballot(0, &a);
    let recover = |frames: &[Vec<u8>]| {
        BroadcastEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            frames,
            &[],
            &fixture_key,
        )
    };
    for sender in [0, 1] {
        for bytes in [
            frame(sender, 7, MessageBody::Init(a.clone())),
            vote(sender, b, false),
            vote(sender, b, true),
        ] {
            let mut tampered = bytes.clone();
            *tampered.last_mut().unwrap() ^= 1;
            assert!(matches!(
                recover(&[bytes.clone(), tampered]),
                Err(Error::Signature(_))
            ));
            let (restored, due) = recover(&[bytes.clone(), bytes.clone()]).unwrap();
            let expects_request = sender != 0 && read(sender, &bytes).body.type_code() != 1;
            assert_eq!(codes(&due), if expects_request { vec![22] } else { vec![] });
            let resigned = read(sender, &bytes)
                .encode(Some(&six().keys[sender]))
                .unwrap();
            assert_ne!(resigned, bytes);
            let (deduped, due) = recover(&[bytes.clone(), resigned]).unwrap();
            assert_eq!(codes(&due), if expects_request { vec![22] } else { vec![] });
            assert_eq!(deduped.stored_messages(), restored.stored_messages());
            assert_eq!(restored.stored_messages(), &[bytes]);
        }
        for body in [
            MessageBody::GetAmendment(b.amendment_digest),
            MessageBody::Amendment(a.clone()),
        ] {
            assert!(matches!(
                recover(&[frame(sender, 0, body)]),
                Err(Error::InconsistentLog)
            ));
        }
    }
    // Stored AMENDMENT is accepted alongside a referencing broadcast in either
    // order, authenticates duplicates, and rejects own or wrong-slot copies.
    let echo = vote(1, b, false);
    let fetched = frame(1, 0, MessageBody::Amendment(a.clone()));
    let fetched_resigned = frame(1, 0, MessageBody::Amendment(a.clone()));
    let mut fetched_bad = fetched.clone();
    *fetched_bad.last_mut().unwrap() ^= 1;
    assert!(matches!(
        recover(&[echo.clone(), fetched.clone(), fetched_bad]),
        Err(Error::Signature(_))
    ));
    assert!(matches!(
        recover(&[echo.clone(), frame(0, 0, MessageBody::Amendment(a.clone()))]),
        Err(Error::InconsistentLog)
    ));
    assert!(matches!(
        recover(&[vote(1, Ballot { slot: 8, ..b }, false), fetched.clone()]),
        Err(Error::InconsistentLog)
    ));
    for frames in [
        vec![echo.clone(), fetched.clone()],
        vec![fetched.clone(), echo.clone()],
    ] {
        let (restored, due) = recover(&frames).unwrap();
        assert!(due.is_empty());
        assert_eq!(restored.amendment(b.amendment_digest), Some(&a));
        assert_eq!(restored.stored_messages(), frames);
    }
    let (deduped, due) = recover(&[echo.clone(), fetched.clone(), fetched_resigned]).unwrap();
    assert!(due.is_empty());
    assert_eq!(deduped.stored_messages(), &[echo, fetched]);
    let init = frame(0, 7, MessageBody::Init(a));
    let wrong_slot = vote(0, Ballot { slot: 8, ..b }, false);
    for frames in [[init.clone(), wrong_slot.clone()], [wrong_slot, init]] {
        assert!(matches!(recover(&frames), Err(Error::InconsistentLog)));
    }
    let outside = view(six().ids[0], vec![subset(&six().ids[2..], 1, 3)]);
    let recover_outside = |frames: &[Vec<u8>]| {
        BroadcastEngine::from_stored_messages(
            outside.clone(),
            &six().keys[0],
            &six().public,
            frames,
            &[],
            &fixture_key,
        )
    };
    assert!(matches!(
        recover_outside(&[vote(1, b, true)]),
        Err(Error::InconsistentLog)
    ));
    let own = frame(0, 7, MessageBody::Init(change(90)));
    let (mut restored, due) = recover_outside(std::slice::from_ref(&own)).unwrap();
    assert!(due.is_empty());
    assert!(restored.propose(change(90)).unwrap().is_empty());
    assert!(restored.support(change(90)).unwrap().is_empty());
    assert_eq!(restored.stored_messages(), &[own]);
}

#[test]
fn cob_6_asymmetric_listener_fetches_amendment_and_preserves_it_across_restart() {
    let ids = &six().ids;
    let quorum = subset(&ids[1..5], 1, 3);
    let views: Vec<_> = (0..5).map(|i| view(ids[i], vec![quorum.clone()])).collect();
    // 0 listens to 1..=4, while none of 1..=4 trust 0.
    for v in &views[1..5] {
        assert!(!v.trusts(ids[0]));
    }
    let mut nodes: Vec<_> = (0..5)
        .map(|i| {
            BroadcastEngine::new(
                views[i].clone(),
                &six().keys[i],
                &six().public[..5],
                &fixture_key,
            )
            .unwrap()
        })
        .collect();

    let a = change(144);
    let b = ballot(1, &a);
    let digest = b.amendment_digest;
    for node in &mut nodes[1..5] {
        node.support(a.clone()).unwrap();
    }
    let proposal = nodes[1].propose(a.clone()).unwrap();
    assert_eq!(codes(&proposal), [1, 2]);
    let mut votes_for_zero = vec![proposal[1].frame.clone()];
    for node in &mut nodes[2..5] {
        let out = node.receive(&proposal[0].frame).unwrap();
        assert_eq!(codes(&out), [2]);
        votes_for_zero.push(out[0].frame.clone());
    }
    let mut readies_for_zero = Vec::new();
    for (i, node) in nodes.iter_mut().enumerate().skip(1) {
        for v in &votes_for_zero {
            for out in node.receive(v).unwrap() {
                assert_eq!(read(i, &out.frame).body.type_code(), 3);
                readies_for_zero.push(out.frame);
            }
        }
    }
    assert_eq!(readies_for_zero.len(), 4);

    // 0 receives ECHO and READY from 1..=4 (no INIT) and crashes before any
    // GET-AMENDMENT is answered.
    for bytes in votes_for_zero.iter().chain(&readies_for_zero) {
        let out = nodes[0].receive(bytes).unwrap();
        assert!(out
            .iter()
            .any(|o| read(0, &o.frame).body == MessageBody::GetAmendment(digest)));
    }
    assert!(nodes[0].accepted(b));
    assert!(nodes[0].amendment(digest).is_none());

    // Restarting 0 re-requests the missing text from every peer that named it.
    let (mut zero, due) = BroadcastEngine::from_stored_messages(
        views[0].clone(),
        &six().keys[0],
        &six().public[..5],
        nodes[0].stored_messages(),
        &[],
        &fixture_key,
    )
    .unwrap();
    assert_eq!(codes(&due), [22, 22, 22, 22]);
    let targets: BTreeSet<_> = due.iter().filter_map(|o| o.recipient).collect();
    assert_eq!(targets, ids[1..5].iter().copied().collect());
    assert!(zero.amendment(digest).is_none());

    // Validator 1 does not trust 0, yet answers 0's signed GET-AMENDMENT
    // without mutating its own state or stored messages.
    let before_v1 = nodes[1].stored_messages().to_vec();
    let req_to_1 = due
        .iter()
        .find(|o| o.recipient == Some(ids[1]))
        .expect("request to validator 1");
    let answer = nodes[1].receive(&req_to_1.frame).unwrap();
    assert_eq!(codes(&answer), [23]);
    assert_eq!(answer[0].recipient, Some(ids[0]));
    assert_eq!(nodes[1].stored_messages(), before_v1);

    // 0 stores the signed AMENDMENT and retains the text across another restart
    // with frames in reverse order and empty supported_amendments.
    assert!(zero.receive(&answer[0].frame).unwrap().is_empty());
    assert_eq!(zero.amendment(digest), Some(&a));
    let mut reversed = zero.stored_messages().to_vec();
    reversed.reverse();
    let (restored, due) = BroadcastEngine::from_stored_messages(
        views[0].clone(),
        &six().keys[0],
        &six().public[..5],
        &reversed,
        &[],
        &fixture_key,
    )
    .unwrap();
    assert!(due.is_empty());
    assert!(restored.accepted(b));
    assert_eq!(restored.amendment(digest), Some(&a));
    assert_eq!(restored.stored_messages(), reversed);
}

#[test]
fn cob_3_fault_threshold_uses_min_of_t_and_n_minus_q() {
    // Case 1: (n=6, t=1, q=6) has n - q = 0 < t = 1, so even 1 liar breaks
    // health (min(t, n - q) = 0).
    let six_ids: Vec<_> = (0..6).map(id).collect();
    let strict_q = subset(&six_ids, 1, 6);
    let views: Vec<_> = six_ids
        .iter()
        .map(|&v| view(v, vec![strict_q.clone()]))
        .collect();
    let working: Validators = six_ids[1..].iter().copied().collect();
    let graph = TrustGraph::new(views, [six_ids[0]].into(), working).unwrap();
    assert!(graph.healthy_validators().is_empty());
    assert!(graph.unblocked_validators().is_empty());

    // Case 2: (n=7, t=1, q=5) has t = 1 < n - q = 2, so 2 liars break health
    // (min(t, n - q) = 1), whereas 1 liar stays healthy and unblocked.
    let seven_ids: Vec<_> = (0..7).map(id).collect();
    let loose_q = subset(&seven_ids, 1, 5);
    let views: Vec<_> = seven_ids
        .iter()
        .map(|&v| view(v, vec![loose_q.clone()]))
        .collect();
    let working_one_liar: Validators = seven_ids[1..].iter().copied().collect();
    let one_liar = TrustGraph::new(
        views.clone(),
        [seven_ids[0]].into(),
        working_one_liar.clone(),
    )
    .unwrap();
    assert_eq!(one_liar.healthy_validators(), working_one_liar);
    assert_eq!(one_liar.unblocked_validators(), working_one_liar);

    let working_two_liars: Validators = seven_ids[2..].iter().copied().collect();
    let two_liars = TrustGraph::new(
        views,
        [seven_ids[0], seven_ids[1]].into(),
        working_two_liars,
    )
    .unwrap();
    assert!(two_liars.healthy_validators().is_empty());
    assert!(two_liars.unblocked_validators().is_empty());
}

#[test]
fn cob_6_wrong_chain_local_and_recovery_inputs_are_rejected_without_mutation() {
    let other_chain = Chain::new("postfiat-other-chain", [0x70; 48], 0x01020304).unwrap();
    let mut wrong = change(200);
    wrong.chain = other_chain.clone();
    let wrong_digest = wrong.digest().unwrap();

    let mut n = node(0);
    assert_eq!(n.propose(wrong.clone()), Err(Error::WrongChain));
    assert_eq!(n.support(wrong.clone()), Err(Error::WrongChain));
    assert!(n.stored_messages().is_empty());
    assert!(n.amendment(wrong_digest).is_none());

    assert_eq!(
        BroadcastEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &[],
            std::slice::from_ref(&wrong),
            &fixture_key,
        )
        .err(),
        Some(Error::WrongChain)
    );

    let wrong_frame = Message {
        chain: other_chain,
        sender: six().ids[1],
        slot: 7,
        body: MessageBody::Init(wrong),
    }
    .encode(Some(&six().keys[1]))
    .unwrap();
    assert_eq!(
        BroadcastEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &[wrong_frame],
            &[],
            &fixture_key,
        )
        .err(),
        Some(Error::WrongChain)
    );
}

#[test]
fn cob_3_trust_graph_engine_key_preconditions_and_coin_key_flags() {
    let s = subset(&[id(0)], 0, 1);
    let v0 = view(id(0), vec![s.clone()]);
    let v1 = view(id(1), vec![subset(&[id(0), id(1)], 0, 2)]);
    let empty: Vec<TrustView> = vec![];
    assert_eq!(
        TrustGraph::new(empty, Validators::new(), Validators::new()).err(),
        Some(Error::InvalidView)
    );
    // Duplicate owner.
    assert_eq!(
        TrustGraph::new([v0.clone(), v0.clone()], Validators::new(), [id(0)].into()).err(),
        Some(Error::InvalidView)
    );
    // Overlapping liars and working.
    assert_eq!(
        TrustGraph::new([v0.clone()], [id(0)].into(), [id(0)].into()).err(),
        Some(Error::InvalidView)
    );
    // Unknown liar or working member.
    assert_eq!(
        TrustGraph::new([v0.clone()], [id(9)].into(), [id(0)].into()).err(),
        Some(Error::InvalidView)
    );
    assert_eq!(
        TrustGraph::new([v0.clone()], Validators::new(), [id(0), id(9)].into()).err(),
        Some(Error::InvalidView)
    );
    // Mismatched chain between views.
    let mut wrong_chain_v1 = v1.clone();
    wrong_chain_v1.chain = Chain::new("other", [0x70; 48], 0x01020304).unwrap();
    assert_eq!(
        TrustGraph::new(
            [v0.clone(), wrong_chain_v1],
            Validators::new(),
            [id(0)].into()
        )
        .err(),
        Some(Error::InvalidView)
    );
    // Dangling trusted member (id(1) has no view).
    let dangling = view(id(0), vec![subset(&[id(0), id(1)], 0, 2)]);
    assert_eq!(
        TrustGraph::new([dangling], Validators::new(), [id(0)].into()).err(),
        Some(Error::InvalidView)
    );

    // EssentialSubset::new rejects > MAX_MEMBERS directly.
    let too_many: Vec<_> = (0..1001u16)
        .map(|i| {
            let mut raw = [0u8; 32];
            raw[..2].copy_from_slice(&i.to_be_bytes());
            ValidatorId(raw)
        })
        .collect();
    assert_eq!(
        EssentialSubset::new(too_many, 0, 1),
        Err(Error::InvalidSubset)
    );

    // CoinKey::new rejects missing compression bit (0x80) and set infinity bit (0x40).
    for first_byte in [0x00u8, 0x13, 0x40, 0x7f, 0xc0, 0xd3, 0xe0, 0xff] {
        let mut raw = generator();
        raw[0] = first_byte;
        assert_eq!(CoinKey::new(raw, &|_| true), Err(Error::InvalidKey));
    }

    // BroadcastEngine::new rejects wrong owner, wrong scheme, and wrong secret length.
    assert_eq!(
        BroadcastEngine::new(uniform(0), &six().keys[1], &six().public, &fixture_key).err(),
        Some(Error::WrongSigner)
    );
    let bad_scheme = SignatureKeyPair {
        scheme: postfiat_crypto_provider::SignatureScheme::MlDsa65,
        public_key: six().keys[0].public_key.clone(),
        private_key: six().keys[0].private_key.clone(),
    };
    assert_eq!(
        BroadcastEngine::new(uniform(0), &bad_scheme, &six().public, &fixture_key).err(),
        Some(Error::WrongSigner)
    );
    let mut bad_priv = SignatureKeyPair {
        scheme: MlDsa87,
        public_key: six().keys[0].public_key.clone(),
        private_key: six().keys[0].private_key.clone(),
    };
    bad_priv.private_key.pop();
    assert_eq!(
        BroadcastEngine::new(uniform(0), &bad_priv, &six().public, &fixture_key).err(),
        Some(Error::InvalidKey)
    );
}

#[test]
fn review_failed_ready() {
    // The public key matches our view but signing with the wrong private
    // key fails verification. Two READYs would trigger our own relay.
    let mut bad = signature::keygen_from_seed(MlDsa87, &[1; 32]).unwrap();
    bad.public_key.clone_from(&six().keys[0].public_key);
    let mut n = BroadcastEngine::new(uniform(0), &bad, &six().public, &fixture_key).unwrap();
    let a = change(7);
    let b = ballot(1, &a);
    n.receive(&frame(1, 7, MessageBody::Init(a))).unwrap();
    n.receive(&vote(1, b, true)).unwrap();
    let before = n.stored_messages().to_vec();
    for i in [2, 2, 3, 4] {
        assert!(matches!(
            n.receive(&vote(i, b, true)),
            Err(Error::Signature(_))
        ));
        assert!(!n.accepted(b));
        assert_eq!(n.stored_messages(), before);
    }
}
