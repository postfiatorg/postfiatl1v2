use super::*;
use crate::v2::view::SharedSubsetImpact;
use crate::v2::view::{safe_replacement_bound, view_change_report, within_replacement_bound};
use crate::v2::wire::{
    DontHaveRequest as Request, ValidatorId, COBALT_SIGNATURE_CONTEXT, MESSAGE_TAG,
};

fn cursor(first_slot: u64, first_time: u64, senders: Vec<ValidatorId>) -> MessageBody {
    GetMessages {
        first_slot,
        first_time,
        start: 0,
        mark: Digest([0; 48]),
        senders,
    }
}

#[test]
fn appendix_a_sync_layout_unsigned_keys_and_fixed_engine_isolation() {
    let ids = &six().ids;
    let owner = ids[1];
    let mut broadcast = BroadcastEngine::new(uniform(0), &six().keys[0], &[], &|_| true).unwrap();
    let mut binary = BinaryEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let mut value = ValueEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let signed = uniform(1).sign(&six().keys[1]).unwrap();
    let mut senders = ids[..2].to_vec();
    senders.sort();
    let mut fields = [7u64.to_be_bytes(), STEP.to_be_bytes()].concat();
    fields.extend(2u16.to_be_bytes());
    for id in &senders {
        fields.extend(id.0);
    }
    fields.push(1);
    fields.extend(START.0);
    let offset = 4 + chain().encode().len() + 32 + 8;
    for (kind, body, bytes) in [
        (20, GetView(owner), owner.0.to_vec()),
        (21, View(signed.clone()), signed.encode()),
        (
            24,
            GetMessages {
                first_slot: 7,
                first_time: STEP,
                senders: senders.clone(),
                start: 1,
                mark: START,
            },
            fields.clone(),
        ),
        (
            25,
            DontHave(Request::GetMessages {
                first_slot: 7,
                first_time: STEP,
                start: 1,
                mark: START,
                senders,
            }),
            [vec![24], fields].concat(),
        ),
        (
            25,
            DontHave(Request::GetView(owner)),
            [vec![20], owner.0.to_vec()].concat(),
        ),
        (
            25,
            DontHave(Request::GetKey(owner)),
            [vec![26], owner.0.to_vec()].concat(),
        ),
        (
            25,
            DontHave(Request::GetAmendment(START)),
            [vec![22], START.0.to_vec()].concat(),
        ),
        (
            31,
            Portion {
                request_digest: START,
                count: 0x102,
                more: 1,
            },
            [START.0.as_slice(), &[0, 0, 1, 2, 1]].concat(),
        ),
        (26, GetKey(owner), owner.0.to_vec()),
        (27, Key(Box::new(six().public[2])), six().public[2].to_vec()),
    ] {
        let mut msg = Message {
            chain: chain(),
            sender: owner,
            slot: 0,
            body,
        };
        let signed = !matches!(kind, 26 | 27);
        let encoded = msg.encode(signed.then_some(&six().keys[1])).unwrap();
        let key = signed.then_some(six().public[1].as_slice());
        assert_eq!(encoded[offset], kind);
        assert_eq!(&encoded[offset + 1..offset + 1 + bytes.len()], bytes);
        assert_eq!(
            encoded.len(),
            offset + 1 + bytes.len() + usize::from(signed) * ML_DSA_87_SIGNATURE_BYTES
        );
        assert_eq!(Message::decode(&encoded, key, &|_| true).unwrap(), msg);
        let rejected = Err(Error::UnsupportedType(kind));
        assert_eq!(broadcast.receive(&encoded), rejected);
        assert_eq!(binary.receive(&encoded), rejected);
        assert_eq!(value.receive(&encoded), rejected);
        msg.slot = 1;
        assert_eq!(msg.payload(), Err(Error::WrongSlot));
        let mut bad = encoded.clone();
        bad[offset - 1] = 1;
        assert_eq!(parse(&bad), Err(Error::WrongSlot));
        if signed {
            assert_eq!(
                Message::decode(&encoded, None, &|_| true),
                Err(Error::WrongSigner)
            );
        } else {
            let mut extra = encoded;
            extra.extend([0; ML_DSA_87_SIGNATURE_BYTES]);
            let len = (extra.len() - 4) as u32;
            extra[..4].copy_from_slice(&len.to_be_bytes());
            assert_eq!(parse(&extra), Err(Error::TrailingBytes));
        }
    }
}

#[test]
fn cursor_and_dont_have_reject_noncanonical_fields() {
    let mut ids = six().ids[..2].to_vec();
    ids.sort();
    let mut msg = read(1, &frame(1, 0, cursor(1, 0, ids.clone())));
    for (k, t, peers, err) in [
        (0, 0, vec![], Error::WrongSlot),
        (1, 1, vec![], Error::InvalidTime),
        (1, STEP, vec![ids[0]; 2], Error::InvalidValueSet),
        (1, STEP, vec![ids[1], ids[0]], Error::InvalidValueSet),
        (1, STEP, vec![ids[0]; 65536], Error::Length),
    ] {
        for body in [
            cursor(k, t, peers.clone()),
            DontHave(Request::GetMessages {
                first_slot: k,
                first_time: t,
                start: 0,
                mark: Digest([0; 48]),
                senders: peers,
            }),
        ] {
            msg.body = body;
            assert_eq!(msg.payload(), Err(err.clone()));
        }
    }
    let offset = 4 + chain().encode().len() + 32 + 8 + 1;
    let mut bad = frame(1, 0, DontHave(Request::GetKey(ids[0])));
    for kind in [0, 1, 21, 23, 25, 27, 28] {
        bad[offset] = kind;
        assert_eq!(parse(&bad), Err(Error::UnsupportedType(kind)));
    }
    let mut bad = frame(1, 0, cursor(1, 0, ids.clone()));
    bad[offset + 18..offset + 50].copy_from_slice(&ids[1].0);
    assert_eq!(parse(&bad), Err(Error::InvalidValueSet));
    bad[offset + 16..offset + 18].copy_from_slice(&u16::MAX.to_be_bytes());
    assert_eq!(parse(&bad), Err(Error::Length));
}

#[test]
fn forwarded_views_check_both_signatures_and_only_advance_peer_numbers() {
    let mut n = solo();
    let ids = &six().ids;
    let before = n.stored_state();
    let first = uniform(1);
    let mut later = first.clone();
    later.number += 1;
    let body = View(later.clone().sign(&six().keys[1]).unwrap());
    let bytes = frame(2, 0, body.clone());
    assert_eq!(
        Message::decode(&bytes, Some(&six().public[2]), &|_| true),
        Err(Error::WrongSigner)
    );
    assert_eq!(
        Message::decode_with_view_key(
            &bytes,
            Some(&six().public[2]),
            Some(&six().public[1]),
            &|_| true
        )
        .unwrap()
        .body,
        body
    );
    let mut bad = bytes.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(matches!(n.receive(&bad), Err(Error::Signature(_))));
    // Sign a corrupted inner view with the correct outer sender.
    let end = bytes.len() - ML_DSA_87_SIGNATURE_BYTES;
    bad[end - 1] ^= 1;
    let message = [MESSAGE_TAG.as_bytes(), &[0], &bad[4..end]].concat();
    let sig = signature::sign(
        MlDsa87,
        &six().keys[2].private_key,
        COBALT_SIGNATURE_CONTEXT,
        &message,
    )
    .unwrap();
    bad[end..].copy_from_slice(&sig);
    assert!(matches!(n.receive(&bad), Err(Error::Signature(_))));
    assert_eq!(before, n.stored_state());
    n.receive(&bytes).unwrap();
    n.receive(&frame(1, 0, View(first.sign(&six().keys[1]).unwrap())))
        .unwrap();
    n.receive(&frame(1, 0, View(uniform(0).sign(&six().keys[0]).unwrap())))
        .unwrap();
    assert_eq!(n.signed_views()[&ids[1]].view(), &later);
    assert_eq!(n.signed_views()[&ids[0]], before.signed_views[&ids[0]]);
    assert_eq!(n.stored_state().views, before.views);
    let snapshot = n.stored_state();
    let (mut n, _) =
        SlotsEngine::from_stored_state(genesis(), &six().keys[0], &[], &snapshot, &|_| true)
            .unwrap();
    let answer = n.receive(&frame(5, 0, GetView(ids[1]))).unwrap();
    assert_eq!(answer[0].recipient, Some(ids[5]));
    assert_eq!(
        Message::decode_with_view_key(
            &answer[0].frame,
            Some(&six().public[0]),
            Some(&six().public[1]),
            &|_| true
        )
        .unwrap()
        .body,
        body
    );
    assert_eq!(n.stored_state(), snapshot);
}

#[test]
fn unsigned_key_discovery_cannot_install_unreferenced_keys() {
    let ids = &six().ids;
    let mut n = SlotsEngine::new(
        view(ids[0], vec![subset(&ids[..2], 0, 2)]),
        &six().keys[0],
        &[],
        genesis(),
        &|_| true,
    )
    .unwrap();
    let before = n.stored_state();
    let key = |i: usize| frame(5, 0, Key(Box::new(six().public[i])));
    let answer = n.receive(&frame(5, 0, GetKey(ids[0]))).unwrap();
    assert_eq!(answer[0].recipient, Some(ids[5]));
    assert_eq!(
        read(0, &answer[0].frame).body,
        Key(Box::new(six().public[0]))
    );
    let answer = n.receive(&frame(5, 0, GetKey(ids[3]))).unwrap();
    assert_eq!(
        read(0, &answer[0].frame).body,
        DontHave(Request::GetKey(ids[3]))
    );
    n.receive(&key(3)).unwrap();
    assert_eq!(n.stored_state(), before);
    n.receive(&key(1)).unwrap();
    assert_eq!(*n.known_keys()[&ids[1]], six().public[1]);
    let request = n.get_key_request(ids[2]).unwrap();
    assert_eq!(read(0, &request).body, GetKey(ids[2]));
    n.receive(&key(3)).unwrap();
    n.receive(&key(2)).unwrap();
    assert!(!n.known_keys().contains_key(&ids[3]));
    assert_eq!(*n.known_keys()[&ids[2]], six().public[2]);
    let mut bad = n.stored_state();
    bad.known_keys.insert(ids[2], Box::new(six().public[3]));
    assert!(matches!(restore(0, &bad), Err(Error::InvalidKey)));
}

