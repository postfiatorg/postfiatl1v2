//! COB-5 (2). The node encodes protocol objects and only dispatches a batch
//! after a successful commit. A failed commit (including directory sync) must
//! stop dispatch until the node reloads. No consensus dependency is required.

use sha3::{Digest, Sha3_256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const SNAPSHOT: &str = "cobalt-v2.snapshot";
const TEMP: &str = "cobalt-v2.snapshot.tmp";
const FINAL_X: &str = "cobalt-v2.final-x";
const FINAL_X_TEMP: &str = "cobalt-v2.final-x.tmp";
const LOCK: &str = "cobalt-v2.lock";
const MAGIC_V4: &[u8] = b"PFT-Cobalt-v2\x04";
const MAGIC_V5: &[u8] = b"PFT-Cobalt-v2\x05";
const MAGIC: &[u8] = b"PFT-Cobalt-v2\x06";
const FINAL_X_MAGIC: &[u8] = b"PFT-Cobalt-v2-X\x01";
const CHECKSUM: usize = 32;
/// Fixed serialized byte size of an atomic `cobalt-v2.final-x` record:
/// 16-byte magic + 32-byte bound snapshot checksum + 8-byte `final_block_x` + 32-byte checksum.
pub const FINAL_X_RECORD_BYTES: usize = 16 + CHECKSUM + 8 + CHECKSUM;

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
    poisoned: bool,
    written_bytes: u64,
    snapshot_is_v6: bool,
    last_snapshot_checksum: Option<[u8; CHECKSUM]>,
    last_snapshot_has_final_z: bool,
    last_final_x: Option<u64>,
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

struct LoadedSnapshot {
    snapshot: CobaltV2Snapshot,
    checksum: [u8; CHECKSUM],
    is_v6: bool,
    stale_final_x: bool,
}

fn read_final_x_record(root: &Path) -> io::Result<Option<([u8; CHECKSUM], u64)>> {
    let path = root.join(FINAL_X);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !meta.file_type().is_file() {
        return Err(invalid_snapshot());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&path).map_err(|e| {
        #[cfg(unix)]
        if e.raw_os_error() == Some(libc::ELOOP) {
            return invalid_snapshot();
        }
        e
    })?;
    if !file.metadata()?.file_type().is_file() {
        return Err(invalid_snapshot());
    }
    let mut bytes = Vec::with_capacity(FINAL_X_RECORD_BYTES + 1);
    file.take((FINAL_X_RECORD_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() != FINAL_X_RECORD_BYTES {
        return Err(invalid_snapshot());
    }
    let (data, checksum) = bytes.split_at(FINAL_X_RECORD_BYTES - CHECKSUM);
    if Sha3_256::digest(data)[..] != *checksum {
        return Err(invalid_snapshot());
    }
    let body = data
        .strip_prefix(FINAL_X_MAGIC)
        .ok_or_else(invalid_snapshot)?;
    let bound_checksum: [u8; CHECKSUM] = body[..CHECKSUM]
        .try_into()
        .map_err(|_| invalid_snapshot())?;
    let final_x = u64::from_be_bytes(
        body[CHECKSUM..CHECKSUM + 8]
            .try_into()
            .map_err(|_| invalid_snapshot())?,
    );
    Ok(Some((bound_checksum, final_x)))
}

fn load_snapshot_with_meta(root: &Path) -> io::Result<Option<LoadedSnapshot>> {
    let bytes = match fs::read(root.join(SNAPSHOT)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // An orphaned sidecar (even a dangling symlink) without a snapshot is corrupt state; fail closed.
            match fs::symlink_metadata(root.join(FINAL_X)) {
                Ok(_) => return Err(invalid_snapshot()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Err(e) => return Err(e),
    };
    let (data, checksum_slice) = bytes.split_at(
        bytes
            .len()
            .checked_sub(CHECKSUM)
            .ok_or_else(invalid_snapshot)?,
    );
    let computed: [u8; CHECKSUM] = Sha3_256::digest(data).into();
    if computed[..] != *checksum_slice {
        return Err(invalid_snapshot());
    }
    let (mut snapshot, is_v6) = if let Some(body) = data.strip_prefix(MAGIC) {
        (CobaltV2Snapshot::decode_binary(body)?, true)
    } else if let Some(body) = data.strip_prefix(MAGIC_V5) {
        (CobaltV2Snapshot::decode_binary(body)?, false)
    } else if data.starts_with(MAGIC_V4) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported Cobalt v2 snapshot format v4 (missing final_block_x); format v5 or v6 required",
        ));
    } else {
        return Err(invalid_snapshot());
    };
    let mut stale_final_x = false;
    if !is_v6 {
        // Never accept a sidecar beside a v5 snapshot; older binaries ignore
        // cobalt-v2.final-x, so the snapshot must upgrade to v6 first.
        match fs::symlink_metadata(root.join(FINAL_X)) {
            Ok(_) => return Err(invalid_snapshot()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    } else if let Some((bound_checksum, sidecar_x)) = read_final_x_record(root)? {
        if bound_checksum == computed {
            if snapshot.final_block_z.is_none()
                || snapshot.final_block_x.is_some_and(|prev| sidecar_x < prev)
            {
                return Err(invalid_snapshot());
            }
            snapshot.final_block_x = Some(sidecar_x);
        } else if snapshot
            .final_block_x
            .is_some_and(|snap_x| snap_x >= sidecar_x)
        {
            // Crash between renaming a newer full snapshot and removing the
            // old sidecar; the newer snapshot already carries an X >= sidecar_x.
            stale_final_x = true;
        } else {
            // Snapshot is missing final_block_x or older than the record:
            // refuse to start and preserve the record on disk.
            return Err(invalid_snapshot());
        }
    }
    Ok(Some(LoadedSnapshot {
        snapshot,
        checksum: computed,
        is_v6,
        stale_final_x,
    }))
}

fn load_snapshot_from(root: &Path) -> io::Result<Option<CobaltV2Snapshot>> {
    Ok(load_snapshot_with_meta(root)?.map(|loaded| loaded.snapshot))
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
        let (lock, loaded) = if fresh {
            for name in [SNAPSHOT, LOCK, FINAL_X] {
                match fs::symlink_metadata(root.join(name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                    Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
                }
            }
            (directory, None)
        } else {
            // Check any existing snapshot format/integrity before creating a
            // missing lock file or deleting a leftover `.tmp`, so a refused
            // directory (e.g. legacy v4) is left completely untouched on disk.
            match File::options().write(true).open(root.join(LOCK)) {
                Ok(lock) => {
                    lock.try_lock()?;
                    let loaded = load_snapshot_with_meta(&root)?;
                    (lock, loaded)
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // Validate format/integrity before creating LOCK so a refused
                    // v4 directory stays untouched, then reload under the exclusive lock.
                    load_snapshot_with_meta(&root)?;
                    let lock = File::options()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .open(root.join(LOCK))?;
                    lock.try_lock()?;
                    let loaded = load_snapshot_with_meta(&root)?;
                    (lock, loaded)
                }
                Err(e) => return Err(e),
            }
        };
        let stale_final_x = loaded.as_ref().is_some_and(|l| l.stale_final_x);
        let store = Self {
            root,
            lock,
            fresh,
            poisoned: false,
            written_bytes: 0,
            snapshot_is_v6: loaded.as_ref().is_some_and(|l| l.is_v6),
            last_snapshot_checksum: loaded.as_ref().map(|l| l.checksum),
            last_snapshot_has_final_z: loaded
                .as_ref()
                .is_some_and(|l| l.snapshot.final_block_z.is_some()),
            last_final_x: loaded.and_then(|l| l.snapshot.final_block_x),
        };
        // Never promote a temporary file, even one with a valid checksum.
        let mut cleaned = false;
        for name in [TEMP, FINAL_X_TEMP] {
            match fs::remove_file(store.root.join(name)) {
                Ok(()) => cleaned = true,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        if stale_final_x {
            match fs::remove_file(store.root.join(FINAL_X)) {
                Ok(()) => cleaned = true,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        if cleaned {
            File::open(&store.root)?.sync_all()?;
        }
        Ok(store)
    }

    /// Total serialized snapshot bytes written across durable commits on this handle.
    pub fn written_bytes(&self) -> u64 {
        self.written_bytes
    }

    /// True once a format v6 snapshot with `final_block_z` is durable on disk,
    /// allowing `commit_final_x` to persist `final_block_x`-only advances in the
    /// 88-byte sidecar instead of rewriting the full snapshot.
    pub fn supports_final_x_sidecar(&self) -> bool {
        self.snapshot_is_v6
            && !self.fresh
            && self.last_snapshot_checksum.is_some()
            && self.last_snapshot_has_final_z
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
        if self.poisoned {
            return Err(io::Error::other(
                "Cobalt v2 disk store commit failed previously; reopen required",
            ));
        }
        if let Some(prev_x) = self.last_final_x {
            if snapshot.final_block_x.is_none_or(|x| x < prev_x) {
                return Err(invalid_snapshot());
            }
        }
        let mut data = MAGIC.to_vec();
        snapshot.encode_binary(&mut data)?;
        let checksum: [u8; CHECKSUM] = Sha3_256::digest(&data).into();
        self.replace_path(
            TEMP,
            SNAPSHOT,
            |file| {
                file.write_all(&data)?;
                file.write_all(&checksum)
            },
            true,
        )?;
        self.written_bytes = self
            .written_bytes
            .saturating_add((data.len() + checksum.len()) as u64);
        self.snapshot_is_v6 = true;
        self.last_snapshot_checksum = Some(checksum);
        self.last_snapshot_has_final_z = snapshot.final_block_z.is_some();
        self.last_final_x = snapshot.final_block_x;
        if self.fresh {
            // The snapshot alone is already a claim and can be reopened.
            // Keep the directory locked until the permanent lock takes over.
            let lock = File::create_new(self.root.join(LOCK))?;
            lock.try_lock()?;
            self.lock.sync_all()?;
            self.lock = lock;
            self.fresh = false;
        }
        self.poisoned = false;
        Ok(())
    }

    /// Atomically persist an updated `final_block_x` in the 88-byte sidecar
    /// file bound to the current durable format v6 snapshot checksum, avoiding
    /// a full snapshot rewrite when only `final_block_x` advances on a final block.
    pub fn commit_final_x(&mut self, final_x: u64) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::other(
                "Cobalt v2 disk store commit failed previously; reopen required",
            ));
        }
        let Some(snap_checksum) = self.last_snapshot_checksum else {
            return Err(invalid_snapshot());
        };
        if !self.snapshot_is_v6
            || self.fresh
            || !self.last_snapshot_has_final_z
            || self.last_final_x.is_some_and(|prev| final_x < prev)
        {
            return Err(invalid_snapshot());
        }
        let mut record = [0u8; FINAL_X_RECORD_BYTES];
        record[..16].copy_from_slice(FINAL_X_MAGIC);
        record[16..16 + CHECKSUM].copy_from_slice(&snap_checksum);
        record[16 + CHECKSUM..16 + CHECKSUM + 8].copy_from_slice(&final_x.to_be_bytes());
        let checksum = Sha3_256::digest(&record[..FINAL_X_RECORD_BYTES - CHECKSUM]);
        record[FINAL_X_RECORD_BYTES - CHECKSUM..].copy_from_slice(&checksum);
        self.replace_path(FINAL_X_TEMP, FINAL_X, |file| file.write_all(&record), false)?;
        self.written_bytes = self
            .written_bytes
            .saturating_add(FINAL_X_RECORD_BYTES as u64);
        self.last_final_x = Some(final_x);
        self.poisoned = false;
        Ok(())
    }

    #[cfg(test)]
    fn replace(&mut self, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
        self.replace_path(TEMP, SNAPSHOT, write, true)
    }

    fn replace_path(
        &mut self,
        temp_name: &str,
        target_name: &str,
        write: impl FnOnce(&mut File) -> io::Result<()>,
        remove_final_x: bool,
    ) -> io::Result<()> {
        let temp = self.root.join(temp_name);
        let prep = (|| {
            let mut file = File::create_new(&temp)?;
            write(&mut file)?;
            file.sync_all()?;
            drop(file);
            Ok(())
        })();
        if let Err(e) = prep {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        // Poison before attempting the rename so any uncertain rename or
        // post-rename sync/unlink failure forces a reopen.
        self.poisoned = true;
        if let Err(e) = fs::rename(&temp, self.root.join(target_name)) {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        // Barrier: make the renamed target durable before removing any old
        // sidecar so a crash cannot persist the unlink without the new snapshot.
        File::open(&self.root)?.sync_all()?;
        if remove_final_x {
            match fs::remove_file(self.root.join(FINAL_X)) {
                Ok(()) => File::open(&self.root)?.sync_all()?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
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

    #[test]
    fn final_x_sidecar_persists_across_reopen_supersedes_on_commit_and_fails_closed_on_corruption()
    {
        assert_eq!(FINAL_X_RECORD_BYTES, 88);
        let dir = Directory::new();

        // 1. Fresh store refuses commit_final_x before first snapshot commit.
        let mut store = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        assert_eq!(
            store.commit_final_x(30_000).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        // 2. Snapshot without final_block_z refuses commit_final_x.
        let mut snap = CobaltV2Snapshot {
            views: vec![vec![1, 2]],
            ..Default::default()
        };
        store.commit(&snap).unwrap();
        assert_eq!(
            store.commit_final_x(30_000).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        // 3. Snapshot with final_block_z allows monotonic commit_final_x of exact 88 bytes.
        snap.final_block_z = Some(30_000);
        snap.final_block_x = Some(30_000);
        store.commit(&snap).unwrap();
        let snap_bytes_before = fs::read(dir.0.join(SNAPSHOT)).unwrap();
        let before = store.written_bytes();
        store.commit_final_x(30_250).unwrap();
        assert_eq!(store.written_bytes() - before, 88);
        assert_eq!(fs::metadata(dir.0.join(FINAL_X)).unwrap().len(), 88);
        assert_eq!(fs::read(dir.0.join(SNAPSHOT)).unwrap(), snap_bytes_before);
        // Monotonic guard rejects decreasing final_x.
        assert_eq!(
            store.commit_final_x(30_200).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        // Second advance updates sidecar in place and persists across cold reopen.
        store.commit_final_x(30_500).unwrap();
        assert_eq!(store.written_bytes() - before, 176);
        assert_eq!(fs::metadata(dir.0.join(FINAL_X)).unwrap().len(), 88);
        drop(store);

        let reopened = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        let mut expected = snap.clone();
        expected.final_block_x = Some(30_500);
        assert_eq!(reopened.load_existing().unwrap().unwrap(), expected);
        assert!(CobaltV2DiskStore::create_new(&dir.0).is_err());

        // 4. Subsequent full commit removes sidecar and supersedes final_block_x.
        let sidecar_bytes_from_snap1 = fs::read(dir.0.join(FINAL_X)).unwrap();
        let mut reopened = reopened;
        let mut snap2 = expected.clone();
        snap2.final_block_z = Some(45_000);
        snap2.final_block_x = Some(45_100);
        reopened.commit(&snap2).unwrap();
        assert!(!dir.0.join(FINAL_X).exists());
        drop(reopened);

        // 5. Simulated crash after renaming snap2 before deleting old snap1 sidecar:
        // stale sidecar bound to snap1's checksum must be ignored & cleaned up on reopen.
        fs::write(dir.0.join(FINAL_X), &sidecar_bytes_from_snap1).unwrap();
        fs::write(dir.0.join(FINAL_X_TEMP), b"torn-temp").unwrap();
        let after_crash = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert_eq!(after_crash.load_existing().unwrap().unwrap(), snap2);
        assert!(!dir.0.join(FINAL_X).exists());
        assert!(!dir.0.join(FINAL_X_TEMP).exists());
        drop(after_crash);

        // 6. Corrupted sidecar (bit flip, truncation, oversized, bad magic, decreasing x)
        // all fail closed on reopen.
        let mut store = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        store.commit_final_x(45_400).unwrap();
        let snap2_bytes = fs::read(dir.0.join(SNAPSHOT)).unwrap();
        let snap2_checksum: [u8; CHECKSUM] = snap2_bytes[snap2_bytes.len() - CHECKSUM..]
            .try_into()
            .unwrap();
        drop(store);
        let good_sidecar = fs::read(dir.0.join(FINAL_X)).unwrap();

        let make_valid_sidecar = |magic: &[u8; 16], bound: [u8; CHECKSUM], x: u64| {
            let mut rec = [0u8; FINAL_X_RECORD_BYTES];
            rec[..16].copy_from_slice(magic);
            rec[16..16 + CHECKSUM].copy_from_slice(&bound);
            rec[16 + CHECKSUM..16 + CHECKSUM + 8].copy_from_slice(&x.to_be_bytes());
            let cs = Sha3_256::digest(&rec[..FINAL_X_RECORD_BYTES - CHECKSUM]);
            rec[FINAL_X_RECORD_BYTES - CHECKSUM..].copy_from_slice(&cs);
            rec.to_vec()
        };
        let mut flipped = good_sidecar.clone();
        flipped[FINAL_X_RECORD_BYTES - 1] ^= 0x80;
        let mut oversized = good_sidecar.clone();
        oversized.push(0);
        let bad_magic = make_valid_sidecar(b"PFT-Cobalt-v2-X\x02", snap2_checksum, 45_500);
        let regressed_x = make_valid_sidecar(b"PFT-Cobalt-v2-X\x01", snap2_checksum, 45_000);
        for variant in [
            flipped,
            good_sidecar[..FINAL_X_RECORD_BYTES - 1].to_vec(),
            oversized,
            bad_magic,
            regressed_x,
        ] {
            fs::write(dir.0.join(FINAL_X), &variant).unwrap();
            assert_eq!(
                CobaltV2DiskStore::open_existing(&dir.0)
                    .err()
                    .map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData)
            );
        }
        // Restore good sidecar and verify reopen succeeds again.
        fs::write(dir.0.join(FINAL_X), &good_sidecar).unwrap();
        let mut store = CobaltV2DiskStore::open_existing(&dir.0).unwrap();

        // 7. Post-rename error (e.g. removing FINAL_X fails after SNAPSHOT rename)
        // poisons the store so stale cached metadata can never be reused for commit_final_x.
        let mut snap3 = snap2.clone();
        snap3.final_block_x = Some(45_600);
        fs::remove_file(dir.0.join(FINAL_X)).unwrap();
        fs::create_dir(dir.0.join(FINAL_X)).unwrap();
        assert!(
            store.commit(&snap3).is_err(),
            "remove_file on directory FINAL_X must fail after snapshot rename"
        );
        fs::remove_dir(dir.0.join(FINAL_X)).unwrap();
        assert!(
            store.commit_final_x(45_700).is_err(),
            "poisoned store must refuse subsequent commit_final_x until reopen"
        );
        assert!(
            store.commit(&snap3).is_err(),
            "poisoned store must refuse subsequent commit until reopen"
        );
        drop(store);
        let recovered = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert_eq!(recovered.load_existing().unwrap().unwrap(), snap3);
        drop(recovered);

        // 8. Valid-checksum sidecar bound to a snapshot with final_block_z == None fails closed.
        let no_z_dir = Directory::new();
        let mut no_z_store = CobaltV2DiskStore::create_new(&no_z_dir.0).unwrap();
        let no_z_snap = CobaltV2Snapshot {
            views: vec![vec![1, 2]],
            ..Default::default()
        };
        no_z_store.commit(&no_z_snap).unwrap();
        let no_z_bytes = fs::read(no_z_dir.0.join(SNAPSHOT)).unwrap();
        let no_z_cs: [u8; CHECKSUM] = no_z_bytes[no_z_bytes.len() - CHECKSUM..]
            .try_into()
            .unwrap();
        drop(no_z_store);
        fs::write(
            no_z_dir.0.join(FINAL_X),
            make_valid_sidecar(b"PFT-Cobalt-v2-X\x01", no_z_cs, 30_000),
        )
        .unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&no_z_dir.0)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );

        // 9. Orphaned sidecar without snapshot fails closed and blocks create_new.
        let orphan_dir = Directory::new();
        fs::create_dir_all(&orphan_dir.0).unwrap();
        fs::write(orphan_dir.0.join(FINAL_X), &sidecar_bytes_from_snap1).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open(&orphan_dir.0)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
        assert_eq!(
            CobaltV2DiskStore::create_new(&orphan_dir.0)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );

        // 10. Legacy v4 directory with sidecar + temp stays completely untouched on refusal.
        let v4_dir = Directory::new();
        fs::create_dir_all(&v4_dir.0).unwrap();
        let mut v4_data = MAGIC_V4.to_vec();
        v4_data.extend_from_slice(&[0u8; 16]);
        let v4_cs = Sha3_256::digest(&v4_data);
        v4_data.extend_from_slice(&v4_cs);
        fs::write(v4_dir.0.join(SNAPSHOT), &v4_data).unwrap();
        fs::write(v4_dir.0.join(FINAL_X), &sidecar_bytes_from_snap1).unwrap();
        fs::write(v4_dir.0.join(FINAL_X_TEMP), b"leave-me").unwrap();
        let err = CobaltV2DiskStore::open_existing(&v4_dir.0).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("v4"));
        assert!(!v4_dir.0.join(LOCK).exists());
        assert!(v4_dir.0.join(FINAL_X).exists());
        assert!(v4_dir.0.join(FINAL_X_TEMP).exists());
    }

    fn encode_snapshot_bytes(magic: &[u8], snap: &CobaltV2Snapshot) -> (Vec<u8>, [u8; CHECKSUM]) {
        let mut data = magic.to_vec();
        snap.encode_binary(&mut data).unwrap();
        let cs: [u8; CHECKSUM] = Sha3_256::digest(&data).into();
        data.extend_from_slice(&cs);
        (data, cs)
    }

    fn encode_sidecar_bytes(bound_checksum: [u8; CHECKSUM], final_x: u64) -> Vec<u8> {
        let mut rec = [0u8; FINAL_X_RECORD_BYTES];
        rec[..16].copy_from_slice(FINAL_X_MAGIC);
        rec[16..16 + CHECKSUM].copy_from_slice(&bound_checksum);
        rec[16 + CHECKSUM..16 + CHECKSUM + 8].copy_from_slice(&final_x.to_be_bytes());
        let cs = Sha3_256::digest(&rec[..FINAL_X_RECORD_BYTES - CHECKSUM]);
        rec[FINAL_X_RECORD_BYTES - CHECKSUM..].copy_from_slice(&cs);
        rec.to_vec()
    }

    #[test]
    fn v5_upgrade_writes_v6_refuses_sidecar_beside_v5_and_requires_full_commit_first() {
        let dir = Directory::new();
        fs::create_dir_all(&dir.0).unwrap();
        let snap_v5 = CobaltV2Snapshot {
            views: vec![vec![7, 8]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_000),
            ..Default::default()
        };
        let (v5_bytes, v5_cs) = encode_snapshot_bytes(MAGIC_V5, &snap_v5);
        fs::write(dir.0.join(SNAPSHOT), &v5_bytes).unwrap();

        // 1. A sidecar beside a v5 snapshot must be refused without deleting it.
        let sidecar_bytes = encode_sidecar_bytes(v5_cs, 30_250);
        fs::write(dir.0.join(FINAL_X), &sidecar_bytes).unwrap();
        for res in [
            CobaltV2DiskStore::open_existing(&dir.0),
            CobaltV2DiskStore::open(&dir.0),
        ] {
            assert_eq!(
                res.err().map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData)
            );
        }
        assert_eq!(fs::read(dir.0.join(FINAL_X)).unwrap(), sidecar_bytes);
        assert!(!dir.0.join(LOCK).exists());

        // 2. Without a sidecar, v5 opens for read, reports supports_final_x_sidecar == false,
        // and refuses commit_final_x until one full v6 commit upgrades the snapshot.
        fs::remove_file(dir.0.join(FINAL_X)).unwrap();
        let mut store = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert_eq!(store.load_existing().unwrap().as_ref(), Some(&snap_v5));
        assert!(!store.supports_final_x_sidecar());
        assert_eq!(
            store.commit_final_x(30_250).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!dir.0.join(FINAL_X).exists());

        // 3. One full commit rewrites the snapshot with v6 magic (\x06), enabling sidecars.
        let mut snap_v6 = snap_v5.clone();
        snap_v6.final_block_x = Some(30_250);
        store.commit(&snap_v6).unwrap();
        let on_disk = fs::read(dir.0.join(SNAPSHOT)).unwrap();
        assert!(on_disk.starts_with(MAGIC));
        assert!(store.supports_final_x_sidecar());

        let before = store.written_bytes();
        store.commit_final_x(30_500).unwrap();
        assert_eq!(store.written_bytes() - before, 88);
        drop(store);

        let reopened = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        let mut expected = snap_v6;
        expected.final_block_x = Some(30_500);
        assert_eq!(reopened.load_existing().unwrap().as_ref(), Some(&expected));
    }

    #[test]
    fn mismatched_sidecar_with_older_or_missing_snapshot_x_is_refused_and_preserved() {
        let dir = Directory::new();
        let mut store = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        let snap_a = CobaltV2Snapshot {
            views: vec![vec![1]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_000),
            ..Default::default()
        };
        store.commit(&snap_a).unwrap();
        store.commit_final_x(30_500).unwrap();
        let sidecar_bytes = fs::read(dir.0.join(FINAL_X)).unwrap();
        drop(store);

        // Case 1: another v6 snapshot whose final_block_x is smaller than the record (30_250 < 30_500).
        let snap_older = CobaltV2Snapshot {
            views: vec![vec![2]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_250),
            ..Default::default()
        };
        let (older_bytes, _) = encode_snapshot_bytes(MAGIC, &snap_older);
        fs::write(dir.0.join(SNAPSHOT), &older_bytes).unwrap();
        for res in [
            CobaltV2DiskStore::open_existing(&dir.0),
            CobaltV2DiskStore::open(&dir.0),
        ] {
            assert_eq!(
                res.err().map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData)
            );
        }
        assert_eq!(
            fs::read(dir.0.join(FINAL_X)).unwrap(),
            sidecar_bytes,
            "record must NOT be deleted when snapshot.final_block_x < record.final_block_x"
        );

        // Case 2: another v6 snapshot whose final_block_x is missing (None).
        let snap_missing_x = CobaltV2Snapshot {
            views: vec![vec![3]],
            final_block_z: Some(30_000),
            final_block_x: None,
            ..Default::default()
        };
        let (missing_x_bytes, _) = encode_snapshot_bytes(MAGIC, &snap_missing_x);
        fs::write(dir.0.join(SNAPSHOT), &missing_x_bytes).unwrap();
        for res in [
            CobaltV2DiskStore::open_existing(&dir.0),
            CobaltV2DiskStore::open(&dir.0),
        ] {
            assert_eq!(
                res.err().map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData)
            );
        }
        assert_eq!(
            fs::read(dir.0.join(FINAL_X)).unwrap(),
            sidecar_bytes,
            "record must NOT be deleted when snapshot.final_block_x is None"
        );

        // Case 3: another v6 snapshot whose final_block_x >= record.final_block_x (30_500 >= 30_500)
        // genuinely supersedes the stale sidecar and cleans it up.
        let snap_newer = CobaltV2Snapshot {
            views: vec![vec![4]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_500),
            ..Default::default()
        };
        let (newer_bytes, _) = encode_snapshot_bytes(MAGIC, &snap_newer);
        fs::write(dir.0.join(SNAPSHOT), &newer_bytes).unwrap();
        let reopened = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert_eq!(
            reopened.load_existing().unwrap().as_ref(),
            Some(&snap_newer)
        );
        assert!(!dir.0.join(FINAL_X).exists());
    }

    #[test]
    fn final_x_sidecar_rejects_dangling_symlink_live_symlink_and_oversized_file() {
        let dir = Directory::new();
        let mut store = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        let snap = CobaltV2Snapshot {
            views: vec![vec![5]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_000),
            ..Default::default()
        };
        store.commit(&snap).unwrap();
        store.commit_final_x(30_500).unwrap();
        let valid_sidecar = fs::read(dir.0.join(FINAL_X)).unwrap();
        drop(store);

        // Oversized regular file (valid 88-byte prefix + 1 MiB padding) must fail closed
        // via bounded read (<= 89 bytes).
        let mut big = valid_sidecar.clone();
        big.resize(1024 * 1024, 0xaa);
        fs::write(dir.0.join(FINAL_X), &big).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // Dangling symlink must fail closed (never treated as absent record).
            fs::remove_file(dir.0.join(FINAL_X)).unwrap();
            symlink(dir.0.join("does-not-exist"), dir.0.join(FINAL_X)).unwrap();
            assert_eq!(
                CobaltV2DiskStore::open_existing(&dir.0)
                    .err()
                    .map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData),
                "dangling symlink at cobalt-v2.final-x must fail closed"
            );

            // Live symlink pointing to a valid 88-byte sidecar must also fail closed.
            let target_dir = Directory::new();
            fs::create_dir_all(&target_dir.0).unwrap();
            let real_target = target_dir.0.join("real-sidecar");
            fs::write(&real_target, &valid_sidecar).unwrap();
            fs::remove_file(dir.0.join(FINAL_X)).unwrap();
            symlink(&real_target, dir.0.join(FINAL_X)).unwrap();
            assert_eq!(
                CobaltV2DiskStore::open_existing(&dir.0)
                    .err()
                    .map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData),
                "live symlink at cobalt-v2.final-x must fail closed"
            );
        }
    }

    #[test]
    fn commit_refuses_final_block_x_regression_and_rename_error_poisons_store() {
        let dir = Directory::new();
        let mut store = CobaltV2DiskStore::create_new(&dir.0).unwrap();
        let snap = CobaltV2Snapshot {
            views: vec![vec![9]],
            final_block_z: Some(30_000),
            final_block_x: Some(30_000),
            ..Default::default()
        };
        store.commit(&snap).unwrap();
        store.commit_final_x(30_500).unwrap();

        // 1. commit refuses a snapshot with older or missing final_block_x.
        let mut regressed = snap.clone();
        regressed.final_block_x = Some(30_400);
        assert_eq!(
            store.commit(&regressed).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let mut cleared = snap.clone();
        cleared.final_block_x = None;
        assert_eq!(
            store.commit(&cleared).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        // Store is still healthy after pre-rename validation refusal.
        let mut valid_next = snap.clone();
        valid_next.final_block_x = Some(30_500);
        store.commit(&valid_next).unwrap();

        // 2. Rename failure itself (target is a directory) poisons the store because
        // `poisoned` is set BEFORE `fs::rename`.
        fs::create_dir(dir.0.join(FINAL_X)).unwrap();
        assert!(store.commit_final_x(30_600).is_err());
        fs::remove_dir(dir.0.join(FINAL_X)).unwrap();
        let err = store.commit_final_x(30_600).unwrap_err();
        assert!(
            err.to_string().contains("reopen required"),
            "rename failure must poison the store until reopen: {err}"
        );
        assert!(store.commit(&valid_next).is_err());
    }
}
