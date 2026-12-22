//! Prepare the independently governed Solana handoff for the voting workload.
use super::{write, Result};
use postfiat_node::{
    create_vault_bridge_route_profile_governance, init_chain_from_genesis_file,
    GenesisFaucetKeyTarget, InitFromGenesisFileOptions, VaultBridgeRouteProfileGovernanceOptions,
};
use postfiat_types::{
    solana_deposit_route_binding, Account, AssetDefinition, Genesis, GovernanceActionBatch,
    VaultBridgeRouteProfileV1,
};
use std::{fs, path::Path};

pub(super) fn prepare(
    dir: &Path,
    genesis: &Genesis,
    genesis_hash: &str,
    names: &[String],
    height: u64,
) -> Result<GovernanceActionBatch> {
    let draft = dir.join("route-draft");
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: draft.clone(),
            node_id: "validator-0".into(),
            genesis_file: dir.join("genesis.json"),
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(dir.join("workload-faucet.json")),
    )?;
    let faucet: Account = serde_json::from_slice(&fs::read(draft.join("faucet_account.json"))?)?;
    let root = faucet.root_authority.ok_or("expected a root faucet")?;
    write(
        dir,
        "workload-faucet-public.json",
        &serde_json::json!({
            "address": faucet.address, "public_key_hex": root.root_public_key_hex
        }),
    )?;
    let mut route: VaultBridgeRouteProfileV1 =
        serde_json::from_str(include_str!("../../testdata/solana-bridge/profile.json"))?;
    route.asset_id =
        AssetDefinition::new(&genesis.chain_id, &faucet.address, "TEST", 1, 6)?.asset_id;
    route.activation_height = height;
    let pins = route.solana.as_mut().ok_or("missing public Solana pins")?;
    if std::env::args().nth(2).as_deref() == Some("--policy") {
        load_ranks(pins, 5)?;
        // Synthetic predecessor immediately before three archived epochs.
        pins.anchor.epoch -= 1;
        pins.anchor_slot -= pins.slots_per_epoch;
        pins.safety.as_mut().unwrap().window_blocks = 1;
    }
    pins.route_binding = solana_deposit_route_binding(
        &genesis.chain_id,
        genesis_hash,
        &route.route_id,
        &pins.genesis_hash,
        &route.vault_address,
    )?;
    write(dir, "solana-route.json", &route)?;
    write(
        dir,
        "solana-handoff.json",
        &serde_json::json!({
            "profile_hash":route.profile_hash()?, "proof_kind":postfiat_types::SOLANA_HANDOFF_PROOF,
            "proof":include_bytes!("../../testdata/solana-bridge/handoff.groth16").as_slice(),
            "public_values":include_bytes!("../../testdata/solana-bridge/handoff.values").as_slice(),
        }),
    )?;
    let batch =
        create_vault_bridge_route_profile_governance(VaultBridgeRouteProfileGovernanceOptions {
            data_dir: draft.clone(),
            validators: names.to_vec(),
            support: names.to_vec(),
            veto_until_height: 0,
            profile_file: dir.join("solana-route.json"),
            tier4_finality_bootstrap_file: None,
            amendment_file: draft.join("amendment.json"),
            batch_file: draft.join("batch.json"),
        })?;
    fs::remove_dir_all(draft)?;
    Ok(batch)
}

/// Take only the public anchor and its witness from an archived Solana route.
pub(super) fn load_ranks(pins: &mut postfiat_types::SolanaRoutePins, index: usize) -> Result<()> {
    let path = std::env::args_os()
        .nth(index)
        .ok_or("supply two public Solana pin files")?;
    let ranked: postfiat_types::SolanaRoutePins = serde_json::from_slice(&fs::read(path)?)?;
    if ranked
        .safety
        .as_ref()
        .is_none_or(|s| s.ranked_keys_hex.len() < 642 * 112)
    {
        return Err("expected a full ranked table".into());
    }
    pins.genesis_hash = ranked.genesis_hash;
    pins.slots_per_epoch = ranked.slots_per_epoch;
    pins.epoch_warmup = ranked.epoch_warmup;
    pins.anchor_slot = ranked.anchor_slot;
    pins.anchor = ranked.anchor;
    pins.safety = ranked.safety;
    postfiat_execution::verify_solana_anchor(pins, "fixture", 4096)?;
    Ok(())
}

/// Preset heights for the isolated timer exercise. These directories only
/// contain the public inputs read by the renewal path.
pub(super) fn timers(dir: &Path, g: &Genesis, initial: &GovernanceActionBatch) -> Result<()> {
    use postfiat_types::{ChainTipState, PolicyCutover, VaultBridgeRouteProfileRecordV1};
    let mut s = g.initial_governance();
    s.policy_cutover = Some(PolicyCutover {
        height: 11,
        parent: "ab".repeat(48),
        pending: Default::default(),
        renewal_disabled: false,
        payouts_disabled: false,
    });
    let mut route = initial.vault_bridge_route_profile_activations[0].clone();
    let pins = route.profile.solana.as_mut().unwrap();
    pins.safety.as_mut().unwrap().window_blocks = 1440;
    route.profile.expires_at_height = 20_000;
    route.amendment.kind = postfiat_types::vault_bridge_route_amendment_kind(&route.profile)?;
    let row = VaultBridgeRouteProfileRecordV1::new_for_replay(&route, 5431)?;
    s.vault_bridge_route_profiles.push(row);
    for h in [6869, 6870, 6871, 6934, 6935] {
        let path = dir.join(format!("timer-{h}"));
        fs::create_dir(&path)?;
        let store = postfiat_storage::NodeStore::try_new(path)?;
        store.write_genesis(g)?;
        store.write_governance(&s)?;
        store.write_chain_tip(&ChainTipState {
            schema: "postfiat-chain-tip-v1".into(),
            chain_id: g.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(g),
            protocol_version: g.protocol_version,
            height: h,
            block_hash: format!("{h:096x}"),
            state_root: "cd".repeat(48),
            ordered_batch_count: h,
            receipt_count: 0,
            history_base_height: 0,
        })?;
    }
    Ok(())
}
