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
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[test]
fn authenticated_newcomer_catches_up_36_slots_from_overlapping_default_tcp_peers() {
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
    let remotes = peers
        .each_ref()
        .map(|p| client.connect(p.local_addr().unwrap()).unwrap());
    let deadline = Instant::now() + Duration::from_secs(45);
    while client.peers().count() != 2 || peers.iter().any(|p| p.peers().count() != 1) {
        for p in &mut peers {
            p.poll().unwrap();
        }
        client.poll().unwrap();
        assert!(Instant::now() < deadline);
    }
    let slot_offset = 4 + chain.encode().len() + 32;
    let slot_of =
        |frame: &[u8]| u64::from_be_bytes(frame[slot_offset..slot_offset + 8].try_into().unwrap());
    let mut pages = 0;
    let mut total = 0;
    let mut fetched = BTreeSet::new();
    while slow.lowest_unratified_slot() <= SLOTS {
        let before = slow.lowest_unratified_slot();
        pages += 1;
        for i in 0..2 {
            client
                .try_send(remotes[i], &slow.get_messages_request_for(ids[i]).unwrap())
                .unwrap();
        }
        let mut outstanding = 2;
        while outstanding > 0 {
            assert!(Instant::now() < deadline);
            for (p, n) in peers.iter_mut().zip(&mut sources) {
                for req in p.poll().unwrap() {
                    assert_eq!(req.peer_id, ids[6].0);
                    assert!(n.receive(&req.frame).unwrap().is_empty());
                    let answers = n
                        .receive_authenticated_request(
                            &req.frame,
                            ValidatorId(req.peer_id),
                            &req.peer_key,
                        )
                        .unwrap();
                    assert!(!answers.is_empty() && answers.len() <= 32);
                    outstanding += answers.len() - 1;
                    let mut last = 0;
                    for a in answers {
                        assert_eq!(a.recipient, Some(ids[6]));
                        let slot = slot_of(&a.frame);
                        assert!(slot >= last);
                        last = slot;
                        p.try_send_answer(&req, &a.frame).unwrap();
                    }
                }
            }
            for event in client.poll().unwrap() {
                outstanding -= 1;
                assert!(event.requested);
                if event.addr == remotes[1] {
                    assert_eq!(
                        client.charge(&event, PeerCharge::Duplicate).unwrap(),
                        ChargeResult::Keep
                    );
                }
                if slot_of(&event.frame) > 0 {
                    total += 1;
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
        assert!(slow.lowest_unratified_slot() > before);
    }
    assert!(pages > 16);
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
