//! The opt-in `verify-blocks` cost profile leaves the report unchanged and
//! writes one row per replayed block.

use super::account_tx_chunked_index::{chain, commit_transfer};
use super::*;

#[test]
fn verify_blocks_profile_keeps_the_report_and_writes_a_row_per_block() {
    let data_dir = chain("replay-profile");
    for to in [
        "pf00000000000000000000000000000000000000a1",
        "pf00000000000000000000000000000000000000b2",
        "pf00000000000000000000000000000000000000c3",
    ] {
        commit_transfer(&data_dir, to);
    }
    let verify = || {
        verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
    };
    let plain = verify().expect("verify without the profile");
    assert!(plain.verified);
    assert_eq!(plain.block_count, 3);

    let profile_dir = unique_test_dir("replay-profile-out");
    crate::replay_profile::TEST_PROFILE_DIR
        .with(|dir| *dir.borrow_mut() = Some(profile_dir.clone()));
    let profiled = verify();
    crate::replay_profile::TEST_PROFILE_DIR.with(|dir| dir.borrow_mut().take());
    assert_eq!(profiled.expect("verify with the profile"), plain);

    let blocks = fs::read_to_string(profile_dir.join("blocks.tsv")).expect("blocks.tsv");
    let mut lines = blocks.lines();
    let header = lines.next().expect("header").split('\t').collect::<Vec<_>>();
    let rows = lines
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert_eq!(
        rows.iter().map(|row| row[0]).collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
    assert!(rows.iter().all(|row| row.len() == header.len()));
    assert!(rows.iter().all(|row| row[3] == "1" || row[3] == "2"));

    let fields = fs::read_to_string(profile_dir.join("fields.tsv")).expect("fields.tsv");
    assert!(fields.lines().any(|line| line.starts_with("3\taccounts\t")));

    let tip = fs::read_to_string(profile_dir.join("tip.tsv")).expect("tip.tsv");
    assert_eq!(
        tip.lines()
            .skip(1)
            .map(|line| line.split('\t').next().unwrap_or_default())
            .collect::<Vec<_>>(),
        [
            "read_fastpay_ledger",
            "NodeStore::read_ledger",
            "fastpay_pre_state_effects_for_next_block",
            "validate_state_file_value_size",
            "write_fastpay_ledger_snapshot_sidecar",
            "replicated_state_root_of_parts",
        ]
    );
    fs::remove_dir_all(&data_dir).ok();
    fs::remove_dir_all(&profile_dir).ok();
}
