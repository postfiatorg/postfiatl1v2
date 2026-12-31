use super::coin::*;
use super::{GenesisConfig, Outbound, SlotsEngine, CHECK_INTERVAL_MS as STEP};
use crate::v2::tests::{chain, frame, six, subset, uniform, view};
use crate::v2::wire::*;
use postfiat_crypto_provider::{
    bytes_to_hex,
    cobalt_coin::{take_coin_pairings, CoinSecretShare},
    ML_DSA_87_SIGNATURE_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};

fn scalar(n: u8) -> CoinSecretShare {
    let mut bytes = [0; 32];
    bytes[31] = n;
    CoinSecretShare::from_bytes(&bytes).unwrap()
}

fn point(n: u8) -> CoinKey {
    CoinKey::coefficient(scalar(n).public_key().unwrap()).unwrap()
}

fn spec(n: u8, dealer: usize) -> CoinKeySpec {
    let subset = subset(&six().ids, 1, 5);
    let public_key = point(n);
    let commitment = vec![public_key.clone(), point(3)];
    CoinKeySpec {
        dealer: six().ids[dealer],
        public_key,
        subsets: BTreeMap::from([(
            subset.digest(&chain()),
            CoinSubsetSpec { subset, commitment },
        )]),
    }
}

fn holder(n: u8, i: usize) -> (CoinKey, Digest, u16, CoinSecretShare) {
    let spec = spec(n, 0);
    let (&d, s) = spec.subsets.first_key_value().unwrap();
    let place = s.subset.members().binary_search(&six().ids[i]).unwrap() as u16 + 1;
    (spec.public_key, d, place, scalar(n + 3 * place as u8))
}

fn secrets(n: u8) -> LocalCoinSecrets {
    let (key, d, p, s) = holder(n, 0);
    let mut local = LocalCoinSecrets::default();
    local.holder_shares.insert((key, d, p), s);
    local
}

fn share(n: u8, i: usize, tag: Digest) -> MessageBody {
    let (public_key, subset_digest, place, s) = holder(n, i);
    MessageBody::Share {
        tag,
        public_key,
        subset_digest,
        place,
        share: s.sign_tag(&tag.0).unwrap(),
    }
}

fn whole(n: u8, tag: Digest) -> MessageBody {
    MessageBody::Coin {
        tag,
        public_key: point(n),
        signature: scalar(n).sign_tag(&tag.0).unwrap(),
    }
}

fn genesis(specs: &[CoinKeySpec]) -> GenesisConfig {
    GenesisConfig {
        start_digest: Digest([7; 48]),
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
        initial_validators: (0..6)
            .map(|i| {
                (
                    six().ids[i],
                    ValidatorKeys::new(six().public[i], [i as u8 + 1; 64]),
                )
            })
            .collect(),
        initial_coin_subsets: specs
            .iter()
            .map(|s| {
                (
                    s.public_key.clone(),
                    s.subsets.values().map(|v| v.subset.clone()).collect(),
                )
            })
            .collect(),
        initial_coin_keys: specs
            .iter()
            .map(|s| (s.dealer, s.public_key.clone()))
            .collect(),
        catalog: Default::default(),
    }
}

fn engine(specs: &[CoinKeySpec]) -> SlotsEngine<'static> {
    let v = view(six().ids[0], vec![subset(&six().ids[..1], 0, 1)]);
    SlotsEngine::new(
        v,
        &six().keys[0],
        &six().public,
        genesis(specs),
        &check_cobalt_coin_key,
    )
    .unwrap()
}

fn removal(k: u64, previous: Digest, s: &CoinKeySpec) -> Amendment {
    Amendment {
        chain: chain(),
        slot: k,
        previous,
        body: AmendmentBody::RemoveCoinKey {
            dealer: s.dealer,
            key: s.public_key.clone(),
        },
    }
}

fn bodies(out: &[Outbound]) -> Vec<MessageBody> {
    out.iter()
        .map(|f| {
            Message::decode(&f.frame, Some(&six().public[0]), &check_cobalt_coin_key)
                .unwrap()
                .body
        })
        .collect()
}

#[test]
fn appendix_a_coin_tags_places_and_exact_frames() {
    let tag = coin_tag(&chain(), 7, 3, Some(9)).unwrap();
    assert_eq!(bytes_to_hex(&tag.0),"8a7d3d04576a4a148de77c7228fea31dc2da9bd171e81353d8c2dac48bb700fd45f26a785efb636a4d0d5f36e1955d86");
    assert_eq!(bytes_to_hex(&coin_tag(&chain(),7,3,None).unwrap().0),"7ccb717d511a5e1b7927d0e2068a1920125d854146a199e950b7d016ff50ebf2c7aab379c54beef3ad7a3555fef0cce6");
    assert_eq!(
        coin_tag(&chain(), 7, 3, Some(u32::MAX)),
        Err(Error::InvalidRound)
    );
    let coin = coin_value(tag, &[[1; 48], [2; 48]]).unwrap();
    assert_eq!(bytes_to_hex(&coin.0),"89a7b88d58071b861947ed4fee492871e0caad9fab7ef0ed5d3db78a176b89bf132225c4dca613626e67586cf31e6b47");
    assert!(coin_bit(coin));
    assert!(!coin_bit(tag));
    assert_eq!(coin_value(tag, &vec![[0; 48]; 65536]), Err(Error::Length));
    let offset = 4 + chain().encode().len() + 40;
    for (body, code, len) in [(share(11, 1, tag), 15, 242), (whole(11, tag), 16, 192)] {
        let mut f = frame(1, 7, body.clone());
        assert_eq!(f.len(), offset + 1 + len + ML_DSA_87_SIGNATURE_BYTES);
        assert_eq!(f[offset], code);
        assert_eq!(&f[offset + 1..offset + 49], &tag.0);
        assert_eq!(&f[offset + 49..offset + 145], point(11).as_bytes());
        let mut msg = Message::decode(&f, Some(&six().public[1]), &check_cobalt_coin_key).unwrap();
        assert_eq!(msg.body, body);
        if let MessageBody::Share { place, .. } = &mut msg.body {
            *place = 0;
            f[offset + 193..offset + 195].fill(0);
        } else {
            msg.slot = 0;
            f[offset - 8..offset].fill(0);
        }
        assert!(msg.payload().is_err());
        assert!(ParsedFrame::parse_run(&f, &check_cobalt_coin_key).is_err());
    }
}

