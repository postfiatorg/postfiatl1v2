use std::{path::Path, process::Command};
/// The resource-intensive qualification is also callable through the ordinary test binary.
#[test]
#[ignore = "requires a dedicated scratch location for 1M, 11M and 21M live rows"]
fn cold_growth_qualification() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = std::env::var_os("STATE_ENGINE_SCRATCH").expect("STATE_ENGINE_SCRATCH");
    let output = std::env::var_os("STATE_ENGINE_SAMPLES").expect("STATE_ENGINE_SAMPLES");
    let mut command = Command::new(root.join("scripts/test-state-engine-growth"));
    command.current_dir(root).arg(scratch).arg(output);
    if let Some(genesis) = std::env::var_os("STATE_ENGINE_PREPARED") {
        command.arg("--prepared").arg(genesis);
    }
    let status = command.status().unwrap();
    assert!(status.success());
}
#[test]
fn gate_rejects_warm_reads_and_unbounded_index_work() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let check = r#"
import runpy

violations = runpy.run_path("scripts/test-state-engine-growth")["violations"]
sample = dict(entries=1000000, requested=1000, walked=0, nodes=40000, hashes=41000,
              journal_bytes=400, expected_bytes=400, syncs=1, pages=900,
              cached_before=0, cached_after=900, mode="cold", physical_read=4096 * 900,
              cohort="mixed", ms=100, value_worker_read=4096*900, overlapping_pages=0)
assert not violations(sample)
for change in (dict(cached_before=1), dict(value_worker_read=0), dict(overlapping_pages=1), dict(physical_read=0), dict(cached_after=899),
               dict(walked=1), dict(nodes=10**6), dict(hashes=10**6),
               dict(syncs=2), dict(ms=251), dict(journal_bytes=401)):
    assert violations(sample | change), change
"#;
    let status = Command::new("python3")
        .current_dir(root)
        .args(["-c", check])
        .status()
        .unwrap();
    assert!(status.success());
}
