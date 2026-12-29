use super::binary::{BinaryMessage::*, *};
use super::broadcast::BroadcastEngine;
use super::tests::{chain, codes, frame, read, six, subset, uniform, view, Schedule};
use super::view::TrustGraph;
use super::wire::{Chain, Error, Message, MessageBody, ParsedFrame, TrustView};
use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87};
use std::collections::BTreeMap;
use std::sync::Arc;

const KEY: BinaryRunKey = BinaryRunKey {
    slot: 7,
    cob10_round: 0,
};
const HONEST: usize = 5;
const LIAR: usize = 5;

fn engine(i: usize) -> BinaryEngine<'static> {
    BinaryEngine::new(uniform(i), &six().keys[i], &six().public).unwrap()
}

fn signed(i: usize, key: BinaryRunKey, msg: BinaryMessage) -> Vec<u8> {
    frame(i, key.slot, msg.into_body(key.cob10_round))
}

fn votes(round: u32, bit: bool) -> [BinaryMessage; 3] {
    [
        Init { round, bit },
        Aux { round, bit },
        Conf {
            round,
            set: BitSet::singleton(bit),
        },
    ]
}

#[test]
fn appendix_a_cob_8_canonical_frames_aux_4748_and_rejections() {
    let key = BinaryRunKey {
        slot: 7,
        cob10_round: 0x01020304,
    };
    let r = 0x05060708;
    let kind = 4 + chain().encode().len() + 32 + 8;
    let decode = |bytes: &[u8]| Message::decode(bytes, Some(&six().public[0]), &|_| false);
    for (msg, code, round, last) in [
        (
            Init {
                round: r,
                bit: true,
            },
            10,
            r,
            1,
        ),
        (
            Aux {
                round: r,
                bit: false,
            },
            11,
            r,
            0,
        ),
        (Finish { bit: true }, 12, 0, 1),
        (
            Conf {
                round: r,
                set: BitSet::Zero,
            },
            13,
            r,
            1,
        ),
        (
            Conf {
                round: r,
                set: BitSet::One,
            },
            13,
            r,
            2,
        ),
        (
            Conf {
                round: r,
                set: BitSet::Both,
            },
            13,
            r,
            3,
        ),
    ] {
        let bytes = signed(0, key, msg);
        assert_eq!(bytes.len() - 4, 4748);
        assert_eq!(bytes[..4], 4748u32.to_be_bytes());
        let mut expected = chain().encode();
        expected.extend_from_slice(&six().ids[0].0);
        expected.extend_from_slice(&key.slot.to_be_bytes());
        expected.extend_from_slice(&[code, 1, 2, 3, 4]);
        expected.extend_from_slice(&round.to_be_bytes());
        expected.push(last);
        assert_eq!(bytes[4..4 + expected.len()], expected);
        signature::verify(
            MlDsa87,
            &six().public[0],
            b"postfiat.cobalt.v2",
            &[b"postfiat.cobalt.message.v2\0".as_slice(), &expected].concat(),
            &bytes[4 + expected.len()..],
        )
        .unwrap();
        let mut decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.body, msg.into_body(key.cob10_round));
        let fresh = decoded.encode(Some(&six().keys[0])).unwrap();
        assert_ne!(fresh, bytes);
        assert_eq!(decode(&fresh).unwrap(), decoded);
        decoded.slot = 0;
        assert_eq!(decoded.payload(), Err(Error::WrongSlot));
        let mut bad = bytes.clone();
        bad[kind - 8..kind].fill(0);
        assert_eq!(decode(&bad), Err(Error::WrongSlot));
        let mut bad = bytes.clone();
        let invalid_round = if code == 12 { 1 } else { u32::MAX };
        bad[kind + 5..kind + 9].copy_from_slice(&invalid_round.to_be_bytes());
        assert_eq!(decode(&bad), Err(Error::InvalidRound));
        decoded.slot = key.slot;
        match &mut decoded.body {
            MessageBody::BinaryInit { round, .. }
            | MessageBody::BinaryAux { round, .. }
            | MessageBody::BinaryFinish { round, .. }
            | MessageBody::BinaryConf { round, .. } => *round = invalid_round,
            _ => unreachable!(),
        }
        assert_eq!(decoded.payload(), Err(Error::InvalidRound));
        for invalid in if code == 13 { [0, 4, 255] } else { [2, 3, 255] } {
            let mut bad = bytes.clone();
            bad[kind + 9] = invalid;
            assert_eq!(
                decode(&bad),
                Err(if code == 13 {
                    Error::InvalidBitSet
                } else {
                    Error::InvalidBit
                })
            );
        }
        let mut bad = bytes.clone();
        bad.insert(kind + 10, 0);
        assert_eq!(decode(&bad), Err(Error::Length));
        bad[..4].copy_from_slice(&4749u32.to_be_bytes());
        assert_eq!(decode(&bad), Err(Error::TrailingBytes));
        let mut bad = bytes.clone();
        bad[kind + 1] ^= 1;
        assert!(matches!(decode(&bad), Err(Error::Signature(_))));
        let mut bad = bytes;
        bad[kind + 10] ^= 1;
        assert!(matches!(decode(&bad), Err(Error::Signature(_))));
        assert!(matches!(engine(1).receive(&bad), Err(Error::Signature(_))));
    }
    let max = BinaryRunKey {
        cob10_round: u32::MAX,
        ..key
    };
    for msg in votes(u32::MAX - 1, true) {
        assert_eq!(
            decode(&signed(0, max, msg)).unwrap().body,
            msg.into_body(u32::MAX)
        );
    }
}

fn deliver(run: &mut BinaryRun, i: usize, msg: BinaryMessage) -> Transition {
    run.receive(six().ids[i], msg).unwrap()
}

#[test]
fn cob_6_signed_runs_reject_unrelated_message_families_before_key_lookup() {
    let mut broadcast = BroadcastEngine::new(uniform(0), &six().keys[0], &[], &|_| false).unwrap();
    for msg in votes(0, true).into_iter().chain([Finish { bit: true }]) {
        assert_eq!(
            broadcast.receive(&signed(1, KEY, msg)),
            Err(Error::UnsupportedType(msg.into_body(0).type_code()))
        );
    }
    assert!(broadcast.stored_messages().is_empty());
    let mut binary = BinaryEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let echo = frame(
        1,
        KEY.slot,
        MessageBody::Echo {
            proposer: six().ids[2],
            amendment_digest: super::wire::Digest([3; 48]),
        },
    );
    assert_eq!(binary.receive(&echo), Err(Error::UnsupportedType(2)));
    assert!(binary.stored_messages().is_empty());
}

