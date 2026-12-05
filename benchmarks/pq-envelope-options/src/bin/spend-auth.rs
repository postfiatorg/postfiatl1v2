//! Sender-side microbenchmark of an external signature. No proof generation.
use std::{hint::black_box, time::Instant};

const CONTEXT: &[u8] = b"postfiat-l1-v2/tx/v1";

fn sample<PK, SK, S: AsRef<[u8]>>(
    name: &str,
    n: u32,
    keygen: impl Fn() -> (PK, SK),
    pk_len: impl Fn(&PK) -> usize,
    sign: impl Fn(&SK, &[u8]) -> S,
    verify: impl Fn(&PK, &[u8], &S) -> bool,
) {
    let mut generation = Vec::new();
    let mut signing = Vec::new();
    let mut output = (0, 0);
    for i in 0..=n {
        let start = Instant::now();
        let (pk, sk) = keygen();
        let generated = start.elapsed().as_secs_f64();
        let mut msg = [0u8; 48];
        msg[..4].copy_from_slice(&i.to_le_bytes());
        let start = Instant::now();
        let sig = sign(&sk, black_box(&msg));
        let signed = start.elapsed().as_secs_f64();
        assert!(verify(&pk, &msg, &sig));
        output = (pk_len(&pk), sig.as_ref().len());
        if i > 0 {
            generation.push(generated);
            signing.push(signed);
        }
    }
    generation.sort_by(f64::total_cmp);
    signing.sort_by(f64::total_cmp);
    println!(
        "{name},{},{},{n},{:.3},{:.3}",
        output.0,
        output.1,
        generation[n as usize / 2] * 1e3,
        signing[n as usize / 2] * 1e3
    );
}

fn main() {
    println!("scheme,pk_bytes,sig_bytes,samples,keygen_ms_median,sign_ms_median");
    macro_rules! measure_ml {
        ($alg:ident) => {{
            use fips204::{
                traits::{SerDes, Signer, Verifier},
                $alg as m,
            };
            sample(
                stringify!($alg),
                51,
                || m::try_keygen().unwrap(),
                |pk| pk.clone().into_bytes().len(),
                |sk, msg| sk.try_sign_with_seed(&[0; 32], msg, CONTEXT).unwrap(),
                |pk, msg, sig| pk.verify(msg, sig, CONTEXT),
            );
        }};
    }
    measure_ml!(ml_dsa_65);
    measure_ml!(ml_dsa_87);
    use fips205::{
        slh_dsa_sha2_256s as s,
        traits::{SerDes, Signer, Verifier},
    };
    sample(
        "slh_dsa_sha2_256s",
        7,
        || s::try_keygen().unwrap(),
        |pk| pk.clone().into_bytes().len(),
        |sk, msg| sk.try_sign(msg, CONTEXT, true).unwrap(),
        |pk, msg, sig| pk.verify(msg, sig, CONTEXT),
    );
}
