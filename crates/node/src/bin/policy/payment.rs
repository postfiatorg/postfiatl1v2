//! Each observer exports the finalized RPC results for one packet. Verify
//! both locally, including the burn PDA and actual token balance changes.
use super::*;
use postfiat_types::VaultBridgeRedemption;
use serde_json::Value;
use sha2::{Digest, Sha256};

const PROGRAM: &str = "BsS37vrNUa3jzNqJ1qGDiZc9LmWAXZg3vBkUjcBp6RHF";
const VAULT: &str = "AebTncyxHCbe5hhJjYHXfNagvKWxyfEdhyCfVAhwaPPp";
const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

fn address(s: &str) -> Result<Vec<u8>> {
    Ok(bs58::decode(s).into_vec()?)
}
fn pda(program: &str, seeds: &[&[u8]]) -> Result<String> {
    let program = address(program)?;
    for bump in (0..=255u8).rev() {
        let mut hash = Sha256::new();
        for seed in seeds {
            hash.update(seed);
        }
        let bytes = hash
            .chain_update([bump])
            .chain_update(&program)
            .chain_update(b"ProgramDerivedAddress")
            .finalize();
        if ed25519_dalek::VerifyingKey::from_bytes(&bytes.into()).is_err() {
            return Ok(bs58::encode(bytes).into_string());
        }
    }
    Err("invalid Solana address".into())
}

fn check(v: &Value, r: &VaultBridgeRedemption) -> Result<String> {
    let tx = &v["transaction"];
    let status = &v["status"];
    let marker = &v["marker"];
    let slot = tx["slot"].as_u64().ok_or("missing slot")?;
    let meta = &tx["meta"];
    let message = &tx["transaction"]["message"];
    let bad = "finalized Solana payment must match";
    let sig = tx["transaction"]["signatures"][0].as_str().ok_or(bad)?;
    let burn = postfiat_crypto_provider::hex_to_bytes(&r.withdrawal_packet.burn_tx_id)?;
    let expected = pda(PROGRAM, &[b"egress-burn", &Sha256::digest(&burn)])?;
    let owner =
        postfiat_crypto_provider::hex_to_bytes(r.destination_ref.rsplit(':').next().ok_or(bad)?)?;
    ed25519_dalek::VerifyingKey::from_bytes(owner.as_slice().try_into()?).map_err(|_| bad)?;
    let recipient = bs58::encode(&owner).into_string();
    let ata = pda(ATA, &[&owner, &address(TOKEN)?, &address(MINT)?])?;
    let custody = pda(VAULT, &[b"custody"])?;
    let config = pda(VAULT, &[b"config"])?;
    let keys = message["accountKeys"].as_array().ok_or(bad)?;
    let key = |i: &Value| keys.get(usize::try_from(i.as_u64()?).ok()?)?.as_str();
    let [budget, create, ix] = message["instructions"].as_array().ok_or(bad)?.as_slice() else {
        return Err(bad.into());
    };
    let data = address(ix["data"].as_str().ok_or(bad)?)?;
    let accounts = ix["accounts"]
        .as_array()
        .ok_or(bad)?
        .iter()
        .map(key)
        .collect::<Option<Vec<_>>>()
        .ok_or(bad)?;
    let logs = meta["logMessages"].as_array().ok_or(bad)?;
    if [PROGRAM, VAULT].iter().any(|id| {
        !logs
            .iter()
            .any(|line| line == &format!("Program {id} success"))
    }) || v["genesis"] != "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d"
        || v["packet"] != r.withdrawal_packet_hash
        || v["signature"] != sig
        || tx["transaction"]["signatures"]
            .as_array()
            .is_none_or(|a| a.len() != 1)
        || status["confirmationStatus"] != "finalized"
        || status["slot"] != slot
        || status.get("err") != Some(&Value::Null)
        || meta.get("err") != Some(&Value::Null)
        || marker["context"]["slot"].as_u64().is_none_or(|h| h < slot)
        || marker["address"] != expected
        || marker["value"]["owner"] != PROGRAM
        || marker["value"]["data"] != serde_json::json!(["AQ==", "base64"])
        || key(&budget["programIdIndex"]) != Some("ComputeBudget111111111111111111111111111111")
        || key(&create["programIdIndex"]) != Some(ATA)
        || key(&ix["programIdIndex"]) != Some(PROGRAM)
        || data.len() != 357
        || data[0] != 2
        || accounts.len() != 15
        || accounts[1] != pda(PROGRAM, &[b"egress-light"])?
        || accounts[5..]
            != [
                "11111111111111111111111111111111",
                &expected,
                VAULT,
                &pda(PROGRAM, &[b"egress-release", &address(VAULT)?])?,
                &config,
                &custody,
                &ata,
                &recipient,
                MINT,
                TOKEN,
            ]
    {
        return Err(bad.into());
    }
    for (account, authority) in [(&custody, &config), (&ata, &recipient)] {
        let balance = |name: &str| -> Result<u64> {
            let mut rows = meta[name]
                .as_array()
                .ok_or(bad)?
                .iter()
                .filter(|row| key(&row["accountIndex"]) == Some(account.as_str()));
            let Some(row) = rows.next() else {
                let i = keys.iter().position(|k| k == account).ok_or(bad)?;
                if account == &ata && name == "preTokenBalances" && meta["preBalances"][i] == 0 {
                    return Ok(0);
                }
                return Err(bad.into());
            };
            if rows.next().is_some()
                || row["owner"] != *authority
                || row["mint"] != MINT
                || row["uiTokenAmount"]["decimals"] != 6
            {
                return Err(bad.into());
            }
            Ok(row["uiTokenAmount"]["amount"]
                .as_str()
                .ok_or(bad)?
                .parse()?)
        };
        let before = balance("preTokenBalances")?;
        let after = balance("postTokenBalances")?;
        let delta = if account == &ata {
            after.checked_sub(before)
        } else {
            before.checked_sub(after)
        };
        if delta != Some(r.amount_atoms) {
            return Err(bad.into());
        }
    }
    let kind = format!(
        "{}{}:{slot}:0:{}",
        postfiat_types::solana_exit::PAID,
        r.withdrawal_packet_hash,
        bytes_to_hex(&address(sig)?)
    );
    postfiat_types::solana_exit::payout_fields(&kind)?;
    Ok(kind)
}

pub(super) fn read([a, b]: &[std::path::PathBuf; 2], r: &VaultBridgeRedemption) -> Result<String> {
    let load = |dir: &Path| -> Result<_> {
        let file = fs::File::open(dir.join(format!("{}.json", r.withdrawal_packet_hash)))?;
        let m = file.metadata()?;
        let value: Value = serde_json::from_reader(file)?;
        let kind = check(&value, r)?;
        Ok(((m.dev(), m.ino()), kind, value))
    };
    let (id, kind, first) = load(a)?;
    let (other, second, witness) = load(b)?;
    if id == other
        || kind != second
        || first["transaction"]["transaction"] != witness["transaction"]["transaction"]
    {
        return Err("independent Solana payments must match".into());
    }
    Ok(kind)
}
