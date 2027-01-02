#[cfg(test)]
mod bounded_accept_tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;

    #[test]
    fn proposal_failure_preserves_would_block_across_transport() {
        use std::io::{Error, ErrorKind};
        let retry = proposal_failure("proposal failed", Error::new(ErrorKind::WouldBlock, "tip moved"));
        assert!(retry.contains("WouldBlock: tip moved"), "{retry}");
        assert!(retry.contains("refresh the parent and retry"), "{retry}");
        let refused = proposal_failure("proposal failed", Error::new(ErrorKind::InvalidData, "invalid fence"));
        assert_eq!(refused, "proposal failed: invalid fence");
    }

    #[test]
    fn limits_and_deadlines() {
        let worker = thread::spawn(|| Err("storage_writer_busy".to_string()));
        assert!(join_transport_worker(worker, false).is_ok());
    }

    #[test]
    fn validator_accept_poll_returns_to_the_service() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        listener
            .set_nonblocking(true)
            .expect("make test listener nonblocking");
        assert!(
            accept_transport_validator_connection(&listener, &mut Default::default())
                .unwrap()
                .is_none()
        );
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert!(
            accept_transport_validator_connection(&listener, &mut Default::default())
                .unwrap()
                .is_some()
        );
        drop(client);
    }

    // N2 regression: a stalled connection must not prevent a second
    // connection from being accepted and fully served.
    #[test]
    fn stalled_peer_does_not_block_second_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let server = thread::spawn(move || {
            accept_transport_connections_bounded(
                &listener,
                2,
                TRANSPORT_BLOCK_VOTE_LISTEN_MAX_IN_FLIGHT,
                10_000,
                "test bounded accept",
                |mut stream| {
                    let mut line = String::new();
                    let read_result = BufReader::new(&stream).read_line(&mut line);
                    if read_result.is_ok() {
                        use std::io::Write;
                        let _ = stream.write_all(b"ok\n");
                        Ok(line)
                    } else {
                        Ok("error\n".to_string())
                    }
                },
            )
        });

        // First peer connects and stalls without ever sending a frame.
        let stalled = TcpStream::connect(address).expect("connect stalled peer");
        std::thread::sleep(Duration::from_millis(100));

        // Second peer must be accepted and served even though the first peer
        // never sends anything.
        let mut second = TcpStream::connect(address).expect("connect second peer");
        second
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set second peer read timeout");
        use std::io::Write;
        second
            .write_all(b"second\n")
            .expect("write second peer frame");
        let mut response = String::new();
        BufReader::new(&second)
            .read_line(&mut response)
            .expect("read second peer response");
        assert_eq!(response, "ok\n");

        // Unblock the stalled peer so the server can finish its max_requests
        // quota and the assertion above can be joined.
        drop(stalled);
        let accepted = server
            .join()
            .expect("server thread panicked")
            .expect("bounded accept run failed");
        assert!(accepted.iter().any(|line| line == "second\n"));
    }

    // N2 regression: the bounded accept loop enforces the read timeout so a
    // stalled connection's slot is released even when the peer never sends.
    #[test]
    fn stalled_connection_released_by_read_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            accept_transport_connections_bounded(
                &listener,
                2,
                1,
                300,
                "test bounded accept",
                move |stream| {
                    let mut line = String::new();
                    let read_result = BufReader::new(&stream).read_line(&mut line);
                    let _ = release_tx.send(());
                    let _ = read_result;
                    Ok(line)
                },
            )
        });

        // Fill the only in-flight slot with a stalled peer.
        let _stalled = TcpStream::connect(address).expect("connect stalled peer");
        // The slot must be released by the read timeout without the peer
        // sending anything; then the server accepts the second connection.
        release_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("stalled connection must be released by read timeout");
        let mut second = TcpStream::connect(address).expect("connect second peer");
        use std::io::Write;
        second
            .write_all(b"second\n")
            .expect("write second peer frame");
        let accepted = server
            .join()
            .expect("server thread panicked")
            .expect("bounded accept run failed");
        assert!(accepted.iter().any(|line| line == "second\n"));
    }

    // A failed worker must not make the listener return while other accepted
    // workers are still running. Detached workers could otherwise continue
    // mutating vote state after the caller has observed a terminal error.
    #[test]
    fn worker_error_waits_for_all_accepted_workers() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let server = thread::spawn(move || {
            accept_transport_connections_bounded(
                &listener,
                2,
                2,
                10_000,
                "test bounded accept",
                move |stream| {
                    let mut line = String::new();
                    BufReader::new(&stream)
                        .read_line(&mut line)
                        .map_err(|error| error.to_string())?;
                    if line == "fail\n" {
                        return Err("intentional worker failure".to_string());
                    }
                    started_tx.send(()).map_err(|error| error.to_string())?;
                    release_rx
                        .lock()
                        .map_err(|_| "release receiver lock poisoned".to_string())?
                        .recv()
                        .map_err(|error| error.to_string())?;
                    Ok(line)
                },
            )
        });

        let mut failed = TcpStream::connect(address).expect("connect failed worker");
        use std::io::Write;
        failed.write_all(b"fail\n").expect("write failed worker");
        let mut blocked = TcpStream::connect(address).expect("connect blocked worker");
        blocked
            .write_all(b"blocked\n")
            .expect("write blocked worker");
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("second worker started");
        assert!(
            !server.is_finished(),
            "listener returned before every accepted worker completed"
        );
        release_tx.send(()).expect("release second worker");

        let error = server
            .join()
            .expect("server thread panicked")
            .expect_err("worker failure must propagate");
        assert_eq!(error, "intentional worker failure");
    }

    #[test]
    fn validator_serving_resource_bounds_are_enforced() {
        let slots = Arc::new((Mutex::new(1_usize), Condvar::new()));
        let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let first = acquire_transport_validator_in_flight_permit(&slots, &shutdown)
            .expect("acquire first permit")
            .expect("first permit available");
        let slots_for_waiter = Arc::clone(&slots);
        let shutdown_for_waiter = Arc::clone(&shutdown);
        let (acquired_tx, acquired_rx) = mpsc::channel();
        let waiter = thread::spawn(move || {
            let permit = acquire_transport_validator_in_flight_permit(
                &slots_for_waiter,
                &shutdown_for_waiter,
            )
            .expect("acquire second permit");
            acquired_tx
                .send(permit.is_some())
                .expect("report second permit");
        });
        assert!(
            acquired_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "second worker must wait while the only slot is held"
        );
        drop(first);
        assert!(
            acquired_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("second permit released"),
            "second worker must acquire the released slot"
        );
        waiter.join().expect("permit waiter panicked");
        shutdown.store(true, Ordering::Release);
        assert!(
            acquire_transport_validator_in_flight_permit(&slots, &shutdown)
                .expect("shutdown")
                .is_none()
        );
        assert_eq!(*slots.0.lock().unwrap(), 1);

        let mut retained = Vec::new();
        let mut retained_count = 0;
        let mut retained_bytes = 0;
        let mut truncated = false;
        for value in 0..=TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT {
            retain_transport_validator_summary(
                &mut retained_count,
                &mut retained_bytes,
                &mut truncated,
                &mut retained,
                value,
            );
        }
        assert_eq!(retained.len(), TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT);
        assert_eq!(retained_count, TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT);
        assert!(truncated);

        assert_eq!(transport_batch_serve_rejection_budget(1), 16);
        assert_eq!(
            transport_batch_serve_rejection_budget(usize::MAX),
            TRANSPORT_BATCH_SERVE_MAX_REJECTIONS
        );
    }

    #[test]
    fn pooled_vote_stream_read_timeout_does_not_silently_resend() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let peer_address = address.to_string();

        let pooled = TcpStream::connect(address).expect("connect pooled stream");
        transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .insert(peer_address.clone(), pooled);

        let accepted_connections = Arc::new(AtomicUsize::new(0));
        let received_requests = Arc::new(AtomicUsize::new(0));
        let stop_server = Arc::new(AtomicBool::new(false));
        let (accepted_tx, accepted_rx) = mpsc::channel();
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();

        let accepted_for_server = Arc::clone(&accepted_connections);
        let received_for_server = Arc::clone(&received_requests);
        let stop_for_server = Arc::clone(&stop_server);
        let server = thread::spawn(move || {
            let (first_stream, _) = listener.accept().expect("accept pooled stream");
            accepted_for_server.fetch_add(1, Ordering::AcqRel);
            accepted_tx.send(()).expect("signal first accept");
            listener
                .set_nonblocking(true)
                .expect("make listener nonblocking");

            let received_for_first = Arc::clone(&received_for_server);
            let first_worker = thread::spawn(move || {
                let mut line = String::new();
                if BufReader::new(&first_stream)
                    .read_line(&mut line)
                    .is_ok_and(|n| n > 0)
                {
                    received_for_first.fetch_add(1, Ordering::AcqRel);
                    let _ = received_tx.send(());
                }
                // Hold the connection open past the client's read timeout without replying.
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            });

            while !stop_for_server.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((extra_stream, _)) => {
                        accepted_for_server.fetch_add(1, Ordering::AcqRel);
                        let _ = extra_stream.set_read_timeout(Some(Duration::from_millis(200)));
                        let mut line = String::new();
                        if BufReader::new(&extra_stream)
                            .read_line(&mut line)
                            .is_ok_and(|n| n > 0)
                        {
                            received_for_server.fetch_add(1, Ordering::AcqRel);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("unexpected accept error: {error}"),
                }
            }
            first_worker.join().expect("first worker panicked");
        });

        accepted_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server accepted pooled stream");

        let result = transport_block_vote_request_exchange(
            &peer_address,
            r#"{"kind":"prepare"}"#,
            150,
            None,
            MAX_TRANSPORT_FRAME_BYTES,
        );
        let still_pooled = transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .remove(&peer_address)
            .is_some();

        received_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("server must have received the first request");
        stop_server.store(true, Ordering::Release);
        let _ = release_tx.send(());
        server.join().expect("server thread panicked");

        assert!(
            result.is_err(),
            "post-write read timeout on pooled stream must return an error"
        );
        assert!(
            !still_pooled,
            "timed-out pooled stream must be evicted from the pool"
        );
        assert_eq!(
            accepted_connections.load(Ordering::Acquire),
            1,
            "post-write read timeout must not dial a second connection"
        );
        assert_eq!(
            received_requests.load(Ordering::Acquire),
            1,
            "post-write read timeout must not resend the request"
        );
    }

    #[test]
    fn pooled_vote_stream_eof_falls_back_to_fresh_connection() {
        use std::io::Write;
        use std::sync::atomic::AtomicUsize;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let peer_address = address.to_string();

        let stale = TcpStream::connect(address).expect("connect stale stream");
        transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .insert(peer_address.clone(), stale);

        let accepted_connections = Arc::new(AtomicUsize::new(0));
        let (closed_tx, closed_rx) = mpsc::channel();
        let accepted_for_server = Arc::clone(&accepted_connections);
        let server = thread::spawn(move || {
            let (first_stream, _) = listener.accept().expect("accept stale stream");
            accepted_for_server.fetch_add(1, Ordering::AcqRel);
            // Close the idle pooled stream before the client writes.
            drop(first_stream);
            closed_tx.send(()).expect("signal stale stream closed");

            let (mut second_stream, _) = listener.accept().expect("accept fallback stream");
            accepted_for_server.fetch_add(1, Ordering::AcqRel);
            let mut request = String::new();
            BufReader::new(&second_stream)
                .read_line(&mut request)
                .expect("read fallback request");
            assert_eq!(request, "{\"kind\":\"prepare\"}\n");
            second_stream
                .write_all(b"{\"status\":\"ok\"}\n")
                .expect("write fallback response");
            second_stream.flush().expect("flush fallback response");
        });

        closed_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server closed stale stream");

        let result = transport_block_vote_request_exchange(
            &peer_address,
            r#"{"kind":"prepare"}"#,
            2_000,
            None,
            MAX_TRANSPORT_FRAME_BYTES,
        );
        let pooled_fresh = transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .remove(&peer_address)
            .is_some();
        server.join().expect("server thread panicked");

        let (line, _, _, _) =
            result.expect("stale peer-closed pooled stream must fall back to a fresh connection");
        assert_eq!(line, "{\"status\":\"ok\"}\n");
        assert!(
            pooled_fresh,
            "fresh fallback connection should be cached in the pool"
        );
        assert_eq!(
            accepted_connections.load(Ordering::Acquire),
            2,
            "stale pooled stream must fall back to a second connection"
        );
    }

    #[test]
    fn pooled_vote_stream_expired_deadline_does_not_dial_second_connection() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        let peer_address = address.to_string();

        let pooled = TcpStream::connect(address).expect("connect pooled stream");
        transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .insert(peer_address.clone(), pooled);

        let accepted_connections = Arc::new(AtomicUsize::new(0));
        let stop_server = Arc::new(AtomicBool::new(false));
        let (accepted_tx, accepted_rx) = mpsc::channel();
        let accepted_for_server = Arc::clone(&accepted_connections);
        let stop_for_server = Arc::clone(&stop_server);
        let server = thread::spawn(move || {
            let (_first_stream, _) = listener.accept().expect("accept pooled stream");
            accepted_for_server.fetch_add(1, Ordering::AcqRel);
            accepted_tx.send(()).expect("signal first accept");
            listener
                .set_nonblocking(true)
                .expect("make listener nonblocking");
            while !stop_for_server.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok(_) => {
                        accepted_for_server.fetch_add(1, Ordering::AcqRel);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("unexpected accept error: {error}"),
                }
            }
        });

        accepted_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server accepted pooled stream");

        let expired_deadline = Instant::now();
        thread::sleep(Duration::from_millis(2));
        let result = transport_block_vote_request_exchange(
            &peer_address,
            r#"{"kind":"prepare"}"#,
            2_000,
            Some(expired_deadline),
            MAX_TRANSPORT_FRAME_BYTES,
        );
        let still_pooled = transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .remove(&peer_address)
            .is_some();

        stop_server.store(true, Ordering::Release);
        server.join().expect("server thread panicked");

        let error = result.expect_err("expired deadline must fail");
        assert!(
            error.contains("deadline elapsed"),
            "unexpected error for expired deadline: {error}"
        );
        assert!(
            !still_pooled,
            "pooled stream with expired deadline must not remain in the pool"
        );
        assert_eq!(
            accepted_connections.load(Ordering::Acquire),
            1,
            "expired deadline must not dial a second connection"
        );
    }
}

