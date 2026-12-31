#![cfg(target_os = "linux")]
//! Reproducible six-separate-process Cobalt v2 load benchmark (Issue #925 Item #2).
//!
//! Runs six separate validator nodes (`postfiat-node transport-validator-node` +
//! `rpc-serve`) processing real ordinary signed transfers at 1, 5, and 20 tx/s
//! while six separate Cobalt v2 worker processes run `CobaltV2BlockNode` from a
//! fixed `StartContent` over real loopback TCP with durable disk stores.
//!
//! Run in release mode (never on default CI):
//!   cargo test --release --offline --locked -p postfiat-node \
//!     --test cobalt_v2_load_benchmark run_cobalt_v2_load_benchmark \
//!     -- --ignored --nocapture

mod local_chain;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use local_chain::{free_base_port, node_bin, path, rpc_call_raw, signer_safe_temp_dir};
use postfiat_consensus_cobalt::v2::{
    blocks::{CobaltBlock, ProgramCapabilities, StartBlock, VoteOutcome},
    coin::{CoinKeySpec, CoinSubsetSpec, LocalCoinSecrets},
    slots::{GenesisConfig, RuleCatalog, SettingRule, CHECK_INTERVAL_MS as STEP},
    wire::{
        check_cobalt_coin_key, Amendment, AmendmentBody, Chain, CobaltBlockFields, CoinKey, Digest,
        EssentialSubset, Message, MessageBody, PublicKey, StartCoinKey, StartCoinSubset,
        StartContent, StartValidator, TrustView, ValidatorId,
    },
};
use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, cobalt_coin::CoinSecretShare, hex_to_bytes,
    ml_dsa_65_keygen, ml_dsa_65_sign, signature, SignatureKeyPair, SignatureScheme::MlDsa87,
    ML_DSA_65_ALGORITHM,
};
use postfiat_network::cobalt_v2::{CobaltV2Transport, TransportConfig};
use postfiat_node::{
    cobalt_v2_blocks::{BlockNodeConfig, CobaltV2BlockNode},
    cobalt_v2_coin_store::CoinSecretStore,
    cobalt_v2_runtime::{CoinNodeConfig, NodeConfig, Traffic},
    faucet_key_from_file, DevKeyFile, VALIDATOR_KEYS_FILE,
};
use postfiat_rpc_sdk::{decode_transfer_fee_quote_summary, transfer_fee_quote_request, RpcRequest};
use postfiat_storage::NodeStore;
use postfiat_types::{
    SignedTransfer, UnsignedTransfer, ADDRESS_NAMESPACE, TRANSFER_TRANSACTION_KIND,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const VALIDATORS: usize = 6;
const WORKER_ENV: &str = "COBALT_LOAD_WORKER_CFG";
const START_X_MS: u64 = 43_200_000;
const W_MS: u64 = STEP; // 15_000 ms (minimum valid multiple of CHECK_INTERVAL_MS)
const D_MS: u64 = 900_000; // 15 min
const START_BLOCK_ID: Digest = Digest([0x51; 48]);
const WAIT_TIMEOUT: Duration = Duration::from_secs(90);

static SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Fixed StartContent & deterministic ML-DSA-87 / BLS12-381 threshold keys
// ---------------------------------------------------------------------------

fn cobalt_key(i: usize) -> &'static SignatureKeyPair {
    static KEYS: OnceLock<Vec<SignatureKeyPair>> = OnceLock::new();
    &KEYS.get_or_init(|| {
        (0..12u8)
            .map(|k| signature::keygen_from_seed(MlDsa87, &[10 + k; 32]).unwrap())
            .collect()
    })[i]
}

fn cobalt_pub(i: usize) -> PublicKey {
    cobalt_key(i).public_key.as_slice().try_into().unwrap()
}

fn cobalt_id(i: usize) -> ValidatorId {
    ValidatorId::from_public_key(&cobalt_pub(i)).unwrap()
}

fn cobalt_chain() -> Chain {
    Chain::new("postfiat-cobalt-load-v1", [0x51; 48], 2).unwrap()
}

fn scalar(n: u64) -> CoinSecretShare {
    let mut bytes = [0u8; 32];
    bytes[24..].copy_from_slice(&n.to_be_bytes());
    CoinSecretShare::from_bytes(&bytes).unwrap()
}

fn common_subset() -> EssentialSubset {
    let mut ids: Vec<_> = (0..VALIDATORS).map(cobalt_id).collect();
    ids.sort();
    EssentialSubset::new(ids, 1, 5).unwrap()
}

fn coin_specs() -> Vec<CoinKeySpec> {
    let subset = common_subset();
    let digest = subset.digest(&cobalt_chain());
    let point = |n: u64| CoinKey::coefficient(scalar(n).public_key().unwrap()).unwrap();
    let mut specs: Vec<_> = [(0usize, 11u64, 7u64), (1usize, 23u64, 5u64)]
        .into_iter()
        .map(|(dealer, constant, slope)| {
            let public_key = point(constant);
            let commitment = vec![public_key.clone(), point(slope)];
            CoinKeySpec {
                dealer: cobalt_id(dealer),
                public_key,
                subsets: BTreeMap::from([(
                    digest,
                    CoinSubsetSpec {
                        subset: subset.clone(),
                        commitment,
                    },
                )]),
            }
        })
        .collect();
    specs.sort_by_key(|s| *s.public_key.as_bytes());
    specs
}

fn provision_coin_secrets(i: usize, dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let subset = common_subset();
    let digest = subset.digest(&cobalt_chain());
    let place = subset
        .members()
        .binary_search(&cobalt_id(i))
        .expect("validator in subset") as u64
        + 1;
    let specs = coin_specs();
    let mut secrets = LocalCoinSecrets::default();
    for (dealer, constant, slope) in [(0usize, 11u64, 7u64), (1usize, 23u64, 5u64)] {
        let pk = CoinKey::coefficient(scalar(constant).public_key().unwrap()).unwrap();
        if i == dealer {
            secrets.dealer_secrets.insert(pk.clone(), scalar(constant));
        }
        let share_val = constant + slope * place;
        secrets
            .holder_shares
            .insert((pk, digest, place as u16), scalar(share_val));
    }
    assert_eq!(secrets.holder_shares.len(), specs.len());
    CoinSecretStore::new(dir).save(&secrets).unwrap();
}

fn fixed_rule_catalog() -> RuleCatalog {
    RuleCatalog {
        switches: BTreeMap::new(),
        settings: BTreeMap::from([(
            "fee".into(),
            SettingRule {
                initial: 0,
                min: 0,
                max: 1_000_000,
                required_switch: None,
                widened: None,
            },
        )]),
    }
}

fn block_node_config_from_content(content: StartContent) -> BlockNodeConfig {
    let start = StartBlock::new(START_X_MS, START_BLOCK_ID, content).unwrap();
    BlockNodeConfig {
        start,
        initial_rules: BTreeMap::new(),
        initial_settings: BTreeMap::from([("fee".into(), 0)]),
        capabilities: ProgramCapabilities {
            rule_switches: BTreeSet::new(),
            settings: BTreeMap::from([("fee".into(), (0, 1_000_000))]),
        },
    }
}

fn fixed_block_node_config() -> BlockNodeConfig {
    let subset = common_subset();
    let mut validators = Vec::with_capacity(VALIDATORS);
    for i in 0..VALIDATORS {
        validators.push(StartValidator {
            cobalt_public_key: cobalt_pub(i),
            public_key_for_blocks: cobalt_pub(i + 6),
            bridge_public_key: [i as u8 + 1; 64],
            ledger_name: format!("validator-{i}"),
            first_view: TrustView::new(cobalt_chain(), cobalt_id(i), 1, 1, vec![subset.clone()])
                .unwrap()
                .sign(cobalt_key(i))
                .unwrap(),
        });
    }
    validators.sort_by_key(StartValidator::validator_id);
    let specs = coin_specs();
    let mut coin_keys: Vec<_> = specs
        .iter()
        .map(|s| {
            let subsets = s
                .subsets
                .values()
                .map(|sub| StartCoinSubset {
                    subset: sub.subset.clone(),
                    commitment: sub.commitment.clone(),
                })
                .collect();
            StartCoinKey {
                dealer: s.dealer,
                public_key: s.public_key.clone(),
                subsets,
            }
        })
        .collect();
    coin_keys.sort_by_key(|k| *k.public_key.as_bytes());
    let content = StartContent {
        chain: cobalt_chain(),
        validators,
        coin_keys,
        w_ms: W_MS,
        d_ms: D_MS,
    };
    block_node_config_from_content(content)
}

fn node_config_for(i: usize, bcfg: &BlockNodeConfig, dir: &Path) -> NodeConfig {
    let view = bcfg
        .start
        .content
        .validators
        .iter()
        .find(|v| v.validator_id() == cobalt_id(i))
        .unwrap()
        .first_view
        .view()
        .clone();
    let genesis: GenesisConfig = bcfg.start.genesis(fixed_rule_catalog());
    let mut cfg = NodeConfig::new("127.0.0.1:0".parse().unwrap(), view, genesis);
    cfg.known_keys = (0..VALIDATORS).map(cobalt_pub).collect();
    cfg.coin = Some(CoinNodeConfig {
        specs: coin_specs(),
        store: CoinSecretStore::new(dir),
    });
    cfg
}

fn setting_amendment(slot: u64, previous: Digest, value: u64) -> Amendment {
    Amendment {
        chain: cobalt_chain(),
        slot,
        previous,
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value,
        },
    }
}

fn signed_cobalt_frame(i: usize, slot: u64, body: MessageBody) -> Vec<u8> {
    Message {
        chain: cobalt_chain(),
        sender: cobalt_id(i),
        slot,
        body,
    }
    .encode(Some(cobalt_key(i)))
    .unwrap()
}

// ---------------------------------------------------------------------------
// Pre-populated store builder (#950 constant cost on running chain)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum FullStoreKind {
    Fresh,
    PrunedSlots(u64),
    UnprunedSlots(u64),
}

struct PrepopSummary {
    start_x_ms: u64,
    next_slot: u64,
    snapshot_bytes_v0: u64,
    stored_frames_v0: usize,
    pruned_slots_v0: usize,
    setup_ms: u64,
}