#[test]
fn asymmetric_requests_are_stateless_and_sync_only_requested_agreement_mail() {
    let ids = &six().ids;
    let mut n = node(0, view(ids[0], vec![subset(&ids[..4], 1, 3)]));
    let a = fee(1, START, 1);
    let d = a.digest().unwrap();
    n.receive(&frame(1, 1, accept(val(&a, STEP)))).unwrap();
    n.receive(&frame(2, 1, accept(val(&a, STEP)))).unwrap();
    n.receive(&frame(1, 0, Amendment(a.clone()))).unwrap();
    n.propose(a).unwrap();
    n.tick(2 * STEP).unwrap();
    for i in [1, 2] {
        n.receive(&frame(i, 0, check(2 * STEP, &[]))).unwrap();
        n.receive(&frame(i, 2, finish(true))).unwrap();
    }
    let snapshot = n.stored_state();
    for (req, expected) in [
        (GetView(ids[0]), View(n.signed_views()[&ids[0]].clone())),
        (GetView(ids[4]), DontHave(Request::GetView(ids[4]))),
        (GetAmendment(START), DontHave(Request::GetAmendment(START))),
        (GetAmendment(d), Amendment(fee(1, START, 1))),
    ] {
        let mut bytes = frame(5, 0, req);
        let answer = n.receive(&bytes).unwrap();
        assert_eq!(answer.len(), 1);
        assert_eq!(answer[0].recipient, Some(ids[5]));
        assert_eq!(read(0, &answer[0].frame).body, expected);
        *bytes.last_mut().unwrap() ^= 1;
        assert!(matches!(n.receive(&bytes), Err(Error::Signature(_))));
    }
    for (k, t, peers) in [
        (1, 0, vec![]),
        (1, 0, vec![ids[1]]),
        (2, 2 * STEP, vec![ids[2]]),
    ] {
        let mut bytes = frame(5, 0, cursor(k, t, peers.clone()));
        let out = n.receive(&bytes).unwrap();
        let mut expected: Vec<_> = snapshot
            .stored_frames
            .iter()
            .filter(|f| {
                let m = parse(f).unwrap();
                (m.sender == ids[0] || peers.contains(&m.sender))
                    && (m.slot >= k || matches!(m.body,Check {time,..} if time>=t))
            })
            .cloned()
            .collect();
        expected.sort_by_key(|f| {
            let m = parse(f).unwrap();
            if let Check { time, .. } = m.body {
                (true, time, m.digest().unwrap())
            } else {
                (false, m.slot, m.digest().unwrap())
            }
        });
        assert!(!expected.is_empty());
        assert!(out.iter().all(|o| o.recipient == Some(ids[5])));
        assert_eq!(
            out.into_iter().skip(1).map(|o| o.frame).collect::<Vec<_>>(),
            expected
        );
        *bytes.last_mut().unwrap() ^= 1;
        assert!(matches!(n.receive(&bytes), Err(Error::Signature(_))));
    }
    n.receive(&frame(5, 0, DontHave(Request::GetAmendment(d))))
        .unwrap();
    assert_eq!(snapshot, n.stored_state());
}

#[test]
fn report_traverses_both_views_orders_losses_and_checks_overlap() {
    let id = |i| ValidatorId([i; 32]);
    let ids: Vec<_> = (0..14).map(id).collect();
    let old = subset(&ids[1..7], 1, 5);
    let tight = subset(&ids[2..6], 1, 4);
    let smaller = subset(&ids[2..4], 0, 2);
    let common = subset(&ids[3..5], 0, 2);
    let extra = subset(&ids[7..9], 0, 2);
    let current = view(id(0), vec![old.clone(), common.clone()]);
    let proposed = view(
        id(0),
        vec![
            smaller.clone(),
            tight.clone(),
            common.clone(),
            extra.clone(),
        ],
    );
    let known = [
        view(id(1), vec![old.clone(), subset(&ids[9..10], 0, 1)]),
        view(id(2), vec![old.clone(), smaller.clone()]),
        view(id(3), vec![old.clone(), tight.clone()]),
        view(id(4), vec![common]),
        view(id(7), vec![extra, subset(&ids[10..11], 0, 1)]),
        view(id(10), vec![subset(&ids[7..8], 0, 1)]),
    ];
    let report = view_change_report(&current, &proposed, &known).unwrap();
    assert_eq!(
        report.iter().map(|p| p.peer).collect::<Vec<_>>(),
        [1, 3, 2, 5, 6, 8, 9, 4, 7, 10].map(id)
    );
    assert!(report[0].link_lost && report[0].old_linked && !report[0].new_linked);
    assert_eq!(
        report[0].old_shared,
        [SharedSubsetImpact {
            subset: old.clone(),
            liar_limit: 1,
            fail_limit: 1
        }]
    );
    assert!(report[0].new_shared.is_empty());
    assert_eq!(
        report[1].new_shared,
        [SharedSubsetImpact {
            subset: tight,
            liar_limit: 1,
            fail_limit: 0
        }]
    );
    assert_eq!(
        report[2].new_shared,
        [SharedSubsetImpact {
            subset: smaller,
            liar_limit: 0,
            fail_limit: 0
        }]
    );
    assert!(report[1].old_fully_linked && !report[1].new_fully_linked && report[1].full_link_lost);
    assert_eq!(report[3].status, crate::v2::view::ViewStatus::Unknown);
    assert_eq!(safe_replacement_bound(&old), Some(2));
    assert!(within_replacement_bound(&old, &subset(&ids[3..9], 1, 5)));
    assert!(!within_replacement_bound(&old, &subset(&ids[4..10], 1, 5)));
    assert_eq!(safe_replacement_bound(&subset(&ids[..6], 1, 6)), None);
    assert_eq!(
        view_change_report(&current, &uniform(1), &known),
        Err(Error::InvalidView)
    );
}

#[test]
fn pruning_requires_the_exact_ratified_digest_and_time() {
    let a = fee(1, START, 1);
    for listed in [val(&fee(1, START, 2), STEP), val(&a, 2 * STEP)] {
        let mut n = solo();
        ratify_solo(&mut n, &a);
        n.mark_block_final(2 * STEP, [(1, listed)]).unwrap();
        let before = n.stored_state();
        n.prune_finalized().unwrap();
        assert_eq!(n.stored_state(), before);
        assert_eq!(n.first_incomplete_time(), Some(2 * STEP));
    }
}

#[test]
fn pruning_local_coins_checks_and_replaying_a_snapshot_are_idempotent() {
    let mut n = solo();
    let a = fee(1, START, 1);
    ratify_solo(&mut n, &a);
    let proof = n.slot_proof(1).unwrap();
    assert_eq!(proof.frames.len(), 3);
    assert_eq!(proof.keys.len(), 1);
    assert!(!n.stored_coins().is_empty());
    assert_eq!(n.first_incomplete_time(), Some(2 * STEP));
    let before = n.stored_state();
    n.prune_finalized().unwrap();
    assert_eq!(n.stored_state(), before);
    n.mark_block_final(STEP, [(1, val(&a, STEP))]).unwrap();
    n.prune_finalized().unwrap();
    assert!(n.stored_coins().is_empty());
    assert_eq!(n.slot_proof(1).unwrap(), proof);
    assert_eq!(n.stored_messages().len(), 3);
    let b = fee(2, a.digest().unwrap(), 2);
    ratify_solo(&mut n, &b);
    n.prune_finalized().unwrap();
    assert!(n.stored_coins().contains_key(&2));
    n.mark_block_final(2 * STEP, [(2, val(&b, 2 * STEP))])
        .unwrap();
    n.prune_finalized().unwrap();
    assert_eq!(n.stored_messages().len(), 6);
    assert_eq!(n.last_check_t(), Some(2 * STEP));
    let before = n.stored_state();
    n.prune_finalized().unwrap();
    assert_eq!(n.stored_state(), before);
    assert!(n.tick(2 * STEP).unwrap().is_empty());
    assert!(n.propose(a).unwrap().is_empty());
    assert!(n
        .receive(&frame(1, 1, Init(fee(1, START, 3))))
        .unwrap()
        .is_empty());
    assert_eq!(n.stored_state(), before);
    assert_eq!(
        read(0, &n.get_messages_request().unwrap()).body,
        cursor(3, 3 * STEP, vec![])
    );
}

