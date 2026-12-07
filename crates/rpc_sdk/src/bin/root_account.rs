//! Offline signer with separate root and everyday backups.
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_rpc_sdk::root_accounts::{
    sign_control, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::root_accounts::ChainHash;
use serde::Serialize;
use std::{
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

const HELP: &str = "postfiat-root-account create CHAIN GENESIS_HEX VERSION ROOT_BACKUP [SHA3-384|SHA-384]
postfiat-root-account sign-transfer EVERYDAY_BACKUP KEY_EPOCH UNSIGNED_JSON SIGNED_JSON
postfiat-root-account sign FAMILY EVERYDAY_BACKUP KEY_EPOCH UNSIGNED_JSON OUTPUT_JSON
Families: transfer, payment, asset, escrow, nft, offer, swap-leg-0, swap-leg-1, fastpay-transfer, fastpay-unwrap, fastpay-cancel-transfer and fastpay-cancel-unwrap.
postfiat-root-account fastpay-recovery-filing COMMITTEE_JSON COLLECTED_TRANSACTION_JSON OUTPUT_JSON
postfiat-root-account fastpay-transfer-lock UNSIGNED_ORDER LOCKED_ORDER
postfiat-root-account fastpay-unwrap-lock UNSIGNED_ORDER LOCKED_ORDER
postfiat-root-account wrap-cosign CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH SIGNED_DEPOSIT OUTPUT_JSON
postfiat-root-account export-root-public CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_ACCOUNT_FILE
postfiat-root-account everyday EVERYDAY_BACKUP PUBLIC_KEY_FILE
postfiat-root-account export-public EVERYDAY_BACKUP PUBLIC_KEY_FILE
postfiat-root-account consent CHAIN GENESIS_HEX VERSION ROOT_ADDRESS KEY_EPOCH EVERYDAY_BACKUP CONSENT_FILE
postfiat-root-account appoint CHAIN GENESIS_HEX VERSION ROOT_BACKUP CONSENT_FILE FEE TX_FILE
postfiat-root-account fastpay-guard CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH on|off FEE TX_FILE
postfiat-root-account replace CHAIN GENESIS_HEX VERSION ROOT_BACKUP CONSENT_FILE ROOT_SEQUENCE KEY_EPOCH FEE TX_FILE

Set --chain-hash SHA-384 before the command for SHA-384 genesis. The default is SHA3-384. Keep ROOT_BACKUP offline. Run everyday on the everyday device
and consent on the everyday device. Transfer the public consent file to the offline root. Store the two unencrypted backups separately.
All output paths must be new files. replace only prepares the signed control.";

fn create_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    let parent = Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("create temporary file: {e}"))?;
    temp.write_all(bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|e| format!("write output: {e}"))?;
    temp.persist_noclobber(path)
        .map_err(|e| format!("create {path}: {}", e.error))?;
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| format!("sync output directory: {e}"))?;
    Ok(())
}

