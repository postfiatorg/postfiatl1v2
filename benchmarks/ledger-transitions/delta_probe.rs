// Isolated NFT state postcondition only. Never use this as transaction authorization.
use postfiat_types::{LedgerState, NftDefinition};
use std::{hint::black_box, time::Instant};
const CHAIN: &str = "postfiat-synthetic";
fn main() {
    let name = if cfg!(feature = "keyed-ledger") {
        "keyed"
    } else {
        "default"
    };
    let issuer = format!("pf{}", "1".repeat(40));
    let buyer = format!("pf{}", "2".repeat(40));
    println!("layout,rows,iteration,clone_mutate_ns,full_ns,local_ns");
    for n in [100u64, 1000, 10000, 50000] {
        let mut parent = LedgerState::default();
        let mut ids = Vec::new();
        for serial in 1..=n {
            let mut nft =
                NftDefinition::new(CHAIN, &issuer, "SYNTH", serial, &issuer, "ab".repeat(48))
                    .unwrap();
            nft.flags = postfiat_types::NFT_FLAG_TRANSFERABLE;
            let id = nft.nft_id.clone();
            parent.nfts_by_id.insert(id.clone(), nft);
            parent.used_nft_serials.insert(id.clone(), 1);
            ids.push(id);
        }
        parent.validate_nft_state(CHAIN).unwrap();
        for i in 0..=20 {
            let id = &ids[(i * 7919) % ids.len()];
            let t = Instant::now();
            let mut candidate = black_box(&parent).clone();
            candidate.nfts_by_id.get_mut(id).unwrap().owner = buyer.clone();
            let copy = t.elapsed();
            // Only the owner of one existing entry can change, by construction.
            // Compare the entire NFT postcondition to rechecking that row.
            let check = |full: bool| {
                let t = Instant::now();
                let result = if full {
                    black_box(&candidate).validate_nft_state(CHAIN)
                } else {
                    black_box(&candidate)
                        .nfts_by_id
                        .get(id)
                        .unwrap()
                        .validate_for_chain(CHAIN)
                };
                black_box(result).unwrap();
                t.elapsed()
            };
            let (full, local) = if i % 2 == 0 {
                (check(true), check(false))
            } else {
                let l = check(false);
                (check(true), l)
            };
            if i > 0 {
                println!(
                    "{name},{n},{i},{},{},{}",
                    copy.as_nanos(),
                    full.as_nanos(),
                    local.as_nanos()
                );
            }
            if i == 0 {
                // A second copy in the legacy store breaks global uniqueness.
                let mut duplicate = candidate.clone();
                duplicate
                    .nfts
                    .push(candidate.nfts_by_id.get(id).unwrap().clone());
                assert!(duplicate
                    .nfts_by_id
                    .get(id)
                    .unwrap()
                    .validate_for_chain(CHAIN)
                    .is_ok());
                assert!(duplicate.validate_nft_state(CHAIN).is_err());
            }
            candidate.nfts_by_id.get_mut(id).unwrap().owner.clear();
            assert!(candidate.validate_nft_state(CHAIN).is_err());
            assert!(candidate
                .nfts_by_id
                .get(id)
                .unwrap()
                .validate_for_chain(CHAIN)
                .is_err());
        }
    }
}
