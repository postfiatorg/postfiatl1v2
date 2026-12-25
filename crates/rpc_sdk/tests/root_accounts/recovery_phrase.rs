use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::Write,
    process::{Command, Output, Stdio},
};

const CHAIN: &str = "postfiat-devnet-2";
const BACKUPS: [&str; 2] = ["root.json", "day.json"];

#[derive(serde::Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}
#[derive(serde::Deserialize)]
struct Case {
    phrase: String,
    passphrase: String,
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    account_index: u32,
    address: String,
    root_backup_sha256: String,
    everyday_backup_sha256: String,
}
fn cases() -> Vec<Case> {
    let text = include_str!("../../../../docs/fixtures/wallets/recovery-phrase-vectors-v1.json");
    serde_json::from_str::<Vectors>(text).unwrap().cases
}

struct Dir(tempfile::TempDir);
impl Dir {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.path().join(name), text).unwrap()
    }
    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.path().join(name)).unwrap()
    }
    fn names(&self) -> BTreeSet<String> {
        std::fs::read_dir(self.0.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
    fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_postfiat-root-account"))
            .args(args)
            .current_dir(self.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A command that refuses its arguments may exit before it reads.
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        child.wait_with_output().unwrap()
    }
    fn phrase(&self, command: &str, chain: &str, rest: &[&str]) -> Output {
        let genesis = "01".repeat(48);
        self.run(&[&[command, chain, &genesis, "1"], rest].concat(), "")
    }
    /// Refused, with `reason`, without writing a file or repeating an input word.
    fn refused(&self, output: &Output, reason: &str, before: &BTreeSet<String>) {
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{reason}");
        assert!(output.stdout.is_empty());
        assert!(stderr.contains(reason), "expected {reason}, got {stderr}");
        for word in ["abandon", "zebra", "abandom"] {
            assert!(!stderr.contains(word), "{stderr}");
        }
        assert_eq!(&self.names(), before, "{reason}");
    }
}

#[test]
fn phrases_restore_the_browser_wallet_byte_for_byte() {
    for (i, case) in cases().iter().enumerate() {
        let dir = Dir::new();
        let account_index = case.account_index.to_string();
        let version = case.protocol_version.to_string();
        let mut options = vec!["--account-index", &account_index];
        if !case.passphrase.is_empty() {
            dir.write("passphrase", &format!("{}\n", case.passphrase));
            options.extend(["--passphrase-file", "passphrase"]);
        }
        dir.write("words", &case.phrase);
        let run = |command: &str, outputs: &[&str]| {
            let (words, stdin) = if i == 0 {
                ("-", case.phrase.as_str())
            } else {
                ("words", "")
            };
            let domain = [
                command,
                case.chain_id.as_str(),
                &case.genesis_hash,
                &version,
                words,
            ];
            let output = dir.run(&[&domain, outputs, &options].concat(), stdin);
            assert!(output.status.success(), "case {i}: {output:?}");
            assert_eq!(output.stdout, format!("{}\n", case.address).as_bytes());
        };
        let before = dir.names();
        run("verify-phrase", &[&case.address]);
        assert_eq!(dir.names(), before);
        run("restore-phrase", &BACKUPS);
        for (file, expected) in BACKUPS
            .iter()
            .zip([&case.root_backup_sha256, &case.everyday_backup_sha256])
        {
            let digest = postfiat_crypto_provider::bytes_to_hex(&Sha256::digest(dir.read(file)));
            assert_eq!(&digest, expected, "case {i} {file}");
        }
    }
}

#[test]
fn a_new_phrase_restores_its_own_wallet() {
    let dir = Dir::new();
    let created = dir.phrase("create-phrase", CHAIN, &["words", "root.json", "day.json"]);
    assert!(created.status.success());
    let text = String::from_utf8(dir.read("words")).unwrap();
    assert_eq!(text.split(' ').count(), 24);
    assert!(created.stderr.is_empty());
    assert_eq!(created.stdout.len(), "pf".len() + 64 + 1);
    let restored = dir.phrase("restore-phrase", CHAIN, &["words", "root-2", "day-2"]);
    assert_eq!(restored.stdout, created.stdout);
    assert!(restored.stderr.starts_with(b"Compare this address"));
    assert_eq!(dir.read("root-2"), dir.read("root.json"));
    assert_eq!(dir.read("day-2"), dir.read("day.json"));
    #[cfg(unix)]
    for name in dir.names() {
        use std::os::unix::fs::PermissionsExt;
        let mode = dir
            .0
            .path()
            .join(&name)
            .metadata()
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{name}");
    }
    let second = dir.phrase("create-phrase", CHAIN, &["words-3", "root-3", "day-3"]);
    assert!(second.status.success());
    assert_ne!(dir.read("words-3"), dir.read("words"));
}

#[test]
fn bad_phrases_are_refused_without_a_file_or_a_leaked_word() {
    let dir = Dir::new();
    let valid = "abandon ".repeat(23) + "art";
    let address = &cases()[0].address;
    dir.write("valid", &valid);
    dir.write("checksum", &("abandon ".repeat(23) + "zebra"));
    dir.write("unknown", &format!("abandom {}", &valid[8..]));
    dir.write("twelve", &("abandon ".repeat(11) + "about"));
    dir.write("other", "TREZOR\n");
    dir.write("empty", "\n");
    dir.write("two-lines", "TREZOR\nTREZOR\n");
    let before = dir.names();
    let check = |words: &str, options: &[&str], reason: &str| {
        let args = [&[words, "root.json", "day.json"], options].concat();
        dir.refused(&dir.phrase("restore-phrase", CHAIN, &args), reason, &before);
    };
    check("checksum", &[], "the words fail their checksum");
    check("unknown", &[], "word 1 is not in the English word list");
    check("twelve", &[], "expected 24 words, found 12");
    check(&valid, &[], "cannot read the words or passphrase");
    check("valid", &["--account-index", "2147483648"], "account index");
    for file in ["empty", "two-lines"] {
        check("valid", &["--passphrase-file", file], "one line of text");
    }
    let output = dir.phrase("create-phrase", CHAIN, &["-", "root.json", "day.json"]);
    dir.refused(&output, "needs a file name", &before);
    for options in [&["--passphrase-file", "other"], &["--account-index", "1"]] {
        let args = [&["valid", address.as_str()], &options[..]].concat();
        let output = dir.phrase("verify-phrase", CHAIN, &args);
        dir.refused(&output, "do not match the expected address", &before);
    }
}

#[test]
fn an_existing_output_is_kept_and_leaves_no_partial_wallet() {
    for existing in ["words", "root.json", "day.json"] {
        let dir = Dir::new();
        dir.write(existing, "keep");
        let before = dir.names();
        let output = dir.phrase("create-phrase", CHAIN, &["words", "root.json", "day.json"]);
        dir.refused(&output, &format!("create {existing}"), &before);
        assert_eq!(dir.read(existing), b"keep");
    }
    let dir = Dir::new();
    let output = dir.phrase("create-phrase", CHAIN, &["words", "root.json", "root.json"]);
    dir.refused(&output, "create root.json", &BTreeSet::new());
    for existing in BACKUPS {
        let dir = Dir::new();
        dir.write("words", &cases()[0].phrase);
        dir.write(existing, "keep");
        let before = dir.names();
        let output = dir.phrase("restore-phrase", CHAIN, &["words", "root.json", "day.json"]);
        dir.refused(&output, &format!("create {existing}"), &before);
        assert_eq!(dir.read(existing), b"keep");
    }
}
#[test]
fn a_phrase_gives_each_chain_its_own_wallet() {
    let dir = Dir::new();
    dir.write("words", &cases()[0].phrase);
    let restore = |chain, suffix: &str| {
        let day = format!("day-{suffix}");
        let output = dir.phrase("restore-phrase", chain, &["words", suffix, &day]);
        assert!(output.status.success());
        (output.stdout, dir.read(&day))
    };
    let (address, day) = restore(CHAIN, "a");
    let (other_address, other_day) = restore("postfiat-devnet-3", "b");
    assert_ne!(address, other_address);
    assert_ne!(day, other_day);
    let genesis = "01".repeat(48);
    let prefix = [
        "--chain-hash",
        "SHA-384",
        "restore-phrase",
        CHAIN,
        &genesis,
        "1",
    ];
    let sha2 = dir.run(&[&prefix[..], &["words", "c", "day-c"]].concat(), "");
    assert!(sha2.status.success());
    assert_ne!(sha2.stdout, address);
    assert_eq!(dir.read("day-c"), day);
}
