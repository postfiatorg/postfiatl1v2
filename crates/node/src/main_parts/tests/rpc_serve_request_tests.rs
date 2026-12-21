#[cfg(test)]
#[path = "../../../tests/common/ports.rs"]
mod ports;

#[cfg(test)]
mod rpc_serve_request_tests {
    use super::*;
    use postfiat_node::read_consensus_v2_safety_state;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub(super) fn send_loopback_rpc(port: u16, request: &RpcRequest) -> RpcResponse {
        let mut stream = (0..100)
            .find_map(|_| match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => Some(stream),
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(10));
                    None
                }
            })
            .expect("connect to loopback RPC server");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("set RPC read timeout");
        let mut request_line = serde_json::to_vec(request).expect("serialize RPC request");
        request_line.push(b'\n');
        stream.write_all(&request_line).expect("write RPC request");
        let mut response_line = String::new();
        BufReader::new(stream)
            .read_line(&mut response_line)
            .expect("read RPC response");
        serde_json::from_str(&response_line).expect("parse RPC response")
    }

    pub(super) fn node_serving_read_only_options(
        root: &Path,
        port: u16,
        keep_alive: bool,
    ) -> RpcServeOptions {
        RpcServeOptions {
            data_dir: root.to_path_buf(),
            spool_dir: root.join("runtime/rpc-spool"),
            ready_file: root.join("readiness/rpc.json"),
            bind_host: "127.0.0.1".to_string(),
            port,
            max_requests: 1,
            timeout_ms: 2_000,
            child_timeout_ms: 2_000,
            event_log: Some(root.join("rpc-events.jsonl")),
            allow_mempool_submit: false,
            allow_mempool_submit_finality: false,
            allow_orchard_batch_create: false,
            allow_private_action_admission: false,
            owned_lane_enabled: true,
            finality_topology_file: root.join("topology.json"),
            finality_key_file: root.join(VALIDATOR_KEYS_FILE),
            finality_proposal_key_file: None,
            finality_signer_socket: None,
            finality_artifact_root: root.join("finality-artifacts"),
            finality_timeout_ms: 2_000,
            finality_send_retries: 0,
            finality_retry_backoff_ms: 0,
            finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
            finality_quorum_early_full_propagation: false,
            max_mempool_submit_per_peer: 8,
            max_mempool_submit_total: 32,
            max_orchard_batch_create_per_peer: 2,
            max_orchard_batch_create_total: 8,
            max_orchard_batch_create_concurrent: 1,
            max_child_dispatch_concurrent: 8,
            max_child_dispatch_per_peer: 4,
            keep_alive,
            rpc_profile: RpcServeProfile::Standard,
            max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
        }
    }

    fn node_serving_read_only_root(suffix: &str) -> PathBuf {
        let root = env::temp_dir().join(format!(
            "postfiat-node-serving-{suffix}-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init_consensus_v2(InitConsensusV2Options {
            data_dir: root.clone(),
            chain_id: "node-serving-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("initialize node serving fixture");
        root
    }

    #[test]
    fn private_action_submit_caps_the_entire_json_request_before_params_decoding() {
        let frame = r#"{"params":{"unused":"x"},"method":"private_action_submi\u0074"}"#;
        let at = frame.to_string()
            + &" ".repeat(postfiat_types::pq_payment::REQUEST_LIMIT - frame.len());
        assert!(validate_rpc_serve_request_line(&at).is_ok());
        assert!(validate_rpc_serve_request_line(&(at + " ")).is_err());
    }

    #[test]
    fn rpc_serve_health_stamp_property_requires_each_preflight_file() {
        let root = node_serving_read_only_root("health-stamp-property");
        rpc_serve_health_stamp(&root, true).expect("complete preflight stamp");
        for name in [
            postfiat_storage::MEMPOOL_FILE,
            postfiat_storage::CHAIN_TIP_FILE,
            postfiat_storage::NODE_STATE_FILE,
            postfiat_storage::GOVERNANCE_FILE,
        ] {
            let source = root.join(name);
            let backup = root.join(format!("{name}.saved"));
            fs::rename(&source, &backup).expect("remove stamp input");
            assert!(
                rpc_serve_health_stamp(&root, true).is_err(),
                "missing {name} must reject"
            );
            fs::rename(&backup, &source).expect("restore stamp input");
            rpc_serve_health_stamp(&root, true).expect("restored preflight stamp");
        }
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn rpc_serve_keep_alive_records_each_request_and_closes_one_connection() {
        let root = node_serving_read_only_root("keep-alive-events");
        let port = ports::free_base_port(1);
        let options = node_serving_read_only_options(&root, port, true);
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || rpc_serve(options));
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "RPC server must be ready");
        let mut writer = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC");
        writer
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut reader = BufReader::new(writer.try_clone().expect("clone RPC stream"));
        for id in [
            "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
        ] {
            let mut line = serde_json::to_vec(&RpcRequest::empty(id, "status"))
                .expect("serialize status request");
            line.push(b'\n');
            writer.write_all(&line).expect("send status request");
            let mut reply = String::new();
            reader.read_line(&mut reply).expect("read status response");
            let response: RpcResponse =
                serde_json::from_str(&reply).expect("parse status response");
            assert!(response.ok, "{id}: {:?}", response.error);
        }
        writer
            .shutdown(std::net::Shutdown::Write)
            .expect("close request stream");
        let report = server
            .join()
            .expect("join RPC server")
            .expect("serve eight requests");
        assert_eq!(report.request_count, 8);
        assert_eq!(report.ok_count, 8);
        assert_eq!(
            report
                .requests
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth"]
        );
        let events = fs::read_to_string(root.join("rpc-events.jsonl")).expect("read RPC events");
        assert_eq!(
            events.lines().count(),
            8,
            "each served request must be logged"
        );
        fs::remove_dir_all(root).expect("cleanup keep-alive fixture");
    }

    #[test]
    fn rpc_serve_logs_completed_request_while_keep_alive_socket_is_open() {
        let root = node_serving_read_only_root("open-keep-alive-event");
        let port = ports::free_base_port(1);
        let mut options = node_serving_read_only_options(&root, port, true);
        options.max_requests = 2;
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || rpc_serve(options));
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "RPC server must be ready");
        let mut writer = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC");
        writer
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut reader = BufReader::new(writer.try_clone().expect("clone RPC stream"));
        let mut line = serde_json::to_vec(&RpcRequest::empty("first", "status"))
            .expect("serialize status request");
        line.push(b'\n');
        writer.write_all(&line).expect("send first request");
        let mut reply = String::new();
        reader.read_line(&mut reply).expect("read first response");
        assert!(
            serde_json::from_str::<RpcResponse>(&reply)
                .expect("parse response")
                .ok
        );
        let event_path = root.join("rpc-events.jsonl");
        let mut first_event_logged = false;
        for _ in 0..100 {
            if fs::read_to_string(&event_path).is_ok_and(|events| events.lines().count() == 1) {
                first_event_logged = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            first_event_logged,
            "completed request must log before socket closes or another connection arrives"
        );
        let second = send_loopback_rpc(port, &RpcRequest::empty("second", "status"));
        assert!(second.ok, "{:?}", second.error);
        writer
            .shutdown(std::net::Shutdown::Write)
            .expect("close first write side");
        let report = server
            .join()
            .expect("join RPC server")
            .expect("serve both clients");
        assert_eq!(report.request_count, 2);
        assert_eq!(
            fs::read_to_string(&event_path)
                .expect("read events")
                .lines()
                .count(),
            2
        );
        fs::remove_dir_all(root).expect("cleanup open keep-alive fixture");
    }

    #[test]
    fn rpc_serve_keep_alive_closes_at_retained_request_limit() {
        let root = node_serving_read_only_root("keep-alive-limit");
        let port = ports::free_base_port(1);
        let mut options = node_serving_read_only_options(&root, port, true);
        options.timeout_ms = 10_000;
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || rpc_serve(options));
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "RPC server must be ready");
        let mut writer = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC");
        writer
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut reader = BufReader::new(writer.try_clone().expect("clone RPC stream"));
        let started = Instant::now();
        for index in 0..RPC_SERVE_MAX_REQUESTS_PER_CONNECTION {
            let mut line =
                serde_json::to_vec(&RpcRequest::empty(format!("status-{index}"), "status"))
                    .expect("serialize request");
            line.push(b'\n');
            writer.write_all(&line).expect("send status request");
            let mut reply = String::new();
            reader.read_line(&mut reply).expect("read status reply");
            let response: RpcResponse = serde_json::from_str(&reply).expect("parse reply");
            assert!(response.ok, "{:?}", response.error);
        }
        let report = server
            .join()
            .expect("join RPC server")
            .expect("bounded serve");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "limit must close before the ten-second idle timeout"
        );
        assert_eq!(report.request_count, RPC_SERVE_MAX_REQUESTS_PER_CONNECTION);
        assert_eq!(
            report.requests.len() as u64,
            RPC_SERVE_MAX_REQUESTS_PER_CONNECTION
        );
        assert_eq!(
            fs::read_to_string(root.join("rpc-events.jsonl"))
                .expect("read events")
                .lines()
                .count() as u64,
            RPC_SERVE_MAX_REQUESTS_PER_CONNECTION
        );
        fs::remove_dir_all(root).expect("cleanup keep-alive-limit fixture");
    }

    #[test]
    fn rpc_serve_closes_idle_keep_alive_and_continues_accepting() {
        let root = node_serving_read_only_root("idle-keep-alive");
        let port = ports::free_base_port(1);
        let mut options = node_serving_read_only_options(&root, port, true);
        options.max_requests = 3;
        options.timeout_ms = 200;
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || rpc_serve(options));
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "RPC server must be ready");

        // A socket that sends no first byte must release its worker slot.
        let idle = TcpStream::connect(("127.0.0.1", port)).expect("connect idle socket");
        idle.set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set client timeout");
        let started = Instant::now();
        let mut reader = BufReader::new(idle);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .expect("read idle timeout response");
        line.clear();
        assert_eq!(reader.read_line(&mut line).expect("read idle EOF"), 0);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "idle socket must close promptly"
        );

        // A completed keep-alive request must also expire when no next frame arrives.
        let mut keep_alive = TcpStream::connect(("127.0.0.1", port)).expect("connect keep-alive");
        keep_alive
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set client timeout");
        let mut reader = BufReader::new(keep_alive.try_clone().expect("clone socket"));
        let mut request =
            serde_json::to_vec(&RpcRequest::empty("first", "status")).expect("serialize status");
        request.push(b'\n');
        keep_alive.write_all(&request).expect("send status");
        line.clear();
        reader.read_line(&mut line).expect("read status response");
        assert!(
            serde_json::from_str::<RpcResponse>(&line)
                .expect("parse status")
                .ok
        );
        let healthy = send_loopback_rpc(port, &RpcRequest::empty("third", "status"));
        assert!(healthy.ok, "{:?}", healthy.error);
        line.clear();
        reader
            .read_line(&mut line)
            .expect("read keep-alive idle timeout");
        line.clear();
        assert_eq!(reader.read_line(&mut line).expect("read keep-alive EOF"), 0);
        let report = server
            .join()
            .expect("join server")
            .expect("serve connections");
        assert_eq!(report.request_count, 3);
        assert!(report
            .requests
            .iter()
            .any(|event| event.id == "third" && event.ok));
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[test]
    fn rpc_serve_health_preflight_failure_keeps_ready_file_absent() {
        let root = node_serving_read_only_root("health-preflight");
        let mempool = root.join(postfiat_storage::MEMPOOL_FILE);
        if mempool.exists() {
            fs::remove_file(&mempool).expect("remove mempool stamp fixture");
        }
        let port = ports::free_base_port(1);
        let options = node_serving_read_only_options(&root, port, false);
        let ready_file = options.ready_file.clone();
        let error = rpc_serve(options).expect_err("missing health stamp must fail startup");
        assert!(error.contains("health stamp"), "{error}");
        assert!(
            !ready_file.exists(),
            "startup failure must not publish readiness"
        );
        fs::remove_dir_all(root).expect("cleanup health-preflight fixture");
    }

    #[test]
    fn rpc_probe_succeeds_with_one_status_exchange() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind probe fixture");
        let port = listener.local_addr().expect("listener address").port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept one probe");
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("timeout");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("read status request");
            let request: RpcRequest = serde_json::from_str(&line).expect("parse request");
            assert_eq!(request.method, "status");
            assert_eq!(request.params, serde_json::json!({}));
            line.clear();
            assert_eq!(reader.read_line(&mut line).expect("read write-side EOF"), 0);
            let response = serde_json::json!({
                "version": request.version, "id": request.id, "ok": true,
                "result": {"block_height": 42, "block_tip_hash": "abcdef0123456789"},
                "error": null, "events": []
            });
            let mut response_line = serde_json::to_vec(&response).expect("serialize response");
            response_line.push(b'\n');
            reader
                .get_mut()
                .write_all(&response_line)
                .expect("reply to probe");
        });
        let probe = rpc_probe("127.0.0.1", port, 2_000).expect("probe success");
        assert_eq!(probe.height, 42);
        assert_eq!(probe.tip_prefix, "abcdef012345");
        assert!(probe.round_trip_ms < 2_000);
        server.join().expect("join probe fixture");
    }

    #[test]
    fn rpc_probe_times_out_when_accepted_peer_sends_no_response() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind probe fixture");
        let port = listener.local_addr().expect("listener address").port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept one probe");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("read status request");
            assert_eq!(
                serde_json::from_str::<RpcRequest>(&line)
                    .expect("parse request")
                    .method,
                "status"
            );
            std::thread::sleep(Duration::from_millis(250));
        });
        let error = rpc_probe("127.0.0.1", port, 80)
            .err()
            .expect("probe must time out");
        assert_eq!(error, "no response within timeout");
        server.join().expect("join probe fixture");
    }

    #[test]
    fn rpc_serve_budget_drains_in_flight_request_and_reports_before_closing_listener() {
        struct ListenerProbe {
            port: u16,
            bytes: Vec<u8>,
            bound_during_write: bool,
        }
        impl Write for ListenerProbe {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                if self.bytes.is_empty() {
                    self.bound_during_write = TcpStream::connect(("127.0.0.1", self.port)).is_ok();
                }
                self.bytes.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let root = node_serving_read_only_root("budget-drain");
        let port = ports::free_base_port(1);
        let mut options = node_serving_read_only_options(&root, port, true);
        options.max_requests = 1;
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || {
            let mut probe = ListenerProbe {
                port,
                bytes: Vec::new(),
                bound_during_write: false,
            };
            rpc_serve_with_report(options, &mut probe).map(|()| probe)
        });
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "RPC server must be ready");
        // The only budgeted connection is accepted, then its request arrives
        // after the accept loop has stopped: it is in flight during the drain.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !server.is_finished(),
            "drain must wait for the in-flight connection"
        );
        let mut line = serde_json::to_vec(&RpcRequest::empty("in-flight", "status"))
            .expect("serialize status request");
        line.push(b'\n');
        stream.write_all(&line).expect("send in-flight request");
        let mut reply = String::new();
        BufReader::new(stream.try_clone().expect("clone RPC stream"))
            .read_line(&mut reply)
            .expect("read in-flight response");
        let response: RpcResponse = serde_json::from_str(&reply).expect("parse response");
        assert!(response.ok, "{:?}", response.error);
        stream
            .shutdown(std::net::Shutdown::Write)
            .expect("close request stream");
        let probe = server
            .join()
            .expect("join RPC server")
            .expect("serve and report");
        assert!(
            probe.bound_during_write,
            "report must be written before the listener closes"
        );
        let report: serde_json::Value = serde_json::from_slice(&probe.bytes).expect("parse report");
        assert_eq!(report["schema"], "postfiat-rpc-serve-v1");
        assert_eq!(report["request_count"], 1);
        assert_eq!(report["max_requests"], 1);
        assert_eq!(report["requests"][0]["id"], "in-flight");
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_err(),
            "listener closes after the report"
        );
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[test]
    fn rpc_serve_accept_budget_is_exact_at_every_small_boundary() {
        for max_requests in 0..=1_024 {
            let mut accepted = 0;
            while rpc_serve_accept_budget_allows(accepted, max_requests) {
                accepted = accepted.saturating_add(1);
                assert!(accepted <= max_requests);
            }
            assert_eq!(accepted, max_requests);
            for probe in 0..=max_requests.saturating_add(1) {
                assert_eq!(
                    rpc_serve_accept_budget_allows(probe, max_requests),
                    probe < max_requests,
                    "accept-budget mismatch at accepted={probe}, max={max_requests}"
                );
            }
        }
    }

    #[test]
    fn consensus_v2_timeout_vote_rpc_is_finality_gated_and_durably_signed() {
        let root = env::temp_dir().join(format!(
            "postfiat-timeout-vote-loopback-rpc-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init_consensus_v2(InitConsensusV2Options {
            data_dir: root.clone(),
            chain_id: "timeout-vote-rpc-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("initialize timeout vote RPC fixture");
        let rpc_port = ports::free_base_port(1);
        let topology_file = root.join("topology.json");
        write_consensus_v2_topology(TopologyConsensusV2Options {
            chain_id: "timeout-vote-rpc-test".to_string(),
            validators: 4,
            base_port: rpc_port.saturating_add(20),
            rpc_base_port: Some(rpc_port),
            hosts: Some(vec!["127.0.0.1".to_string(); 4]),
            output_file: topology_file.clone(),
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("write timeout vote RPC topology");
        let local = status(NodeOptions {
            data_dir: root.clone(),
        })
        .expect("timeout vote parent status");
        let ready_file = root.join("readiness/timeout-vote-rpc.json");
        let server_root = root.clone();
        let server_topology = topology_file.clone();
        let server = std::thread::spawn(move || {
            rpc_serve(RpcServeOptions {
                data_dir: server_root.clone(),
                spool_dir: server_root.join("runtime/rpc-spool"),
                ready_file: server_root.join("readiness/timeout-vote-rpc.json"),
                bind_host: "127.0.0.1".to_string(),
                port: rpc_port,
                max_requests: 1,
                timeout_ms: 10_000,
                child_timeout_ms: 10_000,
                event_log: None,
                allow_mempool_submit: false,
                allow_mempool_submit_finality: true,
                allow_orchard_batch_create: false,
                allow_private_action_admission: false,
                owned_lane_enabled: true,
                finality_topology_file: server_topology,
                finality_key_file: server_root.join(VALIDATOR_KEYS_FILE),
                finality_proposal_key_file: Some(server_root.join(VALIDATOR_KEYS_FILE)),
                finality_signer_socket: None,
                finality_artifact_root: server_root.join("finality-artifacts"),
                finality_timeout_ms: 10_000,
                finality_send_retries: 0,
                finality_retry_backoff_ms: 0,
                finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                finality_quorum_early_full_propagation: false,
                max_mempool_submit_per_peer: 8,
                max_mempool_submit_total: 32,
                max_orchard_batch_create_per_peer: 2,
                max_orchard_batch_create_total: 8,
                max_orchard_batch_create_concurrent: 1,
                max_child_dispatch_concurrent: 8,
                max_child_dispatch_per_peer: 4,
                keep_alive: false,
                rpc_profile: RpcServeProfile::Standard,
                max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
            })
            .expect("serve timeout vote loopback RPC")
        });
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            ready_file.is_file(),
            "timeout vote RPC did not become ready"
        );

        let response = send_loopback_rpc(
            rpc_port,
            &RpcRequest::empty("timeout-vote", RPC_FINALITY_TIMEOUT_VOTE_METHOD)
                .with_param("block_height", 1u64)
                .expect("timeout height")
                .with_param("view", 0u64)
                .expect("timeout view")
                .with_param("proxy_required_current_height", 0u64)
                .expect("timeout parent height")
                .with_param("proxy_required_parent_hash", &local.block_tip_hash)
                .expect("timeout parent hash")
                .with_param("proxy_required_state_root", &local.state_root)
                .expect("timeout parent root"),
        );
        assert!(response.ok, "{:?}", response.error);
        let vote = response
            .result_as::<BlockTimeoutVoteFile>()
            .expect("decode timeout vote");
        assert_eq!(vote.block_height, 1);
        assert_eq!(vote.view, 0);
        assert_eq!(vote.vote.validator, "validator-0");
        assert_eq!(
            vote.consensus_v2_vote
                .as_ref()
                .expect("activated v2 timeout vote")
                .validator,
            "validator-0"
        );
        server.join().expect("join timeout vote RPC");
        let (domain, _) = live_consensus_v2_context(&root).expect("timeout domain");
        let safety =
            read_consensus_v2_safety_state(&root, &domain, 1).expect("read timeout safety state");
        assert_eq!(
            safety
                .highest_timeout_round
                .expect("durable timeout high-water mark")
                .view,
            0
        );
        fs::remove_dir_all(root).expect("cleanup timeout vote RPC fixture");
    }

    #[test]
    fn rpc_serve_drops_stalled_client_reads_without_blocking_other_connections() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-stalled-client-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init_consensus_v2(InitConsensusV2Options {
            data_dir: root.clone(),
            chain_id: "stalled-client-rpc-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("initialize stalled client RPC fixture");
        let rpc_port = ports::free_base_port(1);
        let ready_file = root.join("readiness/stalled-client-rpc.json");
        let server_root = root.clone();
        let server = std::thread::spawn(move || {
            rpc_serve(RpcServeOptions {
                data_dir: server_root.clone(),
                spool_dir: server_root.join("runtime/rpc-spool"),
                ready_file: server_root.join("readiness/stalled-client-rpc.json"),
                bind_host: "127.0.0.1".to_string(),
                port: rpc_port,
                max_requests: 3,
                timeout_ms: 1_500,
                child_timeout_ms: 1_500,
                event_log: None,
                allow_mempool_submit: false,
                allow_mempool_submit_finality: false,
                allow_orchard_batch_create: false,
                allow_private_action_admission: false,
                owned_lane_enabled: true,
                finality_topology_file: server_root.join("topology.json"),
                finality_key_file: server_root.join(VALIDATOR_KEYS_FILE),
                finality_proposal_key_file: Some(server_root.join(VALIDATOR_KEYS_FILE)),
                finality_signer_socket: None,
                finality_artifact_root: server_root.join("finality-artifacts"),
                finality_timeout_ms: 1_500,
                finality_send_retries: 0,
                finality_retry_backoff_ms: 0,
                finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                finality_quorum_early_full_propagation: false,
                max_mempool_submit_per_peer: 8,
                max_mempool_submit_total: 32,
                max_orchard_batch_create_per_peer: 2,
                max_orchard_batch_create_total: 8,
                max_orchard_batch_create_concurrent: 1,
                max_child_dispatch_concurrent: 8,
                max_child_dispatch_per_peer: 4,
                keep_alive: true,
                rpc_profile: RpcServeProfile::Standard,
                max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
            })
            .expect("serve stalled client RPC")
        });
        for _ in 0..500 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            ready_file.is_file(),
            "stalled client RPC did not become ready"
        );

        // One client stalls half-open mid-request: a partial frame, then
        // silence, with the socket left open (the validator-0 wedge shape).
        let stall_started = Instant::now();
        let mut stalled =
            TcpStream::connect(("127.0.0.1", rpc_port)).expect("connect stalled client");
        stalled
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("set stalled client read timeout");
        stalled
            .write_all(b"{\"rpc_version\":")
            .expect("write stalled request prefix");

        // Another client trickles bytes faster than the per-recv socket
        // timeout, which the old per-syscall-only timeout never caught.
        let trickle_started = Instant::now();
        let trickler =
            TcpStream::connect(("127.0.0.1", rpc_port)).expect("connect trickling client");
        trickler
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("set trickling client read timeout");
        let mut trickler_writer = trickler.try_clone().expect("clone trickling client");
        let drip = std::thread::spawn(move || {
            for _ in 0..60 {
                if trickler_writer.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });

        // A healthy client must be served while both bad connections stall.
        let healthy_started = Instant::now();
        let response = send_loopback_rpc(rpc_port, &RpcRequest::empty("healthy-status", "status"));
        assert!(response.ok, "{:?}", response.error);
        assert!(
            healthy_started.elapsed() < Duration::from_millis(1_400),
            "healthy request must not queue behind stalled connections"
        );

        let assert_connection_dropped =
            |stream: TcpStream, started: Instant, label: &str| -> Duration {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader
                    .read_line(&mut line)
                    .unwrap_or_else(|error| panic!("read {label} error response: {error}"));
                let response: RpcResponse =
                    serde_json::from_str(&line).expect("parse dropped-connection error");
                assert!(!response.ok, "{label} must receive a read error");
                assert_eq!(
                    response
                        .error
                        .as_ref()
                        .expect("dropped-connection error")
                        .code,
                    "rpc_read_error",
                    "{label} must be dropped as a read error"
                );
                let elapsed = started.elapsed();
                line.clear();
                assert_eq!(
                    reader
                        .read_line(&mut line)
                        .unwrap_or_else(|error| panic!("read {label} EOF: {error}")),
                    0,
                    "{label} connection must be closed after the read timeout"
                );
                elapsed
            };

        let stalled_elapsed = assert_connection_dropped(stalled, stall_started, "stalled client");
        assert!(
            stalled_elapsed >= Duration::from_millis(1_000),
            "stalled client dropped before the read timeout: {stalled_elapsed:?}"
        );
        assert!(
            stalled_elapsed < Duration::from_secs(10),
            "stalled client held its connection too long: {stalled_elapsed:?}"
        );
        let trickle_elapsed =
            assert_connection_dropped(trickler, trickle_started, "trickling client");
        assert!(
            trickle_elapsed >= Duration::from_millis(1_000),
            "trickling client dropped before the read timeout: {trickle_elapsed:?}"
        );
        assert!(
            trickle_elapsed < Duration::from_secs(8),
            "per-connection read deadline must bound trickled reads: {trickle_elapsed:?}"
        );
        drip.join().expect("join trickling writer");

        let report = server.join().expect("join stalled client RPC");
        assert_eq!(report.request_count, 3);
        assert_eq!(report.ok_count, 1);
        let read_error_count = report
            .requests
            .iter()
            .filter(|request| request.error_code.as_deref() == Some("rpc_read_error"))
            .count();
        assert_eq!(
            read_error_count, 2,
            "both stalled connections must be recorded as read errors"
        );
        fs::remove_dir_all(root).expect("cleanup stalled client RPC fixture");
    }

    #[test]
    fn fastpay_v3_loopback_rpc_exposes_live_capabilities_and_bounded_reads() {
        let root = env::temp_dir().join(format!(
            "postfiat-fastpay-v3-loopback-rpc-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: root.clone(),
            chain_id: "fastpay-v3-rpc-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("initialize FastPay v3 RPC fixture");
        let store = postfiat_storage::NodeStore::new(&root);
        let genesis = store.read_genesis().expect("read RPC fixture genesis");
        store
            .write_chain_tip(&postfiat_types::ChainTipState {
                schema: "postfiat-chain-tip-v1".to_string(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 5,
                block_hash: "aa".repeat(48),
                state_root: "bb".repeat(48),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .expect("write RPC fixture tip");
        let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("generate owner key");
        let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
        let mut ledger = store.read_ledger().expect("read RPC fixture ledger");
        ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        });
        let validator_registry: postfiat_node::ValidatorRegistry = serde_json::from_slice(
            &fs::read(root.join("validator_registry.json")).expect("read validator registry"),
        )
        .expect("decode validator registry");
        ledger.fastpay_recovery_committees.push(
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                genesis.chain_id.clone(),
                postfiat_execution::genesis_hash(&genesis),
                genesis.protocol_version,
                1,
                1,
                20,
                validator_registry
                    .validators
                    .iter()
                    .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
                    .collect(),
            )
            .expect("build RPC recovery committee"),
        );
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "fastpay-v3-rpc-input".to_string(),
            version: 7,
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            value: 300,
            asset: "PFT".to_string(),
        });
        store.write_ledger(&ledger).expect("activate v3 RPC policy");

        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: postfiat_node::owned_certificate_domain_v3(&root)
                .expect("read v3 certificate domain"),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 1,
                lock_id: "00".repeat(48),
                valid_from_height: 5,
                expires_at_height: 10,
                recovery_closes_at_height: 15,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "fastpay-v3-rpc-input".to_string(),
                version: 7,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "fastpay-v3-rpc-recipient".to_string(),
                value: 100,
                asset: "PFT".to_string(),
            }],
            fee: 200,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner.private_key,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        )
        .expect("sign v3 RPC order");
        let signed_order = postfiat_types::SignedOwnedTransferOrderV3 {
            order: order.clone(),
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
        };
        let signed_order_json = serde_json::to_string(&signed_order).expect("encode signed order");

        let port = ports::free_base_port(1);
        let ready_file = root.join("readiness/fastpay-v3-rpc.json");
        let server_root = root.clone();
        let server = std::thread::spawn(move || {
            rpc_serve(RpcServeOptions {
                data_dir: server_root.clone(),
                spool_dir: server_root.join("runtime/rpc-spool"),
                ready_file: server_root.join("readiness/fastpay-v3-rpc.json"),
                bind_host: "127.0.0.1".to_string(),
                port,
                max_requests: 11,
                timeout_ms: 10_000,
                child_timeout_ms: 10_000,
                event_log: None,
                allow_mempool_submit: false,
                allow_mempool_submit_finality: false,
                allow_orchard_batch_create: false,
                allow_private_action_admission: false,
                owned_lane_enabled: true,
                finality_topology_file: server_root.join("unused-topology.json"),
                finality_key_file: server_root.join("validator_keys.json"),
                finality_proposal_key_file: None,
                finality_signer_socket: None,
                finality_artifact_root: server_root.join("unused-finality-artifacts"),
                finality_timeout_ms: 10_000,
                finality_send_retries: 0,
                finality_retry_backoff_ms: 0,
                finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                finality_quorum_early_full_propagation: false,
                max_mempool_submit_per_peer: 8,
                max_mempool_submit_total: 32,
                max_orchard_batch_create_per_peer: 2,
                max_orchard_batch_create_total: 8,
                max_orchard_batch_create_concurrent: 1,
                max_child_dispatch_concurrent: 8,
                max_child_dispatch_per_peer: 4,
                keep_alive: false,
                rpc_profile: RpcServeProfile::Standard,
                max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
            })
            .expect("serve FastPay v3 loopback RPC")
        });
        for _ in 0..100 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "FastPay v3 RPC did not become ready");

        let capabilities = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-capabilities", "owned_recovery_capabilities"),
        );
        let capabilities = capabilities
            .result_as::<postfiat_types::FastPayRecoveryCapabilitiesV1>()
            .expect("decode FastPay v3 capabilities");
        capabilities.validate().expect("valid v3 capabilities");
        assert_eq!(capabilities.validator_count, 4);
        assert_eq!(capabilities.quorum, 3);
        assert_eq!(capabilities.policy.max_validity_blocks, 20);

        let votes = (0..3)
            .map(|validator_index| {
                let validator_id = format!("validator-{validator_index}");
                send_loopback_rpc(
                    port,
                    &RpcRequest::empty(format!("v3-sign-{validator_index}"), "owned_sign_v3")
                        .with_param("validator_id", &validator_id)
                        .and_then(|request| request.with_param("order_json", &signed_order_json))
                        .expect("signed vote request"),
                )
                .result_as::<postfiat_types::OwnedTransferVote>()
                .expect("decode validator vote")
            })
            .collect::<Vec<_>>();
        let certificate = postfiat_types::OwnedTransferCertificateV3 {
            order,
            owner_pubkey_hex,
            owner_signature_hex: signed_order.owner_signature_hex,
            votes,
        };
        let certificate_json = serde_json::to_string(&certificate).expect("encode certificate");
        let apply_ack = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-apply", "owned_apply_v3")
                .with_param("validator_id", "validator-0")
                .and_then(|request| request.with_param("cert_json", &certificate_json))
                .expect("apply request"),
        )
        .result_as::<postfiat_types::FastPayApplyAckV1>()
        .expect("decode durable apply acknowledgement");
        apply_ack.validate_shape().expect("valid durable apply ack");
        assert_eq!(apply_ack.lock_id, certificate.order.recovery.lock_id);
        let validator_public_key = validator_registry
            .validators
            .iter()
            .find(|record| record.node_id == "validator-0")
            .expect("validator-0 registry record")
            .public_key_hex
            .as_str();
        assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
            &apply_ack,
            validator_public_key
        ));

        let applied = store.read_ledger().expect("read remotely applied ledger");
        assert!(applied
            .owned_objects
            .iter()
            .all(|object| object.id != "fastpay-v3-rpc-input"));
        assert_eq!(
            applied
                .owned_objects
                .iter()
                .find(|object| object.owner_pubkey_hex == "fastpay-v3-rpc-recipient")
                .map(|object| object.value),
            Some(100)
        );
        assert_eq!(
            applied
                .owned_objects
                .iter()
                .filter(|object| object.asset == "PFT")
                .map(|object| object.value)
                .sum::<u64>()
                + certificate.order.fee,
            300
        );

        let lock_id = certificate.order.recovery.lock_id.clone();
        let status = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-status", "owned_recovery_status")
                .with_param("lock_id", &lock_id)
                .expect("status parameter"),
        );
        assert!(status.ok);
        assert_eq!(
            status.result.expect("status result")["status"],
            serde_json::json!("confirmed")
        );

        let recovered_certificate = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-certificate", "owned_certificate")
                .with_param("certificate_digest", &apply_ack.certificate_digest)
                .expect("certificate parameter"),
        )
        .result_as::<postfiat_types::FastPayCertificateV1>()
        .expect("recover certificate by digest");
        assert_eq!(
            recovered_certificate,
            postfiat_types::FastPayCertificateV1::Transfer(certificate)
        );

        let certificate_by_lock = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-certificate-by-lock", "owned_certificate")
                .with_param("lock_id", &lock_id)
                .expect("lock parameter"),
        )
        .result_as::<postfiat_types::FastPayCertificateV1>()
        .expect("recover certificate by lock id");
        assert_eq!(certificate_by_lock, recovered_certificate);

        // A JSON null lock_id is still a present key, so a null lock_id next
        // to a digest is the same ambiguous request and gets the same error
        // (previously it fell to the missing-selector error).
        let null_lock_certificate = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-certificate-null-lock", "owned_certificate")
                .with_param("lock_id", &serde_json::Value::Null)
                .and_then(|request| {
                    request.with_param("certificate_digest", &apply_ack.certificate_digest)
                })
                .expect("null-lock certificate request"),
        );
        assert!(
            !null_lock_certificate.ok,
            "owned_certificate must reject a null lock_id next to certificate_digest"
        );
        let null_lock_error = null_lock_certificate
            .error
            .expect("null-lock-selector error");
        assert_eq!(null_lock_error.code, "rpc_protocol_error");
        assert_eq!(
            null_lock_error.message,
            "owned_certificate takes exactly one of lock_id or certificate_digest"
        );

        // Both selectors at once is ambiguous and must be rejected, not
        // silently answered from the lock_id lookup.
        let ambiguous_certificate = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-certificate-ambiguous", "owned_certificate")
                .with_param("lock_id", &lock_id)
                .and_then(|request| {
                    request.with_param("certificate_digest", &apply_ack.certificate_digest)
                })
                .expect("ambiguous certificate request"),
        );
        assert!(
            !ambiguous_certificate.ok,
            "owned_certificate must reject lock_id and certificate_digest together"
        );
        let ambiguous_error = ambiguous_certificate
            .error
            .expect("ambiguous-selector error");
        assert_eq!(ambiguous_error.code, "rpc_protocol_error");
        assert_eq!(
            ambiguous_error.message,
            "owned_certificate takes exactly one of lock_id or certificate_digest"
        );

        let malformed_sign = send_loopback_rpc(
            port,
            &RpcRequest::empty("v3-sign", "owned_sign_v3")
                .with_param("validator_id", "validator-0")
                .and_then(|request| request.with_param("order_json", "{}"))
                .expect("malformed sign request"),
        );
        assert!(!malformed_sign.ok);
        assert_eq!(
            malformed_sign.error.expect("malformed-sign error").code,
            "owned_sign_v3_failed"
        );

        server.join().expect("join FastPay v3 RPC server");
        fs::remove_dir_all(root).expect("remove FastPay v3 RPC fixture");
    }

    /// The wallet proxy changes view on `rpc_finality_view_spent` and stops on
    /// `rpc_finality_view_must_repropose`; both messages also contain words
    /// (`certificate`, `transport`) its older text rule treats as a reason to
    /// change view, so the node must send the codes.
    #[test]
    fn finality_view_errors_have_their_own_rpc_codes() {
        let code = |message: &str| {
            rpc_serve_error_response("view-code", "rpc_finality_submit_failed", message)
                .error
                .expect("error response")
                .code
        };
        assert_eq!(
            code("mempool_submit_signed_transfer_finality failed: consensus v2 view must re-propose: view 1 at height 9 must carry block a from the timeout certificate's prepare QC at view 0, not block b"),
            "rpc_finality_view_must_repropose"
        );
        assert_eq!(
            code("mempool_submit_signed_transfer_finality failed: transport block proposal failed: consensus v2 view spent: proposer `validator-1` already signed at height 9 view 0"),
            "rpc_finality_view_spent"
        );
        assert_eq!(
            code(
                "mempool_submit_signed_transfer_finality failed: transport vote request timed out"
            ),
            "rpc_finality_submit_failed"
        );
        let other =
            rpc_serve_error_response("view-code", "rpc_protocol_error", "consensus v2 view spent")
                .error
                .expect("error response");
        assert_eq!(
            other.code, "rpc_protocol_error",
            "only finality submit failures are reclassified"
        );
    }

    #[test]
    fn fastpay_recovery_committee_rpc_serve_reads_and_cli_admission_export() {
        let root = env::temp_dir().join(format!(
            "postfiat-fastpay-committee-rpc-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: root.clone(),
            chain_id: "fastpay-committee-rpc-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("initialize committee RPC fixture");
        let store = postfiat_storage::NodeStore::new(&root);
        let genesis = store.read_genesis().expect("read genesis");
        store
            .write_chain_tip(&postfiat_types::ChainTipState {
                schema: "postfiat-chain-tip-v1".to_string(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_execution::genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 25,
                block_hash: "aa".repeat(48),
                state_root: "bb".repeat(48),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .expect("write tip");
        let registry: postfiat_node::ValidatorRegistry = serde_json::from_slice(
            &fs::read(root.join("validator_registry.json")).expect("read registry"),
        )
        .expect("decode registry");
        let keys = registry
            .validators
            .iter()
            .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
            .collect::<Vec<_>>();
        let mut ledger = store.read_ledger().expect("read ledger");
        ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        });
        for (epoch, from, through) in [(1, 1, 20), (2, 21, 200)] {
            ledger.fastpay_recovery_committees.push(
                postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                    genesis.chain_id.clone(),
                    postfiat_execution::genesis_hash(&genesis),
                    genesis.protocol_version,
                    epoch,
                    from,
                    through,
                    keys.clone(),
                )
                .expect("build committee"),
            );
        }
        store.write_ledger(&ledger).expect("write committees");

        let port = ports::free_base_port(1);
        let options = RpcServeOptions {
            max_requests: 5,
            ..node_serving_read_only_options(&root, port, false)
        };
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || rpc_serve(options).expect("serve committee RPC"));
        for _ in 0..200 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "committee RPC did not become ready");

        let read = |id: &str, epoch: Option<serde_json::Value>| {
            let mut request = RpcRequest::empty(id, "fastpay_recovery_committee");
            if let Some(epoch) = epoch {
                request = request.with_param("epoch", &epoch).expect("epoch param");
            }
            let response = send_loopback_rpc(port, &request);
            response
                .validate_protocol()
                .expect("protocol-valid response");
            response
        };
        let active = read("active", None)
            .result_as::<postfiat_node::FastPayRecoveryCommitteeReport>()
            .expect("decode active committee");
        assert!(active.active);
        assert_eq!(active.height, 25);
        assert_eq!(active.committee, ledger.fastpay_recovery_committees[1]);
        assert_eq!(Some(active.policy.clone()), ledger.fastpay_recovery_policy);
        let first = read("epoch-1", Some(serde_json::json!(1)))
            .result_as::<postfiat_node::FastPayRecoveryCommitteeReport>()
            .expect("decode epoch 1");
        assert!(!first.active);
        assert_eq!(first.committee, ledger.fastpay_recovery_committees[0]);
        let second = read("epoch-2", Some(serde_json::json!(2)))
            .result_as::<postfiat_node::FastPayRecoveryCommitteeReport>()
            .expect("decode epoch 2");
        assert_eq!(second, active);
        let unknown = read("epoch-9", Some(serde_json::json!(9)));
        assert!(!unknown.ok);
        assert_eq!(
            unknown.error.expect("unknown epoch error").code,
            postfiat_node::FASTPAY_RECOVERY_COMMITTEE_UNKNOWN_EPOCH
        );
        let malformed = read("epoch-text", Some(serde_json::json!("two")));
        assert_eq!(
            malformed.error.expect("malformed epoch").code,
            "invalid_params"
        );
        server.join().expect("committee RPC server");

        assert_eq!(
            run_cli(vec!["fastpay-admission-export".to_string()]).unwrap_err(),
            "missing --out"
        );
        let out = root.join("fastpay-admission.json");
        run_cli(vec![
            "fastpay-admission-export".to_string(),
            "--data-dir".to_string(),
            root.display().to_string(),
            "--out".to_string(),
            out.display().to_string(),
        ])
        .expect("export the admission file");
        let admission: postfiat_node::FastPayAdmissionFile =
            serde_json::from_slice(&fs::read(&out).expect("read admission file"))
                .expect("parse admission file");
        assert_eq!(admission.committee, active.committee);
        assert_eq!(admission.policy, active.policy);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn tx_not_found_is_a_typed_protocol_error_and_other_tx_errors_remain_generic() {
        let tx_id = "ab".repeat(48);
        let root = env::temp_dir().join(format!("postfiat-rpc-typed-tx-absence-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: root.clone(),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("initialize typed tx-absence fixture");
        let absence = postfiat_node::tx_finality(postfiat_node::TxFinalityQueryOptions {
            data_dir: root.clone(),
            tx_id: tx_id.clone(),
            audit_block_log: false,
        })
        .expect_err("unknown valid tx must be absent");
        assert!(postfiat_node::tx_finality_error_is_transaction_not_found(
            &absence
        ));
        let encoded = rpc_dispatch::rpc_tx_finality_error(absence);
        let (code, message) = rpc_dispatch::rpc_dispatch_error_response_parts(&encoded);
        let response = error_response(
            "missing-tx-query",
            code,
            message,
            vec![RpcEvent::new("error", code, "rpc request failed")],
        );

        response
            .validate_protocol()
            .expect("typed tx-not-found response must be protocol-valid");
        assert!(!response.ok);
        assert!(response.result.is_none());
        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("rpc_tx_not_found")
        );
        let expected_message = format!("rpc tx failed: transaction `{tx_id}` has no receipt");
        assert_eq!(
            response.error.as_ref().map(|error| error.message.as_str()),
            Some(expected_message.as_str())
        );

        let missing_state = root.with_extension("missing-state");
        let _ = fs::remove_dir_all(&missing_state);
        let local_fault = postfiat_node::tx_finality(postfiat_node::TxFinalityQueryOptions {
            data_dir: missing_state,
            tx_id,
            audit_block_log: false,
        })
        .expect_err("missing node state must fail");
        assert_eq!(local_fault.kind(), std::io::ErrorKind::NotFound);
        assert!(!postfiat_node::tx_finality_error_is_transaction_not_found(
            &local_fault
        ));
        let local_fault = rpc_dispatch::rpc_tx_finality_error(local_fault);
        let (local_fault_code, _) = rpc_dispatch::rpc_dispatch_error_response_parts(&local_fault);
        assert_eq!(local_fault_code, "rpc_error");

        let generic = rpc_dispatch::rpc_tx_finality_error(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "corrupt finality index",
        ));
        let (generic_code, generic_message) =
            rpc_dispatch::rpc_dispatch_error_response_parts(&generic);
        assert_eq!(generic_code, "rpc_error");
        assert_eq!(generic_message, "rpc tx failed: corrupt finality index");
        fs::remove_dir_all(root).expect("remove typed tx-absence fixture");
    }

    #[test]
    fn owned_objects_rpc_dispatch_keeps_typed_cursor_refusal_codes() {
        for code in [
            postfiat_node::OWNED_OBJECTS_CURSOR_MALFORMED,
            postfiat_node::OWNED_OBJECTS_CURSOR_OWNER_MISMATCH,
            postfiat_node::OWNED_OBJECTS_CURSOR_ASSET_MISMATCH,
            postfiat_node::OWNED_OBJECTS_CURSOR_INVALID_OBJECT_ID,
            postfiat_node::OWNED_OBJECTS_FOREIGN_OWNER_KEY,
        ] {
            let error = format!("rpc owned_objects failed: {code}: refused");
            assert_eq!(
                rpc_dispatch::rpc_dispatch_error_response_parts(&error),
                (code, error.as_str())
            );
        }
    }

    #[test]
    fn atomic_swap_quote_rpc_preserves_typed_market_binding_codes() {
        for code in [
            "wrong_market_envelope",
            "wrong_nav_epoch",
            "nav_pair_not_supported",
        ] {
            let error = std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                postfiat_node::AtomicSwapFeeQuoteErrorDetail::new(code, "typed rejection"),
            );
            let (observed_code, message) = atomic_swap_fee_quote_rpc_error(error);
            assert_eq!(observed_code, code);
            assert!(message.contains("typed rejection"), "{message}");
        }

        let (generic_code, _) = atomic_swap_fee_quote_rpc_error(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "untyped failure",
        ));
        assert_eq!(generic_code, "rpc_atomic_swap_fee_quote_failed");
    }

    #[test]
    fn rpc_serve_rejects_oversized_request_lines_before_parse() {
        let at_limit = format!("{}\n", "x".repeat(MAX_RPC_REQUEST_BYTES));
        validate_rpc_serve_request_line(&at_limit).expect("request at limit");

        let oversized = format!("{}\n", "x".repeat(MAX_RPC_REQUEST_BYTES + 1));
        let error =
            validate_rpc_serve_request_line(&oversized).expect_err("oversized request line");
        assert!(error.contains("rpc request exceeded"), "{error}");
    }

    #[test]
    fn rpc_serve_internal_failures_do_not_expose_operator_paths() {
        let sensitive =
            "ledger read `/home/operator/private-validator/ledger.json` failed: permission denied";
        for code in [
            "rpc_internal",
            "rpc_server_error",
            "rpc_status_failed",
            "rpc_mempool_status_failed",
            "fastswap_unavailable",
        ] {
            let response = rpc_serve_error_response("path-leak", code, sensitive);
            let message = response.error.expect("error response").message;
            assert!(!message.contains("/home/operator"), "{code}: {message}");
            assert!(!message.contains("ledger.json"), "{code}: {message}");
        }

        let child = rpc_serve_child_error_response("child", sensitive);
        let child_message = child.error.expect("child error response").message;
        assert!(!child_message.contains("/home/operator"), "{child_message}");
        assert!(!child_message.contains("ledger.json"), "{child_message}");

        let typed = rpc_serve_error_response(
            "typed",
            "wrong_nav_epoch",
            "quote epoch 58 does not match active epoch 59",
        );
        assert_eq!(
            typed.error.expect("typed error response").message,
            "quote epoch 58 does not match active epoch 59"
        );
    }

    #[test]
    fn rpc_serve_rejects_public_bind_even_with_legacy_override() {
        let error = validate_rpc_serve_bind_host_with_override("0.0.0.0", false)
            .expect_err("public RPC bind must require an override");
        assert!(error.contains("rpc serve bind host rejected"), "{error}");
        validate_rpc_serve_bind_host_with_override("127.0.0.1", false)
            .expect("localhost RPC bind is allowed");
        let override_error = validate_rpc_serve_bind_host_with_override("0.0.0.0", true)
            .expect_err("a legacy environment override must not expose plaintext RPC");
        assert!(override_error.contains("direct public and wildcard binds are disabled"));
    }

    #[test]
    fn finality_parent_overshoot_is_immediately_typed_as_stale() {
        assert!(rpc_finality_parent_stale_error(
            "validator-0",
            10,
            Some("required-hash"),
            Some("required-root"),
            9,
            "behind-hash",
            "behind-root",
        )
        .is_none());
        assert!(rpc_finality_parent_stale_error(
            "validator-0",
            10,
            Some("required-hash"),
            Some("required-root"),
            10,
            "required-hash",
            "required-root",
        )
        .is_none());
        let (code, message) = rpc_finality_parent_stale_error(
            "validator-0",
            10,
            Some("required-hash"),
            Some("required-root"),
            11,
            "observed-hash",
            "observed-root",
        )
        .expect("overshot parent was allowed to wait");
        assert_eq!(code, "rpc_finality_parent_stale");
        for value in [
            "required-hash",
            "required-root",
            "observed-hash",
            "observed-root",
            "height 10",
            "height 11",
        ] {
            assert!(
                message.contains(value),
                "missing `{value}` from `{message}`"
            );
        }
    }

    #[test]
    fn rpc_serve_child_request_spool_uses_private_directory() {
        let spool_root =
            env::temp_dir().join(format!("postfiat-rpc-spool-root-test-{}", process::id()));
        prepare_rpc_serve_spool_root(&spool_root).expect("prepare RPC spool root");
        let spool_dir = create_rpc_serve_spool_dir(&spool_root, 42).expect("create RPC spool dir");
        let legacy_file =
            env::temp_dir().join(format!("postfiat-rpc-serve-{}-42.json", process::id()));

        assert_ne!(spool_dir, legacy_file);
        assert!(spool_dir.is_dir());
        assert!(spool_dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(
                |name| name.starts_with("postfiat-rpc-serve-") && !name.ends_with(".json")
            ));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = std::fs::metadata(&spool_dir)
                .expect("spool dir metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                mode & 0o077,
                0,
                "spool dir must not grant group/other access"
            );
        }

        std::fs::remove_dir_all(spool_dir).expect("cleanup spool dir");
        std::fs::remove_dir_all(spool_root).expect("cleanup spool root");
    }

    #[test]
    fn rpc_serve_absolute_path_resolves_relative_against_cwd_without_existing() {
        let cwd = env::current_dir().expect("cwd");
        let relative = Path::new(".postfiat-issue-27-does-not-exist/runtime/rpc-spool");
        let resolved = rpc_serve_absolute_path(relative, "--spool-dir").expect("resolve");
        assert!(resolved.is_absolute(), "{}", resolved.display());
        assert!(resolved.starts_with(&cwd), "{}", resolved.display());
        assert!(resolved.ends_with(relative), "{}", resolved.display());

        let absolute = cwd.join("already-absolute");
        let unchanged = rpc_serve_absolute_path(&absolute, "--data-dir").expect("resolve");
        assert_eq!(unchanged, absolute);
    }

    #[test]
    fn rpc_serve_child_response_restores_request_id_on_mismatch() {
        // A worker that cannot read its spooled request answers with the CLI
        // default id in the exact `print_rpc_error` shape; the parent must put
        // the real request id on the wire for that error only.
        let fallback = error_response(
            "local-1",
            "rpc_read_error",
            "rpc request read failed",
            vec![RpcEvent::new(
                "error",
                "rpc_read_error",
                "rpc request failed",
            )],
        );
        let restored = rpc_serve_child_response_with_request_id(fallback, "py-00000001");
        assert_eq!(restored.id, "py-00000001");
        assert!(!restored.ok);
        assert_eq!(
            restored.error.as_ref().map(|error| error.code.as_str()),
            Some("rpc_read_error")
        );
        assert_eq!(
            restored.error.as_ref().map(|error| error.message.as_str()),
            Some("rpc request read failed")
        );
        assert!(
            restored
                .events
                .iter()
                .any(|event| event.subject == "rpc_child_id_mismatch"),
            "{:?}",
            restored.events
        );

        let matching = error_response("py-00000002", "rpc_error", "unchanged", vec![]);
        let untouched = rpc_serve_child_response_with_request_id(matching.clone(), "py-00000002");
        assert_eq!(untouched, matching);

        let matching_success =
            success_response("py-00000003", &serde_json::json!({"height": 7}), vec![])
                .expect("success response");
        let untouched_success =
            rpc_serve_child_response_with_request_id(matching_success.clone(), "py-00000003");
        assert_eq!(untouched_success, matching_success);
    }

    fn assert_rpc_serve_child_mismatch_discarded(response: &RpcResponse, request_id: &str) {
        assert_eq!(response.id, request_id);
        assert!(!response.ok, "{response:?}");
        assert!(response.result.is_none(), "{response:?}");
        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("rpc_child_id_mismatch"),
            "{response:?}"
        );
        assert_eq!(
            response.events,
            vec![RpcEvent::new(
                "rpc_serve",
                "rpc_child_id_mismatch",
                "remote rpc request rejected",
            )]
        );
        response
            .validate_protocol()
            .expect("parent error is protocol valid");
    }

    #[test]
    fn rpc_serve_child_response_rejects_mismatched_success() {
        // A valid `ok: true` worker response for a different request id must
        // not be relabeled as the caller's success.
        let other = success_response(
            "other-id",
            &serde_json::json!({"balance": "1000", "account": "rOther"}),
            vec![RpcEvent::new("rpc", "account_info", "served")],
        )
        .expect("success response");
        other
            .validate_protocol()
            .expect("worker success is protocol valid");
        let response = rpc_serve_child_response_with_request_id(other, "py-00000004");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000004");

        // The fallback id alone does not unlock recovery for a success.
        let fallback_success =
            success_response("local-1", &serde_json::json!({"balance": "1"}), vec![])
                .expect("success response");
        let response = rpc_serve_child_response_with_request_id(fallback_success, "py-00000005");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000005");
    }

    #[test]
    fn rpc_serve_child_response_rejects_mismatched_non_fallback_errors() {
        // An error under some other request id is a different request's
        // answer, not the read-failure fallback.
        let other_error = error_response(
            "other-id",
            "rpc_read_error",
            "rpc request read failed",
            vec![RpcEvent::new(
                "error",
                "rpc_read_error",
                "rpc request failed",
            )],
        );
        let response = rpc_serve_child_response_with_request_id(other_error, "py-00000006");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000006");

        // `local-1` errors that deviate from the exact `print_rpc_error`
        // shape (extra events, mismatched event subject, carried result) are
        // not the fallback either.
        let extra_event = error_response(
            "local-1",
            "rpc_read_error",
            "rpc request read failed",
            vec![
                RpcEvent::new("error", "rpc_read_error", "rpc request failed"),
                RpcEvent::new("rpc", "account_info", "served"),
            ],
        );
        let response = rpc_serve_child_response_with_request_id(extra_event, "py-00000007");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000007");

        let wrong_subject = error_response(
            "local-1",
            "rpc_read_error",
            "rpc request read failed",
            vec![RpcEvent::new("error", "other_code", "rpc request failed")],
        );
        let response = rpc_serve_child_response_with_request_id(wrong_subject, "py-00000008");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000008");

        let mut with_result = error_response(
            "local-1",
            "rpc_read_error",
            "rpc request read failed",
            vec![RpcEvent::new(
                "error",
                "rpc_read_error",
                "rpc request failed",
            )],
        );
        with_result.result = Some(serde_json::json!({"balance": "1"}));
        let response = rpc_serve_child_response_with_request_id(with_result, "py-00000009");
        assert_rpc_serve_child_mismatch_discarded(&response, "py-00000009");
    }

    #[test]
    fn rpc_serve_spool_root_rejects_non_directory() {
        let path = env::temp_dir().join(format!("postfiat-rpc-spool-file-{}", process::id()));
        std::fs::write(&path, b"not a directory").expect("write spool root file");
        let error = prepare_rpc_serve_spool_root(&path).expect_err("reject file spool root");
        assert!(error.contains("not a directory"), "{error}");
        std::fs::remove_file(path).expect("cleanup spool root file");
    }

    #[cfg(unix)]
    #[test]
    fn rpc_serve_spool_root_rejects_symlink() {
        use std::os::unix::fs::symlink;

        let root = env::temp_dir().join(format!("postfiat-rpc-spool-link-test-{}", process::id()));
        let target = root.with_extension("target");
        std::fs::create_dir(&target).expect("create symlink target");
        symlink(&target, &root).expect("create spool symlink");
        let error = prepare_rpc_serve_spool_root(&root).expect_err("reject symlink spool root");
        assert!(error.contains("must not be a symlink"), "{error}");
        std::fs::remove_file(root).expect("cleanup spool symlink");
        std::fs::remove_dir(target).expect("cleanup spool target");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rpc_serve_storage_failures_are_typed_for_operator_recovery() {
        let cases = [
            (28, "capacity_or_inode_exhausted"),
            (30, "read_only_filesystem"),
            (5, "io_failure"),
            (13, "permission_denied"),
        ];
        for (errno, class) in cases {
            let message = rpc_serve_storage_error(
                "fault injection",
                std::io::Error::from_raw_os_error(errno),
            );
            assert!(message.contains(&format!("[{class}]")), "{message}");
            assert!(message.contains("fault injection"), "{message}");
        }
    }

    #[test]
    fn rpc_serve_health_cache_stamp_invalidates_on_state_change() {
        let root = env::temp_dir().join(format!("postfiat-rpc-health-stamp-{}", process::id()));
        std::fs::create_dir(&root).expect("create health stamp root");
        for name in [
            postfiat_storage::MEMPOOL_FILE,
            postfiat_storage::CHAIN_TIP_FILE,
            postfiat_storage::NODE_STATE_FILE,
            postfiat_storage::GOVERNANCE_FILE,
        ] {
            std::fs::write(root.join(name), b"{}\n").expect("write health state file");
        }
        let first_status = rpc_serve_health_stamp(&root, true).expect("initial status stamp");
        let first_mempool = rpc_serve_health_stamp(&root, false).expect("initial mempool stamp");
        std::fs::write(
            root.join(postfiat_storage::MEMPOOL_FILE),
            b"{\"pending\":[]}\n",
        )
        .expect("change mempool state");
        let second_status = rpc_serve_health_stamp(&root, true).expect("changed status stamp");
        let second_mempool = rpc_serve_health_stamp(&root, false).expect("changed mempool stamp");
        assert_ne!(first_status, second_status);
        assert_ne!(first_mempool, second_mempool);
        std::fs::remove_dir_all(root).expect("cleanup health stamp root");
    }

    /// A one-validator transactional chain at height 2, committed by
    /// `apply_batch` (the commit writes the read summary).
    fn read_summary_fixture(label: &str) -> PathBuf {
        let root = env::temp_dir().join(format!(
            "postfiat-read-summary-{label}-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        init_consensus_v2(InitConsensusV2Options {
            data_dir: root.clone(),
            chain_id: format!("read-summary-{label}"),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1000,
            storage_activation_height: Some(1),
        })
        .expect("initialize transactional fixture");
        for _ in 0..2 {
            let batch_file = root.join("transfer.batch.json");
            create_transfer_batch(BatchTransferOptions {
                data_dir: root.clone(),
                key_file: Some(root.join(postfiat_node::FAUCET_KEY_FILE)),
                to: "pfreadsummary00000000000000000000000000001".to_string(),
                amount: 250_000,
                batch_file: batch_file.clone(),
            })
            .expect("build transfer");
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: root.clone(),
                batch_file,
                certificate_file: None,
            })
            .expect("commit transfer");
            assert!(
                receipts.iter().all(|receipt| receipt.accepted),
                "{receipts:?}"
            );
        }
        assert!(root.join("rpc_read_summary.v1").is_file());
        root
    }

    fn redb_file(dir: &Path) -> PathBuf {
        fn find(dir: &Path) -> Option<PathBuf> {
            for entry in fs::read_dir(dir).ok()?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(found) = find(&path) {
                        return Some(found);
                    }
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "redb")
                {
                    return Some(path);
                }
            }
            None
        }
        find(dir).expect("transactional database file")
    }

    /// Review point 5, the common case: the validator holds the database (its
    /// writer lease) and the summary names the tip. `status`, `server_info`
    /// and `fastpay_recovery_committee` answer the current tip at once, with
    /// no earlier report cached, instead of waiting for the lease.
    #[test]
    fn rpc_serve_answers_from_the_summary_at_once_while_the_database_is_held() {
        let root = read_summary_fixture("held");
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()
            .expect("close this process's idle handle");
        let held = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(redb_file(&root))
            .expect("open database file");
        held.try_lock()
            .expect("hold the database as the validator does");
        let started = Instant::now();
        let (status_answer, info_answer, committee_answer) =
            postfiat_storage::transactional::with_writer_lease_deadline(
                Duration::from_millis(250),
                || {
                    (
                        rpc_serve_cached_status(&root, &Mutex::new(RpcServeHealthCache::default())),
                        rpc_serve_server_info(&root, &Mutex::new(RpcServeHealthCache::default())),
                        postfiat_node::fastpay_recovery_committee(&root, None),
                    )
                },
            );
        let elapsed = started.elapsed();
        let (report, hit) = status_answer.expect("status while the database is held");
        assert!(!hit, "a fresh answer, not a cached one");
        assert_eq!(report.block_height, 2);
        let (info, _) = info_answer.expect("server_info while the database is held");
        assert_eq!(info["ledger"]["height"], 2);
        // No FastPay policy on this chain: the committee read answers that,
        // not `storage_writer_busy`.
        let error = committee_answer.expect_err("no FastPay policy");
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported, "{error}");
        assert!(elapsed < Duration::from_millis(250), "waited {elapsed:?}");
        drop(held);
        fs::remove_dir_all(root).expect("cleanup");
    }

    /// Review point 4. A database file replaced in place (same path, inode and
    /// tip, other meta) passes the tip-sidecar binding; `rpc-serve` removes
    /// the old summary when it starts, before it answers anything.
    #[test]
    fn rpc_serve_start_removes_a_summary_of_a_database_replaced_in_place() {
        let root = read_summary_fixture("replaced");
        let copy = root.with_extension("verified");
        assert!(std::process::Command::new("cp")
            .arg("-a")
            .arg(&root)
            .arg(&copy)
            .status()
            .expect("cp")
            .success());
        let genesis = postfiat_storage::NodeStore::new(&copy)
            .read_genesis()
            .expect("genesis");
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()
            .expect("close idle handles");
        postfiat_storage::transactional::verify_existing_generation(
            &copy,
            &genesis.chain_id,
            &postfiat_execution::genesis_hash(&genesis),
        )
        .expect("verify the copy");
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()
            .expect("close idle handles");
        // Restore the verified copy over the live file in place: same inode.
        let live = redb_file(&root);
        fs::write(&live, fs::read(redb_file(&copy)).expect("read copy")).expect("overwrite");
        let (summary, _) = postfiat_node::status_from_rpc_read_summary(&root)
            .expect("summary read")
            .expect("the sidecar binding accepts the old summary");
        let store = status(NodeOptions {
            data_dir: root.clone(),
        })
        .expect("store status");
        let verified = |report: &StatusReport| {
            report
                .storage
                .as_ref()
                .and_then(|storage| storage.last_full_verification_height)
        };
        assert_ne!(verified(&summary), verified(&store), "the condition");

        let port = ports::free_base_port(1);
        let options = node_serving_read_only_options(&root, port, false);
        let ready_file = options.ready_file.clone();
        let server = std::thread::spawn(move || {
            let mut report = Vec::new();
            rpc_serve_with_report(options, &mut report).map(|()| report)
        });
        for _ in 0..500 {
            if ready_file.is_file() || server.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ready_file.is_file(), "rpc-serve must start");
        if let Some((answered, _)) =
            postfiat_node::status_from_rpc_read_summary(&root).expect("summary read")
        {
            assert_eq!(
                verified(&answered),
                verified(&store),
                "rpc-serve started and the summary of the replaced database is answered"
            );
        }
        let reply = send_loopback_rpc(port, &RpcRequest::empty("after-start", "status"));
        assert!(reply.error.is_none(), "{reply:?}");
        server.join().expect("join").expect("rpc-serve");
        fs::remove_dir_all(root).expect("cleanup");
        fs::remove_dir_all(copy).expect("cleanup copy");
    }

    #[test]
    fn rpc_serve_status_cache_expires_after_transactional_commit() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-status-transactional-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        init_consensus_v2(InitConsensusV2Options {
            data_dir: root.clone(),
            chain_id: "rpc-status-transactional".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1000,
            storage_activation_height: Some(1),
        })
        .expect("initialize transactional RPC fixture");
        let recipient_backup = postfiat_rpc_sdk::wallet_backup_from_master_seed(
            "rpc-status-transactional",
            "ab".repeat(32),
            0,
        )
        .unwrap();
        let recipient_key = postfiat_rpc_sdk::derive_wallet_key_pair(&recipient_backup).unwrap();
        let recipient =
            postfiat_crypto_provider::address_from_public_key(&recipient_key.public_key);
        let commit = || {
            let batch_file = root.join("transfer.batch.json");
            create_transfer_batch(BatchTransferOptions {
                data_dir: root.clone(),
                key_file: Some(root.join(postfiat_node::FAUCET_KEY_FILE)),
                to: recipient.clone(),
                amount: 250_000,
                batch_file: batch_file.clone(),
            })
            .expect("build transfer");
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: root.clone(),
                batch_file,
                certificate_file: None,
            })
            .expect("commit transfer");
            assert!(
                receipts.iter().all(|receipt| receipt.accepted),
                "{receipts:?}"
            );
        };
        commit();
        let cache = Mutex::new(RpcServeHealthCache::default());
        let (first, hit) = rpc_serve_cached_status(&root, &cache).expect("prime cache");
        assert!(!hit);
        assert_eq!(first.block_height, 1);
        assert!(postfiat_storage::NodeStore::new(&root)
            .transactional_storage_active()
            .unwrap());
        let stamp = rpc_serve_health_stamp(&root, true).expect("legacy stamp");
        commit();
        assert_eq!(
            rpc_serve_health_stamp(&root, true).unwrap(),
            stamp,
            "transactional commits must exercise unchanged legacy metadata"
        );
        assert_eq!(
            status(NodeOptions {
                data_dir: root.clone()
            })
            .unwrap()
            .block_height,
            2
        );
        let expired = Instant::now() - RPC_SERVE_HEALTH_STAMP_MAX_AGE - Duration::from_secs(1);
        cache.lock().unwrap().status_checked_at = Some(expired);
        let (fresh, hit) = rpc_serve_cached_status(&root, &cache).expect("refresh expired cache");
        assert!(
            !hit,
            "unchanged legacy files must not extend an expired report"
        );
        assert_eq!(fresh.block_height, 2);
        let (cached, hit) = rpc_serve_cached_status(&root, &cache).expect("reuse fresh cache");
        assert!(hit);
        assert_eq!(cached.block_tip_hash, fresh.block_tip_hash);

        cache.lock().unwrap().status_checked_at = Some(expired);
        let genesis_path = root.join(postfiat_storage::GENESIS_FILE);
        let genesis = fs::read(&genesis_path).unwrap();
        fs::write(&genesis_path, b"invalid genesis").unwrap();
        for _ in 0..2 {
            assert!(
                rpc_serve_cached_status(&root, &cache).is_err(),
                "failed refresh must not make an expired report fresh again"
            );
            assert_eq!(cache.lock().unwrap().status_checked_at, Some(expired));
        }
        fs::write(&genesis_path, genesis).unwrap();
        assert!(!rpc_serve_cached_status(&root, &cache).unwrap().1);

        // The sibling process holds the database to commit a block: a second
        // open of the file holds its exclusive lock, as that process would.
        fn database_file(dir: &Path) -> Option<PathBuf> {
            for entry in fs::read_dir(dir).ok()?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(found) = database_file(&path) {
                        return Some(found);
                    }
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "redb")
                {
                    return Some(path);
                }
            }
            None
        }
        let (before_commit, _) =
            rpc_serve_cached_status(&root, &cache).expect("report before commit");
        // The committing process removes the read summary before its database
        // commit, so a read during the commit goes to the store.
        fs::remove_file(root.join("rpc_read_summary.v1")).expect("remove the read summary");
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()
            .expect("close this process's idle handle");
        let held = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(database_file(&root).expect("transactional database file"))
            .expect("open database file");
        held.try_lock()
            .expect("hold the database as the committing process does");
        let two_seconds_old = Instant::now() - Duration::from_secs(2);
        cache.lock().unwrap().status_checked_at = Some(two_seconds_old);
        let started = Instant::now();
        let (during_commit, hit) = rpc_serve_cached_status(&root, &cache)
            .expect("status must answer while the database is held for a commit");
        assert!(hit, "the answer during a commit is the earlier report");
        assert_eq!(during_commit.block_tip_hash, before_commit.block_tip_hash);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the refresh must not wait out the 20 second lease deadline: {:?}",
            started.elapsed()
        );
        assert_eq!(
            cache.lock().unwrap().status_checked_at,
            Some(two_seconds_old),
            "an answer during a commit must not make the earlier report fresh"
        );
        // Past the bound the earlier report is not used: the read fails closed as before.
        cache.lock().unwrap().status_checked_at =
            Some(Instant::now() - RPC_SERVE_STATUS_COMMIT_WINDOW_MAX_AGE - Duration::from_secs(1));
        // With no earlier report at all the read fails closed too.
        let empty = Mutex::new(RpcServeHealthCache::default());
        let (refused, unprimed) = postfiat_storage::transactional::with_writer_lease_deadline(
            Duration::from_millis(250),
            || {
                (
                    rpc_serve_cached_status(&root, &cache),
                    rpc_serve_cached_status(&root, &empty),
                )
            },
        );
        assert!(refused.unwrap_err().contains("storage_writer_busy"));
        assert!(unprimed.unwrap_err().contains("storage_writer_busy"));
        drop(held);
        let (after_commit, hit) =
            rpc_serve_cached_status(&root, &cache).expect("read after the commit");
        assert!(!hit);
        assert_eq!(after_commit.block_height, before_commit.block_height);
        fs::remove_dir_all(root).expect("cleanup transactional RPC fixture");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rpc_serve_event_log_failure_degrades_without_failing_listener_path() {
        let ready_file = env::temp_dir().join(format!(
            "postfiat-rpc-ready-telemetry-test-{}.json",
            process::id()
        ));
        let readiness = Arc::new(Mutex::new(RpcServeReadinessReport {
            schema: "postfiat-rpc-serve-readiness-v1".to_string(),
            ready: true,
            degraded: false,
            node_id: "validator-0".to_string(),
            bind_address: "127.0.0.1:0".to_string(),
            data_dir: "/tmp/data".to_string(),
            data_dir_readable: true,
            spool_dir: "/tmp/spool".to_string(),
            spool_probe_ok: true,
            event_log: Some("/dev/full".to_string()),
            event_log_writable: true,
            local_state_loaded: true,
            listener_bound: true,
            finality_enabled: false,
            finality_topology_available: true,
            finality_key_available: true,
            telemetry_failure_count: 0,
            last_telemetry_error: None,
        }));
        let mut writer = Some(
            std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .expect("open /dev/full"),
        );
        let response = rpc_serve_error_response("telemetry", "test", "test");
        let event = rpc_serve_event(
            "validator-0",
            1,
            "127.0.0.1",
            "telemetry".to_string(),
            "status",
            None,
            None,
            &response,
        );

        write_rpc_serve_event_or_degrade(&mut writer, &event, &ready_file, &readiness);

        assert!(writer.is_none(), "failed telemetry writer must be disabled");
        let readiness = readiness.lock().expect("readiness lock");
        assert!(
            readiness.ready,
            "telemetry failure must not withdraw service readiness"
        );
        assert!(readiness.degraded);
        assert!(!readiness.event_log_writable);
        assert_eq!(readiness.telemetry_failure_count, 1);
        let persisted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&ready_file).expect("read degraded readiness"))
                .expect("parse degraded readiness");
        assert_eq!(persisted["degraded"], true);
        std::fs::remove_file(ready_file).expect("cleanup readiness file");
    }

    #[test]
    fn rpc_serve_classifies_write_errors_for_edge_metrics() {
        let invalid_signature = rpc_serve_error_response(
            "bad-sig",
            "rpc_error",
            "rpc mempool_submit_signed_transfer failed: mempool admission rejected `bad_signature`: signature verification failed",
        );
        let invalid_event = rpc_serve_event(
            "validator-0",
            1,
            "127.0.0.1",
            "bad-sig".to_string(),
            "mempool_submit_signed_transfer",
            Some(RpcServeMempoolSubmitCounters {
                peer_count: 1,
                total_count: 1,
                active_count: 0,
            }),
            None,
            &invalid_signature,
        );
        assert_eq!(
            invalid_event.error_class.as_deref(),
            Some("invalid_signature")
        );

        let duplicate = rpc_serve_error_response(
            "duplicate",
            "rpc_error",
            "rpc mempool_submit_signed_transfer failed: transaction `abc` is already pending",
        );
        let duplicate_event = rpc_serve_event(
            "validator-0",
            2,
            "127.0.0.1",
            "duplicate".to_string(),
            "mempool_submit_signed_transfer",
            Some(RpcServeMempoolSubmitCounters {
                peer_count: 2,
                total_count: 2,
                active_count: 0,
            }),
            None,
            &duplicate,
        );
        assert_eq!(
            duplicate_event.error_class.as_deref(),
            Some("duplicate_transaction")
        );

        let disallowed = rpc_serve_error_response(
            "disallowed",
            "rpc_method_not_allowed",
            "rpc method `mempool_submit_transfer` is not enabled",
        );
        let disallowed_event = rpc_serve_event(
            "validator-0",
            3,
            "127.0.0.1",
            "disallowed".to_string(),
            "mempool_submit_transfer",
            None,
            None,
            &disallowed,
        );
        assert_eq!(
            disallowed_event.error_class.as_deref(),
            Some("method_not_allowed")
        );
        let events = vec![invalid_event, duplicate_event, disallowed_event];
        assert_eq!(rpc_serve_error_class_count(&events, "invalid_signature"), 1);
        assert_eq!(
            rpc_serve_error_class_count(&events, "duplicate_transaction"),
            1
        );
        assert_eq!(
            rpc_serve_error_class_count(&events, "method_not_allowed"),
            1
        );

        let rate_limited = rpc_serve_error_response(
            "rate-limited",
            "rpc_mempool_submit_rate_limited",
            "peer `127.0.0.1` exceeded mempool_submit_signed_transfer limit 1",
        );
        assert_eq!(
            rpc_serve_error_class("mempool_submit_signed_transfer", &rate_limited).as_deref(),
            Some("mempool_submit_rate_limited")
        );
        let global_rate_limited = rpc_serve_error_response(
            "global-rate-limited",
            "rpc_mempool_submit_global_rate_limited",
            "rpc serve exceeded mempool_submit_signed_transfer total limit 1",
        );
        assert_eq!(
            rpc_serve_error_class("mempool_submit_signed_transfer", &global_rate_limited)
                .as_deref(),
            Some("mempool_submit_global_rate_limited")
        );
        let orchard_rate_limited = rpc_serve_error_response(
            "orchard-rate-limited",
            "rpc_orchard_batch_create_rate_limited",
            "peer `127.0.0.1` exceeded Orchard batch-create limit 1",
        );
        assert_eq!(
            rpc_serve_error_class("shield_batch_orchard", &orchard_rate_limited).as_deref(),
            Some("orchard_batch_create_rate_limited")
        );
        let orchard_concurrency_limited = rpc_serve_error_response(
            "orchard-concurrency-limited",
            "rpc_orchard_batch_create_concurrency_limited",
            "rpc serve exceeded Orchard batch-create concurrent verifier limit 1",
        );
        assert_eq!(
            rpc_serve_error_class("shield_batch_orchard", &orchard_concurrency_limited).as_deref(),
            Some("orchard_batch_create_concurrency_limited")
        );
        let orchard_not_public_safe = rpc_serve_error_response(
            "orchard-not-public-safe",
            "rpc_orchard_batch_create_not_public_safe",
            "remote Orchard batch creation requires action_json, not action_file",
        );
        assert_eq!(
            rpc_serve_error_class("shield_batch_orchard", &orchard_not_public_safe).as_deref(),
            Some("orchard_batch_create_not_public_safe")
        );
        let child_timeout =
            rpc_serve_child_error_response("child-timeout", "rpc serve child timed out after 0 ms");
        assert_eq!(
            rpc_serve_error_class("status", &child_timeout).as_deref(),
            Some("rpc_child_timeout")
        );
        for (code, expected_class) in [
            ("rpc_finality_parent_stale", "finality_parent_stale"),
            ("rpc_finality_parent_not_ready", "finality_parent_not_ready"),
            (
                "rpc_finality_parent_wait_failed",
                "finality_parent_wait_failed",
            ),
        ] {
            let response = rpc_serve_error_response("typed", code, "bounded failure");
            assert_eq!(
                rpc_serve_error_class(
                    "mempool_submit_signed_atomic_swap_transaction_finality",
                    &response,
                )
                .as_deref(),
                Some(expected_class),
                "error code {code} fell through to a signed-input class"
            );
        }
        let request_too_large = rpc_serve_error_response(
            "remote-4",
            "rpc_request_too_large",
            "rpc request exceeded 65536 bytes",
        );
        let request_too_large_event = rpc_serve_event(
            "validator-0",
            4,
            "127.0.0.1",
            "remote-4".to_string(),
            "invalid",
            None,
            None,
            &request_too_large,
        );
        assert_eq!(
            request_too_large_event.error_class.as_deref(),
            Some("request_too_large")
        );

        let state = Arc::new(Mutex::new(RpcServeMempoolSubmitState::default()));
        assert_eq!(
            record_rpc_serve_mempool_submit_attempt(&state, "127.0.0.1")
                .expect("first counter")
                .peer_count,
            1
        );
        let counters =
            record_rpc_serve_mempool_submit_attempt(&state, "127.0.0.1").expect("second counter");
        assert_eq!(counters.peer_count, 2);
        assert_eq!(counters.total_count, 2);
        assert_eq!(counters.active_count, 0);
    }

    #[test]
    fn rpc_serve_metrics_include_direct_connection_saturation() {
        let mut result = serde_json::json!({"schema": "postfiat-node-metrics-v1"});
        merge_rpc_serve_runtime_metrics(
            &mut result,
            RpcServeRuntimeMetricsSnapshot {
                active_connections: 48,
                active_connection_limit: 64,
                peak_active_connections: 63,
                accepted_connection_count: 100,
            },
        );
        assert_eq!(result["rpc"]["active_connections"], 48);
        assert_eq!(result["rpc"]["active_connection_limit"], 64);
        assert_eq!(result["rpc"]["active_connection_utilization_ppm"], 750_000);
        assert_eq!(result["rpc"]["peak_active_connections"], 63);
        assert_eq!(result["rpc"]["accepted_connection_count"], 100);
    }

    #[test]
    fn rpc_serve_orchard_worker_counter_enforces_concurrency() {
        let state = Arc::new(Mutex::new(RpcServeMempoolSubmitState::default()));
        let (_first_guard, active_count) = try_acquire_rpc_serve_active_orchard_worker(&state, 1)
            .expect("first active Orchard worker");
        assert_eq!(active_count, 1);
        let second_error = try_acquire_rpc_serve_active_orchard_worker(&state, 1)
            .expect_err("second active Orchard worker must be rejected");
        assert!(
            second_error.contains("concurrent verifier limit 1"),
            "{second_error}"
        );
        drop(_first_guard);
        let (_third_guard, active_count) = try_acquire_rpc_serve_active_orchard_worker(&state, 1)
            .expect("worker slot released after guard drop");
        assert_eq!(active_count, 1);
    }

    #[test]
    fn rpc_serve_orchard_batch_create_policy_is_gated() {
        assert!(!rpc_serve_method_allowed(
            "shield_batch_orchard",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "shield_batch_orchard",
            false,
            false,
            true
        ));
        assert!(!rpc_serve_method_allowed(
            "apply_shield_batch",
            false,
            false,
            true
        ));
        assert!(!rpc_serve_method_allowed(
            "mempool_submit_signed_transfer_finality",
            true,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "mempool_submit_signed_transfer_finality",
            false,
            true,
            false
        ));
        assert!(!rpc_serve_method_allowed(
            "shield_batch_finality",
            true,
            false,
            true
        ));
        assert!(rpc_serve_method_allowed(
            "shield_batch_finality",
            false,
            true,
            false
        ));
        assert!(!rpc_serve_method_allowed(
            RPC_FINALITY_TIMEOUT_VOTE_METHOD,
            true,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            RPC_FINALITY_TIMEOUT_VOTE_METHOD,
            false,
            true,
            false
        ));

        let public_request = RpcRequest::empty("orchard-json", "shield_batch_orchard")
            .with_param("action_json", "{}")
            .expect("action json param");
        validate_rpc_serve_orchard_batch_create_request(&public_request)
            .expect("public Orchard batch-create shape");

        let file_request = RpcRequest::empty("orchard-file", "shield_batch_orchard")
            .with_param("action_file", "/tmp/action.json")
            .expect("action file param")
            .with_param("batch_file", "/tmp/batch.json")
            .expect("batch file param");
        let file_error = validate_rpc_serve_orchard_batch_create_request(&file_request)
            .expect_err("remote file-backed Orchard request rejected");
        assert!(
            file_error.contains("inline JSON, not client file paths"),
            "{file_error}"
        );

        let deposit_public_request =
            RpcRequest::empty("orchard-deposit-json", "shield_batch_orchard_deposit")
                .with_param("deposit_json", "{}")
                .expect("deposit json param");
        validate_rpc_serve_orchard_batch_create_request(&deposit_public_request)
            .expect("public Orchard deposit batch-create shape");

        let deposit_file_request =
            RpcRequest::empty("orchard-deposit-file", "shield_batch_orchard_deposit")
                .with_param("deposit_file", "/tmp/deposit.json")
                .expect("deposit file param")
                .with_param("batch_file", "/tmp/batch.json")
                .expect("batch file param");
        let deposit_file_error =
            validate_rpc_serve_orchard_batch_create_request(&deposit_file_request)
                .expect_err("remote file-backed Orchard deposit request rejected");
        assert!(
            deposit_file_error.contains("inline JSON, not client file paths"),
            "{deposit_file_error}"
        );

        let client_path_request = RpcRequest::empty("orchard-client-path", "shield_batch_orchard")
            .with_param("action_json", "{}")
            .expect("action json param")
            .with_param("batch_file", "/tmp/client-selected-batch.json")
            .expect("batch file param");
        let path_error = validate_rpc_serve_orchard_batch_create_request(&client_path_request)
            .expect_err("remote client-selected batch path rejected");
        assert!(
            path_error.contains("server-controlled batch spool"),
            "{path_error}"
        );
    }

    #[test]
    fn rpc_serve_allows_navswap_planner_read_methods() {
        assert!(rpc_serve_method_allowed(
            "market_ops_status",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "vault_bridge_status",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "navcoin_bridge_routes",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "navcoin_bridge_packet",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "navcoin_bridge_claims",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "navcoin_bridge_supply_status",
            false,
            false,
            false
        ));
        assert!(rpc_serve_method_allowed(
            "navcoin_bridge_receipt_replay",
            false,
            false,
            false
        ));
    }

    #[test]
    fn rpc_owned_sign_accepts_bounded_gzip_transport_without_changing_payload() {
        let order_json = r#"{"order":{"inputs":[],"outputs":[]},"owner_pubkey_hex":"abcd","owner_signature_hex":"1234"}"#;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder
            .write_all(order_json.as_bytes())
            .expect("gzip write");
        let encoded = BASE64_STANDARD.encode(encoder.finish().expect("gzip finish"));
        let compressed = RpcRequest::empty("owned-compressed", "owned_sign")
            .with_param("order_json_gzip_base64", encoded)
            .expect("compressed param");
        assert_eq!(
            rpc_owned_sign_order_json(&compressed, false).expect("compressed order"),
            order_json
        );

        let legacy = RpcRequest::empty("owned-legacy", "owned_sign")
            .with_param("order_json", order_json)
            .expect("legacy param");
        assert_eq!(
            rpc_owned_sign_order_json(&legacy, false).expect("legacy order"),
            order_json
        );
    }

    /// Single-node fixture with one committed transfer and one conflicting
    /// (same sender sequence, different amount) signed transfer that was
    /// never committed.
    fn committed_transfer_replay_fixture(label: &str) -> (PathBuf, String, String, String) {
        let root = env::temp_dir().join(format!(
            "postfiat-finality-replay-{label}-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init replay fixture");
        let recipient_backup =
            postfiat_rpc_sdk::wallet_backup_from_master_seed("postfiat-local", "5b".repeat(32), 0)
                .expect("recipient wallet backup");
        let recipient_key = postfiat_rpc_sdk::derive_wallet_key_pair(&recipient_backup)
            .expect("recipient wallet key");
        let recipient =
            postfiat_crypto_provider::address_from_public_key(&recipient_key.public_key);

        let committed_batch_file = root.join("committed.batch.json");
        let committed_batch = create_transfer_batch(BatchTransferOptions {
            data_dir: root.clone(),
            key_file: Some(root.join(postfiat_node::FAUCET_KEY_FILE)),
            to: recipient.clone(),
            amount: 250_000,
            batch_file: committed_batch_file.clone(),
        })
        .expect("committed transfer batch");
        // Built from the same pre-commit ledger, so it reuses the committed
        // transfer's sender sequence with different bytes: a genuine conflict.
        let conflicting_batch = create_transfer_batch(BatchTransferOptions {
            data_dir: root.clone(),
            key_file: Some(root.join(postfiat_node::FAUCET_KEY_FILE)),
            to: recipient,
            amount: 125_000,
            batch_file: root.join("conflicting.batch.json"),
        })
        .expect("conflicting transfer batch");
        let committed = committed_batch.transactions[0].clone();
        let conflicting = conflicting_batch.transactions[0].clone();
        assert_eq!(committed.unsigned.sequence, conflicting.unsigned.sequence);
        let committed_tx_id = postfiat_execution::transfer_tx_id(&committed);
        assert_ne!(
            committed_tx_id,
            postfiat_execution::transfer_tx_id(&conflicting)
        );

        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: root.clone(),
            batch_file: committed_batch_file,
            certificate_file: None,
        })
        .expect("apply committed batch");
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");

        (
            root,
            serde_json::to_string(&committed).expect("committed json"),
            serde_json::to_string(&conflicting).expect("conflicting json"),
            committed_tx_id,
        )
    }

    #[test]
    fn finality_submit_retry_after_own_commit_replays_committed_finality() {
        let (root, committed_json, _, committed_tx_id) =
            committed_transfer_replay_fixture("own-commit");

        // The retry's own duplicate check still rejects the resubmission;
        // before the fix this error surfaced to the client.
        let duplicate_error =
            submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
                data_dir: root.clone(),
                signed_transfer_json: committed_json.clone(),
            })
            .expect_err("resubmitting the committed transfer must hit the duplicate check");

        let artifact_dir = root.join("replay-artifacts");
        let response = committed_signed_transfer_finality_replay(
            "replay-after-own-commit",
            &root,
            &committed_json,
            &artifact_dir,
            Instant::now(),
            &duplicate_error.to_string(),
        )
        .expect("committed transfer must produce an idempotent replay")
        .expect("idempotent replay response");
        assert!(response.ok);
        let result = response.result.expect("replay result");
        assert_eq!(result["tx_id"], committed_tx_id);
        assert_eq!(result["idempotent_replay"], true);
        assert_eq!(result["round_ok"], true);
        assert_eq!(result["finality"]["confirmed"], true);
        assert_eq!(result["finality"]["receipt"]["accepted"], true);
        let replay_report: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(artifact_dir.join("rpc-finality-idempotent-replay.json"))
                .expect("replay report artifact"),
        )
        .expect("replay report json");
        assert_eq!(replay_report["tx_id"], committed_tx_id);
        assert_eq!(
            replay_report["suppressed_error"],
            duplicate_error.to_string()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn finality_submit_conflicting_duplicate_still_fails() {
        let (root, _, conflicting_json, _) = committed_transfer_replay_fixture("conflict");

        // A conflicting transfer at the committed sequence is still rejected...
        let conflict_error =
            submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
                data_dir: root.clone(),
                signed_transfer_json: conflicting_json.clone(),
            })
            .expect_err("conflicting duplicate must stay rejected");

        // ...and it must not be replayed as committed finality, so the
        // handler keeps surfacing the original error.
        assert!(
            committed_signed_transfer_finality_replay(
                "replay-conflict",
                &root,
                &conflicting_json,
                &root.join("replay-artifacts"),
                Instant::now(),
                &conflict_error.to_string(),
            )
            .is_none(),
            "a genuinely conflicting duplicate must not be replayed as success"
        );
        let _ = fs::remove_dir_all(root);
    }

    fn recipient_format_rpc_signed_transfer_json(to: &str) -> String {
        let unsigned = postfiat_types::UnsignedTransfer {
            everyday_intent: None,
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: "pf0000000000000000000000000000000000000009".to_string(),
            to: to.to_string(),
            amount: 25,
            fee: 64,
            sequence: 1,
            orchard_deposit_binding: None,
        };
        serde_json::to_string(&postfiat_types::SignedTransfer {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: "cd".repeat(16),
            signature_hex: "ef".repeat(16),
        })
        .expect("signed transfer json")
    }

    #[test]
    fn signed_submit_rpc_rejects_malformed_recipients_with_typed_codes() {
        let root = env::temp_dir().join(format!(
            "postfiat-recipient-format-rpc-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("initialize recipient format RPC fixture");
        // The finality submit path requires the file to exist at startup; the
        // destination precheck rejects before any finality round reads it.
        fs::write(root.join("topology.json"), "{}").expect("write placeholder topology");
        let valid = "pfb385030ad80e5f7a59ec93b71f11055e9ccb9230";
        let checksummed = "pfb385030Ad80e5F7a59EC93b71f11055E9cCb9230";
        let wrong_checksum = "pfB385030Ad80e5F7a59EC93b71f11055E9cCb9230";
        let cases = [
            (
                "mempool_submit_signed_transfer",
                "pfrecipient",
                "invalid_recipient_address",
            ),
            (
                "mempool_submit_signed_transfer_finality",
                checksummed,
                "noncanonical_recipient_address",
            ),
            (
                "mempool_submit_signed_transfer",
                wrong_checksum,
                "invalid_recipient_checksum",
            ),
        ];
        let rpc_port = ports::free_base_port(1);
        let ready_file = root.join("readiness/recipient-format-rpc.json");
        let server_root = root.clone();
        let max_requests = cases.len();
        let server = std::thread::spawn(move || {
            rpc_serve(RpcServeOptions {
                data_dir: server_root.clone(),
                spool_dir: server_root.join("runtime/rpc-spool"),
                ready_file: server_root.join("readiness/recipient-format-rpc.json"),
                bind_host: "127.0.0.1".to_string(),
                port: rpc_port,
                max_requests,
                timeout_ms: 10_000,
                child_timeout_ms: 10_000,
                event_log: None,
                allow_mempool_submit: true,
                allow_mempool_submit_finality: true,
                allow_orchard_batch_create: false,
                allow_private_action_admission: false,
                owned_lane_enabled: false,
                finality_topology_file: server_root.join("topology.json"),
                finality_key_file: server_root.join(VALIDATOR_KEYS_FILE),
                finality_proposal_key_file: None,
                finality_signer_socket: None,
                finality_artifact_root: server_root.join("finality-artifacts"),
                finality_timeout_ms: 10_000,
                finality_send_retries: 0,
                finality_retry_backoff_ms: 0,
                finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                finality_quorum_early_full_propagation: false,
                max_mempool_submit_per_peer: 8,
                max_mempool_submit_total: 32,
                max_orchard_batch_create_per_peer: 2,
                max_orchard_batch_create_total: 8,
                max_orchard_batch_create_concurrent: 1,
                max_child_dispatch_concurrent: 8,
                max_child_dispatch_per_peer: 4,
                keep_alive: false,
                rpc_profile: RpcServeProfile::Standard,
                max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
            })
            .expect("serve recipient format loopback RPC")
        });
        for _ in 0..200 {
            if ready_file.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            ready_file.is_file(),
            "recipient format RPC did not become ready"
        );

        for (index, (method, to, expected_code)) in cases.iter().enumerate() {
            let response = send_loopback_rpc(
                rpc_port,
                &RpcRequest::empty(format!("recipient-format-{index}"), *method)
                    .with_param(
                        "signed_transfer_json",
                        recipient_format_rpc_signed_transfer_json(to),
                    )
                    .expect("signed transfer param"),
            );
            assert!(!response.ok, "{method} {to}: {response:?}");
            let error = response.error.expect("typed RPC error");
            assert_eq!(
                error.code, *expected_code,
                "{method} {to}: {}",
                error.message
            );
            assert!(error.message.contains("transfer.to"), "{}", error.message);
        }
        server.join().expect("join recipient format RPC");
        let mempool = NodeStore::new(&root).read_mempool().expect("mempool");
        assert!(
            mempool.pending.is_empty(),
            "rejected transfers must not be stored"
        );

        // The local CLI RPC path maps the admission error to the same codes.
        for (to, expected_code) in [
            ("pfrecipient", "invalid_recipient_address"),
            (checksummed, "noncanonical_recipient_address"),
            (wrong_checksum, "invalid_recipient_checksum"),
        ] {
            let error = postfiat_node::submit_signed_transfer_json_to_mempool(
                SignedTransferJsonSubmitOptions {
                    data_dir: root.clone(),
                    signed_transfer_json: recipient_format_rpc_signed_transfer_json(to),
                },
            )
            .expect_err("malformed recipient admitted");
            let message = format!("rpc mempool_submit_signed_transfer failed: {error}");
            let (code, _) = rpc_dispatch::rpc_dispatch_error_response_parts(&message);
            assert_eq!(code, expected_code, "{message}");
        }
        assert!(postfiat_node::recipient_address_error_code(valid).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn account_rpc_result_adds_checksummed_display_without_changing_fields() {
        let account =
            postfiat_types::Account::new("pfb385030ad80e5f7a59ec93b71f11055e9ccb9230", 42, None);
        let result = rpc_dispatch::account_rpc_result(&account).expect("account result");
        let legacy = serde_json::to_value(&account).expect("legacy account json");
        for (key, value) in legacy.as_object().expect("legacy object") {
            assert_eq!(result.get(key), Some(value), "{key}");
        }
        assert_eq!(
            result["address_checksummed"],
            "pfb385030Ad80e5F7a59EC93b71f11055E9cCb9230"
        );
        assert_eq!(
            result.as_object().expect("object").len(),
            legacy.as_object().expect("object").len() + 1
        );

        for key in ["pfrecipient", "pfB385030Ad80e5F7a59EC93b71f11055E9cCb9230"] {
            let result =
                rpc_dispatch::account_rpc_result(&postfiat_types::Account::new(key, 0, None))
                    .expect("account result");
            assert!(result.get("address_checksummed").is_none(), "{key}");
        }
    }

    /// A one-validator chain with three blocks of transfers and one validator
    /// registry update record, for the `server_info` comparison.
    fn server_info_fixture(label: &str) -> PathBuf {
        let root = env::temp_dir().join(format!("postfiat-server-info-{label}-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: root.clone(),
            chain_id: "server-info-in-process-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init server_info fixture");
        for block in 0..3 {
            postfiat_node::submit_transfer_to_mempool(postfiat_node::TransferOptions {
                data_dir: root.clone(),
                key_file: Some(root.join(postfiat_node::FAUCET_KEY_FILE)),
                to: format!("pf{:040x}", block + 7),
                amount: 1_000,
            })
            .expect("pending transfer");
            let batch_file = root.join(format!("server-info-{block}.batch.json"));
            create_mempool_batch(MempoolBatchOptions {
                data_dir: root.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 1,
            })
            .expect("mempool batch");
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: root.clone(),
                batch_file,
                certificate_file: None,
            })
            .expect("apply batch");
            assert!(
                receipts.iter().all(|receipt| receipt.accepted),
                "{receipts:?}"
            );
        }
        let store = postfiat_storage::NodeStore::new(&root);
        let genesis = store.read_genesis().expect("genesis");
        let mut governance = store.read_governance().expect("governance");
        governance.validator_registry_updates.push(
            serde_json::from_value(serde_json::json!({
                "schema": "postfiat-validator-registry-update-v1",
                "update_id": "server-info-fixture-update",
                "chain_id": genesis.chain_id,
                "genesis_hash": postfiat_execution::genesis_hash(&genesis),
                "protocol_version": genesis.protocol_version,
                "instance_id": "server-info-fixture",
                "proposal_id": "server-info-fixture",
                "certificate_id": "server-info-fixture",
                "proposer": "validator-0",
                "validators": ["validator-0"],
                "quorum": 1,
                "support": ["validator-0"],
                "votes": [],
                "activation_height": 3,
                "previous_registry_root": "aa".repeat(48),
                "new_registry_root": "bb".repeat(48),
                "operation": "rotate_key",
                "subject_node_id": "validator-0"
            }))
            .expect("registry update record"),
        );
        store
            .write_governance(&governance)
            .expect("write governance");
        root
    }

    fn merge_test_server_info_capabilities(result: &mut serde_json::Value) {
        merge_rpc_serve_server_info_capabilities(
            result,
            false,
            false,
            false,
            false,
            &postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "server-info-in-process-test".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            4,
            16,
        );
    }

    /// rpc-serve's in-process `server_info` answers with the same fields,
    /// types and values as the `rpc --method server_info` computation its child
    /// process used to run (status and metrics over the whole history), except
    /// `storage`: it describes the store handle that computed the status,
    /// which is now rpc-serve's own (its counters differ on redb by design).
    #[test]
    fn server_info_in_process_matches_the_child_answer() {
        let root = server_info_fixture("matches");

        let started = Instant::now();
        let mut child_answer =
            rpc_dispatch::rpc_server_info(root.clone()).expect("child server_info");
        let child_elapsed = started.elapsed();
        merge_test_server_info_capabilities(&mut child_answer);

        let health_cache = Mutex::new(RpcServeHealthCache::default());
        let started = Instant::now();
        let (mut in_process, cache_hit) =
            rpc_serve_server_info(&root, &health_cache).expect("in-process server_info");
        let in_process_elapsed = started.elapsed();
        assert!(!cache_hit);
        merge_test_server_info_capabilities(&mut in_process);
        eprintln!(
            "server_info computation on the fixture: child path {child_elapsed:?}, in-process {in_process_elapsed:?}"
        );

        assert_eq!(in_process["ledger"]["height"], serde_json::json!(3));
        assert_eq!(
            child_answer["validators"]["registry_update_count"],
            serde_json::json!(1)
        );
        let child_fields = child_answer.as_object().expect("child object");
        let in_process_fields = in_process.as_object().expect("in-process object");
        assert_eq!(
            child_fields.keys().collect::<Vec<_>>(),
            in_process_fields.keys().collect::<Vec<_>>()
        );
        for (field, value) in child_fields {
            if field == "storage" {
                continue;
            }
            assert_eq!(&in_process_fields[field], value, "field `{field}` differs");
        }
        // `storage` is the cached status report's: rpc-serve's own handle.
        let cached = health_cache.lock().expect("health cache");
        assert_eq!(
            in_process_fields["storage"],
            serde_json::to_value(&cached.status.as_ref().expect("cached status").storage)
                .expect("storage json")
        );
        assert_eq!(
            cached
                .registry_update_count
                .as_ref()
                .map(|(_, count)| count.clone()),
            Some(Ok(1))
        );
        drop(cached);

        let _ = fs::remove_dir_all(root);
    }

    /// A failed registry-count read keeps the answer and reports the failure:
    /// `metrics.ok` false, a null count, and the
    /// `server_info_metrics_unavailable` warning.
    #[test]
    fn server_info_in_process_reports_a_failed_registry_count() {
        let root = server_info_fixture("failed-count");
        let health_cache = Mutex::new(RpcServeHealthCache::default());
        let (healthy, _) =
            rpc_serve_server_info(&root, &health_cache).expect("in-process server_info");
        assert_eq!(healthy["metrics"]["ok"], serde_json::json!(true));
        // The count is read with the cached status; seed a failed read for the
        // same report.
        {
            let mut cache = health_cache.lock().expect("health cache");
            let checked_at = cache.status_checked_at.expect("refreshed");
            cache.registry_update_count = Some((
                checked_at,
                Err("rpc server_info metrics failed: governance read refused".to_string()),
            ));
        }
        let (result, cache_hit) =
            rpc_serve_server_info(&root, &health_cache).expect("in-process server_info");
        assert!(cache_hit);
        assert_eq!(result["metrics"]["ok"], serde_json::json!(false));
        assert_eq!(
            result["validators"]["registry_update_count"],
            serde_json::Value::Null
        );
        assert_eq!(
            result["warnings"][0]["code"],
            serde_json::json!("server_info_metrics_unavailable")
        );
        assert_eq!(result["ledger"], healthy["ledger"]);
        let _ = fs::remove_dir_all(root);
    }

    /// `status` serves a fresh cached status without the `server_info` count:
    /// the startup seed (a status, no count) is served, and a `status` refresh
    /// reads no count. `server_info` refreshes both together whenever its
    /// count is not from the cached status's refresh.
    #[test]
    fn status_cache_does_not_need_the_server_info_count() {
        let root = server_info_fixture("status-cache");
        let seeded = status(NodeOptions {
            data_dir: root.clone(),
        })
        .expect("seed status");
        let seeded_at = Instant::now();
        // The startup seed of rpc_serve_runtime: a status and no count.
        let health_cache = Mutex::new(RpcServeHealthCache {
            status: Some(seeded.clone()),
            status_checked_at: Some(seeded_at),
            ..RpcServeHealthCache::default()
        });
        let (served, cache_hit) =
            rpc_serve_cached_status(&root, &health_cache).expect("cached status");
        assert!(cache_hit, "the seeded status is served without a refresh");
        assert_eq!(served, seeded);

        // server_info refreshes status and count together.
        let (_, cache_hit) = rpc_serve_server_info(&root, &health_cache).expect("server_info");
        assert!(!cache_hit, "no count yet, so server_info refreshes");
        {
            let cache = health_cache.lock().expect("health cache");
            let (count_at, count) = cache.registry_update_count.clone().expect("count");
            assert_eq!(Some(count_at), cache.status_checked_at);
            assert_eq!(count, Ok(1));
        }
        assert!(
            rpc_serve_server_info(&root, &health_cache)
                .expect("server_info")
                .1
        );
        assert!(
            rpc_serve_cached_status(&root, &health_cache)
                .expect("status")
                .1
        );

        // An expired status refreshed by `status` alone reads no count; the
        // next server_info then refreshes both again.
        let expired = Instant::now()
            .checked_sub(RPC_SERVE_HEALTH_STAMP_MAX_AGE * 2)
            .expect("expired instant");
        health_cache.lock().expect("health cache").status_checked_at = Some(expired);
        let previous_count_at = health_cache
            .lock()
            .expect("health cache")
            .registry_update_count
            .as_ref()
            .map(|(at, _)| *at);
        let (_, cache_hit) = rpc_serve_cached_status(&root, &health_cache).expect("status refresh");
        assert!(!cache_hit);
        {
            let cache = health_cache.lock().expect("health cache");
            assert_eq!(
                cache.registry_update_count.as_ref().map(|(at, _)| *at),
                previous_count_at,
                "a status refresh does not read the count"
            );
            assert_ne!(cache.status_checked_at, previous_count_at);
        }
        let (_, cache_hit) = rpc_serve_server_info(&root, &health_cache).expect("server_info");
        assert!(
            !cache_hit,
            "the count is not from the cached status's refresh"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rpc_serve_cached_status_stamps_after_slow_read_completes() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-slow-status-stamp-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");

        fn slow_read_status(options: NodeOptions) -> std::io::Result<StatusReport> {
            let report = postfiat_node::read_status(options)?;
            thread::sleep(RPC_SERVE_HEALTH_STAMP_MAX_AGE + Duration::from_millis(50));
            Ok(report)
        }

        let cache = Mutex::new(RpcServeHealthCache::default());
        let (first, hit_first) =
            rpc_serve_cached_status_with(&root, &cache, slow_read_status).expect("slow refresh");
        assert!(!hit_first);
        let (second, hit_second) =
            rpc_serve_cached_status_with(&root, &cache, slow_read_status).expect("immediate hit");
        assert!(
            hit_second,
            "a slow successful refresh must not expire its own health stamp before insertion"
        );
        assert_eq!(first.block_tip_hash, second.block_tip_hash);

        // A delayed refresh that captured an older tip must NOT overwrite a
        // newer cached status published while it was stalled.
        let shared_cache = Arc::new(Mutex::new(RpcServeHealthCache::default()));
        let barrier_cache = Arc::clone(&shared_cache);
        let root_for_slow = root.clone();
        let slow_handle = thread::spawn(move || {
            fn delayed_older_read(options: NodeOptions) -> std::io::Result<StatusReport> {
                let report = postfiat_node::read_status(options)?;
                thread::sleep(Duration::from_millis(200));
                Ok(report)
            }
            rpc_serve_cached_status_with(&root_for_slow, &barrier_cache, delayed_older_read)
        });
        thread::sleep(Duration::from_millis(50));
        let mut newer_report = first.clone();
        newer_report.block_height = first.block_height + 5;
        newer_report.block_tip_hash = "newer-tip-hash".to_string();
        let newer_started = Instant::now();
        {
            let mut guard = shared_cache.lock().expect("lock cache");
            guard.status = Some(newer_report.clone());
            guard.status_started_at = Some(newer_started);
            guard.status_checked_at = Some(newer_started);
        }
        slow_handle
            .join()
            .expect("slow thread")
            .expect("slow read result");
        {
            let guard = shared_cache.lock().expect("lock cache");
            let cached = guard.status.as_ref().expect("cached status");
            assert_eq!(
                cached.block_height, newer_report.block_height,
                "delayed earlier refresh must not overwrite a newer cached height"
            );
            assert_eq!(cached.block_tip_hash, newer_report.block_tip_hash);
            assert_eq!(guard.status_checked_at, Some(newer_started));
        }

        let _ = fs::remove_dir_all(root);
    }
}
