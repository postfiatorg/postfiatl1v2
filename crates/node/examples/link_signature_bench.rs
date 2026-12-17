//! Times the validator's per-peer link signature and, for comparison, its vote
//! signature. Prints one JSON line.
//!
//! The link signature is made as `CachedLinkKey::sign` in
//! `src/transport_protocol.rs` makes it: an imported SLH-DSA-SHA2-256s key,
//! hedged, under the link envelope context. The vote signature is made as
//! `KeyFileSigner::sign` makes it for a validator profile key: the crypto
//! provider's hedged ML-DSA-87 signing.
//!
//! Both keys are generated in memory and dropped at exit. The program opens no
//! file, no socket and no node store. Run it in release mode:
//!
//! ```text
//! cargo run --release -p postfiat-node --features new-devnet-accounts \
//!     --example link_signature_bench
//! ```
use fips205::slh_dsa_sha2_256s as link_scheme;
use fips205::traits::{SerDes, Signer, Verifier};
use postfiat_crypto_provider::signature::{keygen, sign, verify};
use postfiat_types::validator_profile::{ACTIVE, EMERGENCY, LINK_ENVELOPE_CONTEXT};
use std::sync::{Arc, Barrier};
use std::time::Instant;
use zeroize::Zeroizing;

/// Not a protocol context: the cost of a signature does not depend on it.
const VOTE_BENCH_CONTEXT: &[u8] = b"postfiat-l1-v2/benchmark/vote-signature";
const MESSAGE_BYTES: usize = 4096;
const SINGLE_RUNS: usize = 5;
const PARALLEL_RUNS: usize = 3;
const THREAD_COUNTS: [usize; 3] = [5, 12, 24];

type Bench<T> = Result<T, String>;
type SignOnce = Arc<dyn Fn(&[u8]) -> Bench<usize> + Send + Sync>;

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// User plus system processor time of this process, all threads, in
/// milliseconds.
#[cfg(unix)]
fn process_cpu_ms() -> Bench<f64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: `usage` is a valid, writable `rusage` and `getrusage` fills it
    // before it is read.
    let usage = unsafe {
        if libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) != 0 {
            return Err("getrusage failed".into());
        }
        usage.assume_init()
    };
    let ms = |time: libc::timeval| time.tv_sec as f64 * 1000.0 + time.tv_usec as f64 / 1000.0;
    Ok(ms(usage.ru_utime) + ms(usage.ru_stime))
}

