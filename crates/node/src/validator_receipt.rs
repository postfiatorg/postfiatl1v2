//! Offline, text-signable envelope around the existing genesis identity body.
//! See docs/specs/validator-two-key-receipt-v1.md. This grants no admission.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use ed25519_dalek::VerifyingKey as Ed25519Key;
use k256::ecdsa::{
    signature::hazmat::PrehashVerifier, Signature as EcdsaSignature, VerifyingKey as SecpKey,
};
use postfiat_crypto_provider::{
    bytes_to_hex, hex_to_bytes, ml_dsa_65_sign_with_context, ml_dsa_65_verify_with_context,
    ML_DSA_65_ALGORITHM, ML_DSA_65_PUBLIC_KEY_BYTES, ML_DSA_65_SIGNATURE_BYTES,
};
use postfiat_types::{
    GenesisCborWriter, GenesisIdentityReceiptBodyV1, GENESIS_IDENTITY_RECEIPT_DOMAIN_V1,
    GENESIS_IDENTITY_RECEIPT_VERSION_V1,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use zeroize::{Zeroize, Zeroizing};

const SCHEMA: &str = "postfiat.validator_two_key_receipt.v1";
const CONTEXT: &[u8] = b"postfiat-l1-v2/validator-two-key-receipt/v1";
const MAX_RECEIPT_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub domain: String,
    pub version: u64,
    pub chain_id: String,
    pub old_master_public_key: String,
    pub new_mldsa_public_key_hex: String,
    pub tasknode_account: String,
    pub issued_at: String,
    pub genesis_round_id: String,
    pub deadline_ledger_hash_hex: String,
    pub deadline_ledger_seq: u64,
    pub expiry_close_time: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema: String,
    pub body: Body,
    pub old_signature_hex: String,
    pub new_signature_hex: String,
}

#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub accepted: bool,
    pub receipt_id: String,
    pub identity_receipt_digest: String,
    #[serde(flatten)]
    pub body: Body,
}

fn refuse(reason: &str) -> String {
    reason.to_string()
}

fn canonical_hex(text: &str, bytes: usize, reason: &str) -> Result<Vec<u8>, String> {
    if text.len() != bytes * 2
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(refuse(reason));
    }
    hex_to_bytes(text).map_err(|_| refuse(reason))
}

fn decode_old_master(text: &str) -> Result<[u8; 33], String> {
    let bad = || refuse("invalid_old_master_key");
    if !(40..=60).contains(&text.len()) {
        return Err(bad());
    }
    let bytes = bs58::decode(text)
        .with_alphabet(bs58::Alphabet::RIPPLE)
        .into_vec()
        .map_err(|_| bad())?;
    if bytes.len() != 38
        || bytes[0] != 28
        || bytes[34..] != Sha256::digest(Sha256::digest(&bytes[..34]))[..4]
    {
        return Err(bad());
    }
    let key: [u8; 33] = bytes[1..34].try_into().map_err(|_| bad())?;
    match key[0] {
        0xed => {
            let ed = Ed25519Key::from_bytes(key[1..].try_into().map_err(|_| bad())?)
                .map_err(|_| bad())?;
            if ed.is_weak() {
                return Err(bad());
            }
        }
        2 | 3 => {
            SecpKey::from_sec1_bytes(&key).map_err(|_| bad())?;
        }
        _ => return Err(bad()),
    }
    Ok(key)
}

