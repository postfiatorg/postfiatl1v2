use super::*;

/// Live writable handles whose generation pointer binding was validated when
/// they were acquired, keyed by node data directory. An entry is reused only
/// while its handle is open, so the binding is re-validated on the next open.
static VALIDATED_HANDLES: OnceLock<Mutex<HashMap<PathBuf, Weak<TransactionalStore>>>> =
    OnceLock::new();

fn validated_handle(data_dir: &Path) -> Option<Arc<TransactionalStore>> {
    VALIDATED_HANDLES
        .get()?
        .lock()
        .ok()?
        .get(data_dir)
        .and_then(Weak::upgrade)
}

fn remember_validated_handle(data_dir: &Path, store: &Arc<TransactionalStore>) {
    if let Ok(mut handles) = VALIDATED_HANDLES.get_or_init(Default::default).lock() {
        handles.retain(|_, handle| handle.strong_count() > 0);
        handles.insert(data_dir.to_path_buf(), Arc::downgrade(store));
    }
}

fn forget_validated_handle(data_dir: &Path) {
    if let Some(Ok(mut handles)) = VALIDATED_HANDLES.get().map(Mutex::lock) {
        handles.remove(data_dir);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransactionalGenerationPointerV1 {
    pub schema: String,
    pub generation: String,
    pub database_directory: PathBuf,
    pub database_file: String,
    pub migration_packet_root: String,
}

#[derive(Debug, Serialize)]
pub struct GenerationVerificationReport {
    pub schema: &'static str,
    pub previous_full_verification_height: Option<u64>,
    pub metadata: TransactionalStoreMetaV1,
    pub verification: LogicalIntegrityReport,
}

/// The node-local read summary (`postfiat-node`'s `rpc_read_summary.v1`). It
/// is derived from the store meta; a tool that changes the meta outside a
/// block commit removes it.
pub const RPC_READ_SUMMARY_FILE: &str = "rpc_read_summary.v1";

/// Removes `data_dir`'s read summary and flushes the removal; a missing
/// summary is not an error, but its directory is still flushed: an earlier
/// attempt may have removed it and then failed to flush, and no attempt
/// returns before the removal is durable.
pub fn remove_rpc_read_summary(data_dir: &Path) -> io::Result<()> {
    let path = data_dir.join(RPC_READ_SUMMARY_FILE);
    match std::fs::remove_file(&path) {
        // The directory flush is Unix-only, as for every other removal here.
        Ok(()) => crate::sync_parent_dir(&path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => crate::sync_parent_dir(&path),
        Err(error) => Err(error),
    }
}

#[cfg(feature = "ledger-engine")]
impl TransactionalStore {
    fn bind_node_directory(&self, data_dir: &Path) -> StorageResult<()> {
        let root = fs::canonicalize(data_dir).map_err(database_error)?;
        if self.node_directory.get_or_init(|| root.clone()) != &root {
            return Err(database_error("checkpoint format node directory differs"));
        }
        Ok(())
    }
}

/// Run the authenticated logical scan using an existing generation and its node-local
/// key. Opening for maintenance must never initialize a missing key or redb database.
pub fn verify_existing_generation(
    data_dir: &Path,
    expected_chain_id: &str,
    expected_genesis_hash: &str,
) -> io::Result<GenerationVerificationReport> {
    let node = NodeStore::try_new_read_only(data_dir)?;
    let genesis = node.read_genesis()?;
    let genesis_hash = crate::integrity::to_hex(&crate::integrity::legacy_checksum(
        b"postfiat.genesis.v1",
        genesis.to_json().map_err(crate::invalid_data)?.as_bytes(),
    ));
    if genesis.chain_id != expected_chain_id || genesis_hash != expected_genesis_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected node chain id or genesis hash",
        ));
    }
    if !node.storage_backend_mode()?.is_transactional() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "selected backend is not transactional",
        ));
    }
    if node.read_ordered_commit_journal_raw()?.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ordered commit recovery is pending",
        ));
    }
    let pointer = node.transactional_generation_pointer()?;
    let directory = pointer
        .as_ref()
        .map_or(data_dir, |pointer| &pointer.database_directory);
    let database =
        lease::acquire_transactional_store(directory, node.integrity_key.clone(), false)?;
    #[cfg(feature = "ledger-engine")]
    database.bind_node_directory(data_dir)?;
    let before = database.meta()?;
    if let Some(pointer) = &pointer {
        validate_generation_pointer_binding(pointer, &before)?;
    }
    if before.chain_id != genesis.chain_id
        || before.genesis_hash != genesis_hash
        || before.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected transactional chain, genesis or protocol",
        ));
    }
    // The node's read summary carries the meta this scan changes; readers
    // fall back to the store until the next commit writes a new one.
    remove_rpc_read_summary(data_dir)?;
    let verification = database.verify_and_mark_full_integrity()?;
    let metadata = database.meta()?;
    if metadata.last_full_verification_height != Some(verification.finalized_height)
        || metadata.finalized_height != verification.finalized_height
        || metadata.migration_packet_root != before.migration_packet_root
        || metadata.generation != before.generation
        || node.transactional_generation_pointer()? != pointer
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "verified tip or selected generation changed",
        ));
    }
    Ok(GenerationVerificationReport {
        schema: "postfiat-storage-generation-verification-v1",
        previous_full_verification_height: before.last_full_verification_height,
        metadata,
        verification,
    })
}

