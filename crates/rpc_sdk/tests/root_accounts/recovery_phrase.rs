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
    for name in ["--account-index", "abandon"] {
        let twice = [name, "1", name, "0"];
        check("valid", &twice, "an option is given more than once");
    }
    let both = ["--passphrase-file", "-"];
    check("-", &both, "only one of the words and the passphrase");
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

/// Expected values from Python's hashlib and hmac. Never fund these phrases.
#[test]
fn phrases_around_the_hmac_block_size_give_the_standard_seed() {
    use postfiat_rpc_sdk::root_accounts::phrase::inputs;
    for (phrase, root, everyday) in [
        (
            "hope beef rough theme aware toy fire bind couch promote atom smooth tray upset water lion rib gaze cream hill joke trap bus fog",
            "1d82a21d23f1ee3f5f57d0bfb986c41f135028a56a459f09c8bafb3e2cd1f979",
            "46f1ec5a3069deb27981f2a848c4f3ba739fd7bb230ab7c7947a79521dc666e6",
        ),
        (
            "iron shove tip survey bulk wing tray poem cost sing acid thought above draft cave spoil own two ride live roast what saddle case",
            "e085a085ecb7635fec7a0fa2eadb69dde1f47d0018e41df3442704b06c31a5b9",
            "a9f55caef3535802998978b0b5de6e6e98e4922670cfe4e90df20fa8a9b72bb6",
        ),
        (
            "swarm fish judge uncle shed clay nut glow script clay cloud neutral pencil gold civil pet into stable boy sign myth item ramp sun",
            "2b69951338d01e52f8a7f31c11d7447667c6859c8d89ed6c363e73853a3713b3",
            "82f7d804f95e17cf6c7bff9e9056497a13ec949fee2437658717dfbea45b89e5",
        ),
    ] {
        assert!((127..=129).contains(&phrase.len()));
        let (a, b) = inputs(phrase, "", CHAIN, 0).unwrap();
        let hex = postfiat_crypto_provider::bytes_to_hex;
        assert_eq!((hex(&a[..]), hex(&b[..])), (root.into(), everyday.into()));
    }
}

#[test]
fn input_limits_are_exact_and_spaces_in_a_passphrase_count() {
    let dir = Dir::new();
    let phrase = &cases()[0].phrase;
    dir.write("words", phrase);
    dir.write("words-at-limit", &format!("{phrase:16384}"));
    dir.write("words-over-limit", &format!("{phrase:16385}"));
    for (name, text) in [
        ("lf", "TREZOR\n".into()),
        ("crlf", "TREZOR\r\n".into()),
        ("space", "TREZOR \n".into()),
        ("bom", "\u{feff}TREZOR\n".into()),
        ("long", "x".repeat(4096)),
        ("too-long", "x".repeat(4097)),
    ] {
        dir.write(name, &text);
    }
    let restore = |words: &str, passphrase: &str| {
        let out = Dir::new();
        let path = |name: &str| dir.0.path().join(name).to_str().unwrap().to_string();
        let (words, passphrase) = (path(words), path(passphrase));
        let args = [&words, "root", "day", "--passphrase-file", &passphrase];
        let output = out.phrase("restore-phrase", CHAIN, &args);
        let error = String::from_utf8(output.stderr).unwrap();
        (output.status.success().then_some(output.stdout), error)
    };
    let (plain, _) = restore("words", "lf");
    assert!(plain.is_some());
    assert_eq!(restore("words", "crlf").0, plain);
    assert_eq!(restore("words-at-limit", "lf").0, plain);
    let (spaced, _) = restore("words", "space");
    assert!(spaced.is_some() && spaced != plain);
    assert!(restore("words", "long").0.is_some());
    for (words, passphrase, reason) in [
        ("words", "too-long", "passphrase is too long"),
        ("words", "bom", "one line of text"),
        ("words-over-limit", "lf", "input is too large"),
    ] {
        let (address, error) = restore(words, passphrase);
        assert!(address.is_none() && error.contains(reason), "{error}");
    }
}

