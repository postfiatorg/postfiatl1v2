//! Offline signer with separate root and everyday backups.
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_rpc_sdk::root_accounts::{
    phrase, sign_control, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::root_accounts::ChainHash;
use serde::Serialize;
use std::{
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// Collected responses of a ceiling-sized committee for one recovery filing:
/// every member's vote or cancel attestation over an order at the input cap.
const FASTPAY_COLLECTED_FILING_BYTES: usize =
    2 * postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_PARAM_BYTES;

const HELP: &str = "postfiat-root-account create CHAIN GENESIS_HEX VERSION ROOT_BACKUP [SHA3-384|SHA-384]
postfiat-root-account verify-backup CHAIN GENESIS_HEX VERSION ROOT_BACKUP EXPECTED_ADDRESS
postfiat-root-account create-phrase CHAIN GENESIS_HEX VERSION PHRASE_FILE ROOT_BACKUP EVERYDAY_BACKUP [PASSPHRASE] [--account-index N]
postfiat-root-account restore-phrase CHAIN GENESIS_HEX VERSION PHRASE_FILE ROOT_BACKUP EVERYDAY_BACKUP [PASSPHRASE] [--account-index N]
postfiat-root-account verify-phrase CHAIN GENESIS_HEX VERSION PHRASE_FILE EXPECTED_ADDRESS [PASSPHRASE] [--account-index N]
  PASSPHRASE is --passphrase-file FILE (one line, its line ending is dropped) or --exact-passphrase-file FILE (every byte counts).
  create-phrase writes 24 new words, unencrypted, and both backups. restore-phrase rebuilds both backups from the words. verify-phrase writes nothing.
  One phrase holds both keys, so whoever has the words has the whole wallet. A lost passphrase loses the wallet.
  A wrong passphrase, CHAIN, --chain-hash or --account-index restores a different wallet without an error. Compare the address.
  The words restore the original keys only. After an everyday key replacement, sign another replace with the restored root key.
  After a root key rotation the words no longer help. Keep the new root backup.
  restore-phrase and verify-phrase read the words from standard input when PHRASE_FILE is -. All three read the passphrase from it when FILE is -.
  At a terminal they ask for it, and nothing you type is shown.
postfiat-root-account sign-transfer EVERYDAY_BACKUP KEY_EPOCH UNSIGNED_JSON SIGNED_JSON
postfiat-root-account sign FAMILY EVERYDAY_BACKUP KEY_EPOCH UNSIGNED_JSON OUTPUT_JSON
Families: transfer, payment, owned-deposit, fastpay-deposit, asset, escrow, nft, offer, swap-leg-0, swap-leg-1, fastpay-transfer, fastpay-unwrap, fastpay-cancel-transfer and fastpay-cancel-unwrap.
postfiat-root-account genesis-digest GENESIS_FILE
postfiat-root-account governance-key MEMBER_ID BACKUP PUBLIC_MEMBER_FILE
postfiat-root-account governance-policy CHAIN GENESIS_HEX VERSION NONCE INCLUSION_HEIGHT RETIRE_HEIGHT_OR_DASH NEXT_ROSTER_OR_DASH BATCH_FILE [ROSTER_HEIGHT_OR_DASH CANCEL_ROSTER_NONCE_OR_DASH [SUCCESSOR_HEIGHT_OR_DASH CANCEL_PARAMETER_NONCE_OR_DASH]]
postfiat-root-account governance-lane CHAIN GENESIS_HEX VERSION NONCE INCLUSION_HEIGHT BATCH_FILE schedule EFFECTIVE_HEIGHT COMMITTEE_DOMAIN ACTION_FILE
postfiat-root-account governance-lane CHAIN GENESIS_HEX VERSION NONCE INCLUSION_HEIGHT BATCH_FILE cancel SCHEDULED_NONCE
postfiat-root-account governance-relay-fee CHAIN GENESIS_HEX VERSION EVERYDAY_BACKUP PAYER EPOCH SEQUENCE FEE PROPOSED_BATCH FEE_SIGNED_BATCH
postfiat-root-account governance-recover-fee CHAIN GENESIS_HEX VERSION ROOT_BACKUP PAYER EPOCH ROOT_SEQUENCE FEE PROPOSED_BATCH FEE_SIGNED_BATCH
postfiat-root-account governance-sign CHAIN GENESIS_HEX VERSION BACKUP MEMBER_ID ROSTER_POSITION PROPOSED_BATCH SIGNED_BATCH
postfiat-root-account approve-deposit EVERYDAY_BACKUP EPOCH UNSIGNED_DEPOSIT_JSON APPROVAL_FILE
postfiat-root-account cosign-deposit ROOT_BACKUP APPROVAL_FILE SIGNED_FILE
postfiat-root-account recover-deposit ROOT_BACKUP EPOCH UNSIGNED_DEPOSIT_JSON SIGNED_FILE
postfiat-root-account object-receive RECOVERY_ADDRESS OBJECT_BACKUP DESCRIPTOR_FILE
postfiat-root-account sign-object-order FAMILY OBJECT_BACKUP EPOCH DESCRIPTOR_FILE UNSIGNED_FILE SIGNED_FILE
postfiat-root-account attach-issuer-control CONTROL_CERTIFICATE SIGNED_ISSUER_INSTRUCTION OUTPUT_FILE [--data-dir PATH --sponsor-key-file PATH]
  Sponsorship uses postfiat-node beside this executable. Fund the sponsor's 32-byte fee address on root-profile chains.
postfiat-root-account bind-holder-permit EXPECTED_OWNER_ADDRESS OWNER_PUBLIC_KEY_FILE PERMIT_JSON OUTPUT_JSON
postfiat-root-account assemble-fastswap UNSIGNED_FILE AUTHORIZATION_0 AUTHORIZATION_1 TX_FILE
postfiat-root-account assemble-swap UNSIGNED_FILE AUTHORIZATION_0 AUTHORIZATION_1 TX_FILE
postfiat-root-account recover-owned CHAIN GENESIS_HEX VERSION ROOT_BACKUP EPOCH ROOT_SEQUENCE FEE OBJECT_ID OBJECT_VERSION AMOUNT SIGNED_FILE [REPLACEMENT_DESCRIPTOR_FILE] [--asset ISSUED_ASSET_ID]
postfiat-root-account approve-observation CHAIN GENESIS_HEX VERSION EVERYDAY_BACKUP ATTESTOR EPOCH EXPIRY SETTLEMENT_JSON OUTPUT
postfiat-root-account cosign-observation CHAIN GENESIS_HEX VERSION ROOT_BACKUP ATTESTOR EXPIRY APPROVED_JSON OUTPUT
postfiat-root-account recover-observation CHAIN GENESIS_HEX VERSION ROOT_BACKUP ATTESTOR EPOCH EXPIRY SETTLEMENT_JSON OUTPUT
postfiat-root-account approve-object escrow|offer|nft|swap-leg-0|swap-leg-1|fast-asset-control|fastlane-issuer-control|fastlane-exit|fastswap-leg-0|fastswap-leg-1 EVERYDAY_BACKUP KEY_EPOCH UNSIGNED_FILE APPROVAL_FILE
postfiat-root-account cosign-object escrow|offer|nft|swap-leg-0|swap-leg-1|fast-asset-control|fastlane-issuer-control|fastlane-exit|fastswap-leg-0|fastswap-leg-1 ROOT_BACKUP APPROVAL_FILE TX_FILE
postfiat-root-account recover-object escrow|offer|nft|swap-leg-0|swap-leg-1|fast-asset-control|fastlane-issuer-control|fastlane-exit|fastswap-leg-0|fastswap-leg-1 ROOT_BACKUP KEY_EPOCH UNSIGNED_FILE TX_FILE
postfiat-root-account orchard-burn-intent INGRESS_FILE ROOT_SEQUENCE FEE UNSIGNED_BURN
postfiat-root-account assemble-orchard-ingress INGRESS_FILE SIGNED_BURN OUTPUT_FILE
postfiat-root-account approve-business EVERYDAY_BACKUP EPOCH UNSIGNED_ASSET_JSON APPROVAL_FILE
postfiat-root-account cosign-business ROOT_BACKUP APPROVAL_FILE SIGNED_FILE
postfiat-root-account recover-business ROOT_BACKUP EPOCH UNSIGNED_ASSET_JSON SIGNED_FILE
postfiat-root-account approve-payment CHAIN GENESIS_HEX VERSION EVERYDAY_BACKUP ACCOUNT KEY_EPOCH ROOT_SEQUENCE RECIPIENT AMOUNT FEE APPROVAL_FILE [MEMOS_JSON_FILE]
postfiat-root-account cosign-payment CHAIN GENESIS_HEX VERSION ROOT_BACKUP APPROVAL_FILE TX_FILE
postfiat-root-account recover-payment CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH ROOT_SEQUENCE RECIPIENT AMOUNT FEE TX_FILE [MEMOS_JSON_FILE]
postfiat-root-account fastpay-recovery-filing COMMITTEE_JSON COLLECTED_TRANSACTION_JSON OUTPUT_JSON
postfiat-root-account fastpay-transfer-lock UNSIGNED_ORDER LOCKED_ORDER
postfiat-root-account fastpay-unwrap-lock UNSIGNED_ORDER LOCKED_ORDER
postfiat-root-account wrap-cosign CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH SIGNED_DEPOSIT OUTPUT_JSON
postfiat-root-account export-root-public CHAIN GENESIS_HEX VERSION ROOT_BACKUP PUBLIC_ACCOUNT_FILE
postfiat-root-account everyday EVERYDAY_BACKUP PUBLIC_KEY_FILE [ML-DSA-87|SLH-DSA-SHAKE-256s]
postfiat-root-account export-public EVERYDAY_BACKUP PUBLIC_KEY_FILE
postfiat-root-account consent CHAIN GENESIS_HEX VERSION ROOT_ADDRESS KEY_EPOCH EVERYDAY_BACKUP CONSENT_FILE
postfiat-root-account appoint CHAIN GENESIS_HEX VERSION ROOT_BACKUP CONSENT_FILE FEE TX_FILE [INITIAL_LIMIT]
postfiat-root-account payment-limit CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH ATOMS|off FEE TX_FILE [ROOT_SEQUENCE]
postfiat-root-account fastpay-guard CHAIN GENESIS_HEX VERSION ROOT_BACKUP KEY_EPOCH on|off FEE TX_FILE
postfiat-root-account replace CHAIN GENESIS_HEX VERSION ROOT_BACKUP CONSENT_FILE ROOT_SEQUENCE KEY_EPOCH FEE TX_FILE

Set --chain-hash SHA-384 before the command for SHA-384 genesis. The default is SHA3-384. Keep ROOT_BACKUP offline. Run everyday on the everyday device
and consent on the everyday device. Transfer the public consent file to the offline root. Store the two unencrypted backups separately.
All output paths must be new files. replace only prepares the signed control.";

fn parent(path: &str) -> &Path {
    Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn create_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    create_files(&[(path, bytes)])
}

/// Creates every file or, after an error, removes what it wrote. The error names
/// any file it could not remove, because that file can hold words or keys.
fn create_files(files: &[(&str, &[u8])]) -> Result<(), String> {
    create_files_or_undo(files, |path| std::fs::remove_file(path))
}

fn create_files_or_undo(
    files: &[(&str, &[u8])],
    remove: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let mut written = Vec::new();
    let Err(error) = write_files(files, &mut written) else {
        return Ok(());
    };
    let left: Vec<String> = written
        .iter()
        .filter_map(|path| match remove(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Some(format!("{} ({e})", path.display()))
            }
            _ => None,
        })
        .collect();
    if left.is_empty() {
        return Err(error);
    }
    Err(format!(
        "{error}\nThese files can hold the words or keys and could not be removed. Delete them: {}",
        left.join(", ")
    ))
}

/// Lists in `written` every name it puts on disk, temporary ones included.
fn write_files(files: &[(&str, &[u8])], written: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut staged = Vec::new();
    for (path, bytes) in files {
        let mut temp = tempfile::NamedTempFile::new_in(parent(path))
            .map_err(|e| format!("create temporary file: {e}"))?;
        written.push(temp.path().into());
        temp.write_all(bytes)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|e| format!("write output: {e}"))?;
        staged.push((path, temp));
    }
    staged.into_iter().try_for_each(|(path, temp)| {
        temp.persist_noclobber(path)
            .map_err(|e| format!("create {path}: {}", e.error))?;
        written.push(path.into());
        #[cfg(unix)]
        std::fs::File::open(parent(path))
            .and_then(|dir| dir.sync_all())
            .map_err(|e| format!("sync output directory: {e}"))?;
        Ok(())
    })
}

