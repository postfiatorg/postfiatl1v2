//! SHA3-384 over a file (the cost of the store's HMAC envelope, which hashes the payload once).
use sha3::{Digest, Sha3_384};
fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).expect("file")).expect("read");
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let mut hasher = Sha3_384::new();
        hasher.update(&bytes);
        let digest = hasher.finalize();
        println!("{} bytes {:.1} ms {:02x}", bytes.len(), started.elapsed().as_secs_f64() * 1e3, digest[0]);
    }
}