/// The browser derives from every byte of its passphrase box, a final newline
/// included.
#[test]
fn an_exact_passphrase_file_keeps_what_the_line_option_drops() {
    use postfiat_rpc_sdk::root_accounts::{phrase::backups, Domain};
    let domain = Domain {
        chain_id: CHAIN.into(),
        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
        genesis: [1; 48],
        protocol_version: 1,
    };
    let phrase = &cases()[0].phrase;
    let browser = |passphrase: &str| {
        let (root, _) = backups(&domain, phrase, passphrase, 0).unwrap();
        format!("{}\n", root.address.checksummed()).into_bytes()
    };
    let dir = Dir::new();
    dir.write("words", phrase);
    dir.write("empty", "");
    let restore = |option: &str, file: &str| {
        let out = Dir::new();
        let path = |name: &str| dir.0.path().join(name).to_str().unwrap().to_string();
        let (words, file) = (path("words"), path(file));
        out.phrase(
            "restore-phrase",
            CHAIN,
            &[&words, "root", "day", option, &file],
        )
    };
    for passphrase in ["TREZOR\n", "TREZOR\r\n", "two\nlines\t"] {
        dir.write("passphrase", passphrase);
        let exact = restore("--exact-passphrase-file", "passphrase");
        assert_eq!(exact.stdout, browser(passphrase), "{passphrase:?}");
    }
    dir.write("passphrase", "TREZOR\n");
    let line = restore("--passphrase-file", "passphrase");
    assert_eq!(line.stdout, browser("TREZOR"));
    assert_ne!(line.stdout, browser("TREZOR\n"));

    let before = dir.names();
    let refused = |options: &[&str], reason: &str| {
        let args = [&["words", "root", "day"], options].concat();
        dir.refused(&dir.phrase("restore-phrase", CHAIN, &args), reason, &before);
    };
    refused(&["--exact-passphrase-file", "empty"], "file is empty");
    let both = ["--passphrase-file", "passphrase"];
    let both = [&both[..], &["--exact-passphrase-file", "passphrase"]].concat();
    refused(&both, "give one passphrase file");
}

/// Bytes the terminal would hand to the next program that reads it.
#[cfg(target_os = "linux")]
fn waiting(side: &std::fs::File) -> u64 {
    // Outside line mode, so that a line without its end counts too.
    use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions};
    let before = tcgetattr(side).unwrap();
    let mut raw = before.clone();
    raw.local_modes.remove(LocalModes::ICANON);
    tcsetattr(side, OptionalActions::Now, &raw).unwrap();
    let bytes = rustix::io::ioctl_fionread(side).unwrap();
    tcsetattr(side, OptionalActions::Now, &before).unwrap();
    bytes
}

/// Runs the command on a terminal, answers each question, and returns the
/// output with all that the terminal showed.
#[cfg(target_os = "linux")]
fn at_a_terminal(dir: &Dir, args: &[&str], answers: &[&str]) -> (Output, String) {
    use rustix::{pty, termios};
    use std::io::Read;
    let main = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
    pty::grantpt(&main).unwrap();
    pty::unlockpt(&main).unwrap();
    let name = pty::ptsname(&main, Vec::new()).unwrap();
    let side = std::fs::File::options()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let echo = || {
        let modes = termios::tcgetattr(&side).unwrap().local_modes;
        modes.contains(termios::LocalModes::ECHO)
    };
    assert!(echo());
    let mut child = Command::new(env!("CARGO_BIN_EXE_postfiat-root-account"))
        .args(args)
        .current_dir(dir.0.path())
        .stdin(side.try_clone().unwrap())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut main = std::fs::File::from(main);
    let mut asked = child.stderr.take().unwrap();
    let mut errors = Vec::new();
    for answer in answers {
        let start = errors.len();
        while !errors[start..].ends_with(b"shown: ") {
            let mut byte = [0];
            assert_eq!(
                asked.read(&mut byte).unwrap(),
                1,
                "no question for an answer"
            );
            errors.push(byte[0]);
        }
        assert!(!echo(), "typing is hidden once the question shows");
        // In one write, as a paste arrives. The command may be done after the
        // first line, and nothing may follow it then.
        main.write_all(format!("{answer}\n").as_bytes()).unwrap();
    }
    let start = errors.len();
    let mut byte = [0];
    while asked.read(&mut byte).unwrap() == 1 {
        errors.push(byte[0]);
        if errors[start..].ends_with(b"shown: ") {
            child.kill().unwrap();
            panic!("a question more than expected");
        }
    }
    let mut output = child.wait_with_output().unwrap();
    output.stderr = errors;
    assert!(echo(), "the terminal is as it was");
    assert_eq!(waiting(&side), 0, "nothing typed is left for the shell");
    // A last mark, so that reading what the terminal showed cannot block.
    writeln!(&side, "<end>").unwrap();
    let mut shown = Vec::new();
    while !shown.ends_with(b"<end>\r\n") {
        let mut byte = [0];
        main.read_exact(&mut byte).unwrap();
        shown.push(byte[0]);
    }
    (output, String::from_utf8(shown).unwrap())
}

