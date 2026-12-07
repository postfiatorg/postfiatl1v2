use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use postfiat_node::{init, InitOptions};
use postfiat_rpc_sdk::{
    owned_objects_request, server_info_request, validate_response_kind, verify_bridge_request,
    OwnedObjectsParams, RpcRequest, RpcResponse, RpcResponseKind,
};

fn node_bin() -> &'static str {
    env!("CARGO_BIN_EXE_postfiat-node")
}

fn unique_root() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "postfiat-fastpay-default-rpc-{}-{nanos}",
        std::process::id()
    ))
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .expect("bind ephemeral port")
        .local_addr()
        .expect("ephemeral local address")
        .port()
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if path.metadata().is_ok_and(|metadata| metadata.len() > 0) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {}", path.display());
}

fn spawn_rpc(data_dir: &Path, ready_file: &Path, port: u16, disabled: bool) -> Child {
    spawn_rpc_serving(data_dir, ready_file, port, disabled, 1)
}

fn spawn_rpc_serving(
    data_dir: &Path,
    ready_file: &Path,
    port: u16,
    disabled: bool,
    max_requests: usize,
) -> Child {
    rpc_serve_command(data_dir, ready_file, port, disabled, max_requests)
        .spawn()
        .expect("spawn RPC server")
}

fn rpc_serve_command(
    data_dir: &Path,
    ready_file: &Path,
    port: u16,
    disabled: bool,
    max_requests: usize,
) -> Command {
    let mut command = Command::new(node_bin());
    let spool_dir = data_dir.join("rpc-spool");
    let port = port.to_string();
    let max_requests = max_requests.to_string();
    command.args([
        "rpc-serve",
        "--unsafe-devnet-json-storage",
        "--data-dir",
        data_dir.to_str().expect("data directory UTF-8"),
        "--spool-dir",
        spool_dir.to_str().expect("spool directory UTF-8"),
        "--ready-file",
        ready_file.to_str().expect("ready file UTF-8"),
        "--bind-host",
        "127.0.0.1",
        "--port",
        &port,
        "--max-requests",
        &max_requests,
        "--timeout-ms",
        "10000",
        "--child-timeout-ms",
        "10000",
    ]);
    if disabled {
        command.arg("--disable-owned-lane");
    }
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    command
}

fn rpc_call(port: u16, request: &RpcRequest) -> RpcResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC server");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set RPC timeout");
    serde_json::to_writer(&mut stream, request).expect("write RPC request");
    stream.write_all(b"\n").expect("terminate RPC request");
    stream.flush().expect("flush RPC request");
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .expect("read RPC response");
    serde_json::from_str(&response).expect("decode RPC response")
}

fn assert_server_capability(data_dir: &Path, root: &Path, disabled: bool) {
    let port = free_port();
    let ready = root.join(if disabled {
        "disabled.ready.json"
    } else {
        "default.ready.json"
    });
    let mut child = spawn_rpc(data_dir, &ready, port, disabled);
    wait_for_file(&ready);
    let response = rpc_call(port, &server_info_request("fastpay-capability"));
    assert!(response.ok, "server_info failed: {:?}", response.error);
    let result = response.result.expect("server_info result");
    assert_eq!(result["rpc"]["owned_lane_enabled"], !disabled);
    assert_eq!(result["rpc"]["read_only"], disabled);
    let domain = &result["rpc"]["owned_certificate_domain"];
    assert_eq!(
        domain["schema"],
        postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2
    );
    assert_eq!(domain["chain_id"], "postfiat-fastpay-default-rpc-test");
    assert_eq!(domain["protocol_version"], 1);
    assert_eq!(
        domain["genesis_hash"]
            .as_str()
            .expect("FastPay genesis hash")
            .len(),
        96
    );
    assert_eq!(
        domain["registry_id"]
            .as_str()
            .expect("FastPay registry id")
            .len(),
        96
    );
    let status = child.wait().expect("wait for RPC server");
    assert!(status.success(), "RPC server failed with {status}");
}