impl NodeStore {
    #[cfg(feature = "ledger-engine")]
    pub fn published_transactional_meta(data_dir: &Path) -> io::Result<TransactionalStoreMetaV1> {
        if let Some(held) = validated_handle(data_dir) {
            return Ok(held.meta()?);
        }
        let reader = Self::try_new_read_only(data_dir)?;
        let budget = lease::writer_lease_deadline();
        let deadline = std::time::Instant::now().checked_add(budget);
        let mut backoff = std::time::Duration::from_millis(5);
        loop {
            match reader.transactional_store() {
                Ok(store) => return Ok(store.meta()?),
                Err(error) if error.is_database_contention() => {
                    // A local writer may have finished binding its generation while we opened.
                    if let Some(held) = validated_handle(data_dir) {
                        return Ok(held.meta()?);
                    }
                    let sleep_for = match deadline {
                        Some(deadline) => {
                            let remaining =
                                deadline.saturating_duration_since(std::time::Instant::now());
                            if remaining.is_zero() {
                                return Err(StorageError::new(
                                    StorageErrorCode::WriterBusy,
                                    "publication read deadline exhausted",
                                )
                                .into());
                            }
                            remaining.min(backoff)
                        }
                        None => backoff,
                    };
                    std::thread::sleep(sleep_for);
                    backoff = (backoff * 2).min(std::time::Duration::from_millis(50));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub fn open_transactional_store(&self) -> StorageResult<TransactionalStore> {
        let directory = self
            .transactional_database_directory()
            .map_err(|error| StorageError::new(StorageErrorCode::Database, error.to_string()))?;
        let store = if self.read_only {
            TransactionalStore::open_read_only_with_integrity_key(
                &directory,
                self.integrity_key.clone(),
            )
        } else {
            TransactionalStore::open_with_integrity_key(&directory, self.integrity_key.clone())
        }?;
        #[cfg(feature = "ledger-engine")]
        store.bind_node_directory(&self.data_dir)?;
        Ok(store)
    }

    pub fn open_transactional_store_at(
        &self,
        database_directory: impl AsRef<Path>,
    ) -> StorageResult<TransactionalStore> {
        self.ensure_writable()
            .map_err(|error| StorageError::new(StorageErrorCode::Database, error.to_string()))?;
        TransactionalStore::open_with_integrity_key(
            database_directory.as_ref(),
            self.integrity_key.clone(),
        )
    }

    pub fn open_transactional_store_read_only_at(
        &self,
        database_directory: impl AsRef<Path>,
    ) -> StorageResult<TransactionalStore> {
        TransactionalStore::open_read_only_with_integrity_key(
            database_directory.as_ref(),
            self.integrity_key.clone(),
        )
    }

    pub fn transactional_generation_pointer(
        &self,
    ) -> io::Result<Option<TransactionalGenerationPointerV1>> {
        let path = self.data_dir.join(TRANSACTIONAL_GENERATION_POINTER_FILE);
        let pointer = match self.read_json(path) {
            Ok(pointer) => pointer,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        validate_generation_pointer(&pointer)?;
        Ok(Some(pointer))
    }

    pub fn publish_transactional_generation(
        &self,
        database_directory: impl AsRef<Path>,
        migration_packet_root: &str,
    ) -> io::Result<TransactionalGenerationPointerV1> {
        self.ensure_writable()?;
        let canonical_directory = fs::canonicalize(database_directory.as_ref())?;
        let store = TransactionalStore::open_with_integrity_key(
            &canonical_directory,
            self.integrity_key.clone(),
        )?;
        let meta = store.meta()?;
        if meta.migration_packet_root.as_deref() != Some(migration_packet_root)
            || meta.verifier_version.as_deref() != Some(TRANSACTIONAL_VERIFIER_VERSION)
            || meta.last_full_verification_height != Some(meta.finalized_height)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transactional generation is not fully verified for the requested migration packet",
            ));
        }
        drop(store);
        let pointer = TransactionalGenerationPointerV1 {
            schema: TRANSACTIONAL_GENERATION_POINTER_SCHEMA.to_owned(),
            generation: meta.generation,
            database_directory: canonical_directory,
            database_file: TRANSACTIONAL_DATABASE_FILE.to_owned(),
            migration_packet_root: migration_packet_root.to_owned(),
        };
        validate_generation_pointer(&pointer)?;
        forget_validated_handle(&self.data_dir);
        self.write_json(
            self.data_dir.join(TRANSACTIONAL_GENERATION_POINTER_FILE),
            &pointer,
        )?;
        Ok(pointer)
    }

    /// Rebind an authenticated generation pointer for an imminent atomic move
    /// of the entire data directory. The future directory must be absolute,
    /// and the current generation must be contained inside this store.
    ///
    /// After this returns, the current directory's pointer intentionally names
    /// the future location. The caller must either atomically rename the whole
    /// directory into that location or discard the unpublished directory.
    pub fn prepare_transactional_generation_for_data_dir_move(
        &self,
        future_data_dir: impl AsRef<Path>,
    ) -> io::Result<()> {
        let Some(pointer) = self.transactional_generation_pointer()? else {
            return Ok(());
        };
        let future_data_dir = future_data_dir.as_ref();
        if !future_data_dir.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "future transactional data directory must be absolute",
            ));
        }
        let current_data_dir = fs::canonicalize(&self.data_dir)?;
        let relative_generation = pointer
            .database_directory
            .strip_prefix(&current_data_dir)
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transactional generation is outside the data directory being moved",
                )
            })?;
        if relative_generation.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transactional generation must be a child of the data directory being moved",
            ));
        }
        let store = self.transactional_store()?;
        validate_generation_pointer_binding(&pointer, &store.meta()?)?;
        drop(store);

        let relocated = TransactionalGenerationPointerV1 {
            database_directory: future_data_dir.join(relative_generation),
            ..pointer
        };
        validate_generation_pointer_shape(&relocated)?;
        forget_validated_handle(&self.data_dir);
        self.write_json(
            self.data_dir.join(TRANSACTIONAL_GENERATION_POINTER_FILE),
            &relocated,
        )
    }

    /// Acquire the shared database handle for this node store under the
    /// bounded writer lease.
    ///
    /// The returned `Arc` is the lease: concurrent callers inside one process
    /// share a single live handle, and when the last caller drops its `Arc`
    /// the database closes and the file lock is released for the other
    /// service. Callers must not store the handle beyond the operation that
    /// acquired it. `redb` permits no cross-process sharing at all (a writer
    /// excludes read-only opens too), so holding an idle handle starves the
    /// sibling `transport-validator-serve`/`rpc-serve` process; that is the
    /// exact defect that stopped the 2026-08-30 storage canary.
    ///
    /// While a writable handle is open, later lookups reuse it and its
    /// validated pointer binding without reading the pointer file again.
    pub fn transactional_store(&self) -> StorageResult<Arc<TransactionalStore>> {
        if let Some(store) = self.live_transactional_store() {
            return Ok(store);
        }
        let pointer = self.transactional_generation_pointer().map_err(|error| {
            StorageError::new(StorageErrorCode::IntegrityFailure, error.to_string())
        })?;
        let directory = pointer
            .as_ref()
            .map(|pointer| pointer.database_directory.clone())
            .unwrap_or_else(|| self.data_dir.clone());
        let store = if self.read_only {
            Arc::new(TransactionalStore::open_read_only_with_integrity_key(
                &directory,
                self.integrity_key.clone(),
            )?)
        } else {
            #[cfg(debug_assertions)]
            if directory.join(TRANSACTIONAL_DATABASE_FILE).exists()
                && !super::lease::shared_store_is_open(&directory)
            {
                crate::lock_order::assert_lease_before_commit_lock(&self.data_dir);
            }
            shared_transactional_store(&directory, self.integrity_key.clone())?
        };
        #[cfg(feature = "ledger-engine")]
        store.bind_node_directory(&self.data_dir)?;
        if let Some(pointer) = pointer.as_ref() {
            validate_generation_pointer_binding(
                pointer,
                store.engine_recovery_snapshot()?.0.meta(),
            )?;
        }
        if !self.read_only {
            remember_validated_handle(&self.data_dir, &store);
        }
        Ok(store)
    }

    /// Hold the database open for one consensus operation (STO-07).
    ///
    /// Every store lookup made while the returned lease is alive reuses its
    /// handle and validated pointer binding; dropping it closes the database
    /// so the sibling service can open it between operations. Returns `None`
    /// for read-only or non-transactional stores and when no database exists.
    /// It adds no failure mode: a pointer or binding error is left to the
    /// lookups that already report it, and only `storage_writer_busy` fails.
    pub fn transactional_store_lease(&self) -> io::Result<Option<Arc<TransactionalStore>>> {
        if self.read_only
            || !matches!(self.storage_backend_mode(), Ok(mode) if mode.is_transactional())
        {
            return Ok(None);
        }
        if let Some(store) = self.live_transactional_store() {
            return Ok(Some(store));
        }
        match self.transactional_database_directory() {
            Ok(directory) if directory.join(TRANSACTIONAL_DATABASE_FILE).exists() => {}
            _ => return Ok(None),
        }
        match self.transactional_store() {
            Ok(store) => Ok(Some(store)),
            Err(error) if error.code() == StorageErrorCode::WriterBusy => Err(error.into()),
            Err(_) => Ok(None),
        }
    }

    /// Snapshot the already validated handle held by this process for an
    /// operation. A sibling reader must never open or retain a writer lease
    /// on an idle validator. Before activation, the legacy store is authoritative.
    pub fn held_transactional_read_snapshot(
        &self,
    ) -> StorageResult<Option<TransactionalReadSnapshot>> {
        let Some(store) = self.live_transactional_store() else {
            return Ok(None);
        };
        // The snapshot keeps the validator's handle open for the whole read.
        let snapshot = store.read_snapshot_holding()?;
        let meta = snapshot.meta();
        Ok(meta
            .scheduled_activation_height
            .is_some_and(|height| meta.finalized_height >= height)
            .then_some(snapshot))
    }

    fn live_transactional_store(&self) -> Option<Arc<TransactionalStore>> {
        (!self.read_only)
            .then(|| validated_handle(&self.data_dir))
            .flatten()
    }

    /// The store [`Self::transactional_storage_configured`] opens, in any
    /// backend mode, or `None` when the database file does not exist. Held
    /// before `.ordered-commit.lock` by callers whose work under the lock
    /// asks `transactional_storage_configured` in a mode where
    /// [`Self::transactional_store_lease`] returns `None`.
    /// `None` for a read-only store, as [`Self::transactional_store_lease`].
    pub fn configured_transactional_store(&self) -> io::Result<Option<Arc<TransactionalStore>>> {
        if self.read_only {
            return Ok(None);
        }
        if let Some(store) = self.live_transactional_store() {
            return Ok(Some(store));
        }
        let directory = self.transactional_database_directory()?;
        if !directory.join(TRANSACTIONAL_DATABASE_FILE).exists() {
            return Ok(None);
        }
        Ok(Some(self.transactional_store()?))
    }

    pub fn transactional_storage_configured(&self) -> io::Result<bool> {
        if let Some(store) = self.live_transactional_store() {
            store.meta()?;
            return Ok(true);
        }
        let directory = self.transactional_database_directory()?;
        if !directory.join(TRANSACTIONAL_DATABASE_FILE).exists() {
            return Ok(false);
        }
        self.transactional_store()?.meta()?;
        Ok(true)
    }

    pub fn transactional_storage_active(&self) -> io::Result<bool> {
        Ok(self.active_transactional_meta()?.is_some())
    }

    pub(crate) fn active_transactional_meta(&self) -> io::Result<Option<TransactionalStoreMetaV1>> {
        if !self.storage_backend_mode()?.is_transactional() {
            return Ok(None);
        }
        let meta = match self.live_transactional_store() {
            Some(store) => store.meta()?,
            None => {
                let directory = self.transactional_database_directory()?;
                if !directory.join(TRANSACTIONAL_DATABASE_FILE).exists() {
                    return Ok(None);
                }
                self.transactional_store()?.meta()?
            }
        };
        let Some(activation_height) = meta.scheduled_activation_height else {
            return Ok(None);
        };
        Ok((meta.finalized_height >= activation_height).then_some(meta))
    }

    fn transactional_database_directory(&self) -> io::Result<PathBuf> {
        Ok(self
            .transactional_generation_pointer()?
            .map(|pointer| pointer.database_directory)
            .unwrap_or_else(|| self.data_dir.clone()))
    }
}

