#[cfg(test)]
#[path = "../../../../types/test_support/validator_registrations.rs"]
mod registrations;

use super::*;
use postfiat_crypto_provider::{
    hex_to_bytes,
    signature::{keygen, sign, SignatureKeyPair},
};
use postfiat_types::{
    root_accounts::ChainHash,
    validator_profile::{Approval, ValidatorBinding},
    Genesis,
};
use std::os::unix::fs::DirBuilderExt;

fn sign_request(key: &SignatureKeyPair, request: &Value) -> Result<String> {
    assert_eq!(request["public_key_hex"], bytes_to_hex(&key.public_key));
    assert_eq!(request["scheme"], key.scheme.algorithm_id());
    Ok(bytes_to_hex(&sign(
        key.scheme,
        &key.private_key,
        &hex_to_bytes(request["context_hex"].as_str().unwrap())?,
        &hex_to_bytes(request["message_hex"].as_str().unwrap())?,
    )?))
}

#[test]
fn public_action_commands_assemble_signed_changes_and_batch() -> Result<()> {
    let mut genesis = Genesis::new_with_validator_count("validator-action-test", 4);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (council, keys) = registrations::register(&mut genesis)?;
    let root = env::temp_dir().join(format!(
        "validator-action-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::DirBuilder::new().mode(0o700).create(&root)?;
    let data = root.join("node");
    let genesis_file = root.join("genesis.json");
    fs::write(&genesis_file, serde_json::to_vec(&genesis)?)?;
    postfiat_node::init_from_genesis_file(postfiat_node::InitFromGenesisFileOptions {
        data_dir: data.clone(),
        node_id: "validator-0".into(),
        genesis_file,
    })?;
    let command = |parts: &[&str]| {
        let mut args = vec![data.display().to_string()];
        args.extend(parts.iter().map(|s| s.to_string()));
        run(&args)
    };
    let store = NodeStore::new(&data);
    let domain = postfiat_execution::genesis_hash(&genesis);
    let profile = genesis.validator_profile.as_ref().unwrap();
    let change_file = root.join("change.json");
    let path = change_file.to_str().unwrap();
    let write = |value: &Value| fs::write(&change_file, serde_json::to_vec(value).unwrap());
    let approve = |mut change: Value| -> Result<Value> {
        write(&change)?;
        let requests = command(&["requests", path])?;
        let request = &requests["requests"][0];
        assert_eq!(request["field"], "governance");
        change["governance"] = json!([Approval {
            position: 0,
            signature: sign_request(&council, request)?
        }]);
        write(&change)?;
        command(&["assemble", path])
    };
    let replacement = keygen(ACTIVE)?;
    // A committed rotation activates at H4. At H2, retirement for H5 must
    // use the H4 roster for both its previous digest and readiness digest.
    let mut rotation = command(&[
        "rotate",
        "4",
        "validator-0",
        &bytes_to_hex(&replacement.public_key),
    ])?;
    write(&rotation)?;
    let requests = command(&["requests", path])?;
    for request in requests["requests"].as_array().unwrap() {
        let field = request["field"].as_str().unwrap();
        let key = match field {
            "replacement_proof" => &replacement,
            "fallback_approval" => &keys[0].1,
            _ => panic!("unexpected rotation proof"),
        };
        rotation[field] = json!(sign_request(key, request)?);
    }
    let pending: ValidatorChange =
        serde_json::from_value(approve(rotation)?["validator_change"].clone())?;
    let mut state = store.read_governance()?;
    state.validator_changes = vec![pending];
    state.profile_governance_nonce = 1;
    store.write_governance(&state)?;
    let mut tip = store.read_chain_tip()?;
    tip.height = 1;
    store.write_chain_tip(&tip)?;
    let retirement = command(&["retire", "5"])?;
    let later = profile.epoch_at(&state.validator_changes, 4)?;
    assert_eq!(
        retirement["previous_roster"],
        bytes_to_hex(&later.digest(ChainHash::Sha3_384)?),
        "pending rotation roster"
    );
    approve(retirement)?;
    state.validator_changes.clear();
    state.profile_governance_nonce = 0;
    store.write_governance(&state)?;
    let remove = command(&["remove", "3", "validator-3"])?;
    assert_eq!(
        approve(remove)?["validator_change"]["change"]["kind"],
        "remove"
    );
    let a = keygen(ACTIVE)?;
    let e = keygen(EMERGENCY)?;
    let l = keygen(EMERGENCY)?;
    let binding = ValidatorBinding {
        validator_id: "validator-4".into(),
        vote_key: bytes_to_hex(&a.public_key),
        emergency_key: bytes_to_hex(&e.public_key),
        link_key: bytes_to_hex(&l.public_key),
    };
    let binding_file = root.join("binding.json");
    fs::write(&binding_file, serde_json::to_vec(&binding)?)?;
    let mut admit = command(&["admit", "3", binding_file.to_str().unwrap()])?;
    write(&admit)?;
    let requests = command(&["requests", path])?;
    for req in requests["requests"].as_array().unwrap() {
        let field = req["field"].as_str().unwrap();
        let key: &SignatureKeyPair = match field {
            "vote_proof" => &a,
            "emergency_proof" => &e,
            "link_proof" => &l,
            _ => panic!("unknown admission field"),
        };
        admit["change"][field] = json!(sign_request(key, req)?);
    }
    assert_eq!(
        approve(admit)?["validator_change"]["change"]["kind"],
        "admit"
    );
    let members: Vec<_> = profile
        .validators
        .iter()
        .map(|r| (r.binding.validator_id.clone(), r.binding.vote_key.clone()))
        .collect();
    let ids: Vec<_> = members.iter().map(|(id, _)| id.clone()).collect();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        domain.clone(),
        genesis.protocol_version,
        1,
        3,
        100,
        members,
        ACTIVE,
    )?;
    let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
        policy: postfiat_types::FastPayRecoveryPolicyV1 {
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 3,
            max_validity_blocks: 5,
            max_recovery_blocks: 5,
            retired_schemes: Default::default(),
        },
        committee,
    };
    let batch = postfiat_node::unsigned_fastpay_recovery_governance_batch(
        &genesis,
        payload,
        ids.clone(),
        ids,
        0,
    )?;
    write(&serde_json::to_value(batch)?)?;
    let prep = command(&["governance-batch-approval", path])?;
    let req = &prep["requests"][0];
    let mut signed = prep["batch"].clone();
    signed["profile_approval"]["signatures"] = json!([Approval {
        position: 0,
        signature: sign_request(&council, req)?
    }]);
    write(&signed)?;
    let checked: GovernanceActionBatch =
        serde_json::from_value(command(&["assemble-batch", path])?)?;
    postfiat_types::validator_profile::verify_batch_approval(
        &genesis, &domain, &state, &checked, 2,
    )?;
    fs::remove_dir_all(root)?;
    Ok(())
}
