//! A certified shielded head names a backwards chain of immutable pair pages.
//! Publish pages before a journal or redb transaction can expose the new head.
//! An interrupted prepare leaves at most unreachable content-addressed pages.
use super::*;
use postfiat_types::pq_payment::{PqHead, PqIndexes, PqPair, PqPool};
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

const DIRECTORY: &str = "pq_pool_pages_v1";
const MAX_PAGE: u64 = 8192;
pub const PQ_POOL_CHECKPOINT_INTERVAL: u64 = 4_096;
const CHECKPOINT_DIRECTORY: &str = "pq_pool_checkpoints_v1";
const MAX_CHECKPOINT_BYTES: u64 = MAX_STATE_FILE_BYTES;
const DOMAIN: &[u8] = b"postfiat.pq_pool.checkpoint.v1";

fn bad(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn canonical_digest(id: &str) -> bool {
    id.len() == 96
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn page_path(dir: &Path, id: &str) -> io::Result<PathBuf> {
    if !canonical_digest(id) {
        return Err(bad("invalid PQ page id"));
    }
    Ok(dir.join(DIRECTORY).join(&id[..2]).join(id))
}

pub fn read_page(dir: &Path, id: &str) -> io::Result<PqPair> {
    #[cfg(test)]
    tests::PAGE_READS.set(tests::PAGE_READS.get() + 1);
    let mut bytes = Vec::new();
    let path = page_path(dir, id)?;
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() > MAX_PAGE {
        return Err(bad("invalid PQ page file"));
    }
    File::open(path)?
        .take(MAX_PAGE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PAGE {
        return Err(bad("oversize PQ page"));
    }
    let page: PqPair = serde_json::from_slice(&bytes).map_err(bad)?;
    if page.digest() != id {
        return Err(bad("PQ page digest mismatch"));
    }
    Ok(page)
}

fn persist(dir: &Path, page: &PqPair) -> io::Result<()> {
    let id = page.digest();
    let path = page_path(dir, &id)?;
    match read_page(dir, &id) {
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let parent = path
        .parent()
        .ok_or_else(|| bad("PQ page path missing parent"))?;
    fs::create_dir_all(parent)?;
    let grandparent = parent
        .parent()
        .ok_or_else(|| bad("PQ page directory missing parent"))?;
    sync_parent_dir(grandparent)?;
    sync_parent_dir(parent)?;
    atomic_write(path, serde_json::to_vec(page).map_err(bad)?)
}

pub fn persist_pending(dir: &Path, state: &ShieldedState) -> io::Result<()> {
    persist_with_interval(dir, state, PQ_POOL_CHECKPOINT_INTERVAL)
}

fn persist_with_interval(dir: &Path, state: &ShieldedState, interval: u64) -> io::Result<()> {
    if let Some(pool) = &state.pq_pool_v1 {
        for pair in &pool.pending {
            persist(dir, pair)?;
        }
        // A journal read after a crash has only the head. Its pages must
        // already be durable, including for idempotent commit retries.
        read_page(dir, &pool.head.last_page)?;
        // Failure of the disposable cache must never veto a durable page commit.
        let _ = maybe_persist_checkpoint(dir, pool, interval);
    }
    Ok(())
}

fn checkpoint_path(dir: &Path) -> io::Result<PathBuf> {
    let parent = dir.join(CHECKPOINT_DIRECTORY);
    if !fs::symlink_metadata(&parent)?.is_dir() {
        return Err(bad("invalid PQ checkpoint directory"));
    }
    Ok(parent.join("latest.bin"))
}

fn load_checkpoint(dir: &Path) -> io::Result<PqPool> {
    read_checkpoint(dir, &IntegrityKey::load_existing(dir)?)
}

fn read_checkpoint(dir: &Path, key: &IntegrityKey) -> io::Result<PqPool> {
    #[cfg(test)]
    tests::CHECKPOINT_READS.set(tests::CHECKPOINT_READS.get() + 1);
    let path = checkpoint_path(dir)?;
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() > MAX_CHECKPOINT_BYTES {
        return Err(bad("invalid PQ checkpoint file"));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(bad("invalid PQ checkpoint file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CHECKPOINT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CHECKPOINT_BYTES {
        return Err(bad("oversize PQ checkpoint"));
    }
    if bytes.len() <= MAC_BYTES {
        return Err(bad("missing PQ checkpoint payload or tag"));
    }
    let (payload, tag) = bytes.split_at(bytes.len() - MAC_BYTES);
    if !macs_equal(&key.mac(DOMAIN, payload), tag) {
        return Err(bad("invalid PQ checkpoint authentication"));
    }
    let (head, indexes) = PqIndexes::decode_local_checkpoint(payload).map_err(bad)?;
    Ok(PqPool {
        head,
        indexes,
        ..Default::default()
    })
}

#[derive(Default)]
struct CheckpointMemo {
    dir: PathBuf,
    verified: Option<(u64, String)>,
    last_attempt: Option<u64>,
}

fn checkpoint_memos() -> &'static Mutex<VecDeque<CheckpointMemo>> {
    static MEMOS: OnceLock<Mutex<VecDeque<CheckpointMemo>>> = OnceLock::new();
    MEMOS.get_or_init(Default::default)
}

fn update_memo(dir: &Path, update: impl FnOnce(&mut CheckpointMemo)) {
    if let Ok(mut cache) = checkpoint_memos().lock() {
        let mut memo = cache
            .iter()
            .position(|m| m.dir == dir)
            .and_then(|i| cache.remove(i))
            .unwrap_or_else(|| CheckpointMemo {
                dir: dir.to_owned(),
                ..Default::default()
            });
        update(&mut memo);
        if memo.verified.is_some() || memo.last_attempt.is_some() {
            cache.push_front(memo);
            cache.truncate(8);
        }
    }
}

fn verified_pairs(dir: &Path) -> Option<u64> {
    let cache = checkpoint_memos().lock().ok()?;
    let memo = cache.iter().find(|m| m.dir == dir)?;
    memo.verified.as_ref().map(|(n, _)| *n)
}

fn remember_checkpoint(dir: &Path, head: Option<&PqHead>) {
    update_memo(dir, |memo| {
        memo.verified = head.map(|h| (h.pairs, h.last_page.clone()));
    });
}

fn sweep_checkpoint_temps(parent: &Path) {
    if !fs::symlink_metadata(parent).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".latest.bin.") && name.ends_with(".tmp"))
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn fresh_checkpoint(pool: &PqPool, interval: u64, n: u64, id: &str) -> bool {
    let pairs = pool.head.pairs;
    n > 0 && n <= pairs && pairs - n < interval && pool.indexes.page_at(n - 1) == Some(id)
}

// On restart a valid tag alone cannot tell us that replay from this base
// will succeed. Only reuse it after checking the tail against the current head.
fn reusable_checkpoint(
    dir: &Path,
    key: &IntegrityKey,
    pool: &PqPool,
    interval: u64,
) -> Option<PqHead> {
    let cp = read_checkpoint(dir, key).ok()?;
    if !fresh_checkpoint(pool, interval, cp.head.pairs, &cp.head.last_page) {
        return None;
    }
    let base = cp.head.clone();
    let tail = (base.pairs..pool.head.pairs).map(|n| {
        let id = pool
            .indexes
            .page_at(n)
            .ok_or_else(|| bad("missing PQ page index"))?;
        read_page(dir, id)
    });
    replay(cp, tail, &pool.head).ok()?;
    Some(base)
}

fn refresh_checkpoint(
    dir: &Path,
    pool: &PqPool,
    interval: u64,
    max_bytes: usize,
) -> io::Result<bool> {
    let key = IntegrityKey::load_existing(dir)?;
    let parent = dir.join(CHECKPOINT_DIRECTORY);
    fs::create_dir_all(&parent)?;
    let path = checkpoint_path(dir)?;
    if verified_pairs(dir).is_none() {
        if let Some(base) = reusable_checkpoint(dir, &key, pool, interval) {
            remember_checkpoint(dir, Some(&base));
            return Ok(false);
        }
    }
    let mut bytes = pool
        .indexes
        .encode_local_checkpoint(&pool.head, max_bytes)
        .map_err(bad)?;
    bytes.try_reserve_exact(MAC_BYTES).map_err(bad)?;
    bytes.extend_from_slice(&key.mac(DOMAIN, &bytes));
    sync_parent_dir(&parent)?;
    atomic_write(path, bytes)?;
    sweep_checkpoint_temps(&parent);
    Ok(true)
}

fn maybe_persist_checkpoint(dir: &Path, pool: &PqPool, interval: u64) -> io::Result<bool> {
    let pairs = pool.head.pairs;
    if interval == 0 || pairs < interval || pool.indexes.pairs != pairs {
        return Ok(false);
    }
    if checkpoint_memos().lock().is_ok_and(|cache| {
        cache.iter().any(|memo| {
            memo.dir == dir
                && (memo
                    .verified
                    .as_ref()
                    .is_some_and(|(n, id)| fresh_checkpoint(pool, interval, *n, id))
                    || memo
                        .last_attempt
                        .is_some_and(|n| n <= pairs && pairs - n < interval))
        })
    }) {
        return Ok(false);
    }

    let max_bytes = (MAX_CHECKPOINT_BYTES as usize).saturating_sub(MAC_BYTES);
    match refresh_checkpoint(dir, pool, interval, max_bytes) {
        Ok(false) => Ok(false),
        Ok(true) => {
            update_memo(dir, |memo| {
                memo.verified = Some((pairs, pool.head.last_page.clone()));
                memo.last_attempt = None;
            });
            Ok(true)
        }
        Err(e) => {
            update_memo(dir, |memo| memo.last_attempt = Some(pairs));
            Err(e)
        }
    }
}

type Views = VecDeque<(PathBuf, PqPool)>;
fn views() -> &'static Mutex<Views> {
    static VIEWS: OnceLock<Mutex<Views>> = OnceLock::new();
    VIEWS.get_or_init(Default::default)
}

fn replay(
    mut view: PqPool,
    pages: impl Iterator<Item = io::Result<PqPair>>,
    target: &PqHead,
) -> io::Result<PqPool> {
    for page in pages {
        view = view.append_pair(page?).map_err(bad)?;
        view.pending.clear();
    }
    if view.head != *target {
        return Err(bad("rebuilt PQ indexes disagree with committed head"));
    }
    Ok(view)
}

// Untrusted page counts never size an allocation. Each iteration consumes one
// bounded, digest-checked page. An absent/truncated chain fails before publish.
fn rebuild(dir: &Path, head: &PqHead, cached: bool, copy_to: Option<&Path>) -> io::Result<PqPool> {
    if head.pairs == 0 {
        return Err(bad("present PQ pool has no accepted pair"));
    }
    let mut ids = Vec::new();
    let mut id = head.last_page.clone();
    let mut remaining = head.pairs;
    let mut view = PqPool::default();
    let mut tail = Vec::new();
    let mut checkpoint = None;
    let mut used_checkpoint = false;
    // A warm view usually satisfies the walk after one step. Defer opening
    // the large index file until reaching the known checkpoint boundary.
    let hint = if cached { verified_pairs(dir) } else { None };
    let load_at = match hint {
        _ if !cached => 0,
        Some(n) if n > head.pairs => 0, // historical head, preserve the newer hint
        Some(n) => n,
        None => head.pairs,
    };
    while remaining != 0 {
        let pair = read_page(dir, &id)?;
        if let Some(dest) = copy_to {
            persist(dest, &pair)?;
        }
        if cached {
            if let Some((_, base)) = views()
                .lock()
                .map_err(|_| bad("PQ view lock"))?
                .iter()
                .find(|(path, v)| {
                    path == dir && v.head.pairs == remaining && v.head.last_page == id
                })
            {
                view = base.clone();
                break;
            }
            if remaining == load_at {
                match load_checkpoint(dir) {
                    Ok(cp) if cp.head.pairs <= remaining => checkpoint = Some(cp),
                    // The file advanced beyond a stale hint. On a cold miss
                    // a future checkpoint is simply irrelevant to this head.
                    Ok(_) if hint.is_none() => {}
                    Ok(_) | Err(_) => remember_checkpoint(dir, None),
                }
            }
            if let Some(cp) = checkpoint.take_if(|cp| cp.head.pairs == remaining) {
                if cp.head.last_page == id {
                    remember_checkpoint(dir, Some(&cp.head));
                    view = cp;
                    used_checkpoint = true;
                    break;
                }
                remember_checkpoint(dir, None);
            }
            // Retain at most one interval of verified pages. Longer walks
            // continue with just IDs, as in the cold audit path.
            if (checkpoint.is_some() || remaining > load_at)
                && (tail.len() as u64) < PQ_POOL_CHECKPOINT_INTERVAL
            {
                id = pair.previous.clone();
                tail.push(pair);
                remaining -= 1;
                continue;
            }
        }
        ids.push(id);
        id = pair.previous;
        remaining -= 1;
    }
    if remaining == 0 && !id.is_empty() {
        return Err(bad("PQ page count mismatch"));
    }
    let history = ids.into_iter().rev().map(|id| read_page(dir, &id));
    let pages = history.chain(tail.into_iter().rev().map(Ok));
    let view = match replay(view, pages, head) {
        Err(_) if used_checkpoint => {
            remember_checkpoint(dir, None);
            rebuild(dir, head, false, None)?
        }
        result => result?,
    };
    if cached {
        let mut cache = views().lock().map_err(|_| bad("PQ view lock"))?;
        cache.retain(|(path, existing)| {
            path != dir || existing.head.last_page != view.head.last_page
        });
        cache.push_front((dir.to_owned(), view.clone()));
        cache.truncate(8);
    }
    Ok(view)
}

pub fn hydrate(dir: &Path, state: &mut ShieldedState) -> io::Result<()> {
    if let Some(pool) = &mut state.pq_pool_v1 {
        *pool = rebuild(dir, &pool.head, true, None)?;
    }
    Ok(())
}

/// Cold validation used at recovery boundaries. A portable snapshot carries
/// the same immutable pages, whose root is in its certified shielded state.
pub fn audit(dir: &Path, state: &ShieldedState, copy_to: Option<&Path>) -> io::Result<()> {
    if let Some(pool) = &state.pq_pool_v1 {
        rebuild(dir, &pool.head, false, copy_to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::pq_payment::{
        Mode, PqEpoch, PqOutput, ENVELOPE_BYTES, NATIVE_ASSET_HEX, PQ_CAPACITY, PQ_DEPTH, PQ_WINDOW,
    };
    use std::cell::Cell;

    thread_local! {
        pub(super) static CHECKPOINT_READS: Cell<u64> = const { Cell::new(0) };
        pub(super) static PAGE_READS: Cell<u64> = const { Cell::new(0) };
    }

    fn clear_caches(dir: &Path) {
        views().lock().unwrap().retain(|(path, _)| path != dir);
        checkpoint_memos()
            .lock()
            .unwrap()
            .retain(|memo| memo.dir != dir);
    }

    fn payload(pool: &PqPool) -> Vec<u8> {
        pool.indexes
            .encode_local_checkpoint(&pool.head, usize::MAX)
            .unwrap()
    }

    fn tagged(dir: &Path, mut bytes: Vec<u8>) -> Vec<u8> {
        let key = IntegrityKey::load_existing(dir).unwrap();
        bytes.extend_from_slice(&key.mac(DOMAIN, &bytes));
        bytes
    }

    // Byte offsets of each section's first record, for targeted wire mutations.
    fn sections(bytes: &[u8]) -> [usize; 8] {
        let mut cursor = 8;
        let mut offsets = [0; 8];
        for (i, width) in [1, 48, 16, 48, 1, 65, 64, 24].into_iter().enumerate() {
            let count = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap());
            cursor += 4;
            offsets[i] = cursor;
            cursor += width * count as usize;
            if i == 0 {
                cursor += 8;
            }
        }
        assert_eq!(cursor, bytes.len());
        offsets
    }

    struct Chain {
        dir: PathBuf,
        pool: PqPool,
        interval: u64,
    }

    impl Drop for Chain {
        fn drop(&mut self) {
            clear_caches(&self.dir);
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Chain {
        fn new(interval: u64) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "pq-pool-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            IntegrityKey::load_or_create(&dir).unwrap();
            Self {
                dir,
                pool: PqPool::default(),
                interval,
            }
        }

        fn state(&self) -> ShieldedState {
            ShieldedState {
                pq_pool_v1: Some(self.pool.clone()),
                ..ShieldedState::empty()
            }
        }

        fn path(&self) -> PathBuf {
            self.dir.join(CHECKPOINT_DIRECTORY).join("latest.bin")
        }

        fn checkpoint(&self) -> io::Result<bool> {
            maybe_persist_checkpoint(&self.dir, &self.pool, self.interval)
        }

        fn append(&mut self) {
            let i = self.pool.head.pairs;
            let asset = to_hex(&[(i % 2) as u8; 48]);
            let epoch = self.pool.head.assets.get(&asset).map_or(0, |s| s.epoch);
            let empty = PqEpoch::default();
            let tree = self.pool.tree(&asset, epoch).unwrap_or(&empty);
            let (kind, mint, exit, fee) = match (i / 2) % 3 {
                0 => (Mode::Shield, 100, 0, 0),
                1 => (Mode::Internal, 0, 0, 1),
                _ => (Mode::Exit, 0, 5, 1),
            };
            let value = |j: u64| {
                let mut bytes = [0; 48];
                bytes[..8].copy_from_slice(&(4 * i + j).to_le_bytes());
                bytes
            };
            let pair = PqPair {
                previous: self.pool.head.last_page.clone(),
                asset,
                read_epoch: epoch,
                anchor: tree.anchors.back().unwrap().clone(),
                epoch,
                first_index: tree.count,
                height: i / 2 + 1,
                kind,
                mint,
                exit,
                fee,
                serials: [to_hex(&value(1)), to_hex(&value(2))],
                outputs: [3, 4].map(|j| PqOutput::new(&value(j), &[j as u8; ENVELOPE_BYTES])),
            };
            self.pool = self.pool.append_pair(pair).unwrap();
        }

        fn commit(&mut self, count: usize) {
            for _ in 0..count {
                self.append();
            }
            persist_with_interval(&self.dir, &self.state(), self.interval).unwrap();
            self.pool.pending.clear();
        }

        fn cold(&self) -> (PqPool, u64) {
            clear_caches(&self.dir);
            let mut state: ShieldedState =
                serde_json::from_slice(&serde_json::to_vec(&self.state()).unwrap()).unwrap();
            assert_eq!(state.pq_pool_v1.as_ref().unwrap().indexes.pairs, 0);
            PAGE_READS.set(0);
            hydrate(&self.dir, &mut state).unwrap();
            let pool = state.pq_pool_v1.unwrap();
            assert_eq!(pool.head, self.pool.head);
            assert_eq!(pool.indexes, self.pool.indexes);
            assert!(pool.pending.is_empty());
            (pool, PAGE_READS.get())
        }

        fn assert_full_walk(&self) {
            assert!(self.cold().1 >= self.pool.head.pairs);
        }
    }

    #[test]
    fn every_prefix_matches_full_walk_and_bounds_cold_page_reads() {
        let mut chain = Chain::new(4);
        for k in 1..=15 {
            chain.commit(1);
            let (pool, reads) = chain.cold();
            if k < 4 {
                assert!(!chain.path().exists());
                assert!(reads >= k);
            } else {
                assert_eq!(reads, k % 4 + 1, "prefix {k}");
                if k == 14 {
                    assert_eq!(reads, 3);
                }
            }
            let full = rebuild(&chain.dir, &pool.head, false, None).unwrap();
            assert_eq!(pool.head, full.head);
            assert_eq!(pool.indexes, full.indexes);
            for (asset, state) in &full.head.assets {
                let count = state.writable.count;
                for index in 0..count {
                    let witness = full.witness(asset, 0, count, index).unwrap();
                    assert_eq!(pool.witness(asset, 0, count, index), Some(witness));
                }
            }
        }
    }

    #[test]
    fn batch_jump_restart_and_rollback() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        let earlier = chain.pool.clone();
        clear_caches(&chain.dir);
        assert!(!chain.checkpoint().unwrap());
        chain.commit(3);
        chain.commit(3);
        assert_eq!(chain.cold().1, 1);
        chain.commit(2);
        assert_eq!(chain.cold().1, 3);
        chain.pool = earlier;
        chain.assert_full_walk(); // latest checkpoint is in the future
        assert!(chain.checkpoint().unwrap());
        assert_eq!(chain.cold().1, 1);
    }

    #[test]
    fn rollover_restores_both_epochs() {
        let mut chain = Chain::new(4);
        let mut vector: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tools/pft-binius-shielded-pq/rollover-vectors/frontier-0.json"
        ))
        .unwrap();
        vector.as_object_mut().unwrap().remove("terminal");
        let tree: PqEpoch = serde_json::from_value(vector).unwrap();
        assert_eq!(tree.count, PQ_CAPACITY - 2);
        let asset = NATIVE_ASSET_HEX;
        chain
            .pool
            .head
            .assets
            .entry(asset.to_owned())
            .or_default()
            .writable = tree;
        chain.commit(4);
        let frozen = chain.pool.tree(asset, 0).unwrap();
        assert_eq!(frozen.count, PQ_CAPACITY);
        assert!(frozen.frontier.iter().all(Option::is_none));
        chain.commit(3);
        let (pool, reads) = chain.cold();
        assert_eq!(reads, 4);
        for epoch in [0, 1] {
            assert_eq!(
                pool.tree(asset, epoch).unwrap(),
                chain.pool.tree(asset, epoch).unwrap()
            );
        }
        assert_eq!(pool.tree(asset, 1).unwrap().count, 6);
    }

    #[test]
    fn missing_tampered_truncated_checkpoints_fall_back_and_heal() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        chain.commit(2);
        let path = chain.path();
        let original = fs::read(&path).unwrap();
        let (payload, tag) = original.split_at(original.len() - MAC_BYTES);
        assert_eq!(&payload[..8], b"PFPQCP01");
        assert_eq!(
            tag,
            IntegrityKey::load_existing(&chain.dir)
                .unwrap()
                .mac(DOMAIN, payload)
        );
        assert_eq!(chain.cold().1, 3);

        fs::remove_file(&path).unwrap();
        chain.assert_full_walk();
        assert!(!path.exists());

        let mut bad_tag = original.clone();
        *bad_tag.last_mut().unwrap() ^= 1;
        let mut changed = original.clone();
        changed[12] ^= 1;
        for bytes in [
            bad_tag,
            original[..MAC_BYTES].to_vec(),
            original[..original.len() / 2].to_vec(),
            changed,
            tagged(&chain.dir, b"{".to_vec()),
        ] {
            fs::write(&path, &bytes).unwrap();
            chain.assert_full_walk();
            assert_eq!(fs::read(&path).unwrap(), bytes);
            persist_with_interval(&chain.dir, &chain.state(), chain.interval).unwrap();
            assert_eq!(chain.cold().1, 1);
        }
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_CHECKPOINT_BYTES + 1)
            .unwrap();
        chain.assert_full_walk();
    }

    #[test]
    fn missing_or_invalid_key_never_permits_checkpoint_reads_or_writes() {
        let mut chain = Chain::new(0);
        chain.commit(4);
        chain.interval = 4;
        let key_path = chain.dir.join(integrity::INTEGRITY_KEY_FILE);
        let bytes = payload(&chain.pool);
        let signed = tagged(&chain.dir, bytes.clone());
        let mut forged = bytes.clone();
        forged.extend_from_slice(&legacy_checksum(DOMAIN, &bytes));
        fs::remove_file(&key_path).unwrap();
        assert!(chain.checkpoint().is_err());
        assert!(!chain.path().exists());
        fs::create_dir(chain.dir.join(CHECKPOINT_DIRECTORY)).unwrap();
        for file in [&signed, &forged, &bytes] {
            fs::write(chain.path(), file).unwrap();
            CHECKPOINT_READS.set(0);
            assert!(load_checkpoint(&chain.dir).is_err());
            chain.assert_full_walk();
            assert!(chain.checkpoint().is_err());
            assert_eq!(CHECKPOINT_READS.get(), 0);
            assert_eq!(fs::read(chain.path()).unwrap(), *file);
            assert!(!key_path.exists());
        }
        IntegrityKey::load_or_create(&chain.dir).unwrap();
        fs::write(chain.path(), forged).unwrap();
        assert!(load_checkpoint(&chain.dir).is_err());
        chain.assert_full_walk();
        assert!(chain.checkpoint().unwrap());
        let signed = fs::read(chain.path()).unwrap();
        fs::write(key_path, b"short").unwrap();
        chain.assert_full_walk();
        assert!(chain.checkpoint().is_err());
        chain.commit(4);
        assert_eq!(fs::read(chain.path()).unwrap(), signed);
        chain.assert_full_walk();
    }

    #[test]
    fn failed_refresh_keeps_verified_hint_and_waits_a_full_interval() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        let original = fs::read(chain.path()).unwrap();
        let key = chain.dir.join(integrity::INTEGRITY_KEY_FILE);
        let saved = chain.dir.join("saved");
        fs::rename(&key, &saved).unwrap();
        chain.commit(4);
        assert_eq!(verified_pairs(&chain.dir), Some(4));
        assert!(!chain.checkpoint().unwrap());
        fs::rename(saved, key).unwrap();
        CHECKPOINT_READS.set(0);
        for _ in 0..3 {
            chain.commit(1);
            assert_eq!(verified_pairs(&chain.dir), Some(4));
            assert_eq!(fs::read(chain.path()).unwrap(), original);
            assert_eq!(CHECKPOINT_READS.get(), 0);
        }
        chain.commit(1);
        assert_eq!(verified_pairs(&chain.dir), Some(12));
        assert_eq!(load_checkpoint(&chain.dir).unwrap().head, chain.pool.head);
        assert!(checkpoint_memos()
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.dir == chain.dir && m.last_attempt.is_none()));
    }

    #[test]
    fn historical_heads_preserve_future_hints_and_stale_hints_heal() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        let mut old = chain.state();
        let old_head = chain.pool.head.clone();
        chain.commit(4);
        CHECKPOINT_READS.set(0);
        hydrate(&chain.dir, &mut old).unwrap();
        assert_eq!(verified_pairs(&chain.dir), Some(8));
        assert_eq!(CHECKPOINT_READS.get(), 0);

        clear_caches(&chain.dir);
        remember_checkpoint(&chain.dir, Some(&old_head));
        let mut state = chain.state();
        hydrate(&chain.dir, &mut state).unwrap();
        assert_eq!(verified_pairs(&chain.dir), None);
        assert_eq!(CHECKPOINT_READS.get(), 1);
        // Drop just the view. The next hydration must rediscover the newer
        // checkpoint without assistance from a write.
        views()
            .lock()
            .unwrap()
            .retain(|(path, _)| path != &chain.dir);
        hydrate(&chain.dir, &mut state).unwrap();
        assert_eq!(verified_pairs(&chain.dir), Some(8));
    }

    #[test]
    fn successful_write_sweeps_only_stale_checkpoint_temps() {
        let mut chain = Chain::new(4);
        let parent = chain.dir.join(CHECKPOINT_DIRECTORY);
        fs::create_dir(&parent).unwrap();
        let stale = parent.join(".latest.bin.1.2.3.0.tmp");
        let other = parent.join(".unrelated.tmp");
        fs::write(&stale, b"stale").unwrap();
        fs::write(&other, b"keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, parent.join(".latest.bin.link.tmp")).unwrap();
        chain.commit(4);
        assert!(!stale.exists());
        assert_eq!(fs::read(other).unwrap(), b"keep");
        #[cfg(unix)]
        assert!(parent.join(".latest.bin.link.tmp").is_symlink());
        assert_eq!(chain.cold().1, 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_never_checkpoint_sources() {
        use std::os::unix::fs::symlink;
        let mut chain = Chain::new(4);
        chain.commit(4);
        let path = chain.path();
        let other = chain.dir.join("other");
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        chain.assert_full_walk();
        fs::remove_file(&path).unwrap();
        fs::rename(other, &path).unwrap();
        let parent = path.parent().unwrap();
        let moved = chain.dir.join("moved");
        fs::rename(parent, &moved).unwrap();
        symlink(&moved, parent).unwrap();
        chain.assert_full_walk();
        assert!(chain.checkpoint().is_err());
        assert!(!chain.checkpoint().unwrap());
    }

    #[test]
    fn valid_tags_do_not_override_chain_or_replay_checks() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        let base = chain.pool.clone();
        chain.commit(2);
        let tail = read_page(&chain.dir, chain.pool.indexes.page_at(4).unwrap()).unwrap();
        let write = |bytes| fs::write(chain.path(), tagged(&chain.dir, bytes)).unwrap();
        let mut version = payload(&base);
        version[7] = b'2';
        write(version);
        chain.assert_full_walk();
        let mut invalid = base.clone();
        invalid.head.last_page = to_hex(&[0xaa; 48]);
        write(payload(&invalid));
        chain.assert_full_walk();

        // Another branch can have a perfectly consistent head and indexes.
        let mut fork = Chain::new(0);
        fork.commit(3);
        let prefix = fork.pool.clone();
        fork.append();
        let mut pair = fork.pool.pending.back().unwrap().as_ref().clone();
        pair.height += 1;
        fork.pool = prefix.append_pair(pair).unwrap();
        write(payload(&fork.pool));
        assert!(load_checkpoint(&chain.dir).is_ok());
        chain.assert_full_walk();

        let mut invalid = base.clone();
        let state = invalid.head.assets.get_mut(NATIVE_ASSET_HEX).unwrap();
        *state.writable.anchors.back_mut().unwrap() = to_hex(&[9; 48]);
        write(payload(&invalid));
        assert!(load_checkpoint(&chain.dir).is_err());
        chain.assert_full_walk();

        // First force append_pair to reject a duplicate serial. Then let
        // replay finish but change a chained root so the final head differs.
        let mut duplicate = payload(&base);
        let end = sections(&duplicate)[4] - 4;
        duplicate[end - 48..end].copy_from_slice(&from_hex(&tail.serials[0]).unwrap());
        let mut wrong_root = base.clone();
        wrong_root.head.output_index_root = to_hex(&[9; 48]);
        for cp in [duplicate, payload(&wrong_root)] {
            write(cp);
            assert!(load_checkpoint(&chain.dir).is_ok());
            assert_eq!(chain.cold().1, 3 + 2 * chain.pool.head.pairs);
            assert_eq!(verified_pairs(&chain.dir), None);
            assert!(chain.checkpoint().unwrap());
            assert_eq!(chain.cold().1, 1);
        }
        write(payload(&chain.pool));
        chain.pool = base;
        chain.assert_full_walk();
    }

    #[test]
    fn audit_ignores_views_and_checkpoints_and_copies_only_pages() {
        let mut chain = Chain::new(4);
        chain.commit(4);
        chain.commit(2);
        let first = page_path(&chain.dir, chain.pool.indexes.page_at(0).unwrap()).unwrap();
        let original = fs::read(&first).unwrap();
        for corrupt in [false, true] {
            if corrupt {
                fs::write(chain.path(), b"broken").unwrap();
            }
            chain.cold(); // also leave a warm view
            PAGE_READS.set(0);
            audit(&chain.dir, &chain.state(), None).unwrap();
            assert_eq!(PAGE_READS.get(), 2 * chain.pool.head.pairs);
            let copy = Chain::new(0);
            audit(&chain.dir, &chain.state(), Some(&copy.dir)).unwrap();
            assert!(!copy.dir.join(CHECKPOINT_DIRECTORY).exists());
            audit(&copy.dir, &chain.state(), None).unwrap();
            fs::remove_file(&first).unwrap();
            assert!(audit(&chain.dir, &chain.state(), None).is_err());
            fs::write(&first, b"corrupt").unwrap();
            assert!(audit(&chain.dir, &chain.state(), None).is_err());
            fs::write(&first, &original).unwrap();
        }
    }

    #[test]
    fn hydration_never_creates_or_changes_files() {
        fn contents(dir: &Path) -> Vec<(PathBuf, SystemTime, Vec<u8>)> {
            let mut out = Vec::new();
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = path.metadata().unwrap();
                let bytes = if meta.is_dir() {
                    out.extend(contents(&path));
                    Vec::new()
                } else {
                    fs::read(&path).unwrap()
                };
                out.push((path, meta.modified().unwrap(), bytes));
            }
            out.sort();
            out
        }
        let mut chain = Chain::new(0);
        chain.commit(6);
        chain.interval = 4;
        let before = contents(&chain.dir);
        chain.assert_full_walk();
        assert_eq!(contents(&chain.dir), before);
        assert!(!chain.dir.join(CHECKPOINT_DIRECTORY).exists());
        assert!(chain.checkpoint().unwrap());
        let before = contents(&chain.dir);
        assert_eq!(chain.cold().1, 1);
        assert_eq!(contents(&chain.dir), before);
    }

    #[test]
    fn binary_framing_and_index_keys_are_strict() {
        let mut chain = Chain::new(0);
        chain.commit(4);
        let original = payload(&chain.pool);
        let offsets = sections(&original);
        let [head, assets, units, serials, _, nodes, ordered, pages] = offsets;
        let reject = |at: usize, value: &[u8]| {
            let mut bytes = original.clone();
            bytes[at..at + value.len()].copy_from_slice(value);
            assert!(
                PqIndexes::decode_local_checkpoint(&bytes).is_err(),
                "at {at}"
            );
        };
        for offset in offsets {
            reject(offset - 4, &u32::MAX.to_le_bytes());
        }
        for end in 0..original.len() {
            assert!(PqIndexes::decode_local_checkpoint(&original[..end]).is_err());
        }
        let mut trailing = original.clone();
        trailing.push(0);
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&trailing),
            Err("pq_checkpoint_trailing")
        );
        reject(0, b"x");
        reject(assets - 12, &u64::MAX.to_le_bytes());
        reject(assets - 12, &0u64.to_le_bytes());
        let key = original[head..assets - 12]
            .windows(96)
            .position(|s| s == NATIVE_ASSET_HEX.as_bytes())
            .unwrap();
        reject(head + key, b"A");
        reject(assets + 48, &original[assets..assets + 48]);
        reject(units + 16, &1u64.to_le_bytes());
        reject(serials + 48, &original[serials..serials + 48]);
        reject(nodes, &2u32.to_le_bytes());
        reject(nodes + 4, &1u64.to_le_bytes());
        reject(nodes + 12, &[(PQ_DEPTH + 1) as u8]);
        reject(nodes + 13, &PQ_CAPACITY.to_le_bytes());
        reject(nodes + 17, &[0; 48]);
        reject(nodes + 65 + 17, &original[nodes + 17..nodes + 65]);
        reject(nodes + 65, &original[nodes..nodes + 65]);
        reject(ordered + 64, &0u64.to_le_bytes());
        reject(ordered, &4u64.to_le_bytes());
        reject(ordered + 64 + 8, &original[ordered + 8..ordered + 56]);
        reject(ordered + 56, &0u64.to_le_bytes());
        reject(pages, &2u32.to_le_bytes());
        reject(pages + 4, &1u64.to_le_bytes());
        reject(pages + 12, &u32::MAX.to_le_bytes());
        reject(pages + 16, &4u64.to_le_bytes());
        reject(pages + 24 + 12, &0u32.to_le_bytes());
        reject(pages + 24 + 16, &0u64.to_le_bytes()); // repeated ordinal
    }

    #[test]
    fn checkpoint_requires_exact_leaf_coverage_and_in_bounds_page_positions() {
        let mut chain = Chain::new(0);
        chain.commit(4);
        let original = payload(&chain.pool);
        let [_, _, _, _, _, nodes, ordered, pages] = sections(&original);
        let count = ((ordered - 4 - nodes) / 65) as u32;
        let last_leaf = nodes + 3 * 65; // native asset, epoch 0, leaf 3
        let mut missing = original.clone();
        missing[nodes - 4..nodes].copy_from_slice(&(count - 1).to_le_bytes());
        missing.drain(last_leaf..last_leaf + 65);
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&missing),
            Err("pq_checkpoint_leaves")
        );

        let mut extra = original.clone();
        extra[nodes - 4..nodes].copy_from_slice(&(count + 1).to_le_bytes());
        let mut leaf = original[last_leaf..last_leaf + 65].to_vec();
        leaf[13..17].copy_from_slice(&4u32.to_le_bytes());
        leaf[17..].fill(0xff);
        let at = last_leaf + 65;
        extra.splice(at..at, leaf);
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&extra),
            Err("pq_checkpoint_leaves")
        );

        // Keep the number of leaves constant but move one away from its page.
        let mut moved = original;
        moved[last_leaf + 13] = 5;
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&moved),
            Err("pq_checkpoint_page")
        );
        // Both leaves now exist for pair 2, beyond this asset's count of 4.
        moved[last_leaf - 65 + 13] = 4;
        moved[pages + 24 + 12] = 2;
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&moved),
            Err("pq_checkpoint_page")
        );
    }

    #[test]
    fn checkpoint_units_match_exactly_the_ordered_height_runs() {
        let mut chain = Chain::new(0);
        chain.commit(4);
        let original = payload(&chain.pool);
        let [_, _, units, serials, _, _, ordered, _] = sections(&original);
        let reject = |bytes: &[u8]| {
            assert_eq!(
                PqIndexes::decode_local_checkpoint(bytes),
                Err("pq_checkpoint_units")
            )
        };
        for value in [499u64, 501, 511] {
            let mut bytes = original.clone();
            bytes[units + 8..units + 16].copy_from_slice(&value.to_le_bytes());
            reject(&bytes);
        }
        let mut extra = original.clone();
        extra[units - 4..units].copy_from_slice(&3u32.to_le_bytes());
        let at = serials - 4;
        extra.splice(at..at, [3u64.to_le_bytes(), 250u64.to_le_bytes()].concat());
        reject(&extra);
        let mut missing = original.clone();
        missing[units - 4..units].copy_from_slice(&1u32.to_le_bytes());
        missing.drain(units + 16..units + 32);
        reject(&missing);
        let mut decreasing = original;
        decreasing.swap(ordered + 64 + 56, ordered + 128 + 56);
        reject(&decreasing);
    }

    #[test]
    fn checkpoint_requires_every_frozen_epoch_and_valid_anchors() {
        let mut chain = Chain::new(0);
        chain.commit(4);
        chain
            .pool
            .head
            .assets
            .get_mut(NATIVE_ASSET_HEX)
            .unwrap()
            .epoch = 1;
        let original = payload(&chain.pool);
        assert_eq!(
            PqIndexes::decode_local_checkpoint(&original),
            Err("pq_checkpoint_epochs")
        );
        let [_, _, _, _, frozen, nodes, _, _] = sections(&original);
        let decode = |entries: &[(u32, u64, PqEpoch)]| {
            let mut bytes = original.clone();
            let json = serde_json::to_vec(entries).unwrap();
            bytes[frozen - 4..frozen].copy_from_slice(&(json.len() as u32).to_le_bytes());
            bytes.splice(frozen..nodes - 4, json);
            PqIndexes::decode_local_checkpoint(&bytes)
        };
        let tree = PqEpoch {
            count: PQ_CAPACITY,
            ..Default::default()
        };
        assert!(decode(&[(0, 0, tree.clone())]).is_ok());
        assert_eq!(decode(&[(0, 1, tree.clone())]), Err("pq_checkpoint_frozen"));
        assert!(decode(&[(2, 0, tree.clone())]).is_err());
        assert!(decode(&[(0, 0, tree.clone()), (0, 0, tree.clone())]).is_err());
        assert!(decode(&[(0, 0, PqEpoch::default())]).is_err());
        let mut bad = tree.clone();
        bad.frontier[0] = Some(to_hex(&[1; 48]));
        assert!(decode(&[(0, 0, bad)]).is_err());
        for anchors in [
            VecDeque::new(),
            ["bad".to_string()].into(),
            vec![to_hex(&[1; 48]); PQ_WINDOW + 1].into(),
        ] {
            let mut bad = tree.clone();
            bad.anchors = anchors;
            assert!(decode(&[(0, 0, bad)]).is_err());
        }
    }

    #[test]
    fn compact_checkpoint_respects_exact_payload_limit() {
        let mut chain = Chain::new(0);
        for _ in 0..640 {
            chain.append();
            chain.pool.pending.clear();
        }
        let pool = &chain.pool;
        let bytes = payload(pool);
        assert!(bytes.len() + MAC_BYTES < 600 * pool.head.pairs as usize);
        assert_eq!(
            pool.indexes
                .encode_local_checkpoint(&pool.head, bytes.len())
                .unwrap(),
            bytes
        );
        assert_eq!(
            pool.indexes
                .encode_local_checkpoint(&pool.head, bytes.len() - 1),
            Err("pq_checkpoint_oversize")
        );
        assert_eq!(
            pool.indexes.encode_local_checkpoint(&pool.head, 0),
            Err("pq_checkpoint_oversize")
        );
        let err = refresh_checkpoint(&chain.dir, pool, 4, bytes.len() - 1).unwrap_err();
        assert_eq!(err.to_string(), "pq_checkpoint_oversize");
        assert!(!chain.path().exists());
        let (head, indexes) = PqIndexes::decode_local_checkpoint(&bytes).unwrap();
        assert_eq!(head, pool.head);
        assert_eq!(indexes, pool.indexes);
    }
}
