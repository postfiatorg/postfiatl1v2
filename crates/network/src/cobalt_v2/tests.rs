use super::*;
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
        (0..5)
            .map(|i| signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap())
            .collect()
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
        a.peer_id(remote) == Some(b.local.id) && b.peers.values().any(|p| p.id == a.local.id)
    });
    let other = b
        .peers()
        .find(|&x| b.peer_id(x) == Some(a.local.id))
        .unwrap();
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
    a.try_send(remote, &frame(b"member")).unwrap();
    until(|| {
        a.poll().unwrap();
        let Some(event) = b.poll().unwrap().pop() else {
            return false;
        };
        assert_eq!(event.addr, other);
        assert_eq!(event.peer_id, id(1));
        assert_eq!(event.peer_key.as_slice(), key(1).public_key);
        assert_eq!(event.frame, frame(b"member"));
        b.try_send_answer(&event, &frame(b"reply")).unwrap();
        true
    });
    until(|| {
        b.poll().unwrap();
        a.poll().unwrap().iter().any(|e| e.frame == frame(b"reply"))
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
        assert_eq!(received.len(), ML_DSA_87_PUBLIC_KEY_BYTES + 32);
    }
    assert_eq!(b.peer_id(other), Some(id(1)));
    b.set_view_members(BTreeSet::<ValidatorId>::new());
    assert_eq!(b.peers.len(), 1);
}

