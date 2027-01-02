use super::*;
use aws_lc_rs::kem;
use postfiat_consensus_cobalt::v2::wire::{
    check_cobalt_coin_key, Chain, CoinKey, Digest, ValidatorId as Id,
};
use postfiat_crypto_provider::sha3_384_bytes;
use postfiat_crypto_provider::{sha3_256_bytes, signature, SignatureScheme::MlDsa87};
use std::io::Cursor;
use std::sync::OnceLock;

#[test]
fn framing_is_exact_and_rejects_bad_lengths_before_payload() {
    let mut bytes = Cursor::new([frame(b"x"), frame(b"two")].concat());
    assert_eq!(read_frame(&mut bytes).unwrap(), b"x");
    assert_eq!(read_frame(&mut bytes).unwrap(), b"two");
    assert!(write_frame(&mut Vec::new(), &[]).is_err());
    assert_eq!(check_len(64 * 1024 * 1024).unwrap(), 64 * 1024 * 1024);
    for n in [0, (COBALT_V2_MAX_FRAME_BYTES + 1) as u32, u32::MAX] {
        let mut input = Cursor::new([n.to_be_bytes(), [1; 4]].concat());
        assert_eq!(
            read_frame(&mut input).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(input.position(), 4);
    }
    for n in 0..7 {
        assert_eq!(
            read_frame(&mut &frame(b"abc")[..n]).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
}

#[test]
fn decay_is_independent_per_connection_with_subsecond_precision() {
    use ChargeResult::*;
    use PeerCharge::*;
    let cfg = PeerChargeConfig::default();
    let mut honest = PeerChargeTracker::new(cfg);
    for i in 0..10000 {
        assert_eq!(honest.charge(Valid, i * 10), Keep);
    }
    let mut liar = PeerChargeTracker::new(cfg);
    for _ in 0..32 {
        assert_eq!(liar.charge(Duplicate, 1000), Keep);
    }
    assert_eq!(liar.charge(Valid, 0), ShouldDrop);
    assert_eq!(honest.charge(Valid, 100000), Keep);
    let mut burst = PeerChargeTracker::new(cfg);
    assert_eq!(burst.charge(BadSignature, 0), Keep);
    assert_eq!(burst.charge(Malformed, 0), Keep);
    assert_eq!(burst.charge(AnswerBytes(1024), 0), Keep);
    assert_eq!(burst.charge(BadSignature, 4000), Keep);
    assert_eq!(burst.charge(Oversized, 4000), ShouldDrop);
}

fn frame(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    write_frame(&mut out, bytes).unwrap();
    out
}

fn key(i: usize) -> &'static SignatureKeyPair {
    static KEYS: OnceLock<Vec<SignatureKeyPair>> = OnceLock::new();
    &KEYS.get_or_init(|| {
        let mut keys: Vec<_> = (0..5)
            .map(|i| signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap())
            .collect();
        keys.sort_by_key(|k| sha3_256_bytes(&k.public_key));
        keys
    })[i]
}

fn id(i: usize) -> ValidatorId {
    sha3_256_bytes(&key(i).public_key)
}

fn server(i: usize, config: TransportConfig) -> CobaltV2Transport<'static> {
    CobaltV2Transport::bind(
        "127.0.0.1:0".parse().unwrap(),
        config,
        vec![0; 53],
        key(i),
        BTreeSet::<ValidatorId>::new(),
    )
    .unwrap()
}

fn until(mut test: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !test() {
        assert!(Instant::now() < end, "transport did not progress");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn confirmation(a: &CobaltV2Transport<'_>) -> Vec<u8> {
    Message {
        chain: Chain::decode(&a.local.chain).unwrap(),
        sender: Id(a.local.id),
        slot: 0,
        body: MessageBody::GetKey(Id(a.local.id)),
    }
    .encode(None)
    .unwrap()
}

fn connect(
    a: &mut CobaltV2Transport<'_>,
    b: &mut CobaltV2Transport<'_>,
) -> (SocketAddr, SocketAddr) {
    let remote = a.connect(b.local_addr().unwrap()).unwrap();
    assert_eq!(
        a.try_send(remote, &frame(b"before authentication"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotConnected
    );
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap();
        a.peer_id(remote) == Some(b.local.id)
    });
    let request = confirmation(a);
    a.try_send(remote, &request).unwrap();
    let mut other = None;
    until(|| {
        a.poll().unwrap();
        for e in b.poll().unwrap() {
            assert_eq!(e.frame, request);
            assert_eq!(e.peer_id, a.local.id);
            other = Some(e.addr);
        }
        other.is_some()
    });
    let other = other.unwrap();
    (remote, other)
}

#[test]
fn sixty_four_silent_handshakes_and_full_stranger_pool_cannot_displace_members() {
    let mut b = server(
        0,
        TransportConfig {
            max_strangers: 1,
            ..Default::default()
        },
    );
    assert_eq!(b.config.handshake_timeout, Duration::from_secs(10));
    b.set_view_members(BTreeSet::from([id(1)]));
    let mut stranger = server(2, TransportConfig::default());
    connect(&mut stranger, &mut b);
    let addr = b.local_addr().unwrap();
    let silent: Vec<_> = (0..64).map(|_| TcpStream::connect(addr).unwrap()).collect();
    until(|| {
        b.poll().unwrap();
        b.pending.len() == 64
    });
    let mut a = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let member = vote(1, 1);
    let reply = vote(0, 1);
    a.try_send(remote, &member).unwrap();
    until(|| {
        a.poll().unwrap();
        let Some(event) = b.poll().unwrap().pop() else {
            return false;
        };
        assert_eq!(event.addr, other);
        assert_eq!(event.peer_id, id(1));
        assert_eq!(event.peer_key.as_slice(), key(1).public_key);
        assert_eq!(event.frame, member);
        b.try_send_answer(&event, &reply).unwrap();
        true
    });
    until(|| {
        b.poll().unwrap();
        a.poll().unwrap().iter().any(|e| e.frame == reply)
    });
    assert_eq!(b.peers.len(), 2);
    assert_eq!(b.pending.len(), 63);
    let start = b.pending.values().map(|h| h.start).max().unwrap();
    b.poll_at(start + Duration::from_secs(9)).unwrap();
    assert!(!b.pending.is_empty());
    b.poll_at(start + Duration::from_secs(10)).unwrap();
    assert!(b.pending.is_empty());
    for mut socket in silent {
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut received = Vec::new();
        socket.read_to_end(&mut received).unwrap();
        assert!(received.is_empty());
    }
    assert_eq!(b.peer_id(other), Some(id(1)));
    b.set_view_members(BTreeSet::<ValidatorId>::new());
    assert_eq!(b.peers.len(), 1);
}

// Build the Appendix A transcript independently of the transport.
fn record(i: usize, role: u8, parent: &[u8], material: &[u8]) -> Vec<u8> {
    let random = [0xa5; 32];
    let bytes = [
        b"postfiat.cobalt.handshake.v2\0".as_slice(),
        &[0; 53],
        &[role],
        &id(i),
        &random,
        parent,
        material,
    ]
    .concat();
    let sig = signature::sign(MlDsa87, &key(i).private_key, b"postfiat.cobalt.v2", &bytes).unwrap();
    [key(i).public_key.as_slice(), &random, material, &sig].concat()
}

#[test]
fn wrong_key_and_bad_handshake_signature_never_deliver_frames() {
    let dk = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).unwrap();
    let ek = dk.encapsulation_key().unwrap().key_bytes().unwrap();
    for case in 0..5 {
        let mut b = server(0, TransportConfig::default());
        let mut raw = TcpStream::connect(b.local_addr().unwrap()).unwrap();
        let mut hello = record(1, 0, &[], ek.as_ref());
        assert_eq!(hello.len(), 8819);
        match case {
            0 => hello[..2592].copy_from_slice(&key(2).public_key),
            1 => hello[8818] ^= 1,
            2 => hello = record(1, 1, &[], ek.as_ref()),
            3 => hello = record(1, 0, &[], &[255; 1568]),
            _ => hello = record(0, 0, &[], ek.as_ref()),
        }
        raw.write_all(&hello).unwrap();
        until(|| {
            assert!(b.poll().unwrap().is_empty());
            b.pending.is_empty()
        });
        assert!(b.peers.is_empty());
    }
}

#[test]
fn slow_maximum_frame_resets_both_timers_and_stalled_partial_read_expires() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    // This test isolates write progress from the request deadline.
    answer_confirmation(&mut a, &mut b, other);
    let mut data = frame(&vec![0xa5; COBALT_V2_MAX_FRAME_BYTES]);
    data[PREFIX..PREFIX + a.local.chain.len()].copy_from_slice(&a.local.chain);
    a.try_send(remote, &data).unwrap();
    assert_eq!(
        a.try_send(remote, &frame(b"x")).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    let start = Instant::now();
    let mut now = start;
    loop {
        let before_written = a.peers[&remote].written;
        let before_incoming = b.peers[&other].incoming.len();
        a.poll_at(now).unwrap();
        let received = b.poll_at(now).unwrap();
        assert!(a.peers.contains_key(&remote) && b.peers.contains_key(&other));
        if let Some(event) = received.first() {
            assert_eq!(event.frame, data);
            break;
        }
        let moved = a.peers[&remote].written.saturating_sub(before_written).max(
            b.peers[&other]
                .incoming
                .len()
                .saturating_sub(before_incoming),
        );
        // Advance synthetic clock proportionally to bytes moved (~35 s across 64 MiB)
        // so both fast and slow loopbacks exercise the > 20 s timer-reset window reliably.
        let step_ms = ((moved as u128 * 35_000) / COBALT_V2_MAX_FRAME_BYTES as u128) as u64;
        now += Duration::from_millis(step_ms.max(1));
        assert!(now.duration_since(start) < Duration::from_secs(120));
        std::thread::yield_now();
    }
    assert!(now.duration_since(start) > Duration::from_secs(20));
    a.peers
        .get_mut(&remote)
        .unwrap()
        .stream
        .write_all(&[0, 0])
        .unwrap();
    until(|| {
        b.poll_at(now).unwrap();
        b.peers[&other].incoming.len() == 2
    });
    b.poll_at(now + Duration::from_secs(9)).unwrap();
    assert_eq!(b.peers.len(), 1);
    b.poll_at(now + Duration::from_secs(10)).unwrap();
    assert!(b.peers.is_empty());
}

#[test]
fn bounded_writes_and_oversized_disconnect() {
    let mut a = server(
        0,
        TransportConfig {
            queue_depth: 1,
            ..Default::default()
        },
    );
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let mut bytes = frame(&vec![7; QUANTUM * 2 + 1]);
    bytes[PREFIX..PREFIX + a.local.chain.len()].copy_from_slice(&a.local.chain);
    a.try_send(remote, &bytes).unwrap();
    assert_eq!(
        a.try_send(remote, &bytes).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert!(a.try_send(remote, &bytes[1..]).is_err());
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap().iter().any(|e| e.frame == bytes)
    });
    b.peers
        .get_mut(&other)
        .unwrap()
        .stream
        .write_all(&u32::MAX.to_be_bytes())
        .unwrap();
    until(|| {
        a.poll().unwrap();
        a.peers.is_empty()
    });
}

#[test]
fn unrequested_flood_and_invalid_signatures_drop_only_their_connection() {
    let mut b = server(
        0,
        TransportConfig {
            charges: PeerChargeConfig {
                drop_threshold: 4,
                decay_per_sec: 0,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut a = server(1, TransportConfig::default());
    b.set_view_members(BTreeSet::from([id(1)]));
    let mut liar = server(2, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let (spam, _) = connect(&mut liar, &mut b);
    for slot in 1..=4 {
        liar.try_send(spam, &vote(2, slot)).unwrap();
    }
    a.try_send(remote, &vote(1, 1)).unwrap();
    let mut good = None;
    let mut count = 0;
    until(|| {
        a.poll().unwrap();
        liar.poll().unwrap();
        for e in b.poll().unwrap() {
            if e.addr == other {
                good = Some(e);
            } else {
                count += 1;
            }
        }
        b.peers.len() == 1 && good.is_some()
    });
    assert_eq!(count, 3);
    assert_eq!(b.charge_drops(), 1);
    assert_eq!(
        b.charge(&good.unwrap(), PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    assert_eq!(b.charge_drops(), 2);
    assert!(b.peers.is_empty());
}

fn coin_gossip() -> [MessageBody; 2] {
    // Transport checks G1 and G2. The engine verifies the pairing.
    let secret =
        postfiat_crypto_provider::cobalt_coin::CoinSecretShare::from_bytes(&[1; 32]).unwrap();
    let public_key = CoinKey::new(secret.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let tag = Digest([3; 48]);
    let signature = secret.sign_tag(&tag.0).unwrap();
    let share = MessageBody::Share {
        tag,
        public_key: public_key.clone(),
        subset_digest: Digest([4; 48]),
        place: 1,
        share: signature,
    };
    let coin = MessageBody::Coin {
        tag,
        public_key,
        signature,
    };
    [share, coin]
}

#[test]
fn live_vote_history_remembers_a_full_rotation_and_evicts_the_oldest() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, _) = connect(&mut a, &mut b);
    let peer = a.peers.get_mut(&remote).unwrap();
    // Only exercise accounting. Vary the payload without signing 4097 votes.
    let mut frame = vote(1, 1);
    let mut repeated = |index: u32| {
        frame[4..8].copy_from_slice(&index.to_be_bytes());
        peer.repeated_live_vote(&frame)
    };
    for index in 0..4096 {
        assert!(!repeated(index));
    }
    assert!(repeated(0));
    assert!(!repeated(4096));
    assert!(!repeated(0));
}

#[test]
fn duplicate_charge_preserves_the_ordinary_coin_point_and_non_coin_penalty() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut a = server(0, cfg);
    let mut b = server(1, cfg);
    // COB-20 (3): trust-view members carry recent live history, so the first
    // live copy of each message pays only Valid (1 pt) and repeats pay DuplicateBytes.
    a.set_view_members(BTreeSet::from([id(1)]));
    let (remote, other) = connect(&mut a, &mut b);
    let [share, coin] = coin_gossip().map(|body| message(1, 1, body).encode(Some(key(1))).unwrap());
    for (frame, total) in [(share, 1), (coin, 2), (vote(1, 1), 3), (vote(1, 1), 20)] {
        let received = deliver_at(&mut a, &mut b, other, &frame, Instant::now());
        assert!(!received.requested);
        assert_eq!(
            a.charge(&received, PeerCharge::Duplicate).unwrap(),
            ChargeResult::Keep
        );
        assert_eq!(a.peers[&remote].charges.score, total * 1000);
    }
}

#[test]
fn answer_bytes_charge_asker_and_requested_duplicates_are_free() {
    use ChargeResult::*;
    use PeerCharge::*;
    let mut asker = PeerChargeTracker::new(PeerChargeConfig::default());
    for _ in 0..1050 {
        assert_eq!(asker.charge(AnswerBytes(4800), 0), Keep);
    }
    assert!(asker.score > 0);
    assert_eq!(
        asker.charge(AnswerBytes(COBALT_V2_MAX_FRAME_BYTES), 0),
        Keep
    );
    assert_eq!(
        asker.charge(AnswerBytes(COBALT_V2_MAX_FRAME_BYTES), 0),
        ShouldDrop
    );
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let request = get_messages(0);
    let header = portion(1, &request, 32);
    let mut answers: Vec<_> = (1..=30).map(|slot| vote(1, slot)).collect();
    let [share, coin] = coin_gossip();
    let mut same_slot = [message(1, 31, share), message(1, 31, coin)];
    same_slot.sort_by_key(|m| m.digest().unwrap());
    answers.extend(same_slot.map(|m| m.encode(Some(key(1))).unwrap()));
    for _ in 0..17 {
        a.try_send(remote, &request.encode(Some(key(0))).unwrap())
            .unwrap();
        let mut received = None;
        until(|| {
            a.poll().unwrap();
            received = b.poll().unwrap().pop();
            received.is_some()
        });
        let received = received.unwrap();
        b.try_send_answer(&received, &header).unwrap();
        assert_eq!(
            b.try_send(other, &frame(b"interleaved"))
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
        for reply in &answers {
            b.try_send_answer(&received, reply).unwrap();
        }
        let mut count = 0;
        until(|| {
            b.poll().unwrap();
            for event in a.poll().unwrap() {
                assert!(event.requested);
                assert_eq!(a.charge(&event, Duplicate).unwrap(), Keep);
                count += 1;
            }
            count == 33
        });
        assert_eq!(a.peers[&remote].charges.score, 0);
    }
    b.try_send(other, &answers[0]).unwrap();
    until(|| {
        b.poll().unwrap();
        a.poll().unwrap().iter().any(|e| !e.requested)
    });
    b.disconnect(other);
    assert!(b.peers.is_empty());
}

#[test]
fn stalled_writes_expire_even_if_reads_continue_and_answers_stay_on_their_socket() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    b.try_send(other, &vote(1, 1)).unwrap();
    let mut event = None;
    until(|| {
        b.poll().unwrap();
        event = a.poll().unwrap().pop();
        event.is_some()
    });
    let event = event.unwrap();
    let mut second = server(2, TransportConfig::default());
    let (same_addr, _) = connect(&mut second, &mut b);
    assert_eq!(same_addr, remote);
    assert_eq!(
        second
            .try_send_answer(&event, &frame(b"wrong connection"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotConnected
    );

    let data = frame(&vec![7; COBALT_V2_MAX_FRAME_BYTES]);
    a.try_send_answer(&event, &data).unwrap();
    // Leave b's read side unpolled until a's send buffer fills.
    let mut now = Instant::now();
    let mut stalled = 0;
    for _ in 0..1024 {
        now += Duration::from_millis(5);
        let previous = a.peers[&remote].written;
        a.poll_at(now).unwrap();
        if a.peers[&remote].written == previous {
            stalled += 1;
        } else {
            stalled = 0;
        }
        if stalled > 10 {
            break;
        }
    }
    assert!(stalled > 10 && a.peers[&remote].written > 0);
    // A ping can carry a delayed TCP acknowledgement and briefly free
    // more send space. Measure the deadline from the actual last write.
    for _ in 0..128 {
        now += Duration::from_millis(50);
        let peer = b.peers.get_mut(&other).unwrap();
        let ping = peer.session.seal(&vote(1, 2)).unwrap();
        peer.stream.write_all(&ping).unwrap();
        until(|| !a.poll_at(now).unwrap().is_empty());
        let p = &a.peers[&remote];
        if p.last_read > p.last_write.unwrap() {
            break;
        }
    }
    let last_write = a.peers[&remote].last_write.unwrap();
    assert!(a.peers[&remote].last_read > last_write);
    a.poll_at(last_write + Duration::from_secs(10)).unwrap();
    assert!(a.peers.is_empty());
}

fn message(i: usize, slot: u64, body: MessageBody) -> Message {
    Message {
        chain: Chain::decode(&[0; 53]).unwrap(),
        sender: Id(id(i)),
        slot,
        body,
    }
}
fn vote(i: usize, slot: u64) -> Vec<u8> {
    message(
        i,
        slot,
        MessageBody::BinaryFinish {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
    )
    .encode(Some(key(i)))
    .unwrap()
}
fn get_messages(i: usize) -> Message {
    message(
        i,
        0,
        MessageBody::GetMessages {
            first_slot: 1,
            first_time: 0,
            senders: vec![],
            start: 0,
            mark: Digest([0; 48]),
        },
    )
}
fn portion(i: usize, request: &Message, count: u32) -> Vec<u8> {
    Message {
        chain: request.chain.clone(),
        sender: Id(id(i)),
        slot: 0,
        body: MessageBody::Portion {
            request_digest: request.digest().unwrap(),
            count,
            more: 0,
        },
    }
    .encode(Some(key(i)))
    .unwrap()
}

#[test]
fn handshake_reflection_wrong_role_and_wrong_parent_are_rejected() {
    for case in 0..3 {
        let mut c = server(0, TransportConfig::default());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        c.connect(listener.local_addr().unwrap()).unwrap();
        let (mut raw, _) = listener.accept().unwrap();
        raw.set_nonblocking(true).unwrap();
        let mut hello = [0; 8819];
        let mut read = 0;
        until(|| {
            c.poll().unwrap();
            read += read_some(&mut raw, &mut hello[read..]).unwrap();
            read == hello.len()
        });
        assert_eq!(&hello[..2592], &key(0).public_key);
        let bytes = [
            b"postfiat.cobalt.handshake.v2\0".as_slice(),
            &[0; 53],
            &[0],
            &id(0),
            &hello[2592..4192],
        ]
        .concat();
        signature::verify(
            MlDsa87,
            &hello[..2592],
            b"postfiat.cobalt.v2",
            &bytes,
            &hello[4192..],
        )
        .unwrap();
        let mut parent = sha3_384_bytes(&bytes);
        let ek = kem::EncapsulationKey::new(&kem::ML_KEM_1024, &hello[2624..4192]).unwrap();
        let (ct, _) = ek.encapsulate().unwrap();
        if case == 1 {
            parent[0] ^= 1;
        }
        let reply = if case == 2 {
            hello.to_vec()
        } else {
            record(1, u8::from(case != 0), &parent, ct.as_ref())
        };
        raw.write_all(&reply).unwrap();
        until(|| {
            assert!(c.poll().unwrap().is_empty());
            c.pending.is_empty()
        });
        assert!(c.peers.is_empty());
    }
}

#[test]
fn expected_identity_and_first_protected_frame_are_required() {
    for expected in [id(1), id(2)] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let remote = a
            .connect_expected(b.local_addr().unwrap(), expected)
            .unwrap();
        until(|| {
            b.poll().unwrap();
            a.poll().unwrap();
            a.dials.is_empty() && a.pending.is_empty()
        });
        assert!(b.peers.is_empty());
        if expected == id(2) {
            assert!(a.peer_id(remote).is_none());
            until(|| {
                b.poll().unwrap();
                b.pending.is_empty()
            });
        } else {
            assert_eq!(a.peer_id(remote), Some(id(1)));
            let now = Instant::now();
            b.poll_at(now + Duration::from_secs(9)).unwrap();
            assert_eq!(b.pending.len(), 1);
            b.poll_at(now + Duration::from_secs(10)).unwrap();
            assert!(b.pending.is_empty());
        }
        assert!(b.peers.is_empty());
    }
}

#[test]
fn ciphertext_length_tag_and_sequence_fail_closed() {
    for case in 0..5 {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, _) = connect(&mut a, &mut b);
        let peer = a.peers.get_mut(&remote).unwrap();
        if case == 4 {
            peer.session.set_send_counter(u64::MAX);
            assert!(a.try_send(remote, &frame(b"overflow")).is_err());
            assert!(a.peers.is_empty());
        } else {
            if case == 3 {
                peer.session.set_send_counter(10);
            }
            let mut wire = peer.session.seal(&frame(b"protected")).unwrap();
            assert_eq!(wire.len(), 4 + 9 + 16);
            assert_eq!(wire[..4], 9u32.to_be_bytes());
            assert_ne!(&wire[4..13], b"protected");
            match case {
                0 => wire[4] ^= 1,
                1 => wire[3] -= 1,
                2 => *wire.last_mut().unwrap() ^= 1,
                _ => {}
            }
            peer.stream.write_all(&wire).unwrap();
        }
        until(|| {
            assert!(b.poll().unwrap().is_empty());
            b.peers.is_empty()
        });
    }
    assert_eq!(COBALT_V2_MAX_WIRE_BYTES, 67_108_884);
}

#[test]
fn member_replacement_waits_for_confirmation_and_keeps_one_place() {
    let mut b = server(
        1,
        TransportConfig {
            max_strangers: 0,
            ..Default::default()
        },
    );
    b.set_view_members(BTreeSet::from([id(0)]));
    let mut a = server(0, TransportConfig::default());
    let (_, old) = connect(&mut a, &mut b);
    let mut replacement = server(0, TransportConfig::default());
    let remote = replacement.connect(b.local_addr().unwrap()).unwrap();
    until(|| {
        b.poll().unwrap();
        replacement.poll().unwrap();
        replacement.peer_id(remote).is_some()
    });
    assert_eq!(b.peer_id(old), Some(id(0)));
    let request = confirmation(&replacement);
    replacement.try_send(remote, &request).unwrap();
    until(|| {
        replacement.poll().unwrap();
        let events = b.poll().unwrap();
        assert_eq!(b.peers.len(), 1);
        events.iter().any(|e| e.frame == request)
    });
    assert!(b.peer_id(old).is_none());
    until(|| {
        a.poll().unwrap();
        a.peers.is_empty()
    });
}

#[test]
fn simultaneous_dial_keeps_lower_ids_dial_in_both_completion_orders() {
    assert!(id(0) < id(1));
    for first in [0, 1] {
        let mut nodes = [
            server(0, TransportConfig::default()),
            server(1, TransportConfig::default()),
        ];
        let addresses = nodes.each_ref().map(|p| p.local_addr().unwrap());
        for i in 0..2 {
            nodes[i].set_view_members(BTreeSet::from([id(1 - i)]));
            nodes[i]
                .connect_expected(addresses[1 - i], id(1 - i))
                .unwrap();
        }
        until(|| {
            for p in &mut nodes {
                p.poll().unwrap();
            }
            nodes[0].peer_id(addresses[1]).is_some() && nodes[1].peer_id(addresses[0]).is_some()
        });
        for i in [first, 1 - first] {
            if nodes[i].peer_id(addresses[1 - i]).is_some() {
                let request = confirmation(&nodes[i]);
                nodes[i].try_send(addresses[1 - i], &request).unwrap();
            }
            for _ in 0..5 {
                for p in &mut nodes {
                    p.poll().unwrap();
                }
            }
        }
        until(|| {
            for p in &mut nodes {
                p.poll().unwrap();
            }
            nodes
                .iter()
                .all(|p| p.pending.is_empty() && p.peers.len() == 1)
        });
        assert_eq!(nodes[0].peer_id(addresses[1]), Some(id(1)));
        assert_eq!(nodes[1].peer_id(addresses[0]), None);
        assert_eq!(nodes[1].peers.values().next().unwrap().id, id(0));
    }
}

#[test]
fn r7_directional_keys_and_nonces_match_independent_vectors() {
    // Generated separately with SHA384, HKDF and AESGCM in Python cryptography.
    let secret: Vec<u8> = (0..32).collect();
    let digest = std::array::from_fn(|i| i as u8);
    for (client, expected) in [
        (
            true,
            [
                "f3be8c86050763aae31b091aace1ed9f43eca2",
                "6886c0ccfdfd55e2ef5000a9b6ba80d7421c28",
            ],
        ),
        (
            false,
            [
                "c34da9d215d1d9425a33f1fa388a73fa9fa132",
                "739e69eedd096b065b67c783fd79e618a8e329",
            ],
        ),
    ] {
        let mut session = Session::new(&secret, &digest, client).unwrap();
        for expected in expected {
            let encrypted = session.seal(&frame(b"abc")).unwrap();
            assert_eq!(
                postfiat_crypto_provider::bytes_to_hex(&encrypted[4..]),
                expected
            );
        }
    }
}

#[test]
fn invalid_coin_keys_close_requested_portions_and_amendment_replies() {
    use postfiat_consensus_cobalt::v2::wire::{Amendment, AmendmentBody};

    // Construct signed envelopes with the correct flags but an invalid G2 key.
    let bad = CoinKey::new([0x81; 96], &|_| true).unwrap();
    assert!(!check_cobalt_coin_key(bad.as_bytes()));
    let amendment = Amendment {
        chain: Chain::decode(&[0; 53]).unwrap(),
        slot: 1,
        previous: Digest([0; 48]),
        body: AmendmentBody::RemoveCoinKey {
            dealer: Id(id(1)),
            key: bad.clone(),
        },
    };
    let [_, mut coin] = coin_gossip();
    let MessageBody::Coin { public_key, .. } = &mut coin else {
        unreachable!()
    };
    *public_key = bad;
    for (request, reply) in [
        (get_messages(0), message(1, 1, coin)),
        (
            message(0, 0, MessageBody::GetAmendment(amendment.digest().unwrap())),
            message(1, 0, MessageBody::Amendment(amendment)),
        ),
    ] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        let req = request.encode(Some(key(0))).unwrap();
        a.try_send(remote, &req).unwrap();
        until(|| {
            a.poll().unwrap();
            b.poll().unwrap().iter().any(|e| e.frame == req)
        });
        if matches!(request.body, MessageBody::GetMessages { .. }) {
            let header = portion(1, &request, 1);
            b.try_send(other, &header).unwrap();
            until(|| {
                b.poll().unwrap();
                a.poll()
                    .unwrap()
                    .iter()
                    .any(|e| e.requested && e.frame == header)
            });
        }
        let bytes = reply.encode(Some(key(1))).unwrap();
        Message::decode(&bytes, Some(&key(1).public_key), &|_| true).unwrap();
        b.try_send(other, &bytes).unwrap();
        until(|| {
            b.poll().unwrap();
            assert!(a.poll().unwrap().is_empty());
            a.peers.is_empty()
        });
    }
}

#[test]
fn only_one_request_can_open_and_bad_portions_disconnect() {
    for case in 0..5 {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        let request = get_messages(0);
        let bytes = request.encode(Some(key(0))).unwrap();
        a.try_send(remote, &bytes).unwrap();
        assert_eq!(
            a.try_send(remote, &bytes).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        until(|| {
            a.poll().unwrap();
            !b.poll().unwrap().is_empty()
        });
        assert_eq!(
            a.try_send(remote, &bytes).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        let mut header = portion(1, &request, 1);
        match case {
            0 => *header.last_mut().unwrap() ^= 1,
            1 => header = portion(1, &get_messages(2), 1),
            _ => {}
        }
        b.try_send(other, &header).unwrap();
        if case >= 2 {
            let mut bad = vote(1, 1);
            match case {
                2 => *bad.last_mut().unwrap() ^= 1,
                3 => bad = vote(2, 1),
                _ => bad = frame(b"interruption"),
            }
            b.try_send(other, &bad).unwrap();
        }
        until(|| {
            b.poll().unwrap();
            for event in a.poll().unwrap() {
                assert!(case >= 2 && event.frame == header);
            }
            a.peers.is_empty()
        });
    }
}

#[test]
fn over_budget_members_resume_after_delay_while_strangers_drop() {
    for (member, cursor) in [(true, 1), (true, 2), (true, 0), (false, 1)] {
        let config = TransportConfig {
            charges: PeerChargeConfig {
                drop_threshold: 2,
                bytes_per_point: 1024,
                decay_per_sec: 10,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, config);
        if member {
            b.set_view_members(BTreeSet::from([id(0)]));
        }
        let (remote, other) = connect(&mut a, &mut b);
        let mut request = get_messages(0);
        if let MessageBody::GetMessages { start, mark, .. } = &mut request.body {
            *start = cursor;
            *mark = Digest([cursor; 48]);
        }
        a.try_send(remote, &request.encode(Some(key(0))).unwrap())
            .unwrap();
        let mut received = None;
        until(|| {
            a.poll().unwrap();
            received = b.poll().unwrap().pop();
            received.is_some()
        });
        let received = received.unwrap();
        let header = portion(1, &request, 1);
        let result = b.try_send_answer(&received, &header);
        if member && cursor != 0 {
            result.unwrap();
            let reply = if cursor == 1 {
                vote(1, 2)
            } else {
                message(
                    1,
                    0,
                    MessageBody::Check {
                        time: 15_000,
                        pairs: vec![],
                    },
                )
                .encode(Some(key(1)))
                .unwrap()
            };
            b.try_send_answer(&received, &reply).unwrap();
            let ready = b.peers[&other].outgoing.back().unwrap().not_before;
            b.poll().unwrap();
            assert_eq!(b.peers[&other].outgoing.len(), 2);
            let mut answers = Vec::new();
            until(|| {
                b.poll_at(ready).unwrap();
                answers.extend(a.poll().unwrap().into_iter().map(|event| event.frame));
                answers.len() == 2
            });
            assert_eq!(answers, [header, reply]);
            assert_eq!(b.charge_drops(), 0);
        } else {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::ConnectionAborted);
            assert_eq!(b.charge_drops(), 1);
            assert!(b.peers.is_empty());
        }
    }
}

#[test]
fn unsolicited_and_invalid_single_answers_close_connection() {
    use postfiat_consensus_cobalt::v2::wire::{
        Amendment, AmendmentBody, DontHaveRequest, EssentialSubset, TrustView,
    };
    let chain = Chain::decode(&[0; 53]).unwrap();
    let amendment = Amendment {
        chain: chain.clone(),
        slot: 1,
        previous: Digest([0; 48]),
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value: 1,
        },
    };
    let view = TrustView::new(
        chain.clone(),
        Id(id(1)),
        1,
        1,
        vec![EssentialSubset::new(vec![Id(id(1))], 0, 1).unwrap()],
    )
    .unwrap()
    .sign(key(1))
    .unwrap();
    let unsolicited = [
        message(1, 0, MessageBody::View(view))
            .encode(Some(key(1)))
            .unwrap(),
        message(1, 0, MessageBody::Amendment(amendment.clone()))
            .encode(Some(key(1)))
            .unwrap(),
        message(
            1,
            0,
            MessageBody::DontHave(DontHaveRequest::GetKey(Id(id(2)))),
        )
        .encode(Some(key(1)))
        .unwrap(),
        message(
            1,
            0,
            MessageBody::Key(Box::new(key(2).public_key.as_slice().try_into().unwrap())),
        )
        .encode(None)
        .unwrap(),
    ];
    for reply in unsolicited {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (_, other) = connect(&mut a, &mut b);
        b.try_send(other, &reply).unwrap();
        until(|| {
            b.poll().unwrap();
            assert!(a.poll().unwrap().is_empty());
            a.peers.is_empty()
        });
    }
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let req = message(0, 0, MessageBody::GetAmendment(amendment.digest().unwrap()))
        .encode(Some(key(0)))
        .unwrap();
    a.try_send(remote, &req).unwrap();
    until(|| {
        a.poll().unwrap();
        !b.poll().unwrap().is_empty()
    });
    let mut bad = message(1, 0, MessageBody::Amendment(amendment))
        .encode(Some(key(1)))
        .unwrap();
    *bad.last_mut().unwrap() ^= 1;
    b.try_send(other, &bad).unwrap();
    until(|| {
        b.poll().unwrap();
        assert!(a.poll().unwrap().is_empty());
        a.peers.is_empty()
    });
}

#[test]
fn opposite_dial_after_reply_but_before_first_frame_keeps_lower_id() {
    for first in [0, 1] {
        let mut nodes = [
            server(0, TransportConfig::default()),
            server(1, TransportConfig::default()),
        ];
        nodes[0].set_view_members(BTreeSet::from([id(1)]));
        if first == 0 {
            nodes[1].set_view_members(BTreeSet::from([id(0)]));
        }
        let addresses = nodes.each_ref().map(|n| n.local_addr().unwrap());
        for i in [first, 1 - first] {
            // Complete one reply before even creating the opposite TCP socket.
            let remote = addresses[1 - i];
            nodes[i].connect_expected(remote, id(1 - i)).unwrap();
            until(|| {
                for n in &mut nodes {
                    assert!(n.poll().unwrap().is_empty());
                }
                nodes[i].peer_id(remote).is_some()
            });
            assert!(nodes[i].peers[&remote].first_received.is_none());
        }
        let old = &nodes[first].peers[&addresses[1 - first]];
        assert!(nodes[first].pending.values().next().unwrap().start > old.confirmed);
        for i in 0..2 {
            let request = confirmation(&nodes[i]);
            nodes[i].try_send(addresses[1 - i], &request).unwrap();
            let mut write_budget = PEER_IO_BUDGET_PER_POLL;
            nodes[i]
                .peers
                .get_mut(&addresses[1 - i])
                .unwrap()
                .write_once(Instant::now(), &mut write_budget)
                .unwrap();
        }
        until(|| {
            for n in &mut nodes {
                n.poll().unwrap();
            }
            nodes.iter().all(|n| n.pending.is_empty())
        });
        assert_eq!(nodes[0].peers().collect::<Vec<_>>(), [addresses[1]]);
        assert_eq!(nodes[1].peers.len(), 1);
        let (&addr, peer) = nodes[1].peers.first_key_value().unwrap();
        assert!(!peer.client && peer.first_received.is_some());
        let reply = vote(1, 1);
        nodes[1].try_send(addr, &reply).unwrap();
        until(|| {
            nodes[1].poll().unwrap();
            nodes[0].poll().unwrap().iter().any(|e| e.frame == reply)
        });
        assert!(nodes[0].peers[&addresses[1]].first_received.is_some());
    }
}

#[test]
fn invalid_confirmations_never_displace_a_member() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    b.set_view_members(BTreeSet::from([id(0)]));
    let (_, old) = connect(&mut a, &mut b);
    let mut bad_sig = get_messages(0).encode(Some(key(0))).unwrap();
    *bad_sig.last_mut().unwrap() ^= 1;
    let mut wrong_slot = confirmation(&a);
    wrong_slot[PREFIX + a.local.chain.len() + 39] = 1;
    let mut wrong_chain = confirmation(&a);
    wrong_chain[PREFIX + 1] ^= 1;
    for invalid in [
        frame(b"confirm"),
        vote(0, 1),
        get_messages(2).encode(Some(key(2))).unwrap(),
        bad_sig,
        wrong_slot,
        wrong_chain,
    ] {
        let mut replacement = server(0, TransportConfig::default());
        let remote = replacement.connect(b.local_addr().unwrap()).unwrap();
        until(|| {
            b.poll().unwrap();
            replacement.poll().unwrap();
            replacement.peer_id(remote).is_some()
        });
        // Bypass the sender's local request validation for malformed input.
        let peer = replacement.peers.get_mut(&remote).unwrap();
        let wire = peer.session.seal(&invalid).unwrap();
        peer.stream.write_all(&wire).unwrap();
        until(|| {
            assert!(b.poll().unwrap().is_empty());
            b.pending.is_empty()
        });
        assert_eq!(b.peers().collect::<Vec<_>>(), [old]);
        until(|| {
            replacement.poll().unwrap();
            replacement.peers.is_empty()
        });
    }

    // Reject an oversized length before waiting for, or buffering, its body.
    let mut replacement = server(0, TransportConfig::default());
    let remote = replacement.connect(b.local_addr().unwrap()).unwrap();
    until(|| {
        b.poll().unwrap();
        replacement.poll().unwrap();
        replacement.peer_id(remote).is_some()
    });
    let prefix = ((COBALT_V2_MAX_CONFIRM_FRAME_BYTES + 1) as u32).to_be_bytes();
    replacement
        .peers
        .get_mut(&remote)
        .unwrap()
        .stream
        .write_all(&prefix)
        .unwrap();
    until(|| {
        assert!(b.poll().unwrap().is_empty());
        b.pending.is_empty()
    });
    assert_eq!(b.peers().collect::<Vec<_>>(), [old]);
}

#[test]
fn large_confirmation_has_both_idle_and_total_deadlines() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let remote = a.connect(b.local_addr().unwrap()).unwrap();
    let start = Instant::now();
    until(|| {
        b.poll_at(start).unwrap();
        a.poll_at(start).unwrap();
        a.peer_id(remote).is_some()
    });
    let mut request = get_messages(0);
    let MessageBody::GetMessages { senders, .. } = &mut request.body else {
        unreachable!()
    };
    *senders = (0..4000u32)
        .map(|i| {
            let mut bytes = [0; 32];
            bytes[..4].copy_from_slice(&i.to_be_bytes());
            Id(bytes)
        })
        .collect();
    let frame = request.encode(Some(key(0))).unwrap();
    let peer = a.peers.get_mut(&remote).unwrap();
    let wire = peer.session.seal(&frame).unwrap();
    let timeout = b.config.handshake_timeout;
    let at = |s| start + Duration::from_secs(s);
    peer.stream.write_all(&wire[..PREFIX + 1]).unwrap();
    until(|| {
        b.poll_at(at(2)).unwrap();
        !b.pending.values().next().unwrap().expired(at(11), timeout)
    });
    assert!(b.pending.values().next().unwrap().expired(at(12), timeout));
    peer.stream
        .write_all(&wire[PREFIX + 1..PREFIX + 2])
        .unwrap();
    until(|| {
        b.poll_at(at(8)).unwrap();
        !b.pending.values().next().unwrap().expired(at(12), timeout)
    });
    // Just over 128 KiB declared, hence a 13s total deadline even with progress.
    assert!(b.pending.values().next().unwrap().expired(at(13), timeout));
    peer.stream.write_all(&wire[PREFIX + 2..]).unwrap();
    until(|| b.poll_at(at(11)).unwrap().iter().any(|e| e.frame == frame));
    assert!(b.pending.is_empty());
}

#[test]
fn quiet_connection_expires_at_45_seconds() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (_, addr) = connect(&mut a, &mut b);
    let last = b.peers[&addr].last_read;
    b.poll_at(last + Duration::from_secs(44)).unwrap();
    assert_eq!(b.peer_id(addr), Some(id(0)));
    b.poll_at(last + Duration::from_secs(45)).unwrap();
    assert!(b.peers.is_empty());
}

#[test]
fn partial_key_flood_cannot_displace_verified_key_or_hello() {
    let mut b = server(1, TransportConfig::default());
    let remote = b.local_addr().unwrap();
    let mut honest = TcpStream::connect(remote).unwrap();
    let addr = honest.local_addr().unwrap();
    honest.write_all(&key(0).public_key).unwrap();
    until(|| {
        b.poll().unwrap();
        b.pending
            .get(&addr)
            .is_some_and(|h| h.progress_stage() == 1)
    });
    let mut flood = Vec::new();
    for _ in 0..64 {
        let mut stranger = TcpStream::connect(remote).unwrap();
        stranger.write_all(&[1]).unwrap();
        flood.push(stranger);
        b.poll().unwrap();
    }
    assert_eq!(b.pending.len(), 64);
    assert_eq!(b.pending[&addr].progress_stage(), 1);
    let (_, public) = crate::validator_session::generate_ml_kem_1024().unwrap();
    let hello = record(0, 0, &[], &public);
    honest.write_all(&hello[key(0).public_key.len()..]).unwrap();
    until(|| {
        b.poll().unwrap();
        b.pending[&addr].progress_stage() == 2
    });
    // A pool with no stage-zero candidate must reject the newcomer.
    let mut limited = server(
        1,
        TransportConfig {
            max_handshakes: 1,
            ..Default::default()
        },
    );
    let mut client = server(0, TransportConfig::default());
    let target = client.connect(limited.local_addr().unwrap()).unwrap();
    until(|| {
        limited.poll().unwrap();
        client.poll().unwrap();
        client.peer_id(target).is_some()
    });
    let mut extra = TcpStream::connect(target).unwrap();
    extra.write_all(&[1]).unwrap();
    limited.poll().unwrap();
    client.try_send(target, &confirmation(&client)).unwrap();
    until(|| {
        client.poll().unwrap();
        limited.poll().unwrap().iter().any(|e| e.peer_id == id(0))
    });
}

#[test]
fn stranger_points_follow_ip_until_sixty_seconds_but_members_are_independent() {
    let mut b = server(
        1,
        TransportConfig {
            charges: PeerChargeConfig {
                decay_per_sec: 0,
                drop_threshold: 2,
                bytes_per_point: 1,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut a = server(0, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    a.try_send(remote, &confirmation(&a)).unwrap();
    let mut request = None;
    until(|| {
        a.poll().unwrap();
        request = b.poll().unwrap().pop();
        request.is_some()
    });
    let result = b.try_send_answer(&request.unwrap(), &frame(b"reply"));
    assert_eq!(result.unwrap_err().kind(), ErrorKind::ConnectionAborted);
    assert_eq!(b.charge_drops(), 1);
    let (_, seen) = b.stranger_charges.get_raw(&other.ip()).unwrap();
    // Different ID and TCP port, same IP.
    let mut retry = server(2, TransportConfig::default());
    retry.connect(remote).unwrap();
    until(|| {
        b.poll().unwrap();
        retry.poll().unwrap();
        retry.peer_id(remote).is_some()
    });
    retry.try_send(remote, &confirmation(&retry)).unwrap();
    until(|| {
        retry.poll().unwrap();
        assert!(b.poll().unwrap().is_empty());
        b.charge_drops() == 2
    });
    assert!(b.peers.is_empty());
    b.set_view_members(BTreeSet::from([id(3)]));
    let mut member = server(3, TransportConfig::default());
    let (_, member_addr) = connect(&mut member, &mut b);
    b.disconnect(member_addr);
    assert_eq!(b.stranger_charges.get_raw(&other.ip()).unwrap().1, seen);
    b.poll_at(seen + Duration::from_secs(59)).unwrap();
    assert!(b.stranger_charges.contains_key(&other.ip()));
    b.poll_at(seen + Duration::from_secs(60)).unwrap();
    assert!(b.stranger_charges.is_empty());
    let mut renewed = server(0, TransportConfig::default());
    let (_, addr) = connect(&mut renewed, &mut b);
    assert_eq!(b.peers[&addr].charges.score, 1000);
}

#[test]
fn fresh_member_requests_exhaust_the_normal_inbound_budget() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(
        1,
        TransportConfig {
            charges: PeerChargeConfig {
                drop_threshold: 1,
                decay_per_sec: 0,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    b.set_view_members(BTreeSet::from([id(0)]));
    let (remote, _) = connect(&mut a, &mut b);
    a.try_send(remote, &get_messages(0).encode(Some(key(0))).unwrap())
        .unwrap();
    until(|| {
        a.poll().unwrap();
        assert!(b.poll().unwrap().is_empty());
        b.peers.is_empty()
    });
    assert_eq!(b.charge_drops(), 1);
    assert!(b.stranger_charges.is_empty());
}

#[test]
fn valid_answers_for_the_wrong_target_close_the_socket() {
    use postfiat_consensus_cobalt::v2::wire::{
        Amendment, AmendmentBody, DontHaveRequest as Missing, EssentialSubset, TrustView,
    };
    let chain = Chain::decode(&[0; 53]).unwrap();
    let amendment = Amendment {
        chain: chain.clone(),
        slot: 1,
        previous: Digest([0; 48]),
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value: 2,
        },
    };
    let d1 = Digest([1; 48]);
    let d2 = amendment.digest().unwrap();
    assert_ne!(d1, d2);
    let view = TrustView::new(
        chain,
        Id(id(1)),
        1,
        1,
        vec![EssentialSubset::new(vec![Id(id(1))], 0, 1).unwrap()],
    )
    .unwrap()
    .sign(key(1))
    .unwrap();
    let (i2, i3) = (Id(id(2)), Id(id(3)));
    for (request, answer) in [
        (
            MessageBody::GetKey(i2),
            MessageBody::Key(Box::new(key(3).public_key.as_slice().try_into().unwrap())),
        ),
        (
            MessageBody::GetAmendment(d1),
            MessageBody::Amendment(amendment),
        ),
        (MessageBody::GetView(i2), MessageBody::View(view)),
        (
            MessageBody::GetKey(i2),
            MessageBody::DontHave(Missing::GetKey(i3)),
        ),
        (
            MessageBody::GetAmendment(d1),
            MessageBody::DontHave(Missing::GetAmendment(d2)),
        ),
        (
            MessageBody::GetView(i2),
            MessageBody::DontHave(Missing::GetView(i3)),
        ),
        (
            get_messages(0).body,
            MessageBody::DontHave(Missing::GetMessages {
                first_slot: 1,
                first_time: 0,
                senders: vec![],
                start: 0,
                mark: Digest([0; 48]),
            }),
        ),
    ] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        let req = message(0, 0, request).encode(Some(key(0))).unwrap();
        a.try_send(remote, &req).unwrap();
        until(|| {
            a.poll().unwrap();
            b.poll().unwrap().iter().any(|e| e.frame == req)
        });
        let reply = message(1, 0, answer).encode(Some(key(1))).unwrap();
        Message::decode(&reply, Some(&key(1).public_key), &|_| true).unwrap();
        b.try_send(other, &reply).unwrap();
        until(|| {
            b.poll().unwrap();
            assert!(a.poll().unwrap().is_empty());
            a.peers.is_empty()
        });
    }
}

#[test]
fn single_request_limit_preserves_oldest_target_and_accepts_out_of_order_answers() {
    use postfiat_consensus_cobalt::v2::wire::DontHaveRequest;
    let mut a = server(
        0,
        TransportConfig {
            queue_depth: 128,
            ..Default::default()
        },
    );
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    // The confirmation is already outstanding. Queue the other 63.
    let request = message(0, 0, MessageBody::GetKey(Id(id(2))))
        .encode(None)
        .unwrap();
    for _ in 0..63 {
        a.try_send(remote, &request).unwrap();
    }
    assert_eq!(
        a.try_send(remote, &request).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    let mut count = 0;
    until(|| {
        a.poll().unwrap();
        count += b.poll().unwrap().len();
        count == 63
    });
    assert_eq!(
        a.try_send(remote, &request).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    for i in [2, 0] {
        let response = message(
            1,
            0,
            MessageBody::DontHave(DontHaveRequest::GetKey(Id(id(i)))),
        )
        .encode(Some(key(1)))
        .unwrap();
        b.try_send(other, &response).unwrap();
        until(|| {
            b.poll().unwrap();
            a.poll()
                .unwrap()
                .iter()
                .any(|e| e.requested && e.frame == response)
        });
        a.try_send(remote, &request).unwrap();
    }
}

#[test]
fn tcp_disconnect_mid_portion_retries_the_unchanged_request() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let request = get_messages(0);
    let original = request.encode(Some(key(0))).unwrap();
    let votes = [vote(1, 1), vote(1, 2)];
    for interrupted in [true, false] {
        let (remote, other) = connect(&mut a, &mut b);
        a.try_send(remote, &original).unwrap();
        let mut req = None;
        until(|| {
            a.poll().unwrap();
            req = b.poll().unwrap().pop();
            req.is_some()
        });
        let req = req.unwrap();
        assert_eq!(req.frame, original);
        let header = portion(1, &request, 2);
        b.try_send_answer(&req, &header).unwrap();
        b.try_send_answer(&req, &votes[0]).unwrap();
        let mut received = Vec::new();
        until(|| {
            b.poll().unwrap();
            for event in a.poll().unwrap() {
                assert!(event.requested && event.next_request.is_none());
                received.push(event.frame);
            }
            received.len() == 2
        });
        assert_eq!(received[0], header);
        assert_eq!(received[1], votes[0]);
        if interrupted {
            b.disconnect(other);
            until(|| {
                assert!(a.poll().unwrap().is_empty());
                a.peers.is_empty()
            });
        } else {
            b.try_send_answer(&req, &votes[1]).unwrap();
            until(|| {
                b.poll().unwrap();
                a.poll()
                    .unwrap()
                    .iter()
                    .any(|e| e.requested && e.frame == votes[1] && e.next_request.is_none())
            });
            // The completed portion has released the outstanding request.
            a.try_send(remote, &original).unwrap();
        }
    }
}

#[test]
fn discarded_future_gossip_does_not_spend_the_connection_budget() {
    use postfiat_consensus_cobalt::v2::{
        slots::{GenesisConfig, RuleCatalog, CHECK_INTERVAL_MS},
        wire::{CoinKey, EssentialSubset, TrustView},
    };
    let view = TrustView::new(
        Chain::decode(&[0; 53]).unwrap(),
        Id(id(1)),
        1,
        1,
        vec![EssentialSubset::new(vec![Id(id(0))], 0, 1).unwrap()],
    )
    .unwrap();
    let pk: PublicKey = key(0).public_key.as_slice().try_into().unwrap();
    let engine = SlotsEngine::new(
        view,
        key(1),
        &[pk],
        GenesisConfig {
            start_digest: Digest([0; 48]),
            first_time: CHECK_INTERVAL_MS,
            find_delay_ms: 0,
            rule_switch_delay_ms: 0,
            initial_validators: BTreeMap::from([(
                Id(id(0)),
                postfiat_consensus_cobalt::v2::wire::ValidatorKeys::new(pk, [1; 64]),
            )]),
            initial_coin_subsets: BTreeMap::new(),
            initial_coin_keys: BTreeSet::from([(
                Id(id(0)),
                CoinKey::new([0x80; 96], &|_| true).unwrap(),
            )]),
            catalog: RuleCatalog::default(),
        },
        &|_| true,
    )
    .unwrap();
    let mut a = server(0, TransportConfig::default());
    let mut b = server(
        1,
        TransportConfig {
            charges: PeerChargeConfig {
                decay_per_sec: 0,
                drop_threshold: 2,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    b.set_view_members(BTreeSet::from([id(0)]));
    let (remote, other) = connect(&mut a, &mut b);
    let check = message(
        0,
        0,
        MessageBody::Check {
            time: 10 * CHECK_INTERVAL_MS,
            pairs: vec![],
        },
    )
    .encode(Some(key(0)))
    .unwrap();
    let boundary = vote(0, 9);
    for f in [vote(0, 10), check, boundary.clone()] {
        a.try_send(remote, &f).unwrap();
    }
    until(|| {
        a.poll().unwrap();
        let received = b.poll_for(&engine).unwrap();
        assert_eq!(b.charge_drops(), 0);
        received.iter().any(|e| e.frame == boundary)
    });
    assert_eq!(b.peers[&other].charges.score, 2000);
}

fn answer_confirmation(
    a: &mut CobaltV2Transport<'_>,
    b: &mut CobaltV2Transport<'_>,
    other: SocketAddr,
) {
    let response = message(
        1,
        0,
        MessageBody::Key(Box::new(key(0).public_key.as_slice().try_into().unwrap())),
    )
    .encode(None)
    .unwrap();
    b.try_send(other, &response).unwrap();
    until(|| {
        b.poll().unwrap();
        a.poll().unwrap().iter().any(|e| e.requested)
    });
}

#[test]
fn silent_requests_expire_at_ten_seconds() {
    for body in [
        MessageBody::GetView(Id(id(0))),
        MessageBody::GetAmendment(Digest([3; 48])),
        MessageBody::GetKey(Id(id(2))),
        get_messages(0).body,
    ] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        answer_confirmation(&mut a, &mut b, other);
        let frame = message(0, 0, body).encode(Some(key(0))).unwrap();
        a.try_send(remote, &frame).unwrap();
        let sent = Instant::now();
        a.poll_at(sent).unwrap();
        until(|| b.poll().unwrap().iter().any(|e| e.frame == frame));
        assert_idle_deadline(&mut a, remote, sent);
    }
}

fn assert_idle_deadline(a: &mut CobaltV2Transport<'_>, addr: SocketAddr, last: Instant) {
    a.poll_at(last + Duration::from_millis(9_999)).unwrap();
    assert_eq!(a.peer_id(addr), Some(id(1)));
    a.poll_at(last + Duration::from_secs(10)).unwrap();
    assert_eq!(a.peer_id(addr), None);
}

fn deliver_at(
    a: &mut CobaltV2Transport<'_>,
    b: &mut CobaltV2Transport<'_>,
    addr: SocketAddr,
    frame: &[u8],
    now: Instant,
) -> ReceivedFrame {
    b.try_send(addr, frame).unwrap();
    let mut got = None;
    until(|| {
        b.poll().unwrap();
        got = a.poll_at(now).unwrap().pop();
        got.is_some()
    });
    let got = got.unwrap();
    assert_eq!(got.frame, frame);
    got
}

#[test]
fn peer_activity_restarts_singles_and_a_stalled_portion_expires_between_frames() {
    for behind_portion in [false, true] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        // The confirmation itself is an unanswered GET-KEY.
        let (remote, other) = connect(&mut a, &mut b);
        let sent = Instant::now();
        let frame = if behind_portion {
            let request = get_messages(0);
            a.try_send(remote, &request.encode(Some(key(0))).unwrap())
                .unwrap();
            a.poll_at(sent).unwrap();
            portion(1, &request, 1)
        } else {
            vote(1, 1)
        };
        let last = sent + Duration::from_secs(9);
        deliver_at(&mut a, &mut b, other, &frame, last);
        assert_idle_deadline(&mut a, remote, last);
    }
}

#[test]
fn single_behind_fifteen_second_portion_gets_ten_seconds_after_completion() {
    for answer in [false, true] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        answer_confirmation(&mut a, &mut b, other);
        let request = get_messages(0);
        a.try_send(remote, &request.encode(Some(key(0))).unwrap())
            .unwrap();
        a.try_send(remote, &confirmation(&a)).unwrap();
        let start = Instant::now();
        a.poll_at(start).unwrap();
        a.poll_at(start).unwrap();
        let at = |s| start + Duration::from_secs(s);
        deliver_at(&mut a, &mut b, other, &portion(1, &request, 1), at(7));
        a.poll_at(at(10)).unwrap();
        assert!(a.has_open_portion(remote));
        assert!(deliver_at(&mut a, &mut b, other, &vote(1, 1), at(15)).portion_complete);
        if answer {
            let body = MessageBody::Key(Box::new(key(0).public_key.as_slice().try_into().unwrap()));
            let reply = message(1, 0, body).encode(None).unwrap();
            assert_eq!(
                deliver_at(&mut a, &mut b, other, &reply, at(24)).answered,
                Some(SingleTarget::Key(id(0)))
            );
            a.poll_at(at(35)).unwrap();
            assert_eq!(a.peer_id(remote), Some(id(1)));
        } else {
            assert_idle_deadline(&mut a, remote, at(15));
        }
    }
}

#[test]
fn mapped_ipv4_and_ipv4_share_a_single_stranger_budget_for_sixty_seconds() {
    let mut a = server(0, TransportConfig::default());
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut b = server(1, cfg);
    let (_, addr) = connect(&mut a, &mut b);
    let alias = SocketAddr::new("::ffff:127.0.0.1".parse().unwrap(), addr.port());
    assert_eq!(addr.ip().to_string(), "127.0.0.1");
    // Present the connected stranger as a dual-stack listener would see it.
    let peer = b.peers.remove(&addr).unwrap();
    b.peers.insert(alias, peer);
    b.disconnect(alias);
    assert_eq!(b.stranger_charges.len(), 1);
    let (score, seen) = b.stranger_charges.get_raw(&addr.ip()).unwrap();
    assert!(score.score > 0);
    b.poll_at(seen + Duration::from_secs(59)).unwrap();
    assert!(b.stranger_charges.contains_key(&addr.ip()));
    b.poll_at(seen + Duration::from_secs(60)).unwrap();
    assert!(b.stranger_charges.is_empty());
}

#[test]
fn frame_total_timeout_allows_large_slow_frame_and_drops_trickle_past_budget() {
    let base = Duration::from_secs(10);
    assert_eq!(frame_total_timeout(base, 0), Duration::from_secs(10));
    assert_eq!(frame_total_timeout(base, 1), Duration::from_secs(11));
    assert_eq!(frame_total_timeout(base, 65_536), Duration::from_secs(11));
    assert_eq!(frame_total_timeout(base, 65_537), Duration::from_secs(12));
    assert_eq!(
        frame_total_timeout(base, COBALT_V2_MAX_FRAME_BYTES),
        Duration::from_secs(10 + 1024)
    );

    // Seven chain ID bytes and 2,256 ordered values give exactly 128 KiB.
    use postfiat_consensus_cobalt::v2::{slots::CHECK_INTERVAL_MS, wire::Value};
    let chain = Chain::new("portion", [0; 48], 2).unwrap();
    let bind = |i| {
        CobaltV2Transport::bind(
            "127.0.0.1:0".parse().unwrap(),
            TransportConfig::default(),
            chain.encode(),
            key(i),
            BTreeSet::<ValidatorId>::new(),
        )
        .unwrap()
    };
    let mut a = bind(0);
    let mut b = bind(1);
    let (remote, other) = connect(&mut a, &mut b);
    let request = Message {
        chain: chain.clone(),
        ..get_messages(1)
    };
    b.try_send(other, &request.encode(Some(key(1))).unwrap())
        .unwrap();
    until(|| {
        b.poll().unwrap();
        !a.poll().unwrap().is_empty()
    });
    let header = portion(0, &request, 1);
    assert!(!deliver_at(&mut b, &mut a, remote, &header, Instant::now()).portion_complete);
    let values = (1..=2256)
        .map(|i| Value {
            amendment_digest: Digest([1; 48]),
            time: i * CHECK_INTERVAL_MS,
        })
        .collect();
    let large = Message {
        chain,
        ..message(0, 1, MessageBody::ValueCont { round: 0, values })
    }
    .encode(Some(key(0)))
    .unwrap();
    assert_eq!(large.len() - PREFIX, 131_072);
    let sealed = a
        .peers
        .get_mut(&remote)
        .unwrap()
        .session
        .seal(&large)
        .unwrap();
    let start = Instant::now();
    // Write 4-byte length prefix, then trickle chunks over 11.5 seconds.
    a.peers
        .get_mut(&remote)
        .unwrap()
        .stream
        .write_all(&sealed[..PREFIX])
        .unwrap();
    until(|| {
        b.poll_at(start).unwrap();
        b.peers[&other].incoming.len() == PREFIX
    });
    let mut pos = PREFIX;
    let steps = 11;
    let chunk = (sealed.len() - PREFIX) / (steps + 1);
    for step in 1..=steps {
        let next = pos + chunk;
        a.peers
            .get_mut(&remote)
            .unwrap()
            .stream
            .write_all(&sealed[pos..next])
            .unwrap();
        pos = next;
        let t = start + Duration::from_secs(step as u64);
        until(|| {
            assert!(b.poll_at(t).unwrap().is_empty());
            b.peers[&other].incoming.len() == pos
        });
    }
    a.peers
        .get_mut(&remote)
        .unwrap()
        .stream
        .write_all(&sealed[pos..])
        .unwrap();
    let finish = start + Duration::from_millis(11_500);
    let mut got = None;
    until(|| {
        for e in b.poll_at(finish).unwrap() {
            assert!(e.requested && e.portion_complete && e.next_request.is_none());
            got = Some(e.frame);
        }
        got.is_some()
    });
    assert_eq!(got.unwrap(), large);
    assert!(!b.has_open_portion(other));
    assert_eq!(b.peer_id(other), Some(id(0)));

    // 2. A small frame trickling 1 byte every 2s never hits the 10s stall
    //    limit, yet is dropped once total frame time exceeds 10s + len/65536.
    let small = frame(&[0x33; 64]);
    let sealed_small = a
        .peers
        .get_mut(&remote)
        .unwrap()
        .session
        .seal(&small)
        .unwrap();
    let t0 = finish + Duration::from_secs(1);
    a.peers
        .get_mut(&remote)
        .unwrap()
        .stream
        .write_all(&sealed_small[..PREFIX])
        .unwrap();
    until(|| {
        b.poll_at(t0).unwrap();
        b.peers[&other].incoming.len() == PREFIX
    });
    for (idx, step) in (1..=6u64).enumerate() {
        let pos = PREFIX + idx;
        a.peers
            .get_mut(&remote)
            .unwrap()
            .stream
            .write_all(&sealed_small[pos..pos + 1])
            .unwrap();
        let sent = pos + 1;
        if step <= 5 {
            let t = t0 + Duration::from_secs(step * 2);
            until(|| {
                assert!(b.poll_at(t).unwrap().is_empty());
                b.peers[&other].incoming.len() == sent
            });
            assert_eq!(b.peer_id(other), Some(id(0)));
        } else {
            // Total budget for 64 bytes is 10s + 1s = 11s; drops at 11s even with progress.
            b.poll_at(t0 + Duration::from_secs(11)).unwrap();
            assert!(b.peers.is_empty());
        }
    }
}

#[test]
fn replayed_old_hello_never_closes_existing_connection() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    b.set_view_members(BTreeSet::from([id(0)]));
    let (remote, live) = connect(&mut a, &mut b);
    answer_confirmation(&mut a, &mut b, live);

    // Capture a genuine signed hello from validator 0 on a dummy listener.
    let sink = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut recorder = server(0, TransportConfig::default());
    recorder.connect(sink.local_addr().unwrap()).unwrap();
    let (mut accepted, _) = sink.accept().unwrap();
    let mut captured_hello = vec![0u8; handshake::HANDSHAKE_BYTES];
    let handle = std::thread::spawn(move || {
        accepted.read_exact(&mut captured_hello).unwrap();
        captured_hello
    });
    until(|| {
        recorder.poll().unwrap();
        handle.is_finished()
    });
    let captured_hello = handle.join().unwrap();

    // Replay that valid old hello against b; b replies but never drops live.
    let mut replay = TcpStream::connect(b.local_addr().unwrap()).unwrap();
    replay.write_all(&captured_hello).unwrap();
    let mut reply_buf = vec![0u8; handshake::HANDSHAKE_BYTES];
    let reader = std::thread::spawn(move || {
        replay.read_exact(&mut reply_buf).unwrap();
        replay
    });
    until(|| {
        b.poll().unwrap();
        reader.is_finished()
    });
    let _replay = reader.join().unwrap();
    assert_eq!(b.peers.len(), 1);
    assert_eq!(b.peer_id(live), Some(id(0)));
    assert_eq!(b.pending.len(), 1);

    // Existing connection remains usable while replayed hello waits & expires.
    let msg = vote(0, 1);
    a.try_send(remote, &msg).unwrap();
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap().iter().any(|e| e.frame == msg)
    });
    b.poll_at(Instant::now() + Duration::from_secs(10)).unwrap();
    assert!(b.pending.is_empty());
    assert_eq!(b.peer_id(live), Some(id(0)));
}

#[test]
fn simultaneous_dial_uses_inbound_start_before_first_received_and_replaces_after() {
    assert!(id(0) < id(1));
    // Case 1: inbound dial starts BEFORE first_received on outbound -> simultaneous,
    // so lower ID (0) keeps its outbound connection even after a frame arrives.
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let a_addr = a.local_addr().unwrap();
    let b_addr = b.local_addr().unwrap();
    a.connect_expected(b_addr, id(1)).unwrap();
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap();
        a.peer_id(b_addr).is_some()
    });
    // Start validator 1's inbound dial BEFORE a receives any frame on its outbound socket.
    // Use a separate handle for the inbound dial so b does not close it early when a confirms.
    let mut b_inbound = server(1, TransportConfig::default());
    b_inbound.connect_expected(a_addr, id(0)).unwrap();
    until(|| {
        a.poll().unwrap();
        b_inbound.poll().unwrap();
        b_inbound.peer_id(a_addr).is_some() && !a.pending.is_empty()
    });
    // Now confirm a's outbound socket and deliver a frame from b to a BEFORE b_inbound confirms.
    let req_a = confirmation(&a);
    a.try_send(b_addr, &req_a).unwrap();
    let mut b_side = None;
    until(|| {
        a.poll().unwrap();
        for e in b.poll().unwrap() {
            if e.frame == req_a {
                b_side = Some(e.addr);
            }
        }
        b_side.is_some()
    });
    let b_side = b_side.unwrap();
    answer_confirmation(&mut a, &mut b, b_side);
    assert!(a.peers[&b_addr].first_received.is_some());
    assert!(a.pending.values().next().unwrap().start < a.peers[&b_addr].first_received.unwrap());
    // Now b_inbound sends its confirmation on the inbound socket; a keeps its outbound dial.
    let req_b = confirmation(&b_inbound);
    b_inbound.try_send(a_addr, &req_b).unwrap();
    until(|| {
        b_inbound.poll().unwrap();
        a.poll().unwrap();
        a.pending.is_empty()
    });
    assert_eq!(a.peers.len(), 1);
    assert!(a.peers[&b_addr].client);

    // Case 2: a fresh reconnect whose inbound dial starts AFTER first_received
    // replaces the older connection (even for a non-member) once confirmed.
    let mut b2 = server(1, TransportConfig::default());
    let remote = b2.connect_expected(a_addr, id(0)).unwrap();
    until(|| {
        a.poll().unwrap();
        b2.poll().unwrap();
        b2.peer_id(remote).is_some()
    });
    let req_b2 = confirmation(&b2);
    b2.try_send(remote, &req_b2).unwrap();
    until(|| {
        b2.poll().unwrap();
        a.poll().unwrap().iter().any(|e| e.frame == req_b2)
    });
    assert_eq!(a.peers.len(), 1);
    assert!(!a.peers.values().next().unwrap().client);
}

#[test]
fn foreign_chain_answers_and_gossip_close_before_dispatch() {
    for body in [
        MessageBody::Key(Box::new(key(0).public_key.as_slice().try_into().unwrap())),
        MessageBody::Portion {
            request_digest: Digest([0; 48]),
            count: 0,
            more: 0,
        },
        MessageBody::Check {
            time: 15_000,
            pairs: vec![],
        },
    ]
    .into_iter()
    .chain(coin_gossip())
    {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        // The confirmation is an outstanding GET-KEY for this exact target.
        let (remote, other) = connect(&mut a, &mut b);
        let slot = u64::from(matches!(
            body,
            MessageBody::Share { .. } | MessageBody::Coin { .. }
        ));
        let mut foreign = message(1, slot, body);
        foreign.chain.protocol_version += 1;
        b.try_send(other, &foreign.encode(Some(key(1))).unwrap())
            .unwrap();
        until(|| {
            b.poll().unwrap();
            assert!(a.poll().unwrap().is_empty());
            a.peer_id(remote).is_none()
        });
    }
}

#[test]
fn unrelated_votes_do_not_extend_the_portion_header_deadline() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    answer_confirmation(&mut a, &mut b, other);
    let request = get_messages(0);
    a.try_send(remote, &request.encode(Some(key(0))).unwrap())
        .unwrap();
    let sent = Instant::now();
    a.poll_at(sent).unwrap();
    for secs in [5, 9] {
        let event = deliver_at(
            &mut a,
            &mut b,
            other,
            &vote(1, secs),
            sent + Duration::from_secs(secs),
        );
        assert!(!event.requested);
        assert_eq!(a.open_portion_request(remote), Some(request.clone()));
    }
    assert_idle_deadline(&mut a, remote, sent);
}

#[test]
fn a_frame_started_before_the_header_deadline_can_finish_but_cannot_buy_more_time() {
    for is_header in [true, false] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let (remote, other) = connect(&mut a, &mut b);
        answer_confirmation(&mut a, &mut b, other);
        let request = get_messages(0);
        a.try_send(remote, &request.encode(Some(key(0))).unwrap())
            .unwrap();
        let sent = Instant::now();
        a.poll_at(sent).unwrap();
        let answer = if is_header {
            portion(1, &request, 1)
        } else {
            vote(1, 1)
        };
        let peer = b.peers.get_mut(&other).unwrap();
        let wire = peer.session.seal(&answer).unwrap();
        peer.stream.write_all(&wire[..PREFIX]).unwrap();
        until(|| {
            a.poll_at(sent + Duration::from_secs(9)).unwrap();
            a.peers[&remote].incoming.len() == PREFIX
        });
        a.poll_at(sent + Duration::from_secs(10)).unwrap();
        assert!(a.has_open_portion(remote));
        peer.stream.write_all(&wire[PREFIX..]).unwrap();
        let finish = sent + Duration::from_secs(11);
        until(|| {
            let got = a.poll_at(finish).unwrap();
            if is_header {
                got.iter().any(|e| e.requested)
            } else {
                a.peer_id(remote).is_none()
            }
        });
        if is_header {
            assert_idle_deadline(&mut a, remote, finish);
        }
    }
}

#[test]
fn later_higher_id_dial_does_not_close_the_confirmed_lower_id_connection() {
    assert!(id(0) < id(1));
    let mut lower = server(0, TransportConfig::default());
    let mut higher = server(1, TransportConfig::default());
    let (outbound, inbound) = connect(&mut lower, &mut higher);
    assert!(lower.peers[&outbound].first_received.is_none());
    let target = lower.local_addr().unwrap();
    // Without an expected ID the higher dialer only learns of the
    // collision after the listener has authenticated its hello.
    higher.connect(target).unwrap();
    until(|| {
        lower.poll().unwrap();
        higher.poll().unwrap();
        higher.dials.is_empty() && higher.pending.is_empty()
    });
    assert_eq!(higher.peers().collect::<Vec<_>>(), [inbound]);
    answer_confirmation(&mut lower, &mut higher, inbound);
    assert!(lower.peers[&outbound].first_received.is_some());
    assert_eq!(
        higher.connect_expected(target, id(0)).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
}

#[test]
fn pinned_dial_is_unique_by_identity_even_at_a_different_address() {
    let mut a = server(0, TransportConfig::default());
    let b = server(1, TransportConfig::default());
    let other = server(2, TransportConfig::default()).local_addr().unwrap();
    a.connect_expected(b.local_addr().unwrap(), id(1)).unwrap();
    let check = |a: &mut CobaltV2Transport<'_>| {
        assert_eq!(
            a.connect_expected(other, id(1)).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    };
    check(&mut a);
    until(|| {
        a.poll().unwrap();
        !a.pending.is_empty()
    });
    check(&mut a);
}

#[test]
fn first_live_check_batch_after_catch_up_is_ordinary_but_repeats_are_penalized() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut a = server(0, cfg);
    let mut b = server(1, cfg);
    a.set_view_members(BTreeSet::from([id(1)]));
    let (remote, other) = connect(&mut a, &mut b);
    let checks: Vec<_> = (1..=64)
        .map(|t| {
            message(
                1,
                0,
                MessageBody::Check {
                    time: t * 15000,
                    pairs: vec![],
                },
            )
            .encode(Some(key(1)))
            .unwrap()
        })
        .collect();
    // The engine already knows all these votes from another connection.
    for frame in &checks {
        let event = deliver_at(&mut a, &mut b, other, frame, Instant::now());
        assert_eq!(
            a.charge(&event, PeerCharge::Duplicate).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(a.peers[&remote].charges.score, 64_000);
    for frame in &checks {
        let event = deliver_at(&mut a, &mut b, other, frame, Instant::now());
        if a.charge(&event, PeerCharge::Duplicate).unwrap() == ChargeResult::ShouldDrop {
            break;
        }
    }
    assert_eq!(a.charge_drops(), 1);
}

#[test]
fn anonymous_reverse_dial_cannot_evict_a_confirmed_higher_id_listener() {
    assert!(id(0) < id(1));
    let mut lower = server(0, TransportConfig::default());
    let mut higher = server(1, TransportConfig::default());
    let (_, inbound) = connect(&mut higher, &mut lower);
    lower.connect(higher.local_addr().unwrap()).unwrap();
    until(|| {
        higher.poll().unwrap();
        lower.poll().unwrap();
        lower.dials.is_empty() && lower.pending.is_empty()
    });
    assert_eq!(lower.peers().collect::<Vec<_>>(), [inbound]);
    deliver_at(
        &mut higher,
        &mut lower,
        inbound,
        &vote(0, 1),
        Instant::now(),
    );
}

#[test]
fn closed_socket_is_retired_before_a_ready_dial_is_admitted() {
    let mut lower = server(0, TransportConfig::default());
    let mut higher = server(1, TransportConfig::default());
    let (old, _) = connect(&mut lower, &mut higher);
    let target = lower.local_addr().unwrap();
    higher.connect(target).unwrap();
    until(|| {
        lower.poll().unwrap();
        higher.poll().unwrap();
        higher
            .pending
            .get(&target)
            .is_some_and(|h| h.progress_stage() == 1)
    });
    lower.disconnect(old);
    higher.poll().unwrap();
    assert_eq!(higher.peer_id(target), Some(id(0)));
}

#[test]
fn removal_by_id_cancels_a_dial_and_an_inbound_waiting_for_confirmation() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    let listener = b.local_addr().unwrap();
    a.connect_expected(listener, id(1)).unwrap();
    a.disconnect_id(id(1));
    assert!(a.dials[&listener].cancelled);
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap();
        a.dials.is_empty() && b.pending.is_empty()
    });
    a.connect_expected(listener, id(1)).unwrap();
    until(|| {
        a.poll().unwrap();
        b.poll().unwrap();
        a.peer_id(listener).is_some()
    });
    assert_eq!(b.pending.len(), 1);
    b.disconnect_id(id(0));
    assert!(b.pending.is_empty());
    until(|| {
        a.poll().unwrap();
        a.peers.is_empty()
    });
}