#[test]
fn signed_fastpay_rpc_is_enabled_by_default_and_explicitly_disableable() {
    let root = unique_root();
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-fastpay-default-rpc-test".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize RPC test node");

    assert_server_capability(&data_dir, &root, false);
    assert_server_capability(&data_dir, &root, true);

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// Regression for issue #27: `rpc-serve` workers change their working
/// directory to the data directory, so a relative `--data-dir` (and a
/// relative explicit `--spool-dir`) used to make every child-dispatched
/// method fail with "No such file or directory" and answer under the CLI
/// fallback id `local-1` instead of the request id.
#[test]
fn rpc_child_dispatch_works_with_relative_data_and_spool_directories() {
    let root = unique_root();
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-relative-data-dir-test".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize RPC test node");

    let absolute_data_dir = data_dir.to_str().expect("data directory UTF-8");
    let cases: [(&str, &str, Option<&str>); 3] = [
        ("relative data dir, default spool", "node", None),
        ("relative data dir, relative spool", "node", Some("spool")),
        ("absolute data dir, default spool", absolute_data_dir, None),
    ];
    for (label, data_dir_arg, spool_dir_arg) in cases {
        let port = free_port();
        let ready = data_dir.join("readiness/rpc.ready.json");
        let mut command = Command::new(node_bin());
        command
            .current_dir(&root)
            .args(["rpc-serve", "--unsafe-devnet-json-storage", "--data-dir"])
            .arg(data_dir_arg);
        if let Some(spool_dir_arg) = spool_dir_arg {
            command.args(["--spool-dir", spool_dir_arg]);
        }
        let mut child = command
            .args(["--port", &port.to_string(), "--max-requests", "1"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn RPC server");
        wait_for_file(&ready);
        // server_info is answered by an isolated worker, not in-process.
        let request_id = "relative-data-dir-probe";
        let response = rpc_call(port, &server_info_request(request_id));
        let status = child.wait().expect("wait for RPC server");
        assert!(status.success(), "{label}: RPC server failed with {status}");
        assert_eq!(
            response.id, request_id,
            "{label}: response id must echo the request id"
        );
        assert!(response.ok, "{label}: {:?}", response.error);
        assert_eq!(
            response.result.expect("server_info result")["chain_id"],
            "postfiat-relative-data-dir-test",
            "{label}"
        );
        fs::remove_file(&ready).expect("remove readiness file between runs");
    }

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// Regression for issue #160: with no bridge transfer, `verify_bridge`'s
/// report has an empty `latest_transfer_id`. Using it as the event subject
/// made the worker's response fail `rpc-serve`'s protocol check, so the
/// public read always answered `rpc_server_error` "RPC worker failed".
#[test]
fn verify_bridge_answers_over_rpc_serve_without_bridge_transfers() {
    let root = unique_root();
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-verify-bridge-rpc-test".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize RPC test node");

    let port = free_port();
    let ready = root.join("verify-bridge.ready.json");
    let mut child = spawn_rpc(&data_dir, &ready, port, false);
    wait_for_file(&ready);
    let request_id = "verify-bridge-no-transfers";
    let response = rpc_call(port, &verify_bridge_request(request_id));
    let status = child.wait().expect("wait for RPC server");
    assert!(status.success(), "RPC server failed with {status}");

    assert!(response.ok, "verify_bridge failed: {:?}", response.error);
    assert_eq!(response.id, request_id);
    response
        .validate_protocol()
        .expect("verify_bridge response is protocol valid");
    validate_response_kind(&response, RpcResponseKind::VerifyBridge)
        .expect("verify_bridge result validates");
    let result = response.result.as_ref().expect("verify_bridge result");
    assert_eq!(result["transfer_count"], 0);
    assert_eq!(result["latest_transfer_id"], "");

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// The defect class of issue #160 across every public read that takes no
/// parameter: on a fresh node none may build an event from an empty value,
/// which `rpc-serve`'s protocol check would turn into `rpc_server_error`.
#[test]
fn parameterless_public_reads_answer_over_rpc_serve_on_a_fresh_node() {
    const METHODS: &[&str] = &[
        "status",
        "server_info",
        "metrics",
        "ledger",
        "account_tx_index_status",
        "fee",
        "external_lane_info",
        "fx_fix_list",
        "private_readiness",
        "navcoin_bridge_routes",
        "receipts",
        "blocks",
        "validators",
        "manifests",
        "batch_archive",
        "verify_blocks",
        "verify_state",
        "verify_bridge",
        "verify_mempool",
        "verify_shielded",
        "orchard_pool_report",
        "mempool_status",
        "shield_turnstile",
        "bridge_status",
    ];
    let root = unique_root();
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-fresh-reads-rpc-test".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize RPC test node");

    let port = free_port();
    let ready = root.join("fresh-reads.ready.json");
    let mut child = spawn_rpc_serving(&data_dir, &ready, port, false, METHODS.len());
    wait_for_file(&ready);
    let mut failures = Vec::new();
    for method in METHODS {
        let response = rpc_call(port, &RpcRequest::empty(format!("fresh-{method}"), *method));
        if !response.ok {
            failures.push(format!("{method}: {:?}", response.error));
        } else if let Err(error) = response.validate_protocol() {
            failures.push(format!("{method}: {error}"));
        }
    }
    let status = child.wait().expect("wait for RPC server");
    assert!(status.success(), "RPC server failed with {status}");
    assert!(
        failures.is_empty(),
        "fresh-node reads failed: {failures:#?}"
    );

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// Pins the worker-side shape that `rpc-serve` treats as the only recoverable
/// id mismatch: a worker that cannot read its spooled request file answers
/// under the CLI fallback id `local-1` with `ok: false`, no result, and the
/// single `("error", <code>, "rpc request failed")` event. If this shape
/// drifts, the parent's id recovery stops matching it and fails closed.
#[test]
fn rpc_worker_unreadable_request_file_answers_with_fallback_error_shape() {
    let root = unique_root();
    fs::create_dir_all(&root).expect("create RPC test directory");
    let missing_request = root.join("missing-request.json");
    let output = Command::new(node_bin())
        .args(["rpc", "--request-file"])
        .arg(&missing_request)
        .arg("--data-dir")
        .arg(root.join("node"))
        .stdin(Stdio::null())
        .output()
        .expect("run rpc worker");
    assert!(
        !output.status.success(),
        "worker must fail on a missing request file"
    );
    let response: RpcResponse =
        serde_json::from_slice(&output.stdout).expect("worker emits a JSON RPC response");
    response
        .validate_protocol()
        .expect("fallback response is protocol valid");
    assert_eq!(response.id, "local-1");
    assert!(!response.ok);
    assert!(response.result.is_none());
    let error = response.error.as_ref().expect("fallback error");
    assert_eq!(response.events.len(), 1, "{:?}", response.events);
    assert_eq!(response.events[0].event_type, "error");
    assert_eq!(response.events[0].subject, error.code);
    assert_eq!(response.events[0].message, "rpc request failed");

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// `owned_objects` over rpc-serve carries `node_id` and `inventory_revision`
/// only when asked, and the revision only where the
/// owned-lane gate refuses legacy (non-v3) certified applies: those change
/// objects without a FastPay fence, so the revision would not move. Where
/// they are allowed (the default lane) the page says why it is absent.
#[test]
fn owned_objects_revision_only_where_the_owned_lane_refuses_legacy_applies() {
    let root = unique_root();
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-fastpay-default-rpc-test".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize RPC test node");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[83; 32]);
    let request = owned_objects_request(
        "owned-objects-revision",
        OwnedObjectsParams {
            owner_public_key_hex: postfiat_crypto_provider::bytes_to_hex(&owner.public_key),
            asset: None,
            limit: None,
            cursor: None,
            omit_owner_keys: false,
            include_inventory_revision: true,
        },
    );
    let mut default_request = request.clone();
    default_request
        .params
        .as_object_mut()
        .expect("params")
        .remove("include_inventory_revision");
    for disabled in [false, true] {
        let port = free_port();
        let ready = root.join(format!("owned-objects-{disabled}.ready.json"));
        let mut child = spawn_rpc_serving(&data_dir, &ready, port, disabled, 2);
        wait_for_file(&ready);
        // Without the parameter the page has main's shape: none of the fields.
        let default = rpc_call(port, &default_request);
        assert!(default.ok, "owned_objects failed: {:?}", default.error);
        let default = default.result.expect("owned_objects result");
        for field in [
            "node_id",
            "inventory_revision",
            "inventory_revision_unavailable",
        ] {
            assert!(
                default.get(field).is_none(),
                "{field} in a default page: {default}"
            );
        }
        let response = rpc_call(port, &request);
        assert!(response.ok, "owned_objects failed: {:?}", response.error);
        validate_response_kind(&response, RpcResponseKind::OwnedObjects)
            .expect("owned_objects response validates");
        let result = response.result.expect("owned_objects result");
        assert_eq!(result["node_id"], "validator-0");
        if disabled {
            let revision = &result["inventory_revision"];
            assert_eq!(revision["finalized_height"], result["height"]);
            assert_eq!(revision["fastpay_sequence"], 0);
            assert_eq!(revision["incarnation"].as_str().map(str::len), Some(32));
            assert!(result.get("inventory_revision_unavailable").is_none());
        } else {
            assert!(result.get("inventory_revision").is_none(), "{result}");
            assert_eq!(
                result["inventory_revision_unavailable"],
                "legacy_owned_applies_enabled"
            );
        }
        let status = child.wait().expect("wait for RPC server");
        assert!(status.success(), "RPC server failed with {status}");
    }

    fs::remove_dir_all(root).expect("remove RPC test directory");
}

/// The test process plays the validator and holds the real redb writer handle.
/// The separate production rpc-serve process starts its own isolated workers.
#[cfg(target_os = "linux")]
#[test]
fn isolated_receipts_and_status_answer_during_a_validator_commit() {
    use postfiat_node::{
        apply_batch, create_transfer_batch, init_consensus_v2, validator_receipt_reader,
        ApplyBatchOptions, BatchTransferOptions, InitConsensusV2Options,
    };
    use postfiat_rpc_sdk::{receipts_request, status_request};
    let root = unique_root();
    let data_dir = root.join("node");
    let chain_id = "rpc-commit-window";
    init_consensus_v2(InitConsensusV2Options {
        data_dir: data_dir.clone(),
        chain_id: chain_id.into(),
        node_id: "validator-0".into(),
        validator_count: 1,
        activation_height: 1000,
        storage_activation_height: Some(1),
    })
    .unwrap();
    let backup =
        postfiat_rpc_sdk::wallet_backup_from_master_seed(chain_id, "ab".repeat(32), 0).unwrap();
    let key = postfiat_rpc_sdk::derive_wallet_key_pair(&backup).unwrap();
    let to = postfiat_crypto_provider::address_from_public_key(&key.public_key);
    let commit = || {
        let batch_file = root.join("transfer.batch.json");
        create_transfer_batch(BatchTransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(data_dir.join(postfiat_node::FAUCET_KEY_FILE)),
            to: to.clone(),
            amount: 250_000,
            batch_file: batch_file.clone(),
        })
        .unwrap();
        let rows = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].accepted);
        rows[0].clone()
    };
    commit();
    let port = free_port();
    let ready = root.join("rpc.ready.json");
    let mut rpc = spawn_rpc_serving(&data_dir, &ready, port, false, 6);
    wait_for_file(&ready);
    let _reader = validator_receipt_reader::Service::start(&data_dir).unwrap();
    let lease = postfiat_storage::NodeStore::new(&data_dir)
        .transactional_store_lease()
        .unwrap()
        .unwrap();
    let started = Instant::now();
    let latest = commit();
    // Hold the lease past the 20 s production writer-lease deadline, so the
    // reads below answer while a store read would end `storage_writer_busy`.
    thread::sleep(Duration::from_secs(21).saturating_sub(started.elapsed()));
    // Block 2 is fully committed: no journal, tip sidecar and read summary at 2.
    let summary_file = data_dir.join(postfiat_storage::transactional::RPC_READ_SUMMARY_FILE);
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_file).unwrap()).unwrap();
    assert_eq!(summary["meta"]["finalized_height"], 2);
    assert_eq!(
        postfiat_node::read_transactional_tip_sidecar(&data_dir).map(|(height, _)| height),
        Some(2)
    );
    assert!(!data_dir
        .join(postfiat_storage::ORDERED_COMMIT_JOURNAL_FILE)
        .exists());
    // The read summary answers the committed tip without waiting for the lease.
    let asked = Instant::now();
    let current = rpc_call(port, &status_request("status-during-lease"));
    let waited = asked.elapsed();
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    assert!(current.ok, "{:?}", current.error);
    assert_eq!(current.events[0].message, "status queried");
    assert_eq!(current.result.unwrap()["block_height"], 2);

    let lookup = |id: &str, tx: Option<&str>| {
        let reply = rpc_call(port, &receipts_request(id, tx, Some(1)));
        assert!(reply.ok, "{:?}", reply.error);
        assert!(reply.events.iter().any(|event| event
            .message
            .starts_with("receipt snapshot at height 2 block ")));
        reply.result.unwrap()
    };
    let expected = serde_json::json!([latest]);
    assert_eq!(lookup("first-ever-lookup", Some(&latest.tx_id)), expected);
    assert_eq!(lookup("latest", None), expected);
    assert_eq!(
        lookup("unknown", Some("missing-transaction")),
        serde_json::json!([])
    );
    assert!(started.elapsed() >= Duration::from_secs(20));
    // Fallback after the 2 s lease wait: the typed status cache, at 2 from the summary answer above.
    fs::remove_file(&summary_file).unwrap();
    thread::sleep(Duration::from_millis(1_100)); // past the 1 s fresh-cache window
    let asked = Instant::now();
    let fallback = rpc_call(port, &status_request("status-without-summary"));
    let waited = asked.elapsed();
    assert!(waited >= Duration::from_secs(2), "{waited:?}");
    assert!(fallback.ok, "{:?}", fallback.error);
    assert!(
        fallback.events[0]
            .message
            .starts_with("cached status at height 2 block "),
        "{:?}",
        fallback.events
    );
    assert_eq!(fallback.result.unwrap()["block_height"], 2);
    drop(lease);
    // A fresh store read (the summary is gone), not the typed cache at 2.
    let refreshed = rpc_call(port, &status_request("status-after-lease"));
    assert!(refreshed.ok, "{:?}", refreshed.error);
    assert_eq!(
        refreshed.events[0].message, "status queried",
        "{:?}",
        refreshed.events
    );
    assert_eq!(refreshed.result.unwrap()["block_height"], 2);
    assert!(rpc.wait().unwrap().success());
    drop(_reader);
    fs::remove_dir_all(root).unwrap();
}

/// One committed transfer in a transactional consensus-v2 node, as in the commit-window test.
#[cfg(target_os = "linux")]
fn committed_transactional_node(chain_id: &str) -> (PathBuf, PathBuf) {
    use postfiat_node::{init_consensus_v2, InitConsensusV2Options};
    let root = unique_root();
    let data_dir = root.join("node");
    init_consensus_v2(InitConsensusV2Options {
        data_dir: data_dir.clone(),
        chain_id: chain_id.into(),
        node_id: "validator-0".into(),
        validator_count: 1,
        activation_height: 1000,
        storage_activation_height: Some(1),
    })
    .unwrap();
    commit_transfer(&root, &data_dir, chain_id);
    (root, data_dir)
}

/// One more transfer block through the validator's commit path.
#[cfg(target_os = "linux")]
fn commit_transfer(root: &Path, data_dir: &Path, chain_id: &str) {
    use postfiat_node::{
        apply_batch, create_transfer_batch, ApplyBatchOptions, BatchTransferOptions,
    };
    let backup =
        postfiat_rpc_sdk::wallet_backup_from_master_seed(chain_id, "ab".repeat(32), 0).unwrap();
    let key = postfiat_rpc_sdk::derive_wallet_key_pair(&backup).unwrap();
    let batch_file = root.join("transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.to_path_buf(),
        key_file: Some(data_dir.join(postfiat_node::FAUCET_KEY_FILE)),
        to: postfiat_crypto_provider::address_from_public_key(&key.public_key),
        amount: 250_000,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let rows = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(rows[0].accepted);
}

/// `rpc-serve` removes the read summary at start-up without opening the
/// database, whatever it holds: the current tip's, an older tip's, or one
/// written from another database file. Reads fall back to the store until
/// the next commit. A summary it cannot remove stops start-up, named.
#[cfg(target_os = "linux")]
#[test]
fn rpc_serve_removes_the_read_summary_at_start_up() {
    use postfiat_rpc_sdk::status_request;
    let chain_id = "summary-start-up";
    let (root, data_dir) = committed_transactional_node(chain_id);
    let summary_file = data_dir.join(postfiat_storage::transactional::RPC_READ_SUMMARY_FILE);
    let start = |case: &str| {
        assert!(summary_file.is_file(), "{case}: no summary before start-up");
        let port = free_port();
        let ready = root.join(format!("{case}.ready.json"));
        let mut rpc = spawn_rpc_serving(&data_dir, &ready, port, false, 1);
        wait_for_file(&ready);
        assert!(
            !summary_file.exists(),
            "{case}: the summary survives start-up"
        );
        let reply = rpc_call(port, &status_request(case));
        assert!(reply.ok, "{case}: {:?}", reply.error);
        assert!(rpc.wait().unwrap().success(), "{case}: rpc-serve failed");
    };
    let tip_summary = fs::read(&summary_file).expect("the commit wrote a summary");
    start("current");
    // An older tip's summary: block 1's, with the database at block 2.
    commit_transfer(&root, &data_dir, chain_id);
    fs::write(&summary_file, &tip_summary).unwrap();
    start("older-tip");
    // The current tip's summary, written from another database file: a copy
    // renamed over the live path (new inode, same path and tip).
    commit_transfer(&root, &data_dir, chain_id);
    let tip_summary = fs::read(&summary_file).expect("the commit wrote a summary");
    let summary: serde_json::Value = serde_json::from_slice(&tip_summary).unwrap();
    let db_path = PathBuf::from(summary["db_path"].as_str().expect("db_path"));
    let copy = db_path.with_extension("copy");
    fs::copy(&db_path, &copy).unwrap();
    fs::rename(&copy, &db_path).unwrap();
    start("another-database-file");
    // A directory left at the summary's path cannot be removed: start-up stops
    // and names it.
    fs::create_dir(&summary_file).unwrap();
    let ready = root.join("undeletable.ready.json");
    let rpc = spawn_rpc_serving(&data_dir, &ready, free_port(), false, 1);
    let output = rpc.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "rpc-serve started: {stderr}");
    assert!(!ready.exists());
    assert!(
        stderr.contains(&summary_file.display().to_string()),
        "the error does not name the summary: {stderr}"
    );
    fs::remove_dir_all(root).unwrap();
}

