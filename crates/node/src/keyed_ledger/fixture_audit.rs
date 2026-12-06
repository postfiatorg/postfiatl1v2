//! Re-execute existing batch fixtures through their normal dispatchers.
//! The environment switch allows cost/count tests to keep their original workload.
use crate::*;
use postfiat_state_engine::{bare_root, wrap, Config, Engine, Limits, Origin};
use postfiat_types::keyed_ledger::entries;
use std::cell::Cell;

thread_local! { static INSIDE: Cell<bool> = const { Cell::new(false) }; }

pub(crate) struct Run;
impl Drop for Run {
    fn drop(&mut self) {
        INSIDE.with(|inside| inside.set(false));
    }
}
pub(crate) fn begin() -> Option<Run> {
    if std::env::var_os("POSTFIAT_TEST_LEDGER_DIFFERENTIAL").is_some()
        && !INSIDE.with(|v| v.replace(true))
    {
        return Some(Run);
    }
    None
}

pub(crate) fn reload(ledger: &LedgerState) -> LedgerState {
    let rows = entries(ledger).unwrap();
    let chain = b"node-fixture";
    let config = Config::new(
        Origin {
            chain_id: chain.to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(chain, &[0; 48], 1, &bare_root(&rows).unwrap()).unwrap(),
        },
        Limits {
            record: 128 << 20,
            stage: 256 << 20,
            // This cap includes the entire test process, including proof parameters.
            resident: 16usize << 30,
            leases: 2,
            disk_reserve: 0,
        },
        &[0; 32],
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine");
    let verify = |_: &postfiat_state_engine::View, _: &[u8]| {
        Err(io::Error::other("unexpected fixture block"))
    };
    drop(Engine::create(&path, config.clone(), rows.into_iter(), verify, None).unwrap());
    let db = Engine::open(&path, config, verify, None).unwrap();
    super::restore_ledger(&db.view().unwrap()).unwrap().0
}
pub(crate) fn equal(original: &LedgerState, restored: &LedgerState) {
    assert_eq!(
        super::full_root(original).unwrap(),
        super::full_root(restored).unwrap()
    );
}

/// Record only operation labels, once per process, after the two executions agree.
pub(crate) fn record_kinds(batch: &impl serde::Serialize) {
    use std::{
        collections::BTreeSet,
        io::Write,
        sync::{LazyLock, Mutex},
    };
    let Some(path) = std::env::var_os("POSTFIAT_TEST_LEDGER_KIND_LOG") else {
        return;
    };
    static SEEN: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Default::default);
    let value = serde_json::to_value(batch).unwrap();
    let mut seen = SEEN.lock().unwrap();
    for (field, rows) in value.as_object().unwrap() {
        let Some(rows) = rows.as_array() else {
            continue;
        };
        for row in rows {
            let kind = row
                .get("kind")
                .and_then(|s| s.as_str())
                .or_else(|| {
                    row.pointer("/unsigned/operation/operation")
                        .and_then(|s| s.as_str())
                })
                .or_else(|| row.pointer("/unsigned/operation").and_then(|s| s.as_str()))
                .or_else(|| row.pointer("/operation/kind").and_then(|s| s.as_str()))
                .unwrap_or(field);
            let label = format!("{field}/{kind}");
            if seen.insert(label.clone()) {
                writeln!(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(&path)
                        .unwrap(),
                    "{label}"
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn archived_pq_hop_matches_after_authenticated_ledger_reload() {
    let mut genesis = Genesis::new_with_validator_count(crate::pq_payment_fixture::CHAIN_ID, 6);
    genesis.consensus_v2_activation_height = Some(1000);
    assert_eq!(
        genesis_hash(&genesis),
        crate::pq_payment_fixture::GENESIS_HASH
    );
    let batch = ShieldedActionBatch::new(
        "engine-fixture",
        vec![ShieldedAction::PqFixtureHop {
            payment_hex: bytes_to_hex(include_bytes!(
                "../../../../tools/pft-binius-shielded-pq/payments/tx_hop1.bin"
            )),
        }],
    );
    let mut ledger = LedgerState::new(Vec::new());
    let mut restored = reload(&ledger);
    let mut shielded = crate::pq_payment_fixture::genesis_shielded_state(&genesis).unwrap();
    let mut other_shielded = shielded.clone();
    let run = |ledger: &mut LedgerState, shielded: &mut ShieldedState| {
        execute_shielded_batch(
            &genesis,
            ledger,
            shielded,
            &batch,
            10,
            AssetExecutionCompatibility::strict(),
            false,
            None,
            &GovernanceState::new(6),
            false,
        )
    };
    let receipts = run(&mut ledger, &mut shielded);
    assert_eq!(receipts, run(&mut restored, &mut other_shielded));
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(shielded, other_shielded);
    equal(&ledger, &restored);
}
