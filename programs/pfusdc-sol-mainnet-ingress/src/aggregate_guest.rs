#![no_main]
use pfusdc_sol_ingress_program::shards;
use sha2::{Digest, Sha256};

sp1_zkvm::entrypoint!(main);

// HashableKey::hash_u32() of the pinned pfusdc-sol-delta-shard ELF.
const LEAF_KEY: [u32; 8] = [960272448, 381326715, 1985246472, 193751667, 1124613667, 690708325, 1152522130, 1493538735];

pub fn main() {
    let frames = sp1_zkvm::io::read_vec();
    for journal in shards::frames(&frames).expect("invalid shard frames") {
        sp1_zkvm::lib::verify::verify_sp1_proof(&LEAF_KEY, &Sha256::digest(journal).into());
    }
    let header = sp1_zkvm::io::read_vec();
    let values = shards::aggregate(&header, &frames).expect("invalid deposit or partial sums");
    sp1_zkvm::io::commit_slice(&values.encode());
}
