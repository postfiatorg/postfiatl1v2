//! Local file-based signer. Only public information and signed transactions leave this process.
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_rpc_sdk::root_accounts::{sign_control, EverydayBackup, RootBackup};
use postfiat_types::root_accounts::{ChainHash, Domain, Operation, EVERYDAY};
use serde::Serialize;
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

const HELP:&str="postfiat-root-account create CHAIN GENESIS_HEX VERSION ROOT_BACKUP\npostfiat-root-account everyday EVERYDAY_BACKUP PUBLIC_KEY_FILE\npostfiat-root-account appoint CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_KEY_FILE FEE TX_FILE\npostfiat-root-account replace CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_KEY_FILE ROOT_SEQUENCE KEY_EPOCH FEE TX_FILE\ncreate uses SHA3-384. Keep ROOT_BACKUP offline. Run everyday on the everyday device and transfer only PUBLIC_KEY_FILE. Both backups are unencrypted. Commands create new files.";
fn create_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|e| format!("create {path}: {e}"))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("incomplete output {path}: {e}"))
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
            let root = RootBackup::generate(&domain(chain, gen, ver)?, ChainHash::Sha3_384)?;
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
        [cmd @ ("appoint" | "replace"), chain, gen, ver, path, public, tail @ ..] => {
            let d = domain(chain, gen, ver)?;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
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
