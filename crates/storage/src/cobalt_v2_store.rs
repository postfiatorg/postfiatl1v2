//! COB-5 (2). The node encodes protocol objects and only dispatches a batch
//! after a successful commit. A failed commit (including directory sync) must
//! stop dispatch until the node reloads. No consensus dependency is required.

use sha3::{Digest, Sha3_256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const SNAPSHOT: &str = "cobalt-v2.snapshot";
const MANIFEST: &str = "cobalt-v2.manifest";
const TAIL_0: &str = "cobalt-v2.tail.0";
const TAIL_1: &str = "cobalt-v2.tail.1";
const TEMP: &str = "cobalt-v2.snapshot.tmp";
const LOCK: &str = "cobalt-v2.lock";
const MAGIC: &[u8] = b"PFT-Cobalt-v2\x04";
const MAGIC_MANIFEST: &[u8] = b"PFT-Cobalt-v2\x05";
const MANIFEST_MAGIC: &[u8] = b"PFT-Cobalt-v2-head\x01";
const TAIL_MAGIC: &[u8] = b"PFT-Cobalt-v2-tail\x01";
const CHECKSUM: usize = 32;

fn tail_name(slot: u8) -> &'static str {
    match slot {
        0 => TAIL_0,
        _ => TAIL_1,
    }
}

/// Small atomic head pointer binding `cobalt-v2.snapshot` to the exact active
/// ping-pong tail file (`cobalt-v2.tail.0` or `cobalt-v2.tail.1`), so deleting
/// or rolling back a tail file is rejected as `InvalidData`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CobaltV2Manifest {
    base_checksum: [u8; 32],
    tail: Option<(u8, [u8; 32])>,
}

impl CobaltV2Manifest {
    fn encode_signed(&self) -> (Vec<u8>, [u8; 32]) {
        let mut data = Vec::with_capacity(MANIFEST_MAGIC.len() + 32 + 1 + 33);
        data.extend_from_slice(MANIFEST_MAGIC);
        data.extend_from_slice(&self.base_checksum);
        match self.tail {
            None => data.push(0),
            Some((slot, csum)) => {
                data.push(1);
                data.push(slot);
                data.extend_from_slice(&csum);
            }
        }
        let checksum: [u8; 32] = Sha3_256::digest(&data).into();
        (data, checksum)
    }

    fn decode_signed(bytes: &[u8]) -> io::Result<(Self, [u8; 32])> {
        let (data, checksum_slice) = bytes.split_at(
            bytes
                .len()
                .checked_sub(CHECKSUM)
                .ok_or_else(invalid_snapshot)?,
        );
        let checksum: [u8; 32] = Sha3_256::digest(data).into();
        if checksum[..] != *checksum_slice {
            return Err(invalid_snapshot());
        }
        let mut input = data
            .strip_prefix(MANIFEST_MAGIC)
            .ok_or_else(invalid_snapshot)?;
        let base_checksum: [u8; 32] = read_bytes(&mut input, 32)?
            .try_into()
            .map_err(|_| invalid_snapshot())?;
        let tail = match read_bytes(&mut input, 1)?[0] {
            0 => None,
            1 => {
                let slot = read_bytes(&mut input, 1)?[0];
                if slot > 1 {
                    return Err(invalid_snapshot());
                }
                let tail_checksum: [u8; 32] = read_bytes(&mut input, 32)?
                    .try_into()
                    .map_err(|_| invalid_snapshot())?;
                Some((slot, tail_checksum))
            }
            _ => return Err(invalid_snapshot()),
        };
        if !input.is_empty() {
            return Err(invalid_snapshot());
        }
        Ok((
            Self {
                base_checksum,
                tail,
            },
            checksum,
        ))
    }
}

/// Small O(1) overlay delta committed atomically to `cobalt-v2.tail` without
/// rewriting the base `cobalt-v2.snapshot` (which holds finished-slot proofs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CobaltV2Delta<'a> {
    /// Strictly ascending live frame indices (into current `frames`) to remove
    /// before appending `append_frames`.
    pub remove_live_indices: &'a [usize],
    /// New frames appended at the end of `frames`.
    pub append_frames: &'a [Vec<u8>],
    pub used_through: u64,
    pub final_block_z: Option<u64>,
    pub pruned_checks_through: Option<u64>,
    pub last_pruned_check: Option<u64>,
}

/// Cumulative overlay applied on top of a specific `cobalt-v2.snapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CobaltV2Tail {
    base_checksum: [u8; 32],
    /// Strictly ascending original indices in base `snapshot.frames` that were dropped.
    removed_base_frames: Vec<u32>,
    /// Frames appended after base `snapshot.frames` (excluding any subsequently dropped).
    appended_frames: Vec<Vec<u8>>,
    used_through: u64,
    final_block_z: Option<u64>,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
}

impl CobaltV2Tail {
    fn encode_binary(&self, out: &mut Vec<u8>) -> io::Result<()> {
        out.extend_from_slice(&self.base_checksum);
        if !self.removed_base_frames.is_sorted_by(|a, b| a < b) {
            return Err(invalid_snapshot());
        }
        put_u32(out, self.removed_base_frames.len())?;
        for &idx in &self.removed_base_frames {
            out.extend_from_slice(&idx.to_be_bytes());
        }
        put_blobs(out, &self.appended_frames)?;
        out.extend_from_slice(&self.used_through.to_be_bytes());
        put_opt_u64(out, self.final_block_z);
        put_opt_u64(out, self.pruned_checks_through);
        put_opt_u64(out, self.last_pruned_check);
        Ok(())
    }