fn valid_date(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let year = text[..4].parse::<u32>().unwrap_or(0);
    let month = text[5..7].parse::<usize>().unwrap_or(0);
    let day = text[8..].parse::<u32>().unwrap_or(0);
    if year == 0 || !(1..=12).contains(&month) {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    day > 0 && day <= days[month - 1]
}

impl Body {
    fn identity_body(&self) -> Result<GenesisIdentityReceiptBodyV1, String> {
        if self.domain != GENESIS_IDENTITY_RECEIPT_DOMAIN_V1 {
            return Err(refuse("wrong_domain"));
        }
        if self.version != GENESIS_IDENTITY_RECEIPT_VERSION_V1 {
            return Err(refuse("unknown_version"));
        }
        if self.tasknode_account.len() > 256
            || !self
                .tasknode_account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b))
        {
            return Err(refuse("invalid_tasknode_account"));
        }
        if !valid_date(&self.issued_at) {
            return Err(refuse("invalid_issued_at"));
        }
        let body = GenesisIdentityReceiptBodyV1 {
            version: self.version,
            fork_master_key: decode_old_master(&self.old_master_public_key)?,
            mldsa_public_key: canonical_hex(
                &self.new_mldsa_public_key_hex,
                ML_DSA_65_PUBLIC_KEY_BYTES,
                "invalid_new_public_key",
            )?,
            chain_id: self.chain_id.clone(),
            genesis_round_id: self.genesis_round_id.clone(),
            deadline_ledger_hash: canonical_hex(
                &self.deadline_ledger_hash_hex,
                32,
                "invalid_deadline_hash",
            )?
            .try_into()
            .map_err(|_| refuse("invalid_deadline_hash"))?,
            deadline_ledger_seq: self.deadline_ledger_seq,
            expiry_close_time: self.expiry_close_time,
        };
        body.validate().map_err(|e| e.to_string())?;
        Ok(body)
    }

    pub fn signing_message(&self) -> Result<String, String> {
        let hash = self
            .identity_body()?
            .receipt_hash()
            .map_err(|e| e.to_string())?;
        let mut writer = GenesisCborWriter::new();
        writer.array(3);
        writer.bytes(&hash);
        writer.text(&self.tasknode_account);
        writer.text(&self.issued_at);
        Ok(format!(
            "{}:{}",
            GENESIS_IDENTITY_RECEIPT_DOMAIN_V1,
            bytes_to_hex(&writer.into_bytes())
        ))
    }
}

fn verify_old(body: &Body, message: &[u8], signature_hex: &str) -> Result<(), String> {
    let bad = || refuse("invalid_old_signature");
    if signature_hex.len() > 144 {
        return Err(bad());
    }
    let sig = hex_to_bytes(signature_hex).map_err(|_| bad())?;
    let key = decode_old_master(&body.old_master_public_key)?;
    if key[0] == 0xed {
        let public =
            Ed25519Key::from_bytes(key[1..].try_into().map_err(|_| bad())?).map_err(|_| bad())?;
        let signature = ed25519_dalek::Signature::from_slice(&sig).map_err(|_| bad())?;
        public.verify_strict(message, &signature).map_err(|_| bad())
    } else {
        let signature = EcdsaSignature::from_der(&sig).map_err(|_| bad())?;
        if signature.normalize_s().is_some() {
            return Err(bad());
        }
        let public = SecpKey::from_sec1_bytes(&key).map_err(|_| bad())?;
        public
            .verify_prehash(&Sha512::digest(message)[..32], &signature)
            .map_err(|_| bad())
    }
}

pub fn check_json(
    bytes: &[u8],
    expected_chain: &str,
    expected_old: &str,
    expected_round: &str,
    deadline_close_time: Option<u64>,
) -> Result<CheckReport, String> {
    if bytes.len() > MAX_RECEIPT_BYTES {
        return Err(refuse("receipt_too_large"));
    }
    let receipt: Receipt =
        serde_json::from_slice(bytes).map_err(|_| refuse("invalid_receipt_json"))?;
    check(
        &receipt,
        expected_chain,
        expected_old,
        expected_round,
        deadline_close_time,
    )
}

