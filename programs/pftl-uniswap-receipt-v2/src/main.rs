#![no_main]

use postfiat_pftl_uniswap_proofs::v2::ExportProofInput;

#[no_mangle]
pub extern "C" fn main() -> i32 {
    let input: ExportProofInput =
        serde_cbor::from_slice(&sp1_zkvm::io::read_vec()).expect("versioned export proof input");
    sp1_zkvm::io::commit_slice(&input.verify().expect("authenticated export proof values"));
    0
}
