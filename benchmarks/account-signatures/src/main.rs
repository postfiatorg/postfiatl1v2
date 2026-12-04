//! Native, warm verification of a fixed-length account signing payload.
use fips205::traits::{SerDes, Signer, Verifier};
use postfiat_crypto_provider::{signature, TX_SIGNATURE_CONTEXT};
use signature::SignatureScheme;
use std::{hint::black_box, time::Instant};

const MESSAGE: &[u8; 417] = &[0x41; 417];

fn measure(id: &str, key_bytes: usize, sig_bytes: usize, verify: impl Fn() -> bool) {
    for _ in 0..10 {
        assert!(verify());
    }
    let mut times = [0; 201];
    for time in &mut times {
        let start = Instant::now();
        assert!(verify());
        *time = start.elapsed().as_nanos();
    }
    times.sort_unstable();
    println!(
        "{id},{key_bytes},{sig_bytes},{:.1},{:.1}",
        times[100] as f64 / 1000.0,
        times[190] as f64 / 1000.0
    );
}

fn main() {
    println!("scheme,public_key_bytes,signature_bytes,median_us,p95_us");
    for scheme in [SignatureScheme::MlDsa65, SignatureScheme::MlDsa87] {
        let pair = signature::keygen(scheme).unwrap();
        let sig =
            signature::sign(scheme, &pair.private_key, TX_SIGNATURE_CONTEXT, MESSAGE).unwrap();
        measure(
            scheme.algorithm_id(),
            pair.public_key.len(),
            sig.len(),
            || {
                signature::verify(
                    scheme,
                    black_box(&pair.public_key),
                    TX_SIGNATURE_CONTEXT,
                    black_box(MESSAGE),
                    black_box(&sig),
                )
                .is_ok()
            },
        );
    }
    // Both candidates have the same lengths but different Rust key types.
    macro_rules! candidate {
        ($module:ident, $scheme:expr) => {{
            use fips205::$module as slh;
            let (pk, sk) = slh::try_keygen().unwrap();
            let sig = sk.try_sign(MESSAGE, TX_SIGNATURE_CONTEXT, true).unwrap();
            let bytes = pk.into_bytes();
            measure($scheme.algorithm_id(), bytes.len(), sig.len(), || {
                slh::PublicKey::try_from_bytes(*black_box(&bytes))
                    .unwrap()
                    .verify(black_box(MESSAGE), black_box(&sig), TX_SIGNATURE_CONTEXT)
            });
        }};
    }
    candidate!(slh_dsa_sha2_256s, SignatureScheme::SlhDsaSha2_256s);
    candidate!(slh_dsa_shake_256s, SignatureScheme::SlhDsaShake256s);
}
