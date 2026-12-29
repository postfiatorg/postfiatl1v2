//! Real loopback transports. The delayed certificate is delivered inside
//! the prepare handler, after binding the proposal and before rebuilding it.
use super::*;
use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context};
use postfiat_types::{
    FastPayRecoveryCommitteeV1, FastPayRecoveryPolicyV1, OwnedObject, OwnedObjectRef,
    OwnedOutputSpec, OwnedTransferCertificateV3,
};

// Avoid 1,200 dedicated forwarding threads in the 25-voter fixture.
// Deliver signed messages straight to the normal verification queues.
pub(in crate::validator_loop) fn broadcast(
    sender: &str,
    dirs: &[PathBuf],
    body: &ValidatorLoopTimeoutBody,
) {
    for dir in dirs {
        let Some(inbox) = lookup_inbox(dir) else {
            continue;
        };
        inbox
            .timeout_votes
            .lock()
            .unwrap()
            .entry(sender.into())
            .or_default()
            .extend(body.votes.iter().cloned());
        if let Some(tc) = &body.certificate {
            inbox
                .certificates
                .lock()
                .unwrap()
                .entry(sender.into())
                .or_default()
                .push_back(tc.clone());
        }
    }
}

pub(crate) fn deliver(dir: &Path, validator: &str, height: u64, view: u64) {
    if height != 2 || view != 0 {
        return;
    }
    let Ok(json) = std::fs::read_to_string(dir.join("delayed.json")) else {
        return;
    };
    postfiat_node::owned_apply_v3(
        NodeOptions {
            data_dir: dir.into(),
        },
        &json,
        validator,
    )
    .unwrap();
    std::fs::write(dir.join("delivered"), b"ok").unwrap();
}

fn configure(net: &LoopTestNet) -> FastPayRecoveryCommitteeV1 {
    let g = NodeStore::new(&net.data_dirs[0]).read_genesis().unwrap();
    let members = net
        .data_dirs
        .iter()
        .enumerate()
        .take(6)
        .map(|(i, dir)| {
            let keys: ValidatorKeyFile =
                serde_json::from_slice(&std::fs::read(dir.join(VALIDATOR_KEYS_FILE)).unwrap())
                    .unwrap();
            (
                format!("validator-{i}"),
                keys.validators[0].public_key_hex.clone(),
            )
        })
        .collect();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
        g.chain_id.clone(),
        postfiat_execution::genesis_hash(&g),
        g.protocol_version,
        1,
        1,
        100,
        members,
    )
    .unwrap();
    for dir in &net.data_dirs {
        let store = NodeStore::new(dir);
        let mut l = store.read_ledger().unwrap();
        l.fastpay_recovery_committees.push(committee.clone());
        l.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
            retired_schemes: Default::default(),
        });
        l.accounts
            .iter_mut()
            .find(|a| a.balance > 10000)
            .unwrap()
            .balance -= 10000;
        l.owned_objects.push(OwnedObject {
            id: "race-input".into(),
            version: 1,
            value: 10000,
            asset: "PFT".into(),
            owner_address: None,
            owner_pubkey_hex: bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[80; 32]).public_key),
        });
        store.write_ledger(&l).unwrap();
    }
    committee
}

fn certify(
    net: &LoopTestNet,
    committee: &FastPayRecoveryCommitteeV1,
    input: OwnedObjectRef,
    nonce: u64,
    values: &[u64],
) -> OwnedTransferCertificateV3 {
    certify_until(net, committee, input, nonce, values, 10)
}

fn certify_until(
    net: &LoopTestNet,
    committee: &FastPayRecoveryCommitteeV1,
    input: OwnedObjectRef,
    nonce: u64,
    values: &[u64],
    expiry: u64,
) -> OwnedTransferCertificateV3 {
    certify_window(net, committee, input, nonce, values, expiry, 10)
}