#[test]
fn cob_3_cob_8_binary_output_strong_every_subset_excluding_owner() {
    let ids = &six().ids;
    let subsets = vec![subset(&ids[1..5], 1, 3), subset(&ids[2..6], 1, 3)];
    let mut run = BinaryRun::new(view(ids[0], subsets));
    run.input(false).unwrap();
    let [init, aux, conf] = votes(0, true);
    // 1, 2 suffice for weak support in the first subset. 1, 2, 3
    // suffice for strong support there, but not in the second subset.
    assert!(deliver(&mut run, 1, init).sent.is_empty());
    assert_eq!(deliver(&mut run, 2, init).sent, [init]);
    assert!(deliver(&mut run, 3, init).sent.is_empty());
    assert_eq!(run.values(0), None);
    assert_eq!(deliver(&mut run, 4, init).sent, [aux]);
    for i in 1..=3 {
        assert!(deliver(&mut run, i, aux).sent.is_empty());
        assert!(deliver(&mut run, i, conf).sent.is_empty());
    }
    let both = Conf {
        round: 0,
        set: BitSet::Both,
    };
    deliver(&mut run, 4, both);
    assert_eq!(deliver(&mut run, 4, aux).sent, [conf]);
    assert_eq!(run.awaiting_coin(), None);
    // CONF({0,1}) counts only after the second bit is confirmed.
    for i in 1..=4 {
        assert!(deliver(
            &mut run,
            i,
            Init {
                round: 0,
                bit: false
            }
        )
        .sent
        .is_empty());
    }
    assert_eq!(run.awaiting_coin(), Some(0));
    let finish = Finish { bit: true };
    for i in 1..=4 {
        let sent = deliver(&mut run, i, finish).sent;
        assert_eq!(sent, if i == 2 { vec![finish] } else { vec![] });
        assert_eq!(run.output(), (i == 4).then_some(true));
    }
    assert_eq!(run.awaiting_coin(), None);
    assert_eq!(run.supply_coin(0, true), Err(Error::UnexpectedCoin));
}

#[test]
fn cob_6_cob_8_cob_20_future_rounds_first_votes_and_late_init() {
    let mut run = BinaryRun::new(uniform(0));
    assert_eq!(run.supply_coin(0, false), Err(Error::UnexpectedCoin));
    for round in [2, 1, 0] {
        for i in 1..=4 {
            for msg in votes(round, false) {
                let step = deliver(&mut run, i, msg);
                assert!(step.changed && step.sent.is_empty());
                assert!(!deliver(&mut run, i, msg).changed);
            }
            for msg in &votes(round, true)[1..] {
                assert!(!deliver(&mut run, i, *msg).changed);
            }
        }
        assert_eq!(run.values(round), None);
        assert_eq!(run.awaiting_coin(), None);
    }
    assert_eq!(run.current_round(), None);
    assert_eq!(run.input(false).unwrap().sent, votes(0, false));
    assert!(!run.input(false).unwrap().changed);
    assert_eq!(run.input(true), Err(Error::ConflictingInput));
    assert_eq!(run.awaiting_coin(), Some(0));
    assert_eq!(run.supply_coin(1, false), Err(Error::UnexpectedCoin));
    for round in 0..2 {
        assert_eq!(run.values(round + 1), None);
        assert_eq!(
            run.supply_coin(round, true).unwrap().sent,
            votes(round + 1, false)
        );
        assert_eq!(run.supply_coin(round, true), Err(Error::UnexpectedCoin));
        assert_eq!(run.awaiting_coin(), Some(round + 1));
    }
    // An earlier round is still active after AUX, CONF and even step 7.
    for round in 0..=2 {
        let msg = Init { round, bit: true };
        for i in 1..=4 {
            let step = deliver(&mut run, i, msg);
            assert!(step.changed);
            assert_eq!(step.sent, if i == 2 { vec![msg] } else { vec![] });
            assert!(!deliver(&mut run, i, msg).changed);
            assert_eq!(
                run.values(round),
                Some(if i == 4 { BitSet::Both } else { BitSet::Zero })
            );
        }
        assert_eq!(run.awaiting_coin(), Some(2));
    }
    assert!(run.decisions().iter().all(|d| d.coin && !d.est));
    // Step 5 saw {0}, step 6 sees both. The coin is the new estimate.
    let step = run.supply_coin(2, true).unwrap();
    assert_eq!(
        step.sent,
        [Init {
            round: 3,
            bit: true
        }]
    );
    assert_eq!(
        step.decision,
        Some(CoinDecision {
            round: 2,
            coin: true,
            est: true,
        })
    );
    assert_eq!(run.finish(six().ids[0]), None);
    for msg in votes(u32::MAX, false) {
        assert_eq!(run.receive(six().ids[1], msg), Err(Error::InvalidRound));
    }
}

#[test]
fn cob_8_binary_conf_once_mixed_support_and_self_delivery() {
    let mut run = BinaryRun::new(uniform(0));
    run.input(true).unwrap();
    let round = 0;
    for i in 1..=4 {
        deliver(&mut run, i, Init { round, bit: true });
        deliver(&mut run, i, Aux { round, bit: i < 3 });
        deliver(
            &mut run,
            i,
            Conf {
                round,
                set: if i == 4 {
                    BitSet::Both
                } else {
                    BitSet::singleton(i == 2)
                },
            },
        );
    }
    assert_eq!(run.values(0), Some(BitSet::One));
    assert_eq!(run.awaiting_coin(), None);
    for i in 1..=3 {
        deliver(&mut run, i, Init { round, bit: false });
        assert_eq!(run.awaiting_coin(), None);
    }
    assert_eq!(
        deliver(&mut run, 4, Init { round, bit: false }).sent,
        [Conf {
            round,
            set: BitSet::Both
        }]
    );
    assert_eq!(run.awaiting_coin(), Some(0));
    assert_eq!(
        run.supply_coin(0, false).unwrap().sent,
        [Init {
            round: 1,
            bit: false
        }]
    );

    let me = six().ids[0];
    let mut single = BinaryRun::new(view(me, vec![subset(&[me], 0, 1)]));
    assert_eq!(single.input(true).unwrap().sent, votes(0, true));
    assert_eq!(single.awaiting_coin(), Some(0));
    assert_eq!(
        single.supply_coin(0, true).unwrap().sent,
        [Finish { bit: true }]
    );
    assert_eq!(single.output(), Some(true));
    assert_eq!(single.awaiting_coin(), None);
    assert_eq!(single.supply_coin(0, true), Err(Error::UnexpectedCoin));
}

#[test]
fn cob_6_cob_19_binary_output_strong_finish_once_before_input_and_across_runs() {
    let mut n = engine(0);
    let next = BinaryRunKey {
        slot: KEY.slot + 1,
        ..KEY
    };
    let later = BinaryRunKey {
        cob10_round: 8,
        ..KEY
    };
    assert_eq!(
        n.input(BinaryRunKey { slot: 0, ..KEY }, true),
        Err(Error::WrongSlot)
    );
    n.input(KEY, false).unwrap();
    for (key, bit) in [(KEY, true), (later, false), (next, true)] {
        let first = signed(5, key, Finish { bit: !bit });
        assert!(n.receive(&first).unwrap().is_empty());
        let before = n.stored_messages().len();
        assert!(n
            .receive(&signed(5, key, Finish { bit }))
            .unwrap()
            .is_empty());
        assert_eq!(n.stored_messages().len(), before);
        assert_eq!(n.run(key).unwrap().finish(six().ids[5]), Some(!bit));
    }
    for i in 1..=4 {
        for (key, bit) in [(KEY, true), (later, false), (next, true)] {
            let sent = n.receive(&signed(i, key, Finish { bit })).unwrap();
            if i == 2 {
                assert_eq!(codes(&sent), [12]);
                assert_eq!(
                    read(0, &sent[0].frame).body,
                    Finish { bit }.into_body(key.cob10_round)
                );
            } else {
                assert!(sent.is_empty());
            }
            assert_eq!(n.output(key), (i == 4).then_some(bit));
            assert_eq!(n.awaiting_coin(key), None);
        }
    }
    for key in [later, next] {
        assert_eq!(n.run(key).unwrap().current_round(), None);
        assert!(n.input(key, false).unwrap().is_empty());
    }
    assert_eq!(n.run(KEY).unwrap().current_round(), Some(0));
    let (restored, missing) = BinaryEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        n.stored_messages(),
        n.stored_inputs(),
        n.stored_coins(),
    )
    .unwrap();
    assert!(missing.is_empty());
    for key in [KEY, later, next] {
        assert_eq!(restored.run(key), n.run(key));
    }
}

