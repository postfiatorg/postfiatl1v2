#![no_main]

#[no_mangle]
pub extern "C" fn main() -> i32 {
    let bytes = sp1_zkvm::io::read_vec();
    let inputs = serde_cbor::from_slice(&bytes).expect("Helios mainnet inputs");
    let (prior, header) = ethereum_beacon_header_program::verify(&inputs)
        .expect("invalid Ethereum Beacon transition");
    sp1_zkvm::io::commit_slice(&header.public_values(&prior));
    0
}
