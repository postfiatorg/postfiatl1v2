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
        cosign_fastpay_order, sign_control, sign_everyday_transaction, sign_fastpay_guard, Domain,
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
        (2, sign_fastpay_guard(&root, &domain, 1, true, 0)),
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
mod guarded_recovery_item1_tests {
    use super::*;
    use postfiat_crypto_provider::{
        bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
        MlDsa65KeyPair,
    };
    use postfiat_execution::{
        genesis_hash, owned_transfer_v3_signing_bytes, OWNED_TRANSFER_CONTEXT_V3,
    };
    use postfiat_node::{
        admit_fastlane_primary_to_mempool, apply_batch, apply_batch_with_replay,
        create_mempool_batch, create_mempool_batch_with_max_bytes_retaining_pending,
        init_chain_from_genesis_file, prune_unexecutable_mempool_entries,
        remove_rpc_read_summary_at_start_up, submit_signed_transfer_json_to_mempool,
        transfer_fee_quote, verify_mempool, write_topology_from_genesis_file, ApplyBatchOptions,
        GenesisFaucetKeyTarget, InitFromGenesisFileOptions, MempoolBatchOptions, NodeOptions,
        SignedTransferJsonSubmitOptions, TopologyFromGenesisFileOptions, TransferFeeQuoteOptions,
        ValidatorKeyFile, ValidatorRegistry, MAX_VALIDATOR_LOOP_BLOCK_BYTES, VALIDATOR_KEYS_FILE,
    };
    use postfiat_rpc_sdk::root_accounts::{
        cosign_fastpay_order, sign_control, sign_everyday_transaction, sign_fastpay_guard, Domain,
        EverydayBackup, Operation, RootBackup,
    };
    use postfiat_storage::{
        transactional::NamedStateValue, CurrentStateUpdate, NodeStore, OrderedHistoryCommitment,
    };
    use postfiat_types::{root_accounts::ChainHash, *};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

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
        json_storage: bool,
    ) -> ChildGuard {
        let mut command = Command::new(node_bin());
        let spool_dir = data_dir.join("rpc-spool");
        let port = port.to_string();
        let max_requests = max_requests.to_string();
        command.arg("rpc-serve");
        if json_storage {
            command.arg("--unsafe-devnet-json-storage");
        }
        command.args([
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

    fn json_escaped_len(s: &str) -> usize {
        serde_json::to_vec(s).unwrap().len()
    }

    fn make_committee_members(count: usize, id_pad: usize) -> Vec<(String, MlDsa65KeyPair)> {
        let suffix = "x".repeat(id_pad);
        (0..count)
            .map(|i| {
                (
                    format!("member-{i:03}{suffix}"),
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
    fn build_signed_decision(
        root: &RootBackup,
        key: &EverydayBackup,
        domain: &Domain,
        committee: &FastPayRecoveryCommitteeV1,
        members: &[(String, MlDsa65KeyPair)],
        inputs: Vec<OwnedObjectRef>,
        valid_from_height: u64,
        expires_at_height: u64,
        recovery_closes_at_height: u64,
        submitted_at_height: u64,
        memos: Vec<PaymentMemo>,
        attestation_count: usize,
    ) -> FastLanePrimaryTransactionV1 {
        let public = bytes_to_hex(&key.restore().unwrap().public_key);
        let cert_domain = committee.certificate_domain();
        let value = inputs.len() as u64;
        let mut order = OwnedTransferOrderV3 {
            domain: cert_domain.clone(),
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
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: public,
                asset: "PFT".into(),
                value,
            }],
            fee: 0,
            nonce: 21,
            memos,
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let order_json = serde_json::to_vec(&order).unwrap();
        let mut signed_order = FastPaySignedOrderV1::Transfer(
            serde_json::from_slice(
                &sign_everyday_transaction(key, 2, "fastpay-cancel-transfer", &order_json).unwrap(),
            )
            .unwrap(),
        );
        cosign_fastpay_order(root, domain, 2, &mut signed_order).unwrap();
        let cancel_attestations = members[..attestation_count]
            .iter()
            .map(|(id, k)| {
                let mut a = FastPayCancelAttestationV1 {
                    schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                    domain: cert_domain.clone(),
                    committee_epoch: committee.committee_epoch,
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
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height,
                    signed_order,
                    cancel_attestations,
                },
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_signed_reveal(
        root: &RootBackup,
        key: &EverydayBackup,
        domain: &Domain,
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
        let mut signed_order = FastPaySignedOrderV1::Transfer(
            serde_json::from_slice(
                &sign_everyday_transaction(key, 2, "fastpay-transfer", &order_json).unwrap(),
            )
            .unwrap(),
        );
        cosign_fastpay_order(root, domain, 2, &mut signed_order).unwrap();
        let FastPaySignedOrderV1::Transfer(signed) = signed_order else {
            unreachable!()
        };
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
        setup_seeded_root_chain_with_options(
            root_dir,
            name,
            validator_count,
            committee_members,
            input_count,
            false,
            None,
        )
    }

    fn setup_seeded_root_chain_with_options(
        root_dir: &Path,
        name: &str,
        validator_count: u32,
        committee_members: &[(String, MlDsa65KeyPair)],
        input_count: usize,
        transactional: bool,
        consensus_v2_from: Option<u64>,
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
        let init_dir = if transactional {
            root_dir.join(format!("{name}-init-tmp"))
        } else {
            root_dir.join(name)
        };
        let data_dir = root_dir.join(name);
        let mut genesis = Genesis::new_with_validator_count("decision-size-test", validator_count);
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        genesis.ordered_history_v2_activation_height = transactional.then_some(1);
        genesis.consensus_v2_activation_height = consensus_v2_from;
        genesis.heartbeat_block_activation_height = consensus_v2_from;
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
                data_dir: init_dir.clone(),
                node_id: "validator-0".into(),
                genesis_file,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(backup_file.clone()),
        )
        .unwrap();
        if transactional {
            fs::create_dir_all(&data_dir).unwrap();
            for entry in fs::read_dir(&init_dir).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name();
                if name.to_string_lossy().ends_with(".redb")
                    || name.to_string_lossy().ends_with(".redb.lock")
                {
                    continue;
                }
                let dest = data_dir.join(&name);
                if entry.file_type().unwrap().is_dir() {
                    copy_dir_recursive(&entry.path(), &dest);
                } else {
                    fs::copy(entry.path(), dest).unwrap();
                }
            }
        }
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
        ledger.fastpay_recovery_committees = vec![committee.clone()];
        ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
            retired_schemes: Default::default(),
        });
        store.write_ledger(&ledger).unwrap();
        if transactional {
            let tip = store.read_chain_tip().unwrap();
            let commitment = OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(&genesis),
                genesis.protocol_version,
            )
            .unwrap();
            let governance = store.read_governance().unwrap();
            let shielded = store.read_shielded().unwrap();
            let bridge = store.read_bridge().unwrap();
            let node_state = store.read_node_state().unwrap();
            let registry: ValidatorRegistry = serde_json::from_slice(
                &fs::read(data_dir.join("validator_registry.json")).unwrap(),
            )
            .unwrap();
            let additional = [NamedStateValue {
                domain: "validator_registry".to_owned(),
                canonical_bytes: serde_json::to_vec(&registry).unwrap(),
            }];
            let tx_store = store.transactional_store().unwrap();
            tx_store
                .initialize_with_activation(
                    &tip,
                    &commitment,
                    CurrentStateUpdate {
                        ledger: Some(&ledger),
                        governance: Some(&governance),
                        shielded: Some(&shielded),
                        bridge: Some(&bridge),
                        node_state: Some(&node_state),
                        additional: &additional,
                    },
                    Some(1),
                )
                .unwrap();
            tx_store.verify_and_mark_full_integrity().unwrap();
        }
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

    fn write_isolated_validator_keys(data_dirs: &[PathBuf], key_file: &ValidatorKeyFile) {
        for (index, data_dir) in data_dirs.iter().enumerate() {
            let node_id = format!("validator-{index}");
            let record = key_file
                .validators
                .iter()
                .find(|r| r.node_id == node_id)
                .expect("validator key record")
                .clone();
            let isolated = serde_json::to_vec_pretty(&ValidatorKeyFile {
                validators: vec![record],
            })
            .unwrap();
            let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
            fs::write(&key_path, isolated).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    fn reserve_loop_base_port(count: usize) -> u16 {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos() as u16;
        for offset in 0..512u16 {
            let base = 32_000u16 + (seed.wrapping_add(offset.wrapping_mul(11)) % 18_000);
            let ok = (0..count).all(|i| {
                TcpListener::bind(("127.0.0.1", base + i as u16 * 2)).is_ok()
                    && TcpListener::bind(("127.0.0.1", base + 100 + i as u16)).is_ok()
            });
            if ok {
                return base;
            }
        }
        panic!("could not reserve {count} free ports");
    }

    fn spawn_validator_network(
        data_dirs: &[PathBuf],
        topology_file: &Path,
        json_storage: bool,
    ) -> Vec<ChildGuard> {
        let mut nodes = Vec::with_capacity(data_dirs.len());
        let mut ready_files = Vec::with_capacity(data_dirs.len());
        for (index, dir) in data_dirs.iter().enumerate() {
            let ready = dir.join("transport-validator-ready.json");
            let log_path = dir.join("validator-node.log");
            let log_file = fs::File::create(&log_path).unwrap();
            let mut cmd = Command::new(node_bin());
            cmd.arg("transport-validator-node");
            if json_storage {
                cmd.arg("--unsafe-devnet-json-storage");
            }
            cmd.args([
                "--unsafe-devnet-file-signer",
                "--bind-host",
                "127.0.0.1",
                "--max-connections",
                "64",
                "--timeout-ms",
                "30000",
                "--heartbeat-ms",
                "600000",
                "--view-timeout-ms",
                "15000",
                "--poll-ms",
                "50",
                "--round-timeout-ms",
                "30000",
                "--send-retries",
                "3",
                "--retry-backoff-ms",
                "100",
            ])
            .arg("--data-dir")
            .arg(dir)
            .arg("--topology")
            .arg(topology_file)
            .arg("--key-file")
            .arg(dir.join(VALIDATOR_KEYS_FILE))
            .arg("--vote-dir")
            .arg(dir.join("votes"))
            .env("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", &ready)
            .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file));
            let child = ChildGuard(cmd.spawn().unwrap_or_else(|e| {
                panic!("spawn validator-{index}: {e}");
            }));
            nodes.push(child);
            ready_files.push(ready);
        }
        let deadline = Instant::now() + Duration::from_secs(180);
        for (index, ready) in ready_files.iter().enumerate() {
            let heartbeat = data_dirs[index].join("validator-loop/heartbeat.json");
            while !ready.is_file() || !heartbeat.is_file() {
                if let Some(status) = nodes[index].0.try_wait().unwrap() {
                    let log = fs::read_to_string(data_dirs[index].join("validator-node.log"))
                        .unwrap_or_default();
                    panic!("validator-{index} exited early ({status}): {log}");
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for validator-{index} ready"
                );
                thread::sleep(Duration::from_millis(25));
            }
        }
        nodes
    }

    fn wait_all_nodes_height(data_dirs: &[PathBuf], target_height: u64, timeout_secs: u64) {
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let heights: Vec<u64> = data_dirs
                .iter()
                .map(|dir| {
                    NodeStore::new(dir)
                        .read_chain_tip()
                        .map(|t| t.height)
                        .unwrap_or(0)
                })
                .collect();
            if heights.iter().all(|&h| h >= target_height) {
                return;
            }
            if Instant::now() >= deadline {
                let mut logs = String::new();
                for (i, dir) in data_dirs.iter().enumerate() {
                    let log =
                        fs::read_to_string(dir.join("validator-node.log")).unwrap_or_default();
                    let events = fs::read_to_string(dir.join("validator-loop/events.jsonl"))
                        .unwrap_or_default();
                    logs.push_str(&format!(
                        "\n--- validator-{i} (h={}) ---\nEVENTS:\n{}\nSTDERR:\n{}",
                        heights[i], events, log
                    ));
                }
                panic!("timed out waiting for height {target_height}; heights={heights:?}{logs}");
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn find_round_certificate(data_dirs: &[PathBuf], height: u64) -> (PathBuf, PathBuf) {
        let prefix = format!("h{height}-v");
        for dir in data_dirs {
            let rounds_dir = dir.join("validator-loop/rounds");
            let Ok(entries) = fs::read_dir(&rounds_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with(&prefix) {
                    continue;
                }
                let cert = entry.path().join("round/block-certificate.json");
                let batch = entry.path().join("batch.json");
                if cert.is_file() && batch.is_file() {
                    return (batch, cert);
                }
            }
        }
        panic!("no leader round certificate found for height {height}");
    }

    /// Item 1(a) & 1(b): signed 128-validator (q=86) 144-input decision refused
    /// at admission (never enters pending, rejected by verify_mempool if seeded,
    /// pruned cleanly, never stalls batch creation), escaped > 3,000,000 refused
    /// at admission, and signed 128-validator (q=86) 134-input decision commits
    /// as compact JSON through transport and replays cleanly.
    #[test]
    fn guarded_recovery_decision_size_cases() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(MAX_FASTPAY_RECOVERY_VALIDATORS, 0);
        let limit = MAX_ROOT_FASTPAY_REQUEST_BYTES;

        // --- Case 1(a): 128-validator (q=86), 144-input signed decision ---
        let (
            dir_144,
            genesis_144,
            domain_144,
            root_144,
            key_144,
            committee_144,
            inputs_144,
            receiver_144,
        ) = setup_seeded_root_chain(&root_dir, "decision-144", 2, &members, 144);
        assert_eq!(committee_144.quorum, 86);
        let tx_144 = build_signed_decision(
            &root_144,
            &key_144,
            &domain_144,
            &committee_144,
            &members,
            inputs_144,
            3,
            4,
            6,
            6,
            vec![],
            committee_144.quorum,
        );
        let canonical_144 = tx_144.canonical_bytes().unwrap().len();
        let compact_144 = serde_json::to_vec(&tx_144).unwrap().len();
        eprintln!(
            "case-1a (128v q=86 144-input decision): canonical={canonical_144} compact={compact_144} limit={limit}"
        );
        assert!(
            canonical_144 <= limit,
            "144-input decision should fit canonical limit: {canonical_144} > {limit}"
        );
        assert!(
            compact_144 > limit,
            "144-input decision should exceed compact JSON limit: {compact_144} <= {limit}"
        );
        // 1. Direct admission refuses it.
        let admit_err = admit_fastlane_primary_to_mempool(&dir_144, tx_144.clone()).unwrap_err();
        assert!(
            admit_err.to_string().contains("compact transaction size"),
            "unexpected admission error: {admit_err}"
        );
        let store_144 = NodeStore::new(&dir_144);
        assert!(store_144.read_mempool().unwrap().is_empty());

        // 2. CLI `--fastlane-primary-file` refuses it.
        let file_144 = root_dir.join("decision-144.json");
        fs::write(&file_144, serde_json::to_vec(&tx_144).unwrap()).unwrap();
        let cli_out = Command::new(node_bin())
            .args([
                "rpc",
                "--unsafe-devnet-json-storage",
                "--method",
                "mempool_submit_fastlane_primary",
                "--data-dir",
            ])
            .arg(&dir_144)
            .arg("--fastlane-primary-file")
            .arg(&file_144)
            .output()
            .unwrap();
        let cli_resp: RpcResponse = serde_json::from_slice(&cli_out.stdout).unwrap();
        assert!(!cli_resp.ok, "CLI unexpectedly admitted 144-input decision");
        assert!(store_144.read_mempool().unwrap().is_empty());

        // 3. Live rpc-serve refuses it.
        let port = free_port();
        let ready = root_dir.join("rpc-144.ready");
        let _rpc = spawn_rpc_serve_mode(&dir_144, &ready, port, 1, true);
        let rpc_req = RpcRequest::empty("decision-144", "mempool_submit_fastlane_primary")
            .with_param(
                "fastlane_primary_json",
                serde_json::to_string(&tx_144).unwrap(),
            )
            .unwrap();
        let rpc_resp = rpc_call_long(port, &rpc_req);
        assert!(
            !rpc_resp.ok,
            "rpc-serve unexpectedly admitted 144-input decision"
        );
        assert!(store_144.read_mempool().unwrap().is_empty());
        drop(_rpc);

        // 4. If seeded into an older pending file, verify_mempool flags it,
        // prune removes it, and batch creation does not stall.
        let tx_144_id = bytes_to_hex(&tx_144.tx_id_for_profile(true).unwrap().0);
        let mut seeded = store_144.read_mempool().unwrap();
        seeded
            .pending_fastlane_primary
            .push(MempoolFastLanePrimaryEntry::new(
                tx_144_id.clone(),
                tx_144.clone(),
            ));
        store_144.write_mempool(&seeded).unwrap();
        let verify_err = verify_mempool(NodeOptions {
            data_dir: dir_144.clone(),
        })
        .expect_err("verify_mempool must reject oversized guarded recovery in pending file");
        assert!(
            verify_err.to_string().contains("compact transaction size"),
            "unexpected verify_mempool error: {verify_err}"
        );
        assert_eq!(prune_unexecutable_mempool_entries(&dir_144).unwrap(), 1);
        assert!(store_144.read_mempool().unwrap().is_empty());

        // Seed again alongside an ordinary transfer: batch creation skips oversized
        // entry and commits the ordinary transfer cleanly.
        let mut seeded = store_144.read_mempool().unwrap();
        seeded
            .pending_fastlane_primary
            .push(MempoolFastLanePrimaryEntry::new(tx_144_id, tx_144.clone()));
        store_144.write_mempool(&seeded).unwrap();
        submit_ordinary_transfer(&dir_144, &genesis_144, &root_144, &key_144, &receiver_144);
        let batch_144 = create_mempool_batch(MempoolBatchOptions {
            data_dir: dir_144.clone(),
            batch_file: dir_144.join("progress.batch.json"),
            max_transactions: 16,
        })
        .unwrap();
        assert_eq!(batch_144.transactions.len(), 1);
        assert!(batch_144.fastlane_primary_transactions.is_empty());
        assert!(store_144.read_mempool().unwrap().is_empty());

        // --- Escaped batch > MAX_VALIDATOR_LOOP_BLOCK_BYTES refused at admission ---
        // A guarded recovery whose compact JSON is <= 2 MiB (850,000 quotes in a memo
        // field encode as 1,700,000 bytes of `\"` in compact JSON) passes canonical and
        // compact limits, then expands past 3,000,000 bytes when escaped as batch_json.
        let mut escaped_over = tx_144.clone();
        if let FastLanePrimaryOperationV1::FastPayRecoveryDecision { ref mut request } =
            escaped_over.operation
        {
            request.cancel_attestations.truncate(1);
            request.cancel_attestations[0].inputs.truncate(1);
            if let FastPaySignedOrderV1::Transfer(ref mut signed) = request.signed_order {
                signed.order.inputs.truncate(1);
                signed.order.memos = vec![PaymentMemo {
                    memo_type: "\"".repeat(850_000),
                    memo_format: String::new(),
                    memo_data: String::new(),
                }];
            }
        }
        let compact_over = serde_json::to_vec(&escaped_over).unwrap().len();
        assert!(
            compact_over <= limit,
            "escaped-over fixture must fit compact cap: {compact_over}"
        );
        let escaped_err = admit_fastlane_primary_to_mempool(&dir_144, escaped_over).unwrap_err();
        eprintln!("escaped-over refused at admission: compact={compact_over} error={escaped_err}");
        assert!(
            escaped_err.to_string().contains("escaped batch size"),
            "unexpected escaped-over error: {escaped_err}"
        );
        assert!(store_144.read_mempool().unwrap().is_empty());

        // --- Case 1(b): 128-validator (q=86), 134-input signed decision ---
        let (
            dir_134,
            _genesis_134,
            domain_134,
            root_134,
            key_134,
            committee_134,
            inputs_134,
            _recv_134,
        ) = setup_seeded_root_chain(&root_dir, "decision-134", 2, &members, 134);
        let tx_134 = build_signed_decision(
            &root_134,
            &key_134,
            &domain_134,
            &committee_134,
            &members,
            inputs_134,
            3,
            4,
            6,
            6,
            vec![],
            committee_134.quorum,
        );
        let canonical_134 = tx_134.canonical_bytes().unwrap().len();
        let compact_134 = serde_json::to_vec(&tx_134).unwrap().len();
        let pretty_batch_134 = serde_json::to_string_pretty(&TransactionBatch {
            batch_id: "0".repeat(96),
            transactions: vec![],
            payments_v2: vec![],
            asset_transactions: vec![],
            atomic_swap_transactions: vec![],
            fastlane_primary_transactions: vec![tx_134.clone()],
            escrow_transactions: vec![],
            nft_transactions: vec![],
            offer_transactions: vec![],
            heartbeat_height: None,
        })
        .unwrap();
        let pretty_escaped_134 = json_escaped_len(&pretty_batch_134);
        eprintln!(
            "case-1b (128v q=86 134-input decision): canonical={canonical_134} compact={compact_134} pretty_escaped={pretty_escaped_134}"
        );
        assert!(canonical_134 <= limit);
        assert!(compact_134 <= limit);
        assert!(
            pretty_escaped_134 > MAX_VALIDATOR_LOOP_BLOCK_BYTES,
            "134-input decision pretty-printed escaped size should exceed 3,000,000: {pretty_escaped_134}"
        );
        let port = free_port();
        let ready = root_dir.join("rpc-134.ready");
        let _rpc = spawn_rpc_serve_mode(&dir_134, &ready, port, 1, true);
        let rpc_req = RpcRequest::empty("decision-134", "mempool_submit_fastlane_primary")
            .with_param(
                "fastlane_primary_json",
                serde_json::to_string(&tx_134).unwrap(),
            )
            .unwrap();
        let rpc_resp = rpc_call_long(port, &rpc_req);
        assert!(
            rpc_resp.ok,
            "rpc-serve rejected 134-input decision: {:?}",
            rpc_resp.error
        );
        drop(_rpc);
        verify_mempool(NodeOptions {
            data_dir: dir_134.clone(),
        })
        .unwrap();
        certify_and_replay_recovery(&dir_134, &tx_134);
        let fences = NodeStore::new(&dir_134)
            .read_ledger()
            .unwrap()
            .fastpay_version_fences;
        assert_eq!(fences.len(), 1);
        assert_eq!(fences[0].inputs.len(), 134);
        assert!(matches!(
            fences[0].decision,
            FastPayRecoveryDecisionV1::Cancelled
        ));
        fs::remove_dir_all(root_dir).unwrap();
    }

    /// Requirement (d): an ordinary transfer in the same block must not delay a
    /// large recovery message until it expires — tested for both sub-1-MiB large
    /// guarded recoveries (reveal and decision) and > 1 MiB isolated recoveries.
    #[test]
    fn guarded_recovery_not_starved_by_ordinary_transfers() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let members = make_committee_members(MAX_FASTPAY_RECOVERY_VALIDATORS, 0);

        // --- Subcase A: sub-1-MiB (~1,045 KB <= 1,048,576) 128-validator reveal
        // with one ordinary root transfer (~15 KB) arriving on every block 6..=8
        // (recovery_closes_at_height = 9). ---
        let (
            dir_rev,
            genesis_rev,
            domain_rev,
            root_rev,
            key_rev,
            committee_rev,
            inputs_rev,
            receiver_rev,
        ) = setup_seeded_root_chain(&root_dir, "sub1m-reveal", 2, &members, 950);
        let reveal_tx = build_signed_reveal(
            &root_rev,
            &key_rev,
            &domain_rev,
            &committee_rev,
            &members,
            inputs_rev,
            1,
            vec![],
            3,
            4,
            9,
            MAX_FASTPAY_RECOVERY_VALIDATORS,
        );
        let reveal_compact = serde_json::to_vec(&reveal_tx).unwrap().len();
        eprintln!(
            "subcase-a (sub-1MiB 128v 950-input reveal): compact={reveal_compact} max_batch_payload={}",
            postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
        );
        assert!(
            reveal_compact <= postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
                && reveal_compact > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES - 12_000,
            "reveal fixture should sit right under 1 MiB so an ordinary transfer (~15 KB) would overflow 1 MiB: {reveal_compact}"
        );
        admit_fastlane_primary_to_mempool(&dir_rev, reveal_tx).unwrap();
        for height in 6..=8u64 {
            submit_ordinary_transfer(&dir_rev, &genesis_rev, &root_rev, &key_rev, &receiver_rev);
            let batch_file = dir_rev.join(format!("block-{height}.batch.json"));
            let _batch = create_mempool_batch_with_max_bytes_retaining_pending(
                MempoolBatchOptions {
                    data_dir: dir_rev.clone(),
                    batch_file: batch_file.clone(),
                    max_transactions: 64,
                },
                Some(2_000_000),
            )
            .unwrap();
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: dir_rev.clone(),
                batch_file,
                certificate_file: None,
            })
            .unwrap();
            assert!(
                receipts.iter().all(|r| r.accepted),
                "height {height}: {receipts:?}"
            );
            let _ = prune_unexecutable_mempool_entries(&dir_rev).unwrap();
        }
        let ledger_rev = NodeStore::new(&dir_rev).read_ledger().unwrap();
        assert_eq!(
            ledger_rev.fastpay_recovery_reveals.len(),
            1,
            "sub-1-MiB reveal was starved past recovery_closes_at_height=9 by ordinary transfers"
        );
        // Drain any deferred ordinary transfer at height 9.
        if !NodeStore::new(&dir_rev).read_mempool().unwrap().is_empty() {
            let batch_file = dir_rev.join("block-9.batch.json");
            create_mempool_batch(MempoolBatchOptions {
                data_dir: dir_rev.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 64,
            })
            .unwrap();
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: dir_rev.clone(),
                batch_file,
                certificate_file: None,
            })
            .unwrap();
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        }
        assert_eq!(
            NodeStore::new(&dir_rev)
                .read_ledger()
                .unwrap()
                .account(&receiver_rev)
                .unwrap()
                .balance,
            80
        );

        // --- Subcase B: sub-1-MiB (~1,046 KB <= 1,048,576) 128-validator (q=86)
        // decision with submitted_at_height=6 alongside an ordinary transfer admitted
        // first for block 6. ---
        let (
            dir_dec,
            genesis_dec,
            domain_dec,
            root_dec,
            key_dec,
            committee_dec,
            inputs_dec,
            receiver_dec,
        ) = setup_seeded_root_chain(&root_dir, "sub1m-decision", 2, &members, 33);
        let dec_tx = build_signed_decision(
            &root_dec,
            &key_dec,
            &domain_dec,
            &committee_dec,
            &members,
            inputs_dec,
            3,
            4,
            6,
            6,
            vec![],
            committee_dec.quorum,
        );
        let dec_compact = serde_json::to_vec(&dec_tx).unwrap().len();
        eprintln!(
            "subcase-b (sub-1MiB 128v q=86 33-input decision): compact={dec_compact} max_batch_payload={}",
            postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
        );
        assert!(
            dec_compact <= postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
                && dec_compact > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES - 15_000,
            "decision fixture should sit right under 1 MiB: {dec_compact}"
        );
        // Submit ordinary transfer FIRST, then decision.
        submit_ordinary_transfer(&dir_dec, &genesis_dec, &root_dec, &key_dec, &receiver_dec);
        admit_fastlane_primary_to_mempool(&dir_dec, dec_tx).unwrap();
        let batch_6 = dir_dec.join("block-6.batch.json");
        create_mempool_batch_with_max_bytes_retaining_pending(
            MempoolBatchOptions {
                data_dir: dir_dec.clone(),
                batch_file: batch_6.clone(),
                max_transactions: 64,
            },
            Some(2_000_000),
        )
        .unwrap();
        let receipts_6 = apply_batch(ApplyBatchOptions {
            data_dir: dir_dec.clone(),
            batch_file: batch_6,
            certificate_file: None,
        })
        .unwrap();
        assert!(receipts_6.iter().all(|r| r.accepted), "{receipts_6:?}");
        assert_eq!(
            NodeStore::new(&dir_dec)
                .read_ledger()
                .unwrap()
                .fastpay_version_fences
                .len(),
            1,
            "sub-1-MiB decision was delayed past submitted_at_height=6 by ordinary transfer"
        );
        // Ordinary transfer commits cleanly in block 7.
        let batch_7 = dir_dec.join("block-7.batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: dir_dec.clone(),
            batch_file: batch_7.clone(),
            max_transactions: 64,
        })
        .unwrap();
        let receipts_7 = apply_batch(ApplyBatchOptions {
            data_dir: dir_dec.clone(),
            batch_file: batch_7,
            certificate_file: None,
        })
        .unwrap();
        assert!(receipts_7.iter().all(|r| r.accepted), "{receipts_7:?}");
        assert_eq!(
            NodeStore::new(&dir_dec)
                .read_ledger()
                .unwrap()
                .account(&receiver_dec)
                .unwrap()
                .balance,
            60
        );
        fs::remove_dir_all(root_dir).unwrap();
    }

    /// Requirement (b): On a running 4-validator local root-profile network
    /// (`transport-validator-node` x 4 + `rpc-serve` on a non-leader), send BOTH
    /// the largest supported signed FastPayRecoveryDecision (exact 2,097,152-byte
    /// compact JSON ceiling, 128 validators, q=86, 136 inputs, transactional redb
    /// storage, full genesis-to-tip `verify-blocks` replay) AND the largest
    /// supported signed FastPayRecoveryReveal (128 validators, 128 votes, 2,048
    /// inputs, 8 ML-DSA-87 outputs, 4 max memos) through every limit in the table,
    /// show each committed in a block across all 4 validators, and replay it.
    #[test]
    fn guarded_recovery_largest_supported_on_running_network() {
        let root_dir = unique_root();
        fs::create_dir_all(&root_dir).unwrap();
        let limit = MAX_ROOT_FASTPAY_REQUEST_BYTES;

        // =====================================================================
        // PART A: Exact 2,097,152-byte compact JSON FastPayRecoveryDecision
        // on a running 4-validator transactional (redb) consensus-v2 root network.
        // =====================================================================
        let part_a = root_dir.join("part-a-decision");
        fs::create_dir_all(&part_a).unwrap();
        let validator_ids: Vec<String> = (0..4).map(|i| format!("validator-{i}")).collect();

        // First measure with id_pad=0 so we can tune validator_id padding + 1 valid memo
        // to hit EXACTLY 2,097,152 compact JSON bytes (zero trailing whitespace).
        let probe_members = make_committee_members(MAX_FASTPAY_RECOVERY_VALIDATORS, 0);
        let (_probe_dir, probe_gen, probe_dom, probe_root, probe_key, probe_comm, probe_inputs, _) =
            setup_seeded_root_chain(&part_a, "probe-136", 4, &probe_members, 136);
        let probe_tx = build_signed_decision(
            &probe_root,
            &probe_key,
            &probe_dom,
            &probe_comm,
            &probe_members,
            probe_inputs,
            3,
            4,
            6,
            6,
            vec![],
            probe_comm.quorum,
        );
        let probe_len = serde_json::to_vec(&probe_tx).unwrap().len();
        eprintln!(
            "probe 128v q=86 136-input decision (id_pad=0): compact={probe_len} limit={limit}"
        );
        assert!(
            probe_len <= limit,
            "136-input decision must fit within 2,097,152: {probe_len}"
        );
        let slack = limit - probe_len;
        let id_pad = if slack >= 86 { (slack - 50) / 86 } else { 0 };
        let members = make_committee_members(MAX_FASTPAY_RECOVERY_VALIDATORS, id_pad);

        // Build a 4-validator transactional (redb) consensus-v2 root-profile chain at height 5.
        let (setup_dir, _genesis, domain, root, key, committee, real_inputs, _) =
            setup_seeded_root_chain_with_options(
                &part_a,
                "seed-a-tx",
                4,
                &members,
                136,
                true,
                Some(6),
            );
        assert!(
            NodeStore::new(&setup_dir)
                .transactional_storage_active()
                .unwrap(),
            "part-a must exercise transactional redb storage"
        );
        let genesis_file = part_a.join("seed-a-tx-genesis.json");
        let all_keys: ValidatorKeyFile =
            serde_json::from_slice(&fs::read(setup_dir.join(VALIDATOR_KEYS_FILE)).unwrap())
                .unwrap();

        // Construct the exact 2,097,152-byte compact JSON signed decision for height 6.
        let base_tx = build_signed_decision(
            &root,
            &key,
            &domain,
            &committee,
            &members,
            real_inputs.clone(),
            3,
            4,
            6,
            6,
            vec![],
            committee.quorum,
        );
        let base_len = serde_json::to_vec(&base_tx).unwrap().len();
        let exact_memo_needed = limit - base_len;
        let empty_memo_tx = build_signed_decision(
            &root,
            &key,
            &domain,
            &committee,
            &members,
            real_inputs.clone(),
            3,
            4,
            6,
            6,
            vec![PaymentMemo {
                memo_type: String::new(),
                memo_format: String::new(),
                memo_data: String::new(),
            }],
            committee.quorum,
        );
        let memo_wrapper_bytes = serde_json::to_vec(&empty_memo_tx).unwrap().len() - base_len;
        assert!(
            exact_memo_needed >= memo_wrapper_bytes,
            "exact_memo_needed={exact_memo_needed} wrapper={memo_wrapper_bytes}"
        );
        let fill = exact_memo_needed - memo_wrapper_bytes;
        let ceiling_decision = build_signed_decision(
            &root,
            &key,
            &domain,
            &committee,
            &members,
            real_inputs,
            3,
            4,
            6,
            6,
            vec![PaymentMemo {
                memo_type: "a".repeat(fill),
                memo_format: String::new(),
                memo_data: String::new(),
            }],
            committee.quorum,
        );
        let ceiling_canonical = ceiling_decision.canonical_bytes().unwrap().len();
        let ceiling_compact = serde_json::to_vec(&ceiling_decision).unwrap().len();
        let ceiling_batch_escaped = json_escaped_len(&format!(
            "{}\n",
            serde_json::to_string(&TransactionBatch {
                batch_id: "0".repeat(96),
                transactions: vec![],
                payments_v2: vec![],
                asset_transactions: vec![],
                atomic_swap_transactions: vec![],
                fastlane_primary_transactions: vec![ceiling_decision.clone()],
                escrow_transactions: vec![],
                nft_transactions: vec![],
                offer_transactions: vec![],
                heartbeat_height: None,
            })
            .unwrap()
        ));
        eprintln!(
            "part-a exact-ceiling decision (128v q=86 136 inputs, id_pad={id_pad}): canonical={ceiling_canonical} compact={ceiling_compact} escaped_batch={ceiling_batch_escaped}"
        );
        assert_eq!(
            ceiling_compact, limit,
            "genuine compact JSON must hit exact MAX_ROOT_FASTPAY_REQUEST_BYTES"
        );
        assert!(ceiling_canonical <= limit);
        assert!(ceiling_batch_escaped <= MAX_VALIDATOR_LOOP_BLOCK_BYTES);

        // Confirm 137 inputs (even with 4-char validator IDs and no memos) exceeds 2 MiB.
        let short_members: Vec<_> = (0..MAX_FASTPAY_RECOVERY_VALIDATORS)
            .map(|i| {
                (
                    format!("v{i:03}"),
                    ml_dsa_65_keygen_from_seed(&[i as u8; 32]),
                )
            })
            .collect();
        let short_committee = build_committee(&probe_gen, &short_members, 1, 50);
        let inputs_137: Vec<OwnedObjectRef> = (0..137)
            .map(|i| OwnedObjectRef {
                id: format!("{i:096x}"),
                version: 1,
            })
            .collect();
        let tx_137 = build_signed_decision(
            &probe_root,
            &probe_key,
            &probe_dom,
            &short_committee,
            &short_members,
            inputs_137,
            3,
            4,
            6,
            6,
            vec![],
            short_committee.quorum,
        );
        let compact_137 = serde_json::to_vec(&tx_137).unwrap().len();
        eprintln!(
            "137-input decision (shortest IDs v000..v127): compact={compact_137} limit={limit}"
        );
        assert!(
            compact_137 > limit,
            "137-input decision should exceed 2 MiB: {compact_137}"
        );

        // Replicate height-5 transactional state to 4 validators + 5th clean replay node.
        let data_dirs: Vec<PathBuf> = (0..4)
            .map(|i| {
                let d = part_a.join(format!("net-validator-{i}"));
                copy_dir_recursive(&setup_dir, &d);
                NodeStore::new(&d)
                    .write_node_state(&NodeState::initialized(format!("validator-{i}")))
                    .unwrap();
                remove_rpc_read_summary_at_start_up(&d).unwrap();
                d
            })
            .collect();
        let replay_dir = part_a.join("replay-node");
        copy_dir_recursive(&setup_dir, &replay_dir);
        remove_rpc_read_summary_at_start_up(&replay_dir).unwrap();
        write_isolated_validator_keys(&data_dirs, &all_keys);
        let base_port = reserve_loop_base_port(4);
        let topology_file = part_a.join("topology.json");
        write_topology_from_genesis_file(TopologyFromGenesisFileOptions {
            genesis_file,
            base_port,
            rpc_base_port: Some(base_port + 100),
            hosts: Some(vec!["127.0.0.1".into(); 4]),
            output_file: topology_file.clone(),
        })
        .unwrap();

        // Start 4 running validators (`transport-validator-node`, transactional redb).
        let validators = spawn_validator_network(&data_dirs, &topology_file, false);

        // Pick a NON-LEADER validator for height 6 so the message MUST traverse
        // live P2P mempool share -> leader batch creation -> consensus v2 prepare &
        // precommit votes -> certified delivery -> transactional redb storage!
        let height6_leader_a =
            postfiat_ordering_fast::leader_for_view(&validator_ids, 6, 0).unwrap();
        let non_leader_idx = (0..4)
            .find(|&i| format!("validator-{i}") != height6_leader_a)
            .unwrap();
        let rpc_port = free_port();
        let rpc_ready = part_a.join("non-leader-rpc.ready");
        let rpc = spawn_rpc_serve_mode(&data_dirs[non_leader_idx], &rpc_ready, rpc_port, 1, false);
        let decision_json = serde_json::to_string(&ceiling_decision).unwrap();
        assert_eq!(decision_json.len(), limit);
        let req = RpcRequest::empty("ceiling-decision", "mempool_submit_fastlane_primary")
            .with_param("fastlane_primary_json", decision_json)
            .unwrap();
        postfiat_rpc_sdk::validate_request_for_profile(
            &req,
            Some("ceiling-decision"),
            Some(postfiat_rpc_sdk::RpcRequestKind::MempoolSubmitFastLanePrimary),
            true,
        )
        .unwrap();
        let resp = rpc_call_long(rpc_port, &req);
        assert!(
            resp.ok,
            "non-leader rpc-serve refused exact 2,097,152-byte decision: {:?}",
            resp.error
        );
        drop(rpc);

        // Wait for all 4 running validators to commit height 6!
        wait_all_nodes_height(&data_dirs, 6, 60);
        drop(validators);

        // Verify all 4 validators agree on block 6, stored the 136-input Cancelled fence
        // in transactional redb, and wrote a compact 1-line batch.
        let (leader_batch_path, leader_cert_path) = find_round_certificate(&data_dirs, 6);
        let leader_batch_raw = fs::read_to_string(&leader_batch_path).unwrap();
        assert_eq!(
            leader_batch_raw.lines().count(),
            1,
            "leader batch must be compact"
        );
        let leader_batch_escaped = json_escaped_len(&leader_batch_raw);
        assert!(leader_batch_escaped <= MAX_VALIDATOR_LOOP_BLOCK_BYTES);

        let expected_block = NodeStore::new(&data_dirs[0])
            .read_blocks()
            .unwrap()
            .blocks
            .last()
            .unwrap()
            .clone();
        assert_eq!(expected_block.header.height, 6);
        for (i, dir) in data_dirs.iter().enumerate() {
            let st = NodeStore::new(dir);
            assert!(st.transactional_storage_active().unwrap());
            let blk = st.read_blocks().unwrap().blocks.last().unwrap().clone();
            assert_eq!(blk, expected_block, "validator-{i} block 6 mismatch");
            let fences = st.read_ledger().unwrap().fastpay_version_fences;
            assert_eq!(fences.len(), 1, "validator-{i} missing fence");
            assert_eq!(fences[0].inputs.len(), 136);
            assert!(matches!(
                fences[0].decision,
                FastPayRecoveryDecisionV1::Cancelled
            ));
        }

        // Replay block 6 on the clean 5th transactional replica from archived batch +
        // real consensus-v2 certificate + archived block record!
        let archive_entry = NodeStore::new(&data_dirs[0])
            .read_batch_archive()
            .unwrap()
            .find(
                &expected_block.header.batch_kind,
                &expected_block.header.batch_id,
            )
            .expect("archived decision batch")
            .clone();
        let archived_batch_file = replay_dir.join("archived-decision-batch.json");
        let archived_block_file = replay_dir.join("archived-decision-block.json");
        fs::write(&archived_batch_file, &archive_entry.payload_json).unwrap();
        fs::write(
            &archived_block_file,
            serde_json::to_vec(&expected_block).unwrap(),
        )
        .unwrap();
        let replay_report = apply_batch_with_replay(
            ApplyBatchOptions {
                data_dir: replay_dir.clone(),
                batch_file: archived_batch_file,
                certificate_file: Some(leader_cert_path),
            },
            Some(archived_block_file),
        )
        .unwrap();
        assert_eq!(replay_report.receipts.len(), 1);
        assert!(replay_report.receipts[0].accepted);
        let replayed_block = NodeStore::new(&replay_dir)
            .read_blocks()
            .unwrap()
            .blocks
            .last()
            .unwrap()
            .clone();
        assert_eq!(replayed_block, expected_block);
        assert_eq!(
            NodeStore::new(&replay_dir)
                .read_ledger()
                .unwrap()
                .fastpay_version_fences
                .len(),
            1
        );
        eprintln!(
            "part-a running-network transactional decision committed & replayed: compact={ceiling_compact} escaped={leader_batch_escaped} height=6 non_leader=validator-{non_leader_idx} leader={height6_leader_a} tip={}",
            expected_block.header.block_hash
        );

        // Also exercise remote proposal transport (`handle_transport_block_proposal_line`)
        // on the exact 2,097,152-byte decision via a 2-node remote-proposer round.
        let (prop_dir, _prop_gen, prop_dom, prop_root, prop_key, prop_comm, prop_inputs, _) =
            setup_seeded_root_chain(&part_a, "remote-prop-2v", 2, &members, 136);
        let prop_base = build_signed_decision(
            &prop_root,
            &prop_key,
            &prop_dom,
            &prop_comm,
            &members,
            prop_inputs.clone(),
            3,
            4,
            6,
            6,
            vec![],
            prop_comm.quorum,
        );
        let prop_base_len = serde_json::to_vec(&prop_base).unwrap().len();
        let prop_empty_memo = build_signed_decision(
            &prop_root,
            &prop_key,
            &prop_dom,
            &prop_comm,
            &members,
            prop_inputs.clone(),
            3,
            4,
            6,
            6,
            vec![PaymentMemo {
                memo_type: String::new(),
                memo_format: String::new(),
                memo_data: String::new(),
            }],
            prop_comm.quorum,
        );
        let prop_wrap = serde_json::to_vec(&prop_empty_memo).unwrap().len() - prop_base_len;
        let prop_fill = (limit - prop_base_len) - prop_wrap;
        let prop_tx = build_signed_decision(
            &prop_root,
            &prop_key,
            &prop_dom,
            &prop_comm,
            &members,
            prop_inputs,
            3,
            4,
            6,
            6,
            vec![PaymentMemo {
                memo_type: "b".repeat(prop_fill),
                memo_format: String::new(),
                memo_data: String::new(),
            }],
            prop_comm.quorum,
        );
        assert_eq!(serde_json::to_vec(&prop_tx).unwrap().len(), limit);
        admit_fastlane_primary_to_mempool(&prop_dir, prop_tx.clone()).unwrap();
        certify_and_replay_recovery(&prop_dir, &prop_tx);

        // =====================================================================
        // PART B: Largest supported signed FastPayRecoveryReveal
        // (128 validators, 128 votes, 2,048 inputs, 8 ML-DSA-87 outputs, 4 max memos)
        // on a running 4-validator consensus-v2 local root-profile network with
        // ordinary transfers arriving on blocks 6..=8 (recovery_closes_at_height = 9).
        // =====================================================================
        let part_b = root_dir.join("part-b-reveal");
        fs::create_dir_all(&part_b).unwrap();
        let reveal_members = make_committee_members(MAX_FASTPAY_RECOVERY_VALIDATORS, 0);
        let (seed_b, genesis_b, domain_b, root_b, key_b, committee_b, inputs_b, receiver_b) =
            setup_seeded_root_chain_with_options(
                &part_b,
                "seed-b",
                4,
                &reveal_members,
                MAX_OWNED_INPUTS_PER_TRANSFER,
                false,
                Some(6),
            );
        let genesis_b_file = part_b.join("seed-b-genesis.json");
        let max_memos = vec![
            PaymentMemo {
                memo_type: String::new(),
                memo_format: String::new(),
                memo_data: "ab".repeat(MAX_PAYMENT_MEMO_TOTAL_BYTES / MAX_PAYMENT_MEMOS),
            };
            MAX_PAYMENT_MEMOS
        ];
        let max_reveal = build_signed_reveal(
            &root_b,
            &key_b,
            &domain_b,
            &committee_b,
            &reveal_members,
            inputs_b,
            MAX_OWNED_OUTPUTS_PER_TRANSFER,
            max_memos,
            3,
            4,
            9,
            MAX_FASTPAY_RECOVERY_VALIDATORS,
        );
        let reveal_canonical = max_reveal.canonical_bytes().unwrap().len();
        let reveal_compact = serde_json::to_vec(&max_reveal).unwrap().len();
        eprintln!(
            "part-b largest reveal (128v 128 votes 2048 inputs 8 outputs 4 max memos): canonical={reveal_canonical} compact={reveal_compact} limit={limit}"
        );
        assert!(reveal_canonical <= limit);
        assert!(reveal_compact <= limit);
        assert!(reveal_compact > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES);

        let all_keys_b: ValidatorKeyFile =
            serde_json::from_slice(&fs::read(seed_b.join(VALIDATOR_KEYS_FILE)).unwrap()).unwrap();
        let dirs_b: Vec<PathBuf> = (0..4)
            .map(|i| {
                let d = part_b.join(format!("net-validator-{i}"));
                copy_dir_recursive(&seed_b, &d);
                NodeStore::new(&d)
                    .write_node_state(&NodeState::initialized(format!("validator-{i}")))
                    .unwrap();
                remove_rpc_read_summary_at_start_up(&d).unwrap();
                d
            })
            .collect();
        let replay_b = part_b.join("replay-b");
        copy_dir_recursive(&seed_b, &replay_b);
        remove_rpc_read_summary_at_start_up(&replay_b).unwrap();
        write_isolated_validator_keys(&dirs_b, &all_keys_b);
        let base_port_b = reserve_loop_base_port(4);
        let topology_b = part_b.join("topology-b.json");
        write_topology_from_genesis_file(TopologyFromGenesisFileOptions {
            genesis_file: genesis_b_file,
            base_port: base_port_b,
            rpc_base_port: Some(base_port_b + 100),
            hosts: Some(vec!["127.0.0.1".into(); 4]),
            output_file: topology_b.clone(),
        })
        .unwrap();

        let validators_b = spawn_validator_network(&dirs_b, &topology_b, true);
        let height6_leader = postfiat_ordering_fast::leader_for_view(&validator_ids, 6, 0).unwrap();
        let non_leader_b = (0..4)
            .find(|&i| format!("validator-{i}") != height6_leader)
            .unwrap();
        let rpc_port_b = free_port();
        let rpc_ready_b = part_b.join("rpc-b.ready");
        let rpc_b = spawn_rpc_serve_mode(&dirs_b[non_leader_b], &rpc_ready_b, rpc_port_b, 32, true);

        // Submit the largest supported reveal + 3 ordinary transfers over live TCP RPC
        // to the non-leader validator!
        let reveal_req = RpcRequest::empty("max-reveal", "mempool_submit_fastlane_primary")
            .with_param(
                "fastlane_primary_json",
                serde_json::to_string(&max_reveal).unwrap(),
            )
            .unwrap();
        let reveal_resp = rpc_call_long(rpc_port_b, &reveal_req);
        assert!(
            reveal_resp.ok,
            "non-leader rpc-serve refused max reveal: {:?}",
            reveal_resp.error
        );
        let transfer_seq = transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: seed_b.clone(),
            from: root_b.address.to_string(),
            to: receiver_b.clone(),
            amount: 10,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .unwrap()
        .sequence;
        for idx in 0..3u64 {
            let signed = sign_ordinary_transfer(
                &seed_b,
                &genesis_b,
                &root_b,
                &key_b,
                &receiver_b,
                Some(transfer_seq + idx),
            );
            let tx_req =
                RpcRequest::empty(format!("ordinary-{idx}"), "mempool_submit_signed_transfer")
                    .with_param(
                        "signed_transfer_json",
                        serde_json::to_string(&signed).unwrap(),
                    )
                    .unwrap();
            let submit_deadline = Instant::now() + Duration::from_secs(15);
            let tx_resp = loop {
                let resp = rpc_call_long(rpc_port_b, &tx_req);
                if resp.ok {
                    break resp;
                }
                let stale = resp
                    .error
                    .as_ref()
                    .is_some_and(|e| e.message.contains("stale pending"));
                if !stale || Instant::now() >= submit_deadline {
                    break resp;
                }
                thread::sleep(Duration::from_millis(50));
            };
            assert!(tx_resp.ok, "ordinary transfer {idx}: {:?}", tx_resp.error);
            wait_all_nodes_height(&dirs_b, 6 + idx, 60);
        }
        // Wait until all 3 ordinary transfers AND the reveal are committed across all 4 nodes.
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let all_done = dirs_b.iter().all(|d| {
                let l = NodeStore::new(d).read_ledger().unwrap();
                l.fastpay_recovery_reveals.len() == 1
                    && l.account(&receiver_b).is_some_and(|a| a.balance == 80)
            });
            if all_done {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for max reveal + 3 transfers across 4 validators"
            );
            thread::sleep(Duration::from_millis(50));
        }
        drop(rpc_b);
        drop(validators_b);

        // Verify identical blocks across all 4 validators, locate the reveal block
        // height (< 9, before expiration!), and replay all blocks 6..=tip on the 5th clean replica!
        let blocks_b0 = NodeStore::new(&dirs_b[0]).read_blocks().unwrap().blocks;
        let tip_b = blocks_b0.last().unwrap().header.height;
        for (i, d) in dirs_b.iter().enumerate() {
            assert_eq!(
                NodeStore::new(d).read_blocks().unwrap().blocks,
                blocks_b0,
                "validator-{i} blocks diverged"
            );
        }
        let archive_b0 = NodeStore::new(&dirs_b[0]).read_batch_archive().unwrap();
        let mut reveal_height = None;
        for blk in blocks_b0.iter().filter(|b| b.header.height >= 6) {
            let entry = archive_b0
                .find(&blk.header.batch_kind, &blk.header.batch_id)
                .expect("archived block batch");
            let parsed: TransactionBatch = serde_json::from_str(&entry.payload_json).unwrap();
            if parsed.fastlane_primary_transactions.as_slice() == std::slice::from_ref(&max_reveal)
            {
                reveal_height = Some(blk.header.height);
            }
            let (leader_batch, leader_cert) = find_round_certificate(&dirs_b, blk.header.height);
            if reveal_height == Some(blk.header.height) {
                let raw = fs::read_to_string(&leader_batch).unwrap();
                assert_eq!(
                    raw.lines().count(),
                    1,
                    "isolated reveal must be compact JSON"
                );
            }
            let batch_file = replay_b.join(format!("replay-h{}.batch.json", blk.header.height));
            let block_file = replay_b.join(format!("replay-h{}.block.json", blk.header.height));
            fs::write(&batch_file, &entry.payload_json).unwrap();
            fs::write(&block_file, serde_json::to_vec(blk).unwrap()).unwrap();
            let rep = apply_batch_with_replay(
                ApplyBatchOptions {
                    data_dir: replay_b.clone(),
                    batch_file,
                    certificate_file: Some(leader_cert),
                },
                Some(block_file),
            )
            .unwrap();
            assert!(rep.receipts.iter().all(|r| r.accepted));
        }
        let reveal_h = reveal_height.expect("max reveal was not committed in any block");
        assert!(
            reveal_h < 9,
            "reveal must commit before recovery_closes_at_height=9; committed at {reveal_h}"
        );
        assert_eq!(
            NodeStore::new(&replay_b)
                .read_blocks()
                .unwrap()
                .blocks
                .last()
                .unwrap(),
            blocks_b0.last().unwrap()
        );
        assert_eq!(
            NodeStore::new(&replay_b)
                .read_ledger()
                .unwrap()
                .fastpay_recovery_reveals
                .len(),
            1
        );
        eprintln!(
            "part-b running-network max reveal committed & replayed: compact={reveal_compact} reveal_height={reveal_h} final_height={tip_b} non_leader=validator-{non_leader_b} leader={height6_leader}"
        );

        fs::remove_dir_all(root_dir).unwrap();
    }
}