#[test]
fn start_proofs_bind_the_holder_and_validate_local_material() {
    let specs = vec![spec(11, 0)];
    let mut n = engine(&specs);
    let mut bad = secrets(11);
    bad.dealer_secrets.insert(point(11), scalar(12));
    assert_eq!(
        n.attach_coin_book(specs.clone(), bad),
        Err(Error::InvalidKey)
    );
    let mut bad = secrets(11);
    *bad.holder_shares.values_mut().next().unwrap() = scalar(42);
    assert_eq!(
        n.attach_coin_book(specs.clone(), bad),
        Err(Error::InvalidKey)
    );
    let mut malformed = specs.clone();
    malformed[0]
        .subsets
        .values_mut()
        .next()
        .unwrap()
        .commitment
        .pop();
    assert_eq!(
        n.attach_coin_book(malformed, secrets(11)),
        Err(Error::InvalidSubset)
    );
    n.attach_coin_book(specs, secrets(11)).unwrap();
    let tag = start_coin_tag(&chain(), &point(11));
    let sent = n.start_shares().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        n.verify_start_share(&sent[0].frame).unwrap().body,
        share(11, 0, tag)
    );
    assert!(n.start_shares().unwrap().is_empty());
    let s = share(11, 1, tag);
    assert!(n.verify_start_share(&frame(1, 0, s.clone())).is_ok());
    assert_eq!(
        n.verify_start_share(&frame(2, 0, s)),
        Err(Error::InvalidSubset)
    );
    assert_eq!(
        n.verify_start_share(&frame(1, 0, share(11, 1, Digest([0; 48])))),
        Err(Error::UnexpectedCoin)
    );
}

#[test]
fn start_share_does_not_create_slot_zero_or_reserve_the_first_view() {
    let ids = &six().ids;
    let specs = vec![spec(11, 3), spec(23, 4)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    n.install_view(TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[..1], 0, 1)]).unwrap())
        .unwrap();
    let start = frame(1, 0, share(11, 1, start_coin_tag(&chain(), &point(11))));
    n.receive(&start).unwrap();
    assert!(!n.state.coin_mail.contains_key(&0));
    assert!(n.stored_messages().is_empty());
    let mut legacy = n.stored_state();
    legacy.stored_frames.push(start.clone());
    let (mut rebuilt, _) = SlotsEngine::from_stored_state(
        genesis(&specs),
        &six().keys[0],
        &[],
        &legacy,
        &check_cobalt_coin_key,
    )
    .unwrap();
    rebuilt
        .attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    assert!(rebuilt.stored_messages().is_empty());
    assert!(!rebuilt.state.coin_mail.contains_key(&0));
    assert!(!n.state.slots.contains_key(&0));
    assert_eq!(n.envelope_counts(0), (0, 0));
    let a = removal(1, genesis(&specs).start_digest, &specs[1]);
    let winner = Value {
        amendment_digest: a.digest().unwrap(),
        time: STEP,
    };
    n.propose(a).unwrap();
    crate::v2::slots_tests::proof(&mut n, 1, winner);
    assert!(n.active_view_members().contains(&ids[1]));
    n.mark_block_final(STEP, [(1, winner)]).unwrap();
    n.prune_finalized().unwrap();
    assert!(n.is_pruned(1));
    assert!(!n.stored_messages().contains(&start));
    assert_eq!(n.envelope_counts(0), (0, 0));
    assert!(!n.state.slots.contains_key(&0));
    assert!(!n.active_view_members().contains(&ids[1]));
}

#[test]
fn invalid_and_duplicate_mail_never_advances_a_threshold() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let tag = coin_tag(&chain(), 1, 0, None).unwrap();
    let before = n.stored_state();
    let mut bad = share(11, 1, tag);
    if let MessageBody::Share { share, .. } = &mut bad {
        share[2] ^= 1;
    }
    assert_eq!(n.receive(&frame(1, 1, bad)), Err(Error::InvalidSignature));
    assert_eq!(
        n.receive(&frame(2, 1, share(11, 1, tag))),
        Err(Error::InvalidSubset)
    );
    let mut bad = whole(11, tag);
    if let MessageBody::Coin { signature, .. } = &mut bad {
        signature[1] ^= 1;
    }
    assert_eq!(n.receive(&frame(1, 1, bad)), Err(Error::InvalidSignature));
    assert_eq!(n.stored_state(), before);
    // Neither holder is in the owner's current view.
    let first = frame(1, 1, share(11, 1, tag));
    assert!(n.receive(&first).unwrap().is_empty());
    assert_eq!(n.receive(&first), Err(Error::Duplicate));
    assert_eq!(n.stored_messages().len(), 1);
    let out = n.receive(&frame(2, 1, share(11, 2, tag))).unwrap();
    assert!(out.is_empty(), "no relay before COB-8 step 5");
    let relay = frame(4, 1, whole(11, tag));
    assert!(n.receive(&relay).unwrap().is_empty());
    assert_eq!(n.receive(&relay), Err(Error::Duplicate));
    assert_eq!(n.stored_messages().len(), 3);
    let request = frame(
        2,
        0,
        MessageBody::GetMessages {
            first_slot: 1,
            first_time: STEP,
            senders: subset(&six().ids, 1, 5).members().to_vec(),
            start: 0,
            mark: Digest([0; 48]),
        },
    );
    let response = n.receive(&request).unwrap();
    let (header, votes) = response.split_first().unwrap();
    let header = Message::decode(
        &header.frame,
        Some(&six().public[0]),
        &check_cobalt_coin_key,
    )
    .unwrap();
    assert!(matches!(
        header.body,
        MessageBody::Portion {
            count: 3,
            more: 0,
            ..
        }
    ));
    assert_eq!(
        votes.iter().map(|s| &s.frame).collect::<BTreeSet<_>>(),
        n.stored_messages().iter().collect()
    );
}

#[test]
fn re_signed_coin_mail_skips_verification_only_for_recorded_contributions() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let tag = coin_tag(&chain(), 2, 0, None).unwrap();
    take_coin_pairings();
    for body in [share(11, 1, tag), whole(11, tag)] {
        let first = frame(1, 2, body.clone());
        let repeated = frame(1, 2, body);
        assert_ne!(first, repeated);
        assert!(n.receive(&first).unwrap().is_empty());
        assert_eq!(take_coin_pairings(), 1);
        let stored = n.stored_state();
        let checked = n.check_coin_gossip(&repeated).unwrap();
        assert_eq!(n.receive_checked(&repeated, checked), Err(Error::Duplicate));
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(n.stored_state(), stored);
    }
    assert_eq!(
        n.receive(&frame(2, 2, share(11, 1, tag))),
        Err(Error::InvalidSubset)
    );
    // A second relay has its own log entry and must pass verification.
    let wrong = MessageBody::Coin {
        tag,
        public_key: point(11),
        signature: scalar(12).sign_tag(&tag.0).unwrap(),
    };
    assert_eq!(n.receive(&frame(2, 2, wrong)), Err(Error::InvalidSignature));
    assert!(n.receive(&frame(2, 2, whole(11, tag))).unwrap().is_empty());
    assert_eq!(take_coin_pairings(), 2);
    assert_eq!(n.stored_messages().len(), 3);
}