fn validate_generation_pointer(pointer: &TransactionalGenerationPointerV1) -> io::Result<()> {
    validate_generation_pointer_shape(pointer)?;
    if !pointer
        .database_directory
        .join(TRANSACTIONAL_DATABASE_FILE)
        .is_file()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transactional generation pointer is invalid or stale",
        ));
    }
    Ok(())
}

fn validate_generation_pointer_shape(pointer: &TransactionalGenerationPointerV1) -> io::Result<()> {
    if pointer.schema != TRANSACTIONAL_GENERATION_POINTER_SCHEMA
        || pointer.generation != TRANSACTIONAL_GENERATION
        || pointer.database_file != TRANSACTIONAL_DATABASE_FILE
        || !pointer.database_directory.is_absolute()
        || pointer.migration_packet_root.len() != 96
        || !pointer
            .migration_packet_root
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transactional generation pointer is invalid or stale",
        ));
    }
    Ok(())
}

fn validate_generation_pointer_binding(
    pointer: &TransactionalGenerationPointerV1,
    meta: &TransactionalStoreMetaV1,
) -> StorageResult<()> {
    if meta.generation != pointer.generation
        || meta.migration_packet_root.as_deref() != Some(pointer.migration_packet_root.as_str())
        || meta.verifier_version.as_deref() != Some(TRANSACTIONAL_VERIFIER_VERSION)
        || meta.last_full_verification_height.is_none()
    {
        return Err(StorageError::new(
            StorageErrorCode::IntegrityFailure,
            "published transactional generation does not match its authenticated pointer binding",
        ));
    }
    Ok(())
}
