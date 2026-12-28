#!/usr/bin/env python3
"""Add test-only timing probes to a fresh export of the named main revision."""
import argparse
from pathlib import Path
import subprocess
import tarfile

MAIN = "ed1ec35fbd22f1d500da93768d41eaa0656779ca"
ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("destination", type=Path)
dest = parser.parse_args().destination.resolve()
dest.mkdir(parents=True, exist_ok=False)
with subprocess.Popen(
    ["git", "archive", MAIN], cwd=ROOT, stdout=subprocess.PIPE
) as export:
    with tarfile.open(fileobj=export.stdout, mode="r|") as archive:
        archive.extractall(dest, filter="data")
    if export.wait():
        raise RuntimeError("git archive failed")


def insert(path, anchor, prefix):
    source = (dest / path).read_text()
    if source.count(anchor) != 1:
        raise ValueError(f"unexpected probe location in {path}")
    (dest / path).write_text(source.replace(anchor, prefix + anchor))


counts = Path("crates/storage/src/transactional/block_work_counts.rs")
original = (dest / counts).read_text()
candidate = (ROOT / counts).read_text()
if not candidate.startswith(original):
    raise ValueError("benchmark storage helper must only extend main's counter module")
(dest / counts).write_text(candidate)
node = "crates/node/src/block_replay_wallet.rs"
insert(node, "    let mut replay_state_root;\n", """
    #[cfg(test)]
    let baseline = std::env::var_os("POSTFIAT_MAIN_LEDGER_SCRATCH")
        .map(|dir| postfiat_storage::transactional::block_work_counts::LedgerWorkFixture::create(
            std::path::Path::new(&dir), &ledger)).transpose()?;
""")
insert(node, "        replay_state_root = if ordered_history_v2_active", """
        #[cfg(test)]
        let root_started = std::time::Instant::now();
""")
insert(node, '        #[cfg(test)]\n        if std::env::var_os("POSTFIAT_BLOCK_PROFILE_TRACE")', """
        #[cfg(test)]
        if let Some(fixture) = &baseline {
            let root = root_started.elapsed();
            let start = std::time::Instant::now();
            fixture.step(&ledger)?;
            println!("MAIN_ROW {},{},{}", block.header.height, start.elapsed().as_micros(), root.as_micros());
        }
""")
with (dest / node).open("a") as output:
    output.write("""
#[test]
#[ignore = "requires the imported public archive and a new scratch path"]
fn measure_main_ledger_work() {
    let archive = std::env::var_os("POSTFIAT_LEDGER_ARCHIVE").unwrap();
    assert!(std::env::var_os("POSTFIAT_MAIN_LEDGER_SCRATCH").is_some());
    let store = NodeStore::try_new_read_only(std::path::PathBuf::from(archive)).unwrap();
    let report = verify_blocks_read_only(&store).unwrap();
    assert!(report.verified);
    assert_eq!(report.block_count, 2259);
}
""")
