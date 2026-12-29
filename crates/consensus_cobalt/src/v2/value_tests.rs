use super::binary::{BinaryEngine, BinaryMessage, BitSet, CoinDecision};
use super::broadcast::BroadcastEngine;
use super::tests::{chain, codes, frame, read, six, subset, uniform, view, Schedule};
use super::value::*;
use super::view::TrustGraph;
use super::wire::{
    Digest, Error, Message, MessageBody, ParsedFrame, TrustView, ValidatorId, MAX_MESSAGE_BYTES,
};
use postfiat_crypto_provider::{
    hex_to_bytes, signature, SignatureScheme::MlDsa87, ML_DSA_87_SIGNATURE_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use MessageBody::{ValueCont, ValueElect, ValueFinish, ValueInit};

const SLOT: u64 = 7;
const HONEST: usize = 5;
const LIAR: usize = 5;

fn val(i: u8) -> Value {
    Value {
        amendment_digest: Digest([i; 48]),
        time: 15,
    }
}

fn cont(round: u32, values: &[Value]) -> MessageBody {
    ValueCont {
        round,
        values: values.to_vec(),
    }
}

fn answer(round: u32, bit: bool) -> MessageBody {
    BinaryMessage::Finish { bit }.into_body(round)
}

fn engine(i: usize) -> ValueEngine<'static> {
    ValueEngine::new(uniform(i), &six().keys[i], &six().public).unwrap()
}

fn deliver(run: &mut ValueRun, i: usize, body: MessageBody) -> Transition {
    run.receive(six().ids[i], body).unwrap()
}

fn quorum(run: &mut ValueRun, body: MessageBody) -> Vec<MessageBody> {
    (1..=4)
        .flat_map(|i| deliver(run, i, body.clone()).sent)
        .collect()
}

#[test]
fn appendix_a_cob_10_value_order_rank_and_round_zero_proof_14342() {
    let value = Value {
        amendment_digest: Digest(std::array::from_fn(|i| i as u8)),
        time: 0x3031323334353637,
    };
    let coin = std::array::from_fn(|i| (56 + i) as u8);
    assert_eq!(value.encode(), std::array::from_fn(|i| i as u8));
    // SHA3-384 of the 104 consecutive bytes 00..67, with no domain tag.
    assert_eq!(
        value.rank(&coin).as_slice(),
        hex_to_bytes(concat!(
            "5b8d0d5cf8b41be507be8fcbfcbdbac3a28eb368d430fed6",
            "780aaa78a93a8da4a6c50485949ca344f228be91a96005a3"
        ))
        .unwrap()
    );
    let later = Value {
        time: value.time + 1,
        ..value
    };
    assert!(value < later && later < val(1));
    let round = 0x01020304;
    let values = [value, later, val(1)];
    let kind = 4 + chain().encode().len() + 32 + 8;
    for (code, body) in [
        (6, ValueInit { round, value }),
        (7, ValueElect { round, value }),
        (8, ValueFinish { round, value }),
        (9, cont(round, &values)),
    ] {
        let bytes = frame(0, SLOT, body.clone());
        let message = read(0, &bytes);
        assert_eq!(message.body, body);
        let resigned = message.encode(Some(&six().keys[0])).unwrap();
        assert_ne!(resigned, bytes);
        assert_eq!(read(0, &resigned), message);
        assert_eq!(&bytes[kind..kind + 5], &[code, 1, 2, 3, 4]);
        let fields = &bytes[kind + 5..bytes.len() - ML_DSA_87_SIGNATURE_BYTES];
        if code == 9 {
            assert_eq!(&fields[..4], &3u32.to_be_bytes());
            assert_eq!(&fields[4..], values.map(|v| v.encode()).concat());
        } else {
            assert_eq!(fields, value.encode());
        }
        assert_eq!(
            Message { slot: 0, ..message }.payload(),
            Err(Error::WrongSlot)
        );
    }
    // cobalt-v2-history.md excludes the four-byte frame lengths. ACCEPT
    // contributes its header, one value and one signature (COB-14).
    let accept = kind + 1 - 4 + 56 + ML_DSA_87_SIGNATURE_BYTES;
    let binary = frame(0, SLOT, answer(0, true)).len() - 4;
    let result = frame(0, SLOT, ValueFinish { round: 0, value }).len() - 4;
    assert_eq!((accept, binary, result), (4795, 4748, 4799));
    assert_eq!(accept + binary + result, 14_342);
}

#[test]
fn appendix_a_cob_20_invalid_round_count_order_and_length() {
    let (a, b) = (val(0), val(1));
    let payload = |body| {
        Message {
            chain: chain(),
            slot: SLOT,
            sender: six().ids[0],
            body,
        }
        .payload()
    };
    let parse = |bytes: &[u8]| ParsedFrame::parse(bytes, &|_| false).map(|p| p.message);
    let fields = 4 + chain().encode().len() + 32 + 8 + 1;
    assert_eq!(
        payload(ValueInit { round: 0, value: a }),
        Err(Error::InvalidRound)
    );
    let mut bad = frame(0, SLOT, ValueInit { round: 1, value: a });
    bad[fields..fields + 4].fill(0);
    assert_eq!(parse(&bad), Err(Error::InvalidRound));
    let bytes = frame(0, SLOT, cont(0, &[a, b]));
    for wrong in [[a, a], [b, a]] {
        assert_eq!(payload(cont(0, &wrong)), Err(Error::InvalidValueSet));
        let mut bad = bytes.clone();
        bad[fields + 8..fields + 120].copy_from_slice(&wrong.map(|v| v.encode()).concat());
        assert_eq!(parse(&bad), Err(Error::InvalidValueSet));
    }
    for (n, err) in [
        (1, Error::TrailingBytes),
        (3, Error::Length),
        (u32::MAX, Error::Length),
    ] {
        let mut bad = bytes.clone();
        bad[fields + 4..fields + 8].copy_from_slice(&n.to_be_bytes());
        assert_eq!(parse(&bad), Err(err));
    }
    let mut bad = bytes;
    bad[fields - 9..fields - 1].fill(0);
    assert_eq!(parse(&bad), Err(Error::WrongSlot));
}

#[test]
fn appendix_a_cont_exact_signed_message_limit() {
    let fixed = chain().encode().len() + 32 + 8 + 1 + 4 + 4 + ML_DSA_87_SIGNATURE_BYTES;
    let max = (MAX_MESSAGE_BYTES - fixed) / 56;
    let values: Vec<_> = (0..=max as u64)
        .map(|time| Value { time, ..val(0) })
        .collect();
    assert_eq!(Value::check_cont(&chain(), &values[..max]), Ok(()));
    assert_eq!(
        Value::check_cont(&chain(), &values),
        Err(Error::MessageTooLarge)
    );
}

#[test]
fn cob_6_cob_20_reject_other_families_before_key_lookup() {
    let mut broadcast = BroadcastEngine::new(uniform(0), &six().keys[0], &[], &|_| false).unwrap();
    let mut binary = BinaryEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let mut value = ValueEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let a = val(0);
    for body in [
        ValueInit { round: 1, value: a },
        ValueElect { round: 0, value: a },
        ValueFinish { round: 0, value: a },
        cont(0, &[a, val(1)]),
    ] {
        let bytes = frame(1, SLOT, body.clone());
        let rejected = Err(Error::UnsupportedType(body.type_code()));
        assert_eq!(binary.receive(&bytes), rejected);
        assert_eq!(broadcast.receive(&bytes), rejected);
    }
    for (slot, body) in [
        (
            SLOT,
            MessageBody::Echo {
                proposer: six().ids[1],
                amendment_digest: a.amendment_digest,
            },
        ),
        (0, MessageBody::GetAmendment(a.amendment_digest)),
    ] {
        let kind = body.type_code();
        assert_eq!(
            value.receive(&frame(1, slot, body)),
            Err(Error::UnsupportedType(kind))
        );
    }
    assert!(binary.stored_messages().is_empty());
    assert!(broadcast.stored_messages().is_empty());
    assert!(value.stored_messages().is_empty());
}

#[test]
fn cob_20_floods_honest_conts_fit_honest_all_count_and_counted_fit() {
    let [a, b, c, d] = [val(0), val(1), val(2), val(3)];
    let sets = [
        cont(1, &[a, b]),
        cont(1, &[a, b, c]),
        cont(1, &[a, b, c, d]),
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut run = ValueRun::new(uniform(0));
        for idx in order {
            let step = deliver(&mut run, 1, sets[idx].clone());
            assert!(step.changed && step.sent.is_empty());
            assert!(!deliver(&mut run, 1, sets[idx].clone()).changed);
        }
        // Fits the last (largest) set but conflicts with the earlier pair.
        assert!(deliver(&mut run, LIAR, sets[0].clone()).changed);
        assert!(deliver(&mut run, LIAR, sets[2].clone()).changed);
        assert!(!deliver(&mut run, LIAR, cont(1, &[a, c])).changed);
        assert!(deliver(&mut run, LIAR, sets[1].clone()).changed);
        assert!(deliver(&mut run, 2, cont(1, &[a, c])).changed);
        assert!(deliver(&mut run, LIAR, cont(2, &[a, c])).changed);
        assert!(!deliver(&mut run, 0, sets[0].clone()).changed);
        assert!(
            !run.receive(ValidatorId([42; 32]), sets[0].clone())
                .unwrap()
                .changed
        );
    }
}

#[test]
fn cob_20_nested_cont_chains_scale_in_arrival_and_scrambled_order() {
    const M: usize = 2_500;
    let values: Vec<_> = (0..=M as u64)
        .map(|time| Value { time, ..val(0) })
        .collect();
    for scramble in [false, true] {
        let mut run = ValueRun::new(uniform(0));
        let mut sizes: Vec<_> = (2..=M + 1).collect();
        if scramble {
            let mut schedule = Schedule(929);
            sizes = std::iter::from_fn(|| schedule.pop(&mut sizes)).collect();
        }
        let start = std::time::Instant::now();
        for size in sizes {
            let step = deliver(&mut run, LIAR, cont(1, &values[..size]));
            assert!(step.changed && step.sent.is_empty());
        }
        assert!(!deliver(&mut run, LIAR, cont(1, &values[1..=1500])).changed);
        let elapsed = start.elapsed();
        eprintln!("{M} nested CONTs, scrambled={scramble}, {elapsed:?}");
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "scrambled={scramble}: {elapsed:?}"
        );
    }
}

