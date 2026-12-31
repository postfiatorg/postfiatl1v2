//! COB-5 (2). The node encodes protocol objects and only dispatches a batch
//! after a successful commit. A failed commit (including directory sync) must
//! stop dispatch until the node reloads. No consensus dependency is required.

use sha3::{Digest, Sha3_256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const SNAPSHOT: &str = "cobalt-v2.snapshot";
const TEMP: &str = "cobalt-v2.snapshot.tmp";
const LOCK: &str = "cobalt-v2.lock";
const MAGIC_V4: &[u8] = b"PFT-Cobalt-v2\x04";
const MAGIC: &[u8] = b"PFT-Cobalt-v2\x05";
const CHECKSUM: usize = 32;

/// Storage representation of an Appendix A value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub amendment_digest: [u8; 48],
    pub time: u64,
}

/// Opaque canonical bytes. Keys and signed views are self-identifying.
/// Each coin record includes the run, round, coin and frozen estimate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CobaltV2Snapshot {
    pub frames: Vec<Vec<u8>>,
    pub coins: BTreeMap<u64, Vec<Vec<u8>>>,
    pub views: Vec<Vec<u8>>,
    pub signed_views: Vec<Vec<u8>>,
    pub known_keys: Vec<Vec<u8>>,
    pub operator_yeses: Vec<Vec<u8>>,
    pub retained_texts: Vec<Vec<u8>>,
    pub used_through: u64,
    /// COB-14 pairs in strictly increasing (slot, digest) order.
    pub pending: Vec<(u64, [u8; 48])>,
    pub slots_with_valid_value: BTreeSet<u64>,
    pub final_block_z: Option<u64>,
    pub final_block_x: Option<u64>,
    pub listed_amendments: BTreeMap<u64, ([u8; 48], u64)>,
    pub pruned_slots: BTreeMap<u64, (Value, u32)>,
    pub pruned_checks_through: Option<u64>,
    pub last_pruned_check: Option<u64>,
}

fn invalid_snapshot() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Cobalt v2 snapshot")
}

fn put_u32(out: &mut Vec<u8>, n: usize) -> io::Result<()> {
    let n = u32::try_from(n).map_err(|_| invalid_snapshot())?;
    out.extend_from_slice(&n.to_be_bytes());
    Ok(())
}

fn put_blobs(out: &mut Vec<u8>, items: &[Vec<u8>]) -> io::Result<()> {
    put_u32(out, items.len())?;
    for item in items {
        put_u32(out, item.len())?;
        out.extend_from_slice(item);
    }
    Ok(())
}

fn put_opt_u64(out: &mut Vec<u8>, val: Option<u64>) {
    match val {
        None => out.push(0),
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
}

fn read_bytes<'a>(input: &mut &'a [u8], len: usize) -> io::Result<&'a [u8]> {
    if input.len() < len {
        return Err(invalid_snapshot());
    }
    let (head, tail) = input.split_at(len);
    *input = tail;
    Ok(head)
}

fn read_u32(input: &mut &[u8]) -> io::Result<usize> {
    let b: [u8; 4] = read_bytes(input, 4)?
        .try_into()
        .map_err(|_| invalid_snapshot())?;
    Ok(u32::from_be_bytes(b) as usize)
}

fn read_u64(input: &mut &[u8]) -> io::Result<u64> {
    let b: [u8; 8] = read_bytes(input, 8)?
        .try_into()
        .map_err(|_| invalid_snapshot())?;
    Ok(u64::from_be_bytes(b))
}

fn read_digest(input: &mut &[u8]) -> io::Result<[u8; 48]> {
    read_bytes(input, 48)?
        .try_into()
        .map_err(|_| invalid_snapshot())
}

fn read_blobs(input: &mut &[u8]) -> io::Result<Vec<Vec<u8>>> {
    let count = read_u32(input)?;
    if count > input.len() / 4 {
        return Err(invalid_snapshot());
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u32(input)?;
        out.push(read_bytes(input, len)?.to_vec());
    }
    Ok(out)
}