fn check(
    receipt: &Receipt,
    expected_chain: &str,
    expected_old: &str,
    expected_round: &str,
    deadline_close_time: Option<u64>,
) -> Result<CheckReport, String> {
    if receipt.schema != SCHEMA {
        return Err(refuse("wrong_schema"));
    }
    let identity = receipt.body.identity_body()?;
    if receipt.body.chain_id != expected_chain {
        return Err(refuse("chain_id_mismatch"));
    }
    if receipt.body.old_master_public_key != expected_old {
        return Err(refuse("old_master_key_mismatch"));
    }
    if receipt.body.genesis_round_id != expected_round {
        return Err(refuse("genesis_round_id_mismatch"));
    }
    if deadline_close_time.is_some_and(|deadline| receipt.body.expiry_close_time <= deadline) {
        return Err(refuse("receipt_expired"));
    }
    let message = receipt.body.signing_message()?;
    verify_old(
        &receipt.body,
        message.as_bytes(),
        &receipt.old_signature_hex,
    )?;
    if receipt.new_signature_hex.len() != ML_DSA_65_SIGNATURE_BYTES * 2 {
        return Err(refuse("invalid_new_signature"));
    }
    let signature =
        hex_to_bytes(&receipt.new_signature_hex).map_err(|_| refuse("invalid_new_signature"))?;
    if !ml_dsa_65_verify_with_context(
        &identity.mldsa_public_key,
        message.as_bytes(),
        &signature,
        CONTEXT,
    ) {
        return Err(refuse("invalid_new_signature"));
    }
    Ok(CheckReport {
        accepted: true,
        receipt_id: bytes_to_hex(&Sha256::digest(message.as_bytes())),
        identity_receipt_digest: bytes_to_hex(&identity.receipt_hash().map_err(|e| e.to_string())?),
        body: receipt.body.clone(),
    })
}

fn read_bounded(path: &str, max: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|_| refuse("input_file_unreadable"))?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| refuse("input_file_unreadable"))?;
    if bytes.len() > max {
        return Err(refuse("input_too_large"));
    }
    Ok(bytes)
}

struct PrivateKeys(crate::ValidatorKeyFile);
impl Drop for PrivateKeys {
    fn drop(&mut self) {
        for record in &mut self.0.validators {
            record.private_key_hex.zeroize();
        }
    }
}

fn sign_new(
    path: &str,
    validator_id: &str,
    body: &Body,
    message: &[u8],
) -> Result<Vec<u8>, String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // Validate and read the same descriptor: a path replacement must not bypass
    // the permissions check. NONBLOCK also keeps a supplied FIFO from hanging.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| refuse("new_key_file_unreadable"))?;
    let metadata = file
        .metadata()
        .map_err(|_| refuse("new_key_file_unreadable"))?;
    if !metadata.is_file()
        || !matches!(metadata.permissions().mode() & 0o777, 0o600 | 0o400)
        || metadata.len() > 1_048_576
    {
        return Err(refuse("new_key_file_not_private"));
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|_| refuse("new_key_file_unreadable"))?;
    if bytes.len() > 1_048_576 {
        return Err(refuse("new_key_file_not_private"));
    }
    let keys =
        PrivateKeys(serde_json::from_slice(&bytes).map_err(|_| refuse("invalid_new_key_file"))?);
    let mut records = keys
        .0
        .validators
        .iter()
        .filter(|r| r.node_id == validator_id);
    let (Some(record), None) = (records.next(), records.next()) else {
        return Err(refuse("new_key_record_not_unique"));
    };
    if record.algorithm_id != ML_DSA_65_ALGORITHM
        || record.public_key_hex != body.new_mldsa_public_key_hex
    {
        return Err(refuse("new_key_mismatch"));
    }
    let private = Zeroizing::new(
        hex_to_bytes(&record.private_key_hex).map_err(|_| refuse("invalid_new_private_key"))?,
    );
    let signature = ml_dsa_65_sign_with_context(&private, message, CONTEXT)
        .map_err(|_| refuse("new_key_signing_failed"))?;
    let public = canonical_hex(
        &record.public_key_hex,
        ML_DSA_65_PUBLIC_KEY_BYTES,
        "invalid_new_public_key",
    )?;
    if !ml_dsa_65_verify_with_context(&public, message, &signature, CONTEXT) {
        return Err(refuse("new_key_mismatch"));
    }
    Ok(signature)
}

