#![no_main]

#[no_mangle]
pub extern "C" fn main() -> i32 {
    let witness = serde_cbor::from_slice(&sp1_zkvm::io::read_vec()).expect("Arc refund witness");
    let values = postfiat_pfusdc_proofs::verify_arc_refund_v1(&witness).expect("invalid Arc cancellation");
    sp1_zkvm::io::commit_slice(&values);
    0
}