fn read_opt_u64(input: &mut &[u8]) -> io::Result<Option<u64>> {
    match read_bytes(input, 1)?[0] {
        0 => Ok(None),
        1 => Ok(Some(read_u64(input)?)),
        _ => Err(invalid_snapshot()),
    }
}

impl CobaltV2Snapshot {
    fn encode_binary(&self, out: &mut Vec<u8>) -> io::Result<()> {
        put_blobs(out, &self.frames)?;
        put_u32(out, self.coins.len())?;
        for (&slot, entries) in &self.coins {
            out.extend_from_slice(&slot.to_be_bytes());
            put_blobs(out, entries)?;
        }
        put_blobs(out, &self.views)?;
        put_blobs(out, &self.signed_views)?;
        put_blobs(out, &self.known_keys)?;
        put_blobs(out, &self.operator_yeses)?;
        put_blobs(out, &self.retained_texts)?;
        out.extend_from_slice(&self.used_through.to_be_bytes());
        if !self.pending.is_sorted_by(|a, b| a < b) {
            return Err(invalid_snapshot());
        }
        put_u32(out, self.pending.len())?;
        for (slot, digest) in &self.pending {
            out.extend_from_slice(&slot.to_be_bytes());
            out.extend_from_slice(digest);
        }
        put_u32(out, self.slots_with_valid_value.len())?;
        for slot in &self.slots_with_valid_value {
            out.extend_from_slice(&slot.to_be_bytes());
        }
        if self.final_block_z.is_none() && self.final_block_x.is_some() {
            return Err(invalid_snapshot());
        }
        put_opt_u64(out, self.final_block_z);
        put_opt_u64(out, self.final_block_x);
        put_u32(out, self.listed_amendments.len())?;
        for (slot, (digest, time)) in &self.listed_amendments {
            out.extend_from_slice(&slot.to_be_bytes());
            out.extend_from_slice(digest);
            out.extend_from_slice(&time.to_be_bytes());
        }
        // Count followed by strictly increasing (slot, digest, time, round).
        put_u32(out, self.pruned_slots.len())?;
        for (&slot, (value, round)) in &self.pruned_slots {
            if slot == 0
                || self.listed_amendments.get(&slot) != Some(&(value.amendment_digest, value.time))
            {
                return Err(invalid_snapshot());
            }
            out.extend_from_slice(&slot.to_be_bytes());
            out.extend_from_slice(&value.amendment_digest);
            out.extend_from_slice(&value.time.to_be_bytes());
            out.extend_from_slice(&round.to_be_bytes());
        }
        put_opt_u64(out, self.pruned_checks_through);
        put_opt_u64(out, self.last_pruned_check);
        Ok(())
    }