#[test]
fn pending_address_distinguishes_expected_learned_and_confirmed_ids() {
    for pin in [None, Some(id(1))] {
        let mut a = server(0, TransportConfig::default());
        let mut b = server(1, TransportConfig::default());
        let addr = b.local_addr().unwrap();
        a.dial(addr, pin).unwrap();
        assert_eq!(a.connection_id(addr), pin);
        until(|| {
            a.poll().unwrap();
            b.poll().unwrap();
            a.pending.contains_key(&addr)
        });
        assert_eq!(a.connection_id(addr), pin);
        assert_eq!(
            a.connect_expected(addr, id(2)).unwrap_err().kind(),
            ErrorKind::AddrInUse
        );
        until(|| {
            a.poll().unwrap();
            b.poll().unwrap();
            a.pending[&addr].remote_id.is_some()
        });
        assert_eq!(a.connection_id(addr), Some(id(1)));
        assert_eq!(a.peer_id(addr), None);
        let inbound = *b.pending.keys().next().unwrap();
        assert_eq!(b.connection_id(inbound), Some(id(0)));
        assert_eq!(b.peer_id(inbound), None);
        a.disconnect_id(id(1));
        until(|| {
            a.poll().unwrap();
            b.poll().unwrap();
            a.connection_id(addr).is_none() && b.connection_id(inbound).is_none()
        });
    }
}

