//! Six validators on one machine, each signing only through its own
//! `validator-signer-serve` process, finalize blocks.
//!
//! The processes run from the units `deployment-validator-units-stage` writes
//! by default (the two-user shape), with the packet's paths mapped onto a
//! temporary root, and without `--unsafe-devnet-file-signer` or
//! `--unsafe-devnet-json-storage`. The test then shows:
//!
//! 1. blocks finalize with every validator's vote made by its signer;
//! 2. no validator's data directory, command line or open files hold its key,
//!    and the key file is `0600` in a `0700` directory (one OS user runs every
//!    process here; the two-user check is the manual step in
//!    `docs/runbooks/validator-signer-move.md`);
//! 3. with one signer killed that validator stops voting while the chain
//!    goes on, and after a restart it votes again;
//! 4. after the restart the signer refuses a second, different vote for a
//!    round the validator already voted in, and an older round, while it
//!    answers the identical request.
//!
//! It starts 18 processes, and the signer refuses guard state below a
//! directory another user can write, so it is ignored by default:
//!
//! ```text
//! cargo test --locked -p postfiat-node --test validator_signer_six_chain -- --ignored --nocapture
//! ```

mod local_chain;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use local_chain::{node_bin, path, raw_rpc, rpc_status, unique_root, LocalChain};
use postfiat_node::{
    stage_deployment_validator_units, DeploymentSignerShape, DeploymentValidatorUnitsStageOptions,
    SocketSigner, ValidatorSigner,
};
use postfiat_ordering_fast::{consensus_v2_vote_signing_bytes, CONSENSUS_V2_VOTE_CONTEXT};
use postfiat_types::ConsensusV2Vote;
use serde_json::Value;

const CHAIN_ID: &str = "validator-signer-six-chain";
const RELEASE: &str = "release-signer-six-1";
const VALIDATORS: usize = 6;

fn exec_start(unit: &str, map: &[(String, String)]) -> Vec<String> {
    let line = unit
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))
        .expect("ExecStart");
    let mut line = line.to_string();
    for (from, to) in map {
        line = line.replace(from, to);
    }
    line.split_whitespace().map(str::to_string).collect()
}

/// The unit's environment file, mapped. The release-check variables belong
/// to `ExecStartPre`, so they are left out.
fn environment(file: &Path, map: &[(String, String)]) -> Vec<(String, String)> {
    let mut text = fs::read_to_string(file).expect("environment file");
    for (from, to) in map {
        text = text.replace(from, to);
    }
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| !key.contains("DEPLOYMENT"))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// Stages the release packet for this chain under `<root>/<name>`.
fn stage(
    chain: &LocalChain,
    name: &str,
    key_file_validators: Vec<String>,
) -> postfiat_node::DeploymentValidatorUnitsStageReport {
    let inputs = chain.root.join(format!("{name}-inputs"));
    fs::create_dir_all(&inputs).expect("inputs");
    fs::copy(node_bin(), inputs.join("postfiat-node")).expect("binary input");
    for file in ["swap.metadata.json", "private-egress.metadata.json"] {
        fs::write(inputs.join(file), b"{}").expect("metadata input");
    }
    let report = stage_deployment_validator_units(DeploymentValidatorUnitsStageOptions {
        release_id: RELEASE.to_string(),
        topology_file: chain.topology.clone(),
        binary_file: inputs.join("postfiat-node"),
        swap_circuit_metadata_file: inputs.join("swap.metadata.json"),
        private_egress_circuit_metadata_file: inputs.join("private-egress.metadata.json"),
        output_dir: chain.root.join(name),
        signer_shape: DeploymentSignerShape::default(),
        key_file_validators,
    })
    .expect("stage the units");
    fs::remove_file(inputs.join("postfiat-node")).expect("drop the binary copy");
    report
}

/// The packet's host paths for validator `index` mapped onto the chain's
/// root, with one OS user standing for both: the socket group is this
/// user's group and the allowed peer uid is this uid. Returns the map, the
/// signer's directory (`0700`) and its socket.
fn path_map(chain: &LocalChain, index: usize) -> (Vec<(String, String)>, PathBuf, PathBuf) {
    // SAFETY: geteuid and getegid have no preconditions and cannot fail.
    let (euid, egid) = unsafe { (libc::geteuid(), libc::getegid()) };
    let id = &chain.validators[index];
    let signer_dir = chain.root.join("signer").join(id);
    fs::create_dir_all(&signer_dir).expect("signer dir");
    for directory in [&chain.root.join("signer"), &signer_dir] {
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).expect("mode");
    }
    let log_dir = chain.root.join("log").join(id);
    fs::create_dir_all(&log_dir).expect("log dir");
    let socket = signer_dir.join(format!("{id}.sock"));
    let map = vec![
        (
            format!("/opt/postfiat/releases/{RELEASE}/postfiat-node"),
            node_bin(),
        ),
        (
            format!("/etc/postfiat/releases/{RELEASE}/topology.json"),
            path(&chain.topology),
        ),
        (format!("/var/lib/postfiat-signer/{id}"), path(&signer_dir)),
        (
            format!("/run/postfiat-signer/{id}/signer.sock"),
            path(&socket),
        ),
        (
            format!("/var/lib/postfiat/{id}"),
            path(&chain.data_dir(index)),
        ),
        (format!("/var/log/postfiat/{id}"), path(&log_dir)),
        (
            "--socket-group postfiat-signer-clients".to_string(),
            format!("--socket-group {egid}"),
        ),
        (
            "${POSTFIAT_SIGNER_ALLOW_PEER_UID}".to_string(),
            euid.to_string(),
        ),
    ];
    (map, signer_dir, socket)
}

struct Validator {
    signer_args: Vec<String>,
    transport_args: Vec<String>,
    transport_env: Vec<(String, String)>,
    rpc_args: Vec<String>,
    rpc_env: Vec<(String, String)>,
    socket: PathBuf,
    key_file: PathBuf,
}

