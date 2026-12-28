//! Prepare and check public validator actions against a local chain tip.
use postfiat_crypto_provider::bytes_to_hex;
use postfiat_storage::NodeStore;
use postfiat_types::{
    validator_profile::{
        roster_digest, verify_batch_approval, Change, GovernanceBatchApproval, ValidatorBinding,
        ValidatorChange, ACTIVE, EMERGENCY, GOVERNANCE_CONTEXT, REGISTRATION_CONTEXT,
    },
    GovernanceActionBatch,
};
use serde_json::{json, Value};
use std::{env, error::Error, fs, io, path::Path};

const HELP: &str = "\
validator-profile-action DATA_DIR rotate FIRST_EFFECTIVE VALIDATOR_ID NEW_PUBLIC_KEY_HEX
validator-profile-action DATA_DIR retire FIRST_EFFECTIVE [CANCEL_PENDING_NONCE]
validator-profile-action DATA_DIR admit FIRST_EFFECTIVE BINDING_JSON
validator-profile-action DATA_DIR remove FIRST_EFFECTIVE VALIDATOR_ID
validator-profile-action DATA_DIR governance-batch-approval UNSIGNED_BATCH_JSON
validator-profile-action DATA_DIR assemble-batch SIGNED_BATCH_JSON
validator-profile-action DATA_DIR requests CHANGE_JSON
validator-profile-action DATA_DIR assemble SIGNED_CHANGE_JSON

All outputs are public JSON. Sign each requests entry using its scheme, context and message.
For rotate, attach replacement_proof and fallback_approval before requesting council signatures.
For admit, attach the requested proofs inside change before requesting council signatures.
For batch approval, attach signatures to batch.profile_approval.signatures and use assemble-batch.
Attach council signatures in position order. Assemble checks the complete action at the next height.
The resulting JSON is a governance batch for the existing certified-round command.";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn read_public<T: serde::de::DeserializeOwned>(path: &str) -> Result<T> {
    let file = fs::File::open(Path::new(path))?;
    if file.metadata()?.len() > 16 * 1024 * 1024 {
        return Err("validator action exceeds the input limit".into());
    }
    Ok(serde_json::from_reader(file)?)
}