/// N13 (16 validators and above stop making blocks): the persistent vote
/// streams leave one open connection from every peer that has proposed. An
/// open connection that waits between requests must not keep a request slot,
/// or at 16 validators and above no slot is left for blocks, timeout votes
/// and catch-up.
#[cfg(test)]
mod request_slot_tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicBool;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Peers that each keep one connection open after one request, as the
    /// vote stream pool does: the request cap of the service before N13.
    // The fixture has two validators at the same address.
    const TRANSPORT_CONNECTIONS_PER_ADDRESS: usize = 64;
    const TRANSPORT_REQUESTS_PER_ADDRESS: usize = 8;
    const HELD_CONNECTIONS: usize = 16;
    /// How long a request on one more connection may wait for its answer.
    const NEW_REQUEST_BOUND: Duration = Duration::from_secs(2);

    struct ServedValidator {
        root: PathBuf,
        data_dir: PathBuf,
        topology: NetworkTopology,
        local_status: StatusReport,
        address: String,
        shutdown: Arc<AtomicBool>,
        serve: Option<thread::JoinHandle<Result<TransportValidatorServeReport, String>>>,
    }

    impl ServedValidator {
        fn start(label: &str, timeout_ms: u64) -> Self {
            Self::start_with_budget(label, 100_000, timeout_ms)
        }

        /// The service ends its pass after `max_connections` accepts.
        fn start_with_budget(label: &str, max_connections: usize, timeout_ms: u64) -> Self {
            Self::start_with(label, max_connections, timeout_ms, None, None, None)
        }

        fn start_with(
            label: &str,
            max_connections: usize,
            timeout_ms: u64,
            event_log: Option<PathBuf>,
            connection_stack_bytes: Option<usize>,
            send_buffer_bytes: Option<usize>,
        ) -> Self {
            let root = std::env::temp_dir().join(format!(
                "postfiat-transport-slots-{label}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            let data_dir = root.join("validator-0");
            postfiat_node::init_consensus_v2_with_heartbeat_activation(
                InitConsensusV2Options {
                    data_dir: data_dir.clone(),
                    chain_id: "postfiat-transport-slots".to_string(),
                    node_id: "validator-0".to_string(),
                    // validator-1 (keys in this data directory, no service)
                    // signs the catch-up reads, which a node never sends to
                    // itself.
                    validator_count: 2,
                    activation_height: 1,
                    storage_activation_height: None,
                },
                Some(1),
            )
            .expect("init validator chain");
            // Accepted streams take the listener's send buffer (Linux).
            let listener: TcpListener = {
                let socket =
                    socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
                        .expect("transport socket");
                if let Some(bytes) = send_buffer_bytes {
                    socket.set_send_buffer_size(bytes).expect("send buffer");
                }
                socket
                    .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into())
                    .expect("bind transport");
                socket.listen(128).expect("listen transport");
                socket.into()
            };
            let port = listener.local_addr().expect("listener address").port();
            let local_status = status(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("status");
            let topology = NetworkTopology {
                topology_id: "transport-slots-topology".to_string(),
                chain_id: local_status.chain_id.clone(),
                genesis_hash: local_status.genesis_hash.clone(),
                protocol_version: local_status.protocol_version,
                peers: vec![
                    postfiat_network::PeerInfo {
                        node_id: local_status.node_id.clone(),
                        host: "127.0.0.1".to_string(),
                        p2p_port: port,
                        rpc_port: port.saturating_add(1),
                        p2p_address: format!("127.0.0.1:{port}"),
                    },
                    postfiat_network::PeerInfo {
                        node_id: "validator-1".to_string(),
                        host: "127.0.0.1".to_string(),
                        p2p_port: 9,
                        rpc_port: 9,
                        p2p_address: "127.0.0.1:9".to_string(),
                    },
                ],
            };
            let topology_file = root.join("topology.json");
            std::fs::write(
                &topology_file,
                serde_json::to_vec_pretty(&topology).expect("topology json"),
            )
            .expect("write topology");
            let shutdown = Arc::new(AtomicBool::new(false));
            let serve_shutdown = Arc::clone(&shutdown);
            let serve_dir = data_dir.clone();
            let fail_setup = FAIL_NEXT_SHUTDOWN_CLONE.with(|fail| fail.replace(false));
            let serve = thread::spawn(move || {
                CONNECTION_THREAD_STACK_BYTES_FOR_TEST
                    .with(|bytes| bytes.set(connection_stack_bytes));
                FAIL_NEXT_SHUTDOWN_CLONE.with(|fail| fail.set(fail_setup));
                transport_validator_serve_inner(
                    serve_dir.clone(),
                    topology_file,
                    serve_dir.join(VALIDATOR_KEYS_FILE),
                    serve_dir.join("transport-votes"),
                    Some("127.0.0.1".to_string()),
                    max_connections,
                    timeout_ms,
                    event_log,
                    true,
                    Some(TransportShieldedVerifierPrewarmReport {
                        schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                        requested: true,
                        total_ms: 0.0,
                        asset_orchard_swap_verifier_warm: true,
                        asset_orchard_swap_verifier_ms: Some(0.0),
                        asset_orchard_private_egress_verifier_warm: true,
                        asset_orchard_private_egress_verifier_ms: Some(0.0),
                        asset_orchard_private_egress_verifier_breakdown: None,
                    }),
                    false,
                    &mut Some(listener),
                    &serve_shutdown,
                )
            });
            Self {
                root,
                data_dir,
                topology,
                local_status,
                address: format!("127.0.0.1:{port}"),
                shutdown,
                serve: Some(serve),
            }
        }

        /// A signed health request, the cheapest request the service answers
        /// on the same connection.
        fn health_request(&self) -> String {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nonce = hash_hex(
                "postfiat.transport.health.nonce.v1",
                format!("request-slot-test:{}:{counter}", std::process::id()).as_bytes(),
            );
            let payload = transport_health_request_payload(&self.topology.topology_id, &nonce)
                .expect("health payload");
            let frame = frame_message(
                &network_domain_from_topology(&self.topology),
                self.local_status.node_id.clone(),
                Some(self.local_status.node_id.clone()),
                TRANSPORT_HEALTH_REQUEST_TOPIC,
                &payload,
            )
            .expect("health frame");
            let auth = sign_transport_envelope_auth(
                &self.data_dir,
                &self.topology,
                &self.local_status.node_id,
                &frame,
            )
            .expect("sign health request");
            serde_json::to_string(&TransportHealthRequestEnvelope {
                schema: TRANSPORT_HEALTH_REQUEST_SCHEMA.to_string(),
                topology_id: self.topology.topology_id.clone(),
                frame,
                auth,
                nonce,
            })
            .expect("health request json")
        }

        /// One request and its answer on `stream`, which stays open.
        fn exchange(&self, stream: &mut TcpStream, read_bound: Duration) -> Result<String, String> {
            stream
                .set_read_timeout(Some(read_bound))
                .map_err(|error| error.to_string())?;
            let request = self.health_request();
            stream
                .write_all(request.as_bytes())
                .and_then(|_| stream.write_all(b"\n"))
                .and_then(|_| stream.flush())
                .map_err(|error| format!("request write failed: {error}"))?;
            let line = read_transport_line(stream, "health response")?;
            let schema = transport_envelope_schema(&line)?;
            if schema != TRANSPORT_HEALTH_RESPONSE_SCHEMA {
                return Err(format!("unexpected answer: {line}"));
            }
            Ok(line)
        }
    }

    impl Drop for ServedValidator {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Release);
            if let Some(serve) = self.serve.take() {
                let _ = serve.join();
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn transport_limits_topology_capacity() {
        let known = transport_address_limits(1, 16);
        let other = transport_address_limits(0, 16);
        assert!(
            other.group_connections + known.group_connections
                <= TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS
        );
        assert!(other.group_slots + known.group_slots <= TRANSPORT_VALIDATOR_MAX_IN_FLIGHT);
        assert!(other.group_slots < known.group_slots);
        assert!(4 * known.address_connections < known.group_connections);
        assert!(4 * known.address_slots < known.group_slots);
        let shared = transport_address_limits(16, 16);
        assert!(shared.address_connections > known.address_connections);
        assert!(shared.address_slots > known.address_slots);
    }

    #[test]
    fn transport_limits_outbound_phase_deadline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.write_all(b"{}\n").unwrap();
        assert!(matches!(
            read_transport_line_detailed(&client, "response", Some(Instant::now()), None),
            Err(TransportLineReadError::Other(_))
        ));
    }

    #[test]
    fn transport_limits_frame_wait_at_pass_end() {
        let pass = OnceLock::new();
        let end = Instant::now();
        pass.set(end).unwrap();
        let limit = end + Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS);
        assert_eq!(
            frame_permit_deadline(limit + Duration::from_secs(1), &pass),
            limit
        );
    }

    #[test]
    fn transport_limits_outbound_worker_stop() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_peer, _) = listener.accept().unwrap();
        let stop = AtomicBool::new(false);
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        thread::scope(|scope| {
            let worker = scope
                .spawn(|| read_transport_line_detailed(&client, "response", None, Some(&stop)));
            stop.store(true, Ordering::Release);
            let started = Instant::now();
            assert!(worker.join().unwrap().is_err());
            assert!(started.elapsed() < Duration::from_secs(2));
        });
        assert_eq!(client.read_timeout().unwrap(), Some(Duration::from_secs(5)));
    }

    #[test]
    fn transport_limits_frame_error_uses_cached_identity() {
        let mut validator = ServedValidator::start("cached-frame", 1_000);
        let mut socket = TcpStream::connect(&validator.address).unwrap();
        validator
            .exchange(&mut socket, Duration::from_secs(2))
            .unwrap();
        let moved = validator.root.join("saved-data");
        std::fs::rename(&validator.data_dir, &moved).unwrap();
        socket.write_all(&[0xff, b'\n']).unwrap();
        assert!(read_transport_line(&socket, "frame end").is_err());
        std::fs::rename(moved, &validator.data_dir).unwrap();
        let mut next = TcpStream::connect(&validator.address).unwrap();
        validator
            .exchange(&mut next, Duration::from_secs(2))
            .unwrap();
        validator.shutdown.store(true, Ordering::Release);
        let report = validator.serve.take().unwrap().join().unwrap().unwrap();
        assert_eq!(report.rejected_count, 1);
    }

    #[test]
    fn transport_limits_apply_notification_before_ack() {
        let validator = ServedValidator::start("applied-ack", 1_000);
        let mut ack: TransportBatchAck = serde_json::from_value(serde_json::json!({
            "schema": "test", "topology_id": "test", "from": "a", "to": "b",
            "message_id": "id", "payload_hash": "hash", "applied": true,
            "receipt_count": 0, "accepted_count": 0, "rejected_count": 0,
            "certificate_attached": true, "state": transport_hello(&validator.topology, &validator.local_status)
        })).unwrap();
        let mut notifications = Vec::new();
        for already_applied in [false, true] {
            ack.already_applied = already_applied;
            let mut sink = &mut [][..];
            assert!(
                write_applied_transport_ack(&mut sink, &ack, |height| notifications.push(height))
                    .is_err()
            );
        }
        assert_eq!(notifications, [ack.state.block_height]);
    }

    #[test]
    fn transport_limits_refusal_linger_on_idle_poll() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (served, _) = listener.accept().unwrap();
        let expired = Instant::now() - Duration::from_millis(TRANSPORT_VALIDATOR_REFUSAL_LINGER_MS);
        let mut pending = std::collections::VecDeque::from([(expired, served)]);
        assert!(
            accept_transport_validator_connection(&listener, &mut pending)
                .unwrap()
                .is_none()
        );
        assert!(pending.is_empty());
        drop(client);
    }

    #[test]
    fn transport_limits_store_deadline_is_per_request() {
        let validator = ServedValidator::start("store-deadline", 2_000);
        let mut peer = TcpStream::connect(&validator.address).unwrap();
        validator
            .exchange(&mut peer, Duration::from_secs(2))
            .unwrap();
        REQUEST_ERRORS
            .lock()
            .unwrap()
            .insert(validator.data_dir.clone(), "storage_writer_busy");
        write_request(&mut peer, &validator.health_request());
        let answer = read_transport_line(&peer, "store deadline").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&answer).unwrap()["kind"],
            "connection"
        );
        let mut next = TcpStream::connect(&validator.address).unwrap();
        validator
            .exchange(&mut next, Duration::from_secs(2))
            .unwrap();
    }

    #[test]
    fn transport_limits_normal_write_deadline() {
        let start = Instant::now();
        let deadline = transport_write_deadline(start, start, Duration::from_secs(60), None);
        assert!(deadline - start < Duration::from_millis(PEER_VOTE_PHASE_DEADLINE_MS));
    }

    #[test]
    fn transport_limits_pass_uses_one_wait_deadline() {
        let end = Instant::now();
        let start = end + Duration::from_secs(12);
        assert!(
            transport_write_deadline(start, start, Duration::from_secs(60), Some(end)) <= start
        );
    }

    #[test]
    fn transport_limits_address_share_and_frame_time() {
        let limits = transport_address_limits(2, 2);
        assert_eq!(
            limits.address_connections,
            TRANSPORT_CONNECTIONS_PER_ADDRESS
        );
        assert_eq!(limits.address_slots, TRANSPORT_REQUESTS_PER_ADDRESS);
        assert!(transport_frame_read_budget(60_000) <= Duration::from_secs(10));
    }

    #[test]
    fn transport_limits_schema() {
        let schema = "a".repeat(129);
        let value = serde_json::json!({ "schema": schema });
        assert!(transport_envelope_schema(&value.to_string()).is_err());
    }

    #[test]
    fn transport_limits_frame_terminator() {
        let mut out = Vec::new();
        let value = "a".repeat(MAX_TRANSPORT_FRAME_BYTES as usize - 2);
        assert!(write_json_line(&mut out, &value).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn transport_limits_release_store_before_write() {
        struct Sink(Arc<()>);
        impl Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                assert_eq!(Arc::strong_count(&self.0), 1);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lease = Arc::new(());
        let mut writer = WriteAfterStoreRelease {
            socket: Sink(Arc::clone(&lease)),
            lease: Some(lease),
        };
        writer.write_all(b"answer").unwrap();
    }

    #[test]
    fn transport_limits_retained_summary_bytes() {
        let mut count = 0;
        let mut bytes = 0;
        let mut truncated = false;
        let mut retained = Vec::new();
        for _ in 0..2 {
            retain_transport_validator_summary(
                &mut count,
                &mut bytes,
                &mut truncated,
                &mut retained,
                "a".repeat(1 << 19),
            );
        }
        assert!(truncated);
        assert_eq!(count, 1);
    }

    #[test]
    fn transport_limits_utf8_rejection_fields() {
        let validator = ServedValidator::start("rejection-fields", 1_000);
        let text = "猫".repeat(400);
        let rejection = transport_validator_rejection(
            &validator.data_dir,
            &validator.topology,
            &validator.local_status,
            1,
            &text,
            text.clone(),
        )
        .unwrap();
        assert_eq!(rejection.kind, transport_text(&text, TRANSPORT_KIND_BYTES));
        assert_eq!(
            rejection.error,
            transport_text(&text, TRANSPORT_DETAIL_BYTES)
        );
        let mut wire = Vec::new();
        write_transport_validator_rejection_response(&mut wire, &rejection).unwrap();
        assert!(wire.ends_with(b"\n"));
        assert!(wire.len() as u64 <= MAX_TRANSPORT_FRAME_BYTES);
    }

    #[test]
    fn transport_limits_frame_reservation_returns_on_drop() {
        let slots = Arc::new((Mutex::new(1), Condvar::new()));
        let stop = AtomicBool::new(false);
        let permit = acquire_transport_permit_before(&slots, &stop, None)
            .unwrap()
            .unwrap();
        assert!(acquire_transport_permit_before(
            &slots,
            &stop,
            Some((Instant::now(), &OnceLock::new()))
        )
        .unwrap()
        .is_none());
        assert_eq!(*slots.0.lock().unwrap(), 0);
        drop(permit);
        assert_eq!(*slots.0.lock().unwrap(), 1);
    }

    #[test]
    fn transport_limits_empty_connection_summary() {
        let mut validator = ServedValidator::start_with_budget("empty-summary", 1, 500);
        drop(TcpStream::connect(&validator.address).unwrap());
        let report = validator.serve.take().unwrap().join().unwrap().unwrap();
        assert_eq!(report.connection_count, 1);
        assert_eq!(report.rejected_count, 0);
    }

    #[test]
    fn transport_limits_connection_setup_retry() {
        FAIL_NEXT_SHUTDOWN_CLONE.with(|fail| fail.set(true));
        let validator = ServedValidator::start("setup-retry", 1_000);
        let first = TcpStream::connect(&validator.address).unwrap();
        first
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let _ = (&first).read(&mut [0]);
        let mut next = TcpStream::connect(&validator.address).expect("next connection");
        validator
            .exchange(&mut next, Duration::from_secs(2))
            .expect("next answer");
    }

    #[test]
    fn limits_and_deadlines_after_refusal() {
        let validator = ServedValidator::start("worker-result", 2_000);
        let request = validator.health_request();
        REQUEST_ERRORS
            .lock()
            .unwrap()
            .insert(validator.data_dir.clone(), "fixture status unavailable");
        let mut peer = TcpStream::connect(&validator.address).unwrap();
        write_request(&mut peer, &request);
        let response = read_transport_line(&peer, "limits and deadlines").unwrap();
        assert!(serde_json::from_str::<TransportValidatorServeRejection>(&response).is_ok());
        let mut next = TcpStream::connect(&validator.address).unwrap();
        validator
            .exchange(&mut next, Duration::from_secs(2))
            .unwrap();
    }

    #[test]
    #[ignore = "exercises 10,000 signed health requests; run in release mode"]
    fn ten_thousand_requests_return_every_slot() {
        let validator = ServedValidator::start("request-accounting", 30_000);
        // With one permit, a leak stalls the next request immediately and a
        // double release changes the final count. Use the production handler.
        let slots = TransportValidatorRequestSlots {
            priority_slots: std::array::from_fn(|_| Arc::new((Mutex::new(2), Condvar::new()))),
            frame_slots: Arc::new((Mutex::new(1), Condvar::new())),
            address_slots: Arc::new((Mutex::new(1), Condvar::new())),
            address_frame_slots: Arc::new((Mutex::new(1), Condvar::new())),
            slots: Arc::new((Mutex::new(1), Condvar::new())),
            pass_ending: Arc::new(std::sync::OnceLock::new()),
            shutting_down: Arc::new(AtomicBool::new(false)),
            idle_close_ms: 10_000,
            request_timeout_ms: 30_000,
        };
        let summary = Arc::new(Mutex::new(TransportValidatorServeSharedState {
            identity_status: Some(validator.local_status.clone()),
            ..Default::default()
        }));
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let request = format!("{}\n", validator.health_request());
        for connection in 0..4 {
            thread::scope(|scope| {
                let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
                let (server, _) = listener.accept().unwrap();
                server.set_nodelay(true).unwrap();
                client
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let worker = scope.spawn(|| {
                    handle_transport_validator_connection(
                        server,
                        validator.data_dir.clone(),
                        validator.data_dir.join(VALIDATOR_KEYS_FILE),
                        validator.data_dir.join("transport-votes"),
                        validator.topology.clone(),
                        Arc::new(Mutex::new(None)),
                        Arc::clone(&summary),
                        connection,
                        true,
                        &slots,
                    )
                });
                for _ in 0..2_500 {
                    client.write_all(request.as_bytes()).expect("write request");
                    let line = read_transport_line(&client, "health answer")
                        .inspect_err(|_| slots.shutting_down.store(true, Ordering::Release))
                        .expect("read answer");
                    assert_eq!(
                        transport_envelope_schema(&line).unwrap(),
                        TRANSPORT_HEALTH_RESPONSE_SCHEMA
                    );
                }
                // End via EOF, a protocol rejection, an incomplete frame
                // timing out, and a peer resetting after sending a request.
                match connection {
                    0 => {}
                    1 => {
                        client.write_all(b"{}\n").unwrap();
                        let line = read_transport_line(&client, "rejection").unwrap();
                        let rejection: TransportValidatorServeRejection =
                            serde_json::from_str(&line).unwrap();
                        assert_eq!(rejection.kind, "connection");
                        assert_eq!(
                            rejection.error,
                            "transport validator service schema `unknown` is not supported"
                        );
                    }
                    2 => {
                        client.write_all(b"{").unwrap();
                        client
                            .set_read_timeout(Some(Duration::from_secs(15)))
                            .unwrap();
                        assert_eq!(client.read(&mut [0]).unwrap(), 0);
                    }
                    _ => {
                        socket2::SockRef::from(&client)
                            .set_linger(Some(Duration::ZERO))
                            .unwrap();
                        client.write_all(request.as_bytes()).unwrap();
                    }
                }
                drop(client);
                worker.join().unwrap().expect("clean worker exit");
            });
            assert_eq!(*slots.slots.0.lock().unwrap(), 1);
        }
        // The final reset may arrive before or after the last response write.
        assert!((10_000..=10_001).contains(&summary.lock().unwrap().accepted_health_count));
    }

    #[test]
    fn idle_open_connections_leave_request_slots_free() {
        // The long timeout of the live units (`--timeout-ms 900000`) is cut
        // to 15 s, which is still far above the bound asserted here.
        let validator = ServedValidator::start("idle-held", 15_000);
        let mut held = Vec::with_capacity(HELD_CONNECTIONS);
        for peer in 0..HELD_CONNECTIONS {
            let mut stream = TcpStream::connect(&validator.address).expect("connect held peer");
            validator
                .exchange(&mut stream, Duration::from_secs(10))
                .unwrap_or_else(|error| panic!("held peer {peer} was not served: {error}"));
            held.push(stream);
        }

        let mut fresh = TcpStream::connect(&validator.address).expect("connect one more peer");
        let started = Instant::now();
        let answer = validator.exchange(&mut fresh, NEW_REQUEST_BOUND);
        assert!(
            answer.is_ok(),
            "a request on connection {} was not answered within {:?} while {HELD_CONNECTIONS} \
             peers each keep one idle connection open (waited {:?}): {answer:?}",
            HELD_CONNECTIONS + 1,
            NEW_REQUEST_BOUND,
            started.elapsed()
        );
        // The idle connections are still open and still served.
        validator
            .exchange(&mut held[0], NEW_REQUEST_BOUND)
            .expect("a held connection serves its next request");
    }

    #[test]
    fn idle_connection_closes_and_pooled_stream_redials_without_error() {
        // `--timeout-ms` above the idle close, as on the units: the server
        // before N13 kept this connection open until 15 s, so the check below,
        // which waits for the close up to 13 s, fails against it.
        let validator = ServedValidator::start("idle-close", 15_000);
        let mut idle = TcpStream::connect(&validator.address).expect("connect idle peer");
        validator
            .exchange(&mut idle, Duration::from_secs(10))
            .expect("first request answered");
        assert!(
            !pooled_transport_stream_closed(&idle),
            "a connection that just got its answer is open"
        );
        let idle_since = Instant::now();
        while !pooled_transport_stream_closed(&idle)
            && idle_since.elapsed()
                < Duration::from_millis(TRANSPORT_VALIDATOR_IDLE_CLOSE_MS + 3_000)
        {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            pooled_transport_stream_closed(&idle),
            "the service closes a connection with no request for its idle time"
        );
        // An old client (a validator without this change) writes on its
        // pooled stream with no check first: the exchange reports a stale
        // stream, it dials again and gets its answer, without a round error.
        let mut written_blind = idle.try_clone().expect("clone closed stream");
        let blind = transport_vote_exchange_on_stream(
            &mut written_blind,
            &validator.health_request(),
            2_000,
            None,
            MAX_TRANSPORT_FRAME_BYTES,
        );
        assert!(
            matches!(blind, Err(TransportVoteExchangeError::StaleStream(_))),
            "an old client writing on a stream closed while idle got {:?}",
            blind.map_err(TransportVoteExchangeError::into_message)
        );
        let mut redialed = TcpStream::connect(&validator.address).expect("old client redials");
        validator
            .exchange(&mut redialed, Duration::from_secs(5))
            .expect("the old client's request is answered on the new connection");

        // The pool holds the closed stream, as after a validator's last turn
        // as leader; the next exchange dials again and gets its answer.
        transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .insert(validator.address.clone(), idle);
        let request = validator.health_request();
        let (line, connect_ms, _, _) = transport_block_vote_request_exchange(
            &validator.address,
            &request,
            5_000,
            None,
            MAX_TRANSPORT_FRAME_BYTES,
        )
        .expect("a closed pooled stream is replaced without an error");
        assert_eq!(
            transport_envelope_schema(&line).expect("answer schema"),
            TRANSPORT_HEALTH_RESPONSE_SCHEMA
        );
        assert!(connect_ms > 0.0, "the exchange dialed a fresh connection");
        let fresh_pooled = transport_vote_stream_pool()
            .lock()
            .expect("pool lock")
            .remove(&validator.address)
            .expect("the fresh stream is pooled");
        assert!(!pooled_transport_stream_closed(&fresh_pooled));
    }

    #[test]
    fn pass_end_does_not_wait_for_idle_connections() {
        // Two accepts end the pass. Before N13 the pass then waited for both
        // idle connections until `--timeout-ms` (15 s here, 15 min live).
        let mut validator = ServedValidator::start_with_budget("pass-end", 2, 15_000);
        let mut held = Vec::new();
        for _ in 0..2 {
            let mut stream = TcpStream::connect(&validator.address).expect("connect peer");
            validator
                .exchange(&mut stream, Duration::from_secs(10))
                .expect("request answered");
            held.push(stream);
        }
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            serve.is_finished(),
            "the pass still waits for idle connections after {:?}",
            started.elapsed()
        );
        let report = serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
        assert_eq!(report.connection_count, 2);
        assert!(held.iter().all(pooled_transport_stream_closed));
    }

    #[test]
    fn pass_end_closes_a_connection_that_keeps_sending_requests() {
        // One peer sends its next request right after each answer, so no
        // poll ever sees an idle connection. The second accept ends the pass;
        // the pass end must not wait for the peer's 4,096-request cap.
        let mut validator = ServedValidator::start_with_budget("busy-peer", 2, 15_000);
        let requests: Vec<String> = (0..400).map(|_| validator.health_request()).collect();
        let mut busy = TcpStream::connect(&validator.address).expect("connect busy peer");
        busy.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_peer = Arc::clone(&stop);
        let peer = thread::spawn(move || {
            let mut answered = 0usize;
            for request in &requests {
                if stop_peer.load(Ordering::Acquire) {
                    break;
                }
                // The service closes the connection after an answer: a write
                // can then fail, which ends this peer.
                if busy
                    .write_all(request.as_bytes())
                    .and_then(|_| busy.write_all(b"\n"))
                    .is_err()
                {
                    break;
                }
                match read_transport_line(&busy, "busy answer") {
                    Ok(_) => answered += 1,
                    Err(_) => break,
                }
            }
            answered
        });
        thread::sleep(Duration::from_millis(300));
        let _second = TcpStream::connect(&validator.address).expect("connect second peer");
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        let ended = serve.is_finished();
        stop.store(true, Ordering::Release);
        let answered = peer.join().expect("peer thread");
        assert!(
            ended,
            "the pass end still serves a peer that keeps sending requests after {:?} \
             ({answered} answers)",
            started.elapsed()
        );
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn peer_reset_during_the_answer_is_no_service_error() {
        // The peer sends a request and resets the connection at once (as a
        // reset socket does on macOS). One accept ends the pass, which must
        // end without a service error.
        let mut validator = ServedValidator::start_with_budget("reset-peer", 1, 15_000);
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("peer socket");
        let address: std::net::SocketAddr = validator.address.parse().expect("address");
        socket.connect(&address.into()).expect("connect peer");
        socket
            .set_linger(Some(Duration::ZERO))
            .expect("reset on close");
        let mut peer: TcpStream = socket.into();
        write_request(&mut peer, &validator.health_request());
        drop(peer);
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        let result = serve.join().expect("service thread");
        assert!(
            result.is_ok(),
            "a peer reset during its answer stopped the service: {:?}",
            result.err()
        );
    }

    #[test]
    fn connection_over_the_open_cap_gets_a_rejection_line() {
        let validator = ServedValidator::start("open-cap", 15_000);
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind refusal listener");
        let client = TcpStream::connect(listener.local_addr().expect("address"))
            .expect("connect refused peer");
        let (server_side, _) = listener.accept().expect("accept refused peer");
        let shared_state = Arc::new(Mutex::new(TransportValidatorServeSharedState {
            identity_status: Some(validator.local_status.clone()),
            ..Default::default()
        }));
        let mut first_refusal = None;
        let kept = refuse_transport_validator_connection(
            server_side,
            &validator.topology,
            &shared_state,
            &mut first_refusal,
            7,
            format!(
                "transport validator service refused the connection: \
                 {TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS} connections open, the limit is \
                 {TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS}; connect again later"
            ),
        );
        assert!(kept.is_some(), "the refused stream lingers for its peer");
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        let line = read_transport_line(&client, "refusal").expect("rejection line");
        let rejection: serde_json::Value = serde_json::from_str(&line).expect("rejection json");
        assert_eq!(
            rejection["schema"],
            "postfiat-transport-validator-serve-rejection-v1"
        );
        assert_eq!(rejection["kind"], "connection");
        assert!(rejection["error"]
            .as_str()
            .is_some_and(|error| error.contains("connections open, the limit is")));
        assert_eq!(shared_state.lock().expect("state").rejected_count, 1);
        drop(kept);
        assert!(pooled_transport_stream_closed(&client));
    }

    /// A pipe as the event log. Once it is full, a handler that has written
    /// its answer blocks on its event line while it holds its request slot.
    struct BlockedEventLog {
        path: PathBuf,
        reader: Option<std::fs::File>,
    }

    impl BlockedEventLog {
        fn new(label: &str) -> Self {
            use std::os::unix::fs::OpenOptionsExt;
            let path = std::env::temp_dir().join(format!(
                "postfiat-transport-slots-{label}-{}-{}.fifo",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            let made = std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .expect("run mkfifo");
            assert!(made.success(), "mkfifo failed");
            let reader = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
                .expect("open event pipe reader");
            Self {
                path,
                reader: Some(reader),
            }
        }

        fn fill(&self) {
            use std::os::unix::fs::OpenOptionsExt;
            let mut writer = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&self.path)
                .expect("open event pipe filler");
            let chunk = [b' '; 512];
            loop {
                match writer.write(&chunk) {
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) => panic!("event pipe fill failed: {error}"),
                }
            }
        }

        /// Reads the pipe from now on, so blocked handlers finish; returns
        /// what it read.
        fn drain(&mut self) -> thread::JoinHandle<Vec<u8>> {
            let mut reader = self.reader.take().expect("event pipe reader");
            thread::spawn(move || {
                use std::io::Read;
                let started = Instant::now();
                let mut buffer = [0u8; 8192];
                let mut read = Vec::new();
                while started.elapsed() < Duration::from_secs(60) {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => read.extend_from_slice(&buffer[..count]),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
                read
            })
        }
    }

    impl Drop for BlockedEventLog {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn write_request(stream: &mut TcpStream, request: &str) {
        stream
            .write_all(request.as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
            .expect("write request");
    }

    #[test]
    fn connection_without_a_thread_gets_a_rejection_and_the_service_runs_on() {
        // An impossible stack size makes the system refuse every connection
        // thread, as at the task limit (`TasksMax`).
        let validator = ServedValidator::start_with(
            "no-thread",
            100_000,
            15_000,
            None,
            Some(usize::MAX / 2),
            None,
        );
        for peer in 0..2 {
            let stream = TcpStream::connect(&validator.address).expect("connect peer");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("read timeout");
            let line = read_transport_line(&stream, "refusal");
            let rejection: Option<serde_json::Value> = line
                .as_deref()
                .ok()
                .and_then(|line| serde_json::from_str(line).ok());
            assert!(
                rejection
                    .as_ref()
                    .is_some_and(|rejection| rejection["kind"] == "connection"),
                "peer {peer} got no connection rejection when no thread could start: {line:?}"
            );
        }
        assert!(
            !validator
                .serve
                .as_ref()
                .expect("service thread")
                .is_finished(),
            "the service stopped when a connection thread could not start"
        );
    }

    /// The cap test holds 512 descriptors in the service and 257 in its
    /// peers, beside the other tests of this process.
    fn raise_open_file_limit() {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit and setrlimit only read and write `limit`.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < 8_192 {
                limit.rlim_cur = limit.rlim_max.min(8_192);
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            }
        }
    }

    #[test]
    fn connection_past_the_open_cap_is_refused_by_the_accept_loop() {
        raise_open_file_limit();
        let validator = ServedValidator::start("accept-cap", 15_000);
        let requests: Vec<String> = (0..TRANSPORT_CONNECTIONS_PER_ADDRESS)
            .map(|_| validator.health_request())
            .collect();
        let mut open = Vec::with_capacity(TRANSPORT_CONNECTIONS_PER_ADDRESS);
        for _ in 0..TRANSPORT_CONNECTIONS_PER_ADDRESS {
            open.push(TcpStream::connect(&validator.address).expect("connect peer"));
        }
        // The accept loop counts a connection once its thread runs.
        let mut refused = None;
        let started = Instant::now();
        while refused.is_none() && started.elapsed() < Duration::from_secs(5) {
            let extra = TcpStream::connect(&validator.address).expect("connect one more");
            extra
                .set_read_timeout(Some(Duration::from_millis(500)))
                .expect("read timeout");
            match read_transport_line(&extra, "refusal") {
                Ok(line) => refused = Some(line),
                Err(_) => open.push(extra),
            }
        }
        let refused = refused.expect("a connection past the cap got a rejection line");
        let rejection: serde_json::Value = serde_json::from_str(&refused).expect("rejection json");
        assert_eq!(rejection["kind"], "connection", "{refused}");
        assert!(
            open.len() >= TRANSPORT_CONNECTIONS_PER_ADDRESS,
            "refused with {} connections open",
            open.len()
        );
        // The first admitted connections are still served: all requests are sent
        // before any answer is read, inside the 10 s idle close.
        for (stream, request) in open.iter_mut().zip(&requests) {
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .expect("read timeout");
            write_request(stream, request);
        }
        for (index, stream) in open.iter().take(requests.len()).enumerate() {
            let line = read_transport_line(stream, "answer").unwrap_or_else(|error| {
                panic!("open connection {index} was not served after the refusal: {error}")
            });
            assert_eq!(
                transport_envelope_schema(&line).as_deref(),
                Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)
            );
        }
    }

    #[test]
    fn refused_connections_do_not_end_a_pass_early() {
        // The pass has room for 8 accepts past the open-connection cap. Ten
        // connections are refused at the cap; then one open connection closes
        // and the next is served in the same pass.
        raise_open_file_limit();
        const SLACK: usize = 8;
        const REFUSED: usize = 10;
        let validator = ServedValidator::start_with_budget(
            "refusal-budget",
            TRANSPORT_CONNECTIONS_PER_ADDRESS + SLACK,
            15_000,
        );
        let request = validator.health_request();
        let mut open = Vec::with_capacity(TRANSPORT_CONNECTIONS_PER_ADDRESS + SLACK);
        for _ in 0..TRANSPORT_CONNECTIONS_PER_ADDRESS {
            open.push(TcpStream::connect(&validator.address).expect("connect peer"));
        }
        let mut refusals = 0;
        let started = Instant::now();
        while refusals < REFUSED && started.elapsed() < Duration::from_secs(5) {
            let extra = TcpStream::connect(&validator.address).expect("connect one more");
            extra
                .set_read_timeout(Some(Duration::from_millis(500)))
                .expect("read timeout");
            match read_transport_line(&extra, "refusal") {
                Ok(line) if line.contains("connections open") => refusals += 1,
                _ => open.push(extra),
            }
        }
        assert_eq!(
            refusals, REFUSED,
            "the connections past the cap were not all refused"
        );
        assert!(
            open.len() < TRANSPORT_CONNECTIONS_PER_ADDRESS + SLACK,
            "{} connections were accepted",
            open.len()
        );
        drop(open.pop());
        let started = Instant::now();
        let answer = loop {
            let answer = TcpStream::connect(&validator.address)
                .map_err(|error| error.to_string())
                .and_then(|mut stream| {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .map_err(|error| error.to_string())?;
                    stream
                        .write_all(request.as_bytes())
                        .and_then(|_| stream.write_all(b"\n"))
                        .map_err(|error| error.to_string())?;
                    read_transport_line(&stream, "answer after the refusals")
                });
            let refused = answer
                .as_deref()
                .is_ok_and(|line| line.contains("connections open"));
            if !refused || started.elapsed() > Duration::from_secs(4) {
                break answer;
            }
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            answer
                .as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)),
            "a connection after {REFUSED} refusals was not served in the same pass: {:?}",
            answer.map(|line| line.chars().take(200).collect::<String>())
        );
    }

    #[test]
    fn more_requests_at_once_than_slots_are_all_answered() {
        // Every peer keeps its connection open after its answer, as the vote
        // stream pool does. Before N13 the first 16 held every slot until
        // their 15 s read timeout, so the others waited past the 10 s below.
        const PEERS: usize = 3 * HELD_CONNECTIONS;
        let validator = ServedValidator::start("burst", 15_000);
        let requests: Vec<String> = (0..PEERS).map(|_| validator.health_request()).collect();
        let start = Arc::new(std::sync::Barrier::new(PEERS));
        let peers: Vec<_> = requests
            .into_iter()
            .map(|request| {
                let address = validator.address.clone();
                let start = Arc::clone(&start);
                thread::spawn(move || -> Result<(TcpStream, String), String> {
                    let mut stream =
                        TcpStream::connect(&address).map_err(|error| error.to_string())?;
                    stream
                        .set_read_timeout(Some(Duration::from_secs(10)))
                        .map_err(|error| error.to_string())?;
                    start.wait();
                    write_request(&mut stream, &request);
                    let line = read_transport_line(&stream, "burst answer")?;
                    Ok((stream, line))
                })
            })
            .collect();
        let mut kept_open = Vec::with_capacity(PEERS);
        for (peer, handle) in peers.into_iter().enumerate() {
            let (stream, line) = handle
                .join()
                .expect("peer thread")
                .unwrap_or_else(|error| panic!("peer {peer} of {PEERS} was not answered: {error}"));
            assert_eq!(
                transport_envelope_schema(&line).as_deref(),
                Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)
            );
            kept_open.push(stream);
        }
    }

    #[test]
    fn catch_up_session_reads_on_after_the_idle_close() {
        let validator = ServedValidator::start("catch-up-idle", 15_000);
        let session = crate::validator_catch_up::TransportCatchUpSession::new(
            validator.topology.clone(),
            "validator-1".to_string(),
            validator.local_status.node_id.clone(),
            validator.local_status.clone(),
            Default::default(),
        );
        let read = || {
            crate::validator_catch_up::transport_catch_up_call(
                &validator.data_dir,
                &session,
                "status",
                serde_json::json!({}),
                5_000,
            )
        };
        read().expect("first catch-up read");
        read().expect("second catch-up read on the same connection");
        assert_eq!(session.connections_opened.load(Ordering::Relaxed), 1);
        // The close comes at 10.0-10.25 s; 12 s leaves a wide margin.
        thread::sleep(Duration::from_millis(
            TRANSPORT_VALIDATOR_IDLE_CLOSE_MS + 2_000,
        ));
        read().expect("a catch-up read after the source closed the idle connection");
        assert_eq!(
            session.connections_opened.load(Ordering::Relaxed),
            2,
            "the session dials again once, after the idle close"
        );
    }

    #[test]
    fn pass_end_cuts_a_request_still_arriving() {
        // Two accepts end the pass: one idle connection and one that has sent
        // half a request and then nothing. Before, the pass waited for the
        // half request up to `--timeout-ms` (15 s here, 15 min on the units).
        let mut validator = ServedValidator::start_with_budget("half-request", 2, 15_000);
        let mut idle = TcpStream::connect(&validator.address).expect("connect idle peer");
        validator
            .exchange(&mut idle, Duration::from_secs(10))
            .expect("request answered");
        let mut half = TcpStream::connect(&validator.address).expect("connect half peer");
        let request = validator.health_request();
        half.write_all(&request.as_bytes()[..request.len() / 2])
            .and_then(|_| half.flush())
            .expect("write half a request");
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            serve.is_finished(),
            "the pass still waits for a half-received request after {:?}",
            started.elapsed()
        );
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn one_deadline_bounds_the_whole_read_of_a_request() {
        // A peer that sends one byte every 200 ms never lets one read call
        // reach `--timeout-ms` (1.5 s here); the request still ends at it.
        let validator = ServedValidator::start("trickle", 1_500);
        let mut trickle = TcpStream::connect(&validator.address).expect("connect peer");
        let started = Instant::now();
        let mut cut_after = None;
        while started.elapsed() < Duration::from_secs(6) {
            if trickle
                .write_all(b"{")
                .and_then(|_| trickle.flush())
                .is_err()
                || pooled_transport_stream_closed(&trickle)
            {
                cut_after = Some(started.elapsed());
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        assert!(
            cut_after.is_some_and(|after| after < Duration::from_millis(3_000)),
            "a request arriving one byte at a time was not cut at its deadline: {cut_after:?}"
        );
    }

    #[test]
    fn pass_end_answers_a_request_waiting_for_a_slot() {
        // The pass ends at the 17th accept, while 16 requests hold every slot
        // and the 17th request, fully read, waits for one.
        let blocked = BlockedEventLog::new("slot-wait");
        let validator = ServedValidator::start_with(
            "slot-wait",
            TRANSPORT_REQUESTS_PER_ADDRESS + 1,
            15_000,
            Some(blocked.path.clone()),
            None,
            None,
        );
        // Declared after the service: dropped first, so a failed check before
        // the drain unblocks the handlers instead of hanging in `Drop`.
        let mut event_log = blocked;
        event_log.fill();
        let mut busy = Vec::with_capacity(TRANSPORT_REQUESTS_PER_ADDRESS);
        for peer in 0..TRANSPORT_REQUESTS_PER_ADDRESS {
            let mut stream = TcpStream::connect(&validator.address).expect("connect busy peer");
            validator
                .exchange(&mut stream, Duration::from_secs(10))
                .unwrap_or_else(|error| panic!("busy peer {peer} was not served: {error}"));
            busy.push(stream);
        }
        let mut waiting = TcpStream::connect(&validator.address).expect("connect 17th peer");
        write_request(&mut waiting, &validator.health_request());
        thread::sleep(Duration::from_millis(1_000));
        let drain = event_log.drain();
        waiting
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let answer = read_transport_line(&waiting, "answer after the slot wait");
        assert!(
            answer
                .as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)),
            "a request read before the pass ended was not answered: {answer:?}"
        );
        drop(validator);
        drain.join().expect("drain thread");
    }

    #[test]
    fn pass_end_preserves_queued_answers_past_the_io_deadline() {
        // The event log stays blocked past the pass-end I/O deadline:
        // the 16 handlers are still busy (no peer holds them) and the 17th
        // request still waits for a slot. Neither is cut; all are answered.
        let blocked = BlockedEventLog::new("slot-wait-grace");
        let validator = ServedValidator::start_with(
            "slot-wait-grace",
            TRANSPORT_REQUESTS_PER_ADDRESS + 1,
            15_000,
            Some(blocked.path.clone()),
            None,
            None,
        );
        // Declared after the service: dropped first, so a failed check before
        // the drain unblocks the handlers instead of hanging in `Drop`.
        let mut event_log = blocked;
        event_log.fill();
        let mut busy = Vec::with_capacity(TRANSPORT_REQUESTS_PER_ADDRESS);
        for peer in 0..TRANSPORT_REQUESTS_PER_ADDRESS {
            let mut stream = TcpStream::connect(&validator.address).expect("connect busy peer");
            validator
                .exchange(&mut stream, Duration::from_secs(10))
                .unwrap_or_else(|error| panic!("busy peer {peer} was not served: {error}"));
            busy.push(stream);
        }
        let mut waiting = TcpStream::connect(&validator.address).expect("connect 17th peer");
        write_request(&mut waiting, &validator.health_request());
        thread::sleep(Duration::from_millis(
            TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS + 1_000,
        ));
        let drain = event_log.drain();
        waiting
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let answer = read_transport_line(&waiting, "answer after the stall window");
        assert!(
            answer
                .as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)),
            "a request waiting for a slot past the stall window was not answered: {answer:?}"
        );
        drop(validator);
        drain.join().expect("drain thread");
    }

    #[test]
    fn pass_end_answers_a_first_request_that_arrives_after_a_poll() {
        // One accept per pass, the CLI default: the pass ends right after the
        // accept. A peer whose first request comes 700 ms later (far, signing
        // before the write, a busy scheduler) is answered, not cut before its
        // first byte.
        let validator = ServedValidator::start_with_budget("late-first", 1, 15_000);
        let request = validator.health_request();
        let mut stream = TcpStream::connect(&validator.address).expect("connect peer");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        thread::sleep(Duration::from_millis(700));
        write_request(&mut stream, &request);
        let line = read_transport_line(&stream, "late first answer");
        assert!(
            line.as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)),
            "a first request 700 ms after the final accept was not answered: {line:?}"
        );
    }

    #[test]
    fn pass_end_reads_a_large_request_that_keeps_moving() {
        // About 1 MiB in 64 KiB pieces every 100 ms; the second accept ends
        // the pass after the third piece. The read goes on while bytes move.
        let validator = ServedValidator::start_with_budget("moving-frame", 2, 15_000);
        let request = validator.health_request();
        let padded = format!("{{{}{}\n", " ".repeat(1 << 20), &request[1..]);
        let mut stream = TcpStream::connect(&validator.address).expect("connect peer");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut second = None;
        for (index, piece) in padded.as_bytes().chunks(64 << 10).enumerate() {
            if stream.write_all(piece).is_err() {
                break;
            }
            if index == 2 {
                second = Some(TcpStream::connect(&validator.address).expect("connect second peer"));
            }
            thread::sleep(Duration::from_millis(100));
        }
        let line = read_transport_line(&stream, "answer to a large request");
        assert!(
            line.as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)),
            "a request still moving at the pass end was not answered: {:?}",
            line.map(|line| line.chars().take(300).collect::<String>())
        );
        drop(second);
    }

    #[test]
    fn pass_end_lets_a_slow_reader_take_its_whole_answer() {
        // A 4 KiB send buffer and the smallest receive buffer: one answer
        // (about 11 KB) fills both. The pass ends, then the peer reads 256
        // bytes every 50 ms, so its window opens about every 250 ms, well
        // inside the 1 s write-progress window.
        let mut validator =
            ServedValidator::start_with("slow-reader", 2, 15_000, None, None, Some(4_096));
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("peer socket");
        socket.set_recv_buffer_size(1).expect("receive buffer");
        let address: std::net::SocketAddr = validator.address.parse().expect("address");
        socket.connect(&address.into()).expect("connect peer");
        let mut slow: TcpStream = socket.into();
        write_request(&mut slow, &validator.health_request());
        thread::sleep(Duration::from_millis(100));
        // The second peer ends the pass and is answered, so its connection
        // closes at once: only a blocked answer write keeps the pass open.
        let mut second = TcpStream::connect(&validator.address).expect("connect second peer");
        validator
            .exchange(&mut second, Duration::from_secs(5))
            .expect("second peer answered");
        let serve = validator.serve.take().expect("service thread");
        thread::sleep(Duration::from_millis(100));
        assert!(
            !serve.is_finished(),
            "the answer write did not block: the buffers are too large for this test"
        );
        slow.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut received = Vec::new();
        let mut chunk = [0u8; 256];
        let started = Instant::now();
        while !received.ends_with(b"\n") {
            match std::io::Read::read(&mut slow, &mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(count) => received.extend_from_slice(&chunk[..count]),
            }
            thread::sleep(Duration::from_millis(50));
        }
        let line = String::from_utf8_lossy(&received).into_owned();
        assert!(
            line.ends_with('\n')
                && transport_envelope_schema(&line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA),
            "a slowly read answer was cut at the pass end after {} bytes and {:?}",
            received.len(),
            started.elapsed()
        );
        let ended = Instant::now();
        while !serve.is_finished() && ended.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(serve.is_finished(), "the pass did not end after the answer");
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn pass_end_cuts_a_trickling_request_at_the_hard_limit() {
        // A peer sends one byte every 1.5 s, so the 2 s stall rule never cuts
        // it (1.5 s leaves a margin under load), with `--timeout-ms` 30 s as on
        // the example unit. The second accept ends the pass; the pass end must
        // complete within the 10 s hard limit plus a margin.
        let mut validator = ServedValidator::start_with_budget("trickle-pass-end", 2, 30_000);
        let mut trickle = TcpStream::connect(&validator.address).expect("connect peer");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_peer = Arc::clone(&stop);
        let peer = thread::spawn(move || {
            let mut byte = b'{';
            while !stop_peer.load(Ordering::Acquire) {
                if trickle.write_all(&[byte]).is_err() {
                    break;
                }
                byte = b' ';
                thread::sleep(Duration::from_millis(1_500));
            }
        });
        thread::sleep(Duration::from_millis(200));
        let _second = TcpStream::connect(&validator.address).expect("connect second peer");
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(14) {
            thread::sleep(Duration::from_millis(20));
        }
        let elapsed = started.elapsed();
        let ended = serve.is_finished();
        stop.store(true, Ordering::Release);
        peer.join().expect("peer thread");
        assert!(
            ended && elapsed < Duration::from_secs(13),
            "a request arriving one byte every 1.5 s held the pass end for {elapsed:?}"
        );
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn a_request_that_stops_frees_its_place_after_the_idle_window() {
        // Outside a pass end, connections that send one byte and stop fill
        // the open-connection cap. With `--timeout-ms` 30 s each is closed
        // after the 10 s idle window, and a new connection is served again.
        raise_open_file_limit();
        let validator = ServedValidator::start("one-byte", 30_000);
        let request = validator.health_request();
        let mut stopped = Vec::with_capacity(TRANSPORT_CONNECTIONS_PER_ADDRESS + 8);
        for _ in 0..TRANSPORT_CONNECTIONS_PER_ADDRESS {
            let mut stream = TcpStream::connect(&validator.address).expect("connect peer");
            stream.write_all(b"{").expect("first byte");
            stopped.push(stream);
        }
        let mut full = false;
        let started = Instant::now();
        while !full && started.elapsed() < Duration::from_secs(5) {
            let mut extra = TcpStream::connect(&validator.address).expect("connect one more");
            extra
                .set_read_timeout(Some(Duration::from_millis(500)))
                .expect("read timeout");
            match read_transport_line(&extra, "refusal") {
                Ok(line) if line.contains("connections open") => full = true,
                _ => {
                    let _ = extra.write_all(b"{");
                    stopped.push(extra);
                }
            }
        }
        assert!(full, "the one-byte connections did not fill the cap");
        let started = Instant::now();
        let answer = loop {
            let answer = TcpStream::connect(&validator.address)
                .map_err(|error| error.to_string())
                .and_then(|mut stream| {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .map_err(|error| error.to_string())?;
                    stream
                        .write_all(request.as_bytes())
                        .and_then(|_| stream.write_all(b"\n"))
                        .map_err(|error| error.to_string())?;
                    read_transport_line(&stream, "answer after the idle window")
                });
            let served = answer.as_deref().is_ok_and(|line| {
                transport_envelope_schema(line).as_deref() == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA)
            });
            if served || started.elapsed() > Duration::from_secs(20) {
                break answer;
            }
            thread::sleep(Duration::from_millis(250));
        };
        let elapsed = started.elapsed();
        assert!(
            answer
                .as_deref()
                .is_ok_and(|line| transport_envelope_schema(line).as_deref()
                    == Ok(TRANSPORT_HEALTH_RESPONSE_SCHEMA))
                && elapsed < Duration::from_secs(20),
            "connections that sent one byte still held the cap after {elapsed:?}: {:?}",
            answer.map(|line| line.chars().take(160).collect::<String>())
        );
        // Any worker can free the first place. Check each original peer
        // for EOF within the same overall deadline, in any completion order.
        for stream in stopped.iter_mut().take(TRANSPORT_CONNECTIONS_PER_ADDRESS) {
            let remaining = Duration::from_secs(20)
                .checked_sub(started.elapsed())
                .expect("idle connections must close within the deadline");
            stream
                .set_read_timeout(Some(remaining))
                .expect("read timeout");
            match stream.read(&mut [0]) {
                Ok(0) => {}
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
                result => panic!("expected a closed connection, got {result:?}"),
            }
        }
    }

    #[test]
    fn pass_end_cuts_a_slow_reader_at_the_hard_limit() {
        // The peer reads 64 bytes every 100 ms, so its answer (about 11 KB)
        // keeps moving for about 17 s; the pass end still ends near the 10 s
        // hard limit, with `--timeout-ms` 30 s as on the example unit.
        let mut validator =
            ServedValidator::start_with("hard-limit", 2, 30_000, None, None, Some(4_096));
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("peer socket");
        socket.set_recv_buffer_size(1).expect("receive buffer");
        let address: std::net::SocketAddr = validator.address.parse().expect("address");
        socket.connect(&address.into()).expect("connect peer");
        let mut slow: TcpStream = socket.into();
        write_request(&mut slow, &validator.health_request());
        thread::sleep(Duration::from_millis(500));
        let _second = TcpStream::connect(&validator.address).expect("connect second peer");
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        slow.set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        let mut chunk = [0u8; 64];
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(15) {
            if matches!(std::io::Read::read(&mut slow, &mut chunk), Ok(0) | Err(_)) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        while !serve.is_finished() && started.elapsed() < Duration::from_secs(15) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            serve.is_finished() && started.elapsed() < Duration::from_secs(13),
            "a slow reader held the pass end past its hard limit: {:?}",
            started.elapsed()
        );
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn pass_end_cuts_an_answer_the_peer_does_not_read() {
        // Small send and receive buffers stand for a catch-up window larger
        // than the units' buffers: the peer sends requests and never reads,
        // so one answer write blocks. Two accepts end the pass. Before, the
        // pass waited for that write up to `--timeout-ms` (15 s here, 15 min
        // on the generated units).
        let mut validator =
            ServedValidator::start_with("unread-answer", 2, 15_000, None, None, Some(4_096));
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("peer socket");
        socket.set_recv_buffer_size(4_096).expect("receive buffer");
        let address: std::net::SocketAddr = validator.address.parse().expect("address");
        socket.connect(&address.into()).expect("connect peer");
        let mut unread: TcpStream = socket.into();
        unread
            .set_write_timeout(Some(Duration::from_secs(1)))
            .expect("write timeout");
        // One request at a time, so that each is read alone.
        for _ in 0..12 {
            if unread
                .write_all(validator.health_request().as_bytes())
                .and_then(|_| unread.write_all(b"\n"))
                .is_err()
            {
                break;
            }
            thread::sleep(Duration::from_millis(150));
        }
        let _second = TcpStream::connect(&validator.address).expect("connect second peer");
        let serve = validator.serve.take().expect("service thread");
        let started = Instant::now();
        let bound = Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_STALL_MS + 2_000);
        while !serve.is_finished() && started.elapsed() < bound {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            serve.is_finished(),
            "the pass end still waits for an answer the peer does not read after {:?}",
            started.elapsed()
        );
        serve
            .join()
            .expect("service thread")
            .expect("the pass ends without an error");
    }

    #[test]
    fn one_deadline_bounds_the_whole_write_of_an_answer() {
        // The peer reads 1 KiB every 50 ms, so no write call waits 1 s; the
        // answer still ends at its 1 s deadline.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let peer = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (server_side, _) = listener.accept().expect("accept");
        let reader = thread::spawn(move || {
            use std::io::Read;
            let mut peer = peer;
            let mut chunk = [0u8; 1_024];
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(8) {
                if matches!(peer.read(&mut chunk), Ok(0) | Err(_)) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let mut writer = TransportValidatorAnswerWriter {
            stream: &server_side,
            timeout: Duration::from_secs(1),
            pass_ending: &std::sync::OnceLock::new(),
            started: None,
            failed: None,
        };
        let started = Instant::now();
        let written = writer.write_all(&vec![b'x'; 64 << 20]);
        let elapsed = started.elapsed();
        drop(server_side);
        reader.join().expect("reader thread");
        assert!(
            written.is_err() && elapsed < Duration::from_millis(2_500),
            "an answer read slowly was not cut at its deadline: {written:?} after {elapsed:?}"
        );
    }

    #[test]
    fn open_connection_count_goes_down_after_connections_close() {
        let validator = ServedValidator::start("count-close", 15_000);
        for peer in 0..TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS + 8 {
            let mut stream = TcpStream::connect(&validator.address).expect("connect peer");
            validator
                .exchange(&mut stream, Duration::from_secs(5))
                .unwrap_or_else(|error| panic!("peer {peer} was not served: {error}"));
        }
        // Every connection above has closed: one more is served, not refused
        // as over the cap.
        let started = Instant::now();
        let answer = loop {
            let mut stream = TcpStream::connect(&validator.address).expect("connect last peer");
            let answer = validator.exchange(&mut stream, Duration::from_secs(5));
            if answer.is_ok() || started.elapsed() > Duration::from_secs(5) {
                break answer;
            }
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            answer.is_ok(),
            "a connection after {} closed ones was not served: {answer:?}",
            TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS + 8
        );
    }

    #[test]
    fn open_connection_count_goes_down_after_a_failed_thread() {
        // Every connection thread fails to start. Each refusal must name the
        // thread, never the open-connection cap: the count went back down.
        let validator = ServedValidator::start_with(
            "count-no-thread",
            100_000,
            15_000,
            None,
            Some(usize::MAX / 2),
            None,
        );
        for peer in 0..TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS + 8 {
            let stream = TcpStream::connect(&validator.address).expect("connect peer");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("read timeout");
            let line = read_transport_line(&stream, "refusal")
                .unwrap_or_else(|error| panic!("peer {peer} got no refusal: {error}"));
            assert!(
                line.contains("could not start a thread"),
                "peer {peer} was refused for another reason after failed threads: {line}"
            );
        }
    }

    #[test]
    fn shutdown_refuses_a_request_waiting_for_a_slot_as_connection() {
        // 16 requests hold every slot (their handlers block on the event log)
        // and a 17th, fully read, waits for one when the service shuts down.
        let blocked = BlockedEventLog::new("slot-shutdown");
        let mut validator = ServedValidator::start_with(
            "slot-shutdown",
            100_000,
            15_000,
            Some(blocked.path.clone()),
            None,
            None,
        );
        // Declared after the service: dropped first, so a failed check before
        // the drain unblocks the handlers instead of hanging in `Drop`.
        let mut event_log = blocked;
        event_log.fill();
        let mut busy = Vec::with_capacity(TRANSPORT_REQUESTS_PER_ADDRESS);
        for peer in 0..TRANSPORT_REQUESTS_PER_ADDRESS {
            let mut stream = TcpStream::connect(&validator.address).expect("connect busy peer");
            validator
                .exchange(&mut stream, Duration::from_secs(10))
                .unwrap_or_else(|error| panic!("busy peer {peer} was not served: {error}"));
            busy.push(stream);
        }
        let mut waiting = TcpStream::connect(&validator.address).expect("connect 17th peer");
        write_request(&mut waiting, &validator.health_request());
        thread::sleep(Duration::from_millis(1_000));
        validator.shutdown.store(true, Ordering::Release);
        // The service sees the shutdown before any slot frees.
        thread::sleep(Duration::from_millis(500));
        let drain = event_log.drain();
        let report = validator
            .serve
            .take()
            .expect("service thread")
            .join()
            .expect("service thread")
            .expect("the service stops without an error");
        let logged = String::from_utf8_lossy(&drain.join().expect("drain thread")).into_owned();
        let refusal = "did not take the request";
        assert!(
            report.rejected.iter().any(
                |rejection| rejection.kind == "connection" && rejection.error.contains(refusal)
            ),
            "the waiting request was not recorded as a `connection` refusal: {:?}",
            report.rejected
        );
        assert!(
            logged
                .lines()
                .any(|line| line.contains("\"connection\"") && line.contains(refusal)),
            "the waiting request's `connection` refusal was not logged"
        );
    }
}

/// A `connection` rejection (the peer's service is at its open-connection cap
/// or shutting down) says nothing about the vote: the request is tried again
/// after a pause, and its record class does not carry the connection count.
#[cfg(test)]
mod connection_refusal_vote_tests {
    use super::*;

    fn connection_rejection_line(open_connections: usize) -> String {
        serde_json::json!({
            "schema": "postfiat-transport-validator-serve-rejection-v1",
            "node_id": "validator-3",
            "topology_id": "topology-1",
            "connection_index": 900,
            "kind": "connection",
            "error": format!(
                "transport validator service refused the connection: {open_connections} \
                 connections open, the limit is 256; connect again later"
            ),
            "state": {
                "schema": TRANSPORT_HELLO_SCHEMA,
                "node_id": "validator-3",
                "topology_id": "topology-1",
                "chain_id": "postfiat-local",
                "genesis_hash": "a",
                "protocol_version": 1,
                "state_root": "state",
                "block_height": 6,
                "block_tip_hash": "tip"
            }
        })
        .to_string()
    }

    #[test]
    fn connection_refusal_is_retried_after_a_pause_and_has_a_stable_class() {
        let first = parse_transport_block_vote_response(&connection_rejection_line(256))
            .expect_err("a connection rejection is no vote");
        let second = parse_transport_block_vote_response(&connection_rejection_line(300))
            .expect_err("a connection rejection is no vote");
        for in_phase in [true, false] {
            let retry = vote_attempt_retry(&first, in_phase);
            assert!(
                !retry.final_refusal,
                "a connection refusal ended the vote request (early-quorum phase: {in_phase}): \
                 {retry:?}"
            );
            assert!(
                retry.min_backoff_ms >= 1_000,
                "a connection refusal is retried after {} ms (early-quorum phase: {in_phase})",
                retry.min_backoff_ms
            );
        }
        let class = |error: &str| {
            observe_block_vote_request(
                "validator-3",
                &Err(format!(
                    "transport block vote request to `validator-3` failed after 3 attempts: \
                     attempt 3: {error}"
                )),
                1.0,
            )
            .refusal_class
        };
        assert_eq!(
            class(&first),
            class(&second),
            "the record class changes with the connection count"
        );
        assert!(class(&first).is_some());
        // A vote refusal is still final in an all-votes round.
        let refused = "transport block vote rejected by `validator-3` for `block_vote_request`: \
                       no";
        assert!(vote_attempt_retry(refused, false).final_refusal);
        assert!(!vote_attempt_retry(refused, true).final_refusal);
    }
}

#[cfg(test)]
mod frame_limit_tests {
    use super::*;

    #[cfg(feature = "new-devnet-accounts")]
    mod registrations {
        include!("../../types/test_support/validator_registrations.rs");
    }

    #[test]
    fn standalone_delivery_and_direct_catch_up_use_the_local_genesis_limits() {
        let check = |profile: bool| {
            let dir = std::env::temp_dir().join(format!(
                "postfiat-frame-limit-{}-{profile}",
                std::process::id()
            ));
            let genesis = postfiat_types::Genesis::new("frame-limit");
            #[cfg(feature = "new-devnet-accounts")]
            let genesis = {
                let mut genesis = genesis;
                if profile {
                    genesis.root_account_hash =
                        Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
                    registrations::register(&mut genesis).unwrap();
                }
                genesis
            };
            fs::create_dir_all(&dir).unwrap();
            NodeStore::new(&dir).write_genesis(&genesis).unwrap();
            let topology = NetworkTopology {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                topology_id: "test".into(),
                peers: vec![],
            };
            let payload = "x".repeat(MAX_TRANSPORT_FRAME_BYTES as usize);
            let frame =
                serde_json::json!({"schema": TRANSPORT_BATCH_SCHEMA, "payload_json": &payload})
                    .to_string();
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let address = listener.local_addr().unwrap();
            let sender = thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                writeln!(stream, "{frame}").unwrap();
            });
            let (stream, _) = listener.accept().unwrap();
            let result = with_standalone_transport_request(
                &stream,
                &dir,
                &topology,
                "validator-0",
                "standalone",
                |line, peer, _| {
                    assert!(peer.is_none());
                    let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
                    assert_eq!(parsed["payload_json"].as_str(), Some(payload.as_str()));
                    Ok(())
                },
            );
            sender.join().unwrap();
            if profile {
                result.unwrap();
            } else {
                assert_eq!(result.unwrap_err(), "standalone exceeded 4194304 bytes");
            }

            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let _request = read_transport_line(&stream, "request").unwrap();
                let reply = success_response("blocks", &payload, Vec::new()).unwrap();
                write_rpc_serve_response(
                    &mut stream,
                    reply,
                    transport_frame_limit_for_profile(true),
                );
            });
            let options = RpcCatchUpOptions {
                data_dir: dir.clone(),
                source_host: "127.0.0.1".into(),
                source_rpc_port: address.port(),
                work_dir: dir.clone(),
                max_blocks: 1,
                timeout_ms: 10_000,
                transport_source: None,
            };
            let reply =
                rpc_catch_up_call::<String>(&options, "blocks", serde_json::json!({}), "blocks", None);
            server.join().unwrap();
            if profile {
                assert_eq!(reply.unwrap().len(), MAX_TRANSPORT_FRAME_BYTES as usize);
            } else {
                assert_eq!(
                    reply.unwrap_err(),
                    "rpc catch-up response read exceeded 4194304 bytes"
                );
            }
            fs::remove_dir_all(dir).unwrap();
        };
        check(false);
        #[cfg(feature = "new-devnet-accounts")]
        check(true);
    }
}