/// The validator ids whose votes the finality result's certificates carry,
/// by kind: `legacy` for block-certificate votes, `prepare`/`precommit` for
/// consensus-v2 votes.
fn signers_by_kind(finality: &Value) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut stack = vec![finality];
    while let Some(value) = stack.pop() {
        match value {
            Value::Object(map) => {
                if let Some(Value::Array(votes)) = map.get("votes") {
                    for vote in votes {
                        let kind = vote
                            .get("phase")
                            .and_then(Value::as_str)
                            .unwrap_or("legacy")
                            .to_string();
                        for field in ["validator", "signer", "validator_id"] {
                            if let Some(id) = vote.get(field).and_then(Value::as_str) {
                                found
                                    .entry(kind.clone())
                                    .or_default()
                                    .insert(id.to_string());
                            }
                        }
                    }
                }
                stack.extend(map.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    found
}

/// Every consensus-v2 vote object the finality result carries.
fn consensus_v2_votes(finality: &Value) -> Vec<ConsensusV2Vote> {
    let mut votes = Vec::new();
    let mut stack = vec![finality];
    while let Some(value) = stack.pop() {
        match value {
            Value::Object(map) => {
                if map.contains_key("phase") && map.contains_key("round") {
                    if let Ok(vote) = serde_json::from_value::<ConsensusV2Vote>(value.clone()) {
                        votes.push(vote);
                        continue;
                    }
                }
                stack.extend(map.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    votes
}

fn all_signers(finality: &Value) -> BTreeSet<String> {
    signers_by_kind(finality).into_values().flatten().collect()
}

fn wait_tips_rpc(chain: &LocalChain, expected: &(u64, String, String)) {
    let started = Instant::now();
    loop {
        let observed = chain
            .rpc_ports
            .iter()
            .map(|port| {
                let status = rpc_status(*port);
                (
                    status["block_height"].as_u64().expect("height"),
                    status["block_tip_hash"].as_str().expect("tip").to_string(),
                    status["state_root"].as_str().expect("root").to_string(),
                )
            })
            .collect::<Vec<_>>();
        if observed.iter().all(|tip| tip == expected) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(300),
            "validators did not reach {expected:?}: {observed:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Files under `root` whose bytes contain `needle`.
fn files_containing(root: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut hits = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read dir") {
            let entry = entry.expect("entry");
            let kind = entry.file_type().expect("type");
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                let bytes = fs::read(entry.path()).unwrap_or_default();
                if bytes.windows(needle.len()).any(|window| window == needle) {
                    hits.push(entry.path());
                }
            }
        }
    }
    hits
}

/// The targets of the open file descriptors of `pid`.
fn open_files(pid: u32) -> Vec<PathBuf> {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|entries| {
            entries
                .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
#[ignore = "starts 18 processes; the signer needs a TMPDIR no other user can write; run with --ignored"]
fn six_validators_finalize_through_their_own_signer_processes() {
    let root = unique_root("signer-six");
    let mut chain = LocalChain::create(&root, CHAIN_ID, VALIDATORS as u32);

    // The release packet in the default shape, from this chain's topology.
    let report = stage(&chain, "packet", Vec::new());
    let mut validators = Vec::new();
    for (index, row) in report.validators.iter().enumerate() {
        let id = &chain.validators[index];
        assert_eq!(&row.validator_id, id);
        let signer_file = row
            .signer_unit_file
            .as_ref()
            .expect("the default has a signer unit");
        let text = |file: &Path| fs::read_to_string(file).expect("unit");
        let (signer_unit, rpc_unit, transport_unit) = (
            text(signer_file),
            text(&row.rpc_unit_file),
            text(&row.transport_unit_file),
        );
        for unit in [&signer_unit, &rpc_unit, &transport_unit] {
            assert!(!unit.contains("--unsafe-devnet"), "{unit}");
        }
        for unit in [&rpc_unit, &transport_unit] {
            assert!(!unit.contains("validator_keys.json"), "{unit}");
            assert!(unit.contains(&format!("Requires=postfiat-{id}-signer.service")));
        }
        // The key leaves the chain's key directory for the signer's own.
        let (map, signer_dir, socket) = path_map(&chain, index);
        let key_file = signer_dir.join("validator_keys.json");
        fs::rename(chain.key_file(index), &key_file).expect("move key");
        let signer_args = exec_start(&signer_unit, &map);
        assert_eq!(signer_args[1], "validator-signer-serve");
        assert!(signer_args.contains(&chain.genesis_hash), "{signer_args:?}");
        let transport_args = exec_start(&transport_unit, &map);
        let rpc_args = exec_start(&rpc_unit, &map);
        for args in [&transport_args, &rpc_args] {
            assert!(args.contains(&"--finality-signer-socket".to_string()));
            assert!(
                !args.iter().any(|arg| arg.contains("validator_keys")),
                "{args:?}"
            );
        }
        validators.push(Validator {
            signer_args,
            transport_env: environment(&row.transport_environment_file, &map),
            rpc_env: environment(&row.rpc_environment_file, &map),
            transport_args,
            rpc_args,
            socket,
            key_file,
        });
    }
    // No key is left in the chain's key directory.
    assert_eq!(fs::read_dir(root.join("keys")).expect("keys").count(), 0);

    for (index, validator) in validators.iter().enumerate() {
        // The operator initializes each guard once; the unit never does.
        let mut first_start = validator.signer_args.clone();
        first_start.push("--initialize-state".to_string());
        chain.spawn(&format!("signer-{index}"), &first_start, &[]);
        let socket = validator.socket.clone();
        chain.wait_for("signer socket", Duration::from_secs(60), || socket.exists());
        chain.spawn(
            &format!("transport-{index}"),
            &validator.transport_args,
            &validator.transport_env,
        );
        chain.spawn(
            &format!("rpc-{index}"),
            &validator.rpc_args,
            &validator.rpc_env,
        );
    }
    let ready = (0..VALIDATORS)
        .flat_map(|index| {
            [
                chain.transport_ready_file(index),
                chain.rpc_ready_file(index),
            ]
        })
        .collect::<Vec<_>>();
    chain.wait_for("every transport and rpc", Duration::from_secs(600), || {
        ready.iter().all(|file| file.is_file())
    });

    // Custody, as far as one OS user can show it.
    for (index, validator) in validators.iter().enumerate() {
        let id = &chain.validators[index];
        let key: Value =
            serde_json::from_slice(&fs::read(&validator.key_file).expect("key")).expect("key");
        let private_hex = key["validators"][0]["private_key_hex"]
            .as_str()
            .expect("private key")
            .to_string();
        let key_mode = fs::metadata(&validator.key_file)
            .expect("key")
            .permissions()
            .mode();
        let dir_mode = fs::metadata(validator.key_file.parent().expect("dir"))
            .expect("dir")
            .permissions()
            .mode();
        assert_eq!(key_mode & 0o777, 0o600, "{id} key mode {key_mode:o}");
        assert_eq!(dir_mode & 0o777, 0o700, "{id} key dir mode {dir_mode:o}");
        let socket_mode = fs::metadata(&validator.socket)
            .expect("socket")
            .permissions()
            .mode();
        assert_eq!(
            socket_mode & 0o777,
            0o660,
            "{id} socket mode {socket_mode:o}"
        );
        let data_dir = chain.data_dir(index);
        let hits = files_containing(&data_dir, private_hex.as_bytes());
        assert!(
            hits.is_empty(),
            "{id}: the data directory holds the key: {hits:?}"
        );
        for label in [format!("transport-{index}"), format!("rpc-{index}")] {
            let pid = chain
                .processes
                .iter()
                .find(|process| process.label == label)
                .expect("process")
                .child
                .id();
            let open = open_files(pid);
            assert!(
                !open.iter().any(|file| file.starts_with(root.join("signer"))
                    && !file.to_string_lossy().ends_with(".sock")),
                "{label} holds a signer file open: {open:?}"
            );
        }
        let readiness = raw_rpc(
            chain.rpc_ports[index],
            "private_readiness",
            serde_json::json!({}),
        );
        assert_eq!(readiness["ok"], true, "{readiness}");
        let custody = &readiness["result"]["custody"];
        assert_eq!(custody["validator_signer"], "socket", "{readiness}");
        assert_eq!(
            custody["data_dir_key_files"],
            serde_json::json!([]),
            "{readiness}"
        );
        assert_eq!(
            custody["signer_double_sign_protection"], true,
            "{readiness}"
        );
        assert_eq!(custody["signer_key_matches"], true, "{readiness}");
        eprintln!(
            "custody {id}: key_mode={:o} key_dir_mode={:o} socket_mode={:o} data_dir_files_with_key=0 signer={} reasons={}",
            key_mode & 0o777,
            dir_mode & 0o777,
            socket_mode & 0o777,
            custody["validator_signer"],
            readiness["result"]["reasons"]
        );
    }

    // 1. Blocks finalize, every vote made through a signer: no validator
    // holds a key, so each vote in a certificate came from a signer. A
    // certificate holds at least the quorum, 5 of 6; with
    // --finality-quorum-early-full-propagation the slowest vote may be left
    // out, so the test does not require all six in one block.
    let mut finalities = Vec::new();
    for round in 1..=3 {
        let (finality, tip) = chain.finalize_transfer(&format!("signer-six-{round}"), 1_000);
        wait_tips_rpc(&chain, &tip);
        let by_kind = signers_by_kind(&finality);
        eprintln!("height={} signers={by_kind:?}", tip.0);
        assert!(all_signers(&finality).len() >= 5, "{by_kind:?}");
        finalities.push(finality);
    }
    let voted = finalities
        .iter()
        .flat_map(all_signers)
        .collect::<BTreeSet<_>>();
    eprintln!("validators with a vote in blocks 1 to 3: {voted:?}");

    // 3. Kill one signer: that validator stops voting, the chain goes on.
    let next = chain.tip(0).0 + 1;
    let absent = (0..VALIDATORS)
        .find(|index| *index != chain.proposer(next) && *index != chain.proposer(next + 1))
        .expect("a validator that proposes neither of the next two heights");
    let absent_id = chain.validators[absent].clone();
    chain.kill(&format!("signer-{absent}"));
    let refused = raw_rpc(
        chain.rpc_ports[absent],
        "private_readiness",
        serde_json::json!({}),
    );
    eprintln!(
        "signer of {absent_id} killed; readiness reasons={}",
        refused["result"]["reasons"]
    );
    let (finality, tip) = chain.finalize_transfer("signer-six-absent", 1_000);
    let signers = all_signers(&finality);
    assert!(
        !signers.contains(&absent_id),
        "{absent_id} voted without its signer: {signers:?}"
    );
    assert!(signers.len() >= 5, "{signers:?}");
    let others = (0..VALIDATORS)
        .filter(|index| *index != absent)
        .collect::<Vec<_>>();
    chain.wait_tips(&others, &tip, Duration::from_secs(300));
    eprintln!(
        "height={} without {absent_id}'s signer: signers={signers:?}; the other five at the tip; {absent_id} at height {}",
        tip.0,
        chain.tip(absent).0
    );

    // Restart it, without --initialize-state: it votes again.
    let restart = validators[absent].signer_args.clone();
    chain.spawn(&format!("signer-{absent}"), &restart, &[]);
    let socket = validators[absent].socket.clone();
    chain.wait_for("restarted signer", Duration::from_secs(60), || {
        SocketSigner::connect(&socket, Duration::from_millis(200)).is_ok()
    });
    let mut voted_again = None;
    for round in 1..=3 {
        let (finality, tip) =
            chain.finalize_transfer(&format!("signer-six-restarted-{round}"), 1_000);
        wait_tips_rpc(&chain, &tip);
        let signers = all_signers(&finality);
        eprintln!("height={} after restart: signers={signers:?}", tip.0);
        if signers.contains(&absent_id) {
            voted_again = Some(finality);
            break;
        }
    }
    let voted_again = voted_again
        .unwrap_or_else(|| panic!("{absent_id} did not vote again after its signer restarted"));
    assert!(all_signers(&voted_again).len() >= 5);

    // 4. The restarted signer refuses a second, different vote for a round
    // its validator voted in, answers the identical request, and refuses an
    // older round.
    let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
    let own_votes = consensus_v2_votes(&voted_again)
        .into_iter()
        .filter(|vote| vote.validator == absent_id)
        .collect::<Vec<_>>();
    assert!(
        !own_votes.is_empty(),
        "the certificate carries no consensus-v2 vote of {absent_id}"
    );
    for vote in &own_votes {
        let bytes = consensus_v2_vote_signing_bytes(vote).expect("signing bytes");
        signer
            .sign(&absent_id, CONSENSUS_V2_VOTE_CONTEXT, &bytes)
            .expect("the identical vote is answered");
        let mut conflict = vote.clone();
        let block = conflict.block.as_mut().expect("a vote for a block");
        block.block_id = "ee".repeat(48);
        let error = signer
            .sign(
                &absent_id,
                CONSENSUS_V2_VOTE_CONTEXT,
                &consensus_v2_vote_signing_bytes(&conflict).expect("bytes"),
            )
            .expect_err("a second, different vote for the same round");
        assert!(
            error.to_string().contains("validator_signer_double_sign"),
            "{error}"
        );
        let mut older = vote.clone();
        older.round.height -= 1;
        let error = signer
            .sign(
                &absent_id,
                CONSENSUS_V2_VOTE_CONTEXT,
                &consensus_v2_vote_signing_bytes(&older).expect("bytes"),
            )
            .expect_err("an older round");
        assert!(
            error.to_string().contains("validator_signer_stale_round"),
            "{error}"
        );
        eprintln!(
            "restarted signer of {absent_id}: {:?} vote at height {} view {}: identical=signed conflicting=validator_signer_double_sign older=validator_signer_stale_round",
            vote.phase, vote.round.height, vote.round.view
        );
    }
}

/// The runbook's export commands (`docs/runbooks/validator-signer-move.md`,
/// step 4), run as written with `B`, `D`, `V` and `I` set: the node's
/// recorded consensus rounds and a copy of its FastPay lock table.
const RUNBOOK_EXPORT: &str = r#"set -e
"$B" consensus-signer-export --data-dir "$D" --validator-id "$V" --output "$I/consensus.json"
for f in owned_locks.json owned_locks.wal; do
  [ -e "$D/$f" ] && cp "$D/$f" "$I/$f"
done
echo done"#;

/// Runs the runbook's export into `import` for validator `index`.
fn runbook_export(chain: &LocalChain, index: usize, import: &Path) {
    let _ = fs::remove_dir_all(import);
    fs::create_dir_all(import).expect("import dir");
    fs::set_permissions(import, fs::Permissions::from_mode(0o700)).expect("mode");
    let output = std::process::Command::new("bash")
        .args(["-c", RUNBOOK_EXPORT])
        .env("B", node_bin())
        .env("D", chain.data_dir(index))
        .env("V", &chain.validators[index])
        .env("I", import)
        .output()
        .expect("run the runbook's export commands");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The signer arguments of the runbook's imports from `import`.
fn import_args(import: &Path) -> Vec<String> {
    vec![
        "--import-consensus-marks".to_string(),
        path(&import.join("consensus.json")),
        "--import-owned-locks".to_string(),
        path(import),
    ]
}

/// Starts validator `index` from a packet row: its signer first when the row
/// has one (with `signer_args` after the unit's own, such as the runbook's
/// one-time `--initialize-state` and imports), then transport and rpc.
fn start_from_units(
    chain: &mut LocalChain,
    row: &postfiat_node::DeploymentValidatorUnitsStageRow,
    index: usize,
    signer_args: &[String],
) {
    let (map, _, socket) = path_map(chain, index);
    let text = |file: &Path| fs::read_to_string(file).expect("unit");
    if let Some(signer_file) = &row.signer_unit_file {
        let mut args = exec_start(&text(signer_file), &map);
        args.extend(signer_args.iter().cloned());
        let _ = fs::remove_file(chain.rpc_ready_file(index));
        chain.spawn(&format!("signer-{index}"), &args, &[]);
        let probe = socket.clone();
        chain.wait_for("signer", Duration::from_secs(60), || {
            SocketSigner::connect(&probe, Duration::from_millis(200)).is_ok()
        });
    }
    for file in [
        chain.transport_ready_file(index),
        chain.rpc_ready_file(index),
    ] {
        let _ = fs::remove_file(file);
    }
    let transport_args = exec_start(&text(&row.transport_unit_file), &map);
    let transport_env = environment(&row.transport_environment_file, &map);
    chain.spawn(
        &format!("transport-{index}"),
        &transport_args,
        &transport_env,
    );
    let rpc_args = exec_start(&text(&row.rpc_unit_file), &map);
    let rpc_env = environment(&row.rpc_environment_file, &map);
    chain.spawn(&format!("rpc-{index}"), &rpc_args, &rpc_env);
    let ready = [
        chain.transport_ready_file(index),
        chain.rpc_ready_file(index),
    ];
    chain.wait_for("transport and rpc", Duration::from_secs(600), || {
        ready.iter().all(|file| file.is_file())
    });
}

/// Finalizes up to three blocks until `validator` has a vote in one;
/// returns that block's height.
fn finalize_until_voted(chain: &LocalChain, validator: &str, label: &str) -> u64 {
    for round in 1..=3 {
        let (finality, tip) = chain.finalize_transfer(&format!("{label}-{round}"), 1_000);
        wait_tips_rpc(chain, &tip);
        let signers = all_signers(&finality);
        eprintln!("{label}: height={} signers={signers:?}", tip.0);
        if signers.contains(validator) {
            return tip.0;
        }
    }
    panic!("{validator} did not vote in three blocks ({label})");
}

/// The runbook's move, rollback and second move, rehearsed on a local chain
/// of six validators that start the way the live six run today: key-file
/// units (`--key-file-validators` with all six), the key in each data
/// directory, consensus v2 and FastPay. validator-5 votes on a FastPay order
/// on its key file; then it moves: its two services stop, the runbook's
/// export commands write its recorded consensus rounds and copy its FastPay
/// lock table, the key moves out, the signer's record is created with both
/// imports, and the units of a packet that moves validator-5 only start it
/// again. The signer refuses a conflicting order for the input voted before
/// the move, signs a new FastPay vote, and the chain makes blocks with its
/// vote. It rolls back to the key-file units, which vote on blocks and on a
/// FastPay order; it moves again with the exports imported into the
/// existing record (add-only, no second initialization): the signer refuses
/// a conflicting order for the input voted during the rollback and its
/// highest signed height covers the rollback's blocks. The other five keep
/// running throughout.
#[test]
#[ignore = "starts 19 processes; run with --ignored"]
fn moving_one_validator_to_its_signer_and_back_keeps_the_chain_going() {
    let root = unique_root("signer-move");
    let mut fixture = None;
    let mut chain = LocalChain::create_with(&root, CHAIN_ID, VALIDATORS as u32, 3, |seed, keys| {
        fixture = Some(prepare_fastpay(seed, keys, 4));
    });
    let fixture = fixture.expect("FastPay fixture");
    let all = chain.validators.clone();
    let today = stage(&chain, "packet-key-file", all.clone());
    let moving = stage(&chain, "packet-move-5", all[..5].to_vec());
    let moved = 5;
    let moved_id = all[moved].clone();
    for (index, (before, after)) in today.validators.iter().zip(&moving.validators).enumerate() {
        let read = |file: &Path| fs::read(file).expect("unit");
        if index == moved {
            assert!(before.signer_unit_file.is_none() && after.signer_unit_file.is_some());
        } else {
            // The validators that do not move keep their units byte for byte.
            assert_eq!(read(&before.rpc_unit_file), read(&after.rpc_unit_file));
            assert_eq!(
                read(&before.transport_unit_file),
                read(&after.transport_unit_file)
            );
            assert!(after.signer_unit_file.is_none());
        }
    }
    for index in 0..VALIDATORS {
        chain.place_key_in_data_dir(index);
        start_from_units(&mut chain, &today.validators[index], index, &[]);
    }
    finalize_until_voted(&chain, &moved_id, "key-file");
    let height = chain.tip(0).0;
    let before_move = fixture.signed_order(&fixture.objects[0], "recipient-alice", height);
    fastpay_vote(&chain, moved, &before_move)
        .0
        .expect("key-file FastPay vote before the move");

    // Steps 3 to 6 of the runbook for validator-5.
    chain.kill(&format!("rpc-{moved}"));
    chain.kill(&format!("transport-{moved}"));
    let (_, signer_dir, socket) = path_map(&chain, moved);
    let import = signer_dir.join("import");
    runbook_export(&chain, moved, &import);
    let export: postfiat_node::ConsensusSignerExportV1 =
        serde_json::from_slice(&fs::read(import.join("consensus.json")).expect("export"))
            .expect("consensus export");
    let finalized = chain.tip(moved).0;
    assert_eq!(export.committed_height, finalized);
    assert!(!export.marks.is_empty(), "{export:?}");
    eprintln!("consensus export for {moved_id}: {export:?}");
    let data_key = chain.data_dir(moved).join("validator_keys.json");
    let signer_key = signer_dir.join("validator_keys.json");
    fs::copy(&data_key, &signer_key).expect("move key");
    fs::set_permissions(&signer_key, fs::Permissions::from_mode(0o600)).expect("key mode");
    fs::remove_file(&data_key).expect("remove the data-directory key");
    let mut first = vec!["--initialize-state".to_string()];
    first.extend(import_args(&import));
    start_from_units(&mut chain, &moving.validators[moved], moved, &first);
    let custody = raw_rpc(
        chain.rpc_ports[moved],
        "private_readiness",
        serde_json::json!({}),
    );
    assert_eq!(
        custody["result"]["custody"]["validator_signer"], "socket",
        "{custody}"
    );
    let (description, _) =
        postfiat_node::describe_validator_signer(&socket, Duration::from_secs(5))
            .expect("describe");
    // The one input voted on the key file, imported from the lock table.
    assert!(description.fastpay_entries >= 1, "{description:?}");
    assert!(description.highest_signed_height >= Some(finalized));
    // The input voted on the key file before the move: the signer refuses a
    // conflicting order, asked directly.
    let conflict = |chain: &LocalChain, order: &postfiat_types::SignedOwnedTransferOrderV3| {
        let (_, _, socket) = path_map(chain, moved);
        let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
        let error = signer
            .sign_with_payload(
                &chain.validators[moved],
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order.order),
                Some(&serde_json::to_string(&order.order).expect("json")),
            )
            .expect_err("a conflicting order");
        assert!(
            error.to_string().contains("validator_signer_double_sign"),
            "{error}"
        );
        error
    };
    let height = chain.tip(0).0;
    let refused = conflict(
        &chain,
        &fixture.signed_order(&fixture.objects[0], "recipient-mallory", height),
    );
    eprintln!("moved: conflicting order on the input voted before the move -> {refused}");
    // FastPay through the signer during the move.
    fastpay_vote(
        &chain,
        moved,
        &fixture.signed_order(&fixture.objects[1], "recipient-bob", height),
    )
    .0
    .expect("FastPay vote through the signer");
    let voted = finalize_until_voted(&chain, &moved_id, "moved");
    assert!(voted > finalized);

    // Rollback: stop the three, key back, key-file units. The key-file node
    // votes on blocks and on a FastPay order the signer never sees.
    for label in ["rpc", "transport", "signer"] {
        chain.kill(&format!("{label}-{moved}"));
    }
    fs::copy(&signer_key, &data_key).expect("key back");
    fs::set_permissions(&data_key, fs::Permissions::from_mode(0o600)).expect("key mode");
    start_from_units(&mut chain, &today.validators[moved], moved, &[]);
    let custody = raw_rpc(
        chain.rpc_ports[moved],
        "private_readiness",
        serde_json::json!({}),
    );
    assert_eq!(
        custody["result"]["custody"]["validator_signer"], "plaintext_key_file",
        "{custody}"
    );
    let rolled_back = finalize_until_voted(&chain, &moved_id, "rolled-back");
    let height = chain.tip(0).0;
    fastpay_vote(
        &chain,
        moved,
        &fixture.signed_order(&fixture.objects[2], "recipient-carol", height),
    )
    .0
    .expect("key-file FastPay vote during the rollback");

    // Moving again: export again and import into the existing record,
    // add-only; no second initialization.
    for label in ["rpc", "transport"] {
        chain.kill(&format!("{label}-{moved}"));
    }
    runbook_export(&chain, moved, &import);
    fs::remove_file(&data_key).expect("remove the data-directory key");
    start_from_units(
        &mut chain,
        &moving.validators[moved],
        moved,
        &import_args(&import),
    );
    let (description, _) =
        postfiat_node::describe_validator_signer(&socket, Duration::from_secs(5))
            .expect("describe");
    assert!(
        description.highest_signed_height >= Some(rolled_back),
        "{description:?} rolled back at {rolled_back}"
    );
    let height = chain.tip(0).0;
    let refused = conflict(
        &chain,
        &fixture.signed_order(&fixture.objects[2], "recipient-mallory", height),
    );
    eprintln!("moved again: conflicting order on the input voted during the rollback -> {refused}");
    finalize_until_voted(&chain, &moved_id, "moved-again");
}

/// FastPay state written into the seed before the six copies are made: a
/// recovery committee of all six validator keys (signed governance), and
/// `objects` owned objects of 100 atoms each for one owner.
struct FastPayFixture {
    committee: postfiat_types::FastPayRecoveryCommitteeV1,
    owner: postfiat_crypto_provider::MlDsa65KeyPair,
    owner_pubkey_hex: String,
    objects: Vec<postfiat_types::OwnedObjectRef>,
    asset: String,
}

fn prepare_fastpay(seed: &Path, keys: &Path, objects: usize) -> FastPayFixture {
    use postfiat_node::*;
    let store = postfiat_storage::NodeStore::new(seed);
    let genesis = store.read_genesis().expect("genesis");
    let genesis_hash = postfiat_execution::genesis_hash(&genesis);
    let validators = (0..VALIDATORS)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    let key_file = |validator: &str| keys.join(format!("{validator}.json"));
    let public_keys = validators
        .iter()
        .map(|validator| {
            let file: serde_json::Value =
                serde_json::from_slice(&fs::read(key_file(validator)).expect("key")).expect("key");
            (
                validator.clone(),
                file["validators"][0]["public_key_hex"]
                    .as_str()
                    .expect("public key")
                    .to_string(),
            )
        })
        .collect::<Vec<_>>();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash.clone(),
        genesis.protocol_version,
        1,
        2,
        1_000,
        public_keys,
    )
    .expect("committee");
    let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
        policy: postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 2,
            max_validity_blocks: 8,
            max_recovery_blocks: 8,
        },
        committee: committee.clone(),
    };
    let work = seed.parent().expect("root").join("fastpay-setup");
    fs::create_dir_all(&work).expect("setup dir");
    let payload_file = work.join("payload.json");
    let amendment_file = work.join("amendment.json");
    let signed_amendment_file = work.join("amendment.signed.json");
    let batch_file = work.join("bootstrap.batch.json");
    fs::write(&payload_file, serde_json::to_vec(&payload).expect("json")).expect("payload");
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: seed.to_path_buf(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file: payload_file.clone(),
        amendment_file: amendment_file.clone(),
        batch_file: work.join("bootstrap.unsigned.json"),
    })
    .expect("bootstrap");
    let authorizations = validators
        .iter()
        .map(|validator| {
            let file = work.join(format!("{validator}.authorization.json"));
            sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                data_dir: seed.to_path_buf(),
                amendment_file: amendment_file.clone(),
                validator: validator.clone(),
                validator_key_file: key_file(validator),
                proposal_slot: 1,
                expires_at_height: 100,
                authorization_file: file.clone(),
            })
            .expect("authorization");
            file
        })
        .collect::<Vec<_>>();
    assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: seed.to_path_buf(),
        amendment_file,
        authorization_files: authorizations,
        proposal_slot: 1,
        output_file: signed_amendment_file.clone(),
    })
    .expect("assemble amendment");
    assemble_signed_fastpay_recovery_governance_bootstrap(
        SignedFastPayRecoveryGovernanceBootstrapOptions {
            data_dir: seed.to_path_buf(),
            payload_file,
            signed_amendment_file,
            proposal_slot: 1,
            batch_file: batch_file.clone(),
        },
    )
    .expect("assemble bootstrap");
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: seed.to_path_buf(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply FastPay governance");
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );

    let faucet =
        postfiat_node::faucet_key_from_file(&seed.parent().expect("root").join("faucet_key.json"))
            .expect("faucet");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner key");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    for index in 0..objects {
        let deposit = postfiat_types::OwnedDepositV1 {
            everyday_intent: None,
            domain: postfiat_types::FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: postfiat_types::FastSwapOpaqueHashV1(
                    postfiat_crypto_provider::hex_to_bytes(&genesis_hash)
                        .expect("genesis bytes")
                        .try_into()
                        .expect("genesis width"),
                ),
                protocol_version: genesis.protocol_version,
            },
            source_address: faucet.address.clone(),
            source_pubkey: postfiat_crypto_provider::hex_to_bytes(&faucet.public_key_hex)
                .expect("faucet public key"),
            sequence: index as u64 + 1,
            fee_pft: 1,
            destination_owner_pubkey: owner.public_key.clone(),
            asset: "PFT".to_string(),
            amount_atoms: 100,
            valid_through_height: 50,
            nonce: [index as u8 + 1; 32],
        };
        let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &postfiat_crypto_provider::hex_to_bytes(&faucet.private_key_hex).expect("faucet key"),
            &deposit.signing_bytes().expect("deposit bytes"),
            postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
        )
        .expect("sign deposit");
        admit_fastlane_primary_to_mempool(
            seed,
            postfiat_types::FastLanePrimaryTransactionV1 {
                operation: postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit {
                    signed: postfiat_types::SignedOwnedDepositV1 {
                        deposit,
                        algorithm_id: postfiat_types::FASTSWAP_ML_DSA_65.to_string(),
                        signature,
                    },
                },
            },
        )
        .expect("admit deposit");
    }
    let deposit_batch = work.join("deposit.batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: seed.to_path_buf(),
        batch_file: deposit_batch.clone(),
        max_transactions: objects,
    })
    .expect("deposit batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: seed.to_path_buf(),
        batch_file: deposit_batch,
        certificate_file: None,
    })
    .expect("apply deposits");
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );
    let owned = store
        .read_ledger()
        .expect("ledger")
        .owned_objects
        .into_iter()
        .filter(|object| object.owner_pubkey_hex == owner_pubkey_hex)
        .collect::<Vec<_>>();
    assert_eq!(owned.len(), objects, "deposited objects");
    FastPayFixture {
        committee,
        owner,
        owner_pubkey_hex,
        asset: owned[0].asset.clone(),
        objects: owned
            .iter()
            .map(|object| postfiat_types::OwnedObjectRef {
                id: object.id.clone(),
                version: object.version,
            })
            .collect(),
    }
}

