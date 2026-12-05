use super::*;
use sha2::{Digest, Sha256};
use std::cell::RefCell;

// The archived main comparison includes the primary root at 66–68 (before
// historical fallback) and replay receipt IDs at 377 (before compatibility).
thread_local! {
    static ROWS: RefCell<Option<(Sha256, Sha256)>> = const { RefCell::new(None) };
}

pub(super) fn record(block: &BlockRecord, root: &str, ids: &[String], receipts: &[Receipt]) {
    ROWS.with_borrow_mut(|rows| {
        if let Some((hash, receipt_hash)) = rows {
            let bytes = serde_json::to_vec(receipts).unwrap();
            receipt_hash.update((bytes.len() as u64).to_be_bytes());
            receipt_hash.update(bytes);
            hash.update(format!(
                "REPLAY_ROW {} {} {} {}\n",
                block.header.height,
                block.header.state_root,
                root,
                ids.join(",")
            ));
        }
    });
}

#[test]
#[ignore = "requires the signed height-2259 archive imported by scripts/release-replay-check"]
fn fastpay_certificates_match_main_archive() {
    let dir = PathBuf::from(
        std::env::var_os("POSTFIAT_FASTPAY_ARCHIVE_STORE").expect("imported archive directory"),
    );
    let store = NodeStore::try_new_read_only(dir).unwrap();
    ROWS.set(Some((Sha256::new(), Sha256::new())));
    let replay = verify_blocks_read_only(&store).unwrap();
    assert!(replay.verified);
    assert_eq!(replay.block_count, 2259);
    let (rows, receipts) = ROWS.take().unwrap();
    assert_eq!(
        bytes_to_hex(&receipts.finalize()),
        "72f0c5cb930b265daa7d205f282afb16daed0cf1834e17b0c00d64560cfccdfc"
    );
    assert_eq!(
        bytes_to_hex(&rows.finalize()),
        "ef0efbe70f46f4b1cb5000edbb1fcb995bd05a80ad4f7300f41fd78309d6b252"
    );

    let snapshot = store
        .transactional_store()
        .unwrap()
        .read_snapshot_holding()
        .unwrap();
    assert_eq!(snapshot.meta().finalized_block_hash, replay.tip_hash);
    assert_eq!(snapshot.meta().finalized_state_root, replay.state_root);
    let ledger = snapshot
        .ledger_with_verified_fastpay_certificates()
        .unwrap();
    let mut confirmed = 0;
    for fence in &ledger.fastpay_version_fences {
        assert_eq!(
            snapshot.fastpay_certificate(&fence.lock_id).unwrap(),
            fence.certificate
        );
        confirmed += usize::from(fence.certificate.is_some());
    }
    assert_eq!(confirmed, 777);
}