fn encode_backup(b: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut bytes = Zeroizing::new(vec![0u8; 8192]);
    let mut cursor = std::io::Cursor::new(bytes.as_mut_slice());
    serde_json::to_writer(&mut cursor, b).map_err(|_| "cannot encode backup")?;
    let len = cursor.position() as usize;
    bytes.truncate(len);
    Ok(bytes)
}
fn backup(path: &str, b: &impl Serialize) -> Result<(), String> {
    create_file(path, &encode_backup(b)?)
}
fn checked_address(text: &str) -> Result<String, String> {
    let addr: postfiat_types::root_accounts::RootAddress = text.parse()?;
    if addr.checksummed() != text {
        return Err("expected a checksummed root address".into());
    }
    Ok(addr.to_string())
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
fn read_payment_memos(paths: &[&str]) -> Result<Vec<postfiat_types::PaymentMemo>, String> {
    match paths {
        [] => Ok(Vec::new()),
        [path] => serde_json::from_slice(&bounded_read(path, 16_384)?)
            .map_err(|_| "expected an array of payment memos".into()),
        _ => Err("expected one optional memo file".into()),
    }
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
/// Reads words or a passphrase. The error leaves out the path, because words
/// typed there by mistake would reach the terminal and its logs.
fn read_secret(path: &str, prompt: &str) -> Result<Zeroizing<String>, String> {
    const LIMIT: usize = 16 * 1024;
    let mut bytes = Zeroizing::new(Vec::with_capacity(LIMIT + 1));
    let mut read = |input: &mut dyn Read| input.take(LIMIT as u64 + 1).read_to_end(&mut bytes);
    if at_terminal(path) {
        return ask(prompt);
    } else if path == "-" {
        read(&mut std::io::stdin().lock())
    } else {
        std::fs::File::open(path).and_then(|mut file| read(&mut file))
    }
    .map_err(|e| format!("cannot read the words or passphrase: {e}"))?;
    if bytes.len() > LIMIT {
        return Err("the words or passphrase input is too large".into());
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| "the words and passphrase must be UTF-8 text")?;
    Ok(Zeroizing::new(text.into()))
}
fn at_terminal(path: &str) -> bool {
    path == "-" && std::io::stdin().is_terminal()
}

/// Asks for one line at the terminal with its echo off.
#[cfg(unix)]
fn ask(prompt: &str) -> Result<Zeroizing<String>, String> {
    use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions, Termios};
    struct Shown<'a>(std::io::StdinLock<'a>, Termios);
    impl Drop for Shown<'_> {
        fn drop(&mut self) {
            // Flush drops pasted lines after the first. The shell would show
            // them, run them and save them.
            let _ = tcsetattr(&self.0, OptionalActions::Flush, &self.1);
        }
    }
    let failed = |e| format!("cannot hide what you type: {e}");
    let stdin = std::io::stdin().lock();
    let before = tcgetattr(&stdin).map_err(failed)?;
    let mut hidden = before.clone();
    hidden.local_modes.remove(LocalModes::ECHO);
    hidden
        .local_modes
        .insert(LocalModes::ECHONL | LocalModes::ICANON);
    // Flush drops what was typed before the question.
    tcsetattr(&stdin, OptionalActions::Flush, &hidden).map_err(failed)?;
    let shown = Shown(stdin, before);
    eprint!("{prompt}, then press Enter. Nothing you type is shown: ");
    // A terminal hands over at most 4,096 bytes a line, read here without
    // standard input's own buffer, which is never wiped.
    let mut line = Zeroizing::new([0u8; 4096]);
    let read = rustix::io::read(&shown.0, &mut line[..])
        .map_err(|e| format!("cannot read the words or passphrase: {e}"))?;
    // The terminal cuts a longer line but keeps its end, so a full buffer is
    // the only sign of it.
    if read == line.len() {
        return Err("the line is too long for a terminal, use a file".into());
    }
    let text = std::str::from_utf8(&line[..read])
        .map_err(|_| "the words and passphrase must be UTF-8 text")?;
    let text = text.strip_suffix('\n').ok_or("nothing was typed")?;
    Ok(Zeroizing::new(text.into()))
}
#[cfg(not(unix))]
fn ask(_: &str) -> Result<Zeroizing<String>, String> {
    Err("typing cannot be hidden on this system, use a file or a pipe".into())
}

