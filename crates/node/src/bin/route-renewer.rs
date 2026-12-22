//! Timer entry point. All paths are local operator configuration. There is
//! no message, action, key selector or context supplied by a peer.
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_node::{cobalt_authority, policy, KeyFileSigner, ValidatorSigner};
use postfiat_storage::NodeStore;
use postfiat_types::{
    validator_profile::{Approval, ACTIVE},
    SolanaRoutePins,
};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[path = "policy/journal.rs"]
mod journal;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    store: PathBuf,
    vote_key: PathBuf,
    journal: PathBuf,
    sources: [PathBuf; 2],
    first: Option<u64>,
}

// Each local observer publishes its finalized bank epoch, slot, route pins
// and the raw bank validator table as an atomic snapshot.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    finalized_slot: u64,
    pins: SolanaRoutePins,
}
fn observation(dir: &Path) -> Result<SolanaRoutePins> {
    let o: Observation = serde_json::from_slice(&fs::read(dir.join("finalized.json"))?)?;
    let p = o.pins;
    let raw = fs::read(dir.join("validators"))?;
    if p.slot_epoch(o.finalized_slot) != Some(p.anchor.epoch)
        || o.finalized_slot < p.anchor_slot
        || raw.len() < 20
        || (raw.len() - 20) % 56 != 0
        || u128::from_le_bytes(raw[..16].try_into()?).to_string() != p.anchor.total_stake
        || u32::from_le_bytes(raw[16..20].try_into()?) as usize != (raw.len() - 20) / 56
        || p.safety
            .as_ref()
            .ok_or("missing ranked keys")?
            .ranked_keys_hex
            != bytes_to_hex(&raw[20..])
    {
        return Err("Solana bank and pinned ranks must match".into());
    }
    Ok(p)
}
fn main() -> Result<()> {
    let [path]: [String; 1] = std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: route-renewer CONFIG.json")?;
    let c: Config = serde_json::from_slice(&fs::read(path)?)?;
    let [a, b] = &c.sources;
    let identity = |dir: &Path| -> std::io::Result<_> {
        let m = fs::metadata(dir.join("validators"))?;
        Ok((m.dev(), m.ino()))
    };
    let pins = observation(a)?;
    if identity(a)? == identity(b)? || pins != observation(b)? {
        return Err("independent Solana observations must match".into());
    }
    postfiat_node::keyed_ledger::install_ledger_reader();
    let store = NodeStore::try_new_read_only(&c.store)?;
    let g = store.read_genesis()?;
    g.validate()?;
    let tip = store.read_chain_tip()?;
    let h = tip.height.checked_add(1).ok_or("height overflow")?;
    let s = store.read_governance()?;
    let epoch = cobalt_authority::effective_epoch(&g, &s, h)?;
    let batch = policy::renewal::prepare(&g, &s, &pins, c.first.unwrap_or(h))?;
    let statement = policy::statement(&g, &s, &batch, h, &tip.block_hash)?;
    if statement.context() != policy::RENEWAL
        || store.read_chain_tip()?.block_hash != tip.block_hash
    {
        return Err("require one renewal at a stable finalized tip".into());
    }
    let signer = KeyFileSigner::open(&c.vote_key)?;
    let key = signer.validator_key(policy::RENEWAL, None)?;
    let pos = epoch
        .members
        .iter()
        .position(|m| m.validator_id == key.node_id && m.vote_key == key.public_key_hex)
        .ok_or("vote key must match the finalized roster")?;
    let position = u16::try_from(pos)?;
    let msg = statement.message(position, &key.node_id)?;
    let slot = format!(
        "{}-{}-{}",
        statement.genesis, statement.epoch, pins.anchor.epoch
    );
    journal::reserve(&c.journal, &slot, &msg)?;
    let sig = signer.sign(&key.node_id, policy::RENEWAL, &msg)?;
    signature::verify(
        ACTIVE,
        &postfiat_crypto_provider::hex_to_bytes(&key.public_key_hex)?,
        policy::RENEWAL,
        &msg,
        &sig,
    )?;
    let vote = Approval {
        position,
        signature: bytes_to_hex(&sig),
    };
    println!("{}", serde_json::json!({"batch":batch,"vote":vote}));
    Ok(())
}
