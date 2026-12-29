use super::broadcast::*;
use super::view::*;
use super::wire::*;
use postfiat_crypto_provider::{
    hex_to_bytes, signature, SignatureKeyPair, SignatureScheme::MlDsa87,
};
use sha3::{Digest as _, Sha3_256, Sha3_384};
use std::collections::BTreeSet;
use std::sync::OnceLock;

fn chain() -> Chain {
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

fn subset(ids: &[ValidatorId], t: u16, q: u16) -> EssentialSubset {
    let mut members = ids.to_vec();
    members.sort();
    EssentialSubset::new(members, t, q).unwrap()
}

fn view(owner: ValidatorId, subsets: Vec<EssentialSubset>) -> TrustView {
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

struct Six {
    keys: Vec<SignatureKeyPair>,
    public: Vec<PublicKey>,
    ids: Vec<ValidatorId>,
}

fn six() -> &'static Six {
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

fn uniform(i: usize) -> TrustView {
    view(six().ids[i], vec![subset(&six().ids, 1, 5)])
}

fn ballot(i: usize, a: &Amendment) -> Ballot {
    Ballot {
        proposer: six().ids[i],
        slot: a.slot,
        amendment_digest: a.digest().unwrap(),
    }
}

fn node(i: usize, mode: RunKeyMode) -> BroadcastEngine<'static> {
    BroadcastEngine::new(
        uniform(i),
        mode,
        &six().keys[i],
        &six().public,
        &fixture_key,
    )
    .unwrap()
}

fn frame(i: usize, slot: u64, body: MessageBody) -> Vec<u8> {
    let signer = body.is_signed().then_some(&six().keys[i]);
    Message {
        chain: chain(),
        sender: six().ids[i],
        slot,
        body,
    }
    .encode(signer)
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

fn read(i: usize, bytes: &[u8]) -> Message {
    Message::decode(bytes, Some(&six().public[i]), &fixture_key).unwrap()
}

fn codes(out: &[Outbound]) -> Vec<u8> {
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
    let mut checked = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.ends_with("tests.rs") {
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
            "::io::",
            "::net",
            "::time",
            "::thread",
            "SystemTime",
            "Instant",
            "chrono",
            "tokio",
            "async_std",
            "std::{",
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
            "Block",
            "block::",
            "block_",
            "include!(",
            "include_str!(",
            "include_bytes!(",
            "modblock",
        ] {
            assert!(!code.contains(banned), "{path:?} contains {banned}");
        }
        checked += 1;
    }
    assert_eq!(checked, 4);
}

#[test]
fn appendix_a_sizes_domains_and_signed_round_trips() {
    let key = &six().keys[0];
    let sender = six().ids[0];
    assert_eq!(
        sender.0.as_slice(),
        Sha3_256::digest(&key.public_key).as_slice()
    );
    assert_eq!(key.public_key.len(), 2592);
    let c = chain();
    assert_eq!(c.encode()[0], 18);
    assert_eq!(&c.encode()[67..], &[1, 2, 3, 4]);
    assert_eq!(Chain::decode(&c.encode()).unwrap(), c);
    let a = change(0x0102030405060708);
    let d = a.digest().unwrap();
    let mut expected = c.encode();
    expected.extend_from_slice(&7u64.to_be_bytes());
    expected.extend_from_slice(&[0x55; 48]);
    expected.extend_from_slice(b"\x03\x03fee\x01\x02\x03\x04\x05\x06\x07\x08");
    assert_eq!(a.encode().unwrap(), expected);
    let digest =
        |tag: &[u8], payload: &[u8]| Digest(Sha3_384::digest([tag, &[0], payload].concat()).into());
    assert_eq!(d, digest(b"postfiat.cobalt.amendment.v2", &expected));
    for ready in [false, true] {
        let bytes = vote(0, ballot(1, &a), ready);
        assert_eq!(bytes.len() - 4, 4819);
        assert_eq!(bytes[..4], 4819u32.to_be_bytes());
        let mut payload = c.encode();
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
        assert_eq!(message.encode(Some(key)).unwrap(), bytes);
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
            action: ValidatorAction::Add(Box::new(six().public[2])),
        },
        ..a
    };
    assert_eq!(largest.encode().unwrap().len(), 2799);
    let init = Message {
        chain: longest.clone(),
        sender,
        slot: 7,
        body: MessageBody::Init(largest),
    };
    let bytes = init.encode(Some(key)).unwrap();
    assert_eq!(bytes.len() - 4, 7584);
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
    let a = change(42);
    let offset = a.chain.encode().len() + 8 + 48;
    for body in [
        AmendmentBody::Validator {
            id: id(8),
            action: ValidatorAction::Add(key.clone()),
        },
        AmendmentBody::Validator {
            id: id(9),
            action: ValidatorAction::Replace(key),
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
                    assert_eq!(bytes[offset + 34..], [0; 2592]);
                    bytes[offset + 34] = 1;
                    assert!(Amendment::decode(&bytes, &fixture_key).is_err());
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
    for name in ["".to_owned(), "x".repeat(65), "☂".into()] {
        assert!(Chain::new(name, [0; 48], 1).is_err());
    }
    assert!(CoinKey::new([0; 96], &fixture_key).is_err());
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
    for kind in [
        0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 24, 25, 28, 29, 30,
        255,
    ] {
        let mut bad = bytes.clone();
        bad[type_pos] = kind;
        assert_eq!(
            Message::decode(&bad, Some(&six().public[0]), &fixture_key),
            Err(Error::UnsupportedType(kind))
        );
    }
    let mut receiver = node(1, RunKeyMode::PerBallot);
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
    msg.body = MessageBody::GetKey(id(1));
    assert_eq!(msg.payload(), Err(Error::WrongSlot));
    msg.slot = 0;
    assert!(msg.encode(Some(&six().keys[0])).is_err());
    assert_eq!(
        receiver.receive(&msg.encode(None).unwrap()),
        Err(Error::WrongChain)
    );
}

#[test]
fn cob_2_cob_3_exhaustive_quorums_share_honest_linked_no_contradiction_and_run_strong_gives_weak() {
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
        if step.changed {
            assert!(!matches!(i, 0..=2 | 4 | 7));
        }
        sent.extend(step.sent.iter().map(|m| (i, *m, value)));
        assert_eq!(step.accepted, i == events.len() - 1);
        let restored = BroadcastRun::from_stored_messages(uniform(0), p, &events[..=i]).unwrap();
        assert_eq!(restored, run);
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
    mode: RunKeyMode,
    keys: &[PublicKey],
    log: &[StoredMessage],
) -> (BroadcastEngine<'static>, Vec<Outbound>) {
    BroadcastEngine::from_stored_messages(uniform(i), mode, &six().keys[i], keys, &fixture_key, log)
        .unwrap()
}

#[test]
fn appendix_a_get_key_key_pending_signature_recheck_and_restart() {
    let mode = RunKeyMode::PerBallot;
    let mut receiver =
        BroadcastEngine::new(uniform(1), mode, &six().keys[1], &[], &fixture_key).unwrap();
    let mut holder = node(2, mode);
    let a = change(12);
    receiver.support(a.clone()).unwrap();
    let valid = frame(0, 7, MessageBody::Init(a.clone()));
    let mut forged = frame(0, 7, MessageBody::Init(change(13)));
    *forged.last_mut().unwrap() ^= 1;
    let request = receiver.receive(&forged).unwrap();
    assert_eq!(codes(&request), [26]);
    assert_eq!(request[0].recipient, Some(six().ids[0]));
    assert_eq!(request[0].frame.len(), 4 + 112 + 32);
    assert!(receiver.receive(&valid).unwrap().is_empty());
    let (mut receiver, missing) = restore(1, mode, &[], receiver.stored_messages());
    assert!(missing.is_empty());

    let wrong = frame(2, 0, MessageBody::Key(Box::new(six().public[3])));
    assert_eq!(receiver.receive(&wrong), Err(Error::InvalidKey));
    let answer = holder.receive(&request[0].frame).unwrap();
    assert_eq!(codes(&answer), [27]);
    assert_eq!(answer[0].recipient, Some(six().ids[1]));
    assert_eq!(answer[0].frame.len(), 4 + 112 + 2592);
    let response = &answer[0].frame;
    let mut short = response.clone();
    short.pop();
    short[..4].copy_from_slice(&(112 + 2591u32).to_be_bytes());
    assert!(receiver.receive(&short).is_err());
    let out = receiver.receive(response).unwrap();
    assert_eq!(codes(&out), [2]);
    assert_eq!(
        read(1, &out[0].frame).body,
        MessageBody::Echo {
            proposer: six().ids[0],
            amendment_digest: a.digest().unwrap()
        }
    );
    assert!(receiver.amendment(change(13).digest().unwrap()).is_none());
    assert!(receiver.receive(&forged).is_err());
    assert!(receiver.receive(&valid).unwrap().is_empty());
    let (again, missing) = restore(1, mode, &[], receiver.stored_messages());
    assert!(missing.is_empty());
    assert_eq!(again.stored_messages(), receiver.stored_messages());
}

#[test]
fn cob_6_get_amendment_checks_digest_and_slot_and_does_not_count_as_init() {
    let mut source = node(0, RunKeyMode::PerBallot);
    let mut receiver = node(1, RunKeyMode::PerBallot);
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
    let mut other = node(2, RunKeyMode::PerBallot);
    other
        .receive(&vote(0, Ballot { slot: 8, ..b }, false))
        .unwrap();
    assert_eq!(other.receive(&answer[0].frame), Err(Error::WrongAmendment));
    let (mut receiver, _) = restore(
        1,
        RunKeyMode::PerBallot,
        &six().public,
        receiver.stored_messages(),
    );
    assert!(receiver.receive(&answer[0].frame).unwrap().is_empty());
    assert_eq!(receiver.amendment(b.amendment_digest), Some(&a));
    assert!(receiver.support(a).unwrap().is_empty());
    assert_eq!(codes(&receiver.receive(&proposal[0].frame).unwrap()), [2]);
}

#[test]
fn cob_6_cob_20_runs_separate_slots_proposers_and_ballots() {
    let a = change(1);
    let b = change(2);
    for mode in [RunKeyMode::PerProposerSlot, RunKeyMode::PerBallot] {
        let mut n = node(0, mode);
        n.support(a.clone()).unwrap();
        n.support(b.clone()).unwrap();
        let first = frame(5, 7, MessageBody::Init(a.clone()));
        assert_eq!(codes(&n.receive(&first).unwrap()), [2]);
        assert!(n.receive(&first).unwrap().is_empty());
        let other = n
            .receive(&frame(5, 7, MessageBody::Init(b.clone())))
            .unwrap();
        assert_eq!(
            codes(&other),
            if mode == RunKeyMode::PerBallot {
                vec![2]
            } else {
                vec![]
            }
        );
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
        let conflict = n.receive(&vote(2, good, true)).unwrap();
        if mode == RunKeyMode::PerProposerSlot {
            assert!(conflict.is_empty());
            assert_eq!(codes(&n.receive(&vote(3, good, true)).unwrap()), [3]);
        } else {
            assert_eq!(codes(&conflict), [3]);
            assert_eq!(codes(&n.receive(&vote(1, evil, true)).unwrap()), [3]);
        }
        assert!(!n.accepted(good) && !n.accepted(evil));
    }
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
        .map(|(i, v)| {
            BroadcastEngine::new(
                v,
                RunKeyMode::PerBallot,
                &six().keys[i],
                &six().public,
                &fixture_key,
            )
            .unwrap()
        })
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
struct Schedule(u64);

impl Schedule {
    fn pop<T>(&mut self, queue: &mut Vec<T>) -> Option<T> {
        if queue.is_empty() {
            return None;
        }
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        Some(queue.swap_remove((self.0 >> 32) as usize % queue.len()))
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
    mode: RunKeyMode,
    queue: Vec<(usize, Input)>,
    crash: bool,
    sent: Vec<(usize, MessageBody)>,
}

impl Example {
    fn new(mode: RunKeyMode) -> Self {
        Self {
            nodes: (0..5).map(|i| node(i, mode)).collect(),
            mode,
            queue: vec![],
            crash: false,
            sent: vec![],
        }
    }

    fn step(&mut self, i: usize, input: Input) {
        let n = &mut self.nodes[i];
        let start = n.stored_messages().len();
        let output = match input {
            Input::Propose(a) => n.propose(a),
            Input::Support(a) => n.support(a),
            Input::Frame(bytes) => n.receive(&bytes),
        }
        .unwrap();

        if self.crash {
            let log = n.stored_messages().to_vec();
            // Discard all state, including any messages sent by this transition.
            *n = node(i, self.mode);
            for cut in start..=log.len() {
                let (restored, missing) = restore(i, self.mode, &six().public, &log[..cut]);
                if cut == start {
                    assert!(missing.is_empty());
                    assert_eq!(restored.stored_messages(), &log[..cut]);
                } else {
                    let suffix: Vec<_> = missing.into_iter().map(StoredMessage::Sent).collect();
                    assert_eq!(suffix, log[cut..]);
                    assert_eq!(restored.stored_messages(), log);
                }
                *n = restored;
            }
        }
        for out in output {
            let msg = read(i, &out.frame);
            if msg.slot != 0 {
                // Every test using this driver has only one proposal run
                // with honest sends. Check uniqueness across every restart.
                assert!(!self
                    .sent
                    .iter()
                    .any(|(from, m)| *from == i && m.type_code() == msg.body.type_code()));
                self.sent.push((i, msg.body));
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
fn cob_7_example_lean_broadcast_consistency_reliability_validity_democracy_censorship_resilience() {
    let mut e = Example::new(RunKeyMode::PerBallot);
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
        let mut e = Example::new(RunKeyMode::PerBallot);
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
fn cob_7_broadcast_consistency_reliability_24_signed_equivocating_proposer_schedules() {
    let values = [change(0), change(1)];
    let ballots = values.each_ref().map(|a| ballot(5, a));
    let inits = values
        .each_ref()
        .map(|a| frame(5, 7, MessageBody::Init(a.clone())));
    let echoes = ballots.map(|b| vote(5, b, false));
    let readies = ballots.map(|b| vote(5, b, true));
    let mut converged = 0;
    for seed in 0..24 {
        let mut e = Example::new(RunKeyMode::PerProposerSlot);
        for i in 0..5 {
            let value = usize::from(i >= 2);
            // Different INITs by recipient and contradictory duplicates by
            // sender. In half the schedules everybody supports only value 0.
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
        assert!(
            matches!(results, [0, 0] | [5, 0] | [0, 5]),
            "seed {seed} {results:?}"
        );
        if seed % 2 == 0 {
            assert_eq!(results, [5, 0]);
        }
        if results != [0, 0] {
            converged += 1;
        }
    }
    assert!(converged >= 12);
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
    for mode in [RunKeyMode::PerProposerSlot, RunKeyMode::PerBallot] {
        let mut e = Example::new(mode);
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
        for i in 0..5 {
            assert!(e.nodes[i].support(a.clone()).unwrap().is_empty());
            assert!(e.nodes[i]
                .receive(&frame(0, 7, MessageBody::Init(a.clone())))
                .unwrap()
                .is_empty());
            assert!(e.nodes[i].accepted(b));
        }
        let mut log = e.nodes[0].stored_messages().to_vec();
        let StoredMessage::Sent(sent) = &mut log[2] else {
            panic!("expected local ECHO");
        };
        sent.frame = vote(0, ballot(0, &change(18)), false);
        assert!(matches!(
            BroadcastEngine::from_stored_messages(
                uniform(0),
                mode,
                &six().keys[0],
                &six().public,
                &fixture_key,
                &log
            ),
            Err(Error::InconsistentLog)
        ));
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
    let mut receiver = BroadcastEngine::new(
        uniform(1),
        RunKeyMode::PerBallot,
        &six().keys[1],
        &six().public,
        &|_| false,
    )
    .unwrap();
    assert_eq!(receiver.support(a.clone()), Err(Error::InvalidKey));
    assert_eq!(receiver.propose(a.clone()), Err(Error::InvalidKey));
    let bytes = frame(0, a.slot, MessageBody::Init(a.clone()));
    assert_eq!(receiver.receive(&bytes), Err(Error::InvalidKey));
    assert!(receiver.stored_messages().is_empty());
    let mut with_key = node(1, RunKeyMode::PerBallot);
    with_key.support(a).unwrap();
    assert_eq!(codes(&with_key.receive(&bytes).unwrap()), [2]);
}

#[test]
fn cob_6_ready_before_text_late_init_and_restart_after_local_acceptance() {
    let mode = RunKeyMode::PerBallot;
    let mut n = node(0, mode);
    let a = change(555);
    let b = ballot(5, &a);
    // A non-supporter sees only READYs. Its own message is the fifth.
    for i in 1..=4 {
        let out = n.receive(&vote(i, b, true)).unwrap();
        assert_eq!(codes(&out), if i == 2 { vec![3, 22] } else { vec![22] });
        assert_eq!(out.last().unwrap().recipient, Some(six().ids[i]));
        assert_eq!(n.accepted(b), i == 4);
    }
    assert!(n.amendment(b.amendment_digest).is_none());
    let init = frame(5, 7, MessageBody::Init(a.clone()));
    assert!(n.receive(&init).unwrap().is_empty());
    let (mut restored, missing) = restore(0, mode, &six().public, n.stored_messages());
    assert!(missing.is_empty() && restored.accepted(b));
    assert_eq!(restored.amendment(b.amendment_digest), Some(&a));
    assert!(restored.receive(&init).unwrap().is_empty());
}

#[test]
fn cob_6_slots_lean_distinct_ballots_can_both_complete() {
    let mut n = node(0, RunKeyMode::PerBallot);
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
    let (restored, missing) = restore(0, RunKeyMode::PerBallot, &six().public, n.stored_messages());
    assert!(missing.is_empty());
    for amendment in [&a, &b] {
        assert!(restored.accepted(ballot(0, amendment)));
    }
}

#[test]
fn cob_1_cob_20_untrusted_amendment_and_unknown_get_amendment_never_buffer_or_request_keys() {
    let ids = &six().ids;
    let partial = view(ids[1], vec![subset(&ids[1..5], 1, 3)]);
    let mut receiver = BroadcastEngine::new(
        partial,
        RunKeyMode::PerBallot,
        &six().keys[1],
        &six().public[1..5],
        &fixture_key,
    )
    .unwrap();
    let a = change(77);
    // Validator 0 is outside receiver's trusted list and its key is unknown.
    assert!(receiver
        .receive(&frame(0, 0, MessageBody::Amendment(a.clone())))
        .unwrap()
        .is_empty());
    assert!(receiver
        .receive(&frame(0, 0, MessageBody::GetAmendment(a.digest().unwrap())))
        .unwrap()
        .is_empty());
    assert!(receiver.stored_messages().is_empty());
}
