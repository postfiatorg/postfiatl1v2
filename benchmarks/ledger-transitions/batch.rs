// Standalone experiment. No changes to any library, no transaction admission.
use postfiat_types::{AssetDefinition, LedgerState, TrustLine};
use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;
use std::time::Instant;
const CHAIN: &str = "postfiat-synthetic";

// The generator supplies the original loop and the specialized function.
include!("generated.inc");

fn fixture(n: usize) -> LedgerState {
    let mut ledger = LedgerState::default();
    let issuer = format!("pf{}", "f".repeat(40));
    let asset = AssetDefinition::new(CHAIN, &issuer, "USD", 1, 6).unwrap();
    let id = asset.asset_id.clone();
    ledger.asset_definitions.push(asset);
    for i in 1..=n {
        let mut line = TrustLine::new(format!("pf{i:040x}"), &issuer, &id, 1000, 0).unwrap();
        line.authorized = true;
        line.balance = 100;
        ledger.trustlines.push(line);
    }
    ledger
}

fn run(parent: &LedgerState, trial: usize, local: bool) -> (u128, LedgerState) {
    let start = Instant::now();
    let mut state = black_box(parent).clone();
    state.validate_asset_state(CHAIN).unwrap();
    let n = state.trustlines.len();
    for k in 0..10 {
        let a = ((10 * trial + k) * 7919) % n;
        let b = (a + n / 2) % n;
        if local {
            specialized(&mut state, a, b).unwrap();
        } else {
            state.trustlines[a].balance = state.trustlines[a].balance.checked_sub(7).unwrap();
            state.trustlines[b].balance = state.trustlines[b].balance.checked_add(7).unwrap();
            reference(black_box(&state)).unwrap();
        }
        black_box(&state);
    }
    state.validate_asset_state(CHAIN).unwrap();
    (start.elapsed().as_nanos(), state)
}

fn main() {
    println!("rows,trial,first,reference_ns,specialized_ns");
    for n in [100usize, 1000, 10000, 50000] {
        let parent = fixture(n);
        for i in 0..=12 {
            let (a, b) = if i % 2 == 0 {
                (run(&parent, i, false), run(&parent, i, true))
            } else {
                let b = run(&parent, i, true);
                (run(&parent, i, false), b)
            };
            assert_eq!(a.1, b.1);
            if i != 0 {
                let first = if i % 2 == 0 {
                    "reference"
                } else {
                    "specialized"
                };
                println!("{n},{i},{first},{},{}", a.0, b.0);
            }
        }
    }
}