    fn decode_binary(mut input: &[u8]) -> io::Result<Self> {
        let frames = read_blobs(&mut input)?;
        let coin_slots = read_u32(&mut input)?;
        if coin_slots > input.len() / 12 {
            return Err(invalid_snapshot());
        }
        let mut coins = BTreeMap::new();
        for _ in 0..coin_slots {
            let slot = read_u64(&mut input)?;
            if coins
                .last_key_value()
                .is_some_and(|(&last, _)| slot <= last)
            {
                return Err(invalid_snapshot());
            }
            coins.insert(slot, read_blobs(&mut input)?);
        }
        let views = read_blobs(&mut input)?;
        let signed_views = read_blobs(&mut input)?;
        let known_keys = read_blobs(&mut input)?;
        let operator_yeses = read_blobs(&mut input)?;
        let retained_texts = read_blobs(&mut input)?;
        let used_through = read_u64(&mut input)?;
        let pending_count = read_u32(&mut input)?;
        if pending_count > input.len() / 56 {
            return Err(invalid_snapshot());
        }
        let mut pending = Vec::with_capacity(pending_count);
        for _ in 0..pending_count {
            let pair = (read_u64(&mut input)?, read_digest(&mut input)?);
            if pending.last().is_some_and(|last| pair <= *last) {
                return Err(invalid_snapshot());
            }
            pending.push(pair);
        }
        let mut slots_with_valid_value = BTreeSet::new();
        for _ in 0..read_u32(&mut input)? {
            let slot = read_u64(&mut input)?;
            if slots_with_valid_value
                .last()
                .is_some_and(|&last| slot <= last)
            {
                return Err(invalid_snapshot());
            }
            slots_with_valid_value.insert(slot);
        }
        let final_block_z = read_opt_u64(&mut input)?;
        let final_block_x = read_opt_u64(&mut input)?;
        if final_block_z.is_none() && final_block_x.is_some() {
            return Err(invalid_snapshot());
        }
        let mut listed_amendments = BTreeMap::new();
        for _ in 0..read_u32(&mut input)? {
            let slot = read_u64(&mut input)?;
            if listed_amendments
                .last_key_value()
                .is_some_and(|(&last, _)| slot <= last)
            {
                return Err(invalid_snapshot());
            }
            listed_amendments.insert(slot, (read_digest(&mut input)?, read_u64(&mut input)?));
        }
        let mut pruned_slots = BTreeMap::new();
        for _ in 0..read_u32(&mut input)? {
            let slot = read_u64(&mut input)?;
            let amendment_digest = read_digest(&mut input)?;
            let time = read_u64(&mut input)?;
            if slot == 0
                || pruned_slots
                    .last_key_value()
                    .is_some_and(|(&last, _)| slot <= last)
                || listed_amendments.get(&slot) != Some(&(amendment_digest, time))
            {
                return Err(invalid_snapshot());
            }
            pruned_slots.insert(
                slot,
                (
                    Value {
                        amendment_digest,
                        time,
                    },
                    read_u32(&mut input)? as u32,
                ),
            );
        }
        let pruned_checks_through = read_opt_u64(&mut input)?;
        let last_pruned_check = read_opt_u64(&mut input)?;
        if !input.is_empty() {
            return Err(invalid_snapshot());
        }
        Ok(Self {
            frames,
            coins,
            views,
            signed_views,
            known_keys,
            operator_yeses,
            retained_texts,
            used_through,
            pending,
            slots_with_valid_value,
            final_block_z,
            final_block_x,
            listed_amendments,
            pruned_slots,
            pruned_checks_through,
            last_pruned_check,
        })
    }
}

/// A single writer owns both the snapshot and the temporary name. An OS
/// lock is released even if the process exits before the rename.
pub struct CobaltV2DiskStore {
    root: PathBuf,
    lock: File,
    fresh: bool,
    written_bytes: u64,
}

fn ensure_directory(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure_directory(parent)?;
    match fs::create_dir(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
        result => result?,
    }
    File::open(parent)?.sync_all()
}

fn load_snapshot_from(root: &Path) -> io::Result<Option<CobaltV2Snapshot>> {
    let bytes = match fs::read(root.join(SNAPSHOT)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let (data, checksum) = bytes.split_at(
        bytes
            .len()
            .checked_sub(CHECKSUM)
            .ok_or_else(invalid_snapshot)?,
    );
    if Sha3_256::digest(data)[..] != *checksum {
        return Err(invalid_snapshot());
    }
    if let Some(body) = data.strip_prefix(MAGIC) {
        CobaltV2Snapshot::decode_binary(body).map(Some)
    } else if data.starts_with(MAGIC_V4) {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported Cobalt v2 snapshot format v4 (missing final_block_x); format v5 required",
        ))
    } else {
        Err(invalid_snapshot())
    }
}