#[test]
fn cob_20_engine_skips_staging_for_ignored_inputs() {
    let [a, b] = [val(0), val(1)];
    let mut node = engine(0);
    node.add_valid_value(SLOT, a).unwrap();
    let values: Vec<_> = (0..=1500).map(|time| Value { time, ..a }).collect();
    let known = [
        ValueInit { round: 1, value: a },
        ValueElect { round: 1, value: a },
        ValueFinish { round: 1, value: a },
        cont(1, &values[..1499]),
        cont(1, &values),
        BinaryMessage::Init {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Aux {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::One,
        }
        .into_body(1),
        answer(1, true),
    ];
    for body in &known {
        node.receive(&frame(LIAR, SLOT, body.clone())).unwrap();
    }
    assert_eq!(node.staged_clones, known.len());
    let before = node.staged_clones;
    let stored = node.stored_messages().len();
    let mut outside = values[..1499].to_vec();
    outside.push(b);
    for body in known.into_iter().chain([
        ValueElect { round: 1, value: b },
        ValueFinish { round: 1, value: b },
        cont(1, &values[1..]),
        cont(1, &outside),
        answer(1, false),
    ]) {
        assert!(node.receive(&frame(LIAR, SLOT, body)).unwrap().is_empty());
    }
    assert!(node.add_valid_value(SLOT, a).unwrap().is_empty());
    assert_eq!(node.staged_clones, before);
    assert_eq!(node.stored_messages().len(), stored);
    node.receive(&frame(LIAR, SLOT, cont(1, &values[..1500])))
        .unwrap();
    assert_eq!(node.staged_clones, before + 1);

    for body in [answer(0, true), ValueFinish { round: 0, value: a }] {
        for i in 1..=4 {
            node.receive(&frame(i, SLOT, body.clone())).unwrap();
        }
    }
    assert_eq!(node.result(SLOT), Some((a, 0)));
    let before = node.staged_clones;
    assert!(node
        .receive(&frame(1, SLOT, answer(2, true)))
        .unwrap()
        .is_empty());
    assert!(node.add_valid_value(SLOT, b).unwrap().is_empty());
    assert_eq!(
        node.supply_binary_coin(SLOT, 0, 0, true),
        Err(Error::UnexpectedCoin)
    );
    assert_eq!(
        node.supply_value_coin(SLOT, 0, [1; 48]),
        Err(Error::UnexpectedCoin)
    );
    assert_eq!(node.staged_clones, before);
}

#[test]
fn cob_5_floods_restart_fits_after_lost_mail() {
    let [a, b, c, d] = [val(0), val(1), val(2), val(3)];
    let mut before = engine(0);
    for v in [a, b] {
        before.add_valid_value(SLOT, v).unwrap();
    }
    let first = before.receive(&frame(1, SLOT, cont(0, &[a, b]))).unwrap();
    assert_eq!(codes(&first), [9, 10]);
    for i in 1..=4 {
        before
            .receive(&frame(i, SLOT, ValueElect { round: 0, value: a }))
            .unwrap();
    }
    let last = before.add_valid_value(SLOT, c).unwrap();
    assert_eq!(read(0, &last[0].frame).body, cont(0, &[a, b, c]));

    // Lose the COB-14 delivery of c. The larger signed CONT is loaded
    // before the smaller one. Own CONT restores c into round-0 `values`.
    let mut frames = before.stored_messages().to_vec();
    frames.reverse();
    for i in 1..=4 {
        frames.push(frame(i, SLOT, cont(0, &[a, b])));
        frames.push(frame(i, SLOT, answer(0, false)));
    }
    let (mut node, due) = ValueEngine::from_stored_messages(
        uniform(0),
        &six().keys[0],
        &six().public,
        &frames,
        &BTreeMap::from([(SLOT, [a, b].into())]),
        &[],
        &[],
    )
    .unwrap();
    assert_eq!(codes(&due), [12]);
    assert_eq!(
        node.run(SLOT).unwrap().last_cont_sent(0),
        Some([a, b, c].as_slice())
    );
    assert_eq!(node.run(SLOT).unwrap().values(0), Some(&[a, b, c].into()));
    assert_eq!(node.awaiting_value_coins(SLOT), [0]);
    let sent = node.add_valid_value(SLOT, d).unwrap();
    assert_eq!(codes(&sent), [9]);
    assert_eq!(read(0, &sent[0].frame).body, cont(0, &[a, b, c, d]));
    assert!(node.add_valid_value(SLOT, c).unwrap().is_empty());
    assert_eq!(node.awaiting_value_coins(SLOT), [0]);
}

#[test]
fn cob_5_step_2_never_finishes_a_singleton_after_sending_cont() {
    let [a, b] = [val(0), val(1)];
    for round in [0, 1] {
        let mut node = engine(0);
        node.add_valid_value(SLOT, a).unwrap();
        if round == 0 {
            node.add_valid_value(SLOT, b).unwrap();
        } else {
            for value in [a, b] {
                for i in 1..=4 {
                    node.receive(&frame(i, SLOT, ValueInit { round, value }))
                        .unwrap();
                }
            }
        }
        let mut sent = Vec::new();
        for i in 1..=4 {
            sent.extend(
                node.receive(&frame(i, SLOT, ValueElect { round, value: a }))
                    .unwrap(),
            );
        }
        assert_eq!(codes(&sent), [9, 10]);
        assert_eq!(read(0, &sent[0].frame).body, cont(round, &[a, b]));

        // Lose b's validity in round zero or just the fourth peer's INIT in one.
        let mut mail = node.stored_messages().to_vec();
        let missing = (round == 1).then(|| {
            let index = mail
                .iter()
                .position(|f| {
                    let msg = ParsedFrame::parse(f, &|_| false).unwrap().message;
                    msg.sender == six().ids[4] && msg.body == ValueInit { round, value: b }
                })
                .unwrap();
            mail.remove(index)
        });
        let (mut restarted, due) = ValueEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &mail,
            &BTreeMap::from([(SLOT, [a].into())]),
            &[],
            &[],
        )
        .unwrap();
        assert!(due.is_empty(), "no singleton FINISH or smaller CONT");
        let run = restarted.run(SLOT).unwrap();
        assert_eq!(run.values(round), Some(&[a, b].into()));
        assert_eq!(run.last_cont_sent(round), Some([a, b].as_slice()));
        for i in 1..=4 {
            for body in [answer(round, false), cont(round, &[a, b])] {
                let out = restarted.receive(&frame(i, SLOT, body)).unwrap();
                assert!(codes(&out).iter().all(|&code| code == 12));
            }
        }
        assert_eq!(restarted.awaiting_value_coins(SLOT), [round]);
        let out = match missing {
            None => restarted.add_valid_value(SLOT, b),
            Some(f) => restarted.receive(&f),
        }
        .unwrap();
        assert!(out.is_empty());
        assert_eq!(restarted.awaiting_value_coins(SLOT), [round]);
    }
}

#[test]
fn cob_5_step_2_never_finishes_after_own_elect_in_round_0_and_1() {
    let [a, b] = [val(0), val(1)];
    for round in [0, 1] {
        let mut node = engine(0);
        if round == 0 {
            assert_eq!(
                codes(&node.add_valid_value(SLOT, b).unwrap()),
                [7] // ValueElect(0, b)
            );
        } else {
            node.add_valid_value(SLOT, a).unwrap();
            node.add_valid_value(SLOT, b).unwrap();
            for i in 1..=4 {
                node.receive(&frame(i, SLOT, ValueInit { round, value: b }))
                    .unwrap();
            }
            assert_eq!(node.run(SLOT).unwrap().last_cont_sent(round), None);
        }

        // Keep ONLY own signed frames (no peer messages on disk).
        // In round 0 also drop stored valid values; in round 1 keep {a, b}.
        let own_frames: Vec<_> = node
            .stored_messages()
            .iter()
            .filter(|f| ParsedFrame::parse(f, &|_| false).unwrap().message.sender == six().ids[0])
            .cloned()
            .collect();
        let valid = if round == 0 {
            BTreeMap::new()
        } else {
            BTreeMap::from([(SLOT, [a, b].into())])
        };
        let (mut restarted, due) = ValueEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &own_frames,
            &valid,
            &[],
            &[],
        )
        .unwrap();
        assert!(due.is_empty());
        assert_eq!(
            restarted.run(SLOT).unwrap().values(round),
            Some(&[b].into())
        );
        assert_eq!(restarted.run(SLOT).unwrap().last_cont_sent(round), None);
        if round == 0 {
            assert_eq!(
                restarted.stored_valid_values().get(&SLOT),
                Some(&[b].into())
            );
        }

        // Now `a` arrives first and 5 peers elect `a`. Because `values`
        // started with `{b}` from own ELECT(b, round), step 2 sees `{a, b}`
        // and sends CONT([a, b], round) + BinaryInit(0, false), NEVER FINISH(a, round).
        let mut sent = Vec::new();
        if round == 0 {
            sent.extend(restarted.add_valid_value(SLOT, a).unwrap());
        } else {
            for i in 1..=5 {
                sent.extend(
                    restarted
                        .receive(&frame(i, SLOT, ValueInit { round, value: a }))
                        .unwrap(),
                );
            }
        }
        for i in 1..=5 {
            sent.extend(
                restarted
                    .receive(&frame(i, SLOT, ValueElect { round, value: a }))
                    .unwrap(),
            );
        }
        assert!(
            !codes(&sent).contains(&8),
            "must never emit step-2 ValueFinish(a, {round}) contradicting own ELECT(b, {round})"
        );
        assert!(codes(&sent).contains(&9));
        assert!(codes(&sent).contains(&10));
        assert_eq!(
            restarted.run(SLOT).unwrap().last_cont_sent(round),
            Some([a, b].as_slice())
        );
    }
}

#[test]
fn cob_5_step_3_restores_own_cont_values_before_input_zero() {
    let [a, b, c] = [val(0), val(1), val(2)];
    let mail = [
        (six().ids[0], ValueElect { round: 0, value: a }),
        (six().ids[0], cont(0, &[a, b])),
        (six().ids[1], cont(0, &[a, c])),
    ];
    let (mut run, due) =
        ValueRun::from_stored_messages(uniform(0), &mail, &[a, c], &[], &[]).unwrap();
    assert_eq!(run.values(0), Some(&[a, b, c].into()));
    assert_eq!(
        due,
        [
            cont(0, &[a, b, c]),
            BinaryMessage::Init {
                round: 0,
                bit: false
            }
            .into_body(0),
        ]
    );
    assert_eq!(run.question(0).unwrap().current_round(), Some(0));
    assert!(run.add_valid_value(b).unwrap().sent.is_empty());
}

