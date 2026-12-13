//! The producers are lib tests so that private execution functions and fixtures
//! stay private. Run exactly one, with the opt-in root authority code compiled,
//! even when the outer integration test uses the default execution features.
use std::{fs, path::Path, process::Command};

pub fn compare(package: &str, executable: &str, producer: &str, mutations: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("rust.trace");
    let lib = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "test",
            "--locked",
            "-p",
            "postfiat-execution",
            "--lib",
            "--features",
            "new-devnet-accounts",
            "--",
            "--ignored",
            "--exact",
            producer,
        ])
        .env("LEAN_TRACE_FILE", &trace)
        .status()
        .unwrap();
    assert!(lib.success(), "failed to produce {package} trace");
    let actual = fs::read_to_string(&trace).expect("producer must emit a trace");
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../formal/lean")
        .join(package);
    let build = Command::new("lake")
        .current_dir(&model)
        .args(["build", "--wfail", executable])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let check = || {
        Command::new(model.join(".lake/build/bin").join(executable))
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap()
    };
    let result = check();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let count = actual.lines().count();
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!("matched {count} transitions")
    );
    for &(from, to) in mutations {
        let row = actual
            .lines()
            .position(|s| s.contains(from))
            .expect("mutation target")
            + 1;
        fs::write(&trace, actual.replacen(from, to, 1)).unwrap();
        let bad = check();
        let error = String::from_utf8(bad.stderr).unwrap();
        assert!(
            !bad.status.success() && error.contains(&format!("trace mismatch at row {row}:")),
            "{error}"
        );
    }
    println!(
        "{package} differential oracle passed ({count} rows, {} mutations rejected)",
        mutations.len()
    );
}
