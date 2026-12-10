//! Loopback checkpoint committee and its locally approved registration.
use super::{signer_file, Result};
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature::keygen};
use postfiat_types::{
    validator_profile::ACTIVE, FastSwapChainDomainV1, FastSwapCommitteeDomainV1,
    FastSwapCommitteeRootV1, FastSwapCommitteeV1, FastSwapGovernanceBootstrapPayloadV1,
    FastSwapGovernanceBootstrapV1, FastSwapOpaqueHashV1, FastSwapValidatorV1, Genesis,
    GovernanceActionBatch,
};
use std::path::Path;

pub(super) fn configure(dir: &Path, genesis: &mut Genesis) -> Result<FastSwapCommitteeV1> {
    let mut validators = Vec::new();
    for index in 0..genesis.validator_count {
        let id = format!("validator-{index}");
        let key = keygen(ACTIVE)?;
        signer_file(dir, &format!("{id}-checkpoint.json"), &id, &key)?;
        validators.push(FastSwapValidatorV1 {
            validator_id: id,
            public_key: key.public_key.clone(),
        });
    }
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1::ZERO,
                protocol_version: genesis.protocol_version,
            },
            fastswap_schema_version: 2,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: 6,
            quorum: 5,
        },
        validators,
    };
    committee.domain.committee_root = committee.computed_root().map_err(|e| format!("{e:?}"))?;
    let fixture: Genesis = serde_json::from_str(include_str!(
        "../../testdata/external-lane-genesis/genesis.json"
    ))?;
    let mut lanes = fixture
        .external_lanes
        .ok_or("fixture requires a source lane")?;
    let policy = &mut lanes[0].policy;
    policy.committee_epoch = 1;
    policy.committee_root = format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0));
    policy.lock_contract_address = format!("0x{}", "1a".repeat(20));
    policy.token_address = format!("0x{}", "2b".repeat(20));
    policy.lock_runtime_code_hash = format!(
        "0x{}",
        bytes_to_hex(&postfiat_bridge::ethereum_keccak256(b"local-lock"))
    );
    policy.token_runtime_code_hash = format!(
        "0x{}",
        bytes_to_hex(&postfiat_bridge::ethereum_keccak256(b"local-token"))
    );
    policy.exports_enabled = true;
    genesis.external_lanes = Some(lanes);
    genesis.external_lane_export_root_activation_height = Some(1);
    Ok(committee)
}

pub(super) fn bootstrap(
    genesis: &Genesis,
    hash: &str,
    mut committee: FastSwapCommitteeV1,
    activation_height: u64,
) -> Result<GovernanceActionBatch> {
    committee.domain.chain.genesis_hash = FastSwapOpaqueHashV1(
        hex_to_bytes(hash)?
            .try_into()
            .map_err(|_| "genesis hash width")?,
    );
    let names: Vec<_> = committee
        .validators
        .iter()
        .map(|v| v.validator_id.clone())
        .collect();
    let payload = FastSwapGovernanceBootstrapPayloadV1 {
        issuer_approvals: vec![],
        committee,
        asset_rules: vec![],
        policies: vec![],
        activation_height,
    };
    let id = payload.bootstrap_id().map_err(|e| format!("{e:?}"))?;
    let kind = format!(
        "{}{}",
        postfiat_types::FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
        bytes_to_hex(&id.0)
    );
    let domain = postfiat_consensus_cobalt::CobaltDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: hash.into(),
        protocol_version: genesis.protocol_version,
    };
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
        &domain,
        &postfiat_consensus_cobalt::EssentialSubsetConfig::all_of(names.clone()),
        &kind,
        postfiat_types::FASTSWAP_SCHEMA_VERSION_V1,
        names,
    )?;
    Ok(
        postfiat_node::build_governance_action_batch_with_fastswap_bootstraps(
            genesis,
            vec![FastSwapGovernanceBootstrapV1 { amendment, payload }],
        )?,
    )
}

/// Root over the public ML slots at the next height of this rehearsal.
pub(super) fn next_committee_root(data_dir: &Path) -> Result<String> {
    let store = postfiat_storage::NodeStore::new(data_dir);
    let mut committee = store
        .read_ledger()?
        .fastswap_committees
        .pop()
        .ok_or("no installed committee")?;
    let profile = store
        .read_genesis()?
        .validator_profile
        .ok_or("expected profile")?;
    let epoch = profile.epoch_at(
        &store.read_governance()?.validator_changes,
        store
            .read_chain_tip()?
            .height
            .checked_add(1)
            .ok_or("tip overflow")?,
    )?;
    committee.validators = epoch
        .members
        .into_iter()
        .map(|member| {
            Ok(FastSwapValidatorV1 {
                validator_id: member.validator_id,
                public_key: hex_to_bytes(&member.vote_key)?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(bytes_to_hex(
        &committee.computed_root().map_err(|e| format!("{e:?}"))?.0,
    ))
}