#[test]
fn cob_10_step_2_elects_must_name_local_values() {
    let [a, b] = [val(0), val(1)];
    let mut run = ValueRun::new(uniform(0));
    run.add_valid_value(a).unwrap();
    for i in 1..=5 {
        assert!(deliver(&mut run, i, ValueElect { round: 0, value: b })
            .sent
            .is_empty());
    }
    assert_eq!(run.last_cont_sent(0), None);
    assert_eq!(run.add_valid_value(b).unwrap().sent[0], cont(0, &[a, b]));
}

#[test]
fn cob_10_step_5_zero_waits_for_good_cont_and_a_quorum_within_values() {
    let [a, b, c] = [val(0), val(1), val(2)];
    let mut run = ValueRun::new(uniform(0));
    for v in [a, b] {
        run.add_valid_value(v).unwrap();
    }
    assert_eq!(quorum(&mut run, answer(0, false)), [answer(0, false)]);
    assert_eq!(run.last_cont_sent(0), None);
    assert_eq!(
        deliver(&mut run, 1, cont(0, &[a, b])).sent,
        [cont(0, &[a, b])]
    );
    for i in 1..=5 {
        assert!(deliver(&mut run, i, cont(0, &[a, b, c])).sent.is_empty());
    }
    assert_eq!(run.awaiting_value_coin(), None);
    assert_eq!(
        run.supply_value_coin(0, [0; 48]),
        Err(Error::UnexpectedCoin)
    );
    assert_eq!(run.add_valid_value(c).unwrap().sent, [cont(0, &[a, b, c])]);
    assert_eq!(run.awaiting_value_coin(), Some(0));
}

#[test]
fn cob_10_step_4_proof_with_a_gap_at_zero_does_not_decide() {
    let a = val(0);
    let mut run = ValueRun::new(uniform(0));
    run.add_valid_value(a).unwrap();
    quorum(&mut run, answer(1, false));
    quorum(&mut run, answer(2, true));
    quorum(&mut run, ValueFinish { round: 2, value: a });
    assert_eq!(run.question(0).unwrap().output(), None);
    assert_eq!(run.result(), None);
    quorum(&mut run, answer(0, false));
    assert_eq!(run.result(), Some((a, 2)));
}

#[test]
fn cob_10_step_4_weak_relay_and_late_validity_end_before_round_zero_sends() {
    let a = val(0);
    for prior in [None, Some(val(1))] {
        let mut run = ValueRun::new(uniform(0));
        if let Some(b) = prior {
            run.add_valid_value(b).unwrap();
            deliver(&mut run, 1, cont(0, &[a, b]));
        }
        quorum(&mut run, ValueInit { round: 1, value: a });
        assert_eq!(run.values(1), Some(&[a].into()));
        quorum(&mut run, answer(0, false));
        quorum(&mut run, answer(1, true));
        let finish = ValueFinish { round: 1, value: a };
        // t = 1. Exactly t+1 votes cause the relay.
        assert!(deliver(&mut run, 1, finish.clone()).sent.is_empty());
        assert_eq!(
            deliver(&mut run, 2, finish.clone()).sent,
            std::slice::from_ref(&finish)
        );
        for i in 3..=4 {
            deliver(&mut run, i, finish.clone());
        }
        assert!(!run.valid_values().contains(&a));
        assert_eq!(run.result(), None);
        assert!(run.add_valid_value(a).unwrap().sent.is_empty());
        assert_eq!(run.result(), Some((a, 1)));
    }
}

#[test]
fn cob_10_step_6_late_round_one_confirmation_passes_on_lower_rank_immediately() {
    let coin = [17; 48];
    let mut values = [val(0), val(1), val(2)];
    values.sort_by_key(|v| v.rank(&coin));
    let [lower, est, other] = values;
    let mut pair = [est, other];
    pair.sort();
    let mut run = ValueRun::new(uniform(0));
    for value in pair {
        quorum(&mut run, ValueInit { round: 1, value });
    }
    quorum(&mut run, cont(1, &pair));
    quorum(&mut run, answer(1, false));
    let d = run
        .supply_value_coin(1, coin)
        .unwrap()
        .value_decision
        .unwrap();
    assert_eq!(d.est, est);
    let init = ValueInit {
        round: 1,
        value: lower,
    };
    for i in 1..=3 {
        deliver(&mut run, i, init.clone());
    }
    assert!(!run.values(1).unwrap().contains(&lower));
    values.sort();
    assert_eq!(
        deliver(&mut run, 4, init).sent,
        [
            cont(1, &values),
            ValueInit {
                round: 2,
                value: lower
            }
        ]
    );
    assert_eq!(run.decision(1), Some(&d));
}

#[test]
fn cob_10_good_cont_exact_support_and_coin_arrival() {
    let [a, b, c, d] = [val(0), val(1), val(2), val(3)];
    let mut run = ValueRun::new(uniform(0));
    assert_eq!(
        run.supply_value_coin(0, [0; 48]),
        Err(Error::UnexpectedCoin)
    );
    assert_eq!(
        run.add_valid_value(b).unwrap().sent,
        [ValueElect { round: 0, value: b }]
    );
    for set in [&[][..], &[a][..], &[a, b][..]] {
        assert!(deliver(&mut run, 1, cont(0, set)).sent.is_empty());
    }
    assert_eq!(
        run.add_valid_value(a).unwrap().sent,
        [
            cont(0, &[a, b]),
            BinaryMessage::Init {
                round: 0,
                bit: false
            }
            .into_body(0)
        ]
    );
    quorum(&mut run, answer(0, false));
    assert_eq!(run.add_valid_value(c).unwrap().sent, [cont(0, &[a, b, c])]);
    deliver(&mut run, 2, cont(0, &[a, b]));
    for i in 3..=4 {
        deliver(&mut run, i, cont(0, &[a, b, c]));
    }
    // Five senders in total, but neither individual CONT has a quorum.
    assert_eq!(run.awaiting_value_coin(), None);
    for i in 3..=4 {
        deliver(&mut run, i, cont(0, &[a, b]));
    }
    assert_eq!(run.awaiting_value_coins(), [0]);
    assert_eq!(
        run.add_valid_value(d).unwrap().sent,
        [cont(0, &[a, b, c, d])]
    );
    let coin = [77; 48];
    let est = [a, b, c, d]
        .into_iter()
        .min_by_key(|v| v.rank(&coin))
        .unwrap();
    let step = run.supply_value_coin(0, coin).unwrap();
    assert_eq!(
        step.sent,
        [ValueInit {
            round: 1,
            value: est
        }]
    );
    assert_eq!(
        step.value_decision,
        Some(ValueCoinDecision {
            round: 0,
            coin,
            est
        })
    );
    assert_eq!(run.supply_value_coin(0, coin), Err(Error::UnexpectedCoin));
}

#[test]
fn cob_6_cob_19_proof_only_completion_waits_for_every_earlier_zero() {
    let a = val(0);
    for round in [0, 1, 4] {
        let mut node = engine(0);
        node.add_valid_value(SLOT, a).unwrap();
        // Supply only the two kinds of FINISH. No INIT, ELECT, CONT, AUX
        // or CONF delivery and no external coin of either kind is needed.
        let mut send_proof = |body: MessageBody| {
            let mut out = Vec::new();
            for i in 1..=4 {
                out.extend(node.receive(&frame(i, SLOT, body.clone())).unwrap());
            }
            (codes(&out), node.result(SLOT))
        };
        assert_eq!(send_proof(answer(round, true)), (vec![12], None));
        let expected = Some((a, round));
        assert_eq!(
            send_proof(ValueFinish { round, value: a }),
            (vec![8], if round == 0 { expected } else { None })
        );
        for earlier in 0..round {
            assert_eq!(
                send_proof(answer(earlier, false)),
                (vec![12], if earlier + 1 == round { expected } else { None })
            );
        }
        assert_eq!(node.result(SLOT), expected);
        let run = node.run(SLOT).unwrap();
        for r in 0..=round {
            let q = run.question(r).unwrap();
            assert_eq!(q.current_round(), None);
            assert_eq!(q.output(), Some(r == round));
            if r > 0 {
                assert!(run.values(r).unwrap().is_empty());
            }
        }
        assert!(node.awaiting_binary_coins(SLOT).is_empty());
        assert!(node.awaiting_value_coins(SLOT).is_empty());
        assert_eq!(node.result(SLOT + 1), None);
        let (restored, due) = ValueEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            &scramble(&node),
            node.stored_valid_values(),
            &[],
            &[],
        )
        .unwrap();
        assert!(due.is_empty());
        assert_eq!(restored.run(SLOT), Some(run));
    }
}

#[test]
fn cob_10_value_result_facts_weak_finish_relay_and_late_validity() {
    let a = val(0);
    let mut run = ValueRun::new(uniform(0));
    let finish = ValueFinish { round: 1, value: a };
    for i in 1..=2 {
        assert!(deliver(&mut run, i, finish.clone()).sent.is_empty());
        assert!(
            !deliver(
                &mut run,
                i,
                ValueFinish {
                    round: 1,
                    value: val(1)
                }
            )
            .changed
        );
    }
    assert_eq!(
        quorum(&mut run, answer(1, true)),
        [answer(1, true), finish.clone()]
    );
    quorum(&mut run, answer(0, false));
    run.add_valid_value(val(1)).unwrap();
    assert_eq!(run.result(), None);
    for i in 3..=4 {
        assert!(deliver(&mut run, i, finish.clone()).sent.is_empty());
    }
    assert_eq!(run.result(), None);
    run.add_valid_value(a).unwrap();
    assert_eq!(run.result(), Some((a, 1)));
    assert!(!run.add_valid_value(val(2)).unwrap().changed);
}

