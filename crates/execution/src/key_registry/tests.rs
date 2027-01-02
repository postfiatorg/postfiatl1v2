use super::*;
use postfiat_crypto_provider::{signature::verify, TX_SIGNATURE_CONTEXT};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn chain() -> Chain {
    Chain {
        name: "demo".into(),
        genesis: [0; 48],
        protocol: 2,
        hash: ChainHash::Sha3_384,
    }
}
fn vectors() -> Value {
    serde_json::from_str(include_str!("key_registry_v1.json")).unwrap()
}
fn raw(v: &Value) -> Vec<u8> {
    hex_to_bytes(v.as_str().unwrap()).unwrap()
}

#[test]
fn section_eight() {
    let vectors = vectors();
    let c = chain();
    for name in ["single", "block90"] {
        let v = &vectors[name];
        let b = raw(&v["batch_hex"]);
        let (commit, entries) = Commitment::checked(&b, &c).unwrap();
        assert_eq!(b.len() as u64, v["byte_count"]);
        assert_eq!(encode(&entries, &c).unwrap(), b);
        assert_eq!(commit.payload_hash, v["payload_hash"]);
        assert_eq!(commit.batch_id, v["batch_id"]);
        assert_eq!(commit.archive_hash, v["archive_hash"]);
        let mut ids = Vec::new();
        for (e, x) in entries.iter().zip(v["entries"].as_array().unwrap()) {
            let frame = raw(&x["frame_hex"]);
            assert_eq!(bytes_to_hex(&Sha256::digest(&frame)), x["frame_sha256"]);
            let text = x["canonical_json"].as_str().unwrap();
            let msg = x["signing_text"].as_str().unwrap().as_bytes();
            let ctx = raw(&x["context_hex"]);
            let id = e.id(&c).unwrap();
            assert_eq!(id, x["id"]);
            ids.push(id);
            match e {
                Entry::Payment(p) => {
                    let t: SignedTransfer = serde_json::from_str(text).unwrap();
                    let pk = hex::<2592>(&t.public_key_hex).unwrap();
                    assert_eq!(p.unsigned(&c).signing_bytes(), msg);
                    assert_eq!(
                        ctx,
                        postfiat_types::root_accounts::everyday_context(p.version)
                    );
                    verify(EVERYDAY, &pk, &ctx, msg, &*p.signature).unwrap();
                    assert_eq!(p.encode().unwrap(), frame);
                    assert_eq!(&Payment::compact_form(&t, &c, &pk).unwrap(), p);
                    assert_eq!(json(&p.expand(&c, &pk).unwrap()).unwrap(), text.as_bytes());
                    assert_eq!(
                        bytes_to_hex(&c.hash.intent_digest(&raw(&x["intent_hex"])).unwrap()),
                        x["id"]
                    );
                }
                Entry::Withdrawal(w) => {
                    assert_eq!(w.signing_bytes(&c).unwrap(), msg);
                    assert_eq!(ctx, TX_SIGNATURE_CONTEXT);
                    verify(
                        ROOT,
                        &hex::<64>(&w.public_key_hex).unwrap(),
                        &ctx,
                        msg,
                        &hex_to_bytes(&w.signature_hex).unwrap(),
                    )
                    .unwrap();
                    assert_eq!(e.wrapped().unwrap(), text.as_bytes());
                    assert_eq!(&frame[5..], text.as_bytes());
                }
                Entry::Wrapped(_) => panic!("wrong fixture family"),
            }
        }
        let receipts: Vec<_> = v["execution_indices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| ids[i.as_u64().unwrap() as usize].clone())
            .collect();
        assert_eq!(
            commit.other_transactions(&c, &receipts).unwrap(),
            v["other_transactions"]
        );
        assert_eq!(
            json(&(&commit.archive_hash, &receipts, [] as [u8; 0])).unwrap(),
            v["finality_json"].as_str().unwrap().as_bytes()
        );
    }
}

#[test]
fn malformed_batches_and_wrong_form() {
    let c = chain();
    let v = vectors();
    let single = raw(&v["single"]["batch_hex"]);
    for len in 0..single.len() {
        assert!(decode(&single[..len], &c).is_err())
    }
    for pos in [0, 7, 8] {
        let mut b = single.clone();
        b[pos] = 3;
        assert!(decode(&b, &c).is_err())
    }
    for pos in [33, 73] {
        let mut b = single.clone();
        b[8 + pos..16 + pos].fill(0);
        assert!(decode(&b, &c).is_err())
    }
    let mut b = single.clone();
    b.push(0);
    assert!(decode(&b, &c).is_err());
    b.pop();
    b[7] = 2;
    b.extend_from_slice(&single[8..]);
    *b.last_mut().unwrap() ^= 1;
    assert!(decode(&b, &c).is_err());
    for bad in [
        b"KRB1\0\0\0\0".as_slice(),
        b"KRB1\xff\xff\xff\xff",
        b"KRB1\0\0\0\x01\0\xff\xff\xff\xff",
    ] {
        assert!(decode(bad, &c).is_err());
    }
    let mut t: SignedTransfer = serde_json::from_str(
        v["single"]["entries"][0]["canonical_json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let pk = hex::<2592>(&t.public_key_hex).unwrap();
    let mut entries = decode(&single, &c).unwrap();
    entries.push(Entry::Wrapped(Box::new(Wrapper::Transactions(t.clone()))));
    assert!(encode(&entries, &c).is_err());
    t.algorithm_id = "ML-DSA-65".into();
    assert!(eligible(&t));
    assert!(Payment::compact_form(&t, &c, &pk).is_err());
    t.algorithm_id = EVERYDAY.algorithm_id().into();
    t.unsigned.signature_algorithm_id = "ML-DSA-65".into();
    assert!(eligible(&t));
    assert!(Payment::compact_form(&t, &c, &pk).is_err());
    t.unsigned.orchard_deposit_binding = Some("00".repeat(48));
    assert!(!eligible(&t));
    let text = v["block90"]["entries"][1]["canonical_json"]
        .as_str()
        .unwrap();
    for bad in [
        format!(" {text}"),
        text.replace("\"epoch\":1", "\"epoch\":1,\"epoch\":1"),
        text.replace("asset_transactions", "unknown"),
        text.replace("\"epoch\":1", "\"extra\":0,\"epoch\":1"),
    ] {
        assert!(Entry::from_json(bad.as_bytes()).is_err());
    }
    let only = Entry::from_json(text.as_bytes()).unwrap();
    assert!(encode(&[only], &c).is_err());
}

#[test]
fn damaged_or_random_input_is_rejected_or_round_trips() {
    let mut seed = 41u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let c = chain();
    let v = vectors();
    let b = raw(&v["block90"]["batch_hex"]);
    for i in 0..256 {
        let mut bytes = if i % 2 == 0 {
            b.clone()
        } else {
            (0..random() % 6000).map(|_| random() as u8).collect()
        };
        if !bytes.is_empty() {
            let pos = random() % bytes.len();
            bytes[pos] ^= 1 << (random() % 8);
        }
        if let Ok(decoded) = decode(&bytes, &c) {
            assert_eq!(encode(&decoded, &c).unwrap(), bytes)
        }
    }
}

#[test]
fn hashes_versions_legacy_default_and_context() {
    let mut c = chain();
    let v = vectors();
    let t: SignedTransfer = serde_json::from_str(
        v["block90"]["entries"][0]["canonical_json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let pk = hex(&t.public_key_hex).unwrap();
    let mut old = t.clone();
    old.unsigned.everyday_intent = None;
    assert_eq!(
        Payment::compact_form(&old, &c, &pk).unwrap(),
        Payment::compact_form(&t, &c, &pk).unwrap()
    );
    let mut p = Payment::compact_form(&t, &c, &pk).unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for hash in [ChainHash::Sha3_384, ChainHash::Sha384] {
        c.hash = hash;
        for version in [1, 3] {
            p.version = version;
            let expanded = p.expand(&c, &pk).unwrap();
            let id = p.id(&c).unwrap();
            assert_eq!(crate::transfer_tx_id(&expanded), id);
            assert!(ids.insert(id));
            assert_eq!(Payment::compact_form(&expanded, &c, &pk).unwrap(), p);
            let msg = p.unsigned(&c).signing_bytes();
            assert_eq!(
                msg.ends_with(b"\n"),
                version == 1 && hash == ChainHash::Sha3_384
            );
            let context = postfiat_types::root_accounts::everyday_context(version + 1);
            assert!(verify(EVERYDAY, &pk, &context, &msg, &*p.signature).is_err());
        }
    }
    c.name.push('x');
    assert!(Payment::compact_form(&t, &c, &pk).is_err());
}

#[test]
fn form_errors_and_legacy_spellings() {
    let v = vectors();
    let b = raw(&v["block90"]["batch_hex"]);
    let mut c = chain();
    let entries = decode(&b, &c).unwrap();
    let Entry::Payment(p) = &entries[0] else {
        panic!()
    };
    let mut t: SignedTransfer = serde_json::from_str(
        v["block90"]["entries"][0]["canonical_json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let pk = hex(&t.public_key_hex).unwrap();
    for invalid in [
        "".into(),
        "\n".into(),
        "é".into(),
        "\x7f".into(),
        "a".repeat(65),
        "\"".repeat(190),
    ] {
        c.name = invalid;
        assert!(p.id(&c).is_err());
        assert!(p.expand(&c, &pk).is_err());
        assert!(Payment::compact_form(&t, &c, &pk).is_err());
        assert!(decode(&b, &c).is_err());
    }
    c.name = " ".repeat(64);
    assert!(p.id(&c).is_ok());
    c = chain();
    assert!(matches!(
        Entry::from_json(br#"{"fastpay_deposit":"AA=="}"#),
        Err("fastpay_deposit requires joined tree")
    ));
    t.unsigned.orchard_deposit_binding = Some("00".repeat(48));
    let explicit = Entry::Wrapped(Box::new(Wrapper::Transactions(t.clone())));
    t.unsigned.everyday_intent = None;
    let implicit = Entry::Wrapped(Box::new(Wrapper::Transactions(t)));
    assert_ne!(explicit.wrapped().unwrap(), implicit.wrapped().unwrap());
    assert_eq!(explicit.id(&c), implicit.id(&c));
    for spelling in [&explicit, &implicit] {
        let wire = encode(&[entries[0].clone(), spelling.clone()], &c).unwrap();
        assert!(decode(&wire, &c).is_ok());
    }
    assert!(encode(&[entries[0].clone(), explicit, implicit], &c).is_err());
}
#[test]
fn ordinary_family_and_binary_limits() {
    let c = chain();
    let vectors = vectors();
    let v = &vectors["block90"];
    let b = raw(&v["batch_hex"]);
    let refs = (
        v["batch_id"].as_str().unwrap(),
        v["payload_hash"].as_str().unwrap(),
        3,
    );
    let check = |size, units| {
        batch::checked_binary(&b, &c, refs, size, units, |_| Err("unexpected family"))
    };
    assert_eq!(check(69799, 130).unwrap().len(), 3);
    assert!(check(69798, 130).is_err());
    assert!(check(69799, 129).is_err());
    assert!(batch::checked_binary(&b, &c, (refs.1, refs.0, 3), 69799, 130, |_| Ok(0)).is_err());
    let entries = decode(&b, &c).unwrap();
    let Entry::Withdrawal(w) = &entries[1] else {
        panic!()
    };
    let withdrawal = serde_json::to_string(w).unwrap();
    let ordinary = |items: &str| {
        format!(r#"{{"batch_id":"x","transactions":[],"asset_transactions":[{items}]}}"#)
    };
    let plain = ordinary(&withdrawal);
    assert_eq!(
        batch::ordinary(plain.as_bytes(), &c).unwrap()[0]
            .id(&c)
            .unwrap(),
        entries[1].id(&c).unwrap()
    );
    assert!(batch::ordinary(
        ordinary(&format!("{withdrawal},{withdrawal}")).as_bytes(),
        &c
    )
    .is_err());
    let t: SignedTransfer =
        serde_json::from_str(v["entries"][0]["canonical_json"].as_str().unwrap()).unwrap();
    let mut old = TransactionBatch::new("x", vec![t]);
    assert!(batch::ordinary(&json(&old).unwrap(), &c).is_err());
    old.transactions[0].unsigned.orchard_deposit_binding = Some("00".repeat(48));
    assert!(batch::ordinary(&json(&old).unwrap(), &c).is_ok());
    old.transactions.push(old.transactions[0].clone());
    assert!(batch::ordinary(&json(&old).unwrap(), &c).is_err());
}

#[test]
fn ordinary_deposit_requires_joined_tree() {
    let c = chain();
    for raw in [
        br#"{"batch_id":"x","transactions":[],"fastpay_deposit":["AA=="]}"#.as_slice(),
        br#"{"fastpay_deposit":[],"batch_id":"x","transactions":[]}"#,
    ] {
        assert!(matches!(
            batch::ordinary(raw, &c),
            Err("fastpay_deposit requires joined tree")
        ));
    }
    assert!(matches!(
        batch::ordinary(
            br#"{"batch_id":"fastpay_deposit","transactions":[],"unknown":[]}"#,
            &c
        ),
        Err("ordinary batch")
    ));
}
