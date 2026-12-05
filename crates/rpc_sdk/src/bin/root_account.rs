//! Offline signer with separate root and everyday backups.
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_rpc_sdk::root_accounts::{
    sign_control, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::root_accounts::{ChainHash, EVERYDAY};
use serde::Serialize;
use std::{
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

const HELP: &str = "postfiat-root-account create CHAIN GENESIS_HEX VERSION ROOT_BACKUP
postfiat-root-account export-root-public CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_ACCOUNT_FILE
postfiat-root-account everyday EVERYDAY_BACKUP PUBLIC_KEY_FILE
postfiat-root-account export-public EVERYDAY_BACKUP PUBLIC_KEY_FILE
postfiat-root-account appoint CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_KEY_FILE FEE TX_FILE
postfiat-root-account replace CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_KEY_FILE ACCOUNT_SEQUENCE KEY_EPOCH FEE TX_FILE

create uses SHA3-384. Keep ROOT_BACKUP offline. Run everyday on the everyday device
and transfer only PUBLIC_KEY_FILE. Store the two unencrypted backups separately.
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
    let bytes = Zeroizing::new(serde_json::to_vec(b).map_err(|_| "cannot encode backup")?);
    create_file(path, &bytes)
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
    let mut out = Zeroizing::new(Vec::new());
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
    match args.as_slice() {
        ["--help"] | ["-h"] => {
            println!("{HELP}");
            Ok(())
        }
        ["create", chain, gen, ver, path] => {
            let root = RootBackup::generate(&domain(chain, gen, ver)?)?;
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
        ["export-public", path, public] => {
            let b: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            create_file(public, &b.restore()?.public_key)
        }
        ["export-root-public", chain, gen, ver, path, output] => {
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = root.chain_hash();
            let account = serde_json::json!({"address":root.address.to_string(), "public_key_hex":bytes_to_hex(&root.public_key(&d)?)});
            create_file(
                output,
                &serde_json::to_vec(&account).map_err(|_| "cannot encode public account")?,
            )
        }
        [cmd @ ("appoint" | "replace"), chain, gen, ver, path, public, tail @ ..] => {
            let mut d = domain(chain, gen, ver)?;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            d.chain_hash = root.chain_hash();
            let pk = bounded_read(public, EVERYDAY.public_key_len())?;
            let (seq, epoch, fee, output, op) = match (*cmd, tail) {
                ("appoint", [fee, out]) => {
                    (1, 0, number(fee)?, out, Operation::Appoint(pk.to_vec()))
                }
                ("replace", [seq, epoch, fee, out]) => (
                    number(seq)?,
                    number(epoch)?,
                    number(fee)?,
                    out,
                    Operation::Replace(pk.to_vec()),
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