#[test]
fn cob_8_step_5_requires_our_conf_even_with_a_peer_quorum() {
    let mut run = BinaryRun::new(uniform(0));
    run.input(false).unwrap();
    let [init, _, conf] = votes(0, false);
    for i in 1..=5 {
        deliver(&mut run, i, init);
        assert!(deliver(&mut run, i, conf).sent.is_empty());
    }
    assert_eq!(run.values(0), Some(BitSet::Zero));
    assert_eq!(run.awaiting_coin(), None);
    assert_eq!(run.supply_coin(0, false), Err(Error::UnexpectedCoin));
}

#[test]
fn cob_8_self_deliveries_cannot_consume_any_local_vote() {
    let mut run = BinaryRun::new(uniform(0));
    let before = run.clone();
    for msg in votes(0, true).into_iter().chain([Finish { bit: true }]) {
        assert_eq!(deliver(&mut run, 0, msg), Transition::default());
    }
    assert_eq!(run, before);
    assert_eq!(run.input(false).unwrap().sent, [votes(0, false)[0]]);
    for i in 1..=4 {
        for msg in votes(0, false) {
            deliver(&mut run, i, msg);
        }
    }
    assert_eq!(
        run.supply_coin(0, false).unwrap().sent[0],
        Finish { bit: false }
    );
}

#[test]
fn cob_8_output_freezes_rounds_and_preserves_the_original_input() {
    let mut run = BinaryRun::new(uniform(0));
    let mut n = engine(0);
    run.input(false).unwrap();
    n.input(KEY, false).unwrap();
    for i in 1..=4 {
        let msg = Finish { bit: false };
        deliver(&mut run, i, msg);
        n.receive(&signed(i, KEY, msg)).unwrap();
    }
    assert_eq!(run.output(), Some(false));
    let before = run.clone();
    let stored = n.stored_messages().to_vec();
    for msg in votes(0, true)
        .into_iter()
        .chain(votes(1, false))
        .chain([Finish { bit: true }])
    {
        assert_eq!(deliver(&mut run, 5, msg), Transition::default());
        assert!(n.receive(&signed(5, KEY, msg)).unwrap().is_empty());
    }
    assert_eq!(run.input(true), Err(Error::ConflictingInput));
    assert_eq!(n.input(KEY, true), Err(Error::ConflictingInput));
    assert_eq!(run.input(false).unwrap(), Transition::default());
    assert_eq!(run, before);
    assert_eq!(n.run(KEY), Some(&before));
    assert_eq!(n.stored_messages(), stored);
    assert_eq!(n.stored_inputs(), &BTreeMap::from([(KEY, false)]));
}

#[test]
fn cob_8_mixed_subset_thresholds_apply_to_each_step() {
    let ids = &six().ids;
    let mut run = BinaryRun::new(view(
        ids[0],
        vec![subset(ids, 1, 5), subset(&ids[..4], 1, 3)],
    ));
    run.input(true).unwrap();
    let [init, aux, conf] = votes(0, true);
    // Owner and two peers satisfy the smaller subset only.
    for i in 1..=3 {
        for msg in [init, aux, conf] {
            assert!(deliver(&mut run, i, msg).sent.is_empty());
        }
    }
    assert_eq!(run.values(0), None);
    assert_eq!(deliver(&mut run, 4, init).sent, [aux]);
    assert_eq!(deliver(&mut run, 4, aux).sent, [conf]);
    assert_eq!(run.awaiting_coin(), None);
    deliver(&mut run, 4, conf);
    assert_eq!(run.awaiting_coin(), Some(0));
    for i in 1..=4 {
        deliver(&mut run, i, Finish { bit: true });
        assert_eq!(run.output(), (i == 4).then_some(true));
    }
}

#[test]
fn cob_6_future_round_both_bits_replay_in_arrival_order_on_entry() {
    for first in [true, false] {
        let mut run = BinaryRun::new(uniform(0));
        run.input(false).unwrap();
        for bit in [first, !first] {
            for i in 1..=4 {
                let step = deliver(&mut run, i, Init { round: 1, bit });
                assert!(step.changed && step.sent.is_empty());
            }
        }
        for i in 1..=4 {
            for msg in votes(0, false) {
                deliver(&mut run, i, msg);
            }
        }
        assert_eq!(run.values(1), None);
        let step = run.supply_coin(0, true).unwrap();
        assert_eq!(
            step.sent[0],
            Init {
                round: 1,
                bit: false
            }
        );
        assert_eq!(run.values(1), Some(BitSet::Both));
        assert_eq!(
            step.sent
                .iter()
                .filter(|m| matches!(m, Aux { .. }))
                .copied()
                .collect::<Vec<_>>(),
            [Aux {
                round: 1,
                bit: first
            }]
        );
    }
}

#[test]
fn appendix_a_cob_8_checks_every_chain_field_before_counting() {
    let mut n = engine(0);
    let mut wrong_genesis = chain();
    wrong_genesis.genesis_hash[0] ^= 1;
    let mut wrong_version = chain();
    wrong_version.protocol_version += 1;
    let wrong_id = Chain::new(
        "another-chain",
        chain().genesis_hash,
        chain().protocol_version,
    )
    .unwrap();
    for chain in [wrong_id, wrong_genesis, wrong_version] {
        let msg = Message {
            chain,
            sender: six().ids[1],
            slot: KEY.slot,
            body: votes(0, true)[0].into_body(KEY.cob10_round),
        };
        let frame = msg.encode(Some(&six().keys[1])).unwrap();
        assert_eq!(n.receive(&frame), Err(Error::WrongChain));
        assert!(n.run(KEY).is_none());
        assert!(n.stored_messages().is_empty());
    }
}

#[test]
fn appendix_a_cob_20_trust_then_key_then_signature_before_storage() {
    let ids = &six().ids;
    let v = view(ids[0], vec![subset(&ids[..4], 1, 3)]);
    let mut partial = BinaryEngine::new(v, &six().keys[0], &six().public[1..2]).unwrap();
    for i in [0, 4, 5] {
        let mut bad = signed(i, KEY, Finish { bit: true });
        *bad.last_mut().unwrap() ^= 1;
        assert!(partial.receive(&bad).unwrap().is_empty());
    }
    assert!(matches!(
        BinaryEngine::new(uniform(0), &six().keys[1], &[]),
        Err(Error::WrongSigner)
    ));
    let msg = Finish { bit: true };
    let unknown = signed(2, KEY, msg);
    assert_eq!(partial.receive(&unknown), Err(Error::WrongSigner));
    let good = signed(1, KEY, msg);
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(matches!(partial.receive(&bad), Err(Error::Signature(_))));
    assert!(partial.stored_messages().is_empty());
    assert!(partial.run(KEY).is_none());
    assert!(partial.receive(&good).unwrap().is_empty());
    assert!(partial.receive(&signed(1, KEY, msg)).unwrap().is_empty());
    assert_eq!(partial.stored_messages(), [good]);
    assert!(matches!(partial.receive(&bad), Err(Error::Signature(_))));
    assert_eq!(partial.stored_messages().len(), 1);
}

fn scramble<T>(items: &mut [T], seed: u64) {
    let mut schedule = Schedule(seed);
    for i in (1..items.len()).rev() {
        items.swap(i, schedule.next() % (i + 1));
    }
}