    fn decode_binary(mut input: &[u8]) -> io::Result<Self> {
        let base_checksum: [u8; 32] = read_bytes(&mut input, 32)?
            .try_into()
            .map_err(|_| invalid_snapshot())?;
        let removed_count = read_u32(&mut input)?;
        if removed_count > input.len() / 4 {
            return Err(invalid_snapshot());
        }
        let mut removed_base_frames = Vec::with_capacity(removed_count);
        for _ in 0..removed_count {
            let idx = u32::try_from(read_u32(&mut input)?).map_err(|_| invalid_snapshot())?;
            if removed_base_frames.last().is_some_and(|&last| idx <= last) {
                return Err(invalid_snapshot());
            }
            removed_base_frames.push(idx);
        }
        let appended_frames = read_blobs(&mut input)?;
        let used_through = read_u64(&mut input)?;
        let final_block_z = read_opt_u64(&mut input)?;
        let pruned_checks_through = read_opt_u64(&mut input)?;
        let last_pruned_check = read_opt_u64(&mut input)?;
        if !input.is_empty() {
            return Err(invalid_snapshot());
        }
        Ok(Self {
            base_checksum,
            removed_base_frames,
            appended_frames,
            used_through,
            final_block_z,
            pruned_checks_through,
            last_pruned_check,
        })
    }

    fn apply_to(&self, base: &mut CobaltV2Snapshot) -> io::Result<()> {
        if let Some(&last) = self.removed_base_frames.last() {
            if last as usize >= base.frames.len() {
                return Err(invalid_snapshot());
            }
            let mut drop_pos = 0;
            let mut write = 0;
            for read in 0..base.frames.len() {
                if drop_pos < self.removed_base_frames.len()
                    && read == self.removed_base_frames[drop_pos] as usize
                {
                    drop_pos += 1;
                } else {
                    if write != read {
                        base.frames.swap(write, read);
                    }
                    write += 1;
                }
            }
            base.frames.truncate(write);
        }
        base.frames.extend(self.appended_frames.iter().cloned());
        base.used_through = self.used_through;
        base.final_block_z = self.final_block_z;
        base.pruned_checks_through = self.pruned_checks_through;
        base.last_pruned_check = self.last_pruned_check;
        Ok(())
    }
}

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
        put_opt_u64(out, self.final_block_z);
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
            listed_amendments,
            pruned_slots,
            pruned_checks_through,
            last_pruned_check,
        })
    }
}

struct LoadedStore {
    snapshot: CobaltV2Snapshot,
    base_checksum: [u8; 32],
    base_frame_count: usize,
    base_requires_manifest: bool,
    manifest_checksum: Option<[u8; 32]>,
    active_tail: Option<(u8, CobaltV2Tail, [u8; 32])>,
    stale_superseded_manifest: bool,
}

/// A single writer owns both the snapshot and the temporary name. An OS
/// lock is released even if the process exits before the rename.
pub struct CobaltV2DiskStore {
    root: PathBuf,
    lock: File,
    fresh: bool,
    poisoned: bool,
    base_checksum: Option<[u8; 32]>,
    base_frame_count: usize,
    base_requires_manifest: bool,
    manifest_checksum: Option<[u8; 32]>,
    active_tail: Option<(u8, CobaltV2Tail, [u8; 32])>,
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
            for name in [SNAPSHOT, TAIL_0, TAIL_1, LOCK] {
                match fs::symlink_metadata(root.join(name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                    Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
                }
            }
            // An initial `commit()` writes a tail-less `MANIFEST` right before
            // publishing `SNAPSHOT`. If it crashed before `SNAPSHOT` reached disk,
            // no identity was claimed (`SNAPSHOT` and `LOCK` are both absent), so
            // clean up the uncommitted tail-less manifest and allow retry.
            match fs::symlink_metadata(root.join(MANIFEST)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
                Ok(meta) if meta.is_file() => {
                    let bytes = fs::read(root.join(MANIFEST))?;
                    match CobaltV2Manifest::decode_signed(&bytes) {
                        Ok((manifest, _)) if manifest.tail.is_none() => {
                            fs::remove_file(root.join(MANIFEST))?;
                            File::open(&root)?.sync_all()?;
                        }
                        _ => return Err(io::ErrorKind::AlreadyExists.into()),
                    }
                }
                Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            }
            directory
        } else {
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(root.join(LOCK))?;
            lock.try_lock()?;
            lock
        };
        let mut store = Self {
            root,
            lock,
            fresh,
            poisoned: false,
            base_checksum: None,
            base_frame_count: 0,
            base_requires_manifest: false,
            manifest_checksum: None,
            active_tail: None,
            written_bytes: 0,
        };
        // Never promote a temporary file, even one with a valid checksum.
        match fs::remove_file(store.root.join(TEMP)) {
            Ok(()) => File::open(&store.root)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        if !fresh {
            // If a non-fresh `open()` crashed after writing the initial tail-less
            // `MANIFEST` and before publishing `SNAPSHOT`, clean up that lone
            // uncommitted manifest (`open_existing()` already rejected missing `SNAPSHOT`).
            if !store.root.join(SNAPSHOT).try_exists()?
                && !store.root.join(TAIL_0).try_exists()?
                && !store.root.join(TAIL_1).try_exists()?
            {
                if let Ok(meta) = fs::symlink_metadata(store.root.join(MANIFEST)) {
                    if meta.is_file() {
                        let bytes = fs::read(store.root.join(MANIFEST))?;
                        if matches!(
                            CobaltV2Manifest::decode_signed(&bytes),
                            Ok((manifest, _)) if manifest.tail.is_none()
                        ) {
                            fs::remove_file(store.root.join(MANIFEST))?;
                            File::open(&store.root)?.sync_all()?;
                        }
                    }
                }
            }
            if let Some(loaded) = store.load_with_meta()? {
                let mut manifest_checksum = loaded.manifest_checksum;
                if loaded.stale_superseded_manifest {
                    let manifest = CobaltV2Manifest {
                        base_checksum: loaded.base_checksum,
                        tail: None,
                    };
                    let (m_data, m_csum) = manifest.encode_signed();
                    store.replace_file(MANIFEST, |file| {
                        file.write_all(&m_data)?;
                        file.write_all(&m_csum)
                    })?;
                    manifest_checksum = Some(m_csum);
                }
                let mut removed_any = false;
                for slot in [0u8, 1u8] {
                    if loaded
                        .active_tail
                        .as_ref()
                        .is_some_and(|(s, _, _)| *s == slot)
                    {
                        continue;
                    }
                    match fs::remove_file(store.root.join(tail_name(slot))) {
                        Ok(()) => removed_any = true,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                    }
                }
                if removed_any {
                    File::open(&store.root)?.sync_all()?;
                }
                store.base_checksum = Some(loaded.base_checksum);
                store.base_frame_count = loaded.base_frame_count;
                store.base_requires_manifest = loaded.base_requires_manifest;
                store.manifest_checksum = manifest_checksum;
                store.active_tail = loaded.active_tail;
            }
        }
        Ok(store)
    }