/// The receipt reader takes its snapshot from the validator's handle. If the
/// validator's operation ends during that read, the database must stay open
/// until the snapshot is dropped, or redb releases the file lock under it.
#[cfg(target_os = "linux")]
#[test]
fn held_receipt_snapshot_keeps_the_store_open_after_the_validator_releases_it() {
    use postfiat_storage::transactional::transactional_open_counts_for;
    let (root, data_dir) = committed_transactional_node("snapshot-hold");
    let store = postfiat_storage::NodeStore::new(&data_dir);
    let validator_handle = store.transactional_store_lease().unwrap().unwrap();
    let snapshot = store
        .held_transactional_read_snapshot()
        .unwrap()
        .expect("the validator holds the store");
    let before = transactional_open_counts_for(&data_dir);
    drop(validator_handle);
    assert_eq!(
        transactional_open_counts_for(&data_dir).database_closes,
        before.database_closes,
        "the database closed while a snapshot read was in progress"
    );
    let rows = snapshot
        .receipts_tail(None, 1, 1 << 20, Instant::now() + Duration::from_secs(5))
        .unwrap();
    assert_eq!(rows.len(), 1);
    drop(snapshot);
    assert_eq!(
        transactional_open_counts_for(&data_dir).database_closes,
        before.database_closes + 1
    );
    fs::remove_dir_all(root).unwrap();
}

/// The receipts reply when a reader bound at the validator's address answers
/// every snapshot query with `body` while the test holds the store's lease;
/// the lease is released after two seconds, so a direct read can answer.
#[cfg(target_os = "linux")]
fn receipts_with_snapshot_reply(chain_id: &str, body: &'static [u8]) -> RpcResponse {
    use postfiat_rpc_sdk::receipts_request;
    use std::io::Read;
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    let (root, data_dir) = committed_transactional_node(chain_id);
    let port = free_port();
    let ready = root.join("rpc.ready.json");
    let mut rpc = spawn_rpc_serving(&data_dir, &ready, port, false, 1);
    wait_for_file(&ready);
    let meta = fs::metadata(&data_dir).unwrap();
    // SAFETY: geteuid has no arguments or preconditions.
    let uid = unsafe { libc::geteuid() };
    let name = format!("postfiat.receipts.v1.{uid}.{}.{}", meta.dev(), meta.ino());
    let listener =
        UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap()).unwrap();
    let reader = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut header = [0; 4];
        stream.read_exact(&mut header).unwrap();
        let mut query = vec![0; u32::from_be_bytes(header) as usize];
        stream.read_exact(&mut query).unwrap();
        stream
            .write_all(&(body.len() as u32).to_be_bytes())
            .unwrap();
        stream.write_all(body).unwrap();
    });
    let lease = postfiat_storage::NodeStore::new(&data_dir)
        .transactional_store_lease()
        .unwrap()
        .unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_secs(2));
        drop(lease);
    });
    let reply = rpc_call(port, &receipts_request("snapshot-reply", None, Some(1)));
    release.join().unwrap();
    reader.join().unwrap();
    drop(rpc.kill());
    let _ = rpc.wait();
    fs::remove_dir_all(root).unwrap();
    reply
}

/// A snapshot that is not available now (its deadline, typed or in an older
/// validator's untyped text) falls back to the ordinary bounded direct read,
/// and the event says so.
#[cfg(target_os = "linux")]
#[test]
fn receipt_snapshot_error_falls_back_to_the_direct_read() {
    for (chain, body) in [
        (
            "snapshot-fallback",
            &br#"{"Err":"storage_size_limit: receipt snapshot deadline exhausted"}"#[..],
        ),
        (
            "snapshot-fallback-typed",
            &br#"{"Err":{"kind":"unavailable","message":"receipt snapshot deadline exhausted"}}"#[..],
        ),
    ] {
        let reply = receipts_with_snapshot_reply(chain, body);
        assert!(reply.ok, "{chain}: {:?}", reply.error);
        assert_eq!(reply.result.unwrap().as_array().map(Vec::len), Some(1));
        assert!(
            reply.events.iter().any(|event| event
                .message
                .starts_with("receipts read directly; the validator's snapshot was unavailable")),
            "{chain}: {:?}",
            reply.events
        );
    }
}

