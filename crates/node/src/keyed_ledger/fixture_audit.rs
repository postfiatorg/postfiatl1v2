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
    let empty = ShieldedState::empty();
    let scan = crate::block_replay_wallet::scan_native_pft_supply(original, &empty);
    let indexed = native_pft_supply_breakdown(restored, &empty);
    assert_eq!(
        scan.map_err(|e| e.to_string()),
        indexed.map_err(|e| e.to_string())
    );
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

#[test]
fn bridge_pause_resume_and_empty_heartbeat_match_after_engine_reload() -> io::Result<()> {
    let mut genesis = Genesis::new_with_validator_count("ledger-engine-fixtures", 6);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    genesis.consensus_v2_activation_height = Some(1);
    genesis.heartbeat_block_activation_height = Some(1);
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        root_accounts: genesis.root_account_hash.is_some(),
        account_verification_units: genesis.account_verification_units,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        fastpay_compact_filings: genesis.root_account_hash.is_some()
            && genesis.fastpay_compact_recovery_activation_height.is_some(),
    };
    let heartbeat = postfiat_mempool_dag::build_heartbeat_batch(&domain, 4)
        .unwrap()
        .batch;
    let domain_id = "fixture".to_owned();
    let actions = [
        BridgeAction::Domain(postfiat_types::BridgeDomainAction {
            domain_id: domain_id.clone(),
            name: "local fixture".into(),
            source_chain: "source".into(),
            target_chain: "target".into(),
            bridge_id: "local".into(),
            door_account: "door".into(),
            inbound_cap: 100,
            outbound_cap: 100,
        }),
        BridgeAction::Pause(postfiat_types::BridgePauseAction {
            domain_id: domain_id.clone(),
            paused: true,
        }),
        BridgeAction::Pause(postfiat_types::BridgePauseAction {
            domain_id,
            paused: false,
        }),
    ];
    let governance = GovernanceState::new(6);
    let shielded = ShieldedState::empty();
    let history = postfiat_storage::OrderedHistoryCommitment::genesis(
        &genesis.chain_id,
        &domain.genesis_hash,
        genesis.protocol_version,
    )?;
    let run = |mut ledger: LedgerState| -> io::Result<_> {
        let mut bridge = BridgeState::empty();
        let mut history = history.clone();
        let mut observations = Vec::new();
        for (index, action) in actions.iter().enumerate() {
            let batch =
                BridgeActionBatch::new(format!("fixture-bridge-{index}"), vec![action.clone()]);
            let receipts = execute_bridge_batch(
                &genesis,
                &mut bridge,
                &batch,
                0,
                &ValidatorRegistry { validators: vec![] },
            );
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
            history = history.append(&batch.batch_id)?;
            observations.push((
                receipts,
                replicated_state_root_v2(
                    &genesis,
                    &governance,
                    &ledger,
                    &history,
                    &shielded,
                    &bridge,
                )?,
            ));
        }
        crate::mempool_proposals::require_heartbeat_batch_allowed(&genesis, &heartbeat, 4)?;
        let heartbeat_receipts = crate::execution_actions::execute_transparent_batch_with_orchard(
            &genesis,
            &governance,
            &mut ledger,
            &heartbeat,
            4,
            AssetExecutionCompatibility::strict(),
            &[],
        );
        assert!(heartbeat_receipts.is_empty());
        let heartbeat_root = replicated_state_root_v2(
            &genesis,
            &governance,
            &ledger,
            &history.append(&heartbeat.batch_id)?,
            &shielded,
            &bridge,
        )?;
        Ok((observations, heartbeat_receipts, heartbeat_root))
    };
    let ledger = LedgerState::empty();
    let other = reload(&ledger);
    assert_eq!(run(ledger)?, run(other)?);
    Ok(())
}