#[test]
fn proof_suffices_and_agrees_after_pruning_with_a_newcomer_and_a_view_change() {
    let ids = &six().ids;
    let mut source = node(0, uniform(0));
    let a = fee(1, START, 7);
    let b = fee(2, a.digest().unwrap(), 9);
    let first = val(&a, STEP);
    let second = val(&b, 2 * STEP);
    source.receive(&frame(1, 1, Init(a.clone()))).unwrap();
    source.tick(2 * STEP).unwrap();
    source
        .receive(&frame(1, 1, accept(val(&fee(1, START, 55), STEP))))
        .unwrap();
    // A later question and a losing value must both be excluded.
    source
        .receive(&frame(
            1,
            1,
            BinaryMessage::Finish { bit: true }.into_body(7),
        ))
        .unwrap();
    for body in [
        ValueFinish {
            round: 1,
            value: first,
        },
        BinaryMessage::Finish { bit: true }.into_body(1),
        finish(false),
        accept(first),
    ] {
        for i in 1..=4 {
            source.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(source.ratified()[&1], first);
    assert!(source.slot_proof(2).is_none());
    proof(&mut source, 2, second);
    source.receive(&frame(1, 0, Amendment(b.clone()))).unwrap();
    let proof = source.slot_proof(1).unwrap();
    assert_eq!((proof.value, proof.round), (first, 1));
    assert_eq!(
        proof.keys.keys().copied().collect::<BTreeSet<_>>(),
        ids[..5].iter().copied().collect()
    );
    assert_eq!(proof.frames.len(), 20);
    for f in &proof.frames {
        let msg = parse(f).unwrap();
        let pk = &proof.keys[&msg.sender];
        assert_eq!(
            Message::decode(f, Some(pk.as_ref()), &|_| true).unwrap(),
            msg
        );
        assert!(
            matches!(
                msg.body,
                BinaryFinish {
                    cob10_round: 0,
                    bit: false,
                    ..
                } | BinaryFinish {
                    cob10_round: 1,
                    bit: true,
                    ..
                } | ValueFinish { round: 1, .. }
            ) || msg.body == accept(first)
        );
    }
    let mut later = view(ids[0], vec![subset(&ids[..4], 1, 3)]);
    later.first_slot = 4;
    later.number += 1;
    assert!(source.install_view(later.clone()).unwrap().is_empty());
    assert_eq!(source.signed_views()[&ids[0]].view(), &later);
    source
        .mark_block_final(2 * STEP, [(1, first), (2, second)])
        .unwrap();
    let ratified = source.ratified().clone();
    let state = source.slot_state().clone();
    source.prune_finalized().unwrap();
    assert_eq!(source.slot_proof(1).unwrap(), proof);
    assert_eq!(source.stored_messages().len(), 35);
    let snapshot = source.stored_state();
    let (mut source, due) =
        SlotsEngine::from_stored_state(genesis(), &six().keys[0], &[], &snapshot, &|_| true)
            .unwrap();
    assert!(due.is_empty());
    assert_eq!(source.stored_state(), snapshot);
    assert_eq!(source.ratified(), &ratified);
    assert_eq!(source.slot_state(), &state);
    assert_eq!(source.last_check_t(), Some(2 * STEP));
    let mut newcomer =
        SlotsEngine::new(uniform(5), &six().keys[5], &[], genesis(), &|_| true).unwrap();
    newcomer
        .mark_block_final(2 * STEP, [(1, first), (2, second)])
        .unwrap();
    let mut peers = ids[..5].to_vec();
    peers.sort();
    assert_eq!(newcomer.missing_view_keys(), peers);
    assert_eq!(
        read(5, &newcomer.get_messages_request().unwrap()).body,
        cursor(1, STEP, vec![])
    );
    for id in newcomer.missing_view_keys() {
        let req = newcomer.get_key_request(id).unwrap();
        let reply = source.receive(&req).unwrap();
        assert_eq!(codes(&reply), [27]);
        newcomer.receive(&reply[0].frame).unwrap();
    }
    assert!(newcomer.missing_view_keys().is_empty());
    let get = newcomer.get_messages_request().unwrap();
    assert_eq!(read(5, &get).body, cursor(1, STEP, peers));
    let mut mail = source.receive(&get).unwrap();
    assert_eq!(
        read(0, &mail.remove(0).frame).body,
        Portion {
            request_digest: read(5, &get).digest().unwrap(),
            count: 35,
            more: 0
        }
    );
    assert_eq!(mail.len(), 35);
    assert!(mail
        .iter()
        .all(|m| m.recipient == Some(ids[5]) && snapshot.stored_frames.contains(&m.frame)));
    mail.reverse();
    let mut asked = BTreeSet::new();
    for m in mail {
        let msg = parse(&m.frame).unwrap();
        assert!(newcomer.known_keys().contains_key(&msg.sender));
        for send in newcomer.receive(&m.frame).unwrap() {
            if let GetAmendment(d) = parse(&send.frame).unwrap().body {
                if asked.insert(d) {
                    let text = source.receive(&send.frame).unwrap();
                    assert_eq!(codes(&text), [23]);
                    newcomer.receive(&text[0].frame).unwrap();
                }
            }
        }
        if msg.slot == 2 {
            assert!(newcomer.ratified().is_empty());
        }
    }
    assert_eq!(asked.len(), 2);
    assert_eq!(source.stored_state(), snapshot);
    assert_eq!(newcomer.ratified(), &ratified);
    assert_eq!(newcomer.slot_state(), &state);
    assert_eq!(newcomer.first_incomplete_time(), Some(3 * STEP));
    newcomer.prune_finalized().unwrap();
    assert_eq!(newcomer.ratified(), &ratified);
    assert_eq!(newcomer.slot_state(), &state);
    for k in 1..=2 {
        assert!(newcomer.slot_proof(k).unwrap().keys.contains_key(&ids[5]));
    }
}

#[test]
fn pruning_keeps_active_fetches_but_drops_text_only_named_by_pruned_checks() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 7);
    let b = fee(2, a.digest().unwrap(), 9);
    let d = b.digest().unwrap();
    n.receive(&frame(1, 1, accept(val(&a, STEP)))).unwrap();
    n.receive(&frame(2, 1, accept(val(&a, STEP)))).unwrap();
    n.receive(&frame(1, 0, check(STEP, &[(2, d)]))).unwrap();
    n.receive(&frame(2, 0, check(STEP, &[(2, d)]))).unwrap();
    let active = frame(1, 0, Amendment(a.clone()));
    let orphan = frame(1, 0, Amendment(b.clone()));
    n.receive(&active).unwrap();
    n.receive(&orphan).unwrap();
    n.mark_block_final(STEP, []).unwrap();
    n.prune_finalized().unwrap();
    assert!(n.stored_messages().contains(&active));
    assert!(!n.stored_messages().contains(&orphan));
    assert!(restart(&mut n, 0, &mut Schedule(111)).is_empty());
    assert_eq!(n.amendment(d), None);
    assert!(n.stored_state().retained_texts.is_empty());
    assert_eq!(n.amendment(a.digest().unwrap()), Some(&a));
    assert!(n
        .receive(&frame(2, 0, check(STEP, &[])))
        .unwrap()
        .is_empty());
    assert_eq!(n.stored_messages().len(), 4);
}

#[test]
fn get_messages_names_active_and_future_views_but_excludes_retired_peers() {
    let ids = &six().ids;
    let mut n = node(0, view(ids[0], vec![subset(&ids[..2], 0, 2)]));
    let next = TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[2..4], 0, 2)]).unwrap();
    assert!(n.install_view(next).unwrap().is_empty());
    let mut peers = ids[1..4].to_vec();
    peers.sort();
    assert_eq!(
        read(0, &n.get_messages_request().unwrap()).body,
        cursor(1, STEP, peers.clone())
    );
    let v = val(&fee(1, START, 1), STEP);
    for body in [accept(v), finish(true), ValueFinish { round: 0, value: v }] {
        n.receive(&frame(1, 1, body)).unwrap();
    }
    // Slot 1 remains active until its final listing and own ACCEPT.
    assert_eq!(
        read(0, &n.get_messages_request().unwrap()).body,
        cursor(2, STEP, peers)
    );
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    assert!(n.active_view_members().contains(&ids[1]));
    n.receive(&frame(1, 0, Amendment(fee(1, START, 1))))
        .unwrap();
    n.prune_finalized().unwrap();
    assert!(n.is_pruned(1));
    assert!(!n.active_view_members().contains(&ids[1]));
    assert!(n.trusts_in_any_view(ids[1]));
    let mut peers = ids[2..4].to_vec();
    peers.sort();
    assert_eq!(
        read(0, &n.get_messages_request().unwrap()).body,
        cursor(2, 2 * STEP, peers)
    );
}