fn restart(
    i: usize,
    view: &TrustView,
    node: &BinaryEngine<'_>,
    seed: u64,
) -> BinaryEngine<'static> {
    let mut frames = node.stored_messages().to_vec();
    scramble(&mut frames, seed);
    let mut coins = node.stored_coins().to_vec();
    coins.reverse();
    let (restored, due) = BinaryEngine::from_stored_messages(
        view.clone(),
        &six().keys[i],
        &six().public,
        &frames,
        node.stored_inputs(),
        &coins,
    )
    .unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), frames);
    assert_eq!(restored.stored_inputs(), node.stored_inputs());
    assert_eq!(restored.stored_coins(), coins);
    assert_eq!(restored.output(KEY), node.output(KEY));
    assert_eq!(restored.awaiting_coin(KEY), node.awaiting_coin(KEY));
    assert_eq!(
        restored.run(KEY).unwrap().decisions(),
        node.run(KEY).unwrap().decisions()
    );
    restored
}

#[test]
fn cob_5_cob_8_example_lean_binary_finish_same_atomic_signed_sends() {
    let mut nodes: Vec<_> = (0..HONEST).map(engine).collect();
    // Example.lies, followed by the opposite delivery from 5 for each kind.
    // The two INITs are legal. Only the first AUX, CONF and FINISH count.
    for (i, n) in nodes.iter_mut().enumerate().take(2) {
        for bit in [i == 1, i == 0] {
            for msg in [
                Init { round: 0, bit },
                Aux { round: 0, bit },
                Conf {
                    round: 0,
                    set: if bit { BitSet::Both } else { BitSet::Zero },
                },
                Finish { bit },
            ] {
                assert!(n.receive(&signed(LIAR, KEY, msg)).unwrap().is_empty());
            }
        }
        assert_eq!(n.stored_messages().len(), 5);
    }
    // All five honest validators take each Example.steps action before
    // delivering that action to the others. Each has its own signing key.
    let mut batch: Vec<_> = nodes
        .iter_mut()
        .map(|n| n.input(KEY, true).unwrap())
        .collect();
    for msg in votes(0, true) {
        let mut next = vec![Vec::new(); HONEST];
        for (i, out) in batch.iter().enumerate() {
            assert_eq!(out.len(), 1);
            assert_eq!(read(i, &out[0].frame).body, msg.into_body(0));
            for (j, n) in nodes.iter_mut().enumerate() {
                if i != j {
                    next[j].extend(n.receive(&out[0].frame).unwrap());
                }
            }
        }
        batch = next;
    }
    assert!(batch.iter().all(Vec::is_empty));
    for (i, n) in nodes.iter_mut().enumerate() {
        assert_eq!(n.awaiting_coin(KEY), Some(0));
        let start = n.stored_messages().len();
        let out = n.supply_coin(KEY, 0, true).unwrap();
        assert_eq!(codes(&out), [12, 10]);
        assert_eq!(
            n.stored_coins(),
            &[(
                KEY,
                CoinDecision {
                    round: 0,
                    coin: true,
                    est: true
                }
            )]
        );
        assert_eq!(
            &n.stored_messages()[start..],
            &[out[0].frame.clone(), out[1].frame.clone()]
        );
        let restored = restart(i, &uniform(i), n, i as u64);
        assert_eq!(restored.run(KEY), n.run(KEY));
        assert_eq!(
            read(i, &out[0].frame).body,
            Finish { bit: true }.into_body(0)
        );
        assert_eq!(
            read(i, &out[1].frame).body,
            Init {
                round: 1,
                bit: true
            }
            .into_body(0)
        );
        batch[i] = out;
    }
    for (i, n) in nodes.iter_mut().enumerate() {
        for (j, out) in batch.iter().enumerate() {
            if i != j {
                assert!(n.receive(&out[0].frame).unwrap().is_empty());
            }
        }
        assert_eq!(n.output(KEY), Some(true));
        assert_eq!(n.run(KEY).unwrap().finish(six().ids[i]), Some(true));
        assert_eq!(n.awaiting_coin(KEY), None);
        let restored = restart(i, &uniform(i), n, i as u64);
        assert_eq!(restored.run(KEY), n.run(KEY));
    }
}

fn ready_engine() -> BinaryEngine<'static> {
    let mut n = BinaryEngine::new(uniform(0), &six().keys[0], &six().public[1..5]).unwrap();
    n.input(KEY, false).unwrap();
    for i in 1..=4 {
        for msg in votes(0, false) {
            n.receive(&signed(i, KEY, msg)).unwrap();
        }
    }
    assert_eq!(n.awaiting_coin(KEY), Some(0));
    n
}

#[test]
fn cob_5_cob_8_failed_signing_cannot_commit_a_coin_or_its_sends() {
    let n = ready_engine();
    // The public part matches the owner and can verify the store. The
    // unrelated test signing key cannot produce a valid new FINISH.
    let mut mismatched = signature::keygen_from_seed(MlDsa87, &[42; 32]).unwrap();
    mismatched.public_key.clone_from(&six().keys[0].public_key);
    let (mut restored, due) = BinaryEngine::from_stored_messages(
        uniform(0),
        &mismatched,
        &six().public,
        n.stored_messages(),
        n.stored_inputs(),
        &[],
    )
    .unwrap();
    assert!(due.is_empty());
    assert!(matches!(
        restored.supply_coin(KEY, 0, false),
        Err(Error::Signature(_))
    ));
    assert_eq!(restored.run(KEY), n.run(KEY));
    assert!(restored.stored_coins().is_empty());
    assert_eq!(restored.stored_inputs(), n.stored_inputs());
    assert_eq!(restored.stored_messages(), n.stored_messages());
}

#[test]
fn cob_5_cob_8_asymmetric_restart_after_multiple_coins_and_before_next_coin() {
    let v = &views(true)[0];
    let mut n = BinaryEngine::new(v.clone(), &six().keys[0], &six().public).unwrap();
    n.input(KEY, false).unwrap();
    for round in 0..=2 {
        for i in 1..=3 {
            for msg in votes(round, false) {
                n.receive(&signed(i, KEY, msg)).unwrap();
            }
        }
        assert_eq!(n.awaiting_coin(KEY), Some(round));
        if round < 2 {
            assert_eq!(codes(&n.supply_coin(KEY, round, true).unwrap()), [10]);
        }
    }
    let mut restored = restart(0, v, &n, 927);
    assert_eq!(restored.run(KEY), n.run(KEY));
    assert_eq!(restored.run(KEY).unwrap().current_round(), Some(2));
    assert_eq!(
        codes(&restored.supply_coin(KEY, 2, false).unwrap()),
        [12, 10]
    );
    let again = restart(0, v, &restored, 928);
    assert_eq!(again.run(KEY), restored.run(KEY));
}