#[test]
fn cob_6_cob_10_value_same_round_early_entry_cannot_skip_an_earlier_yes() {
    let (a, b) = (val(0), val(1));
    let mut run = ValueRun::new(uniform(0));
    run.add_valid_value(a).unwrap();
    run.add_valid_value(b).unwrap();
    let elect = ValueElect { round: 1, value: b };
    assert!(quorum(&mut run, elect.clone()).is_empty());
    assert!(!deliver(&mut run, 1, ValueElect { round: 1, value: a }).changed);
    let init = ValueInit { round: 1, value: b };
    assert!(deliver(&mut run, 1, init.clone()).sent.is_empty());
    assert_eq!(
        deliver(&mut run, 2, init.clone()).sent,
        std::slice::from_ref(&init)
    );
    assert!(!deliver(&mut run, 2, init.clone()).changed);
    assert!(deliver(&mut run, 3, init.clone()).sent.is_empty());
    let finish = ValueFinish { round: 1, value: b };
    assert_eq!(deliver(&mut run, 4, init).sent, [elect, finish.clone()]);
    assert_eq!(run.values(1), Some(&[b].into()));
    assert_eq!(run.question(0).unwrap().output(), None);
    assert_eq!(
        quorum(&mut run, finish),
        [BinaryMessage::Init {
            round: 0,
            bit: true
        }
        .into_body(1)]
    );
    quorum(&mut run, answer(1, true));
    assert_eq!(run.result(), None);
    quorum(&mut run, ValueFinish { round: 0, value: a });
    quorum(&mut run, answer(0, true));
    assert_eq!(run.result(), Some((a, 0)));
    assert!(!deliver(&mut run, 5, answer(0, false)).changed);
}

#[test]
fn cob_6_cob_20_sparse_future_init_and_finish_are_immediate() {
    let mut run = ValueRun::new(uniform(0));
    let round = u32::MAX;
    for value in [val(0), val(1)] {
        let init = ValueInit { round, value };
        let mut sent = vec![init.clone()];
        if value == val(0) {
            sent.push(ValueElect { round, value });
        }
        assert_eq!(quorum(&mut run, init), sent);
    }
    assert_eq!(run.values(round), Some(&[val(0), val(1)].into()));
    assert_eq!(quorum(&mut run, answer(round, true)), [answer(round, true)]);
    quorum(
        &mut run,
        ValueFinish {
            round,
            value: val(0),
        },
    );
    run.add_valid_value(val(0)).unwrap();
    assert_eq!(run.result(), None);
    assert!(run.question(1).is_none());
}

#[test]
fn appendix_a_cob_5_trust_key_signature_chain_and_slot_isolation() {
    let ids = &six().ids;
    let v = view(ids[0], vec![subset(&ids[..4], 1, 3)]);
    let mut node = ValueEngine::new(v.clone(), &six().keys[0], &six().public[1..2]).unwrap();
    assert_eq!(node.add_valid_value(0, val(0)), Err(Error::WrongSlot));
    assert_eq!(node.supply_value_coin(0, 0, [0; 48]), Err(Error::WrongSlot));
    assert_eq!(
        node.supply_binary_coin(SLOT, 0, 0, false),
        Err(Error::UnexpectedCoin)
    );
    let restore = |bytes| {
        ValueEngine::from_stored_messages(
            v.clone(),
            &six().keys[0],
            &six().public[1..2],
            &[bytes],
            &BTreeMap::new(),
            &[],
            &[],
        )
    };
    for body in [
        ValueElect {
            round: 3,
            value: val(0),
        },
        answer(3, true),
    ] {
        for i in [0, 4, 5] {
            let mut bad = frame(i, SLOT, body.clone());
            *bad.last_mut().unwrap() ^= 1;
            assert!(node.receive(&bad).unwrap().is_empty());
        }
        let unknown = frame(2, SLOT, body.clone());
        assert_eq!(node.receive(&unknown), Err(Error::WrongSigner));
        assert!(matches!(restore(unknown), Err(Error::WrongSigner)));
        assert!(matches!(
            restore(frame(5, SLOT, body.clone())),
            Err(Error::InconsistentLog)
        ));
        let mut bad = frame(1, SLOT, body.clone());
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(node.receive(&bad), Err(Error::Signature(_))));
        assert!(matches!(restore(bad), Err(Error::Signature(_))));
        let mut wrong = chain();
        wrong.genesis_hash[0] ^= 1;
        let bytes = Message {
            chain: wrong,
            slot: SLOT,
            sender: ids[1],
            body,
        }
        .encode(Some(&six().keys[1]))
        .unwrap();
        assert_eq!(node.receive(&bytes), Err(Error::WrongChain));
        assert!(matches!(restore(bytes), Err(Error::WrongChain)));
    }
    for kind in [26, 27] {
        let mut bytes = frame(1, SLOT, answer(0, false));
        bytes[4 + chain().encode().len() + 32 + 8] = kind;
        assert_eq!(node.receive(&bytes), Err(Error::UnsupportedType(kind)));
        assert!(matches!(restore(bytes), Err(Error::UnsupportedType(k)) if k == kind));
    }
    assert!(node.run(SLOT).is_none());
    assert!(node.stored_messages().is_empty());
    let mut expected = Vec::new();
    for slot in [SLOT, SLOT + 1] {
        let bit = slot == SLOT;
        let first = frame(1, slot, answer(3, bit));
        for bytes in [
            &first,
            &frame(1, slot, answer(3, bit)),
            &frame(1, slot, answer(3, !bit)),
        ] {
            assert!(node.receive(bytes).unwrap().is_empty());
        }
        expected.push(first);
        assert_eq!(
            node.run(slot).unwrap().question(3).unwrap().finish(ids[1]),
            Some(bit)
        );
    }
    assert_eq!(node.stored_messages(), expected);
}

#[derive(Clone, Copy)]
enum Layout {
    Uniform,
    Asymmetric,
    Mixed,
}
const LAYOUTS: [Layout; 3] = [Layout::Uniform, Layout::Asymmetric, Layout::Mixed];

fn views(layout: Layout) -> Vec<TrustView> {
    let ids = &six().ids;
    let views: Vec<_> = (0..6)
        .map(|i| {
            if matches!(layout, Layout::Uniform) {
                return uniform(i);
            }
            // A common fully linked subset, with different additional
            // requirements and different trusted lists on the two sides.
            let common = subset(&[ids[0], ids[1], ids[2], ids[5]], 1, 3);
            if matches!(layout, Layout::Mixed) {
                // The second subset excludes the liar and uses different
                // weak and strong support thresholds (5,0,4) vs (4,1,3).
                return view(ids[i], vec![common, subset(&ids[..HONEST], 0, 4)]);
            }
            let extra = if i < 3 {
                [ids[0], ids[2], ids[3], ids[5]]
            } else {
                [ids[1], ids[3], ids[4], ids[5]]
            };
            view(ids[i], vec![common, subset(&extra, 1, 3)])
        })
        .collect();
    let honest = ids[..HONEST].iter().copied().collect();
    let graph = TrustGraph::new(views.clone(), [ids[LIAR]].into(), honest).unwrap();
    assert!(graph.is_strongly_connected(ids[0]));
    assert_eq!(
        graph.unblocked_validators(),
        ids[..HONEST].iter().copied().collect()
    );
    views
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Liar {
    Silent,
    Equivocating,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Coins {
    Shared,
    Independent,
    Opposite,
    Example,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Request {
    Binary(u32, u32),
    Value(u32),
}

#[derive(Clone)]
enum Event {
    Valid(Value),
    Mail(usize, Arc<MessageBody>, Option<Arc<[u8]>>),
    Coin(Request),
}

type Queue = Vec<(usize, Event)>;

fn broadcast(queue: &mut Queue, from: usize, body: MessageBody, bytes: Option<Vec<u8>>) {
    let mail = Event::Mail(from, Arc::new(body), bytes.map(Arc::from));
    for to in 0..HONEST {
        if to != from {
            queue.push((to, mail.clone()));
        }
    }
}

fn lies(round: u32, wire: bool, queue: &mut Queue) {
    for bit in [false, true] {
        let value = val(u8::from(bit));
        for body in [
            ValueElect { round, value },
            ValueFinish { round, value },
            cont(round, &[value, val(2)]),
            BinaryMessage::Init { round: 0, bit }.into_body(round),
            BinaryMessage::Aux { round: 0, bit }.into_body(round),
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::singleton(bit),
            }
            .into_body(round),
            answer(round, bit),
            ValueInit {
                round: round + 1,
                value,
            },
        ] {
            let bytes = wire.then(|| frame(LIAR, SLOT, body.clone()));
            broadcast(queue, LIAR, body, bytes);
        }
    }
}

// The COB-10 and stop messages from Example.lies, with a second,
// contradictory vote also delivered before any honest traffic.
fn example_lies(queue: &mut Queue) {
    let (a, evil) = (val(0), val(1));
    for (to, body) in [
        (
            0,
            ValueElect {
                round: 0,
                value: evil,
            },
        ),
        (1, ValueElect { round: 0, value: a }),
        (
            0,
            ValueFinish {
                round: 0,
                value: evil,
            },
        ),
        (0, ValueFinish { round: 0, value: a }),
        (3, cont(0, &[a, evil])),
        (
            0,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ),
        (
            1,
            BinaryMessage::Init {
                round: 0,
                bit: true,
            }
            .into_body(0),
        ),
        (
            0,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ),
        (
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Both,
            }
            .into_body(0),
        ),
        (0, answer(0, false)),
        (1, answer(0, true)),
        (0, ValueElect { round: 0, value: a }),
        (3, cont(0, &[a, val(2)])),
        (
            0,
            BinaryMessage::Aux {
                round: 0,
                bit: true,
            }
            .into_body(0),
        ),
        (
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Zero,
            }
            .into_body(0),
        ),
        (0, answer(0, true)),
    ] {
        let bytes = frame(LIAR, SLOT, body.clone());
        queue.push((to, Event::Mail(LIAR, Arc::new(body), Some(bytes.into()))));
    }
}

fn coin_bytes(rng: &mut Schedule) -> [u8; 48] {
    std::array::from_fn(|_| rng.next() as u8)
}

fn requests(run: &ValueRun) -> impl Iterator<Item = Request> {
    run.awaiting_binary_coins()
        .into_iter()
        .map(|(r, b)| Request::Binary(r, b))
        .chain(run.awaiting_value_coins().into_iter().map(Request::Value))
}