#[test]
fn checked_coin_frames_bind_the_envelope_and_enforce_the_exact_slot_window() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let before = n.stored_state();
    for slot in [10, u64::MAX, 9] {
        let tag = coin_tag(&chain(), slot, 0, Some(0)).unwrap();
        for body in [share(11, 1, tag), whole(11, tag)] {
            let bytes = frame(1, slot, body);
            let checked = CheckedFrame::coin(&bytes).unwrap();
            assert_eq!(n.speculative(checked.message()), Some(true));
            assert!(!n.drops_future_gossip(n.owner(), &bytes));
            assert!(!n.drops_future_gossip(six().ids[1], &bytes));
            let mut altered = bytes.clone();
            *altered.last_mut().unwrap() ^= 1;
            assert!(!n.drops_future_gossip(n.owner(), &altered));
            assert!(!n.drops_future_gossip(six().ids[1], &altered));
            assert_eq!(
                n.receive_checked(&altered, checked),
                Err(Error::InconsistentLog)
            );
            if slot == 9 {
                // Transport parsing alone must not authenticate gossip.
                let forged = CheckedFrame::coin(&altered).unwrap();
                assert!(matches!(
                    n.receive_checked(&altered, forged),
                    Err(Error::Signature(_))
                ));
            }
            assert!(n.receive(&bytes).unwrap().is_empty());
            if slot > 9 {
                assert_eq!(n.stored_state(), before);
            }
        }
    }
    assert_eq!(n.stored_messages().len(), 2);
    assert!(n.stored_coins().is_empty());
}

#[test]
fn foreign_chain_coins_and_cont_cannot_bypass_admission_checks() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let before = n.stored_state();
    let mut foreign = chain();
    foreign.protocol_version += 1;
    let slot = n.lowest_unratified_slot() + 9;
    let tag = coin_tag(&foreign, slot, 0, None).unwrap();
    let encode = |body| {
        Message {
            chain: foreign.clone(),
            sender: six().ids[1],
            slot,
            body,
        }
        .encode(Some(&six().keys[1]))
        .unwrap()
    };
    for body in [share(11, 1, tag), whole(11, tag)] {
        let bytes = encode(body);
        let checked = CheckedFrame::coin(&bytes).unwrap();
        assert!(!n.drops_future_gossip(n.owner(), &bytes));
        assert_eq!(n.receive_checked(&bytes, checked), Err(Error::WrongChain));
        assert_eq!(n.receive(&bytes), Err(Error::WrongChain));
    }
    let bytes = encode(MessageBody::ValueCont {
        round: 0,
        values: vec![Value {
            amendment_digest: Digest([7; 48]),
            time: STEP,
        }],
    });
    assert!(ContRef::read(&bytes, &foreign).is_some());
    assert!(ContRef::read(&bytes, &chain()).is_none());
    assert_eq!(n.receive(&bytes), Err(Error::WrongChain));
    assert_eq!(n.stored_state(), before);
}

#[test]
fn future_share_and_coin_leave_mail_and_frames_empty_even_in_a_portion() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let slot = n.lowest_unratified_slot() + 9;
    let tag = coin_tag(&chain(), slot, 0, None).unwrap();
    let request = Message {
        chain: chain(),
        sender: n.owner(),
        slot: 0,
        body: MessageBody::GetMessages {
            first_slot: 1,
            first_time: STEP,
            senders: vec![six().ids[1]],
            start: 0,
            mark: Digest([0; 48]),
        },
    };
    let header = frame(
        2,
        0,
        MessageBody::Portion {
            request_digest: request.digest().unwrap(),
            count: 2,
            more: 0,
        },
    );
    let mut open = super::sync::OpenPortion::new(request, six().ids[2]).unwrap();
    open.receive_checked(&header, &six().public[2], |_| None)
        .unwrap();
    let mut page = [share(11, 1, tag), whole(11, tag)].map(|body| frame(1, slot, body));
    page.sort_by_cached_key(|bytes| {
        CheckedFrame::coin(bytes)
            .unwrap()
            .message()
            .digest()
            .unwrap()
    });
    for bytes in page {
        assert!(n.receive(&bytes).unwrap().is_empty());
        assert!(n.state.coin_mail.is_empty() && n.frames.is_empty());

        let checked = open
            .receive_checked_for(
                &bytes,
                &six().public[2],
                |id| n.known_keys().get(&id).map(Box::as_ref),
                Some(&n),
            )
            .unwrap();
        // Exercise the final guard independently of the envelope window.
        n.receive_coin(checked.message(), &bytes).unwrap();
        assert!(n.state.coin_mail.is_empty() && n.frames.is_empty());
        assert!(n.receive_checked(&bytes, checked).unwrap().is_empty());
        assert!(n.state.coin_mail.is_empty() && n.frames.is_empty());
    }
    assert!(open.complete());
}

#[test]
fn shares_from_different_subsets_cannot_pool_places() {
    let mut key = spec(11, 3);
    let subset = subset(&six().ids[..5], 1, 4);
    let digest = subset.digest(&chain());
    let place = subset.members().binary_search(&six().ids[2]).unwrap() as u16 + 1;
    key.subsets.insert(
        digest,
        CoinSubsetSpec {
            subset,
            commitment: vec![point(11), point(5)],
        },
    );
    let mut n = engine(std::slice::from_ref(&key));
    n.attach_coin_book(vec![key], LocalCoinSecrets::default())
        .unwrap();
    let tag = coin_tag(&chain(), 1, 0, Some(0)).unwrap();
    let a = Amendment {
        chain: chain(),
        slot: 1,
        previous: n.slot_state().previous,
        body: AmendmentBody::Validator {
            id: six().ids[5],
            action: ValidatorAction::Remove,
        },
    };
    n.propose(a.clone()).unwrap();
    n.operator_yes(a).unwrap();
    n.tick(STEP).unwrap();
    assert_eq!(n.awaiting_binary_coins(1), [(0, 0)]);
    let other = MessageBody::Share {
        tag,
        public_key: point(11),
        subset_digest: digest,
        place,
        share: scalar(11 + 5 * place as u8).sign_tag(&tag.0).unwrap(),
    };
    assert!(n
        .receive(&frame(1, 1, share(11, 1, tag)))
        .unwrap()
        .is_empty());
    assert!(n.receive(&frame(2, 1, other)).unwrap().is_empty());
    assert_eq!(n.envelope_counts(1).1, 2);
    assert!(n
        .pending_coin_keys()
        .iter()
        .all(|w| (w.collected, w.required) == (1, 2)));
    assert!(bodies(&n.receive(&frame(2, 1, share(11, 2, tag))).unwrap()).contains(&whole(11, tag)));
}