fn backup(path: &str, b: &impl Serialize) -> Result<(), String> {
    let mut bytes = Zeroizing::new([0u8; 8192]);
    let mut cursor = std::io::Cursor::new(bytes.as_mut_slice());
    serde_json::to_writer(&mut cursor, b).map_err(|_| "cannot encode backup")?;
    let len = cursor.position() as usize;
    create_file(path, &bytes[..len])
}
fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| "invalid unsigned integer".into())
}
fn domain(chain: &str, genesis: &str, version: &str) -> Result<Domain, String> {
    if genesis.len() != 96 {
        return Err("genesis digest must be 48 bytes".into());
    }
    let d = Domain {
        chain_id: chain.into(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(genesis)
            .map_err(|_| "invalid genesis hex")?
            .try_into()
            .map_err(|_| "genesis length")?,
        protocol_version: number(version)?,
    };
    d.validate()?;
    Ok(d)
}
fn bounded_read(path: &str, limit: usize) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut out = Zeroizing::new(Vec::with_capacity(limit + 1));
    std::fs::File::open(path)
        .and_then(|f| f.take((limit + 1) as u64).read_to_end(&mut out))
        .map_err(|e| format!("read {path}: {e}"))?;
    if out.len() > limit {
        return Err("file too large".into());
    }
    Ok(out)
}
fn run(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (hash, args) = match args.as_slice() {
        ["--chain-hash", "SHA-384", rest @ ..] => (ChainHash::Sha384, rest),
        ["--chain-hash", "SHA3-384", rest @ ..] => (ChainHash::Sha3_384, rest),
        rest => (ChainHash::Sha3_384, rest),
    };
    match args {
        ["--help"] | ["-h"] => {
            println!("{HELP}");
            Ok(())
        }
        ["create", chain, gen, ver, path, hash_option @ ..] => {
            let mut domain = domain(chain, gen, ver)?;
            domain.chain_hash = match *hash_option {
                [] => hash,
                ["SHA3-384"] => ChainHash::Sha3_384,
                ["SHA-384"] => ChainHash::Sha384,
                _ => return Err(HELP.into()),
            };
            let root = RootBackup::generate(&domain)?;
            backup(path, &root)?;
            println!("{}", root.address.checksummed());
            Ok(())
        }
        ["everyday", path, public] => {
            if Path::new(public).exists() || path == public {
                return Err("public output already exists or aliases backup".into());
            }
            let b = EverydayBackup::generate()?;
            let key = b.restore()?;
            backup(path, &b)?;
            create_file(public, &key.public_key)
        }
        ["consent", chain, gen, ver, address, epoch, path, output] => {
            let key: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let consent = key.consent(
                &domain(chain, gen, ver)?,
                address.parse().map_err(|_| "invalid root address")?,
                number(epoch)?,
            )?;
            create_file(
                output,
                &serde_json::to_vec(&consent).map_err(|_| "cannot encode consent")?,
            )
        }
        ["sign-transfer", backup_path, epoch, input, output]
        | ["sign", _, backup_path, epoch, input, output] => {
            let family = if args[0] == "sign" {
                args[1]
            } else {
                "transfer"
            };
            let key: EverydayBackup = serde_json::from_slice(&bounded_read(backup_path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let signed = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
                &key,
                number(epoch)?,
                family,
                &bounded_read(input, 128 * 1024)?,
            )?;
            create_file(output, &signed)
        }
        ["export-public", path, public] => {
            let b: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            create_file(public, &b.restore()?.public_key)
        }
        ["export-root-public", chain, gen, ver, path, output] => {
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let account = serde_json::json!({"address":root.address.to_string(), "public_key_hex":bytes_to_hex(&root.public_key(&d)?)});
            create_file(
                output,
                &serde_json::to_vec(&account).map_err(|_| "cannot encode public account")?,
            )
        }
        ["fastpay-recovery-filing", committee, collected, output] => {
            let committee = serde_json::from_slice(&bounded_read(committee, 128 * 1024)?)
                .map_err(|e| format!("invalid committee: {e}"))?;
            let collected: postfiat_types::FastLanePrimaryTransactionV1 =
                serde_json::from_slice(&bounded_read(collected, 256 * 1024)?)
                    .map_err(|e| format!("invalid collected transaction: {e}"))?;
            let filing =
                postfiat_rpc_sdk::build_fastpay_recovery_filing(&committee, collected.operation)?;
            create_file(
                output,
                &serde_json::to_vec(&filing).map_err(|e| e.to_string())?,
            )
        }
        ["fastpay-transfer-lock", input, output] => {
            let mut order: postfiat_types::OwnedTransferOrderV3 =
                serde_json::from_slice(&bounded_read(input, 128 * 1024)?)
                    .map_err(|_| "invalid unsigned FastPay transfer")?;
            if !order.recovery.lock_id.is_empty() {
                return Err("expected a fresh order without a lock ID".into());
            }
            order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
            create_file(
                output,
                &serde_json::to_vec(&order).map_err(|_| "cannot encode FastPay transfer")?,
            )
        }
        ["fastpay-unwrap-lock", input, output] => {
            let mut order: postfiat_types::OwnedUnwrapOrderV3 =
                serde_json::from_slice(&bounded_read(input, 128 * 1024)?)
                    .map_err(|_| "invalid unsigned FastPay unwrap")?;
            if !order.recovery.lock_id.is_empty() {
                return Err("expected a fresh order without a lock ID".into());
            }
            order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
            create_file(
                output,
                &serde_json::to_vec(&order).map_err(|_| "cannot encode FastPay unwrap")?,
            )
        }
        ["wrap-cosign", chain, gen, ver, path, epoch, input, output] => {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let raw = bounded_read(input, 128 * 1024)?;
            let encoded = if let Ok(mut signed) =
                serde_json::from_slice::<postfiat_types::SignedOwnedDepositV1>(&raw)
            {
                postfiat_rpc_sdk::root_accounts::cosign_owned_deposit(
                    &root,
                    &d,
                    number(epoch)?,
                    &mut signed,
                )?;
                serde_json::to_vec(&signed).map_err(|_| "cannot encode wrap approval")?
            } else if let Ok(mut tx) =
                serde_json::from_slice::<postfiat_types::FastLanePrimaryTransactionV1>(&raw)
            {
                let postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { ref mut signed } =
                    tx.operation
                else {
                    return Err("invalid signed owned deposit".into());
                };
                postfiat_rpc_sdk::root_accounts::cosign_owned_deposit(
                    &root,
                    &d,
                    number(epoch)?,
                    signed,
                )?;
                serde_json::to_vec(&tx).map_err(|_| "cannot encode wrap approval")?
            } else {
                return Err("invalid signed owned deposit".into());
            };
            create_file(output, &encoded)
        }
        ["fastpay-guard", chain, gen, ver, path, epoch, setting, fee, output] => {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let enabled = match *setting {
                "on" => true,
                "off" => false,
                _ => return Err("guard setting must be on or off".into()),
            };
            let tx = postfiat_rpc_sdk::root_accounts::sign_fastpay_guard(
                &root,
                &d,
                number(epoch)?,
                enabled,
                number(fee)?,
            )?;
            create_file(output, &tx)
        }
        [cmd @ ("appoint" | "replace"), chain, gen, ver, path, public, tail @ ..] => {
            let mut d = domain(chain, gen, ver)?;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            d.chain_hash = hash;
            let consent: postfiat_types::EverydayKeyAppointment =
                serde_json::from_slice(&bounded_read(public, 12 * 1024)?)
                    .map_err(|_| "invalid public appointment consent")?;
            let pk = consent.everyday_key()?;
            let (seq, epoch, fee, output, op) = match (*cmd, tail) {
                ("appoint", [fee, out]) => (1, 0, number(fee)?, out, Operation::Appoint(consent)),
                ("replace", [seq, epoch, fee, out]) => (
                    number(seq)?,
                    number(epoch)?,
                    number(fee)?,
                    out,
                    Operation::Replace(consent),
                ),
                _ => return Err(HELP.into()),
            };
            let fingerprint = ChainHash::Sha3_384.digest(&[&pk]);
            eprintln!("chain {chain} genesis {gen} version {ver} {cmd} root control for {} sequence {seq} epoch {epoch} fee {fee} everyday SHA3-384 {}",root.address.checksummed(),bytes_to_hex(&fingerprint));
            let tx = sign_control(&root, &d, op, seq, epoch, fee)?;
            create_file(output, &tx)
        }
        _ => Err(HELP.into()),
    }
}
fn main() {
    if let Err(e) = run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
