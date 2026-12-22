//! Run offline with a separate ML-DSA-87 key per policy seat.
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_node::policy::{Action, Statement};
use postfiat_types::validator_profile::{Approval, ACTIVE};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn sign(secret: &Path, statement: Statement, position: u16, member: &str) -> Result<Approval> {
    let bytes = statement.message(position, member)?;
    let key = statement.signing_key(position, member)?;
    let context = statement.context();
    let proof = signature::sign(ACTIVE, &Zeroizing::new(fs::read(secret)?), context, &bytes)?;
    signature::verify(ACTIVE, &key, context, &bytes, &proof)?;
    let journal = secret
        .canonicalize()?
        .parent()
        .ok_or("missing key directory")?
        .to_owned();
    let slot = match statement.action {
        Action::Release { .. } => format!("release-{}", statement.switch),
        Action::Execute { nonce, .. } => format!("policy-{nonce}"),
    };
    reserve(&journal, &format!("{}-{slot}", statement.genesis), &bytes)?;
    Ok(Approval {
        position,
        signature: bytes_to_hex(&proof),
    })
}

fn reserve(journal: &Path, slot: &str, bytes: &[u8]) -> Result<()> {
    let mark = journal.join(slot);
    // A crash during a write leaves a closed slot. Never reply until both
    // file and parent directory are durable. Retrying identical bytes is safe.
    match File::create_new(&mark) {
        Ok(mut f) => {
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if fs::read(&mark)? != bytes {
                return Err("conflicting commitment".into());
            }
            File::open(&mark)?.sync_all()?;
        }
        Err(e) => return Err(e.into()),
    }
    File::open(journal)?.sync_all()?;
    Ok(())
}

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    match args.as_slice() {
        ["keygen", secret] => {
            let key = signature::keygen(ACTIVE)?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(secret)?;
            file.write_all(&key.private_key)?;
            file.sync_all()?;
            println!("{}", bytes_to_hex(&key.public_key));
        }
        ["sign", secret, path, pos, id] => {
            let statement = serde_json::from_reader(File::open(path)?)?;
            println!(
                "{}",
                serde_json::to_string(&sign(Path::new(secret), statement, pos.parse()?, id)?)?
            );
        }
        _ => return Err("See docs/runbooks/OPERATOR.md for policy-operator commands".into()),
    }
    Ok(())
}

#[test]
fn conflicting_windows_must_be_refused() {
    let dir = tempfile::tempdir().unwrap();
    reserve(dir.path(), "policy-1", b"first").unwrap();
    reserve(dir.path(), "policy-1", b"first").unwrap();
    assert!(reserve(dir.path(), "policy-1", b"shifted").is_err());
}