#[test]
fn share_and_coin_portions_resume_in_rising_digest_order_across_slots() {
    let specs = vec![spec(11, 3)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    // Holder 1 is outside the view. Multiple tags share a slot and type.
    let mut frames = Vec::new();
    for (slot, round) in (2..=9).flat_map(|k| [(k, None), (k, Some(0))]) {
        let tag = coin_tag(&chain(), slot, 0, round).unwrap();
        for body in [share(11, 1, tag), whole(11, tag)] {
            let bytes = frame(1, slot, body);
            assert!(n.receive(&bytes).unwrap().is_empty());
            frames.push(bytes);
        }
    }
    frames.sort_by_cached_key(|bytes| {
        let msg = Message::decode(bytes, Some(&six().public[1]), &check_cobalt_coin_key).unwrap();
        (msg.slot, msg.digest().unwrap())
    });
    let mut request = Message {
        chain: chain(),
        sender: six().ids[2],
        slot: 0,
        body: MessageBody::GetMessages {
            first_slot: 2,
            first_time: STEP,
            senders: vec![six().ids[1]],
            start: 0,
            mark: Digest([0; 48]),
        },
    };
    let mut received = Vec::new();
    loop {
        let page = n.answer_get_messages_with_limit(&request, 30_000).unwrap();
        let mut open = super::sync::OpenPortion::new(request, six().ids[0]).unwrap();
        for (i, reply) in page.into_iter().enumerate() {
            open.receive(
                &reply.frame,
                &six().public[0],
                |id| n.known_keys().get(&id).map(Box::as_ref),
                &check_cobalt_coin_key,
            )
            .unwrap();
            if i != 0 {
                received.push(reply.frame);
            }
        }
        assert!(open.complete());
        assert!(received.len() <= frames.len());
        let Some(next) = open.next_request() else {
            break;
        };
        let last = Message::decode(
            received.last().unwrap(),
            Some(&six().public[1]),
            &check_cobalt_coin_key,
        )
        .unwrap();
        assert!(
            matches!(next.body, MessageBody::GetMessages { start: 1, first_slot, mark, .. }
            if first_slot == last.slot && mark == last.digest().unwrap())
        );
        request = next;
    }
    assert_eq!(received, frames);
    assert!(n.is_coin_participant(six().ids[1]));
    let cursor = n.get_messages_request_for(six().ids[1]).unwrap();
    let MessageBody::GetMessages { senders, .. } =
        Message::decode(&cursor, Some(&six().public[0]), &check_cobalt_coin_key)
            .unwrap()
            .body
    else {
        panic!()
    };
    assert!(senders.contains(&six().ids[1]));
}

#[test]
fn atomic_delivery_recovery_and_removal_preserve_the_right_slot_keys() {
    let specs = vec![spec(11, 3), spec(23, 0)];
    let local = || {
        let mut s = secrets(11);
        s.dealer_secrets.insert(point(23), scalar(23));
        s
    };
    let mut n = engine(&specs);
    n.attach_coin_book(specs.clone(), local()).unwrap();
    // Both signatures arrive early. Neither may be relayed before step 5.
    let later = coin_tag(&chain(), 2, 0, Some(0)).unwrap();
    for key in [11, 23] {
        assert!(n
            .receive(&frame(1, 2, whole(key, later)))
            .unwrap()
            .is_empty());
    }
    assert!(n.coin_shares_still_needed());
    n.install_view(
        TrustView::new(
            chain(),
            six().ids[0],
            5,
            2,
            vec![subset(&six().ids[..1], 0, 1)],
        )
        .unwrap(),
    )
    .unwrap();
    let a = removal(1, genesis(&specs).start_digest, &specs[0]);
    n.propose(a.clone()).unwrap();
    n.operator_yes(a.clone()).unwrap();
    let first = bodies(&n.tick(STEP).unwrap());
    let tag = coin_tag(&chain(), 1, 0, Some(0)).unwrap();
    assert!(first.contains(&share(11, 0, tag)) && first.contains(&whole(23, tag)));
    assert!(n.stored_coins().is_empty());
    assert_eq!(
        n.deliver_binary_coin(1, 0, 0, true),
        Err(Error::UnexpectedCoin)
    );
    for round in 0..32 {
        let tag = coin_tag(&chain(), 1, 0, Some(round)).unwrap();
        let out = n.receive(&frame(1, 1, share(11, 1, tag))).unwrap();
        let sent = bodies(&out);
        assert!(sent.contains(&whole(11, tag)));
        let mut keys = [(point(11), scalar(11)), (point(23), scalar(23))];
        keys.sort_by_key(|(k, _)| k.clone());
        let coin = coin_value(tag, &keys.map(|(_, s)| s.sign_tag(&tag.0).unwrap())).unwrap();
        assert_eq!(
            n.stored_coins()[&1].binary[round as usize].1.coin,
            coin_bit(coin)
        );
        if coin_bit(coin) {
            assert!(sent
                .iter()
                .any(|b| matches!(b, MessageBody::BinaryFinish { bit: true, .. })));
            assert!(!sent.contains(&whole(23, later)));
            assert!(!sent.contains(&whole(11, later)));
            break;
        }
    }
    let winner = n.ratified()[&1];
    assert!(n.coin_shares_still_needed());
    let last = removal(2, a.digest().unwrap(), &specs[1]);
    assert!(!n.eligible(&last));
    assert!(n.operator_yes(last.clone()).unwrap().is_empty());
    assert!(!n.supports(&last));
    assert!(n
        .receive(&frame(2, 2, whole(11, later)))
        .unwrap()
        .is_empty());
    let future = coin_tag(&chain(), 3, 0, None).unwrap();
    let after_removal = n.stored_state();
    for body in [share(11, 2, future), whole(11, future)] {
        assert!(n.receive(&frame(2, 3, body)).unwrap().is_empty());
        assert_eq!(n.stored_state(), after_removal);
    }
    // Recovery only has local disk, including the relayed whole signatures.
    let mut stored = n.stored_state();
    stored.stored_frames.retain(|f| {
        ParsedFrame::parse_run(f, &check_cobalt_coin_key)
            .unwrap()
            .message
            .sender
            == six().ids[0]
    });
    let (mut restored, _) = SlotsEngine::from_stored_state(
        genesis(&specs),
        &six().keys[0],
        &[],
        &stored,
        &check_cobalt_coin_key,
    )
    .unwrap();
    assert!(restored
        .attach_coin_book(specs, local())
        .unwrap()
        .is_empty());
    assert_eq!(restored.stored_coins(), stored.stored_coins);
    restored.mark_block_final(STEP, [(1, winner)]).unwrap();
    assert!(!restored.coin_shares_still_needed());
    let round = restored.slot_proof(1).unwrap().round;
    restored.prune_finalized().unwrap();
    let slots: Vec<_> = restored
        .stored_messages()
        .iter()
        .filter_map(|f| {
            let m = ParsedFrame::parse_run(f, &check_cobalt_coin_key)
                .unwrap()
                .message;
            matches!(m.body.type_code(), 15 | 16).then_some(m.slot)
        })
        .collect();
    assert!(slots.is_empty());
    let pruned = restored.stored_state();
    assert_eq!(pruned.pruned_slots.get(&1), Some(&(winner, round)));
    assert!(restored.value_run(1).is_none());
    for body in [share(11, 1, tag), whole(11, tag)] {
        let late = frame(1, 1, body);
        assert!(restored.receive(&late).unwrap().is_empty());
        assert_eq!(restored.stored_state(), pruned);
        assert!(restored.value_run(1).is_none());
        let mut bad = pruned.clone();
        bad.stored_frames.push(late);
        assert!(matches!(
            SlotsEngine::from_stored_state(
                genesis(&[spec(11, 3), spec(23, 0)]),
                &six().keys[0],
                &[],
                &bad,
                &check_cobalt_coin_key
            ),
            Err(Error::InconsistentLog)
        ));
    }
}

#[test]
fn late_predecessor_text_unblocks_value_coin_and_signing_under_changed_view() {
    let specs = vec![spec(11, 3), spec(23, 4)];
    let ids = &six().ids;
    let mut n = SlotsEngine::new(
        view(ids[0], vec![subset(&ids[1..2], 0, 1)]),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), secrets(11)).unwrap();
    n.install_view(TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[2..3], 0, 1)]).unwrap())
        .unwrap();
    let a = removal(1, genesis(&specs).start_digest, &specs[1]);
    let winner = Value {
        amendment_digest: a.digest().unwrap(),
        time: STEP,
    };
    let accept = |v: Value| MessageBody::Accept {
        amendment_digest: v.amendment_digest,
        time: v.time,
    };
    let finish = |bit| MessageBody::BinaryFinish {
        cob10_round: 0,
        round: 0,
        bit,
    };
    for body in [
        MessageBody::ValueFinish {
            round: 0,
            value: winner,
        },
        finish(true),
        accept(winner),
    ] {
        n.receive(&frame(1, 1, body)).unwrap();
    }
    assert_eq!(n.lowest_unratified_slot(), 2);
    assert_eq!(n.slot_state().applied_through, 0);
    let values = vec![
        Value {
            amendment_digest: Digest([4; 48]),
            time: 2 * STEP,
        },
        Value {
            amendment_digest: Digest([5; 48]),
            time: 2 * STEP,
        },
    ];
    let tag = coin_tag(&chain(), 2, 0, None).unwrap();
    // A holder outside both views is still an authenticated source.
    assert!(n
        .receive(&frame(5, 2, share(11, 5, tag)))
        .unwrap()
        .is_empty());
    assert!(n.speculative_bytes(six().ids[5]) > 0);
    n.assert_speculation_consistent();
    for body in [
        accept(values[0]),
        accept(values[1]),
        MessageBody::ValueCont { round: 0, values },
        finish(false),
    ] {
        let sends = n.receive(&frame(2, 2, body)).unwrap();
        assert!(!bodies(&sends)
            .iter()
            .any(|m| matches!(m.type_code(), 15 | 16)));
        n.assert_speculation_consistent();
    }
    assert_eq!(n.value_run(2).unwrap().awaiting_value_coins(), [0]);
    assert!(n.stored_coins().is_empty());
    let out = n.receive(&frame(1, 0, MessageBody::Amendment(a))).unwrap();
    assert_eq!(n.speculative_bytes(six().ids[5]), 0);
    n.assert_speculation_consistent();
    let sent = bodies(&out);
    assert!(sent.contains(&share(11, 0, tag)));
    assert!(sent.contains(&whole(11, tag)));
    assert!(out.iter().all(|o| n.stored_messages().contains(&o.frame)));
    let decision = n.stored_coins()[&2].value[0];
    assert_eq!(
        decision.coin,
        coin_value(tag, &[scalar(11).sign_tag(&tag.0).unwrap()])
            .unwrap()
            .0
    );
    assert!(sent.contains(&MessageBody::ValueInit {
        round: 1,
        value: decision.est
    }));
    assert!(n.coin_shares_still_needed());
}