struct PhraseOptions<'a> {
    passphrase: Option<(&'a str, bool)>,
    account_index: u32,
}

/// Checks the options and reads nothing, so a mistake shows before any question.
fn phrase_options<'a>(words: &str, mut options: &[&'a str]) -> Result<PhraseOptions<'a>, String> {
    let (mut passphrase, mut account_index) = (None, 0);
    while let [name, value, rest @ ..] = options {
        // The last one would win, and the wallet would silently be another. The
        // error leaves out the name, because it can be a word typed by mistake.
        if rest.iter().step_by(2).any(|other| other == name) {
            return Err("an option is given more than once".into());
        }
        match *name {
            "--passphrase-file" | "--exact-passphrase-file" => {
                if words == "-" && *value == "-" {
                    return Err("only one of the words and the passphrase can be -".into());
                }
                let exact = *name == "--exact-passphrase-file";
                if exact && at_terminal(value) {
                    return Err("--exact-passphrase-file needs a file or a pipe".into());
                }
                if passphrase.replace((*value, exact)).is_some() {
                    return Err("give one passphrase file".into());
                }
            }
            "--account-index" => {
                account_index = number(value)?;
                if account_index > i32::MAX as u32 {
                    return Err("account index exceeds 31 bits".into());
                }
            }
            _ => return Err(HELP.into()),
        }
        options = rest;
    }
    if !options.is_empty() {
        return Err(HELP.into());
    }
    Ok(PhraseOptions {
        passphrase,
        account_index,
    })
}

impl PhraseOptions<'_> {
    /// `new` asks twice at a terminal: a typing mistake in a new wallet's
    /// passphrase would lose the wallet.
    fn read_passphrase(&self, new: bool) -> Result<Zeroizing<String>, String> {
        let Some((path, exact)) = self.passphrase else {
            return Ok(Zeroizing::default());
        };
        let text = read_secret(path, "Type the passphrase")?;
        if new && at_terminal(path) && *ask("Type the passphrase again")? != *text {
            return Err("the two passphrases differ".into());
        }
        if exact {
            if text.is_empty() {
                return Err("the passphrase file is empty".into());
            }
            return Ok(text);
        }
        let line = text.strip_suffix('\n').unwrap_or(&text);
        let line = line.strip_suffix('\r').unwrap_or(line);
        // A stray byte here would silently name a different wallet.
        if line.is_empty() || line.contains(|c: char| c.is_control() || c == '\u{feff}') {
            return Err("the passphrase must be one line of text".into());
        }
        Ok(Zeroizing::new(line.into()))
    }
}
const ASK_WORDS: &str = "Type the 24 words with spaces between them";
#[derive(serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OrchardIngressFile {
    schema: String,
    payload: postfiat_types::AssetOrchardIngressV2ActionPayload,
}

fn read_orchard_delivery(path: &str, hash: ChainHash) -> Result<OrchardIngressFile, String> {
    let file: OrchardIngressFile = serde_json::from_slice(&bounded_read(path, 1024 * 1024)?)
        .map_err(|e| format!("invalid Orchard ingress: {e}"))?;
    let p = &file.payload;
    let postfiat_types::AssetTransactionOperation::AssetBurn(burn) =
        &p.burn_transaction.unsigned.operation
    else {
        return Err("expected an asset burn".into());
    };
    let digest = postfiat_types::asset_orchard_account_delivery(
        hash,
        &p.pool_id,
        &p.asset_id,
        p.amount,
        &p.output_commitment,
        &p.encrypted_output,
        p.commitment_opening.as_ref(),
    );
    if file.schema != "postfiat-asset-orchard-ingress-file-v2"
        || burn.orchard_delivery.as_ref() != Some(&digest)
        || p.amount != burn.amount
        || p.asset_id != burn.asset_id
        || burn.owner != p.burn_transaction.unsigned.source
    {
        return Err("Orchard delivery differs from the burn intent".into());
    }
    Ok(file)
}

