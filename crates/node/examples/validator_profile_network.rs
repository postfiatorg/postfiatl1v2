//! Generate a disposable six-member genesis and signed governance batches.
use postfiat_crypto_provider::{
    bytes_to_hex,
    signature::{keygen, sign, SignatureKeyPair},
};
use postfiat_types::{
    root_accounts::ChainHash, validator_profile::*, Genesis, GovernanceActionBatch,
};
use serde::Serialize;
use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};
use zeroize::Zeroizing;
#[path = "validator_profile_network/lane.rs"]
mod lane;
#[path = "validator_profile_network/solana.rs"]
mod solana;
#[path = "../../types/test_support/validator_registrations.rs"]
mod validator_registrations;
#[path = "validator_profile_network/vault.rs"]
mod vault;
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn write(dir: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(name))?;
    file.write_all(&Zeroizing::new(serde_json::to_vec_pretty(value)?))?;
    Ok(())
}
fn signer_file(dir: &Path, name: &str, validator_id: &str, key: &SignatureKeyPair) -> Result<()> {
    #[derive(Serialize)]
    struct Key<'a> {
        node_id: &'a str,
        algorithm_id: &'a str,
        public_key_hex: String,
        private_key_hex: &'a str,
    }
    #[derive(Serialize)]
    struct File<'a> {
        validators: [Key<'a>; 1],
    }
    let secret = Zeroizing::new(bytes_to_hex(&key.private_key));
    write(
        dir,
        name,
        &File {
            validators: [Key {
                node_id: validator_id,
                algorithm_id: key.scheme.algorithm_id(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: &secret,
            }],
        },
    )
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("next-committee-root") {
        let data_dir = std::env::args_os()
            .nth(2)
            .ok_or("supply the local node directory")?;
        println!("{}", lane::next_committee_root(Path::new(&data_dir))?);
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("vault-facts") {
        let arguments = std::env::args().skip(2).collect::<Vec<_>>();
        println!("{}", vault::facts(&arguments)?);
        return Ok(());
    }
    let output = std::env::args_os()
        .nth(1)
        .ok_or("supply a fresh directory for the local network")?;
    let dir = Path::new(&output);
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let mut g = Genesis::for_new_chain("postfiat-profile-compact-local", 6);
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.consensus_v2_activation_height = Some(1);
    g.compact_vote_activation_height = Some(1);
    g.heartbeat_block_activation_height = Some(1);
    g.atomic_swap_activation_height = Some(1);
    let mode = std::env::args().nth(2);
    let policy_fixture = mode.as_deref() == Some("--policy");
    if policy_fixture {
        g.validator_count = std::env::args()
            .nth(4)
            .ok_or("missing member count")?
            .parse()?;
        if g.validator_count != 6 {
            return Err("policy rehearsal requires six seats".into());
        }
    }
    let keyed_testnet = policy_fixture || mode.as_deref() == Some("--keyed-testnet");
    if keyed_testnet {
        if let Some(chain_id) = std::env::args().nth(3) {
            g.chain_id = chain_id;
        }
        g.ledger_engine_activation_height = Some(1);
        g.ledger_engine_row_version = Some(1);
        g.ordered_history_v2_activation_height = Some(1);
        g.replicated_state_v2_activation_height = Some(0);
        g.governance_bft_quorum_v1_activation_height = Some(1);
        g.consensus_v2_timeout_qc_merge_activation_height = Some(1);
        g.fastpay_recovery_v2_activation_height = Some(1);
        g.block_clock_activation_height = Some(1);
        g.orchard_ingress_binding_v1_activation_height = Some(1);
        g.bridge_verification_activation_height = Some(1);
        g.orchard_aware_bridge_claim_activation_height = Some(1);
        g.pfusdc_source_series_activation_height = Some(1);
        g.native_supply_atoms = Some(100_000_000_000_000_000);
    }
    let short_lane = mode.as_deref() == Some("--external-lane");
    let full_workload = mode.as_deref() == Some("--external-lane-extended-ml");
    let lane_committee = match mode.as_deref() {
        None | Some("--keyed-testnet"|"--policy") => None,
        Some("--external-lane" | "--external-lane-extended" | "--external-lane-extended-ml") => Some(lane::configure(dir, &mut g)?),
        Some(_) => {
            return Err(
                "expected --keyed-testnet, --external-lane, --external-lane-extended or --external-lane-extended-ml after the output directory"
                    .into(),
            )
        }
    };
    let (gov, account_gov, keys) = validator_registrations::register_with_account_governor(&mut g)?;
    signer_file(dir, "council-0-governance.json", "council-0", &gov)?;
    if let Some(account_gov) = &account_gov {
        signer_file(
            dir,
            "account-governor-0-governance.json",
            "account-governor-0",
            account_gov,
        )?;
    }
    let profile = g.validator_profile.as_ref().ok_or("missing profile")?;
    for (m, (active, emergency, link)) in profile.validators.iter().zip(&keys) {
        let id = &m.binding.validator_id;
        for (role, key) in [("active", active), ("emergency", emergency), ("link", link)] {
            signer_file(dir, &format!("{id}-{role}.json"), id, key)?;
        }
    }
    write(dir, "genesis.json", &g)?;
    let chain = postfiat_execution::genesis_hash(&g);
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        account_verification_units: None,
        chain_id: g.chain_id.clone(),
        genesis_hash: chain.clone(),
        protocol_version: g.protocol_version,
        root_accounts: true,
        fastpay_compact_filings: false,
    };
    for height in 1..=12 {
        let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)?.batch;
        write(dir, &format!("heartbeat-{height}.json"), &batch)?;
    }
    if policy_fixture {
        for i in [3, 4] {
            let replacement = keygen(ACTIVE)?;
            signer_file(
                dir,
                &format!("validator-{i}-replacement.json"),
                &format!("validator-{i}"),
                &replacement,
            )?;
        }
    }
    let hash = g.root_account_hash.unwrap();
    let mut history = vec![];
    let next = keygen(ACTIVE)?;
    signer_file(dir, "validator-0-new.json", "validator-0", &next)?;
    for (nonce, included, effective) in [(1, 2, 4), (3, 6, if full_workload { 129 } else { 8 })] {
        let epoch = profile.epoch_at(&history, included)?;
        let change = if nonce == 1 {
            Change::Rotate {
                validator_id: "validator-0".into(),
                new_vote_key: bytes_to_hex(&next.public_key),
            }
        } else {
            Change::Retire {
                cancel_rotation_nonce: None,
                readiness_digest: bytes_to_hex(&roster_digest(hash, EMERGENCY, &epoch.members)?),
            }
        };
        let mut change = ValidatorChange {
            nonce,
            first_effective: effective,
            previous_roster: bytes_to_hex(&epoch.digest(hash)?),
            change,
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        };
        if nonce == 1 {
            let msg = change.signing_body(&chain)?;
            change.replacement_proof = Some(bytes_to_hex(&sign(
                ACTIVE,
                &next.private_key,
                REGISTRATION_CONTEXT,
                &[msg.as_slice(), &[0]].concat(),
            )?));
            change.fallback_approval = Some(bytes_to_hex(&sign(
                EMERGENCY,
                &keys[0].1.private_key,
                REGISTRATION_CONTEXT,
                &[msg.as_slice(), &[2]].concat(),
            )?));
        }
        change.governance.push(Approval {
            position: 0,
            signature: bytes_to_hex(&sign(
                EMERGENCY,
                &gov.private_key,
                GOVERNANCE_CONTEXT,
                &change.approval_message(&chain, "council-0")?,
            )?),
        });
        change.check_with_nonce(&g, &chain, &history, included, nonce - 1)?;
        let mut batch = GovernanceActionBatch::new("", vec![]);
        batch.validator_change = Some(change.clone());
        batch.batch_id = postfiat_node::validator_change_batch_id(&g, &batch)?;
        write(dir, &format!("change-{nonce}.json"), &batch)?;
        history.push(change);
    }
    let names = profile
        .validators
        .iter()
        .map(|r| r.binding.validator_id.clone())
        .collect::<Vec<_>>();
    let members = profile
        .validators
        .iter()
        .map(|r| (r.binding.validator_id.clone(), r.binding.vote_key.clone()))
        .collect();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        g.chain_id.clone(),
        chain.clone(),
        g.protocol_version,
        1,
        4,
        10004,
        members,
        ACTIVE,
    )?;
    let policy = postfiat_types::FastPayRecoveryPolicyV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        retired_schemes: Default::default(),
        activation_height: 4,
        max_validity_blocks: 10,
        max_recovery_blocks: 10,
    };
    let mut batch = postfiat_node::unsigned_fastpay_recovery_governance_batch(
        &g,
        postfiat_types::FastPayRecoveryGovernancePayloadV1 { policy, committee },
        names.clone(),
        names.clone(),
        0,
    )?;
    let approve = |batch: &mut GovernanceActionBatch, nonce, inclusion_height| -> Result<()> {
        let mut approval = GovernanceBatchApproval {
            nonce,
            inclusion_height,
            signatures: vec![],
        };
        let message = approval.signing_message(&g, &chain, batch, "council-0")?;
        approval.signatures.push(Approval {
            position: 0,
            signature: bytes_to_hex(&sign(
                EMERGENCY,
                &gov.private_key,
                GOVERNANCE_CONTEXT,
                &message,
            )?),
        });
        batch.profile_approval = Some(approval);
        Ok(())
    };
    if policy_fixture {
        let domain = postfiat_consensus_cobalt::CobaltDomain {
            chain_id: g.chain_id.clone(),
            genesis_hash: chain.clone(),
            protocol_version: g.protocol_version,
        };
        let gate = |kind: &str, value| {
            postfiat_consensus_cobalt::ratify_governance_amendment(
                &domain,
                &postfiat_consensus_cobalt::EssentialSubsetConfig::all_of(names.clone()),
                kind,
                value,
                names.clone(),
            )
        };
        let mut gates =
            postfiat_node::build_governance_action_batch(
                &g,
                vec![
            gate(postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,4)?,
            gate(postfiat_types::SOLANA_ACTIVATION_HEIGHT,4)?,
        ],
                vec![],
            )?;
        approve(&mut gates, 1, 2)?;
        write(dir, "gates.json", &gates)?;
        approve(&mut batch, 2, 3)?;
        write(dir, "fastpay-bootstrap.json", &batch)?;
        let mut first = solana::prepare(dir, &g, &chain, &names, 8)?;
        approve(&mut first, 3, 8)?;
        write(dir, "first.json", &first)?;
        solana::timers(dir, &g, &first)?;
        let route = &first.vault_bridge_route_profile_activations[0].profile;
        for index in 5..=7 {
            let mut pins = route.solana.clone().ok_or("missing Solana pins")?;
            solana::load_ranks(&mut pins, index)?;
            pins.safety.as_mut().unwrap().window_blocks = 1;
            write(dir, &format!("snapshot-{}.json", index - 5), &pins)?;
        }
        let swaps = lane::configure(dir, &mut g.clone())?;
        write(dir, "swap.json", &lane::bootstrap(&g, &chain, swaps, 15)?)?;
        use postfiat_types::root_accounts as ra;
        let digest: [u8; 48] = postfiat_crypto_provider::hex_to_bytes(&chain)?
            .try_into()
            .map_err(|_| "bad digest")?;
        let auth = postfiat_types::root_accounts::GovernanceApproval {
            nonce: 1,
            inclusion_height: 12,
            next_roster: None,
            retire_everyday_at: Some(20),
            witnesses: vec![],
            lane_control: None,
            relay_fee: None,
            successor: None,
            cancel_parameter_nonce: None,
            roster_effective_height: None,
            cancel_roster_nonce: None,
        };
        let mut account =
            GovernanceActionBatch::new(ra::account_policy_batch_id(hash, &digest, &auth)?, vec![]);
        account.root_approval = Some(auth);
        let body = ra::governance_body(hash, &digest, &account)?;
        let msg = ra::governance_member_message(&body, "account-governor-0");
        account
            .root_approval
            .as_mut()
            .unwrap()
            .witnesses
            .push(ra::GovernanceWitness {
                position: 0,
                signature_hex: bytes_to_hex(&sign(
                    ra::ROOT,
                    &account_gov.as_ref().unwrap().private_key,
                    ra::GOVERNANCE_CONTEXT,
                    &msg,
                )?),
            });
        write(dir, "account.json", &account)?;
        let mut late = postfiat_node::build_governance_action_batch(
            &g,
            vec![gate(
                postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
                11,
            )?],
            vec![],
        )?;
        approve(&mut late, 4, 10)?;
        write(dir, "late.json", &late)?;
        let mut old = postfiat_node::build_governance_action_batch(
            &g,
            vec![gate(
                postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
                90,
            )?],
            vec![],
        )?;
        approve(&mut old, 5, 12)?;
        write(dir, "old.json", &old)?;
        return Ok(());
    }
    let lane_mode = lane_committee.is_some();
    if let Some(committee) = lane_committee {
        let (nonce, height) = if short_lane { (4, 9) } else { (5, 82) };
        let mut bootstrap = lane::bootstrap(&g, &chain, committee, height + 1)?;
        approve(&mut bootstrap, nonce, height)?;
        write(dir, "checkpoint-bootstrap.json", &bootstrap)?;
    }
    approve(&mut batch, 2, 3)?;
    write(dir, "fastpay-bootstrap.json", &batch)?;
    let domain = postfiat_consensus_cobalt::CobaltDomain {
        chain_id: g.chain_id.clone(),
        genesis_hash: chain.clone(),
        protocol_version: g.protocol_version,
    };
    if lane_mode {
        let (nonce, height) = if short_lane { (5, 12) } else { (6, 85) };
        let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
            &domain,
            &postfiat_consensus_cobalt::EssentialSubsetConfig::all_of(names.clone()),
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            (height + 1) as u32,
            names.clone(),
        )?;
        let mut gate = postfiat_node::build_governance_action_batch(&g, vec![amendment], vec![])?;
        approve(&mut gate, nonce, height)?;
        write(dir, "assets-governance.json", &gate)?;
    }
    if full_workload {
        let amendments = [
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
            postfiat_types::SOLANA_ACTIVATION_HEIGHT,
        ]
        .into_iter()
        .map(|kind| {
            postfiat_consensus_cobalt::ratify_governance_amendment(
                &domain,
                &postfiat_consensus_cobalt::EssentialSubsetConfig::all_of(names.clone()),
                kind,
                127,
                names.clone(),
            )
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut gates = postfiat_node::build_governance_action_batch(&g, amendments, vec![])?;
        approve(&mut gates, 7, 126)?;
        write(dir, "solana-gates.json", &gates)?;
        let mut route = solana::prepare(dir, &g, &chain, &names, 127)?;
        approve(&mut route, 8, 127)?;
        write(dir, "solana-activation.json", &route)?;
    }
    if !short_lane {
        let amendments = [
            postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
        ]
        .into_iter()
        .map(|kind| {
            postfiat_consensus_cobalt::ratify_governance_amendment(
                &domain,
                &postfiat_consensus_cobalt::EssentialSubsetConfig::all_of(names.clone()),
                kind,
                26,
                names.clone(),
            )
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut memo = postfiat_node::build_governance_action_batch(&g, amendments, vec![])?;
        approve(&mut memo, 4, 25)?;
        write(dir, "memo-governance.json", &memo)?;
    }
    let proof: serde_json::Value = serde_json::from_str(include_str!(
        "../../execution/testdata/yolo-target-v1-synthetic-proof.json"
    ))?;
    let public = postfiat_crypto_provider::hex_to_bytes(
        proof["publicValuesHex"].as_str().ok_or("public values")?,
    )?;
    let values = postfiat_types::YoloTargetPublicValuesV1::decode(&public)?;
    write(
        dir,
        "target-proof.json",
        &serde_json::json!({
            "values": values, "public": public, "vkey": proof["program"]["programVkey"],
            "proof": postfiat_crypto_provider::hex_to_bytes(proof["proofCalldataHex"].as_str().ok_or("proof")?)?
        }),
    )?;
    Ok(())
}
