//! Four independent validator stores and eight loopback services. Run on Linux with
//! scripts/run-prod-soak --output soak.json. Each sample is the proposer's own
//! timer for applying a certified transfer, including the transactional commit.
mod local_chain;

use local_chain::{unique_root, LocalChain};
use serde_json::{json, Value};
use std::{env, fs, time::Duration};

const VALIDATORS: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(120);

fn start_validator(chain: &mut LocalChain, index: usize) {
    let transport = chain.transport_args_with_connection_limit(index, usize::MAX);
    chain.spawn(
        &format!("transport-{index}"),
        &transport,
        &chain.transport_env(index),
    );
    let mut rpc = chain.rpc_args_with_key_file(index);
    rpc.extend(
        [
            "--max-mempool-submit-per-peer",
            "10000",
            "--max-mempool-submit-total",
            "10000",
        ]
        .map(String::from),
    );
    chain.spawn(&format!("rpc-{index}"), &rpc, &[]);
}

fn wait_ready(chain: &mut LocalChain, indexes: &[usize]) {
    let files: Vec<_> = indexes
        .iter()
        .flat_map(|&i| [chain.transport_ready_file(i), chain.rpc_ready_file(i)])
        .collect();
    chain.wait_for("validator services", Duration::from_secs(600), || {
        files.iter().all(|p| p.is_file())
    });
}

fn rss_mb(chain: &LocalChain) -> f64 {
    assert_eq!(chain.processes.len(), 2 * VALIDATORS);
    let kib: u64 = chain
        .processes
        .iter()
        .map(|process| {
            let status = fs::read_to_string(format!("/proc/{}/status", process.child.id()))
                .expect("read validator RSS (Linux)");
            status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .expect("running service RSS")
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<u64>()
                .expect("RSS in KiB")
        })
        .sum();
    kib as f64 / 1024.0
}

fn apply_ms(result: &Value) -> f64 {
    let path = result["round_report_file"]
        .as_str()
        .expect("round file path");
    let bytes = fs::read(path).expect("read round file");
    let report: Value = serde_json::from_slice(&bytes).expect("parse certified round");
    assert_eq!(report["submitted_tx_id"], result["tx_id"]);
    assert_eq!(report["round"]["local_accepted_count"], 1);
    assert_eq!(report["round"]["local_apply_verified"], true);
    let ms = report["round"]["timings"]["local_apply_ms"]
        .as_f64()
        .expect("local apply timer");
    assert!(ms.is_finite() && ms > 0.0);
    ms
}

#[derive(Default)]
struct Measurements {
    apply: Vec<f64>,
    rss_start: Option<f64>,
    rss_end: Option<f64>,
    stopped: Option<usize>,
    stopped_at: Option<usize>,
    caught_up_at: Option<usize>,
    proposed_again_at: Option<usize>,
    final_hash: Option<String>,
}

fn run(blocks: usize, m: &mut Measurements) {
    let mut chain = LocalChain::create(
        &unique_root("prod-soak"),
        "postfiat-prod-soak",
        VALIDATORS as u32,
    );
    let all: Vec<_> = (0..VALIDATORS).collect();
    for &i in &all {
        chain.place_key_in_data_dir(i);
        start_validator(&mut chain, i);
    }
    wait_ready(&mut chain, &all);
    m.rss_start = Some(rss_mb(&chain));
    let stop_at = blocks / 2;
    // Keep the next two scheduled proposers online so quorum can progress
    // during the outage. Validator 0 supplies the helper's reference tip.
    let p1 = chain.proposer((stop_at + 1) as u64);
    let p2 = chain.proposer((stop_at + 2) as u64);
    let absent = (1..VALIDATORS).find(|i| *i != p1 && *i != p2).unwrap();
    let quorum: Vec<_> = all.iter().copied().filter(|i| *i != absent).collect();
    for h in 1..=blocks {
        let (result, tip) = chain.finalize_transfer_report(&format!("soak-{h}"), 1_000);
        assert_eq!(tip.0, h as u64);
        let ms = apply_ms(&result);
        m.apply.push(ms);
        eprintln!("height={h} local_apply_ms={ms:.6}");
        let offline = h > stop_at && h <= stop_at + 2;
        chain.wait_tips(if offline { &quorum } else { &all }, &tip, TIMEOUT);
        if h == stop_at {
            chain.kill(&format!("rpc-{absent}"));
            chain.kill(&format!("transport-{absent}"));
            for file in [
                chain.transport_ready_file(absent),
                chain.rpc_ready_file(absent),
            ] {
                if file.exists() {
                    fs::remove_file(file).expect("remove stale ready file");
                }
            }
            m.stopped = Some(absent);
            m.stopped_at = Some(h);
        }
        if h == stop_at + 2 {
            assert_eq!(
                chain.tip(absent).0,
                stop_at as u64,
                "offline validator advanced"
            );
            start_validator(&mut chain, absent);
            wait_ready(&mut chain, &[absent]);
            chain.wait_tips(&all, &tip, TIMEOUT);
            m.caught_up_at = Some(h);
        }
        if h > stop_at + 2
            && m.proposed_again_at.is_none()
            && result["finality"]["block"]["header"]["proposer"] == chain.validators[absent]
        {
            m.proposed_again_at = Some(h);
        }
        if h == blocks {
            m.final_hash = Some(tip.1);
        }
    }
    m.rss_end = Some(rss_mb(&chain));
}

