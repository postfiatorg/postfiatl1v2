// Cost of postconditions only on a synthetic, prevalidated asset ledger.
// Both slots already resolved. No authorization, fee, settlement or commit.
use postfiat_types::{AssetDefinition, LedgerState, TrustLine};
use std::{hint::black_box, time::Instant};
const CHAIN: &str = "postfiat-synthetic";
fn main() {
    let issuer = format!("pf{}", "f".repeat(40));
    println!("layout,rows,iteration,clone_mutate_ns,full_ns,local_ns");
    for n in [100usize, 1000, 10000, 50000] {
        let mut parent = LedgerState::default();
        let asset = AssetDefinition::new(CHAIN, &issuer, "USD", 1, 6).unwrap();
        let asset_id = asset.asset_id.clone();
        parent.asset_definitions.push(asset);
        for i in 1..=n {
            let mut row =
                TrustLine::new(format!("pf{i:040x}"), &issuer, &asset_id, 1000, 0).unwrap();
            row.authorized = true;
            row.balance = 100;
            parent.trustlines.push(row);
        }
        parent.validate_asset_state(CHAIN).unwrap();
        parent.validate_nav_state(CHAIN).unwrap();
        for i in 0..=20 {
            let a = (i * 7919) % n;
            let b = (a + n / 2) % n;
            let t = Instant::now();
            let mut candidate = black_box(&parent).clone();
            candidate.trustlines[a].balance -= 1;
            candidate.trustlines[b].balance += 1;
            let copy = t.elapsed();
            let all = |l: &LedgerState| {
                l.validate_asset_state(CHAIN)
                    .and_then(|_| l.validate_nav_state(CHAIN))
            };
            let two = |l: &LedgerState| {
                l.trustlines[a]
                    .validate()
                    .and_then(|_| l.trustlines[b].validate())
            };
            let check = |full: bool| {
                let t = Instant::now();
                let l = black_box(&candidate);
                black_box(if full { all(l) } else { two(l) }).unwrap();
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
                    "lines,{n},{i},{},{},{}",
                    copy.as_nanos(),
                    full.as_nanos(),
                    local.as_nanos()
                );
            }
            // Without a valid parent the local result can be wrong.
            if i == 0 {
                let mut invalid = candidate.clone();
                invalid.trustlines[b + 1].balance = 1001;
                assert!(two(&invalid).is_ok() && all(&invalid).is_err());
                let mut duplicate = candidate.clone();
                duplicate.trustlines.push(candidate.trustlines[a].clone());
                assert!(two(&duplicate).is_ok() && all(&duplicate).is_err());
            }
            candidate.trustlines[b].balance = 1001;
            assert!(all(&candidate).is_err() && two(&candidate).is_err());
        }
    }
}