#[test]
fn pruned_second_round_never_reopens_with_missing_peer_mail() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let b = fee(1, START, 2);
    let va = val(&a, STEP);
    let vb = val(&b, STEP);
    n.tick(STEP).unwrap();
    for text in [&b, &a] {
        n.receive(&frame(1, 1, Init(text.clone()))).unwrap();
        for i in 1..=4 {
            n.receive(&frame(i, 1, accept(val(text, STEP)))).unwrap();
        }
    }
    for i in 1..=4 {
        n.receive(&frame(
            i,
            1,
            ValueElect {
                round: 0,
                value: va,
            },
        ))
        .unwrap();
    }
    let mut values = vec![va, vb];
    values.sort();
    let own: Vec<_> = n
        .stored_messages()
        .iter()
        .map(|f| parse(f).unwrap())
        .filter(|m| m.sender == six().ids[0])
        .map(|m| m.body)
        .collect();
    assert!(own.contains(&ValueElect {
        round: 0,
        value: vb
    }));
    assert!(own.contains(&ValueCont { round: 0, values }));
    assert!(own.contains(&BinaryInit {
        cob10_round: 0,
        round: 0,
        bit: false
    }));
    for body in [
        finish(false),
        ValueFinish {
            round: 1,
            value: va,
        },
        BinaryMessage::Finish { bit: true }.into_body(1),
    ] {
        for i in 1..=4 {
            n.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(n.value_run(1).unwrap().result(), Some((va, 1)));
    n.mark_block_final(STEP, [(1, va)]).unwrap();
    n.prune_finalized().unwrap();
    let snapshot = n.stored_state();
    assert_eq!(snapshot.pruned_slots, BTreeMap::from([(1, (va, 1))]));
    assert_eq!(
        snapshot.retained_texts,
        BTreeMap::from([(va.amendment_digest, a.clone())])
    );
    assert_eq!(snapshot.last_pruned_check, Some(STEP));
    assert!(n.amendment(vb.amendment_digest).is_none());
    for all in [false, true] {
        let mut missing = snapshot.clone();
        missing.stored_frames.retain(|f| {
            let m = parse(f).unwrap();
            if all {
                m.sender == six().ids[0]
            } else {
                !(m.sender == six().ids[4]
                    && m.body
                        == ValueFinish {
                            round: 1,
                            value: va,
                        })
            }
        });
        assert_eq!(
            missing
                .stored_frames
                .iter()
                .filter(|f| parse(f).unwrap().body == accept(va))
                .count(),
            if all { 1 } else { 5 }
        );
        let (mut recovered, due) = restore(0, &missing).unwrap();
        assert!(due.is_empty());
        assert_eq!(recovered.ratified()[&1], va);
        assert!(recovered.value_run(1).is_none());
        assert_eq!(recovered.slot_state(), n.slot_state());
        assert_eq!(recovered.slot_proof(1).unwrap().round, 1);
        for body in [
            accept(va),
            ValueFinish {
                round: 1,
                value: va,
            },
            finish(false),
            BinaryMessage::Finish { bit: true }.into_body(1),
            accept(vb),
            finish(true),
            ValueFinish {
                round: 0,
                value: va,
            },
            Init(b.clone()),
            ValueElect {
                round: 0,
                value: va,
            },
        ] {
            for i in 1..=4 {
                assert!(recovered
                    .receive(&frame(i, 1, body.clone()))
                    .unwrap()
                    .is_empty());
            }
        }
        assert!(recovered.value_run(1).is_none());
        assert!(recovered.propose(a.clone()).unwrap().is_empty());
        assert_eq!(recovered.stored_messages().len(), 20);
        assert_eq!(recovered.slot_proof(1).unwrap().frames.len(), 20);
        assert!(restore(0, &recovered.stored_state()).unwrap().1.is_empty());
    }
}

#[test]
fn late_proofs_serve_a_different_view_before_and_after_pruning() {
    let ids = &six().ids;
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    for prune in [false, true] {
        let mut source = node(0, uniform(0));
        source.propose(a.clone()).unwrap();
        proof(&mut source, 1, v);
        assert_eq!(source.ratified()[&1], v);
        if prune {
            source.mark_block_final(STEP, [(1, v)]).unwrap();
            source.prune_finalized().unwrap();
        }
        // Observer 4 requires every one of 0, 1, 5. A quorum of the
        // source's six-member view need not include member 5.
        let mut slow = node(
            4,
            view(ids[4], vec![subset(&[ids[0], ids[1], ids[5]], 0, 3)]),
        );
        let first = source
            .receive(&slow.get_messages_request_for(ids[0]).unwrap())
            .unwrap();
        assert_eq!(first.len(), if prune { 7 } else { 8 });
        for m in first.into_iter().skip(1) {
            slow.receive(&m.frame).unwrap();
        }
        assert!(slow.ratified().is_empty());
        for body in [accept(v), finish(true), ValueFinish { round: 0, value: v }] {
            let f = frame(5, 1, body);
            for _ in 0..2 {
                assert!(source.receive(&f).unwrap().is_empty());
            }
            assert_eq!(
                source.stored_messages().iter().filter(|&x| *x == f).count(),
                1
            );
        }
        let (mut source, _) = restore(0, &source.stored_state()).unwrap();
        let request = slow.get_messages_request_for(ids[0]).unwrap();
        let last = source.receive(&request).unwrap();
        assert_eq!(
            last.iter()
                .filter(|m| parse(&m.frame).unwrap().sender == ids[5])
                .count(),
            3
        );
        for m in last.into_iter().skip(1) {
            slow.receive(&m.frame).unwrap();
        }
        assert_eq!(slow.ratified()[&1], v);
    }
}

#[test]
fn many_questions_and_checks_cross_portions_without_skips() {
    let mut source = node(0, uniform(0));
    let mut slow = node(5, uniform(5));
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    source.propose(a.clone()).unwrap();
    for r in 0..=14 {
        for i in 1..=4 {
            source
                .receive(&frame(
                    i,
                    1,
                    BinaryMessage::Finish { bit: r == 14 }.into_body(r),
                ))
                .unwrap();
        }
    }
    for body in [
        ValueFinish {
            round: 14,
            value: v,
        },
        accept(v),
    ] {
        for i in 1..=4 {
            source.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(source.slot_proof(1).unwrap().frames.len(), 85);
    source.tick(STEP).unwrap();
    for i in 1..=4 {
        source.receive(&frame(i, 0, check(STEP, &[]))).unwrap();
    }
    let mut seen = BTreeSet::new();
    let mut request = read(5, &slow.get_messages_request().unwrap());
    loop {
        let portion = source
            .answer_get_messages_with_limit(&request, 150_000)
            .unwrap();
        let mut open = sync::OpenPortion::new(request, six().ids[0]).unwrap();
        for (i, o) in portion.into_iter().enumerate() {
            receive_part(&mut open, &o.frame).unwrap();
            if i == 0 {
                continue;
            }
            let m = parse(&o.frame).unwrap();
            assert!(seen.insert(o.frame.clone()));
            if matches!(m.body, Check { .. }) {
                assert!(seen.len() > 85);
            }
            slow.receive(&o.frame).unwrap();
        }
        assert!(open.complete());
        let Some(next) = open.next_request() else {
            break;
        };
        request = next;
    }
    assert_eq!(seen.len(), source.stored_messages().len());
    assert_eq!(slow.ratified()[&1], v);
    assert!(slow.is_complete_up_to(STEP));
}

#[test]
fn one_sender_cannot_amplify_text_fetches_and_retries_are_bounded() {
    let pairs: Vec<_> = (1..=96).map(|i| (1, Digest([i; 48]))).collect();
    let values = pairs
        .iter()
        .map(|&(_, amendment_digest)| Value {
            amendment_digest,
            time: STEP,
        })
        .collect();
    for body in [check(STEP, &pairs), ValueCont { round: 0, values }] {
        let mut n = node(0, uniform(0));
        let slot = if matches!(body, Check { .. }) { 0 } else { 1 };
        assert!(n.receive(&frame(1, slot, body.clone())).unwrap().is_empty());
        assert!(n.missing_amendment_requests().is_empty());
        let (mut n, due) = restore(0, &n.stored_state()).unwrap();
        assert!(due.is_empty());
        let out = n.receive(&frame(2, slot, body)).unwrap();
        assert_eq!(codes(&out), [22; MAX_GET_AMENDMENTS_PER_STEP]);
        assert_eq!(n.missing_amendment_requests().len(), pairs.len());
        let retry = n.retry_amendment_requests().unwrap();
        assert_eq!(codes(&retry), [22; MAX_GET_AMENDMENTS_PER_STEP]);
        assert_ne!(retry, n.retry_amendment_requests().unwrap());
        assert_eq!(
            restore(0, &n.stored_state()).unwrap().1.len(),
            MAX_GET_AMENDMENTS_PER_STEP
        );
    }
    let mut n = node(0, uniform(0));
    proof(&mut n, 1, val(&fee(1, START, 1), STEP));
    let out = n.tick(0).unwrap();
    assert_eq!(codes(&out), [22; 5]);
}

#[test]
fn omitted_ratification_prevents_final_coverage_even_with_complete_checks() {
    let mut n = solo();
    let a = fee(1, START, 1);
    ratify_solo(&mut n, &a);
    assert!(n.is_complete_up_to(STEP));
    n.mark_block_final(STEP, []).unwrap();
    assert!(!n.is_complete_up_to(STEP));
    assert_eq!(n.first_incomplete_time(), Some(STEP));
    let before = n.stored_state();
    n.prune_finalized().unwrap();
    assert_eq!(n.stored_state(), before);
    assert!(n
        .stored_messages()
        .iter()
        .any(|f| matches!(parse(f).unwrap().body, Check { time: STEP, .. })));
}

#[test]
fn report_uses_one_actual_shared_subset_including_for_self() {
    let ids: Vec<_> = (0..12).map(|i| ValidatorId([i; 32])).collect();
    let v = view(ids[0], vec![subset(&ids, 2, 10), subset(&ids, 1, 8)]);
    let mut peer = v.clone();
    peer.owner = ids[1];
    let report = view_change_report(&v, &v, &[peer]).unwrap();
    assert_eq!(report.len(), 12);
    for id in &ids[..2] {
        let item = report.iter().find(|p| p.peer == *id).unwrap();
        assert_eq!(item.status, crate::v2::view::ViewStatus::Known);
        assert!(
            item.new_linked && item.old_linked && item.new_fully_linked && item.old_fully_linked
        );
        assert_eq!(
            item.old_shared,
            [
                SharedSubsetImpact {
                    subset: subset(&ids, 2, 10),
                    liar_limit: 2,
                    fail_limit: 2
                },
                SharedSubsetImpact {
                    subset: subset(&ids, 1, 8),
                    liar_limit: 1,
                    fail_limit: 4
                },
            ]
        );
        assert_eq!(item.new_shared, item.old_shared);
    }
}

#[test]
fn report_shows_loss_of_second_subset_even_when_first_preserves_full_link() {
    let ids: Vec<_> = (0..12).map(|i| ValidatorId([i; 32])).collect();
    let s1 = SharedSubsetImpact {
        subset: subset(&ids, 2, 10),
        liar_limit: 2,
        fail_limit: 2,
    };
    let s2 = SharedSubsetImpact {
        subset: subset(&ids, 1, 8),
        liar_limit: 1,
        fail_limit: 4,
    };
    let current = view(ids[0], vec![s1.subset.clone(), s2.subset.clone()]);
    let proposed = view(ids[0], vec![s1.subset.clone()]);
    let peer = view(ids[1], current.subsets().to_vec());
    let report = view_change_report(&current, &proposed, &[peer]).unwrap();
    for item in &report[..2] {
        assert_eq!(item.old_shared, [s1.clone(), s2.clone()]);
        assert_eq!(item.new_shared, std::slice::from_ref(&s1));
        assert!(!item.link_lost && !item.full_link_lost);
    }
}

#[test]
fn zero_first_slot_and_invalid_cursor_are_noncanonical() {
    let mut v = uniform(1);
    assert_eq!(
        TrustView::new(chain(), v.owner, v.number, 0, v.subsets().to_vec()),
        Err(Error::InvalidView)
    );
    v.first_slot = 0;
    assert_eq!(TrustView::decode(&v.encode()), Err(Error::InvalidView));
    let mut n = solo();
    let bad = frame(1, 0, View(v.sign(&six().keys[1]).unwrap()));
    assert_eq!(n.receive(&bad), Err(Error::InvalidView));
    assert!(!n.signed_views().contains_key(&six().ids[1]));
    for (offset, byte) in [(49, 3), (49, 255), (48, 1), (1, 255)] {
        let mut bad = frame(1, 0, cursor(1, 0, vec![six().ids[0]]));
        let end = bad.len() - ML_DSA_87_SIGNATURE_BYTES;
        bad[end - offset] = byte;
        assert_eq!(parse(&bad), Err(Error::InvalidValueSet));
    }
}

#[test]
fn connection_key_is_scoped_to_requests_and_never_installed() {
    let ids = &six().ids;
    let mut n = SlotsEngine::new(
        view(ids[0], vec![subset(&ids[..1], 0, 1)]),
        &six().keys[0],
        &[],
        genesis(),
        &|_| true,
    )
    .unwrap();
    let a = fee(1, START, 1);
    ratify_solo(&mut n, &a);
    let snapshot = n.stored_state();
    for body in [
        GetView(ids[0]),
        GetAmendment(a.digest().unwrap()),
        cursor(1, 0, vec![]),
    ] {
        let mut f = frame(5, 0, body);
        assert!(n.receive(&f).unwrap().is_empty());
        assert_eq!(
            n.receive_authenticated_request(&f, ids[4], &six().public[5]),
            Err(Error::WrongSigner)
        );
        assert_eq!(
            n.receive_authenticated_request(&f, ids[5], &six().public[4]),
            Err(Error::WrongSigner)
        );
        let replies = n
            .receive_authenticated_request(&f, ids[5], &six().public[5])
            .unwrap();
        assert!(!replies.is_empty() && replies.iter().all(|r| r.recipient == Some(ids[5])));
        *f.last_mut().unwrap() ^= 1;
        assert!(matches!(
            n.receive_authenticated_request(&f, ids[5], &six().public[5]),
            Err(Error::Signature(_))
        ));
    }
    assert_eq!(
        n.receive_authenticated_request(
            &frame(5, 1, accept(val(&a, STEP))),
            ids[5],
            &six().public[5]
        ),
        Err(Error::UnsupportedType(5))
    );
    assert_eq!(n.stored_state(), snapshot);
}

#[test]
fn one_oversize_cont_portion_does_not_hide_the_next_cont_or_checks() {
    let mut source = node(0, uniform(0));
    let mut slow = node(5, uniform(5));
    let values: Vec<_> = (1..=75_000)
        .map(|time| Value {
            time: time * STEP,
            amendment_digest: START,
        })
        .collect();
    let large = frame(1, 1, ValueCont { round: 0, values });
    let limit = 4 * 1024 * 1024;
    assert!(large.len() > limit);
    let next = frame(
        1,
        1,
        ValueCont {
            round: 1,
            values: vec![val(&fee(1, START, 1), STEP)],
        },
    );
    let check_frame = frame(1, 0, check(STEP, &[]));
    for f in [&check_frame, &large, &next] {
        assert!(source.receive(f).unwrap().is_empty());
    }
    let mut request = read(5, &slow.get_messages_request().unwrap());
    let mut got = Vec::new();
    loop {
        let mut open = sync::OpenPortion::new(request.clone(), six().ids[0]).unwrap();
        let out = source
            .answer_get_messages_with_limit(&request, limit)
            .unwrap();
        for (i, o) in out.iter().enumerate() {
            receive_part(&mut open, &o.frame).unwrap();
            if i > 0 {
                if o.frame == large {
                    assert_eq!(out.len(), 2);
                }
                slow.receive(&o.frame).unwrap();
                got.push(o.frame.clone());
            }
        }
        let Some(next) = open.next_request() else {
            break;
        };
        request = next;
    }
    let mut expected = [large, next];
    expected.sort_by_key(|f| parse(f).unwrap().digest().unwrap());
    assert_eq!(got[..2], expected);
    assert_eq!(got[2], check_frame);
}

fn receive_part(open: &mut sync::OpenPortion, frame: &[u8]) -> Result<(), Error> {
    open.receive(
        frame,
        &six().public[0],
        |id| {
            six()
                .ids
                .iter()
                .position(|i| *i == id)
                .map(|i| &six().public[i])
        },
        &|_| true,
    )
}

fn open_request(request: &Message, count: u32, more: u8) -> sync::OpenPortion {
    let mut open = sync::OpenPortion::new(request.clone(), six().ids[0]).unwrap();
    let header = frame(
        0,
        0,
        Portion {
            request_digest: request.digest().unwrap(),
            count,
            more,
        },
    );
    receive_part(&mut open, &header).unwrap();
    open
}

#[test]
fn one_slot_in_two_portions_survives_restart_and_pruning() {
    let mut source = node(0, uniform(0));
    let mut previous = START;
    let mut listed = Vec::new();
    for k in 1..7 {
        let a = fee(k, previous, k);
        previous = a.digest().unwrap();
        let v = val(&a, k * STEP);
        source.propose(a).unwrap();
        proof(&mut source, k, v);
        listed.push((k, v));
    }
    let mut votes = [
        frame(5, 7, finish(false)),
        frame(5, 7, BinaryMessage::Finish { bit: true }.into_body(1)),
    ];
    votes.sort_by_key(|f| parse(f).unwrap().digest().unwrap());
    for f in votes.iter().rev() {
        source.receive(f).unwrap();
    }
    // Put a disposable INIT strictly before both FINISH digests.
    let first_finish = parse(&votes[0]).unwrap().digest().unwrap();
    let disposable = (0..1000)
        .map(|i| Message {
            sender: six().ids[5],
            slot: 7,
            chain: chain(),
            body: Init(fee(7, previous, i)),
        })
        .find(|m| m.digest().unwrap() < first_finish)
        .unwrap();
    let mark = disposable.digest().unwrap();
    let deleted = disposable.encode(Some(&six().keys[5])).unwrap();
    source.receive(&deleted).unwrap();
    let request = read(4, &frame(4, 0, cursor(7, STEP, vec![six().ids[5]])));
    let first = source
        .answer_get_messages_with_limit(&request, deleted.len() - 4)
        .unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[1].frame, deleted);
    let mut open = sync::OpenPortion::new(request.clone(), six().ids[0]).unwrap();
    for f in first {
        receive_part(&mut open, &f.frame).unwrap();
    }
    let next = open.next_request().unwrap();
    assert_eq!(
        next.body,
        GetMessages {
            first_slot: 7,
            first_time: STEP,
            senders: vec![six().ids[5]],
            start: 1,
            mark
        }
    );

    let (mut source, _) = restore(0, &source.stored_state()).unwrap();
    let a = fee(7, previous, 7);
    let v = val(&a, 7 * STEP);
    source.propose(a.clone()).unwrap();
    for body in [
        finish(false),
        BinaryMessage::Finish { bit: true }.into_body(1),
        ValueFinish { round: 1, value: v },
        accept(v),
    ] {
        for i in 1..=4 {
            source.receive(&frame(i, 7, body.clone())).unwrap();
        }
    }
    listed.push((7, v));
    source.mark_block_final(7 * STEP, listed).unwrap();
    source.prune_finalized().unwrap();
    let snapshot = source.stored_state();
    assert_eq!(snapshot.pruned_slots[&7], (v, 1));
    assert!(!snapshot.stored_frames.contains(&deleted));
    assert_eq!(snapshot.retained_texts[&v.amendment_digest], a);
    let (mut source, _) = restore(0, &snapshot).unwrap();
    let second = source
        .receive(&next.encode(Some(&six().keys[4])).unwrap())
        .unwrap();
    let mut open = sync::OpenPortion::new(next, six().ids[0]).unwrap();
    for f in &second {
        receive_part(&mut open, &f.frame).unwrap();
    }
    assert!(open.complete() && open.next_request().is_none());
    for vote in votes {
        assert!(second.iter().any(|f| f.frame == vote));
    }
    assert!(!second.iter().any(|f| f.frame == deleted));
}

#[test]
fn check_cursor_uses_digest_then_later_times_and_empty_header() {
    let mut source = node(0, uniform(0));
    let mut senders = six().ids[1..=2].to_vec();
    senders.sort();
    let mut checks = [frame(2, 0, check(STEP, &[])), frame(1, 0, check(STEP, &[]))];
    checks.sort_by_key(|f| parse(f).unwrap().digest().unwrap());
    let later = frame(1, 0, check(2 * STEP, &[]));
    for f in [&later, &checks[1], &checks[0]] {
        source.receive(f).unwrap();
    }
    let req = read(5, &frame(5, 0, cursor(3, 0, senders.clone())));
    let exact = checks.iter().map(|f| f.len() - 4).sum();
    let first = source.answer_get_messages_with_limit(&req, exact).unwrap();
    assert_eq!(first.len(), 3);
    let first = source
        .answer_get_messages_with_limit(&req, exact - 1)
        .unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[1].frame, checks[0]);
    let mut open = sync::OpenPortion::new(req, six().ids[0]).unwrap();
    for f in first {
        receive_part(&mut open, &f.frame).unwrap();
    }
    let next = open.next_request().unwrap();
    assert_eq!(
        next.body,
        GetMessages {
            first_slot: 3,
            first_time: STEP,
            senders,
            start: 2,
            mark: parse(&checks[0]).unwrap().digest().unwrap()
        }
    );
    source.receive(&frame(1, 3, finish(true))).unwrap();
    let second = source
        .receive(&next.encode(Some(&six().keys[5])).unwrap())
        .unwrap();
    assert_eq!(second.len(), 3);
    assert_eq!(second[1].frame, checks[1]);
    assert_eq!(second[2].frame, later);
    let mut open = sync::OpenPortion::new(next, six().ids[0]).unwrap();
    for f in second {
        receive_part(&mut open, &f.frame).unwrap();
    }
    assert!(open.complete() && open.next_request().is_none());

    let empty = frame(5, 0, cursor(4, 3 * STEP, vec![]));
    let response = source.receive(&empty).unwrap();
    assert_eq!(response.len(), 1);
    let mut open = sync::OpenPortion::new(read(5, &empty), six().ids[0]).unwrap();
    assert_eq!(
        read(0, &response[0].frame).body,
        Portion {
            request_digest: open.request().digest().unwrap(),
            count: 0,
            more: 0
        }
    );
    receive_part(&mut open, &response[0].frame).unwrap();
    assert!(open.complete() && open.next_request().is_none());
    assert!(receive_part(&mut open, &later).is_err());
}

#[test]
fn portion_rejects_bad_header_vote_order_range_and_signatures() {
    let req = read(5, &frame(5, 0, cursor(7, STEP, vec![six().ids[1]])));
    let header = Portion {
        request_digest: req.digest().unwrap(),
        count: 2,
        more: 1,
    };
    let mut bad_sig = frame(0, 0, header.clone());
    *bad_sig.last_mut().unwrap() ^= 1;
    let mut zero = frame(0, 0, header.clone());
    let end = zero.len() - ML_DSA_87_SIGNATURE_BYTES;
    zero[end - 5..end - 1].fill(0);
    assert_eq!(parse(&zero), Err(Error::InvalidValueSet));
    let mut invalid_more = frame(0, 0, header.clone());
    invalid_more[end - 1] = 2;
    assert_eq!(parse(&invalid_more), Err(Error::InvalidValueSet));
    for bad in [
        bad_sig,
        zero,
        invalid_more,
        frame(1, 0, header.clone()),
        frame(
            0,
            0,
            Portion {
                request_digest: START,
                count: 2,
                more: 1,
            },
        ),
    ] {
        let mut open = sync::OpenPortion::new(req.clone(), six().ids[0]).unwrap();
        assert!(receive_part(&mut open, &bad).is_err());
    }
    let mut votes = [
        frame(1, 7, finish(false)),
        frame(1, 7, BinaryMessage::Finish { bit: true }.into_body(1)),
    ];
    votes.sort_by_key(|f| parse(f).unwrap().digest().unwrap());
    let mut bad_vote = votes[0].clone();
    *bad_vote.last_mut().unwrap() ^= 1;
    for bad in [
        frame(1, 6, finish(true)),
        frame(2, 7, finish(true)),
        frame(0, 0, header),
        bad_vote,
    ] {
        let mut open = open_request(&req, 2, 1);
        assert!(receive_part(&mut open, &bad).is_err());
    }
    for bad in &votes {
        let mut open = open_request(&req, 2, 1);
        receive_part(&mut open, &votes[1]).unwrap();
        assert_eq!(open.next_request(), Some(req.clone()));
        assert!(receive_part(&mut open, bad).is_err());
        let mut open = open_request(&req, 1, 1);
        receive_part(&mut open, &votes[1]).unwrap();
        let mut resumed = open_request(&open.next_request().unwrap(), 1, 0);
        assert!(receive_part(&mut resumed, bad).is_err());
    }
    let mut checking = open_request(&req, 1, 1);
    receive_part(&mut checking, &frame(0, 0, check(STEP, &[]))).unwrap();
    let resume = checking.next_request().unwrap();
    assert!(matches!(resume.body, GetMessages { start: 2, .. }));
    let mut resumed = open_request(&resume, 1, 0);
    assert_eq!(
        receive_part(&mut resumed, &votes[0]),
        Err(Error::InvalidValueSet)
    );
    let mut open = open_request(&req, 2, 0);
    receive_part(&mut open, &frame(0, 0, check(STEP, &[]))).unwrap();
    assert!(receive_part(&mut open, &votes[0]).is_err());
}

#[test]
fn portion_rejects_two_legal_plaintexts_exceeding_64_mib_together() {
    let request = read(5, &frame(5, 0, cursor(1, 0, vec![])));
    let mut open = open_request(&request, 2, 0);
    let count = sync::DEFAULT_GET_MESSAGES_PORTION_BYTES / 2 / 56;
    let make = |slot| {
        frame(
            0,
            slot,
            ValueCont {
                round: 0,
                values: (0..count)
                    .map(|i| Value {
                        time: i as u64,
                        amendment_digest: START,
                    })
                    .collect(),
            },
        )
    };
    receive_part(&mut open, &make(1)).unwrap();
    assert_eq!(
        receive_part(&mut open, &make(2)),
        Err(Error::MessageTooLarge)
    );
    assert_eq!(open.next_request(), Some(request));
}

#[test]
fn archived_coin_envelopes_are_ordered_and_authenticated_in_portions() {
    let mut stored = node(0, uniform(0)).stored_state();
    let tag = Digest::coin_tag(&chain(), 1, 0, Some(0));
    let holders = subset(&six().ids, 1, 5);
    let point = |i| {
        postfiat_crypto_provider::cobalt_coin::CoinSecretShare::from_bytes(&[i; 32])
            .unwrap()
            .sign_tag(&tag.0)
            .unwrap()
    };
    for body in [
        Share {
            tag,
            public_key: coin_key(0),
            subset_digest: holders.digest(&chain()),
            place: holders.members().binary_search(&six().ids[1]).unwrap() as u16 + 1,
            share: point(1),
        },
        Coin {
            tag,
            public_key: coin_key(0),
            signature: point(2),
        },
    ] {
        stored.stored_frames.push(frame(1, 1, body.clone()));
        let signed = stored.stored_frames.last().unwrap();
        assert_eq!(
            Message::decode(signed, Some(&six().public[1]), &|bytes| bytes
                == coin_key(0).as_bytes())
            .unwrap()
            .body,
            body
        );
    }
    let (mut source, _) = restore(0, &stored).unwrap();
    let request = frame(5, 0, cursor(1, 0, vec![six().ids[1]]));
    let out = source.receive(&request).unwrap();
    assert_eq!(out.len(), 3);
    let mut open = sync::OpenPortion::new(read(5, &request), six().ids[0]).unwrap();
    for f in out {
        receive_part(&mut open, &f.frame).unwrap();
    }
    assert!(open.complete());
}

#[test]
fn future_slot_and_check_limits_apply_to_gossip_and_portions_without_persistence() {
    let mut n = node(5, uniform(5));
    let before = n.stored_state();
    let first = n.lowest_unratified_slot() + MAX_FUTURE_SLOTS + 1;
    let future_t = STEP + MAX_FUTURE_CHECK_MS + STEP;
    let mut mail: Vec<_> = (first..=101).map(|k| frame(1, k, finish(true))).collect();
    let checks_begin = mail.len();
    mail.extend((0..92).map(|i| frame(1, 0, check(future_t + i * STEP, &[(first, START)]))));
    let request = read(5, &n.get_messages_request().unwrap());
    let mut open = open_request(&request, mail.len() as u32, 0);
    for f in &mail {
        assert!(n.receive(f).unwrap().is_empty());
        receive_part(&mut open, f).unwrap();
        assert!(n.receive(f).unwrap().is_empty());
    }
    assert!(open.complete());
    assert_eq!(n.buffered_counts(), (0, 0, 0));
    assert!(n.stored_messages().is_empty());
    assert_eq!(n.stored_state(), before);

    // An in-window CHECK is a signed whole, but its far pair must not
    // create a mention or trigger a text request, even after recovery.
    for i in [1, 2] {
        assert!(n
            .receive(&frame(
                i,
                0,
                check(STEP + MAX_FUTURE_CHECK_MS, &[(first, START)])
            ))
            .unwrap()
            .is_empty());
    }
    assert_eq!(n.buffered_counts(), (0, 1, 0));
    let (mut n, due) = restore(5, &n.stored_state()).unwrap();
    assert!(due.is_empty());
    assert_eq!(n.buffered_counts(), (0, 1, 0));

    proof(&mut n, 1, val(&fee(1, START, 1), STEP));
    n.tick(2 * STEP).unwrap();
    let (mut n, _) = restore(5, &n.stored_state()).unwrap();
    let retry = read(5, &n.get_messages_request().unwrap());
    assert!(matches!(
        retry.body,
        GetMessages {
            first_slot: 2,
            start: 0,
            ..
        }
    ));
    let mut open = open_request(&retry, 2, 0);
    for f in [&mail[0], &mail[checks_begin]] {
        receive_part(&mut open, f).unwrap();
        n.receive(f).unwrap();
        assert!(n.stored_messages().contains(f));
    }
    assert!(open.complete());
    for f in [&mail[1], &mail[checks_begin + 1]] {
        assert!(n.receive(f).unwrap().is_empty());
        assert!(!n.stored_messages().contains(f));
    }
}

#[test]
fn later_view_votes_survive_restart_and_pruning_without_changing_the_original_run() {
    let key = signature::keygen_from_seed(MlDsa87, &[6; 32]).unwrap();
    let later_id = ValidatorId::from_public_key(&key.public_key).unwrap();
    let mut members = six().ids[..5].to_vec();
    members.push(later_id);
    let later = TrustView::new(chain(), six().ids[0], 5, 2, vec![subset(&members, 1, 5)]).unwrap();
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    let late = [accept(v), finish(true), ValueFinish { round: 0, value: v }].map(|body| {
        Message {
            chain: chain(),
            sender: later_id,
            slot: 1,
            body,
        }
        .encode(Some(&key))
        .unwrap()
    });
    for pruned in [false, true] {
        let mut n = node(0, uniform(0));
        n.install_view(later.clone()).unwrap();
        n.receive(&frame(
            1,
            0,
            Key(Box::new(key.public_key.as_slice().try_into().unwrap())),
        ))
        .unwrap();
        n.propose(a.clone()).unwrap();
        for f in &late {
            assert!(n.receive(f).unwrap().is_empty());
            assert!(!n.stored_messages().contains(f));
        }
        proof(&mut n, 1, v);
        assert_eq!(n.ratified()[&1], v);
        n.mark_block_final(STEP, [(1, v)]).unwrap();
        if pruned {
            n.prune_finalized().unwrap();
        }
        let mut invalid = late[0].clone();
        *invalid.last_mut().unwrap() ^= 1;
        assert!(n.receive(&invalid).is_err());
        for f in &late {
            n.receive(f).unwrap();
            n.receive(f).unwrap();
        }
        for compact in [false, true] {
            if compact {
                n.prune_finalized().unwrap();
                assert!(n.stored_state().pruned_slots.contains_key(&1));
            }
            let mut stored = n.stored_state();
            stored.stored_frames.reverse();
            (n, _) = restore(0, &stored).unwrap();
            let proof = n.slot_proof(1).unwrap();
            assert_eq!(proof.keys[&later_id].as_slice(), key.public_key);
            let answer = n
                .receive(&frame(5, 0, cursor(1, STEP, vec![later_id])))
                .unwrap();
            for f in &late {
                assert_eq!(proof.frames.iter().filter(|x| *x == f).count(), 1);
                assert!(answer.iter().any(|o| o.frame == *f));
            }
        }
    }
}

#[test]
fn failed_pruned_relay_commits_neither_the_vote_nor_its_sender() {
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    let mut n = node(0, uniform(0));
    n.propose(a).unwrap();
    proof(&mut n, 1, v);
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.prune_finalized().unwrap();
    let mut stored = n.stored_state();
    // The second vote reaches weak support and requires an own relay.
    stored.stored_frames = vec![frame(1, 1, accept(v))];
    let mut mismatched = signature::keygen_from_seed(MlDsa87, &[42; 32]).unwrap();
    mismatched.public_key = six().public[0].to_vec();
    let (mut broken, _) =
        SlotsEngine::from_stored_state(genesis(), &mismatched, &[], &stored, &|_| true).unwrap();
    let vote = frame(2, 1, accept(v));
    for _ in 0..2 {
        assert!(broken.receive(&vote).is_err());
        assert_eq!(broken.stored_state(), stored);
    }
    let (mut healthy, _) = restore(0, &stored).unwrap();
    assert_eq!(codes(&healthy.receive(&vote).unwrap()), [5]);
    assert_eq!(healthy.slot_proof(1).unwrap().frames.len(), 3);
}

#[test]
fn noop_mark_block_final_and_prune_do_zero_rebuilds_and_zero_verifies() {
    use crate::v2::sync::PruneOutcome;
    let mut n = node(0, uniform(0));
    let mut prev = START;
    let mut listed = Vec::new();
    for k in 1..=10u64 {
        let a = fee(k, prev, k);
        let d = a.digest().unwrap();
        let v = val(&a, k * STEP);
        n.propose(a).unwrap();
        proof(&mut n, k, v);
        listed.push((k, v));
        prev = d;
    }
    let z = 10 * STEP;
    assert!(n.mark_block_final_changed(z, listed.clone()).unwrap());
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );

    let before_state = n.stored_state();
    let before_rebuilds = n.rebuild_count();
    let before_verifies = n.sig_verify_count();
    for _ in 0..5 {
        assert!(!n.mark_block_final_changed(z, []).unwrap());
        assert!(!n.mark_block_final_changed(z, listed.clone()).unwrap());
        assert_eq!(
            n.prune_finalized_outcome().unwrap(),
            PruneOutcome::Unchanged
        );
    }
    assert_eq!(n.rebuild_count(), before_rebuilds);
    assert_eq!(n.sig_verify_count(), before_verifies);
    assert_eq!(n.stored_state(), before_state);
}

