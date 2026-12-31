//! End-to-end STEP 5A catch-up across the transport/consensus boundary.
use postfiat_consensus_cobalt::v2::{
    slots::{GenesisConfig, RuleCatalog, SlotsEngine, StoredState, CHECK_INTERVAL_MS},
    wire::{
        Amendment, AmendmentBody, Chain, CoinKey, Digest, EssentialSubset, Message, MessageBody::*,
        PublicKey, SignedTrustView, TrustView, ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87};
use postfiat_network::cobalt_v2::{ChargeResult, CobaltV2Transport, PeerCharge, TransportConfig};
use postfiat_storage::cobalt_v2_store::{CobaltV2DiskStore, CobaltV2Snapshot};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

// This newcomer only receives proofs and fetched texts. It has no local
// coin decisions, operator proposals or compacted slots. Round-trip every
// populated field through the actual on-disk encoding.
fn disk_round_trip(dir: &std::path::Path, state: StoredState) -> StoredState {
    let snapshot = CobaltV2Snapshot {
        frames: state.stored_frames.clone(),
        views: state.views.iter().map(TrustView::encode).collect(),
        signed_views: state
            .signed_views
            .values()
            .map(SignedTrustView::encode)
            .collect(),
        known_keys: state.known_keys.values().map(|k| k.to_vec()).collect(),
        used_through: state.used_through,
        pending: state.pending.iter().map(|(k, d)| (*k, d.0)).collect(),
        slots_with_valid_value: state.slots_with_valid_value.clone(),
        final_block_z: state.final_block_z,
        final_block_x: state.final_x_ms,
        listed_amendments: state
            .listed_amendments
            .iter()
            .map(|(&k, v)| (k, (v.amendment_digest.0, v.time)))
            .collect(),
        ..Default::default()
    };
    CobaltV2DiskStore::open(dir)
        .unwrap()
        .commit(&snapshot)
        .unwrap();
    let loaded = CobaltV2DiskStore::open(dir)
        .unwrap()
        .load_existing()
        .unwrap()
        .unwrap();
    assert_eq!(loaded, snapshot);
    let known_keys: BTreeMap<ValidatorId, Box<PublicKey>> = loaded
        .known_keys
        .into_iter()
        .map(|bytes| {
            let id = ValidatorId::from_public_key(&bytes).unwrap();
            (id, Box::new(bytes.try_into().unwrap()))
        })
        .collect();
    let views: Vec<_> = loaded
        .views
        .iter()
        .map(|b| TrustView::decode(b).unwrap())
        .collect();
    let owner = views[0].owner;
    let signed_views = loaded
        .signed_views
        .iter()
        .map(|bytes| {
            let signed = SignedTrustView::decode(bytes, known_keys[&owner].as_slice()).unwrap();
            (signed.view().owner, signed)
        })
        .collect();
    let restored = StoredState {
        views,
        signed_views,
        known_keys,
        used_through: loaded.used_through,
        stored_frames: loaded.frames,
        pending: loaded
            .pending
            .into_iter()
            .map(|(k, d)| (k, Digest(d)))
            .collect(),
        slots_with_valid_value: loaded.slots_with_valid_value,
        final_block_z: loaded.final_block_z,
        final_x_ms: loaded.final_block_x,
        listed_amendments: loaded
            .listed_amendments
            .into_iter()
            .map(|(k, (d, time))| {
                (
                    k,
                    Value {
                        amendment_digest: Digest(d),
                        time,
                    },
                )
            })
            .collect(),
        stored_coins: BTreeMap::new(),
        operator_yeses: Vec::new(),
        retained_texts: BTreeMap::new(),
        pruned_slots: BTreeMap::new(),
        last_pruned_check: loaded.last_pruned_check,
        pruned_checks_through: loaded.pruned_checks_through,
    };
    assert_eq!(restored, state);
    restored
}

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
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
        initial_validators: BTreeMap::from([(
            ids[0],
            postfiat_consensus_cobalt::v2::wire::ValidatorKeys::new(public[0], [1; 64]),
        )]),
        initial_coin_subsets: BTreeMap::new(),
        initial_coin_keys: BTreeSet::from([(ids[0], CoinKey::new([0x80; 96], &|_| true).unwrap())]),
        catalog: RuleCatalog::default(),
    };
    let make_node = |i: usize| {
        let mut members = ids[..if i == 6 { 5 } else { 6 }].to_vec();
        members.sort();
        let subset = EssentialSubset::new(members, if i == 6 { 0 } else { 1 }, 5).unwrap();
        let view = TrustView::new(chain.clone(), ids[i], 1, 1, vec![subset]).unwrap();
        let known = if i == 6 { &public[..1] } else { &public };
        SlotsEngine::new(view, &keys[i], known, genesis.clone(), &|_| true).unwrap()
    };
    let mut sources = [make_node(0), make_node(1)];
    let mut slow = make_node(6);
    let dir = tempfile::tempdir().unwrap();
    let mut restarted = false;
    let restart = |state: StoredState| {
        let from_disk = disk_round_trip(dir.path(), state);
        let (engine, due) =
            SlotsEngine::from_stored_state(genesis.clone(), &keys[6], &[], &from_disk, &|_| true)
                .unwrap();
        assert!(due.iter().all(|o| o.recipient.is_some()));
        engine
    };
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
    let z = SLOTS * CHECK_INTERVAL_MS;
    slow.mark_block_final(z, listed.iter().copied()).unwrap();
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
        client.poll_for(&slow).unwrap();
        assert!(Instant::now() < deadline);
    }
    // Only peer 0's key is provisioned. Bootstrap the directory through
    // this authenticated connection before requesting forwarded messages.
    assert_eq!(slow.known_keys().len(), 2);
    let mut missing = ids[1..5].to_vec();
    missing.sort();
    assert_eq!(slow.missing_view_keys(), missing);
    for target in missing {
        let before = Message::decode(
            &slow.get_messages_request().unwrap(),
            Some(&keys[6].public_key),
            &|_| true,
        )
        .unwrap();
        let GetMessages { senders, .. } = before.body else {
            unreachable!()
        };
        assert!(!senders.contains(&target));
        assert!(senders.iter().all(|id| slow.known_keys().contains_key(id)));
        assert_eq!(senders.len(), slow.known_keys().len() - 1);
        let get = slow.get_key_request(target).unwrap();
        client.try_send(remotes[0], &get).unwrap();
        while !slow.known_keys().contains_key(&target) {
            assert!(Instant::now() < deadline);
            for request in peers[0].poll().unwrap() {
                assert_eq!(request.frame, get);
                let answer = sources[0]
                    .receive_authenticated_request(&request.frame, ids[6], &request.peer_key)
                    .unwrap();
                assert_eq!(answer.len(), 1);
                peers[0]
                    .try_send_answer(&request, &answer[0].frame)
                    .unwrap();
            }
            for event in client.poll_for(&slow).unwrap() {
                assert!(event.requested);
                assert_eq!(event.peer_id, ids[0].0);
                assert!(matches!(
                    Message::decode(&event.frame, None, &|_| true).unwrap().body,
                    Key(_)
                ));
                slow.receive(&event.frame).unwrap();
                assert!(slow.known_keys().contains_key(&target));
            }
        }
    }
    assert!(slow.missing_view_keys().is_empty());
    client
        .set_known_keys(slow.known_keys().values().map(Box::as_ref))
        .unwrap();
    let get = slow.get_messages_request().unwrap();
    let mut expected = ids[..5].to_vec();
    expected.sort();
    assert!(
        matches!(Message::decode(&get, Some(&keys[6].public_key), &|_| true).unwrap().body,
        GetMessages { senders, .. } if senders == expected)
    );
    for remote in remotes {
        client.try_send(remote, &get).unwrap();
    }
    let mut pages = [0; 2];
    let mut total = 0;
    let mut fetched = BTreeSet::new();
    let mut texts = VecDeque::new();
    let mut in_flight = 0;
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
        for event in client.poll_for(&slow).unwrap() {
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
                23 => in_flight -= 1,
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
                        texts.push_back(o.frame);
                        outstanding += 1;
                    }
                }
            }
        }
        // The first source is writing 540 consecutive proof frames. Ask
        // the short-portion source for texts so replies can meet the real
        // ten-second deadline without interleaving a PORTION.
        while in_flight < postfiat_node::cobalt_v2_runtime::MAX_IN_FLIGHT_TEXTS {
            let Some(request) = texts.pop_front() else {
                break;
            };
            client.try_send(remotes[1], &request).unwrap();
            in_flight += 1;
        }
        if !restarted && slow.lowest_unratified_slot() > SLOTS / 2 {
            assert!(slow.lowest_unratified_slot() <= SLOTS);
            let ratified = slow.ratified().clone();
            slow = restart(slow.stored_state());
            assert_eq!(slow.ratified(), &ratified);
            assert!(slow.missing_view_keys().is_empty());
            restarted = true;
        }
        assert_eq!(client.peers().count(), 2);
        std::thread::yield_now();
    }
    assert!(restarted);
    assert_eq!(fetched.len(), SLOTS as usize);
    assert_eq!(in_flight, 0);
    assert_eq!(pages[0], 1);
    assert!(pages[1] > 16);
    assert_eq!(total, 2 * 15 * SLOTS as usize);
    assert_eq!(slow.ratified(), sources[0].ratified());
    assert!(slow.is_complete_up_to(z));
    slow = restart(slow.stored_state());
    assert_eq!(slow.ratified(), sources[0].ratified());
    assert!(slow.is_complete_up_to(z));
    for &(slot, value) in &listed {
        let proof = slow.slot_proof(slot).unwrap();
        let mut own = Vec::new();
        for frame in &proof.frames {
            let offset = 4 + chain.encode().len();
            if frame[offset..offset + 32] == ids[6].0 {
                let vote = Message::decode(frame, Some(&keys[6].public_key), &|_| true).unwrap();
                assert_eq!((vote.sender, vote.slot), (ids[6], slot));
                own.push(vote.body);
            }
        }
        assert_eq!(own.len(), 3, "slot {slot}");
        assert!(own.contains(&Accept {
            amendment_digest: value.amendment_digest,
            time: value.time
        }));
        assert!(own.contains(&BinaryFinish {
            cob10_round: 0,
            round: 0,
            bit: true
        }));
        assert!(own.contains(&ValueFinish { round: 0, value }));
    }
    // COB-19 (3): neither a contradictory listing nor an extra, unratified
    // amendment grants final coverage, even on a fully caught-up node.
    for slot in [1, SLOTS + 1] {
        let mut state = slow.stored_state();
        state.listed_amendments.insert(
            slot,
            Value {
                amendment_digest: Digest([0xff; 48]),
                time: z,
            },
        );
        let (mismatch, _) =
            SlotsEngine::from_stored_state(genesis.clone(), &keys[6], &[], &state, &|_| true)
                .unwrap();
        assert_eq!(mismatch.ratified(), slow.ratified());
        assert!(!mismatch.is_complete_up_to(z));
        assert!(mismatch.first_incomplete_time().is_some_and(|t| t <= z));
    }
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