#[test]
fn cob_5_cob_8_unordered_restart_keeps_aux_conf_and_est_after_values_grow() {
    let mut n = ready_engine();
    let d = CoinDecision {
        round: 0,
        coin: true,
        est: false,
    };
    let out = n.supply_coin(KEY, 0, true).unwrap();
    assert_eq!(n.stored_coins(), [(KEY, d)]);
    assert_eq!(codes(&out), [10]);
    assert_eq!(
        read(0, &out[0].frame).body,
        Init {
            round: 1,
            bit: false
        }
        .into_body(0)
    );

    // Interrupt step 7. Only the missing INIT is due.
    let frames = n.stored_messages();
    let (resumed, due) = BinaryEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        &frames[..frames.len() - 1],
        n.stored_inputs(),
        n.stored_coins(),
    )
    .unwrap();
    assert_eq!(resumed.run(KEY), n.run(KEY));
    assert_eq!(due.len(), 1);
    assert_eq!(read(0, &due[0].frame), read(0, &out[0].frame));
    assert_eq!(resumed.stored_messages().last(), Some(&due[0].frame));

    // All late INIT(0, 1) frames load before any INIT(0, 0). The original
    // AUX and CONF are still the owner's once-only votes.
    for i in 1..=4 {
        n.receive(&signed(
            i,
            KEY,
            Init {
                round: 0,
                bit: true,
            },
        ))
        .unwrap();
    }
    let mut frames = n.stored_messages().to_vec();
    frames.reverse();
    let (mut restored, due) = BinaryEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        &frames,
        n.stored_inputs(),
        n.stored_coins(),
    )
    .unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), frames);
    assert_eq!(restored.run(KEY), n.run(KEY));
    let run = restored.run(KEY).unwrap();
    assert_eq!(run.current_round(), Some(1));
    assert_eq!(run.values(0), Some(BitSet::Both));
    assert_eq!(run.decisions(), &[d]);
    assert_eq!(run.finish(six().ids[0]), None);
    let messages: Vec<_> = frames
        .iter()
        .map(|frame| {
            let msg = ParsedFrame::parse(frame, &|_| false).unwrap().message;
            let (_, vote) = BinaryMessage::from_body(&msg.body).unwrap();
            (msg.sender, vote)
        })
        .collect();
    for msg in votes(0, false) {
        assert!(messages.contains(&(six().ids[0], msg)));
    }
    let (pure, due) =
        BinaryRun::from_stored_messages(uniform(0), &messages, Some(false), &[d]).unwrap();
    assert_eq!(pure, *run);
    assert!(due.is_empty());
    assert_eq!(
        restored.supply_coin(KEY, 0, false),
        Err(Error::UnexpectedCoin)
    );

    // Both bits are confirmed now, but the saved INIT(1, 0) rules out est=1.
    let bad = CoinDecision { est: true, ..d };
    assert!(matches!(
        BinaryEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &frames,
            n.stored_inputs(),
            &[(KEY, bad)],
        ),
        Err(Error::InconsistentLog)
    ));
}

#[test]
fn cob_5_cob_8_restart_expanded_keys_hedged_signatures_and_verbatim_finish() {
    let mut n = ready_engine();
    let out = n.supply_coin(KEY, 0, false).unwrap();
    assert_eq!(codes(&out), [12, 10]);
    let original = &out[0].frame;
    let another = signed(0, KEY, Finish { bit: false });
    assert_ne!(original, &another);
    assert_eq!(read(0, original), read(0, &another));
    let mut frames = n.stored_messages().to_vec();
    scramble(&mut frames, 927);
    let restore = |frames: &[Vec<u8>]| {
        BinaryEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            frames,
            n.stored_inputs(),
            n.stored_coins(),
        )
    };
    let mut duplicates = frames.clone();
    duplicates.push(another);
    duplicates.push(signed(1, KEY, votes(0, false)[0]));
    let (mut restored, due) = restore(&duplicates).unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), frames);
    assert_eq!(restored.run(KEY), n.run(KEY));
    for i in 1..=2 {
        assert!(restored
            .receive(&signed(i, KEY, Finish { bit: true }))
            .unwrap()
            .is_empty());
    }
    assert_eq!(restored.run(KEY).unwrap().finish(six().ids[0]), Some(false));
    // Even a duplicate must verify, including one claiming to be ours.
    for i in [0, 1] {
        let mut forged = signed(i, KEY, votes(0, false)[0]);
        *forged.last_mut().unwrap() ^= 1;
        frames.push(forged);
        assert!(matches!(restore(&frames), Err(Error::Signature(_))));
        frames.pop();
    }
    frames.push(signed(0, KEY, Finish { bit: true }));
    assert!(matches!(restore(&frames), Err(Error::InconsistentLog)));
}

#[test]
fn cob_5_cob_8_restart_accepts_missing_peers_and_checks_own_votes_and_coins() {
    let mut n = ready_engine();
    let before = n.stored_messages().to_vec();
    n.supply_coin(KEY, 0, true).unwrap();
    let d = n.stored_coins()[0].1;
    let restore = |frames: &[Vec<u8>], coins: &[(BinaryRunKey, CoinDecision)]| {
        BinaryEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            frames,
            n.stored_inputs(),
            coins,
        )
    };
    let reject = |frames: &[Vec<u8>], coins: &[(BinaryRunKey, CoinDecision)]| {
        assert!(matches!(
            restore(frames, coins),
            Err(Error::InconsistentLog)
        ));
    };
    // Peer INITs cannot tell us whether both bits were confirmed at step 6.
    for matching in [
        CoinDecision { est: true, ..d },
        CoinDecision { coin: false, ..d },
    ] {
        let (restored, due) = restore(&before, &[(KEY, matching)]).unwrap();
        assert_eq!(restored.run(KEY).unwrap().decisions(), &[matching]);
        assert_eq!(codes(&due), [10]);
    }
    reject(
        &before,
        &[(
            KEY,
            CoinDecision {
                est: true,
                coin: false,
                ..d
            },
        )],
    );
    for round in [1, u32::MAX] {
        reject(&before, &[(KEY, CoinDecision { round, ..d })]);
    }
    reject(&before, &[(KEY, d), (KEY, d)]);
    reject(&before, &[(KEY, d), (KEY, CoinDecision { round: 2, ..d })]);
    for extra in [
        vec![Init {
            round: 1,
            bit: true,
        }],
        vec![Init {
            round: 2,
            bit: false,
        }],
        vec![Finish { bit: true }, Finish { bit: false }],
    ] {
        let mut bad = before.clone();
        bad.extend(extra.into_iter().map(|m| signed(0, KEY, m)));
        reject(&bad, n.stored_coins());
    }
    for i in [0, 1] {
        let mut missing = before.clone();
        missing.retain(|frame| {
            let m = ParsedFrame::parse(frame, &|_| false).unwrap().message;
            m.sender != six().ids[i] || m.body != votes(0, false)[2].into_body(0)
        });
        if i == 0 {
            // Five peer CONF votes still cannot replace our own.
            missing.push(signed(5, KEY, votes(0, false)[2]));
            reject(&missing, n.stored_coins());
        } else {
            let (restored, due) = restore(&missing, n.stored_coins()).unwrap();
            assert_eq!(restored.run(KEY).unwrap().decisions(), &[d]);
            assert_eq!(codes(&due), [10]);
        }
    }
}

#[test]
fn cob_5_binary_restart_finish_relay_precedes_next_round_entry() {
    let ids = &six().ids;
    let d = CoinDecision {
        round: 0,
        coin: false,
        est: true,
    };
    let mut mail: Vec<_> = votes(0, true).map(|m| (ids[0], m)).into();
    mail.extend(ids[1..=4].iter().map(|&id| (id, Finish { bit: true })));
    let restore = |mail: &[_]| BinaryRun::from_stored_messages(uniform(0), mail, Some(true), &[d]);
    let (run, due) = restore(&mail).unwrap();
    assert_eq!(due, [Finish { bit: true }]);
    assert_eq!(run.output(), Some(true));
    assert_eq!(run.current_round(), Some(0));
    mail.push((ids[0], due[0]));
    assert_eq!(restore(&mail).unwrap(), (run, vec![]));
    // Even a complete proof cannot excuse an own CONF without its AUX.
    mail.push((ids[0], votes(1, true)[2]));
    assert_eq!(restore(&mail).err(), Some(Error::InconsistentLog));
}

