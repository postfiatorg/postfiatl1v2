//! Generate a disposable six-member genesis and two signed governance batches.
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
    let output = std::env::args_os()
        .nth(1)
        .ok_or("supply a fresh directory for the local network")?;
    let dir = Path::new(&output);
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let mut g = Genesis::new_with_validator_count("postfiat-profile-compact-local", 6);
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.consensus_v2_activation_height = Some(1);
    g.compact_vote_activation_height = Some(1);
    g.heartbeat_block_activation_height = Some(1);
    let gov = keygen(EMERGENCY)?;
    let mut profile = ValidatorGenesis {
        nonce_hex: bytes_to_hex(&gov.public_key[..32]),
        validators: vec![],
        governance: vec![ProfileGovernanceKey {
            member_id: "council-0".into(),
            public_key: bytes_to_hex(&gov.public_key),
        }],
        governance_threshold: 1,
    };
    let mut keys = vec![];
    for i in 0..6 {
        let id = format!("validator-{i}");
        let active = keygen(ACTIVE)?;
        let emergency = keygen(EMERGENCY)?;
        let link = keygen(EMERGENCY)?;
        signer_file(dir, &format!("{id}-active.json"), &id, &active)?;
        signer_file(dir, &format!("{id}-emergency.json"), &id, &emergency)?;
        signer_file(dir, &format!("{id}-link.json"), &id, &link)?;
        profile.validators.push(ValidatorRegistration {
            binding: ValidatorBinding {
                validator_id: id,
                vote_key: bytes_to_hex(&active.public_key),
                emergency_key: bytes_to_hex(&emergency.public_key),
                link_key: bytes_to_hex(&link.public_key),
            },
            vote_proof: String::new(),
            emergency_proof: String::new(),
            link_proof: String::new(),
        });
        keys.push((active, emergency, link));
    }
    let descriptor = profile.descriptor_digest(&g)?;
    for (m, (active, emergency, link)) in profile.validators.iter_mut().zip(&keys) {
        for (slot, key, proof) in [
            (0, active, &mut m.vote_proof),
            (2, emergency, &mut m.emergency_proof),
            (3, link, &mut m.link_proof),
        ] {
            let msg =
                ValidatorGenesis::registration_message(&g.chain_id, &descriptor, &m.binding, slot)?;
            *proof = bytes_to_hex(&sign(
                key.scheme,
                &key.private_key,
                REGISTRATION_CONTEXT,
                &msg,
            )?);
        }
    }
    g.validator_profile = Some(profile.clone());
    g.validate()?;
    write(dir, "genesis.json", &g)?;
    let chain = postfiat_execution::genesis_hash(&g);
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: g.chain_id.clone(),
        genesis_hash: chain.clone(),
        protocol_version: g.protocol_version,
        root_accounts: true,
    };
    for height in 1..=12 {
        let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)?.batch;
        write(dir, &format!("heartbeat-{height}.json"), &batch)?;
    }
    let hash = g.root_account_hash.unwrap();
    let mut history = vec![];
    let next = keygen(ACTIVE)?;
    signer_file(dir, "validator-0-new.json", "validator-0", &next)?;
    for (nonce, included, effective) in [(1, 2, 4), (2, 6, 8)] {
        let epoch = profile.epoch_at(&history, included)?;
        let change = if nonce == 1 {
            Change::Rotate {
                validator_id: "validator-0".into(),
                new_vote_key: bytes_to_hex(&next.public_key),
            }
        } else {
            Change::Retire {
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
        change.check(&g, &chain, &history, included)?;
        let mut batch = GovernanceActionBatch::new("", vec![]);
        batch.validator_change = Some(change.clone());
        batch.batch_id = postfiat_node::validator_change_batch_id(&g, &batch)?;
        write(dir, &format!("change-{nonce}.json"), &batch)?;
        history.push(change);
    }
    Ok(())
}