// Reproduce the same inputs in the pure run and the signed engine. Compare
// every send and decision, including late valid inputs while a coin waits.
fn simulate(
    views: &[TrustView],
    seed: u64,
    count: u8,
    mode: Coins,
    liar: Liar,
    wire: bool,
) -> Option<(Value, u32)> {
    let mut order = Schedule(seed ^ 0xc0ba17);
    let mut rng = Schedule(seed ^ 0x925);
    let mut coins = BTreeMap::new();
    let mut nodes: Vec<_> = views[..HONEST].iter().cloned().map(ValueRun::new).collect();
    let mut engines = wire.then(|| {
        views[..HONEST]
            .iter()
            .enumerate()
            .map(|(i, v)| ValueEngine::new(v.clone(), &six().keys[i], &six().public).unwrap())
            .collect::<Vec<_>>()
    });
    let mut queue = Queue::new();
    let mut delayed = Queue::new();
    let mut first = Queue::new();
    if mode == Coins::Example {
        example_lies(&mut first);
        first.reverse();
    } else if liar == Liar::Equivocating {
        lies(0, wire, &mut queue);
    }
    for i in 0..HONEST {
        for k in 0..count {
            let input = (i, Event::Valid(val(k)));
            if (count >= 3 && k == count - 1 && seed.is_multiple_of(2))
                || (count == 2 && k == 1 && i == 4 && seed.is_multiple_of(3))
            {
                delayed.push(input);
            } else {
                queue.push(input);
            }
        }
    }
    let mut result = None;
    let mut asked = BTreeSet::new();
    let mut attacked = BTreeSet::from([0]);
    let mut elects = BTreeSet::new();
    let mut finishes = BTreeSet::new();
    let mut inits = BTreeSet::new();
    let mut conts: BTreeMap<_, Vec<Value>> = BTreeMap::new();
    let mut valid: [BTreeSet<Value>; HONEST] = std::array::from_fn(|_| BTreeSet::new());
    let mut value_coins = 0;
    while !queue.is_empty() || !first.is_empty() || !delayed.is_empty() {
        if queue.is_empty() || value_coins > 0 {
            queue.append(&mut delayed);
        }
        let (to, event) = first.pop().or_else(|| order.pop(&mut queue)).unwrap();
        let run = &mut nodes[to];
        let engine = engines.as_mut().map(|all| &mut all[to]);
        let (step, out) = match event {
            Event::Valid(value) => {
                valid[to].insert(value);
                (
                    run.add_valid_value(value).unwrap(),
                    engine.map(|e| e.add_valid_value(SLOT, value).unwrap()),
                )
            }
            Event::Mail(from, body, bytes) => (
                deliver(run, from, Arc::unwrap_or_clone(body)),
                engine.map(|e| e.receive(bytes.as_deref().unwrap()).unwrap()),
            ),
            Event::Coin(request) => {
                if !requests(run).any(|r| r == request) {
                    // Proofs and relays may outrun a queued coin.
                    continue;
                }
                let common = *coins.entry(request).or_insert_with(|| coin_bytes(&mut rng));
                let coin = match mode {
                    Coins::Shared => common,
                    Coins::Example => [1; 48],
                    Coins::Independent => coin_bytes(&mut rng),
                    Coins::Opposite => [to as u8; 48],
                };
                match request {
                    Request::Binary(r, b) => {
                        let bit = coin[47] & 1 != 0;
                        (
                            run.supply_binary_coin(r, b, bit).unwrap(),
                            engine.map(|e| e.supply_binary_coin(SLOT, r, b, bit).unwrap()),
                        )
                    }
                    Request::Value(r) => {
                        value_coins += 1;
                        (
                            run.supply_value_coin(r, coin).unwrap(),
                            engine.map(|e| e.supply_value_coin(SLOT, r, coin).unwrap()),
                        )
                    }
                }
            }
        };
        if let Some(ref engines) = engines {
            let e = &engines[to];
            assert_eq!(e.result(SLOT), run.result());
            assert_eq!(e.awaiting_binary_coins(SLOT), run.awaiting_binary_coins());
            assert_eq!(e.awaiting_value_coins(SLOT), run.awaiting_value_coins());
            assert_eq!(out.as_ref().unwrap().len(), step.sent.len());
        }
        if let Some((v, r)) = run.result() {
            assert!(valid[to].contains(&v), "Value.validity, seed {seed}");
            assert_eq!(
                *result.get_or_insert((v, r)),
                (v, r),
                "Value.consistency/same_round, seed {seed}, {mode:?}"
            );
            for earlier in 0..r {
                assert_eq!(run.question(earlier).unwrap().output(), Some(false));
            }
            assert_eq!(run.question(r).unwrap().output(), Some(true));
        }
        let bound = if mode == Coins::Shared { 64 } else { 10 };
        for request in requests(run) {
            let below_bound = match request {
                Request::Value(r) => r < bound,
                Request::Binary(r, b) => r < bound && b < bound,
            };
            if below_bound && asked.insert((to, request)) {
                queue.push((to, Event::Coin(request)));
            }
        }
        let mut frames = out.unwrap_or_default().into_iter();
        for body in step.sent {
            match &body {
                ValueElect { round, .. } => {
                    assert!(elects.insert((to, *round)), "Value.elect_once");
                    if liar == Liar::Equivocating && attacked.insert(*round) {
                        lies(*round, wire, &mut queue);
                    }
                }
                ValueFinish { round, .. } => {
                    assert!(finishes.insert((to, *round)), "Value.finish_once")
                }
                ValueInit { round, value } => assert!(inits.insert((to, *round, *value))),
                ValueCont { round, values } => {
                    if let Some(last) = conts.insert((to, *round), values.clone()) {
                        assert!(
                            last.len() < values.len() && last.iter().all(|v| values.contains(v)),
                            "Floods.honest_conts_fit"
                        );
                    }
                }
                _ => {}
            }
            let bytes = frames.next().map(|out| {
                assert_eq!(out.recipient, None);
                let msg = ParsedFrame::parse(&out.frame, &|_| false).unwrap().message;
                assert_eq!(msg.sender, six().ids[to]);
                assert_eq!(msg.slot, SLOT);
                assert_eq!(msg.body, body);
                out.frame
            });
            broadcast(&mut queue, to, body, bytes);
        }
    }
    if matches!(mode, Coins::Shared | Coins::Example) {
        assert!(result.is_some(), "no result, seed {seed}, {count} values");
        for (i, n) in nodes.iter().enumerate() {
            assert_eq!(
                n.result(),
                result,
                "termination at {i}, seed {seed}, {count} values"
            );
        }
    }
    if let Some(engines) = engines {
        for (i, (e, n)) in engines.iter().zip(&nodes).enumerate() {
            assert_eq!(e.run(SLOT), Some(n));
            let (restored, due) = ValueEngine::from_stored_messages(
                views[i].clone(),
                &six().keys[i],
                &six().public,
                &scramble(e),
                e.stored_valid_values(),
                e.stored_binary_coins(),
                e.stored_value_coins(),
            )
            .unwrap();
            assert!(due.is_empty(), "unexpected send at {i}, seed {seed}");
            assert_eq!(restored.result(SLOT), n.result());
        }
    }
    result
}

#[test]
fn cob_10_partial_validity_with_a_liar_and_own_only_restarts_preserves_finish_same() {
    let [a, b] = [val(0), val(1)];
    let mut nodes: Vec<_> = (0..HONEST).map(|i| ValueRun::new(uniform(i))).collect();
    let mut mail = Vec::new();
    let mut queue = Queue::new();
    let send = |queue: &mut Queue, mail: &mut Vec<_>, from, step: Transition| {
        for body in step.sent {
            mail.push((six().ids[from], body.clone()));
            broadcast(queue, from, body, None);
        }
    };
    let drain = |nodes: &mut [ValueRun], queue: &mut Queue, mail: &mut Vec<_>| {
        while let Some((to, event)) = queue.pop() {
            let Event::Mail(from, body, _) = event else {
                unreachable!()
            };
            let step = deliver(&mut nodes[to], from, Arc::unwrap_or_clone(body));
            send(queue, mail, to, step);
        }
    };
    for (i, node) in nodes.iter_mut().enumerate() {
        send(&mut queue, &mut mail, i, node.add_valid_value(a).unwrap());
        // The liar signs opposite FINISHes for different recipients.
        let value = if i == 0 { b } else { a };
        deliver(node, LIAR, ValueFinish { round: 0, value });
    }
    // Only 0 sees b before voting. Only 1 gets it later, after FINISH(a).
    nodes[0].add_valid_value(b).unwrap();
    drain(&mut nodes, &mut queue, &mut mail);
    send(
        &mut queue,
        &mut mail,
        1,
        nodes[1].add_valid_value(b).unwrap(),
    );
    drain(&mut nodes, &mut queue, &mut mail);

    for (i, node) in nodes.iter_mut().enumerate() {
        assert_eq!(node.valid_values().contains(&b), i < 2);
        assert_eq!(node.awaiting_binary_coins(), [(0, 0)]);
        let own: Vec<_> = mail
            .iter()
            .filter(|(id, _)| *id == six().ids[i])
            .cloned()
            .collect();
        let (mut run, due) =
            ValueRun::from_stored_messages(uniform(i), &own, node.valid_values(), &[], &[])
                .unwrap();
        assert!(due.is_empty());
        assert!(run.awaiting_binary_coins().is_empty());
        for (id, body) in &mail {
            assert!(run.receive(*id, body.clone()).unwrap().sent.is_empty());
        }
        assert_eq!(run.awaiting_binary_coins(), [(0, 0)]);
        *node = run;
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        send(
            &mut queue,
            &mut mail,
            i,
            node.supply_binary_coin(0, 0, true).unwrap(),
        );
    }
    drain(&mut nodes, &mut queue, &mut mail);
    for node in &nodes {
        assert_eq!(node.result(), Some((a, 0)));
    }
    let mut signers = BTreeSet::new();
    for (id, body) in mail {
        if let ValueFinish { round, value } = body {
            assert_eq!((value, round), (a, 0), "Value.finish_same");
            assert!(signers.insert(id), "Value.finish_once");
        }
    }
    assert_eq!(signers.len(), HONEST);
}

#[test]
fn cob_10_example_lean_all_ratify_with_liar_five_first_signed() {
    assert_eq!(
        simulate(
            &views(Layout::Uniform),
            0,
            1,
            Coins::Example,
            Liar::Equivocating,
            true
        ),
        Some((val(0), 0))
    );
}

#[test]
fn cob_10_value_consistency_same_round_validity_arbitrary_differing_coins() {
    for layout in LAYOUTS {
        let views = views(layout);
        for count in 2..=4 {
            let mut results = 0;
            for mode in [Coins::Independent, Coins::Opposite] {
                for seed in 0..24 {
                    results += usize::from(
                        simulate(&views, seed, count, mode, liar_for(seed), false).is_some(),
                    );
                }
            }
            assert!(results > 0, "no decisions for {count} values");
        }
    }
}