impl FastPayFixture {
    /// An owner-signed FastPay transfer of `input` to `recipient`, valid from
    /// `height`.
    fn signed_order(
        &self,
        input: &postfiat_types::OwnedObjectRef,
        recipient: &str,
        height: u64,
    ) -> postfiat_types::SignedOwnedTransferOrderV3 {
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: self.committee.certificate_domain(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: self.committee.committee_epoch,
                lock_id: String::new(),
                valid_from_height: height,
                expires_at_height: height + 6,
                recovery_closes_at_height: height + 12,
            },
            inputs: vec![input.clone()],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: recipient.to_string(),
                value: 99,
                asset: self.asset.clone(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &self.owner.private_key,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        )
        .expect("owner signature");
        postfiat_types::SignedOwnedTransferOrderV3 {
            order,
            owner_pubkey_hex: self.owner_pubkey_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
        }
    }
}

/// One `owned_sign_v3` round trip to validator `index`'s rpc-serve: the vote,
/// or the error message.
fn fastpay_vote(
    chain: &LocalChain,
    index: usize,
    signed: &postfiat_types::SignedOwnedTransferOrderV3,
) -> (Result<postfiat_types::OwnedTransferVote, String>, Duration) {
    let started = Instant::now();
    let reply = raw_rpc(
        chain.rpc_ports[index],
        "owned_sign_v3",
        serde_json::json!({
            "validator_id": chain.validators[index],
            "order_json": serde_json::to_string(signed).expect("order json"),
        }),
    );
    let elapsed = started.elapsed();
    if reply["ok"] == true {
        let vote = serde_json::from_value(reply["result"].clone())
            .unwrap_or_else(|error| panic!("vote shape {error}: {reply}"));
        (Ok(vote), elapsed)
    } else {
        (Err(reply["error"].to_string()), elapsed)
    }
}