#[test]
fn cob_5_cob_8_terminal_coin_restart_does_not_enter_another_round() {
    let me = six().ids[0];
    let v = view(me, vec![subset(&[me], 0, 1)]);
    let mut n = BinaryEngine::new(v.clone(), &six().keys[0], &[]).unwrap();
    assert_eq!(codes(&n.input(KEY, true).unwrap()), [10, 11, 13]);
    assert_eq!(codes(&n.supply_coin(KEY, 0, true).unwrap()), [12]);
    assert_eq!(n.output(KEY), Some(true));
    let restored = restart(0, &v, &n, 0);
    assert_eq!(restored.run(KEY), n.run(KEY));
    assert_eq!(restored.run(KEY).unwrap().current_round(), Some(0));
}

#[test]
fn cob_5_cob_8_restart_rejects_untrusted_unknown_and_non_binary_frames() {
    let ids = &six().ids;
    let v = view(ids[0], vec![subset(&ids[..4], 1, 3)]);
    let restore = |frame| {
        BinaryEngine::from_stored_messages(
            v.clone(),
            &six().keys[0],
            &six().public[1..2],
            &[frame],
            &BTreeMap::new(),
            &[],
        )
    };
    let msg = Finish { bit: false };
    assert!(matches!(
        restore(signed(5, KEY, msg)),
        Err(Error::InconsistentLog)
    ));
    assert!(matches!(
        restore(signed(2, KEY, msg)),
        Err(Error::WrongSigner)
    ));
    let unrelated = frame(
        1,
        0,
        MessageBody::GetAmendment(super::wire::Digest([0; 48])),
    );
    assert!(matches!(
        restore(unrelated),
        Err(Error::UnsupportedType(22))
    ));
}

#[test]
fn cob_5_cob_8_restart_only_weak_support_can_add_a_finish_after_a_coin() {
    let mut n = ready_engine();
    // Both are confirmed before the coin. Step 6 sends no FINISH.
    for i in 1..=4 {
        n.receive(&signed(
            i,
            KEY,
            Init {
                round: 0,
                bit: true,
            },
        ))
        .unwrap();
    }
    assert_eq!(codes(&n.supply_coin(KEY, 0, false).unwrap()), [10]);
    let restored = restart(0, &uniform(0), &n, 7);
    assert_eq!(restored.run(KEY), n.run(KEY));
    let mut frames = n.stored_messages().to_vec();
    for i in 1..=2 {
        frames.push(signed(i, KEY, Finish { bit: true }));
    }
    let (recovered, due) = BinaryEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        &frames,
        n.stored_inputs(),
        n.stored_coins(),
    )
    .unwrap();
    assert_eq!(codes(&due), [12]);
    assert_eq!(
        read(0, &due[0].frame).body,
        Finish { bit: true }.into_body(0)
    );
    assert_eq!(recovered.run(KEY).unwrap().finish(six().ids[0]), Some(true));
    restart(0, &uniform(0), &recovered, 8);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coins {
    Constant(bool),
    Opposite,
    Alternating,
    Independent,
    Shared,
}

impl Coins {
    fn bits(self, rng: &mut Schedule, round: usize) -> [bool; HONEST] {
        // Separate from delivery order. Draw once per round for Shared,
        // independently for each validator for Independent.
        let common = rng.next() & 1 != 0;
        std::array::from_fn(|i| match self {
            Self::Constant(bit) => bit,
            Self::Opposite => i.is_multiple_of(2),
            Self::Alternating => (round + i).is_multiple_of(2),
            Self::Independent => rng.next() & 1 != 0,
            Self::Shared => common,
        })
    }
}

fn views(asymmetric: bool) -> Vec<TrustView> {
    let ids = &six().ids;
    let result: Vec<_> = (0..6)
        .map(|i| {
            if !asymmetric {
                return uniform(i);
            }
            // All six share a fully linked subset. The second subset and
            // therefore the trusted list differ on the two sides.
            let common = subset(&[ids[0], ids[1], ids[2], ids[5]], 1, 3);
            let extra = if i < 3 {
                [ids[0], ids[2], ids[3], ids[5]]
            } else {
                [ids[1], ids[3], ids[4], ids[5]]
            };
            view(ids[i], vec![common, subset(&extra, 1, 3)])
        })
        .collect();
    let honest = ids[..HONEST].iter().copied().collect();
    let graph = TrustGraph::new(result.clone(), [ids[LIAR]].into(), honest).unwrap();
    assert!(graph.is_strongly_connected(ids[0]));
    assert_eq!(
        graph.unblocked_validators(),
        ids[..HONEST].iter().copied().collect()
    );
    result
}

#[derive(Clone)]
enum Event {
    Input(bool),
    Delivery(usize, BinaryMessage, Option<Arc<[u8]>>),
    Coin(u32),
}

type Queue = Vec<(usize, Event)>;

fn enqueue(queue: &mut Queue, from: usize, msg: BinaryMessage, frame: Option<Vec<u8>>) {
    let event = Event::Delivery(from, msg, frame.map(Arc::from));
    for to in 0..HONEST {
        if from != to {
            queue.push((to, event.clone()));
        }
    }
}

#[derive(Clone, Copy)]
enum Liar {
    Silent,
    Equivocate,
    EquivocateBoth,
}

fn liar_votes(queue: &mut Queue, round: u32, wire: bool, liar: Liar) {
    match liar {
        Liar::Silent => return,
        Liar::Equivocate => {}
        Liar::EquivocateBoth => {
            let msg = Conf {
                round,
                set: BitSet::Both,
            };
            enqueue(queue, LIAR, msg, wire.then(|| signed(LIAR, KEY, msg)));
        }
    }
    for bit in [false, true] {
        for msg in votes(round, bit)
            .into_iter()
            .chain((round == 0).then_some(Finish { bit }))
        {
            enqueue(queue, LIAR, msg, wire.then(|| signed(LIAR, KEY, msg)));
        }
    }
}