#[test]
fn cob_10_value_termination_150_shared_coin_schedules_per_view() {
    for layout in LAYOUTS {
        let views = views(layout);
        for seed in 0..150 {
            simulate(
                &views,
                seed,
                2 + (seed % 3) as u8,
                Coins::Shared,
                liar_for(seed),
                false,
            )
            .unwrap();
        }
    }
}

#[test]
fn cob_10_value_termination_18_signed_shared_coin_schedules() {
    for seed in 0..18 {
        simulate(
            &views(LAYOUTS[seed as usize % LAYOUTS.len()]),
            seed,
            2 + (seed % 3) as u8,
            Coins::Shared,
            liar_for(seed),
            true,
        )
        .unwrap();
    }
}

fn liar_for(seed: u64) -> Liar {
    if seed.is_multiple_of(2) {
        Liar::Silent
    } else {
        Liar::Equivocating
    }
}

// Small signed runs with a nontrivial quorum exercise both kinds of coin.
fn pair_view(i: usize) -> TrustView {
    view(six().ids[i], vec![subset(&six().ids[..2], 0, 2)])
}

fn exchange(nodes: &mut [ValueEngine<'_>; 2], mut batch: [Vec<Outbound>; 2]) {
    while batch.iter().any(|v| !v.is_empty()) {
        batch = std::array::from_fn(|i| {
            batch[1 - i]
                .iter()
                .flat_map(|out| nodes[i].receive(&out.frame).unwrap())
                .collect()
        });
    }
}

#[test]
fn cob_5_recover_both_coins_from_only_own_mail_then_replay_all_peers() {
    let mut nodes = std::array::from_fn(|i| {
        ValueEngine::new(pair_view(i), &six().keys[i], &six().public).unwrap()
    });
    let initial = std::array::from_fn(|i| {
        let elect = nodes[i].add_valid_value(SLOT, val(0)).unwrap();
        nodes[i].add_valid_value(SLOT, val(1)).unwrap();
        elect
    });
    exchange(&mut nodes, initial);
    for r in 0..=1 {
        let answers =
            std::array::from_fn(|i| nodes[i].supply_binary_coin(SLOT, r, 0, r == 1).unwrap());
        exchange(&mut nodes, answers);
        if r == 0 {
            let next =
                std::array::from_fn(|i| nodes[i].supply_value_coin(SLOT, 0, [13; 48]).unwrap());
            exchange(&mut nodes, next);
        }
    }
    let node = &nodes[0];
    let d = node.stored_value_coins()[0].1;
    assert_eq!(node.result(SLOT), Some((d.est, 1)));
    let parse = |f: &[u8]| ParsedFrame::parse(f, &|_| false).unwrap().message;
    let (own, missing): (Vec<_>, Vec<_>) = node
        .stored_messages()
        .iter()
        .cloned()
        .partition(|f| parse(f).sender == six().ids[0]);
    let lost: BTreeSet<_> = missing.iter().map(|f| parse(f).body.type_code()).collect();
    assert_eq!(lost, (6..=13).collect());
    let valid = node.stored_valid_values();
    let (mut restored, due) = ValueEngine::from_stored_messages(
        pair_view(0),
        &six().keys[0],
        &six().public,
        &own,
        valid,
        node.stored_binary_coins(),
        node.stored_value_coins(),
    )
    .unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), own);
    let votes: Vec<_> = own
        .iter()
        .map(|f| {
            let msg = parse(f);
            (msg.sender, msg.body)
        })
        .collect();
    let binary: Vec<_> = node
        .stored_binary_coins()
        .iter()
        .map(|&(_, r, d)| (r, d))
        .collect();
    let (mut run, due) =
        ValueRun::from_stored_messages(pair_view(0), &votes, &valid[&SLOT], &binary, &[d]).unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.run(SLOT), Some(&run));
    assert_eq!(run.result(), None);
    assert_eq!(run.decision(0), Some(&d));
    assert_eq!(
        run.supply_value_coin(0, [42; 48]),
        Err(Error::UnexpectedCoin)
    );
    for (r, decision) in binary {
        let question = run.question(r).unwrap();
        assert_eq!(question.output(), None);
        assert_eq!(question.decisions(), &[decision]);
        assert_eq!(
            run.supply_binary_coin(r, 0, !decision.coin),
            Err(Error::UnexpectedCoin)
        );
    }
    for f in missing {
        let msg = parse(&f);
        assert!(run.receive(msg.sender, msg.body).unwrap().sent.is_empty());
        assert!(restored.receive(&f).unwrap().is_empty());
        assert_eq!(restored.run(SLOT), Some(&run));
    }
    assert_eq!(run.result(), Some((d.est, 1)));
    assert_eq!(restored.stored_value_coins(), node.stored_value_coins());
    assert_eq!(restored.stored_binary_coins(), node.stored_binary_coins());
}

#[test]
fn cob_5_value_coin_needs_own_minimum_but_no_retained_validity_or_peer_votes() {
    let [a, b] = [val(0), val(1)];
    let coin = [3; 48];
    let mut ranked = [a, b];
    ranked.sort_by_key(|v| v.rank(&coin));
    let [est, other] = ranked;
    let d = ValueCoinDecision {
        round: 0,
        coin,
        est,
    };
    let no = BinaryMessage::Init {
        round: 0,
        bit: false,
    }
    .into_body(0);
    let mail = [
        (six().ids[0], ValueElect { round: 0, value: a }),
        (six().ids[0], cont(0, &[a, b])),
        (six().ids[0], no.clone()),
        (
            six().ids[0],
            ValueInit {
                round: 1,
                value: est,
            },
        ),
    ];
    let restore = |mail: &[_], d| ValueRun::from_stored_messages(uniform(0), mail, &[], &[], &[d]);
    let (run, due) = restore(&mail, d).unwrap();
    assert!(due.is_empty());
    assert_eq!(run.decision(0), Some(&d));
    assert_eq!(run.valid_values(), &[a, b].into());
    assert_eq!(restore(&mail[3..], d).err(), Some(Error::InconsistentLog));
    assert_eq!(
        restore(&mail, ValueCoinDecision { est: other, ..d }).err(),
        Some(Error::InconsistentLog)
    );
    // Own ELECT not contained in own CONT is an inconsistent own log.
    let bad_elect = [
        (
            six().ids[0],
            ValueElect {
                round: 0,
                value: val(9),
            },
        ),
        (six().ids[0], cont(0, &[a, b])),
        (six().ids[0], no),
        (
            six().ids[0],
            ValueInit {
                round: 1,
                value: est,
            },
        ),
    ];
    assert_eq!(restore(&bad_elect, d).err(), Some(Error::InconsistentLog));
}

#[test]
fn cob_5_recovery_keeps_yes_after_later_cont_and_relaying_no() {
    let [a, b] = [val(0), val(1)];
    let mut node = engine(0);
    node.add_valid_value(SLOT, a).unwrap();
    for body in [
        ValueElect { round: 0, value: a },
        ValueFinish { round: 0, value: a },
    ] {
        for i in 1..=4 {
            node.receive(&frame(i, SLOT, body.clone())).unwrap();
        }
    }
    assert_eq!(codes(&node.add_valid_value(SLOT, b).unwrap()), [9]);
    let no = BinaryMessage::Init {
        round: 0,
        bit: false,
    }
    .into_body(0);
    for i in 1..=2 {
        node.receive(&frame(i, SLOT, no.clone())).unwrap();
    }
    let mut own: Vec<_> = node
        .stored_messages()
        .iter()
        .filter_map(|f| {
            let m = ParsedFrame::parse(f, &|_| false).unwrap().message;
            (m.sender == six().ids[0]).then_some((m.sender, m.body))
        })
        .collect();
    own.reverse();
    assert!(own.contains(&(six().ids[0], no)));
    let recover =
        |votes: &[_]| ValueRun::from_stored_messages(uniform(0), votes, &[a, b], &[], &[]);
    let (run, due) = recover(&own).unwrap();
    assert!(due.is_empty());
    let mut q = run.question(0).unwrap().clone();
    assert_eq!(q.input(false), Err(Error::ConflictingInput));
    assert!(!q.input(true).unwrap().changed);

    // A CONT without an own FINISH breaks the tie in favour of no.
    own.retain(|(_, m)| !matches!(m, ValueFinish { .. }));
    let (run, _) = recover(&own).unwrap();
    assert!(
        !run.question(0)
            .unwrap()
            .clone()
            .input(false)
            .unwrap()
            .changed
    );
    own.retain(|(_, m)| !matches!(m, ValueCont { .. }));
    let (run, _) = recover(&own).unwrap();
    assert!(
        !run.question(0)
            .unwrap()
            .clone()
            .input(true)
            .unwrap()
            .changed
    );
    own.retain(|(_, m)| !matches!(m, MessageBody::BinaryInit { bit: true, .. }));
    assert_eq!(recover(&own).err(), Some(Error::InconsistentLog));
}

#[test]
fn cob_5_recovery_stops_binary_relays_at_the_deciding_round() {
    let a = val(0);
    for votes in [5, 4] {
        let mut mail = Vec::new();
        for &id in &six().ids[1..=5] {
            mail.push((id, ValueFinish { round: 0, value: a }));
            mail.push((id, answer(1, false)));
        }
        for &id in &six().ids[1..=votes] {
            mail.push((id, answer(0, true)));
        }
        let (run, due) = ValueRun::from_stored_messages(uniform(0), &mail, &[a], &[], &[]).unwrap();
        assert_eq!(run.result(), Some((a, 0)));
        assert_eq!(due, [answer(0, true), ValueFinish { round: 0, value: a }]);
        assert_eq!(run.question(1).unwrap().finish(six().ids[0]), None);
    }
}

#[test]
fn cob_19_newcomer_ratifies_on_proof_without_entering_any_round() {
    let ids = &six().ids;
    let newcomer = view(ids[0], vec![subset(&ids[1..], 1, 4)]);
    let mut run = ValueRun::new(newcomer);
    let a = val(0);
    for body in [
        answer(0, false),
        answer(1, true),
        ValueFinish { round: 1, value: a },
    ] {
        for i in 1..=3 {
            let sent = deliver(&mut run, i, body.clone()).sent;
            assert!(sent.iter().all(|m| m == &body));
        }
        // A local relay is outside every subset and cannot supply vote four.
        if let MessageBody::BinaryFinish { cob10_round, .. } = body {
            assert_eq!(run.question(cob10_round).unwrap().output(), None);
        }
        deliver(&mut run, 4, body);
    }
    assert!(run.add_valid_value(a).unwrap().sent.is_empty());
    assert_eq!(run.result(), Some((a, 1)));
    for r in 0..=1 {
        assert_eq!(run.question(r).unwrap().current_round(), None);
    }
    assert!(run.values(1).unwrap().is_empty());
}

