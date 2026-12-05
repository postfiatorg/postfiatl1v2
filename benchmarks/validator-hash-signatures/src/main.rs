//! Disposable in-memory keys. Never supply an operational key to this benchmark.
use postfiat_crypto_provider::{signature, TX_SIGNATURE_CONTEXT};
use pq_xmss::{KeyPair, XmssParameter};
use std::{hint::black_box, time::Instant};

const MESSAGE: &[u8; 417] = &[0x41; 417];

// Return the last result so that key generation, signing and verification use
// the same key. Destruction of the previous result happens outside the timer.
fn sample<T>(name: &str, op: &str, mut run: impl FnMut() -> T) -> T {
    let mut result = None;
    let verify_only = std::env::args().nth(2).as_deref() == Some("--verify-only");
    if verify_only && op != "verify" {
        return run();
    }
    let mut times = Vec::with_capacity(201);
    for i in 0..211 {
        let start = Instant::now();
        let value = black_box(run());
        let elapsed = start.elapsed().as_nanos();
        if i >= 10 {
            times.push(elapsed);
        }
        result = Some(value);
    }
    times.sort_unstable();
    println!(
        "{name},{op},{:.1},{:.1}",
        times[100] as f64 / 1000.0,
        times[190] as f64 / 1000.0
    );
    result.unwrap()
}

fn sizes(name: &str, pk: usize, sk: usize, sig: usize) {
    eprintln!("{name} pk_bytes={pk} sk_bytes={sk} sig_bytes={sig}");
}

fn ml(name: &str) {
    let scheme = signature::SignatureScheme::MlDsa87;
    let key = sample(name, "keygen", || signature::keygen(scheme).unwrap());
    let sig = sample(name, "sign", || {
        signature::sign(
            scheme,
            &key.private_key,
            TX_SIGNATURE_CONTEXT,
            black_box(MESSAGE),
        )
        .unwrap()
    });
    sample(name, "verify", || {
        signature::verify(
            scheme,
            black_box(&key.public_key),
            TX_SIGNATURE_CONTEXT,
            black_box(MESSAGE),
            black_box(&sig),
        )
        .unwrap()
    });
    sizes(name, key.public_key.len(), key.private_key.len(), sig.len());
}

fn slh(name: &str) {
    use fips205::{
        slh_dsa_sha2_256s as alg,
        traits::{SerDes, Signer, Verifier},
    };
    let (pk, sk) = sample(name, "keygen", || alg::try_keygen().unwrap());
    let sig = sample(name, "sign", || {
        sk.try_sign(black_box(MESSAGE), TX_SIGNATURE_CONTEXT, true)
            .unwrap()
    });
    let pk = pk.into_bytes();
    sample(name, "verify", || {
        assert!(alg::PublicKey::try_from_bytes(*black_box(&pk))
            .unwrap()
            .verify(black_box(MESSAGE), black_box(&sig), TX_SIGNATURE_CONTEXT));
    });
    sizes(name, pk.len(), sk.into_bytes().len(), sig.len());
}

fn xmss<P: XmssParameter>(name: &str) {
    let mut pair = sample(name, "keygen", || {
        KeyPair::<P>::generate(&mut rand::rng()).unwrap()
    });
    let mut index = 0u64;
    let sig = sample(name, "sign", || {
        let sig = pair
            .signing_key()
            .sign_detached(black_box(MESSAGE))
            .unwrap();
        // H=40 has a five-byte big-endian index.
        assert_eq!(&sig.as_ref()[..5], &index.to_be_bytes()[3..]);
        index += 1;
        sig
    });
    let pk = pair.verifying_key();
    let raw_pk = pk.as_ref();
    sample(name, "verify", || {
        pq_xmss::VerifyingKey::<P>::try_from(black_box(raw_pk))
            .unwrap()
            .verify_detached(black_box(&sig), black_box(MESSAGE))
            .unwrap()
    });
    assert!(pk.verify_detached(&sig, b"wrong message").is_err());
    let pk_len = pk.as_ref().len();
    sizes(
        name,
        pk_len,
        pair.signing_key().as_ref().len(),
        sig.as_ref().len(),
    );
}

fn rust_hss(name: &str) {
    use hbs_lms::{
        signature::{SignerMut, Verifier},
        HssParameter, LmotsAlgorithm, LmsAlgorithm, Seed, Sha256_256,
    };
    use rand::RngExt;
    let params: Vec<_> = (0..7)
        .map(|_| HssParameter::<Sha256_256>::new(LmotsAlgorithm::LmotsW8, LmsAlgorithm::LmsH5))
        .collect();
    let (mut sk, pk) = sample(name, "keygen", || {
        let mut seed = Seed::default();
        rand::rng().fill(seed.as_mut_slice());
        hbs_lms::keygen(&params, &seed, None).unwrap()
    });
    let sig = sample(name, "sign", || sk.try_sign(black_box(MESSAGE)).unwrap());
    sample(name, "verify", || {
        pk.verify(black_box(MESSAGE), black_box(&sig)).unwrap()
    });
    assert!(pk.verify(b"wrong message", &sig).is_err());
    sizes(
        name,
        pk.as_slice().len(),
        sk.as_slice().len(),
        sig.as_ref().len(),
    );
}

fn main() {
    let name = std::env::args()
        .nth(1)
        .expect("pass a scheme from README.md");
    println!("scheme,operation,median_us,p95_us");
    match name.as_str() {
        "ml87" => ml(&name),
        "slh256s" => slh(&name),
        "xmss256" => xmss::<pq_xmss::XmssMtSha2_40_8_256>(&name),
        "xmss256-d4" => xmss::<pq_xmss::XmssMtSha2_40_4_256>(&name),
        "xmss192-d4" => xmss::<pq_xmss::XmssMtSha2_40_4_192>(&name),
        "xmss192" => xmss::<pq_xmss::XmssMtSha2_40_8_192>(&name),
        "hss-rust" => rust_hss(&name),
        _ => panic!("unknown scheme {name}"),
    }
}