fn prepopulate_cobalt_stores(
    root: &Path,
    bcfg: &BlockNodeConfig,
    kind: FullStoreKind,
) -> PrepopSummary {
    let t0 = Instant::now();
    let count = match kind {
        FullStoreKind::Fresh => {
            for i in 0..VALIDATORS {
                provision_coin_secrets(i, &root.join(format!("cobalt-{i}")));
            }
            return PrepopSummary {
                start_x_ms: START_X_MS,
                next_slot: 1,
                snapshot_bytes_v0: 0,
                stored_frames_v0: 0,
                pruned_slots_v0: 0,
                setup_ms: t0.elapsed().as_millis() as u64,
            };
        }
        FullStoreKind::PrunedSlots(n) | FullStoreKind::UnprunedSlots(n) => n,
    };

    // Create all 6 CobaltV2BlockNodes on disk, connect them over loopback TCP,
    // and ratify `count` real ML-DSA-87 slots cleanly.
    let mut nodes = Vec::with_capacity(VALIDATORS);
    for i in 0..VALIDATORS {
        let dir = root.join(format!("cobalt-{i}"));
        provision_coin_secrets(i, &dir);
        let cfg = node_config_for(i, bcfg, &dir);
        let node = CobaltV2BlockNode::create_new(
            &dir,
            cfg,
            bcfg.clone(),
            cobalt_key(i),
            &check_cobalt_coin_key,
        )
        .expect("create prepop node");
        nodes.push(node);
    }
    for i in 0..VALIDATORS {
        for j in 0..i {
            let addr = nodes[j].runtime().local_addr().unwrap();
            nodes[i]
                .runtime_mut()
                .unwrap()
                .connect(addr, Some(cobalt_id(j)))
                .unwrap();
        }
    }
    let connect_deadline = Instant::now() + WAIT_TIMEOUT;
    while nodes
        .iter()
        .any(|n| n.runtime().peers().count() != VALIDATORS - 1)
    {
        for n in &mut nodes {
            n.runtime_mut().unwrap().poll().unwrap();
        }
        assert!(Instant::now() < connect_deadline, "prepop connect timeout");
    }

    let first_t = bcfg.start.first_check_t_ms();
    let mut current_t = first_t;
    let mut next_block_h = 1u64;
    let prune_each = matches!(kind, FullStoreKind::PrunedSlots(_));

    for slot in 1..=count {
        let slot_t0 = Instant::now();
        let prev = nodes[0].runtime().engine().slot_state().previous;
        let a = setting_amendment(slot, prev, slot);
        for n in &mut nodes {
            n.runtime_mut().unwrap().operator_yes(a.clone()).unwrap();
        }
        nodes[0].runtime_mut().unwrap().propose(a).unwrap();

        // Wait until all 6 have ACCEPT (pending), then tick at current_t.
        let dl = Instant::now() + WAIT_TIMEOUT;
        while nodes
            .iter()
            .any(|n| n.runtime().engine().pending().is_empty())
        {
            for n in &mut nodes {
                n.runtime_mut().unwrap().poll().unwrap();
            }
            assert!(Instant::now() < dl, "prepop pending timeout at slot {slot}");
        }
        for n in &mut nodes {
            let rt = n.runtime_mut().unwrap();
            rt.advance_time(current_t).unwrap();
            rt.tick(current_t).unwrap();
        }
        let dl = Instant::now() + WAIT_TIMEOUT;
        while nodes.iter().any(|n| {
            let eng = n.runtime().engine();
            !eng.ratified().contains_key(&slot) || !eng.is_complete_up_to(current_t)
        }) {
            for n in &mut nodes {
                n.runtime_mut().unwrap().poll().unwrap();
            }
            assert!(Instant::now() < dl, "prepop ratify timeout at slot {slot}");
        }

        if prune_each {
            let x_ms = current_t + W_MS;
            let block = nodes[0]
                .propose_block(next_block_h, x_ms)
                .expect("prepop propose_block")
                .expect("prepop block admissible");
            for n in &mut nodes {
                assert_eq!(n.may_vote(&block), VoteOutcome::Vote);
                n.commit_block(block.clone()).expect("prepop commit_block");
            }
            next_block_h += 1;
        }
        if slot == 1 || slot % 10 == 0 || slot == count {
            let snap_sz = fs::metadata(root.join("cobalt-0/cobalt-v2.snapshot"))
                .map(|m| m.len())
                .unwrap_or(0);
            eprintln!(
                "  [prepop {:?}] slot {slot}/{count}: slot_ms={} snap_kb={} frames={}",
                kind,
                slot_t0.elapsed().as_millis(),
                snap_sz / 1024,
                nodes[0].runtime().engine().stored_messages().len()
            );
        }
        current_t += STEP;
    }

    let snap_bytes = fs::metadata(root.join("cobalt-0/cobalt-v2.snapshot"))
        .map(|m| m.len())
        .unwrap_or(0);
    let eng0 = nodes[0].runtime().engine();
    let stored_frames = eng0.stored_messages().len();
    let pruned_slots = eng0
        .ratified()
        .keys()
        .filter(|&&s| eng0.is_pruned(s))
        .count();
    let resume_x_ms = if prune_each {
        nodes[0].state().last_x_ms
    } else {
        // Keep time aligned with the last emitted CHECK so live ticks continue smoothly.
        current_t - STEP
    };
    drop(nodes);

    PrepopSummary {
        start_x_ms: resume_x_ms,
        next_slot: count + 1,
        snapshot_bytes_v0: snap_bytes,
        stored_frames_v0: stored_frames,
        pruned_slots_v0: pruned_slots,
        setup_ms: t0.elapsed().as_millis() as u64,
    }
}

// ---------------------------------------------------------------------------
// Linux /proc/<pid> CPU, I/O, RSS, and kernel TCP byte measurement helpers
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
struct ProcStatSample {
    utime_ticks: u64,
    stime_ticks: u64,
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
struct ProcIoSample {
    rchar: u64,
    wchar: u64,
    read_bytes: u64,
    write_bytes: u64,
}

fn clk_tck() -> f64 {
    // SAFETY: sysconf(_SC_CLK_TCK) is always safe.
    let v = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if v > 0 {
        v as f64
    } else {
        100.0
    }
}

fn read_proc_stat(pid: u32) -> Option<ProcStatSample> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = text.rfind(')')?;
    let fields: Vec<&str> = text[rparen + 2..].split_whitespace().collect();
    // After ') ', field 0 is state (field 3), so utime (14) is index 11, stime (15) is index 12.
    let utime_ticks = fields.get(11)?.parse().ok()?;
    let stime_ticks = fields.get(12)?.parse().ok()?;
    Some(ProcStatSample {
        utime_ticks,
        stime_ticks,
    })
}

fn read_proc_io(pid: u32) -> Option<ProcIoSample> {
    let text = fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
    let mut s = ProcIoSample::default();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else { continue };
        let Some(v) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "rchar:" => s.rchar = v,
            "wchar:" => s.wchar = v,
            "read_bytes:" => s.read_bytes = v,
            "write_bytes:" => s.write_bytes = v,
            _ => {}
        }
    }
    Some(s)
}

fn read_proc_rss_kb(pid: u32) -> u64 {
    let Ok(text) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    text.lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
}

fn rusage_self_ms() -> (f64, f64, u64) {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: valid writable pointer to rusage.
    unsafe {
        libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr());
    }
    // SAFETY: initialized by getrusage.
    let u = unsafe { usage.assume_init() };
    let user_ms = u.ru_utime.tv_sec as f64 * 1000.0 + u.ru_utime.tv_usec as f64 / 1000.0;
    let sys_ms = u.ru_stime.tv_sec as f64 * 1000.0 + u.ru_stime.tv_usec as f64 / 1000.0;
    (user_ms, sys_ms, u.ru_maxrss.max(0) as u64)
}

/// Sample kernel TCP `bytes_sent` per PID from `ss -tinp`.
fn sample_tcp_bytes_sent_by_pid() -> BTreeMap<u32, u64> {
    let mut out = BTreeMap::new();
    let Ok(res) = Command::new("ss").args(["-tinp"]).output() else {
        return out;
    };
    let text = String::from_utf8_lossy(&res.stdout);
    let mut current_pids: Vec<u32> = Vec::new();
    for line in text.lines() {
        if !line.starts_with('\t') && !line.starts_with(' ') {
            current_pids.clear();
            let mut rest = line;
            while let Some(pos) = rest.find("pid=") {
                let after = &rest[pos + 4..];
                let end = after
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(after.len());
                if let Ok(pid) = after[..end].parse::<u32>() {
                    if !current_pids.contains(&pid) {
                        current_pids.push(pid);
                    }
                }
                rest = &after[end..];
            }
        } else if !current_pids.is_empty() {
            if let Some(pos) = line.find("bytes_sent:") {
                let after = &line[pos + 11..];
                let end = after
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(after.len());
                if let Ok(bytes) = after[..end].parse::<u64>() {
                    for &pid in &current_pids {
                        *out.entry(pid).or_default() += bytes;
                    }
                }
            }
        }
    }
    out
}

