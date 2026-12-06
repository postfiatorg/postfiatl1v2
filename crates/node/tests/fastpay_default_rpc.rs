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
fn request_test_governance() -> postfiat_types::root_accounts::GovernanceRoster {
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    postfiat_types::root_accounts::GovernanceRoster {
        members: vec![governor.member("request-governor".into())],
        threshold: 1,
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn guarded_request_size_limits() {
    use postfiat_crypto_provider::{
        bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
    };
    use postfiat_execution::{
        genesis_hash, owned_transfer_v3_signing_bytes, owned_unwrap_v3_signing_bytes,
        OWNED_TRANSFER_CONTEXT_V3, OWNED_UNWRAP_CONTEXT_V3,
    };
    use postfiat_node::{
        fastpay_rpc_v2::*, init_chain_from_genesis_file, GenesisFaucetKeyTarget,
        InitFromGenesisFileOptions,
    };
    use postfiat_rpc_sdk::root_accounts::{
        cosign_fastpay_order, sign_control, sign_everyday_transaction, sign_spending_guard, Domain,
        EverydayBackup, Operation, RootBackup,
    };
    use postfiat_types::{
        root_accounts::{ChainHash, EVERYDAY},
        *,
    };

    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let root_dir = unique_root();
    fs::create_dir_all(&root_dir).unwrap();
    let data_dir = root_dir.join("chain");
    let mut genesis = Genesis::new_with_validator_count("request-size-test", 2);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.account_governance = Some(request_test_governance());
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let genesis_file = root_dir.join("genesis.json");
    fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
    let backup_file = root_dir.join("fixture.json");
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: data_dir.clone(),
            node_id: "validator-0".into(),
            genesis_file: genesis_file.clone(),
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup_file.clone()),
    )
    .unwrap();
    let root: RootBackup = serde_json::from_slice(&fs::read(backup_file).unwrap()).unwrap();
    let key = EverydayBackup::generate().unwrap();
    let public = bytes_to_hex(&key.restore().unwrap().public_key);
    let store = postfiat_storage::NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().unwrap();
    let appointment = key.consent(&domain, root.address, 0).unwrap();
    for (height, control) in [
        (
            1,
            sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500),
        ),
        // The size rehearsal interleaves ordinary payments with the recovery.
        (
            2,
            sign_spending_guard(&root, &domain, 1, 2, true, Some(100_000), 0),
        ),
    ] {
        let tx = serde_json::from_slice(&control.unwrap()).unwrap();
        let receipt =
            postfiat_execution::execute_asset_transaction(&genesis, &mut ledger, &tx, height);
        assert!(receipt.accepted, "{receipt:?}");
    }
    let registry: postfiat_node::ValidatorRegistry =
        serde_json::from_slice(&fs::read(data_dir.join("validator_registry.json")).unwrap())
            .unwrap();
    let keys: Vec<_> = (1..MAX_FASTPAY_RECOVERY_VALIDATORS)
        .map(|i| {
            (
                format!("member-{i:03}"),
                ml_dsa_65_keygen_from_seed(&[i as u8; 32]),
            )
        })
        .collect();
    let mut public_keys: Vec<_> = keys
        .iter()
        .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
        .collect();
    public_keys.push((
        "validator-0".into(),
        registry.validators[0].public_key_hex.clone(),
    ));
    let reveal_committee = FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        1,
        3,
        public_keys[..12].to_vec(),
    )
    .unwrap();
    let reveal_domain = reveal_committee.certificate_domain();
    let reveal_quorum = reveal_committee.quorum;

    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        2,
        4,
        20,
        public_keys,
    )
    .unwrap();
    let cert_domain = committee.certificate_domain();
    ledger.fastpay_recovery_committees.push(committee);
    ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
        schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 1,
        max_validity_blocks: 20,
        max_recovery_blocks: 20,
        retired_schemes: Default::default(),
    });
    let inputs = |start: usize, count: usize| {
        (start..start + count)
            .map(|i| OwnedObjectRef {
                id: format!("{i:096x}"),
                version: 1,
            })
            .collect::<Vec<_>>()
    };
    let n = MAX_OWNED_INPUTS_PER_TRANSFER;
    for input in inputs(0, 3 * n) {
        ledger.owned_objects.push(OwnedObject {
            value: 1,
            id: input.id,
            version: input.version,
            asset: "PFT".into(),
            owner_pubkey_hex: public.clone(),
            owner_address: Some(root.address.to_string()),
        });
    }
    store.write_ledger(&ledger).unwrap();
    let mut tip = store.read_chain_tip().unwrap();
    tip.height = 5;
    store.write_chain_tip(&tip).unwrap();
    let recovery = FastPayOrderRecoveryV1 {
        schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
        committee_epoch: 2,
        owner_key_epoch: Some(2),
        lock_id: String::new(),
        valid_from_height: 4,
        expires_at_height: 8,
        recovery_closes_at_height: 14,
    };
    let memos = vec![
        PaymentMemo {
            memo_type: String::new(),
            memo_format: String::new(),
            memo_data: "ab".repeat(MAX_PAYMENT_MEMO_TOTAL_BYTES / MAX_PAYMENT_MEMOS),
        };
        MAX_PAYMENT_MEMOS
    ];
    let mut transfer = OwnedTransferOrderV3 {
        domain: cert_domain.clone(),
        recovery: recovery.clone(),
        inputs: inputs(0, n),
        outputs: (0..MAX_OWNED_OUTPUTS_PER_TRANSFER)
            .map(|_| OwnedOutputSpec {
                owner_pubkey_hex: public.clone(),
                asset: "PFT".into(),
                value: 1,
            })
            .collect(),
        nonce: 1,
        fee: (n - MAX_OWNED_OUTPUTS_PER_TRANSFER) as u64,
        memos: memos.clone(),
    };
    transfer.recovery.lock_id = fastpay_transfer_lock_id_v1(&transfer);
    let mut unwrap = OwnedUnwrapOrderV3 {
        domain: cert_domain,
        recovery,
        inputs: inputs(n, n),
        to_address: root.address.to_string(),
        amount: (n - 1) as u64,
        asset: "PFT".into(),
        fee: 1,
        nonce: 2,
        memos,
    };
    unwrap.recovery.lock_id = fastpay_unwrap_lock_id_v1(&unwrap);
    let sign = |family: &str, order: Vec<u8>| {
        let bytes = sign_everyday_transaction(&key, 2, family, &order).unwrap();
        let mut signed = if family == "fastpay-transfer" {
            FastPaySignedOrderV1::Transfer(serde_json::from_slice(&bytes).unwrap())
        } else {
            FastPaySignedOrderV1::Unwrap(serde_json::from_slice(&bytes).unwrap())
        };
        cosign_fastpay_order(&root, &domain, 2, &mut signed).unwrap();
        signed
    };
    let mut cancel = unwrap.clone();
    cancel.inputs = inputs(2 * n, n);
    cancel.fee = 1;
    cancel.recovery.expires_at_height = 4;
    cancel.recovery.lock_id = fastpay_unwrap_lock_id_v1(&cancel);
    let mut reveal_order = cancel.clone();
    reveal_order.inputs = inputs(0, 3);
    reveal_order.amount = 2;
    reveal_order.domain = reveal_domain;
    reveal_order.recovery.committee_epoch = 1;
    reveal_order.recovery.valid_from_height = 3;
    reveal_order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&reveal_order);
    let FastPaySignedOrderV1::Unwrap(reveal_signed) =
        sign("fastpay-unwrap", serde_json::to_vec(&reveal_order).unwrap())
    else {
        unreachable!()
    };
    let cancel = sign(
        "fastpay-cancel-unwrap",
        serde_json::to_vec(&cancel).unwrap(),
    );
    let FastPaySignedOrderV1::Transfer(signed_transfer) =
        sign("fastpay-transfer", serde_json::to_vec(&transfer).unwrap())
    else {
        unreachable!()
    };
    let FastPaySignedOrderV1::Unwrap(signed_unwrap) =
        sign("fastpay-unwrap", serde_json::to_vec(&unwrap).unwrap())
    else {
        unreachable!()
    };

    let port = free_port();
    let ready = root_dir.join("ready.json");
    let mut server = Server(spawn_rpc_serving(&data_dir, &ready, port, false, 5));
    wait_for_file(&ready);
    let call = |method: &str, name: &str, mut body: String| {
        let limit = postfiat_rpc_sdk::MAX_ROOT_FASTPAY_REQUEST_BYTES;
        eprintln!("{method} payload={} limit={limit}", body.len());
        assert!(body.len() <= limit);
        body.extend(std::iter::repeat_n(' ', limit - body.len()));
        let request = RpcRequest::empty("size", method)
            .with_param(name, body)
            .unwrap()
            .with_param("validator_id", "validator-0")
            .unwrap();
        let response = rpc_call(port, &request);
        assert!(response.ok, "{method}: {:?}", response.error);
        response.result.unwrap()
    };
    let transfer_vote = call(
        "owned_sign_v3",
        "order_json",
        serde_json::to_string(&signed_transfer).unwrap(),
    );
    let unwrap_vote = call(
        "owned_unwrap_sign_v3",
        "order_json",
        serde_json::to_string(&signed_unwrap).unwrap(),
    );
    call(
        "owned_cancel_attest_v3",
        "order_json",
        serde_json::to_string(&cancel).unwrap(),
    );
    let transfer_bytes = owned_transfer_v3_signing_bytes(&transfer);
    let unwrap_bytes = owned_unwrap_v3_signing_bytes(&unwrap);
    let mut transfers: Vec<_> = keys
        .iter()
        .map(|(id, k)| OwnedTransferVote {
            validator_id: id.clone(),
            signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &k.private_key,
                    &transfer_bytes,
                    OWNED_TRANSFER_CONTEXT_V3,
                )
                .unwrap(),
            ),
        })
        .collect();
    transfers.push(serde_json::from_value(transfer_vote).unwrap());
    let mut unwraps: Vec<_> = keys
        .iter()
        .map(|(id, k)| OwnedUnwrapVote {
            validator_id: id.clone(),
            signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &k.private_key,
                    &unwrap_bytes,
                    OWNED_UNWRAP_CONTEXT_V3,
                )
                .unwrap(),
            ),
        })
        .collect();
    unwraps.push(serde_json::from_value(unwrap_vote).unwrap());
    let cert = OwnedTransferCertificateV3 {
        order: transfer,
        owner_pubkey_hex: public.clone(),
        owner_signature_hex: signed_transfer.owner_signature_hex,
        votes: transfers,
    };
    let cert_json = serde_json::to_string(&cert).unwrap();
    let req = FastPayRpcV2Request {
        request_id: 1,
        validator_id: "validator-0".into(),
        payload: FastPayRpcV2MethodPayload::OwnedApplyV3Full(cert),
    };
    let frame = encode_fastpay_rpc_v2_request_frame_for_scheme(&req, EVERYDAY).unwrap();
    assert_eq!(
        decode_fastpay_rpc_v2_frame_for_scheme(&frame, EVERYDAY).unwrap(),
        req
    );
    assert!(decode_fastpay_rpc_v2_frame(&frame).is_err());
    call("owned_apply_v3", "cert_json", cert_json.clone());
    let retry = postfiat_node::owned_apply_report(
        postfiat_node::NodeOptions {
            data_dir: data_dir.clone(),
        },
        &cert_json,
    )
    .unwrap();
    assert_eq!((retry.consumed_count, retry.created_count), (0, 0));
    let cert = OwnedUnwrapCertificateV3 {
        order: unwrap,
        owner_pubkey_hex: public.clone(),
        owner_signature_hex: signed_unwrap.owner_signature_hex,
        votes: unwraps,
    };
    call(
        "owned_unwrap_apply_v3",
        "cert_json",
        serde_json::to_string(&cert).unwrap(),
    );
    let cert_json = serde_json::to_string(&cert).unwrap();
    let retry = postfiat_node::owned_unwrap_apply_report(
        postfiat_node::NodeOptions {
            data_dir: data_dir.clone(),
        },
        &cert_json,
    )
    .unwrap();
    assert_eq!((retry.consumed_count, retry.credited), (0, 0));
    assert!(server.0.wait().unwrap().success());
    let reveal_dir = root_dir.join("reveal-chain");
    let public_account = root_dir.join("public-account.json");
    fs::write(&public_account, serde_json::to_vec(&serde_json::json!({
        "address": root.address.to_string(), "public_key_hex": bytes_to_hex(&root.public_key(&domain).unwrap())
    })).unwrap()).unwrap();
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: reveal_dir.clone(),
            node_id: "validator-0".into(),
            genesis_file: genesis_file.clone(),
        },
        GenesisFaucetKeyTarget::PublicAccountFile(public_account.clone()),
    )
    .unwrap();
    let reveal_store = postfiat_storage::NodeStore::new(&reveal_dir);
    let recovery_inputs = std::mem::take(&mut ledger.owned_objects);
    ledger.owned_objects = recovery_inputs[..reveal_order.inputs.len()].to_vec();
    ledger.fastpay_recovery_committees = vec![reveal_committee];
    reveal_store.write_ledger(&ledger).unwrap();
    reveal_store.write_chain_tip(&tip).unwrap();
    let port = free_port();
    let ready = root_dir.join("reveal-ready.json");
    let mut server = Server(
        rpc_serve_command(&reveal_dir, &ready, port, false, 1)
            .arg("--allow-mempool-submit")
            .spawn()
            .unwrap(),
    );
    wait_for_file(&ready);
    let message = owned_unwrap_v3_signing_bytes(&reveal_order);
    let reveal_cert = OwnedUnwrapCertificateV3 {
        order: reveal_order,
        owner_pubkey_hex: reveal_signed.owner_pubkey_hex,
        owner_signature_hex: reveal_signed.owner_signature_hex,
        votes: keys[..reveal_quorum]
            .iter()
            .map(|(id, k)| OwnedUnwrapVote {
                validator_id: id.clone(),
                signature_hex: bytes_to_hex(
                    &ml_dsa_65_sign_with_context(&k.private_key, &message, OWNED_UNWRAP_CONTEXT_V3)
                        .unwrap(),
                ),
            })
            .collect(),
    };
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(reveal_cert),
        },
    };
    assert!(reveal.canonical_bytes().unwrap().len() > FASTSWAP_MAX_INTENT_BYTES);
    let mut json = serde_json::to_string(&reveal).unwrap();
    let limit = postfiat_rpc_sdk::MAX_ROOT_FASTPAY_REQUEST_BYTES;
    eprintln!(
        "reveal canonical={} payload={} limit={limit}",
        reveal.canonical_bytes().unwrap().len(),
        json.len()
    );
    assert!(json.len() <= limit);
    json.extend(std::iter::repeat_n(' ', limit - json.len()));
    let request = RpcRequest::empty("reveal", "mempool_submit_fastlane_primary")
        .with_param("fastlane_primary_json", json)
        .unwrap();
    postfiat_rpc_sdk::validate_request_for_profile(
        &request,
        Some("reveal"),
        Some(postfiat_rpc_sdk::RpcRequestKind::MempoolSubmitFastLanePrimary),
        true,
    )
    .unwrap();
    let response = rpc_call(port, &request);
    assert!(response.ok, "reveal: {:?}", response.error);
    assert_eq!(
        reveal_store
            .read_mempool()
            .unwrap()
            .pending_fastlane_primary
            .len(),
        1
    );
    assert!(server.0.wait().unwrap().success());
    let commit = |dir: &Path, tx: &FastLanePrimaryTransactionV1| {
        use postfiat_node::{
            apply_batch, create_mempool_batch, ApplyBatchOptions, MempoolBatchOptions,
        };
        let batch_file = dir.join("recovery-batch.json");
        let batch = create_mempool_batch(MempoolBatchOptions {
            data_dir: dir.into(),
            batch_file: batch_file.clone(),
            max_transactions: 1,
        })
        .unwrap();
        assert_eq!(
            batch.fastlane_primary_transactions.as_slice(),
            std::slice::from_ref(tx)
        );
        if serde_json::to_vec(tx).unwrap().len() > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES {
            let domain = postfiat_mempool_dag::MempoolBatchDomain {
                root_accounts: true,
                account_verification_units: genesis.account_verification_units,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
            };
            let budget = |candidate: &TransactionBatch, external| {
                postfiat_mempool_dag::check_account_budget_with_external_work(
                    &domain,
                    candidate,
                    |_| true,
                    external,
                )
            };
            assert!(budget(&batch, 1).is_err());
            let mut mixed = batch.clone();
            mixed.fastlane_primary_transactions.push(tx.clone());
            assert!(budget(&mixed, 0).is_err());
            let persisted = fs::read_to_string(&batch_file).unwrap();
            assert_eq!(
                persisted.lines().count(),
                1,
                "isolated recovery uses compact JSON"
            );
            assert!(serde_json::to_vec(&persisted).unwrap().len() <= 3_000_000);
        }
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.into(),
            batch_file,
            certificate_file: None,
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(
            postfiat_storage::NodeStore::new(dir)
                .read_blocks()
                .unwrap()
                .blocks
                .last()
                .unwrap()
                .receipt_ids,
            vec![receipts[0].tx_id.clone()]
        );
    };
    commit(&reveal_dir, &reveal);

    for (count, decision) in [
        (11, false),
        (11, true),
        (MAX_FASTPAY_RECOVERY_VALIDATORS, false),
    ] {
        let dir = root_dir.join(format!("recovery-{count}-{decision}"));
        init_chain_from_genesis_file(
            InitFromGenesisFileOptions {
                data_dir: dir.clone(),
                node_id: "validator-0".into(),
                genesis_file: genesis_file.clone(),
            },
            GenesisFaucetKeyTarget::PublicAccountFile(public_account.clone()),
        )
        .unwrap();
        let members: Vec<_> = (0..count)
            .map(|i| {
                (
                    format!("member-{i:03}"),
                    ml_dsa_65_keygen_from_seed(&[i as u8; 32]),
                )
            })
            .collect();
        let committee = FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            1,
            20,
            members
                .iter()
                .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
                .collect(),
        )
        .unwrap();
        let cert_domain = committee.certificate_domain();
        let votes = if count == MAX_FASTPAY_RECOVERY_VALIDATORS {
            count
        } else {
            committee.quorum
        };
        let num_inputs = if count == MAX_FASTPAY_RECOVERY_VALIDATORS {
            n
        } else {
            1
        };
        ledger.owned_objects = recovery_inputs[..num_inputs].to_vec();
        ledger.fastpay_recovery_committees = vec![committee];
        let store = postfiat_storage::NodeStore::new(&dir);
        store.write_ledger(&ledger).unwrap();
        if count != MAX_FASTPAY_RECOVERY_VALIDATORS {
            store.write_chain_tip(&tip).unwrap();
        }
        let mut order = OwnedTransferOrderV3 {
            domain: cert_domain.clone(),
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                owner_key_epoch: Some(2),
                lock_id: String::new(),
                valid_from_height: 3,
                expires_at_height: 4,
                recovery_closes_at_height: if decision { 6 } else { 9 },
            },
            inputs: inputs(0, num_inputs),
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: public.clone(),
                asset: "PFT".into(),
                value: num_inputs as u64,
            }],
            fee: 0,
            nonce: 19,
            memos: vec![],
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let order_json = serde_json::to_vec(&order).unwrap();
        let family = if decision {
            "fastpay-cancel-transfer"
        } else {
            "fastpay-transfer"
        };
        let mut signed_order = FastPaySignedOrderV1::Transfer(
            serde_json::from_slice(
                &sign_everyday_transaction(&key, 2, family, &order_json).unwrap(),
            )
            .unwrap(),
        );
        cosign_fastpay_order(&root, &domain, 2, &mut signed_order).unwrap();
        let operation = if decision {
            let cancel_attestations = members[..votes]
                .iter()
                .map(|(id, k)| {
                    let mut a = FastPayCancelAttestationV1 {
                        schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                        domain: cert_domain.clone(),
                        committee_epoch: 1,
                        lock_id: order.recovery.lock_id.clone(),
                        inputs: order.inputs.clone(),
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
            FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 6,
                    signed_order,
                    cancel_attestations,
                },
            }
        } else {
            let FastPaySignedOrderV1::Transfer(signed) = signed_order else {
                unreachable!()
            };
            let message = owned_transfer_v3_signing_bytes(&order);
            let votes = members[..votes]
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
            FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                    order,
                    owner_pubkey_hex: signed.owner_pubkey_hex,
                    owner_signature_hex: signed.owner_signature_hex,
                    votes,
                }),
            }
        };
        let tx = FastLanePrimaryTransactionV1 { operation };
        eprintln!(
            "members={count} decision={decision} inputs={num_inputs} payload={}",
            serde_json::to_vec(&tx).unwrap().len()
        );
        assert!(tx.canonical_bytes_for_profile(false).is_err());
        if count == MAX_FASTPAY_RECOVERY_VALIDATORS {
            assert!(
                serde_json::to_vec(&tx).unwrap().len()
                    > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
            );
        }
        if count == MAX_FASTPAY_RECOVERY_VALIDATORS {
            let receiver = RootBackup::generate(&domain).unwrap().address.to_string();
            let pay = || {
                let quote =
                    postfiat_node::transfer_fee_quote(postfiat_node::TransferFeeQuoteOptions {
                        data_dir: dir.clone(),
                        from: root.address.to_string(),
                        to: receiver.clone(),
                        amount: 10,
                        sequence: None,
                        memo_type: None,
                        memo_format: None,
                        memo_data: None,
                    })
                    .unwrap();
                let signed = postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
                    postfiat_rpc_sdk::WalletAccount::Appointed {
                        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
                        backup: &key,
                        owner: root.address,
                        epoch: 2,
                        chain_id: &genesis.chain_id,
                        genesis_hash: &genesis_hash(&genesis),
                        protocol_version: genesis.protocol_version,
                    },
                    postfiat_rpc_sdk::WalletSignTransferFields {
                        chain_id: genesis.chain_id.clone(),
                        genesis_hash: genesis_hash(&genesis),
                        protocol_version: genesis.protocol_version,
                        to: receiver.clone(),
                        amount: 10,
                        fee: quote.minimum_fee,
                        sequence: quote.sequence,
                    },
                )
                .unwrap();
                postfiat_node::submit_signed_transfer_json_to_mempool(
                    postfiat_node::SignedTransferJsonSubmitOptions {
                        data_dir: dir.clone(),
                        signed_transfer_json: serde_json::to_string(&signed).unwrap(),
                    },
                )
                .unwrap();
            };

            for _ in 0..5 {
                pay();
                let path = dir.join("setup-batch.json");
                postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
                    data_dir: dir.clone(),
                    batch_file: path.clone(),
                    max_transactions: 1,
                })
                .unwrap();
                let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
                    data_dir: dir.clone(),
                    batch_file: path,
                    certificate_file: None,
                })
                .unwrap();
                assert!(receipts[0].accepted);
            }
            // An oversized, unsigned fixture must never enter the pending file.
            let mut invalid = tx.clone();
            let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(ref mut certificate),
            } = invalid.operation
            else {
                unreachable!()
            };
            certificate.owner_signature_hex = "0".repeat(limit);
            let error = postfiat_node::admit_fastlane_primary_to_mempool(&dir, invalid.clone())
                .unwrap_err();
            assert!(
                error.to_string().contains("compact transaction size"),
                "{error}"
            );
            assert!(store.read_mempool().unwrap().is_empty());
            // A snapshot from before the admission check can still be opened.
            let mut pending = store.read_mempool().unwrap();
            pending
                .pending_fastlane_primary
                .push(MempoolFastLanePrimaryEntry::new(
                    "obsolete".to_string(),
                    invalid,
                ));
            store.write_mempool(&pending).unwrap();
            assert_eq!(
                postfiat_node::prune_unexecutable_mempool_entries(&dir).unwrap(),
                1
            );
            // Exercise the request ceiling over RPC with a valid full-committee reveal.
            let port = free_port();
            let ready = dir.join("rpc-ready.json");
            let mut rpc = Server(
                rpc_serve_command(&dir, &ready, port, false, 1)
                    .arg("--allow-mempool-submit")
                    .spawn()
                    .unwrap(),
            );
            wait_for_file(&ready);
            let mut json = serde_json::to_string(&tx).unwrap();
            json.extend(std::iter::repeat_n(' ', limit - json.len()));
            let request = RpcRequest::empty("full-reveal", "mempool_submit_fastlane_primary")
                .with_param("fastlane_primary_json", json)
                .unwrap();
            let reply = rpc_call(port, &request);
            assert!(reply.ok, "{:?}", reply.error);
            assert!(rpc.0.wait().unwrap().success());
            assert_eq!(
                store.read_mempool().unwrap().pending_fastlane_primary.len(),
                1
            );

            pay();
            certify_and_replay_recovery(&dir, &tx);
            assert_eq!(
                store.read_ledger().unwrap().fastpay_recovery_reveals.len(),
                1
            );
            assert_eq!(store.read_mempool().unwrap().pending.len(), 1);
            for height in [7, 8] {
                pay();
                let path = dir.join("payments.json");
                let batch =
                    postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
                        data_dir: dir.clone(),
                        batch_file: path.clone(),
                        max_transactions: 4,
                    })
                    .unwrap();
                assert_eq!(batch.transactions.len(), if height == 7 { 2 } else { 1 });
                let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
                    data_dir: dir.clone(),
                    batch_file: path,
                    certificate_file: None,
                })
                .unwrap();
                assert!(receipts.iter().all(|r| r.accepted));
            }
            assert_eq!(
                store
                    .read_ledger()
                    .unwrap()
                    .account(&receiver)
                    .unwrap()
                    .balance,
                80
            );
        } else {
            postfiat_node::admit_fastlane_primary_to_mempool(&dir, tx.clone()).unwrap();
            commit(&dir, &tx);
        }
    }
    fs::remove_dir_all(root_dir).unwrap();
}

