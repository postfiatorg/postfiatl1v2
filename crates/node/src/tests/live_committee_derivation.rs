//! Does reading the validator set from the governed active set change the
//! committee of any block already on a chain?
//!
//! Before this branch the live consensus v2 context, the owned lane and the
//! FastSwap control signer read the genesis validator names
//! (`validator-0 .. validator-{n-1}`) with their keys from the node's
//! registry, and a proposer chose vote targets from the committed active set.
//! Now all of them read the governed active set with every registry update
//! due at the block's height applied, which is what block replay checks each
//! certificate against.
//!
//! This walks a store's blocks the way `verify_blocks` does and, at every
//! height, compares the two derivations: ids, keys and the consensus v2
//! domain. It is ignored by default; point it at an imported snapshot:
//!
//! ```text
//! PFTL_COMMITTEE_COMPARE_DATA_DIR=/path/to/imported/store \
//!   cargo test -p postfiat-node --lib live_committee_derivation -- --ignored --nocapture
//! ```

use super::*;
use crate::block_replay_wallet::{
    activate_validator_registry_updates_for_height, backfill_legacy_validator_registry_records,
    update_governance_for_certificate_replay, RegistryReplayPolicy,
};

fn keys_for(
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<Vec<(String, String)>> {
    validators
        .iter()
        .map(|id| {
            let record = validator_registry_record(registry, id)?;
            Ok((id.clone(), record.public_key_hex.clone()))
        })
        .collect()
}

fn v2_domain(
    genesis: &Genesis,
    epoch: u64,
    keys: &[(String, String)],
) -> postfiat_types::ConsensusV2Domain {
    let set = postfiat_ordering_fast::ConsensusV2ValidatorSet::try_new(
        keys.iter()
            .map(
                |(validator_id, public_key_hex)| postfiat_ordering_fast::ConsensusV2Validator {
                    validator_id: validator_id.clone(),
                    public_key_hex: public_key_hex.clone(),
                },
            )
            .collect(),
    )
    .expect("validator set");
    postfiat_ordering_fast::consensus_v2_domain(
        genesis.chain_id.clone(),
        genesis_hash(genesis),
        genesis.protocol_version,
        epoch,
        &set,
    )
}

#[test]
#[ignore = "reads a store named by PFTL_COMMITTEE_COMPARE_DATA_DIR"]
fn live_committee_derivation_old_and_new_agree_on_every_block() {
    let Ok(data_dir) = std::env::var("PFTL_COMMITTEE_COMPARE_DATA_DIR") else {
        panic!("set PFTL_COMMITTEE_COMPARE_DATA_DIR to an imported store");
    };
    let store = NodeStore::new(PathBuf::from(data_dir));
    let genesis = store.read_genesis().expect("genesis");
    let blocks = store.read_blocks().expect("blocks");
    let archive = store.read_batch_archive().expect("archive");
    let governance_now = store.read_governance().expect("governance");
    assert!(
        read_history_checkpoint_state_optional(&store)
            .expect("checkpoint")
            .is_none(),
        "this walk starts at block 1; the store must not be pruned"
    );
    let live_registry =
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))
            .expect("live registry");
    let mut registry = read_validator_registry_replay_base(&store).expect("replay base registry");
    let mut governance = GovernanceState::new(genesis.validator_count);
    let mut applied = HashSet::new();
    let genesis_names = local_validator_ids(genesis.validator_count).expect("genesis names");

    println!(
        "chain {} genesis validators {} blocks {} registry updates {}",
        genesis.chain_id,
        genesis.validator_count,
        blocks.blocks.len(),
        governance_now.validator_registry_updates.len()
    );
    for update in &governance_now.validator_registry_updates {
        println!(
            "registry update {} op {} activation_height {} previous {:?} new {:?}",
            update.update_id,
            update.operation,
            update.activation_height,
            validator_registry_update_previous_validators(update),
            validator_registry_update_new_validators(update)
        );
    }

    let mut compared = 0u64;
    let mut v2_compared = 0u64;
    let mut previous_keys: Option<Vec<(String, String)>> = None;
    for block in &blocks.blocks {
        let height = block.header.height;
        // Old proposer targets: the committed active set at the tip below.
        let committed_ids = active_validator_ids(&governance).expect("committed ids");
        activate_validator_registry_updates_for_height(
            &genesis,
            &mut registry,
            &mut governance,
            &mut applied,
            block,
            RegistryReplayPolicy::Historical,
        )
        .expect("activate due updates");
        // New: the set block replay checks this block's certificate against.
        let new_ids = active_validator_ids(&governance).expect("new ids");
        backfill_legacy_validator_registry_records(
            &mut registry,
            &live_registry,
            &new_ids,
            &format!("block {height} comparison"),
        )
        .expect("backfill");
        let new_keys = keys_for(&registry, &new_ids).expect("new keys");
        // Old: genesis names with keys from the same registry.
        let old_keys = keys_for(&registry, &genesis_names).expect("old keys");
        assert_eq!(new_ids, genesis_names, "block {height}: set differs");
        assert_eq!(
            committed_ids, new_ids,
            "block {height}: proposer targets differ"
        );
        assert_eq!(new_keys, old_keys, "block {height}: keys differ");
        if previous_keys.as_ref() != Some(&new_keys) {
            println!("block {height}: committee {new_keys:?}");
        }
        previous_keys = Some(new_keys.clone());
        if consensus_v2_active_at(&genesis, height) {
            let epoch = 1 + governance
                .validator_registry_updates
                .iter()
                .filter(|update| update.activation_height < height)
                .count() as u64;
            let new_domain = v2_domain(&genesis, epoch, &new_keys);
            let old_domain = v2_domain(&genesis, epoch, &old_keys);
            assert_eq!(new_domain, old_domain, "block {height}: v2 domain differs");
            let commit = block
                .header
                .consensus_v2_commit
                .as_ref()
                .expect("v2 block carries a commit");
            let set = postfiat_ordering_fast::ConsensusV2ValidatorSet::try_new(
                new_keys
                    .iter()
                    .map(|(validator_id, public_key_hex)| {
                        postfiat_ordering_fast::ConsensusV2Validator {
                            validator_id: validator_id.clone(),
                            public_key_hex: public_key_hex.clone(),
                        }
                    })
                    .collect(),
            )
            .expect("set");
            postfiat_ordering_fast::verify_consensus_v2_commit(
                &new_domain,
                &set,
                commit,
                &postfiat_ordering_fast::ConsensusV2QcGraph::default(),
                postfiat_types::consensus_v2_timeout_qc_merge_activation_height(
                    &genesis,
                    &governance,
                ),
            )
            .unwrap_or_else(|error| panic!("block {height}: commit under new set: {error}"));
            v2_compared += 1;
        }
        let entry = archive
            .find(&block.header.batch_kind, &block.header.batch_id)
            .expect("archived payload");
        update_governance_for_certificate_replay(
            &mut governance,
            &registry,
            &genesis,
            block,
            entry,
        )
        .expect("certificate governance replay");
        compared += 1;
    }
    println!(
        "compared {compared} blocks ({v2_compared} consensus v2 commits verified under the new set): old and new derivations agree at every height"
    );
}