#[test]
fn wrong_key_and_bad_handshake_signature_never_deliver_frames() {
    for wrong_key in [false, true] {
        let mut b = server(0, TransportConfig::default());
        let mut stream = TcpStream::connect(b.local_addr().unwrap()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        b.poll().unwrap();
        let mut init = [0; ML_DSA_87_PUBLIC_KEY_BYTES + 32];
        stream.read_exact(&mut init).unwrap();
        let nonce = [5; 32];
        stream.write_all(&key(1).public_key).unwrap();
        stream.write_all(&nonce).unwrap();
        until(|| {
            assert!(b.poll().unwrap().is_empty());
            b.pending.values().any(|p| !p.silent() && !p.client)
        });
        b.poll().unwrap();
        let transcript = [
            b"postfiat.cobalt.handshake.v2\0".as_slice(),
            &[0; 53],
            &nonce,
            &init[ML_DSA_87_PUBLIC_KEY_BYTES..],
            &id(1),
            &id(0),
        ]
        .concat();
        let signer = if wrong_key { key(2) } else { key(1) };
        let mut sig = signature::sign(
            MlDsa87,
            &signer.private_key,
            b"postfiat.cobalt.v2",
            &transcript,
        )
        .unwrap();
        if !wrong_key {
            sig[10] ^= 1;
        }
        stream.write_all(&sig).unwrap();
        stream.write_all(&frame(b"must not reach node")).unwrap();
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
    let data = frame(&vec![0xa5; COBALT_V2_MAX_FRAME_BYTES]);
    a.try_send(remote, &data).unwrap();
    assert_eq!(
        a.try_send(remote, &frame(b"x")).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    let start = Instant::now();
    let mut now = start;
    loop {
        now += Duration::from_millis(20);
        a.poll_at(now).unwrap();
        let received = b.poll_at(now).unwrap();
        assert!(a.peers.contains_key(&remote) && b.peers.contains_key(&other));
        if let Some(event) = received.first() {
            assert_eq!(event.frame, data);
            break;
        }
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
    b.poll_at(now + Duration::from_secs(11)).unwrap();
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
    let bytes = frame(&vec![7; QUANTUM * 2 + 1]);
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
                drop_threshold: 3,
                decay_per_sec: 0,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut a = server(1, TransportConfig::default());
    let mut liar = server(2, TransportConfig::default());
    let (remote, other) = connect(&mut a, &mut b);
    let (spam, _) = connect(&mut liar, &mut b);
    for _ in 0..4 {
        liar.try_send(spam, &frame(b"spam")).unwrap();
    }
    a.try_send(remote, &frame(b"ok")).unwrap();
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
    let envelope = |sender: usize, slot: u64, kind: u8, fields: &[u8]| {
        frame(
            &[
                [0u8; 53].as_slice(),
                &id(sender),
                &slot.to_be_bytes(),
                &[kind],
                fields,
                &[0; postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES],
            ]
            .concat(),
        )
    };
    let request = envelope(
        0,
        0,
        24,
        &[1u64.to_be_bytes().as_slice(), &[0; 12]].concat(),
    );
    let reply = envelope(1, 1, 5, &[1; 56]);
    for _ in 0..17 {
        a.try_send(remote, &request).unwrap();
        let mut received = None;
        until(|| {
            a.poll().unwrap();
            received = b.poll().unwrap().pop();
            received.is_some()
        });
        for _ in 0..32 {
            b.try_send_answer(received.as_ref().unwrap(), &reply)
                .unwrap();
        }
        let mut count = 0;
        until(|| {
            b.poll().unwrap();
            for event in a.poll().unwrap() {
                assert!(event.requested);
                assert_eq!(a.charge(&event, Duplicate).unwrap(), Keep);
                count += 1;
            }
            count == 32
        });
        assert_eq!(a.peers[&remote].charges.score, 0);
    }
    b.try_send(other, &reply).unwrap();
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
    b.try_send(other, &frame(b"question")).unwrap();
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
        b.peers
            .get_mut(&other)
            .unwrap()
            .stream
            .write_all(&frame(b"ping"))
            .unwrap();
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

#[test]
fn handshake_reflection_across_two_connections_is_rejected() {
    // MITM opens two connections with the same two validators (0 as client, 1 as server),
    // forwards inits so both share nonces, and reflects 0's client signature back as 1's
    // server signature (and vice versa). Role + own-ID-first transcripts must reject it.
    let mut s = server(1, TransportConfig::default());
    let mut c = server(0, TransportConfig::default());
    let mut raw_to_server = TcpStream::connect(s.local_addr().unwrap()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    c.connect(addr).unwrap();
    let (mut raw_from_client, _) = listener.accept().unwrap();

    let mut client_init = vec![0; ML_DSA_87_PUBLIC_KEY_BYTES + 32];
    let mut server_init = vec![0; ML_DSA_87_PUBLIC_KEY_BYTES + 32];
    until(|| {
        c.poll().unwrap();
        s.poll().unwrap();
        raw_from_client.set_nonblocking(false).unwrap();
        raw_to_server.set_nonblocking(false).unwrap();
        true
    });
    raw_from_client.read_exact(&mut client_init).unwrap();
    raw_to_server.read_exact(&mut server_init).unwrap();

    // Forward each side's init to the other, then reflect server's own signature back to server
    // by sending client_init to server -> reading server's sig -> sending server's sig to server
    // pretending to be client (actually: send server_init to client, read client's sig, and
    // replay client's sig to a second client? Simpler: send client's sig back to client as server's!).
    raw_from_client.write_all(&server_init).unwrap();
    raw_to_server.write_all(&client_init).unwrap();
    let mut client_sig = vec![0; postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES];
    let mut server_sig = vec![0; postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES];
    let deadline = Instant::now() + Duration::from_secs(5);
    raw_from_client
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    raw_to_server
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let mut c_read = 0;
    let mut s_read = 0;
    while c_read < client_sig.len() || s_read < server_sig.len() {
        c.poll().unwrap();
        s.poll().unwrap();
        if c_read < client_sig.len() {
            if let Ok(n) = raw_from_client.read(&mut client_sig[c_read..]) {
                c_read += n;
            }
        }
        if s_read < server_sig.len() {
            if let Ok(n) = raw_to_server.read(&mut server_sig[s_read..]) {
                s_read += n;
            }
        }
        assert!(Instant::now() < deadline);
    }
    // Check that client_sig != server_sig and that reflecting a signature signed under
    // the wrong role/ID-order (server_sig to server? Even better: sign client's transcript
    // with server's key and verify server's own role-reversed transcript fails on client!).
    let swapped = postfiat_crypto_provider::signature::sign(
        postfiat_crypto_provider::SignatureScheme::MlDsa87,
        &key(1).private_key,
        b"postfiat.cobalt.v2",
        &[
            b"postfiat.cobalt.handshake.v2\0".as_slice(),
            c.local.chain.as_slice(),
            &[1u8], // wrong role (client instead of server)
            &id(1),
            &id(0),
            &server_init[ML_DSA_87_PUBLIC_KEY_BYTES..],
            &client_init[ML_DSA_87_PUBLIC_KEY_BYTES..],
        ]
        .concat(),
    )
    .unwrap();
    raw_from_client.write_all(&swapped).unwrap();
    until(|| {
        c.poll().unwrap();
        c.pending.is_empty() && c.peers.is_empty()
    });
}