#[test]
fn attachment_resumes_a_waiting_run_and_checks_the_durable_decision() {
    let specs = vec![spec(11, 0)];
    let mut n = engine(&specs);
    let proposed = Amendment {
        chain: chain(),
        slot: 1,
        previous: genesis(&specs).start_digest,
        body: AmendmentBody::Validator {
            id: six().ids[5],
            action: ValidatorAction::Remove,
        },
    };
    n.propose(proposed.clone()).unwrap();
    n.operator_yes(proposed).unwrap();
    n.tick(STEP).unwrap();
    let load = |stored| {
        SlotsEngine::from_stored_state(
            genesis(&specs),
            &six().keys[0],
            &[],
            stored,
            &check_cobalt_coin_key,
        )
        .unwrap()
        .0
    };
    let waiting = n.stored_state();
    let mut restored = load(&waiting);
    assert_eq!(restored.awaiting_binary_coins(1), [(0, 0)]);
    let mut local = secrets(11);
    local.dealer_secrets.insert(point(11), scalar(11));
    let sends = bodies(&restored.attach_coin_book(specs.clone(), local).unwrap());
    assert!(sends.contains(&whole(11, coin_tag(&chain(), 1, 0, Some(0)).unwrap())));
    assert_eq!(restored.lowest_unratified_slot(), 2);
    let mut tampered = restored.stored_state();
    tampered.stored_coins.get_mut(&1).unwrap().binary[0].1.coin ^= true;
    let mut bad = load(&tampered);
    assert_eq!(
        bad.attach_coin_book(specs.clone(), secrets(11)),
        Err(Error::InconsistentLog)
    );
}