#[test]
fn real_prune_skips_redundant_sig_verifies_and_matches_cold_recovery() {
    use crate::v2::sync::PruneOutcome;
    let mut n = node(0, uniform(0));
    let mut prev = START;
    let mut listed = Vec::new();
    for k in 1..=10u64 {
        let a = fee(k, prev, k);
        let d = a.digest().unwrap();
        let v = val(&a, k * STEP);
        n.propose(a).unwrap();
        proof(&mut n, k, v);
        listed.push((k, v));
        prev = d;
    }
    let z = 10 * STEP;
    assert!(n.mark_block_final_changed(z, listed).unwrap());
    let verifies_before_slot_prune = n.sig_verify_count();
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert_eq!(
        n.sig_verify_count(),
        verifies_before_slot_prune,
        "in-memory prune rebuild must not re-verify already-authenticated ML-DSA-87 frames"
    );

    // Emit a CHECK at z + STEP, advance z, and prune the expired CHECK in place.
    let next_z = z + STEP;
    assert!(!n.tick(next_z).unwrap().is_empty());
    assert!(n.mark_block_final_changed(next_z, []).unwrap());
    let before_check_prune = n.metrics();
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::ChecksDropped
    );
    let after_check_prune = n.metrics();
    assert_eq!(
        after_check_prune.rebuilds, before_check_prune.rebuilds,
        "expired CHECK drop must not rebuild the engine"
    );
    assert_eq!(
        after_check_prune.parsed_frames, before_check_prune.parsed_frames,
        "expired CHECK drop must not reparse retained frames"
    );
    assert_eq!(
        after_check_prune.coin_checks, before_check_prune.coin_checks,
        "expired CHECK drop must not recheck coin shares"
    );
    assert_eq!(
        after_check_prune.sig_verifies, before_check_prune.sig_verifies,
        "expired CHECK drop must not re-verify signatures"
    );
    n.assert_speculation_consistent();

    // Cold recovery from the pruned StoredState MUST still perform full ML-DSA-87
    // verification and produce the exact same full memory snapshot.
    let stored = n.stored_state();
    let (reloaded, sends) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &stored,
        &|_| true,
        next_z,
    )
    .unwrap();
    assert!(sends.is_empty());
    assert!(
        reloaded.sig_verify_count() >= stored.stored_frames.len(),
        "cold recovery must still verify every stored frame signature"
    );
    assert_eq!(reloaded.full_memory_snapshot(), n.full_memory_snapshot());

    // Tampering a single signature byte in a pruned slot proof must still be
    // rejected on cold recovery.
    let mut bad_frame_state = stored.clone();
    let last_byte = bad_frame_state.stored_frames[0].last_mut().unwrap();
    *last_byte ^= 0x01;
    assert!(matches!(
        SlotsEngine::from_stored_state(genesis(), &six().keys[0], &[], &bad_frame_state, &|_| true),
        Err(Error::Signature(_))
    ));

    // A SignedTrustView with a corrupted signature must be rejected directly
    // through `from_stored_state` (`restore_sync` VerifyAll).
    let mut forged_view_state = stored.clone();
    let owner_id = six().ids[0];
    let mut raw_view = forged_view_state.signed_views[&owner_id].encode();
    *raw_view.last_mut().unwrap() ^= 0x01;
    let forged_view =
        crate::v2::wire::SignedTrustView::decode_approved_unchecked(&raw_view).unwrap();
    forged_view_state.signed_views.insert(owner_id, forged_view);
    assert!(matches!(
        SlotsEngine::from_stored_state(genesis(), &six().keys[0], &[], &forged_view_state, &|_| {
            true
        }),
        Err(Error::Signature(_))
    ));

    // A mismatched public key in known_keys must still be rejected on cold load.
    let mut bad_key_state = stored;
    bad_key_state
        .known_keys
        .insert(six().ids[1], Box::new(six().public[2]));
    assert_eq!(
        SlotsEngine::from_stored_state(genesis(), &six().keys[0], &[], &bad_key_state, &|_| true)
            .err(),
        Some(Error::InvalidKey)
    );
}

