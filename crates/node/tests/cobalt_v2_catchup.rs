//! End-to-end STEP 5A catch-up across the transport/consensus boundary.
use postfiat_consensus_cobalt::v2::{
    slots::{GenesisConfig, RuleCatalog, SlotsEngine, CHECK_INTERVAL_MS},
    wire::{
        Amendment, AmendmentBody, Chain, CoinKey, Digest, EssentialSubset, Message, MessageBody::*,
        PublicKey, TrustView, ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87};
use postfiat_network::cobalt_v2::{ChargeResult, CobaltV2Transport, PeerCharge, TransportConfig};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

#[test]
fn authenticated_newcomer_catches_up_36_slots_over_encrypted_tcp_across_views() {
    const SLOTS: u64 = 36;
    let chain = Chain::new("catch-up", [6; 48], 2).unwrap();
    let keys: Vec<_> = (0..7)
        .map(|i| signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap())
        .collect();
    let ids: Vec<_> = keys
        .iter()
        .map(|key| ValidatorId::from_public_key(&key.public_key).unwrap())
        .collect();
    let public: Vec<PublicKey> = keys[..6]
        .iter()
        .map(|key| key.public_key.as_slice().try_into().unwrap())
        .collect();
    let genesis = GenesisConfig {
        start_digest: Digest([0; 48]),
        first_time: CHECK_INTERVAL_MS,
        initial_validators: BTreeMap::from([(ids[0], Box::new(public[0]))]),
        initial_coin_keys: BTreeSet::from([(ids[0], CoinKey::new([0x80; 96], &|_| true).unwrap())]),
        catalog: RuleCatalog::default(),
    };
    let make_node = |i: usize| {
        let mut members = ids[..if i == 6 { 5 } else { 6 }].to_vec();
        members.sort();
        let subset = EssentialSubset::new(members, if i == 6 { 0 } else { 1 }, 5).unwrap();
        let view = TrustView::new(chain.clone(), ids[i], 1, 1, vec![subset]).unwrap();
        SlotsEngine::new(view, &keys[i], &public, genesis.clone(), &|_| true).unwrap()
    };
    let mut sources = [make_node(0), make_node(1)];
    let mut slow = make_node(6);
    let mut previous = genesis.start_digest;
    let mut listed = Vec::new();
    for slot in 1..=SLOTS {
        let a = Amendment {
            chain: chain.clone(),
            slot,
            previous,
            body: AmendmentBody::Setting {
                name: "fee".into(),
                value: slot,
            },
        };
        previous = a.digest().unwrap();
        let time = slot * CHECK_INTERVAL_MS;
        let v = Value {
            amendment_digest: previous,
            time,
        };
        listed.push((slot, v));
        for n in &mut sources {
            n.propose(a.clone()).unwrap();
        }
        for body in [
            ValueFinish { round: 0, value: v },
            BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
            Accept {
                amendment_digest: previous,
                time,
            },
        ] {
            for i in 0..5 {
                let frame = Message {
                    chain: chain.clone(),
                    slot,
                    sender: ids[i],
                    body: body.clone(),
                }
                .encode(Some(&keys[i]))
                .unwrap();
                for n in &mut sources {
                    n.receive(&frame).unwrap();
                }
            }
        }
    }
    for n in &mut sources {
        n.mark_block_final(SLOTS * CHECK_INTERVAL_MS, listed.iter().copied())
            .unwrap();
        n.prune_finalized().unwrap();
        assert_eq!(n.stored_messages().len(), 15 * SLOTS as usize);
        assert!(!n.known_keys().contains_key(&ids[6]));
    }
    slow.mark_block_final(SLOTS * CHECK_INTERVAL_MS, listed)
        .unwrap();
    let bind = |i: usize, n: &SlotsEngine<'_>| {
        CobaltV2Transport::bind(
            "127.0.0.1:0".parse().unwrap(),
            TransportConfig::default(),
            chain.clone(),
            &keys[i],
            n.view_for_slot(1).trusted_list(),
        )
        .unwrap()
    };
    let mut peers = [bind(0, &sources[0]), bind(1, &sources[1])];
    let mut client = bind(6, &slow);
    client
        .set_known_keys(slow.known_keys().values().map(Box::as_ref))
        .unwrap();
    let remotes = [0, 1].map(|i| {
        client
            .connect_expected(peers[i].local_addr().unwrap(), ids[i])
            .unwrap()
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while client.peers().count() != 2 {
        for p in &mut peers {
            assert!(p.poll().unwrap().is_empty());
            assert_eq!(p.peers().count(), 0);
        }
        client.poll().unwrap();
        assert!(Instant::now() < deadline);
    }
    // The first protected GET-MESSAGES confirms each inbound connection.
    for remote in remotes {
        client
            .try_send(remote, &slow.get_messages_request().unwrap())
            .unwrap();
    }
    let mut pages = [0; 2];
    let mut total = 0;
    let mut fetched = BTreeSet::new();
    let mut outstanding = 2;
    let mut queues = [VecDeque::new(), VecDeque::new()];
    while outstanding > 0 {
        assert!(Instant::now() < deadline);
        for (i, (p, n)) in peers.iter_mut().zip(&mut sources).enumerate() {
            for req in p.poll().unwrap() {
                assert_eq!(req.peer_id, ids[6].0);
                assert!(n.receive(&req.frame).unwrap().is_empty());
                let request =
                    Message::decode(&req.frame, Some(req.peer_key.as_slice()), &|_| true).unwrap();
                assert_eq!(request.sender, ValidatorId(req.peer_id));
                // One source uses the default 64 MiB, larger than the
                // transport queue. The other forces mid-slot resumptions.
                let answers = if i == 1 && matches!(request.body, GetMessages { .. }) {
                    n.answer_get_messages_with_limit(&request, 150_000).unwrap()
                } else {
                    n.receive_authenticated_request(
                        &req.frame,
                        ValidatorId(req.peer_id),
                        &req.peer_key,
                    )
                    .unwrap()
                };
                if matches!(request.body, GetMessages { .. }) {
                    let header =
                        Message::decode(&answers[0].frame, Some(&public[i]), &|_| true).unwrap();
                    assert!(matches!(header.body,Portion{count,request_digest,..}
                        if count as usize == answers.len()-1 && request_digest==request.digest().unwrap()));
                }
                outstanding += answers.len() - 1;
                queues[i].push_back((req, VecDeque::from(answers)));
            }
            while let Some((req, answers)) = queues[i].front_mut() {
                let a = answers.front().unwrap();
                assert_eq!(a.recipient, Some(ids[6]));
                match p.try_send_answer(req, &a.frame) {
                    Ok(()) => {
                        answers.pop_front();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => panic!("{e}"),
                }
                if answers.is_empty() {
                    queues[i].pop_front();
                }
            }
        }
        for event in client.poll().unwrap() {
            let i = usize::from(event.addr == remotes[1]);
            outstanding -= 1;
            assert!(event.requested);
            if i == 1 {
                assert_eq!(
                    client.charge(&event, PeerCharge::Duplicate).unwrap(),
                    ChargeResult::Keep
                );
            }
            if let Some(next) = event.next_request {
                assert!(matches!(next.body, GetMessages { start: 1, .. }));
                client
                    .try_send(event.addr, &next.encode(Some(&keys[6])).unwrap())
                    .unwrap();
                outstanding += 1;
            }
            match event.frame[4 + chain.encode().len() + 40] {
                31 => {
                    pages[i] += 1;
                    continue;
                }
                23 => {}
                1..=13 => total += 1,
                other => panic!("unexpected response {other}"),
            }
            for o in slow.receive(&event.frame).unwrap() {
                if let GetAmendment(d) =
                    Message::decode(&o.frame, Some(&keys[6].public_key), &|_| true)
                        .unwrap()
                        .body
                {
                    if fetched.insert(d) {
                        client.try_send(remotes[0], &o.frame).unwrap();
                        outstanding += 1;
                    }
                }
            }
        }
        assert_eq!(client.peers().count(), 2);
        std::thread::yield_now();
    }
    assert_eq!(pages[0], 1);
    assert!(pages[1] > 16);
    assert_eq!(total, 2 * 15 * SLOTS as usize);
    assert_eq!(slow.ratified(), sources[0].ratified());
    assert_eq!(slow.slot_state(), sources[0].slot_state());
    assert_eq!(slow.slot_state().applied_through, SLOTS);
    for (p, n) in peers.iter().zip(&sources) {
        assert_eq!(p.charge_drops(), 0);
        let state = n.stored_state();
        assert!(!state.known_keys.contains_key(&ids[6]));
        assert!(!state.signed_views.contains_key(&ids[6]));
        assert!(!state.views.iter().any(|v| v.trusts(ids[6])));
    }
    assert_eq!(client.charge_drops(), 0);
}