#[cfg(not(unix))]
fn process_cpu_ms() -> Bench<f64> {
    Err("processor time is read with getrusage, which this platform lacks".into())
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

/// `threads` signatures started together, one per thread: wall time from the
/// common start to the last signature, and processor time over the same span.
fn signed_at_once(sign_once: &SignOnce, message: &Arc<Vec<u8>>, threads: usize) -> Bench<[f64; 2]> {
    let ready = Arc::new(Barrier::new(threads + 1));
    let handles = (0..threads)
        .map(|_| {
            let (sign_once, message, ready) = (sign_once.clone(), message.clone(), ready.clone());
            std::thread::Builder::new()
                .spawn(move || {
                    ready.wait();
                    sign_once(&message)
                })
                .map_err(|error| format!("thread not started: {error}"))
        })
        .collect::<Bench<Vec<_>>>()?;
    let cpu_before = process_cpu_ms()?;
    let start = Instant::now();
    ready.wait();
    for handle in handles {
        handle
            .join()
            .map_err(|_| "a signing thread panicked".to_string())??;
    }
    let wall_ms = elapsed_ms(start);
    Ok([wall_ms, process_cpu_ms()? - cpu_before])
}

fn measure(algorithm_id: &str, sign_once: SignOnce) -> Bench<serde_json::Value> {
    let message = Arc::new(vec![0x5a_u8; MESSAGE_BYTES]);
    // One signature outside the timings, so the first timed one is not the
    // first use of the code.
    let signature_bytes = sign_once(&message)?;
    let mut single_ms = Vec::with_capacity(SINGLE_RUNS);
    let mut single_cpu_ms = Vec::with_capacity(SINGLE_RUNS);
    for _ in 0..SINGLE_RUNS {
        let cpu_before = process_cpu_ms()?;
        let start = Instant::now();
        sign_once(&message)?;
        single_ms.push(elapsed_ms(start));
        single_cpu_ms.push(process_cpu_ms()? - cpu_before);
    }
    let mut at_once = Vec::with_capacity(THREAD_COUNTS.len());
    for threads in THREAD_COUNTS {
        let mut runs = Vec::with_capacity(PARALLEL_RUNS);
        for _ in 0..PARALLEL_RUNS {
            runs.push(signed_at_once(&sign_once, &message, threads)?);
        }
        runs.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let [wall_ms, cpu_ms] = runs[runs.len() / 2];
        at_once.push(serde_json::json!({
            "signatures": threads,
            "threads": threads,
            "wall_ms": wall_ms,
            "cpu_ms": cpu_ms,
            "runs_wall_cpu_ms": runs,
        }));
    }
    Ok(serde_json::json!({
        "algorithm_id": algorithm_id,
        "signature_bytes": signature_bytes,
        "single_wall_ms_median": median(&single_ms),
        "single_cpu_ms_median": median(&single_cpu_ms),
        "single_wall_ms": single_ms,
        "at_once": at_once,
    }))
}

/// The link key as the validator holds it: generated, serialized as its key
/// file holds it, then imported once and kept.
fn link_signer() -> Bench<SignOnce> {
    let pair = keygen(EMERGENCY).map_err(|error| error.to_string())?;
    let secret: Zeroizing<[u8; link_scheme::SK_LEN]> = Zeroizing::new(
        pair.private_key
            .as_slice()
            .try_into()
            .map_err(|_| "link private key has the wrong length".to_string())?,
    );
    let key = link_scheme::PrivateKey::try_from_bytes(*secret)
        .map_err(|reason| format!("link key is malformed: {reason}"))?;
    let public_bytes: [u8; link_scheme::PK_LEN] = pair
        .public_key
        .as_slice()
        .try_into()
        .map_err(|_| "link public key has the wrong length".to_string())?;
    let public = link_scheme::PublicKey::try_from_bytes(public_bytes)
        .map_err(|reason| format!("link public key is malformed: {reason}"))?;
    // The key signs what a validator would accept, checked outside the timings.
    let probe = b"link signature probe";
    let signature = key
        .try_sign(probe, LINK_ENVELOPE_CONTEXT, true)
        .map_err(|reason| format!("link key signing failed: {reason}"))?;
    if !public.verify(probe, &signature, LINK_ENVELOPE_CONTEXT) {
        return Err("the link key's own signature did not verify".into());
    }
    Ok(Arc::new(move |message: &[u8]| {
        key.try_sign(message, LINK_ENVELOPE_CONTEXT, true)
            .map(|signature| signature.len())
            .map_err(|reason| format!("link key signing failed: {reason}"))
    }))
}

fn vote_signer() -> Bench<SignOnce> {
    let pair = keygen(ACTIVE).map_err(|error| error.to_string())?;
    let probe = b"vote signature probe";
    let signature = sign(ACTIVE, &pair.private_key, VOTE_BENCH_CONTEXT, probe)
        .map_err(|error| error.to_string())?;
    verify(
        ACTIVE,
        &pair.public_key,
        VOTE_BENCH_CONTEXT,
        probe,
        &signature,
    )
    .map_err(|error| format!("the vote key's own signature did not verify: {error}"))?;
    Ok(Arc::new(move |message: &[u8]| {
        sign(ACTIVE, &pair.private_key, VOTE_BENCH_CONTEXT, message)
            .map(|signature| signature.len())
            .map_err(|error| error.to_string())
    }))
}

fn run() -> Bench<serde_json::Value> {
    let logical_cores = std::thread::available_parallelism()
        .map_err(|error| format!("core count unavailable: {error}"))?
        .get();
    Ok(serde_json::json!({
        "schema": "postfiat-link-signature-bench-v1",
        "logical_cores": logical_cores,
        "optimized_build": !cfg!(debug_assertions),
        "message_bytes": MESSAGE_BYTES,
        "single_runs": SINGLE_RUNS,
        "at_once_runs": PARALLEL_RUNS,
        "link_signature": measure(EMERGENCY.algorithm_id(), link_signer()?)?,
        "vote_signature": measure(ACTIVE.algorithm_id(), vote_signer()?)?,
    }))
}

fn main() {
    match run() {
        Ok(report) => println!("{report}"),
        Err(error) => {
            eprintln!("link_signature_bench: {error}");
            std::process::exit(1);
        }
    }
}
