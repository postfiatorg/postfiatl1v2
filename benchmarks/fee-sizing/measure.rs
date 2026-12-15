//! Shared by the two unit-test crates. Each sample gets a fresh parent state.
use std::fs::{self, File};
use std::io::{Read, Seek};
use std::time::Instant;

const WARMUP: usize = 3;
const SAMPLES: usize = 40;
const TASKS: &str = "/proc/self/task";

fn runtime_ns(file: &mut File) -> Option<u128> {
    let mut stats = String::new();
    file.read_to_string(&mut stats).ok()?;
    stats.split_whitespace().next()?.parse().ok()
}

struct CpuTimer {
    threads: Vec<(File, u128)>,
}

impl CpuTimer {
    fn start() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        // Read the caller last at start and first at finish to exclude the directory scan.
        let mut threads = Vec::new();
        let mut record = |mut file: File| {
            let start = runtime_ns(&mut file)?;
            file.rewind().ok()?;
            threads.push((file, start));
            Some(())
        };
        let caller = fs::read_link("/proc/thread-self").ok()?;
        for task in fs::read_dir(TASKS).ok()? {
            let task = task.ok()?;
            if task.file_name() != caller.file_name()? {
                record(File::open(task.path().join("schedstat")).ok()?)?;
            }
        }
        // Between scheduler ticks a running thread's schedstat can stay unchanged
        // for an entire payment. Yield outside the wall timer at both boundaries.
        let file = File::open("/proc/thread-self/schedstat").ok()?;
        std::thread::yield_now();
        record(file)?;
        Some(Self { threads })
    }

    fn elapsed_ns(self) -> Option<u128> {
        std::thread::yield_now();
        // Open handles fail on thread exit. A thread born and gone between scans is invisible.
        let mut total = 0;
        let count = self.threads.len();
        for (mut file, start) in self.threads.into_iter().rev() {
            total += runtime_ns(&mut file)?.checked_sub(start)?;
        }
        let remaining = fs::read_dir(TASKS)
            .ok()?
            .try_fold(0, |n, t| t.map(|_| n + 1))
            .ok()?;
        (total > 0 && remaining == count).then_some(total)
    }
}

pub fn measure<S>(
    family: &str,
    payload_bytes: usize,
    current_min_fee_atoms: u64,
    mut prepare: impl FnMut(usize) -> S,
    execute: impl Fn(&mut S),
    state_bytes: impl Fn(&S) -> usize,
) {
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut cpu_samples = Vec::with_capacity(SAMPLES);
    let mut growth = None;
    for i in 0..WARMUP + SAMPLES {
        let mut state = prepare(i);
        let before = state_bytes(&state);
        let cpu = CpuTimer::start();
        let start = Instant::now();
        execute(&mut state);
        let elapsed = start.elapsed().as_nanos();
        let cpu_elapsed = cpu.and_then(CpuTimer::elapsed_ns);
        let delta = state_bytes(&state) as i64 - before as i64;
        assert_eq!(*growth.get_or_insert(delta), delta, "{family} state drift");
        if i >= WARMUP {
            samples.push(elapsed);
            cpu_samples.extend(cpu_elapsed);
        }
    }
    samples.sort_unstable();
    let ms = |ns: &[u128], percent: usize| ns[(percent * SAMPLES).div_ceil(100) - 1] as f64 / 1e6;
    let mut row = serde_json::json!({
        "family": family, "payload_bytes": payload_bytes,
        "state_delta_bytes": growth.unwrap(), "current_min_fee_atoms": current_min_fee_atoms,
        "warmup": WARMUP, "samples": SAMPLES, "p50_ms": ms(&samples, 50), "p95_ms": ms(&samples, 95),
        "sorted_ns": samples
    });
    if cpu_samples.len() == SAMPLES {
        cpu_samples.sort_unstable();
        row["cpu_p50_ms"] = ms(&cpu_samples, 50).into();
        row["cpu_p95_ms"] = ms(&cpu_samples, 95).into();
        row["cpu_sorted_ns"] = serde_json::json!(cpu_samples);
    }
    println!("\n{row}");
}