#[cfg(target_os = "linux")]
#[test]
fn a_terminal_asks_when_ready_and_never_shows_the_words() {
    let case = &cases()[0];
    let genesis = "01".repeat(48);
    let run = |dir: &Dir, command: &str, rest: &[&str], answers: &[&str]| {
        at_a_terminal(
            dir,
            &[&[command, CHAIN, &genesis, "1"], rest].concat(),
            answers,
        )
    };
    let hidden = |shown: &str, answers: usize| {
        assert_eq!(shown, "\r\n".repeat(answers) + "<end>\r\n");
    };
    let dir = Dir::new();
    dir.write("words", &case.phrase);
    let expected = dir.phrase("restore-phrase", CHAIN, &["words", "root", "day"]);
    let address = String::from_utf8(expected.stdout).unwrap();
    let address = address.trim_end();

    let (output, shown) = run(&dir, "verify-phrase", &["-", address], &[&case.phrase]);
    assert_eq!(output.stdout, format!("{address}\n").as_bytes());
    hidden(&shown, 1);

    // A mistake in the command shows before any question.
    for (command, rest, reason) in [
        ("verify-phrase", &["-", ""][..], "invalid expected address"),
        ("restore-phrase", &["-", "root", "day-2"], "create root: "),
        (
            "verify-phrase",
            &["-", address, "--account-index", "x"],
            "unsigned integer",
        ),
        (
            "verify-phrase",
            &["words", address, "--exact-passphrase-file", "-"],
            "a file or a pipe",
        ),
    ] {
        let (output, shown) = run(&dir, command, rest, &[]);
        dir.refused(&output, reason, &dir.names());
        hidden(&shown, 0);
    }

    // Words pasted one to a line: the first line is refused, the rest is dropped.
    let lines = case.phrase.replace(' ', "\n");
    let before = dir.names();
    let (output, shown) = run(&dir, "verify-phrase", &["-", address], &[&lines]);
    dir.refused(&output, "expected 24 words, found 1", &before);
    assert!(!shown.contains("abandon"), "{shown}");

    // A terminal cuts a long line without a sign. That must not name a wallet.
    let create = ["new-words", "new-root", "new-day", "--passphrase-file", "-"];
    let long = "x".repeat(5000);
    let (output, _) = run(&dir, "create-phrase", &create, &[&long]);
    dir.refused(&output, "too long for a terminal", &before);

    // A new wallet asks for its passphrase twice.
    let (output, shown) = run(&dir, "create-phrase", &create, &["TREZOR", "TREZ0R"]);
    dir.refused(&output, "the two passphrases differ", &before);
    hidden(&shown, 2);
    let (created, shown) = run(&dir, "create-phrase", &create, &["TREZOR", "TREZOR"]);
    assert!(created.status.success());
    hidden(&shown, 2);
    dir.write("passphrase", "TREZOR\n");
    let restore = ["new-words", "again", "again-day", "--passphrase-file"];
    let from_file = [&restore[..], &["passphrase"]].concat();
    let restored = dir.phrase("restore-phrase", CHAIN, &from_file);
    assert_eq!(restored.stdout, created.stdout);
}
