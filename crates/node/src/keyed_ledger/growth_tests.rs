//! Component timings on synthetic accounts. Run explicitly on a scratch disk.
use postfiat_state_engine::{
    bare_root, wrap, Block, Change, Config, Engine, Hash, Limits, Origin, View,
};
use postfiat_storage::PreparedLedger;
use postfiat_types::{
    keyed_ledger::{LedgerRecord, Rows},
    Account, LedgerState,
};
use sha3::{Digest, Sha3_384};
use std::{hint::black_box, io, time::Instant};

const SIZES: [u64; 3] = [1, 1_000_000, 5_000_000];

fn address(index: u64) -> String {
    format!("pf{index:040x}")
}

fn account_row(index: u64, balance: u64) -> (Vec<u8>, Vec<u8>) {
    let mut rows = Rows::new();
    Account::new(address(index), balance, None)
        .write_rows(1, &mut rows)
        .expect("encode account");
    assert_eq!(rows.len(), 1);
    rows.into_iter().next().expect("account row")
}

fn one_write(height: u64) -> Change {
    let (key, value) = account_row(0, height + 1);
    Change::Put(key, value)
}

// A synthetic engine transition. The fixture supplies the expected wrapped root.
fn fixture_transition(parent: &View, evidence: &[u8]) -> io::Result<Block> {
    let root: Hash = evidence
        .try_into()
        .map_err(|_| io::Error::other("invalid fixture root"))?;
    let height = parent.height() + 1;
    Ok(Block {
        height,
        parent: parent.id(),
        id: Sha3_384::digest(height.to_be_bytes()).into(),
        version: 1,
        prior: parent.checkpoint(),
        due: true,
        signed_root: Some(root),
        receipts: vec![],
        changes: vec![one_write(height)],
    })
}