#[test]
fn prune_finalized_advancing_only_checks_through_skips_rebuild_and_matches_cold_recovery() {
    use crate::v2::sync::PruneOutcome;
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    n.propose(a).unwrap();
    proof(&mut n, 1, v);
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.prune_finalized().unwrap();

    // Advance z to 2*STEP with NO CHECK frames present in self.checks at <= 2*STEP.
    assert!(n.mark_block_final_changed(2 * STEP, []).unwrap());
    let rebuilds_before = n.rebuild_count();
    let verifies_before = n.sig_verify_count();
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::MetadataOnly
    );
    assert_eq!(n.rebuild_count(), rebuilds_before);
    assert_eq!(n.sig_verify_count(), verifies_before);
    assert_eq!(n.stored_state().pruned_checks_through, Some(2 * STEP));

    // Subsequent call at the same z is a zero-work no-op.
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::Unchanged
    );
    assert_eq!(n.rebuild_count(), rebuilds_before);

    // Cold recovery matches byte-for-byte.
    let stored = n.stored_state();
    let (reloaded, sends) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &stored,
        &|_| true,
        2 * STEP,
    )
    .unwrap();
    assert!(sends.is_empty());
    assert_eq!(reloaded.full_memory_snapshot(), n.full_memory_snapshot());
}

