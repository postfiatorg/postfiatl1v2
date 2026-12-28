//! Rehearsal validity and measurements on the same paths used by the validator.
use super::*;

pub(super) fn rehearsal_genesis(dir: &Path) -> Genesis {
    init_consensus_v2(InitConsensusV2Options {
        data_dir: dir.into(),
        chain_id: pq_payment_fixture::CHAIN_ID.into(),
        node_id: "validator-0".into(),
        validator_count: 6,
        activation_height: 1000,
        storage_activation_height: None,
    })
    .unwrap();
    NodeStore::new(dir).read_genesis().unwrap()
}