/// Certify the isolated batch using a remote proposer and voter, then replay the
/// archived block on a third copy of the five-block fixture prefix.
#[cfg(feature = "new-devnet-accounts")]
fn certify_and_replay_recovery(dir: &Path, tx: &postfiat_types::FastLanePrimaryTransactionV1) {
    use postfiat_node::*;
    use postfiat_storage::NodeStore;
    fn copy_fixture(from: &Path, to: &Path) {
        fs::create_dir(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_fixture(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }
    struct Peer(Child);
    impl Drop for Peer {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let store = NodeStore::new(dir);
    let batch_file = dir.join("recovery-batch.json");
    let batch = create_mempool_batch_with_max_bytes_retaining_pending(
        MempoolBatchOptions {
            data_dir: dir.into(),
            batch_file: batch_file.clone(),
            max_transactions: 64,
        },
        Some(2_000_000),
    )
    .unwrap();
    assert_eq!(
        batch.fastlane_primary_transactions.as_slice(),
        std::slice::from_ref(tx)
    );
    let persisted = fs::read_to_string(&batch_file).unwrap();
    assert_eq!(persisted.lines().count(), 1);
    let escaped = serde_json::to_vec(&persisted).unwrap().len();
    assert!(escaped <= MAX_VALIDATOR_LOOP_BLOCK_BYTES);
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: dir.into(),
        verify_block_log: false,
        batch_kind: Some("transparent".into()),
        batch_file: batch_file.clone(),
        proposal_file: dir.join("unsigned.json"),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .unwrap();
    assert_eq!(proposal.block_height, 6);
    let peer = dir.with_extension("peer");
    let replay = dir.with_extension("replay");
    copy_fixture(dir, &peer);
    copy_fixture(dir, &replay);
    let remote = &proposal.proposer;
    let local = if remote == "validator-0" {
        "validator-1"
    } else {
        "validator-0"
    };
    let peer_store = NodeStore::new(&peer);
    for (store, id) in [(&store, local), (&peer_store, remote)] {
        store
            .write_node_state(&postfiat_types::NodeState::initialized(id))
            .unwrap();
        remove_rpc_read_summary_at_start_up(store.data_dir()).unwrap();
    }
    let genesis = store.read_genesis().unwrap();
    let mut peers = Vec::new();
    for id in ["validator-0", "validator-1"] {
        let port = free_port();
        peers.push(
            serde_json::json!({"node_id":id,"host":"127.0.0.1","p2p_port":port,
            "rpc_port":port,"p2p_address":format!("127.0.0.1:{port}")}),
        );
    }
    let topology = dir.join("topology.json");
    fs::write(&topology, serde_json::to_vec(&serde_json::json!({
        "topology_id":"recovery-limits","chain_id":genesis.chain_id,
        "genesis_hash":postfiat_execution::genesis_hash(&genesis),"protocol_version":genesis.protocol_version,
        "peers":peers,
    })).unwrap()).unwrap();
    let ready = peer.join("transport-ready.json");
    let mut listener = Peer(
        Command::new(node_bin())
            .args([
                "transport-validator-serve",
                "--unsafe-devnet-file-signer",
                "--unsafe-devnet-json-storage",
                "--bind-host",
                "127.0.0.1",
                "--max-connections",
                "16",
                "--timeout-ms",
                "30000",
            ])
            .arg("--data-dir")
            .arg(&peer)
            .arg("--topology")
            .arg(&topology)
            .arg("--key-file")
            .arg(peer.join("validator_keys.json"))
            .arg("--vote-dir")
            .arg(peer.join("votes"))
            .env("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", &ready)
            .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(180);
    while !ready.is_file() {
        assert!(
            listener.0.try_wait().unwrap().is_none(),
            "fixture peer exited"
        );
        assert!(Instant::now() < deadline, "fixture peer failed to bind");
        thread::sleep(Duration::from_millis(20));
    }
    let artifacts = dir.join("round");
    let result = Command::new(node_bin())
        .args([
            "transport-peer-certified-batch-round",
            "--timeout-ms",
            "30000",
        ])
        .arg("--data-dir")
        .arg(dir)
        .arg("--topology")
        .arg(topology)
        .arg("--key-file")
        .arg(dir.join("validator_keys.json"))
        .arg("--batch-file")
        .arg(&batch_file)
        .arg("--artifact-dir")
        .arg(&artifacts)
        .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "0")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let round: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(round["round_ok"], true, "{round}");
    assert_eq!(round["proposal_signature_signer"], remote.as_str());
    assert_eq!(round["remote_vote_count"], 1);
    let blocks = store.read_blocks().unwrap();
    let block = blocks.blocks.last().unwrap();
    assert_eq!(block.header.height, 6);
    assert_eq!(
        peer_store.read_blocks().unwrap().blocks.last().unwrap(),
        block
    );
    let archived = store.read_batch_archive().unwrap();
    let entry = archived
        .batches
        .iter()
        .find(|e| e.batch_id == batch.batch_id)
        .unwrap();
    let path = replay.join("archived-batch.json");
    let record = replay.join("archived-block.json");
    fs::write(&path, &entry.payload_json).unwrap();
    fs::write(&record, serde_json::to_vec(block).unwrap()).unwrap();
    let replayed = apply_batch_with_replay(
        ApplyBatchOptions {
            data_dir: replay.clone(),
            batch_file: path,
            certificate_file: Some(artifacts.join("block-certificate.json")),
        },
        Some(record),
    )
    .unwrap();
    assert!(replayed.receipts[0].accepted);
    assert_eq!(
        NodeStore::new(&replay)
            .read_blocks()
            .unwrap()
            .blocks
            .last()
            .unwrap(),
        block
    );
    eprintln!("certified recovery: compact={} escaped={escaped} height={} remote votes=1 archived replay matched", serde_json::to_vec(tx).unwrap().len(),block.header.height);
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
        genesis.account_governance = enabled.then(request_test_governance);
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
        genesis.account_governance = enabled.then(request_test_governance);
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