/// Strict offline CLI handler. The dispatcher prints its public result only.
pub fn run_cli(command: &str, args: &[String]) -> Result<String, String> {
    let make = command == "validator-receipt-make";
    if !make && command != "validator-receipt-check" {
        return Err(refuse("unknown_receipt_command"));
    }
    let allowed = if make {
        &[
            "--body-file",
            "--new-key-file",
            "--validator-id",
            "--old-signature-file",
            "--out",
            "--print-signing-message",
        ][..]
    } else {
        &[
            "--receipt-file",
            "--expected-chain-id",
            "--expected-old-public-key",
            "--expected-genesis-round-id",
            "--deadline-close-time",
        ][..]
    };
    let mut flags = BTreeMap::new();
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        if !allowed.contains(&flag.as_str()) {
            return Err(refuse("unknown_receipt_flag"));
        }
        let value = if flag == "--print-signing-message" {
            ""
        } else {
            let value = iter
                .next()
                .ok_or_else(|| refuse("missing_receipt_flag_value"))?;
            if value.starts_with("--") || value.is_empty() {
                return Err(refuse("missing_receipt_flag_value"));
            }
            value
        };
        if flags.insert(flag.as_str(), value).is_some() {
            return Err(refuse("duplicate_receipt_flag"));
        }
    }
    let required = |flag| {
        flags
            .get(flag)
            .copied()
            .ok_or_else(|| format!("missing {flag}"))
    };
    if !make {
        let expected_round = required("--expected-genesis-round-id")?;
        let deadline_close_time = flags
            .get("--deadline-close-time")
            .map(|value| {
                if !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(refuse("invalid_deadline_close_time"));
                }
                value
                    .parse::<u64>()
                    .map_err(|_| refuse("invalid_deadline_close_time"))
            })
            .transpose()?;
        let report = check_json(
            &read_bounded(required("--receipt-file")?, MAX_RECEIPT_BYTES)?,
            required("--expected-chain-id")?,
            required("--expected-old-public-key")?,
            expected_round,
            deadline_close_time,
        )?;
        return serde_json::to_string(&report).map_err(|_| refuse("serialization_failed"));
    }
    let body: Body =
        serde_json::from_slice(&read_bounded(required("--body-file")?, MAX_RECEIPT_BYTES)?)
            .map_err(|_| refuse("invalid_body_json"))?;
    let message = body.signing_message()?;
    if flags.contains_key("--print-signing-message") {
        if flags.len() != 2 {
            return Err(refuse("message_mode_extra_flags"));
        }
        // JSON escapes untrusted text; stdout remains the exact signing message.
        let public = body.identity_body()?.mldsa_public_key;
        eprintln!(
            "{}",
            serde_json::json!({
                "chain_id": body.chain_id,
                "genesis_round_id": body.genesis_round_id,
                "tasknode_account": body.tasknode_account,
                "new_key_sha256_prefix": bytes_to_hex(&Sha256::digest(&public)[..8]),
            })
        );
        return Ok(message);
    }
    let signature = read_bounded(required("--old-signature-file")?, 256)?;
    let old_signature_hex = std::str::from_utf8(&signature)
        .map_err(|_| refuse("invalid_old_signature"))?
        .trim()
        .to_string();
    verify_old(&body, message.as_bytes(), &old_signature_hex)?;
    // Prevent a core dump of the process that is about to hold new key material.
    unsafe {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::setrlimit(libc::RLIMIT_CORE, &limit) != 0 {
            return Err(refuse("key_memory_protection_failed"));
        }
        #[cfg(target_os = "linux")]
        if libc::prctl(libc::PR_SET_DUMPABLE, 0) != 0 {
            return Err(refuse("key_memory_protection_failed"));
        }
    }
    let new_signature_hex = bytes_to_hex(&sign_new(
        required("--new-key-file")?,
        required("--validator-id")?,
        &body,
        message.as_bytes(),
    )?);
    let receipt = Receipt {
        schema: SCHEMA.to_string(),
        body,
        old_signature_hex,
        new_signature_hex,
    };
    let report = check(
        &receipt,
        &receipt.body.chain_id,
        &receipt.body.old_master_public_key,
        &receipt.body.genesis_round_id,
        None,
    )?;
    let out = Path::new(required("--out")?);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| {
            refuse(if e.kind() == std::io::ErrorKind::AlreadyExists {
                "output_exists"
            } else {
                "output_unwritable"
            })
        })?;
    let json = serde_json::to_vec_pretty(&receipt).map_err(|_| refuse("serialization_failed"))?;
    file.write_all(&json)
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.sync_all())
        .map_err(|_| refuse("output_write_failed"))?;
    serde_json::to_string(&report).map_err(|_| refuse("serialization_failed"))
}

#[cfg(test)]
#[path = "validator_receipt_tests.rs"]
mod tests;
