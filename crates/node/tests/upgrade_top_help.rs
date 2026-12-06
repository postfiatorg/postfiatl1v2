//! `upgrade --help` and `top --help` print help and change nothing (#392).

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "postfiat-help-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn node(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_postfiat-node"))
        .args(args)
        .output()
        .expect("run postfiat-node")
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names = fs::read_dir(dir)
        .expect("read temp dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// Paths under `root` for every directory or file `upgrade` would create or read.
fn upgrade_paths(root: &Path) -> Vec<String> {
    let path = |name: &str| root.join(name).display().to_string();
    vec![
        "--data-dir".to_string(),
        path("data"),
        "--backup-dir".to_string(),
        path("backups"),
        "--signer-guard-dir".to_string(),
        path("signer-guard"),
        "--binary-path".to_string(),
        path("postfiat-node"),
        "--keyset-file".to_string(),
        path("release-keyset.json"),
        "--installed-manifest-file".to_string(),
        path("release-manifest.json"),
        "--service-units".to_string(),
        "none".to_string(),
    ]
}

#[test]
fn upgrade_help_prints_help_and_creates_nothing() {
    for help in ["--help", "-h", "help"] {
        let root = unique_dir("upgrade");
        let mut args = vec!["upgrade".to_string(), help.to_string()];
        args.extend(upgrade_paths(&root));
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = node(&args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(0),
            "`upgrade {help}` must exit 0; stdout: {stdout}; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            stdout.contains("postfiat-node upgrade [OPTIONS]"),
            "{stdout}"
        );
        assert!(stdout.contains("--backup-dir PATH"), "{stdout}");
        assert!(
            !stdout.contains("[apply]"),
            "`upgrade {help}` ran the upgrade: {stdout}"
        );
        assert!(
            entries(&root).is_empty(),
            "`upgrade {help}` created {:?} (no upgrade.lock or backup dir may appear)",
            entries(&root)
        );
        fs::remove_dir_all(&root).ok();
    }
}

#[test]
fn upgrade_refuses_an_unknown_argument() {
    let root = unique_dir("upgrade-unknown");
    for (extra, expected) in [
        (vec!["--chek"], "unknown argument `--chek`"),
        (vec!["apply"], "unknown argument `apply`"),
        (vec!["--backup-dir"], "--backup-dir needs a value"),
    ] {
        // `--json` first and the bad argument last, so a value flag at the
        // end has no value; the temp paths come first, so a run that is not
        // refused stays inside `root`.
        let mut args = vec!["upgrade".to_string(), "--json".to_string()];
        args.extend(upgrade_paths(&root));
        args.extend(extra.iter().map(|arg| arg.to_string()));
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = node(&args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stdout}");
        let report: serde_json::Value = serde_json::from_str(&stdout).expect("JSON refusal");
        assert_eq!(report["status"], "refused");
        assert_eq!(report["error_code"], "invalid_args");
        assert_eq!(report["exit_code"], 2);
        assert!(
            report["message"]
                .as_str()
                .unwrap_or_default()
                .contains(expected),
            "{args:?}: {stdout}"
        );
        assert!(
            entries(&root).is_empty(),
            "{args:?} created {:?}",
            entries(&root)
        );
    }
    fs::remove_dir_all(&root).ok();
}

#[test]
fn top_help_prints_help_without_connecting() {
    // A listener that would see any connection `top` makes.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let port = listener
        .local_addr()
        .expect("listener addr")
        .port()
        .to_string();
    let root = unique_dir("top");
    let data_dir = root.join("data").display().to_string();
    for help in ["--help", "-h", "help"] {
        let output = node(&[
            "top",
            help,
            "--rpc-port",
            &port,
            "--data-dir",
            &data_dir,
            "--once",
        ]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(0),
            "`top {help}` must exit 0; stdout: {stdout}; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(stdout.contains("postfiat-node top [OPTIONS]"), "{stdout}");
        assert!(stdout.contains("--refresh-ms MS"), "{stdout}");
        assert!(
            listener.accept().is_err(),
            "`top {help}` connected to the RPC port"
        );
        assert!(
            entries(&root).is_empty(),
            "`top {help}` created {:?}",
            entries(&root)
        );
    }
    fs::remove_dir_all(&root).ok();
}

/// Runs `postfiat-node` with `dir` as its working directory, so a relative
/// path such as `help` stays inside `dir`.
fn node_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_postfiat-node"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run postfiat-node")
}

#[test]
fn help_as_a_flag_value_is_a_value_not_a_help_request() {
    // `help` after a value flag is that flag's value (a relative path,
    // resolved inside `root`), so the command runs as it did before #392.
    let root = unique_dir("help-value");
    let manifest = root.join("release-manifest-v3.json").display().to_string();
    let data_dir = root.join("data").display().to_string();
    for case in [
        vec!["--data-dir", "help", "--manifest-file", &manifest],
        vec![
            "--manifest-file",
            "help",
            "--check",
            "--data-dir",
            &data_dir,
        ],
    ] {
        // `upgrade_paths` starts with the `--data-dir` pair; the case sets it.
        let mut args = vec!["upgrade".to_string(), "--json".to_string()];
        args.extend(case.iter().map(|arg| arg.to_string()));
        args.extend(upgrade_paths(&root).into_iter().skip(2));
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = node_in(&root, &args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            !stdout.contains("postfiat-node upgrade [OPTIONS]"),
            "{args:?} printed the usage: {stdout}"
        );
        // The run reaches the keyset step: the keyset under `root` is missing.
        assert_eq!(output.status.code(), Some(3), "{args:?}: {stdout}");
        let report: serde_json::Value = serde_json::from_str(&stdout).expect("JSON report");
        assert_eq!(report["schema"], "postfiat-node-upgrade-report-v1");
        assert_eq!(report["status"], "refused");
        assert_eq!(report["error_code"], "release_keyset_unreadable");
    }
    fs::remove_dir_all(&root).ok();

    // `top --data-dir help` connects to its RPC port instead of printing help.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let port = listener
        .local_addr()
        .expect("listener addr")
        .port()
        .to_string();
    let root = unique_dir("top-help-value");
    let output = node_in(
        &root,
        &[
            "top",
            "--data-dir",
            "help",
            "--rpc-port",
            &port,
            "--timeout-ms",
            "500",
            "--once",
            "--json",
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("postfiat-node top [OPTIONS]"),
        "`top --data-dir help` printed the usage: {stdout}"
    );
    assert_ne!(output.status.code(), Some(0), "{stdout}");
    assert!(
        listener.accept().is_ok(),
        "`top --data-dir help` did not connect to the RPC port"
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn help_after_other_flags_still_prints_help() {
    let root = unique_dir("help-after-flags");
    let data_dir = root.join("data").display().to_string();
    for help in ["--help", "-h", "help"] {
        for (command, usage) in [
            ("upgrade", "postfiat-node upgrade [OPTIONS]"),
            ("top", "postfiat-node top [OPTIONS]"),
        ] {
            for args in [
                vec![command, help],
                vec![command, "--data-dir", &data_dir, help],
                vec![command, "--json", help],
            ] {
                let output = node_in(&root, &args);
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "{args:?} must exit 0; stdout: {stdout}; stderr: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(stdout.contains(usage), "{args:?}: {stdout}");
                assert!(
                    entries(&root).is_empty(),
                    "{args:?} created {:?}",
                    entries(&root)
                );
            }
        }
    }
    fs::remove_dir_all(&root).ok();
}