fn certify_window(
    net: &LoopTestNet,
    committee: &FastPayRecoveryCommitteeV1,
    input: OwnedObjectRef,
    nonce: u64,
    values: &[u64],
    expiry: u64,
    recovery_blocks: u64,
) -> OwnedTransferCertificateV3 {
    let owner = ml_dsa_65_keygen_from_seed(&[80; 32]);
    let mut order = postfiat_types::OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 1,
            expires_at_height: expiry,
            recovery_closes_at_height: expiry + recovery_blocks,
        },
        inputs: vec![input],
        outputs: values
            .iter()
            .enumerate()
            .map(|(i, value)| OwnedOutputSpec {
                owner_pubkey_hex: bytes_to_hex(
                    &ml_dsa_65_keygen_from_seed(&[81 - i as u8; 32]).public_key,
                ),
                value: *value,
                asset: "PFT".into(),
            })
            .collect(),
        fee: 300,
        nonce,
        memos: vec![],
    };
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let signed = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &owner.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        order,
    };
    let json = serde_json::to_string(&signed).unwrap();
    let votes = net
        .data_dirs
        .iter()
        .take(committee.quorum)
        .enumerate()
        .map(|(i, dir)| {
            serde_json::from_str(
                &postfiat_node::owned_sign_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &json,
                    &format!("validator-{i}"),
                )
                .unwrap(),
            )
            .unwrap()
        })
        .collect();
    OwnedTransferCertificateV3 {
        order: signed.order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    }
}

#[test]
#[ignore = "worker for the isolated loopback fixture"]
fn race_worker() {
    let Some(dir) = std::env::var_os("RACE_FIXTURE_DIR").map(PathBuf::from) else {
        return;
    };
    let root = dir.parent().unwrap();
    let topology = root.join("topology.json");
    let timeout = std::env::var("RACE_TIMEOUT").unwrap().parse().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let cfg = loop_config(topology.clone(), 600000, timeout)(&dir);
    let stop = shutdown.clone();
    let looper = thread::spawn(move || run_validator_loop(cfg, &stop).unwrap());
    let stop = shutdown.clone();
    let control = root.join("stop");
    thread::spawn(move || {
        while !control.exists() {
            thread::sleep(Duration::from_millis(50));
        }
        stop.store(true, Ordering::Release);
    });
    crate::transport_runtime::transport_validator_serve_inner(
        dir.clone(),
        topology,
        dir.join(VALIDATOR_KEYS_FILE),
        dir.join("transport-votes"),
        Some("127.0.0.1".into()),
        100000,
        15000,
        None,
        true,
        Some(TransportShieldedVerifierPrewarmReport {
            schema: "postfiat-transport-shielded-verifier-prewarm-v1".into(),
            requested: true,
            total_ms: 0.,
            asset_orchard_swap_verifier_warm: true,
            asset_orchard_swap_verifier_ms: Some(0.),
            asset_orchard_private_egress_verifier_warm: true,
            asset_orchard_private_egress_verifier_ms: Some(0.),
            asset_orchard_private_egress_verifier_breakdown: None,
        }),
        true,
        &mut None,
        &shutdown,
    )
    .unwrap();
    shutdown.store(true, Ordering::Release);
    looper.join().unwrap();
}