fn public_key(chain: &LocalChain, index: usize, fixture: &FastPayFixture) -> Vec<u8> {
    let (_, key) = fixture
        .committee
        .validator_public_keys()
        .into_iter()
        .find(|(id, _)| *id == chain.validators[index])
        .expect("committee member");
    postfiat_crypto_provider::hex_to_bytes(&key).expect("public key")
}

fn latency_line(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let ms = |duration: Duration| duration.as_secs_f64() * 1_000.0;
    let mean = samples.iter().map(|d| ms(*d)).sum::<f64>() / samples.len() as f64;
    eprintln!(
        "fastpay_owned_sign_v3_rpc {label}: n={} p50_ms={:.2} p95_ms={:.2} max_ms={:.2} mean_ms={mean:.2}",
        samples.len(),
        ms(samples[samples.len() / 2]),
        ms(samples[samples.len() * 95 / 100]),
        ms(samples[samples.len() - 1]),
    );
}

/// Starts the six from a packet: every validator in signer mode, or every
/// validator on key files (`key_file`).
fn start_six(chain: &mut LocalChain, key_file: bool) {
    let all = chain.validators.clone();
    let packet = stage(
        chain,
        if key_file {
            "packet-key-file"
        } else {
            "packet-signer"
        },
        if key_file { all.clone() } else { Vec::new() },
    );
    for index in 0..VALIDATORS {
        if key_file {
            chain.place_key_in_data_dir(index);
            start_from_units(chain, &packet.validators[index], index, &[]);
        } else {
            let (_, signer_dir, _) = path_map(chain, index);
            fs::rename(
                chain.key_file(index),
                signer_dir.join("validator_keys.json"),
            )
            .expect("move key");
            start_from_units(
                chain,
                &packet.validators[index],
                index,
                &["--initialize-state".to_string()],
            );
        }
    }
}

