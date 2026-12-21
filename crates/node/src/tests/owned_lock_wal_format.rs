//! Node-local FastPay lock file format. Locks hold across committee registry
//! roots; a release from before that change looks a lock up under its exact
//! root only, so it must refuse a lock file this release has written rather
//! than sign the same input version under another root.

use super::*;

const ROOT_A: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const ROOT_B: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn input() -> postfiat_types::OwnedObjectRef {
    postfiat_types::OwnedObjectRef {
        id: "ab".repeat(32),
        version: 7,
    }
}

fn other_input() -> postfiat_types::OwnedObjectRef {
    postfiat_types::OwnedObjectRef {
        id: "cd".repeat(32),
        version: 9,
    }
}

fn lock_dir(label: &str) -> PathBuf {
    let dir = unique_test_dir(&format!("owned-lock-format-{label}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn reserve(dir: &std::path::Path, root: &str, order: &str) -> io::Result<()> {
    crate::consensus_artifacts::reserve_owned_input_locks(
        dir,
        std::slice::from_ref(&input()),
        root,
        order,
        "owned-lock-format-test",
    )
}

fn wal_schemas(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("owned_locks.wal"))
        .unwrap()
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["schema"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[test]
fn release_before_cross_root_locks_refuses_the_new_lock_file() {
    let dir = lock_dir("old-reader");
    reserve(&dir, ROOT_A, "order-a").unwrap();
    let schemas = wal_schemas(&dir);

    let old = pre_cross_root::reserve_owned_input_locks(
        &dir,
        std::slice::from_ref(&input()),
        ROOT_B,
        "order-b",
        "old-release",
    );
    let records = crate::consensus_artifacts::load_owned_input_locks_for_test(&dir)
        .unwrap()
        .len();
    std::fs::remove_dir_all(&dir).unwrap();
    let error = old.expect_err(&format!(
        "old release accepted a conflicting reservation; {records} durable records"
    ));
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("unsupported schema"), "{error}");
    assert_eq!(records, 1);
    assert_eq!(schemas, ["postfiat-owned-lock-wal-v2"]);
}

#[test]
fn v1_lock_file_is_upgraded_one_way_on_first_open() {
    // A WAL written by an older release, and a legacy snapshot alone.
    for legacy_snapshot in [false, true] {
        let dir = lock_dir(if legacy_snapshot { "v1-json" } else { "v1-wal" });
        if legacy_snapshot {
            let key = format!("{}:{}:{ROOT_A}", input().id, input().version);
            std::fs::write(
                dir.join("owned_locks.json"),
                serde_json::json!({ key: "order-a" }).to_string(),
            )
            .unwrap();
        } else {
            pre_cross_root::reserve_owned_input_locks(
                &dir,
                std::slice::from_ref(&input()),
                ROOT_A,
                "order-a",
                "old-release",
            )
            .unwrap();
            assert_eq!(wal_schemas(&dir), ["postfiat-owned-lock-wal-v1"]);
        }
        assert_eq!(
            pre_cross_root::load_owned_input_locks(&dir).unwrap().len(),
            1
        );

        // First open by this release: the conflict under another root is
        // refused, and the file is upgraded before that answer.
        let error = reserve(&dir, ROOT_B, "order-b").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{error}");
        assert_eq!(
            wal_schemas(&dir).last().map(String::as_str),
            Some("postfiat-owned-lock-wal-v2")
        );
        let old = pre_cross_root::load_owned_input_locks(&dir).unwrap_err();
        assert!(old.to_string().contains("unsupported schema"), "{old}");

        // The upgrade is written once; the existing lock is kept.
        reserve(&dir, ROOT_A, "order-a").unwrap();
        let upgrades = std::fs::read_to_string(dir.join("owned_locks.wal"))
            .unwrap()
            .matches("upgrade-from-v1")
            .count();
        assert_eq!(upgrades, 1);
        let locks = crate::consensus_artifacts::load_owned_input_locks_for_test(&dir).unwrap();
        assert_eq!(locks.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn new_lock_file_holds_across_restart_and_import() {
    let dir = lock_dir("restart");
    reserve(&dir, ROOT_A, "order-a").unwrap();
    // A retry must keep the durable lock across registry roots.
    reserve(&dir, ROOT_A, "order-a").unwrap();
    assert!(reserve(&dir, ROOT_B, "order-b").is_err());
    assert_eq!(wal_schemas(&dir), ["postfiat-owned-lock-wal-v2"]);

    // Import: the files copied into a fresh directory (node restore), and the
    // reader the signer's --import-owned-locks and snapshot export use.
    let imported = lock_dir("import");
    std::fs::copy(
        dir.join("owned_locks.wal"),
        imported.join("owned_locks.wal"),
    )
    .unwrap();
    assert!(reserve(&imported, ROOT_B, "order-b").is_err());
    assert!(pre_cross_root::load_owned_input_locks(&imported).is_err());
    let exported =
        crate::consensus_artifacts::load_owned_input_locks_for_snapshot(&imported).unwrap();
    let key = format!("{}:{}:{ROOT_A}", input().id, input().version);
    assert_eq!(exported.get(&key).and_then(|v| v.as_str()), Some("order-a"));

    // A v1 record appended after the upgrade is not this release's: refused.
    let mut wal = std::fs::read_to_string(imported.join("owned_locks.wal")).unwrap();
    wal.push_str(&format!(
        "{}\n",
        serde_json::json!({
            "schema": "postfiat-owned-lock-wal-v1",
            "entries": { format!("{}:{}:{ROOT_B}", input().id, input().version): "order-b" },
        })
    ));
    std::fs::write(imported.join("owned_locks.wal"), wal).unwrap();
    let error = crate::consensus_artifacts::load_owned_input_locks_for_test(&imported).unwrap_err();
    assert!(
        error.to_string().contains("v1 record after the v2 upgrade"),
        "{error}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&imported).unwrap();
}

// Frozen verbatim from 7e7a9e2d0^:crates/node/src/consensus_artifacts.rs.
// These are the old binary's reserve/load/append functions, not a model.
mod pre_cross_root {
    use super::*;
    use std::io::Write;
    pub(super) fn reserve_owned_input_locks(
        data_dir: &std::path::Path,
        inputs: &[postfiat_types::OwnedObjectRef],
        registry_id: &str,
        order_hash: &str,
        operation: &str,
    ) -> io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let guard_path = data_dir.join("owned_locks.guard");
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&guard_path)?;
        guard.lock()?;

        let locks_map = load_owned_input_locks(data_dir)?;

        for input in inputs {
            let key = format!("{}:{}:{}", input.id, input.version, registry_id);
            if let Some(existing) = locks_map.get(&key) {
                let existing_hash = existing.as_str().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("owned lock `{key}` is not a string"),
                    )
                })?;
                if existing_hash != order_hash {
                    return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "{operation} refused: input {} v{} is locked by a different order (equivocation refused)",
                        input.id, input.version
                    ),
                ));
                }
            }
        }
        let mut entries = serde_json::Map::new();
        for input in inputs {
            let key = format!("{}:{}:{}", input.id, input.version, registry_id);
            if !locks_map.contains_key(&key) {
                entries.insert(key, serde_json::Value::String(order_hash.to_string()));
            }
        }
        if entries.is_empty() {
            return Ok(());
        }

        let record = serde_json::json!({
            "schema": "postfiat-owned-lock-wal-v1",
            "operation": operation,
            "registry_id": registry_id,
            "order_hash": order_hash,
            "entries": entries,
        });
        let mut encoded = serde_json::to_vec(&record).map_err(invalid_data)?;
        encoded.push(b'\n');
        append_owned_lock_wal(data_dir, &encoded)?;
        Ok(())
    }

    /// Load the legacy snapshot plus the append-only lock WAL. The WAL is the
    /// persist-before-sign path; the snapshot remains readable for rolling upgrade
    /// compatibility. Any conflicting or corrupt durable record fails closed.
    pub(super) fn load_owned_input_locks(
        data_dir: &std::path::Path,
    ) -> io::Result<serde_json::Map<String, serde_json::Value>> {
        let lock_path = data_dir.join("owned_locks.json");
        let mut locks = match std::fs::read_to_string(&lock_path) {
            Ok(text) => serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|error| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("owned_locks.json parse failed: {error}"),
                    )
                })?
                .as_object()
                .cloned()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "owned_locks.json is not an object",
                    )
                })?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => serde_json::Map::new(),
            Err(error) => return Err(error),
        };

        let wal_path = data_dir.join("owned_locks.wal");
        let wal = match std::fs::read(&wal_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(locks),
            Err(error) => return Err(error),
        };
        let ends_with_newline = wal.last().copied() == Some(b'\n');
        let lines: Vec<&[u8]> = wal.split(|byte| *byte == b'\n').collect();
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            if index + 1 == lines.len() && !ends_with_newline {
                // A torn final append cannot have preceded an emitted signature:
                // signing occurs only after sync_data succeeds. Ignore that tail.
                break;
            }
            let record: serde_json::Value = serde_json::from_slice(line).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("owned_locks.wal line {} parse failed: {error}", index + 1),
                )
            })?;
            if record.get("schema").and_then(serde_json::Value::as_str)
                != Some("postfiat-owned-lock-wal-v1")
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("owned_locks.wal line {} has unsupported schema", index + 1),
                ));
            }
            let entries = record
                .get("entries")
                .and_then(serde_json::Value::as_object)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "owned_locks.wal line {} entries is not an object",
                            index + 1
                        ),
                    )
                })?;
            for (key, value) in entries {
                let order_hash = value.as_str().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("owned_locks.wal lock `{key}` is not a string"),
                    )
                })?;
                if let Some(existing) = locks.get(key).and_then(serde_json::Value::as_str) {
                    if existing != order_hash {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("owned_locks.wal contains conflicting durable lock `{key}`"),
                        ));
                    }
                } else {
                    locks.insert(
                        key.clone(),
                        serde_json::Value::String(order_hash.to_string()),
                    );
                }
            }
        }
        Ok(locks)
    }

    fn append_owned_lock_wal(data_dir: &std::path::Path, record: &[u8]) -> io::Result<()> {
        let wal_path = data_dir.join("owned_locks.wal");
        let existed = wal_path.exists();
        let mut wal = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)?;
        wal.write_all(record)?;
        wal.sync_data()?;
        if !existed {
            // The first append must also make the directory entry durable. Every
            // later reservation needs only one fdatasync, avoiding the old temp
            // file fsync + rename + parent-directory fsync sequence.
            std::fs::File::open(data_dir)?.sync_all()?;
        }
        Ok(())
    }
}