#[cfg(test)]
mod schema_read_tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    /// Tracks the peak of bytes live on this thread (allocated minus freed)
    /// while `LIVE` is armed: `(live, peak)`.
    struct CountingAllocator;

    thread_local! {
        static LIVE: Cell<Option<(isize, isize)>> = const { Cell::new(None) };
    }

    fn track(delta: isize) {
        let _ = LIVE.try_with(|count| {
            if let Some((live, peak)) = count.get() {
                // Freeing memory allocated before arming must not push `live`
                // below zero, or a later peak would be hidden.
                let live = live.saturating_add(delta).max(0);
                count.set(Some((live, peak.max(live))));
            }
        });
    }

    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            track(layout.size() as isize);
            // SAFETY: forwarded unchanged to the system allocator.
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            track(-(layout.size() as isize));
            // SAFETY: `ptr` came from `System.alloc` with this layout.
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            track(new_size as isize - layout.size() as isize);
            // SAFETY: forwarded unchanged to the system allocator.
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static COUNTING_ALLOCATOR: CountingAllocator = CountingAllocator;

    /// Peak live bytes allocated by this thread while `run` runs.
    fn allocated_during<T>(run: impl FnOnce() -> T) -> (T, usize) {
        LIVE.with(|count| count.set(Some((0, 0))));
        let value = run();
        let (_, peak) = LIVE.with(|count| count.replace(None)).unwrap_or((0, 0));
        (value, peak.max(0) as usize)
    }

    #[test]
    fn transport_schema_read_skips_large_fields_without_allocating_them() {
        // About 2 MiB of small numbers: a `serde_json::Value` tree of it takes
        // 32 bytes per element, over 30 MiB.
        let numbers = "0,".repeat(1 << 20);
        for line in [
            format!(r#"{{"schema":"kind","payload":[{numbers}0]}}"#),
            format!(
                r#"{{"payload":[{numbers}0],"nested":{{"a":[[1],{{"b":2}}]}},"schema":"kind"}}"#
            ),
            format!(r#"[{numbers}0]"#),
        ] {
            let (schema, bytes) = allocated_during(|| transport_envelope_schema(&line));
            assert!(bytes < 4096, "schema read peaked at {bytes} live bytes");
            if line.starts_with('[') {
                assert_eq!(
                    schema.unwrap_err(),
                    "transport envelope is missing string schema"
                );
            } else {
                assert_eq!(schema.unwrap(), "kind");
            }
        }
        let proposal = format!(
            r#"{{"receipt_ids":[{}""],"block_height":7,"view":1,"batch_kind":"k"}}"#,
            "\"\",".repeat(1 << 20)
        );
        let (fields, bytes) = allocated_during(|| {
            json_top_level_fields(&proposal, ["block_height", "view", "batch_kind"])
        });
        assert!(bytes < 4096, "field read peaked at {bytes} live bytes");
        assert_eq!(
            fields.unwrap(),
            [
                JsonScalar::U64(7),
                JsonScalar::U64(1),
                JsonScalar::Str("k".into())
            ]
        );
    }

    #[test]
    fn transport_schema_read_every_request_kind() {
        #[cfg(not(feature = "new-devnet-accounts"))]
        let hello: Option<&str> = None;
        #[cfg(feature = "new-devnet-accounts")]
        let hello = Some(transport_session::HELLO);
        let kinds = [
            TRANSPORT_BATCH_SCHEMA,
            TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA,
            TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA,
            TRANSPORT_HEALTH_REQUEST_SCHEMA,
            TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA,
            TRANSPORT_LATE_VOTE_RELAY_SCHEMA,
            TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA,
            "postfiat-validator-loop-tx-share-v1",
            "postfiat-validator-loop-timeout-v1",
            "postfiat-transport-validator-serve-rejection-v1",
        ];
        assert!(kinds[7..9]
            .iter()
            .all(|kind| crate::validator_loop::is_validator_loop_schema(kind)));
        for kind in kinds.into_iter().chain(hello) {
            let envelope = serde_json::json!({
                "schema": kind,
                "topology_id": "t",
                "frame": { "message_id": "m", "from": "a", "to": "b", "topic": "x",
                           "payload_hash": "h", "payload_len": 3 },
                "auth": { "schema": "nested-not-read", "signature": [1, 2, 3] },
                "payload_json": "{\"schema\":\"inner\"}",
                "late_votes": [{ "block_height": 1 }],
            });
            // `json!` sorts keys, so `schema` is not first here.
            assert_eq!(
                transport_envelope_schema(&envelope.to_string()).unwrap(),
                kind
            );
            let first =
                format!(r#"{{"schema":"{kind}","frame":{{"topic":"x"}},"n":[1.5,-2,null,true]}}"#);
            assert_eq!(transport_envelope_schema(&first).unwrap(), kind);
        }
        let escaped = r#"{"sch\u0065ma":"a\u002db"}"#;
        assert_eq!(transport_envelope_schema(escaped).unwrap(), "a-b");
        let repeated = r#"{"schema":"first","schema":"last"}"#;
        assert_eq!(transport_envelope_schema(repeated).unwrap(), "last");
    }

    #[test]
    fn transport_schema_read_refusals_keep_their_messages() {
        let missing = "transport envelope is missing string schema";
        for line in [
            r#"{"frame":{"schema":"nested"}}"#,
            r#"{"schema":7}"#,
            r#"{"schema":null}"#,
            r#"{"schema":["kind"]}"#,
            r#"{"schema":{"schema":"kind"}}"#,
            r#""schema""#,
            "7",
            "[]",
        ] {
            assert_eq!(
                transport_envelope_schema(line).unwrap_err(),
                missing,
                "{line}"
            );
        }
        assert_eq!(
            transport_envelope_schema("  ").unwrap_err(),
            "transport envelope was empty"
        );
        assert_eq!(
            transport_envelope_schema(r#"{"schema":" "}"#).unwrap_err(),
            "transport envelope schema is empty"
        );
        let long = format!(r#"{{"schema":"{}"}}"#, "a".repeat(TRANSPORT_KIND_BYTES + 1));
        assert_eq!(
            transport_envelope_schema(&long).unwrap_err(),
            "transport envelope schema exceeds length limit"
        );
        for line in [
            "not json",
            r#"{"schema":"kind""#,
            r#"{"schema":"kind"} trailing"#,
            r#"{"schema":"kind","n":[1,}"#,
            r#"{"schema":"kind","s":"\x"}"#,
        ] {
            let expected = serde_json::from_str::<serde_json::Value>(line).unwrap_err();
            assert_eq!(
                transport_envelope_schema(line).unwrap_err(),
                format!("transport envelope parse failed: {expected}"),
                "{line}"
            );
        }
    }

    /// The `serde_json::Value` read `transport_envelope_schema` used before,
    /// kept as the oracle for the tree-free read.
    fn value_envelope_schema(line: &str) -> Result<String, String> {
        if line.trim().is_empty() {
            return Err("transport envelope was empty".to_string());
        }
        let value = serde_json::from_str::<serde_json::Value>(line)
            .map_err(|error| format!("transport envelope parse failed: {error}"))?;
        let schema = value
            .get("schema")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "transport envelope is missing string schema".to_string())?;
        if schema.trim().is_empty() {
            return Err("transport envelope schema is empty".to_string());
        }
        if schema.len() > TRANSPORT_KIND_BYTES {
            return Err("transport envelope schema exceeds length limit".to_string());
        }
        Ok(schema.to_string())
    }

    fn nested(depth: usize) -> String {
        format!("{}{}", "[".repeat(depth), "]".repeat(depth))
    }

    /// Lines whose skipped parts are valid, invalid, or invalid in ways only a
    /// full value parse sees.
    fn oracle_inputs() -> Vec<String> {
        let mut inputs: Vec<String> = [
            r#"{"schema":"kind","n":[1.5,-2,null,true,{"a":"b"}]}"#,
            r#"{"n":[1.5,-2,null,true],"frame":{"schema":"x"},"schema":"kind"}"#,
            r#"{"sch\u0065ma":"a\u002db"}"#,
            r#"{"schema":"first","schema":"last"}"#,
            r#"{"schema":"kind","s":"\ud800"}"#,
            r#"{"schema":"kind","s":"\udc00x"}"#,
            r#"{"schema":"kind","\ud800":1}"#,
            r#"{"schema":"kind","o":{"\ud800":1}}"#,
            r#"{"schema":"kind","s":"\ud83d\ude00"}"#,
            r#"{"schema":"kind","n":1e400}"#,
            r#"{"schema":"kind","n":[-1e400]}"#,
            r#"{"schema":"kind","n":1e308}"#,
            r#"{"schema":"kind","n":18446744073709551616}"#,
            r#"{"schema":"kind","a":[1,]}"#,
            r#"{"schema":"kind","o":{"a":1,}}"#,
            r#"{"schema":"kind",}"#,
            r#"{"schema":"kind","n":1e}"#,
            r#"{"schema":"kind","n":1e"#,
            "{\"schema\":\"kind\",\"s\":\"a\u{1}b\"}",
            "{\"schema\":\"kind\",\"s\u{1}\":0}",
            r#"{"schema":"kind""#,
            r#"{"schema":"kind","a":[1"#,
            r#"{"schema":"kind","s":"abc"#,
            r#"{"schema":"kind"} trailing"#,
            r#"{"schema":"kind"}{}"#,
            r#"{"schema":"kind","s":"\x"}"#,
            r#"{"schema":7}"#,
            r#"[1,]"#,
            r#""\ud800""#,
            "1e400",
            "not json",
            "",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        for depth in [126, 127, 128, 129] {
            inputs.push(format!(r#"{{"schema":"kind","x":{}}}"#, nested(depth)));
            inputs.push(format!(r#"{{"x":{},"schema":"kind"}}"#, nested(depth)));
            inputs.push(format!(r#"{{"view":{}}}"#, nested(depth)));
            inputs.push(nested(depth));
        }
        inputs
    }

    #[test]
    fn transport_schema_read_matches_value_read_on_every_input() {
        let mismatches: Vec<_> = oracle_inputs()
            .into_iter()
            .filter_map(|line| {
                let (new, old) = (
                    transport_envelope_schema(&line),
                    value_envelope_schema(&line),
                );
                (new != old).then(|| (line.chars().take(60).collect::<String>(), new, old))
            })
            .collect();
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }

    #[test]
    fn transport_schema_read_embedded_json_checks_match_value_read() {
        let mut inputs = oracle_inputs();
        inputs.extend(
            [
                r#""\ud800""#,
                r#"["\ud800"]"#,
                r#"[1,]"#,
                r#"{"a":1,}"#,
                r#"[1e400]"#,
                r#"[1e]"#,
            ]
            .map(str::to_owned),
        );
        inputs.push(nested(127));
        inputs.push(nested(128));
        inputs.push(nested(129));
        let mismatches: Vec<_> = inputs
            .into_iter()
            .filter_map(|text| {
                let strict = serde_json::from_str::<StrictDiscard>(&text)
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                let value = serde_json::from_str::<serde_json::Value>(&text)
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                (strict != value)
                    .then(|| (text.chars().take(60).collect::<String>(), strict, value))
            })
            .collect();
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }

    /// The documented divergence: a literal serde_json marker key as the first
    /// key is an ordinary key for the tree-free read, while `Value` interprets
    /// it. Pins both results.
    #[test]
    fn transport_schema_read_marker_key_divergence_is_pinned() {
        let number = r#"{"$serde_json::private::RawValue":5}"#;
        let string = r#"{"$serde_json::private::RawValue":"{\"schema\":\"x\"}"}"#;
        let missing = Err("transport envelope is missing string schema".to_string());
        assert_eq!(transport_envelope_schema(number), missing);
        assert_eq!(transport_envelope_schema(string), missing);
        assert_eq!(
            value_envelope_schema(number),
            Err(
                "transport envelope parse failed: invalid type: integer `5`, \
                 expected raw value at line 1 column 35"
                    .to_string()
            )
        );
        assert_eq!(value_envelope_schema(string), Ok("x".to_string()));
        // Both are accepted when skipped, where `Value` refuses the first.
        for text in [number, string] {
            assert!(
                serde_json::from_str::<StrictDiscard>(text).is_ok(),
                "{text}"
            );
            assert_eq!(
                json_top_level_fields(text, ["schema"]).unwrap(),
                [JsonScalar::Other]
            );
        }
        // With `arbitrary_precision` (on through `new-devnet-accounts`) the
        // number marker key is interpreted by `Value` too: it refuses a
        // non-number string and reads `"5"` as the number 5.
        #[cfg(feature = "new-devnet-accounts")]
        {
            let top = r#"{"$serde_json::private::Number":"abc"}"#;
            let view = r#"{"view":{"$serde_json::private::Number":"5"}}"#;
            assert_eq!(transport_envelope_schema(top), missing);
            assert_eq!(
                value_envelope_schema(top),
                Err(
                    "transport envelope parse failed: invalid number at line 1 column 1"
                        .to_string()
                )
            );
            assert_eq!(transport_envelope_schema(view), missing);
            assert_eq!(value_envelope_schema(view), missing);
            for text in [top, view] {
                assert!(
                    serde_json::from_str::<StrictDiscard>(text).is_ok(),
                    "{text}"
                );
            }
            assert_eq!(
                json_top_level_fields(top, ["schema"]).unwrap(),
                [JsonScalar::Other]
            );
            assert_eq!(
                json_top_level_fields(view, ["block_height", "view", "batch_kind"]).unwrap(),
                [JsonScalar::Other, JsonScalar::Other, JsonScalar::Other]
            );
            assert_eq!(
                value_proposal_fields(view).unwrap(),
                [JsonScalar::Other, JsonScalar::U64(5), JsonScalar::Other]
            );
        }
    }

    /// The reads `proposal_height_view` and the batch kind check made on a
    /// `serde_json::Value` before the tree-free read.
    fn value_proposal_fields(text: &str) -> Result<[JsonScalar; 3], String> {
        let value =
            serde_json::from_str::<serde_json::Value>(text).map_err(|error| error.to_string())?;
        Ok(["block_height", "view", "batch_kind"].map(|name| {
            let field = value.get(name);
            if let Some(number) = field.and_then(serde_json::Value::as_u64) {
                JsonScalar::U64(number)
            } else if let Some(text) = field.and_then(serde_json::Value::as_str) {
                JsonScalar::Str(text.to_owned())
            } else {
                JsonScalar::Other
            }
        }))
    }

    #[test]
    fn transport_schema_read_wanted_fields_match_value_reads() {
        let mut inputs = oracle_inputs();
        for value in [
            "0",
            "7",
            "1.0",
            "1e2",
            "-0",
            "-1",
            "-9223372036854775808",
            "18446744073709551615",
            "18446744073709551616",
            "1e400",
            r#""7""#,
            r#""""#,
            r#""\u0037""#,
            "null",
            "true",
            "[7]",
            r#"{"block_height":7}"#,
        ] {
            inputs.push(format!(
                r#"{{"block_height":{value},"view":{value},"batch_kind":{value}}}"#
            ));
            inputs.push(format!(r#"{{"x":[{value}],"view":{value}}}"#));
        }
        inputs.extend(
            [
                r#"{"block_height":1,"block_height":2,"view":3,"view":"v","batch_kind":"a","batch_kind":"b"}"#,
                r#"{"batch_kind":"k"}"#,
                r#"{}"#,
                r#"{"p":{"block_height":7,"view":1,"batch_kind":"k"}}"#,
                r#"{"p":[{"block_height":7}],"view":{"view":1},"batch_kind":{"batch_kind":"k"}}"#,
                r#"{"block_height":7,"view":1,"batch_kind":"k","block_height":{}}"#,
                r#"[{"block_height":7}]"#,
                r#""block_height""#,
                "7",
            ]
            .map(str::to_owned),
        );
        let mismatches: Vec<_> = inputs
            .into_iter()
            .filter_map(|text| {
                let new = json_top_level_fields(&text, ["block_height", "view", "batch_kind"])
                    .map_err(|error| error.to_string());
                let old = value_proposal_fields(&text);
                (new != old).then(|| (text.chars().take(80).collect::<String>(), new, old))
            })
            .collect();
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }
}

/// A validator session over rounds: the production dialer pool and set-up, the
/// production listener wait, and a listener that echoes sealed requests.
#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
pub(crate) mod validator_session_fixture {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{SystemTime, UNIX_EPOCH};

    mod registrations {
        include!("../../types/test_support/validator_registrations.rs");
    }

    pub(super) fn session_listener(
        genesis: &postfiat_types::Genesis,
        receiver: &str,
    ) -> (NetworkTopology, TcpListener) {
        let domain = postfiat_network::NetworkDomain {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
        };
        // Keep the reservation below the kernel's ephemeral range.
        const PORTS: std::ops::Range<u16> = 20_000..32_768;
        for base in PORTS {
            let topology =
                postfiat_network::local_topology(domain.clone(), genesis.validator_count, base)
                    .unwrap();
            let port = topology.peer(receiver).unwrap().p2p_port;
            if !PORTS.contains(&port) {
                break;
            }
            if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
                return (topology, listener);
            }
        }
        panic!("no free validator session port");
    }

    /// A common genesis and faucet, with each validator's own vote and link keys.
    pub(crate) fn init_profile_validators(root: &Path, genesis: &mut postfiat_types::Genesis) {
        use postfiat_types::root_accounts;
        genesis.root_account_hash = Some(root_accounts::ChainHash::Sha3_384);
        let (_, members) = registrations::register(genesis).unwrap();
        let genesis_file = root.join("genesis.json");
        fs::write(&genesis_file, serde_json::to_vec(genesis).unwrap()).unwrap();
        let faucet = root.join("faucet-public.json");
        let public = postfiat_crypto_provider::signature::keygen(root_accounts::ROOT)
            .unwrap()
            .public_key;
        fs::write(
            &faucet,
            serde_json::json!({"public_key_hex": bytes_to_hex(&public)}).to_string(),
        )
        .unwrap();
        for (i, (active, _, link)) in members.iter().enumerate() {
            let node_id = format!("validator-{i}");
            let data_dir = root.join(&node_id);
            postfiat_node::init_chain_from_genesis_file(
                postfiat_node::InitFromGenesisFileOptions {
                    data_dir: data_dir.clone(),
                    node_id,
                    genesis_file: genesis_file.clone(),
                },
                postfiat_node::GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
            )
            .unwrap();
            write_key(&data_dir.join(VALIDATOR_KEYS_FILE), i, active);
            write_key(&data_dir.join("validator_link_keys.json"), i, link);
        }
    }

    pub(super) struct Fleet {
        pub(super) dialer: PathBuf,
        pub(super) listener: PathBuf,
        pub(super) topology: NetworkTopology,
        pub(super) address: String,
        pub(super) hellos: Arc<AtomicUsize>,
        pub(super) refusals: Arc<Mutex<Vec<String>>>,
        pub(super) keys: Vec<registrations::ValidatorKeys>,
        /// Production handlers still running.
        pub(super) live: Arc<AtomicUsize>,
    }

    /// `idle_close_ms` stands for `TRANSPORT_VALIDATOR_IDLE_CLOSE_MS`; with
    /// `cut_second_request` the listener reads the second request of its first
    /// session and closes without an answer, as a peer that went away does.
    pub(super) fn fleet(label: &str, idle_close_ms: u64, cut_second_request: bool) -> Fleet {
        fleet_with(
            label,
            idle_close_ms,
            cut_second_request,
            transport_session::HelloMode::V1,
        )
    }

    /// `listener_mode` is the listener's `POSTFIAT_VALIDATOR_SESSION_HELLO`.
    pub(super) fn fleet_with(
        label: &str,
        idle_close_ms: u64,
        cut_second_request: bool,
        listener_mode: transport_session::HelloMode,
    ) -> Fleet {
        fleet_served(
            label,
            idle_close_ms,
            cut_second_request,
            listener_mode,
            None,
        )
    }

    /// With `production`, each accepted connection goes to the production
    /// `handle_transport_validator_connection`, `hellos` counts connections
    /// and a clone of each server-side stream is kept in `production`.
    pub(super) fn fleet_served(
        label: &str,
        idle_close_ms: u64,
        cut_second_request: bool,
        listener_mode: transport_session::HelloMode,
        production: Option<Arc<Mutex<Vec<TcpStream>>>>,
    ) -> Fleet {
        fleet_logged(
            label,
            idle_close_ms,
            cut_second_request,
            listener_mode,
            production,
            None,
        )
    }

    /// As `fleet_served`, with the production listener writing its events to
    /// `events` (for example a file opened read-only, so every write fails).
    pub(super) fn fleet_logged(
        label: &str,
        idle_close_ms: u64,
        cut_second_request: bool,
        listener_mode: transport_session::HelloMode,
        production: Option<Arc<Mutex<Vec<TcpStream>>>>,
        events: Option<std::fs::File>,
    ) -> Fleet {
        fleet_capped(
            label,
            idle_close_ms,
            cut_second_request,
            listener_mode,
            production,
            events,
            None,
        )
    }

    /// As `fleet_logged`; with `cap`, a connection that arrives while `cap`
    /// production handlers run is dropped unserved, as the service refuses a
    /// connection over its per-address limit.
    pub(super) fn fleet_capped(
        label: &str,
        idle_close_ms: u64,
        cut_second_request: bool,
        listener_mode: transport_session::HelloMode,
        production: Option<Arc<Mutex<Vec<TcpStream>>>>,
        events: Option<std::fs::File>,
        cap: Option<usize>,
    ) -> Fleet {
        fleet_served_keeping(
            label,
            idle_close_ms,
            cut_second_request,
            listener_mode,
            production,
            events,
            cap,
            true,
        )
    }

    /// The production handler without a kept clone of each server stream
    /// (`keep` false), so a handler that closes its connection closes it.
    pub(super) fn fleet_production(label: &str, idle_close_ms: u64) -> Fleet {
        fleet_served_keeping(
            label,
            idle_close_ms,
            false,
            transport_session::HelloMode::V1,
            Some(Arc::new(Mutex::new(Vec::new()))),
            None,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn fleet_served_keeping(
        label: &str,
        idle_close_ms: u64,
        cut_second_request: bool,
        listener_mode: transport_session::HelloMode,
        production: Option<Arc<Mutex<Vec<TcpStream>>>>,
        events: Option<std::fs::File>,
        cap: Option<usize>,
        keep: bool,
    ) -> Fleet {
        let events = Arc::new(Mutex::new(events));
        let live = Arc::new(AtomicUsize::new(0));
        let live_served = Arc::clone(&live);
        let root = std::env::temp_dir().join(format!(
            "postfiat-session-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut genesis = postfiat_types::Genesis::new_with_validator_count(label, 2);
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        let (_, members) = registrations::register(&mut genesis).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = |i: usize, port: u16| postfiat_network::PeerInfo {
            node_id: format!("validator-{i}"),
            host: "127.0.0.1".into(),
            p2p_port: port,
            rpc_port: port,
            p2p_address: format!("127.0.0.1:{port}"),
        };
        let topology = NetworkTopology {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            topology_id: label.into(),
            peers: vec![peer(0, 9), peer(1, port)],
        };
        for (i, (active, _, link)) in members.iter().enumerate() {
            let dir = root.join(format!("validator-{i}"));
            fs::create_dir_all(&dir).unwrap();
            NodeStore::new(&dir).write_genesis(&genesis).unwrap();
            NodeStore::new(&dir)
                .write_governance(&postfiat_types::GovernanceState::new(2))
                .unwrap();
            write_key(&dir.join("validator_link_keys.json"), i, link);
            write_key(&dir.join(VALIDATOR_KEYS_FILE), i, active);
        }
        let hellos = Arc::new(AtomicUsize::new(0));
        let refusals = Arc::new(Mutex::new(Vec::new()));
        let served = (
            root.join("validator-1"),
            topology.clone(),
            Arc::clone(&hellos),
            Arc::clone(&refusals),
        );
        thread::spawn(move || {
            for (index, stream) in listener.incoming().enumerate() {
                let (dir, topology, hellos, refusals) = served.clone();
                if let Some(kept) = &production {
                    let stream = stream.unwrap();
                    if cap.is_some_and(|cap| live_served.load(Ordering::SeqCst) >= cap) {
                        continue;
                    }
                    if keep {
                        kept.lock().unwrap().push(stream.try_clone().unwrap());
                    }
                    hellos.fetch_add(1, Ordering::SeqCst);
                    let events = Arc::clone(&events);
                    let live = Arc::clone(&live_served);
                    live.fetch_add(1, Ordering::SeqCst);
                    thread::spawn(move || {
                        serve_production(
                            stream,
                            &dir,
                            &topology,
                            idle_close_ms,
                            events,
                            listener_identity(&topology),
                        );
                        live.fetch_sub(1, Ordering::SeqCst);
                    });
                    continue;
                }
                let cut = cut_second_request && index == 0;
                thread::spawn(move || {
                    serve(
                        stream.unwrap(),
                        &dir,
                        &topology,
                        (&hellos, &refusals, listener_mode),
                        idle_close_ms,
                        cut,
                    )
                });
            }
        });
        Fleet {
            dialer: root.join("validator-0"),
            listener: root.join("validator-1"),
            topology,
            address: format!("127.0.0.1:{port}"),
            hellos,
            refusals,
            keys: members,
            live,
        }
    }

    /// Writes `key` as validator `i`'s only record in a private key file.
    pub(super) fn write_key(
        path: &Path,
        i: usize,
        key: &postfiat_crypto_provider::signature::SignatureKeyPair,
    ) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        serde_json::to_writer(
            file,
            &ValidatorKeyFile {
                validators: vec![ValidatorKeyRecord {
                    node_id: format!("validator-{i}"),
                    algorithm_id: key.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                    private_key_hex: bytes_to_hex(&key.private_key),
                }],
            },
        )
        .unwrap();
    }

    /// Commits `change` to `dir`'s governance journal, effective from block 1.
    pub(super) fn commit_change(dir: &Path, change: postfiat_types::validator_profile::Change) {
        let store = NodeStore::new(dir);
        let mut governance = store.read_governance().unwrap();
        governance
            .validator_changes
            .push(postfiat_types::validator_profile::ValidatorChange {
                nonce: governance.validator_changes.len() as u64 + 1,
                first_effective: 1,
                previous_roster: "00".repeat(48),
                change,
                replacement_proof: None,
                fallback_approval: None,
                governance: vec![],
            });
        store.write_governance(&governance).unwrap();
        let genesis = store.read_genesis().unwrap();
        store
            .write_chain_tip(&postfiat_types::ChainTipState {
                schema: "postfiat-chain-tip-v1".into(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 0,
                block_hash: String::new(),
                state_root: String::new(),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
    }

    fn serve(
        mut stream: TcpStream,
        dir: &Path,
        topology: &NetworkTopology,
        (hellos, refusals, mode): (
            &AtomicUsize,
            &Mutex<Vec<String>>,
            transport_session::HelloMode,
        ),
        idle_close_ms: u64,
        cut_second_request: bool,
    ) {
        let permits = || Arc::new((Mutex::new(1), Condvar::new()));
        let slots = TransportValidatorRequestSlots {
            priority_slots: std::array::from_fn(|_| Arc::new((Mutex::new(2), Condvar::new()))),
            frame_slots: permits(),
            address_slots: permits(),
            address_frame_slots: permits(),
            slots: permits(),
            pass_ending: Arc::new(OnceLock::new()),
            shutting_down: Arc::new(AtomicBool::new(false)),
            idle_close_ms,
            request_timeout_ms: 30_000,
        };
        let mut session: Option<transport_session::Session> = None;
        let mut requests = 0;
        loop {
            if wait_for_transport_validator_request(
                &stream,
                &slots,
                requests == 0,
                session.is_some(),
            )
            .is_err()
            {
                return;
            }
            let Ok(line) =
                read_transport_line_with_limit(&stream, "session test", None, None, 1 << 20)
            else {
                return;
            };
            requests += 1;
            let Some(channel) = session.as_mut() else {
                let (reply, channel) =
                    match transport_session::accept(dir, topology, "validator-1", &line, mode) {
                        Ok(accepted) => accepted,
                        Err(error) => return refusals.lock().unwrap().push(error),
                    };
                hellos.fetch_add(1, Ordering::SeqCst);
                writeln!(stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
                session = Some(channel);
                continue;
            };
            let request = channel.open(&line, 1 << 20).unwrap();
            if cut_second_request && requests == 3 {
                return;
            }
            let answer = channel
                .seal(format!("echo {request}").as_bytes(), 1 << 20)
                .unwrap();
            writeln!(stream, "{answer}").unwrap();
        }
    }

    fn listener_identity(topology: &NetworkTopology) -> StatusReport {
        // The serve loop caches the identity fields at start; the fleet's
        // directories hold no node state, so they are given here.
        serde_json::from_value(serde_json::json!({
            "chain_id": topology.chain_id,
            "genesis_hash": topology.genesis_hash,
            "protocol_version": topology.protocol_version,
            "build_git_revision": "test",
            "build_profile": "test",
            "validator_count": 2,
            "node_id": "validator-1",
            "status": "ready",
            "last_run_unix": 0,
            "state_root": "",
            "block_height": 0,
            "block_tip_hash": "",
            "mempool_pending": 0,
        }))
        .unwrap()
    }

    pub(super) fn serve_one_session(
        listener: TcpListener,
        dir: PathBuf,
        topology: NetworkTopology,
    ) -> thread::JoinHandle<()> {
        let identity = status(NodeOptions {
            data_dir: dir.clone(),
        })
        .unwrap();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            drop(listener);
            postfiat_storage::transactional::with_writer_lease_deadline(
                Duration::from_millis(100),
                || {
                    serve_production(
                        stream,
                        &dir,
                        &topology,
                        30_000,
                        Arc::new(Mutex::new(None)),
                        identity,
                    );
                },
            );
        })
    }

    fn serve_production(
        stream: TcpStream,
        dir: &Path,
        topology: &NetworkTopology,
        idle: u64,
        events: Arc<Mutex<Option<std::fs::File>>>,
        identity: StatusReport,
    ) {
        let permits = || Arc::new((Mutex::new(1), Condvar::new()));
        let slots = TransportValidatorRequestSlots {
            priority_slots: std::array::from_fn(|_| Arc::new((Mutex::new(2), Condvar::new()))),
            frame_slots: permits(),
            address_slots: permits(),
            address_frame_slots: permits(),
            slots: permits(),
            pass_ending: Arc::new(OnceLock::new()),
            shutting_down: Arc::new(AtomicBool::new(false)),
            idle_close_ms: idle,
            request_timeout_ms: 30_000,
        };
        let served = handle_transport_validator_connection(
            stream,
            dir.to_path_buf(),
            dir.join(VALIDATOR_KEYS_FILE),
            dir.join("transport-votes"),
            topology.clone(),
            events,
            Arc::new(Mutex::new(TransportValidatorServeSharedState {
                identity_status: Some(identity),
                ..Default::default()
            })),
            0,
            true,
            &slots,
        );
        if let Err(error) = served {
            eprintln!("session fixture: connection closed: {error}");
        }
    }

    pub(super) fn send(fleet: &Fleet, request: &str) -> Result<String, String> {
        profile_transport_exchange(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            &fleet.address,
            request,
            10_000,
            None,
            1 << 20,
            10_000,
        )
        .map(|reply| reply.0)
    }

    #[test]
    fn a_closed_session_is_replaced_and_the_request_still_succeeds() {
        let fleet = fleet("session-cut", 10_000, true);
        assert_eq!(send(&fleet, "round 1").unwrap(), "echo round 1");
        assert_eq!(send(&fleet, "round 2").unwrap(), "echo round 2");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2);
    }
}

/// Fixes after the read of 288abea27: the production serve path, keepalive
/// on session connections, a changed peer key on a kept session.
#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod validator_session_serve_tests {
    use super::validator_session_fixture::{
        commit_change, fleet, fleet_capped, fleet_logged, fleet_served, fleet_with, send,
        write_key, Fleet,
    };
    use super::*;
    use postfiat_types::validator_profile::Change;
    use transport_session::{HelloMode, TEST_HELLO_MODE};

    /// Opens a session to the fleet's listener the way the dialer pool does.
    fn open_session(fleet: &Fleet) -> TcpStream {
        open_channel(fleet).0
    }

    /// The hello is signed before the connect, as only the exchange runs
    /// while the listener's plain limit counts.
    fn open_channel(fleet: &Fleet) -> (TcpStream, transport_session::Session) {
        let mut opened = None;
        let channel = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            HelloMode::V1,
            |hello| {
                let stream = opened.insert(TcpStream::connect(&fleet.address).unwrap());
                transport_vote_exchange_on_stream(stream, hello, 10_000, None, 96 * 1024)
                    .map(|v| v.0)
                    .map_err(TransportVoteExchangeError::into_message)
            },
        )
        .unwrap();
        (opened.unwrap(), channel)
    }

    /// Polls `done` every 50 ms until it holds or `deadline` has passed.
    fn wait_until(deadline: Duration, mut done: impl FnMut() -> bool) -> bool {
        let started = Instant::now();
        while !done() {
            if started.elapsed() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// Lists the fleet's listener in `SESSION_ECHO` until dropped.
    struct SessionEcho(PathBuf);

    impl SessionEcho {
        fn new(fleet: &Fleet) -> Self {
            let dir = fleet.dialer.with_file_name("validator-1");
            SESSION_ECHO.lock().unwrap().insert(dir.clone());
            Self(dir)
        }
    }

    impl Drop for SessionEcho {
        fn drop(&mut self) {
            SESSION_ECHO
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.0);
        }
    }

    /// Sends one sealed request on the session; the listener, with the test
    /// hook `SESSION_ECHO`, answers it with a sealed echo.
    fn sealed_echo(stream: &mut TcpStream, channel: &mut transport_session::Session) -> String {
        let request = serde_json::json!({
            "schema": "postfiat-transport-block-vote-request-v1",
        })
        .to_string();
        let sealed = channel.seal(request.as_bytes(), 1 << 20).unwrap();
        let (reply, _, _) = transport_vote_exchange_on_stream(
            stream,
            &sealed,
            10_000,
            None,
            transport_session::wire_limit(1 << 20),
        )
        .map_err(TransportVoteExchangeError::into_message)
        .expect("session request answered");
        channel.open(&reply, 1 << 20).unwrap()
    }

    /// The production handler derives `session_open` itself: a session
    /// connection with one sealed request outlives its plain idle limit (5 s
    /// here), while a connection that only connected is closed at it. The
    /// session is checked only after the plain connection has closed and the
    /// plain limit has passed since the session's request.
    #[test]
    fn the_production_handler_keeps_a_session_past_the_idle_limit() {
        const IDLE_MS: u64 = 5_000;
        let kept = Arc::new(Mutex::new(Vec::new()));
        let fleet = fleet_served(
            "serve-idle",
            IDLE_MS,
            false,
            HelloMode::V1,
            Some(Arc::clone(&kept)),
        );
        let _echo = SessionEcho::new(&fleet);
        let (mut session, mut channel) = open_channel(&fleet);
        assert!(sealed_echo(&mut session, &mut channel).starts_with("echo "));
        let answered = Instant::now();
        let plain = TcpStream::connect(&fleet.address).unwrap();
        let accepted = || fleet.hellos.load(Ordering::SeqCst) == 2;
        assert!(
            wait_until(Duration::from_secs(30), accepted),
            "plain connection not accepted"
        );
        // Only the handlers hold the server ends from here on.
        kept.lock().unwrap().clear();
        let plain_closed = || pooled_transport_stream_closed(&plain);
        assert!(
            wait_until(Duration::from_secs(60), plain_closed),
            "plain connection kept"
        );
        let past_limit = Duration::from_millis(IDLE_MS + 1_500);
        thread::sleep(past_limit.saturating_sub(answered.elapsed()));
        assert!(!pooled_transport_stream_closed(&session), "session closed");
        assert!(sealed_echo(&mut session, &mut channel).starts_with("echo "));
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2);
    }

    /// A connection that sent a hello but no request keeps the plain limit
    /// (5 s here): the production handler keeps it open after the reply and
    /// closes it at that limit.
    #[test]
    fn validator_session_hello_without_a_request_closes_at_the_idle_limit() {
        const IDLE_MS: u64 = 5_000;
        let kept = Arc::new(Mutex::new(Vec::new()));
        let fleet = fleet_served(
            "serve-hello-only",
            IDLE_MS,
            false,
            HelloMode::V1,
            Some(Arc::clone(&kept)),
        );
        let hello_only = open_session(&fleet);
        let replied = Instant::now();
        // Only the handler holds the server end from here on.
        kept.lock().unwrap().clear();
        thread::sleep(Duration::from_millis(IDLE_MS / 2).saturating_sub(replied.elapsed()));
        assert!(
            !pooled_transport_stream_closed(&hello_only),
            "hello-only connection closed before the idle limit"
        );
        let closed = || pooled_transport_stream_closed(&hello_only);
        assert!(
            wait_until(Duration::from_secs(60), closed),
            "hello-only connection kept past the idle limit"
        );
        let none_live = || fleet.live.load(Ordering::SeqCst) == 0;
        assert!(wait_until(Duration::from_secs(10), none_live));
    }

    /// The cap is a fixture stand-in for the per-address limit of an address
    /// outside the topology (4), not the production accept loop: the handlers
    /// of connections that sent a hello but no request end at the plain limit
    /// (15 s here), so a cap of 4 running handlers frees and a new connection
    /// from the same address gets its session.
    #[test]
    fn validator_session_hello_only_handlers_end_at_the_idle_limit_and_free_a_cap_of_4() {
        let limit = transport_address_limits(0, 2).address_connections;
        assert_eq!(limit, 4);
        let kept = Arc::new(Mutex::new(Vec::new()));
        let fleet = fleet_capped(
            "serve-hello-cap",
            15_000,
            false,
            HelloMode::V1,
            Some(Arc::clone(&kept)),
            None,
            Some(limit),
        );
        let hello_only: Vec<_> = thread::scope(|scope| {
            let opening: Vec<_> = (0..limit)
                .map(|_| scope.spawn(|| open_session(&fleet)))
                .collect();
            opening.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(fleet.live.load(Ordering::SeqCst), limit);
        let over = TcpStream::connect(&fleet.address).unwrap();
        let over_closed = || pooled_transport_stream_closed(&over);
        assert!(
            wait_until(Duration::from_secs(10), over_closed),
            "connection over the cap served"
        );
        kept.lock().unwrap().clear();
        let none_live = || fleet.live.load(Ordering::SeqCst) == 0;
        assert!(
            wait_until(Duration::from_secs(90), none_live),
            "hello-only connections hold the cap past the idle limit"
        );
        assert!(hello_only.iter().all(pooled_transport_stream_closed));
        let _next = open_session(&fleet);
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), limit + 1);
    }

    /// Both ends of a session connection probe a silent peer: the production
    /// listener once it accepts the hello, the dialer pool when it opens it.
    #[test]
    fn session_connections_have_tcp_keepalive() {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let served = fleet_served(
            "serve-keepalive",
            10_000,
            false,
            HelloMode::V1,
            Some(Arc::clone(&kept)),
        );
        let _session = open_session(&served);
        thread::sleep(Duration::from_millis(200));
        let server = kept.lock().unwrap();
        assert!(socket2::SockRef::from(&server[0]).keepalive().unwrap());
        let fleet = fleet("dial-keepalive", 10_000, false);
        assert_eq!(send(&fleet, "round").unwrap(), "echo round");
        let pool = validator_session_pool().lock().unwrap();
        let (_, link) = pool
            .iter()
            .find(|(id, _)| id.0 == fleet.dialer)
            .expect("pooled session");
        assert!(socket2::SockRef::from(&link.stream).keepalive().unwrap());
    }

    /// The listener's vote key rotates while the dialer keeps a session: the
    /// next request goes once more on a fresh v2 session and succeeds.
    #[test]
    fn a_changed_peer_key_reopens_the_session_and_the_request_succeeds() {
        let fleet = fleet_with("serve-rekey", 10_000, false, HelloMode::V2Only);
        TEST_HELLO_MODE.with(|m| m.set(Some(HelloMode::V2)));
        assert_eq!(send(&fleet, "before").unwrap(), "echo before");
        let next =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .unwrap();
        for dir in [&fleet.dialer, &fleet.listener] {
            commit_change(
                dir,
                Change::Rotate {
                    validator_id: "validator-1".into(),
                    new_vote_key: bytes_to_hex(&next.public_key),
                },
            );
        }
        write_key(&fleet.listener.join(VALIDATOR_KEYS_FILE), 1, &next);
        assert_eq!(send(&fleet, "after").unwrap(), "echo after");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2);
        assert!(fleet.refusals.lock().unwrap().is_empty());
    }

    /// A file the service cannot write to: every event write fails.
    fn unwritable_event_log(label: &str) -> std::fs::File {
        let path = std::env::temp_dir().join(format!(
            "postfiat-session-log-{label}-{}.jsonl",
            std::process::id()
        ));
        fs::write(&path, b"").unwrap();
        std::fs::File::open(path).unwrap()
    }

    /// The production listener answers the hello and then cannot write its
    /// event log: the session stays open and the next request on that
    /// connection is answered, sealed, without a second hello. The request is
    /// refused (the test hook `REQUEST_ERRORS`), as the fleet's directories
    /// hold no chain to vote on; a refusal ends the connection by design.
    #[test]
    fn validator_session_listener_keeps_the_session_when_its_event_log_fails() {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let fleet = fleet_logged(
            "serve-log-fails",
            10_000,
            false,
            HelloMode::V1,
            Some(Arc::clone(&kept)),
            Some(unwritable_event_log("serve")),
        );
        let mut stream = TcpStream::connect(&fleet.address).unwrap();
        let mut channel = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            HelloMode::V1,
            |hello| {
                transport_vote_exchange_on_stream(&mut stream, hello, 10_000, None, 96 * 1024)
                    .map(|v| v.0)
                    .map_err(TransportVoteExchangeError::into_message)
            },
        )
        .unwrap();
        thread::sleep(Duration::from_millis(300));
        // Only the handler holds the server end from here on.
        kept.lock().unwrap().clear();
        thread::sleep(Duration::from_millis(300));
        assert!(
            !pooled_transport_stream_closed(&stream),
            "listener closed the session after the hello"
        );
        REQUEST_ERRORS
            .lock()
            .unwrap()
            .insert(fleet.dialer.with_file_name("validator-1"), "refused in test");
        let request = serde_json::json!({
            "schema": "postfiat-transport-block-vote-request-v1",
        })
        .to_string();
        let sealed = channel.seal(request.as_bytes(), 1 << 20).unwrap();
        let (reply, _, _) = transport_vote_exchange_on_stream(
            &mut stream,
            &sealed,
            10_000,
            None,
            transport_session::wire_limit(1 << 20),
        )
        .map_err(TransportVoteExchangeError::into_message)
        .expect("session request answered");
        let reply = channel.open(&reply, 1 << 20).unwrap();
        assert!(reply.contains("refused in test"), "{reply}");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
    }

    /// The dialer's session event sink cannot be written: the request on the
    /// new session still succeeds.
    #[test]
    fn validator_session_dialer_request_succeeds_when_its_event_log_fails() {
        let fleet = fleet("dial-log-fails", 10_000, false);
        validator_session_event_sinks().lock().unwrap().insert(
            fleet.dialer.clone(),
            Arc::new(Mutex::new(Some(unwritable_event_log("dial")))),
        );
        assert_eq!(send(&fleet, "round").unwrap(), "echo round");
        assert_eq!(send(&fleet, "again").unwrap(), "echo again");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
    }

    /// The hello is request 1 of a session; it carries requests up to
    /// `TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION` and the next one goes
    /// on a new session. The counter of the pooled link is set near the limit
    /// instead of sending 4,096 requests.
    #[test]
    fn validator_session_request_limit_opens_a_new_session() {
        let fleet = fleet("session-limit", 10_000, false);
        let requests = |set: Option<u64>| {
            let mut pool = validator_session_pool().lock().unwrap();
            let (_, link) = pool
                .iter_mut()
                .find(|(id, _)| id.0 == fleet.dialer)
                .expect("pooled session");
            if let Some(set) = set {
                link.requests = set;
            }
            link.requests
        };
        assert_eq!(send(&fleet, "first").unwrap(), "echo first");
        assert_eq!(requests(None), 2, "hello and one request");
        requests(Some(TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION - 1));
        assert_eq!(send(&fleet, "last").unwrap(), "echo last");
        assert_eq!(
            requests(None),
            TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION
        );
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
        assert_eq!(send(&fleet, "next").unwrap(), "echo next");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2);
        assert_eq!(requests(None), 2, "new session: hello and one request");
    }
}

#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod validator_session_keep_open_tests {
    use super::validator_session_fixture::{fleet, send};
    use super::*;

    /// Rounds spaced beyond the plain-connection idle limit (3 s here for the
    /// 10 s constant; it must still cover the dialer signing its hello after
    /// the connect) share one session.
    #[test]
    fn one_session_carries_rounds_beyond_the_idle_limit() {
        let fleet = fleet("session-rounds", 3_000, false);
        for round in 0..3 {
            assert_eq!(
                send(&fleet, &format!("round {round}")).unwrap(),
                format!("echo round {round}")
            );
            thread::sleep(Duration::from_millis(3_500));
        }
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_session_lifetime_closes_and_reopens_the_session() {
        let fleet = fleet("session-age", 10_000, false);
        let send_aged = |request: &str| {
            profile_transport_exchange_aged(
                &fleet.dialer,
                &fleet.topology,
                "validator-0",
                "validator-1",
                &fleet.address,
                request,
                (10_000, 10_000),
                None,
                1 << 20,
                Duration::from_millis(500),
            )
            .map(|reply| reply.0)
        };
        assert_eq!(send_aged("first").unwrap(), "echo first");
        assert_eq!(send_aged("young").unwrap(), "echo young");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
        thread::sleep(Duration::from_millis(700));
        assert_eq!(send_aged("old").unwrap(), "echo old");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2);
        const {
            assert!(
                TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS < TRANSPORT_VALIDATOR_SESSION_IDLE_CLOSE_MS
            )
        };
    }
}

/// The link key file is parsed once per file identity; every use still runs
/// the permission and registration checks.
#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod link_key_cache_tests {
    use super::validator_session_fixture::fleet;
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;

    /// Every test here uses a cache of its own thread: other tests sign
    /// through the process-wide cache, and the cap test clears its cache.
    fn own_cache() {
        let own: &'static Mutex<transport_protocol::LinkKeyCache> =
            Box::leak(Box::new(Mutex::new(BTreeMap::new())));
        transport_protocol::TEST_LINK_KEY_CACHE.with(|cache| cache.set(Some(own)));
    }

    fn inserts(path: &Path) -> usize {
        transport_protocol::LINK_KEY_CACHE_INSERTS
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    fn reads(path: &Path) -> usize {
        transport_protocol::LINK_KEY_FILE_READS
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    /// Writes `keys` to a new file and renames it over `path` (a new inode).
    fn replace(path: &Path, keys: &ValidatorKeyFile) {
        let fresh = path.with_extension("fresh");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&fresh)
            .unwrap();
        serde_json::to_writer(file, keys).unwrap();
        fs::rename(&fresh, path).unwrap();
    }

    fn frame(topology: &NetworkTopology) -> FramedMessage {
        frame_message(
            &network_domain_from_topology(topology),
            "validator-0",
            Some("validator-1".to_string()),
            TRANSPORT_LATE_VOTE_RELAY_TOPIC,
            b"{}",
        )
        .unwrap()
    }

    #[test]
    fn a_second_use_does_not_read_the_link_key_file_again() {
        own_cache();
        let fleet = fleet("link-cache-hit", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        let first = transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        let second = transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert_eq!(reads(&path), 1);
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_registered_socket_signer_evicts_the_cached_link_key_on_use() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        own_cache();
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let mut genesis = postfiat_types::Genesis::new_with_validator_count("link-cache-socket", 1);
        super::validator_session_fixture::init_profile_validators(root.path(), &mut genesis);
        let dir = root.path().join("validator-0");
        let path = dir.join("validator_link_keys.json");
        let signer = "validator-0";
        transport_protocol::link_signing_key(&path, signer, |_| true).unwrap();
        assert!(transport_protocol::link_key_cached(&path, signer));

        // One describe request registers the signer for this directory only.
        let socket = root.path().join("signer.sock");
        let options = postfiat_node::ValidatorSignerServeOptions {
            state_dir: root.path().join("guard"),
            initialize_state: true,
            chain_id: Some(genesis.chain_id.clone()),
            genesis_hash: Some(postfiat_execution::genesis_hash(&genesis)),
            min_height: None,
            import_owned_locks: None,
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: dir.join(VALIDATOR_KEYS_FILE),
            proposal_key_file: None,
            socket: socket.clone(),
            allowed_peer_uids: vec![fs::metadata(root.path()).unwrap().uid()],
            socket_group: None,
            deadline_ms: 5_000,
            max_connections: Some(1),
        };
        let (ready, started) = std::sync::mpsc::channel();
        let link = path.clone();
        let server = thread::spawn(move || {
            postfiat_node::validator_signer_serve_with_link(options, Some(&link), |_| {
                ready.send(()).unwrap();
            })
            .unwrap();
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let registration = postfiat_node::register_validator_signer_socket(
            &socket,
            &dir,
            signer,
            Duration::from_secs(5),
            Duration::ZERO,
        )
        .unwrap();
        server.join().unwrap();
        let error = transport_protocol::link_signing_key(&path, signer, |_| true)
            .err()
            .expect("socket mode must refuse the file");
        assert!(
            error.contains("validator_signer_file_refused_in_socket_mode"),
            "{error}"
        );
        assert!(!transport_protocol::link_key_cached(&path, signer));
        drop(registration);
    }

    #[test]
    fn a_replaced_link_key_file_is_read_again() {
        own_cache();
        let fleet = fleet("link-cache-replaced", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        let keys: ValidatorKeyFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        replace(&path, &keys);
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert_eq!(reads(&path), 2);
    }

    #[test]
    fn a_link_key_that_no_longer_matches_the_registration_is_refused() {
        own_cache();
        let fleet = fleet("link-cache-unregistered", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        // Warm the cache with the registered key, then swap in another one.
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        let other = postfiat_crypto_provider::signature::keygen(
            postfiat_types::validator_profile::EMERGENCY,
        )
        .unwrap();
        replace(
            &path,
            &ValidatorKeyFile {
                validators: vec![ValidatorKeyRecord {
                    node_id: "validator-0".into(),
                    algorithm_id: other.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&other.public_key),
                    private_key_hex: bytes_to_hex(&other.private_key),
                }],
            },
        );
        let error = sign_transport_envelope_auth(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            &frame(&fleet.topology),
        )
        .unwrap_err();
        assert_eq!(error, "link key differs from genesis registration");
        // A file that loses its private mode is refused before any cache use.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let error = sign_transport_envelope_auth(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            &frame(&fleet.topology),
        )
        .unwrap_err();
        assert!(error.contains("expected 600"), "{error}");
    }

    fn cached(path: &Path) -> bool {
        transport_protocol::link_key_cached(path, "validator-0")
    }

    #[test]
    fn an_unregistered_link_key_is_not_cached() {
        own_cache();
        let fleet = fleet("link-cache-refused", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        let refused = transport_protocol::link_signing_key(&path, "validator-0", |_| false);
        assert!(refused.is_err());
        assert_eq!(inserts(&path), 0, "a refused key was put into the cache");
        assert!(!cached(&path));
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert_eq!(reads(&path), 2);
        assert!(cached(&path));
    }

    #[test]
    fn a_link_key_file_that_loses_its_mode_or_record_is_evicted() {
        own_cache();
        use std::os::unix::fs::PermissionsExt;
        let fleet = fleet("link-cache-evicted", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert!(cached(&path));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let error = transport_protocol::link_signing_key(&path, "validator-0", |_| true)
            .err()
            .unwrap();
        assert!(error.contains("expected 600"), "{error}");
        assert!(!cached(&path));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert!(cached(&path));
        replace(&path, &ValidatorKeyFile { validators: vec![] });
        assert!(transport_protocol::link_signing_key(&path, "validator-0", |_| true).is_err());
        assert!(!cached(&path));
    }

    #[test]
    fn a_private_key_that_does_not_import_fails_and_is_evicted() {
        own_cache();
        let fleet = fleet("link-cache-bad-private", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert!(cached(&path));
        let mut keys: ValidatorKeyFile =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let record = keys
            .validators
            .iter_mut()
            .find(|record| record.node_id == "validator-0")
            .unwrap();
        record.private_key_hex = "00".repeat(8);
        replace(&path, &keys);
        let error = transport_protocol::link_signing_key(&path, "validator-0", |_| true)
            .err()
            .unwrap();
        assert!(error.contains("private key bytes"), "{error}");
        assert!(!cached(&path), "the older key stayed in memory");
    }

    #[test]
    fn a_rewrite_that_keeps_the_mtime_is_read_again() {
        own_cache();
        let fleet = fleet("link-cache-same-mtime", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        let bytes = fs::read(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        // Same inode, size and modification time; only the change time moves.
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        std::io::Write::write_all(&mut &file, &bytes).unwrap();
        file.set_modified(modified).unwrap();
        drop(file);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        assert_eq!(reads(&path), 2);
    }

    #[test]
    fn the_cache_is_cleared_when_it_would_hold_a_ninth_key() {
        own_cache();
        let fleet = fleet("link-cache-cap", 10_000, false);
        let source = fleet.dialer.join("validator_link_keys.json");
        let keys: ValidatorKeyFile = serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();
        let paths = (0..9)
            .map(|i| fleet.dialer.join(format!("link-copy-{i}.json")))
            .collect::<Vec<_>>();
        for path in &paths {
            replace(path, &keys);
            transport_protocol::link_signing_key(path, "validator-0", |_| true).unwrap();
        }
        assert!(!cached(&paths[0]), "the first key outlived a full cache");
        assert!(cached(&paths[8]));
    }

    #[test]
    fn a_link_signature_made_in_the_node_verifies_with_the_provider() {
        own_cache();
        let fleet = fleet("link-cache-verify", 10_000, false);
        let path = fleet.dialer.join("validator_link_keys.json");
        let key = transport_protocol::link_signing_key(&path, "validator-0", |_| true).unwrap();
        let context = postfiat_types::validator_profile::LINK_ENVELOPE_CONTEXT;
        let signature = key.sign(context, b"link envelope").unwrap();
        let scheme = postfiat_types::validator_profile::EMERGENCY;
        let public = hex_to_bytes(&key.public_key_hex).unwrap();
        postfiat_crypto_provider::signature::verify(
            scheme,
            &public,
            context,
            b"link envelope",
            &signature,
        )
        .unwrap();
        assert!(postfiat_crypto_provider::signature::verify(
            scheme,
            &public,
            context,
            b"another envelope",
            &signature
        )
        .is_err());
    }
}

/// A session survives a request that it opened and the handler then refused;
/// a record that fails the session's own checks still closes it.
#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod validator_session_refusal_tests {
    use super::validator_session_fixture::{fleet_production, Fleet};
    use super::*;

    fn refused_request() -> String {
        format!(r#"{{"schema":"{TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA}"}}"#)
    }

    /// The pool's send, with room for debug-build SLH-DSA signing.
    fn send(fleet: &Fleet, request: &str) -> Result<String, String> {
        profile_transport_exchange(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            &fleet.address,
            request,
            120_000,
            None,
            1 << 20,
            120_000,
        )
        .map(|reply| reply.0)
    }

    fn production(label: &str) -> Fleet {
        fleet_production(label, 120_000)
    }

    #[test]
    fn a_refused_request_keeps_the_session_for_the_next_request() {
        let fleet = production("refusal-keeps-session");
        let first = send(&fleet, &refused_request()).unwrap();
        assert!(
            first.contains("postfiat-transport-validator-serve-rejection-v1"),
            "{first}"
        );
        assert!(first.contains("block_vote_request"), "{first}");
        // A server that closed is seen by the pool, which then reconnects.
        let second = send(&fleet, &refused_request()).unwrap();
        assert!(second.contains("block_vote_request"), "{second}");
        assert_eq!(
            fleet.hellos.load(Ordering::SeqCst),
            1,
            "session was reopened"
        );
    }

    #[test]
    fn a_busy_store_refusal_keeps_the_session_for_the_next_request() {
        let fleet = production("refusal-busy-store");
        let receiver = fleet.dialer.parent().unwrap().join("validator-1");
        send(&fleet, &refused_request()).unwrap();
        REQUEST_ERRORS.lock().unwrap().insert(
            receiver,
            "storage_writer_busy: engine restart recovery is pending",
        );
        let busy = send(&fleet, &refused_request()).unwrap();
        assert!(busy.contains("storage_writer_busy"), "{busy}");
        let after = send(&fleet, &refused_request()).unwrap();
        assert!(after.contains("block_vote_request"), "{after}");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1, "session was reopened");
    }

    #[test]
    fn a_held_writer_lease_refuses_a_request_and_keeps_the_session() {
        use super::validator_session_fixture::{
            init_profile_validators, serve_one_session, session_listener,
        };

        let root = tempfile::tempdir().unwrap();
        let mut genesis = postfiat_types::Genesis::new_with_validator_count("lease-busy", 2);
        genesis.ordered_history_v2_activation_height = Some(1);
        init_profile_validators(root.path(), &mut genesis);
        let dialer = root.path().join("validator-0");
        let receiver = root.path().join("validator-1");
        let (topology, listener) = session_listener(&genesis, "validator-1");
        let address = listener.local_addr().unwrap().to_string();
        let server = serve_one_session(listener, receiver.clone(), topology.clone());
        transport_session::TEST_HELLO_MODE
            .with(|mode| mode.set(Some(transport_session::HelloMode::V2)));
        let request = || {
            profile_transport_exchange(
                &dialer,
                &topology,
                "validator-0",
                "validator-1",
                &address,
                &refused_request(),
                10_000,
                None,
                1 << 20,
                10_000,
            )
            .map(|reply| reply.0)
        };
        let before = request().unwrap();
        assert!(before.contains("block_vote_request"), "{before}");

        let store = NodeStore::new(&receiver);
        assert!(store.transactional_store_lease().unwrap().is_some());
        // A separate writer, outside the process-wide shared handle registry.
        let writer = store.open_transactional_store().unwrap();
        let busy = request().unwrap();
        drop(writer);
        assert!(busy.contains("storage_writer_busy"), "{busy}");
        assert!(busy.contains("writer lease deadline exhausted"), "{busy}");

        // The listener dropped after accepting one connection, so a reconnect cannot pass.
        let after = request().expect("peer closed the established session after the busy refusal");
        assert!(after.contains("block_vote_request"), "{after}");
        validator_session_pool()
            .lock()
            .unwrap()
            .retain(|id, _| id.0 != dialer);
        server.join().unwrap();
    }

    /// Opens a session by hand and returns its stream and channel.
    fn open(fleet: &Fleet) -> (TcpStream, transport_session::Session) {
        let mut stream = TcpStream::connect(&fleet.address).unwrap();
        let channel = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            transport_session::HelloMode::V1,
            |hello| {
                transport_vote_exchange_on_stream(&mut stream, hello, 120_000, None, 96 * 1024)
                    .map(|v| v.0)
                    .map_err(TransportVoteExchangeError::into_message)
            },
        )
        .unwrap();
        (stream, channel)
    }

    /// Waits for `done` with a deadline instead of a fixed sleep.
    fn within(done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        done()
    }

    fn closed_within(stream: &TcpStream) -> bool {
        within(|| pooled_transport_stream_closed(stream))
    }

    #[test]
    fn a_store_error_that_is_not_busy_closes_the_session() {
        let fleet = production("refusal-not-busy");
        send(&fleet, &refused_request()).unwrap();
        REQUEST_ERRORS.lock().unwrap().insert(
            fleet.listener.clone(),
            "transport validator service commit recovery failed: injected",
        );
        let refused = send(&fleet, &refused_request()).unwrap();
        assert!(refused.contains("commit recovery failed"), "{refused}");
        let after = send(&fleet, &refused_request()).unwrap();
        assert!(after.contains("block_vote_request"), "{after}");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 2, "session was kept");
    }

    #[test]
    fn refusals_before_the_handler_count_toward_the_request_limit() {
        let fleet = production("refusal-counted");
        // The hello, one refused request and one busy refusal reach it.
        REQUEST_LIMITS
            .lock()
            .unwrap()
            .insert(fleet.listener.clone(), 3);
        send(&fleet, &refused_request()).unwrap();
        REQUEST_ERRORS.lock().unwrap().insert(
            fleet.listener.clone(),
            "storage_writer_busy: engine restart recovery is pending",
        );
        let busy = send(&fleet, &refused_request()).unwrap();
        assert!(busy.contains("storage_writer_busy"), "{busy}");
        let after = send(&fleet, &refused_request()).unwrap();
        assert!(after.contains("block_vote_request"), "{after}");
        assert_eq!(
            fleet.hellos.load(Ordering::SeqCst),
            2,
            "a busy refusal was not counted"
        );
    }

    #[test]
    fn a_refusal_that_cannot_be_written_closes_the_session() {
        let fleet = production("refusal-unwritten");
        let (mut stream, mut channel) = open(&fleet);
        FAILED_REPLIES
            .lock()
            .unwrap()
            .insert(fleet.listener.clone());
        let sealed = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        writeln!(stream, "{sealed}").unwrap();
        assert!(
            within(|| fleet.live.load(Ordering::SeqCst) == 0),
            "the listener kept a session whose answer did not go out"
        );
        drop(stream);
    }

    #[test]
    fn a_handler_answer_beyond_the_limit_closes_the_session() {
        let fleet = production("refusal-oversized-answer");
        let (mut stream, mut channel) = open(&fleet);
        OVERSIZED_ANSWERS
            .lock()
            .unwrap()
            .insert(fleet.listener.clone());
        let sealed = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        writeln!(stream, "{sealed}").unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        // Every frame the listener still sends, up to its close.
        let mut reader = std::io::BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let opened = channel.open(line.trim_end(), 1 << 20).unwrap();
            assert!(!opened.starts_with("stale"), "{opened}");
            line.clear();
        }
        assert!(
            within(|| fleet.live.load(Ordering::SeqCst) == 0),
            "the listener kept a session whose answer was cut short"
        );
    }

    #[test]
    fn a_peer_removed_by_commit_recovery_is_refused_and_its_session_closes() {
        let fleet = production("refusal-removed-peer");
        let (mut stream, mut channel) = open(&fleet);
        let listener = fleet.listener.clone();
        AFTER_RECOVERY.lock().unwrap().insert(
            listener.clone(),
            Box::new(move || {
                super::validator_session_fixture::commit_change(
                    &listener,
                    postfiat_types::validator_profile::Change::Remove {
                        validator_id: "validator-0".into(),
                    },
                )
            }),
        );
        let sealed = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        writeln!(stream, "{sealed}").unwrap();
        let mut line = String::new();
        std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
        let reply = channel.open(line.trim_end(), 1 << 20).unwrap();
        // Refused before the handler, not as a vote request.
        assert!(reply.contains(r#""kind":"connection""#), "{reply}");
        assert!(
            closed_within(&stream),
            "session kept after its peer was removed"
        );
    }

    #[test]
    fn a_record_with_a_skipped_counter_closes_the_session() {
        let fleet = production("refusal-bad-counter");
        let (mut stream, mut channel) = open(&fleet);
        let _skipped = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        let second = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        writeln!(stream, "{second}").unwrap();
        assert!(closed_within(&stream), "session kept after a counter gap");
    }

    #[test]
    fn a_corrupted_record_closes_the_session() {
        let fleet = production("refusal-corrupt");
        let (mut stream, mut channel) = open(&fleet);
        let mut sealed = channel.seal(refused_request().as_bytes(), 1 << 20).unwrap();
        let last = sealed.pop().unwrap();
        sealed.push(if last == 'A' { 'B' } else { 'A' });
        writeln!(stream, "{sealed}").unwrap();
        assert!(
            closed_within(&stream),
            "session kept after a corrupted record"
        );
    }
}

/// The attendance relay inside a validator session: accepted with the
/// session's peer as sender, refused exactly as a one-shot relay is.
#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod attendance_relay_session_tests {
    use super::validator_session_fixture::{fleet_production, Fleet};
    use super::*;

    fn production(label: &str) -> Fleet {
        fleet_production(label, 120_000)
    }

    fn dialer_status(fleet: &Fleet) -> StatusReport {
        serde_json::from_value(serde_json::json!({
            "chain_id": fleet.topology.chain_id,
            "genesis_hash": fleet.topology.genesis_hash,
            "protocol_version": fleet.topology.protocol_version,
            "build_git_revision": "test",
            "build_profile": "test",
            "validator_count": 2,
            "node_id": "validator-0",
            "status": "ready",
            "last_run_unix": 0,
            "state_root": "",
            "block_height": 0,
            "block_tip_hash": "",
            "mempool_pending": 0,
        }))
        .unwrap()
    }

    fn vote(validator: &str, height: u64) -> postfiat_types::LateBlockVote {
        postfiat_types::LateBlockVote {
            block_height: height,
            block_id: "00".repeat(48),
            validator: validator.into(),
            algorithm_id: postfiat_types::validator_profile::ACTIVE
                .algorithm_id()
                .into(),
            signature_hex: "00".repeat(postfiat_types::validator_profile::ACTIVE.signature_len()),
        }
    }

    fn relay(
        fleet: &Fleet,
        votes: &[postfiat_types::LateBlockVote],
        mode: AttendanceRelayMode,
    ) -> String {
        transport_late_vote_relay_exchange(
            &fleet.dialer,
            &fleet.topology,
            &dialer_status(fleet),
            "validator-1",
            votes,
            mode,
        )
        .unwrap()
    }

    /// The refusal reason the receiver wrote, or the ack itself.
    fn outcome(line: &str) -> serde_json::Value {
        let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
        match value.get("error").cloned() {
            Some(error) => error,
            None => {
                value.as_object_mut().unwrap().remove("request_message_id");
                value
            }
        }
    }

    fn pooled(fleet: &Fleet) -> bool {
        validator_session_pool()
            .lock()
            .unwrap()
            .keys()
            .any(|id| id.0 == fleet.dialer)
    }

    /// On the first block validator-0 prepares, but the other three form
    /// both certificates without it. No network timing determines the quorum.
    fn commit_heartbeat(root: &Path, genesis: &postfiat_types::Genesis, height: u64) {
        use postfiat_node::{
            apply_batch, assemble_consensus_v2_commit, certify_and_persist_consensus_v2_votes,
            create_consensus_v2_precommit_vote, create_consensus_v2_prepare_vote,
            create_consensus_v2_proposal_for_block, propose_batch,
            write_consensus_v2_block_certificate_file, ApplyBatchOptions, BatchProposalOptions,
            VerifiedBlockCertificateFile,
        };
        use postfiat_types::ConsensusV2Phase;

        let domain = postfiat_mempool_dag::MempoolBatchDomain {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            root_accounts: true,
            account_verification_units: genesis.account_verification_units,
            fastpay_compact_filings: false,
        };
        let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)
            .unwrap()
            .batch;
        let batch_file = root.join(format!("heartbeat-{height}.json"));
        fs::write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
        let proposer = format!("validator-{height}");
        let dir = root.join(&proposer);
        let keys = dir.join(VALIDATOR_KEYS_FILE);
        let proposal = propose_batch(BatchProposalOptions {
            data_dir: dir.clone(),
            verify_block_log: false,
            batch_kind: Some("transparent".into()),
            batch_file: batch_file.clone(),
            proposal_file: root.join(format!("proposal-{height}.json")),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: Some(keys.clone()),
            validator_id: Some(proposer),
        })
        .unwrap();
        let signed = create_consensus_v2_proposal_for_block(&dir, &proposal, None, &keys).unwrap();
        let certify = |phase, votes| {
            certify_and_persist_consensus_v2_votes(
                &dir,
                signed.round,
                phase,
                Some(signed.block.clone()),
                votes,
            )
            .unwrap()
        };
        let mut prepares = Vec::new();
        let mut voters = Vec::new();
        for index in 0..genesis.validator_count {
            let id = format!("validator-{index}");
            let data = root.join(&id);
            let key = data.join(VALIDATOR_KEYS_FILE);
            let prepare =
                create_consensus_v2_prepare_vote(&data, &signed, None, &key, &id).unwrap();
            if height == 1 && index == 0 {
                continue;
            }
            prepares.push(prepare);
            voters.push((data, key, id));
        }
        let prepare = certify(ConsensusV2Phase::Prepare, prepares);
        let precommits = voters
            .iter()
            .map(|(data, key, id)| {
                create_consensus_v2_precommit_vote(data, &prepare, key, id).unwrap()
            })
            .collect();
        let precommit = certify(ConsensusV2Phase::Precommit, precommits);
        let commit =
            assemble_consensus_v2_commit(&dir, &proposal, signed, None, prepare, precommit)
                .unwrap();
        let certificate =
            VerifiedBlockCertificateFile::from_profile_commit(&dir, &proposal, commit).unwrap();
        let file = root.join(format!("certificate-{height}.json"));
        write_consensus_v2_block_certificate_file(&file, certificate.as_block_certificate_file())
            .unwrap();
        for index in 0..genesis.validator_count {
            apply_batch(ApplyBatchOptions {
                data_dir: root.join(format!("validator-{index}")),
                batch_file: batch_file.clone(),
                certificate_file: Some(file.clone()),
            })
            .unwrap();
        }
    }

    #[test]
    fn a_session_carries_a_late_vote_into_the_next_committed_block() {
        use super::validator_session_fixture::{init_profile_validators, session_listener};
        use postfiat_node::block_clock::{own_attendance_after_apply, read_late_vote_pool};

        let root = tempfile::tempdir().unwrap();
        let mut genesis = postfiat_types::Genesis::new_with_validator_count("session-late-vote", 4);
        genesis.block_clock_activation_height = Some(1);
        genesis.heartbeat_block_activation_height = Some(1);
        init_profile_validators(root.path(), &mut genesis);
        commit_heartbeat(root.path(), &genesis, 1);
        let slow = root.path().join("validator-0");
        let target = "validator-2";
        let receiver = root.path().join(target);
        let vote =
            own_attendance_after_apply(&slow, &slow.join(VALIDATOR_KEYS_FILE), "validator-0", 1)
                .unwrap()
                .expect("validator-0 missed the certificate");
        assert!(read_late_vote_pool(&receiver).unwrap().is_empty());
        let local = status(NodeOptions {
            data_dir: slow.clone(),
        })
        .unwrap();
        let (topology, listener) = session_listener(&genesis, target);
        transport_session::TEST_HELLO_MODE
            .with(|mode| mode.set(Some(transport_session::HelloMode::V2)));
        let server = super::validator_session_fixture::serve_one_session(
            listener,
            receiver.clone(),
            topology.clone(),
        );
        let send = || {
            transport_late_vote_relay_request(
                &slow,
                &topology,
                &local,
                target,
                std::slice::from_ref(&vote),
                AttendanceRelayMode::Session,
            )
            .unwrap()
        };
        let first = send();
        assert_eq!((first.received, first.admitted), (1, 1));
        assert_eq!(send().admitted, 0);
        let (id, session) = validator_session_pool()
            .lock()
            .unwrap()
            .extract_if(|id, _| id.0 == slow)
            .next()
            .expect("pooled relay session");
        assert_eq!(id.5, SessionPurpose::Relay);
        assert_eq!(session.requests, 3, "one hello and both relays");
        drop(session);
        server.join().unwrap();
        assert_eq!(
            read_late_vote_pool(&receiver).unwrap(),
            std::slice::from_ref(&vote)
        );

        commit_heartbeat(root.path(), &genesis, 2);
        let peer = root.path().join("validator-3");
        let blocks = NodeStore::new(&peer).read_blocks().unwrap().blocks;
        assert_eq!(blocks[1].header.late_votes, [vote]);
        postfiat_node::verify_blocks(NodeOptions { data_dir: peer }).unwrap();
    }

    #[test]
    fn a_session_relay_gets_the_answer_a_one_shot_relay_gets() {
        let fleet = production("relay-same-answer");
        for votes in [
            // Another validator's vote: a validator relays only its own.
            vec![vote("validator-1", 1)],
            // Its own vote with a signature that does not verify.
            vec![vote("validator-0", 1)],
        ] {
            let one_shot = relay(&fleet, &votes, AttendanceRelayMode::OneShot);
            let session = relay(&fleet, &votes, AttendanceRelayMode::Session);
            assert_eq!(
                outcome(&session),
                outcome(&one_shot),
                "{session} / {one_shot}"
            );
        }
        assert!(pooled(&fleet), "the session relay used the session pool");
    }

    #[test]
    fn the_one_shot_setting_sends_no_session_request() {
        let fleet = production("relay-one-shot");
        let line = relay(
            &fleet,
            &[vote("validator-0", 1)],
            AttendanceRelayMode::OneShot,
        );
        assert!(!line.is_empty());
        assert!(!pooled(&fleet), "one-shot relay opened a session");
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1, "one connection");
    }

    #[test]
    fn a_session_relay_whose_frame_names_another_sender_is_refused() {
        let fleet = production("relay-other-sender");
        let topology = &fleet.topology;
        let votes = vec![vote("validator-1", 1)];
        let payload = transport_late_vote_relay_payload(&topology.topology_id, &votes).unwrap();
        let frame = frame_message(
            &network_domain_from_topology(topology),
            "validator-1",
            Some("validator-1".to_string()),
            TRANSPORT_LATE_VOTE_RELAY_TOPIC,
            &payload,
        )
        .unwrap();
        let envelope = TransportLateVoteRelayEnvelope {
            schema: TRANSPORT_LATE_VOTE_RELAY_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            frame,
            auth: None,
            late_votes: votes,
        };
        let line = late_vote_relay_on_session(
            &fleet.dialer,
            topology,
            &dialer_status(&fleet),
            "validator-1",
            &serde_json::to_string(&envelope).unwrap(),
        )
        .unwrap();
        assert_eq!(
            outcome(&line),
            "transport late vote relay sender is not the session peer"
        );
    }

    #[test]
    fn a_refused_session_relay_reports_the_refusal() {
        let fleet = production("relay-refused-reason");
        let error = transport_late_vote_relay_request(
            &fleet.dialer,
            &fleet.topology,
            &dialer_status(&fleet),
            "validator-1",
            &[vote("validator-1", 1)],
            AttendanceRelayMode::Session,
        )
        .unwrap_err();
        assert!(
            error.starts_with("late vote relay refused by `validator-1`: ")
                && error.ends_with("a validator relays only its own attendance votes"),
            "{error}"
        );
    }

    #[test]
    fn a_session_relay_has_its_own_session_beside_the_rounds() {
        let fleet = production("relay-own-session");
        let round = || {
            profile_transport_exchange(
                &fleet.dialer,
                &fleet.topology,
                "validator-0",
                "validator-1",
                &fleet.address,
                &format!(r#"{{"schema":"{TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA}"}}"#),
                120_000,
                None,
                1 << 20,
                120_000,
            )
            .unwrap()
        };
        let votes = [vote("validator-0", 1)];
        round();
        relay(&fleet, &votes, AttendanceRelayMode::Session);
        round();
        relay(&fleet, &votes, AttendanceRelayMode::Session);
        assert_eq!(
            fleet.hellos.load(Ordering::SeqCst),
            2,
            "one session for the rounds and one for relays"
        );
        let purposes = validator_session_pool()
            .lock()
            .unwrap()
            .keys()
            .filter(|id| id.0 == fleet.dialer)
            .map(|id| id.5)
            .collect::<Vec<_>>();
        assert!(purposes.contains(&SessionPurpose::Round), "{purposes:?}");
        assert!(purposes.contains(&SessionPurpose::Relay), "{purposes:?}");
    }

    #[test]
    fn a_stalled_peer_holds_at_most_one_session_relay_within_the_deadline() {
        let fleet = production("relay-stalled-peer");
        // Accepts every dial and never answers, holding each connection.
        let stalled = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = stalled.local_addr().unwrap().port();
        let dials = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&dials);
        thread::spawn(move || {
            let mut held = Vec::new();
            for stream in stalled.incoming().flatten() {
                counted.fetch_add(1, Ordering::SeqCst);
                held.push(stream);
            }
        });
        let mut topology = fleet.topology.clone();
        let peer = topology
            .peers
            .iter_mut()
            .find(|peer| peer.node_id == "validator-1")
            .unwrap();
        peer.host = "127.0.0.1".into();
        peer.p2p_port = port;
        let status = dialer_status(&fleet);
        let votes = [vote("validator-0", 1)];
        let bound = Duration::from_millis(LATE_VOTE_RELAY_SESSION_DEADLINE_MS + 3_000);
        let results = thread::scope(|scope| {
            let relays = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let started = Instant::now();
                        let result = transport_late_vote_relay_exchange(
                            &fleet.dialer,
                            &topology,
                            &status,
                            "validator-1",
                            &votes,
                            AttendanceRelayMode::Session,
                        );
                        (result, started.elapsed())
                    })
                })
                .collect::<Vec<_>>();
            relays
                .into_iter()
                .map(|relay| relay.join().unwrap())
                .collect::<Vec<_>>()
        });
        for (result, elapsed) in &results {
            assert!(result.is_err(), "{result:?}");
            assert!(*elapsed < bound, "a relay waited {elapsed:?}");
        }
        let skipped = results
            .iter()
            .filter(|(result, _)| {
                result
                    .as_ref()
                    .is_err_and(|error| error.ends_with("still in flight; skipped"))
            })
            .count();
        assert_eq!(skipped, 3, "{results:?}");
        assert_eq!(dials.load(Ordering::SeqCst), 1, "more than one relay dialled");
    }

    #[test]
    fn a_session_relay_that_carries_auth_is_refused() {
        let fleet = production("relay-with-auth");
        let topology = &fleet.topology;
        let votes = vec![vote("validator-0", 1)];
        let payload = transport_late_vote_relay_payload(&topology.topology_id, &votes).unwrap();
        let frame = frame_message(
            &network_domain_from_topology(topology),
            "validator-0",
            Some("validator-1".to_string()),
            TRANSPORT_LATE_VOTE_RELAY_TOPIC,
            &payload,
        )
        .unwrap();
        let auth =
            sign_transport_envelope_auth(&fleet.dialer, topology, "validator-0", &frame).unwrap();
        let envelope = TransportLateVoteRelayEnvelope {
            schema: TRANSPORT_LATE_VOTE_RELAY_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            frame,
            auth: Some(auth),
            late_votes: votes,
        };
        let line = late_vote_relay_on_session(
            &fleet.dialer,
            topology,
            &dialer_status(&fleet),
            "validator-1",
            &serde_json::to_string(&envelope).unwrap(),
        )
        .unwrap();
        assert_eq!(
            outcome(&line),
            "request differs from authenticated validator session"
        );
    }

    #[test]
    fn validator_start_refuses_session_relay_without_registered_links_or_v2_hello() {
        use super::validator_session_fixture::{init_profile_validators, session_listener};
        use transport_session::{HelloMode, TEST_HELLO_MODE};

        // The relay mode is read once per process. Keep the setting out of
        // other tests, including those starting a one-shot validator.
        const CHILD: &str = "POSTFIAT_TEST_SESSION_RELAY_START";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, "1")
                .env(ATTENDANCE_RELAY_ENV, "session")
                .status()
                .unwrap();
            assert!(result.success());
            return;
        }

        announce_attendance_relay_setting(None).unwrap();
        for (hello, reason) in [
            (HelloMode::V2, "require registered profile links"),
            (HelloMode::V1, transport_session::HELLO_ENV),
        ] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("validator-0");
            if hello == HelloMode::V1 {
                let mut genesis =
                    postfiat_types::Genesis::new_with_validator_count("relay-start", 1);
                init_profile_validators(root.path(), &mut genesis);
            } else {
                postfiat_node::init_consensus_v2(InitConsensusV2Options {
                    data_dir: dir.clone(),
                    chain_id: "relay-start-legacy".into(),
                    node_id: "validator-0".into(),
                    validator_count: 1,
                    activation_height: 1,
                    storage_activation_height: None,
                })
                .unwrap();
            }
            let genesis = NodeStore::new(&dir).read_genesis().unwrap();
            let (topology, listener) = session_listener(&genesis, "validator-0");
            let topology_file = root.path().join("topology.json");
            fs::write(&topology_file, serde_json::to_vec(&topology).unwrap()).unwrap();
            TEST_HELLO_MODE.with(|mode| mode.set(Some(hello)));
            // If either check disappears, stop at the first accept instead of waiting.
            let error = transport_validator_serve_inner(
                dir.clone(),
                topology_file,
                dir.join(VALIDATOR_KEYS_FILE),
                dir.join("votes"),
                Some("127.0.0.1".into()),
                1,
                10_000,
                None,
                true,
                None,
                false,
                &mut Some(listener),
                &std::sync::atomic::AtomicBool::new(true),
            )
            .expect_err("invalid session relay setting must prevent startup");
            assert!(
                error.starts_with(ATTENDANCE_RELAY_ENV) && error.contains(reason),
                "{error}"
            );
        }
    }

    #[test]
    fn the_session_relay_setting_needs_registered_profile_links() {
        let fleet = production("relay-setting-chain");
        transport_session::TEST_HELLO_MODE
            .with(|m| m.set(Some(transport_session::HelloMode::V2)));
        check_attendance_relay_fits_chain(
            AttendanceRelayMode::Session,
            &fleet.listener,
            &fleet.topology,
            "validator-1",
        )
        .unwrap();
        // A chain without a validator profile: no session can open.
        let legacy = fleet.listener.with_file_name("legacy");
        fs::create_dir_all(&legacy).unwrap();
        let genesis = postfiat_types::Genesis::new_with_validator_count("relay-legacy", 2);
        NodeStore::new(&legacy).write_genesis(&genesis).unwrap();
        NodeStore::new(&legacy)
            .write_governance(&postfiat_types::GovernanceState::new(2))
            .unwrap();
        let topology = NetworkTopology {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            ..fleet.topology.clone()
        };
        let error = check_attendance_relay_fits_chain(
            AttendanceRelayMode::Session,
            &legacy,
            &topology,
            "validator-1",
        )
        .unwrap_err();
        assert!(error.starts_with(ATTENDANCE_RELAY_ENV), "{error}");
        check_attendance_relay_fits_chain(
            AttendanceRelayMode::OneShot,
            &legacy,
            &topology,
            "validator-1",
        )
        .unwrap();
    }

    #[test]
    fn the_session_relay_setting_needs_a_v2_hello() {
        use transport_session::HelloMode;
        let error =
            check_attendance_relay_hello(AttendanceRelayMode::Session, HelloMode::V1).unwrap_err();
        assert!(
            error.contains(ATTENDANCE_RELAY_ENV) && error.contains(transport_session::HELLO_ENV),
            "{error}"
        );
        check_attendance_relay_hello(AttendanceRelayMode::Session, HelloMode::V2).unwrap();
        check_attendance_relay_hello(AttendanceRelayMode::Session, HelloMode::V2Only).unwrap();
        check_attendance_relay_hello(AttendanceRelayMode::OneShot, HelloMode::V1).unwrap();
    }

    #[test]
    fn votes_that_reach_no_verification_do_not_use_the_relay_budget() {
        let fleet = production("relay-budget-resend");
        let genesis = NodeStore::new(&fleet.listener).read_genesis().unwrap();
        NodeStore::new(&fleet.listener)
            .write_chain_tip(&postfiat_types::ChainTipState {
                schema: "postfiat-chain-tip-v1".into(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 1,
                block_hash: String::new(),
                state_root: String::new(),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
        // A sender name of its own: the budget is per sender and process.
        let sender = format!("validator-budget-{}", std::process::id());
        let votes = vec![vote(&sender, 1); postfiat_node::block_clock::MAX_LATE_VOTES_PER_RELAY];
        // Ten full relays exceed the minute's budget only if each is charged.
        for _ in 0..10 {
            assert_eq!(
                postfiat_node::block_clock::admit_late_votes_to_pool(
                    &fleet.listener,
                    Some(&sender),
                    &votes
                )
                .unwrap(),
                0
            );
        }
    }

    #[test]
    fn the_attendance_relay_setting_is_one_shot_or_session() {
        use std::env::VarError;
        assert_eq!(
            AttendanceRelayMode::parse(None).unwrap(),
            AttendanceRelayMode::OneShot
        );
        assert_eq!(
            AttendanceRelayMode::parse(Some("one-shot")).unwrap(),
            AttendanceRelayMode::OneShot
        );
        assert_eq!(
            AttendanceRelayMode::parse(Some("session")).unwrap(),
            AttendanceRelayMode::Session
        );
        let error = announce_attendance_relay(Ok("sideways".into())).unwrap_err();
        assert_eq!(
            error,
            "POSTFIAT_VALIDATOR_ATTENDANCE_RELAY must be `one-shot` or `session`, not `sideways`"
        );
        assert!(announce_attendance_relay(Err(VarError::NotUnicode("x".into()))).is_err());
    }
}

#[cfg(all(test, unix, feature = "new-devnet-accounts"))]
mod validator_session_mldsa_tests {
    use super::validator_session_fixture::{commit_change, fleet_with, send, write_key, Fleet};
    use super::*;
    use postfiat_crypto_provider::signature::SignatureKeyPair;
    use postfiat_types::validator_profile::Change;
    use transport_session::{HelloMode, Version, TEST_HELLO_MODE};

    fn dial_as(mode: HelloMode) {
        TEST_HELLO_MODE.with(|m| m.set(Some(mode)));
    }

    /// The hello validator-0's own signer produces under `mode`.
    fn hello(fleet: &Fleet, mode: HelloMode) -> String {
        let mut line = String::new();
        let stopped = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            mode,
            |hello| {
                line = hello.to_owned();
                Err("captured".into())
            },
        );
        assert_eq!(stopped.err().as_deref(), Some("captured"));
        line
    }

    fn accept(fleet: &Fleet, line: &str, mode: HelloMode) -> Result<(), String> {
        transport_session::accept(&fleet.listener, &fleet.topology, "validator-1", line, mode)
            .map(|_| ())
    }

    /// A v2 hello from validator-0 with a valid signature by `key`, presented as `key`.
    fn hello_signed_with(fleet: &Fleet, key: &SignatureKeyPair) -> String {
        forged_hello(fleet, "validator-1", "validator-0", key, key)
    }

    /// A v2 hello from validator-0 to `to` naming `signer` and presenting
    /// `presented`'s public key, signed by `secret`.
    fn forged_hello(
        fleet: &Fleet,
        to: &str,
        signer: &str,
        presented: &SignatureKeyPair,
        secret: &SignatureKeyPair,
    ) -> String {
        transport_session::hello_signed_by(
            &fleet.topology,
            "validator-0",
            to,
            Version::V2,
            |frame| TransportEnvelopeAuth {
                schema: TRANSPORT_AUTH_SCHEMA.into(),
                signer: signer.into(),
                algorithm_id: presented.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&presented.public_key),
                signature_hex: bytes_to_hex(
                    &postfiat_crypto_provider::signature::sign(
                        secret.scheme,
                        &secret.private_key,
                        TRANSPORT_AUTH_CONTEXT,
                        &transport_auth_message(&fleet.topology, frame).unwrap(),
                    )
                    .unwrap(),
                ),
            },
        )
    }

    fn pinned_key(key: &SignatureKeyPair) -> String {
        format!(
            "{}:{}",
            key.scheme.algorithm_id(),
            bytes_to_hex(&key.public_key)
        )
    }

    /// File mode: both validators keep their vote key only in a `--key-file`
    /// outside the data directory, registered with the helper the validator
    /// entry points and commands call.
    #[test]
    fn a_v2_session_signs_with_the_configured_key_file() {
        let fleet = fleet_with("mldsa-key-file", 10_000, false, HelloMode::V2Only);
        let mut guards = Vec::new();
        for dir in [&fleet.dialer, &fleet.listener] {
            let outside = dir.with_extension("vote-keys.json");
            fs::rename(dir.join(VALIDATOR_KEYS_FILE), &outside).unwrap();
            guards.push(register_session_vote_key(dir, &outside).unwrap().unwrap());
        }
        dial_as(HelloMode::V2);
        assert_eq!(send(&fleet, "keyed").unwrap(), "echo keyed");
        assert!(fleet.refusals.lock().unwrap().is_empty());
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
    }

    /// The arguments `command` is started with over `dir` and `key`.
    fn command_args(command: &str, dir: &Path, key: &Path) -> Vec<String> {
        [
            command,
            "--data-dir",
            dir.to_str().unwrap(),
            "--key-file",
            key.to_str().unwrap(),
        ]
        .map(String::from)
        .to_vec()
    }

    /// `transport-block-vote-listen`: registered as the CLI dispatch does, its
    /// connection handler answers the hello with the `--key-file`, kept
    /// outside the data directory.
    #[test]
    fn the_block_vote_listener_answers_with_its_key_file() {
        let fleet = fleet_with("mldsa-vote-listen", 10_000, false, HelloMode::V2);
        let outside = fleet.listener.with_extension("vote-keys.json");
        fs::rename(fleet.listener.join(VALIDATOR_KEYS_FILE), &outside).unwrap();
        let _process = register_command_session_vote_key(&command_args(
            "transport-block-vote-listen",
            &fleet.listener,
            &outside,
        ))
        .unwrap()
        .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let status: StatusReport = serde_json::from_value(serde_json::json!({
            "chain_id": fleet.topology.chain_id,
            "genesis_hash": fleet.topology.genesis_hash,
            "protocol_version": fleet.topology.protocol_version,
            "build_git_revision": "test",
            "build_profile": "test",
            "validator_count": 2,
            "node_id": "validator-1",
            "status": "ready",
            "last_run_unix": 0,
            "state_root": "",
            "block_height": 0,
            "block_tip_hash": "",
            "mempool_pending": 0,
        }))
        .unwrap();
        let (dir, topology, key) = (fleet.listener.clone(), fleet.topology.clone(), outside);
        let served = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = handle_transport_block_vote_connection(
                &mut stream,
                &dir,
                &key,
                &dir.join("votes"),
                &topology,
                &status,
                true,
            );
        });
        let stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let session = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            HelloMode::V2,
            |hello| {
                writeln!(&stream, "{hello}").map_err(|e| e.to_string())?;
                let mut reply = String::new();
                std::io::BufRead::read_line(&mut reader, &mut reply).map_err(|e| e.to_string())?;
                Ok(reply.trim_end().to_owned())
            },
        )
        .unwrap();
        assert_eq!(session.pinned(), pinned_key(&fleet.keys[1].0));
        drop((session, stream, reader));
        served.join().unwrap();
    }

    /// Registrations for one data directory: the same path again is counted
    /// and survives either guard's drop; a different path is refused while
    /// one is live and allowed once all are dropped.
    #[test]
    fn a_key_file_registration_refuses_a_different_path() {
        let fleet = fleet_with("mldsa-overlap", 10_000, false, HelloMode::V2);
        let (first, second) = (
            fleet.dialer.with_extension("first.json"),
            fleet.dialer.with_extension("second.json"),
        );
        let registered =
            || postfiat_node::registered_validator_key_file_for_data_dir(&fleet.dialer);
        let register = |key: &Path| {
            postfiat_node::register_validator_key_file_for_data_dir(&fleet.dialer, key)
        };
        let outer = register(&first).unwrap();
        let inner = register(&first).unwrap();
        let error = register(&second).unwrap_err().to_string();
        assert!(
            error.starts_with("validator_key_file_registration_conflict"),
            "{error}"
        );
        assert_eq!(registered(), Some(first.clone()));
        drop(outer);
        assert_eq!(registered(), Some(first.clone()));
        assert!(register(&second).is_err());
        drop(inner);
        assert_eq!(registered(), None);
        let _second = register(&second).unwrap();
        assert_eq!(registered(), Some(second));
    }

    /// After the command's round has returned, a fresh v2 hello from another
    /// thread still signs with the key the dispatch registered; there is no
    /// default key file in the data directory.
    /// Holds the registration the way main() does and opens the session from
    /// another thread; it does not run main() or a round.
    #[test]
    fn a_hello_after_the_round_signs_with_the_dispatch_key() {
        let fleet = fleet_with("mldsa-after-round", 10_000, false, HelloMode::V2);
        let outside = fleet.dialer.with_extension("vote-keys.json");
        fs::rename(fleet.dialer.join(VALIDATOR_KEYS_FILE), &outside).unwrap();
        let _process = register_command_session_vote_key(&command_args(
            "transport-peer-certified-batch-round",
            &fleet.dialer,
            &outside,
        ))
        .unwrap()
        .unwrap();
        let late = thread::spawn(move || {
            dial_as(HelloMode::V2);
            let answer = send(&fleet, "late");
            (answer, fleet)
        });
        let (answer, fleet) = late.join().unwrap();
        assert_eq!(answer.unwrap(), "echo late");
        assert!(fleet.refusals.lock().unwrap().is_empty());
    }

    #[test]
    fn commands_select_their_configured_vote_key() {
        let (dir, key) = (Path::new("/data"), Path::new("/keys/vote.json"));
        let expected = Some((dir.to_path_buf(), key.to_path_buf()));
        for command in [
            "transport-block-vote-listen",
            "transport-validator-serve",
            "transport-validator-node",
            "transport-peer-certified-batch-round",
            "transport-peer-certified-mempool-round",
            "transport-peer-certified-batch-loop",
            "transport-peer-certified-private-egress-loop",
            "pftl-submit-certified-asset-ops",
            "submit-certified-asset-ops",
            "asset-orchard-swap-live-round",
        ] {
            assert_eq!(
                command_session_vote_key(&command_args(command, dir, key)),
                expected
            );
        }
        let mut run = command_args("run", dir, key);
        assert_eq!(command_session_vote_key(&run), None);
        run.extend(["--mode", "peer-certified"].map(String::from));
        assert_eq!(command_session_vote_key(&run), expected);
        let mut run = command_args("run", dir, key);
        run.extend(["--mode", "peer_certified"].map(String::from));
        assert_eq!(command_session_vote_key(&run), expected);
        let rpc = [
            "rpc-serve",
            "--data-dir",
            "/data",
            "--finality-key-file",
            "/keys/vote.json",
        ]
        .map(String::from);
        assert_eq!(command_session_vote_key(&rpc), expected);
        let mut socket = rpc.to_vec();
        socket.extend(["--finality-signer-socket", "/run/s"].map(String::from));
        assert_eq!(command_session_vote_key(&socket), None);
        assert_eq!(
            command_session_vote_key(&command_args("block-vote", dir, key)),
            None
        );
    }

    /// A symlinked `--key-file` is kept as configured: after the link is
    /// pointed at a new key the hello signs with the new key, as votes do.
    #[test]
    fn a_symlinked_key_file_follows_its_new_target() {
        let fleet = fleet_with("mldsa-symlink", 10_000, false, HelloMode::V2);
        let next =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .unwrap();
        let old = fleet.dialer.with_extension("old.json");
        let new = fleet.dialer.with_extension("new.json");
        let link = fleet.dialer.with_extension("link.json");
        fs::rename(fleet.dialer.join(VALIDATOR_KEYS_FILE), &old).unwrap();
        write_key(&new, 0, &next);
        std::os::unix::fs::symlink(&old, &link).unwrap();
        let _guard = register_session_vote_key(&fleet.dialer, &link)
            .unwrap()
            .unwrap();
        assert_eq!(
            postfiat_node::registered_validator_key_file_for_data_dir(&fleet.dialer),
            Some(link.clone())
        );
        accept(&fleet, &hello(&fleet, HelloMode::V2), HelloMode::V2).unwrap();
        for dir in [&fleet.dialer, &fleet.listener] {
            commit_change(
                dir,
                Change::Rotate {
                    validator_id: "validator-0".into(),
                    new_vote_key: bytes_to_hex(&next.public_key),
                },
            );
        }
        let swap = fleet.dialer.with_extension("swap.json");
        std::os::unix::fs::symlink(&new, &swap).unwrap();
        fs::rename(&swap, &link).unwrap();
        accept(&fleet, &hello(&fleet, HelloMode::V2), HelloMode::V2).unwrap();
    }

    /// The dialer's governance rotates the listener's vote key while the hello
    /// is on the wire: the session pins the key the reply was verified under.
    #[test]
    fn a_session_pins_the_identity_its_handshake_verified() {
        let fleet = fleet_with("mldsa-pin", 10_000, false, HelloMode::V2);
        let next =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .unwrap();
        let session = transport_session::initiate(
            &fleet.dialer,
            &fleet.topology,
            "validator-0",
            "validator-1",
            HelloMode::V2,
            |hello| {
                for dir in [&fleet.dialer, &fleet.listener] {
                    commit_change(
                        dir,
                        Change::Rotate {
                            validator_id: "validator-1".into(),
                            new_vote_key: bytes_to_hex(&next.public_key),
                        },
                    );
                }
                write_key(&fleet.listener.join(VALIDATOR_KEYS_FILE), 1, &next);
                Ok(transport_session::reply_as(
                    Version::V2,
                    &fleet.listener,
                    &fleet.topology,
                    "validator-1",
                    hello,
                ))
            },
        )
        .unwrap();
        assert_eq!(session.pinned(), pinned_key(&next));
        session.check_peer(&fleet.dialer, &fleet.topology).unwrap();
        // The listener pins the key it verified the hello under.
        let (_, accepted) = transport_session::accept(
            &fleet.listener,
            &fleet.topology,
            "validator-1",
            &hello(&fleet, HelloMode::V2),
            HelloMode::V2,
        )
        .unwrap();
        assert_eq!(accepted.pinned(), pinned_key(&fleet.keys[0].0));
    }

    #[test]
    fn a_forged_v2_hello_is_refused() {
        let fleet = fleet_with("mldsa-forged", 10_000, false, HelloMode::V2);
        let (vote, other) = (&fleet.keys[0].0, &fleet.keys[1].0);
        accept(
            &fleet,
            &forged_hello(&fleet, "validator-1", "validator-0", vote, vote),
            HelloMode::V2,
        )
        .unwrap();
        refused(
            accept(
                &fleet,
                &forged_hello(&fleet, "validator-1", "validator-1", vote, vote),
                HelloMode::V2,
            ),
            "invalid validator session authentication",
        );
        refused(
            accept(
                &fleet,
                &forged_hello(&fleet, "validator-1", "validator-0", vote, other),
                HelloMode::V2,
            ),
            "validator session signature mismatch",
        );
        for to in ["validator-0", "validator-2"] {
            refused(
                accept(
                    &fleet,
                    &forged_hello(&fleet, to, "validator-0", vote, vote),
                    HelloMode::V2,
                ),
                "validator session signature mismatch",
            );
        }
    }

    fn refused(result: Result<(), String>, reason: &str) {
        let error = result.unwrap_err();
        assert!(error.contains(reason), "{error}");
    }

    #[test]
    fn a_v2_hello_needs_the_senders_vote_key() {
        let fleet = fleet_with("mldsa-key", 10_000, false, HelloMode::V2);
        let (vote, emergency, link) = &fleet.keys[0];
        accept(&fleet, &hello_signed_with(&fleet, vote), HelloMode::V2).unwrap();
        accept(&fleet, &hello(&fleet, HelloMode::V2), HelloMode::V2).unwrap();
        for wrong in [link, emergency, &fleet.keys[1].0] {
            refused(
                accept(&fleet, &hello_signed_with(&fleet, wrong), HelloMode::V2),
                "validator session vote key mismatch",
            );
        }
    }

    #[test]
    fn a_v2_hello_from_outside_the_members_is_refused_with_a_valid_old_signature() {
        let fleet = fleet_with("mldsa-member", 10_000, false, HelloMode::V2);
        let old = hello_signed_with(&fleet, &fleet.keys[0].0);
        accept(&fleet, &old, HelloMode::V2).unwrap();
        let next =
            postfiat_crypto_provider::signature::keygen(postfiat_types::validator_profile::ACTIVE)
                .unwrap();
        commit_change(
            &fleet.listener,
            Change::Rotate {
                validator_id: "validator-0".into(),
                new_vote_key: bytes_to_hex(&next.public_key),
            },
        );
        refused(
            accept(&fleet, &old, HelloMode::V2),
            "validator session vote key mismatch",
        );
        accept(&fleet, &hello_signed_with(&fleet, &next), HelloMode::V2).unwrap();
        commit_change(
            &fleet.listener,
            Change::Remove {
                validator_id: "validator-0".into(),
            },
        );
        for line in [old, hello_signed_with(&fleet, &next)] {
            refused(
                accept(&fleet, &line, HelloMode::V2),
                "validator session signer is not an epoch member",
            );
        }
    }

    #[test]
    fn reopened_v2_greeting_works_at_legacy_genesis_and_after_empty_journal() {
        let fleet = fleet_with("reopened-v2", 10_000, false, HelloMode::V2Only);
        accept(&fleet, &hello(&fleet, HelloMode::V2), HelloMode::V2Only).unwrap();
        for dir in [&fleet.listener, &fleet.dialer] {
            let store = postfiat_storage::NodeStore::try_new(dir).unwrap();
            assert!(store.read_governance().unwrap().validator_changes.is_empty());
            let g = store.read_genesis().unwrap();
            store.write_chain_tip(&postfiat_types::ChainTipState {
                schema: "postfiat-chain-tip-v1".into(),
                chain_id: g.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&g),
                protocol_version: g.protocol_version,
                height: 16,
                block_hash: "12".repeat(48),
                state_root: "34".repeat(48),
                ordered_batch_count: 16,
                receipt_count: 0,
                history_base_height: 0,
            }).unwrap();
        }
        // initiate and accept open their stores again from disk.
        accept(&fleet, &hello(&fleet, HelloMode::V2), HelloMode::V2Only).unwrap();
    }

    #[test]
    fn hello_settings_follow_the_table() {
        let fleet = fleet_with("mldsa-table", 10_000, false, HelloMode::V1);
        let v1 = hello(&fleet, HelloMode::V1);
        let v2 = hello(&fleet, HelloMode::V2);
        assert!(v1.contains(transport_session::HELLO));
        assert!(v2.contains(transport_session::HELLO_V2));
        for (mode, sends, v1_ok) in [
            (HelloMode::V1, Version::V1, true),
            (HelloMode::V2, Version::V2, true),
            (HelloMode::V2Only, Version::V2, false),
        ] {
            assert_eq!(mode.sends(), sends);
            assert_eq!(accept(&fleet, &v1, mode).is_ok(), v1_ok, "{mode:?}");
            accept(&fleet, &v2, mode).unwrap();
        }
        for (value, mode) in [
            (None, HelloMode::V1),
            (Some("v1"), HelloMode::V1),
            (Some("v2"), HelloMode::V2),
            (Some("v2-only"), HelloMode::V2Only),
        ] {
            assert_eq!(HelloMode::parse(value), Ok(mode));
        }
        for bad in ["", "V2", "v3", "v2only", " v2"] {
            assert!(HelloMode::parse(Some(bad)).is_err(), "{bad:?}");
        }
        // Sessions over the socket: every new binary accepts both forms.
        for listener in [HelloMode::V1, HelloMode::V2, HelloMode::V2Only] {
            for dialer in [HelloMode::V1, HelloMode::V2] {
                let fleet = fleet_with("mldsa-table-run", 10_000, false, listener);
                dial_as(dialer);
                let answer = send(&fleet, "round");
                if listener == HelloMode::V2Only && dialer == HelloMode::V1 {
                    assert!(answer.is_err());
                    let refusals = fleet.refusals.lock().unwrap();
                    assert!(!refusals.is_empty());
                    assert!(refusals
                        .iter()
                        .all(|r| r == "invalid validator session hello"));
                } else {
                    assert_eq!(answer.unwrap(), "echo round", "{listener:?} {dialer:?}");
                }
            }
        }
    }

    #[test]
    fn a_reply_of_the_other_version_is_refused() {
        let fleet = fleet_with("mldsa-reply", 10_000, false, HelloMode::V2);
        for (mode, reply) in [
            (HelloMode::V2, Version::V2),
            (HelloMode::V2, Version::V1),
            (HelloMode::V1, Version::V2),
            (HelloMode::V1, Version::V1),
        ] {
            let result = transport_session::initiate(
                &fleet.dialer,
                &fleet.topology,
                "validator-0",
                "validator-1",
                mode,
                |hello| {
                    Ok(transport_session::reply_as(
                        reply,
                        &fleet.listener,
                        &fleet.topology,
                        "validator-1",
                        hello,
                    ))
                },
            );
            if mode.sends() == reply {
                assert!(result.is_ok(), "{mode:?} {reply:?}");
            } else {
                assert_eq!(
                    result.err().as_deref(),
                    Some("unexpected validator session responder")
                );
            }
        }
    }

    #[test]
    fn an_emergency_epoch_checks_the_emergency_key() {
        let fleet = fleet_with("mldsa-emergency", 10_000, false, HelloMode::V2Only);
        let (vote, emergency, _) = &fleet.keys[0];
        for (i, dir) in [&fleet.dialer, &fleet.listener].into_iter().enumerate() {
            commit_change(
                dir,
                Change::Retire {
                    readiness_digest: "00".repeat(48),
                    cancel_rotation_nonce: None,
                },
            );
            write_key(&dir.join(VALIDATOR_KEYS_FILE), i, &fleet.keys[i].1);
        }
        refused(
            accept(&fleet, &hello_signed_with(&fleet, vote), HelloMode::V2Only),
            "validator session vote key mismatch",
        );
        accept(
            &fleet,
            &hello_signed_with(&fleet, emergency),
            HelloMode::V2Only,
        )
        .unwrap();
        dial_as(HelloMode::V2);
        assert_eq!(send(&fleet, "emergency").unwrap(), "echo emergency");
        assert!(fleet.refusals.lock().unwrap().is_empty());
    }

    /// As `one_session_carries_rounds_beyond_the_idle_limit`, on a v2-only listener.
    #[test]
    fn a_v2_session_carries_rounds_with_one_handshake() {
        let fleet = fleet_with("mldsa-rounds", 3_000, false, HelloMode::V2Only);
        dial_as(HelloMode::V2);
        for round in 0..3 {
            assert_eq!(
                send(&fleet, &format!("round {round}")).unwrap(),
                format!("echo round {round}")
            );
            thread::sleep(Duration::from_millis(3_500));
        }
        assert_eq!(fleet.hellos.load(Ordering::SeqCst), 1);
        assert!(fleet.refusals.lock().unwrap().is_empty());
        // The listener refuses v1, so that one session was v2.
        assert!(accept(&fleet, &hello(&fleet, HelloMode::V1), HelloMode::V2Only).is_err());
    }

    #[test]
    fn the_setting_in_force_is_written_at_start() {
        let log = std::env::temp_dir().join(format!(
            "postfiat-hello-setting-{}.jsonl",
            std::process::id()
        ));
        dial_as(HelloMode::V2Only);
        announce_validator_session_hello(Some(&log)).unwrap();
        let line: serde_json::Value =
            serde_json::from_str(fs::read_to_string(&log).unwrap().trim()).unwrap();
        assert_eq!(line["setting"], "v2-only");
        assert_eq!(line["sends"], transport_session::HELLO_V2);
        assert_eq!(line["accepts_v1"], false);
    }
}

#[cfg(all(test,debug_assertions,target_os="linux",feature="new-devnet-accounts"))]
pub(crate) mod vote_probe {
    use super::*;
    use postfiat_types::ConsensusV2Vote as Vote;
    use std::fs;

    pub(super) fn note(dir: &Path, h: u64, label: &str) {
        if dir.join("probe").exists() {
            use std::io::Write;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("{h}-{label}")))
                .unwrap()
                .write_all(b"x")
                .unwrap();
        }
    }

    thread_local! {
        static DROP_REPLY: std::cell::RefCell<Option<TcpStream>> = const {std::cell::RefCell::new(None)};
    }

    pub(super) fn request(dir: &Path, line: &str, stream: &TcpStream) {
        let envelope: TransportBlockVoteRequestEnvelope = serde_json::from_str(line).unwrap();
        let req = envelope.consensus_v2.unwrap();
        let h = envelope.block_height;
        let flag = dir.join(format!("{h}-{:?}", req.phase));
        note(dir, h, &format!("ask-{:?}", req.phase));
        DROP_REPLY.with(|slot| {
            slot.replace(
                (fs::read_to_string(flag).is_ok_and(|s| s == "drop"))
                    .then(|| stream.try_clone().unwrap()),
            );
        });
    }

    pub(super) fn before_execute(dir:&Path,h:u64)->Result<(),String>{
        let flag=dir.join(format!("{h}-Prepare"));
        match fs::read_to_string(&flag).as_deref(){
            Ok("late-refusal")=>{
                std::thread::sleep(Duration::from_secs(4));
                return Err("test late refusal".into());
            }
            Ok("eleven")=>{
                let first = fs::File::create_new(flag.with_extension("entered")).is_ok();
                std::thread::sleep(Duration::from_secs(11));
                if first {return Err("test first execution failure".into());}
            }
            Ok("execute14")=>std::thread::sleep(Duration::from_secs(14)),
            Ok("execute23")=>std::thread::sleep(Duration::from_secs(23)),
            Ok("fail-first") if fs::File::create_new(flag.with_extension("entered")).is_ok()=>{
                let until=Instant::now()+Duration::from_secs(15);
                while !flag.with_extension("release").exists() && Instant::now()<until {std::thread::sleep(Duration::from_millis(10));}
                return Err("test first execution failure".into());
            }
            _=>{}
        }
        Ok(())
    }

    pub(super) fn before_reply(dir: &Path, reply: &mut TransportBlockVoteResponse) {
        if !dir.join("probe").exists() {
            return;
        }
        let Some(v) = reply.consensus_v2_vote.as_mut() else {
            return;
        };
        let flag = dir.join(format!("{}-{:?}", v.round.height, v.phase));
        let Ok(action) = fs::read_to_string(&flag) else {
            return;
        };
        let first = fs::File::create_new(flag.with_extension("answered")).is_ok();
        let delay = match (action.as_str(), first) {
            ("drop", true) => {
                DROP_REPLY.with(|slot| {
                    slot.take()
                        .unwrap()
                        .shutdown(std::net::Shutdown::Write)
                        .unwrap()
                });
                0
            }
            ("late-prepare", _) => 4,
            ("silent", true) => 22,
            ("omit", _) => 55,
            ("slow", true) => 14,
            ("slow", false) => 16,
            ("gate",_)=>9,
            ("double" | "conflict" | "late", true) => 6,
            ("reverse"|"nil",false)=>2,
            ("reverse"|"nil",true)=>{
                *v=variant(dir,v,if action=="nil" {"nil"}else{"block"});
                fs::write(flag.with_extension("conflict"),serde_json::to_vec(v).unwrap()).unwrap();
                6
            },
            ("conflict"|"late", false) => {
                *v = variant(dir, v, "block");
                fs::write(
                    flag.with_extension("conflict"),
                    serde_json::to_vec(v).unwrap(),
                )
                .unwrap();
                if action=="late" {5} else {2}
            }
            ("double", false) => 2,
            _ => 0,
        };
        std::thread::sleep(Duration::from_secs(delay));
    }

    // Synthetic signed test vectors. No consensus authorization or note is modified.
    pub(crate) fn variant(dir: &Path, original: &Vote, field: &str) -> Vote {
        use postfiat_ordering_fast as order;
        let mut v = original.clone();
        let (_, mut committee) = postfiat_node::live_consensus_v2_context(dir).unwrap();
        match field {
            "nil" => {},
            "chain" => v.domain.chain_id.push('x'),
            "group" => {
                committee.committee_root = "ab".repeat(48);
                v.domain
                    .committee_root
                    .clone_from(&committee.committee_root);
            }
            "epoch" => v.domain.committee_epoch += 1,
            "attempt" => v.round.view += 1,
            "block" => v.block.as_mut().unwrap().state_root = "ab".repeat(48),
            "phase" => {
                v.phase = match v.phase {
                    postfiat_types::ConsensusV2Phase::Prepare => {
                        postfiat_types::ConsensusV2Phase::Precommit
                    }
                    _ => postfiat_types::ConsensusV2Phase::Prepare,
                }
            }
            _ => panic!("unknown field"),
        }
        let b = v.block.take().unwrap();
        v.block = Some(
            order::consensus_v2_block_ref(
                &v.domain,
                b.height,
                b.parent_block_id,
                b.payload_hash,
                b.state_root,
            )
            .unwrap(),
        );
        if field=="nil" {v.block=None;}
        let signer = postfiat_node::validator_signer_for(&dir.join(VALIDATOR_KEYS_FILE)).unwrap();
        v.signature.signature_hex = postfiat_crypto_provider::bytes_to_hex(
            &signer
                .sign(
                    &v.validator,
                    order::CONSENSUS_V2_VOTE_CONTEXT,
                    &order::consensus_v2_vote_signing_bytes(&v).unwrap(),
                )
                .unwrap(),
        );
        order::verify_consensus_v2_vote(&v.domain, &committee, &v).unwrap();
        v
    }

    pub(super) fn concurrent(
        request: &VoteRequest,
        to: &str,
        path: &Path,
        timeout: u64,
    ) -> Result<TransportBlockVoteRequestReport, String> {
        let start = std::sync::Barrier::new(2);
        let ask = || {
            start.wait();
            send_vote_request(
                request,
                to.to_owned(),
                path,
                timeout,
                None,
                true,
                Instant::now(),
                empty_vote_timings(),
            )
        };
        std::thread::scope(|scope| {
            let other = scope.spawn(&ask);
            let first = ask()?;
            let second = other.join().unwrap()?;
            assert_eq!(
                first.response.consensus_v2_vote,
                second.response.consensus_v2_vote
            );
            Ok(first)
        })
    }
}