#[test]
fn only_storable_coin_mail_reaches_the_pairing() {
    use super::MAX_SPECULATIVE_BYTES_PER_SIGNER;
    use crate::v2::slots_tests::{proof, LIAR};

    let ids = &six().ids;
    // The last validator is a holder for key 23 only, outside our view.
    let trusted = subset(&ids[..5], 1, 4);
    let mut retired = spec(11, 0);
    retired.subsets = BTreeMap::from([(
        trusted.digest(&chain()),
        CoinSubsetSpec {
            subset: trusted.clone(),
            commitment: vec![point(11), point(3)],
        },
    )]);
    let specs = vec![retired, spec(23, 1)];
    let mut n = SlotsEngine::new(
        view(ids[0], vec![trusted]),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    let remove = removal(1, genesis(&specs).start_digest, &specs[0]);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let tag = Digest::coin_tag(&chain(), 1, 0, None);
    let ignored = |n: &mut SlotsEngine<'_>, bytes: Vec<u8>| {
        let before = n.stored_state();
        take_coin_pairings();
        assert!(n.receive(&bytes).unwrap().is_empty());
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(n.stored_state(), before);
    };
    ignored(
        &mut n,
        frame(1, 0, share(23, 1, start_coin_tag(&chain(), &point(23)))),
    );
    ignored(&mut n, frame(0, 1, share(23, 0, tag)));
    ignored(&mut n, frame(LIAR, 1, whole(11, tag)));
    ignored(&mut n, frame(1, 1, whole(99, tag)));
    ignored(&mut n, frame(1, 10, share(23, 1, tag)));
    n.speculation
        .used
        .insert(ids[LIAR], MAX_SPECULATIVE_BYTES_PER_SIGNER);
    ignored(&mut n, frame(LIAR, 1, share(23, LIAR, tag)));
    n.speculation.used.remove(&ids[LIAR]);

    let winner = Value {
        amendment_digest: remove.digest().unwrap(),
        time: STEP,
    };
    n.propose(remove).unwrap();
    proof(&mut n, 1, winner);
    assert_eq!(n.lowest_unratified_slot(), 2);
    assert!(n.active(1));
    let late = frame(1, 1, share(23, 1, tag));
    ignored(&mut n, late.clone());
    ignored(&mut n, frame(1, 2, whole(11, tag)));
    n.mark_block_final(STEP, [(1, winner)]).unwrap();
    assert!(!n.active(1));
    ignored(&mut n, late.clone());
    n.prune_finalized().unwrap();
    assert!(n.is_pruned(1));
    ignored(&mut n, late);

    for body in [share(23, LIAR, tag), whole(23, tag)] {
        let bytes = frame(LIAR, 2, body);
        let len = n.stored_messages().len();
        assert!(n.receive(&bytes).unwrap().is_empty());
        assert_eq!(take_coin_pairings(), 1);
        assert_eq!(&n.stored_messages()[len..], std::slice::from_ref(&bytes));
        assert_eq!(n.receive(&bytes), Err(Error::Duplicate));
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(n.stored_messages().len(), len + 1);
    }
}