/// Six validators, every one in signer mode, complete a FastPay payment end
/// to end: each votes through its signer, the certificate applies on all six
/// with a signed acknowledgement each, and each signs a fence status that
/// shows the payment confirmed once a block anchors it. Before the
/// certificate is applied, one validator's signer is killed and restarted
/// and that validator's node forgets its own FastPay locks; a conflicting
/// order for the same input is then refused by the signer process, through
/// the node and asked directly. No data directory holds a key.
#[test]
#[ignore = "starts 18 processes; the signer needs a TMPDIR no other user can write; run with --ignored"]
fn six_signer_validators_complete_a_fastpay_payment_and_refuse_a_conflicting_order() {
    let root = unique_root("signer-fastpay");
    let mut fixture = None;
    let mut chain = LocalChain::create_with(&root, CHAIN_ID, VALIDATORS as u32, 3, |seed, keys| {
        fixture = Some(prepare_fastpay(seed, keys, 12));
    });
    let fixture = fixture.expect("FastPay fixture");
    start_six(&mut chain, false);
    for index in 0..VALIDATORS {
        let data_dir = chain.data_dir(index);
        assert!(!data_dir.join("validator_keys.json").exists());
        let (_, signer_dir, _) = path_map(&chain, index);
        let key: serde_json::Value = serde_json::from_slice(
            &fs::read(signer_dir.join("validator_keys.json")).expect("signer key"),
        )
        .expect("key");
        let private = key["validators"][0]["private_key_hex"]
            .as_str()
            .expect("key");
        assert!(files_containing(&data_dir, private.as_bytes()).is_empty());
    }

    let height = chain.tip(0).0;
    let payment = fixture.signed_order(&fixture.objects[0], "recipient-alice", height);
    let lock_id = payment.order.recovery.lock_id.clone();
    let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&payment.order);
    let mut votes = Vec::new();
    let mut samples = Vec::new();
    for index in 0..VALIDATORS {
        let (vote, elapsed) = fastpay_vote(&chain, index, &payment);
        let vote = vote.unwrap_or_else(|error| panic!("validator-{index} vote: {error}"));
        let signature = postfiat_crypto_provider::hex_to_bytes(&vote.signature_hex).expect("hex");
        assert!(postfiat_crypto_provider::ml_dsa_65_verify_with_context(
            &public_key(&chain, index, &fixture),
            &bytes,
            &signature,
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        ));
        samples.push(elapsed);
        votes.push(vote);
    }
    eprintln!("fastpay: six votes for lock {lock_id}, each from its signer");

    // validator-2's signer dies and comes back; its node forgets its locks.
    let amnesiac = 2;
    chain.kill(&format!("signer-{amnesiac}"));
    let packet = stage(&chain, "packet-restart", Vec::new());
    let (map, _, socket) = path_map(&chain, amnesiac);
    let signer_unit = fs::read_to_string(
        packet.validators[amnesiac]
            .signer_unit_file
            .as_ref()
            .expect("signer unit"),
    )
    .expect("unit");
    chain.spawn(
        &format!("signer-{amnesiac}"),
        &exec_start(&signer_unit, &map),
        &[],
    );
    let probe = socket.clone();
    chain.wait_for("restarted signer", Duration::from_secs(60), || {
        SocketSigner::connect(&probe, Duration::from_millis(200)).is_ok()
    });
    let data_dir = chain.data_dir(amnesiac);
    let mut forgotten = Vec::new();
    for name in ["owned_locks.wal", "owned_locks.json"] {
        if fs::remove_file(data_dir.join(name)).is_ok() {
            forgotten.push(name);
        }
    }
    assert!(!forgotten.is_empty(), "the node kept FastPay locks on disk");
    let conflict = fixture.signed_order(&fixture.objects[0], "recipient-mallory", height);
    let (refused, _) = fastpay_vote(&chain, amnesiac, &conflict);
    let refused = refused.expect_err("the signer refuses a conflicting order");
    assert!(
        refused.contains("validator_signer_double_sign"),
        "{refused}"
    );
    eprintln!(
        "fastpay: validator-{amnesiac} node forgot {forgotten:?}, signer restarted; conflicting owned_sign_v3 -> {refused}"
    );
    let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
    let direct = signer
        .sign_with_payload(
            &chain.validators[amnesiac],
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&conflict.order),
            Some(&serde_json::to_string(&conflict.order).expect("json")),
        )
        .expect_err("asked directly");
    assert!(
        direct.to_string().contains("validator_signer_double_sign"),
        "{direct}"
    );
    eprintln!("fastpay: the same conflicting order asked of the signer directly -> {direct}");

    // The payment completes: the certificate applies on all six.
    let certificate = postfiat_types::OwnedTransferCertificateV3 {
        order: payment.order.clone(),
        owner_pubkey_hex: payment.owner_pubkey_hex.clone(),
        owner_signature_hex: payment.owner_signature_hex.clone(),
        votes: votes[..fixture.committee.quorum].to_vec(),
    };
    let certificate_json = serde_json::to_string(&certificate).expect("certificate");
    let mut terminal = BTreeSet::new();
    for index in 0..VALIDATORS {
        let reply = raw_rpc(
            chain.rpc_ports[index],
            "owned_apply_v3",
            serde_json::json!({
                "validator_id": chain.validators[index],
                "cert_json": certificate_json,
            }),
        );
        assert_eq!(reply["ok"], true, "validator-{index} apply: {reply}");
        let ack: postfiat_types::FastPayApplyAckV1 =
            serde_json::from_value(reply["result"].clone()).expect("signed acknowledgement");
        let signature = postfiat_crypto_provider::hex_to_bytes(&ack.signature_hex).expect("hex");
        assert!(postfiat_crypto_provider::ml_dsa_65_verify_with_context(
            &public_key(&chain, index, &fixture),
            &postfiat_execution::fastpay_apply_ack_signing_bytes_v1(&ack).expect("bytes"),
            &signature,
            postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
        ));
        terminal.insert(ack.terminal_state_digest.clone());
    }
    assert_eq!(terminal.len(), 1, "one terminal state on all six");
    eprintln!(
        "fastpay: certificate with {} votes applied on all six; six signed acknowledgements",
        fixture.committee.quorum
    );

    // A block anchors the effect; each validator signs it confirmed.
    let (_, tip) = chain.finalize_transfer("fastpay-anchor", 1_000);
    wait_tips_rpc(&chain, &tip);
    for index in 0..VALIDATORS {
        let reply = raw_rpc(
            chain.rpc_ports[index],
            "owned_fence_status",
            serde_json::json!({ "lock_id": lock_id }),
        );
        assert_eq!(reply["ok"], true, "validator-{index} fence status: {reply}");
        let status = postfiat_types::FastPayFenceStatusV2::from_json_strict(&reply["result"])
            .expect("fence status");
        assert!(
            matches!(
                status.decision,
                Some(postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. })
            ),
            "{reply}"
        );
        let signature = postfiat_crypto_provider::hex_to_bytes(&status.signature_hex).expect("hex");
        assert!(postfiat_crypto_provider::ml_dsa_65_verify_with_context(
            &public_key(&chain, index, &fixture),
            &status.signing_bytes().expect("bytes"),
            &signature,
            postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
        ));
    }
    eprintln!(
        "fastpay: block {} anchors the payment; six signed fence statuses say confirmed",
        tip.0
    );

    // Latency: more payments, one owned_sign_v3 per validator each.
    let height = chain.tip(0).0;
    for object in &fixture.objects[1..] {
        let order = fixture.signed_order(object, "recipient-bob", height);
        for index in 0..VALIDATORS {
            let (vote, elapsed) = fastpay_vote(&chain, index, &order);
            vote.unwrap_or_else(|error| panic!("validator-{index} vote: {error}"));
            samples.push(elapsed);
        }
    }
    latency_line("signer", samples);
    for index in 0..VALIDATORS {
        let (_, _, socket) = path_map(&chain, index);
        let (description, _) =
            postfiat_node::describe_validator_signer(&socket, Duration::from_secs(5))
                .expect("describe");
        eprintln!(
            "fastpay: validator-{index} signer record holds {} entries",
            description.fastpay_entries
        );
    }
}

/// The same `owned_sign_v3` load on six validators that sign with key files,
/// for the latency comparison. Run with `--ignored --nocapture`.
#[test]
#[ignore = "latency comparison; starts 12 processes; run with --ignored --nocapture"]
fn fastpay_vote_latency_on_key_file_validators() {
    let root = unique_root("keyfile-fastpay");
    let mut fixture = None;
    let mut chain = LocalChain::create_with(&root, CHAIN_ID, VALIDATORS as u32, 3, |seed, keys| {
        fixture = Some(prepare_fastpay(seed, keys, 12));
    });
    let fixture = fixture.expect("FastPay fixture");
    start_six(&mut chain, true);
    let height = chain.tip(0).0;
    let mut samples = Vec::new();
    for object in &fixture.objects {
        let order = fixture.signed_order(object, "recipient-bob", height);
        for index in 0..VALIDATORS {
            let (vote, elapsed) = fastpay_vote(&chain, index, &order);
            vote.unwrap_or_else(|error| panic!("validator-{index} vote: {error}"));
            samples.push(elapsed);
        }
    }
    latency_line("key_file", samples);
}