fn percentile(values: &[f64], percent: usize) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted
        .get((sorted.len() * percent).div_ceil(100).checked_sub(1)?)
        .copied()
}

fn slope(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let center = (values.len() - 1) as f64 / 2.0;
    let (mut xy, mut xx) = (0.0, 0.0);
    for (i, ms) in values.iter().enumerate() {
        let x = i as f64 - center;
        xy += x * ms;
        xx += x * x;
    }
    Some(xy / xx)
}

fn window(values: &[f64], start: usize, end: usize) -> Value {
    let Some(slice) = values.get(start - 1..end) else {
        return Value::Null;
    };
    json!({"first_height": start, "last_height": end, "p50_ms": percentile(slice, 50), "p95_ms": percentile(slice, 95)})
}

fn limit(name: &str, default: f64) -> f64 {
    let value = env::var(name).map_or(default, |s| s.parse().expect("numeric threshold"));
    assert!(
        value.is_finite() && value >= 0.0,
        "{name} must be finite and nonnegative"
    );
    value
}

#[test]
#[ignore = "starts four real validators; use scripts/run-prod-soak"]
fn production_soak() {
    let blocks = env::var("PF_SOAK_BLOCKS").map_or(120, |s| s.parse().expect("PF_SOAK_BLOCKS"));
    assert!(
        blocks >= 12,
        "need 12 heights for outage, restart and proposer rotation"
    );
    let max_p95 = limit("PF_SOAK_MAX_P95_MS", 500.0);
    let max_slope = limit("PF_SOAK_MAX_SLOPE_MS_PER_BLOCK", 1.0);
    let mut m = Measurements::default();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(blocks, &mut m)));
    let recovery = m.proposed_again_at.is_some();
    let p95 = percentile(&m.apply, 95);
    let slope = slope(&m.apply);
    let pass = outcome.is_ok()
        && m.apply.len() == blocks
        && recovery
        && p95.is_some_and(|ms| ms <= max_p95)
        && slope.is_some_and(|s| s <= max_slope);
    let early_end = 30.min(blocks / 2);
    let late_end = 200.min(blocks);
    let late_start = if blocks >= 200 {
        150
    } else {
        (late_end.saturating_sub(20)).max(early_end + 1)
    };
    let report = json!({
        "stage": "SOAK", "validators": VALIDATORS, "requested_blocks": blocks,
        "measured_blocks": m.apply.len(), "latency_metric": "proposer_local_apply_ms",
        "p50_ms": percentile(&m.apply, 50), "p95_ms": p95, "height_slope_ms_per_block": slope,
        "early": window(&m.apply, 10.min(early_end / 2), early_end),
        "late": window(&m.apply, late_start, late_end),
        "rss_mb_start": m.rss_start, "rss_mb_end": m.rss_end,
        "crashed_validator": m.stopped, "stopped_at_height": m.stopped_at,
        "caught_up_at_height": m.caught_up_at, "proposed_again_at_height": m.proposed_again_at,
        "crash_recovery_ok": recovery, "final_block_hash": m.final_hash,
        "max_p95_ms": max_p95, "max_slope_ms_per_block": max_slope, "pass": pass
    });
    let output = serde_json::to_string_pretty(&report).expect("serialize SOAK");
    if let Some(path) = env::var_os("PF_SOAK_REPORT") {
        fs::write(path, format!("{output}\n")).expect("write SOAK report");
    }
    println!("{output}");
    if let Err(error) = outcome {
        std::panic::resume_unwind(error);
    }
    assert!(
        pass,
        "SOAK failed; see thresholds and recovery evidence in the report"
    );
}