// The node owns both the local ledger reader and the fee signer. Only pass
// the assembled public filing and paths to the node from this installation.
fn sponsor_issuer_control(
    filing: &[u8],
    data_dir: &str,
    key: &str,
    output: &str,
) -> Result<(), String> {
    let node = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(format!("postfiat-node{}", std::env::consts::EXE_SUFFIX));
    let mut input = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    input.write_all(filing).map_err(|e| e.to_string())?;
    let result = std::process::Command::new(&node)
        .args([
            "fastlane-submission-fee-sign",
            "--data-dir",
            data_dir,
            "--fastlane-primary-file",
        ])
        .arg(input.path())
        .args(["--sponsor-key-file", key, "--output-file", output])
        .output()
        .map_err(|e| format!("cannot run {}: {e}", node.display()))?;
    if !result.status.success() {
        let errors = String::from_utf8_lossy(&result.stderr);
        return Err(errors
            .lines()
            .next()
            .unwrap_or("sponsor signing failed")
            .into());
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let explicit_hash = args.first() == Some(&"--chain-hash");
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
        ["verify-backup", chain, gen, ver, path, expected] => {
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let expected: postfiat_types::root_accounts::RootAddress =
                expected.parse().map_err(|_| "invalid expected address")?;
            if expected != root.address {
                return Err("backup does not match the expected address".into());
            }
            let mut domain = domain(chain, gen, ver)?;
            domain.chain_hash = root.chain_hash();
            let public = root.public_key(&domain)?;
            println!(
                "{}",
                serde_json::json!({
                    "address": expected.checksummed(),
                    "general_hash": domain.chain_hash,
                    "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&public),
                })
            );
            Ok(())
        }
        ["bind-holder-permit", owner, public, input, output] => {
            let owner: postfiat_types::root_accounts::RootAddress =
                owner.parse().map_err(|_| "invalid recovery owner")?;
            let mut permit: postfiat_types::FastHolderPermitV1 =
                serde_json::from_slice(&bounded_read(input, 128 * 1024)?)
                    .map_err(|_| "invalid holder permit")?;
            let key = bounded_read(public, 8192)?;
            if key.as_slice() != permit.owner_pubkey
                || permit
                    .recovery_address
                    .as_deref()
                    .is_some_and(|prior| prior != owner.to_string())
            {
                return Err("permit does not match the expected owner".into());
            }
            permit.recovery_address = Some(owner.to_string());
            permit.permit_id = permit
                .computed_id()
                .map_err(|_| "invalid holder permit terms")?;
            create_file(
                output,
                &serde_json::to_vec(&permit).map_err(|e| e.to_string())?,
            )
        }
        ["genesis-digest", file] => {
            let bytes = bounded_read(file, 1024 * 1024)?;
            let genesis = postfiat_types::Genesis::from_json(
                std::str::from_utf8(&bytes).map_err(|_| "invalid genesis text")?,
            )
            .map_err(|error| error.to_string())?;
            println!("{}", postfiat_execution::genesis_hash(&genesis));
            Ok(())
        }
        ["governance-key", id, path, public] => {
            let key = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate()?;
            if Path::new(public).exists() || path == public {
                return Err("public output exists or aliases backup".into());
            }
            let member = key.member(id.to_string());
            backup(path, &key)?;
            create_file(
                public,
                &serde_json::to_vec(&member).map_err(|_| "cannot encode governance member")?,
            )
        }
        ["governance-policy", chain, gen, ver, nonce, height, stop, roster, path, schedule @ ..] => {
            use postfiat_types::root_accounts::{account_policy_batch_id, GovernanceApproval};
            let domain = domain(chain, gen, ver)?;
            let optional_number = |text: &str| {
                if text == "-" {
                    Ok(None)
                } else {
                    number(text).map(Some)
                }
            };
            let (
                roster_effective_height,
                cancel_roster_nonce,
                successor_height,
                cancel_parameter_nonce,
            ) = match *schedule {
                [] => (None, None, None, None),
                [effective, cancel] => (
                    optional_number(effective)?,
                    optional_number(cancel)?,
                    None,
                    None,
                ),
                [effective, cancel, suite_height, cancel_params] => (
                    optional_number(effective)?,
                    optional_number(cancel)?,
                    optional_number(suite_height)?,
                    optional_number(cancel_params)?,
                ),
                _ => return Err(HELP.into()),
            };
            let approval = GovernanceApproval {
                lane_control: None,
                relay_fee: None,
                successor: successor_height.map(|effective_height| {
                    postfiat_types::root_accounts::EverydaySuccessor {
                        scheme: postfiat_types::root_accounts::SUCCESSOR
                            .algorithm_id()
                            .into(),
                        effective_height,
                    }
                }),
                cancel_parameter_nonce,
                roster_effective_height,
                cancel_roster_nonce,
                nonce: number(nonce)?,
                inclusion_height: number(height)?,
                retire_everyday_at: match *stop {
                    "-" => None,
                    _ => Some(number(stop)?),
                },
                next_roster: match *roster {
                    "-" => None,
                    _ => Some(
                        serde_json::from_slice(&bounded_read(roster, 1024 * 1024)?)
                            .map_err(|_| "invalid governance roster")?,
                    ),
                },
                witnesses: Vec::new(),
            };
            let id = account_policy_batch_id(hash, &domain.genesis, &approval)?;
            let mut batch = postfiat_types::GovernanceActionBatch::new(id, vec![]);
            batch.root_approval = Some(approval);
            create_file(
                path,
                &serde_json::to_vec(&batch).map_err(|_| "cannot encode account policy")?,
            )
        }
        ["governance-lane", chain, gen, ver, nonce, inclusion, path, command @ ..] => {
            use postfiat_types::root_accounts::{
                account_policy_batch_id, GovernanceApproval, LaneControlChange,
            };
            let domain = domain(chain, gen, ver)?;
            let height = number(inclusion)?;
            let change = match *command {
                ["schedule", effective, committee, action] => {
                    let committee: postfiat_types::FastSwapCommitteeDomainV1 =
                        serde_json::from_slice(&bounded_read(committee, 64 * 1024)?)
                            .map_err(|_| "invalid committee domain")?;
                    let action: postfiat_types::FastLaneControlActionV1 =
                        serde_json::from_slice(&bounded_read(action, 16 * 1024 * 1024)?)
                            .map_err(|_| "invalid lane control action")?;
                    let effective_height = number(effective)?;
                    if committee.chain.chain_id != domain.chain_id
                        || committee.chain.genesis_hash.0 != domain.genesis
                        || committee.chain.protocol_version != domain.protocol_version
                        || effective_height <= height
                        || !action.requires_governance_schedule()
                    {
                        return Err(
                            "lane action, domain or future execution height does not match".into(),
                        );
                    }
                    LaneControlChange::Schedule {
                        committee,
                        action_digest: action
                            .digest()
                            .map_err(|_| "invalid lane control encoding")?,
                        effective_height,
                    }
                }
                ["cancel", scheduled_nonce] => LaneControlChange::Cancel {
                    scheduled_nonce: number(scheduled_nonce)?,
                },
                _ => return Err(HELP.into()),
            };
            let approval = GovernanceApproval {
                lane_control: Some(change),
                relay_fee: None,
                successor: None,
                cancel_parameter_nonce: None,
                next_roster: None,
                roster_effective_height: None,
                cancel_roster_nonce: None,
                retire_everyday_at: None,
                nonce: number(nonce)?,
                inclusion_height: height,
                witnesses: Vec::new(),
            };
            let id = account_policy_batch_id(hash, &domain.genesis, &approval)?;
            let mut batch = postfiat_types::GovernanceActionBatch::new(id, vec![]);
            batch.root_approval = Some(approval);
            create_file(
                path,
                &serde_json::to_vec(&batch)
                    .map_err(|_| "cannot encode lane governance proposal")?,
            )
        }
        [mode @ ("governance-relay-fee" | "governance-recover-fee"), chain, gen, ver, path, payer, epoch, sequence, fee, input, output] =>
        {
            use postfiat_types::root_accounts::{
                account_policy_batch_id, governance_body, GovernanceRelayFee, RootAddress,
            };
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            enum Payer {
                Everyday(EverydayBackup),
                Recovery(RootBackup),
            }
            let backup = bounded_read(path, 8192)?;
            let (wallet, scheme, public_key) = if *mode == "governance-recover-fee" {
                let wallet: RootBackup =
                    serde_json::from_slice(&backup).map_err(|_| "invalid root backup")?;
                let key = wallet.public_key(&d)?;
                if wallet.address != payer.parse::<RootAddress>().map_err(|_| "invalid payer")? {
                    return Err("relay payer differs from the restored root".into());
                }
                (
                    Payer::Recovery(wallet),
                    postfiat_types::root_accounts::ROOT,
                    key,
                )
            } else {
                let wallet: EverydayBackup =
                    serde_json::from_slice(&backup).map_err(|_| "invalid everyday backup")?;
                let key = wallet.restore()?;
                (Payer::Everyday(wallet), key.scheme, key.public_key)
            };
            let mut batch: postfiat_types::GovernanceActionBatch =
                serde_json::from_slice(&bounded_read(input, 16 * 1024 * 1024)?)
                    .map_err(|_| "invalid proposed batch")?;
            let auth = batch
                .root_approval
                .as_mut()
                .ok_or("missing governance proposal")?;
            if auth.relay_fee.is_some() || !auth.witnesses.is_empty() {
                return Err("attach one fee before collecting quorum signatures".into());
            }
            // Legacy action IDs use their own codecs. Policy-only IDs include the fee terms.
            let policy_only = account_policy_batch_id(hash, &d.genesis, auth)
                .ok()
                .as_ref()
                == Some(&batch.batch_id);
            let epoch = number(epoch)?;
            auth.relay_fee = Some(GovernanceRelayFee {
                payer: payer
                    .parse::<RootAddress>()
                    .map_err(|_| "invalid payer")?
                    .to_string(),
                epoch,
                sequence: number(sequence)?,
                fee: number(fee)?,
                scheme: scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&public_key),
                signature_hex: String::new(),
            });
            if policy_only {
                batch.batch_id = account_policy_batch_id(hash, &d.genesis, auth)?;
            }
            let body = governance_body(hash, &d.genesis, &batch)?;
            let relay = batch
                .root_approval
                .as_mut()
                .and_then(|a| a.relay_fee.as_mut())
                .ok_or("missing relay fee")?;
            let signature = match wallet {
                Payer::Everyday(w) => w.sign(epoch, &GovernanceRelayFee::signed_message(&body))?,
                Payer::Recovery(w) => w.sign_governance_relay(&d, epoch, &body)?,
            };
            relay.signature_hex = bytes_to_hex(&signature);
            relay.verify(&body)?;
            create_file(
                output,
                &serde_json::to_vec(&batch).map_err(|_| "cannot encode fee")?,
            )
        }
        ["governance-sign", chain, gen, ver, path, id, pos, input, output] => {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let key: postfiat_rpc_sdk::root_accounts::GovernanceBackup =
                serde_json::from_slice(&bounded_read(path, 4096)?)
                    .map_err(|_| "invalid governance backup")?;
            let mut batch = serde_json::from_slice(&bounded_read(input, 16 * 1024 * 1024)?)
                .map_err(|_| "invalid proposed batch")?;
            key.approve(&d, &mut batch, id, number(pos)?)?;
            create_file(
                output,
                &serde_json::to_vec(&batch).map_err(|_| "cannot encode signed batch")?,
            )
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
        [cmd @ ("create-phrase" | "restore-phrase"), chain, gen, ver, words, root_path, day_path, options @ ..] =>
        {
            let mut domain = domain(chain, gen, ver)?;
            domain.chain_hash = hash;
            let options = phrase_options(words, options)?;
            let new = *cmd == "create-phrase";
            if new && *words == "-" {
                return Err("create-phrase needs a file name for the words, not -".into());
            }
            let outputs = [*words, *root_path, *day_path];
            for path in &outputs[usize::from(!new)..] {
                if Path::new(path).symlink_metadata().is_ok() {
                    return Err(format!("create {path}: the file already exists"));
                }
            }
            let passphrase = options.read_passphrase(new)?;
            let mut text = if new {
                phrase::generate()?
            } else {
                read_secret(words, ASK_WORDS)?
            };
            let (root, day) = phrase::backups(&domain, &text, &passphrase, options.account_index)?;
            // Words first: if the process dies in between, they alone restore the wallet.
            let mut files = Vec::new();
            if new {
                text.push('\n');
                files.push((*words, text.as_bytes()));
            }
            let (root_bytes, day_bytes) = (encode_backup(&root)?, encode_backup(&day)?);
            files.extend([(*root_path, &root_bytes[..]), (*day_path, &day_bytes[..])]);
            create_files(&files)?;
            println!("{}", root.address.checksummed());
            if !new {
                eprintln!("Compare this address with the one you wrote down. If they differ, this is another wallet: check the passphrase, CHAIN, --chain-hash and --account-index.");
            }
            Ok(())
        }
        ["verify-phrase", chain, gen, ver, words, expected, options @ ..] => {
            let mut domain = domain(chain, gen, ver)?;
            domain.chain_hash = hash;
            let expected: postfiat_types::root_accounts::RootAddress =
                expected.parse().map_err(|_| "invalid expected address")?;
            let options = phrase_options(words, options)?;
            let passphrase = options.read_passphrase(false)?;
            let words = read_secret(words, ASK_WORDS)?;
            let (root, _) = phrase::backups(&domain, &words, &passphrase, options.account_index)?;
            if root.address != expected {
                return Err("the words do not match the expected address".into());
            }
            println!("{}", expected.checksummed());
            Ok(())
        }
        ["everyday", path, public, chosen @ ..] if chosen.len() <= 1 => {
            if Path::new(public).exists() || path == public {
                return Err("public output already exists or aliases backup".into());
            }
            let b = EverydayBackup::generate_for(chosen.first().copied().unwrap_or("ML-DSA-87"))?;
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
        ["attach-issuer-control", cert, approval, output, options @ ..] => {
            use postfiat_types::{FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1};
            let certificate = serde_json::from_slice(&bounded_read(cert, 1024 * 1024)?)
                .map_err(|e| e.to_string())?;
            let approval = serde_json::from_slice(&bounded_read(approval, 512 * 1024)?)
                .map_err(|e| e.to_string())?;
            let transaction = FastLanePrimaryTransactionV1 {
                operation: FastLanePrimaryOperationV1::IssuerControl {
                    submission_fee: None,
                    certificate,
                    approval,
                },
            };
            transaction
                .canonical_bytes()
                .map_err(|e| format!("invalid issuer control: {e:?}"))?;
            let filing = serde_json::to_vec(&transaction).map_err(|e| e.to_string())?;
            match options {
                [] => create_file(output, &filing),
                ["--data-dir", dir, "--sponsor-key-file", key]
                | ["--sponsor-key-file", key, "--data-dir", dir] => {
                    sponsor_issuer_control(&filing, dir, key, output)
                }
                _ => Err(HELP.into()),
            }
        }
        ["object-receive", owner, path, output] => {
            use postfiat_types::root_accounts::{object_key::ObjectKey, RootAddress};
            let backup: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid object backup")?;
            let owner = owner
                .parse::<RootAddress>()
                .map_err(|_| "invalid recovery address")?;
            let key = backup.restore()?;
            create_file(
                output,
                &ObjectKey::encode(owner, key.scheme, &key.public_key)?,
            )?;
            println!("{}", owner.checksummed());
            Ok(())
        }
        ["sign-object-order", family, path, epoch, descriptor, input, output] => {
            let backup: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid object backup")?;
            let signed = postfiat_rpc_sdk::root_accounts::sign_transaction_with_object_key(
                &backup,
                number(epoch)?,
                family,
                &bounded_read(input, 256 * 1024)?,
                Some(&bounded_read(descriptor, 8192)?),
            )?;
            create_file(output, &signed)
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
            let epoch = number(epoch)?;
            let input = bounded_read(input, 128 * 1024)?;
            let signed = if explicit_hash {
                postfiat_rpc_sdk::root_accounts::sign_everyday_transaction_for_hash(
                    &key, epoch, family, &input, hash,
                )
            } else {
                postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
                    &key, epoch, family, &input,
                )
            }?;
            create_file(output, &signed)
        }
        ["recover-owned", chain, gen, ver, path, epoch, seq, fee, id, version, amount, output, descriptor @ ..]
            if descriptor.len() <= 3 =>
        {
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = root.chain_hash();
            let (descriptor, asset) = match descriptor {
                [files @ .., "--asset", asset] if files.len() <= 1 => (files, *asset),
                files if files.len() <= 1 => (files, "PFT"),
                _ => {
                    return Err(
                        "expected an optional replacement descriptor and --asset value".into(),
                    )
                }
            };
            let rebind_descriptor = descriptor
                .first()
                .map(|file| bounded_read(file, 8192).map(|bytes| bytes_to_hex(&bytes)))
                .transpose()?;
            let object = postfiat_types::RecoverOwnedObject {
                rebind_descriptor,
                account: root.address.to_string(),
                epoch: number(epoch)?,
                asset: asset.into(),
                amount: number(amount)?,
                input: postfiat_types::OwnedObjectRef {
                    id: (*id).into(),
                    version: number(version)?,
                },
            };
            create_file(
                output,
                &postfiat_rpc_sdk::root_accounts::sign_owned_recovery(
                    &root,
                    &d,
                    object,
                    number(seq)?,
                    number(fee)?,
                )?,
            )
        }
        ["approve-observation", chain, gen, ver, path, who, epoch, expiry, input, output] => {
            use postfiat_rpc_sdk::root_accounts::objects::{sign_observation, Signer};
            let day: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let bytes = sign_observation(
                &domain(chain, gen, ver)?,
                &bounded_read(input, 1024 * 1024)?,
                who,
                number(expiry)?,
                Signer::Approve(&day, number(epoch)?),
            )?;
            create_file(output, &bytes)
        }
        ["cosign-observation", chain, gen, ver, path, who, expiry, input, output]
        | ["recover-observation", chain, gen, ver, path, who, _, expiry, input, output] => {
            use postfiat_rpc_sdk::root_accounts::objects::{sign_observation, Signer};
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = root.chain_hash();
            let signer = if args[0] == "cosign-observation" {
                Signer::Cosign(&root)
            } else {
                Signer::Recover(&root, number(args[6])?)
            };
            let bytes = sign_observation(
                &d,
                &bounded_read(input, 1024 * 1024)?,
                who,
                number(expiry)?,
                signer,
            )?;
            create_file(output, &bytes)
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
        ["approve-deposit", day, epoch, source, output] => {
            use postfiat_rpc_sdk::root_accounts::deposit;
            let key = serde_json::from_slice(&bounded_read(day, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let input = serde_json::from_slice(&bounded_read(source, 1024 * 1024)?)
                .map_err(|_| "invalid unsigned deposit")?;
            create_file(
                output,
                &serde_json::to_vec(&deposit::approve(&key, number(epoch)?, input)?)
                    .map_err(|_| "cannot encode deposit approval")?,
            )
        }
        ["cosign-deposit", root, source, output] | ["recover-deposit", root, _, source, output] => {
            use postfiat_rpc_sdk::root_accounts::deposit;
            let key = serde_json::from_slice(&bounded_read(root, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let raw = bounded_read(source, 1024 * 1024)?;
            let signed = if args[0] == "cosign-deposit" {
                let a: deposit::Approval =
                    serde_json::from_slice(&raw).map_err(|_| "invalid deposit approval")?;
                deposit::sign(&key, hash, a.epoch, a.input, Some(&a.signature))?
            } else {
                let input = serde_json::from_slice(&raw).map_err(|_| "invalid deposit input")?;
                deposit::sign(&key, hash, number(args[2])?, input, None)?
            };
            create_file(
                output,
                &serde_json::to_vec(&signed).map_err(|_| "cannot encode signed deposit")?,
            )
        }
        ["assemble-fastswap", intent, first, second, path] => {
            use postfiat_types::{
                FastSwapAuthorizationV1, FastSwapIntentV1, SignedFastSwapIntentV1,
            };
            let intent: FastSwapIntentV1 =
                serde_json::from_slice(&bounded_read(intent, 1024 * 1024)?)
                    .map_err(|e| e.to_string())?;
            intent
                .validate_canonical_shape()
                .map_err(|e| format!("invalid intent: {e:?}"))?;
            let read = |file, role, key: &[u8]| -> Result<FastSwapAuthorizationV1, String> {
                let auth: FastSwapAuthorizationV1 =
                    serde_json::from_slice(&bounded_read(file, 128 * 1024)?)
                        .map_err(|e| e.to_string())?;
                if auth.role != role || auth.public_key != key {
                    return Err("unexpected owner authorization".into());
                }
                Ok(auth)
            };
            let authorization_0 = read(first, 0, &intent.party_0.owner_pubkey)?;
            let authorization_1 = read(second, 1, &intent.party_1.owner_pubkey)?;
            create_file(
                path,
                &serde_json::to_vec(&SignedFastSwapIntentV1 {
                    intent,
                    authorization_0,
                    authorization_1,
                })
                .map_err(|e| e.to_string())?,
            )
        }
        ["assemble-swap", intent, first, second, path] => {
            let tx = postfiat_types::SignedAtomicSwapTransaction {
                unsigned: serde_json::from_slice(&bounded_read(intent, 128 * 1024)?)
                    .map_err(|e| e.to_string())?,
                authorization_0: serde_json::from_slice(&bounded_read(first, 128 * 1024)?)
                    .map_err(|e| e.to_string())?,
                authorization_1: serde_json::from_slice(&bounded_read(second, 128 * 1024)?)
                    .map_err(|e| e.to_string())?,
            };
            tx.validate()?;
            create_file(path, &serde_json::to_vec(&tx).map_err(|e| e.to_string())?)
        }
        ["approve-object", family, path, epoch, input, output] => {
            use postfiat_rpc_sdk::root_accounts::objects::{sign, Signer};
            let key = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            create_file(
                output,
                &sign(
                    family,
                    &bounded_read(input, 128 * 1024)?,
                    Signer::Approve(&key, number(epoch)?),
                )?,
            )
        }
        ["cosign-object", family, path, input, output]
        | ["recover-object", family, path, _, input, output] => {
            use postfiat_rpc_sdk::root_accounts::objects::{sign, Signer};
            let key = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let signer = if args[0] == "cosign-object" {
                Signer::Cosign(&key)
            } else {
                Signer::Recover(&key, number(args[3])?)
            };
            create_file(
                output,
                &sign(family, &bounded_read(input, 128 * 1024)?, signer)?,
            )
        }
        ["orchard-burn-intent", input, sequence, fee, output] => {
            let file = read_orchard_delivery(input, hash)?;
            let mut unsigned = file.payload.burn_transaction.unsigned;
            unsigned.root_business = None;
            unsigned.sequence = number(sequence)?;
            unsigned.fee = number(fee)?;
            create_file(
                output,
                &serde_json::to_vec(&unsigned).map_err(|_| "cannot encode burn")?,
            )
        }
        ["assemble-orchard-ingress", input, signed, output] => {
            let mut file = read_orchard_delivery(input, hash)?;
            let burn: postfiat_types::SignedAssetTransaction =
                serde_json::from_slice(&bounded_read(signed, 256 * 1024)?)
                    .map_err(|_| "invalid signed burn")?;
            burn.validate()?;
            let original = &file.payload.burn_transaction.unsigned;
            let proposed = &burn.unsigned;
            if proposed.operation != original.operation
                || proposed.source != original.source
                || proposed.chain_id != original.chain_id
                || proposed.genesis_hash != original.genesis_hash
                || proposed.protocol_version != original.protocol_version
            {
                return Err("signed burn differs from the original delivery or chain".into());
            }
            file.payload.burn_transaction = burn;
            create_file(
                output,
                &serde_json::to_vec(&file).map_err(|_| "cannot encode ingress")?,
            )
        }
        ["approve-business", path, epoch, input, output] => {
            let key: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let mut tx = serde_json::from_slice(&bounded_read(input, 1024 * 1024)?)
                .map_err(|_| "invalid business operation")?;
            postfiat_rpc_sdk::root_accounts::approve_business(&key, &mut tx, number(epoch)?)?;
            create_file(
                output,
                &serde_json::to_vec(&tx).map_err(|_| "cannot encode approval")?,
            )
        }
        ["cosign-business", path, input, output] | ["recover-business", path, _, input, output] => {
            let key: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let mut tx: postfiat_types::UnsignedAssetTransaction =
                serde_json::from_slice(&bounded_read(input, 1024 * 1024)?)
                    .map_err(|_| "invalid business operation")?;
            if tx.operation.is_root_control() {
                return Err("expected a business operation".into());
            }
            if args[0] == "recover-business" {
                if tx.root_business.is_some() {
                    return Err("expected unsigned recovery operation".into());
                }
                tx.signature_algorithm_id =
                    postfiat_types::root_accounts::ROOT.algorithm_id().into();
                tx.everyday_intent = None;
                tx.root_business = Some(postfiat_types::RootBusinessAuthorization {
                    epoch: number(args[2])?,
                    everyday_approval: None,
                });
            } else if tx
                .root_business
                .as_ref()
                .and_then(|a| a.everyday_approval.as_ref())
                .is_none()
            {
                return Err("expected everyday business approval".into());
            }
            let mut d = domain(
                &tx.chain_id,
                &tx.genesis_hash,
                &tx.protocol_version.to_string(),
            )?;
            d.chain_hash = hash;
            eprintln!(
                "chain {} genesis {} source {} root sequence {} fee {} operation {}",
                d.chain_id,
                tx.genesis_hash,
                key.address.checksummed(),
                tx.sequence,
                tx.fee,
                serde_json::to_string(&tx.operation).map_err(|_| "invalid operation")?
            );
            create_file(
                output,
                &postfiat_rpc_sdk::root_accounts::sign_root_unsigned(&key, &d, tx)?,
            )
        }
        ["approve-payment", chain, gen, ver, path, account, epoch, seq, recipient, amount, fee, output, memo_file @ ..] =>
        {
            let d = domain(chain, gen, ver)?;
            let key: EverydayBackup = serde_json::from_slice(&bounded_read(path, 8192)?)
                .map_err(|_| "invalid everyday backup")?;
            let mut payment = postfiat_types::RootPayment {
                account: checked_address(account)?,
                recipient: checked_address(recipient)?,
                epoch: number(epoch)?,
                amount: number(amount)?,
                memos: read_payment_memos(memo_file)?,
                everyday_approval: None,
            };
            let sequence: u64 = number(seq)?;
            let fee: u64 = number(fee)?;
            postfiat_rpc_sdk::root_accounts::approve_payment(
                &key,
                &d,
                &mut payment,
                sequence,
                fee,
            )?;
            create_file(
                output,
                &serde_json::to_vec(&(payment, sequence, fee))
                    .map_err(|_| "cannot encode approval")?,
            )
        }
        ["cosign-payment", chain, gen, ver, path, approval, output] => {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let (payment, sequence, fee): (postfiat_types::RootPayment, u64, u64) =
                serde_json::from_slice(&bounded_read(approval, 72 * 1024)?)
                    .map_err(|_| "invalid payment approval")?;
            if payment.everyday_approval.is_none() {
                return Err("expected everyday payment approval".into());
            }
            eprintln!("chain {chain} genesis {gen} version {ver} co-signed native payment from {} to {} amount {} fee {fee} epoch {} root sequence {sequence}", root.address.checksummed(), payment.recipient, payment.amount, payment.epoch);
            create_file(
                output,
                &postfiat_rpc_sdk::root_accounts::sign_root_payment(
                    &root, &d, payment, sequence, fee,
                )?,
            )
        }
        ["recover-payment", chain, gen, ver, path, epoch, seq, recipient, amount, fee, output, memo_file @ ..] =>
        {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let payment = postfiat_types::RootPayment {
                account: root.address.to_string(),
                recipient: checked_address(recipient)?,
                epoch: number(epoch)?,
                amount: number(amount)?,
                memos: read_payment_memos(memo_file)?,
                everyday_approval: None,
            };
            eprintln!("chain {chain} genesis {gen} version {ver} native recovery from {} to {recipient} amount {amount} fee {fee} epoch {epoch} root sequence {seq}", root.address.checksummed());
            create_file(
                output,
                &postfiat_rpc_sdk::root_accounts::sign_root_payment(
                    &root,
                    &d,
                    payment,
                    number(seq)?,
                    number(fee)?,
                )?,
            )
        }
        ["fastpay-recovery-filing", committee, collected, output]
        | ["fastpay-recovery-filing", "--text-form", committee, collected, output] => {
            // `--text-form`: a chain before its compact recovery activation
            // height takes the tag 6/7 filing.
            let compact = !args.contains(&"--text-form");
            // A ceiling-sized committee and every member's response, before the
            // builder keeps a quorum and compacts the filing.
            let committee = serde_json::from_slice(&bounded_read(
                committee,
                postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_PARAM_BYTES,
            )?)
            .map_err(|e| format!("invalid committee: {e}"))?;
            let collected: postfiat_types::FastLanePrimaryTransactionV1 =
                serde_json::from_slice(&bounded_read(collected, FASTPAY_COLLECTED_FILING_BYTES)?)
                    .map_err(|e| format!("invalid collected transaction: {e}"))?;
            let filing = postfiat_rpc_sdk::build_fastpay_recovery_filing_in_form(
                &committee,
                collected.operation,
                compact,
            )?;
            create_file(
                output,
                &serde_json::to_vec(&filing).map_err(|e| e.to_string())?,
            )
        }
        ["fastpay-compact-filing", input, output] => {
            // A filing without witnesses (a confirmation), in the compact form
            // a chain takes from its compact recovery activation height.
            let filing: postfiat_types::FastLanePrimaryTransactionV1 =
                serde_json::from_slice(&bounded_read(input, FASTPAY_COLLECTED_FILING_BYTES)?)
                    .map_err(|e| format!("invalid filing: {e}"))?;
            let compact = filing
                .compacted()
                .map_err(|e| format!("FastPay filing encoding failed: {e:?}"))?;
            create_file(
                output,
                &serde_json::to_vec(&compact).map_err(|e| e.to_string())?,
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
        [command @ ("fastpay-guard" | "payment-limit"), chain, gen, ver, path, epoch, setting, fee, output, rest @ ..] =>
        {
            let mut d = domain(chain, gen, ver)?;
            d.chain_hash = hash;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            let limit = if *command == "payment-limit" && *setting != "off" {
                Some(number(setting)?)
            } else {
                None
            };
            let enabled = match *setting {
                "on" if *command == "fastpay-guard" => true,
                "off" => false,
                _ if limit.is_some() => true,
                _ => return Err("guard setting must be on or off".into()),
            };
            let epoch: u64 = number(epoch)?;
            let sequence = match *rest {
                [] => epoch.checked_add(1).ok_or("key epoch exhausted")?,
                [seq] => number(seq)?,
                _ => return Err(HELP.into()),
            };
            let tx = postfiat_rpc_sdk::root_accounts::sign_spending_guard(
                &root,
                &d,
                epoch,
                sequence,
                enabled,
                limit,
                number(fee)?,
            )?;
            create_file(output, &tx)
        }
        [cmd @ ("appoint" | "replace"), chain, gen, ver, path, public, tail @ ..] => {
            let mut d = domain(chain, gen, ver)?;
            let root: RootBackup = serde_json::from_slice(&bounded_read(path, 4096)?)
                .map_err(|_| "invalid root backup")?;
            d.chain_hash = hash;
            let mut consent: postfiat_types::EverydayKeyAppointment =
                serde_json::from_slice(&bounded_read(public, 48 * 1024)?)
                    .map_err(|_| "invalid public appointment consent")?;
            let pk = consent.everyday_key()?;
            let (seq, epoch, fee, output, op) = match (*cmd, tail) {
                ("appoint", [fee, out, limit]) => {
                    consent.initial_limit = Some(number(limit)?);
                    (1, 0, number(fee)?, out, Operation::Appoint(consent))
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_removal_names_every_file_that_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_str().unwrap().to_string();
        let (words, root, day) = (path("words"), path("root"), path("day"));
        std::fs::write(&day, "keep").unwrap();
        let files: [(&str, &[u8]); 3] = [(&words, b"w"), (&root, b"r"), (&day, b"d")];

        let error = create_files_or_undo(&files, |path| {
            if path.ends_with("words") {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            std::fs::remove_file(path)
        })
        .unwrap_err();
        assert!(error.starts_with(&format!("create {day}: ")), "{error}");
        let left = error.split_once("could not be removed. Delete them: ");
        assert_eq!(left.unwrap().1, format!("{words} (permission denied)"));
        assert_eq!(std::fs::read(&words).unwrap(), b"w");
        assert!(!Path::new(&root).exists());
        assert_eq!(std::fs::read(&day).unwrap(), b"keep");

        std::fs::remove_file(&words).unwrap();
        let error = create_files(&files).unwrap_err();
        assert!(!error.contains("could not be removed"), "{error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