/// Second read of #402: a real snapshot export then import kept the lock but
/// wrote it as the legacy `owned_locks.json` with an empty WAL, so a
/// release from before cross-root locks read the restored directory and
/// signed a conflicting order under another root. The exported WAL now
/// carries the v2 marker (covered by the manifest like every file) and the
/// restored directory refuses the old reader before any new reservation.
#[test]
fn snapshot_export_and_import_keep_the_lock_file_one_way() {
    let source = lock_dir("snapshot-source");
    std::fs::remove_dir_all(&source).unwrap();
    init(InitOptions {
        data_dir: source.clone(),
        chain_id: "owned-lock-snapshot".into(),
        node_id: "validator-0".into(),
        validator_count: 1,
    })
    .unwrap();
    // No locks: the exported WAL stays empty, as before.
    let empty_snapshot = unique_test_dir("owned-lock-format-snapshot-empty");
    export_snapshot(SnapshotExportOptions {
        data_dir: source.clone(),
        snapshot_dir: empty_snapshot.clone(),
    })
    .unwrap();
    assert!(std::fs::read(empty_snapshot.join("owned_locks.wal"))
        .unwrap()
        .is_empty());

    reserve(&source, ROOT_A, "order-a").unwrap();
    let snapshot = unique_test_dir("owned-lock-format-snapshot-export");
    let manifest = export_snapshot(SnapshotExportOptions {
        data_dir: source.clone(),
        snapshot_dir: snapshot.clone(),
    })
    .unwrap();
    let wal = std::fs::read(snapshot.join("owned_locks.wal")).unwrap();
    let entry = manifest
        .files
        .iter()
        .find(|file| file.name == "owned_locks.wal")
        .expect("manifest lists the lock WAL");
    assert_eq!(entry.bytes, wal.len() as u64);
    assert_eq!(entry.hash_hex, hash_hex("postfiat.snapshot.file.v1", &wal));
    assert_eq!(wal_schemas(&snapshot), ["postfiat-owned-lock-wal-v2"]);

    let restored = unique_test_dir("owned-lock-format-snapshot-restored");
    import_snapshot(SnapshotImportOptions {
        data_dir: restored.clone(),
        snapshot_dir: snapshot.clone(),
        node_id: None,
    })
    .unwrap();
    // The old release refuses the restored directory as it is...
    let old_load = pre_cross_root::load_owned_input_locks(&restored);
    let old_reserve = pre_cross_root::reserve_owned_input_locks(
        &restored,
        std::slice::from_ref(&input()),
        ROOT_B,
        "order-b",
        "old-release",
    );
    // ...and this release keeps the lock across roots.
    let locks = crate::consensus_artifacts::load_owned_input_locks_for_test(&restored).unwrap();
    let conflict = reserve(&restored, ROOT_B, "order-b");
    for dir in [&source, &empty_snapshot, &snapshot, &restored] {
        std::fs::remove_dir_all(dir).unwrap();
    }
    let error = old_reserve.expect_err("old release reserved a conflicting order after restore");
    assert!(error.to_string().contains("unsupported schema"), "{error}");
    assert!(old_load.is_err());
    assert_eq!(locks.len(), 1);
    assert_eq!(conflict.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
}

#[test]
fn v1_wal_with_torn_tail_truncates_before_upgrade_and_append() {
    let dir = lock_dir("v1-torn-tail");
    pre_cross_root::reserve_owned_input_locks(
        &dir,
        std::slice::from_ref(&input()),
        ROOT_A,
        "order-a",
        "old-release",
    )
    .unwrap();

    // Simulate a crash mid-write leaving an uncommitted partial line (no `\n`).
    let wal_path = dir.join("owned_locks.wal");
    let mut raw = std::fs::read(&wal_path).unwrap();
    raw.extend_from_slice(br#"{"schema":"postfiat-owned-lock-wal-v1","entries":{"partial""#);
    std::fs::write(&wal_path, &raw).unwrap();

    // Read-only loaders ignore the torn tail without mutating the file.
    let read_only_locks =
        crate::consensus_artifacts::load_owned_input_locks_for_test(&dir).unwrap();
    assert_eq!(read_only_locks.len(), 1);
    let snapshot_wal = crate::consensus_artifacts::owned_locks_wal_for_snapshot(&dir).unwrap();
    assert!(!snapshot_wal.is_empty());
    assert_eq!(std::fs::read(&wal_path).unwrap(), raw);

    // Reserving a new lock must truncate the torn tail before appending the
    // v2 upgrade marker and the new v2 lock record.
    crate::consensus_artifacts::reserve_owned_input_locks(
        &dir,
        std::slice::from_ref(&other_input()),
        ROOT_A,
        "order-b",
        "owned-lock-format-test",
    )
    .unwrap();

    let wal_bytes = std::fs::read(&wal_path).unwrap();
    assert_eq!(wal_bytes.last().copied(), Some(b'\n'));
    assert_eq!(
        wal_schemas(&dir),
        [
            "postfiat-owned-lock-wal-v1",
            "postfiat-owned-lock-wal-v2",
            "postfiat-owned-lock-wal-v2",
        ]
    );
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&wal_path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[1]["operation"].as_str(), Some("upgrade-from-v1"));

    // Reloading succeeds with both locks intact and cross-root conflict still refused.
    let reloaded = crate::consensus_artifacts::load_owned_input_locks_for_test(&dir).unwrap();
    let key_a = format!("{}:{}:{ROOT_A}", input().id, input().version);
    let key_b = format!("{}:{}:{ROOT_A}", other_input().id, other_input().version);
    assert_eq!(reloaded.len(), 2);
    assert_eq!(
        reloaded.get(&key_a).and_then(|v| v.as_str()),
        Some("order-a")
    );
    assert_eq!(
        reloaded.get(&key_b).and_then(|v| v.as_str()),
        Some("order-b")
    );
    assert_eq!(
        reserve(&dir, ROOT_B, "order-conflict").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );

    // Older release still refuses the upgraded WAL.
    let old = pre_cross_root::load_owned_input_locks(&dir).unwrap_err();
    assert_eq!(old.kind(), io::ErrorKind::InvalidData);
    assert!(old.to_string().contains("unsupported schema"), "{old}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn v2_wal_with_torn_tail_truncates_before_append() {
    let dir = lock_dir("v2-torn-tail");
    reserve(&dir, ROOT_A, "order-a").unwrap();

    // Simulate a crash mid-write leaving an uncommitted partial v2 line (no `\n`).
    let wal_path = dir.join("owned_locks.wal");
    let mut raw = std::fs::read(&wal_path).unwrap();
    raw.extend_from_slice(br#"{"schema":"postfiat-owned-lock-wal-v2","operation":"torn""#);
    std::fs::write(&wal_path, &raw).unwrap();

    // Read-only loader ignores the torn tail without mutating the file.
    assert_eq!(
        crate::consensus_artifacts::load_owned_input_locks_for_test(&dir)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(std::fs::read(&wal_path).unwrap(), raw);

    // Reserving a new lock must truncate the torn tail before appending.
    crate::consensus_artifacts::reserve_owned_input_locks(
        &dir,
        std::slice::from_ref(&other_input()),
        ROOT_A,
        "order-b",
        "owned-lock-format-test",
    )
    .unwrap();

    let wal_bytes = std::fs::read(&wal_path).unwrap();
    assert_eq!(wal_bytes.last().copied(), Some(b'\n'));
    assert_eq!(
        wal_schemas(&dir),
        ["postfiat-owned-lock-wal-v2", "postfiat-owned-lock-wal-v2"]
    );

    let reloaded = crate::consensus_artifacts::load_owned_input_locks_for_test(&dir).unwrap();
    let key_a = format!("{}:{}:{ROOT_A}", input().id, input().version);
    let key_b = format!("{}:{}:{ROOT_A}", other_input().id, other_input().version);
    assert_eq!(reloaded.len(), 2);
    assert_eq!(
        reloaded.get(&key_a).and_then(|v| v.as_str()),
        Some("order-a")
    );
    assert_eq!(
        reloaded.get(&key_b).and_then(|v| v.as_str()),
        Some("order-b")
    );
    assert_eq!(
        reserve(&dir, ROOT_B, "order-conflict").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );

    // Older release still refuses the v2 WAL.
    let old = pre_cross_root::load_owned_input_locks(&dir).unwrap_err();
    assert_eq!(old.kind(), io::ErrorKind::InvalidData);
    assert!(old.to_string().contains("unsupported schema"), "{old}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn wal_with_only_torn_first_line_truncates_to_empty_before_append() {
    let dir = lock_dir("only-torn-line");
    let wal_path = dir.join("owned_locks.wal");
    std::fs::write(
        &wal_path,
        br#"{"schema":"postfiat-owned-lock-wal-v2","partial""#,
    )
    .unwrap();

    reserve(&dir, ROOT_A, "order-a").unwrap();

    let wal_bytes = std::fs::read(&wal_path).unwrap();
    assert_eq!(wal_bytes.last().copied(), Some(b'\n'));
    assert_eq!(wal_schemas(&dir), ["postfiat-owned-lock-wal-v2"]);
    let reloaded = crate::consensus_artifacts::load_owned_input_locks_for_test(&dir).unwrap();
    let key_a = format!("{}:{}:{ROOT_A}", input().id, input().version);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(
        reloaded.get(&key_a).and_then(|v| v.as_str()),
        Some("order-a")
    );

    let old = pre_cross_root::load_owned_input_locks(&dir).unwrap_err();
    assert_eq!(old.kind(), io::ErrorKind::InvalidData);
    assert!(old.to_string().contains("unsupported schema"), "{old}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn warm_lock_index_observes_sibling_wal_and_snapshot_changes() {
    for snapshot in [false, true] {
        let dir = lock_dir("lock-index-invalidation");
        reserve(&dir, ROOT_A, "order-a").unwrap();
        let other = other_input();
        let entries = serde_json::json!({
            format!("{}:{}:{ROOT_A}", other.id, other.version): "sibling"
        });
        if snapshot {
            std::fs::write(dir.join("owned_locks.json"), entries.to_string()).unwrap();
        } else {
            let mut wal = std::fs::OpenOptions::new()
                .append(true)
                .open(dir.join("owned_locks.wal"))
                .unwrap();
            let record = serde_json::json!({
                "schema": "postfiat-owned-lock-wal-v2", "entries": entries
            });
            std::io::Write::write_all(&mut wal, format!("{record}\n").as_bytes()).unwrap();
            wal.sync_all().unwrap();
        }
        let conflict = crate::consensus_artifacts::reserve_owned_input_locks(
            &dir,
            &[other],
            ROOT_B,
            "conflict",
            "owned-lock-format-test",
        )
        .unwrap_err();
        assert_eq!(conflict.kind(), io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