impl CobaltV2DiskStore {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        Self::lock(root.into(), false)
    }

    /// Reserve a never-used directory until the first snapshot is durable.
    /// Dropping this reservation without committing leaves no identity marker.
    pub fn create_new(root: impl Into<PathBuf>) -> io::Result<Self> {
        Self::lock(root.into(), true)
    }

    pub fn open_existing(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        if !root.join(SNAPSHOT).try_exists()? {
            return Err(io::ErrorKind::NotFound.into());
        }
        Self::lock(root, false)
    }

    fn lock(root: PathBuf, fresh: bool) -> io::Result<Self> {
        ensure_directory(&root)?;
        // Serialize first-start preparation with both kinds of open. An OS
        // directory lock disappears on crash, unlike an empty lock file.
        let directory = File::open(&root)?;
        directory.try_lock()?;
        let lock = if fresh {
            for name in [SNAPSHOT, LOCK] {
                match fs::symlink_metadata(root.join(name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                    Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
                }
            }
            directory
        } else {
            // Check any existing snapshot format/integrity before creating a
            // missing lock file or deleting a leftover `.tmp`, so a refused
            // directory (e.g. legacy v4) is left completely untouched on disk.
            match File::options().write(true).open(root.join(LOCK)) {
                Ok(lock) => {
                    lock.try_lock()?;
                    load_snapshot_from(&root)?;
                    lock
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    load_snapshot_from(&root)?;
                    let lock = File::options()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .open(root.join(LOCK))?;
                    lock.try_lock()?;
                    lock
                }
                Err(e) => return Err(e),
            }
        };
        let store = Self {
            root,
            lock,
            fresh,
            written_bytes: 0,
        };
        // Never promote a temporary file, even one with a valid checksum.
        match fs::remove_file(store.root.join(TEMP)) {
            Ok(()) => File::open(&store.root)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(store)
    }

    /// Total serialized snapshot bytes written across durable commits on this handle.
    pub fn written_bytes(&self) -> u64 {
        self.written_bytes
    }

    pub fn load(&self) -> io::Result<CobaltV2Snapshot> {
        Ok(self.load_existing()?.unwrap_or_default())
    }

    /// Callers resuming an existing validator must refuse a missing file.
    pub fn load_existing(&self) -> io::Result<Option<CobaltV2Snapshot>> {
        load_snapshot_from(&self.root)
    }

    /// Replace every field in one transaction. This is also the compaction
    /// operation after the engine drops obsolete mail under COB-19 (4).
    pub fn commit(&mut self, snapshot: &CobaltV2Snapshot) -> io::Result<()> {
        let mut data = MAGIC.to_vec();
        snapshot.encode_binary(&mut data)?;
        let checksum = Sha3_256::digest(&data);
        self.replace(|file| {
            file.write_all(&data)?;
            file.write_all(&checksum)
        })?;
        self.written_bytes = self
            .written_bytes
            .saturating_add((data.len() + checksum.len()) as u64);
        if self.fresh {
            // The snapshot alone is already a claim and can be reopened.
            // Keep the directory locked until the permanent lock takes over.
            let lock = File::create_new(self.root.join(LOCK))?;
            lock.try_lock()?;
            self.lock.sync_all()?;
            self.lock = lock;
            self.fresh = false;
        }
        Ok(())
    }

    fn replace(&self, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
        let temp = self.root.join(TEMP);
        let result = (|| {
            let mut file = File::create_new(&temp)?;
            write(&mut file)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.root.join(SNAPSHOT))
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        File::open(&self.root)?.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            Self(std::env::temp_dir().join(format!(
                "cobalt-v2-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }

        fn open(&self) -> CobaltV2DiskStore {
            CobaltV2DiskStore::open(&self.0).unwrap()
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exclusive_first_start_is_retryable_until_snapshot_publication() {
        let dir = Directory::new();
        let mut reserved = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        assert!(CobaltV2DiskStore::create_new(&dir.0).is_err());
        assert!(CobaltV2DiskStore::open(&dir.0).is_err());
        assert!(CobaltV2DiskStore::open_existing(&dir.0).is_err());
        fs::write(dir.0.join(TEMP), b"interrupted").unwrap();
        assert!(reserved.commit(&CobaltV2Snapshot::default()).is_err());
        drop(reserved);
        assert!(!dir.0.join(LOCK).exists());
        assert!(!dir.0.join(SNAPSHOT).exists());
        let mut retry = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        retry.commit(&CobaltV2Snapshot::default()).unwrap();
        assert!(dir.0.join(LOCK).exists());
        assert!(CobaltV2DiskStore::open_existing(&dir.0).is_err());
        drop(retry);
        assert!(CobaltV2DiskStore::create_new(&dir.0).is_err());
        assert!(CobaltV2DiskStore::open_existing(&dir.0).is_ok());
    }

    #[test]
    fn torn_temp_is_never_promoted_and_lock_excludes_another_writer() {
        let dir = Directory::new();
        let mut store = dir.open();
        store
            .commit(&CobaltV2Snapshot {
                frames: vec![vec![0, 255]],
                ..Default::default()
            })
            .unwrap();
        let original = store.load().unwrap();
        fs::write(dir.0.join(TEMP), b"torn").unwrap();
        assert!(CobaltV2DiskStore::open(&dir.0).is_err());
        assert!(dir.0.join(TEMP).exists());
        drop(store);
        assert_eq!(dir.open().load().unwrap(), original);
        assert!(!dir.0.join(TEMP).exists());
    }

    #[test]
    fn frames_and_coin_are_all_or_nothing() {
        let dir = Directory::new();
        let mut store = dir.open();
        assert_eq!(store.load_existing().unwrap(), None);
        let before = CobaltV2Snapshot {
            frames: vec![vec![1]],
            ..Default::default()
        };
        store.commit(&before).unwrap();
        assert_eq!(store.load_existing().unwrap().as_ref(), Some(&before));
        let mut next = before.clone();
        next.frames.extend([vec![2], vec![3, 4]]);
        next.coins.insert(3, vec![vec![5, 6]]);
        fs::write(dir.0.join(TEMP), b"interrupted").unwrap();
        assert!(store.commit(&next).is_err());
        assert!(!dir.0.join(TEMP).exists());
        let error = store
            .replace(|file| {
                file.write_all(b"partial")?;
                Err(io::Error::from_raw_os_error(libc::ENOSPC))
            })
            .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
        assert!(!dir.0.join(TEMP).exists());
        assert_eq!(store.load().unwrap(), before);
        store.commit(&next).unwrap();
        let after = store.load_existing().unwrap().unwrap();
        assert_eq!(after.frames, [vec![1], vec![2], vec![3, 4]]);
        assert_eq!(after.coins[&3], [vec![5, 6]]);
    }

    #[test]
    fn old_version_with_valid_checksum_is_not_a_fresh_start() {
        let dir = Directory::new();
        let store = dir.open();
        let mut old = b"PFT-Cobalt-v2\x03".to_vec();
        CobaltV2Snapshot::default().encode_binary(&mut old).unwrap();
        let checksum = Sha3_256::digest(&old);
        old.extend_from_slice(&checksum);
        fs::write(dir.0.join(SNAPSHOT), old).unwrap();
        assert_eq!(
            store.load_existing().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn v4_snapshot_is_refused_with_clear_error() {
        let dir = Directory::new();
        let expected = CobaltV2Snapshot {
            frames: vec![vec![1, 2, 3]],
            used_through: 2,
            final_block_z: Some(30_000),
            listed_amendments: BTreeMap::from([(1, ([0xaa; 48], 15_000))]),
            ..Default::default()
        };
        // Construct an exact legacy v4 binary body (no final_block_x field).
        let mut v5_body = Vec::new();
        expected.encode_binary(&mut v5_body).unwrap();
        let z_tag = [1, 0, 0, 0, 0, 0, 0, 0x75, 0x30];
        let z_pos = v5_body
            .windows(z_tag.len())
            .position(|w| w == z_tag)
            .expect("z tag");
        let x_pos = z_pos + z_tag.len();
        assert_eq!(v5_body[x_pos], 0);
        let mut v4_bytes = MAGIC_V4.to_vec();
        v4_bytes.extend_from_slice(&v5_body[..x_pos]);
        v4_bytes.extend_from_slice(&v5_body[x_pos + 1..]);
        let checksum = Sha3_256::digest(&v4_bytes);
        v4_bytes.extend_from_slice(&checksum);

        let dir_contents = |path: &Path| -> BTreeMap<String, Vec<u8>> {
            fs::read_dir(path)
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    let name = entry.file_name().into_string().unwrap();
                    let bytes = fs::read(entry.path()).unwrap();
                    (name, bytes)
                })
                .collect()
        };

        let assert_v4_refused = |res: io::Result<CobaltV2DiskStore>| {
            let err = res
                .err()
                .expect("v4 snapshot without final_block_x must be refused");
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            let msg = err.to_string();
            assert!(
                msg.contains("format v4")
                    && msg.contains("final_block_x")
                    && msg.contains("format v5"),
                "unexpected error message for refused v4 snapshot: {msg}"
            );
        };

        // Case 1: v4 snapshot + leftover .tmp, without an existing lock file.
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join(SNAPSHOT), &v4_bytes).unwrap();
        fs::write(dir.0.join(TEMP), b"leftover-v4-temp").unwrap();
        let before_no_lock = dir_contents(&dir.0);

        assert_v4_refused(CobaltV2DiskStore::open_existing(&dir.0));
        assert_eq!(
            dir_contents(&dir.0),
            before_no_lock,
            "open_existing on a refused v4 directory must leave every file (including .tmp) untouched"
        );
        assert_v4_refused(CobaltV2DiskStore::open(&dir.0));
        assert_eq!(
            dir_contents(&dir.0),
            before_no_lock,
            "open on a refused v4 directory must leave every file (including .tmp) untouched"
        );

        // Case 2: v4 snapshot + leftover .tmp + pre-existing lock file.
        fs::write(dir.0.join(LOCK), b"").unwrap();
        let before_with_lock = dir_contents(&dir.0);

        assert_v4_refused(CobaltV2DiskStore::open_existing(&dir.0));
        assert_eq!(
            dir_contents(&dir.0),
            before_with_lock,
            "open_existing on a refused v4 directory with lock must leave .tmp and snapshot untouched"
        );
        assert_v4_refused(CobaltV2DiskStore::open(&dir.0));
        assert_eq!(
            dir_contents(&dir.0),
            before_with_lock,
            "open on a refused v4 directory with lock must leave .tmp and snapshot untouched"
        );
    }

    #[test]
    fn committed_damage_is_an_error_even_with_a_good_temp() {
        let dir = Directory::new();
        dir.open().commit(&CobaltV2Snapshot::default()).unwrap();
        let path = dir.0.join(SNAPSHOT);
        let mut bytes = fs::read(&path).unwrap();
        fs::write(dir.0.join(TEMP), &bytes).unwrap();
        bytes[MAGIC.len() + 1] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(
            matches!(CobaltV2DiskStore::open(&dir.0), Err(e) if e.kind()==io::ErrorKind::InvalidData)
        );
        for length in [0, 31, bytes.len() - 1] {
            fs::write(&path, &bytes[..length]).unwrap();
            assert!(CobaltV2DiskStore::open(&dir.0).is_err());
        }
    }

    #[test]
    fn local_state_has_a_canonical_big_endian_encoding() {
        let snapshot = CobaltV2Snapshot {
            pruned_slots: BTreeMap::from([
                (
                    1,
                    (
                        Value {
                            amendment_digest: [0; 48],
                            time: 15_000,
                        },
                        0,
                    ),
                ),
                (
                    0x102,
                    (
                        Value {
                            amendment_digest: [0xff; 48],
                            time: 30_000,
                        },
                        0x01020304,
                    ),
                ),
            ]),
            used_through: 0x0102_0304_0506_0708,
            pending: vec![(0x1234, [0xab; 48]), (0x1234, [0xcd; 48])],
            slots_with_valid_value: BTreeSet::from([0x102, 1]),
            final_block_z: Some(30_000),
            listed_amendments: BTreeMap::from([
                (0x102, ([0xff; 48], 30_000)),
                (1, ([0; 48], 15_000)),
            ]),
            ..Default::default()
        };
        let mut expected = vec![0; 7 * 4]; // empty blob lists and coins
        expected.extend([1, 2, 3, 4, 5, 6, 7, 8]);
        expected.extend([0, 0, 0, 2]);
        let pairs = expected.len();
        for byte in [0xab, 0xcd] {
            expected.extend([0, 0, 0, 0, 0, 0, 0x12, 0x34]);
            expected.extend([byte; 48]);
        }
        expected.extend([0, 0, 0, 2]);
        let slots = expected.len();
        expected.extend([0, 0, 0, 0, 0, 0, 0, 1]);
        expected.extend([0, 0, 0, 0, 0, 0, 1, 2]);
        expected.extend([1, 0, 0, 0, 0, 0, 0, 0x75, 0x30]);
        expected.push(0); // final_block_x: None
        expected.extend([0, 0, 0, 2]);
        let listed = expected.len();
        expected.extend([0, 0, 0, 0, 0, 0, 0, 1]);
        expected.extend([0; 48]);
        expected.extend([0, 0, 0, 0, 0, 0, 0x3a, 0x98]);
        expected.extend([0, 0, 0, 0, 0, 0, 1, 2]);
        expected.extend([0xff; 48]);
        expected.extend([0, 0, 0, 0, 0, 0, 0x75, 0x30]);
        expected.extend([0, 0, 0, 2]);
        let pruned = expected.len();
        expected.extend_from_within(listed..listed + 64);
        expected.extend([0, 0, 0, 0]);
        expected.extend_from_within(listed + 64..listed + 128);
        expected.extend([1, 2, 3, 4]);
        expected.extend([0, 0]); // no pruned CHECKs
        let mut bytes = Vec::new();
        snapshot.encode_binary(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
        assert_eq!(CobaltV2Snapshot::decode_binary(&bytes).unwrap(), snapshot);

        for end in 0..bytes.len() {
            assert!(CobaltV2Snapshot::decode_binary(&bytes[..end]).is_err());
        }
        for (start, width) in [(pairs, 56), (slots, 8), (listed, 64), (pruned, 68)] {
            let mut bad = bytes.clone();
            bad[start..start + 2 * width].rotate_left(width);
            assert!(CobaltV2Snapshot::decode_binary(&bad).is_err());
            bad.copy_within(start..start + width, start + width);
            assert!(CobaltV2Snapshot::decode_binary(&bad).is_err());
        }
        let mut bad = snapshot;
        bad.pending.reverse();
        assert!(bad.encode_binary(&mut Vec::new()).is_err());
        bytes.push(0);
        assert!(CobaltV2Snapshot::decode_binary(&bytes).is_err());
    }

    #[test]
    fn repeated_reopen_and_compaction_preserve_exact_bytes() {
        let dir = Directory::new();
        let mut s = CobaltV2Snapshot {
            views: vec![vec![1, 2]],
            signed_views: vec![vec![255; 4627]],
            known_keys: vec![vec![0; 2592], vec![128; 2592]],
            operator_yeses: vec![vec![8]],
            retained_texts: vec![vec![9]],
            ..Default::default()
        };
        for n in 1..=3 {
            s.frames.push(vec![n, 0, 255]);
            s.coins.insert(n.into(), vec![vec![n; 48]]);
            s.final_block_z = Some(u64::from(n) * 15_000);
            s.used_through = u64::from(n) + 1;
            s.pending = vec![(s.used_through, [n; 48])];
            s.slots_with_valid_value.insert(n.into());
            s.listed_amendments
                .insert(n.into(), ([n; 48], u64::from(n) * 15_000));
            dir.open().commit(&s).unwrap();
            assert_eq!(dir.open().load().unwrap(), s);
        }
        s.frames.truncate(1);
        s.coins.clear();
        s.pruned_checks_through = s.final_block_z;
        s.last_pruned_check = Some(15_000);
        dir.open().commit(&s).unwrap();
        assert_eq!(dir.open().load().unwrap(), s);
    }
}