/// A storage error the snapshot reports (integrity, corruption) is the answer:
/// it is not replaced by a successful direct read. An older validator's
/// untyped error text counts as such unless it is a known availability text.
#[cfg(target_os = "linux")]
#[test]
fn receipt_snapshot_integrity_error_is_returned_not_replaced_by_a_direct_read() {
    for (chain, body) in [
        (
            "snapshot-integrity-untyped",
            &br#"{"Err":"storage_integrity_failure: authenticated receipt MAC mismatch"}"#[..],
        ),
        (
            "snapshot-integrity-typed",
            &br#"{"Err":{"kind":"fatal","message":"storage_integrity_failure: authenticated receipt MAC mismatch"}}"#[..],
        ),
    ] {
        let reply = receipts_with_snapshot_reply(chain, body);
        assert!(!reply.ok, "{chain}: a direct read replaced the snapshot's integrity error");
        let error = reply.error.unwrap();
        assert!(error.message.contains("storage_integrity_failure"), "{chain}: {error:?}");
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn everyday_public_key_read_requests() {
    use postfiat_node::{
        init_chain_from_genesis_file, GenesisFaucetKeyTarget, InitFromGenesisFileOptions,
    };
    use postfiat_types::{
        root_accounts::{ChainHash, EVERYDAY},
        Genesis,
    };

    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let everyday = postfiat_rpc_sdk::root_accounts::EverydayBackup::generate().unwrap();
    let key = postfiat_crypto_provider::bytes_to_hex(&everyday.restore().unwrap().public_key);
    assert_eq!(key.len(), EVERYDAY.public_key_len() * 2);
    let requests = [
        ("owned_objects", "owner_public_key_hex"),
        ("fastswap_objects", "owner_pubkey"),
        ("fastpay_fee_quote", "owner_pubkey_hex"),
    ];
    for enabled in [false, true] {
        let data_dir = root.join(format!("chain-{enabled}"));
        let genesis_file = root.join("genesis.json");
        let mut genesis = Genesis::new_with_validator_count("owner-read-test", 4);
        genesis.root_account_hash = enabled.then_some(ChainHash::Sha3_384);
        fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
        init_chain_from_genesis_file(
            InitFromGenesisFileOptions {
                data_dir: data_dir.clone(),
                node_id: "validator-0".into(),
                genesis_file,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(
                root.join(format!("test-account-{enabled}")),
            ),
        )
        .unwrap();
        let registry: postfiat_node::ValidatorRegistry =
            serde_json::from_slice(&fs::read(data_dir.join("validator_registry.json")).unwrap())
                .unwrap();
        use postfiat_crypto_provider::hex_to_bytes;
        use postfiat_types::{
            FastSwapChainDomainV1, FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1,
            FastSwapCommitteeV1, FastSwapOpaqueHashV1, FastSwapValidatorV1,
        };
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1(
                        hex_to_bytes(&postfiat_execution::genesis_hash(&genesis))
                            .unwrap()
                            .try_into()
                            .unwrap(),
                    ),
                    protocol_version: genesis.protocol_version,
                },
                fastswap_schema_version: 1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1([0; 48]),
                validator_count: 4,
                quorum: 3,
            },
            validators: registry
                .validators
                .into_iter()
                .map(|v| FastSwapValidatorV1 {
                    validator_id: v.node_id,
                    public_key: hex_to_bytes(&v.public_key_hex).unwrap(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().unwrap();
        let store = postfiat_storage::NodeStore::new(&data_dir);
        let mut ledger = store.read_ledger().unwrap();
        ledger.fastswap_committees.push(committee);
        ledger.fastswap_activation_height = Some(1);
        store.write_ledger(&ledger).unwrap();
        let port = free_port();
        let ready = root.join(format!("ready-{enabled}"));
        let mut server = spawn_rpc_serving(&data_dir, &ready, port, false, requests.len());
        wait_for_file(&ready);
        let responses = requests.map(|(method, field)| {
            let request = RpcRequest::empty("read", method)
                .with_param(field, &key)
                .unwrap();
            (method, rpc_call(port, &request))
        });
        assert!(server.wait().unwrap().success());
        let outcomes = responses.map(|(method, r)| (method, r.ok, r.error));
        assert!(
            outcomes.iter().all(|(_, ok, _)| *ok == enabled),
            "{outcomes:?}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn request_file_profile_follows_effective_data_dir() {
    use postfiat_node::{
        init_chain_from_genesis_file, GenesisFaucetKeyTarget, InitFromGenesisFileOptions,
    };
    use postfiat_types::{
        root_accounts::{ChainHash, EVERYDAY},
        Genesis,
    };
    let parent = unique_root();
    fs::create_dir_all(&parent).unwrap();
    let chain = parent.join("root-profile");
    let legacy = parent.join("legacy");
    for (data_dir, enabled) in [(&chain, true), (&legacy, false)] {
        let mut genesis = Genesis::new_with_validator_count("file-read-test", 1);
        genesis.root_account_hash = enabled.then_some(ChainHash::Sha3_384);
        let file = parent.join("genesis.json");
        fs::write(&file, serde_json::to_vec(&genesis).unwrap()).unwrap();
        init_chain_from_genesis_file(
            InitFromGenesisFileOptions {
                data_dir: data_dir.clone(),
                node_id: "validator-0".into(),
                genesis_file: file,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(
                parent.join(format!("test-account-{enabled}")),
            ),
        )
        .unwrap();
    }
    let path = parent.join("request.json");
    for (effective, fallback, ok) in [
        (&chain, None, true),
        (&chain, Some(&legacy), true),
        (&legacy, Some(&chain), false),
    ] {
        let req = RpcRequest::empty("file", "fastpay_fee_quote")
            .with_param("data_dir", effective)
            .unwrap()
            .with_param("owner_pubkey_hex", "ab".repeat(EVERYDAY.public_key_len()))
            .unwrap();
        fs::write(&path, serde_json::to_vec(&req).unwrap()).unwrap();
        let mut cmd = Command::new(node_bin());
        cmd.args(["rpc", "--unsafe-devnet-json-storage", "--request-file"])
            .arg(&path);
        if let Some(dir) = fallback {
            cmd.arg("--data-dir").arg(dir);
        }
        let out = cmd.output().unwrap();
        let response: RpcResponse = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(response.ok, ok, "{:?}", response.error);
    }
    fs::remove_dir_all(parent).unwrap();
}

#[cfg(feature = "new-devnet-accounts")]
mod root_profile_fastpay_tests {
    use super::*;
    use postfiat_crypto_provider::{
        bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
        signature, MlDsa65KeyPair,
    };
    use postfiat_execution::{
        execute_fastpay_recovery_decision_v2,
        fastlane_primary::execute_fastlane_primary_transaction, genesis_hash,
        owned_deposit_object_id, owned_transfer_v3_signing_bytes, owned_unwrap_v3_signing_bytes,
        record_fastpay_recovery_reveal_v2, validate_owned_transfer_v3_admission,
        validate_owned_unwrap_v3_admission, FastPayRecoveryVerificationContext, OwnedTransferError,
        OWNED_TRANSFER_CONTEXT_V3, OWNED_UNWRAP_CONTEXT_V3,
    };
    use postfiat_node::{
        admit_fastlane_primary_to_mempool, apply_batch, create_mempool_batch,
        create_mempool_batch_with_max_bytes_retaining_pending, fastpay_rpc_v2::*,
        init_chain_from_genesis_file, submit_signed_transfer_json_to_mempool, transfer_fee_quote,
        verify_mempool, ApplyBatchOptions, GenesisFaucetKeyTarget, InitFromGenesisFileOptions,
        MempoolBatchOptions, NodeOptions, SignedTransferJsonSubmitOptions, TransferFeeQuoteOptions,
    };
    use postfiat_rpc_sdk::root_accounts::{
        cosign_owned_deposit, sign_control, sign_everyday_transaction, sign_fastpay_guard, Domain,
        EverydayBackup, Operation, RootBackup,
    };
    use postfiat_storage::NodeStore;
    use postfiat_types::{
        root_accounts::{everyday_lane_context, ChainHash, RootAddress, EVERYDAY, ROOT},
        *,
    };

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn rpc_call_long(port: u16, request: &RpcRequest) -> RpcResponse {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect RPC server");
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .expect("set RPC read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(60)))
            .expect("set RPC write timeout");
        serde_json::to_writer(&mut stream, request).expect("write RPC request");
        stream.write_all(b"\n").expect("terminate RPC request");
        stream.flush().expect("flush RPC request");
        let mut response = String::new();
        BufReader::new(stream)
            .read_line(&mut response)
            .expect("read RPC response");
        serde_json::from_str(&response).expect("decode RPC response")
    }

    fn spawn_rpc_serve_mode(
        data_dir: &Path,
        ready_file: &Path,
        port: u16,
        max_requests: usize,
    ) -> ChildGuard {
        let mut command = Command::new(node_bin());
        let spool_dir = data_dir.join("rpc-spool");
        let port = port.to_string();
        let max_requests = max_requests.to_string();
        command.args([
            "rpc-serve",
            "--unsafe-devnet-json-storage",
            "--allow-mempool-submit",
            "--data-dir",
            data_dir.to_str().expect("data dir UTF-8"),
            "--spool-dir",
            spool_dir.to_str().expect("spool dir UTF-8"),
            "--ready-file",
            ready_file.to_str().expect("ready file UTF-8"),
            "--bind-host",
            "127.0.0.1",
            "--port",
            &port,
            "--max-requests",
            &max_requests,
            "--timeout-ms",
            "60000",
            "--child-timeout-ms",
            "60000",
        ]);
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let child = ChildGuard(command.spawn().expect("spawn rpc-serve"));
        wait_for_file(ready_file);
        child
    }

    fn copy_dir_recursive(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir_recursive(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }

    fn make_committee_members(count: usize) -> Vec<(String, MlDsa65KeyPair)> {
        (0..count)
            .map(|i| {
                (
                    format!("member-{i:03}"),
                    ml_dsa_65_keygen_from_seed(&[i as u8; 32]),
                )
            })
            .collect()
    }

    fn build_committee(
        genesis: &Genesis,
        members: &[(String, MlDsa65KeyPair)],
        valid_from_height: u64,
        valid_through_height: u64,
    ) -> FastPayRecoveryCommitteeV1 {
        FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(genesis),
            genesis.protocol_version,
            1,
            valid_from_height,
            valid_through_height,
            members
                .iter()
                .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
                .collect(),
        )
        .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_signed_reveal(
        key: &EverydayBackup,
        committee: &FastPayRecoveryCommitteeV1,
        members: &[(String, MlDsa65KeyPair)],
        inputs: Vec<OwnedObjectRef>,
        outputs_count: usize,
        memos: Vec<PaymentMemo>,
        valid_from_height: u64,
        expires_at_height: u64,
        recovery_closes_at_height: u64,
        vote_count: usize,
    ) -> FastLanePrimaryTransactionV1 {
        let public = bytes_to_hex(&key.restore().unwrap().public_key);
        let cert_domain = committee.certificate_domain();
        let total = inputs.len() as u64;
        assert!(total >= outputs_count as u64 && outputs_count >= 1);
        let mut outputs: Vec<OwnedOutputSpec> = (0..outputs_count - 1)
            .map(|_| OwnedOutputSpec {
                owner_pubkey_hex: public.clone(),
                asset: "PFT".into(),
                value: 1,
            })
            .collect();
        outputs.push(OwnedOutputSpec {
            owner_pubkey_hex: public,
            asset: "PFT".into(),
            value: total - (outputs_count as u64 - 1),
        });
        let mut order = OwnedTransferOrderV3 {
            domain: cert_domain,
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height,
                expires_at_height,
                recovery_closes_at_height,
            },
            inputs,
            outputs,
            fee: 0,
            nonce: 29,
            memos,
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let order_json = serde_json::to_vec(&order).unwrap();
        let signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(key, 2, "fastpay-transfer", &order_json).unwrap(),
        )
        .unwrap();
        let message = owned_transfer_v3_signing_bytes(&order);
        let votes = members[..vote_count]
            .iter()
            .map(|(id, k)| OwnedTransferVote {
                validator_id: id.clone(),
                signature_hex: bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &k.private_key,
                        &message,
                        OWNED_TRANSFER_CONTEXT_V3,
                    )
                    .unwrap(),
                ),
            })
            .collect();
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                    order,
                    owner_pubkey_hex: signed.owner_pubkey_hex,
                    owner_signature_hex: signed.owner_signature_hex,
                    votes,
                }),
            },
        }
    }

    fn sign_ordinary_transfer(
        data_dir: &Path,
        genesis: &Genesis,
        root: &RootBackup,
        key: &EverydayBackup,
        receiver: &str,
        sequence: Option<u64>,
    ) -> SignedTransfer {
        let quote = postfiat_node::retry_admission_version(|| {
            transfer_fee_quote(TransferFeeQuoteOptions {
                data_dir: data_dir.to_path_buf(),
                from: root.address.to_string(),
                to: receiver.to_string(),
                amount: 10,
                sequence,
                memo_type: None,
                memo_format: None,
                memo_data: None,
            })
        })
        .unwrap();
        postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
            postfiat_rpc_sdk::WalletAccount::Appointed {
                backup: key,
                owner: root.address,
                epoch: 2,
                chain_id: &genesis.chain_id,
                genesis_hash: &genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
            },
            postfiat_rpc_sdk::WalletSignTransferFields {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
                to: receiver.to_string(),
                amount: 10,
                fee: quote.minimum_fee,
                sequence: quote.sequence,
            },
        )
        .unwrap()
    }

    fn submit_ordinary_transfer(
        data_dir: &Path,
        genesis: &Genesis,
        root: &RootBackup,
        key: &EverydayBackup,
        receiver: &str,
    ) {
        let signed = sign_ordinary_transfer(data_dir, genesis, root, key, receiver, None);
        submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: data_dir.to_path_buf(),
            signed_transfer_json: serde_json::to_string(&signed).unwrap(),
        })
        .unwrap();
    }

    fn setup_seeded_root_chain(
        root_dir: &Path,
        name: &str,
        validator_count: u32,
        committee_members: &[(String, MlDsa65KeyPair)],
        input_count: usize,
    ) -> (
        PathBuf,
        Genesis,
        Domain,
        RootBackup,
        EverydayBackup,
        FastPayRecoveryCommitteeV1,
        Vec<OwnedObjectRef>,
        String,
    ) {
        let data_dir = root_dir.join(name);
        let mut genesis = Genesis::new_with_validator_count("root-fastpay-test", validator_count);
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        let domain = Domain {
            chain_id: genesis.chain_id.clone(),
            chain_hash: ChainHash::Sha3_384,
            genesis: hex_to_bytes(&genesis_hash(&genesis))
                .unwrap()
                .try_into()
                .unwrap(),
            protocol_version: genesis.protocol_version,
        };
        let genesis_file = root_dir.join(format!("{name}-genesis.json"));
        fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
        let backup_file = root_dir.join(format!("{name}-root.json"));
        init_chain_from_genesis_file(
            InitFromGenesisFileOptions {
                data_dir: data_dir.clone(),
                node_id: "validator-0".into(),
                genesis_file,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(backup_file.clone()),
        )
        .unwrap();
        let root: RootBackup = serde_json::from_slice(&fs::read(backup_file).unwrap()).unwrap();
        let key = EverydayBackup::generate().unwrap();
        let public = bytes_to_hex(&key.restore().unwrap().public_key);
        let store = NodeStore::new(&data_dir);
        let mut ledger = store.read_ledger().unwrap();
        let appointment = key.consent(&domain, root.address, 0).unwrap();
        for (height, control) in [
            (
                1,
                sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500),
            ),
            (2, sign_fastpay_guard(&root, &domain, 1, true, 0)),
        ] {
            let tx = serde_json::from_slice(&control.unwrap()).unwrap();
            let receipt =
                postfiat_execution::execute_asset_transaction(&genesis, &mut ledger, &tx, height);
            assert!(receipt.accepted, "{receipt:?}");
        }
        let committee = build_committee(&genesis, committee_members, 1, 50);
        let inputs: Vec<OwnedObjectRef> = (0..input_count)
            .map(|i| OwnedObjectRef {
                id: format!("{i:096x}"),
                version: 1,
            })
            .collect();
        ledger.owned_objects = inputs
            .iter()
            .map(|input| OwnedObject {
                value: 1,
                id: input.id.clone(),
                version: input.version,
                asset: "PFT".into(),
                owner_pubkey_hex: public.clone(),
                owner_address: Some(root.address.to_string()),
            })
            .collect();
        ledger.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
        ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
            retired_schemes: Default::default(),
        });
        store.write_ledger(&ledger).unwrap();
        let receiver = RootBackup::generate(&domain).unwrap().address.to_string();
        for _ in 0..5 {
            submit_ordinary_transfer(&data_dir, &genesis, &root, &key, &receiver);
            let path = data_dir.join("setup-batch.json");
            create_mempool_batch(MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: path.clone(),
                max_transactions: 1,
            })
            .unwrap();
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: path,
                certificate_file: None,
            })
            .unwrap();
            assert!(receipts[0].accepted, "{receipts:?}");
        }
        (
            data_dir, genesis, domain, root, key, committee, inputs, receiver,
        )
    }

    fn build_owned_deposit_tx(
        genesis: &Genesis,
        domain: &Domain,
        source: &RootBackup,
        source_key: &EverydayBackup,
        epoch: u64,
        sequence: u64,
        destination_owner_pubkey: Vec<u8>,
        nonce: [u8; 32],
    ) -> FastLanePrimaryTransactionV1 {
        let source_pk = source_key.restore().unwrap().public_key;
        let deposit = OwnedDepositV1 {
            domain: FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                protocol_version: genesis.protocol_version,
            },
            source_address: source.address.to_string(),
            source_pubkey: source_pk,
            sequence,
            fee_pft: 1,
            destination_owner_pubkey,
            asset: "PFT".into(),
            amount_atoms: 50,
            valid_through_height: 20,
            nonce,
        };
        postfiat_rpc_sdk::wallet_sign_owned_deposit(
            postfiat_rpc_sdk::WalletAccount::Appointed {
                backup: source_key,
                owner: source.address,
                epoch,
                chain_id: &genesis.chain_id,
                genesis_hash: &genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
            },
            deposit,
        )
        .unwrap()
    }

    /// T1: In-lane, a guarded account uses its everyday key alone for transfers,
    /// unwraps, recovery reveals and cancel decisions. A valid 29,792 B SLH-DSA
    /// tail signed by the account's matching root key is refused with
    /// OwnerAuthFailed and rejected by the FastPay v2 decoder.
    #[test]
    fn guarded_account_in_lane_uses_everyday_key_only() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(4);
        let (dir, genesis, domain, _faucet_root, _faucet_key, committee, _faucet_inputs, _receiver) =
            setup_seeded_root_chain(&root_dir, "t1", 2, &members, 0);
        let store = NodeStore::new(&dir);
        let mut ledger = store.read_ledger().unwrap();
        let policy = ledger.fastpay_recovery_policy.clone().unwrap();
        let cert_domain = committee.certificate_domain();

        // Provision a guarded account whose actual root key pair is held by this test.
        let root_kp = signature::root_key_from_seeds(&[91; 96]);
        let root_pk_bytes: [u8; 64] = root_kp.public_key.as_slice().try_into().unwrap();
        let root_addr = RootAddress::derive(ChainHash::Sha3_384, &root_pk_bytes);
        let key = EverydayBackup::generate().unwrap();
        let public = bytes_to_hex(&key.restore().unwrap().public_key);
        ledger
            .accounts
            .push(Account::new(root_addr.to_string(), 100_000, None));
        let sign_root_control = |operation: AssetTransactionOperation, sequence: u64, fee: u64| {
            let unsigned = UnsignedAssetTransaction {
                chain_id: domain.chain_id.clone(),
                genesis_hash: bytes_to_hex(&domain.genesis),
                protocol_version: domain.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.into(),
                transaction_kind: operation.transaction_kind().into(),
                signature_algorithm_id: ROOT.algorithm_id().into(),
                source: root_addr.to_string(),
                fee,
                sequence,
                operation,
            };
            unsigned.validate().unwrap();
            let sig = signature::sign(
                ROOT,
                &root_kp.private_key,
                postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
                &unsigned.signing_bytes(),
            )
            .unwrap();
            SignedAssetTransaction {
                unsigned,
                algorithm_id: ROOT.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&root_kp.public_key),
                signature_hex: bytes_to_hex(&sig),
            }
        };
        let consent = key.consent(&domain, root_addr, 0).unwrap();
        for (height, tx) in [
            (
                1,
                sign_root_control(
                    AssetTransactionOperation::AppointEverydayKey(consent),
                    1,
                    1500,
                ),
            ),
            (
                2,
                sign_root_control(
                    AssetTransactionOperation::SetFastPayGuard(FastPayGuardEdit {
                        account: root_addr.to_string(),
                        epoch: 1,
                        enabled: true,
                    }),
                    2,
                    0,
                ),
            ),
        ] {
            let receipt =
                postfiat_execution::execute_asset_transaction(&genesis, &mut ledger, &tx, height);
            assert!(receipt.accepted, "{receipt:?}");
        }
        let auth = ledger
            .account(&root_addr.to_string())
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap();
        assert_eq!(auth.epoch, 2);
        assert!(auth.epochs.last().is_some_and(|r| r.guard));
        assert_eq!(auth.root_public_key_hex, bytes_to_hex(&root_kp.public_key));

        let inputs: Vec<OwnedObjectRef> = (0..4)
            .map(|i| OwnedObjectRef {
                id: format!("t1-obj-{i:089x}"),
                version: 1,
            })
            .collect();
        for input in &inputs {
            ledger.owned_objects.push(OwnedObject {
                value: 1,
                id: input.id.clone(),
                version: input.version,
                asset: "PFT".into(),
                owner_pubkey_hex: public.clone(),
                owner_address: Some(root_addr.to_string()),
            });
        }
        let sign_matching_root_tail = |context: &[u8], signing_bytes: &[u8]| {
            let ctx = everyday_lane_context(context, 2);
            let tail = signature::sign(ROOT, &root_kp.private_key, &ctx, signing_bytes).unwrap();
            assert_eq!(tail.len(), ROOT.signature_len());
            signature::verify(ROOT, &root_kp.public_key, &ctx, signing_bytes, &tail).unwrap();
            tail
        };

        // 1. Transfer signed by everyday key alone vs matching-root tail
        let mut transfer = OwnedTransferOrderV3 {
            domain: cert_domain.clone(),
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height: 5,
                expires_at_height: 8,
                recovery_closes_at_height: 12,
            },
            inputs: vec![inputs[0].clone()],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: public.clone(),
                asset: "PFT".into(),
                value: 1,
            }],
            fee: 0,
            nonce: 101,
            memos: vec![],
        };
        transfer.recovery.lock_id = fastpay_transfer_lock_id_v1(&transfer);
        let signed_transfer: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                &key,
                2,
                "fastpay-transfer",
                &serde_json::to_vec(&transfer).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        validate_owned_transfer_v3_admission(
            &ledger,
            &signed_transfer,
            &cert_domain,
            1,
            &policy,
            5,
        )
        .unwrap();

        let transfer_tail = sign_matching_root_tail(
            OWNED_TRANSFER_CONTEXT_V3,
            &owned_transfer_v3_signing_bytes(&transfer),
        );
        let mut tailed_transfer = signed_transfer.clone();
        tailed_transfer
            .owner_signature_hex
            .push_str(&bytes_to_hex(&transfer_tail));
        assert_eq!(
            validate_owned_transfer_v3_admission(
                &ledger,
                &tailed_transfer,
                &cert_domain,
                1,
                &policy,
                5
            ),
            Err(OwnedTransferError::OwnerAuthFailed)
        );

        // 2. FastPay v2 decoder accepts everyday width and refuses matching-root tail
        let v2_ok_req = FastPayRpcV2Request {
            request_id: 1,
            validator_id: "validator-0".into(),
            payload: FastPayRpcV2MethodPayload::OwnedSignV3(signed_transfer),
        };
        let v2_ok_frame =
            encode_fastpay_rpc_v2_request_frame_for_scheme(&v2_ok_req, EVERYDAY).unwrap();
        assert_eq!(
            decode_fastpay_rpc_v2_frame_for_scheme(&v2_ok_frame, EVERYDAY).unwrap(),
            v2_ok_req
        );
        let v2_bad_req = FastPayRpcV2Request {
            request_id: 2,
            validator_id: "validator-0".into(),
            payload: FastPayRpcV2MethodPayload::OwnedSignV3(tailed_transfer),
        };
        let v2_bad_frame =
            encode_fastpay_rpc_v2_request_frame_for_scheme(&v2_bad_req, EVERYDAY).unwrap();
        let v2_err = decode_fastpay_rpc_v2_frame_for_scheme(&v2_bad_frame, EVERYDAY).unwrap_err();
        assert!(
            matches!(v2_err, FastPayRpcV2DecodeError::Malformed(ref msg) if msg.contains("owner_signature size does not match")),
            "unexpected v2 decode error: {v2_err:?}"
        );

        // 3. Unwrap signed by everyday key alone vs matching-root tail
        let mut unwrap = OwnedUnwrapOrderV3 {
            domain: cert_domain.clone(),
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height: 5,
                expires_at_height: 8,
                recovery_closes_at_height: 12,
            },
            inputs: vec![inputs[1].clone()],
            to_address: root_addr.to_string(),
            amount: 1,
            asset: "PFT".into(),
            fee: 0,
            nonce: 102,
            memos: vec![],
        };
        unwrap.recovery.lock_id = fastpay_unwrap_lock_id_v1(&unwrap);
        let signed_unwrap: SignedOwnedUnwrapOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                &key,
                2,
                "fastpay-unwrap",
                &serde_json::to_vec(&unwrap).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        validate_owned_unwrap_v3_admission(&ledger, &signed_unwrap, &cert_domain, 1, &policy, 5)
            .unwrap();
        let unwrap_tail = sign_matching_root_tail(
            OWNED_UNWRAP_CONTEXT_V3,
            &owned_unwrap_v3_signing_bytes(&unwrap),
        );
        let mut tailed_unwrap = signed_unwrap;
        tailed_unwrap
            .owner_signature_hex
            .push_str(&bytes_to_hex(&unwrap_tail));
        assert_eq!(
            validate_owned_unwrap_v3_admission(
                &ledger,
                &tailed_unwrap,
                &cert_domain,
                1,
                &policy,
                5
            ),
            Err(OwnedTransferError::OwnerAuthFailed)
        );

        let validator_pks: Vec<_> = members
            .iter()
            .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
            .collect();
        let verify_ctx = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &cert_domain,
            committee_epoch: committee.committee_epoch,
            policy: &policy,
            quorum: committee.quorum,
        };

        // 4. Recovery reveal signed by everyday key alone vs matching-root tail
        let reveal_tx = build_signed_reveal(
            &key,
            &committee,
            &members,
            vec![inputs[3].clone()],
            1,
            vec![],
            3,
            4,
            9,
            committee.quorum,
        );
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(reveal_cert),
        } = reveal_tx.operation
        else {
            unreachable!()
        };
        let mut ledger_reveal_ok = ledger.clone();
        record_fastpay_recovery_reveal_v2(
            &mut ledger_reveal_ok,
            FastPayCertificateV1::Transfer(reveal_cert.clone()),
            verify_ctx,
            6,
        )
        .unwrap();
        assert_eq!(ledger_reveal_ok.fastpay_recovery_reveals.len(), 1);
        let reveal_tail = sign_matching_root_tail(
            OWNED_TRANSFER_CONTEXT_V3,
            &owned_transfer_v3_signing_bytes(&reveal_cert.order),
        );
        let mut tailed_reveal_cert = reveal_cert;
        tailed_reveal_cert
            .owner_signature_hex
            .push_str(&bytes_to_hex(&reveal_tail));
        let mut ledger_reveal_bad = ledger.clone();
        assert_eq!(
            record_fastpay_recovery_reveal_v2(
                &mut ledger_reveal_bad,
                FastPayCertificateV1::Transfer(tailed_reveal_cert),
                verify_ctx,
                6,
            ),
            Err(OwnedTransferError::OwnerAuthFailed)
        );
        assert_eq!(ledger_reveal_bad, ledger);

        // 5. Cancel decision signed by everyday key alone vs matching-root tail
        let mut cancel_order = OwnedTransferOrderV3 {
            domain: cert_domain.clone(),
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height: 3,
                expires_at_height: 4,
                recovery_closes_at_height: 6,
            },
            inputs: vec![inputs[2].clone()],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: public,
                asset: "PFT".into(),
                value: 1,
            }],
            fee: 0,
            nonce: 103,
            memos: vec![],
        };
        cancel_order.recovery.lock_id = fastpay_transfer_lock_id_v1(&cancel_order);
        let cancel_signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                &key,
                2,
                "fastpay-cancel-transfer",
                &serde_json::to_vec(&cancel_order).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let attestations: Vec<_> = members[..committee.quorum]
            .iter()
            .map(|(id, k)| {
                let mut a = FastPayCancelAttestationV1 {
                    schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                    domain: cert_domain.clone(),
                    committee_epoch: committee.committee_epoch,
                    lock_id: cancel_order.recovery.lock_id.clone(),
                    inputs: cancel_order.inputs.clone(),
                    validator_id: id.clone(),
                    signature_hex: String::new(),
                };
                a.signature_hex = bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &k.private_key,
                        &a.signing_bytes().unwrap(),
                        FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                    )
                    .unwrap(),
                );
                a
            })
            .collect();
        let decision_ok = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 6,
            signed_order: FastPaySignedOrderV1::Transfer(cancel_signed.clone()),
            cancel_attestations: attestations.clone(),
        };
        let mut ledger_ok = ledger.clone();
        let fence =
            execute_fastpay_recovery_decision_v2(&mut ledger_ok, &decision_ok, verify_ctx, 6)
                .unwrap();
        assert_eq!(fence.decision, FastPayRecoveryDecisionV1::Cancelled);

        let cancel_tail = sign_matching_root_tail(
            OWNED_TRANSFER_CONTEXT_V3,
            &owned_transfer_v3_signing_bytes(&cancel_order),
        );
        let mut tailed_cancel = cancel_signed;
        tailed_cancel
            .owner_signature_hex
            .push_str(&bytes_to_hex(&cancel_tail));
        let decision_bad = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 6,
            signed_order: FastPaySignedOrderV1::Transfer(tailed_cancel),
            cancel_attestations: attestations,
        };
        let mut ledger_bad = ledger.clone();
        assert_eq!(
            execute_fastpay_recovery_decision_v2(&mut ledger_bad, &decision_bad, verify_ctx, 6),
            Err(OwnedTransferError::OwnerAuthFailed)
        );
        assert_eq!(ledger_bad, ledger);

        fs::remove_dir_all(root_dir).unwrap();
    }

    /// T2: Guard enforcement lives at the OwnedDeposit wrap boundary and checks
    /// the source account's guard bit.
    #[test]
    fn guarded_wrap_enforces_root_approval_at_deposit_boundary() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(4);
        let (dir, genesis, domain, guarded_root, guarded_key, _committee, _inputs, _receiver) =
            setup_seeded_root_chain(&root_dir, "t2", 2, &members, 0);
        let store = NodeStore::new(&dir);
        let mut base = store.read_ledger().unwrap();
        let height = store.read_chain_tip().unwrap().height + 1;

        // Add a second appointed, unguarded account.
        let unguarded_root = RootBackup::generate(&domain).unwrap();
        let unguarded_key = EverydayBackup::generate().unwrap();
        base.accounts.push(Account::new(
            unguarded_root.address.to_string(),
            100_000,
            None,
        ));
        let consent = unguarded_key
            .consent(&domain, unguarded_root.address, 0)
            .unwrap();
        let appoint_tx = serde_json::from_slice(
            &sign_control(
                &unguarded_root,
                &domain,
                Operation::Appoint(consent),
                1,
                0,
                1500,
            )
            .unwrap(),
        )
        .unwrap();
        let appoint_receipt =
            postfiat_execution::execute_asset_transaction(&genesis, &mut base, &appoint_tx, height);
        assert!(appoint_receipt.accepted, "{appoint_receipt:?}");

        let guarded_seq = base
            .account(&guarded_root.address.to_string())
            .unwrap()
            .sequence
            + 1;
        let guarded_pk = guarded_key.restore().unwrap().public_key;
        let unguarded_pk = unguarded_key.restore().unwrap().public_key;

        // 1. Everyday-only deposit from guarded source: rejected, ledger unchanged.
        let everyday_only = build_owned_deposit_tx(
            &genesis,
            &domain,
            &guarded_root,
            &guarded_key,
            2,
            guarded_seq,
            guarded_pk.clone(),
            [1; 32],
        );
        let mut l1 = base.clone();
        let r1 = execute_fastlane_primary_transaction(&mut l1, &everyday_only, height);
        assert!(
            !r1.accepted && r1.code == "owned_deposit_rejected",
            "{r1:?}"
        );
        assert_eq!(l1, base);

        // 2. Everyday plus root via cosign_owned_deposit: accepted.
        let mut approved = everyday_only.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = approved.operation else {
            unreachable!()
        };
        cosign_owned_deposit(&guarded_root, &domain, 2, signed).unwrap();
        let mut l2 = base.clone();
        let r2 = execute_fastlane_primary_transaction(&mut l2, &approved, height);
        assert!(r2.accepted && r2.code == "owned_deposit_applied", "{r2:?}");
        assert_eq!(l2.owned_objects.len(), 1);
        assert_eq!(
            l2.owned_objects[0].owner_address.as_deref(),
            Some(guarded_root.address.to_string().as_str())
        );

        // 3. Unguarded source with a root tail: rejected, ledger unchanged.
        let mut unguarded_with_tail = build_owned_deposit_tx(
            &genesis,
            &domain,
            &unguarded_root,
            &unguarded_key,
            1,
            1,
            unguarded_pk.clone(),
            [2; 32],
        );
        let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } =
            unguarded_with_tail.operation
        else {
            unreachable!()
        };
        cosign_owned_deposit(&unguarded_root, &domain, 1, signed).unwrap();
        let mut l3 = base.clone();
        let r3 = execute_fastlane_primary_transaction(&mut l3, &unguarded_with_tail, height);
        assert!(
            !r3.accepted && r3.code == "owned_deposit_rejected",
            "{r3:?}"
        );
        assert_eq!(l3, base);

        // 4a. Tail from another root: rejected.
        let mut wrong_root = everyday_only.clone();
        {
            let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = wrong_root.operation
            else {
                unreachable!()
            };
            let other_kp = signature::root_key_from_seeds(&[88; 96]);
            let tail = signature::sign(
                ROOT,
                &other_kp.private_key,
                &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 2),
                &signed.deposit.signing_bytes().unwrap(),
            )
            .unwrap();
            signed.signature.extend_from_slice(&tail);
        }
        let mut l4a = base.clone();
        let r4a = execute_fastlane_primary_transaction(&mut l4a, &wrong_root, height);
        assert!(
            !r4a.accepted && r4a.code == "owned_deposit_rejected",
            "{r4a:?}"
        );
        assert_eq!(l4a, base);

        // 4b. Tail from another epoch (epoch 1 instead of 2): rejected.
        let mut epoch1_tx = build_owned_deposit_tx(
            &genesis,
            &domain,
            &guarded_root,
            &guarded_key,
            1,
            guarded_seq,
            guarded_pk.clone(),
            [1; 32],
        );
        let epoch1_tail = {
            let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = epoch1_tx.operation
            else {
                unreachable!()
            };
            cosign_owned_deposit(&guarded_root, &domain, 1, signed).unwrap();
            signed.signature[EVERYDAY.signature_len()..].to_vec()
        };
        let mut wrong_epoch = everyday_only.clone();
        {
            let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = wrong_epoch.operation
            else {
                unreachable!()
            };
            signed.signature.extend_from_slice(&epoch1_tail);
        }
        let mut l4b = base.clone();
        let r4b = execute_fastlane_primary_transaction(&mut l4b, &wrong_epoch, height);
        assert!(
            !r4b.accepted && r4b.code == "owned_deposit_rejected",
            "{r4b:?}"
        );
        assert_eq!(l4b, base);

        // 4c. Tail from another deposit nonce: rejected.
        let mut other_nonce_tx = build_owned_deposit_tx(
            &genesis,
            &domain,
            &guarded_root,
            &guarded_key,
            2,
            guarded_seq,
            guarded_pk.clone(),
            [99; 32],
        );
        let other_tail = {
            let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } =
                other_nonce_tx.operation
            else {
                unreachable!()
            };
            cosign_owned_deposit(&guarded_root, &domain, 2, signed).unwrap();
            signed.signature[EVERYDAY.signature_len()..].to_vec()
        };
        let mut wrong_nonce = everyday_only;
        {
            let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = wrong_nonce.operation
            else {
                unreachable!()
            };
            signed.signature.extend_from_slice(&other_tail);
        }
        let mut l4c = base.clone();
        let r4c = execute_fastlane_primary_transaction(&mut l4c, &wrong_nonce, height);
        assert!(
            !r4c.accepted && r4c.code == "owned_deposit_rejected",
            "{r4c:?}"
        );
        assert_eq!(l4c, base);

        // 5. Root scheme retired at h+1: rejected; retired at h+2: still accepted.
        let mut l5_retired = base.clone();
        l5_retired
            .fastpay_recovery_policy
            .as_mut()
            .unwrap()
            .retired_schemes
            .insert(ROOT.algorithm_id().into(), height + 1);
        let before_l5 = l5_retired.clone();
        let r5 = execute_fastlane_primary_transaction(&mut l5_retired, &approved, height);
        assert!(
            !r5.accepted && r5.code == "owned_deposit_rejected",
            "{r5:?}"
        );
        assert_eq!(l5_retired, before_l5);

        let mut l5_ok = base.clone();
        l5_ok
            .fastpay_recovery_policy
            .as_mut()
            .unwrap()
            .retired_schemes
            .insert(ROOT.algorithm_id().into(), height + 2);
        let r5_ok = execute_fastlane_primary_transaction(&mut l5_ok, &approved, height);
        assert!(
            r5_ok.accepted && r5_ok.code == "owned_deposit_applied",
            "{r5_ok:?}"
        );

        // 6. Guard on destination owner only (unguarded source -> guarded destination): accepted.
        let dest_guarded_only = build_owned_deposit_tx(
            &genesis,
            &domain,
            &unguarded_root,
            &unguarded_key,
            1,
            1,
            guarded_pk,
            [3; 32],
        );
        let mut l6 = base;
        let r6 = execute_fastlane_primary_transaction(&mut l6, &dest_guarded_only, height);
        assert!(r6.accepted && r6.code == "owned_deposit_applied", "{r6:?}");
        assert_eq!(l6.owned_objects.len(), 1);
        assert_eq!(
            l6.owned_objects[0].owner_address.as_deref(),
            Some(guarded_root.address.to_string().as_str())
        );

        fs::remove_dir_all(root_dir).unwrap();
    }

    /// T3: Measure canonical, compact and escaped sizes of a guarded OwnedDeposit,
    /// assert they fit the 128 KiB / 256 KiB caps, and commit it in one mixed batch
    /// with an ordinary transfer.
    #[test]
    fn guarded_wrap_sizes_and_mixed_batch() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(4);
        let (dir, genesis, domain, root, key, _committee, _inputs, receiver) =
            setup_seeded_root_chain(&root_dir, "t3", 2, &members, 0);
        let store = NodeStore::new(&dir);
        let seq = store
            .read_ledger()
            .unwrap()
            .account(&root.address.to_string())
            .unwrap()
            .sequence;
        let pk = key.restore().unwrap().public_key;

        // Ordinary transfer takes seq + 1; guarded deposit takes seq + 2 so both
        // execute in the same batch (transfers run before FastLane primary).
        submit_ordinary_transfer(&dir, &genesis, &root, &key, &receiver);
        let mut deposit =
            build_owned_deposit_tx(&genesis, &domain, &root, &key, 2, seq + 2, pk, [7; 32]);
        let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = deposit.operation else {
            unreachable!()
        };
        cosign_owned_deposit(&root, &domain, 2, signed).unwrap();

        let canonical = deposit.canonical_bytes().unwrap().len();
        let compact_json = serde_json::to_string(&deposit).unwrap();
        let compact = compact_json.len();
        let escaped = serde_json::to_vec(&compact_json).unwrap().len();
        eprintln!(
            "T3 guarded wrap sizes: canonical={canonical} compact={compact} escaped={escaped}"
        );
        assert!(
            canonical <= FASTSWAP_MAX_INTENT_BYTES,
            "canonical {canonical} > {FASTSWAP_MAX_INTENT_BYTES}"
        );
        assert!(
            compact <= postfiat_rpc_sdk::MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES,
            "compact {compact} > {}",
            postfiat_rpc_sdk::MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES
        );

        admit_fastlane_primary_to_mempool(&dir, deposit).unwrap();
        let batch_file = dir.join("mixed.batch.json");
        let batch = create_mempool_batch(MempoolBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: 4,
        })
        .unwrap();
        assert_eq!(batch.transactions.len(), 1);
        assert_eq!(batch.fastlane_primary_transactions.len(), 1);
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .unwrap();
        assert_eq!(receipts.len(), 2);
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        assert!(
            receipts.iter().any(|r| r.code == "owned_deposit_applied"),
            "{receipts:?}"
        );

        fs::remove_dir_all(root_dir).unwrap();
    }

    /// T4: Root-profile request size limits accept at each cap and refuse one byte
    /// over, naming the cap:
    /// - Canonical 131,072 vs 131,073: direct admit, --fastlane-primary-file,
    ///   live rpc-serve, pending-file verify.
    /// - v2 frame 131,072 vs 131,073.
    /// - cert_json 262,144 vs 262,145.
    #[test]
    fn root_profile_request_size_limits() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();

        // --- 1. Canonical 131,072 vs 131,073 ---
        let members = make_committee_members(18);
        let (dir_base, _genesis, _domain, _root, key, committee, mut inputs, _receiver) =
            setup_seeded_root_chain(&root_dir, "t4-canonical", 2, &members, 160);

        let vote_count = 15;
        let mut use_inputs = inputs.len();
        let probe_len = loop {
            let candidate = build_signed_reveal(
                &key,
                &committee,
                &members,
                inputs[..use_inputs].to_vec(),
                1,
                vec![],
                3,
                4,
                9,
                vote_count,
            );
            match candidate.canonical_bytes() {
                Ok(bytes) if bytes.len() <= FASTSWAP_MAX_INTENT_BYTES - 1 => break bytes.len(),
                _ => {
                    use_inputs -= 1;
                }
            }
        };
        let gap = FASTSWAP_MAX_INTENT_BYTES - probe_len;
        assert!(gap <= 150, "unexpected canonical gap: {gap}");
        let mut tuned_inputs = inputs[..use_inputs].to_vec();
        tuned_inputs[0].id.push_str(&"a".repeat(gap));
        {
            let store_base = NodeStore::new(&dir_base);
            let mut base_ledger = store_base.read_ledger().unwrap();
            base_ledger.owned_objects[0].id = tuned_inputs[0].id.clone();
            store_base.write_ledger(&base_ledger).unwrap();
        }
        let at_cap = build_signed_reveal(
            &key,
            &committee,
            &members,
            tuned_inputs.clone(),
            1,
            vec![],
            3,
            4,
            9,
            vote_count,
        );
        assert_eq!(
            at_cap.canonical_bytes().unwrap().len(),
            FASTSWAP_MAX_INTENT_BYTES
        );
        let mut over_inputs = tuned_inputs.clone();
        over_inputs[0].id.push('a');
        let over_cap = build_signed_reveal(
            &key,
            &committee,
            &members,
            over_inputs,
            1,
            vec![],
            3,
            4,
            9,
            vote_count,
        );
        assert_eq!(
            over_cap.canonical_bytes().unwrap_err(),
            FastSwapCodecError::LengthExceeded("canonical bytes")
        );
        assert!(
            serde_json::to_vec(&over_cap).unwrap().len()
                <= postfiat_rpc_sdk::MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES
        );
        inputs[0].id = tuned_inputs[0].id.clone();

        // 1a. Direct admit
        let dir_direct = root_dir.join("t4-direct");
        copy_dir_recursive(&dir_base, &dir_direct);
        let err = admit_fastlane_primary_to_mempool(&dir_direct, over_cap.clone()).unwrap_err();
        assert!(err.to_string().contains("131072"), "direct admit: {err}");
        assert!(NodeStore::new(&dir_direct)
            .read_mempool()
            .unwrap()
            .is_empty());
        admit_fastlane_primary_to_mempool(&dir_direct, at_cap.clone()).unwrap();

        // 1b. CLI --fastlane-primary-file
        let dir_cli = root_dir.join("t4-cli");
        copy_dir_recursive(&dir_base, &dir_cli);
        let at_file = root_dir.join("at-cap.json");
        let over_file = root_dir.join("over-cap.json");
        fs::write(&at_file, serde_json::to_vec(&at_cap).unwrap()).unwrap();
        fs::write(&over_file, serde_json::to_vec(&over_cap).unwrap()).unwrap();
        let cli_submit = |file: &Path| -> RpcResponse {
            let out = Command::new(node_bin())
                .args([
                    "rpc",
                    "--unsafe-devnet-json-storage",
                    "--method",
                    "mempool_submit_fastlane_primary",
                    "--data-dir",
                ])
                .arg(&dir_cli)
                .arg("--fastlane-primary-file")
                .arg(file)
                .output()
                .unwrap();
            serde_json::from_slice(&out.stdout).unwrap()
        };
        let cli_over = cli_submit(&over_file);
        assert!(!cli_over.ok, "CLI accepted 131,073-byte canonical reveal");
        assert!(
            cli_over
                .error
                .as_ref()
                .is_some_and(|e| e.message.contains("131072")),
            "CLI over error: {:?}",
            cli_over.error
        );
        let cli_at = cli_submit(&at_file);
        assert!(
            cli_at.ok,
            "CLI rejected 131,072-byte reveal: {:?}",
            cli_at.error
        );

        // 1c. Live rpc-serve
        let dir_rpc = root_dir.join("t4-rpc");
        copy_dir_recursive(&dir_base, &dir_rpc);
        let port = free_port();
        let ready = root_dir.join("t4-rpc.ready");
        let _rpc = spawn_rpc_serve_mode(&dir_rpc, &ready, port, 2);
        let req_over = RpcRequest::empty("over", "mempool_submit_fastlane_primary")
            .with_param(
                "fastlane_primary_json",
                serde_json::to_string(&over_cap).unwrap(),
            )
            .unwrap();
        let resp_over = rpc_call_long(port, &req_over);
        assert!(!resp_over.ok, "rpc-serve accepted 131,073-byte reveal");
        assert!(
            resp_over
                .error
                .as_ref()
                .is_some_and(|e| e.message.contains("131072")),
            "rpc-serve over error: {:?}",
            resp_over.error
        );
        let req_at = RpcRequest::empty("at", "mempool_submit_fastlane_primary")
            .with_param(
                "fastlane_primary_json",
                serde_json::to_string(&at_cap).unwrap(),
            )
            .unwrap();
        let resp_at = rpc_call_long(port, &req_at);
        assert!(
            resp_at.ok,
            "rpc-serve rejected 131,072-byte reveal: {:?}",
            resp_at.error
        );
        drop(_rpc);

        // 1d. Pending-file verify_mempool
        verify_mempool(NodeOptions {
            data_dir: dir_direct.clone(),
        })
        .unwrap();
        let store_direct = NodeStore::new(&dir_direct);
        let mut pending = store_direct.read_mempool().unwrap();
        pending
            .pending_fastlane_primary
            .push(MempoolFastLanePrimaryEntry::new(
                "oversized-entry",
                over_cap,
            ));
        store_direct.write_mempool(&pending).unwrap();
        let verify_err = verify_mempool(NodeOptions {
            data_dir: dir_direct,
        })
        .unwrap_err();
        assert!(
            verify_err.to_string().contains("131072"),
            "verify_mempool error: {verify_err}"
        );

        // --- 2. FastPay v2 frame 131,072 vs 131,073 ---
        let v2_members = make_committee_members(38);
        let v2_public = bytes_to_hex(&key.restore().unwrap().public_key);
        let make_v2_req = |extra_inputs: usize, pad_id: usize| {
            let mut req_inputs = inputs[1..1 + extra_inputs].to_vec();
            req_inputs.push(OwnedObjectRef {
                id: "b".repeat(pad_id),
                version: 1,
            });
            let mut order = OwnedTransferOrderV3 {
                domain: committee.certificate_domain(),
                recovery: FastPayOrderRecoveryV1 {
                    schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                    committee_epoch: 1,
                    owner_key_epoch: Some(2),
                    lock_id: String::new(),
                    valid_from_height: 3,
                    expires_at_height: 4,
                    recovery_closes_at_height: 9,
                },
                inputs: req_inputs,
                outputs: vec![OwnedOutputSpec {
                    owner_pubkey_hex: v2_public.clone(),
                    asset: "PFT".into(),
                    value: 1,
                }],
                fee: 0,
                nonce: 77,
                memos: vec![],
            };
            order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
            let votes = v2_members[..37]
                .iter()
                .map(|(id, _)| OwnedTransferVote {
                    validator_id: id.clone(),
                    signature_hex: "cd".repeat(3309),
                })
                .collect();
            FastPayRpcV2Request {
                request_id: 9,
                validator_id: "validator-0".into(),
                payload: FastPayRpcV2MethodPayload::OwnedApplyV3Full(OwnedTransferCertificateV3 {
                    order,
                    owner_pubkey_hex: v2_public.clone(),
                    owner_signature_hex: "ab".repeat(EVERYDAY.signature_len()),
                    votes,
                }),
            }
        };
        let mut v2_extra_inputs = 1usize;
        let v2_probe_body = loop {
            let probe = make_v2_req(v2_extra_inputs, 10);
            let body = encode_fastpay_rpc_v2_request_frame_for_scheme(&probe, EVERYDAY)
                .unwrap()
                .len()
                - 5;
            if FASTSWAP_MAX_INTENT_BYTES - body <= 150 {
                break body;
            }
            v2_extra_inputs += 1;
        };
        let mut v2_pad_id = 10 + (FASTSWAP_MAX_INTENT_BYTES - v2_probe_body);
        let v2_at_req = loop {
            let candidate = make_v2_req(v2_extra_inputs, v2_pad_id);
            match encode_fastpay_rpc_v2_request_frame_for_scheme(&candidate, EVERYDAY) {
                Ok(frame) if frame.len() - 5 == FASTSWAP_MAX_INTENT_BYTES => break candidate,
                Ok(frame) => {
                    v2_pad_id += FASTSWAP_MAX_INTENT_BYTES - (frame.len() - 5);
                }
                Err(_) => v2_pad_id -= 1,
            }
        };
        let v2_at_frame =
            encode_fastpay_rpc_v2_request_frame_for_scheme(&v2_at_req, EVERYDAY).unwrap();
        assert_eq!(v2_at_frame.len() - 5, FASTSWAP_MAX_INTENT_BYTES);
        assert_eq!(
            decode_fastpay_rpc_v2_frame_for_scheme(&v2_at_frame, EVERYDAY).unwrap(),
            v2_at_req
        );
        let v2_over_req = make_v2_req(v2_extra_inputs, v2_pad_id + 1);
        let v2_enc_err =
            encode_fastpay_rpc_v2_request_frame_for_scheme(&v2_over_req, EVERYDAY).unwrap_err();
        assert!(v2_enc_err.contains("131072"), "v2 encode err: {v2_enc_err}");
        let mut v2_over_header = vec![FASTPAY_RPC_V2_VERSION];
        v2_over_header.extend_from_slice(&((FASTSWAP_MAX_INTENT_BYTES + 1) as u32).to_be_bytes());
        let v2_dec_err =
            decode_fastpay_rpc_v2_frame_for_scheme(&v2_over_header, EVERYDAY).unwrap_err();
        assert!(
            v2_dec_err.to_string().contains("131072"),
            "v2 decode err: {v2_dec_err}"
        );

        // --- 3. cert_json 262,144 vs 262,145 ---
        let dir_cert = root_dir.join("t4-cert");
        let registry: postfiat_node::ValidatorRegistry =
            serde_json::from_slice(&fs::read(dir_base.join("validator_registry.json")).unwrap())
                .unwrap();
        let mut cert_members = make_committee_members(3);
        let v0_key_file: postfiat_node::ValidatorKeyFile = serde_json::from_slice(
            &fs::read(dir_base.join(postfiat_node::VALIDATOR_KEYS_FILE)).unwrap(),
        )
        .unwrap();
        let v0_record = v0_key_file
            .validators
            .iter()
            .find(|v| v.node_id == "validator-0")
            .unwrap();
        cert_members.push((
            "validator-0".into(),
            MlDsa65KeyPair {
                public_key: hex_to_bytes(&registry.validators[0].public_key_hex).unwrap(),
                private_key: hex_to_bytes(&v0_record.private_key_hex).unwrap().into(),
            },
        ));
        copy_dir_recursive(&dir_base, &dir_cert);
        let cert_store = NodeStore::new(&dir_cert);
        let cert_genesis = cert_store.read_genesis().unwrap();
        let cert_committee = build_committee(&cert_genesis, &cert_members, 1, 50);
        let mut cert_ledger = cert_store.read_ledger().unwrap();
        cert_ledger.fastpay_recovery_committees =
            postfiat_types::ledger_vec(vec![cert_committee.clone()]);
        cert_store.write_ledger(&cert_ledger).unwrap();
        let cert_domain = cert_committee.certificate_domain();
        let mut cert_order = OwnedTransferOrderV3 {
            domain: cert_domain,
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height: 5,
                expires_at_height: 9,
                recovery_closes_at_height: 14,
            },
            inputs: vec![inputs[0].clone()],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: v2_public.clone(),
                asset: "PFT".into(),
                value: 1,
            }],
            fee: 0,
            nonce: 88,
            memos: vec![],
        };
        cert_order.recovery.lock_id = fastpay_transfer_lock_id_v1(&cert_order);
        let cert_signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                &key,
                2,
                "fastpay-transfer",
                &serde_json::to_vec(&cert_order).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let cert_msg = owned_transfer_v3_signing_bytes(&cert_order);
        let cert_votes: Vec<_> = cert_members[..cert_committee.quorum]
            .iter()
            .map(|(id, k)| OwnedTransferVote {
                validator_id: id.clone(),
                signature_hex: bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &k.private_key,
                        &cert_msg,
                        OWNED_TRANSFER_CONTEXT_V3,
                    )
                    .unwrap(),
                ),
            })
            .collect();
        let cert = OwnedTransferCertificateV3 {
            order: cert_order,
            owner_pubkey_hex: cert_signed.owner_pubkey_hex,
            owner_signature_hex: cert_signed.owner_signature_hex,
            votes: cert_votes,
        };
        let cap = postfiat_rpc_sdk::MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES;
        assert_eq!(cap, 262_144);
        let mut cert_at = serde_json::to_string(&cert).unwrap();
        assert!(cert_at.len() <= cap);
        cert_at.extend(std::iter::repeat_n(' ', cap - cert_at.len()));
        assert_eq!(cert_at.len(), cap);
        let mut cert_over = cert_at.clone();
        cert_over.push(' ');
        assert_eq!(cert_over.len(), cap + 1);

        let req_cert_at = RpcRequest::empty("cert-at", "owned_apply_v3")
            .with_param("cert_json", cert_at)
            .unwrap()
            .with_param("validator_id", "validator-0")
            .unwrap();
        let req_cert_over = RpcRequest::empty("cert-over", "owned_apply_v3")
            .with_param("cert_json", cert_over)
            .unwrap()
            .with_param("validator_id", "validator-0")
            .unwrap();
        postfiat_rpc_sdk::validate_request_for_profile(&req_cert_at, Some("cert-at"), None, true)
            .unwrap();
        let sdk_err = postfiat_rpc_sdk::validate_request_for_profile(
            &req_cert_over,
            Some("cert-over"),
            None,
            true,
        )
        .unwrap_err();
        assert!(sdk_err.to_string().contains("262144"), "sdk err: {sdk_err}");

        let port = free_port();
        let ready = root_dir.join("t4-cert.ready");
        let _cert_rpc = spawn_rpc_serve_mode(&dir_cert, &ready, port, 2);
        let resp_cert_over = rpc_call_long(port, &req_cert_over);
        assert!(
            !resp_cert_over.ok,
            "rpc-serve accepted 262,145-byte cert_json"
        );
        assert!(
            resp_cert_over
                .error
                .as_ref()
                .is_some_and(|e| e.message.contains("262144")),
            "cert_over error: {:?}",
            resp_cert_over.error
        );
        let resp_cert_at = rpc_call_long(port, &req_cert_at);
        assert!(
            resp_cert_at.ok,
            "rpc-serve rejected 262,144-byte cert_json: {:?}",
            resp_cert_at.error
        );

        fs::remove_dir_all(root_dir).unwrap();
    }

    /// T5 (port of rv_deposit_and_its_recovery): a guarded deposit and the reveal
    /// that depends on it are both selected in one batch, and the reveal stays in
    /// the pending file until committed.
    #[test]
    fn deposit_and_its_recovery() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(4);
        let (dir, genesis, domain, root, key, committee, _, _) =
            setup_seeded_root_chain(&root_dir, "t5", 2, &members, 1);
        let store = NodeStore::new(&dir);
        let account_sequence = store
            .read_ledger()
            .unwrap()
            .account(&root.address.to_string())
            .unwrap()
            .sequence;
        let public = key.restore().unwrap().public_key;
        let deposit_inner = OwnedDepositV1 {
            domain: FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                protocol_version: genesis.protocol_version,
            },
            source_address: root.address.to_string(),
            source_pubkey: public.clone(),
            sequence: account_sequence + 1,
            fee_pft: 1,
            destination_owner_pubkey: public,
            asset: "PFT".into(),
            amount_atoms: 1,
            valid_through_height: 12,
            nonce: [17; 32],
        };
        let object = OwnedObjectRef {
            id: owned_deposit_object_id(&deposit_inner).unwrap(),
            version: 1,
        };
        let mut deposit = postfiat_rpc_sdk::wallet_sign_owned_deposit(
            postfiat_rpc_sdk::WalletAccount::Appointed {
                backup: &key,
                owner: root.address,
                epoch: 2,
                chain_id: &genesis.chain_id,
                genesis_hash: &genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
            },
            deposit_inner,
        )
        .unwrap();
        let FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } = deposit.operation else {
            unreachable!()
        };
        cosign_owned_deposit(&root, &domain, 2, signed).unwrap();

        let recovery = build_signed_reveal(
            &key,
            &committee,
            &members,
            vec![object],
            1,
            vec![],
            3,
            4,
            9,
            committee.quorum,
        );
        admit_fastlane_primary_to_mempool(&dir, deposit.clone()).unwrap();
        admit_fastlane_primary_to_mempool(&dir, recovery.clone()).unwrap();
        verify_mempool(NodeOptions {
            data_dir: dir.clone(),
        })
        .unwrap();

        let batch_file = dir.join("t5-batch.json");
        let selected = create_mempool_batch_with_max_bytes_retaining_pending(
            MempoolBatchOptions {
                data_dir: dir.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 2,
            },
            Some(2_000_000),
        )
        .unwrap();
        assert_eq!(
            selected.fastlane_primary_transactions,
            vec![deposit, recovery.clone()],
            "deposit and its dependent reveal must both be selected"
        );
        let retained = store.read_mempool().unwrap().pending_fastlane_primary;
        assert!(
            retained.iter().any(|entry| entry.transaction == recovery),
            "dependent reveal must remain in pending file until committed"
        );

        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .unwrap();
        assert_eq!(receipts.len(), 2);
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        assert_eq!(
            store.read_ledger().unwrap().fastpay_recovery_reveals.len(),
            1
        );

        fs::remove_dir_all(root_dir).unwrap();
    }
}