    /// Cumulative bytes durably written by this store handle across snapshot
    /// and tail commits.
    pub fn written_bytes(&self) -> u64 {
        self.written_bytes
    }

    /// Whether this store has a manifest-backed v5 base snapshot ready for delta commits.
    /// Legacy v4 stores (even if an interrupted upgrade left a tail-less manifest) must
    /// publish a v5 base snapshot via a full `commit()` before delta commits are allowed.
    pub fn can_commit_delta(&self) -> bool {
        !self.fresh
            && !self.poisoned
            && self.base_requires_manifest
            && self.base_checksum.is_some()
            && self.manifest_checksum.is_some()
    }

    /// Number of frame entries currently tracked in the active tail overlay.
    pub fn active_tail_len(&self) -> usize {
        self.active_tail.as_ref().map_or(0, |(_, t, _)| {
            t.appended_frames.len() + t.removed_base_frames.len()
        })
    }

    pub fn load(&self) -> io::Result<CobaltV2Snapshot> {
        Ok(self.load_existing()?.unwrap_or_default())
    }

    /// Callers resuming an existing validator must refuse a missing file.
    pub fn load_existing(&self) -> io::Result<Option<CobaltV2Snapshot>> {
        Ok(self.load_with_meta()?.map(|loaded| loaded.snapshot))
    }