#[test]
fn coin_key_allowances_grow_with_k_fade_within_seconds_and_preserve_penalties() {
    use PeerCharge::*;

    // 1. With fixed K = 1 defaults (512), a single honest K = 300 round (2K = 600 points)
    //    drops an honest peer!
    let base = PeerChargeConfig::default();
    let mut fixed = PeerChargeTracker::new(base);
    let mut fixed_dropped = false;
    for _ in 0..600 {
        if fixed.charge(Valid, 0) == ChargeResult::ShouldDrop {
            fixed_dropped = true;
            break;
        }
    }
    assert!(
        fixed_dropped,
        "fixed K=1 defaults must drop a 600-point burst (proving why COB-20 scaling is needed)"
    );

    // 2. Scaled for K = 300 (`drop_threshold = 512 + 8*299 = 2,904`, `decay_per_sec = 726`):
    //    - 4 honest rounds (2,400 points) stay Keep,
    //    - 1 honest round (600 points) fades completely within 1 second (1,000 ms),
    //    - full burst fades within 4 seconds (4,000 ms),
    //    - a single Oversized charge still drops immediately!
    let scaled_300 = base.for_coin_keys(300);
    assert_eq!(scaled_300.drop_threshold, 2_904);
    assert_eq!(scaled_300.decay_per_sec, 726);
    assert_eq!(scaled_300.oversized, 2_905);

    let mut honest = PeerChargeTracker::new(scaled_300);
    for _ in 0..2_400 {
        assert_eq!(honest.charge(Valid, 0), ChargeResult::Keep);
    }
    assert_eq!(honest.score, 2_400_000);
    // After 4 seconds at 726/s (2,904 points decay), the entire burst has faded to 0.
    assert_eq!(honest.charge(Requested, 4_000), ChargeResult::Keep);
    assert_eq!(honest.score, 0);
    // One honest round (600 points) fades to 0 within 1 second.
    for _ in 0..600 {
        assert_eq!(honest.charge(Valid, 5_000), ChargeResult::Keep);
    }
    assert_eq!(honest.charge(Requested, 6_000), ChargeResult::Keep);
    assert_eq!(honest.score, 0);

    let mut oversized_peer = PeerChargeTracker::new(scaled_300);
    assert_eq!(
        oversized_peer.charge(Oversized, 0),
        ChargeResult::ShouldDrop
    );

    // 3. `update_config` decays elapsed time at the OLD rate before switching to the NEW rate,
    //    and rescales nonzero scores proportionally when the drop threshold shrinks!
    let mut tracker = PeerChargeTracker::new(scaled_300);
    for _ in 0..1_000 {
        assert_eq!(tracker.charge(Valid, 1_000), ChargeResult::Keep);
    }
    assert_eq!(tracker.score, 1_000_000);
    // At t = 1_500 (500 ms later), K drops 300 -> 1:
    // 500 ms * 726/s = 363,000 decays first -> 637,000, then rescales proportionally:
    // ceil(637_000 * 512 / 2_904) = 112_309 (NOT reset to 0, and NOT left > 512_000!).
    tracker.update_config(base.for_coin_keys(1), 1_500);
    assert_eq!(tracker.config(), base.for_coin_keys(1));
    assert_eq!(tracker.score, 112_309);
    // 500 ms later (t = 2_000), decay runs at the NEW K=1 rate (128/s):
    // 112,309 - 64,000 = 48,309 <= 512,000 -> Keep!
    assert_eq!(tracker.charge(Requested, 2_000), ChargeResult::Keep);
    assert_eq!(tracker.score, 48_309);
    // Another 500 ms (t = 2_500) fades the remainder to 0.
    assert_eq!(tracker.charge(Requested, 2_500), ChargeResult::Keep);
    assert_eq!(tracker.score, 0);

    // 4. Explicit zero-threshold, zero-decay, zero-per-key, fatal-penalty, and non-fatal
    //    overrides are strictly preserved.
    let zero_budget = PeerChargeConfig {
        drop_threshold: 0,
        decay_per_sec: 0,
        ..base
    }
    .for_coin_keys(300);
    assert_eq!(zero_budget.drop_threshold, 0);
    assert_eq!(zero_budget.decay_per_sec, 0);

    let fatal_bad_sig = PeerChargeConfig {
        bad_signature: base.drop_threshold + 1,
        oversized: 100, // explicitly non-fatal (<= base.drop_threshold)
        ..base
    }
    .for_coin_keys(300);
    assert_eq!(fatal_bad_sig.drop_threshold, 2_904);
    assert_eq!(fatal_bad_sig.bad_signature, 2_905);
    assert_eq!(fatal_bad_sig.oversized, 100);
    assert_eq!(
        PeerChargeTracker::new(fatal_bad_sig).charge(BadSignature, 0),
        ChargeResult::ShouldDrop
    );

    let frozen = PeerChargeConfig {
        drop_threshold: 4,
        decay_per_sec: 0,
        ..base
    }
    .for_coin_keys(10);
    assert_eq!(frozen.decay_per_sec, 0);
    assert_eq!(frozen.drop_threshold, 4 + 8 * 9);
    let fixed_override = PeerChargeConfig {
        drop_threshold: 4,
        decay_per_sec: 0,
        drop_threshold_per_coin_key: 0,
        decay_per_sec_per_coin_key: 0,
        ..base
    }
    .for_coin_keys(300);
    assert_eq!(fixed_override.drop_threshold, 4);
    assert_eq!(fixed_override.decay_per_sec, 0);
    assert_eq!(fixed_override.oversized, 513);

    // 5. Saturation boundary: extreme K caps drop_threshold at u64::MAX - 1 so
    //    Oversized (u64::MAX) remains strictly fatal on a fresh tracker.
    let extreme = base.for_coin_keys(usize::MAX);
    assert_eq!(extreme.drop_threshold, u64::MAX - 1);
    assert_eq!(extreme.oversized, u64::MAX);
    assert_eq!(
        PeerChargeTracker::new(extreme).charge(Oversized, 0),
        ChargeResult::ShouldDrop
    );
}

