#![no_main]

use pfusdc_arc_ingress_program::{verify_arc_header_sync_v1, ArcHeaderSyncWitnessV1};

#[no_mangle]
pub extern "C" fn main() -> i32 {
    let witness: ArcHeaderSyncWitnessV1 =
        serde_cbor::from_slice(&sp1_zkvm::io::read_vec()).expect("Arc header sync witness");
    sp1_zkvm::io::commit_slice(&verify_arc_header_sync_v1(&witness).expect("Arc header finality"));
    0
}