// Run the same schedule on pure runs and (when requested) signed engines.
// Deliveries are independently shuffled for every recipient. A ready coin
// joins the queue, so more INITs can arrive while a validator is waiting.
fn simulate(
    views: &[TrustView],
    seed: u64,
    inputs: [bool; HONEST],
    coins: Coins,
    wire: bool,
) -> Option<bool> {
    let mut order = Schedule(seed ^ 0xc0ba17);
    // No termination claim under differing or fixed adversarial coins.
    let bound = if coins == Coins::Shared { 40 } else { 10 };
    let mut rng = Schedule(seed ^ 0xabc925);
    let bits: Vec<_> = (0..bound).map(|r| coins.bits(&mut rng, r)).collect();
    let mut nodes: Vec<_> = views[..HONEST]
        .iter()
        .cloned()
        .map(BinaryRun::new)
        .collect();
    let mut engines = wire.then(|| {
        views[..HONEST]
            .iter()
            .enumerate()
            .map(|(i, v)| BinaryEngine::new(v.clone(), &six().keys[i], &six().public).unwrap())
            .collect::<Vec<_>>()
    });
    let mut queue = Queue::new();
    let mut delayed = None;
    for (i, bit) in inputs.into_iter().enumerate() {
        if i == 4 && seed.is_multiple_of(3) {
            delayed = Some((i, Event::Input(bit)));
        } else {
            queue.push((i, Event::Input(bit)));
        }
    }
    let mut liar_round = 0;
    let liar = match (seed / 2) % 3 {
        0 => Liar::Silent,
        1 => Liar::Equivocate,
        _ => Liar::EquivocateBoth,
    };
    liar_votes(&mut queue, liar_round, wire, liar);
    let mut steps = 0;
    let mut result = None;
    let mut finishes = [None; HONEST];
    let mut entered = [None; HONEST];
    while !queue.is_empty() || delayed.is_some() {
        if queue.is_empty() || steps >= 60 {
            queue.extend(delayed.take());
        }
        steps += 1;
        let (to, event) = order.pop(&mut queue).unwrap();
        let node = &mut nodes[to];
        let engine = engines.as_mut().map(|e| &mut e[to]);
        let before = node.awaiting_coin();
        let (step, sends) = match event {
            Event::Input(bit) => {
                if node.output().is_none() {
                    entered[to] = Some(bit);
                }
                (
                    node.input(bit).unwrap(),
                    engine.map(|e| e.input(KEY, bit).unwrap()),
                )
            }
            Event::Delivery(from, msg, bytes) => {
                let finished = node.output().map(|_| node.clone());
                let step = deliver(node, from, msg);
                if let Some(previous) = &finished {
                    let sender = six().ids[from];
                    let matches = matches!(msg, Finish { bit } if Some(bit) == previous.output());
                    let new_proof =
                        matches && views[to].trusts(sender) && previous.finish(sender).is_none();
                    assert_eq!(
                        step,
                        Transition {
                            changed: new_proof,
                            ..Transition::default()
                        }
                    );
                    if new_proof {
                        assert_eq!(node.finish(sender), previous.output());
                        assert_eq!(node.output(), previous.output());
                        assert_eq!(node.current_round(), previous.current_round());
                        assert_eq!(node.decisions(), previous.decisions());
                    } else {
                        assert_eq!(node, previous);
                    }
                }
                let sends = engine.map(|e| {
                    let count = e.stored_messages().len();
                    let sent = e.receive(bytes.as_deref().unwrap()).unwrap();
                    if finished.is_some() {
                        assert!(sent.is_empty());
                        assert_eq!(e.stored_messages().len(), count + usize::from(step.changed));
                        assert_eq!(e.run(KEY), Some(&*node));
                    }
                    sent
                });
                (step, sends)
            }
            Event::Coin(round) => {
                if node.output().is_some() {
                    // FINISH may have overtaken this queued coin.
                    continue;
                }
                assert_eq!(before, Some(round));
                let bit = bits[round as usize][to];
                (
                    node.supply_coin(round, bit).unwrap(),
                    engine.map(|e| e.supply_coin(KEY, round, bit).unwrap()),
                )
            }
        };
        if let Some(ref mut engines) = engines {
            // Crash after a second coin and continue with shuffled signed
            // messages and reversed coin records in the actual local view.
            if step.decision.is_some_and(|d| d.round == 1) {
                engines[to] = restart(to, &views[to], &engines[to], seed);
                assert_eq!(engines[to].run(KEY), Some(&*node));
            }
            assert_eq!(engines[to].awaiting_coin(KEY), node.awaiting_coin());
            assert_eq!(engines[to].output(KEY), node.output());
            assert_eq!(sends.as_ref().unwrap().len(), step.sent.len());
        }
        if let Some(v) = node.output() {
            assert!(
                entered.contains(&Some(v)),
                "Binary.validity, {seed}, {coins:?}"
            );
            assert_eq!(
                *result.get_or_insert(v),
                v,
                "Binary.consistency, {seed}, {coins:?}"
            );
        }
        if let Some(round) = node.awaiting_coin() {
            if before != Some(round) && (round as usize) < bound {
                queue.push((to, Event::Coin(round)));
            }
        }
        let mut frames = sends.unwrap_or_default().into_iter();
        for msg in step.sent {
            if let Finish { bit } = msg {
                assert!(finishes[to].replace(bit).is_none(), "Binary.finish_once");
            }
            if let Init { round, .. } = msg {
                if round > liar_round {
                    liar_round = round;
                    liar_votes(&mut queue, round, wire, liar);
                }
            }
            let frame = frames.next().map(|out| {
                assert_eq!(out.recipient, None);
                let parsed = ParsedFrame::parse(&out.frame, &|_| false).unwrap();
                assert_eq!(parsed.message.body, msg.into_body(KEY.cob10_round));
                assert_eq!(parsed.message.sender, six().ids[to]);
                assert_eq!(parsed.message.slot, KEY.slot);
                out.frame
            });
            enqueue(&mut queue, to, msg, frame);
        }
    }
    if coins == Coins::Shared {
        assert!(result.is_some(), "no decision, seed {seed}");
        assert_eq!(
            finishes, [result; HONEST],
            "Binary.finish_same, seed {seed}"
        );
        assert!(
            nodes.iter().all(|n| n.output() == result),
            "termination, seed {seed}"
        );
    }
    if let Some(engines) = engines {
        for (engine, node) in engines.iter().zip(&nodes) {
            assert_eq!(engine.run(KEY), Some(node));
        }
    }
    result
}

fn split(seed: u64) -> [bool; HONEST] {
    std::array::from_fn(|i| i < 2 + (seed % 2) as usize)
}

#[test]
fn cob_8_binary_consistency_validity_arbitrary_and_differing_coins() {
    for asymmetric in [false, true] {
        let views = views(asymmetric);
        let mut outcomes = [0; 2];
        let mut split_decisions = 0;
        for coins in [
            Coins::Opposite,
            Coins::Constant(false),
            Coins::Constant(true),
            Coins::Alternating,
            Coins::Independent,
        ] {
            for seed in 0..20 {
                for bit in [false, true] {
                    if let Some(v) = simulate(&views, seed, [bit; HONEST], coins, false) {
                        assert_eq!(v, bit, "Binary.validity, {seed}, {coins:?}");
                        outcomes[usize::from(v)] += 1;
                    }
                }
                if simulate(&views, seed, split(seed), coins, false).is_some() {
                    split_decisions += 1;
                }
            }
        }
        assert!(outcomes.into_iter().all(|n| n > 0) && split_decisions > 0);
    }
}

#[test]
fn cob_8_binary_consistency_finish_same_200_pure_shared_coin_schedules() {
    for asymmetric in [false, true] {
        let views = views(asymmetric);
        for seed in 0..200 {
            simulate(&views, seed, split(seed), Coins::Shared, false).unwrap();
        }
    }
}

#[test]
fn cob_8_binary_consistency_finish_same_24_signed_shared_coin_schedules() {
    for seed in 0..24 {
        let views = views(seed % 4 >= 2);
        simulate(&views, seed, split(seed), Coins::Shared, true).unwrap();
    }
}

#[test]
fn cob_8_step_5_rejects_wrong_bit_singleton_conf() {
    let ids = &six().ids;
    let mut run = BinaryRun::new(uniform(0));
    run.input(true).unwrap();
    for &id in &ids[1..=4] {
        run.receive(
            id,
            Init {
                round: 0,
                bit: true,
            },
        )
        .unwrap();
        run.receive(
            id,
            Aux {
                round: 0,
                bit: true,
            },
        )
        .unwrap();
    }
    // Own CONF({1}) is already sent; add 3 peer CONF({1}) (total 4 < q=5) plus
    // 1 liar CONF({0}) — wrong-bit singleton must not count toward step 5.
    for &id in &ids[1..=3] {
        run.receive(
            id,
            Conf {
                round: 0,
                set: BitSet::One,
            },
        )
        .unwrap();
    }
    run.receive(
        ids[LIAR],
        Conf {
            round: 0,
            set: BitSet::Zero,
        },
    )
    .unwrap();
    assert_eq!(run.awaiting_coin(), None);
    // Fifth matching CONF({1}) completes the quorum.
    run.receive(
        ids[4],
        Conf {
            round: 0,
            set: BitSet::One,
        },
    )
    .unwrap();
    assert_eq!(run.awaiting_coin(), Some(0));
}