fn run(args: &[String]) -> Result<Value> {
    let (data, action) = args.split_first().ok_or(HELP)?;
    let store = NodeStore::try_new_read_only(data)?;
    let genesis = store.read_genesis()?;
    let profile = genesis
        .validator_profile
        .as_ref()
        .ok_or("validator profile required")?;
    let hash = genesis.root_account_hash.ok_or("chain hash required")?;
    let domain = postfiat_execution::genesis_hash(&genesis);
    let tip = store.read_chain_tip()?;
    if tip.genesis_hash != domain {
        return Err("chain tip and genesis differ".into());
    }
    let governance = store.read_governance()?;
    if store.read_chain_tip()? != tip {
        return Err("chain tip changed while reading governance".into());
    }
    let height = tip.height.checked_add(1).ok_or("height exhausted")?;
    let epoch = profile.epoch_at(&governance.validator_changes, height)?;
    let nonce = governance
        .profile_governance_nonce
        .checked_add(1)
        .ok_or("nonce exhausted")?;
    let template = |effective: &str, mut change: Change| -> Result<Value> {
        let first_effective = effective.parse()?;
        if first_effective <= height {
            return Err("first-effective height must follow inclusion".into());
        }
        let scheduled = profile.epoch_before_change(
            &governance.validator_changes,
            height,
            first_effective,
            &change,
        )?;
        if let Change::Retire {
            readiness_digest, ..
        } = &mut change
        {
            *readiness_digest = bytes_to_hex(&roster_digest(hash, EMERGENCY, &scheduled.members)?);
        }
        let change = ValidatorChange {
            nonce,
            first_effective,
            previous_roster: bytes_to_hex(&scheduled.digest(hash)?),
            change,
            replacement_proof: None,
            fallback_approval: None,
            governance: Vec::new(),
        };
        change.signing_body(&domain)?;
        Ok(serde_json::to_value(change)?)
    };
    let cmd: Vec<_> = action.iter().map(String::as_str).collect();
    match cmd.as_slice() {
        ["rotate", effective, id, key] => {
            if epoch.scheme != ACTIVE || !epoch.members.iter().any(|m| m.validator_id == *id) {
                return Err("rotation requires a registered active-scheme validator".into());
            }
            template(
                effective,
                Change::Rotate {
                    validator_id: (*id).into(),
                    new_vote_key: (*key).into(),
                },
            )
        }
        ["retire", effective, cancel @ ..] if cancel.len() <= 1 && epoch.scheme == ACTIVE => {
            template(
                effective,
                Change::Retire {
                    readiness_digest: String::new(),
                    cancel_rotation_nonce: cancel.first().map(|n| n.parse()).transpose()?,
                },
            )
        }
        ["admit", effective, file] => {
            let binding: ValidatorBinding = read_public(file)?;
            if binding.vote_key.is_empty() == (epoch.scheme == ACTIVE) {
                return Err("admission vote key differs from the active suite".into());
            }
            template(
                effective,
                Change::Admit {
                    binding: Box::new(binding),
                    vote_proof: None,
                    emergency_proof: String::new(),
                    link_proof: String::new(),
                },
            )
        }
        ["remove", effective, id] => {
            if !epoch.members.iter().any(|m| m.validator_id == *id) {
                return Err("validator is not on the roster".into());
            }
            template(
                effective,
                Change::Remove {
                    validator_id: (*id).into(),
                },
            )
        }
        ["governance-batch-approval", file] => {
            let mut batch: GovernanceActionBatch = read_public(file)?;
            if batch.profile_approval.is_some() || batch.validator_change.is_some() {
                return Err("expected an unsigned governance batch".into());
            }
            postfiat_node::verify_governance_action_batch_id(&genesis, &batch)?;
            let witness = GovernanceBatchApproval {
                nonce,
                inclusion_height: height,
                signatures: vec![],
            };
            let requests=profile.governance.iter().enumerate().map(|(position,m)|{
                Ok(json!({"field":"signatures","position":position,"id":m.member_id,"scheme":EMERGENCY.algorithm_id(),
                    "public_key_hex":m.public_key,"context_hex":bytes_to_hex(GOVERNANCE_CONTEXT),
                    "message_hex":bytes_to_hex(&witness.signing_message(&genesis,&domain,&batch,&m.member_id)?)}))
            }).collect::<Result<Vec<_>>>()?;
            batch.profile_approval = Some(witness);
            Ok(
                json!({"batch":batch,"governance_threshold":profile.governance_threshold,"requests":requests}),
            )
        }
        ["assemble-batch", file] => {
            let batch: GovernanceActionBatch = read_public(file)?;
            postfiat_node::verify_governance_action_batch_id(&genesis, &batch)?;
            verify_batch_approval(&genesis, &domain, &governance, &batch, height)?;
            Ok(serde_json::to_value(batch)?)
        }
        ["requests", file] => {
            let change: ValidatorChange = read_public(file)?;
            let epoch = profile.epoch_before_change(
                &governance.validator_changes,
                height,
                change.first_effective,
                &change.change,
            )?;
            let previous_roster = bytes_to_hex(&epoch.digest(hash)?);
            if change.nonce != nonce
                || change.first_effective <= height
                || change.previous_roster != previous_roster
            {
                return Err(
                    "change does not match the next committed nonce, height and roster".into(),
                );
            }
            let mut requests = vec![];
            let body = change.signing_body(&domain)?;
            let mut request_proof = |slot,
                                     key: &str,
                                     scheme,
                                     field: &str,
                                     id: &str,
                                     proof: Option<&str>|
             -> Result<()> {
                let mut msg = body.clone();
                msg.push(slot);
                let key_bytes = postfiat_crypto_provider::hex_to_bytes(key)?;
                postfiat_crypto_provider::signature::validate_public_key(scheme, &key_bytes)?;
                if let Some(signature) = proof.filter(|s| !s.is_empty()) {
                    postfiat_crypto_provider::signature::verify(
                        scheme,
                        &key_bytes,
                        REGISTRATION_CONTEXT,
                        &msg,
                        &postfiat_crypto_provider::hex_to_bytes(signature)?,
                    )?;
                } else {
                    requests.push(json!({"field":field,"id":id,"scheme":scheme.algorithm_id(),"public_key_hex":key,"context_hex":bytes_to_hex(REGISTRATION_CONTEXT),"message_hex":bytes_to_hex(&msg)}));
                }
                Ok(())
            };
            match &change.change {
                Change::Rotate {
                    validator_id,
                    new_vote_key,
                } => {
                    let member = epoch
                        .members
                        .iter()
                        .find(|m| &m.validator_id == validator_id)
                        .ok_or("unknown validator")?;
                    request_proof(
                        0,
                        new_vote_key,
                        ACTIVE,
                        "replacement_proof",
                        validator_id,
                        change.replacement_proof.as_deref(),
                    )?;
                    request_proof(
                        2,
                        &member.emergency_key,
                        EMERGENCY,
                        "fallback_approval",
                        validator_id,
                        change.fallback_approval.as_deref(),
                    )?;
                }
                Change::Admit {
                    binding,
                    vote_proof,
                    emergency_proof,
                    link_proof,
                } => {
                    if epoch.scheme == ACTIVE {
                        request_proof(
                            0,
                            &binding.vote_key,
                            ACTIVE,
                            "vote_proof",
                            &binding.validator_id,
                            vote_proof.as_deref(),
                        )?;
                    } else if !binding.vote_key.is_empty() || vote_proof.is_some() {
                        return Err(
                            "retired suite admission must omit the vote key and proof".into()
                        );
                    }
                    request_proof(
                        2,
                        &binding.emergency_key,
                        EMERGENCY,
                        "emergency_proof",
                        &binding.validator_id,
                        Some(emergency_proof),
                    )?;
                    request_proof(
                        3,
                        &binding.link_key,
                        EMERGENCY,
                        "link_proof",
                        &binding.validator_id,
                        Some(link_proof),
                    )?;
                }
                Change::Retire { .. } | Change::Remove { .. } => {}
            }
            if requests.is_empty() {
                for (position, member) in profile.governance.iter().enumerate() {
                    requests.push(json!({"field":"governance","position":position,"id":member.member_id,
                        "scheme":EMERGENCY.algorithm_id(),"public_key_hex":member.public_key,"context_hex":bytes_to_hex(GOVERNANCE_CONTEXT),
                        "message_hex":bytes_to_hex(&change.approval_message(&domain,&member.member_id)?)}));
                }
            }
            Ok(
                json!({"genesis_hash":domain,"inclusion_height":height,"governance_threshold":profile.governance_threshold,"requests":requests}),
            )
        }
        ["assemble", file] => {
            let change: ValidatorChange = read_public(file)?;
            change.check_with_nonce(
                &genesis,
                &domain,
                &governance.validator_changes,
                height,
                governance.profile_governance_nonce,
            )?;
            let mut batch = GovernanceActionBatch::new("", vec![]);
            batch.validator_change = Some(change);
            batch.batch_id = postfiat_node::validator_change_batch_id(&genesis, &batch)?;
            Ok(serde_json::to_value(batch)?)
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    serde_json::to_writer_pretty(io::stdout().lock(), &run(&args)?)?;
    println!();
    Ok(())
}

#[cfg(test)]
#[path = "validator_profile_action/tests.rs"]
mod tests;