fn read_loadavg() -> String {
    fs::read_to_string("/proc/loadavg")
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

// ---------------------------------------------------------------------------
// Cobalt v2 worker OS process (one per validator)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum CobaltWorkerMode {
    Honest,
    Silent,
    Equivocator,
    MaxMessageFlooder,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ScheduledAmendment {
    at_elapsed_ms: u64,
    slot: u64,
    value: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WorkerConfig {
    index: usize,
    cobalt_dir: PathBuf,
    node_data_dir: PathBuf,
    blocks_ipc_dir: PathBuf,
    mode: CobaltWorkerMode,
    resume: bool,
    start_content_bytes: Vec<u8>,
    start_x_ms: u64,
    start_l1_height: u64,
    prepop_blocks: u64,
    unpruned_only: bool,
    amends: Vec<ScheduledAmendment>,
    flood_frame_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WorkerStartMsg {
    peers: Vec<(usize, SocketAddr)>,
    run_start_epoch_ms: u64,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
struct WorkerStats {
    index: usize,
    mode: String,
    cpu_user_ms: f64,
    cpu_sys_ms: f64,
    cpu_total_ms: f64,
    max_rss_kb: u64,
    io_wchar: u64,
    io_rchar: u64,
    io_write_bytes: u64,
    cobalt_committed_wire_bytes: u64,
    blocks_committed: u64,
    votes_ok: u64,
    votes_refused: u64,
    amendments_listed: u64,
    ratified_slots: usize,
    pruned_slots: usize,
    stored_frames_count: usize,
    stored_frames_bytes: usize,
    snapshot_file_bytes: u64,
    traffic: Traffic,
    flood_frames_sent: u64,
    flood_bytes_sent: u64,
    flood_reconnects: u64,
    equiv_batches_sent: u64,
}

fn serialize_cobalt_block(block: &CobaltBlock) -> Vec<u8> {
    let mut bytes = block.height.to_be_bytes().to_vec();
    bytes.extend(block.x_ms.to_be_bytes());
    bytes.extend(block.fields.encode().expect("encode CobaltBlockFields"));
    bytes
}

fn deserialize_cobalt_block(bytes: &[u8]) -> CobaltBlock {
    let height = u64::from_be_bytes(bytes[..8].try_into().unwrap());
    let x_ms = u64::from_be_bytes(bytes[8..16].try_into().unwrap());
    let fields = CobaltBlockFields::decode(&bytes[16..], &check_cobalt_coin_key)
        .expect("decode CobaltBlockFields");
    CobaltBlock {
        height,
        x_ms,
        fields,
    }
}

fn build_max_check_frame(sender_idx: usize, time_ms: u64, salt: u8) -> Vec<u8> {
    // Largest allowed Cobalt message on the wire: MessageBody::Check with u16::MAX
    // (65,535) entries => 3,674,755 bytes (~3.5 MiB), validly signed with ML-DSA-87!
    let mut items = Vec::with_capacity(u16::MAX as usize);
    for k in 0..u16::MAX {
        let mut d = [salt; 48];
        d[0..2].copy_from_slice(&k.to_be_bytes());
        items.push((1, Digest(d)));
    }
    signed_cobalt_frame(
        sender_idx,
        0,
        MessageBody::Check {
            time: time_ms,
            pairs: items,
        },
    )
}

#[test]
fn cobalt_load_worker() {
    let Some(cfg_path) = std::env::var_os(WORKER_ENV) else {
        return;
    };
    let cfg: WorkerConfig =
        serde_json::from_slice(&fs::read(&cfg_path).expect("read worker cfg")).expect("parse cfg");

    match cfg.mode {
        CobaltWorkerMode::Honest | CobaltWorkerMode::Silent => run_honest_or_silent_worker(cfg),
        CobaltWorkerMode::Equivocator => run_equivocator_worker(cfg),
        CobaltWorkerMode::MaxMessageFlooder => run_flooder_worker(cfg),
    }
}

fn wait_for_start_cmd() -> (WorkerStartMsg, mpsc::Receiver<String>) {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let first = rx.recv().expect("start line");
    let start_json = first
        .strip_prefix("START ")
        .unwrap_or_else(|| panic!("expected START, got: {first}"));
    let msg: WorkerStartMsg = serde_json::from_str(start_json).expect("parse start msg");
    (msg, rx)
}

use std::sync::mpsc;

fn run_honest_or_silent_worker(cfg: WorkerConfig) {
    let content = StartContent::decode(&cfg.start_content_bytes, &check_cobalt_coin_key)
        .expect("decode StartContent");
    let bcfg = block_node_config_from_content(content);
    let mut ncfg = node_config_for(cfg.index, &bcfg, &cfg.cobalt_dir);
    ncfg.initial_now_ms = if cfg.resume {
        None
    } else {
        Some(cfg.start_x_ms)
    };
    let mut node = if cfg.resume {
        CobaltV2BlockNode::open_existing(
            &cfg.cobalt_dir,
            ncfg,
            bcfg.clone(),
            cobalt_key(cfg.index),
            &check_cobalt_coin_key,
        )
    } else {
        CobaltV2BlockNode::create_new(
            &cfg.cobalt_dir,
            ncfg,
            bcfg.clone(),
            cobalt_key(cfg.index),
            &check_cobalt_coin_key,
        )
    }
    .expect("open/create CobaltV2BlockNode");

    let committed_wire_bytes = Arc::new(AtomicU64::new(0));
    let wire_counter = Arc::clone(&committed_wire_bytes);
    node.runtime_mut().unwrap().after_commit_before_send = Some(Box::new(move |_snap, sends| {
        let mut total = 0u64;
        for out in sends {
            // Encrypted frame wire size = frame.len() + 16-byte AEAD tag.
            let wire_len = (out.frame.len() + 16) as u64;
            let fanout = if out.recipient.is_some() {
                1
            } else {
                (VALIDATORS - 1) as u64
            };
            total += wire_len * fanout;
        }
        wire_counter.fetch_add(total, Ordering::Relaxed);
    }));

    let local_addr = node.runtime().local_addr().unwrap();
    println!("READY {local_addr}");
    io::stdout().flush().unwrap();

    let (start_msg, rx) = wait_for_start_cmd();
    for &(peer_idx, addr) in &start_msg.peers {
        if peer_idx != cfg.index {
            let _ = node
                .runtime_mut()
                .unwrap()
                .connect(addr, Some(cobalt_id(peer_idx)));
        }
    }

    // Snapshot resource counters at measurement start.
    let (u0, s0, _) = rusage_self_ms();
    let io0 = read_proc_io(std::process::id()).unwrap_or_default();
    committed_wire_bytes.store(0, Ordering::Relaxed);

    let is_silent = cfg.mode == CobaltWorkerMode::Silent;
    let mut next_tick_ms = node
        .runtime()
        .engine()
        .last_check_t()
        .map(|t| t + STEP)
        .unwrap_or_else(|| ((cfg.start_x_ms / STEP) + 1) * STEP);
    let mut proposed_slots: BTreeSet<u64> = BTreeSet::new();
    let mut last_l1_height = cfg.start_l1_height;
    let mut next_cobalt_h = node.state().last_height + 1;
    let mut blocks_committed = 0u64;
    let mut votes_ok = 0u64;
    let mut votes_refused = 0u64;
    let mut amendments_listed = 0u64;
    let node_store = NodeStore::new(&cfg.node_data_dir);
    let mut last_l1_check = Instant::now();

    loop {
        if let Ok(cmd) = rx.try_recv() {
            if cmd.trim() == "STOP" {
                break;
            }
        }
        let _ = node.runtime_mut().unwrap().poll();

        let elapsed_ms = now_unix_ms().saturating_sub(start_msg.run_start_epoch_ms);
        let now_ms = cfg.start_x_ms + elapsed_ms;

        if !is_silent {
            // 1. Real 15-second CHECK interval ticks.
            while now_ms >= next_tick_ms {
                let rt = node.runtime_mut().unwrap();
                let _ = rt.advance_time(next_tick_ms);
                let _ = rt.tick(next_tick_ms);
                next_tick_ms += STEP;
            }

            // 2. Scheduled amendments (1 per minute).
            for sched in &cfg.amends {
                if elapsed_ms >= sched.at_elapsed_ms && !proposed_slots.contains(&sched.slot) {
                    let eng = node.runtime().engine();
                    if eng.lowest_unratified_slot() == sched.slot
                        && eng.slot_state().applied_through + 1 == sched.slot
                    {
                        let prev = eng.slot_state().previous;
                        let a = setting_amendment(sched.slot, prev, sched.value);
                        let rt = node.runtime_mut().unwrap();
                        if rt.engine().eligible(&a) {
                            let _ = rt.operator_yes(a.clone());
                            if cfg.index == 0 {
                                let _ = rt.propose(a);
                            }
                            proposed_slots.insert(sched.slot);
                        }
                    }
                }
            }

            // 3. Real L1 block finality hook: sync CobaltV2BlockNode on every finalized L1 block.
            if last_l1_check.elapsed() >= Duration::from_millis(50) {
                last_l1_check = Instant::now();
                if let Ok(tip) = node_store.read_chain_tip() {
                    if tip.height > last_l1_height {
                        last_l1_height = tip.height;
                    }
                }
                let target_cobalt_h =
                    cfg.prepop_blocks + last_l1_height.saturating_sub(cfg.start_l1_height);
                while next_cobalt_h <= target_cobalt_h {
                    let block_file = cfg.blocks_ipc_dir.join(format!("h-{next_cobalt_h}.bin"));
                    if cfg.index == 0 {
                        let cand_x = now_ms.max(node.state().last_x_ms + 1);
                        match node.propose_block(next_cobalt_h, cand_x) {
                            Ok(Ok(block)) => {
                                let bytes = serialize_cobalt_block(&block);
                                let tmp = cfg.blocks_ipc_dir.join(format!("h-{next_cobalt_h}.tmp"));
                                let _ = fs::write(&tmp, &bytes);
                                let _ = fs::rename(&tmp, &block_file);
                                match node.may_vote(&block) {
                                    VoteOutcome::Vote => votes_ok += 1,
                                    _ => votes_refused += 1,
                                }
                                if !cfg.unpruned_only {
                                    let listed_n = block.fields.listed.len() as u64;
                                    if node.commit_block(block).is_ok() {
                                        blocks_committed += 1;
                                        amendments_listed += listed_n;
                                        next_cobalt_h += 1;
                                    } else {
                                        break;
                                    }
                                } else {
                                    blocks_committed += 1;
                                    next_cobalt_h += 1;
                                }
                            }
                            _ => break,
                        }
                    } else if block_file.is_file() {
                        if let Ok(bytes) = fs::read(&block_file) {
                            let block = deserialize_cobalt_block(&bytes);
                            match node.may_vote(&block) {
                                VoteOutcome::Vote => votes_ok += 1,
                                _ => votes_refused += 1,
                            }
                            if !cfg.unpruned_only {
                                let listed_n = block.fields.listed.len() as u64;
                                if node.commit_block(block).is_ok() {
                                    blocks_committed += 1;
                                    amendments_listed += listed_n;
                                    next_cobalt_h += 1;
                                } else {
                                    break;
                                }
                            } else {
                                blocks_committed += 1;
                                next_cobalt_h += 1;
                            }
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(2));
    }

    let (u1, s1, max_rss_kb) = rusage_self_ms();
    let io1 = read_proc_io(std::process::id()).unwrap_or_default();
    let eng = node.runtime().engine();
    let stored_frames_count = eng.stored_messages().len();
    let stored_frames_bytes: usize = eng.stored_messages().iter().map(Vec::len).sum();
    let snapshot_file_bytes = fs::metadata(cfg.cobalt_dir.join("cobalt-v2.snapshot"))
        .map(|m| m.len())
        .unwrap_or(0);
    let stats = WorkerStats {
        index: cfg.index,
        mode: format!("{:?}", cfg.mode),
        cpu_user_ms: (u1 - u0).max(0.0),
        cpu_sys_ms: (s1 - s0).max(0.0),
        cpu_total_ms: ((u1 - u0) + (s1 - s0)).max(0.0),
        max_rss_kb,
        io_wchar: io1.wchar.saturating_sub(io0.wchar),
        io_rchar: io1.rchar.saturating_sub(io0.rchar),
        io_write_bytes: io1.write_bytes.saturating_sub(io0.write_bytes),
        cobalt_committed_wire_bytes: committed_wire_bytes.load(Ordering::Relaxed),
        blocks_committed,
        votes_ok,
        votes_refused,
        amendments_listed,
        ratified_slots: eng.ratified().len(),
        pruned_slots: eng.ratified().keys().filter(|&&s| eng.is_pruned(s)).count(),
        stored_frames_count,
        stored_frames_bytes,
        snapshot_file_bytes,
        traffic: node.runtime().traffic().clone(),
        ..Default::default()
    };
    println!("STATS {}", serde_json::to_string(&stats).unwrap());
    io::stdout().flush().unwrap();
}

fn run_equivocator_worker(cfg: WorkerConfig) {
    let members: BTreeSet<ValidatorId> = (0..VALIDATORS).map(cobalt_id).collect();
    let mut transport = CobaltV2Transport::bind(
        "127.0.0.1:0".parse().unwrap(),
        TransportConfig::default(),
        cobalt_chain().encode(),
        cobalt_key(cfg.index),
        members,
    )
    .expect("bind equivocator");
    let local_addr = transport.local_addr().unwrap();
    println!("READY {local_addr}");
    io::stdout().flush().unwrap();

    let (start_msg, rx) = wait_for_start_cmd();
    let targets: Vec<(usize, SocketAddr)> = start_msg
        .peers
        .into_iter()
        .filter(|(idx, _)| *idx != cfg.index)
        .collect();
    for &(idx, addr) in &targets {
        let _ = transport.connect_expected(addr, cobalt_id(idx));
    }

    let (u0, s0, _) = rusage_self_ms();
    let io0 = read_proc_io(std::process::id()).unwrap_or_default();
    let mut bytes_sent = 0u64;
    let mut equiv_batches_sent = 0u64;
    let mut sent_slots: BTreeSet<u64> = BTreeSet::new();
    let mut learned_previous: BTreeMap<u64, Digest> = BTreeMap::new();
    let mut last_redial = Instant::now();

    loop {
        if let Ok(cmd) = rx.try_recv() {
            if cmd.trim() == "STOP" {
                break;
            }
        }
        if let Ok(events) = transport.poll() {
            for ev in events {
                // Capture honest proposer's INIT to learn exact `previous` digest for this slot.
                let code_off = 4 + cobalt_chain().encode().len() + 40;
                if ev.frame.get(code_off) == Some(&1) {
                    if let Ok(msg) =
                        Message::decode(&ev.frame, Some(&cobalt_pub(0)), &check_cobalt_coin_key)
                    {
                        if let MessageBody::Init(a) = msg.body {
                            learned_previous.insert(a.slot, a.previous);
                        }
                    }
                }
            }
        }
        if last_redial.elapsed() >= Duration::from_secs(2) {
            last_redial = Instant::now();
            for &(idx, addr) in &targets {
                if transport.peer_id(addr).is_none() {
                    let _ = transport.connect_expected(addr, cobalt_id(idx));
                }
            }
        }
        let elapsed_ms = now_unix_ms().saturating_sub(start_msg.run_start_epoch_ms);
        for sched in &cfg.amends {
            if elapsed_ms >= sched.at_elapsed_ms + 500 && !sent_slots.contains(&sched.slot) {
                let prev = learned_previous
                    .get(&sched.slot)
                    .copied()
                    .unwrap_or(START_BLOCK_ID);
                // Side A (value = sched.value + 10_000) to validators 0, 1, 2;
                // Side B (value = sched.value + 20_000) to validators 3, 4!
                let side_a = setting_amendment(sched.slot, prev, sched.value + 10_000);
                let side_b = setting_amendment(sched.slot, prev, sched.value + 20_000);
                let da = side_a.digest().unwrap();
                let db = side_b.digest().unwrap();
                let frames_a = vec![
                    signed_cobalt_frame(cfg.index, sched.slot, MessageBody::Init(side_a)),
                    signed_cobalt_frame(
                        cfg.index,
                        sched.slot,
                        MessageBody::Echo {
                            proposer: cobalt_id(cfg.index),
                            amendment_digest: da,
                        },
                    ),
                    signed_cobalt_frame(
                        cfg.index,
                        sched.slot,
                        MessageBody::Ready {
                            proposer: cobalt_id(cfg.index),
                            amendment_digest: da,
                        },
                    ),
                ];
                let frames_b = vec![
                    signed_cobalt_frame(cfg.index, sched.slot, MessageBody::Init(side_b)),
                    signed_cobalt_frame(
                        cfg.index,
                        sched.slot,
                        MessageBody::Echo {
                            proposer: cobalt_id(cfg.index),
                            amendment_digest: db,
                        },
                    ),
                    signed_cobalt_frame(
                        cfg.index,
                        sched.slot,
                        MessageBody::Ready {
                            proposer: cobalt_id(cfg.index),
                            amendment_digest: db,
                        },
                    ),
                ];
                for &(idx, addr) in &targets {
                    if transport.peer_id(addr).is_some() {
                        let frames = if idx <= 2 { &frames_a } else { &frames_b };
                        for f in frames {
                            if transport.try_send(addr, f).is_ok() {
                                bytes_sent += (f.len() + 16) as u64;
                            }
                        }
                    }
                }
                sent_slots.insert(sched.slot);
                equiv_batches_sent += 1;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }

    let (u1, s1, max_rss_kb) = rusage_self_ms();
    let io1 = read_proc_io(std::process::id()).unwrap_or_default();
    let stats = WorkerStats {
        index: cfg.index,
        mode: "Equivocator".into(),
        cpu_user_ms: (u1 - u0).max(0.0),
        cpu_sys_ms: (s1 - s0).max(0.0),
        cpu_total_ms: ((u1 - u0) + (s1 - s0)).max(0.0),
        max_rss_kb,
        io_wchar: io1.wchar.saturating_sub(io0.wchar),
        io_rchar: io1.rchar.saturating_sub(io0.rchar),
        io_write_bytes: io1.write_bytes.saturating_sub(io0.write_bytes),
        cobalt_committed_wire_bytes: bytes_sent,
        equiv_batches_sent,
        ..Default::default()
    };
    println!("STATS {}", serde_json::to_string(&stats).unwrap());
    io::stdout().flush().unwrap();
}

fn run_flooder_worker(cfg: WorkerConfig) {
    let members: BTreeSet<ValidatorId> = (0..VALIDATORS).map(cobalt_id).collect();
    let mut transport = CobaltV2Transport::bind(
        "127.0.0.1:0".parse().unwrap(),
        TransportConfig::default(),
        cobalt_chain().encode(),
        cobalt_key(cfg.index),
        members,
    )
    .expect("bind flooder");
    let local_addr = transport.local_addr().unwrap();

    // Pre-sign 4 validly signed MAX_CHECK_BYTES (~3.67 MiB each) CHECK frames BEFORE
    // printing READY so the flooder blasts at full wire speed immediately on START.
    let first_t = ((cfg.start_x_ms / STEP) + 1) * STEP;
    let ring: Vec<Vec<u8>> = (0..4u64)
        .map(|k| build_max_check_frame(cfg.index, first_t + k * STEP, k as u8 + 1))
        .collect();
    let confirm_frame = signed_cobalt_frame(cfg.index, 0, MessageBody::GetKey(cobalt_id(0)));

    println!("READY {local_addr}");
    io::stdout().flush().unwrap();

    let (start_msg, rx) = wait_for_start_cmd();
    let targets: Vec<(usize, SocketAddr)> = start_msg
        .peers
        .into_iter()
        .filter(|(idx, _)| *idx != cfg.index)
        .collect();
    for &(idx, addr) in &targets {
        let _ = transport.connect_expected(addr, cobalt_id(idx));
    }

    let (u0, s0, _) = rusage_self_ms();
    let io0 = read_proc_io(std::process::id()).unwrap_or_default();
    let mut flood_frames_sent = 0u64;
    let mut flood_bytes_sent = 0u64;
    let mut flood_reconnects = 0u64;
    let mut cursor = 0usize;
    let mut was_connected: BTreeSet<SocketAddr> = BTreeSet::new();
    let mut confirmed: BTreeSet<SocketAddr> = BTreeSet::new();

    loop {
        if let Ok(cmd) = rx.try_recv() {
            if cmd.trim() == "STOP" {
                break;
            }
        }
        let _ = transport.poll();
        for &(idx, addr) in &targets {
            if transport.peer_id(addr).is_some() {
                was_connected.insert(addr);
                // Confirm the connection with a small valid GET-KEY first (passing COB-5's
                // 1 MiB confirmation limit) so the 3.67 MiB max CHECK frames reach full
                // AEAD decryption, ML-DSA-87 verification, and COB-20 connection-point metering.
                if !confirmed.contains(&addr) {
                    if transport.try_send(addr, &confirm_frame).is_ok() {
                        confirmed.insert(addr);
                    }
                    continue;
                }
                let frame = &ring[cursor % ring.len()];
                match transport.try_send(addr, frame) {
                    Ok(()) => {
                        flood_frames_sent += 1;
                        flood_bytes_sent += (frame.len() + 16) as u64;
                        cursor = cursor.wrapping_add(1);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => {}
                }
            } else {
                confirmed.remove(&addr);
                if was_connected.remove(&addr) {
                    flood_reconnects += 1;
                }
                let _ = transport.connect_expected(addr, cobalt_id(idx));
            }
        }
        thread::yield_now();
    }

    let (u1, s1, max_rss_kb) = rusage_self_ms();
    let io1 = read_proc_io(std::process::id()).unwrap_or_default();
    let stats = WorkerStats {
        index: cfg.index,
        mode: "MaxMessageFlooder".into(),
        cpu_user_ms: (u1 - u0).max(0.0),
        cpu_sys_ms: (s1 - s0).max(0.0),
        cpu_total_ms: ((u1 - u0) + (s1 - s0)).max(0.0),
        max_rss_kb,
        io_wchar: io1.wchar.saturating_sub(io0.wchar),
        io_rchar: io1.rchar.saturating_sub(io0.rchar),
        io_write_bytes: io1.write_bytes.saturating_sub(io0.write_bytes),
        cobalt_committed_wire_bytes: flood_bytes_sent,
        flood_frames_sent,
        flood_bytes_sent,
        flood_reconnects,
        ..Default::default()
    };
    println!("STATS {}", serde_json::to_string(&stats).unwrap());
    io::stdout().flush().unwrap();
}

// ---------------------------------------------------------------------------
// 6-Validator L1 Chain + Cobalt Process Manager
// ---------------------------------------------------------------------------

struct ManagedChild {
    child: Child,
    stderr: PathBuf,
}

struct CobaltChild {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    addr: SocketAddr,
}

impl CobaltChild {
    fn spawn(cfg: &WorkerConfig, root: &Path) -> Self {
        let cfg_path = root.join(format!(
            "worker-cfg-{}-{}.json",
            cfg.index,
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&cfg_path, serde_json::to_vec(cfg).unwrap()).unwrap();
        let stderr_path = root.join(format!(
            "logs/cobalt-{}-{}.stderr",
            cfg.index,
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("cobalt_load_worker")
            .arg("--nocapture")
            .env(WORKER_ENV, &cfg_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(&stderr_path).unwrap())
            .spawn()
            .expect("spawn cobalt worker");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        let addr = loop {
            line.clear();
            let n = stdout.read_line(&mut line).expect("read READY");
            assert!(
                n > 0,
                "cobalt worker {} exited before READY; stderr:\n{}",
                cfg.index,
                fs::read_to_string(&stderr_path).unwrap_or_default()
            );
            if let Some(rest) = line.trim().strip_prefix("READY ") {
                break rest.parse::<SocketAddr>().expect("parse addr");
            }
        };
        Self {
            child,
            stdin,
            stdout,
            addr,
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn send_start(&mut self, msg: &WorkerStartMsg) {
        writeln!(self.stdin, "START {}", serde_json::to_string(msg).unwrap()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn stop_and_collect(mut self) -> WorkerStats {
        let _ = writeln!(self.stdin, "STOP");
        let _ = self.stdin.flush();
        let mut line = String::new();
        let stats = loop {
            line.clear();
            let n = self.stdout.read_line(&mut line).unwrap_or(0);
            if n == 0 {
                break WorkerStats::default();
            }
            if let Some(rest) = line.trim().strip_prefix("STATS ") {
                break serde_json::from_str::<WorkerStats>(rest).unwrap_or_default();
            }
        };
        let _ = self.child.wait();
        stats
    }

    fn kill_hard(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_cli_json(args: &[&str]) -> Value {
    let out = Command::new(node_bin())
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run postfiat-node {args:?}: {e}"));
    assert!(
        out.status.success(),
        "postfiat-node {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("parse cli json")
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct LoadCluster {
    root: PathBuf,
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    validators: Vec<String>,
    topology: PathBuf,
    _p2p_ports: Vec<u16>,
    rpc_ports: Vec<u16>,
    faucet: DevKeyFile,
    nodes: BTreeMap<usize, ManagedChild>,
    rpcs: BTreeMap<usize, ManagedChild>,
}

impl Drop for LoadCluster {
    fn drop(&mut self) {
        for map in [&mut self.nodes, &mut self.rpcs] {
            for (_, mut p) in std::mem::take(map) {
                let _ = p.child.kill();
                let _ = p.child.wait();
            }
        }
        if std::env::var_os("POSTFIAT_KEEP_LOAD_BENCH").is_none() && !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

impl LoadCluster {
    fn create(tag: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = signer_safe_temp_dir().join(format!(
            "pf-cobload-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::create_dir_all(root.join("cobalt-blocks")).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();

        let seed = root.join("seed");
        let faucet_key_path = root.join("faucet_key.json");
        let chain_id = format!("postfiat-cobload-{tag}");
        let init = run_cli_json(&[
            "init-consensus-v2",
            "--data-dir",
            &path(&seed),
            "--chain-id",
            &chain_id,
            "--node-id",
            "validator-0",
            "--validators",
            &VALIDATORS.to_string(),
            "--activation-height",
            "1",
            "--storage-activation-height",
            "1",
            "--faucet-key-output",
            &path(&faucet_key_path),
        ]);
        let genesis_hash = init["genesis_hash"].as_str().unwrap().to_string();
        let faucet = faucet_key_from_file(&faucet_key_path).unwrap();
        let genesis = NodeStore::new(&seed).read_genesis().unwrap();
        let protocol_version = genesis.protocol_version;

        let keys_json: Value =
            serde_json::from_slice(&fs::read(seed.join(VALIDATOR_KEYS_FILE)).unwrap()).unwrap();
        let validators: Vec<String> = (0..VALIDATORS).map(|i| format!("validator-{i}")).collect();
        for v in &validators {
            let data_dir = root.join(v);
            copy_dir_recursive(&seed, &data_dir);
            let record = keys_json["validators"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["node_id"] == v.as_str())
                .unwrap()
                .clone();
            let key_file = data_dir.join(VALIDATOR_KEYS_FILE);
            fs::write(
                &key_file,
                serde_json::to_vec_pretty(&json!({ "validators": [record] })).unwrap(),
            )
            .unwrap();
            fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600)).unwrap();
            let store = NodeStore::new(&data_dir);
            let mut st = store.read_node_state().unwrap();
            st.node_id = v.clone();
            store.write_node_state(&st).unwrap();
            for sub in ["readiness", "finality-artifacts", "vote-dir"] {
                fs::create_dir_all(data_dir.join(sub)).unwrap();
            }
        }
        fs::remove_dir_all(&seed).unwrap();

        let base_port = free_base_port(VALIDATORS as u32);
        let topology = root.join("topology.json");
        let topo = run_cli_json(&[
            "topology-consensus-v2",
            "--chain-id",
            &chain_id,
            "--validators",
            &VALIDATORS.to_string(),
            "--base-port",
            &base_port.to_string(),
            "--activation-height",
            "1",
            "--storage-activation-height",
            "1",
            "--output",
            &path(&topology),
        ]);
        let peers = topo["peers"].as_array().unwrap();
        let mut p2p_ports = Vec::with_capacity(VALIDATORS);
        let mut rpc_ports = Vec::with_capacity(VALIDATORS);
        for v in &validators {
            let p = peers.iter().find(|p| p["node_id"] == v.as_str()).unwrap();
            p2p_ports.push(p["p2p_port"].as_u64().unwrap() as u16);
            rpc_ports.push(p["rpc_port"].as_u64().unwrap() as u16);
        }

        Self {
            root,
            chain_id,
            genesis_hash,
            protocol_version,
            validators,
            topology,
            _p2p_ports: p2p_ports,
            rpc_ports,
            faucet,
            nodes: BTreeMap::new(),
            rpcs: BTreeMap::new(),
        }
    }

    fn data_dir(&self, i: usize) -> PathBuf {
        self.root.join(&self.validators[i])
    }

    fn start_validator(&mut self, i: usize) {
        let data_dir = self.data_dir(i);
        let ready = data_dir.join("readiness/transport-validator.ready.json");
        let _ = fs::remove_file(&ready);
        let stderr = self.root.join(format!(
            "logs/node-{i}-{}.stderr",
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let args = [
            "transport-validator-node".to_string(),
            "--unsafe-devnet-file-signer".to_string(),
            "--key-file".to_string(),
            path(&data_dir.join(VALIDATOR_KEYS_FILE)),
            "--data-dir".to_string(),
            path(&data_dir),
            "--topology".to_string(),
            path(&self.topology),
            "--vote-dir".to_string(),
            path(&data_dir.join("vote-dir")),
            "--bind-host".to_string(),
            "127.0.0.1".to_string(),
            "--max-connections".to_string(),
            "10000".to_string(),
            "--view-timeout-ms".to_string(),
            "15000".to_string(),
            "--max-view-timeout-ms".to_string(),
            "60000".to_string(),
            "--round-timeout-ms".to_string(),
            "10000".to_string(),
            "--send-retries".to_string(),
            "2".to_string(),
            "--poll-ms".to_string(),
            "40".to_string(),
            "--heartbeat-ms".to_string(),
            "15000".to_string(),
            "--max-block-transactions".to_string(),
            "1024".to_string(),
            "--event-log".to_string(),
            path(&self.root.join(format!("logs/transport-{i}.ndjson"))),
        ];
        let child = Command::new(node_bin())
            .args(&args)
            .env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
            .env("POSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER", "1")
            .env(
                "POSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER",
                "1",
            )
            .env("POSTFIAT_VALIDATOR_LOOP_QUIET", "1")
            .env("POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", path(&ready))
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).unwrap())
            .spawn()
            .expect("spawn transport-validator-node");
        self.nodes.insert(i, ManagedChild { child, stderr });
    }

    fn start_rpc(&mut self, i: usize) {
        let data_dir = self.data_dir(i);
        let ready = data_dir.join("readiness/rpc.ready.json");
        let _ = fs::remove_file(&ready);
        let key = path(&data_dir.join(VALIDATOR_KEYS_FILE));
        let stderr = self.root.join(format!(
            "logs/rpc-{i}-{}.stderr",
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let args = [
            "rpc-serve".to_string(),
            "--data-dir".to_string(),
            path(&data_dir),
            "--spool-dir".to_string(),
            path(&data_dir.join("runtime/rpc-spool")),
            "--ready-file".to_string(),
            path(&ready),
            "--bind-host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            self.rpc_ports[i].to_string(),
            "--finality-topology".to_string(),
            path(&self.topology),
            "--finality-key-file".to_string(),
            key.clone(),
            "--finality-proposal-key-file".to_string(),
            key,
            "--finality-artifact-root".to_string(),
            path(&data_dir.join("finality-artifacts")),
            "--allow-mempool-submit-finality".to_string(),
            "--allow-mempool-submit".to_string(),
            "--max-requests".to_string(),
            "200000".to_string(),
            "--max-mempool-submit-per-peer".to_string(),
            "100000".to_string(),
            "--max-mempool-submit-total".to_string(),
            "100000".to_string(),
            "--timeout-ms".to_string(),
            "60000".to_string(),
            "--child-timeout-ms".to_string(),
            "60000".to_string(),
            "--keep-alive".to_string(),
        ];
        let child = Command::new(node_bin())
            .args(&args)
            .env("POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS", "90000")
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).unwrap())
            .spawn()
            .expect("spawn rpc-serve");
        self.rpcs.insert(i, ManagedChild { child, stderr });
    }

    fn wait_ready(&mut self, indices: &[usize]) {
        let dl = Instant::now() + WAIT_TIMEOUT;
        loop {
            let mut ok = true;
            for &i in indices {
                if let Some(p) = self.nodes.get_mut(&i) {
                    if let Some(st) = p.child.try_wait().unwrap() {
                        panic!(
                            "node-{i} exited ({st}):\n{}",
                            fs::read_to_string(&p.stderr).unwrap_or_default()
                        );
                    }
                }
                if let Some(p) = self.rpcs.get_mut(&i) {
                    if let Some(st) = p.child.try_wait().unwrap() {
                        panic!(
                            "rpc-{i} exited ({st}):\n{}",
                            fs::read_to_string(&p.stderr).unwrap_or_default()
                        );
                    }
                }
                let t_ready = self
                    .data_dir(i)
                    .join("readiness/transport-validator.ready.json")
                    .is_file();
                let r_ready = self.data_dir(i).join("readiness/rpc.ready.json").is_file();
                if !(t_ready && r_ready) {
                    ok = false;
                }
            }
            if ok {
                return;
            }
            assert!(Instant::now() < dl, "validators {indices:?} not ready");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn start_all(&mut self) {
        for i in 0..VALIDATORS {
            self.start_validator(i);
            self.start_rpc(i);
        }
        let all: Vec<usize> = (0..VALIDATORS).collect();
        self.wait_ready(&all);
    }

    fn kill_validator(&mut self, i: usize) {
        if let Some(mut p) = self.rpcs.remove(&i) {
            let _ = p.child.kill();
            let _ = p.child.wait();
        }
        if let Some(mut p) = self.nodes.remove(&i) {
            let _ = p.child.kill();
            let _ = p.child.wait();
        }
    }

    fn tip_height(&self, i: usize) -> u64 {
        NodeStore::new(self.data_dir(i))
            .read_chain_tip()
            .map(|t| t.height)
            .unwrap_or(0)
    }

    fn wait_all_at_least(&self, indices: &[usize], height: u64, timeout: Duration) {
        let dl = Instant::now() + timeout;
        loop {
            if indices.iter().all(|&i| self.tip_height(i) >= height) {
                return;
            }
            assert!(
                Instant::now() < dl,
                "validators {indices:?} did not reach height {height}: {:?}",
                indices
                    .iter()
                    .map(|&i| (i, self.tip_height(i)))
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn validator_pids(&self, i: usize) -> Vec<u32> {
        let mut pids = Vec::new();
        if let Some(p) = self.nodes.get(&i) {
            pids.push(p.child.id());
        }
        if let Some(p) = self.rpcs.get(&i) {
            pids.push(p.child.id());
        }
        pids
    }
}

// ---------------------------------------------------------------------------
// Payment account & signing helpers
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SenderAccount {
    address: String,
    public_key_hex: String,
    private_key: Vec<u8>,
    next_sequence: u64,
}

fn new_sender() -> SenderAccount {
    let kp = ml_dsa_65_keygen().expect("ml_dsa_65_keygen");
    SenderAccount {
        address: address_from_public_key(&kp.public_key),
        public_key_hex: bytes_to_hex(&kp.public_key),
        private_key: kp.private_key.to_vec(),
        next_sequence: 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn sign_transfer(
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
    sender: &SenderAccount,
    to: &str,
    amount: u64,
    fee: u64,
    sequence: u64,
) -> SignedTransfer {
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: chain_id.to_string(),
        genesis_hash: genesis_hash.to_string(),
        protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: sender.address.clone(),
        to: to.to_string(),
        amount,
        fee,
        sequence,
        orchard_deposit_binding: None,
    };
    let sig = ml_dsa_65_sign(&sender.private_key, &unsigned.signing_bytes()).expect("sign");
    SignedTransfer {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: sender.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&sig),
    }
}

fn try_rpc_call(port: u16, request: &RpcRequest) -> Result<postfiat_rpc_sdk::RpcResponse, String> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("connect {port}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(90)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let mut line = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| format!("write {port}: {e}"))?;
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .map_err(|e| format!("read {port}: {e}"))?;
    serde_json::from_str(&response).map_err(|e| format!("parse {port}: {e} ({response})"))
}

fn fund_senders(cluster: &LoadCluster, count: usize) -> (Vec<SenderAccount>, u64) {
    let senders: Vec<SenderAccount> = (0..count).map(|_| new_sender()).collect();
    let quote_resp = rpc_call_raw(
        cluster.rpc_ports[0],
        &transfer_fee_quote_request(
            "fund-quote",
            cluster.faucet.address.clone(),
            senders[0].address.clone(),
            1_000_000,
            None,
        ),
    );
    assert!(quote_resp.ok, "quote failed: {:?}", quote_resp.error);
    let quote = decode_transfer_fee_quote_summary(&quote_resp).expect("quote summary");
    let min_fee = quote.minimum_fee;
    let faucet_acct = SenderAccount {
        address: cluster.faucet.address.clone(),
        public_key_hex: cluster.faucet.public_key_hex.clone(),
        private_key: hex_to_bytes(&cluster.faucet.private_key_hex).unwrap(),
        next_sequence: quote.sequence,
    };

    // Fund in small batches of 10, waiting for the last tx of each batch to finalize
    // (retrying transient stale-pending / storage_writer_busy errors).
    let mut seq = faucet_acct.next_sequence;
    let batch_size = 10usize;
    for chunk in senders.chunks(batch_size) {
        for (offset, s) in chunk.iter().enumerate() {
            let signed = sign_transfer(
                &cluster.chain_id,
                &cluster.genesis_hash,
                cluster.protocol_version,
                &faucet_acct,
                &s.address,
                1_000_000,
                min_fee,
                seq,
            );
            let is_batch_end = offset + 1 == chunk.len();
            let method = if is_batch_end {
                "mempool_submit_signed_transfer_finality"
            } else {
                "mempool_submit_signed_transfer"
            };
            let payload = serde_json::to_string(&signed).unwrap();
            let mut ok = false;
            for attempt in 0..40 {
                let req = RpcRequest::new(
                    format!("fund-{seq}-{attempt}"),
                    method,
                    json!({ "signed_transfer_json": payload }),
                );
                match try_rpc_call(cluster.rpc_ports[0], &req) {
                    Ok(resp) if resp.ok => {
                        ok = true;
                        break;
                    }
                    Ok(resp) => {
                        let msg = format!("{:?}", resp.error);
                        if msg.contains("stale pending")
                            || msg.contains("storage_writer_busy")
                            || msg.contains("busy")
                        {
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                        panic!("funding tx seq={seq} failed: {msg}");
                    }
                    Err(e) => {
                        if attempt < 39 {
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                        panic!("funding tx seq={seq} transport error: {e}");
                    }
                }
            }
            assert!(ok, "funding tx seq={seq} did not succeed after retries");
            seq += 1;
        }
    }
    let tip = cluster.tip_height(0);
    assert!(tip >= 1, "funding did not finalize");
    let all: Vec<usize> = (0..VALIDATORS).collect();
    cluster.wait_all_at_least(&all, tip, WAIT_TIMEOUT);
    (senders, min_fee)
}

// ---------------------------------------------------------------------------
// Scenario definition & reporting structs
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CobaltMode {
    Off,
    OnQuiet,
    OnAmendPerMin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaultMode {
    None,
    DownAndBack,
    Equivocator,
    Silent,
    MaxMessageFlood,
}

#[derive(Clone, Debug)]
struct Scenario {
    name: String,
    rate_tps: u64,
    duration_secs: u64,
    cobalt_mode: CobaltMode,
    store_kind: FullStoreKind,
    fault: FaultMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LatencyStats {
    count: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    mean_ms: f64,
    max_ms: f64,
}

fn summarize_ms(samples: &[f64]) -> LatencyStats {
    if samples.is_empty() {
        return LatencyStats {
            count: 0,
            min_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            mean_ms: 0.0,
            max_ms: 0.0,
        };
    }
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    let pct = |p: usize| -> f64 {
        let idx = ((s.len() * p).div_ceil(100))
            .saturating_sub(1)
            .min(s.len() - 1);
        s[idx]
    };
    let mean = s.iter().sum::<f64>() / s.len() as f64;
    LatencyStats {
        count: s.len(),
        min_ms: s[0],
        p50_ms: pct(50),
        p95_ms: pct(95),
        p99_ms: pct(99),
        mean_ms: mean,
        max_ms: *s.last().unwrap(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ValidatorMetrics {
    validator: String,
    chain_cpu_ms: f64,
    cobalt_cpu_ms: f64,
    total_cpu_ms: f64,
    chain_io_wchar: u64,
    chain_io_write_bytes: u64,
    cobalt_io_wchar: u64,
    cobalt_io_write_bytes: u64,
    cobalt_committed_wire_bytes: u64,
    tcp_bytes_sent_chain: u64,
    tcp_bytes_sent_cobalt: u64,
    tcp_bytes_sent_total: u64,
    rss_kb_total: u64,
    cobalt_blocks_committed: u64,
    cobalt_amendments_listed: u64,
    cobalt_ratified_slots: usize,
    cobalt_pruned_slots: usize,
    cobalt_stored_frames: usize,
    cobalt_snapshot_bytes: u64,
    cobalt_charge_drops: u64,
    cobalt_bad_signatures: u64,
    cobalt_malformed: u64,
    cobalt_duplicates: u64,
    flood_frames_sent: u64,
    flood_bytes_sent: u64,
    flood_reconnects: u64,
    equiv_batches_sent: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ScenarioReport {
    scenario: String,
    commit: String,
    start_content_digest: String,
    start_block_id: String,
    machine: String,
    distance: String,
    loadavg_before: String,
    loadavg_after: String,
    rate_tps: u64,
    duration_secs: u64,
    actual_duration_ms: u64,
    cobalt_mode: String,
    store_kind: String,
    fault_mode: String,
    prepop_snapshot_bytes: u64,
    prepop_stored_frames: usize,
    prepop_pruned_slots: usize,
    offered: u64,
    accepted: u64,
    refused: u64,
    finalized: u64,
    achieved_final_tps: f64,
    blocks_produced: u64,
    block_interval: LatencyStats,
    payment_finality: LatencyStats,
    validators: Vec<ValidatorMetrics>,
    down_and_back_caught_up_l1: Option<bool>,
    down_and_back_caught_up_cobalt: Option<bool>,
}

fn git_head_sha() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn machine_summary() -> String {
    let host = fs::read_to_string("/etc/hostname")
        .unwrap_or_default()
        .trim()
        .to_string();
    let cores = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!("{host} ({cores} vCPU, Linux loopback 127.0.0.1)")
}

/// Read consecutive block commit timestamps across all validators' `validator-loop/events.jsonl`
/// merged with client-observed finality timestamps.
fn collect_block_intervals(
    cluster: &LoadCluster,
    start_height: u64,
    end_height: u64,
    client_times: &BTreeMap<u64, u64>,
) -> Vec<f64> {
    let mut times_by_height: BTreeMap<u64, u64> = BTreeMap::new();
    for (&h, &ts) in client_times {
        if h > start_height && h <= end_height {
            times_by_height.insert(h, ts);
        }
    }
    for i in 0..VALIDATORS {
        let events_path = cluster.data_dir(i).join("validator-loop/events.jsonl");
        if let Ok(text) = fs::read_to_string(&events_path) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    if let (Some(h), Some(ts)) = (v["height"].as_u64(), v["unix_ms"].as_u64()) {
                        let ev = v["event"].as_str().unwrap_or("");
                        if h > start_height
                            && h <= end_height
                            && matches!(
                                ev,
                                "block_committed"
                                    | "proposal_committed"
                                    | "receipt_confirmed"
                                    | "tip_advanced"
                                    | "proposal_sent"
                            )
                        {
                            times_by_height
                                .entry(h)
                                .and_modify(|cur| *cur = (*cur).min(ts))
                                .or_insert(ts);
                        }
                    }
                }
            }
        }
    }
    let ordered: Vec<(u64, u64)> = times_by_height.into_iter().collect();
    ordered
        .windows(2)
        .filter(|w| w[1].0 == w[0].0 + 1)
        .map(|w| w[1].1.saturating_sub(w[0].1) as f64)
        .collect()
}

fn run_scenario(sc: &Scenario) -> ScenarioReport {
    eprintln!(
        "\n==================== SCENARIO: {} ({} tx/s, {}s, {:?}, {:?}, {:?}) ====================",
        sc.name, sc.rate_tps, sc.duration_secs, sc.cobalt_mode, sc.store_kind, sc.fault
    );
    let bcfg = fixed_block_node_config();
    let start_content_bytes = bcfg.start.content.encode().expect("encode StartContent");
    let start_content_digest = bytes_to_hex(&bcfg.start.content.digest().0);
    let start_block_id = bytes_to_hex(&bcfg.start.id.0);

    let mut cluster = LoadCluster::create(&sc.name);
    cluster.start_all();

    // 1. Pre-fund 120 distinct sender accounts BEFORE measurement starts.
    let (senders, min_fee) = fund_senders(&cluster, 120);
    let start_l1_height = cluster.tip_height(0);
    eprintln!(
        "[{}] pre-funded {} senders; chain settled at tip height {} (min_fee={})",
        sc.name,
        senders.len(),
        start_l1_height,
        min_fee
    );

    // 2. Pre-populate Cobalt stores if requested.
    let prepop = if sc.cobalt_mode != CobaltMode::Off {
        let p = prepopulate_cobalt_stores(&cluster.root, &bcfg, sc.store_kind);
        eprintln!(
            "[{}] prepop {:?}: next_slot={}, snap={} B, stored_frames={}, pruned={}, {} ms",
            sc.name,
            sc.store_kind,
            p.next_slot,
            p.snapshot_bytes_v0,
            p.stored_frames_v0,
            p.pruned_slots_v0,
            p.setup_ms
        );
        p
    } else {
        PrepopSummary {
            start_x_ms: START_X_MS,
            next_slot: 1,
            snapshot_bytes_v0: 0,
            stored_frames_v0: 0,
            pruned_slots_v0: 0,
            setup_ms: 0,
        }
    };

    // Build amendment schedule (1 amendment every 60 seconds: t=15s, t=75s, t=135s...).
    // With W=15s, proposed at t=15s -> timestamped at t=30s -> listed on block at t=45s;
    // proposed at t=75s -> timestamped at t=90s -> listed on block at t=105s (exact 60s spacing!).
    let mut amends = Vec::new();
    if sc.cobalt_mode == CobaltMode::OnAmendPerMin {
        let mut slot = prepop.next_slot;
        let mut at_ms = 15_000u64;
        while at_ms + 30_000 <= sc.duration_secs * 1000 {
            amends.push(ScheduledAmendment {
                at_elapsed_ms: at_ms,
                slot,
                value: slot,
            });
            slot += 1;
            at_ms += 60_000;
        }
        eprintln!(
            "[{}] scheduled {} amendment(s) (1/min): {:?}",
            sc.name,
            amends.len(),
            amends
        );
    }

    // 3. Spawn 6 separate Cobalt worker OS processes (when Cobalt ON).
    let mut cobalt_children: BTreeMap<usize, CobaltChild> = BTreeMap::new();
    let resume_existing = sc.store_kind != FullStoreKind::Fresh;
    let unpruned_only = matches!(sc.store_kind, FullStoreKind::UnprunedSlots(_));
    let mut worker_cfgs: Vec<WorkerConfig> = Vec::new();

    if sc.cobalt_mode != CobaltMode::Off {
        for i in 0..VALIDATORS {
            let mode = if i == VALIDATORS - 1 {
                match sc.fault {
                    FaultMode::Silent => CobaltWorkerMode::Silent,
                    FaultMode::Equivocator => CobaltWorkerMode::Equivocator,
                    FaultMode::MaxMessageFlood => CobaltWorkerMode::MaxMessageFlooder,
                    FaultMode::None | FaultMode::DownAndBack => CobaltWorkerMode::Honest,
                }
            } else {
                CobaltWorkerMode::Honest
            };
            let wcfg = WorkerConfig {
                index: i,
                cobalt_dir: cluster.root.join(format!("cobalt-{i}")),
                node_data_dir: cluster.data_dir(i),
                blocks_ipc_dir: cluster.root.join("cobalt-blocks"),
                mode,
                resume: resume_existing,
                start_content_bytes: start_content_bytes.clone(),
                start_x_ms: prepop.start_x_ms,
                start_l1_height,
                prepop_blocks: prepop.pruned_slots_v0 as u64,
                unpruned_only,
                amends: amends.clone(),
                flood_frame_bytes: 0,
            };
            let child = CobaltChild::spawn(&wcfg, &cluster.root);
            worker_cfgs.push(wcfg);
            cobalt_children.insert(i, child);
        }
        let peer_addrs: Vec<(usize, SocketAddr)> =
            cobalt_children.iter().map(|(&i, c)| (i, c.addr)).collect();
        let run_start_epoch_ms = now_unix_ms();
        let start_msg = WorkerStartMsg {
            peers: peer_addrs.clone(),
            run_start_epoch_ms,
        };
        for c in cobalt_children.values_mut() {
            c.send_start(&start_msg);
        }
        // Let TCP handshakes settle briefly (1.5s) before starting load.
        thread::sleep(Duration::from_millis(1500));
    }

    // 4. Snapshot baseline host load, per-validator CPU, I/O, and TCP bytes sent.
    let loadavg_before = read_loadavg();
    let tcp_before = sample_tcp_bytes_sent_by_pid();
    let mut chain_stat_before: BTreeMap<usize, Vec<(u32, ProcStatSample, ProcIoSample)>> =
        BTreeMap::new();
    for i in 0..VALIDATORS {
        let mut v = Vec::new();
        for pid in cluster.validator_pids(i) {
            v.push((
                pid,
                read_proc_stat(pid).unwrap_or_default(),
                read_proc_io(pid).unwrap_or_default(),
            ));
        }
        chain_stat_before.insert(i, v);
    }
    let mut cobalt_tcp_before: BTreeMap<usize, u64> = BTreeMap::new();
    for (&i, c) in &cobalt_children {
        cobalt_tcp_before.insert(i, tcp_before.get(&c.pid()).copied().unwrap_or(0));
    }

    // 5. Launch open-loop ordinary payment load generator.
    let sender_pool = Arc::new(Mutex::new(VecDeque::from(senders)));
    let offered = Arc::new(AtomicU64::new(0));
    let accepted = Arc::new(AtomicU64::new(0));
    let refused = Arc::new(AtomicU64::new(0));
    let finalized = Arc::new(AtomicU64::new(0));
    let latencies: Arc<Mutex<Vec<f64>>> = Arc::new(Mutex::new(Vec::new()));
    let block_commit_times: Arc<Mutex<BTreeMap<u64, u64>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let stop_flag = Arc::new(AtomicBool::new(false));

    // For fault runs, route client RPCs across the 5 honest online validators (0..5)
    // so we measure consensus liveness/latency cleanly without client connection-refused errors
    // when validator-5 is intentionally killed or faulted.
    let rpc_target_count = if sc.fault == FaultMode::None {
        VALIDATORS
    } else {
        VALIDATORS - 1
    };
    let target_rpc_ports: Vec<u16> = cluster.rpc_ports[..rpc_target_count].to_vec();
    let faucet_addr = cluster.faucet.address.clone();
    let chain_id = cluster.chain_id.clone();
    let genesis_hash = cluster.genesis_hash.clone();
    let protocol_version = cluster.protocol_version;

    let (job_tx, job_rx) = mpsc::channel::<(u64, usize)>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    let worker_threads = 32usize;
    let mut handles = Vec::with_capacity(worker_threads);
    for _ in 0..worker_threads {
        let rx = Arc::clone(&job_rx);
        let pool = Arc::clone(&sender_pool);
        let offered = Arc::clone(&offered);
        let accepted = Arc::clone(&accepted);
        let refused = Arc::clone(&refused);
        let finalized = Arc::clone(&finalized);
        let latencies = Arc::clone(&latencies);
        let block_times = Arc::clone(&block_commit_times);
        let ports = target_rpc_ports.clone();
        let faucet_addr = faucet_addr.clone();
        let chain_id = chain_id.clone();
        let genesis_hash = genesis_hash.clone();

        handles.push(thread::spawn(move || loop {
            let job = {
                let g = rx.lock().unwrap();
                g.recv()
            };
            let Ok((tx_seq, target_idx)) = job else {
                break;
            };
            // Pop a free funded sender (waiting briefly if all 120 are in flight).
            let mut sender = loop {
                if let Some(s) = pool.lock().unwrap().pop_front() {
                    break s;
                }
                thread::sleep(Duration::from_millis(5));
            };
            let seq = sender.next_sequence;
            let signed = sign_transfer(
                &chain_id,
                &genesis_hash,
                protocol_version,
                &sender,
                &faucet_addr,
                1,
                min_fee,
                seq,
            );
            let req = RpcRequest::new(
                format!("load-{tx_seq}"),
                "mempool_submit_signed_transfer_finality",
                json!({ "signed_transfer_json": serde_json::to_string(&signed).unwrap() }),
            );
            let port = ports[target_idx % ports.len()];
            offered.fetch_add(1, Ordering::Relaxed);
            let submit_t = Instant::now();
            let resp_res = try_rpc_call(port, &req);
            let elapsed_ms = submit_t.elapsed().as_secs_f64() * 1000.0;
            let done_epoch_ms = now_unix_ms();

            match resp_res {
                Ok(resp) if resp.ok => {
                    if let Some(res) = resp.result {
                        let confirmed = res["finality"]["confirmed"].as_bool().unwrap_or(false);
                        let acc = res["finality"]["receipt"]["accepted"]
                            .as_bool()
                            .unwrap_or(false);
                        if confirmed && acc {
                            accepted.fetch_add(1, Ordering::Relaxed);
                            finalized.fetch_add(1, Ordering::Relaxed);
                            sender.next_sequence += 1;
                            latencies.lock().unwrap().push(elapsed_ms);
                            if let Some(h) = res["finality"]["block"]["header"]["height"].as_u64() {
                                block_times
                                    .lock()
                                    .unwrap()
                                    .entry(h)
                                    .and_modify(|t| *t = (*t).min(done_epoch_ms))
                                    .or_insert(done_epoch_ms);
                            }
                        } else {
                            refused.fetch_add(1, Ordering::Relaxed);
                        }
                    } else {
                        refused.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Ok(resp) => {
                    let n = refused.fetch_add(1, Ordering::Relaxed);
                    if n < 5 {
                        eprintln!(
                            "[rpc-refused #{n}] port={port} tx={tx_seq}: {:?}",
                            resp.error
                        );
                    }
                }
                Err(e) => {
                    let n = refused.fetch_add(1, Ordering::Relaxed);
                    if n < 5 {
                        eprintln!("[rpc-err #{n}] port={port} tx={tx_seq}: {e}");
                    }
                }
            }
            pool.lock().unwrap().push_back(sender);
        }));
    }

    // Open-loop pacer + Fault #1 (validator-5 down at t=30s, back at t=75s) orchestrator.
    let run_start = Instant::now();
    let total_dur = Duration::from_secs(sc.duration_secs);
    let interval_us = 1_000_000u64 / sc.rate_tps.max(1);
    let mut tx_idx = 0u64;
    let mut killed_v5 = false;
    let mut restarted_v5 = false;
    let mut v5_pre_kill_chain_cpu_ms = 0.0f64;
    let mut v5_pre_kill_chain_wchar = 0u64;
    let mut v5_pre_kill_chain_wbytes = 0u64;
    let mut v5_pre_kill_tcp_chain = 0u64;
    let mut v5_pre_kill_cobalt_cpu_ms = 0.0f64;
    let mut v5_pre_kill_cobalt_tcp = 0u64;

    while run_start.elapsed() < total_dur {
        let elapsed = run_start.elapsed();
        // Handle Fault #1: kill validator-5 (chain + cobalt) at t=30s, restart at t=75s.
        if sc.fault == FaultMode::DownAndBack {
            if !killed_v5 && elapsed >= Duration::from_secs(30) {
                killed_v5 = true;
                eprintln!(
                    "[{}] FAULT DownAndBack: killing validator-5 (L1 + Cobalt) at t={:.1}s",
                    sc.name,
                    elapsed.as_secs_f64()
                );
                let tcp_snap = sample_tcp_bytes_sent_by_pid();
                let tck = clk_tck();
                if let Some(before) = chain_stat_before.get(&(VALIDATORS - 1)) {
                    for &(pid, s0, io0) in before {
                        if let Some(s1) = read_proc_stat(pid) {
                            v5_pre_kill_chain_cpu_ms +=
                                ((s1.utime_ticks.saturating_sub(s0.utime_ticks)
                                    + s1.stime_ticks.saturating_sub(s0.stime_ticks))
                                    as f64
                                    / tck)
                                    * 1000.0;
                        }
                        if let Some(io1) = read_proc_io(pid) {
                            v5_pre_kill_chain_wchar += io1.wchar.saturating_sub(io0.wchar);
                            v5_pre_kill_chain_wbytes +=
                                io1.write_bytes.saturating_sub(io0.write_bytes);
                        }
                        v5_pre_kill_tcp_chain += tcp_snap
                            .get(&pid)
                            .copied()
                            .unwrap_or(0)
                            .saturating_sub(tcp_before.get(&pid).copied().unwrap_or(0));
                    }
                }
                if let Some(c) = cobalt_children.remove(&(VALIDATORS - 1)) {
                    if let Some(s1) = read_proc_stat(c.pid()) {
                        v5_pre_kill_cobalt_cpu_ms +=
                            ((s1.utime_ticks + s1.stime_ticks) as f64 / tck) * 1000.0;
                    }
                    v5_pre_kill_cobalt_tcp +=
                        tcp_snap.get(&c.pid()).copied().unwrap_or(0).saturating_sub(
                            cobalt_tcp_before
                                .get(&(VALIDATORS - 1))
                                .copied()
                                .unwrap_or(0),
                        );
                    c.kill_hard();
                }
                cluster.kill_validator(VALIDATORS - 1);
            }
            if killed_v5 && !restarted_v5 && elapsed >= Duration::from_secs(75) {
                restarted_v5 = true;
                eprintln!(
                    "[{}] FAULT DownAndBack: restarting validator-5 from disk at t={:.1}s",
                    sc.name,
                    elapsed.as_secs_f64()
                );
                cluster.start_validator(VALIDATORS - 1);
                cluster.start_rpc(VALIDATORS - 1);
                cluster.wait_ready(&[VALIDATORS - 1]);
                let mut v = Vec::new();
                for pid in cluster.validator_pids(VALIDATORS - 1) {
                    v.push((
                        pid,
                        read_proc_stat(pid).unwrap_or_default(),
                        read_proc_io(pid).unwrap_or_default(),
                    ));
                }
                chain_stat_before.insert(VALIDATORS - 1, v);
                if sc.cobalt_mode != CobaltMode::Off {
                    let mut wcfg = worker_cfgs[VALIDATORS - 1].clone();
                    wcfg.resume = true;
                    let mut c = CobaltChild::spawn(&wcfg, &cluster.root);
                    let peer_addrs: Vec<(usize, SocketAddr)> = cobalt_children
                        .iter()
                        .map(|(&i, ch)| (i, ch.addr))
                        .collect();
                    c.send_start(&WorkerStartMsg {
                        peers: peer_addrs,
                        run_start_epoch_ms: now_unix_ms()
                            .saturating_sub(elapsed.as_millis() as u64),
                    });
                    cobalt_tcp_before.insert(VALIDATORS - 1, 0);
                    cobalt_children.insert(VALIDATORS - 1, c);
                }
            }
        }

        let target_time = Duration::from_micros(tx_idx * interval_us);
        if elapsed >= target_time {
            let _ = job_tx.send((tx_idx, tx_idx as usize));
            tx_idx += 1;
        } else {
            let wait = (target_time - elapsed).min(Duration::from_millis(10));
            thread::sleep(wait);
        }
    }

    stop_flag.store(true, Ordering::Relaxed);
    drop(job_tx);
    for h in handles {
        let _ = h.join();
    }
    let actual_duration_ms = run_start.elapsed().as_millis() as u64;

    // Give Cobalt 3s to commit the final L1 block(s) & finish catch-up if DownAndBack.
    if sc.fault == FaultMode::DownAndBack {
        let tip0 = cluster.tip_height(0);
        let dl = Instant::now() + Duration::from_secs(20);
        while cluster.tip_height(VALIDATORS - 1) < tip0 && Instant::now() < dl {
            thread::sleep(Duration::from_millis(100));
        }
    }
    thread::sleep(Duration::from_secs(2));

    // 6. Sample final host loadavg, TCP bytes sent, per-validator CPU & I/O, and collect Cobalt stats.
    let loadavg_after = read_loadavg();
    let tcp_after = sample_tcp_bytes_sent_by_pid();
    let tck = clk_tck();

    let mut cobalt_stats: BTreeMap<usize, WorkerStats> = BTreeMap::new();
    let mut cobalt_tcp_deltas: BTreeMap<usize, u64> = BTreeMap::new();
    for (i, c) in cobalt_children {
        let pid = c.pid();
        let tcp_d = tcp_after
            .get(&pid)
            .copied()
            .unwrap_or(0)
            .saturating_sub(cobalt_tcp_before.get(&i).copied().unwrap_or(0));
        cobalt_tcp_deltas.insert(i, tcp_d);
        let st = c.stop_and_collect();
        cobalt_stats.insert(i, st);
    }

    let mut validators_report = Vec::with_capacity(VALIDATORS);
    for i in 0..VALIDATORS {
        let mut chain_cpu_ms = if i == VALIDATORS - 1 && killed_v5 {
            v5_pre_kill_chain_cpu_ms
        } else {
            0.0
        };
        let mut chain_wchar = if i == VALIDATORS - 1 && killed_v5 {
            v5_pre_kill_chain_wchar
        } else {
            0
        };
        let mut chain_wbytes = if i == VALIDATORS - 1 && killed_v5 {
            v5_pre_kill_chain_wbytes
        } else {
            0
        };
        let mut tcp_chain = if i == VALIDATORS - 1 && killed_v5 {
            v5_pre_kill_tcp_chain
        } else {
            0
        };
        let mut rss_kb_total = 0u64;
        if let Some(before) = chain_stat_before.get(&i) {
            for &(pid, s0, io0) in before {
                if let Some(s1) = read_proc_stat(pid) {
                    chain_cpu_ms += ((s1.utime_ticks.saturating_sub(s0.utime_ticks)
                        + s1.stime_ticks.saturating_sub(s0.stime_ticks))
                        as f64
                        / tck)
                        * 1000.0;
                }
                if let Some(io1) = read_proc_io(pid) {
                    chain_wchar += io1.wchar.saturating_sub(io0.wchar);
                    chain_wbytes += io1.write_bytes.saturating_sub(io0.write_bytes);
                }
                let t0_val = if i == VALIDATORS - 1 && restarted_v5 {
                    0
                } else {
                    tcp_before.get(&pid).copied().unwrap_or(0)
                };
                tcp_chain += tcp_after
                    .get(&pid)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(t0_val);
                rss_kb_total += read_proc_rss_kb(pid);
            }
        }
        let cs = cobalt_stats.get(&i).cloned().unwrap_or_default();
        let cobalt_cpu = cs.cpu_total_ms
            + if i == VALIDATORS - 1 && killed_v5 {
                v5_pre_kill_cobalt_cpu_ms
            } else {
                0.0
            };
        let tcp_cobalt = cobalt_tcp_deltas.get(&i).copied().unwrap_or(0)
            + if i == VALIDATORS - 1 && killed_v5 {
                v5_pre_kill_cobalt_tcp
            } else {
                0
            };
        rss_kb_total += cs.max_rss_kb;

        validators_report.push(ValidatorMetrics {
            validator: format!("validator-{i}"),
            chain_cpu_ms,
            cobalt_cpu_ms: cobalt_cpu,
            total_cpu_ms: chain_cpu_ms + cobalt_cpu,
            chain_io_wchar: chain_wchar,
            chain_io_write_bytes: chain_wbytes,
            cobalt_io_wchar: cs.io_wchar,
            cobalt_io_write_bytes: cs.io_write_bytes,
            cobalt_committed_wire_bytes: cs.cobalt_committed_wire_bytes,
            tcp_bytes_sent_chain: tcp_chain,
            tcp_bytes_sent_cobalt: tcp_cobalt,
            tcp_bytes_sent_total: tcp_chain + tcp_cobalt,
            rss_kb_total,
            cobalt_blocks_committed: cs.blocks_committed,
            cobalt_amendments_listed: cs.amendments_listed,
            cobalt_ratified_slots: cs.ratified_slots,
            cobalt_pruned_slots: cs.pruned_slots,
            cobalt_stored_frames: cs.stored_frames_count,
            cobalt_snapshot_bytes: cs.snapshot_file_bytes,
            cobalt_charge_drops: cs.traffic.charge_drops,
            cobalt_bad_signatures: cs.traffic.bad_signatures,
            cobalt_malformed: cs.traffic.malformed,
            cobalt_duplicates: cs.traffic.duplicates,
            flood_frames_sent: cs.flood_frames_sent,
            flood_bytes_sent: cs.flood_bytes_sent,
            flood_reconnects: cs.flood_reconnects,
            equiv_batches_sent: cs.equiv_batches_sent,
        });
    }

    let end_l1_height = cluster.tip_height(0);
    let blocks_produced = end_l1_height.saturating_sub(start_l1_height);
    let bt = block_commit_times.lock().unwrap();
    let intervals = collect_block_intervals(&cluster, start_l1_height, end_l1_height, &bt);
    let lats = latencies.lock().unwrap().clone();
    let off_n = offered.load(Ordering::Relaxed);
    let acc_n = accepted.load(Ordering::Relaxed);
    let ref_n = refused.load(Ordering::Relaxed);
    let fin_n = finalized.load(Ordering::Relaxed);

    let down_and_back_caught_up_l1 = (sc.fault == FaultMode::DownAndBack)
        .then(|| cluster.tip_height(VALIDATORS - 1) >= end_l1_height);
    let down_and_back_caught_up_cobalt = (sc.fault == FaultMode::DownAndBack).then(|| {
        let r0 = cobalt_stats.get(&0).map(|s| s.ratified_slots).unwrap_or(0);
        let r5 = cobalt_stats
            .get(&(VALIDATORS - 1))
            .map(|s| s.ratified_slots)
            .unwrap_or(0);
        r5 >= r0 && r0 > 0
    });

    let report = ScenarioReport {
        scenario: sc.name.clone(),
        commit: git_head_sha(),
        start_content_digest,
        start_block_id,
        machine: machine_summary(),
        distance: "same-host loopback 127.0.0.1 (~0.02 ms RTT; single-host 6-process)".into(),
        loadavg_before,
        loadavg_after,
        rate_tps: sc.rate_tps,
        duration_secs: sc.duration_secs,
        actual_duration_ms,
        cobalt_mode: format!("{:?}", sc.cobalt_mode),
        store_kind: format!("{:?}", sc.store_kind),
        fault_mode: format!("{:?}", sc.fault),
        prepop_snapshot_bytes: prepop.snapshot_bytes_v0,
        prepop_stored_frames: prepop.stored_frames_v0,
        prepop_pruned_slots: prepop.pruned_slots_v0,
        offered: off_n,
        accepted: acc_n,
        refused: ref_n,
        finalized: fin_n,
        achieved_final_tps: fin_n as f64 / (actual_duration_ms as f64 / 1000.0).max(0.001),
        blocks_produced,
        block_interval: summarize_ms(&intervals),
        payment_finality: summarize_ms(&lats),
        validators: validators_report,
        down_and_back_caught_up_l1,
        down_and_back_caught_up_cobalt,
    };

    eprintln!(
        "[{}] DONE: offered={} accepted={} refused={} final={} ({:.2} tx/s) | blocks={} (interval p50={:.1}ms p95={:.1}ms) | finality p50={:.1}ms p95={:.1}ms | v0_cpu={:.0}ms (cobalt={:.0}ms) | v0_cobalt_listed={} ratified={}",
        report.scenario,
        report.offered,
        report.accepted,
        report.refused,
        report.finalized,
        report.achieved_final_tps,
        report.blocks_produced,
        report.block_interval.p50_ms,
        report.block_interval.p95_ms,
        report.payment_finality.p50_ms,
        report.payment_finality.p95_ms,
        report.validators[0].total_cpu_ms,
        report.validators[0].cobalt_cpu_ms,
        report.validators[0].cobalt_amendments_listed,
        report.validators[0].cobalt_ratified_slots,
    );

    report
}

fn default_scenarios(dur: u64) -> Vec<Scenario> {
    vec![
        // Matrix A: Fresh store, 1, 5, 20 tx/s x (OFF, ON-quiet, ON-1amend/min)
        Scenario {
            name: "off_1tps".into(),
            rate_tps: 1,
            duration_secs: dur,
            cobalt_mode: CobaltMode::Off,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "quiet_1tps".into(),
            rate_tps: 1,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnQuiet,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "amend_1tps".into(),
            rate_tps: 1,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "off_5tps".into(),
            rate_tps: 5,
            duration_secs: dur,
            cobalt_mode: CobaltMode::Off,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "quiet_5tps".into(),
            rate_tps: 5,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnQuiet,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "amend_5tps".into(),
            rate_tps: 5,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "off_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::Off,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "quiet_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnQuiet,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        Scenario {
            name: "amend_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::None,
        },
        // Matrix B: Full store holding many finished slots (#950 constant cost on running chain)
        Scenario {
            name: "full_pruned_50_quiet_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnQuiet,
            store_kind: FullStoreKind::PrunedSlots(50),
            fault: FaultMode::None,
        },
        Scenario {
            name: "full_pruned_50_amend_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::PrunedSlots(50),
            fault: FaultMode::None,
        },
        Scenario {
            name: "full_pruned_100_amend_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::PrunedSlots(100),
            fault: FaultMode::None,
        },
        Scenario {
            name: "full_unpruned_50_amend_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::UnprunedSlots(50),
            fault: FaultMode::None,
        },
        // Matrix C: 4 fault scenarios under 20 tx/s + 1 amend/min
        Scenario {
            name: "fault_down_and_back_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::DownAndBack,
        },
        Scenario {
            name: "fault_equivocator_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::Equivocator,
        },
        Scenario {
            name: "fault_silent_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::Silent,
        },
        Scenario {
            name: "fault_max_flood_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::MaxMessageFlood,
        },
        Scenario {
            name: "fault_max_flood_confirmed_20tps".into(),
            rate_tps: 20,
            duration_secs: dur,
            cobalt_mode: CobaltMode::OnAmendPerMin,
            store_kind: FullStoreKind::Fresh,
            fault: FaultMode::MaxMessageFlood,
        },
    ]
}

#[test]
#[ignore = "six-process load benchmark; run explicitly in release mode"]
fn run_cobalt_v2_load_benchmark() {
    let dur: u64 = std::env::var("COBALT_LOAD_DURATION_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(125);
    let out_dir = std::env::var("COBALT_LOAD_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/cobalt-load-results"));
    fs::create_dir_all(&out_dir).unwrap();

    let filter = std::env::var("COBALT_LOAD_SCENARIOS").unwrap_or_else(|_| "all".into());
    let all = default_scenarios(dur);
    let selected: Vec<Scenario> = match filter.as_str() {
        "all" => all,
        "smoke" => vec![
            Scenario {
                name: "smoke_off_20tps".into(),
                rate_tps: 20,
                duration_secs: 20,
                cobalt_mode: CobaltMode::Off,
                store_kind: FullStoreKind::Fresh,
                fault: FaultMode::None,
            },
            Scenario {
                name: "smoke_amend_20tps".into(),
                rate_tps: 20,
                duration_secs: 60,
                cobalt_mode: CobaltMode::OnAmendPerMin,
                store_kind: FullStoreKind::Fresh,
                fault: FaultMode::None,
            },
        ],
        "matrix_a" => all.into_iter().take(9).collect(),
        "matrix_b" => all.into_iter().skip(9).take(4).collect(),
        "matrix_c" => all.into_iter().skip(13).collect(),
        names => {
            let set: BTreeSet<&str> = names.split(',').map(str::trim).collect();
            all.into_iter()
                .filter(|s| set.contains(s.name.as_str()))
                .collect()
        }
    };
    assert!(!selected.is_empty(), "no scenarios matched `{filter}`");

    let mut reports = Vec::with_capacity(selected.len());
    for sc in &selected {
        let report = run_scenario(sc);
        let file = out_dir.join(format!("{}.json", report.scenario));
        fs::write(&file, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        reports.push(report);
    }
    let combined = out_dir.join(format!("combined-{filter}.json"));
    fs::write(&combined, serde_json::to_vec_pretty(&reports).unwrap()).unwrap();
    eprintln!(
        "Saved {} scenario report(s) to {}",
        reports.len(),
        out_dir.display()
    );
}
