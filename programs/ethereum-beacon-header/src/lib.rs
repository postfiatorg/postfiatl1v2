//! Mainnet Beacon finality only. Applications prove state and logs on PFTL.
use alloy_primitives::B256;
use helios_consensus_core::{
    apply_finality_update, apply_update, types::LightClientStore, verify_finality_update,
    verify_update,
};
use sp1_helios_primitives::types::ProofInputs;
use tree_hash::TreeHash;

#[path = "../../../crates/bridge/src/ethereum_beacon.rs"]
pub mod ethereum_beacon;
use ethereum_beacon::{BeaconAnchor, BeaconHeader};

pub const MAINNET_GENESIS_VALIDATORS_ROOT: B256 = B256::new([
    0x4b, 0x36, 0x3d, 0xb9, 0x4e, 0x28, 0x61, 0x20, 0xd7, 0x6e, 0xb9, 0x05, 0x34, 0x0f, 0xdd, 0x4e,
    0x54, 0xbf, 0xe9, 0xf0, 0x6b, 0xf3, 0x3f, 0xf6, 0xcf, 0x5a, 0xd2, 0x7f, 0x51, 0x1b, 0xfe, 0x95,
]);
const MAX_UPDATES: usize = 8;

pub fn verify(inputs: &ProofInputs) -> Result<(BeaconAnchor, BeaconHeader), String> {
    if inputs.genesis_root != MAINNET_GENESIS_VALIDATORS_ROOT
        || inputs.updates.len() > MAX_UPDATES
        || !inputs.contract_storage.is_empty()
        || inputs.expected_current_slot != *inputs.finality_update.signature_slot()
    {
        return Err("invalid Ethereum mainnet header inputs".into());
    }
    require_mainnet_forks(&inputs.forks)?;
    // The verifier reconstructs these three public fields from its pinned anchor.
    let prior = BeaconAnchor {
        slot: inputs.store.finalized_header.beacon().slot,
        beacon_root: inputs
            .store
            .finalized_header
            .beacon()
            .tree_hash_root()
            .into(),
        sync_committee_root: inputs.store.current_sync_committee.tree_hash_root().into(),
    };
    // Only authenticated header and committee enter verification. In particular,
    // never inherit witness next committee, best update or participation counters.
    let mut store = LightClientStore {
        finalized_header: inputs.store.finalized_header.clone(),
        optimistic_header: inputs.store.finalized_header.clone(),
        current_sync_committee: inputs.store.current_sync_committee.clone(),
        ..Default::default()
    };
    for update in &inputs.updates {
        verify_update(
            update,
            inputs.expected_current_slot,
            &store,
            inputs.genesis_root,
            &inputs.forks,
        )
        .map_err(|e| format!("invalid Helios committee update: {e}"))?;
        apply_update(&mut store, update);
    }
    verify_finality_update(
        &inputs.finality_update,
        inputs.expected_current_slot,
        &store,
        inputs.genesis_root,
        &inputs.forks,
    )
    .map_err(|e| format!("invalid Helios finality update: {e}"))?;
    apply_finality_update(&mut store, &inputs.finality_update);
    let final_slot = store.finalized_header.beacon().slot;
    // A finalized checkpoint may resolve to the most recent occupied block
    // before an epoch boundary when that boundary slot was skipped. Helios
    // authenticates the checkpoint root; monotonicity is the invariant.
    if final_slot <= prior.slot {
        return Err("Ethereum mainnet finalized checkpoint did not canonically advance".into());
    }
    let execution = store
        .finalized_header
        .execution()
        .map_err(|_| "finalized Ethereum mainnet header has no execution payload".to_string())?;
    Ok((
        prior,
        BeaconHeader {
            finalized: BeaconAnchor {
                slot: final_slot,
                beacon_root: store.finalized_header.beacon().tree_hash_root().into(),
                sync_committee_root: store.current_sync_committee.tree_hash_root().into(),
            },
            block_number: *execution.block_number(),
            state_root: (*execution.state_root()).into(),
            receipts_root: (*execution.receipts_root()).into(),
            parent_hash: (*execution.parent_hash()).into(),
        },
    ))
}

fn require_mainnet_forks(f: &helios_consensus_core::types::Forks) -> Result<(), String> {
    let expected = [
        (&f.genesis, 0, [0x00, 0, 0, 0x00]),
        (&f.altair, 74_240, [0x01, 0, 0, 0x00]),
        (&f.bellatrix, 144_896, [0x02, 0, 0, 0x00]),
        (&f.capella, 194_048, [0x03, 0, 0, 0x00]),
        (&f.deneb, 269_568, [0x04, 0, 0, 0x00]),
        (&f.electra, 364_032, [0x05, 0, 0, 0x00]),
        (&f.fulu, 411_648, [0x06, 0, 0, 0x00]),
    ];
    if expected.iter().any(|(fork, epoch, version)| {
        fork.epoch != *epoch || fork.fork_version.as_slice() != version
    }) {
        return Err("Helios fork schedule does not match Ethereum mainnet".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_json() -> serde_json::Value {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../pfusdc-eth-mainnet-ingress/tests/fixtures/mainnet-deposit.json"
        ))
        .unwrap();
        raw["helios"].clone()
    }

    fn fixture() -> ProofInputs {
        serde_json::from_value(fixture_json()).unwrap()
    }

    #[test]
    fn rejects_forged_execution_payload_fields() {
        for field in ["receipts_root", "state_root", "parent_hash"] {
            let mut json = fixture_json();
            json["finality_update"]["finalized_header"]["execution"][field] =
                serde_json::json!(format!("0x{}", "55".repeat(32)));
            let inputs: ProofInputs = serde_json::from_value(json).unwrap();
            assert!(verify(&inputs).is_err());
        }
    }

    #[test]
    fn archived_mainnet_finality_commits_both_execution_roots() {
        let inputs = fixture();
        let (prior, header) = verify(&inputs).unwrap();
        assert!(prior.slot < header.finalized.slot);
        assert_eq!(header.finalized.slot, 14_861_312);
        assert_eq!(header.block_number, 25_624_516);
        assert_eq!(header.public_values(&prior).len(), 283);
        assert_eq!(
            B256::from(header.parent_hash),
            alloy_primitives::b256!(
                "35e77f3ac064f6dad7fbf9a855bf2c0d011a4a7f15db7076c131cf053e99b66c"
            )
        );
        assert_eq!(
            B256::from(header.state_root),
            alloy_primitives::b256!(
                "85ce18c8a71a74a3130d2fb5e80ffb180cd5ad8711797eac19f5593e1c831070"
            )
        );
        assert_eq!(
            B256::from(header.receipts_root),
            alloy_primitives::b256!(
                "d3f3992e94c1a7197a8155e65fa41b0f704ce9b5a5807bbc51c4426e45e901a4"
            )
        );
    }

    #[test]
    fn rejects_wrong_network_and_substituted_committee() {
        let mut inputs = fixture();
        inputs.genesis_root = B256::ZERO;
        assert!(verify(&inputs).is_err());
        inputs.genesis_root = MAINNET_GENESIS_VALIDATORS_ROOT;
        inputs.store.current_sync_committee = inputs.updates[0].next_sync_committee().clone();
        assert!(verify(&inputs).is_err());
    }
}
