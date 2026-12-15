//! Shared by the two unit-test crates. Each sample gets a fresh parent state.
use std::time::Instant;

const WARMUP: usize = 3;
const SAMPLES: usize = 40;

pub fn measure<S>(
    family: &str,
    payload_bytes: usize,
    current_min_fee_atoms: u64,
    mut prepare: impl FnMut(usize) -> S,
    execute: impl Fn(&mut S),
    state_bytes: impl Fn(&S) -> usize,
) {
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut growth = None;
    for i in 0..WARMUP + SAMPLES {
        let mut state = prepare(i);
        let before = state_bytes(&state);
        let start = Instant::now();
        execute(&mut state);
        let elapsed = start.elapsed().as_nanos();
        let delta = state_bytes(&state) as i64 - before as i64;
        assert_eq!(*growth.get_or_insert(delta), delta, "{family} state drift");
        if i >= WARMUP {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    let ms = |percent: usize| samples[(percent * SAMPLES).div_ceil(100) - 1] as f64 / 1e6;
    println!(
        "\n{}",
        serde_json::json!({
            "family": family, "payload_bytes": payload_bytes,
            "state_delta_bytes": growth.unwrap(), "current_min_fee_atoms": current_min_fee_atoms,
            "warmup": WARMUP, "samples": SAMPLES, "p50_ms": ms(50), "p95_ms": ms(95),
            "sorted_ns": samples
        })
    );
}