#[test]
fn transport_updates_live_member_and_stranger_allowances_when_coin_keys_change() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut a = server(0, cfg);
    let mut member = server(1, TransportConfig::default());
    let mut stranger = server(2, TransportConfig::default());
    a.set_view_members(BTreeSet::from([id(1)]));

    let (member_addr, member_out) = connect(&mut a, &mut member);
    let (stranger_addr, stranger_out) = connect(&mut a, &mut stranger);

    // Give both connections a recorded score, then disconnect the stranger so its
    // tracker lives in `stranger_charges`.
    let m_evt = deliver_at(&mut a, &mut member, member_out, &vote(1, 1), Instant::now());
    assert_eq!(
        a.charge(&m_evt, PeerCharge::Valid).unwrap(),
        ChargeResult::Keep
    );
    let s_evt = deliver_at(
        &mut a,
        &mut stranger,
        stranger_out,
        &vote(2, 1),
        Instant::now(),
    );
    assert_eq!(
        a.charge(&s_evt, PeerCharge::Valid).unwrap(),
        ChargeResult::Keep
    );
    let stranger_ip = stranger_addr.ip().to_canonical();
    a.disconnect(stranger_addr);
    assert!(a.stranger_charges.contains_key(&stranger_ip));

    // Record a penalty on `member_answers` too so we verify rescaling preserves it.
    let now0 = Instant::now();
    let ms0 = now0.duration_since(a.start).as_millis() as u64;
    assert_eq!(
        a.peers
            .get_mut(&member_addr)
            .unwrap()
            .member_answers
            .charge(PeerCharge::Valid, ms0),
        ChargeResult::Keep
    );
    assert_eq!(a.peers[&member_addr].member_answers.score, 1_000);

    // Clamp K = 0 -> 1 and verify idempotent repeated calls.
    a.set_active_coin_keys(0);
    assert_eq!(a.active_coin_keys(), 1);
    a.set_active_coin_keys(1);
    assert_eq!(a.active_coin_keys(), 1);

    // Raise K to 300: ONLY live view members scale to 2,904; `member_answers` and
    // `stranger_charges` keep the unscaled 512 base allowance without losing prior scores!
    a.set_active_coin_keys(300);
    a.set_active_coin_keys(300); // idempotent same-K call
    assert_eq!(a.active_coin_keys(), 300);
    assert_eq!(a.effective_charges().drop_threshold, 2_904);
    assert_eq!(a.peers[&member_addr].charges.config().drop_threshold, 2_904);
    assert_eq!(
        a.peers[&member_addr].member_answers.config().drop_threshold,
        512
    );
    assert_eq!(a.peers[&member_addr].charges.score, 1_000);
    assert_eq!(a.peers[&member_addr].member_answers.score, 1_000);
    assert_eq!(
        a.stranger_charges
            .get_raw(&stranger_ip)
            .unwrap()
            .0
            .config()
            .drop_threshold,
        512
    );
    assert_eq!(
        a.stranger_charges.get_raw(&stranger_ip).unwrap().0.score,
        1_000
    );

    // Stranger reconnects at K = 300: `authenticate` restores its remembered score with the
    // unscaled 512 threshold intact!
    let mut stranger_reconn = server(2, TransportConfig::default());
    let (reconn_addr, _) = connect(&mut a, &mut stranger_reconn);
    assert_eq!(a.peers[&reconn_addr].charges.config().drop_threshold, 512);
    assert_eq!(a.peers[&reconn_addr].charges.score, 1_000);
    // Exceeding the 512 stranger budget drops the stranger and persists its over-budget score.
    let now = Instant::now();
    for _ in 0..511 {
        assert_eq!(
            a.peers.get_mut(&reconn_addr).unwrap().meter(
                PeerCharge::Valid,
                now,
                a.start,
                Some((&mut a.stranger_charges, stranger_ip)),
            ),
            ChargeResult::Keep
        );
    }
    assert_eq!(
        a.peers.get_mut(&reconn_addr).unwrap().meter(
            PeerCharge::Valid,
            now,
            a.start,
            Some((&mut a.stranger_charges, stranger_ip)),
        ),
        ChargeResult::ShouldDrop
    );
    a.disconnect(reconn_addr);
    assert_eq!(
        a.stranger_charges.get_raw(&stranger_ip).unwrap().0.score,
        513_000
    );

    // Charge 600 points (one honest K=300 round, > 512 base limit!) on the live member -> Keep!
    for _ in 0..600 {
        assert_eq!(
            a.peers
                .get_mut(&member_addr)
                .unwrap()
                .meter(PeerCharge::Valid, now, a.start, None),
            ChargeResult::Keep
        );
    }
    assert_eq!(a.peers[&member_addr].charges.score, 601_000);

    // Lower K back to 1: threshold shrinks to 512 and rescales the honest member's
    // 601/2904 score proportionally (`ceil(601_000 * 512 / 2_904) = 105_962`), so the
    // honest member stays Keep on its next message while the over-budget stranger still drops!
    a.set_active_coin_keys(1);
    assert_eq!(a.active_coin_keys(), 1);
    assert_eq!(a.effective_charges().drop_threshold, 512);
    assert_eq!(a.peers[&member_addr].charges.config().drop_threshold, 512);
    assert_eq!(a.peers[&member_addr].member_answers.score, 1_000);
    assert_eq!(
        a.stranger_charges
            .get_raw(&stranger_ip)
            .unwrap()
            .0
            .config()
            .drop_threshold,
        512
    );
    assert_eq!(a.peers[&member_addr].charges.score, 105_962);
    assert_eq!(
        a.peers
            .get_mut(&member_addr)
            .unwrap()
            .meter(PeerCharge::Valid, now, a.start, None),
        ChargeResult::Keep
    );

    // Reconnecting stranger with 513 > 512 is immediately dropped during `authenticate`!
    let drops_before = a.charge_drops();
    let a_addr = a.local_addr().unwrap();
    let mut stranger_blocked = server(2, TransportConfig::default());
    stranger_blocked.connect(a_addr).unwrap();
    until(|| {
        a.poll().unwrap();
        stranger_blocked.poll().unwrap();
        stranger_blocked.peer_id(a_addr).is_some()
    });
    stranger_blocked
        .try_send(a_addr, &confirmation(&stranger_blocked))
        .unwrap();
    until(|| {
        stranger_blocked.poll().unwrap();
        assert!(a.poll().unwrap().is_empty());
        a.charge_drops() == drops_before + 1
    });
    assert!(a.peers.values().all(|p| p.id != id(2)));
}