#[test]
fn cob_5_cob_10_unordered_recovery_both_coins_and_late_lower_rank() {
    let mut nodes = std::array::from_fn(|i| {
        ValueEngine::new(pair_view(i), &six().keys[i], &six().public[..2]).unwrap()
    });
    let coin = [0x81; 48];
    let mut candidates = [val(0), val(1), val(2), val(3)];
    candidates.sort_by_key(|v| v.rank(&coin));
    let [lower, est, other, higher] = candidates;
    let votes = std::array::from_fn(|i| {
        let votes = nodes[i].add_valid_value(SLOT, other).unwrap();
        assert!(nodes[i].add_valid_value(SLOT, est).unwrap().is_empty());
        votes
    });
    exchange(&mut nodes, votes);
    let answers = std::array::from_fn(|i| {
        assert_eq!(nodes[i].awaiting_binary_coins(SLOT), [(0, 0)]);
        restart(i, &nodes[i]);
        nodes[i].supply_binary_coin(SLOT, 0, 0, false).unwrap()
    });
    exchange(&mut nodes, answers);
    let next = std::array::from_fn(|i| {
        assert_eq!(nodes[i].awaiting_value_coins(SLOT), [0]);
        assert_eq!(
            nodes[i].stored_binary_coins(),
            &[(
                SLOT,
                0,
                CoinDecision {
                    round: 0,
                    coin: false,
                    est: false
                }
            )]
        );
        restart(i, &nodes[i]);
        let out = nodes[i].supply_value_coin(SLOT, 0, coin).unwrap();
        assert_eq!(codes(&out), [6]);
        assert_eq!(
            read(i, &out[0].frame).body,
            ValueInit {
                round: 1,
                value: est
            }
        );
        out
    });
    let delayed = std::array::from_fn(|i| {
        let mut out = nodes[i].add_valid_value(SLOT, lower).unwrap();
        assert_eq!(codes(&out), [9, 6]);
        assert_eq!(
            read(i, &out[1].frame).body,
            ValueInit {
                round: 1,
                value: lower
            }
        );
        let high = nodes[i].add_valid_value(SLOT, higher).unwrap();
        assert_eq!(codes(&high), [9]);
        out.extend(high);
        let d = nodes[i].run(SLOT).unwrap().decision(0).unwrap();
        assert_eq!((d.est, d.coin), (est, coin));
        check_late_value(i, &nodes[i], lower, est, higher);
        out
    });
    exchange(&mut nodes, next);
    let yes = std::array::from_fn(|i| {
        assert_eq!(nodes[i].awaiting_binary_coins(SLOT), [(1, 0)]);
        restart(i, &nodes[i]);
        nodes[i].supply_binary_coin(SLOT, 1, 0, true).unwrap()
    });
    exchange(&mut nodes, yes);
    exchange(&mut nodes, delayed);
    for (i, node) in nodes.iter().enumerate() {
        assert_eq!(node.result(SLOT), Some((est, 1)));
        restart(i, node);
    }
}

fn scramble(node: &ValueEngine<'_>) -> Vec<Vec<u8>> {
    let mut order = Schedule(0x928);
    let mut pool = node.stored_messages().to_vec();
    std::iter::from_fn(|| order.pop(&mut pool)).collect()
}

fn restart(i: usize, node: &ValueEngine<'_>) {
    let frames = scramble(node);
    let mut binary = node.stored_binary_coins().to_vec();
    binary.reverse();
    let mut decisions = node.stored_value_coins().to_vec();
    decisions.reverse();
    let (restored, due) = ValueEngine::from_stored_messages(
        pair_view(i),
        &six().keys[i],
        &six().public,
        &frames,
        node.stored_valid_values(),
        &binary,
        &decisions,
    )
    .unwrap();
    assert!(due.is_empty());
    assert_eq!(restored.stored_messages(), frames);
    assert_eq!(restored.stored_binary_coins(), binary);
    assert_eq!(restored.stored_value_coins(), decisions);
    assert_eq!(restored.stored_valid_values(), node.stored_valid_values());
    assert_eq!(restored.run(SLOT), node.run(SLOT));
}

fn check_late_value(i: usize, node: &ValueEngine<'_>, lower: Value, est: Value, higher: Value) {
    let frames = scramble(node);
    let restore = |frames: &[Vec<u8>], decisions: &[(u64, ValueCoinDecision)]| {
        ValueEngine::from_stored_messages(
            pair_view(i),
            &six().keys[i],
            &six().public,
            frames,
            node.stored_valid_values(),
            node.stored_binary_coins(),
            decisions,
        )
    };
    let decisions = node.stored_value_coins();
    let d = decisions[0].1;
    let pass = ValueInit {
        round: 1,
        value: lower,
    };
    let mut partial = frames.clone();
    partial.retain(|f| ParsedFrame::parse(f, &|_| false).unwrap().message.body != pass);
    assert_eq!(partial.len() + 1, frames.len());
    let mut duplicates = partial.clone();
    for sender in [i, 1 - i] {
        let vote = answer(0, false);
        let resigned = frame(sender, SLOT, vote);
        assert!(!partial.contains(&resigned));
        duplicates.push(resigned);
    }
    let (restored, due) = restore(&duplicates, decisions).unwrap();
    assert_eq!(codes(&due), [6]);
    assert_eq!(read(i, &due[0].frame).body, pass);
    assert_eq!(restored.run(SLOT).unwrap().decision(0), Some(&d));
    assert_eq!(restored.run(SLOT), node.run(SLOT));
    partial.push(due[0].frame.clone());
    assert_eq!(restored.stored_messages(), partial);
    restart(i, &restored);

    // Independent of the engine, the pure run consumes the same unordered
    // votes and decisions, even with both step 6 INITs missing.
    let votes: Vec<_> = frames
        .iter()
        .filter_map(|f| {
            let m = ParsedFrame::parse(f, &|_| false).unwrap().message;
            (!matches!(m.body, ValueInit { round: 1, .. })).then_some((m.sender, m.body))
        })
        .collect();
    let binary: Vec<_> = node
        .stored_binary_coins()
        .iter()
        .map(|&(_, r, d)| (r, d))
        .collect();
    let (run, due) = ValueRun::from_stored_messages(
        pair_view(i),
        &votes,
        &node.stored_valid_values()[&SLOT],
        &binary,
        &[d],
    )
    .unwrap();
    assert_eq!(
        due,
        [
            ValueInit {
                round: 1,
                value: est
            },
            pass
        ]
    );
    assert_eq!(Some(&run), node.run(SLOT));

    for sender in [i, 1 - i] {
        let mut forged = frame(sender, SLOT, answer(0, false));
        *forged.last_mut().unwrap() ^= 1;
        let mut bad = frames.clone();
        bad.push(forged);
        assert!(matches!(restore(&bad, decisions), Err(Error::Signature(_))));
    }
    for bad in [
        ValueCoinDecision { est: higher, ..d },
        ValueCoinDecision { est: val(20), ..d },
        ValueCoinDecision { round: 1, ..d },
        ValueCoinDecision {
            round: u32::MAX,
            ..d
        },
    ] {
        assert!(matches!(
            restore(&frames, &[(SLOT, bad)]),
            Err(Error::InconsistentLog)
        ));
    }
    assert!(matches!(
        restore(&frames, &[(SLOT, d), (SLOT, d)]),
        Err(Error::InconsistentLog)
    ));
    // A higher-ranked INIT may have been a relay whose peer votes were lost.
    let mut relayed = frames.clone();
    relayed.push(frame(
        i,
        SLOT,
        ValueInit {
            round: 1,
            value: higher,
        },
    ));
    assert!(restore(&relayed, decisions).is_ok());
    for kind in [9, 12, 13] {
        let mut missing = frames.clone();
        missing.retain(|f| {
            let m = ParsedFrame::parse(f, &|_| false).unwrap().message;
            m.sender == six().ids[i] || m.body.type_code() != kind
        });
        let (restored, _) = restore(&missing, decisions).unwrap();
        assert_eq!(restored.run(SLOT).unwrap().decision(0), Some(&d));
    }
}

#[test]
fn cob_10_self_deliveries_and_post_result_inputs_are_inert() {
    let a = val(0);
    let messages = [
        ValueInit { round: 1, value: a },
        ValueElect { round: 0, value: a },
        ValueFinish { round: 0, value: a },
        cont(0, &[a, val(1)]),
        BinaryMessage::Init {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Aux {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::One,
        }
        .into_body(1),
        answer(1, true),
    ];
    let mut run = ValueRun::new(uniform(0));
    let empty = run.clone();
    for msg in &messages {
        assert_eq!(deliver(&mut run, 0, msg.clone()), Transition::default());
    }
    assert_eq!(run, empty);
    run.add_valid_value(a).unwrap();
    quorum(&mut run, answer(0, true));
    quorum(&mut run, ValueFinish { round: 0, value: a });
    assert_eq!(run.result(), Some((a, 0)));
    // A new matching signature is the only permitted post-result change.
    let late = deliver(&mut run, 5, ValueFinish { round: 0, value: a });
    assert_eq!(
        late,
        Transition {
            changed: true,
            ..Transition::default()
        }
    );
    assert_eq!(run.result(), Some((a, 0)));
    let before = run.clone();
    for msg in messages {
        assert_eq!(deliver(&mut run, 5, msg), Transition::default());
    }
    assert_eq!(run.add_valid_value(val(2)).unwrap(), Transition::default());
    assert_eq!(
        run.supply_binary_coin(1, 0, true),
        Err(Error::UnexpectedCoin)
    );
    for round in [0, u32::MAX] {
        assert_eq!(
            run.supply_value_coin(round, [1; 48]),
            Err(Error::UnexpectedCoin)
        );
    }
    assert_eq!(run, before);
}

#[test]
fn cob_10_last_round_can_finish_but_a_value_coin_cannot_advance() {
    let round = u32::MAX;
    let a = val(0);
    let b = val(1);
    let mut run = ValueRun::new(uniform(0));
    quorum(&mut run, ValueInit { round, value: a });
    assert_eq!(
        quorum(&mut run, ValueElect { round, value: a }),
        [ValueFinish { round, value: a }]
    );
    let mut finish = run.clone();
    assert_eq!(
        quorum(&mut finish, ValueFinish { round, value: a }),
        [BinaryMessage::Init {
            round: 0,
            bit: true
        }
        .into_body(round)]
    );
    for msg in [
        BinaryMessage::Init {
            round: 0,
            bit: true,
        },
        BinaryMessage::Aux {
            round: 0,
            bit: true,
        },
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::One,
        },
    ] {
        let body = msg.into_body(round);
        assert_eq!(read(1, &frame(1, SLOT, body.clone())).body, body);
        quorum(&mut finish, body);
    }
    assert_eq!(finish.awaiting_binary_coins(), [(round, 0)]);
    finish.supply_binary_coin(round, 0, true).unwrap();
    quorum(&mut finish, answer(round, true));
    assert_eq!(finish.question(round).unwrap().output(), Some(true));
    // A sparse proof still cannot bypass any earlier question.
    assert_eq!(finish.result(), None);

    quorum(&mut run, ValueInit { round, value: b });
    quorum(&mut run, cont(round, &[a, b]));
    quorum(&mut run, answer(round, false));
    assert_eq!(run.awaiting_value_coins(), [round]);
    let before = run.clone();
    assert_eq!(
        run.supply_value_coin(round, [0; 48]),
        Err(Error::InvalidRound)
    );
    assert_eq!(run, before);
}