#[test]
fn prune_finalized_compacts_unreferenced_fetched_amendment_after_recovery_and_then_is_noop() {
    use crate::v2::sync::PruneOutcome;
    let a = fee(1, START, 1);
    let b = fee(2, a.digest().unwrap(), 2);
    let v1 = val(&a, STEP);
    let mut n = node(0, uniform(0));
    n.propose(a).unwrap();
    proof(&mut n, 1, v1);
    n.mark_block_final(STEP, [(1, v1)]).unwrap();
    n.prune_finalized().unwrap();

    // Inject a fetched Amendment frame for slot 2 that is not referenced by any
    // frame or pending entry, simulating a recovered snapshot needing compaction.
    let mut stored = n.stored_state();
    let orphan = frame(1, 0, Amendment(b));
    stored.stored_frames.push(orphan.clone());
    let (mut restored, _) =
        SlotsEngine::from_stored_state_at(genesis(), &six().keys[0], &[], &stored, &|_| true, STEP)
            .unwrap();
    assert!(restored.stored_messages().contains(&orphan));

    // First prune detects dirty fetched amendments and compacts the orphan out.
    assert_eq!(
        restored.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert!(!restored.stored_messages().contains(&orphan));

    // Subsequent prune is an O(1) no-op with zero rebuilds.
    let rebuilds = restored.rebuild_count();
    assert_eq!(
        restored.prune_finalized_outcome().unwrap(),
        PruneOutcome::Unchanged
    );
    assert_eq!(restored.rebuild_count(), rebuilds);
}

#[test]
fn prune_work_per_block_is_zero_sig_checks_at_0_50_100_slots_and_survives_mid_prune_restart() {
    use crate::v2::sync::PruneOutcome;

    let mut n = node(0, uniform(0));
    let mut prev = START;
    let mut next_slot = 1u64;
    let mut current_z = STEP;

    // Helper: assert 0 signature checks on both a no-op block and a CHECK-pruning block,
    // and assert byte-for-byte equivalence with cold full-verification replay.
    let assert_zero_sig_work_and_equiv =
        |n: &mut SlotsEngine<'_>, z: &mut u64, expected_slots: u64| {
            assert_eq!(n.stored_state().pruned_slots.len() as u64, expected_slots);

            // 1. No-op block at the same Z: 0 rebuilds, 0 signature checks.
            let v0 = n.sig_verify_count();
            let r0 = n.rebuild_count();
            assert!(!n.mark_block_final_changed(*z, []).unwrap());
            assert_eq!(
                n.prune_finalized_outcome().unwrap(),
                PruneOutcome::Unchanged
            );
            assert_eq!(n.sig_verify_count(), v0);
            assert_eq!(n.rebuild_count(), r0);

            // 2. Real CHECK-pruning block advancing Z by STEP (with both own and peer CHECKs):
            // 0 rebuilds, 0 parsed frames, 0 coin checks, 0 signature checks.
            *z += STEP;
            assert!(!n.tick(*z).unwrap().is_empty());
            let peer_check = frame(
                1,
                0,
                Check {
                    time: *z,
                    pairs: vec![],
                },
            );
            assert!(n.receive(&peer_check).unwrap().is_empty());
            assert!(n.mark_block_final_changed(*z, []).unwrap());
            let m1 = n.metrics();
            assert_eq!(
                n.prune_finalized_outcome().unwrap(),
                PruneOutcome::ChecksDropped
            );
            let m2 = n.metrics();
            assert_eq!(
                m2, m1,
                "CHECK prune at {expected_slots} finished slots must perform 0 rebuilds, 0 parses, 0 coin checks, and 0 sig checks"
            );
            n.assert_speculation_consistent();

            // 3. Cold VerifyAll replay produces the exact same full memory snapshot.
            let stored = n.stored_state();
            let (reloaded, sends) = SlotsEngine::from_stored_state_at(
                genesis(),
                &six().keys[0],
                &[],
                &stored,
                &|_| true,
                *z,
            )
            .unwrap();
            assert!(sends.is_empty());
            assert!(
                reloaded.sig_verify_count() >= stored.stored_frames.len(),
                "cold restart at {expected_slots} finished slots must verify all stored frames"
            );
            assert_eq!(reloaded.full_memory_snapshot(), n.full_memory_snapshot());
        };

    // Checkpoint A: 0 finished slots.
    assert!(n.mark_block_final_changed(current_z, []).unwrap());
    let _ = n.prune_finalized_outcome().unwrap();
    assert_zero_sig_work_and_equiv(&mut n, &mut current_z, 0);

    // Finalize and prune slots 1..=50.
    let mut listed_50 = Vec::new();
    for _ in 0..50 {
        let k = next_slot;
        next_slot += 1;
        current_z += STEP;
        let a = fee(k, prev, k);
        let d = a.digest().unwrap();
        let v = val(&a, current_z);
        n.propose(a).unwrap();
        proof(&mut n, k, v);
        listed_50.push((k, v));
        prev = d;
    }
    assert!(n.mark_block_final_changed(current_z, listed_50).unwrap());
    let v_before_50 = n.sig_verify_count();
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert_eq!(n.sig_verify_count(), v_before_50);
    assert_zero_sig_work_and_equiv(&mut n, &mut current_z, 50);

    // Restart in the middle of pruning: mark slots 51..=75 final, snapshot BEFORE pruning
    // slots 51..=75, cold-reload into a restarted engine, then prune BOTH the live engine
    // and the restarted engine and verify identical final state.
    let mut listed_mid = Vec::new();
    for _ in 0..25 {
        let k = next_slot;
        next_slot += 1;
        current_z += STEP;
        let a = fee(k, prev, k);
        let d = a.digest().unwrap();
        let v = val(&a, current_z);
        n.propose(a).unwrap();
        proof(&mut n, k, v);
        listed_mid.push((k, v));
        prev = d;
    }
    assert!(n.mark_block_final_changed(current_z, listed_mid).unwrap());
    let mid_stored = n.stored_state();
    let (mut restarted, sends) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &mid_stored,
        &|_| true,
        current_z,
    )
    .unwrap();
    assert!(sends.is_empty());
    assert_eq!(
        n.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    let v_restarted_before = restarted.sig_verify_count();
    assert_eq!(
        restarted.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert_eq!(restarted.sig_verify_count(), v_restarted_before);
    assert_eq!(restarted.full_memory_snapshot(), n.full_memory_snapshot());
    assert_eq!(restarted.stored_state(), n.stored_state());

    // Finalize and prune slots 76..=100 on the restarted engine, then verify Checkpoint C: 100 slots.
    let mut listed_100 = Vec::new();
    for _ in 0..25 {
        let k = next_slot;
        next_slot += 1;
        current_z += STEP;
        let a = fee(k, prev, k);
        let d = a.digest().unwrap();
        let v = val(&a, current_z);
        restarted.propose(a).unwrap();
        proof(&mut restarted, k, v);
        listed_100.push((k, v));
        prev = d;
    }
    assert!(restarted
        .mark_block_final_changed(current_z, listed_100)
        .unwrap());
    let v_before_100 = restarted.sig_verify_count();
    assert_eq!(
        restarted.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert_eq!(restarted.sig_verify_count(), v_before_100);
    assert_zero_sig_work_and_equiv(&mut restarted, &mut current_z, 100);
}

#[test]
fn final_matches_o1_equals_naive_across_list_ratify_orders_mismatch_rollback_and_restart() {
    let mut n = node(0, uniform(0));
    let a1 = fee(1, START, 1);
    let a2 = fee(2, a1.digest().unwrap(), 2);
    let a3 = fee(3, a2.digest().unwrap(), 3);
    let v1 = val(&a1, STEP);
    let v2 = val(&a2, 2 * STEP);
    let v3 = val(&a3, 2 * STEP); // Same timestamp as v2.

    let check_all_z = |eng: &SlotsEngine<'_>| {
        for z in [STEP, 2 * STEP, 3 * STEP] {
            assert_eq!(
                eng.final_matches(z),
                eng.final_matches_naive(z),
                "final_matches mismatch at z={z}"
            );
        }
    };

    check_all_z(&n);
    // 1. Ratify slot 1 before listing it.
    n.propose(a1.clone()).unwrap();
    proof(&mut n, 1, v1);
    assert!(!n.final_matches(STEP));
    check_all_z(&n);

    // 2. List slot 1 -> now matches at STEP.
    n.mark_block_final(STEP, [(1, v1)]).unwrap();
    assert!(n.final_matches(STEP));
    check_all_z(&n);

    // 3. List slot 2 BEFORE ratifying it -> does not match until ratified.
    n.mark_block_final(2 * STEP, [(2, v2)]).unwrap();
    assert!(!n.final_matches(2 * STEP));
    check_all_z(&n);

    // 4. Ratify slot 2 -> now matches at 2*STEP.
    n.propose(a2.clone()).unwrap();
    proof(&mut n, 2, v2);
    assert!(n.final_matches(2 * STEP));
    check_all_z(&n);

    // 5. Ratify slot 3 at same time 2*STEP with an injected stage rollback on the exact
    // vote that ratifies slot 3, verifying `StageUndo` rolls back the new `final_matches`
    // counts before retrying.
    n.propose(a3.clone()).unwrap();
    for i in 1..=4 {
        n.receive(&frame(
            i,
            3,
            ValueFinish {
                round: 0,
                value: v3,
            },
        ))
        .unwrap();
    }
    for i in 1..=4 {
        n.receive(&frame(i, 3, finish(true))).unwrap();
    }
    for i in 1..=3 {
        n.receive(&frame(i, 3, accept(v3))).unwrap();
    }
    assert!(!n.ratified().contains_key(&3));
    let ratifying_vote = frame(4, 3, accept(v3));
    n.set_fail_after_stage_ops(Some(1));
    assert!(n.receive(&ratifying_vote).is_err());
    n.set_fail_after_stage_ops(None);
    assert!(!n.ratified().contains_key(&3));
    assert!(n.final_matches(2 * STEP));
    check_all_z(&n);
    n.receive(&ratifying_vote).unwrap();
    assert_eq!(n.ratified().get(&3), Some(&v3));
    // Slot 3 is ratified at 2*STEP but unlisted -> false at 2*STEP, true at STEP!
    assert!(n.final_matches(STEP));
    assert!(!n.final_matches(2 * STEP));
    check_all_z(&n);

    // 6. List slot 3 -> matches at 2*STEP and 3*STEP; verify after cold restart too.
    n.mark_block_final(2 * STEP, [(3, v3)]).unwrap();
    assert!(n.final_matches(2 * STEP));
    check_all_z(&n);
    let stored = n.stored_state();
    let (reloaded, _) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &stored,
        &|_| true,
        2 * STEP,
    )
    .unwrap();
    check_all_z(&reloaded);
}

