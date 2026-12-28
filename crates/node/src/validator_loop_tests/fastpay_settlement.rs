//! Run npm ci --prefix wallet-proxy and cargo build --release -p postfiat-node first.
//! POSTFIAT_NODE_BIN="$PWD/target/release/postfiat-node" cargo test --release -p postfiat-node \
//!   --bin postfiat-node fastpay_proxy_settlement -- --ignored --nocapture
use super::*;
use postfiat_types::{FastPayFenceOriginV1, FastPayRecoveryDecisionV1};

#[test]
#[ignore = "six live validators, local RPC binaries and wallet proxies"]
fn fastpay_proxy_settlement() {
    let _guard = VALIDATOR_LOOP_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut net = LoopTestNet::create("fastpay-proxy");
    let committee = configure(&net);
    let count = 43; // Offline sender, proxy crash, shared certificate and a burst of forty.
    for dir in &net.data_dirs {
        let store = NodeStore::new(dir);
        let mut ledger = store.read_ledger().unwrap();
        let input = ledger.owned_objects[0].clone();
        let additional = (count - 1) * input.value;
        ledger
            .accounts
            .iter_mut()
            .find(|a| a.balance > additional)
            .unwrap()
            .balance -= additional;
        for n in 1..count {
            ledger.owned_objects.push(OwnedObject {
                id: format!("input-{n}"),
                ..input.clone()
            });
        }
        store.write_ledger(&ledger).unwrap();
    }
    let all: Vec<_> = (0..VALIDATORS).collect();
    // Hold the chain at the first certified height until every proxy has custody.
    let funding = sign_faucet_transfers(&net, &[new_account().address], 1000);
    net.start_all(&loop_config(net.topology_file.clone(), 600_000, 60_000));
    let first_tx = submit_locally(&net, 0, &funding[0]);
    assert!(net.wait_all_at_least(&all, 1, Duration::from_secs(60)));

    net.stop_all();
    let topology = read_topology_file(&net.topology_file).unwrap();
    for i in 0..VALIDATORS {
        let port = topology.peer(&format!("validator-{i}")).unwrap().p2p_port;
        net.listeners[i] = Some(TcpListener::bind(("127.0.0.1", port)).unwrap());
    }
    let before = NodeStore::new(&net.data_dirs[0]).read_ledger().unwrap();
    let certificates: Vec<_> = before
        .owned_objects
        .iter()
        .enumerate()
        .map(|(i, input)| {
            assert_eq!(input.value, 10_000);
            certify_window(
                &net,
                &committee,
                OwnedObjectRef {
                    id: input.id.clone(),
                    version: input.version,
                },
                i as u64 + 1,
                &[9700],
                2,
                17,
            )
        })
        .collect();
    assert_eq!(certificates.len(), count as usize);
    let path = net.root.join("certificates.json");
    std::fs::write(&path, serde_json::to_vec(&certificates).unwrap()).unwrap();

    // Hand off certificates only. All subsequent filings come from the proxy timers.
    net.rpc_listeners.clear();
    let mut driver = std::process::Command::new("node")
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../wallet-proxy/fixtures/fastpay-settlement.js"),
        )
        .arg(&net.root)
        .arg(net.rpc_base_port.to_string())
        .spawn()
        .expect("run wallet proxy settlement driver");
    while !net.root.join("admitted").exists() {
        assert!(driver.try_wait().unwrap().is_none(), "proxy startup failed");
        thread::sleep(Duration::from_millis(50));
    }
    // Give the six local JSON stores a batching interval. An idle heartbeat
    // must also leave room for a stale next-height decision to time out and retry.
    let config = loop_config(net.topology_file.clone(), 12_000, 60_000);
    net.start_all(&|dir| ValidatorLoopConfig {
        poll_ms: 3_000,
        ..config(dir)
    });
    let status = driver.wait().unwrap();
    assert!(status.success(), "proxy driver failed: {status}");
    let tip = net.tip(0);
    assert!(net.wait_all_at_least(&all, tip, Duration::from_secs(30)));
    net.stop_all();
    net.assert_no_fork(&all);

    for dir in &net.data_dirs {
        let store = NodeStore::new(dir);
        let ledger = store.read_ledger().unwrap();
        let receipts = store.read_receipts().unwrap();
        let mut reveals = 0;
        let mut confirmations = 0;
        for receipt in receipts {
            assert!(receipt.accepted, "{}", receipt.code);
            if receipt.tx_id == first_tx {
                continue;
            }
            let fee = match receipt.code.as_str() {
                "fastpay_recovery_certificate_revealed" => {
                    reveals += 1;
                    0
                }
                "fastpay_recovery_confirmed" => {
                    confirmations += 1;
                    300
                }
                code => panic!("unexpected receipt {code}"),
            };
            assert_eq!((receipt.fee_charged, receipt.fee_burned), (fee, fee));
        }
        assert_eq!((reveals, confirmations), (count, count));
        assert_eq!(ledger.fastpay_recovery_reveals.len(), certificates.len());
        assert_eq!(ledger.fastpay_version_fences.len(), certificates.len());
        assert_eq!(ledger.owned_objects.len(), certificates.len());
        for cert in &certificates {
            let order = &cert.order;
            let reveal = ledger
                .fastpay_recovery_reveals
                .iter()
                .find(|r| r.lock_id == order.recovery.lock_id)
                .expect("missing reveal");
            assert!(reveal.revealed_at_height > order.recovery.expires_at_height);
            assert!(reveal.revealed_at_height < order.recovery.recovery_closes_at_height);
            let fence = ledger
                .fastpay_version_fences
                .iter()
                .find(|f| f.lock_id == order.recovery.lock_id)
                .expect("missing settlement");
            assert_eq!(fence.origin, FastPayFenceOriginV1::OrderedRecovery);
            assert!(matches!(
                fence.decision,
                FastPayRecoveryDecisionV1::Confirmed { .. }
            ));
            assert!(fence.decided_at_height >= order.recovery.recovery_closes_at_height);
            let input = &order.inputs[0].id;
            assert_eq!(
                before.owned_object(input).unwrap().owner_pubkey_hex,
                cert.owner_pubkey_hex
            );
            assert!(
                ledger.owned_object(input).is_none(),
                "sender still owns {input}"
            );
            let output = postfiat_execution::owned_transfer_output_objects(
                &cert.owner_pubkey_hex,
                order.nonce,
                &order.outputs,
            )
            .remove(0);
            assert_eq!((output.value, order.fee), (9700, 300));
            assert_ne!(output.owner_pubkey_hex, cert.owner_pubkey_hex);
            assert_eq!(ledger.owned_object(&output.id), Some(&output));
            assert_eq!(
                before.owned_object(input).unwrap().value - output.value,
                order.fee
            );
        }
    }
    let close = certificates[0].order.recovery.recovery_closes_at_height;
    let last_reveal_height = NodeStore::new(&net.data_dirs[0])
        .read_ledger()
        .unwrap()
        .fastpay_recovery_reveals
        .iter()
        .map(|r| r.revealed_at_height)
        .max()
        .unwrap();
    let blocks_left = (close - 1).saturating_sub(last_reveal_height);
    println!(
        "All six validators: 43 ordered settlements, sender -430000, receiver +417100, fees charged and burned 12900 (last reveal height {last_reveal_height}, close {close}, {blocks_left} blocks left)"
    );
}
