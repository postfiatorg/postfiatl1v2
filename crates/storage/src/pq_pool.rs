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