#[test]
fn cob_8_step_6_never_sends_contradicting_finish_after_prior_finish() {
    let ids = &six().ids;
    let mut run = BinaryRun::new(uniform(0));
    run.input(true).unwrap();
    // Weak support for FINISH(0) causes owner to emit FINISH(0) while run stays open.
    for (k, &id) in ids[1..=2].iter().enumerate() {
        let step = run.receive(id, Finish { bit: false }).unwrap();
        if k == 1 {
            assert_eq!(step.sent, [Finish { bit: false }]);
        }
    }
    assert_eq!(run.output(), None);
    // Drive round 0 to step 5 with values == {1}, then supply coin == true.
    // Step 6 must NOT emit a contradicting FINISH(1).
    for &id in &ids[1..=4] {
        for msg in votes(0, true) {
            run.receive(id, msg).unwrap();
        }
    }
    assert_eq!(run.awaiting_coin(), Some(0));
    let step = run.supply_coin(0, true).unwrap();
    assert_eq!(
        step.sent,
        [Init {
            round: 1,
            bit: true
        }]
    );
    assert_eq!(run.output(), None);
    assert_eq!(run.current_round(), Some(1));
}

#[test]
fn cob_6_cob_8_continues_round_participation_after_own_finish_before_output() {
    let ids = &six().ids;
    let mut run = BinaryRun::new(uniform(0));
    run.input(true).unwrap();
    for &id in &ids[1..=4] {
        for msg in votes(0, true) {
            run.receive(id, msg).unwrap();
        }
    }
    let step = run.supply_coin(0, true).unwrap();
    assert_eq!(
        step.sent,
        [
            Finish { bit: true },
            Init {
                round: 1,
                bit: true
            }
        ]
    );
    assert_eq!(run.output(), None);
    // Even after sending own FINISH(1), round 1 must keep processing Init/Aux/Conf
    // and request the round 1 coin until strong support for FINISH ends the run.
    let mut sent = Vec::new();
    for &id in &ids[1..=4] {
        for msg in votes(1, true) {
            sent.extend(run.receive(id, msg).unwrap().sent);
        }
    }
    assert_eq!(
        sent,
        [
            Aux {
                round: 1,
                bit: true
            },
            Conf {
                round: 1,
                set: BitSet::One
            }
        ]
    );
    assert_eq!(run.awaiting_coin(), Some(1));
    assert_eq!(run.output(), None);
}

#[test]
fn cob_8_cob_19_recovery_emits_own_finish_even_with_peer_quorum_stored() {
    let ids = &six().ids;
    let stored: Vec<_> = (1..=5).map(|i| (ids[i], Finish { bit: true })).collect();
    let (run, due) = BinaryRun::from_stored_messages(uniform(0), &stored, None, &[]).unwrap();
    assert_eq!(run.output(), Some(true));
    assert_eq!(due, [Finish { bit: true }]);

    let frames: Vec<_> = (1..=5)
        .map(|i| signed(i, KEY, Finish { bit: true }))
        .collect();
    let (restored, out) = BinaryEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        &frames,
        &BTreeMap::new(),
        &[],
    )
    .unwrap();
    assert_eq!(restored.output(KEY), Some(true));
    assert_eq!(codes(&out), [12]);
    assert_eq!(
        read(0, &out[0].frame).body,
        Finish { bit: true }.into_body(KEY.cob10_round)
    );
}

#[test]
fn cob_6_cob_8_recovery_evaluates_past_round_weak_init_after_coin() {
    let ids = &six().ids;
    let mut stored = vec![
        (
            ids[0],
            Init {
                round: 0,
                bit: true,
            },
        ),
        (
            ids[0],
            Aux {
                round: 0,
                bit: true,
            },
        ),
        (
            ids[0],
            Conf {
                round: 0,
                set: BitSet::One,
            },
        ),
        (
            ids[0],
            Init {
                round: 1,
                bit: true,
            },
        ),
    ];
    for &id in &ids[1..=4] {
        for msg in votes(0, true) {
            stored.push((id, msg));
        }
    }
    // Weak support for Init(0, false) in already-decided round 0, without own Init(0, false).
    for &id in &ids[1..=2] {
        stored.push((
            id,
            Init {
                round: 0,
                bit: false,
            },
        ));
    }
    let decisions = [CoinDecision {
        round: 0,
        coin: false,
        est: true,
    }];
    let (run, due) =
        BinaryRun::from_stored_messages(uniform(0), &stored, Some(true), &decisions).unwrap();
    assert_eq!(run.current_round(), Some(1));
    assert_eq!(
        due,
        [Init {
            round: 0,
            bit: false
        }]
    );
}

#[test]
fn cob_5_cob_8_recovery_checks_own_init_aux_conf_without_peer_mail() {
    let me = six().ids[0];
    let [init, aux, conf] = votes(0, true);
    let [other, opposite_aux, opposite_conf] = votes(0, false);
    let both = Conf {
        round: 0,
        set: BitSet::Both,
    };
    let restore = |votes: &[BinaryMessage], coins: &[CoinDecision]| {
        let mail: Vec<_> = votes.iter().map(|&m| (me, m)).collect();
        BinaryRun::from_stored_messages(uniform(0), &mail, Some(true), coins)
    };
    for votes in [
        vec![other],
        vec![init, conf],
        vec![init, aux, opposite_conf],
        vec![init, aux, opposite_aux],
        vec![init, aux, conf, both],
        vec![Init {
            round: u32::MAX,
            bit: true,
        }],
    ] {
        assert_eq!(restore(&votes, &[]).err(), Some(Error::InconsistentLog));
    }
    let own = [init, other, aux, both];
    let d = CoinDecision {
        round: 0,
        coin: false,
        est: false,
    };
    let (run, due) = restore(&own, &[d]).unwrap();
    assert_eq!(run.values(0), None);
    assert_eq!(run.decisions(), &[d]);
    assert_eq!(
        due,
        [Init {
            round: 1,
            bit: false
        }]
    );
    // Our CONF(Both) rules out a singleton at step 6.
    assert_eq!(
        restore(&own, &[CoinDecision { est: true, ..d }]).err(),
        Some(Error::InconsistentLog)
    );
    assert_eq!(
        BinaryRun::from_stored_messages(uniform(0), &[], None, &[d]).err(),
        Some(Error::InconsistentLog)
    );

    // Missing INITs for our AUX bit may return after the other bit is confirmed.
    let (mut run, due) = restore(&[init, other, aux], &[]).unwrap();
    assert!(due.is_empty());
    for &peer in &six().ids[1..=5] {
        for vote in [other, opposite_aux] {
            assert!(run.receive(peer, vote).unwrap().sent.is_empty());
        }
    }
    assert_eq!(run.values(0), Some(BitSet::Zero));
    let sent: Vec<_> = six().ids[1..=4]
        .iter()
        .flat_map(|&peer| run.receive(peer, init).unwrap().sent)
        .collect();
    assert_eq!(sent, [both]);
}
