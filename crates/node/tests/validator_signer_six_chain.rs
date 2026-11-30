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

fn require_temp_dir_custody_safe() {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let dir = std::env::temp_dir()
        .canonicalize()
        .expect("canonical TMPDIR");
    let safe = dir.ancestors().all(|path| {
        fs::metadata(path).is_ok_and(|m| {
            (m.uid() == uid || m.uid() == 0)
                && (m.mode() & 0o022 == 0 || (m.uid() == 0 && m.mode() & 0o1000 != 0))
        })
    });
    assert!(
        safe,
        "TMPDIR {} or a parent is writable by another user; the signer refuses guard state there",
        dir.display()
    );
}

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
        (format!("/run/postfiat-signer/{id}.sock"), path(&socket)),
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
    require_temp_dir_custody_safe();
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

/// The runbook's floor commands (`docs/runbooks/validator-signer-move.md`,
/// step 4), run as written with `B` and `D` set.
const RUNBOOK_FLOOR: &str = r#"FIN=$("$B" status --data-dir "$D" | python3 -c 'import json,sys;print(json.load(sys.stdin)["block_height"])')
LOCK=$(ls "$D/block_proposal_vote_locks" | sed -n 's/^\([0-9][0-9]*\)\..*/\1/p' | sort -n | tail -1)
SAFE=$(ls "$D/consensus-v2-safety" 2>/dev/null | sed -n 's/.*height-\([0-9][0-9]*\)\.json$/\1/p' | sort -n | tail -1)
N=$(( $(printf '%s\n' "$FIN" "${LOCK:-0}" "${SAFE:-0}" | sort -n | tail -1) + 1 ))
echo "finalized=$FIN lock=$LOCK safety=$SAFE floor=$N""#;

/// Starts validator `index` from a packet row: its signer first when the row
/// has one (`initialize` adds `--initialize-state` and `--min-height`, as the
/// runbook's one-time step does), then transport and rpc.
fn start_from_units(
    chain: &mut LocalChain,
    row: &postfiat_node::DeploymentValidatorUnitsStageRow,
    index: usize,
    initialize_floor: Option<u64>,
) {
    let (map, _, socket) = path_map(chain, index);
    let text = |file: &Path| fs::read_to_string(file).expect("unit");
    if let Some(signer_file) = &row.signer_unit_file {
        let mut args = exec_start(&text(signer_file), &map);
        if let Some(floor) = initialize_floor {
            args.extend(["--initialize-state".to_string(), "--min-height".to_string()]);
            args.push(floor.to_string());
        }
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

/// The runbook's move and rollback, rehearsed on a local chain of six
/// validators that start the way the live six run today: key-file units
/// (`--key-file-validators` with all six), the key in each data directory.
/// validator-5 then moves: its two services stop, the floor comes from the
/// runbook's own commands, the key moves out, the signer's record is
/// created with that floor, and the units of a packet that moves validator-5
/// only start it again. The other five keep running throughout. Then it rolls
/// back to the key-file units. The chain must make blocks with validator-5's
/// vote after the move and after the rollback.
#[test]
#[ignore = "starts 19 processes; the signer needs a TMPDIR no other user can write; run with --ignored"]
fn moving_one_validator_to_its_signer_and_back_keeps_the_chain_going() {
    require_temp_dir_custody_safe();
    let root = unique_root("signer-move");
    let mut chain = LocalChain::create(&root, CHAIN_ID, VALIDATORS as u32);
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
        start_from_units(&mut chain, &today.validators[index], index, None);
    }
    finalize_until_voted(&chain, &moved_id, "key-file");

    // Steps 3 to 6 of the runbook for validator-5.
    chain.kill(&format!("rpc-{moved}"));
    chain.kill(&format!("transport-{moved}"));
    let floor_output = std::process::Command::new("bash")
        .args(["-c", RUNBOOK_FLOOR])
        .env("B", node_bin())
        .env("D", chain.data_dir(moved))
        .output()
        .expect("run the runbook's floor commands");
    let floor_line = String::from_utf8_lossy(&floor_output.stdout)
        .trim()
        .to_string();
    assert!(floor_output.status.success(), "{floor_line}");
    let floor: u64 = floor_line
        .rsplit_once("floor=")
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or_else(|| panic!("no floor in `{floor_line}`"));
    let finalized = chain.tip(moved).0;
    assert!(floor > finalized, "{floor_line}");
    eprintln!("runbook floor for {moved_id}: {floor_line}");
    let (_, signer_dir, _) = path_map(&chain, moved);
    let data_key = chain.data_dir(moved).join("validator_keys.json");
    let signer_key = signer_dir.join("validator_keys.json");
    fs::copy(&data_key, &signer_key).expect("move key");
    fs::set_permissions(&signer_key, fs::Permissions::from_mode(0o600)).expect("key mode");
    fs::remove_file(&data_key).expect("remove the data-directory key");
    start_from_units(&mut chain, &moving.validators[moved], moved, Some(floor));
    let custody = raw_rpc(
        chain.rpc_ports[moved],
        "private_readiness",
        serde_json::json!({}),
    );
    assert_eq!(
        custody["result"]["custody"]["validator_signer"], "socket",
        "{custody}"
    );
    let voted = finalize_until_voted(&chain, &moved_id, "moved");
    assert!(voted >= floor);

    // Rollback: stop the three, key back, key-file units.
    for label in ["rpc", "transport", "signer"] {
        chain.kill(&format!("{label}-{moved}"));
    }
    fs::copy(&signer_key, &data_key).expect("key back");
    fs::set_permissions(&data_key, fs::Permissions::from_mode(0o600)).expect("key mode");
    start_from_units(&mut chain, &today.validators[moved], moved, None);
    let custody = raw_rpc(
        chain.rpc_ports[moved],
        "private_readiness",
        serde_json::json!({}),
    );
    assert_eq!(
        custody["result"]["custody"]["validator_signer"], "plaintext_key_file",
        "{custody}"
    );
    finalize_until_voted(&chain, &moved_id, "rolled-back");

    // Moving again reuses the record: no second initialization.
    for label in ["rpc", "transport"] {
        chain.kill(&format!("{label}-{moved}"));
    }
    fs::remove_file(&data_key).expect("remove the data-directory key");
    start_from_units(&mut chain, &moving.validators[moved], moved, None);
    finalize_until_voted(&chain, &moved_id, "moved-again");
}