#[test]
fn followup_955_1_only_members_get_k_scaled_allowance() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut a = server(0, cfg);
    let mut member = server(1, TransportConfig::default());
    let mut stranger = server(2, TransportConfig::default());
    a.set_view_members(BTreeSet::from([id(1)]));

    let (member_addr, member_out) = connect(&mut a, &mut member);
    let (stranger_addr, stranger_out) = connect(&mut a, &mut stranger);

    // Raise K to 300: ONLY view members get 2,904; strangers & member_answers stay at 512.
    a.set_active_coin_keys(300);
    assert_eq!(a.effective_charges().drop_threshold, 2_904);
    assert_eq!(a.peers[&member_addr].charges.config().drop_threshold, 2_904);
    assert_eq!(
        a.peers[&member_addr].member_answers.config().drop_threshold,
        512
    );
    assert_eq!(a.peers[&stranger_addr].charges.config().drop_threshold, 512);

    // A stranger at K = 300 gets only 1 bad signature in a burst (1 valid + 2 * 256 = 513 > 512),
    // NOT 7–11 bad signatures!
    let s_evt = deliver_at(
        &mut a,
        &mut stranger,
        stranger_out,
        &vote(2, 1),
        Instant::now(),
    );
    assert_eq!(
        a.charge(&s_evt, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        a.charge(&s_evt, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    let stranger_ip = stranger_addr.ip().to_canonical();
    assert_eq!(
        a.stranger_charges
            .get_raw(&stranger_ip)
            .unwrap()
            .0
            .config()
            .drop_threshold,
        512
    );

    // Member still tolerates > 512 valid points (e.g. 600 points = 1 honest K=300 round).
    let m_evt = deliver_at(&mut a, &mut member, member_out, &vote(1, 1), Instant::now());
    assert_eq!(
        a.charge(&m_evt, PeerCharge::Valid).unwrap(),
        ChargeResult::Keep
    );
    let now = Instant::now();
    for _ in 0..600 {
        assert_eq!(
            a.peers
                .get_mut(&member_addr)
                .unwrap()
                .meter(PeerCharge::Valid, now, a.start, None),
            ChargeResult::Keep
        );
    }

    // Demoting a member to stranger via set_view_members switches it back to base 512
    // and rescales its honest 601/2904 score proportionally instead of dropping it on the next event.
    a.set_view_members(BTreeSet::<ValidatorId>::new());
    assert_eq!(a.peers[&member_addr].charges.config().drop_threshold, 512);
    assert!(a.peers[&member_addr].charges.score <= 512_000);
    // Promoting it back restores the K=300 member allowance without inflating score.
    let score_as_stranger = a.peers[&member_addr].charges.score;
    a.set_view_members(BTreeSet::from([id(1)]));
    assert_eq!(a.peers[&member_addr].charges.config().drop_threshold, 2_904);
    assert_eq!(a.peers[&member_addr].charges.score, score_as_stranger);
}

#[test]
fn followup_955_2_multi_subset_and_five_round_catchup_exceeds_old_512_limit() {
    // K = 32 active coin keys, S = 3 subsets per key (up to 4 msgs/key/round), R = 5 catch-up
    // rounds = 5 * 4 * 32 = 640 messages (> old unscaled 512 drop threshold!).
    const TOTAL_MSGS: u64 = 640;

    // 1. Prove the burst genuinely FAILS (drops connection) under the old unscaled K = 1 (512) limit.
    {
        let mut cfg = TransportConfig::default();
        cfg.charges.decay_per_sec = 0;
        let mut receiver = server(0, cfg);
        let mut sender = server(1, TransportConfig::default());
        receiver.set_view_members(BTreeSet::from([id(1)]));
        receiver.set_active_coin_keys(1);
        assert_eq!(receiver.effective_charges().drop_threshold, 512);
        let (_, send_addr) = connect(&mut receiver, &mut sender);
        let mut next_to_send = 1u64;
        until(|| {
            sender.poll().unwrap();
            while next_to_send <= TOTAL_MSGS {
                match sender.try_send(send_addr, &vote(1, next_to_send)) {
                    Ok(()) => next_to_send += 1,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
            let _ = receiver.poll().unwrap();
            receiver.charge_drops() > 0
        });
        assert!(
            receiver.charge_drops() > 0,
            "640-frame catch-up must exceed the old 512 limit and drop at K = 1"
        );
    }

    // 2. With K = 32 (drop_threshold = 512 + 8 * 31 = 760), queuing hits queue_depth = 64 first,
    //    and draining all 640 frames succeeds with zero charge drops!
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut receiver = server(0, cfg);
    let mut sender = server(1, TransportConfig::default());
    receiver.set_view_members(BTreeSet::from([id(1)]));
    receiver.set_active_coin_keys(32);
    assert_eq!(receiver.effective_charges().drop_threshold, 512 + 8 * 31);

    let (recv_addr, send_addr) = connect(&mut receiver, &mut sender);
    assert_eq!(sender.config.queue_depth, 64);

    for idx in 0..64u64 {
        sender.try_send(send_addr, &vote(1, idx + 1)).unwrap();
    }
    assert_eq!(
        sender.try_send(send_addr, &vote(1, 65)).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );

    let mut delivered = 0usize;
    let mut next_to_send = 65u64;
    until(|| {
        sender.poll().unwrap();
        while next_to_send <= TOTAL_MSGS {
            match sender.try_send(send_addr, &vote(1, next_to_send)) {
                Ok(()) => next_to_send += 1,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => panic!("unexpected send error: {e}"),
            }
        }
        delivered += receiver.poll().unwrap().len();
        delivered == TOTAL_MSGS as usize
    });
    assert_eq!(receiver.charge_drops(), 0);
    assert_eq!(receiver.peer_id(recv_addr), Some(id(1)));
    assert_eq!(
        receiver.peers[&recv_addr].charges.score,
        u128::from(TOTAL_MSGS) * 1_000
    );
}

#[test]
fn review_964_point2_coin_holder_outside_view_keeps_k_scaled_allowance() {
    // COB-9 (c)-(d) / COB-20 (3): at K = 300, one honest round costs 600 points (> 512).
    // A coin dealer/holder outside `view_members` MUST receive the K-scaled allowance (2_904)
    // and survive 600 points, while an unrelated stranger still drops at 512.
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut receiver = server(0, cfg);
    let mut holder = server(1, TransportConfig::default());
    let mut stranger = server(2, TransportConfig::default());
    // Neither `holder` nor `stranger` is in `view_members`, only `holder` is a coin participant.
    receiver.set_view_members(BTreeSet::from([id(0)]));
    receiver.set_coin_participants(BTreeSet::from([id(1)]));
    receiver.set_active_coin_keys(300);
    assert_eq!(receiver.effective_charges().drop_threshold, 512 + 8 * 299);

    let (holder_addr, holder_send) = connect(&mut receiver, &mut holder);
    assert!(!receiver.is_member(id(1)));
    assert_eq!(
        receiver.peers[&holder_addr].charges.config().drop_threshold,
        2_904
    );
    let mut delivered = 0usize;
    let mut next = 1u64;
    until(|| {
        holder.poll().unwrap();
        while next <= 600 {
            match holder.try_send(holder_send, &vote(1, next)) {
                Ok(()) => next += 1,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => panic!("unexpected holder send error: {e}"),
            }
        }
        delivered += receiver.poll().unwrap().len();
        delivered == 600
    });
    assert_eq!(receiver.charge_drops(), 0);
    assert_eq!(receiver.peer_id(holder_addr), Some(id(1)));

    // Meanwhile, an unrelated stranger stays capped at 512 and drops before 600 points.
    let (stranger_addr, stranger_send) = connect(&mut receiver, &mut stranger);
    assert_eq!(
        receiver.peers[&stranger_addr]
            .charges
            .config()
            .drop_threshold,
        512
    );
    let mut next_s = 1u64;
    until(|| {
        stranger.poll().unwrap();
        while next_s <= 600 {
            match stranger.try_send(stranger_send, &vote(2, next_s)) {
                Ok(()) => next_s += 1,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let _ = receiver.poll().unwrap();
        receiver.charge_drops() > 0
    });
    assert!(receiver.charge_drops() > 0);
}

#[test]
fn followup_955_3_downward_k_removal_rescales_honest_member_score_proportionally() {
    use PeerCharge::{Requested, Valid};
    let base = PeerChargeConfig::default();
    let scaled_300 = base.for_coin_keys(300); // 2_904 / 726
    let scaled_1 = base.for_coin_keys(1); // 512 / 128

    // Honest member takes 600 points (1 honest round at K = 300 -> 20.66% of budget, 0.83s fade).
    let mut honest = PeerChargeTracker::new(scaled_300);
    for _ in 0..600 {
        assert_eq!(honest.charge(Valid, 1_000), ChargeResult::Keep);
    }
    // Many keys removed in one block (K = 300 -> K = 1) at the same timestamp:
    honest.update_config(scaled_1, 1_000);
    // Score is scaled proportionally (ceil(600_000 * 512 / 2904) = 105_786), NOT left at 600_000,
    // so the honest peer is NOT dropped on its next message and fades in the same ~0.83s!
    assert_eq!(honest.score, 105_786);
    assert_eq!(honest.charge(Valid, 1_000), ChargeResult::Keep);
    assert_eq!(honest.charge(Requested, 1_900), ChargeResult::Keep);
    assert_eq!(honest.score, 0);

    // An over-budget peer (> 2,904) stays strictly over the new 512 threshold after K shrinks!
    let mut abusive = PeerChargeTracker::new(scaled_300);
    abusive.last_ms = 1_000;
    abusive.score = 2_905_000;
    abusive.update_config(scaled_1, 1_000);
    assert!(abusive.score > 512_000);
    assert_eq!(abusive.charge(Valid, 1_000), ChargeResult::ShouldDrop);
}

#[test]
fn review_964_r2_point2a_non_view_coin_holder_remembers_penalty_across_disconnect() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut receiver = server(0, cfg);
    let mut holder_a = server(1, TransportConfig::default());
    receiver.set_view_members(BTreeSet::from([id(0)]));
    receiver.set_coin_participants(BTreeSet::from([id(1)]));
    receiver.set_active_coin_keys(300);
    assert_eq!(receiver.effective_charges().drop_threshold, 2_904);

    // 1. Connect non-view coin holder, accumulate 2_305 points (valid + 9*256 BadSignature,
    //    well above 512 base but under 2_904 K-scaled allowance), then disconnect.
    let (holder_addr, holder_send) = connect(&mut receiver, &mut holder_a);
    assert!(!receiver.is_member(id(1)));
    holder_a.try_send(holder_send, &vote(1, 1)).unwrap();
    let mut first_received = None;
    until(|| {
        holder_a.poll().unwrap();
        if let Some(frame) = receiver.poll().unwrap().into_iter().next() {
            first_received = Some(frame);
            return true;
        }
        false
    });
    let frame_ref = first_received.unwrap();
    // 1 valid point + 9 * 256 BadSignature = 2_305 points (< 2_904).
    for _ in 0..9 {
        assert_eq!(
            receiver
                .charge(&frame_ref, PeerCharge::BadSignature)
                .unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(receiver.charge_drops(), 0);
    receiver.disconnect(holder_addr);
    drop(holder_a);

    // 2. Reconnect the SAME non-view coin holder within 60 seconds: its 2_305-point debt MUST
    //    be remembered (not reset to 0), so just 3 more BadSignature penalties (+768 -> 3_074 > 2_904)
    //    MUST drop it!
    let mut holder_b = server(1, TransportConfig::default());
    let (holder_addr_b, holder_send_b) = connect(&mut receiver, &mut holder_b);
    assert_eq!(
        receiver.peers[&holder_addr_b]
            .charges
            .config()
            .drop_threshold,
        2_904
    );
    holder_b.try_send(holder_send_b, &vote(1, 2)).unwrap();
    let mut second_received = None;
    until(|| {
        holder_b.poll().unwrap();
        if let Some(frame) = receiver.poll().unwrap().into_iter().next() {
            second_received = Some(frame);
            return true;
        }
        false
    });
    let frame_ref_b = second_received.unwrap();
    assert_eq!(
        receiver
            .charge(&frame_ref_b, PeerCharge::BadSignature)
            .unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        receiver
            .charge(&frame_ref_b, PeerCharge::BadSignature)
            .unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        receiver
            .charge(&frame_ref_b, PeerCharge::BadSignature)
            .unwrap(),
        ChargeResult::ShouldDrop,
        "remembered 2_305-point debt + 3*256 must cross 2_904 and drop on reconnect"
    );
    assert_eq!(receiver.charge_drops(), 1);
    drop(holder_b);

    // 3. Reconnecting immediately while still over 2_904 MUST be rejected during authenticate().
    let mut holder_c = server(1, TransportConfig::default());
    let remote_c = holder_c.connect(receiver.local_addr().unwrap()).unwrap();
    until(|| {
        holder_c.poll().unwrap();
        receiver.poll().unwrap();
        holder_c.peer_id(remote_c) == Some(id(0))
    });
    let confirm = confirmation(&holder_c);
    holder_c.try_send(remote_c, &confirm).unwrap();
    until(|| {
        let _ = holder_c.poll();
        let _ = receiver.poll();
        receiver.charge_drops() >= 2
    });
    assert!(receiver.peers().next().is_none());
}

#[test]
fn review_964_r2_point2a_shared_ip_prevents_penalty_laundering_and_unbanning() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;

    // Case 1: An abusive non-view coin holder (threshold 2_904) MUST NOT launder 82.4% of its
    // penalty debt via a throwaway stranger identity (threshold 512) on the same IP.
    let mut recv1 = server(0, cfg);
    recv1.set_view_members(BTreeSet::from([id(0)]));
    recv1.set_coin_participants(BTreeSet::from([id(1)]));
    recv1.set_active_coin_keys(300);
    assert_eq!(recv1.effective_charges().drop_threshold, 2_904);

    let mut holder1 = server(1, TransportConfig::default());
    let (h1_addr, h1_send) = connect(&mut recv1, &mut holder1);
    holder1.try_send(h1_send, &vote(1, 1)).unwrap();
    let mut f1 = None;
    until(|| {
        holder1.poll().unwrap();
        if let Some(f) = recv1.poll().unwrap().into_iter().next() {
            f1 = Some(f);
            return true;
        }
        false
    });
    let f1 = f1.unwrap();
    // 1 valid + 10 * 256 BadSignature = 2_561 points (< 2_904).
    for _ in 0..10 {
        assert_eq!(
            recv1.charge(&f1, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    recv1.disconnect(h1_addr);
    drop(holder1);

    // Throwaway stranger (id(2), threshold 512) connects from the same IP, sends 1 valid frame,
    // and disconnects.
    let mut stranger = server(2, TransportConfig::default());
    let (s_addr, s_send) = connect(&mut recv1, &mut stranger);
    stranger.try_send(s_send, &vote(2, 1)).unwrap();
    let mut got_s = false;
    until(|| {
        stranger.poll().unwrap();
        if recv1.poll().unwrap().into_iter().next().is_some() {
            got_s = true;
            return true;
        }
        false
    });
    assert!(got_s);
    recv1.disconnect(s_addr);
    drop(stranger);

    // Coin holder reconnects on the same IP: symmetric rescaling MUST preserve >= 2_561 points
    // (NOT launder down to ~453!), so 2 more BadSignature (+512 -> > 2_904) MUST drop it!
    let mut holder2 = server(1, TransportConfig::default());
    let (_, h2_send) = connect(&mut recv1, &mut holder2);
    holder2.try_send(h2_send, &vote(1, 2)).unwrap();
    let mut f2 = None;
    until(|| {
        holder2.poll().unwrap();
        if let Some(f) = recv1.poll().unwrap().into_iter().next() {
            f2 = Some(f);
            return true;
        }
        false
    });
    let f2 = f2.unwrap();
    assert_eq!(
        recv1.charge(&f2, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        recv1.charge(&f2, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop,
        "throwaway stranger on same IP must not launder coin holder penalty debt"
    );
    assert_eq!(recv1.charge_drops(), 1);

    // Case 2: Under COB-20 (3), an active coin participant is keyed by confirmed
    // Cobalt ID (not by IP), so a banned stranger on the same IP neither locks out
    // the coin participant nor gets unbanned when the coin participant connects.
    let mut recv2 = server(0, cfg);
    recv2.set_view_members(BTreeSet::from([id(0)]));
    recv2.set_coin_participants(BTreeSet::from([id(1)]));
    recv2.set_active_coin_keys(300);

    let mut bad_stranger = server(2, TransportConfig::default());
    let (_, bs_send) = connect(&mut recv2, &mut bad_stranger);
    bad_stranger.try_send(bs_send, &vote(2, 1)).unwrap();
    let mut bf = None;
    until(|| {
        bad_stranger.poll().unwrap();
        if let Some(f) = recv2.poll().unwrap().into_iter().next() {
            bf = Some(f);
            return true;
        }
        false
    });
    let bf = bf.unwrap();
    assert_eq!(
        recv2.charge(&bf, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        recv2.charge(&bf, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    assert_eq!(recv2.charge_drops(), 1);
    drop(bad_stranger);

    // Active coin participant (id(1)) on the same IP connects cleanly under its own ID.
    let mut holder_on_same_ip = server(1, TransportConfig::default());
    let (h_addr, _) = connect(&mut recv2, &mut holder_on_same_ip);
    assert_eq!(recv2.peer_id(h_addr), Some(id(1)));
    recv2.disconnect(h_addr);
    drop(holder_on_same_ip);

    // Another stranger (id(3)) on the same banned IP is STILL rejected immediately!
    let mut other_stranger = server(3, TransportConfig::default());
    let remote_s = other_stranger.connect(recv2.local_addr().unwrap()).unwrap();
    until(|| {
        other_stranger.poll().unwrap();
        recv2.poll().unwrap();
        other_stranger.peer_id(remote_s) == Some(id(0))
    });
    let confirm = confirmation(&other_stranger);
    other_stranger.try_send(remote_s, &confirm).unwrap();
    until(|| {
        let _ = other_stranger.poll();
        let _ = recv2.poll();
        recv2.charge_drops() >= 2
    });
    assert!(recv2.peers().next().is_none());
}

fn large_check_frame(sender_idx: usize, time: u64, pairs_count: usize) -> Vec<u8> {
    let pairs: Vec<(u64, Digest)> = (0..pairs_count)
        .map(|i| {
            let mut d = [0u8; 48];
            d[..8].copy_from_slice(&(i as u64).to_be_bytes());
            d[8] = sender_idx as u8;
            (1u64, Digest(d))
        })
        .collect();
    message(sender_idx, 0, MessageBody::Check { time, pairs })
        .encode(Some(key(sender_idx)))
        .unwrap()
}

#[test]
fn large_portion_drains_within_bounded_polls_and_delivers_trailing_live_vote() {
    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    a.set_view_members(BTreeSet::from([id(1)]));
    b.set_view_members(BTreeSet::from([id(0)]));
    let (remote, other) = connect(&mut a, &mut b);
    answer_confirmation(&mut a, &mut b, other);

    // Send a GET-MESSAGES request from a -> b so b answers with a ~14.7 MiB PORTION
    // (4 x 3.50 MiB CHECKs) followed immediately by a small trailing live vote.
    let request = get_messages(0);
    a.try_send(remote, &request.encode(Some(key(0))).unwrap())
        .unwrap();
    let mut req_event = None;
    until(|| {
        a.poll().unwrap();
        req_event = b.poll().unwrap().pop();
        req_event.is_some()
    });
    let req_event = req_event.unwrap();

    // 65,535 pairs per CHECK matches the confirmed-flood max CHECK size (~3.50 MiB each).
    let mut checks: Vec<Vec<u8>> = (1..=4u64)
        .map(|k| large_check_frame(1, k * 15_000, 65_535))
        .collect();
    let header = portion(1, &request, checks.len() as u32);
    let trailing_vote = vote(1, 1);

    b.try_send_answer(&req_event, &header).unwrap();
    for check in &checks {
        b.try_send_answer(&req_event, check).unwrap();
    }
    b.try_send(other, &trailing_vote).unwrap();

    // With QUANTUM = 64 KiB/poll, 14.74 MiB required >= 225 polls per direction.
    // With IO_BUDGET_PER_POLL = 4 MiB, the entire PORTION + trailing live vote
    // must drain within <= 48 poll rounds without stalling behind the portion.
    let mut polls = 0usize;
    let mut received = Vec::new();
    while received.len() < 6 && polls < 48 {
        b.poll().unwrap();
        received.extend(a.poll().unwrap().into_iter().map(|e| e.frame));
        polls += 1;
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut expected = vec![header];
    expected.append(&mut checks);
    expected.push(trailing_vote);
    assert_eq!(
        received.len(),
        expected.len(),
        "14.7 MiB portion + trailing live vote must drain within 48 polls (took {polls} polls)"
    );
    assert_eq!(received, expected);
    assert!(a.peers.contains_key(&remote) && b.peers.contains_key(&other));
}

#[test]
fn large_repeated_live_duplicates_drop_proportionally_to_frame_size() {
    // Match the 6-validator COB-20 allowance (K = 6 => drop_threshold = 552, decay_per_sec = 138).
    let mut cfg = TransportConfig::default();
    cfg.charges = cfg.charges.for_coin_keys(6);
    let mut receiver = server(0, cfg);
    let mut flooder = server(1, TransportConfig::default());
    receiver.set_view_members(BTreeSet::from([id(1)]));
    let (remote, other) = connect(&mut receiver, &mut flooder);
    answer_confirmation(&mut receiver, &mut flooder, other);

    // 0. Exact byte-weighted DuplicateBytes arithmetic (small, boundary, 3.50 MiB, fatal weight).
    let base_k6 = PeerChargeConfig::default().for_coin_keys(6);
    let mut tracker = PeerChargeTracker::new(base_k6);
    let bpp = base_k6.bytes_per_point as usize;
    assert_eq!(
        tracker.charge(PeerCharge::DuplicateBytes(4_800), 0),
        ChargeResult::Keep
    );
    assert_eq!(
        tracker.score, 16_000,
        "small duplicate <= bytes_per_point must cost exact 16 pts"
    );
    assert_eq!(
        tracker.charge(PeerCharge::DuplicateBytes(bpp), 0),
        ChargeResult::Keep
    );
    assert_eq!(
        tracker.score, 32_000,
        "exact bytes_per_point boundary stays 1 chunk (16 pts)"
    );
    assert_eq!(
        tracker.charge(PeerCharge::DuplicateBytes(bpp + 1), 0),
        ChargeResult::Keep
    );
    assert_eq!(
        tracker.score, 64_000,
        "bytes_per_point + 1 crosses into 2 chunks (32 pts)"
    );
    let mut large_tracker = PeerChargeTracker::new(base_k6);
    let max_check_len = 3_674_734usize;
    assert_eq!(
        large_tracker.charge(PeerCharge::DuplicateBytes(max_check_len), 0),
        ChargeResult::Keep
    );
    assert_eq!(
        large_tracker.score,
        16 * 15 * 1000,
        "3.50 MiB duplicate must cost 15 * 16 = 240 pts"
    );

    // 1. Small live duplicate (<= 256 KiB) preserves the exact 1 + 16 point scale.
    let small = vote(1, 1);
    let small_first = deliver_at(&mut receiver, &mut flooder, other, &small, Instant::now());
    assert_eq!(
        receiver
            .charge(&small_first, PeerCharge::Duplicate)
            .unwrap(),
        ChargeResult::Keep
    );
    let small_repeat = deliver_at(&mut receiver, &mut flooder, other, &small, Instant::now());
    assert_eq!(
        receiver
            .charge(&small_repeat, PeerCharge::Duplicate)
            .unwrap(),
        ChargeResult::Keep
    );
    assert!(
        receiver.peers[&remote].charges.score <= 18_000,
        "two small live frames (first + 1 repeat) must stay at most 1 + 1 + 16 = 18 pts"
    );

    // 1b. First-time valid 3.50 MiB live CHECKs cost 1 point each (no extra_live_bytes),
    // so a returning honest member sending 64 missed large CHECKs is never false-dropped.
    let mut returning_receiver = server(0, cfg);
    let mut returning_member = server(1, TransportConfig::default());
    returning_receiver.set_view_members(BTreeSet::from([id(1)]));
    let (ret_remote, ret_other) = connect(&mut returning_receiver, &mut returning_member);
    answer_confirmation(&mut returning_receiver, &mut returning_member, ret_other);
    let mut returning_cfg = cfg;
    returning_cfg.charges.decay_per_sec = 0;
    returning_receiver
        .peers
        .get_mut(&ret_remote)
        .unwrap()
        .charges
        .update_config(returning_cfg.charges, 0);
    // Deliver 4 distinct 3.50 MiB valid CHECKs and assert exact 1 point each (not 14+ each).
    for k in 1..=4u64 {
        let chk = large_check_frame(1, k * 15_000, 65_535);
        let ev = deliver_at(
            &mut returning_receiver,
            &mut returning_member,
            ret_other,
            &chk,
            Instant::now(),
        );
        assert_eq!(
            returning_receiver.charge(&ev, PeerCharge::Valid).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(
        returning_receiver.peers[&ret_remote].charges.score, 4_000,
        "four distinct 3.50 MiB valid CHECKs must cost exactly 4 points (1 pt each)"
    );
    assert_eq!(returning_receiver.charge_drops(), 0);
    drop((returning_receiver, returning_member));

    // 2. Repeated 3.50 MiB live CHECK duplicates must drop within <= 3 repeats
    // under K = 6 instead of letting a liar sustain 28+ MiB/s at 17 pts/frame.
    let max_check = large_check_frame(1, 15_000, 65_535);
    let first = deliver_at(
        &mut receiver,
        &mut flooder,
        other,
        &max_check,
        Instant::now(),
    );
    assert_eq!(
        receiver.charge(&first, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    let mut dropped_on_repeat = None;
    for attempt in 1..=3 {
        flooder.try_send(other, &max_check).unwrap();
        let mut got = None;
        until(|| {
            let _ = flooder.poll();
            got = receiver.poll().unwrap().pop();
            got.is_some() || receiver.charge_drops() > 0
        });
        if receiver.charge_drops() > 0 {
            dropped_on_repeat = Some(attempt);
            break;
        }
        let ev = got.unwrap();
        if receiver.charge(&ev, PeerCharge::Duplicate).unwrap() == ChargeResult::ShouldDrop {
            dropped_on_repeat = Some(attempt);
            break;
        }
    }
    assert!(
        dropped_on_repeat.is_some(),
        "repeated 3.50 MiB live CHECK duplicates must exceed drop_threshold within 3 repeats"
    );
    assert_eq!(receiver.charge_drops(), 1);
}

#[test]
fn poll_scheduler_serves_every_peer_across_1_to_32_peers_and_load_mixes() {
    #[derive(Clone, Copy)]
    enum Mix {
        AllHeavy,
        AllLight,
        AlternatingHeavyLight,
        HeavyWritesMixedReads,
        TailLightBehindHeavy,
        HalfIdleHalfHeavy,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ChurnMode {
        Fixed,
        /// Served churning peers reconnect with a monotonically HIGHER key
        /// every poll (which starves honest peers under an address cursor),
        /// while one peer also breaks off mid-pass (`TurnResult::Disconnected`).
        HighKeyReconnectAndMidPassDrop,
    }

    let load_for = |mix: Mix, idx: usize, n: usize| -> (usize, usize) {
        let heavy = PEER_IO_BUDGET_PER_POLL;
        let light = 64 * 1024;
        match mix {
            Mix::AllHeavy => (heavy, heavy),
            Mix::AllLight => (light, light),
            Mix::AlternatingHeavyLight => {
                if idx.is_multiple_of(2) {
                    (heavy, heavy)
                } else {
                    (light, light)
                }
            }
            Mix::HeavyWritesMixedReads => {
                let r = if idx.is_multiple_of(3) {
                    heavy
                } else if idx % 3 == 1 {
                    light
                } else {
                    0
                };
                (heavy, r)
            }
            Mix::TailLightBehindHeavy => {
                if idx + 1 == n {
                    (light, light)
                } else {
                    (heavy, heavy)
                }
            }
            Mix::HalfIdleHalfHeavy => {
                if idx < n / 2 {
                    (0, 0)
                } else {
                    (heavy, heavy)
                }
            }
        }
    };

    let mixes = [
        Mix::AllHeavy,
        Mix::AllLight,
        Mix::AlternatingHeavyLight,
        Mix::HeavyWritesMixedReads,
        Mix::TailLightBehindHeavy,
        Mix::HalfIdleHalfHeavy,
    ];

    // Drive the EXACT shared `run_two_class_budgeted_pass` FIFO scheduler used
    // by `poll_inner` across 1..=32 persistent peers, priority/stranger splits,
    // 6 load mixes, and both fixed sets and adversarial high-key reconnect +
    // mid-pass disconnect churn (including 7 faulty members out of 24).
    for total in 1..=32usize {
        let splits: Vec<(usize, usize)> = if total == 1 {
            vec![(1, 0), (0, 1)]
        } else {
            let mut s = vec![
                (total, 0),
                (0, total),
                (total - 1, 1),
                (total / 2, total - total / 2),
            ];
            if total >= 4 {
                s.push((total - 3, 3));
            }
            s
        };
        for (n_prio, n_other) in splits {
            for mix in mixes {
                for churn in [ChurnMode::Fixed, ChurnMode::HighKeyReconnectAndMidPassDrop] {
                    let mut pw_queue: VecDeque<u32> = VecDeque::new();
                    let mut pr_queue: VecDeque<u32> = VecDeque::new();
                    let mut sw_queue: VecDeque<u32> = VecDeque::new();
                    let mut sr_queue: VecDeque<u32> = VecDeque::new();

                    // Standing honest peers occupy low keys; reconnecting churn
                    // peers always come back with strictly HIGHER keys.
                    let prio_persistent: Vec<u32> = (0..n_prio).map(|i| 10 + i as u32).collect();
                    let other_persistent: Vec<u32> = (0..n_other).map(|i| 100 + i as u32).collect();
                    let prio_loads: BTreeMap<u32, (usize, usize)> = prio_persistent
                        .iter()
                        .enumerate()
                        .map(|(i, &k)| (k, load_for(mix, i, n_prio.max(1))))
                        .collect();
                    let other_loads: BTreeMap<u32, (usize, usize)> = other_persistent
                        .iter()
                        .enumerate()
                        .map(|(i, &k)| (k, load_for(mix, i, n_other.max(1))))
                        .collect();

                    let n_prio_faulty =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_prio > 0 {
                            7.min(n_prio)
                        } else {
                            0
                        };
                    let n_other_faulty =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_other > 0 {
                            2
                        } else {
                            0
                        };
                    let mut next_high_key = 10_000u32;
                    let mut prio_faulty: Vec<u32> = (0..n_prio_faulty)
                        .map(|_| {
                            next_high_key += 1;
                            next_high_key
                        })
                        .collect();
                    let mut other_faulty: Vec<u32> = (0..n_other_faulty)
                        .map(|_| {
                            next_high_key += 1;
                            next_high_key
                        })
                        .collect();

                    let mut prio_last_w: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut prio_last_r: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut other_last_w: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut other_last_r: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut prio_max_gap_w: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut prio_max_gap_r: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut other_max_gap_w: BTreeMap<u32, usize> = BTreeMap::new();
                    let mut other_max_gap_r: BTreeMap<u32, usize> = BTreeMap::new();

                    // Active class size includes standing peers plus churning peers
                    // (+1 for the mid-pass drop peer when churn is active).
                    let prio_cap_n = n_prio
                        + n_prio_faulty
                        + usize::from(
                            churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_prio > 0,
                        );
                    let other_cap_n = n_other
                        + n_other_faulty
                        + usize::from(
                            churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_other > 0,
                        );
                    let prio_bound = prio_cap_n.div_ceil(3).max(1);
                    let other_bound = other_cap_n.max(1);
                    let polls = (prio_bound.max(other_bound) * 4).max(32);

                    let mut prio_drop_w =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_prio > 0 {
                            next_high_key += 1;
                            Some(next_high_key)
                        } else {
                            None
                        };
                    let mut prio_drop_r =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_prio > 0 {
                            next_high_key += 1;
                            Some(next_high_key)
                        } else {
                            None
                        };
                    let mut other_drop_w =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_other > 0 {
                            next_high_key += 1;
                            Some(next_high_key)
                        } else {
                            None
                        };
                    let mut other_drop_r =
                        if churn == ChurnMode::HighKeyReconnectAndMidPassDrop && n_other > 0 {
                            next_high_key += 1;
                            Some(next_high_key)
                        } else {
                            None
                        };

                    for poll_idx in 1..=polls {
                        // Separate write and read active sets so each mid-pass
                        // drop peer stays queued until it reaches the front,
                        // consumes `peer_cap - 1` bytes, and disconnects.
                        let mut prio_w_keys = prio_persistent.clone();
                        prio_w_keys.extend_from_slice(&prio_faulty);
                        if let Some(dk) = prio_drop_w {
                            prio_w_keys.push(dk);
                        }
                        let mut other_w_keys = other_persistent.clone();
                        other_w_keys.extend_from_slice(&other_faulty);
                        if let Some(dk) = other_drop_w {
                            other_w_keys.push(dk);
                        }

                        let mut prio_r_keys = prio_persistent.clone();
                        prio_r_keys.extend_from_slice(&prio_faulty);
                        if let Some(dk) = prio_drop_r {
                            prio_r_keys.push(dk);
                        }
                        let mut other_r_keys = other_persistent.clone();
                        other_r_keys.extend_from_slice(&other_faulty);
                        if let Some(dk) = other_drop_r {
                            other_r_keys.push(dk);
                        }

                        let mut prio_served_this_poll: BTreeSet<u32> = BTreeSet::new();
                        let mut other_served_this_poll: BTreeSet<u32> = BTreeSet::new();
                        let mut prio_drop_w_fired = false;
                        let mut other_drop_w_fired = false;
                        let mut prio_drop_r_fired = false;
                        let mut other_drop_r_fired = false;

                        // Separate write pass via shared production function
                        let mut total_written = 0usize;
                        run_two_class_budgeted_pass(
                            &prio_w_keys,
                            &other_w_keys,
                            &mut pw_queue,
                            &mut sw_queue,
                            POLL_WRITE_BUDGET,
                            None,
                            PEER_IO_BUDGET_PER_POLL,
                            |key, peer_cap, _recv_rem, is_priority| {
                                if peer_cap == 0 {
                                    return TurnResult::Exhausted;
                                }
                                if Some(key) == prio_drop_w || Some(key) == other_drop_w {
                                    let partial = peer_cap.saturating_sub(1);
                                    total_written += partial;
                                    if Some(key) == prio_drop_w {
                                        prio_drop_w_fired = true;
                                    } else {
                                        other_drop_w_fired = true;
                                    }
                                    return TurnResult::Disconnected {
                                        io_used: partial,
                                        received_bytes: 0,
                                    };
                                }
                                let demand = if is_priority {
                                    prio_loads
                                        .get(&key)
                                        .map_or(PEER_IO_BUDGET_PER_POLL, |l| l.0)
                                } else {
                                    other_loads
                                        .get(&key)
                                        .map_or(PEER_IO_BUDGET_PER_POLL, |l| l.0)
                                };
                                let moved = demand.min(peer_cap);
                                total_written += moved;
                                if is_priority {
                                    prio_served_this_poll.insert(key);
                                } else {
                                    other_served_this_poll.insert(key);
                                }
                                // Only count genuine service turns (not a 1-byte
                                // remnant left behind by a disconnecting peer).
                                if demand > 0 && moved > 1 {
                                    let (last_map, gap_map) = if is_priority {
                                        (&mut prio_last_w, &mut prio_max_gap_w)
                                    } else {
                                        (&mut other_last_w, &mut other_max_gap_w)
                                    };
                                    let prev = last_map.insert(key, poll_idx).unwrap_or(0);
                                    let gap = poll_idx - prev;
                                    let entry = gap_map.entry(key).or_default();
                                    *entry = (*entry).max(gap);
                                }
                                TurnResult::Served {
                                    io_used: moved,
                                    received_bytes: 0,
                                }
                            },
                        );
                        assert!(total_written <= POLL_WRITE_BUDGET);

                        // Separate read pass via shared production function
                        let mut total_read = 0usize;
                        run_two_class_budgeted_pass(
                            &prio_r_keys,
                            &other_r_keys,
                            &mut pr_queue,
                            &mut sr_queue,
                            POLL_READ_BUDGET,
                            Some(POLL_RECEIVED_BYTES_BUDGET),
                            PEER_IO_BUDGET_PER_POLL,
                            |key, peer_cap, _recv_rem, is_priority| {
                                if peer_cap == 0 {
                                    return TurnResult::Exhausted;
                                }
                                if Some(key) == prio_drop_r || Some(key) == other_drop_r {
                                    let partial = peer_cap.saturating_sub(1);
                                    total_read += partial;
                                    if Some(key) == prio_drop_r {
                                        prio_drop_r_fired = true;
                                    } else {
                                        other_drop_r_fired = true;
                                    }
                                    return TurnResult::Disconnected {
                                        io_used: partial,
                                        received_bytes: 0,
                                    };
                                }
                                let demand = if is_priority {
                                    prio_loads
                                        .get(&key)
                                        .map_or(PEER_IO_BUDGET_PER_POLL, |l| l.1)
                                } else {
                                    other_loads
                                        .get(&key)
                                        .map_or(PEER_IO_BUDGET_PER_POLL, |l| l.1)
                                };
                                let moved = demand.min(peer_cap);
                                total_read += moved;
                                if is_priority {
                                    prio_served_this_poll.insert(key);
                                } else {
                                    other_served_this_poll.insert(key);
                                }
                                if demand > 0 && moved > 1 {
                                    let (last_map, gap_map) = if is_priority {
                                        (&mut prio_last_r, &mut prio_max_gap_r)
                                    } else {
                                        (&mut other_last_r, &mut other_max_gap_r)
                                    };
                                    let prev = last_map.insert(key, poll_idx).unwrap_or(0);
                                    let gap = poll_idx - prev;
                                    let entry = gap_map.entry(key).or_default();
                                    *entry = (*entry).max(gap);
                                }
                                TurnResult::Served {
                                    io_used: moved,
                                    received_bytes: moved,
                                }
                            },
                        );
                        assert!(total_read <= POLL_READ_BUDGET);

                        if prio_drop_w_fired {
                            next_high_key += 1;
                            prio_drop_w = Some(next_high_key);
                        }
                        if other_drop_w_fired {
                            next_high_key += 1;
                            other_drop_w = Some(next_high_key);
                        }
                        if prio_drop_r_fired {
                            next_high_key += 1;
                            prio_drop_r = Some(next_high_key);
                        }
                        if other_drop_r_fired {
                            next_high_key += 1;
                            other_drop_r = Some(next_high_key);
                        }

                        // Every faulty peer that was served reconnects with a
                        // strictly higher key for the next poll.
                        for fk in &mut prio_faulty {
                            if prio_served_this_poll.contains(fk) {
                                next_high_key += 1;
                                *fk = next_high_key;
                            }
                        }
                        for fk in &mut other_faulty {
                            if other_served_this_poll.contains(fk) {
                                next_high_key += 1;
                                *fk = next_high_key;
                            }
                        }
                    }

                    for &key in &prio_persistent {
                        let (w_dem, r_dem) = prio_loads[&key];
                        if w_dem > 0 {
                            let last = prio_last_w.get(&key).copied().unwrap_or(0);
                            let gap = prio_max_gap_w
                                .get(&key)
                                .copied()
                                .unwrap_or(usize::MAX)
                                .max(polls + 1 - last);
                            assert!(
                                last > 0 && gap <= prio_bound,
                                "priority peer {key} (n={n_prio}, others={n_other}) write starved: last={last} gap={gap} bound={prio_bound}"
                            );
                        }
                        if r_dem > 0 {
                            let last = prio_last_r.get(&key).copied().unwrap_or(0);
                            let gap = prio_max_gap_r
                                .get(&key)
                                .copied()
                                .unwrap_or(usize::MAX)
                                .max(polls + 1 - last);
                            assert!(
                                last > 0 && gap <= prio_bound,
                                "priority peer {key} (n={n_prio}, others={n_other}) read starved: last={last} gap={gap} bound={prio_bound}"
                            );
                        }
                    }
                    for &key in &other_persistent {
                        let (w_dem, r_dem) = other_loads[&key];
                        if w_dem > 0 {
                            let last = other_last_w.get(&key).copied().unwrap_or(0);
                            let gap = other_max_gap_w
                                .get(&key)
                                .copied()
                                .unwrap_or(usize::MAX)
                                .max(polls + 1 - last);
                            assert!(
                                last > 0 && gap <= other_bound,
                                "stranger peer {key} (n={n_other}, prio={n_prio}) write starved: last={last} gap={gap} bound={other_bound}"
                            );
                        }
                        if r_dem > 0 {
                            let last = other_last_r.get(&key).copied().unwrap_or(0);
                            let gap = other_max_gap_r
                                .get(&key)
                                .copied()
                                .unwrap_or(usize::MAX)
                                .max(polls + 1 - last);
                            assert!(
                                last > 0 && gap <= other_bound,
                                "stranger peer {key} (n={n_other}, prio={n_prio}) read starved: last={last} gap={gap} bound={other_bound}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn run_class_pass_keeps_truncated_peer_at_front_after_disconnected_peers_spend_budget() {
    let mut queue = VecDeque::new();
    let active = [1u32, 2, 3, 10, 11];
    let mut budget = STRANGER_POLL_BUDGET_RESERVE;
    let bad_chunk = (budget - 1) / 3;
    let bad_last = (budget - 1) - bad_chunk * 2;

    run_class_pass(
        &active,
        &mut queue,
        &mut budget,
        POLL_RECEIVED_BYTES_BUDGET,
        PEER_IO_BUDGET_PER_POLL,
        |key, peer_cap, _recv_rem| match key {
            1 | 2 => TurnResult::Disconnected {
                io_used: bad_chunk.min(peer_cap),
                received_bytes: 0,
            },
            3 => TurnResult::Disconnected {
                io_used: bad_last.min(peer_cap),
                received_bytes: 0,
            },
            10 => {
                assert_eq!(peer_cap, 1, "peer 10 should see only 1 byte left");
                TurnResult::Served {
                    io_used: 1,
                    received_bytes: 1,
                }
            }
            other => panic!("unexpected turn for peer {other}"),
        },
    );

    assert_eq!(budget, 0);
    assert_eq!(
        queue,
        VecDeque::from([10, 11]),
        "peer 10 was truncated below turn_cap by earlier disconnected peers and must stay at the front"
    );

    // On the next poll with a fresh 1 MiB reserve, peer 10 gets the full turn_cap
    // and rotates behind peer 11 so it cannot pin the front.
    let mut next_budget = STRANGER_POLL_BUDGET_RESERVE;
    let mut next_order = Vec::new();
    run_class_pass(
        &[10u32, 11],
        &mut queue,
        &mut next_budget,
        POLL_RECEIVED_BYTES_BUDGET,
        PEER_IO_BUDGET_PER_POLL,
        |key, peer_cap, _recv_rem| {
            if peer_cap == 0 {
                return TurnResult::Exhausted;
            }
            next_order.push((key, peer_cap));
            TurnResult::Served {
                io_used: peer_cap,
                received_bytes: peer_cap,
            }
        },
    );
    assert_eq!(next_order, vec![(10, STRANGER_POLL_BUDGET_RESERVE)]);
    assert_eq!(next_budget, 0);
    assert_eq!(queue, VecDeque::from([11, 10]));
}

#[test]
fn poll_prioritizes_scaled_coin_participants_and_reserves_budget_for_strangers() {
    let peer_keys: Vec<SignatureKeyPair> = (0u8..8)
        .map(|i| signature::keygen_from_seed(MlDsa87, &[20 + i; 32]).unwrap())
        .collect();
    let peer_ids: Vec<ValidatorId> = peer_keys
        .iter()
        .map(|k| sha3_256_bytes(&k.public_key))
        .collect();
    // 0 is a coin participant NOT in view_members (COB-9 (c)-(d));
    // 1..6 are view_members; 6..8 are true strangers.
    let coin_holder_id = peer_ids[0];
    let mut hub = server(0, TransportConfig::default());
    hub.set_view_members(peer_ids[1..6].iter().copied().collect());
    hub.set_coin_participants(BTreeSet::from([coin_holder_id]));
    assert!(hub.gets_scaled_charges(&coin_holder_id));
    assert!(!hub.view_members.contains(&coin_holder_id));

    let make_check_for = |k: &SignatureKeyPair, vid: ValidatorId| -> Vec<u8> {
        let pairs: Vec<(u64, Digest)> = (0..65_535usize)
            .map(|i| {
                let mut d = [0u8; 48];
                d[..8].copy_from_slice(&(i as u64).to_be_bytes());
                d[8] = vid[0];
                (1u64, Digest(d))
            })
            .collect();
        Message {
            chain: Chain::decode(&[0; 53]).unwrap(),
            sender: Id(vid),
            slot: 0,
            body: MessageBody::Check {
                time: 15_000,
                pairs,
            },
        }
        .encode(Some(k))
        .unwrap()
    };

    // Connect strangers BEFORE priority peers so strangers hold lower SocketAddrs.
    let mut strangers: Vec<(CobaltV2Transport<'_>, SocketAddr, SocketAddr, Vec<u8>)> = (6..8)
        .map(|i| {
            let mut peer = CobaltV2Transport::bind(
                "127.0.0.1:0".parse().unwrap(),
                TransportConfig::default(),
                vec![0; 53],
                &peer_keys[i],
                BTreeSet::<ValidatorId>::new(),
            )
            .unwrap();
            let (remote, hub_addr) = connect(&mut peer, &mut hub);
            let chk = make_check_for(&peer_keys[i], peer_ids[i]);
            (peer, remote, hub_addr, chk)
        })
        .collect();
    let mut priority: Vec<(CobaltV2Transport<'_>, SocketAddr, SocketAddr, Vec<u8>)> = (0..6)
        .map(|i| {
            let mut peer = CobaltV2Transport::bind(
                "127.0.0.1:0".parse().unwrap(),
                TransportConfig::default(),
                vec![0; 53],
                &peer_keys[i],
                BTreeSet::<ValidatorId>::new(),
            )
            .unwrap();
            let (remote, hub_addr) = connect(&mut peer, &mut hub);
            let chk = make_check_for(&peer_keys[i], peer_ids[i]);
            (peer, remote, hub_addr, chk)
        })
        .collect();

    // Saturate priority writes (15 MiB) AND queue write-only traffic to both
    // strangers so stranger_write_queue uses the 1 MiB stranger reserve on
    // strangers[0] and rotates strangers[1] to the front for the next poll.
    let hub_check = make_check_for(key(0), id(0));
    hub.stranger_write_queue = VecDeque::from([strangers[0].2, strangers[1].2]);
    for (_, _, hub_addr, _) in priority.iter().chain(strangers.iter()) {
        hub.try_send(*hub_addr, &hub_check).unwrap();
    }
    let _ = hub.poll().unwrap();
    assert_eq!(
        hub.stranger_write_queue.front().copied(),
        Some(strangers[1].2),
        "stranger_write_queue must rotate when strangers are only written to under priority write load"
    );
    for _ in 0..16 {
        let _ = hub.poll();
        for (peer, _, _, _) in priority.iter_mut().chain(strangers.iter_mut()) {
            let _ = peer.poll();
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    // Saturate all 6 priority peers (5 view_members + 1 non-member coin participant)
    // AND both strangers with 2 x 3.50 MiB frames each.
    for (peer, remote, _, chk) in strangers.iter_mut().chain(priority.iter_mut()) {
        peer.try_send(*remote, chk).unwrap();
        peer.try_send(*remote, chk).unwrap();
    }
    for _ in 0..8 {
        for (peer, _, _, _) in strangers.iter_mut().chain(priority.iter_mut()) {
            let _ = peer.poll();
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    // Put coin_holder at the front of priority_read_queue so it MUST deliver
    // in the very first contested batch (impossible if misclassified into
    // stranger_read_queue on the 1 MiB stranger reserve).
    hub.priority_read_queue = priority.iter().map(|p| p.2).collect();
    hub.stranger_read_queue.clear();
    let mut delivered_by_peer: BTreeMap<ValidatorId, usize> = BTreeMap::new();
    let mut first_batch_priority = 0usize;
    let mut first_batch_has_coin_holder = false;
    let mut stranger_progress_during_priority_load = false;
    let mut max_received_bytes = 0usize;
    let mut polls = 0usize;
    while delivered_by_peer.values().sum::<usize>() < 16 && polls < 64 {
        for (peer, _, _, _) in strangers.iter_mut().chain(priority.iter_mut()) {
            let _ = peer.poll();
        }
        let batch = hub.poll().unwrap();
        let batch_bytes: usize = batch.iter().map(|e| e.frame.len()).sum();
        max_received_bytes = max_received_bytes.max(batch_bytes);
        if first_batch_priority == 0 && !batch.is_empty() {
            first_batch_priority = batch
                .iter()
                .filter(|e| hub.gets_scaled_charges(&e.peer_id))
                .count();
            first_batch_has_coin_holder = batch.iter().any(|e| e.peer_id == coin_holder_id);
        }
        let prio_done_before: usize = peer_ids[0..6]
            .iter()
            .map(|id| delivered_by_peer.get(id).copied().unwrap_or(0))
            .sum();
        for ev in batch {
            *delivered_by_peer.entry(ev.peer_id).or_default() += 1;
            if !hub.gets_scaled_charges(&ev.peer_id) && prio_done_before < 12 {
                stranger_progress_during_priority_load = true;
            }
        }
        polls += 1;
        std::thread::sleep(Duration::from_millis(2));
    }

    let max_frame = priority[0].3.len();
    assert!(
        max_received_bytes <= POLL_RECEIVED_BYTES_BUDGET + 2 * max_frame,
        "single poll received {max_received_bytes} B, exceeding cap"
    );
    assert!(
        first_batch_priority >= 3,
        "priority class (view_members + coin_participants) must receive primary share first"
    );
    assert!(
        first_batch_has_coin_holder,
        "non-member coin participant must be served in the first contested priority batch"
    );
    assert!(
        stranger_progress_during_priority_load,
        "reserved stranger budget must allow a stranger to finish a frame while priority peers are busy"
    );
    assert_eq!(delivered_by_peer.get(&coin_holder_id).copied(), Some(2));
    assert_eq!(delivered_by_peer.values().sum::<usize>(), 16);
}

#[test]
fn poll_for_shares_inner_read_budget_across_small_and_large_frames() {
    use postfiat_consensus_cobalt::v2::{
        slots::{GenesisConfig, RuleCatalog, CHECK_INTERVAL_MS},
        wire::{CoinKey, EssentialSubset, TrustView, Value},
    };
    let view = TrustView::new(
        Chain::decode(&[0; 53]).unwrap(),
        Id(id(1)),
        1,
        1,
        vec![EssentialSubset::new(vec![Id(id(0))], 0, 1).unwrap()],
    )
    .unwrap();
    let pk: PublicKey = key(0).public_key.as_slice().try_into().unwrap();
    let engine = SlotsEngine::new(
        view,
        key(1),
        &[pk],
        GenesisConfig {
            start_digest: Digest([0; 48]),
            first_time: CHECK_INTERVAL_MS,
            find_delay_ms: 0,
            rule_switch_delay_ms: 0,
            initial_validators: BTreeMap::from([(
                Id(id(0)),
                postfiat_consensus_cobalt::v2::wire::ValidatorKeys::new(pk, [1; 64]),
            )]),
            initial_coin_subsets: BTreeMap::new(),
            initial_coin_keys: BTreeSet::from([(
                Id(id(0)),
                CoinKey::new([0x80; 96], &|_| true).unwrap(),
            )]),
            catalog: RuleCatalog::default(),
        },
        &|_| true,
    )
    .unwrap();

    let mut a = server(0, TransportConfig::default());
    let mut b = server(1, TransportConfig::default());
    // Use a 128 KiB per-peer poll limit so all test bytes (~134 KiB) sit fully
    // inside the kernel loopback buffer before `b.poll_for` runs; resetting the
    // inner loop's read budget per iteration would then complete all 4 frames in
    // one poll and fail the assertion deterministically.
    let small_peer_limit = 128 * 1024;
    b.peer_io_budget_per_poll = small_peer_limit;
    b.set_view_members(BTreeSet::from([id(0)]));
    let (remote, other) = connect(&mut a, &mut b);

    // 3 small valid slot votes (~14.3 KiB) + 1 valid ValueCont just under 128 KiB
    // (~120 KiB) so big ALONE fits in 128 KiB while small + big > 128 KiB.
    let small_votes: Vec<Vec<u8>> = (1..=3).map(|slot| vote(0, slot)).collect();
    let values: Vec<Value> = (0..2_060u64)
        .map(|i| {
            let mut d = [0u8; 48];
            d[..8].copy_from_slice(&i.to_be_bytes());
            Value {
                amendment_digest: Digest(d),
                time: CHECK_INTERVAL_MS,
            }
        })
        .collect();
    let big = message(0, 1, MessageBody::ValueCont { round: 1, values })
        .encode(Some(key(0)))
        .unwrap();
    let small_total: usize = small_votes.iter().map(Vec::len).sum();
    let big_len = big.len();
    assert!(
        big_len + PREFIX + TAG_BYTES < small_peer_limit,
        "large frame wire size ({}) must fit inside one 128 KiB budget on its own",
        big_len + PREFIX + TAG_BYTES
    );
    assert!(
        small_total + big_len > small_peer_limit,
        "small ({small_total} B) + large ({big_len} B) must exceed 128 KiB so shared inner read budget bites"
    );

    for f in small_votes.iter().chain([&big]) {
        a.try_send(remote, f).unwrap();
    }
    for _ in 0..16 {
        let _ = a.poll();
        if a.peers.values().all(|p| p.outgoing.is_empty()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        a.peers.values().all(|p| p.outgoing.is_empty()),
        "sender must have flushed all frames into loopback before b.poll_for runs"
    );
    // Let loopback deliver the flushed segments into b's receive buffer.
    std::thread::sleep(Duration::from_millis(5));

    // First `poll_for` drains the 3 small votes and spends the rest of the shared
    // 128 KiB budget partially reading `big`, so `big` MUST NOT complete on poll 1.
    let first_batch = b.poll_for(&engine).unwrap();
    assert_eq!(b.charge_drops(), 0);
    assert_eq!(
        first_batch.len(),
        3,
        "first poll_for must deliver the 3 small votes without completing the ~120 KiB frame"
    );
    assert!(
        first_batch.iter().all(|e| e.frame.len() != big_len),
        "shared 128 KiB inner read budget must prevent completing small + ~120 KiB in one poll_for"
    );
    assert!(
        b.peers[&other].incoming.len() > 0,
        "large frame must be partially buffered after spending the remainder of the 128 KiB budget"
    );

    // Next `poll_for` finishes `big` cleanly.
    let second_batch = b.poll_for(&engine).unwrap();
    assert_eq!(b.charge_drops(), 0);
    assert!(
        second_batch.iter().any(|e| e.frame.len() == big_len),
        "partially read ~120 KiB frame must finish on the second poll_for"
    );
}

#[test]
fn read_with_budget_bills_bytes_before_returning_frame_error() {
    use super::session::{FrameReader, Session};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut writer = TcpStream::connect(addr).unwrap();
    let (mut reader_stream, _) = listener.accept().unwrap();
    reader_stream.set_nonblocking(true).unwrap();

    // Case 1: oversized length prefix (> max_frame_bytes) must still charge the 4 bytes read.
    let mut session = Session::new(&[0x11; 32], &[0x22; 48], false).unwrap();
    let mut reader = FrameReader::default();
    let mut scratch = [0u8; QUANTUM];
    let oversized_len = (COBALT_V2_MAX_FRAME_BYTES as u32) + 1;
    writer.write_all(&oversized_len.to_be_bytes()).unwrap();
    let mut budget = 1024usize;
    let err = reader
        .read_with_budget(
            &mut reader_stream,
            &mut session,
            &mut scratch,
            COBALT_V2_MAX_FRAME_BYTES,
            &mut budget,
        )
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        budget,
        1024 - 4,
        "oversized prefix bytes must be billed before returning Err"
    );

    // Case 2: corrupted AEAD frame must charge all payload+tag bytes read before session.open fails.
    let mut reader2 = FrameReader::default();
    let mut session2 = Session::new(&[0x11; 32], &[0x22; 48], false).unwrap();
    let mut bad_frame = Vec::with_capacity(4 + 16 + 16);
    bad_frame.extend_from_slice(&16u32.to_be_bytes());
    bad_frame.extend_from_slice(&[0xaa; 32]); // 16 body + 16 bad tag
    writer.write_all(&bad_frame).unwrap();
    let mut budget2 = 1024usize;
    // First call reads the 4-byte prefix.
    assert!(reader2
        .read_with_budget(
            &mut reader_stream,
            &mut session2,
            &mut scratch,
            COBALT_V2_MAX_FRAME_BYTES,
            &mut budget2,
        )
        .unwrap()
        .is_none());
    // Second call reads the 32-byte body+tag and fails in session.open.
    let err2 = reader2
        .read_with_budget(
            &mut reader_stream,
            &mut session2,
            &mut scratch,
            COBALT_V2_MAX_FRAME_BYTES,
            &mut budget2,
        )
        .unwrap_err();
    assert_eq!(err2.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        budget2,
        1024 - bad_frame.len(),
        "corrupted frame bytes must be billed before returning Err"
    );
}

#[test]
fn carryover_member_and_coin_participant_balance_and_live_history_survive_disconnect_and_replacement(
) {
    // 1. Capped excess and zero points added on existing excess in PeerChargeTracker.
    let mut cap_tracker = PeerChargeTracker::new(PeerChargeConfig::default());
    // A 64 MiB duplicate would cost 256 * 16 = 4,096 pts; excess must cap at 512 (total 1,024).
    assert_eq!(
        cap_tracker.charge(PeerCharge::DuplicateBytes(COBALT_V2_MAX_FRAME_BYTES), 0),
        ChargeResult::ShouldDrop
    );
    assert_eq!(cap_tracker.score, 1_024_000);
    // Closing on an existing excess adds ZERO points (and decays over time).
    assert_eq!(
        cap_tracker.charge(PeerCharge::BadSignature, 1_000),
        ChargeResult::ShouldDrop
    );
    assert_eq!(cap_tracker.score, 896_000);
    // After 4 full seconds (512 pts of decay), excess has cleared cleanly to <= 512.
    assert_eq!(
        cap_tracker.charge(PeerCharge::Requested, 4_000),
        ChargeResult::Keep
    );
    assert_eq!(cap_tracker.score, 512_000);

    // 2. Trust-view member: balance + live history survive disconnect; over-limit reconnects
    //    close immediately with ZERO points added until the balance fades, then frame #1 repeat
    //    immediately hits DuplicateBytes via carried live_votes.
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 128;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(1)]));

    let big_check = large_check_frame(1, 15_000, 65_535);
    let mut m1 = server(1, TransportConfig::default());
    let (m1_addr, m1_out) = connect(&mut recv, &mut m1);
    answer_confirmation(&mut recv, &mut m1, m1_out);

    // First send pays 1 pt (Valid) and records digest in live_votes.
    let f1 = deliver_at(&mut recv, &mut m1, m1_out, &big_check, Instant::now());
    assert!(!f1.repeated_live());
    assert_eq!(
        recv.charge(&f1, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    // Repeat until ShouldDrop (3 repeats of 3.50 MiB = +720 pts > 512).
    let mut dropped = false;
    for _ in 0..4 {
        let f = deliver_at(&mut recv, &mut m1, m1_out, &big_check, Instant::now());
        assert!(f.repeated_live());
        if recv.charge(&f, PeerCharge::Duplicate).unwrap() == ChargeResult::ShouldDrop {
            dropped = true;
            break;
        }
    }
    assert!(dropped);
    assert_eq!(recv.charge_drops(), 1);
    assert!(recv.stranger_charges.is_empty());
    let carried_before = recv.id_carryover.get(&id(1)).unwrap();
    let score_after_drop = carried_before.charges.score;
    let seen_after_drop = carried_before.seen;
    assert!(score_after_drop > 512_000);
    assert_eq!(carried_before.live_votes.len(), 1);
    drop(m1);

    // Immediate reconnect while balance > 512 MUST close with zero points added and unchanged seen.
    let mut m2 = server(1, TransportConfig::default());
    let remote2 = m2.connect(recv.local_addr().unwrap()).unwrap();
    until(|| {
        m2.poll().unwrap();
        recv.poll().unwrap();
        m2.peer_id(remote2) == Some(id(0))
    });
    m2.try_send(remote2, &confirmation(&m2)).unwrap();
    until(|| {
        let _ = m2.poll();
        let _ = recv.poll();
        recv.charge_drops() == 2
    });
    assert!(recv.peers.is_empty());
    let carried_after_reject = recv.id_carryover.get(&id(1)).unwrap();
    assert!(
        carried_after_reject.charges.score <= score_after_drop,
        "closing on existing excess must add zero points"
    );
    assert_eq!(carried_after_reject.seen, seen_after_drop);
    drop(m2);

    // Age balance down to just under limit (400 pts) so member can reconnect with carried state.
    recv.id_carryover.get_mut(&id(1)).unwrap().charges.score = 400_000;
    let mut m3 = server(1, TransportConfig::default());
    let (m3_addr, m3_out) = connect(&mut recv, &mut m3);
    answer_confirmation(&mut recv, &mut m3, m3_out);
    assert_eq!(recv.peers[&m3_addr].live_votes.len(), 1);
    // Sending the SAME 3.50 MiB CHECK as frame #1 on the new connection hits carried live_votes
    // -> repeated_live() == true -> +240 pts on top of ~400 pts -> ShouldDrop on frame #1!
    let f_reconn = deliver_at(&mut recv, &mut m3, m3_out, &big_check, Instant::now());
    assert!(
        f_reconn.repeated_live(),
        "recent live history must survive disconnect for view members"
    );
    assert_eq!(
        recv.charge(&f_reconn, PeerCharge::Duplicate).unwrap(),
        ChargeResult::ShouldDrop
    );
    assert_eq!(recv.charge_drops(), 3);
    drop(m3);

    // 3. Active coin participant outside view_members: keyed by confirmed Cobalt ID (not IP).
    let mut coin_recv = server(0, {
        let mut c = TransportConfig::default();
        c.charges.decay_per_sec = 0;
        c
    });
    coin_recv.set_view_members(BTreeSet::from([id(0)]));
    coin_recv.set_coin_participants(BTreeSet::from([id(2)]));
    let mut c1 = server(2, TransportConfig::default());
    let (c1_addr, c1_out) = connect(&mut coin_recv, &mut c1);
    let cv = vote(2, 1);
    let cf1 = deliver_at(&mut coin_recv, &mut c1, c1_out, &cv, Instant::now());
    assert!(!cf1.repeated_live());
    assert_eq!(
        coin_recv.charge(&cf1, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    coin_recv.disconnect(c1_addr);
    drop(c1);
    assert!(
        coin_recv.stranger_charges.is_empty(),
        "active coin participant must be keyed by confirmed ID, not stranger IP table"
    );
    assert!(coin_recv.id_carryover.contains_key(&id(2)));
    let mut c2 = server(2, TransportConfig::default());
    let (c2_addr, c2_out) = connect(&mut coin_recv, &mut c2);
    assert_eq!(coin_recv.peers[&c2_addr].charges.score, 257_000);
    let cf2 = deliver_at(&mut coin_recv, &mut c2, c2_out, &cv, Instant::now());
    assert!(
        cf2.repeated_live(),
        "active coin participant live history must survive disconnect"
    );
    drop(c2);

    // 4. COB-5 (1) connection replacement: replacement inherits both balance AND live history!
    let mut rep_recv = server(0, {
        let mut c = TransportConfig::default();
        c.charges.decay_per_sec = 0;
        c
    });
    rep_recv.set_view_members(BTreeSet::from([id(1)]));
    let mut r1 = server(1, TransportConfig::default());
    let (r1_addr, r1_out) = connect(&mut rep_recv, &mut r1);
    let rv = vote(1, 7);
    let rf1 = deliver_at(&mut rep_recv, &mut r1, r1_out, &rv, Instant::now());
    assert!(!rf1.repeated_live());
    assert_eq!(
        rep_recv.charge(&rf1, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(rep_recv.peers[&r1_addr].charges.score, 257_000);

    // Confirmed inbound replacement connection from the same member id(1) replaces r1_addr.
    let mut r2 = server(1, TransportConfig::default());
    let r2_out = r2.connect(rep_recv.local_addr().unwrap()).unwrap();
    until(|| {
        r2.poll().unwrap();
        rep_recv.poll().unwrap();
        r2.peer_id(r2_out) == Some(id(0))
    });
    r2.try_send(r2_out, &confirmation(&r2)).unwrap();
    let mut r2_addr = None;
    until(|| {
        r2.poll().unwrap();
        let _ = rep_recv.poll().unwrap();
        r2_addr = rep_recv.peers().find(|&a| a != r1_addr);
        r2_addr.is_some()
    });
    let r2_addr = r2_addr.unwrap();
    assert!(!rep_recv.peers.contains_key(&r1_addr));
    // Replacement carries forward the 257 pts (before polling confirmation) AND live_votes!
    assert_eq!(rep_recv.peers[&r2_addr].charges.score, 257_000);
    // Drain the confirmation frame (+1 pt -> 258 pts).
    let _ = rep_recv.poll().unwrap();
    assert_eq!(rep_recv.peers[&r2_addr].charges.score, 258_000);
    let rf2 = deliver_at(&mut rep_recv, &mut r2, r2_out, &rv, Instant::now());
    assert!(
        rf2.repeated_live(),
        "COB-5 (1) replacement must inherit recent live history"
    );
    assert_eq!(
        rep_recv.charge(&rf2, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    // 258 + 1 (Valid) + 16 (DuplicateBytes) = 275 pts!
    assert_eq!(rep_recv.peers[&r2_addr].charges.score, 275_000);
    let _ = (m1_addr, r1);
}

#[test]
fn unauthenticated_peer_claiming_tracked_id_changes_nothing() {
    use std::io::Write as _;
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(1)]));

    // Give member id(1) a known carryover balance + live history, then disconnect.
    let mut m = server(1, TransportConfig::default());
    let (m_addr, m_out) = connect(&mut recv, &mut m);
    let mv = vote(1, 1);
    let mf = deliver_at(&mut recv, &mut m, m_out, &mv, Instant::now());
    assert_eq!(
        recv.charge(&mf, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    recv.disconnect(m_addr);
    drop(m);

    let snap_score = recv.id_carryover[&id(1)].charges.score;
    let snap_votes = recv.id_carryover[&id(1)].live_votes.clone();
    let snap_seen = recv.id_carryover[&id(1)].seen;
    assert_eq!(snap_score, 257_000);
    assert_eq!(snap_votes.len(), 1);

    // Attacker connects over raw TCP, sends member id(1)'s real public key + forged signature.
    let mut raw = TcpStream::connect(recv.local_addr().unwrap()).unwrap();
    let mut forged_hello = Vec::with_capacity(handshake::HANDSHAKE_BYTES);
    forged_hello.extend_from_slice(&key(1).public_key);
    forged_hello.extend_from_slice(&[0x55; 32 + 1568]); // random + fake ML-KEM key
    forged_hello.extend_from_slice(&[0xaa; postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES]);
    assert_eq!(forged_hello.len(), handshake::HANDSHAKE_BYTES);
    raw.write_all(&forged_hello).unwrap();
    until(|| {
        recv.poll().unwrap();
        recv.pending.is_empty() && recv.peers.is_empty()
    });

    // Nothing kept under id(1) may change before its key is proven!
    assert_eq!(recv.charge_drops(), 0);
    assert_eq!(recv.id_carryover[&id(1)].charges.score, snap_score);
    assert_eq!(recv.id_carryover[&id(1)].live_votes, snap_votes);
    assert_eq!(recv.id_carryover[&id(1)].seen, snap_seen);
}

#[test]
fn stranger_ip_table_bounded_no_digest_list_and_direct_charge_on_unsolicited_stored_duplicate() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(0)]));

    // 1. Bounded IP table: inserting MAX_STRANGER_IPS + 10 distinct IPs stays capped at MAX_STRANGER_IPS.
    let now = Instant::now();
    for i in 0..(MAX_STRANGER_IPS + 10) {
        let ip = IpAddr::V4(std::net::Ipv4Addr::new(
            10,
            ((i >> 16) & 0xff) as u8,
            ((i >> 8) & 0xff) as u8,
            (i & 0xff) as u8,
        ));
        let mut t = PeerChargeTracker::new(cfg.charges);
        meter_stranger(
            &mut recv.stranger_charges,
            ip,
            &mut t,
            PeerCharge::Valid,
            now,
            0,
        );
    }
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);
    recv.stranger_charges.clear();

    // 2. Stranger (id(2), neither view member nor coin participant) sending an unsolicited
    //    duplicate of an already-stored 3.50 MiB CHECK is charged DuplicateBytes DIRECTLY
    //    on frame #1 (even with repeated_live == false, no per-IP digest list).
    let mut stranger = server(2, TransportConfig::default());
    let (s_addr, s_out) = connect(&mut recv, &mut stranger);
    let big_check = large_check_frame(1, 15_000, 65_535);
    let ev1 = deliver_at(&mut recv, &mut stranger, s_out, &big_check, Instant::now());
    assert!(!ev1.requested);
    assert!(!ev1.repeated_live());
    // Frame #1: 1 (Valid) + 240 (DuplicateBytes for 3.50 MiB) = 241 pts!
    assert_eq!(
        recv.charge(&ev1, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(recv.peers[&s_addr].charges.score, 241_000);
    // Disconnect and reconnect a DIFFERENT stranger ID (id(3)) from the same IP:
    // IP balance (241 pts) survives with NO per-IP digest list, and two more unsolicited
    // stored duplicates (+241 + +241 -> > 512) drop it!
    recv.disconnect(s_addr);
    drop(stranger);
    assert!(recv.id_carryover.is_empty());

    let mut stranger2 = server(3, TransportConfig::default());
    let (s2_addr, s2_out) = connect(&mut recv, &mut stranger2);
    assert!(recv.peers[&s2_addr].live_votes.is_empty());
    let ev2 = deliver_at(
        &mut recv,
        &mut stranger2,
        s2_out,
        &big_check,
        Instant::now(),
    );
    assert!(!ev2.repeated_live());
    assert_eq!(
        recv.charge(&ev2, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(recv.peers[&s2_addr].charges.score, 482_000);
    let ev3 = deliver_at(
        &mut recv,
        &mut stranger2,
        s2_out,
        &big_check,
        Instant::now(),
    );
    assert_eq!(
        recv.charge(&ev3, PeerCharge::Duplicate).unwrap(),
        ChargeResult::ShouldDrop
    );
    assert_eq!(recv.charge_drops(), 1);
    drop(stranger2);

    // 3. Solicited duplicate (requested == true) remains free (0 extra pts) even for a stranger.
    recv.stranger_charges.clear();
    let mut s3 = server(4, TransportConfig::default());
    let (s3_addr, _s3_out) = connect(&mut recv, &mut s3);
    let req_msg = get_messages(0);
    let req = req_msg.encode(Some(key(0))).unwrap();
    recv.try_send(s3_addr, &req).unwrap();
    let mut peer_req = None;
    until(|| {
        recv.poll().unwrap();
        peer_req = s3.poll().unwrap().pop();
        peer_req.is_some()
    });
    let peer_req = peer_req.unwrap();
    let v = vote(4, 1);
    s3.try_send_answer(&peer_req, &portion(4, &req_msg, 1))
        .unwrap();
    s3.try_send_answer(&peer_req, &v).unwrap();
    let mut solicited = None;
    until(|| {
        s3.poll().unwrap();
        for ev in recv.poll().unwrap() {
            if ev.frame == v {
                solicited = Some(ev);
            }
        }
        solicited.is_some()
    });
    let solicited = solicited.unwrap();
    assert!(solicited.requested);
    let score_before = recv.peers[&s3_addr].charges.score;
    assert_eq!(
        recv.charge(&solicited, PeerCharge::Duplicate).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(recv.peers[&s3_addr].charges.score, score_before);
}

#[test]
fn stranger_table_omits_zero_drops_faded_then_lowest_and_never_evicts_higher() {
    let mut cfg = TransportConfig::default();
    cfg.charges.drop_threshold = 512;
    cfg.charges.decay_per_sec = 10;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(0)]));

    let ip_of = |i: usize| -> IpAddr {
        IpAddr::V4(std::net::Ipv4Addr::new(
            10,
            ((i >> 16) & 0xff) as u8,
            ((i >> 8) & 0xff) as u8,
            (i & 0xff) as u8,
        ))
    };

    // 1. Zero-score strangers are never stored (and removed when decayed to 0).
    let t0 = Instant::now();
    for i in 0..16 {
        let mut zero = PeerChargeTracker::new(cfg.charges);
        assert_eq!(
            meter_stranger(
                &mut recv.stranger_charges,
                ip_of(i),
                &mut zero,
                PeerCharge::Requested,
                t0,
                0,
            ),
            ChargeResult::Keep
        );
    }
    assert!(
        recv.stranger_charges.is_empty(),
        "score-0 stranger entries must never be stored"
    );

    // A non-zero entry that decays to 0 is removed on subsequent disconnect/meter.
    let fade_ip = ip_of(99_999);
    let mut t_fade = PeerChargeTracker::new(cfg.charges);
    meter_stranger(
        &mut recv.stranger_charges,
        fade_ip,
        &mut t_fade,
        PeerCharge::Valid,
        t0,
        0,
    );
    assert!(recv.stranger_charges.contains_key(&fade_ip));
    meter_stranger(
        &mut recv.stranger_charges,
        fade_ip,
        &mut t_fade,
        PeerCharge::Requested,
        t0 + Duration::from_millis(200),
        200,
    );
    assert!(
        !recv.stranger_charges.contains_key(&fade_ip),
        "entry decayed to 0 must be removed"
    );
    recv.stranger_charges.debug_check_invariants();

    // 2. Fill the table to MAX_STRANGER_IPS:
    //    - ip_over (oldest `seen`!) is over-limit (520 pts = 520_000 milli-pts).
    //    - ip_fading and ip_fading2 have 5 pts (5_000 milli-pts) -> fade to 0 by t = 600ms.
    //    - ip_low has 50 pts (50_000 milli-pts) -> 44_000 at t = 600ms.
    //    - remaining MAX_STRANGER_IPS - 4 entries have 200 pts -> 194_000 at t = 600ms.
    let ip_over = ip_of(1);
    let ip_fading = ip_of(2);
    let ip_fading2 = ip_of(3);
    let ip_low = ip_of(4);
    let insert_with_score =
        |table: &mut StrangerCharges, ip: IpAddr, score: u128, seen: Instant, ms: u64| {
            let mut tracker = PeerChargeTracker::new(cfg.charges);
            tracker.last_ms = ms;
            tracker.score = score;
            table.insert_or_replace(ip, tracker, seen, seen, ms);
        };
    insert_with_score(&mut recv.stranger_charges, ip_over, 520_000, t0, 0);
    insert_with_score(
        &mut recv.stranger_charges,
        ip_fading,
        5_000,
        t0 + Duration::from_millis(1),
        0,
    );
    insert_with_score(
        &mut recv.stranger_charges,
        ip_fading2,
        5_000,
        t0 + Duration::from_millis(2),
        0,
    );
    insert_with_score(
        &mut recv.stranger_charges,
        ip_low,
        50_000,
        t0 + Duration::from_millis(3),
        0,
    );
    for i in 5..=MAX_STRANGER_IPS {
        insert_with_score(
            &mut recv.stranger_charges,
            ip_of(i),
            200_000,
            t0 + Duration::from_millis(4),
            0,
        );
    }
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);
    recv.stranger_charges.debug_check_invariants();

    // 2a. 4,096 harmless score-0 disconnects from other IPs never evict ip_over.
    let t1 = t0 + Duration::from_millis(100);
    for i in 10_000..(10_000 + MAX_STRANGER_IPS) {
        let mut zero = PeerChargeTracker::new(cfg.charges);
        meter_stranger(
            &mut recv.stranger_charges,
            ip_of(i),
            &mut zero,
            PeerCharge::Requested,
            t1,
            100,
        );
    }
    assert!(recv.stranger_charges.contains_key(&ip_over));
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);

    // 2b. At t = 600ms, ip_fading and ip_fading2 have faded to 0 (5_000 - 6_000 = 0), while
    //     ip_low is 44_000 and ip_over is 514_000 (> 512_000, still over limit). Inserting
    //     ip_new1 (100_000) must prune BOTH faded-to-0 entries FIRST (leaving one open slot).
    let t2 = t0 + Duration::from_millis(600);
    let ip_new1 = ip_of(20_001);
    insert_with_score(&mut recv.stranger_charges, ip_new1, 100_000, t2, 600);
    assert!(!recv.stranger_charges.contains_key(&ip_fading));
    assert!(!recv.stranger_charges.contains_key(&ip_fading2));
    assert!(recv.stranger_charges.contains_key(&ip_new1));
    assert!(recv.stranger_charges.contains_key(&ip_low));
    assert!(recv.stranger_charges.contains_key(&ip_over));
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS - 1);
    // Refill the freed slot so the table is full again with zero faded entries.
    let ip_refill = ip_of(20_000);
    insert_with_score(&mut recv.stranger_charges, ip_refill, 150_000, t2, 600);
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);
    recv.stranger_charges.debug_check_invariants();

    // 2c. Table is full with zero faded entries (lowest live is ip_low at 44_000).
    //     Inserting ip_too_low (10_000 < 44_000) must NOT evict any higher-score entry!
    let ip_too_low = ip_of(20_002);
    insert_with_score(&mut recv.stranger_charges, ip_too_low, 10_000, t2, 600);
    assert!(
        !recv.stranger_charges.contains_key(&ip_too_low),
        "must never evict a higher-score entry for a lower-score new IP"
    );
    assert!(recv.stranger_charges.contains_key(&ip_low));
    assert!(recv.stranger_charges.contains_key(&ip_over));
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);

    // 2d. Inserting ip_mid (80_000 > ip_low's 44_000) drops lowest-score ip_low (NOT oldest ip_over!).
    let ip_mid = ip_of(20_003);
    insert_with_score(&mut recv.stranger_charges, ip_mid, 80_000, t2, 600);
    assert!(!recv.stranger_charges.contains_key(&ip_low));
    assert!(recv.stranger_charges.contains_key(&ip_mid));
    assert!(recv.stranger_charges.contains_key(&ip_over));
    assert_eq!(recv.stranger_charges.len(), MAX_STRANGER_IPS);
    recv.stranger_charges.debug_check_invariants();

    // 2e. Flooding 4,096 low-score (1 pt) IPs never evicts over-limit ip_over.
    for i in 30_000..(30_000 + MAX_STRANGER_IPS) {
        let mut low = PeerChargeTracker::new(cfg.charges);
        meter_stranger(
            &mut recv.stranger_charges,
            ip_of(i),
            &mut low,
            PeerCharge::Valid,
            t2,
            600,
        );
    }
    assert!(
        recv.stranger_charges.contains_key(&ip_over),
        "over-limit IP must survive 4,096 lower-score strangers"
    );
    recv.stranger_charges.debug_check_invariants();
}

#[test]
fn retired_disconnected_member_and_coin_holder_move_faded_balance_to_stranger_table() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(0), id(1)]));
    recv.set_active_coin_keys(65); // threshold = 512 + 64*8 = 1024

    // 1. Over-limit view member disconnects into id_carryover, then leaves view_members
    //    while disconnected -> its rescaled over-limit balance moves to stranger_charges[ip]
    //    so reconnecting as a stranger from the same IP is immediately rejected!
    let mut m1 = server(1, TransportConfig::default());
    let (m1_addr, m1_out) = connect(&mut recv, &mut m1);
    let m1_ip = m1_addr.ip().to_canonical();
    let v = vote(1, 1);
    let ev = deliver_at(&mut recv, &mut m1, m1_out, &v, Instant::now());
    let now = Instant::now();
    // Push m1 over its K=65 threshold (1024): 4 * BadSignature (256) + 1 (Valid) = 1025 > 1024.
    for _ in 0..3 {
        assert_eq!(
            recv.charge(&ev, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(
        recv.charge(&ev, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    drop(m1);
    assert!(recv.id_carryover.contains_key(&id(1)));
    assert!(recv.stranger_charges.is_empty());

    // Retire id(1) from view_members while disconnected!
    recv.set_view_members(BTreeSet::from([id(0)]));
    assert!(!recv.id_carryover.contains_key(&id(1)));
    let (migrated, _) = recv
        .stranger_charges
        .get_raw(&m1_ip)
        .expect("retired disconnected view member must move its balance to stranger_charges");
    assert_eq!(migrated.config().drop_threshold, 512);
    assert!(
        migrated.is_over_limit(),
        "retired over-limit member must remain over stranger limit after rescaling"
    );
    recv.stranger_charges.debug_check_invariants();

    // Reconnecting as a stranger from the same IP is immediately rejected!
    let drops_before = recv.charge_drops();
    let mut m1_as_stranger = server(1, TransportConfig::default());
    let r_addr = recv.local_addr().unwrap();
    m1_as_stranger.connect(r_addr).unwrap();
    until(|| {
        recv.poll().unwrap();
        m1_as_stranger.poll().unwrap();
        m1_as_stranger.peer_id(r_addr).is_some()
    });
    m1_as_stranger
        .try_send(r_addr, &confirmation(&m1_as_stranger))
        .unwrap();
    until(|| {
        m1_as_stranger.poll().unwrap();
        let _ = recv.poll().unwrap();
        recv.charge_drops() == drops_before + 1
    });
    assert!(recv.peers.is_empty());
    drop(m1_as_stranger);

    // 2. Sub-limit disconnected view member retains its rescaled fractional score in
    //    stranger_charges upon leaving the view (not reset to 0).
    recv.stranger_charges.clear();
    recv.set_view_members(BTreeSet::from([id(0), id(2)]));
    let mut m2 = server(2, TransportConfig::default());
    let (m2_addr, m2_out) = connect(&mut recv, &mut m2);
    let m2_ip = m2_addr.ip().to_canonical();
    let ev2 = deliver_at(&mut recv, &mut m2, m2_out, &vote(2, 1), now);
    // 1 (Valid) + 2*256 (BadSignature) = 513 out of 1024 -> rescales to ceil(513_000*512/1024) = 256_500.
    assert_eq!(
        recv.charge(&ev2, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    assert_eq!(
        recv.charge(&ev2, PeerCharge::BadSignature).unwrap(),
        ChargeResult::Keep
    );
    recv.disconnect(m2_addr);
    drop(m2);
    assert!(recv.id_carryover.contains_key(&id(2)));
    recv.set_view_members(BTreeSet::from([id(0)]));
    let (sub_migrated, _) = recv
        .stranger_charges
        .get_raw(&m2_ip)
        .expect("sub-limit retired view member must preserve rescaled balance");
    assert_eq!(sub_migrated.score, 256_500);
    let mut m2_reconn = server(2, TransportConfig::default());
    let (m2_reconn_addr, _) = connect(&mut recv, &mut m2_reconn);
    // Outbound connect delivers no inbound frame on `recv`, so the restored score is
    // exactly the migrated 256_500 (not 0!).
    assert_eq!(recv.peers[&m2_reconn_addr].charges.score, 256_500);
    recv.disconnect(m2_reconn_addr);
    drop(m2_reconn);

    // 3. Active coin participant (outside view_members) retires while disconnected ->
    //    its faded balance also moves to stranger_charges[ip]!
    recv.stranger_charges.clear();
    recv.set_coin_participants(BTreeSet::from([id(3)]));
    let mut c3 = server(3, TransportConfig::default());
    let (c3_addr, c3_out) = connect(&mut recv, &mut c3);
    let c3_ip = c3_addr.ip().to_canonical();
    let ev3 = deliver_at(&mut recv, &mut c3, c3_out, &vote(3, 1), Instant::now());
    for _ in 0..3 {
        assert_eq!(
            recv.charge(&ev3, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(
        recv.charge(&ev3, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    drop(c3);
    assert!(recv.id_carryover.contains_key(&id(3)));
    assert!(recv.stranger_charges.is_empty());

    // Retire id(3) from coin_participants while disconnected!
    recv.set_coin_participants(BTreeSet::<ValidatorId>::new());
    assert!(!recv.id_carryover.contains_key(&id(3)));
    let (coin_migrated, _) = recv
        .stranger_charges
        .get_raw(&c3_ip)
        .expect("retired disconnected coin holder must move its balance to stranger_charges");
    assert!(coin_migrated.is_over_limit());
    recv.stranger_charges.debug_check_invariants();

    let drops_before = recv.charge_drops();
    let mut c3_as_stranger = server(3, TransportConfig::default());
    c3_as_stranger.connect(r_addr).unwrap();
    until(|| {
        recv.poll().unwrap();
        c3_as_stranger.poll().unwrap();
        c3_as_stranger.peer_id(r_addr).is_some()
    });
    c3_as_stranger
        .try_send(r_addr, &confirmation(&c3_as_stranger))
        .unwrap();
    until(|| {
        c3_as_stranger.poll().unwrap();
        let _ = recv.poll().unwrap();
        recv.charge_drops() == drops_before + 1
    });
    assert!(recv.peers.is_empty());
}

#[test]
fn disconnected_member_carryover_allowance_updates_when_k_changes() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    let mut recv = server(0, cfg);
    recv.set_view_members(BTreeSet::from([id(0), id(1), id(2)]));
    recv.set_active_coin_keys(65); // threshold = 512 + 64*8 = 1024

    // 1. In-budget member m1 accumulates 769/1024 (> 512 base threshold, but < 1024 at K=65)
    //    and disconnects into id_carryover.
    let mut m1 = server(1, TransportConfig::default());
    let (m1_addr, m1_out) = connect(&mut recv, &mut m1);
    let ev1 = deliver_at(&mut recv, &mut m1, m1_out, &vote(1, 1), Instant::now());
    for _ in 0..3 {
        assert_eq!(
            recv.charge(&ev1, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    // 1 (Valid) + 3 * 256 (BadSignature) = 769 pts.
    assert_eq!(recv.peers[&m1_addr].charges.score, 769_000);
    recv.disconnect(m1_addr);
    drop(m1);

    // 2. Over-limit member m2 exceeds 1024 (1025/1024) and drops into id_carryover.
    let mut m2 = server(2, TransportConfig::default());
    let (_m2_addr, m2_out) = connect(&mut recv, &mut m2);
    let ev2 = deliver_at(&mut recv, &mut m2, m2_out, &vote(2, 1), Instant::now());
    for _ in 0..3 {
        assert_eq!(
            recv.charge(&ev2, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(
        recv.charge(&ev2, PeerCharge::BadSignature).unwrap(),
        ChargeResult::ShouldDrop
    );
    drop(m2);

    // 3. While BOTH are disconnected, shrink K from 65 -> 1 (drop_threshold 1024 -> 512):
    //    - m1's 769/1024 rescales proportionally to ceil(769_000 * 512 / 1024) = 384_500 (< 512_000),
    //      so m1 reconnects cleanly instead of falsely dropping!
    //    - m2's 1025/1024 rescales to 512_500 (> 512_000), so m2 is STILL rejected on reconnect!
    recv.set_active_coin_keys(1);
    assert_eq!(
        recv.id_carryover[&id(1)].charges.config().drop_threshold,
        512
    );
    assert_eq!(recv.id_carryover[&id(1)].charges.score, 384_500);
    assert_eq!(
        recv.id_carryover[&id(2)].charges.config().drop_threshold,
        512
    );
    assert!(recv.id_carryover[&id(2)].charges.is_over_limit());

    let mut m1_reconn = server(1, TransportConfig::default());
    let (m1_reconn_addr, _) = connect(&mut recv, &mut m1_reconn);
    assert_eq!(
        recv.peers[&m1_reconn_addr].charges.config().drop_threshold,
        512
    );
    assert_eq!(recv.peers[&m1_reconn_addr].charges.score, 384_500);

    let drops_before = recv.charge_drops();
    let r_addr = recv.local_addr().unwrap();
    let mut m2_reconn = server(2, TransportConfig::default());
    m2_reconn.connect(r_addr).unwrap();
    until(|| {
        recv.poll().unwrap();
        m2_reconn.poll().unwrap();
        m2_reconn.peer_id(r_addr).is_some()
    });
    m2_reconn
        .try_send(r_addr, &confirmation(&m2_reconn))
        .unwrap();
    until(|| {
        m2_reconn.poll().unwrap();
        let _ = recv.poll().unwrap();
        recv.charge_drops() == drops_before + 1
    });
    assert!(!recv.peers.values().any(|p| p.id == id(2)));
    drop(m2_reconn);

    // 4. Now m1 disconnects at K=1 (score 384_500 / 512_000) and while disconnected K grows
    //    back to 65 (threshold 1024): m1's carried tracker adopts the larger 1024 allowance
    //    without resetting its 384_500 balance, so it can absorb 2*256 = 512 more points
    //    (384_500 + 1_000 + 512_000 = 897_500 <= 1_024_000) without dropping!
    recv.disconnect(m1_reconn_addr);
    drop(m1_reconn);
    recv.set_active_coin_keys(65);
    assert_eq!(
        recv.id_carryover[&id(1)].charges.config().drop_threshold,
        1_024
    );
    assert_eq!(recv.id_carryover[&id(1)].charges.score, 384_500);

    let mut m1_grown = server(1, TransportConfig::default());
    let (m1_grown_addr, m1_grown_out) = connect(&mut recv, &mut m1_grown);
    assert_eq!(
        recv.peers[&m1_grown_addr].charges.config().drop_threshold,
        1_024
    );
    let ev_g = deliver_at(
        &mut recv,
        &mut m1_grown,
        m1_grown_out,
        &vote(1, 2),
        Instant::now(),
    );
    for _ in 0..2 {
        assert_eq!(
            recv.charge(&ev_g, PeerCharge::BadSignature).unwrap(),
            ChargeResult::Keep
        );
    }
    assert_eq!(recv.peers[&m1_grown_addr].charges.score, 897_500);
}

#[test]
fn merge_retired_onto_existing_stranger_ip_keeps_max_score_and_later_seen() {
    let mut cfg = TransportConfig::default();
    cfg.charges.decay_per_sec = 0;
    cfg.charges.drop_threshold = 512;
    let mut table = StrangerCharges::new(cfg.charges);

    let t0 = Instant::now();
    let t_later = t0 + Duration::from_secs(30);
    let make = |score: u128, ms: u64| {
        let mut t = PeerChargeTracker::new(cfg.charges);
        t.last_ms = ms;
        t.score = score;
        t
    };

    // Case A: existing IP entry has LOWER score (100_000) and LATER `seen` (t_later);
    // retired member has HIGHER score (300_000) and OLDER `carried_seen` (t0).
    // Merge must keep higher score 300_000 AND later `seen = t_later` (never wind `seen` back).
    let ip_a = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 1, 1));
    table.insert_or_replace(ip_a, make(100_000, 30_000), t_later, t_later, 30_000);
    table.merge_retired(ip_a, make(300_000, 30_000), t0, t_later, 30_000);
    let (merged_a, seen_a) = table.get_raw(&ip_a).unwrap();
    assert_eq!(merged_a.score, 300_000);
    assert_eq!(
        seen_a, t_later,
        "merge_retired must keep later `seen` when existing score is lower"
    );

    // Case B: existing IP entry has EQUAL score (200_000) and LATER `seen` (t_later);
    // retired member has EQUAL score (200_000) and OLDER `carried_seen` (t0).
    let ip_b = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 1, 2));
    table.insert_or_replace(ip_b, make(200_000, 30_000), t_later, t_later, 30_000);
    table.merge_retired(ip_b, make(200_000, 30_000), t0, t_later, 30_000);
    let (merged_b, seen_b) = table.get_raw(&ip_b).unwrap();
    assert_eq!(merged_b.score, 200_000);
    assert_eq!(
        seen_b, t_later,
        "merge_retired must keep later `seen` when existing score is equal"
    );

    // Case C: existing IP entry has HIGHER score (400_000) and OLDER `seen` (t0);
    // retired member has LOWER score (100_000) and LATER `carried_seen` (t_later).
    let ip_c = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 1, 3));
    table.insert_or_replace(ip_c, make(400_000, 0), t0, t0, 0);
    table.merge_retired(ip_c, make(100_000, 30_000), t_later, t_later, 30_000);
    let (merged_c, seen_c) = table.get_raw(&ip_c).unwrap();
    assert_eq!(merged_c.score, 400_000);
    assert_eq!(
        seen_c, t_later,
        "merge_retired must keep later `seen` when existing score is higher"
    );

    // At t0 + 60s (t_later + 30s), all three entries remain alive because all kept `t_later`.
    table.prune(t0 + Duration::from_secs(60), 60_000);
    assert!(table.contains_key(&ip_a));
    assert!(table.contains_key(&ip_b));
    assert!(table.contains_key(&ip_c));
    table.debug_check_invariants();
}