struct Processes(Vec<std::process::Child>);
impl Drop for Processes {
    fn drop(&mut self) {
        for process in &mut self.0 {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

fn run(n: usize) {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // On a shared host, verifying the retry and delivering it to every
    // replica can take longer than the ordinary 60 s observation margin.
    // Do not shut down voters in the middle of their precommit checks.
    let delivery = Duration::from_secs(if n == 25 { 240 } else { 60 });
    let mut net = LoopTestNet::sized("delivery", None, n);
    let committee = configure(&net);
    let tx = sign_faucet_transfers(
        &net,
        &(1..=3).map(|i| format!("pf{i:040x}")).collect::<Vec<_>>(),
        1000,
    );
    let all = (0..n).collect::<Vec<_>>();
    let leader = |view| {
        net.index_of(&postfiat_ordering_fast::leader_for_view(&net.validator_ids, 2, view).unwrap())
    };
    let (first, second) = (leader(0), leader(1));
    let q = postfiat_ordering_fast::bft_quorum_threshold(n).unwrap();
    // Exclude both the original proposer and its first successor. Recovery
    // must survive a second omitted proposal before reaching a holder.
    let delayed = (2..n as u64)
        .map(leader)
        .take(n - q + 1)
        .collect::<Vec<_>>();
    assert!(!delayed.contains(&second));
    let timeout = std::env::var("RACE_TIMEOUT").map_or(120000, |s| s.parse::<u64>().unwrap());
    let old = std::env::var_os("RACE_OLD_BINARY");
    let old_holder = old.is_some() && std::env::var_os("RACE_OLD_HOLDER").is_some();
    let mut children = Processes(Vec::new());
    if n == 25 {
        let topology = net.topology_file.clone();
        let cfg = |dir: &Path| {
            let mut cfg = loop_config(topology.clone(), 600000, timeout)(dir);
            cfg.round_timeout_ms = 60000;
            cfg
        };
        for i in 0..n {
            std::fs::write(net.data_dirs[i].join("in-process-timeouts"), b"").unwrap();
            net.start(i, &cfg);
        }
    } else {
        for i in 0..n {
            drop(net.listeners[i].take());
            let mut binary = std::env::current_exe().unwrap();
            if i == if old_holder { delayed[0] } else { first } {
                if let Some(path) = &old {
                    binary = path.into();
                }
            }
            children.0.push(
                std::process::Command::new(binary)
                    .args([
                        "--ignored",
                        "--exact",
                        "validator_loop::tests::race::race_worker",
                        "--nocapture",
                    ])
                    .env("RACE_FIXTURE_DIR", &net.data_dirs[i])
                    .env("RACE_TIMEOUT", timeout.to_string())
                    .spawn()
                    .unwrap(),
            );
        }
    }
    let start = Instant::now();
    while !net.data_dirs.iter().all(|dir| validator_loop_is_live(dir)) {
        assert!(start.elapsed() < Duration::from_secs(20), "startup");
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(250));
    let submit = |single: usize, height: u64, payment: &SignedTransfer| {
        if n == 25 {
            let proposer = net.index_of(
                &postfiat_ordering_fast::leader_for_view(&net.validator_ids, height, 0).unwrap(),
            );
            for i in (0..n)
                .filter(|&i| i != proposer)
                .chain(std::iter::once(proposer))
            {
                submit_locally(&net, i, payment);
            }
        } else {
            submit_locally(&net, single, payment);
        }
    };
    submit(0, 1, &tx[0]);
    assert!(net.wait_all_at_least(&all, 1, delivery), "first block");
    let gap = Instant::now();
    let cert = certify(
        &net,
        &committee,
        OwnedObjectRef {
            id: "race-input".into(),
            version: 1,
        },
        42,
        &[5000, 4700],
    );
    for &i in &delayed {
        std::fs::write(
            net.data_dirs[i].join("delayed.json"),
            serde_json::to_vec(&cert).unwrap(),
        )
        .unwrap();
    }
    thread::sleep(Duration::from_secs(4).saturating_sub(gap.elapsed()));
    let start = Instant::now();
    submit(first, 2, &tx[1]);
    let ok = net.wait_all_at_least(&all, 2, Duration::from_millis(2 * timeout) + delivery);
    let elapsed = start.elapsed();
    let gap_ms = gap.elapsed().as_millis();
    let extensions = all
        .iter()
        .filter(|i| {
            net.events(**i)
                .iter()
                .any(|e| e.to_string().contains("timer_extended"))
        })
        .count();
    let delivered = delayed
        .iter()
        .filter(|i| net.data_dirs[**i].join("delivered").exists())
        .count();
    println!(
        "voters={n} old_leader={} old_holder={old_holder} timeout_ms={timeout} quorum={q} \
         delivered={delivered} extensions={extensions} block_gap_ms={gap_ms} elapsed_ms={} committed={ok}",
        old.is_some() && !old_holder,
        elapsed.as_millis()
    );
    if !ok {
        for &i in &all {
            net.print_events(
                i,
                &[
                    "tick_error",
                    "proposal_failed",
                    "timeout_vote_failed",
                    "view_change",
                ],
            );
        }
    }
    assert!(ok);
    assert_eq!(delivered, n - q + 1);
    // Two leaders start without the payment. A leader that collects it from a peer
    // before its turn proposes at once, so fewer than two may be passed over.
    let view = net.blocks(0)[1].header.view;
    assert!((1..=2).contains(&view), "block finished in view {view}");
    net.assert_no_fork(&all);
    let outputs = postfiat_execution::owned_transfer_output_objects(
        &cert.owner_pubkey_hex,
        42,
        &cert.order.outputs,
    );
    for dir in &net.data_dirs {
        let l = NodeStore::new(dir).read_ledger().unwrap();
        assert!(l.owned_object("race-input").is_none());
        for o in &outputs {
            assert_eq!(l.owned_object(&o.id), Some(o));
        }
    }
    let change = certify(
        &net,
        &committee,
        OwnedObjectRef {
            id: outputs[1].id.clone(),
            version: 1,
        },
        43,
        &[4400],
    );
    let json = serde_json::to_string(&change).unwrap();
    for (i, dir) in net.data_dirs.iter().enumerate() {
        postfiat_node::owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &json,
            &format!("validator-{i}"),
        )
        .unwrap();
    }
    submit(0, 3, &tx[2]);
    assert!(net.wait_all_at_least(&all, 3, delivery), "change");
    net.assert_no_fork(&all);
    let spent = postfiat_execution::owned_transfer_output_objects(
        &change.owner_pubkey_hex,
        43,
        &change.order.outputs,
    );
    for dir in &net.data_dirs {
        let l = NodeStore::new(dir).read_ledger().unwrap();
        assert_eq!(l.owned_object(&outputs[0].id), Some(&outputs[0]));
        assert!(l.owned_object(&outputs[1].id).is_none());
        assert_eq!(l.owned_object(&spent[0].id), Some(&spent[0]));
    }
    println!("voters={n} change committed across all replicas");
    std::fs::write(net.root.join("stop"), b"").unwrap();
    for child in &mut children.0 {
        assert!(child.wait().unwrap().success());
    }
    if old_holder {
        // Its ordinary timeout is needed for the blocking set.
        assert!(elapsed >= Duration::from_millis(timeout));
    } else {
        assert_eq!(extensions, 0);
        assert!(
            elapsed < Duration::from_millis(timeout),
            "the first timer elapsed"
        );
    }
}
#[test]
#[ignore = "loopback network"]
fn race_four() {
    run(4)
}
#[test]
#[ignore = "loopback network"]
fn race_six() {
    run(6)
}
#[test]
#[ignore = "loopback network"]
fn race_twenty_five() {
    run(25)
}

#[test]
fn one_less_than_a_blocking_set_does_not_accelerate() {
    for (n, needed) in [(4, 2), (6, 2), (25, 9)] {
        let q = postfiat_ordering_fast::bft_quorum_threshold(n).unwrap();
        assert!(!blocking_timeouts(n, q, needed - 1));
        assert!(blocking_timeouts(n, q, needed));
    }
}

#[test]
fn relay_without_local_transaction_still_obeys_extension_and_backoff() {
    assert!(early_timeout_relay(None, false, 120_000));
    assert!(!early_timeout_relay(None, true, 120_000));
    assert!(!early_timeout_relay(
        Some(Duration::from_secs(60)),
        false,
        120_000
    ));
    assert!(acceleration_ready(0, Duration::ZERO));
    for (view, seconds) in [(1, 1), (2, 2), (3, 4), (4, 8), (u64::MAX, 8)] {
        let limit = Duration::from_secs(seconds);
        assert!(!acceleration_ready(view, limit - Duration::from_millis(1)));
        assert!(acceleration_ready(view, limit));
    }
}

#[test]
fn voting_rule2_idle_restart_recovers_fastpay_from_peers() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut net = LoopTestNet::sized("certificate-recovery", None, 6);
    let committee = configure(&net);
    let tx = sign_faucet_transfers(
        &net,
        &["pf0000000000000000000000000000000000000001".into()],
        1000,
    );
    let config = loop_config(net.topology_file.clone(), 600000, 30000);
    net.start_all(&config);
    submit_locally(&net, 0, &tx[0]);
    assert!(net.wait_all_at_least(&[0, 1, 2, 3, 4, 5], 1, Duration::from_secs(60)));
    let topology = read_topology_file(&net.topology_file).unwrap();
    let peer = topology
        .peers
        .iter()
        .find(|p| p.node_id == "validator-5")
        .unwrap();
    net.stop(5);
    let mut input = OwnedObjectRef {
        id: "race-input".into(),
        version: 1,
    };
    for nonce in 42..47 {
        let cert = certify(
            &net,
            &committee,
            input,
            nonce,
            &[100, 10000 - (nonce - 41) * 400],
        );
        let json = serde_json::to_string(&cert).unwrap();
        for i in 0..5 {
            postfiat_node::owned_apply_v3(
                NodeOptions {
                    data_dir: net.data_dirs[i].clone(),
                },
                &json,
                &format!("validator-{i}"),
            )
            .unwrap();
        }
        let outputs = postfiat_execution::owned_transfer_output_objects(
            &cert.owner_pubkey_hex,
            nonce,
            &cert.order.outputs,
        );
        input = OwnedObjectRef {
            id: outputs[1].id.clone(),
            version: 1,
        };
    }
    // Three peers answer the restarted validator with an unknown ID, an
    // oversized inventory and a real certificate for a different request.
    let mut bad_peers = Vec::new();
    for i in 0..3 {
        net.stop(i);
        let port = topology.peer(&format!("validator-{i}")).unwrap().p2p_port;
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let cert = NodeStore::new(&net.data_dirs[i])
            .read_ledger()
            .unwrap()
            .fastpay_version_fences[0]
            .certificate
            .clone()
            .unwrap();
        bad_peers.push(thread::spawn(move || {
            use std::io::{BufRead, Write};
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline {
                let Ok((mut socket, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut line = String::new();
                if std::io::BufReader::new(&socket)
                    .read_line(&mut line)
                    .is_err()
                {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                if req["schema"] != "postfiat-fastpay-pull-v1"
                    || req["frame"]["from"] != "validator-5"
                {
                    continue;
                }
                let mut reply = serde_json::json!({
                    "schema":req["schema"],"request":req["frame"]["message_id"],
                    "node":format!("validator-{i}"),"inventory":[],"certificates":[]
                });
                let mut done = true;
                match i {
                    0 => reply["request"] = "unknown".into(),
                    1 => reply["node"] = "a".repeat(300_000).into(),
                    _ if req["want"].as_array().unwrap().is_empty() => {
                        reply["inventory"] =
                            serde_json::json!([{"lock":"aa".repeat(48),"digest":"bb".repeat(48)}]);
                        done = false;
                    }
                    _ => reply["certificates"] = serde_json::json!([cert]),
                }
                let _ = writeln!(socket, "{reply}");
                if done {
                    return true;
                }
            }
            false
        }));
    }
    net.listeners[5] = Some(TcpListener::bind(("127.0.0.1", peer.p2p_port)).unwrap());
    net.start(5, &config);
    let start = Instant::now();
    let store = NodeStore::new(&net.data_dirs[5]);
    while store
        .read_ledger()
        .unwrap()
        .owned_object(&input.id)
        .is_none()
    {
        assert!(
            start.elapsed() < Duration::from_secs(45),
            "missing certificate suffix"
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert!(bad_peers.into_iter().all(|t| t.join().unwrap()));
    assert_eq!(net.tip(5), 1);
    assert_eq!(store.read_ledger().unwrap().fastpay_version_fences.len(), 5);
}

#[test]
#[ignore = "requires two release builds"]
fn rolling_validator_payments() {
    if ["POSTFIAT_TEST_HEAD_NODE", "POSTFIAT_TEST_MAIN_NODE"]
        .iter()
        .any(|name| std::env::var_os(name).is_none())
    {
        eprintln!("skipped: set POSTFIAT_TEST_HEAD_NODE and POSTFIAT_TEST_MAIN_NODE to two release builds");
        return;
    }
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let n = if std::env::var_os("POSTFIAT_TEST_SOAK").is_some() {
        25
    } else {
        6
    };
    let mut net = LoopTestNet::sized("roll", None, n);
    let payments = sign_faucet_transfers(
        &net,
        &(1..=if n == 25 { 21 } else { 13 })
            .map(|i| format!("pf{i:040x}"))
            .collect::<Vec<_>>(),
        1000,
    );
    let all = (0..n).collect::<Vec<_>>();
    let topology = read_topology_file(&net.topology_file).unwrap();
    let start = |net: &LoopTestNet, i: usize, new: bool| {
        let binary = std::env::var_os(if new {
            "POSTFIAT_TEST_HEAD_NODE"
        } else {
            "POSTFIAT_TEST_MAIN_NODE"
        })
        .unwrap();
        let dir = &net.data_dirs[i];
        let log = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(net.root.join(format!("{i}.log")))
            .unwrap();
        std::process::Command::new(binary)
            .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
            .env("RAYON_NUM_THREADS", "2")
            .args([
                "transport-validator-node",
                "--unsafe-devnet-file-signer",
                "--unsafe-devnet-json-storage",
                "--data-dir",
            ])
            .arg(dir)
            .arg("--topology")
            .arg(&net.topology_file)
            .arg("--key-file")
            .arg(dir.join(VALIDATOR_KEYS_FILE))
            .arg("--vote-dir")
            .arg(dir.join("transport-votes"))
            .args([
                "--bind-host",
                "127.0.0.1",
                "--heartbeat-ms",
                "3600000",
                "--view-timeout-ms",
                "15000",
                "--max-view-timeout-ms",
                "90000",
                "--round-timeout-ms",
                "30000",
                "--poll-ms",
                "150",
            ])
            .stderr(log)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let ready = |i: usize, p: &mut std::process::Child| {
        let deadline = Instant::now() + Duration::from_secs(60);
        let peer = topology.peer(&format!("validator-{i}")).unwrap();
        loop {
            assert!(p.try_wait().unwrap().is_none(), "validator {i} exited");
            if std::net::TcpStream::connect(("127.0.0.1", peer.p2p_port)).is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "validator {i} startup");
            thread::sleep(Duration::from_millis(100));
        }
    };
    let net_topology = net.topology_file.clone();
    let config = |dir: &Path| {
        let mut c = loop_config(net_topology.clone(), 3_600_000, 45_000)(dir);
        c.poll_ms = 150;
        c.round_timeout_ms = 90_000;
        c
    };
    let mut children = Processes(Vec::new());
    for i in 0..n {
        if n == 25 {
            for marker in ["compact-loopback", "in-process-timeouts"] {
                std::fs::write(net.data_dirs[i].join(marker), b"").unwrap();
            }
            net.start(i, &config);
            thread::sleep(Duration::from_millis(120));
        } else {
            drop(net.listeners[i].take());
            children.0.push(start(&net, i, false));
            ready(i, &mut children.0[i]);
        }
    }
    let mut ids = vec![];
    let epoch = Instant::now();
    let mut payment = |net: &LoopTestNet, offline: Option<usize>| {
        let online = all
            .iter()
            .copied()
            .filter(|i| Some(*i) != offline)
            .collect::<Vec<_>>();
        let payment = &payments[ids.len()];
        let id = if n == 25 {
            let height = net.tip(online[0]) + 1;
            let view = u64::from(offline.is_some());
            let leader = net.index_of(
                &postfiat_ordering_fast::leader_for_view(&net.validator_ids, height, view).unwrap(),
            );
            for &i in &online {
                if i != leader {
                    submit_locally(net, i, payment);
                }
            }
            submit_locally(net, leader, payment)
        } else {
            submit_locally(net, online[0], payment)
        };
        let (height, view) = net
            .wait_tx_everywhere(&online, &id, Duration::from_secs(300))
            .expect("payment");
        println!(
            "elapsed={:?} height={height} view={view} online={} accepted={id}",
            epoch.elapsed(),
            online.len()
        );
        ids.push(id);
        height
    };
    let stop = |p: &mut std::process::Child| {
        assert!(p.try_wait().unwrap().is_none());
        p.kill().unwrap();
        p.wait().unwrap();
    };
    if n == 6 {
        payment(&net, None);
        for (i, new) in (0..6)
            .map(|i| (i, true))
            .chain((0..6).rev().map(|i| (i, false)))
        {
            stop(&mut children.0[i]);
            children.0[i] = start(&net, i, new);
            ready(i, &mut children.0[i]);
            println!("restarted={i} new={new}");
            payment(&net, None);
        }
    } else {
        let mut previous = None;
        let mut outages = 0;
        for round in 0..20 {
            let height = net.tip(0) + 1;
            let leader = net.index_of(
                &postfiat_ordering_fast::leader_for_view(&net.validator_ids, height, 0).unwrap(),
            );
            if outages < 2 && round >= 3 + 8 * outages && previous != Some(leader) {
                println!("stopping leader={leader} height={height}");
                net.stop(leader).expect("leader stopped");
                let h = payment(&net, Some(leader));
                assert!(net.blocks((leader + 1) % n)[h as usize - 1].header.view > 0);
                let peer = topology.peer(&format!("validator-{leader}")).unwrap();
                net.listeners[leader] =
                    Some(TcpListener::bind(("127.0.0.1", peer.p2p_port)).unwrap());
                net.start(leader, &config);
                assert!(net.wait_all_at_least(&all, h, Duration::from_secs(120)));
                println!("leader={leader} caught up at height={h}");
                previous = Some(leader);
                outages += 1;
            } else {
                payment(&net, None);
            }
            thread::sleep(
                Duration::from_secs(90 * (round as u64 + 1)).saturating_sub(epoch.elapsed()),
            );
        }
        assert_eq!(outages, 2);
        assert!(epoch.elapsed() >= Duration::from_secs(1800));
        payment(&net, None);
        assert_eq!(net.stop_all().len(), n);
    }
    for p in &mut children.0 {
        stop(p);
    }
    let tip = NodeStore::new(&net.data_dirs[0]).read_chain_tip().unwrap();
    let receipts = NodeStore::new(&net.data_dirs[0]).read_receipts().unwrap();
    let ledger = NodeStore::new(&net.data_dirs[0]).read_ledger().unwrap();
    for i in all.iter().copied() {
        let store = NodeStore::new(&net.data_dirs[i]);
        assert_eq!(store.read_chain_tip().unwrap(), tip);
        assert!(store.read_ledger().unwrap() == ledger);
        assert!(store.read_receipts().unwrap() == receipts);
    }
    for id in &ids {
        assert!(net.tx_height(0, id).is_some());
    }
    net.assert_no_fork(&all);
    println!(
        "final validators={n} accepted={} height={} root={} elapsed={:?}",
        ids.len(),
        tip.height,
        tip.state_root,
        epoch.elapsed()
    );
}

#[path = "fastpay_settlement.rs"]
mod fastpay_settlement;