#[test]
#[ignore = "preloads 5 million rows, writes roughly 1.2 GB on TMPDIR"]
fn synthetic_account_storage_growth() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    for count in SIZES {
        let start = Instant::now();
        let genesis_root = bare_root((0..count).map(|index| account_row(index, 1)))?;
        let origin = Origin {
            chain_id: b"growth".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(b"growth", &[0; 48], 1, &genesis_root)?,
        };
        let mut sorted: Vec<(Hash, u64)> = (0..count)
            .map(|index| {
                // S4 path tag 3 followed by the namespace-1 account key.
                let mut hash = Sha3_384::new();
                hash.update([3, 1]);
                hash.update(address(index));
                (hash.finalize().into(), index)
            })
            .collect();
        sorted.sort_unstable();
        let config = Config::new(
            origin,
            Limits {
                record: 1 << 20,
                stage: 16 << 20,
                resident: 24usize << 30,
                leases: 8,
                disk_reserve: 2 << 30,
            },
            &[0; 32],
        )?;
        let path = scratch.path().join(count.to_string());
        let mut store = Engine::create_sorted(
            &path,
            config,
            sorted.into_iter().map(|(_, index)| account_row(index, 1)),
            fixture_transition,
            None,
        )?;
        assert_eq!(store.view()?.rows(), count);
        println!("PRELOAD {count} {:.3}", start.elapsed().as_secs_f64());
        for height in 1u64..=32 {
            let start = Instant::now();
            let root = store.preview_wrapped_root(1, vec![one_write(height)])?;
            let preview = start.elapsed();
            let start = Instant::now();
            let id = Sha3_384::digest(height.to_be_bytes()).into();
            store.submit(height, id, &root)?;
            let submit = start.elapsed();
            assert_eq!(store.verify_durable_tip()?, (height, id, root));
            println!(
                "SAMPLE {count} {height} {} {}",
                preview.as_micros(),
                submit.as_micros()
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "constructs and serializes up to 5 million accounts"]
fn synthetic_execution_collection_growth() {
    for count in SIZES {
        let mut ledger = LedgerState::empty();
        for index in 0..count {
            ledger.accounts.push(Account::new(address(index), 1, None));
        }
        let _parent = postfiat_types::keyed_ledger::Mirror::new(&mut ledger).unwrap();
        let last = address(count - 1);
        for trial in 1..=3 {
            let start = Instant::now();
            let mut candidate = black_box(&ledger).clone();
            let clone = start.elapsed();
            let start = Instant::now();
            assert!(black_box(&candidate).account(black_box(&last)).is_some());
            let search = start.elapsed();
            let start = Instant::now();
            assert_eq!(black_box(&candidate), black_box(&ledger));
            let equality = start.elapsed();
            let start = Instant::now();
            candidate.accounts[count as usize - 1].balance += 1;
            black_box(&candidate);
            let write = start.elapsed();
            drop(candidate);
            let start = Instant::now();
            let supply = crate::native_pft_live_total(
                black_box(&ledger),
                &postfiat_types::ShieldedState::empty(),
            )
            .unwrap();
            assert_eq!(supply, u128::from(count));
            println!("SUPPLY {count} {trial} {}", start.elapsed().as_nanos());
            let start = Instant::now();
            let prepared = PreparedLedger::new(&ledger);
            let prepare = start.elapsed();
            let status = prepared
                .as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_else(|| "ok".into());
            println!(
                "COLLECTION {count} {trial} {} {} {} {} {} {status}",
                clone.as_nanos(),
                search.as_nanos(),
                equality.as_nanos(),
                prepare.as_nanos(),
                write.as_nanos()
            );
        }
    }
}

// Time the actual v3 envelope with the same ledger projection and a changing
// history prefix. This isolates records outside the ledger-row commitment.
#[test]
#[ignore = "times v3 hashing with up to 100,000 synthetic nullifiers"]
fn unchanged_shielded_suffix_growth() -> io::Result<()> {
    use crate::{genesis_hash, Genesis, GovernanceState};
    use postfiat_storage::OrderedHistoryCommitment;
    use postfiat_types::{BridgeState, ShieldedState};
    let mut genesis = Genesis::new_with_validator_count("ledger-envelope-growth", 6);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    let governance = GovernanceState::new(6);
    let mut ledger = LedgerState::empty();
    let _mirror = postfiat_types::keyed_ledger::Mirror::new(&mut ledger)?;
    let wrapped = super::wrapped_ledger_root(&genesis, &ledger)?;
    for count in [0, 1_000, 100_000] {
        let mut shielded = ShieldedState::empty();
        shielded.nullifiers = (0..count).map(|i| format!("{i:096x}")).collect();
        let mut history =
            OrderedHistoryCommitment::genesis(&genesis.chain_id, &genesis_hash(&genesis), 1)?;
        for height in 1..=5 {
            history = history.append(&format!("{height:096x}"))?;
            let start = Instant::now();
            black_box(crate::state_commitment::ordered_history_state_root(
                &genesis,
                &governance,
                &ledger,
                &history,
                &shielded,
                &BridgeState::empty(),
                Some(&wrapped),
            )?);
            println!(
                "SHIELDED_SUFFIX {count} {height} {}",
                start.elapsed().as_nanos()
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "measures cross-record issued-custody and typed asset validation"]
fn issued_validation_growth() {
    use postfiat_types::{AssetDefinition, ShieldedState, TrustLine};
    let issuer = "issuer";
    let chain = "issued-validation-growth";
    let asset = AssetDefinition::new(chain, issuer, "USD", 1, 2).unwrap();
    for count in [1, 1_000, 100_000] {
        let mut ledger = LedgerState::empty();
        ledger.asset_definitions.push(asset.clone());
        ledger.trustlines.extend(
            (0..count)
                .map(|i| TrustLine::new(address(i), issuer, &asset.asset_id, 100, 0).unwrap()),
        );
        let _mirror = postfiat_types::keyed_ledger::Mirror::new(&mut ledger).unwrap();
        let shielded = ShieldedState::empty();
        for trial in 1..=3 {
            ledger.trustlines[0].balance = trial;
            let start = Instant::now();
            ledger.validate_asset_state(chain).unwrap();
            let asset_check = start.elapsed();
            let start = Instant::now();
            super::validation::check_issued_caps(&ledger, &shielded).unwrap();
            let caps = start.elapsed();
            let start = Instant::now();
            assert_eq!(
                postfiat_execution::issued_asset_supply(&ledger, &asset.asset_id).unwrap(),
                trial
            );
            println!(
                "ISSUED_VALIDATION {count} {trial} {} {} {}",
                asset_check.as_nanos(),
                caps.as_nanos(),
                start.elapsed().as_nanos()
            );
        }
    }
}
