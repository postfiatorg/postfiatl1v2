//! Hand verified reads from a finished writer lease to the next request.
//! Arm the inode watch under redb's exclusive lock, *after* redb's final
//! writes. Test it after taking the next exclusive lock, *before* opening
//! redb. Intermediate writes, replacement, overflow or a failed watch make
//! the next open cold. No database lock or read transaction survives close.
use super::*;
use redb::{backends::FileBackend, DatabaseError, StorageBackend};
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;

type Reads = Arc<Mutex<Option<block_reads::BlockReads>>>;
type Identity = (u64, u64, [u8; MAC_BYTES]);

struct Idle {
    owner_pid: u32,
    id: Identity,
    // Pins the inode against reuse. FileBackend::close releases flock.
    file: File,
    watch: OwnedFd,
    reads: Reads,
}

// One validator per process. Concurrent unrelated stores can cause a miss.
static IDLE: Mutex<Option<Idle>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    pub(super) static FAIL_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static FAIL_WATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Backend {
    healthy: std::sync::atomic::AtomicBool,
    inner: FileBackend,
    file: File,
    id: Identity,
    reads: Reads,
}

impl fmt::Debug for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BlockReadFileBackend")
    }
}

pub(super) fn open(
    path: &Path,
    key: &IntegrityKey,
    reads: Reads,
) -> Result<Database, DatabaseError> {
    let key_tag = key.mac(b"postfiat.local.block-read-cache", &[]);
    let slot = IDLE.lock().unwrap_or_else(|e| e.into_inner()).take();
    // A fork inherits file descriptions, and flock is shared by dup. A child
    // must open its own description before it can acquire a writer lease.
    if let Some(old) = slot.filter(|idle| idle.owner_pid == std::process::id()) {
        if let Ok(current) = fs::metadata(path) {
            if old.id == (current.dev(), current.ino(), key_tag) {
                // Reacquire using the pinned file description. This avoids
                // confusing our own open with another process opening the DB.
                let inner = FileBackend::new(old.file.try_clone()?)?;
                if clean(&old.watch)
                    && fs::metadata(path).is_ok_and(|m| (m.dev(), m.ino()) == (old.id.0, old.id.1))
                {
                    *reads.lock().unwrap_or_else(|e| e.into_inner()) =
                        old.reads.lock().unwrap_or_else(|e| e.into_inner()).take();
                    return Database::builder().create_with_backend(Backend {
                        healthy: true.into(),
                        inner,
                        file: old.file,
                        id: old.id,
                        reads,
                    });
                }
                inner.close()?;
            }
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    if !local_watchable_filesystem(&file) {
        return Database::builder().create_file(file);
    }
    let inner = FileBackend::new(file.try_clone()?)?;
    let stat = file.metadata()?;
    let id = (stat.dev(), stat.ino(), key_tag);
    Database::builder().create_with_backend(Backend {
        healthy: true.into(),
        inner,
        file,
        id,
        reads,
    })
}

fn local_watchable_filesystem(file: &File) -> bool {
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: fstatfs initializes info on success.
    unsafe {
        libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) == 0
            && matches!(
                info.assume_init().f_type,
                libc::EXT4_SUPER_MAGIC
                    | libc::XFS_SUPER_MAGIC
                    | libc::TMPFS_MAGIC
                    | libc::BTRFS_SUPER_MAGIC
            )
    }
}

fn clean(watch: &OwnedFd) -> bool {
    let mut status = libc::pollfd {
        fd: watch.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one initialized pollfd, valid for this nonblocking call.
    unsafe { libc::poll(&mut status, 1, 0) == 0 }
}

fn watch(file: &File) -> Option<OwnedFd> {
    #[cfg(test)]
    if FAIL_WATCH.take() {
        return None;
    }
    // Watch the actual locked inode, even if its pathname moved.
    let path = std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
    // SAFETY: both calls borrow valid arguments. We own the returned descriptor.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mask = libc::IN_OPEN
            | libc::IN_CLOSE_WRITE
            | libc::IN_MODIFY
            | libc::IN_ATTRIB
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF;
        (libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) >= 0).then_some(fd)
    }
}

impl Backend {
    fn checked<T>(&self, result: io::Result<T>) -> io::Result<T> {
        if result.is_err() {
            self.healthy.store(false, Ordering::Release);
        }
        result
    }
}

impl StorageBackend for Backend {
    fn len(&self) -> io::Result<u64> {
        self.checked(self.inner.len())
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.checked(self.inner.read(offset, out))
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.checked(self.inner.set_len(len))
    }
    fn sync_data(&self) -> io::Result<()> {
        #[cfg(test)]
        if FAIL_SYNC.take() {
            return self.checked(Err(io::Error::other("injected backend sync error")));
        }
        self.checked(self.inner.sync_data())
    }
    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.checked(self.inner.write(offset, data))
    }

    fn close(&self) -> io::Result<()> {
        // Do not expose a duplicate of this *open file description*
        // until FileBackend has unlocked it: flock is shared by dup().
        let mut slot = IDLE.lock().unwrap_or_else(|e| e.into_inner());
        let idle = if self.healthy.load(Ordering::Acquire)
            && self
                .reads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
        {
            watch(&self.file)
                .zip(self.file.try_clone().ok())
                .map(|(watch, file)| Idle {
                    owner_pid: std::process::id(),
                    id: self.id,
                    file,
                    watch,
                    reads: Arc::clone(&self.reads),
                })
        } else {
            None
        };
        self.inner.close()?;
        if idle.is_some() {
            *slot = idle;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn assert_io_failure_prevents_handoff(store: &TransactionalStore) {
    // Use a separate file descriptor so an out-of-range read goes through
    // the real FileBackend without disturbing the redb transaction.
    let path = store.database_path.with_extension("backend-test");
    let file = File::create_new(path).unwrap();
    let stat = file.metadata().unwrap();
    let backend = Backend {
        healthy: true.into(),
        inner: FileBackend::new(file.try_clone().unwrap()).unwrap(),
        file,
        id: (stat.dev(), stat.ino(), [0; MAC_BYTES]),
        reads: Arc::clone(&store.block_reads),
    };
    assert!(backend.reads.lock().unwrap().is_some());
    assert!(backend.read(0, &mut [0]).is_err());
    assert!(!backend.healthy.load(Ordering::Acquire));
    backend.close().unwrap();
    assert!(IDLE
        .lock()
        .unwrap()
        .as_ref()
        .is_none_or(|slot| slot.id != backend.id));
}