#[test]
fn discarded_coin_mail_checks_the_envelope_but_skips_pairing() {
    use super::MAX_SPECULATIVE_BYTES_PER_SIGNER;
    use crate::v2::slots_tests::{proof, LIAR};
    let specs = vec![spec(11, 0), spec(23, 1)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    let remove = removal(1, genesis(&specs).start_digest, &specs[0]);
    n.propose(remove.clone()).unwrap();
    proof(
        &mut n,
        1,
        Value {
            amendment_digest: remove.digest().unwrap(),
            time: STEP,
        },
    );
    assert_eq!(n.slot_state().coin_keys.len(), 1);
    let tag = Digest::coin_tag(&chain(), 2, 7, Some(0));
    let wrong = scalar(99).sign_tag(&tag.0).unwrap();
    let before = n.stored_state();
    for (slot, key, full) in [
        (0, 23, false),
        (2, 11, false),
        (11, 23, false),
        (2, 23, true),
        (2, 23, false),
    ] {
        let discard = slot != 2 || key == 11 || full;
        n.speculation.used.insert(
            six().ids[LIAR],
            if full {
                MAX_SPECULATIVE_BYTES_PER_SIGNER
            } else {
                0
            },
        );
        let tag = if slot == 0 {
            start_coin_tag(&chain(), &point(key))
        } else {
            tag
        };
        let mut bodies = vec![share(key, LIAR, tag)];
        if slot != 0 {
            bodies.push(whole(key, tag));
        }
        for mut body in bodies {
            match &mut body {
                MessageBody::Share { share, .. } => *share = wrong,
                MessageBody::Coin { signature, .. } => *signature = wrong,
                _ => unreachable!(),
            }
            let f = frame(LIAR, slot, body);
            take_coin_pairings();
            assert!(!n.drops_future_gossip(six().ids[1], &f));
            let checked = n.check_coin_gossip(&f).unwrap();
            let result = n.receive_checked(&f, checked);
            if discard {
                assert!(result.unwrap().is_empty());
            } else {
                assert_eq!(result, Err(Error::InvalidSignature));
            }
            let mut forged = f;
            *forged.last_mut().unwrap() ^= 1;
            assert!(matches!(n.receive(&forged), Err(Error::Signature(_))));
            assert_eq!(take_coin_pairings(), usize::from(!discard));
            assert_eq!(n.stored_state(), before);
        }
    }
}

#[test]
fn speculative_coin_flood_checks_tag_subset_place_and_current_key() {
    use crate::v2::slots_tests::{assert_full, invented, near_limit, proof, signed_flood, LIAR};

    let specs = vec![spec(11, 0), spec(23, 1)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    let tag = |k| Digest::coin_tag(&chain(), k, 0, Some(0));
    let (pk, digest, place, secret) = holder(11, LIAR);
    let mut invalid = share(11, LIAR, tag(1));
    if let MessageBody::Share { subset_digest, .. } = &mut invalid {
        *subset_digest = invented(100);
    }
    for body in [invalid, share(11, 1, tag(1))] {
        assert_eq!(n.receive(&frame(LIAR, 1, body)), Err(Error::InvalidSubset));
    }
    assert!(n.stored_messages().is_empty());
    assert_eq!(n.buffered_counts(), (0, 0, 0));
    near_limit(&mut n);
    // All 15,000 envelopes and BLS signatures are valid. Even an invented
    // whole coin must stay within its signer's budget, without a local relay.
    let dealer = scalar(11);
    for f in signed_flood(|i| {
        let tag = invented(i);
        if i % 2 == 0 {
            MessageBody::Coin {
                tag,
                public_key: pk.clone(),
                signature: dealer.sign_tag(&tag.0).unwrap(),
            }
        } else {
            MessageBody::Share {
                tag,
                public_key: pk.clone(),
                subset_digest: digest,
                place,
                share: secret.sign_tag(&tag.0).unwrap(),
            }
        }
    }) {
        assert!(n.receive(&f).unwrap().is_empty());
    }
    assert_full(&n);
    assert_eq!(n.envelope_counts(1), (0, 12));
    for (k, body) in [
        (0, share(11, LIAR, start_coin_tag(&chain(), &pk))),
        (1, share(11, LIAR, tag(1))),
        (1, whole(11, tag(1))),
    ] {
        let f = frame(LIAR, k, body);
        assert!(!n.drops_future_gossip(six().ids[1], &f));
        let checked = n.check_coin_gossip(&f).unwrap();
        assert!(n.receive_checked(&f, checked).unwrap().is_empty());
        assert!(!n.stored_messages().contains(&f));
    }
    let honest = frame(1, 8, whole(11, tag(8)));
    n.receive(&honest).unwrap();
    assert_eq!(n.stored_messages().last(), Some(&honest));
    assert_eq!(n.speculative_bytes(six().ids[1]), honest.len() - 4);

    let remove = removal(1, genesis(&specs).start_digest, &specs[0]);
    n.propose(remove.clone()).unwrap();
    proof(
        &mut n,
        1,
        Value {
            amendment_digest: remove.digest().unwrap(),
            time: STEP,
        },
    );
    assert_eq!(n.slot_state().applied_through, 1);
    assert_eq!(n.envelope_counts(2), (0, 0));
    assert!(!n.stored_messages().contains(&honest));
    for k in [2, 3] {
        for body in [share(11, 1, tag(k)), whole(11, tag(k))] {
            let removed = frame(1, k, body);
            assert!(n.receive(&removed).unwrap().is_empty());
            assert!(!n.stored_messages().contains(&removed));
        }
        let valid = frame(1, k, share(23, 1, tag(k)));
        n.receive(&valid).unwrap();
        assert_eq!(n.stored_messages().last(), Some(&valid));
    }
}

#[test]
fn speculative_coin_waits_for_its_own_step_and_survives_unordered_recovery() {
    use crate::v2::binary::BitSet;
    use crate::v2::slots_tests::LIAR;
    use MessageBody::*;
    let specs = vec![spec(11, 0)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    let signer = six().ids[LIAR];
    let start = frame(
        LIAR,
        0,
        share(11, LIAR, start_coin_tag(&chain(), &point(11))),
    );
    n.receive(&start).unwrap();
    assert_eq!(n.envelope_counts(0), (0, 0));
    assert_eq!(n.speculative_bytes(signer), 0);

    let early = frame(
        LIAR,
        1,
        share(11, LIAR, Digest::coin_tag(&chain(), 1, 0, Some(0))),
    );
    let other = frame(LIAR, 1, whole(11, Digest::coin_tag(&chain(), 1, 0, None)));
    n.receive(&early).unwrap();
    n.receive(&other).unwrap();
    assert_eq!(n.speculative_bytes(signer), early.len() + other.len() - 8);
    let v = Value {
        amendment_digest: Digest([9; 48]),
        time: STEP,
    };
    for body in [
        ValueFinish { round: 0, value: v },
        BinaryInit {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
        BinaryAux {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
        BinaryConf {
            cob10_round: 0,
            round: 0,
            set: BitSet::One,
        },
    ] {
        for i in 1..=5 {
            n.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(n.awaiting_binary_coins(1), [(0, 0)]);
    assert_eq!(
        n.speculative_bytes(signer),
        other.len() + frame(LIAR, 1, ValueFinish { round: 0, value: v }).len() - 8
    );
    let mut stored = n.stored_state();
    stored.stored_frames.reverse();
    let (mut restored, _) = SlotsEngine::from_stored_state(
        genesis(&specs),
        &six().keys[0],
        &[],
        &stored,
        &check_cobalt_coin_key,
    )
    .unwrap();
    restored
        .attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    assert_eq!(
        restored.speculative_bytes(signer),
        n.speculative_bytes(signer)
    );
    // No value coin was requested, so no local relay exists.
    assert_eq!(restored.envelope_counts(1), (0, 2));
}

fn binary_steps(round: u32) -> [MessageBody; 4] {
    use crate::v2::binary::BitSet;
    use MessageBody::*;
    [
        ValueFinish {
            round,
            value: Value {
                amendment_digest: Digest([8; 48]),
                time: STEP,
            },
        },
        BinaryInit {
            cob10_round: round,
            round: 0,
            bit: true,
        },
        BinaryAux {
            cob10_round: round,
            round: 0,
            bit: true,
        },
        BinaryConf {
            cob10_round: round,
            round: 0,
            set: BitSet::One,
        },
    ]
}

#[test]
fn strong_finish_reserves_a_later_question_at_full_limit_and_on_restart() {
    use crate::v2::slots_tests::{assert_full, invented, near_limit, LIAR};
    let specs = vec![spec(11, 0), spec(23, 1)];
    let mut n = SlotsEngine::new(
        view(six().ids[0], vec![subset(&six().ids, 1, 4)]),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), LocalCoinSecrets::default())
        .unwrap();
    near_limit(&mut n);
    for i in 0..14 {
        n.receive(&frame(LIAR, 1, whole(11, invented(i)))).unwrap();
    }
    assert_full(&n);
    let used = n.speculative_bytes(six().ids[LIAR]);
    let tag = Digest::coin_tag(&chain(), 1, 7, Some(0));
    let early = frame(4, 1, share(23, 4, tag));
    n.receive(&early).unwrap();
    let before = n.speculative_bytes(six().ids[4]);
    assert_eq!(before, early.len() - 4);
    for body in binary_steps(7) {
        for i in 1..=4 {
            n.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(n.current_round(1), 0);
    assert_eq!(n.awaiting_binary_coins(1), [(7, 0)]);
    assert!(!n
        .speculative(CheckedFrame::coin(&early).unwrap().message())
        .unwrap());
    for body in [share(11, LIAR, tag), whole(23, tag)] {
        let f = frame(LIAR, 1, body);
        assert!(!n.drops_future_gossip(six().ids[1], &f));
        n.receive(&f).unwrap();
        assert!(n.stored_messages().contains(&f));
        assert_eq!(n.speculative_bytes(six().ids[LIAR]), used);
    }
    let mut snapshot = n.stored_state();
    snapshot.stored_frames.reverse();
    drop(n);
    let (mut n, _) = SlotsEngine::from_stored_state(
        genesis(&specs),
        &six().keys[0],
        &[],
        &snapshot,
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    assert_eq!(n.speculative_bytes(six().ids[LIAR]), used);
    assert_eq!(n.awaiting_binary_coins(1), [(7, 0)]);
    let waits = n.pending_coin_keys();
    assert_eq!(waits.len(), 1);
    assert_eq!((waits[0].collected, waits[0].required), (1, 2));
    assert_eq!(waits[0].public_key, bytes_to_hex(point(11).as_bytes()));
    let out = n.receive(&frame(1, 1, share(11, 1, tag))).unwrap();
    assert!(bodies(&out).contains(&whole(11, tag)));
    assert_eq!(n.stored_coins()[&1].binary[0].0, 7);
}

#[test]
fn buffered_later_coins_wait_for_cob8_step_five_even_across_restart() {
    let specs = vec![spec(11, 3), spec(23, 4)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs.clone(), secrets(11)).unwrap();
    let tag = Digest::coin_tag(&chain(), 1, 8, Some(0));
    let mut early = vec![];
    for body in [share(11, 5, tag), whole(23, tag)] {
        let f = frame(5, 1, body);
        assert!(n.receive(&f).unwrap().is_empty());
        early.push(f);
    }
    let bytes: usize = early.iter().map(|f| f.len() - 4).sum();
    assert_eq!(n.speculative_bytes(six().ids[5]), bytes);
    let [finish, init, aux, conf] = binary_steps(8);
    for body in [finish, init, aux] {
        for i in 1..=5 {
            let out = n.receive(&frame(i, 1, body.clone())).unwrap();
            assert!(!bodies(&out)
                .iter()
                .any(|b| matches!(b.type_code(), 15 | 16)));
        }
    }
    for i in 1..=3 {
        let out = n.receive(&frame(i, 1, conf.clone())).unwrap();
        assert!(!bodies(&out)
            .iter()
            .any(|b| matches!(b.type_code(), 15 | 16)));
    }
    assert!(n.awaiting_binary_coins(1).is_empty());
    let mut snapshot = n.stored_state();
    snapshot.stored_frames.reverse();
    let load = |snapshot: &super::StoredState| {
        let (mut n, _) = SlotsEngine::from_stored_state(
            genesis(&specs),
            &six().keys[0],
            &[],
            snapshot,
            &check_cobalt_coin_key,
        )
        .unwrap();
        let sends = n.attach_coin_book(specs.clone(), secrets(11)).unwrap();
        (n, sends)
    };
    let (mut restored, sends) = load(&snapshot);
    assert!(sends.is_empty());
    let last = frame(4, 1, conf);
    let before = restored.speculative_bytes(six().ids[5]);
    let out = bodies(&restored.receive(&last).unwrap());
    for body in [share(11, 0, tag), whole(11, tag), whole(23, tag)] {
        assert!(out.contains(&body));
    }
    assert_eq!(restored.speculative_bytes(six().ids[5]), before - bytes);
    assert_eq!(restored.stored_coins()[&1].binary[0].0, 8);
    snapshot.stored_frames.insert(0, last);
    let (replayed, sends) = load(&snapshot);
    assert!(bodies(&sends).contains(&whole(11, tag)));
    assert_eq!(replayed.stored_coins(), restored.stored_coins());
    assert_eq!(replayed.speculative_bytes(six().ids[5]), before - bytes);
}

#[test]
fn wire_rejects_bad_g1_before_window_or_duplicate_filtering() {
    let specs = vec![spec(11, 0)];
    let mut n = engine(&specs);
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();
    let mut identity = [0; 48];
    identity[0] = 0xc0;
    for k in [1, 10] {
        let tag = Digest::coin_tag(&chain(), k, 0, None);
        for good in [share(11, 1, tag), whole(11, tag)] {
            n.receive(&frame(1, k, good.clone())).unwrap();
            let wrong = scalar(99).sign_tag(&tag.0).unwrap();
            for bad in [[0; 48], identity, [0xff; 48], wrong] {
                let mut body = good.clone();
                match &mut body {
                    MessageBody::Share { share, .. } => *share = bad,
                    MessageBody::Coin { signature, .. } => *signature = bad,
                    _ => unreachable!(),
                }
                let f = frame(1, k, body);
                if bad != wrong {
                    assert!(matches!(
                        ParsedFrame::parse(&f, &check_cobalt_coin_key),
                        Err(Error::InvalidSignature)
                    ));
                }
                if bad == wrong && k == 10 {
                    assert!(n.receive(&f).unwrap().is_empty());
                } else {
                    assert_eq!(n.receive(&f), Err(Error::InvalidSignature));
                }
            }
        }
    }
}

#[test]
fn later_value_round_uses_buffered_shares_and_whole_signature() {
    use MessageBody::*;
    let specs = vec![spec(11, 3), spec(23, 4)];
    let mut n = SlotsEngine::new(
        view(six().ids[0], vec![subset(&six().ids[1..2], 0, 1)]),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs, secrets(11)).unwrap();
    let tag = Digest::coin_tag(&chain(), 1, 6, None);
    for body in [whole(23, tag), share(11, 5, tag)] {
        assert!(n.receive(&frame(5, 1, body)).unwrap().is_empty());
    }
    assert!(n.speculative_bytes(six().ids[5]) > 0);
    let values = [4, 5].map(|b| Value {
        amendment_digest: Digest([b; 48]),
        time: STEP,
    });
    for body in [
        ValueInit {
            round: 6,
            value: values[0],
        },
        ValueInit {
            round: 6,
            value: values[1],
        },
        ValueCont {
            round: 6,
            values: values.to_vec(),
        },
    ] {
        let out = n.receive(&frame(1, 1, body)).unwrap();
        assert!(!bodies(&out)
            .iter()
            .any(|m| matches!(m.type_code(), 15 | 16)));
    }
    let out = n
        .receive(&frame(
            1,
            1,
            BinaryFinish {
                cob10_round: 6,
                round: 0,
                bit: false,
            },
        ))
        .unwrap();
    let sent = bodies(&out);
    for body in [share(11, 0, tag), whole(11, tag), whole(23, tag)] {
        assert!(sent.contains(&body));
    }
    assert_eq!(n.speculative_bytes(six().ids[5]), 0);
    assert_eq!(n.stored_coins()[&1].value[0].round, 6);
}

#[test]
fn binary_finish_cancelling_awaited_coin_recharges_exempt_share() {
    use crate::v2::binary::BitSet;
    use MessageBody::{
        Accept, BinaryAux, BinaryConf, BinaryFinish, BinaryInit, ValueCont, ValueElect,
    };

    let specs = vec![spec(11, 0), spec(23, 1)];
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(&specs),
        &check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(specs, LocalCoinSecrets::default())
        .unwrap();

    let values = [1u8, 2].map(|b| Value {
        amendment_digest: Digest([b; 48]),
        time: STEP,
    });
    for v in values {
        for peer in 1..=5 {
            n.receive(&frame(
                peer,
                1,
                Accept {
                    amendment_digest: v.amendment_digest,
                    time: v.time,
                },
            ))
            .unwrap();
        }
    }
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueElect {
                round: 0,
                value: values[0],
            },
        ))
        .unwrap();
        n.receive(&frame(
            peer,
            1,
            ValueCont {
                round: 0,
                values: values.to_vec(),
            },
        ))
        .unwrap();
        n.receive(&frame(
            peer,
            1,
            BinaryInit {
                cob10_round: 0,
                round: 0,
                bit: false,
            },
        ))
        .unwrap();
        n.receive(&frame(
            peer,
            1,
            BinaryAux {
                cob10_round: 0,
                round: 0,
                bit: false,
            },
        ))
        .unwrap();
        n.receive(&frame(
            peer,
            1,
            BinaryConf {
                cob10_round: 0,
                round: 0,
                set: BitSet::Zero,
            },
        ))
        .unwrap();
    }
    assert_eq!(n.awaiting_binary_coins(1), vec![(0, 0)]);

    // Peer 5 sends a Share for the currently awaited binary coin: exempt!
    let tag = coin_tag(&chain(), 1, 0, Some(0)).unwrap();
    let share_frame = frame(5, 1, share(11, 5, tag));
    n.receive(&share_frame).unwrap();
    let before = n.speculative_bytes(six().ids[5]);
    n.assert_speculation_consistent();

    // Strong BinaryFinish(false) closes question 0 without consuming the binary coin!
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: false,
            },
        ))
        .unwrap();
        n.assert_speculation_consistent();
    }
    // Slot 1 is still open (awaiting value coin), and peer 5's share is now charged!
    assert_eq!(n.lowest_unratified_slot(), 1);
    assert!(n.awaiting_binary_coins(1).is_empty());
    assert_eq!(
        n.speculative_bytes(six().ids[5]),
        before + (share_frame.len() - 4)
    );
    n.assert_speculation_consistent();
}
