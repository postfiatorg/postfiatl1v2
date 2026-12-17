//! Disposable test-network material for the benchmark rig.
//!
//! `register TEMPLATE OUT_DIR` reads a genesis template without a validator
//! profile, makes fresh validator, council and account-governor keys, signs
//! the registrations and writes `genesis.json` plus one key file per role.
//!
//! `approve GENESIS GENESIS_HASH COUNCIL_KEY UNSIGNED NONCE HEIGHT OUT` adds
//! the single council member's approval to a governance batch.
//!
//! `fastpay-payload GENESIS GENESIS_HASH ACTIVATION_HEIGHT OUT` writes the
//! FastPay policy and the committee of every genesis validator.
//!
//! All refuse a chain whose name does not start with `perf-rig-` or `local-`.
use postfiat_crypto_provider::{
    bytes_to_hex, hex_to_bytes,
    signature::{sign, SignatureKeyPair},
};
use postfiat_types::{validator_profile::*, Genesis, GovernanceActionBatch};
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

#[path = "../../../../crates/types/test_support/validator_registrations.rs"]
mod validator_registrations;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const COUNCIL_MEMBER: &str = "council-0";
/// The committee takes new orders for this many blocks, as on the live network.
const NEW_ORDER_BLOCKS: u64 = 500_000;
const TEST_PREFIXES: [&str; 2] = ["perf-rig-", "local-"];

#[derive(Serialize, Deserialize)]
struct Key {
    node_id: String,
    algorithm_id: String,
    public_key_hex: String,
    private_key_hex: String,
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    validators: Vec<Key>,
}

fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

fn key_file(dir: &Path, name: &str, node_id: &str, key: &SignatureKeyPair) -> Result<()> {
    write(
        &dir.join(name),
        &KeyFile {
            validators: vec![Key {
                node_id: node_id.into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            }],
        },
    )
}

fn test_chain(genesis: &Genesis) -> Result<()> {
    if TEST_PREFIXES
        .iter()
        .any(|prefix| genesis.chain_id.starts_with(prefix))
    {
        return Ok(());
    }
    Err("the chain name must start with perf-rig- or local-".into())
}

fn register(template: &Path, out: &Path) -> Result<()> {
    let mut genesis: Genesis = serde_json::from_slice(&fs::read(template)?)?;
    test_chain(&genesis)?;
    if genesis.validator_profile.is_some() || genesis.account_governance.is_some() {
        return Err("the template must not carry a profile or account governance".into());
    }
    fs::DirBuilder::new().mode(0o700).create(out)?;
    let (council, account_governor, keys) =
        validator_registrations::register_with_account_governor(&mut genesis)?;
    key_file(out, "council-0-governance.json", COUNCIL_MEMBER, &council)?;
    if let Some(key) = &account_governor {
        key_file(
            out,
            "account-governor-0-governance.json",
            "account-governor-0",
            key,
        )?;
    }
    let profile = genesis
        .validator_profile
        .as_ref()
        .ok_or("missing profile")?;
    for (member, (active, emergency, link)) in profile.validators.iter().zip(&keys) {
        let id = &member.binding.validator_id;
        for (role, key) in [("active", active), ("emergency", emergency), ("link", link)] {
            key_file(out, &format!("{id}-{role}.json"), id, key)?;
        }
    }
    write(&out.join("genesis.json"), &genesis)
}

fn approve(arguments: &[String]) -> Result<()> {
    let [genesis, genesis_hash, council, unsigned, nonce, height, out] = arguments else {
        return Err("approve GENESIS GENESIS_HASH COUNCIL_KEY UNSIGNED NONCE HEIGHT OUT".into());
    };
    let genesis: Genesis = serde_json::from_slice(&fs::read(genesis)?)?;
    test_chain(&genesis)?;
    let keys: KeyFile = serde_json::from_slice(&fs::read(council)?)?;
    let [key] = keys.validators.as_slice() else {
        return Err("expected one council key".into());
    };
    if key.node_id != COUNCIL_MEMBER {
        return Err("expected the council-0 key".into());
    }
    let mut batch: GovernanceActionBatch = serde_json::from_slice(&fs::read(unsigned)?)?;
    let mut approval = GovernanceBatchApproval {
        nonce: nonce.parse()?,
        inclusion_height: height.parse()?,
        signatures: vec![],
    };
    let message = approval.signing_message(&genesis, genesis_hash, &batch, COUNCIL_MEMBER)?;
    approval.signatures.push(Approval {
        position: 0,
        signature: bytes_to_hex(&sign(
            EMERGENCY,
            &hex_to_bytes(&key.private_key_hex)?,
            GOVERNANCE_CONTEXT,
            &message,
        )?),
    });
    batch.profile_approval = Some(approval);
    write(Path::new(out), &batch)
}

fn fastpay_payload(arguments: &[String]) -> Result<()> {
    let [genesis, genesis_hash, activation, out] = arguments else {
        return Err("fastpay-payload GENESIS GENESIS_HASH ACTIVATION_HEIGHT OUT".into());
    };
    let genesis: Genesis = serde_json::from_slice(&fs::read(genesis)?)?;
    test_chain(&genesis)?;
    let activation_height: u64 = activation.parse()?;
    let profile = genesis
        .validator_profile
        .as_ref()
        .ok_or("missing profile")?;
    let members = profile
        .validators
        .iter()
        .map(|member| {
            (
                member.binding.validator_id.clone(),
                member.binding.vote_key.clone(),
            )
        })
        .collect();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        genesis_hash.clone(),
        genesis.protocol_version,
        1,
        activation_height,
        activation_height + NEW_ORDER_BLOCKS,
        members,
        ACTIVE,
    )?;
    let policy = postfiat_types::FastPayRecoveryPolicyV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        retired_schemes: Default::default(),
        activation_height,
        max_validity_blocks: 10,
        max_recovery_blocks: 10,
    };
    write(
        Path::new(out),
        &postfiat_types::FastPayRecoveryGovernancePayloadV1 { policy, committee },
    )
}

fn main() -> Result<()> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    match arguments.split_first() {
        Some((command, [template, out])) if command == "register" => {
            register(Path::new(template), Path::new(out))
        }
        Some((command, rest)) if command == "approve" => approve(rest),
        Some((command, rest)) if command == "fastpay-payload" => fastpay_payload(rest),
        _ => Err("expected register, approve or fastpay-payload".into()),
    }
}