#[test]
fn cob_5_unordered_store_rejects_incomparable_conts_and_conflicting_votes() {
    let [a, b, c] = [val(0), val(1), val(2)];
    for i in [0, 1] {
        for votes in [
            vec![cont(0, &[a, b, c]), cont(0, &[a, b]), cont(0, &[a, c])],
            vec![
                ValueElect { round: 0, value: a },
                ValueElect { round: 0, value: b },
            ],
            vec![
                ValueFinish { round: 0, value: b },
                ValueFinish { round: 0, value: a },
            ],
            vec![answer(0, false), answer(0, true)],
        ] {
            let frames: Vec<_> = votes.into_iter().map(|m| frame(i, SLOT, m)).collect();
            assert!(matches!(
                ValueEngine::from_stored_messages(
                    uniform(0),
                    &six().keys[0],
                    &six().public,
                    &frames,
                    &BTreeMap::new(),
                    &[],
                    &[],
                ),
                Err(Error::InconsistentLog)
            ));
        }
    }
}

#[test]
fn cob_5_failed_signing_preserves_the_run_votes_and_both_coins() {
    let mut wrong = signature::keygen_from_seed(MlDsa87, &[42; 32]).unwrap();
    wrong.public_key.clone_from(&six().keys[0].public_key);
    let mut empty = ValueEngine::new(pair_view(0), &wrong, &six().public).unwrap();
    assert!(matches!(
        empty.add_valid_value(SLOT, val(0)),
        Err(Error::Signature(_))
    ));
    assert!(empty.stored_valid_values().is_empty());
    assert!(empty.run(SLOT).is_none());
    assert!(matches!(
        empty.receive(&frame(
            1,
            SLOT,
            ValueInit {
                round: 1,
                value: val(0)
            }
        )),
        Err(Error::Signature(_))
    ));
    assert!(empty.stored_messages().is_empty());
    assert!(empty.run(SLOT).is_none());

    let mut nodes = std::array::from_fn(|i| {
        let mut node = ValueEngine::new(pair_view(i), &six().keys[i], &six().public).unwrap();
        node.add_valid_value(SLOT, val(0)).unwrap();
        node.add_valid_value(SLOT, val(1)).unwrap();
        node
    });
    let batch = std::array::from_fn(|i| {
        vec![Outbound {
            recipient: None,
            frame: nodes[i].stored_messages()[0].clone(),
        }]
    });
    exchange(&mut nodes, batch);
    for binary in [true, false] {
        let n = &nodes[0];
        let (mut restored, due) = ValueEngine::from_stored_messages(
            pair_view(0),
            &wrong,
            &six().public,
            n.stored_messages(),
            n.stored_valid_values(),
            n.stored_binary_coins(),
            n.stored_value_coins(),
        )
        .unwrap();
        assert!(due.is_empty());
        let result = if binary {
            restored.supply_binary_coin(SLOT, 0, 0, false)
        } else {
            restored.supply_value_coin(SLOT, 0, [3; 48])
        };
        assert!(matches!(result, Err(Error::Signature(_))));
        assert_eq!(restored.run(SLOT), n.run(SLOT));
        assert_eq!(restored.stored_valid_values(), n.stored_valid_values());
        assert_eq!(restored.stored_messages(), n.stored_messages());
        assert_eq!(restored.stored_binary_coins(), n.stored_binary_coins());
        assert_eq!(restored.stored_value_coins(), n.stored_value_coins());
        if binary {
            let batch =
                std::array::from_fn(|i| nodes[i].supply_binary_coin(SLOT, 0, 0, false).unwrap());
            exchange(&mut nodes, batch);
        }
    }
}

#[test]
fn cob_5_recovery_follows_newly_confirmed_inits_across_decided_rounds() {
    let v = view(six().ids[0], vec![subset(&six().ids[..3], 0, 2)]);
    let mut node = ValueEngine::new(v.clone(), &six().keys[0], &six().public[1..2]).unwrap();
    let coin = [19; 48];
    let mut values = [val(0), val(1), val(2)];
    values.sort_by_key(|v| v.rank(&coin));
    let [lower, est, other] = values;
    let mut pair = [est, other];
    pair.sort();
    for value in pair {
        node.add_valid_value(SLOT, value).unwrap();
    }
    for round in 0..=1 {
        if round > 0 {
            for value in pair {
                node.receive(&frame(1, SLOT, ValueInit { round, value }))
                    .unwrap();
            }
        }
        node.receive(&frame(1, SLOT, cont(round, &pair))).unwrap();
        node.receive(&frame(1, SLOT, answer(round, false))).unwrap();
        node.supply_value_coin(SLOT, round, coin).unwrap();
    }
    // The newly known validator's INIT is on disk before either coin
    // is loaded. Its relay reaches strong support in round one.
    let mut frames = scramble(&node);
    let incoming = frame(
        2,
        SLOT,
        ValueInit {
            round: 1,
            value: lower,
        },
    );
    frames.insert(0, incoming.clone());
    let mut decisions = node.stored_value_coins().to_vec();
    decisions.reverse();
    let (restored, due) = ValueEngine::from_stored_messages(
        v.clone(),
        &six().keys[0],
        &six().public,
        &frames,
        node.stored_valid_values(),
        &[],
        &decisions,
    )
    .unwrap();
    assert_eq!(codes(&due), [6, 9, 6]);
    values.sort();
    assert_eq!(
        due.iter()
            .map(|o| read(0, &o.frame).body)
            .collect::<Vec<_>>(),
        [
            ValueInit {
                round: 1,
                value: lower
            },
            cont(1, &values),
            ValueInit {
                round: 2,
                value: lower
            }
        ]
    );
    for r in 0..=1 {
        assert_eq!(restored.run(SLOT).unwrap().decision(r).unwrap().est, est);
    }
    let (mut again, due) = ValueEngine::from_stored_messages(
        v,
        &six().keys[0],
        &six().public,
        &scramble(&restored),
        restored.stored_valid_values(),
        &[],
        &decisions,
    )
    .unwrap();
    assert!(due.is_empty());
    assert!(again.receive(&incoming).unwrap().is_empty());
    assert_eq!(again.run(SLOT), restored.run(SLOT));
}

#[test]
fn review_proof() {
    let a = val(0);
    let mut proof = Vec::new();
    for i in 1..=5 {
        proof.push(frame(i, SLOT, answer(0, true)));
        proof.push(frame(i, SLOT, ValueFinish { round: 0, value: a }));
    }
    let valid = BTreeMap::from([(SLOT, BTreeSet::from([a]))]);
    let recover = |frames: &[Vec<u8>]| {
        ValueEngine::from_stored_messages(
            uniform(0),
            &six().keys[0],
            &six().public,
            frames,
            &valid,
            &[],
            &[],
        )
        .unwrap()
    };
    let (engine, due) = recover(&proof);
    assert_eq!(engine.result(SLOT), Some((a, 0)));
    assert_eq!(codes(&due), [12, 8]);
    assert!(recover(engine.stored_messages()).1.is_empty());
}

#[test]
fn recovery_relays_missing_earlier_no_before_deciding_yes_and_value() {
    let a = val(0);
    let mut proof = Vec::new();
    for &id in &six().ids[1..] {
        for body in [
            answer(0, false),
            answer(1, true),
            ValueFinish { round: 1, value: a },
            answer(2, false),
        ] {
            proof.push((id, body));
        }
    }
    let (run, due) = ValueRun::from_stored_messages(uniform(0), &proof, &[a], &[], &[]).unwrap();
    assert_eq!(run.result(), Some((a, 1)));
    assert_eq!(
        due,
        [
            answer(0, false),
            answer(1, true),
            ValueFinish { round: 1, value: a }
        ]
    );
    assert_eq!(run.question(2).unwrap().finish(six().ids[0]), None);
}

#[test]
fn decided_value_run_adds_only_matching_finish_signatures_without_new_outputs() {
    let mut n = engine(0);
    let value = val(1);
    n.add_valid_value(SLOT, value).unwrap();
    for body in [answer(0, true), ValueFinish { round: 0, value }] {
        for i in 1..=4 {
            n.receive(&frame(i, SLOT, body.clone())).unwrap();
        }
    }
    assert_eq!(n.result(SLOT), Some((value, 0)));
    let before = n.stored_messages().len();
    for body in [
        answer(0, false),
        ValueFinish {
            round: 0,
            value: val(2),
        },
    ] {
        assert!(n.receive(&frame(5, SLOT, body)).unwrap().is_empty());
    }
    assert_eq!(n.stored_messages().len(), before);
    for body in [answer(0, true), ValueFinish { round: 0, value }] {
        let late = frame(5, SLOT, body);
        for _ in 0..2 {
            assert!(n.receive(&late).unwrap().is_empty());
        }
        assert_eq!(n.stored_messages().last(), Some(&late));
    }
    assert_eq!(n.stored_messages().len(), before + 2);
    assert_eq!(n.result(SLOT), Some((value, 0)));
}