    fn load_with_meta(&self) -> io::Result<Option<LoadedStore>> {
        let bytes = match fs::read(self.root.join(SNAPSHOT)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                for name in [MANIFEST, TAIL_0, TAIL_1] {
                    if self.root.join(name).try_exists()? {
                        return Err(invalid_snapshot());
                    }
                }
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let (data, checksum_slice) = bytes.split_at(
            bytes
                .len()
                .checked_sub(CHECKSUM)
                .ok_or_else(invalid_snapshot)?,
        );
        let base_checksum: [u8; 32] = Sha3_256::digest(data).into();
        if base_checksum[..] != *checksum_slice {
            return Err(invalid_snapshot());
        }
        let (requires_manifest, superseded_manifest, payload) =
            if let Some(rest) = data.strip_prefix(MAGIC) {
                (false, None, rest)
            } else if let Some(rest) = data.strip_prefix(MAGIC_MANIFEST) {
                let (&flag, tail_rest) = rest.split_first().ok_or_else(invalid_snapshot)?;
                match flag {
                    0 => (true, None, tail_rest),
                    1 => {
                        if tail_rest.len() < CHECKSUM {
                            return Err(invalid_snapshot());
                        }
                        let (prev_manifest, body) = tail_rest.split_at(CHECKSUM);
                        let prev_manifest: [u8; 32] =
                            prev_manifest.try_into().map_err(|_| invalid_snapshot())?;
                        (true, Some(prev_manifest), body)
                    }
                    _ => return Err(invalid_snapshot()),
                }
            } else {
                return Err(invalid_snapshot());
            };
        let mut snapshot = CobaltV2Snapshot::decode_binary(payload)?;
        let base_frame_count = snapshot.frames.len();
        let manifest_bytes = match fs::read(self.root.join(MANIFEST)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if requires_manifest
                    || self.root.join(TAIL_0).try_exists()?
                    || self.root.join(TAIL_1).try_exists()?
                {
                    return Err(invalid_snapshot());
                }
                return Ok(Some(LoadedStore {
                    snapshot,
                    base_checksum,
                    base_frame_count,
                    base_requires_manifest: requires_manifest,
                    manifest_checksum: None,
                    active_tail: None,
                    stale_superseded_manifest: false,
                }));
            }
            Err(e) => return Err(e),
        };
        let (manifest, manifest_checksum) = CobaltV2Manifest::decode_signed(&manifest_bytes)?;
        if superseded_manifest == Some(manifest_checksum) {
            return Ok(Some(LoadedStore {
                snapshot,
                base_checksum,
                base_frame_count,
                base_requires_manifest: requires_manifest,
                manifest_checksum: Some(manifest_checksum),
                active_tail: None,
                stale_superseded_manifest: true,
            }));
        }
        if manifest.base_checksum != base_checksum {
            return Err(invalid_snapshot());
        }
        let Some((slot, expected_tail_checksum)) = manifest.tail else {
            return Ok(Some(LoadedStore {
                snapshot,
                base_checksum,
                base_frame_count,
                base_requires_manifest: requires_manifest,
                manifest_checksum: Some(manifest_checksum),
                active_tail: None,
                stale_superseded_manifest: false,
            }));
        };
        let tail_bytes = match fs::read(self.root.join(tail_name(slot))) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(invalid_snapshot()),
            Err(e) => return Err(e),
        };
        let (tail_data, tail_checksum_slice) = tail_bytes.split_at(
            tail_bytes
                .len()
                .checked_sub(CHECKSUM)
                .ok_or_else(invalid_snapshot)?,
        );
        let tail_checksum: [u8; 32] = Sha3_256::digest(tail_data).into();
        if tail_checksum[..] != *tail_checksum_slice || tail_checksum != expected_tail_checksum {
            return Err(invalid_snapshot());
        }
        let tail_payload = tail_data
            .strip_prefix(TAIL_MAGIC)
            .ok_or_else(invalid_snapshot)?;
        let tail = CobaltV2Tail::decode_binary(tail_payload)?;
        if tail.base_checksum != base_checksum {
            return Err(invalid_snapshot());
        }
        tail.apply_to(&mut snapshot)?;
        Ok(Some(LoadedStore {
            snapshot,
            base_checksum,
            base_frame_count,
            base_requires_manifest: requires_manifest,
            manifest_checksum: Some(manifest_checksum),
            active_tail: Some((slot, tail, tail_checksum)),
            stale_superseded_manifest: false,
        }))
    }

    /// Replace every field in one transaction. This is also the compaction
    /// operation after the engine drops obsolete mail under COB-19 (4).
    pub fn commit(&mut self, snapshot: &CobaltV2Snapshot) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::other(
                "Cobalt v2 store requires reload after ambiguous write",
            ));
        }
        let mut total_written = 0u64;
        // Upgrading an existing legacy v4 store (base snapshot present, no manifest yet):
        // establish a tail-less manifest for the old base first so the superseding v5
        // snapshot can cryptographically bind to it across every crash point.
        if self.manifest_checksum.is_none() {
            if let Some(old_base) = self.base_checksum {
                let init_manifest = CobaltV2Manifest {
                    base_checksum: old_base,
                    tail: None,
                };
                let (im_data, im_csum) = init_manifest.encode_signed();
                if let Err((e, renamed)) = self.replace_file_checked(MANIFEST, |file| {
                    file.write_all(&im_data)?;
                    file.write_all(&im_csum)
                }) {
                    if renamed {
                        self.poisoned = true;
                    }
                    return Err(e);
                }
                self.manifest_checksum = Some(im_csum);
                total_written =
                    total_written.saturating_add((im_data.len() + im_csum.len()) as u64);
            }
        }
        let prev_manifest = self.manifest_checksum;
        let mut data = Vec::with_capacity(MAGIC_MANIFEST.len() + 1 + CHECKSUM);
        data.extend_from_slice(MAGIC_MANIFEST);
        if let Some(prev_csum) = prev_manifest {
            data.push(1);
            data.extend_from_slice(&prev_csum);
        } else {
            data.push(0);
        }
        snapshot.encode_binary(&mut data)?;
        let checksum: [u8; 32] = Sha3_256::digest(&data).into();
        let manifest = CobaltV2Manifest {
            base_checksum: checksum,
            tail: None,
        };
        let (m_data, m_csum) = manifest.encode_signed();
        if prev_manifest.is_none() {
            // Very first commit on an empty/fresh store: write MANIFEST before SNAPSHOT
            // so the instant SNAPSHOT(\x05) appears on disk, its required MANIFEST is
            // already durable. If `TEMP` already exists, this fails before creating either;
            // if writing SNAPSHOT fails before rename, remove the uncommitted MANIFEST.
            if let Err((e, renamed)) = self.replace_file_checked(MANIFEST, |file| {
                file.write_all(&m_data)?;
                file.write_all(&m_csum)
            }) {
                if renamed {
                    self.poisoned = true;
                }
                return Err(e);
            }
            if let Err((e, renamed)) = self.replace_file_checked(SNAPSHOT, |file| {
                file.write_all(&data)?;
                file.write_all(&checksum)
            }) {
                if renamed {
                    self.poisoned = true;
                } else if matches!(self.root.join(SNAPSHOT).try_exists(), Ok(false)) {
                    if fs::remove_file(self.root.join(MANIFEST)).is_err()
                        || File::open(&self.root)
                            .and_then(|dir| dir.sync_all())
                            .is_err()
                    {
                        self.poisoned = true;
                    }
                } else {
                    self.poisoned = true;
                }
                return Err(e);
            }
        } else {
            if let Err((e, renamed)) = self.replace_file_checked(SNAPSHOT, |file| {
                file.write_all(&data)?;
                file.write_all(&checksum)
            }) {
                if renamed {
                    self.poisoned = true;
                }
                return Err(e);
            }
            // SNAPSHOT is now durable on disk; any failure updating MANIFEST leaves
            // disk ahead of in-memory state, so require reload before further writes.
            if let Err((e, _)) = self.replace_file_checked(MANIFEST, |file| {
                file.write_all(&m_data)?;
                file.write_all(&m_csum)
            }) {
                self.poisoned = true;
                return Err(e);
            }
        }
        total_written = total_written
            .saturating_add((data.len() + checksum.len() + m_data.len() + m_csum.len()) as u64);
        // Update in-memory metadata immediately once SNAPSHOT + MANIFEST are durable,
        // before best-effort tail cleanup or fresh lock promotion.
        self.base_checksum = Some(checksum);
        self.base_frame_count = snapshot.frames.len();
        self.base_requires_manifest = true;
        self.manifest_checksum = Some(m_csum);
        self.active_tail = None;
        self.written_bytes = self.written_bytes.saturating_add(total_written);
        if prev_manifest.is_some() {
            let mut removed_any = false;
            for name in [TAIL_0, TAIL_1] {
                match fs::remove_file(self.root.join(name)) {
                    Ok(()) => removed_any = true,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => {
                        self.poisoned = true;
                        return Err(e);
                    }
                }
            }
            if removed_any {
                if let Err(e) = File::open(&self.root).and_then(|dir| dir.sync_all()) {
                    self.poisoned = true;
                    return Err(e);
                }
            }
        }
        if self.fresh {
            // The snapshot alone is already a claim and can be reopened.
            // Keep the directory locked until the permanent lock takes over.
            let lock = match File::create_new(self.root.join(LOCK)) {
                Ok(lock) => lock,
                Err(e) => {
                    self.poisoned = true;
                    return Err(e);
                }
            };
            if let Err(e) = lock
                .try_lock()
                .map_err(io::Error::from)
                .and_then(|()| self.lock.sync_all())
            {
                self.poisoned = true;
                return Err(e);
            }
            self.lock = lock;
            self.fresh = false;
        }
        Ok(())
    }

    /// Atomically commit a small O(1) tail overlay on top of the current base
    /// snapshot without rewriting finished-slot proofs in `cobalt-v2.snapshot`.
    pub fn commit_delta(&mut self, delta: &CobaltV2Delta<'_>) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::other(
                "Cobalt v2 store requires reload after ambiguous write",
            ));
        }
        if self.fresh {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot commit Cobalt v2 delta before initial snapshot",
            ));
        }
        let base_checksum = self.base_checksum.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot commit Cobalt v2 delta without base snapshot",
            )
        })?;
        if !self.base_requires_manifest || self.manifest_checksum.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "legacy v4 Cobalt v2 store must upgrade via full commit before delta commits",
            ));
        }
        let next_slot = match self.active_tail {
            Some((0, _, _)) => 1,
            _ => 0,
        };
        let mut next_tail = self
            .active_tail
            .as_ref()
            .map(|(_, t, _)| t.clone())
            .unwrap_or_else(|| CobaltV2Tail {
                base_checksum,
                ..Default::default()
            });
        let base_live_len = self
            .base_frame_count
            .checked_sub(next_tail.removed_base_frames.len())
            .ok_or_else(invalid_snapshot)?;
        let total_live_len = base_live_len + next_tail.appended_frames.len();
        if !delta.remove_live_indices.is_sorted_by(|a, b| a < b) {
            return Err(invalid_snapshot());
        }
        let mut new_base_removals = Vec::new();
        let mut app_removals = Vec::new();
        for &live_idx in delta.remove_live_indices {
            if live_idx >= total_live_len {
                return Err(invalid_snapshot());
            }
            if live_idx < base_live_len {
                let mut orig = u32::try_from(live_idx).map_err(|_| invalid_snapshot())?;
                for &removed in &next_tail.removed_base_frames {
                    if removed <= orig {
                        orig = orig.checked_add(1).ok_or_else(invalid_snapshot)?;
                    } else {
                        break;
                    }
                }
                new_base_removals.push(orig);
            } else {
                app_removals.push(live_idx - base_live_len);
            }
        }
        if !new_base_removals.is_empty() {
            next_tail.removed_base_frames.extend(new_base_removals);
            next_tail.removed_base_frames.sort_unstable();
            if !next_tail.removed_base_frames.is_sorted_by(|a, b| a < b) {
                return Err(invalid_snapshot());
            }
        }
        if !app_removals.is_empty() {
            let mut drop_pos = 0;
            let mut write = 0;
            for read in 0..next_tail.appended_frames.len() {
                if drop_pos < app_removals.len() && read == app_removals[drop_pos] {
                    drop_pos += 1;
                } else {
                    if write != read {
                        next_tail.appended_frames.swap(write, read);
                    }
                    write += 1;
                }
            }
            next_tail.appended_frames.truncate(write);
        }
        next_tail
            .appended_frames
            .extend(delta.append_frames.iter().cloned());
        next_tail.used_through = delta.used_through;
        next_tail.final_block_z = delta.final_block_z;
        next_tail.pruned_checks_through = delta.pruned_checks_through;
        next_tail.last_pruned_check = delta.last_pruned_check;

        let mut data = TAIL_MAGIC.to_vec();
        next_tail.encode_binary(&mut data)?;
        let tail_checksum: [u8; 32] = Sha3_256::digest(&data).into();
        if let Err((e, renamed)) = self.replace_file_checked(tail_name(next_slot), |file| {
            file.write_all(&data)?;
            file.write_all(&tail_checksum)
        }) {
            if renamed {
                self.poisoned = true;
            }
            return Err(e);
        }
        let manifest = CobaltV2Manifest {
            base_checksum,
            tail: Some((next_slot, tail_checksum)),
        };
        let (m_data, m_csum) = manifest.encode_signed();
        if let Err((e, renamed)) = self.replace_file_checked(MANIFEST, |file| {
            file.write_all(&m_data)?;
            file.write_all(&m_csum)
        }) {
            if renamed {
                self.poisoned = true;
            }
            return Err(e);
        }
        // Commit point succeeded: update in-memory active tail and manifest BEFORE
        // best-effort deletion of the previous inactive tail slot, so a cleanup error
        // can never cause a subsequent delta to overwrite the live tail slot.
        let old_slot = self.active_tail.as_ref().map(|(s, _, _)| *s);
        self.active_tail = Some((next_slot, next_tail, tail_checksum));
        self.manifest_checksum = Some(m_csum);
        self.written_bytes = self.written_bytes.saturating_add(
            (data.len() + tail_checksum.len() + m_data.len() + m_csum.len()) as u64,
        );
        if let Some(old_slot) = old_slot {
            match fs::remove_file(self.root.join(tail_name(old_slot))) {
                Ok(()) => {
                    if let Err(e) = File::open(&self.root).and_then(|dir| dir.sync_all()) {
                        self.poisoned = true;
                        return Err(e);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    self.poisoned = true;
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn replace(&self, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
        self.replace_file(SNAPSHOT, write)
    }

    fn replace_file(
        &self,
        target: &str,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<()> {
        self.replace_file_checked(target, write).map_err(|(e, _)| e)
    }

    fn replace_file_checked(
        &self,
        target: &str,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> Result<(), (io::Error, bool)> {
        let temp = self.root.join(TEMP);
        let result = (|| {
            let mut file = File::create_new(&temp)?;
            write(&mut file)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.root.join(target))
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&temp);
            return Err((e, false));
        }
        File::open(&self.root)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| (e, true))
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
    fn delta_tail_commits_are_constant_size_and_crash_safe() {
        // 1. Written bytes per delta commit do not grow with base snapshot size.
        let mut delta_sizes = Vec::new();
        for base_frames in [0usize, 50, 100] {
            let dir = Directory::new();
            let mut store = dir.open();
            let base = CobaltV2Snapshot {
                frames: (0..base_frames).map(|i| vec![i as u8; 4096]).collect(),
                used_through: 1,
                final_block_z: Some(15_000),
                ..Default::default()
            };
            store.commit(&base).unwrap();
            // Append 2 frames, then drop those 2 frames and advance Z.
            let c1 = vec![0xaa; 256];
            let c2 = vec![0xbb; 256];
            store
                .commit_delta(&CobaltV2Delta {
                    remove_live_indices: &[],
                    append_frames: &[c1.clone(), c2.clone()],
                    used_through: 1,
                    final_block_z: Some(15_000),
                    pruned_checks_through: Some(15_000),
                    last_pruned_check: None,
                })
                .unwrap();
            let before = store.written_bytes();
            store
                .commit_delta(&CobaltV2Delta {
                    remove_live_indices: &[base_frames, base_frames + 1],
                    append_frames: &[],
                    used_through: 1,
                    final_block_z: Some(30_000),
                    pruned_checks_through: Some(30_000),
                    last_pruned_check: Some(30_000),
                })
                .unwrap();
            delta_sizes.push(store.written_bytes() - before);
            let mut expected = base.clone();
            expected.final_block_z = Some(30_000);
            expected.pruned_checks_through = Some(30_000);
            expected.last_pruned_check = Some(30_000);
            assert_eq!(store.load().unwrap(), expected);
            drop(store);
            assert_eq!(dir.open().load().unwrap(), expected);
        }
        assert_eq!(delta_sizes[0], delta_sizes[1]);
        assert_eq!(delta_sizes[1], delta_sizes[2]);

        // 2. Dropping interleaved base and appended frames preserves exact order.
        let dir = Directory::new();
        let mut store = dir.open();
        let base = CobaltV2Snapshot {
            frames: vec![vec![0], vec![1], vec![2], vec![3]],
            used_through: 1,
            ..Default::default()
        };
        store.commit(&base).unwrap();
        store
            .commit_delta(&CobaltV2Delta {
                remove_live_indices: &[1],
                append_frames: &[vec![4], vec![5]],
                used_through: 2,
                final_block_z: Some(15_000),
                pruned_checks_through: None,
                last_pruned_check: None,
            })
            .unwrap();
        // Live is [0, 2, 3, 4, 5]. Drop live 1 (= base 2) and live 3 (= appended 4), append 6.
        store
            .commit_delta(&CobaltV2Delta {
                remove_live_indices: &[1, 3],
                append_frames: &[vec![6]],
                used_through: 3,
                final_block_z: Some(30_000),
                pruned_checks_through: Some(30_000),
                last_pruned_check: Some(15_000),
            })
            .unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.frames, vec![vec![0], vec![3], vec![5], vec![6]]);
        assert_eq!(loaded.used_through, 3);
        assert_eq!(loaded.final_block_z, Some(30_000));
        assert_eq!(loaded.pruned_checks_through, Some(30_000));
        assert_eq!(loaded.last_pruned_check, Some(15_000));

        // 3. Simulated crash between rename(SNAPSHOT) and rename(MANIFEST):
        // save manifest + active tail bytes, run full commit (which supersedes manifest),
        // restore old manifest + old tail, and verify open_existing recovers `compacted`,
        // repairs MANIFEST, and cleans up old tail files.
        let old_manifest = fs::read(dir.0.join(MANIFEST)).unwrap();
        let active_slot = if dir.0.join(TAIL_1).exists() {
            TAIL_1
        } else {
            TAIL_0
        };
        let old_tail = fs::read(dir.0.join(active_slot)).unwrap();
        let mut compacted = loaded.clone();
        compacted.frames.push(vec![7]);
        store.commit(&compacted).unwrap();
        assert!(!dir.0.join(TAIL_0).exists());
        assert!(!dir.0.join(TAIL_1).exists());
        drop(store);
        fs::write(dir.0.join(MANIFEST), &old_manifest).unwrap();
        fs::write(dir.0.join(active_slot), &old_tail).unwrap();
        let reopened = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert!(!dir.0.join(TAIL_0).exists());
        assert!(!dir.0.join(TAIL_1).exists());
        assert_eq!(reopened.load().unwrap(), compacted);
        drop(reopened);

        // 4. Deleting active tail, rolling it back to an earlier valid tail, deleting manifest
        // while a tail exists, corrupting tail, or mismatching base are ALL rejected as InvalidData.
        let mut store = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        store
            .commit_delta(&CobaltV2Delta {
                remove_live_indices: &[],
                append_frames: &[vec![8]],
                used_through: 4,
                final_block_z: Some(45_000),
                pruned_checks_through: Some(45_000),
                last_pruned_check: Some(30_000),
            })
            .unwrap();
        let tail_t1_bytes = fs::read(dir.0.join(TAIL_0)).unwrap();
        store
            .commit_delta(&CobaltV2Delta {
                remove_live_indices: &[],
                append_frames: &[vec![9]],
                used_through: 5,
                final_block_z: Some(60_000),
                pruned_checks_through: Some(60_000),
                last_pruned_check: Some(45_000),
            })
            .unwrap();
        drop(store);
        let good_manifest = fs::read(dir.0.join(MANIFEST)).unwrap();
        let good_tail = fs::read(dir.0.join(TAIL_1)).unwrap();

        // 4a. Deleting the active tail file MUST NOT silently roll back to base snapshot.
        fs::remove_file(dir.0.join(TAIL_1)).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4b. Rolling back active tail to an older valid tail MUST be rejected.
        fs::write(dir.0.join(TAIL_1), &tail_t1_bytes).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4c. Corrupted active tail is rejected.
        let mut bad_tail = good_tail.clone();
        bad_tail[TAIL_MAGIC.len() + 1] ^= 1;
        fs::write(dir.0.join(TAIL_1), &bad_tail).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4d. Deleting manifest while tail exists is rejected.
        fs::write(dir.0.join(TAIL_1), &good_tail).unwrap();
        fs::remove_file(dir.0.join(MANIFEST)).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4e. Uncommitted inactive tail (crash between rename(tail) and rename(manifest))
        // is cleanly ignored and removed on open, preserving the committed state.
        fs::write(dir.0.join(MANIFEST), &good_manifest).unwrap();
        fs::write(dir.0.join(TAIL_0), b"uncommitted-next-slot").unwrap();
        let recovered = CobaltV2DiskStore::open_existing(&dir.0).unwrap();
        assert!(!dir.0.join(TAIL_0).exists());
        assert_eq!(recovered.load().unwrap().used_through, 5);
        drop(recovered);

        // 4f. Deleting BOTH MANIFEST and TAIL_0 after an initial commit + first delta
        // MUST NOT silently roll back to base (even before any superseding commit).
        let combined_del_dir = Directory::new();
        {
            let mut s = combined_del_dir.open();
            s.commit(&base).unwrap();
            s.commit_delta(&CobaltV2Delta {
                remove_live_indices: &[],
                append_frames: &[vec![99]],
                used_through: 2,
                final_block_z: Some(15_000),
                pruned_checks_through: Some(15_000),
                last_pruned_check: None,
            })
            .unwrap();
        }
        fs::remove_file(combined_del_dir.0.join(MANIFEST)).unwrap();
        fs::remove_file(combined_del_dir.0.join(TAIL_0)).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&combined_del_dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4g. Deleting MANIFEST (even with no tail files present) on a superseding
        // store MUST be rejected as InvalidData.
        let superseding_dir = Directory::new();
        {
            let mut s = superseding_dir.open();
            s.commit(&base).unwrap();
            s.commit_delta(&CobaltV2Delta {
                remove_live_indices: &[],
                append_frames: &[vec![42]],
                used_through: 2,
                final_block_z: None,
                pruned_checks_through: None,
                last_pruned_check: None,
            })
            .unwrap();
            // Full commit writes superseding v5 snapshot and clears tails.
            s.commit(&compacted).unwrap();
        }
        assert!(!superseding_dir.0.join(TAIL_0).exists());
        assert!(!superseding_dir.0.join(TAIL_1).exists());
        fs::remove_file(superseding_dir.0.join(MANIFEST)).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&superseding_dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4h. First-delta crash recovery: initial commit establishes MANIFEST(tail: None),
        // so crashing after writing TAIL_0 and before updating MANIFEST recovers cleanly and
        // removes the uncommitted TAIL_0.
        let first_delta_dir = Directory::new();
        {
            let mut s = first_delta_dir.open();
            s.commit(&base).unwrap();
        }
        assert!(first_delta_dir.0.join(MANIFEST).exists());
        fs::write(first_delta_dir.0.join(TAIL_0), b"uncommitted-first-delta").unwrap();
        let recovered_first = CobaltV2DiskStore::open_existing(&first_delta_dir.0).unwrap();
        assert!(!first_delta_dir.0.join(TAIL_0).exists());
        assert_eq!(recovered_first.load().unwrap(), base);
        drop(recovered_first);

        // 4i. Legacy v4 store (both without manifest and with an interrupted-upgrade
        // tail-less manifest) refuses commit_delta until upgraded to v5 via full commit,
        // after which deleting BOTH MANIFEST and TAIL_0 is rejected as InvalidData.
        let legacy_dir = Directory::new();
        let mut legacy_data = MAGIC.to_vec();
        base.encode_binary(&mut legacy_data).unwrap();
        let legacy_csum: [u8; 32] = Sha3_256::digest(&legacy_data).into();
        legacy_data.extend_from_slice(&legacy_csum);
        fs::create_dir_all(&legacy_dir.0).unwrap();
        fs::write(legacy_dir.0.join(SNAPSHOT), &legacy_data).unwrap();
        // Simulate an interrupted legacy upgrade that wrote tail-less MANIFEST before v5 SNAPSHOT.
        let (leg_m_data, leg_m_csum) = CobaltV2Manifest {
            base_checksum: legacy_csum,
            tail: None,
        }
        .encode_signed();
        let mut leg_m = leg_m_data;
        leg_m.extend_from_slice(&leg_m_csum);
        fs::write(legacy_dir.0.join(MANIFEST), &leg_m).unwrap();
        {
            let mut s = CobaltV2DiskStore::open_existing(&legacy_dir.0).unwrap();
            assert!(!s.can_commit_delta());
            assert_eq!(
                s.commit_delta(&CobaltV2Delta {
                    remove_live_indices: &[],
                    append_frames: &[vec![77]],
                    used_through: 2,
                    final_block_z: None,
                    pruned_checks_through: None,
                    last_pruned_check: None,
                })
                .unwrap_err()
                .kind(),
                io::ErrorKind::InvalidInput
            );
            // Full commit upgrades legacy v4 -> v5 with manifest, enabling delta commits.
            s.commit(&base).unwrap();
            assert!(s.can_commit_delta());
            s.commit_delta(&CobaltV2Delta {
                remove_live_indices: &[],
                append_frames: &[vec![77]],
                used_through: 2,
                final_block_z: Some(15_000),
                pruned_checks_through: Some(15_000),
                last_pruned_check: None,
            })
            .unwrap();
        }
        fs::remove_file(legacy_dir.0.join(MANIFEST)).unwrap();
        fs::remove_file(legacy_dir.0.join(TAIL_0)).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&legacy_dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );

        // 4j. Interrupted initial commit leaving only a tail-less MANIFEST (no SNAPSHOT/LOCK)
        // remains retryable via BOTH `create_new` and non-fresh `open`.
        let retry_dir = Directory::new();
        fs::create_dir_all(&retry_dir.0).unwrap();
        let (orphan_m_data, orphan_m_csum) = CobaltV2Manifest {
            base_checksum: [0x11; 32],
            tail: None,
        }
        .encode_signed();
        let mut orphan_m = orphan_m_data;
        orphan_m.extend_from_slice(&orphan_m_csum);
        fs::write(retry_dir.0.join(MANIFEST), &orphan_m).unwrap();
        let mut retried = CobaltV2DiskStore::create_new(&retry_dir.0).unwrap();
        assert!(!retry_dir.0.join(MANIFEST).exists());
        retried.commit(&base).unwrap();
        assert_eq!(retried.load().unwrap(), base);
        drop(retried);

        let nonfresh_retry_dir = Directory::new();
        fs::create_dir_all(&nonfresh_retry_dir.0).unwrap();
        fs::write(nonfresh_retry_dir.0.join(MANIFEST), &orphan_m).unwrap();
        let mut nonfresh_retried = CobaltV2DiskStore::open(&nonfresh_retry_dir.0).unwrap();
        assert!(!nonfresh_retry_dir.0.join(MANIFEST).exists());
        nonfresh_retried.commit(&base).unwrap();
        assert_eq!(nonfresh_retried.load().unwrap(), base);
        drop(nonfresh_retried);

        // 4k. Overwriting snapshot with an unrelated base (not superseding manifest) is rejected.
        let mut unrelated_data = MAGIC.to_vec();
        CobaltV2Snapshot::default()
            .encode_binary(&mut unrelated_data)
            .unwrap();
        let unrelated_csum = Sha3_256::digest(&unrelated_data);
        unrelated_data.extend_from_slice(&unrelated_csum);
        fs::write(dir.0.join(SNAPSHOT), &unrelated_data).unwrap();
        assert_eq!(
            CobaltV2DiskStore::open_existing(&dir.0)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