#[test]
fn dropping_last_non_empty_check_compacts_orphaned_fetched_amendment() {
    use crate::v2::sync::PruneOutcome;
    let mut n = node(0, uniform(0));
    let a1 = fee(1, START, 1);
    let a2 = fee(2, a1.digest().unwrap(), 2);
    let d2 = a2.digest().unwrap();
    let v1 = val(&a1, STEP);
    n.propose(a1).unwrap();
    proof(&mut n, 1, v1);
    n.mark_block_final(STEP, [(1, v1)]).unwrap();
    n.prune_finalized().unwrap();

    // Inject an already-recovered snapshot holding a fetched Amendment(a2) referenced ONLY by
    // an own CHECK at 2*STEP, with prune_amendments_dirty cleared by an earlier prune at STEP.
    let mut stored = n.stored_state();
    let orphan = frame(1, 0, Amendment(a2));
    let own_check = frame(
        0,
        0,
        Check {
            time: 2 * STEP,
            pairs: vec![(2, d2)],
        },
    );
    stored.stored_frames.push(orphan.clone());
    stored.stored_frames.push(own_check.clone());
    stored.pending.insert((2, d2));
    let (mut restored, _) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &stored,
        &|_| true,
        2 * STEP,
    )
    .unwrap();
    // Prune at STEP keeps both own_check (2*STEP > STEP) and orphan (referenced by own_check),
    // clearing prune_amendments_dirty.
    assert_eq!(
        restored.prune_finalized_outcome().unwrap(),
        PruneOutcome::Unchanged
    );
    assert!(restored.stored_messages().contains(&orphan));

    // Simulate pending cleared while own_check(2*STEP) remains the sole reference to orphan:
    // drop pending entry via a cold reload without pending (same as after slot 2 loses/evicts).
    let mut stored2 = restored.stored_state();
    stored2.pending.clear();
    stored2.slots_with_valid_value.insert(2);
    let (mut restored2, _) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &stored2,
        &|_| true,
        2 * STEP,
    )
    .unwrap();
    // At STEP, own_check(2*STEP) keeps orphan referenced -> clears prune_amendments_dirty.
    assert_eq!(
        restored2.prune_finalized_outcome().unwrap(),
        PruneOutcome::Unchanged
    );
    assert!(restored2.stored_messages().contains(&orphan));

    // Now advance Z to 2*STEP: dropping non-empty own_check while fetched_amendments > 0
    // MUST compact out the now-unreferenced fetched Amendment too (no permanent leak).
    restored2.mark_block_final(2 * STEP, []).unwrap();
    assert_eq!(
        restored2.prune_finalized_outcome().unwrap(),
        PruneOutcome::Compacted
    );
    assert!(!restored2.stored_messages().contains(&own_check));
    assert!(!restored2.stored_messages().contains(&orphan));
}

#[test]
fn answer_get_messages_omits_remembered_checks_on_start_0_and_1_and_keys_by_digest() {
    let mut n = node(0, uniform(0));
    let a1 = fee(1, START, 1);
    let d1 = a1.digest().unwrap();
    n.propose(a1.clone()).unwrap();
    let init_frame = n.stored_messages()[0].clone();
    let init_msg = ParsedFrame::parse(&init_frame, &|_| true).unwrap().message;
    let init_digest = init_msg.digest().unwrap();

    // Emit own CHECK at STEP (stored as CHECK_B) and also receive peer 1's CHECK at STEP.
    let own_sends = n.tick(STEP).unwrap();
    let own_check = own_sends
        .iter()
        .find(|o| o.recipient.is_none())
        .unwrap()
        .frame
        .clone();
    let own_digest = n.stored_check_digest(&own_check).unwrap();

    let peer1_check = frame(
        1,
        0,
        Check {
            time: STEP,
            pairs: vec![(1, d1)],
        },
    );
    n.receive(&peer1_check).unwrap();
    let peer1_digest = n.stored_check_digest(&peer1_check).unwrap();

    // Construct a distinct equivocating CHECK_A for the SAME (peer 1, STEP) with empty pairs.
    let equivocating_peer1_check = frame(
        1,
        0,
        Check {
            time: STEP,
            pairs: vec![],
        },
    );
    let equivocating_digest =
        crate::v2::sync::check_frame_digest(&chain().encode(), &equivocating_peer1_check).unwrap();
    assert_ne!(equivocating_digest, peer1_digest);
    // Equivocating CHECK is NOT stored, so stored_check_digest returns None.
    assert_eq!(n.stored_check_digest(&equivocating_peer1_check), None);

    let senders = vec![six().ids[1]];
    let make_req = |start: u8, first_slot: u64, mark: Digest| Message {
        chain: chain(),
        sender: six().ids[2],
        slot: 0,
        body: GetMessages {
            first_slot,
            first_time: STEP,
            senders: senders.clone(),
            start,
            mark,
        },
    };
    let limit = crate::v2::wire::MAX_MESSAGE_BYTES;

    // 1. Start = 0 with both stored CHECK digests omitted leaves out both CHECKs but keeps slot 1 INIT.
    let omit_both = BTreeSet::from([own_digest, peer1_digest]);
    let ans0 = n
        .answer_get_messages_with_limit_omitting_checks(
            &make_req(0, 1, Digest([0; 48])),
            limit,
            &omit_both,
        )
        .unwrap();
    assert!(!ans0
        .iter()
        .any(|o| o.frame == own_check || o.frame == peer1_check));
    assert!(ans0.iter().any(|o| o.frame == init_frame));

    // 2. Start = 1 resuming after slot 1 INIT with both CHECK digests omitted returns empty PORTION.
    let ans1 = n
        .answer_get_messages_with_limit_omitting_checks(
            &make_req(1, 1, init_digest),
            limit,
            &omit_both,
        )
        .unwrap();
    assert_eq!(ans1.len(), 1);
    assert!(!ans1
        .iter()
        .any(|o| o.frame == own_check || o.frame == peer1_check));

    // 3. Start = 2 ALWAYS includes remembered CHECKs even when in omit_both.
    let ans2 = n
        .answer_get_messages_with_limit_omitting_checks(
            &make_req(2, 1, Digest([0; 48])),
            limit,
            &omit_both,
        )
        .unwrap();
    assert!(ans2.iter().any(|o| o.frame == own_check));
    assert!(ans2.iter().any(|o| o.frame == peer1_check));

    // 4. Keyed strictly by digest, NOT (sender, T): omitting equivocating_digest (D_A)
    //    must STILL deliver stored peer1_check (D_B) on Start = 0 and Start = 1.
    let omit_equiv = BTreeSet::from([own_digest, equivocating_digest]);
    let ans0_equiv = n
        .answer_get_messages_with_limit_omitting_checks(
            &make_req(0, 1, Digest([0; 48])),
            limit,
            &omit_equiv,
        )
        .unwrap();
    assert!(!ans0_equiv.iter().any(|o| o.frame == own_check));
    assert!(ans0_equiv.iter().any(|o| o.frame == peer1_check));
    let ans1_equiv = n
        .answer_get_messages_with_limit_omitting_checks(
            &make_req(1, 1, init_digest),
            limit,
            &omit_equiv,
        )
        .unwrap();
    assert_eq!(ans1_equiv.len(), 2);
    assert_eq!(ans1_equiv[1].frame, peer1_check);
}
