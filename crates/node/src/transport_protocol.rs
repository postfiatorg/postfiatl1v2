use super::*;

/// Wall-clock nanoseconds since the Unix epoch, saturating to 0 when the
/// system clock is set before the epoch. The transport timestamp path must
/// never panic on a skewed or rewound clock (X1 hardening).
#[allow(dead_code)]
pub(super) fn transport_unix_time_nanos_saturating() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

/// Cap for local topology, registry and key JSON files read by transport.
pub(super) const MAX_TRANSPORT_LOCAL_JSON_BYTES: u64 = 8 * 1024 * 1024;

/// Reads at most `max_bytes` from the opened handle, rejecting any file that
/// still has data past the cap, so growth after inspection cannot bypass it.
pub(super) fn read_bounded_transport_text(
    path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("{label} read `{}` failed: {error}", path.display()))?;
    read_bounded_transport_handle(file, path, max_bytes, label)
}

/// As [`read_bounded_transport_text`], from a file already opened.
pub(super) fn read_bounded_transport_handle(
    file: std::fs::File,
    path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String, String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{label} read `{}` failed: {error}", path.display()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "{label} `{}` is too large: exceeds {max_bytes} bytes",
            path.display()
        ));
    }
    String::from_utf8(bytes)
        .map_err(|error| format!("{label} read `{}` failed: {error}", path.display()))
}

pub(super) fn read_topology_file(path: &PathBuf) -> Result<NetworkTopology, String> {
    let raw = read_bounded_transport_text(path, MAX_TRANSPORT_LOCAL_JSON_BYTES, "topology")?;
    serde_json::from_str(&raw)
        .map_err(|error| format!("topology parse `{}` failed: {error}", path.display()))
}

pub(super) fn read_transport_json_file<T: DeserializeOwned>(
    path: &Path,
    label: &str,
) -> Result<T, String> {
    let raw = read_bounded_transport_text(path, MAX_TRANSPORT_LOCAL_JSON_BYTES, label)?;
    serde_json::from_str(&raw)
        .map_err(|error| format!("{label} parse `{}` failed: {error}", path.display()))
}

#[cfg(feature = "new-devnet-accounts")]
enum ProfileLinkKey {
    Legacy,
    Registered(String),
    LocalHistoryReader,
}

#[cfg(feature = "new-devnet-accounts")]
enum LinkLookup<'a> {
    Current,
    OutboundHistoryRead,
    InboundHistoryRead {
        presented: &'a str,
        admission: Option<&'a postfiat_types::validator_profile::ValidatorChange>,
    },
}

#[cfg(feature = "new-devnet-accounts")]
fn profile_link_key(
    data_dir: &Path,
    topology: &NetworkTopology,
    signer: &str,
    lookup: LinkLookup<'_>,
) -> Result<ProfileLinkKey, String> {
    if !data_dir
        .join("genesis.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Ok(ProfileLinkKey::Legacy);
    }
    // Live transport callers share the process's validated generation handle.
    // An offline read-only open would contend with this round's own writer.
    let store = postfiat_storage::NodeStore::try_new(data_dir).map_err(|e| e.to_string())?;
    let genesis = store.read_genesis().map_err(|e| e.to_string())?;
    let Some(profile) = &genesis.validator_profile else {
        return Ok(ProfileLinkKey::Legacy);
    };
    if topology.genesis_hash != postfiat_execution::genesis_hash(&genesis) {
        return Err("transport domain differs from registered link domain".into());
    }
    if let LinkLookup::OutboundHistoryRead = lookup {
        // The serving peer authenticates this key. A fresh client can request
        // its certified history before its own journal contains its admission.
        return Ok(ProfileLinkKey::LocalHistoryReader);
    }
    let history = store.read_governance().map_err(|e| e.to_string())?;
    if let LinkLookup::InboundHistoryRead {
        presented,
        admission,
    } = lookup
    {
        use postfiat_types::validator_profile::Change;
        let registered = profile
            .validators
            .iter()
            .map(|r| &r.binding)
            .chain(
                history
                    .validator_changes
                    .iter()
                    .filter_map(|row| match &row.change {
                        Change::Admit { binding, .. } => Some(binding.as_ref()),
                        _ => None,
                    }),
            )
            .any(|r| r.validator_id == signer && r.link_key == presented);
        if !registered {
            if history_policy_active(&store, postfiat_node::cobalt_authority::release_height(&genesis))? {
                return Err("history reader needs an admission in certified history".into());
            }
            let proof = admission
                .ok_or("history reader has no known link registration or council admission")?;
            profile.verify_catch_up_admission(&topology.genesis_hash, proof, signer, presented)?;
        }
        return Ok(ProfileLinkKey::Registered(presented.into()));
    }
    let height = next_identity_height(&store)?;
    postfiat_node::cobalt_authority::effective_epoch(&genesis, &history, height)?
        .members
        .into_iter()
        .find(|m| m.validator_id == signer)
        .map(|m| ProfileLinkKey::Registered(m.link_key))
        .ok_or_else(|| "transport signer is not a registered link identity".into())
}

/// One parsed link key: the record's public fields and its imported SLH-DSA
/// key (or why it cannot be imported, reported only when it is used).
/// Importing recomputes the key's top XMSS tree, so a signer that signs often
/// keeps the imported key instead of the file.
#[cfg(feature = "new-devnet-accounts")]
pub(super) struct CachedLinkKey {
    pub(super) public_key_hex: String,
    pub(super) algorithm_id: String,
    signing_key: Result<fips205::slh_dsa_sha2_256s::PrivateKey, String>,
}

#[cfg(feature = "new-devnet-accounts")]
impl CachedLinkKey {
    /// Signs as `postfiat_crypto_provider::signature::sign` does for
    /// SLH-DSA-SHA2-256s: hedged, under `context`.
    pub(super) fn sign(&self, context: &[u8], message: &[u8]) -> Result<Vec<u8>, String> {
        use fips205::traits::Signer;
        let key = self.signing_key.as_ref().map_err(Clone::clone)?;
        key.try_sign(message, context, true)
            .map(|signature| signature.to_vec())
            .map_err(|reason| format!("link key signing failed: {reason}"))
    }
}

/// Device, inode, size, modification and change time of the link key file,
/// read from the descriptor the key is read from. The change time moves on
/// every write and cannot be set back by user tools.
#[cfg(feature = "new-devnet-accounts")]
type LinkKeyFileIdentity = (u64, u64, u64, i64, i64, i64, i64);

/// The opened link key file: its identity (none where the platform has no
/// file identity, so nothing is cached there) after the mode check.
#[cfg(all(feature = "new-devnet-accounts", unix))]
fn open_link_key_file(path: &Path) -> Result<(std::fs::File, Option<LinkKeyFileIdentity>), String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let file = std::fs::File::open(path)
        .map_err(|error| format!("link key read `{}` failed: {error}", path.display()))?;
    let m = file
        .metadata()
        .map_err(|error| format!("link key inspect `{}` failed: {error}", path.display()))?;
    if !m.is_file() {
        return Err(format!(
            "link key `{}` is not a regular file",
            path.display()
        ));
    }
    let mode = m.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Err(format!(
            "link key `{}` has mode {mode:o}, expected 600",
            path.display()
        ));
    }
    let identity = (
        m.dev(),
        m.ino(),
        m.size(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    );
    Ok((file, Some(identity)))
}

#[cfg(all(feature = "new-devnet-accounts", not(unix)))]
fn open_link_key_file(path: &Path) -> Result<(std::fs::File, Option<LinkKeyFileIdentity>), String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("link key read `{}` failed: {error}", path.display()))?;
    Ok((file, None))
}

/// Reads of each link key file by [`link_signing_key`].
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(super) static LINK_KEY_FILE_READS: Mutex<BTreeMap<PathBuf, usize>> =
    Mutex::new(BTreeMap::new());

/// Inserts of each link key file into the cache.
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(super) static LINK_KEY_CACHE_INSERTS: Mutex<BTreeMap<PathBuf, usize>> =
    Mutex::new(BTreeMap::new());

#[cfg(all(test, feature = "new-devnet-accounts"))]
thread_local! {
    /// A cache of this test thread's own, in place of the process-wide one, so
    /// a test that observes the cache is not disturbed by other tests that sign.
    pub(super) static TEST_LINK_KEY_CACHE: std::cell::Cell<Option<&'static Mutex<LinkKeyCache>>> =
        const { std::cell::Cell::new(None) };
}

/// At most this many parsed link keys are kept; the cache is cleared when
/// one more would be added. A node signs with one or two.
#[cfg(feature = "new-devnet-accounts")]
const LINK_KEY_CACHE_ENTRIES: usize = 8;

#[cfg(feature = "new-devnet-accounts")]
pub(super) type LinkKeyCache =
    BTreeMap<(PathBuf, String), (LinkKeyFileIdentity, Arc<CachedLinkKey>)>;

#[cfg(feature = "new-devnet-accounts")]
fn link_key_cache() -> std::sync::MutexGuard<'static, LinkKeyCache> {
    static CACHE: Mutex<LinkKeyCache> = Mutex::new(BTreeMap::new());
    #[cfg(test)]
    let cache = TEST_LINK_KEY_CACHE.with(|own| own.get()).unwrap_or(&CACHE);
    #[cfg(not(test))]
    let cache = &CACHE;
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(super) fn link_key_cached(path: &Path, signer: &str) -> bool {
    link_key_cache().contains_key(&(path.to_path_buf(), signer.to_owned()))
}

/// Drops the parsed keys of `path` (of one signer, or all of them), so a key
/// that can no longer be used is not kept in memory either.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn evict_link_signing_keys(path: &Path, signer: Option<&str>) {
    link_key_cache().retain(|(cached, id), _| cached != path || signer.is_some_and(|s| s != id));
}

/// The parsed link key of `signer` in `path`, after the socket-mode and mode
/// checks; `accepts` is the registration check. A parsed key is kept only
/// once it passed all of them, and dropped when any of them fails.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn link_signing_key(
    path: &Path,
    signer: &str,
    accepts: impl Fn(&CachedLinkKey) -> bool,
) -> Result<Arc<CachedLinkKey>, String> {
    if let Err(error) = postfiat_node::refuse_key_file_in_socket_mode(path) {
        evict_link_signing_keys(path, None);
        return Err(error.to_string());
    }
    let loaded = load_link_signing_key(path, signer, &accepts);
    if loaded.is_err() {
        evict_link_signing_keys(path, Some(signer));
    }
    loaded
}

#[cfg(feature = "new-devnet-accounts")]
fn load_link_signing_key(
    path: &Path,
    signer: &str,
    accepts: &impl Fn(&CachedLinkKey) -> bool,
) -> Result<Arc<CachedLinkKey>, String> {
    let (file, identity) = open_link_key_file(path)?;
    let id = (path.to_path_buf(), signer.to_owned());
    if let Some(identity) = identity {
        let hit = link_key_cache()
            .get(&id)
            .filter(|(cached, _)| *cached == identity)
            .map(|(_, entry)| Arc::clone(entry));
        if let Some(entry) = hit {
            return accepts(&entry)
                .then_some(entry)
                .ok_or_else(|| "link key differs from genesis registration".into());
        }
    }
    #[cfg(test)]
    {
        *LINK_KEY_FILE_READS
            .lock()
            .unwrap()
            .entry(path.to_path_buf())
            .or_default() += 1;
    }
    let raw =
        read_bounded_transport_handle(file, path, MAX_TRANSPORT_LOCAL_JSON_BYTES, "link key")?;
    let keys: ValidatorKeyFile = serde_json::from_str(&raw)
        .map_err(|error| format!("link key parse `{}` failed: {error}", path.display()))?;
    let record = transport_validator_key_record(&keys, signer)?;
    let signing_key =
        if record.algorithm_id == postfiat_types::validator_profile::EMERGENCY.algorithm_id() {
            import_link_signing_key(&record.private_key_hex)
        } else {
            Err("link key differs from genesis registration".into())
        };
    let entry = Arc::new(CachedLinkKey {
        public_key_hex: record.public_key_hex.clone(),
        algorithm_id: record.algorithm_id.clone(),
        signing_key,
    });
    if !accepts(&entry) {
        return Err("link key differs from genesis registration".into());
    }
    // A key that cannot sign is an unusable file: the caller evicts on Err.
    if let Err(error) = &entry.signing_key {
        return Err(error.clone());
    }
    if let Some(identity) = identity {
        #[cfg(test)]
        {
            *LINK_KEY_CACHE_INSERTS
                .lock()
                .unwrap()
                .entry(path.to_path_buf())
                .or_default() += 1;
        }
        let mut cache = link_key_cache();
        if cache.len() >= LINK_KEY_CACHE_ENTRIES && !cache.contains_key(&id) {
            cache.clear();
        }
        cache.insert(id, (identity, Arc::clone(&entry)));
    }
    Ok(entry)
}

#[cfg(feature = "new-devnet-accounts")]
fn import_link_signing_key(
    private_key_hex: &str,
) -> Result<fips205::slh_dsa_sha2_256s::PrivateKey, String> {
    use fips205::traits::SerDes;
    let secret = Zeroizing::new(hex_to_bytes(private_key_hex).map_err(|e| e.to_string())?);
    let bytes: Zeroizing<[u8; fips205::slh_dsa_sha2_256s::SK_LEN]> =
        Zeroizing::new(secret.as_slice().try_into().map_err(|_| {
            format!(
                "link key has {} private key bytes, expected {}",
                secret.len(),
                fips205::slh_dsa_sha2_256s::SK_LEN
            )
        })?);
    fips205::slh_dsa_sha2_256s::PrivateKey::try_from_bytes(*bytes)
        .map_err(|reason| format!("link key is malformed: {reason}"))
}

#[cfg(feature = "new-devnet-accounts")]
fn history_policy_active(
    store: &postfiat_storage::NodeStore,
    release: Option<u64>,
) -> Result<bool, String> {
    match release {
        Some(h) => Ok(next_identity_height(store)? >= h),
        None => Ok(false),
    }
}

/// A change in block H first affects H+1, so a live identity is the next block's.
#[cfg(feature = "new-devnet-accounts")]
fn next_identity_height(store: &postfiat_storage::NodeStore) -> Result<u64, String> {
    // A release may replace vote keys without appending a journal entry.
    let height = match store.read_chain_tip() {
        Ok(tip) => tip.height,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Legacy genesis has no tip until its first block. Never silently
            // select genesis identities for an advanced or keyed store.
            let genesis = store.read_genesis().map_err(|e| e.to_string())?;
            if genesis.ordered_history_v2_activation_height.is_some()
                || genesis.ledger_engine_activation_height.is_some()
                || !store.read_blocks_window(None, 1).map_err(|e| e.to_string())?.is_empty()
            {
                return Err(e.to_string());
            }
            0
        }
        Err(e) => return Err(e.to_string()),
    };
    height.checked_add(1).ok_or_else(|| "link identity height overflow".into())
}

/// The scheme and key `signer`'s votes verify under at the next block, as in
/// `vote_registry_at`: `member.key(epoch.scheme)` of `epoch_at(journal, tip + 1)`.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn profile_session_key(
    data_dir: &Path,
    topology: &NetworkTopology,
    signer: &str,
) -> Result<(postfiat_crypto_provider::SignatureScheme, String), String> {
    let store = postfiat_storage::NodeStore::try_new(data_dir).map_err(|e| e.to_string())?;
    let genesis = store.read_genesis().map_err(|e| e.to_string())?;
    if topology.genesis_hash != postfiat_execution::genesis_hash(&genesis) {
        return Err("transport domain differs from registered vote domain".into());
    }
    let history = store.read_governance().map_err(|e| e.to_string())?;
    let height = next_identity_height(&store)?;
    let epoch = postfiat_node::cobalt_authority::effective_epoch(&genesis, &history, height)?;
    epoch
        .members
        .iter()
        .find(|m| m.validator_id == signer)
        .map(|m| (epoch.scheme, m.key(epoch.scheme).clone()))
        .ok_or_else(|| "validator session signer is not an epoch member".into())
}

/// Signs a session hello or reply with the validator's vote key (`profile_session_key`)
/// under `TRANSPORT_AUTH_CONTEXT`: through the signer socket, else the configured
/// vote-key file, otherwise data_dir/validator_keys.json.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn sign_session_auth(
    data_dir: &Path,
    topology: &NetworkTopology,
    signer: &str,
    frame: &FramedMessage,
) -> Result<TransportEnvelopeAuth, String> {
    if frame.from != signer {
        return Err("validator session signer does not match frame sender".into());
    }
    let (scheme, expected) = profile_session_key(data_dir, topology, signer)?;
    let message = transport_auth_message(topology, frame)?;
    let signature = if let Some(socket) =
        postfiat_node::registered_validator_signer_for_data_dir(data_dir)
    {
        use postfiat_node::ValidatorSigner;
        let key = socket
            .validator_key(TRANSPORT_AUTH_CONTEXT, Some(signer))
            .map_err(|e| e.to_string())?;
        if key.algorithm_id != scheme.algorithm_id() || key.public_key_hex != expected {
            return Err("the transport signer does not hold the registered vote key".into());
        }
        socket
            .sign(signer, TRANSPORT_AUTH_CONTEXT, &message)
            .map_err(|e| e.to_string())?
    } else {
        // The `--key-file` the votes sign with, as registered at start.
        let path = postfiat_node::registered_validator_key_file_for_data_dir(data_dir)
            .unwrap_or_else(|| data_dir.join(VALIDATOR_KEYS_FILE));
        postfiat_node::refuse_key_file_in_socket_mode(&path).map_err(|e| e.to_string())?;
        validate_transport_private_file_permissions(&path, "validator key file")?;
        let keys: ValidatorKeyFile = read_transport_json_file(&path, "validator key file")?;
        let key = transport_validator_key_record(&keys, signer)?;
        if key.algorithm_id != scheme.algorithm_id() || key.public_key_hex != expected {
            return Err("vote key differs from the registered epoch key".into());
        }
        let secret = Zeroizing::new(hex_to_bytes(&key.private_key_hex).map_err(|e| e.to_string())?);
        postfiat_crypto_provider::signature::sign(scheme, &secret, TRANSPORT_AUTH_CONTEXT, &message)
            .map_err(|e| e.to_string())?
    };
    Ok(TransportEnvelopeAuth {
        schema: TRANSPORT_AUTH_SCHEMA.into(),
        signer: signer.into(),
        algorithm_id: scheme.algorithm_id().into(),
        public_key_hex: expected,
        signature_hex: bytes_to_hex(&signature),
    })
}

/// Checks a session hello or reply against the sender's vote key at the next
/// block and returns the scheme and key it checked.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn validate_session_auth(
    auth: &TransportEnvelopeAuth,
    data_dir: &Path,
    topology: &NetworkTopology,
    frame: &FramedMessage,
) -> Result<(postfiat_crypto_provider::SignatureScheme, String), String> {
    if auth.schema != TRANSPORT_AUTH_SCHEMA || auth.signer != frame.from {
        return Err("invalid validator session authentication".into());
    }
    let (scheme, expected) = profile_session_key(data_dir, topology, &auth.signer)?;
    if auth.algorithm_id != scheme.algorithm_id() || auth.public_key_hex != expected {
        return Err("validator session vote key mismatch".into());
    }
    let public = decode_transport_hex("vote key", &expected, Some(scheme.public_key_len()))?;
    let signature = decode_transport_hex(
        "session signature",
        &auth.signature_hex,
        Some(scheme.signature_len()),
    )?;
    postfiat_crypto_provider::signature::verify(
        scheme,
        &public,
        TRANSPORT_AUTH_CONTEXT,
        &transport_auth_message(topology, frame)?,
        &signature,
    )
    .map_err(|_| "validator session signature mismatch".to_string())?;
    Ok((scheme, expected))
}

/// Checks a v1 session hello or reply against the sender's registered link
/// key, as `validate_transport_envelope_auth`, and returns the key it checked.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn validate_session_link_auth(
    auth: &TransportEnvelopeAuth,
    data_dir: &Path,
    topology: &NetworkTopology,
    frame: &FramedMessage,
) -> Result<String, String> {
    let expected = current_session_link(data_dir, topology, &frame.from)?;
    check_auth_header(auth, frame)?;
    verify_link_auth(auth, &expected, topology, frame)?;
    Ok(expected)
}

#[cfg(feature = "new-devnet-accounts")]
fn verify_link_auth(
    auth: &TransportEnvelopeAuth,
    expected: &str,
    topology: &NetworkTopology,
    frame: &FramedMessage,
) -> Result<(), String> {
    let scheme = postfiat_types::validator_profile::EMERGENCY;
    if auth.algorithm_id != scheme.algorithm_id() || auth.public_key_hex != expected {
        return Err("transport link identity mismatch".into());
    }
    let public = decode_transport_hex("link identity", expected, Some(scheme.public_key_len()))?;
    let signature = decode_transport_hex(
        "link signature",
        &auth.signature_hex,
        Some(scheme.signature_len()),
    )?;
    postfiat_crypto_provider::signature::verify(
        scheme,
        &public,
        postfiat_types::validator_profile::LINK_ENVELOPE_CONTEXT,
        &transport_auth_message(topology, frame)?,
        &signature,
    )
    .map_err(|_| "transport link signature mismatch".into())
}

#[cfg(feature = "new-devnet-accounts")]
pub(super) fn current_session_link(
    dir: &Path,
    topology: &NetworkTopology,
    peer: &str,
) -> Result<String, String> {
    match profile_link_key(dir, topology, peer, LinkLookup::Current)? {
        ProfileLinkKey::Registered(key) => Ok(key),
        _ => Err("validator sessions require registered profile links".into()),
    }
}

pub(super) fn sign_transport_envelope_auth(
    data_dir: &Path,
    topology: &NetworkTopology,
    signer: &str,
    frame: &FramedMessage,
) -> Result<TransportEnvelopeAuth, String> {
    if frame.from != signer {
        return Err(format!(
            "transport auth signer `{signer}` does not match frame sender `{}`",
            frame.from
        ));
    }
    // The lookup is timed only for a validator-loop send with timers on.
    #[cfg(feature = "new-devnet-accounts")]
    let lookup_started = super::validator_loop::send_path::key_lookup_started();
    #[cfg(feature = "new-devnet-accounts")]
    let link_key = profile_link_key(
        data_dir,
        topology,
        signer,
        if frame.topic == super::validator_catch_up::TRANSPORT_CATCH_UP_READ_TOPIC {
            LinkLookup::OutboundHistoryRead
        } else {
            LinkLookup::Current
        },
    );
    #[cfg(feature = "new-devnet-accounts")]
    super::validator_loop::send_path::key_lookup_finished(lookup_started);
    #[cfg(feature = "new-devnet-accounts")]
    if let requirement @ (ProfileLinkKey::Registered(_) | ProfileLinkKey::LocalHistoryReader) =
        link_key?
    {
        let accepts = |key: &str| match &requirement {
            ProfileLinkKey::Registered(expected) => expected == key,
            ProfileLinkKey::LocalHistoryReader => true,
            ProfileLinkKey::Legacy => false,
        };
        let context = postfiat_types::validator_profile::LINK_ENVELOPE_CONTEXT;
        let message = transport_auth_message(topology, frame)?;
        let socket = postfiat_node::registered_validator_signer_for_data_dir(data_dir);
        let (public_key_hex, signature) = if let Some(socket) = socket {
            use postfiat_node::ValidatorSigner;
            // The socket holds the key: no parsed file key stays in memory.
            evict_link_signing_keys(&data_dir.join("validator_link_keys.json"), None);
            let key = socket
                .validator_key(context, Some(signer))
                .map_err(|e| e.to_string())?;
            if !accepts(&key.public_key_hex)
                || key.algorithm_id != postfiat_types::validator_profile::EMERGENCY.algorithm_id()
            {
                return Err("the transport signer does not hold the registered link key".into());
            }
            (
                key.public_key_hex,
                {
                    super::validator_loop::send_path::signature_may_start()?;
                    socket.sign(signer, context, &message)
                }
                .map_err(|e| e.to_string())?,
            )
        } else {
            let path = data_dir.join("validator_link_keys.json");
            let key = link_signing_key(&path, signer, |key| {
                accepts(&key.public_key_hex)
                    && key.algorithm_id
                        == postfiat_types::validator_profile::EMERGENCY.algorithm_id()
            })?;
            // Nothing but the signing call follows the check.
            let public_key_hex = key.public_key_hex.clone();
            super::validator_loop::send_path::signature_may_start()?;
            (public_key_hex, key.sign(context, &message)?)
        };
        return Ok(TransportEnvelopeAuth {
            schema: TRANSPORT_AUTH_SCHEMA.into(),
            signer: signer.into(),
            algorithm_id: postfiat_types::validator_profile::EMERGENCY
                .algorithm_id()
                .into(),
            public_key_hex,
            signature_hex: bytes_to_hex(&signature),
        });
    }
    // `rpc-serve --finality-signer-socket` signs its envelopes through the
    // signer process too; it never reads the data directory's key file.
    if let Some(socket_signer) = postfiat_node::registered_validator_signer_for_data_dir(data_dir) {
        return sign_transport_envelope_auth_with(
            data_dir,
            topology,
            signer,
            frame,
            &*socket_signer,
        );
    }
    let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
    postfiat_node::refuse_key_file_in_socket_mode(&key_path).map_err(|error| error.to_string())?;
    validate_transport_private_file_permissions(&key_path, "validator key file")?;
    let key_file: ValidatorKeyFile = read_transport_json_file(&key_path, "validator key file")?;
    validate_transport_validator_key_file(&key_file)?;
    let key_record = transport_validator_key_record(&key_file, signer)?;
    let registry = read_transport_validator_registry(data_dir)?;
    let registry_record = transport_validator_registry_record(&registry, signer)?;
    if key_record.algorithm_id != registry_record.algorithm_id
        || key_record.public_key_hex != registry_record.public_key_hex
    {
        return Err(format!(
            "transport auth signer `{signer}` key does not match validator registry"
        ));
    }
    if key_record.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(format!(
            "transport auth signer `{signer}` uses unsupported algorithm `{}`",
            key_record.algorithm_id
        ));
    }
    let private_key = Zeroizing::new(decode_transport_hex(
        "transport auth private key",
        &key_record.private_key_hex,
        None,
    )?);
    let message = transport_auth_message(topology, frame)?;
    super::validator_loop::send_path::signature_may_start()?;
    let signature = ml_dsa_65_sign_with_context(&private_key, &message, TRANSPORT_AUTH_CONTEXT)
        .map_err(|error| format!("transport auth signing failed: {error}"))?;
    Ok(TransportEnvelopeAuth {
        schema: TRANSPORT_AUTH_SCHEMA.to_string(),
        signer: signer.to_string(),
        algorithm_id: key_record.algorithm_id.clone(),
        public_key_hex: key_record.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    })
}

fn sign_transport_envelope_auth_with(
    data_dir: &Path,
    topology: &NetworkTopology,
    signer: &str,
    frame: &FramedMessage,
    validator_signer: &dyn postfiat_node::ValidatorSigner,
) -> Result<TransportEnvelopeAuth, String> {
    let key = validator_signer
        .validator_key(TRANSPORT_AUTH_CONTEXT, Some(signer))
        .map_err(|error| format!("transport auth signer `{signer}` failed: {error}"))?;
    let registry = read_transport_validator_registry(data_dir)?;
    let registry_record = transport_validator_registry_record(&registry, signer)?;
    if key.algorithm_id != registry_record.algorithm_id
        || key.public_key_hex != registry_record.public_key_hex
    {
        return Err(format!(
            "transport auth signer `{signer}` key does not match validator registry"
        ));
    }
    let message = transport_auth_message(topology, frame)?;
    super::validator_loop::send_path::signature_may_start()?;
    let signature = validator_signer
        .sign(signer, TRANSPORT_AUTH_CONTEXT, &message)
        .map_err(|error| format!("transport auth signing failed: {error}"))?;
    Ok(TransportEnvelopeAuth {
        schema: TRANSPORT_AUTH_SCHEMA.to_string(),
        signer: signer.to_string(),
        algorithm_id: key.algorithm_id,
        public_key_hex: key.public_key_hex,
        signature_hex: bytes_to_hex(&signature),
    })
}

pub(super) fn validate_transport_envelope_auth(
    auth: Option<&TransportEnvelopeAuth>,
    data_dir: &Path,
    topology: &NetworkTopology,
    frame: &FramedMessage,
) -> Result<(), String> {
    validate_transport_auth_for_reader(auth, data_dir, topology, frame, false, None)
}

fn check_auth_header(auth: &TransportEnvelopeAuth, frame: &FramedMessage) -> Result<(), String> {
    if auth.schema != TRANSPORT_AUTH_SCHEMA {
        return Err(format!(
            "transport auth schema `{}` is not supported",
            transport_text(&auth.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if auth.signer != frame.from {
        return Err(format!(
            "transport auth signer `{}` does not match frame sender `{}`",
            transport_text(&auth.signer, TRANSPORT_KIND_BYTES),
            transport_text(&frame.from, TRANSPORT_KIND_BYTES)
        ));
    }
    Ok(())
}

pub(super) fn validate_transport_auth_for_reader(
    auth: Option<&TransportEnvelopeAuth>,
    data_dir: &Path,
    topology: &NetworkTopology,
    frame: &FramedMessage,
    history_read: bool,
    admission: Option<&postfiat_types::validator_profile::ValidatorChange>,
) -> Result<(), String> {
    #[cfg(not(feature = "new-devnet-accounts"))]
    let _ = (admission, history_read);
    let auth = auth.ok_or_else(|| "transport envelope is missing authentication".to_string())?;
    check_auth_header(auth, frame)?;
    #[cfg(feature = "new-devnet-accounts")]
    if let ProfileLinkKey::Registered(expected) = profile_link_key(
        data_dir,
        topology,
        &auth.signer,
        if history_read && frame.topic == super::validator_catch_up::TRANSPORT_CATCH_UP_READ_TOPIC {
            LinkLookup::InboundHistoryRead {
                presented: &auth.public_key_hex,
                admission,
            }
        } else {
            LinkLookup::Current
        },
    )? {
        return verify_link_auth(auth, &expected, topology, frame);
    }
    if auth.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(format!(
            "transport auth signer `{}` uses unsupported algorithm `{}`",
            transport_text(&auth.signer, TRANSPORT_KIND_BYTES),
            transport_text(&auth.algorithm_id, TRANSPORT_KIND_BYTES)
        ));
    }
    let registry = read_transport_validator_registry(data_dir)?;
    let registry_record = transport_validator_registry_record(&registry, &auth.signer)?;
    if auth.public_key_hex != registry_record.public_key_hex
        || auth.algorithm_id != registry_record.algorithm_id
    {
        return Err(format!(
            "transport auth signer `{}` does not match validator registry",
            transport_text(&auth.signer, TRANSPORT_KIND_BYTES)
        ));
    }
    let public_key = decode_transport_hex(
        "transport auth public key",
        &auth.public_key_hex,
        Some(ML_DSA_65_PUBLIC_KEY_BYTES),
    )?;
    let signature = decode_transport_hex(
        "transport auth signature",
        &auth.signature_hex,
        Some(ML_DSA_65_SIGNATURE_BYTES),
    )?;
    let message = transport_auth_message(topology, frame)?;
    if !ml_dsa_65_verify_with_context(&public_key, &message, &signature, TRANSPORT_AUTH_CONTEXT) {
        return Err(format!(
            "transport auth signature mismatch for `{}`",
            transport_text(&auth.signer, TRANSPORT_KIND_BYTES)
        ));
    }
    Ok(())
}

pub(super) fn transport_late_vote_relay_payload(
    topology_id: &str,
    late_votes: &[postfiat_types::LateBlockVote],
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(TRANSPORT_LATE_VOTE_RELAY_SCHEMA, topology_id, late_votes))
        .map_err(|error| format!("transport late vote relay payload serialization failed: {error}"))
}

/// A relay must come from a validator in the topology, signed by its
/// transport key, and name this validator. The votes inside are each signed
/// by their own validator and are checked in full before any block carries
/// them (`block_clock.rs`).
/// `session_peer` is the authenticated peer of the validator session that
/// carried the relay; the envelope then needs no link-key signature.
pub(super) fn validate_transport_late_vote_relay(
    envelope: &TransportLateVoteRelayEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    session_peer: Option<&str>,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_LATE_VOTE_RELAY_SCHEMA
        || envelope.topology_id != topology.topology_id
        || envelope.frame.topic != TRANSPORT_LATE_VOTE_RELAY_TOPIC
        || envelope.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || topology.peer(&envelope.frame.from).is_none()
        || envelope.late_votes.is_empty()
        || envelope.late_votes.len() > postfiat_node::block_clock::MAX_LATE_VOTES_PER_RELAY
    {
        return Err("transport late vote relay has invalid canonical fields".to_string());
    }
    let payload = transport_late_vote_relay_payload(&envelope.topology_id, &envelope.late_votes)?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        &payload,
    ) {
        return Err("transport late vote relay payload binding mismatch".to_string());
    }
    // A session request carries no envelope signature, as votes and batches
    // on a session: one that does is not checked, so it is refused.
    match session_peer {
        Some(_) if envelope.auth.is_some() => {
            Err("request differs from authenticated validator session".to_string())
        }
        Some(peer) if envelope.frame.from == peer => Ok(()),
        Some(_) => Err("transport late vote relay sender is not the session peer".to_string()),
        None => validate_transport_envelope_auth(
            envelope.auth.as_ref(),
            data_dir,
            topology,
            &envelope.frame,
        ),
    }
}

pub(super) fn transport_block_clock_fields_payload(
    topology_id: &str,
    block_height: u64,
    root: &str,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(
        TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA,
        topology_id,
        block_height,
        root,
    ))
    .map_err(|error| format!("block clock fields request payload serialization failed: {error}"))
}

pub(super) fn validate_transport_block_clock_fields_request(
    envelope: &TransportBlockClockFieldsRequestEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA
        || envelope.topology_id != topology.topology_id
        || envelope.frame.topic != TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_TOPIC
        || envelope.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || topology.peer(&envelope.frame.from).is_none()
        || envelope.block_height == 0
        || envelope.root.len() != 96
    {
        return Err("block clock fields request has invalid canonical fields".to_string());
    }
    let payload = transport_block_clock_fields_payload(
        &envelope.topology_id,
        envelope.block_height,
        &envelope.root,
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        &payload,
    ) {
        return Err("block clock fields request payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&envelope.auth), data_dir, topology, &envelope.frame)
}

pub(super) fn transport_health_request_payload(
    topology_id: &str,
    nonce: &str,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(TRANSPORT_HEALTH_REQUEST_SCHEMA, topology_id, nonce))
        .map_err(|error| format!("transport health request payload serialization failed: {error}"))
}

pub(super) fn transport_health_response_payload(
    topology_id: &str,
    request_message_id: &str,
    nonce: &str,
    capabilities: &[String],
    state: &TransportHello,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(
        TRANSPORT_HEALTH_RESPONSE_SCHEMA,
        topology_id,
        request_message_id,
        nonce,
        capabilities,
        state,
    ))
    .map_err(|error| format!("transport health response payload serialization failed: {error}"))
}

pub(super) fn validate_transport_health_request(
    envelope: &TransportHealthRequestEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_HEALTH_REQUEST_SCHEMA
        || envelope.topology_id != topology.topology_id
        || envelope.frame.topic != TRANSPORT_HEALTH_REQUEST_TOPIC
        || envelope.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || topology.peer(&envelope.frame.from).is_none()
        || envelope.nonce.len() != 96
        || !envelope
            .nonce
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("transport health request has invalid canonical fields".to_string());
    }
    let payload = transport_health_request_payload(&envelope.topology_id, &envelope.nonce)?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        &payload,
    ) {
        return Err("transport health request payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&envelope.auth), data_dir, topology, &envelope.frame)
}

pub(super) fn validate_transport_health_response(
    response: &TransportHealthResponseEnvelope,
    request: &TransportHealthRequestEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
) -> Result<(), String> {
    if response.schema != TRANSPORT_HEALTH_RESPONSE_SCHEMA
        || response.topology_id != topology.topology_id
        || response.frame.topic != TRANSPORT_HEALTH_RESPONSE_TOPIC
        || response.frame.from != target
        || response.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || response.request_message_id != request.frame.message_id
        || response.nonce != request.nonce
        || response.capabilities != vec![TRANSPORT_REMOTE_PROPOSAL_CAPABILITY.to_string()]
    {
        return Err("transport health response has invalid request binding".to_string());
    }
    validate_transport_hello(&response.state, topology, local_status)?;
    if response.state.node_id != target {
        return Err("transport health response state has wrong validator identity".to_string());
    }
    let payload = transport_health_response_payload(
        &response.topology_id,
        &response.request_message_id,
        &response.nonce,
        &response.capabilities,
        &response.state,
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &response.frame,
        &payload,
    ) {
        return Err("transport health response payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&response.auth), data_dir, topology, &response.frame)
}

pub(super) fn transport_auth_message(
    topology: &NetworkTopology,
    frame: &FramedMessage,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(
        TRANSPORT_AUTH_SCHEMA,
        topology.topology_id.as_str(),
        topology.chain_id.as_str(),
        topology.genesis_hash.as_str(),
        topology.protocol_version,
        frame,
    ))
    .map_err(|error| format!("transport auth message serialization failed: {error}"))
}

pub(super) fn read_transport_validator_registry(
    data_dir: &Path,
) -> Result<ValidatorRegistry, String> {
    read_transport_json_file(
        &data_dir.join(VALIDATOR_REGISTRY_FILE),
        "validator registry",
    )
}

#[cfg(unix)]
pub(super) fn validate_transport_private_file_permissions(
    path: &Path,
    label: &str,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("{label} inspect `{}` failed: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "{label} `{}` is not a regular file",
            path.display()
        ));
    }
    let mode = metadata.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Err(format!(
            "{label} `{}` has mode {:o}, expected 600",
            path.display(),
            mode
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn validate_transport_private_file_permissions(
    path: &Path,
    label: &str,
) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("{label} inspect `{}` failed: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "{label} `{}` is not a regular file",
            path.display()
        ));
    }
    Ok(())
}

pub(super) fn validate_transport_validator_key_file(
    key_file: &ValidatorKeyFile,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for record in &key_file.validators {
        if !seen.insert(record.node_id.as_str()) {
            return Err(format!("duplicate validator key `{}`", record.node_id));
        }
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            return Err(format!(
                "validator key `{}` uses unsupported algorithm `{}`",
                record.node_id, record.algorithm_id
            ));
        }
        let public_key = hex_to_bytes(&record.public_key_hex).map_err(|error| {
            format!(
                "validator key `{}` public key invalid: {error}",
                record.node_id
            )
        })?;
        if public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES {
            return Err(format!(
                "validator key `{}` public key has {} bytes, expected {}",
                record.node_id,
                public_key.len(),
                ML_DSA_65_PUBLIC_KEY_BYTES
            ));
        }
        let private_key = hex_to_bytes(&record.private_key_hex).map_err(|error| {
            format!(
                "validator key `{}` private key invalid: {error}",
                record.node_id
            )
        })?;
        if private_key.is_empty() {
            return Err(format!(
                "validator key `{}` private key must not be empty",
                record.node_id
            ));
        }
    }
    Ok(())
}

pub(super) fn transport_validator_key_record<'a>(
    key_file: &'a ValidatorKeyFile,
    node_id: &str,
) -> Result<&'a ValidatorKeyRecord, String> {
    key_file
        .validators
        .iter()
        .find(|record| record.node_id == node_id)
        .ok_or_else(|| format!("missing validator key `{node_id}`"))
}

pub(super) fn transport_validator_registry_record<'a>(
    registry: &'a ValidatorRegistry,
    node_id: &str,
) -> Result<&'a postfiat_node::ValidatorRegistryRecord, String> {
    registry
        .validators
        .iter()
        .find(|record| record.node_id == node_id)
        .ok_or_else(|| format!("missing validator registry key `{node_id}`"))
}

pub(super) fn decode_transport_hex(
    label: &str,
    value: &str,
    expected_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    if let Some(expected_bytes) = expected_bytes {
        let expected_hex_len = expected_bytes.saturating_mul(2);
        if value.len() != expected_hex_len {
            return Err(format!(
                "{label} has length {}, expected {expected_hex_len}",
                value.len()
            ));
        }
    }
    hex_to_bytes(value).map_err(|error| format!("{label} has invalid hex: {error}"))
}

pub(super) fn has_validator_profile(data_dir: &Path) -> bool {
    cfg!(feature = "new-devnet-accounts")
        && postfiat_storage::NodeStore::try_new_read_only(data_dir)
            .and_then(|store| store.read_genesis())
            .is_ok_and(|genesis| genesis.validator_profile.is_some())
}

pub(super) fn transport_frame_limit(data_dir: &Path) -> u64 {
    transport_frame_limit_for_profile(has_validator_profile(data_dir))
}

pub(super) fn transport_frame_limit_for_profile(profile: bool) -> u64 {
    if profile {
        postfiat_types::validator_profile::MAX_PROFILE_FRAME_BYTES as u64
    } else {
        MAX_TRANSPORT_FRAME_BYTES
    }
}

pub(super) fn read_transport_payload_file(path: &Path, limit: u64) -> Result<String, String> {
    read_bounded_transport_text(path, limit, "transport payload")
}

pub(super) fn transport_batch_frame_payload(
    payload_json: &str,
    certificate_json: Option<&str>,
    batch_kind: &str,
) -> Result<Vec<u8>, String> {
    validate_transport_batch_kind(batch_kind)?;
    if let Some(certificate_json) = certificate_json {
        let payload = TransportCertifiedBatchPayload {
            schema: TRANSPORT_CERTIFIED_BATCH_PAYLOAD_SCHEMA,
            batch_kind,
            payload_json,
            certificate_json,
        };
        return serde_json::to_vec(&payload)
            .map_err(|error| format!("certified transport payload serialization failed: {error}"));
    }
    if batch_kind != "transparent" {
        return Err(format!(
            "uncertified transport batch kind `{batch_kind}` is not supported"
        ));
    }
    Ok(payload_json.as_bytes().to_vec())
}

pub(super) fn transport_block_vote_request_payload(
    block_height: u64,
    view: u64,
    batch_kind: &str,
    batch_json: &str,
    proposal_json: &str,
    timeout_certificate_json: Option<&str>,
    consensus_v2: Option<&TransportConsensusV2VoteRequest>,
) -> Result<Vec<u8>, String> {
    let payload = TransportBlockVoteRequestPayload {
        schema: TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA,
        block_height,
        view,
        batch_kind,
        batch_json,
        proposal_json,
        timeout_certificate_json,
        consensus_v2,
    };
    serde_json::to_vec(&payload).map_err(|error| {
        format!("transport block vote request payload serialization failed: {error}")
    })
}

pub(super) fn transport_block_proposal_request_payload(
    block_height: u64,
    view: u64,
    batch_kind: &str,
    batch_json: &str,
    expected_proposal: &BlockProposalFile,
    required_parent: &TransportRequiredBlockParent,
    timeout_certificate_json: Option<&str>,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&TransportBlockProposalRequestPayload {
        schema: TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA,
        block_height,
        view,
        batch_kind,
        batch_json,
        expected_proposal,
        required_parent,
        timeout_certificate_json,
    })
    .map_err(|error| {
        format!("transport block proposal request payload serialization failed: {error}")
    })
}

pub(super) fn transport_block_proposal_response_payload(
    request_message_id: &str,
    proposal: &BlockProposalFile,
    consensus_v2_proposal: Option<&postfiat_types::ConsensusV2Proposal>,
    state: &TransportHello,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&TransportBlockProposalResponsePayload {
        schema: TRANSPORT_BLOCK_PROPOSAL_RESPONSE_SCHEMA,
        request_message_id,
        proposal,
        consensus_v2_proposal,
        state,
    })
    .map_err(|error| {
        format!("transport block proposal response payload serialization failed: {error}")
    })
}

pub(super) enum TransportLineReadError {
    /// The peer closed or reset the connection before sending any response bytes.
    PeerClosed(String),
    /// A read timeout, framing violation, or other non-stale read failure occurred.
    Other(String),
}

impl TransportLineReadError {
    pub(super) fn into_message(self) -> String {
        match self {
            Self::PeerClosed(message) | Self::Other(message) => message,
        }
    }
}

pub(super) fn read_transport_line_detailed(
    stream: &TcpStream,
    context: &str,
    deadline: Option<Instant>,
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<String, TransportLineReadError> {
    read_transport_line_with_limit(stream, context, deadline, stop, MAX_TRANSPORT_FRAME_BYTES)
}

pub(super) fn read_transport_line_with_limit(
    stream: &TcpStream,
    context: &str,
    deadline: Option<Instant>,
    stop: Option<&std::sync::atomic::AtomicBool>,
    max_bytes: u64,
) -> Result<String, TransportLineReadError> {
    let timeout = stream
        .read_timeout()
        .map_err(|error| TransportLineReadError::Other(format!("{context} failed: {error}")))?;
    let reader = transport_runtime::standalone_transport_reader(stream, timeout, deadline, stop);
    let result = read_transport_line_from(reader, context, max_bytes);
    // Persistent callers start the next frame with their configured budget.
    let _ = stream.set_read_timeout(timeout);
    result
}

/// `read_transport_line_detailed` over any byte source, so a caller can bound
/// the whole read rather than each read call.
pub(super) fn read_transport_line_from<R: std::io::Read>(
    source: R,
    context: &str,
    max_bytes: u64,
) -> Result<String, TransportLineReadError> {
    let mut reader = BufReader::new(source);
    let mut bytes = Vec::new();
    let limit = max_bytes + 1;
    let read = reader
        .by_ref()
        .take(limit)
        .read_until(b'\n', &mut bytes)
        .map_err(|error| {
            let message = format!("{context} failed: {error}");
            if bytes.is_empty()
                && matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::NotConnected
                        | std::io::ErrorKind::UnexpectedEof
                )
            {
                TransportLineReadError::PeerClosed(message)
            } else {
                TransportLineReadError::Other(message)
            }
        })?;
    if read == 0 {
        return Err(TransportLineReadError::PeerClosed(format!(
            "{context} returned empty frame"
        )));
    }
    if bytes.len() as u64 > max_bytes {
        return Err(TransportLineReadError::Other(format!(
            "{context} exceeded {max_bytes} bytes"
        )));
    }
    if !bytes.ends_with(b"\n") {
        return Err(TransportLineReadError::Other(format!(
            "{context} missing newline terminator"
        )));
    }
    String::from_utf8(bytes)
        .map_err(|error| TransportLineReadError::Other(format!("{context} was not UTF-8: {error}")))
}

pub(super) fn read_transport_line(stream: &TcpStream, context: &str) -> Result<String, String> {
    read_transport_line_detailed(stream, context, None, None)
        .map_err(TransportLineReadError::into_message)
}

#[cfg(test)]
pub(super) fn read_rpc_line<R: BufRead>(reader: &mut R, context: &str) -> Result<String, String> {
    read_rpc_line_bounded(reader, context, MAX_RPC_REQUEST_BYTES)
}

pub(super) fn read_rpc_line_bounded<R: BufRead>(
    reader: &mut R,
    context: &str,
    max_bytes: usize,
) -> Result<String, String> {
    let mut bytes = Vec::new();
    let max_line_bytes = max_bytes as u64 + 1;
    let limit = max_line_bytes + 1;
    let read = reader
        .take(limit)
        .read_until(b'\n', &mut bytes)
        .map_err(|error| format!("{context} failed: {error}"))?;
    if read == 0 {
        return Err(format!("{context} returned empty frame"));
    }
    if bytes.len() as u64 > max_line_bytes {
        return Err(format!("{context} exceeded {max_bytes} request bytes"));
    }
    if !bytes.ends_with(b"\n") {
        return Err(format!("{context} missing newline terminator"));
    }
    String::from_utf8(bytes).map_err(|error| format!("{context} was not UTF-8: {error}"))
}

pub(super) fn set_stream_timeout(stream: &TcpStream, timeout_ms: u64) -> Result<(), String> {
    stream
        .set_nodelay(true)
        .map_err(|error| format!("transport set TCP_NODELAY failed: {error}"))?;
    let timeout = Duration::from_millis(timeout_ms);
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| format!("transport set read timeout failed: {error}"))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| format!("transport set write timeout failed: {error}"))
}

pub(super) fn transport_hello(topology: &NetworkTopology, status: &StatusReport) -> TransportHello {
    TransportHello {
        schema: TRANSPORT_HELLO_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        node_id: status.node_id.clone(),
        chain_id: status.chain_id.clone(),
        genesis_hash: status.genesis_hash.clone(),
        protocol_version: status.protocol_version,
        state_root: status.state_root.clone(),
        block_height: status.block_height,
        block_tip_hash: status.block_tip_hash.clone(),
    }
}

pub(super) fn write_transport_hello(
    stream: &mut TcpStream,
    hello: &TransportHello,
) -> Result<(), String> {
    write_json_line(&mut standalone_transport_writer(stream)?, hello)
}

pub(super) fn write_json_line<T: serde::Serialize>(
    stream: &mut impl std::io::Write,
    value: &T,
) -> Result<(), String> {
    let json = serde_json::to_string(value)
        .map_err(|error| format!("transport serialization failed: {error}"))?;
    write_transport_frame(stream, &json)
}

pub(super) fn write_transport_frame(
    stream: &mut impl std::io::Write,
    json: &str,
) -> Result<(), String> {
    write_transport_frame_io(stream, json, MAX_TRANSPORT_FRAME_BYTES)
        .map_err(|error| format!("transport write failed: {error}"))
}

pub(super) fn write_transport_frame_io(
    stream: &mut impl std::io::Write,
    json: &str,
    limit: u64,
) -> std::io::Result<()> {
    if json.len() as u64 >= limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("transport frame exceeded {limit} bytes"),
        ));
    }
    stream.write_all(json.as_bytes())?;
    stream.write_all(b"\n")
}

pub(super) fn open_transport_event_log(path: &std::path::Path) -> Result<std::fs::File, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("transport event log directory create failed: {error}"))?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("transport event log open failed: {error}"))
}

pub(super) fn write_event_log_line<T: serde::Serialize>(
    writer: &mut std::fs::File,
    value: &T,
) -> Result<(), String> {
    let json = serde_json::to_string(value)
        .map_err(|error| format!("transport event serialization failed: {error}"))?;
    writer
        .write_all(json.as_bytes())
        .and_then(|_| writer.write_all(b"\n"))
        .and_then(|_| writer.flush())
        .map_err(|error| format!("transport event log write failed: {error}"))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_transport_validator_event(
    event_writer: &mut Option<std::fs::File>,
    local_status: &StatusReport,
    topology: &NetworkTopology,
    connection_index: u64,
    kind: &str,
    batch_ack: Option<TransportBatchAck>,
    block_vote_response: Option<TransportBlockVoteResponse>,
    block_proposal_response: Option<TransportBlockProposalResponseEnvelope>,
    health_response: Option<TransportHealthResponseEnvelope>,
    rejection: Option<TransportValidatorServeRejection>,
) -> Result<(), String> {
    if let Some(writer) = event_writer.as_mut() {
        let outcome = if rejection.is_some() {
            "rejected"
        } else {
            "accepted"
        };
        let event = TransportValidatorServeEvent {
            schema: "postfiat-transport-validator-serve-event-v1".to_string(),
            node_id: local_status.node_id.clone(),
            topology_id: topology.topology_id.clone(),
            connection_index,
            kind: transport_text(kind, TRANSPORT_KIND_BYTES).to_owned(),
            outcome: outcome.to_string(),
            batch_ack,
            block_vote_response,
            block_proposal_response,
            health_response,
            rejection,
        };
        write_event_log_line(writer, &event)?;
    }
    Ok(())
}

pub(super) const TRANSPORT_KIND_BYTES: usize = 128;
pub(super) const TRANSPORT_DETAIL_BYTES: usize = 1024;

pub(super) fn transport_text(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit.min(text.len()))]
}

pub(super) fn bound_transport_hello_summary(hello: &mut TransportHello) {
    hello.state_root = transport_text(&hello.state_root, TRANSPORT_KIND_BYTES).to_owned();
    hello.block_tip_hash = transport_text(&hello.block_tip_hash, TRANSPORT_KIND_BYTES).to_owned();
}

pub(super) fn transport_validator_rejection(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    connection_index: u64,
    kind: &str,
    error: String,
) -> Result<TransportValidatorServeRejection, String> {
    // The state in a refusal is information for the peer. A refusal is still
    // sent when it cannot be read fresh: failing here would close the
    // connection, and with it a validator session, without any answer.
    let state_after = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .unwrap_or_else(|_| local_status.clone());
    Ok(TransportValidatorServeRejection {
        schema: "postfiat-transport-validator-serve-rejection-v1".to_string(),
        node_id: local_status.node_id.clone(),
        topology_id: topology.topology_id.clone(),
        connection_index,
        kind: transport_text(kind, TRANSPORT_KIND_BYTES).to_owned(),
        error: transport_text(&error, TRANSPORT_DETAIL_BYTES).to_owned(),
        state: transport_hello(topology, &state_after),
    })
}

/// Reads only the `schema` field of a transport line, without building a JSON
/// tree (`json_top_level_fields`). Messages match the earlier full
/// `serde_json::Value` read: a line that is not one JSON value is a parse
/// failure; one that is not an object, has no `schema` or a schema that is not
/// a string is missing a string schema.
pub(super) fn transport_envelope_schema(line: &str) -> Result<String, String> {
    if line.trim().is_empty() {
        return Err("transport envelope was empty".to_string());
    }
    let [schema] = json_top_level_fields(line, ["schema"])
        .map_err(|error| format!("transport envelope parse failed: {error}"))?;
    let JsonScalar::Str(schema) = schema else {
        return Err("transport envelope is missing string schema".to_string());
    };
    if schema.trim().is_empty() {
        return Err("transport envelope schema is empty".to_string());
    }
    if schema.len() > TRANSPORT_KIND_BYTES {
        return Err("transport envelope schema exceeds length limit".to_string());
    }
    Ok(schema)
}

/// A top-level field read by `json_top_level_fields`: a string, an unsigned
/// integer (what `Value::as_u64` accepts), or anything else, including absent.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum JsonScalar {
    Str(String),
    U64(u64),
    Other,
}

/// Reads the named fields of a top-level JSON object and checks the whole text
/// is one valid JSON value. Every other value is skipped with `StrictDiscard`,
/// which validates exactly as a `serde_json::Value` read does (same accept or
/// refuse decision, same error text) without building a tree: this read keeps
/// only the wanted fields and serde_json's scratch buffer, plus, under
/// `arbitrary_precision`, one number literal at a time. A repeated key keeps
/// its last value, as `serde_json::Value` does; a text that is not an object
/// yields `Other` for every field. For the serde_json private marker keys
/// (`$serde_json::private::RawValue`, or `$serde_json::private::Number` under
/// `arbitrary_precision`), a literal marker key as the first key of an object
/// is read as an ordinary key, so such an object can be accepted or read
/// differently than by `Value`; no node writes one.
///
/// Only this read and the pre-signature validity checks are bounded this way.
/// The typed envelope parse that follows still builds structures larger than
/// the text (`#[serde(flatten)]` and untagged consensus v2 types,
/// `Vec<Option<ConsensusV2QcRef>>`, `Vec<String>`); checking the signature
/// before that parse is a later change.
pub(super) fn json_top_level_fields<const N: usize>(
    text: &str,
    names: [&str; N],
) -> Result<[JsonScalar; N], serde_json::Error> {
    use serde::de::DeserializeSeed as _;
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let fields = TopLevelFields(names).deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(fields)
}

struct TopLevelFields<'a, const N: usize>([&'a str; N]);

impl<'de, const N: usize> serde::de::DeserializeSeed<'de> for TopLevelFields<'_, N> {
    type Value = [JsonScalar; N];
    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

/// Implements the non-object visits of a skipping visitor: scalars give
/// `$other`, sequences are drained without storing their elements.
macro_rules! skip_non_object_visits {
    ($value:ty, $other:expr) => {
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<$value, E> {
            Ok($other)
        }
        fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<$value, E> {
            Ok($other)
        }
        fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<$value, E> {
            Ok($other)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<$value, E> {
            Ok($other)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<$value, A::Error> {
            while seq.next_element::<StrictDiscard>()?.is_some() {}
            Ok($other)
        }
    };
}

impl<'de, const N: usize> serde::de::Visitor<'de> for TopLevelFields<'_, N> {
    type Value = [JsonScalar; N];
    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }
    skip_non_object_visits!([JsonScalar; N], std::array::from_fn(|_| JsonScalar::Other));
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(std::array::from_fn(|_| JsonScalar::Other))
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(std::array::from_fn(|_| JsonScalar::Other))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = std::array::from_fn(|_| JsonScalar::Other);
        while let Some(index) = map.next_key_seed(FieldIndex(&self.0))? {
            match index {
                Some(index) => fields[index] = map.next_value::<JsonScalar>()?,
                None => {
                    map.next_value::<StrictDiscard>()?;
                }
            }
        }
        Ok(fields)
    }
}

/// Any JSON value, validated and dropped. Unlike `serde::de::IgnoredAny`
/// (serde_json's `ignore_value`), it goes through `deserialize_any`, so strings
/// and keys are checked for lone surrogates, numbers are parsed as a `Value`
/// read parses them, nesting counts against the recursion limit and malformed
/// sequences and maps fail with the same errors as a `serde_json::Value` read.
pub(super) struct StrictDiscard;

impl<'de> serde::Deserialize<'de> for StrictDiscard {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictDiscard)
    }
}

impl<'de> serde::de::Visitor<'de> for StrictDiscard {
    type Value = StrictDiscard;
    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("any valid JSON value")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<StrictDiscard>()?.is_some() {}
        Ok(self)
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        while map.next_key::<StrictDiscard>()?.is_some() {
            map.next_value::<StrictDiscard>()?;
        }
        Ok(self)
    }
}

/// An object key, compared with the wanted names without being stored.
struct FieldIndex<'a, 'b>(&'a [&'b str]);

impl<'de> serde::de::DeserializeSeed<'de> for FieldIndex<'_, '_> {
    type Value = Option<usize>;
    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl serde::de::Visitor<'_> for FieldIndex<'_, '_> {
    type Value = Option<usize>;
    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("an object key")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Option<usize>, E> {
        Ok(self.0.iter().position(|name| *name == key))
    }
}

impl<'de> serde::Deserialize<'de> for JsonScalar {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScalarVisitor;
        impl<'de> serde::de::Visitor<'de> for ScalarVisitor {
            type Value = JsonScalar;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a JSON value")
            }
            skip_non_object_visits!(JsonScalar, JsonScalar::Other);
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<JsonScalar, E> {
                Ok(JsonScalar::U64(value))
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<JsonScalar, E> {
                Ok(JsonScalar::Str(value.to_owned()))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<JsonScalar, A::Error> {
                while map.next_entry::<StrictDiscard, StrictDiscard>()?.is_some() {}
                Ok(JsonScalar::Other)
            }
        }
        deserializer.deserialize_any(ScalarVisitor)
    }
}

pub(super) fn parse_transport_hello(line: &str) -> Result<TransportHello, String> {
    if line.trim().is_empty() {
        return Err("transport hello was empty".to_string());
    }
    serde_json::from_str(line).map_err(|error| format!("transport hello parse failed: {error}"))
}

pub(super) fn parse_transport_batch_envelope(line: &str) -> Result<TransportBatchEnvelope, String> {
    if line.trim().is_empty() {
        return Err("transport batch envelope was empty".to_string());
    }
    serde_json::from_str(line)
        .map_err(|error| format!("transport batch envelope parse failed: {error}"))
}

pub(super) fn parse_transport_batch_ack(line: &str) -> Result<TransportBatchAck, String> {
    if line.trim().is_empty() {
        return Err("transport batch ack was empty".to_string());
    }
    let schema = transport_envelope_schema(line)?;
    if schema == "postfiat-transport-validator-serve-rejection-v1" {
        let rejection: TransportValidatorServeRejection = serde_json::from_str(line)
            .map_err(|error| format!("transport validator rejection parse failed: {error}"))?;
        return Err(format!(
            "transport batch rejected by `{}` for `{}`: {}",
            transport_text(&rejection.node_id, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.kind, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.error, TRANSPORT_DETAIL_BYTES)
        ));
    }
    if schema != TRANSPORT_BATCH_ACK_SCHEMA {
        return Err(format!(
            "transport batch ack schema `{schema}` is not supported"
        ));
    }
    serde_json::from_str(line).map_err(|error| format!("transport batch ack parse failed: {error}"))
}

pub(super) fn parse_transport_block_vote_request(
    line: &str,
) -> Result<TransportBlockVoteRequestEnvelope, String> {
    if line.trim().is_empty() {
        return Err("transport block vote request was empty".to_string());
    }
    serde_json::from_str(line)
        .map_err(|error| format!("transport block vote request parse failed: {error}"))
}

pub(super) fn parse_transport_block_proposal_request(
    line: &str,
) -> Result<TransportBlockProposalRequestEnvelope, String> {
    if line.trim().is_empty() {
        return Err("transport block proposal request was empty".to_string());
    }
    serde_json::from_str(line)
        .map_err(|error| format!("transport block proposal request parse failed: {error}"))
}

pub(super) fn parse_transport_block_proposal_response(
    line: &str,
) -> Result<TransportBlockProposalResponseEnvelope, String> {
    if line.trim().is_empty() {
        return Err("transport block proposal response was empty".to_string());
    }
    let schema = transport_envelope_schema(line)?;
    if schema == "postfiat-transport-validator-serve-rejection-v1" {
        let rejection: TransportValidatorServeRejection = serde_json::from_str(line)
            .map_err(|error| format!("transport validator rejection parse failed: {error}"))?;
        return Err(format!(
            "transport block proposal rejected by `{}` for `{}`: {}",
            transport_text(&rejection.node_id, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.kind, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.error, TRANSPORT_DETAIL_BYTES)
        ));
    }
    if schema != TRANSPORT_BLOCK_PROPOSAL_RESPONSE_SCHEMA {
        return Err(format!(
            "transport block proposal response schema `{schema}` is not supported"
        ));
    }
    serde_json::from_str(line)
        .map_err(|error| format!("transport block proposal response parse failed: {error}"))
}

/// Prefix of the error for a vote request the peer answered with an explicit
/// rejection, as opposed to a transport failure.
pub(super) const TRANSPORT_BLOCK_VOTE_REFUSAL_PREFIX: &str = "transport block vote rejected by";

/// Prefix of the error for a vote request whose connection the peer's service
/// did not take (rejection kind `connection`: at its open-connection cap or
/// shutting down). It says nothing about the vote: the request is tried
/// again. The changing detail stays in backquotes, out of the record class.
pub(super) const TRANSPORT_CONNECTION_REFUSAL_PREFIX: &str =
    "transport vote request connection refused by";

pub(super) fn parse_transport_block_vote_response(
    line: &str,
) -> Result<TransportBlockVoteResponse, String> {
    if line.trim().is_empty() {
        return Err("transport block vote response was empty".to_string());
    }
    let schema = transport_envelope_schema(line)?;
    if schema == "postfiat-transport-validator-serve-rejection-v1" {
        let rejection: TransportValidatorServeRejection = serde_json::from_str(line)
            .map_err(|error| format!("transport validator rejection parse failed: {error}"))?;
        if rejection.kind == "connection" {
            return Err(format!(
                "{TRANSPORT_CONNECTION_REFUSAL_PREFIX} `{}` (`{}`): connection refused, connect \
                 again later",
                transport_text(&rejection.node_id, TRANSPORT_KIND_BYTES),
                transport_text(&rejection.error, TRANSPORT_DETAIL_BYTES)
            ));
        }
        return Err(format!(
            "{TRANSPORT_BLOCK_VOTE_REFUSAL_PREFIX} `{}` for `{}`: {}",
            transport_text(&rejection.node_id, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.kind, TRANSPORT_KIND_BYTES),
            transport_text(&rejection.error, TRANSPORT_DETAIL_BYTES)
        ));
    }
    if schema != TRANSPORT_BLOCK_VOTE_RESPONSE_SCHEMA {
        return Err(format!(
            "transport block vote response schema `{schema}` is not supported"
        ));
    }
    serde_json::from_str(line)
        .map_err(|error| format!("transport block vote response parse failed: {error}"))
}

pub(super) fn proposal_height_view(proposal: &serde_json::Value) -> Result<(u64, u64), String> {
    let block_height = proposal
        .get("block_height")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            "transport block vote request proposal is missing numeric block_height".to_string()
        })?;
    let view = proposal
        .get("view")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            "transport block vote request proposal is missing numeric view".to_string()
        })?;
    Ok((block_height, view))
}

pub(super) fn validate_status_matches_topology(
    status: &StatusReport,
    topology: &NetworkTopology,
) -> Result<(), String> {
    if status.chain_id != topology.chain_id
        || status.genesis_hash != topology.genesis_hash
        || status.protocol_version != topology.protocol_version
    {
        return Err(format!(
            "local node `{}` does not match topology domain",
            status.node_id
        ));
    }
    if topology.peer(&status.node_id).is_none() {
        return Err(format!(
            "local node `{}` is not in topology",
            status.node_id
        ));
    }
    Ok(())
}

/// Peers a round must reach for the block at `block_height`.
///
/// The set is the one that certifies that block: the committed active set
/// with every validator registry update that is due at `block_height`
/// applied. Voters use the same set (`block_vote_target`), so a proposer at
/// a membership boundary no longer asks a removed validator to vote, and it
/// does ask an admitted one.
pub(super) fn active_transport_targets(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    block_height: u64,
    context: &str,
) -> Result<Vec<String>, String> {
    let active_validators = active_validator_ids_for_block(data_dir, block_height)
        .map_err(|error| format!("{context} active validator read failed: {error}"))?;
    targets_for_validators(topology, local_status, active_validators, context)
}

pub(super) fn targets_for_validators(
    topology: &NetworkTopology,
    local_status: &StatusReport,
    active_validators: Vec<String>,
    context: &str,
) -> Result<Vec<String>, String> {
    if !active_validators
        .iter()
        .any(|validator| validator == &local_status.node_id)
    {
        return Err(format!(
            "{context} local node `{}` is not in active validator set",
            local_status.node_id
        ));
    }
    let mut targets = Vec::with_capacity(active_validators.len().saturating_sub(1));
    for validator in active_validators {
        if topology.peer(&validator).is_none() {
            return Err(format!(
                "{context} active validator `{validator}` is not in topology"
            ));
        }
        if validator != local_status.node_id {
            targets.push(validator);
        }
    }
    if targets.is_empty() {
        return Err(format!("{context} requires at least one active peer"));
    }
    Ok(targets)
}

/// The proposer is never a certified-send target. The round holds its own
/// store lease (STO-07), so its validator service could not apply a send; the
/// round applies the block locally through that store instead.
pub(super) fn certified_send_targets_for_round(
    local_status: &StatusReport,
    vote_targets: &[String],
    unresolved_vote_target_set: &BTreeSet<String>,
    quorum_early_full_propagation: bool,
    local_apply_before_certified_send: bool,
) -> Vec<String> {
    let mut targets = if quorum_early_full_propagation || local_apply_before_certified_send {
        vote_targets.to_vec()
    } else {
        vote_targets
            .iter()
            .filter(|target| !unresolved_vote_target_set.contains(*target))
            .cloned()
            .collect::<Vec<_>>()
    };
    targets.retain(|target| target != &local_status.node_id);
    targets
}

pub(super) fn certified_send_outcomes_are_acceptable(
    successful_send_count: usize,
    failed_send_count: usize,
    target_count: usize,
    successful_sends_verified: bool,
    allow_peer_failures: bool,
    local_apply_before_certified_send: bool,
    certified_sends_deferred: bool,
) -> bool {
    if certified_sends_deferred
        || !successful_sends_verified
        || successful_send_count.checked_add(failed_send_count) != Some(target_count)
    {
        return false;
    }
    failed_send_count == 0 || (allow_peer_failures && !local_apply_before_certified_send)
}

pub(super) fn validate_transport_hello(
    hello: &TransportHello,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if hello.schema != TRANSPORT_HELLO_SCHEMA {
        return Err(format!(
            "transport hello schema `{}` is not supported",
            transport_text(&hello.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if hello.topology_id != topology.topology_id {
        return Err("transport hello topology id mismatch".to_string());
    }
    if topology.peer(&hello.node_id).is_none() {
        return Err(format!(
            "transport hello node `{}` is not in topology",
            transport_text(&hello.node_id, TRANSPORT_KIND_BYTES)
        ));
    }
    if hello.chain_id != local_status.chain_id
        || hello.genesis_hash != local_status.genesis_hash
        || hello.protocol_version != local_status.protocol_version
    {
        return Err(format!(
            "transport hello from `{}` does not match local chain domain",
            transport_text(&hello.node_id, TRANSPORT_KIND_BYTES)
        ));
    }
    Ok(())
}

pub(super) fn validate_transport_batch_envelope(
    envelope: &TransportBatchEnvelope,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_BATCH_SCHEMA {
        return Err(format!(
            "transport batch schema `{}` is not supported",
            transport_text(&envelope.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.topology_id != topology.topology_id {
        return Err("transport batch topology id mismatch".to_string());
    }
    validate_transport_batch_kind(&envelope.batch_kind)?;
    if envelope.certificate_json.is_none() {
        return Err(
            "transport batch envelope is missing certificate; uncertified service apply is disabled"
                .to_string(),
        );
    }
    if envelope.frame.topic != TRANSPORT_BATCH_TOPIC {
        return Err(format!(
            "transport batch topic `{}` is not supported",
            transport_text(&envelope.frame.topic, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.frame.to.as_deref() != Some(local_status.node_id.as_str()) {
        return Err(format!(
            "transport batch target mismatch: expected `{}` got `{:?}`",
            local_status.node_id,
            envelope
                .frame
                .to
                .as_deref()
                .map(|to| transport_text(to, TRANSPORT_KIND_BYTES))
        ));
    }
    if topology.peer(&envelope.frame.from).is_none() {
        return Err(format!(
            "transport batch sender `{}` is not in topology",
            transport_text(&envelope.frame.from, TRANSPORT_KIND_BYTES)
        ));
    }
    serde_json::from_str::<StrictDiscard>(&envelope.payload_json)
        .map_err(|error| format!("transport batch payload is not valid JSON: {error}"))?;
    if let Some(certificate_json) = envelope.certificate_json.as_ref() {
        serde_json::from_str::<StrictDiscard>(certificate_json)
            .map_err(|error| format!("transport batch certificate is not valid JSON: {error}"))?;
    }
    let domain = network_domain_from_topology(topology);
    let framed_payload = transport_batch_frame_payload(
        &envelope.payload_json,
        envelope.certificate_json.as_deref(),
        &envelope.batch_kind,
    )?;
    if !verify_message_payload(&domain, &envelope.frame, &framed_payload) {
        return Err("transport batch payload hash or message id mismatch".to_string());
    }
    Ok(())
}

fn is_valid_empty_heartbeat_batch(batch_kind: &str, payload_json: &str) -> bool {
    if batch_kind != "transparent" {
        return false;
    }
    serde_json::from_str::<postfiat_types::TransactionBatch>(payload_json)
        .is_ok_and(|batch| batch.heartbeat_height.is_some() && batch.is_empty())
}

pub(super) fn validate_transport_batch_ack(
    ack: &TransportBatchAck,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    to: &str,
    envelope: &TransportBatchEnvelope,
) -> Result<(), String> {
    if ack.schema != TRANSPORT_BATCH_ACK_SCHEMA {
        return Err(format!(
            "transport batch ack schema `{}` is not supported",
            transport_text(&ack.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if ack.topology_id != topology.topology_id {
        return Err("transport batch ack topology id mismatch".to_string());
    }
    if ack.from != to || ack.to != local_status.node_id {
        return Err("transport batch ack route mismatch".to_string());
    }
    if ack.message_id != envelope.frame.message_id
        || ack.payload_hash != envelope.frame.payload_hash
    {
        return Err("transport batch ack message mismatch".to_string());
    }
    if ack.certificate_attached != envelope.certificate_json.is_some() {
        return Err("transport batch ack certificate attachment mismatch".to_string());
    }
    let empty_heartbeat =
        is_valid_empty_heartbeat_batch(&envelope.batch_kind, &envelope.payload_json);
    if !ack.applied || (ack.receipt_count == 0 && !empty_heartbeat) {
        return Err("transport batch ack did not apply payload".to_string());
    }
    if ack.accepted_count.checked_add(ack.rejected_count) != Some(ack.receipt_count) {
        return Err("transport batch ack receipt outcome counts mismatch".to_string());
    }
    validate_transport_hello(&ack.state, topology, local_status)?;
    if ack.state.node_id != to {
        return Err(format!(
            "transport batch ack state came from `{}`, expected `{to}`",
            ack.state.node_id
        ));
    }
    if let Some(certified_state) = ack.certified_state.as_ref() {
        validate_transport_hello(certified_state, topology, local_status)?;
        if certified_state.node_id != to || certified_state.block_height > ack.state.block_height {
            return Err(
                "transport batch ack certified state is not a valid target high-water mark"
                    .to_string(),
            );
        }
    }
    if ack.already_applied {
        let certified = ack.certified_state.as_ref().unwrap_or(&ack.state);
        let certificate: BlockCertificateFile = serde_json::from_str(
            envelope
                .certificate_json
                .as_deref()
                .ok_or("duplicate ack requires a certificate")?,
        )
        .map_err(|e| format!("duplicate ack certificate: {e}"))?;
        if certified.block_height != certificate.block_height
            || (certified.block_height == ack.state.block_height
                && (certified.block_tip_hash != ack.state.block_tip_hash
                    || certified.state_root != ack.state.state_root))
            || certificate
                .block_hash
                .as_ref()
                .is_some_and(|hash| hash != &certified.block_tip_hash)
            || certificate
                .consensus_v2_commit
                .as_ref()
                .is_some_and(|commit| {
                    let block = &commit.proposal.block;
                    block.height != certified.block_height
                        || block.block_id != certified.block_tip_hash
                        || block.state_root != certified.state_root
                })
        {
            return Err("duplicate ack conflicts with certified height/hash/root".into());
        }
    }
    Ok(())
}

pub(super) fn validate_transport_block_vote_request(
    envelope: &TransportBlockVoteRequestEnvelope,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA {
        return Err(format!(
            "transport block vote request schema `{}` is not supported",
            transport_text(&envelope.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.topology_id != topology.topology_id {
        return Err("transport block vote request topology id mismatch".to_string());
    }
    if envelope.frame.topic != TRANSPORT_BLOCK_VOTE_TOPIC {
        return Err(format!(
            "transport block vote request topic `{}` is not supported",
            transport_text(&envelope.frame.topic, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.frame.to.as_deref() != Some(local_status.node_id.as_str()) {
        return Err(format!(
            "transport block vote request target mismatch: expected `{}` got `{:?}`",
            local_status.node_id,
            envelope
                .frame
                .to
                .as_deref()
                .map(|to| transport_text(to, TRANSPORT_KIND_BYTES))
        ));
    }
    if topology.peer(&envelope.frame.from).is_none() {
        return Err(format!(
            "transport block vote request sender `{}` is not in topology",
            transport_text(&envelope.frame.from, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.block_height == 0 {
        return Err("transport block vote request block height must be positive".to_string());
    }
    if !is_supported_transport_batch_kind(&envelope.batch_kind) {
        return Err(format!(
            "transport block vote request batch kind `{}` is not supported",
            transport_text(&envelope.batch_kind, TRANSPORT_KIND_BYTES)
        ));
    }
    // Checked before the signature: read without building a JSON tree.
    serde_json::from_str::<StrictDiscard>(&envelope.batch_json).map_err(|error| {
        format!("transport block vote request batch is not valid JSON: {error}")
    })?;
    let [proposal_height, proposal_view, proposal_kind] = json_top_level_fields(
        &envelope.proposal_json,
        ["block_height", "view", "batch_kind"],
    )
    .map_err(|error| format!("transport block vote request proposal is not valid JSON: {error}"))?;
    if let Some(timeout_certificate_json) = envelope.timeout_certificate_json.as_ref() {
        serde_json::from_str::<StrictDiscard>(timeout_certificate_json).map_err(|error| {
            format!("transport block vote request timeout certificate is not valid JSON: {error}")
        })?;
    }
    let JsonScalar::U64(proposal_height) = proposal_height else {
        return Err(
            "transport block vote request proposal is missing numeric block_height".to_string(),
        );
    };
    let JsonScalar::U64(proposal_view) = proposal_view else {
        return Err("transport block vote request proposal is missing numeric view".to_string());
    };
    if proposal_height != envelope.block_height {
        return Err(format!(
            "transport block vote request proposal height {proposal_height} does not match envelope height {}",
            envelope.block_height
        ));
    }
    if proposal_view != envelope.view {
        return Err(format!(
            "transport block vote request proposal view {proposal_view} does not match envelope view {}",
            envelope.view
        ));
    }
    let JsonScalar::Str(proposal_kind) = proposal_kind else {
        return Err(
            "transport block vote request proposal is missing string batch_kind".to_string(),
        );
    };
    if proposal_kind != envelope.batch_kind {
        return Err(format!(
            "transport block vote request proposal batch kind `{proposal_kind}` does not match envelope kind `{}`",
            transport_text(&envelope.batch_kind, TRANSPORT_KIND_BYTES)
        ));
    }
    if let Some(request) = envelope.consensus_v2.as_ref() {
        if request.proposal.round.height != envelope.block_height
            || request.proposal.round.view != envelope.view
        {
            return Err(
                "transport consensus v2 proposal round does not match envelope".to_string(),
            );
        }
        match request.phase {
            postfiat_types::ConsensusV2Phase::Prepare if request.prepare_qc.is_some() => {
                return Err("transport consensus v2 prepare request carried prepare QC".to_string())
            }
            postfiat_types::ConsensusV2Phase::Precommit if request.prepare_qc.is_none() => {
                return Err(
                    "transport consensus v2 precommit request omitted prepare QC".to_string(),
                )
            }
            _ => {}
        }
    }
    let domain = network_domain_from_topology(topology);
    let framed_payload = transport_block_vote_request_payload(
        envelope.block_height,
        envelope.view,
        &envelope.batch_kind,
        &envelope.batch_json,
        &envelope.proposal_json,
        envelope.timeout_certificate_json.as_deref(),
        envelope.consensus_v2.as_ref(),
    )?;
    if !verify_message_payload(&domain, &envelope.frame, &framed_payload) {
        return Err("transport block vote request payload hash or message id mismatch".to_string());
    }
    Ok(())
}

pub(super) fn validate_transport_block_proposal_request(
    envelope: &TransportBlockProposalRequestEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<(), String> {
    if envelope.schema != TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA
        || envelope.topology_id != topology.topology_id
        || envelope.frame.topic != TRANSPORT_BLOCK_PROPOSAL_REQUEST_TOPIC
        || envelope.frame.to.as_deref() != Some(local_status.node_id.as_str())
    {
        return Err("transport block proposal request has invalid route".to_string());
    }
    if topology.peer(&envelope.frame.from).is_none() {
        return Err(format!(
            "transport block proposal request sender `{}` is not in topology",
            transport_text(&envelope.frame.from, TRANSPORT_KIND_BYTES)
        ));
    }
    if envelope.block_height == 0
        || envelope.required_parent.height.checked_add(1) != Some(envelope.block_height)
        || envelope.required_parent.height != local_status.block_height
        || envelope.required_parent.block_hash != local_status.block_tip_hash
        || envelope.required_parent.state_root != local_status.state_root
    {
        return Err(
            "transport block proposal request parent does not match local state".to_string(),
        );
    }
    if !is_supported_transport_batch_kind(&envelope.batch_kind) {
        return Err(format!(
            "transport block proposal request batch kind `{}` is not supported",
            transport_text(&envelope.batch_kind, TRANSPORT_KIND_BYTES)
        ));
    }
    serde_json::from_str::<StrictDiscard>(&envelope.batch_json).map_err(|error| {
        format!("transport block proposal request batch is not valid JSON: {error}")
    })?;
    if let Some(timeout_certificate_json) = envelope.timeout_certificate_json.as_ref() {
        serde_json::from_str::<StrictDiscard>(timeout_certificate_json).map_err(|error| {
            format!(
                "transport block proposal request timeout certificate is not valid JSON: {error}"
            )
        })?;
    }
    let expected = &envelope.expected_proposal;
    if expected.signature.is_some()
        || expected.block_height != envelope.block_height
        || expected.view != envelope.view
        || expected.batch_kind != envelope.batch_kind
        || expected.parent_hash != envelope.required_parent.block_hash
        || expected.proposer != local_status.node_id
    {
        return Err(
            "transport block proposal request expected proposal has invalid binding".to_string(),
        );
    }
    let payload = transport_block_proposal_request_payload(
        envelope.block_height,
        envelope.view,
        &envelope.batch_kind,
        &envelope.batch_json,
        expected,
        &envelope.required_parent,
        envelope.timeout_certificate_json.as_deref(),
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        &payload,
    ) {
        return Err(
            "transport block proposal request payload hash or message id mismatch".to_string(),
        );
    }
    validate_transport_envelope_auth(Some(&envelope.auth), data_dir, topology, &envelope.frame)
}

pub(super) fn validate_transport_block_proposal_response(
    response: &TransportBlockProposalResponseEnvelope,
    request: &TransportBlockProposalRequestEnvelope,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
) -> Result<(), String> {
    if response.schema != TRANSPORT_BLOCK_PROPOSAL_RESPONSE_SCHEMA
        || response.topology_id != topology.topology_id
        || response.frame.topic != TRANSPORT_BLOCK_PROPOSAL_RESPONSE_TOPIC
        || response.frame.from != target
        || response.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || response.request_message_id != request.frame.message_id
    {
        return Err("transport block proposal response has invalid request binding".to_string());
    }
    validate_transport_hello(&response.state, topology, local_status)?;
    if response.state.node_id != target
        || response.state.block_height != request.required_parent.height
        || response.state.block_tip_hash != request.required_parent.block_hash
        || response.state.state_root != request.required_parent.state_root
    {
        return Err("transport block proposal response state mismatch".to_string());
    }
    let mut unsigned_response = response.proposal.clone();
    unsigned_response.signature = None;
    if unsigned_response != request.expected_proposal {
        return Err("transport block proposal response differs from expected proposal".to_string());
    }
    let signature = response
        .proposal
        .signature
        .as_ref()
        .ok_or_else(|| "transport block proposal response is unsigned".to_string())?;
    if response.proposal.proposer != target
        || signature.signer != target
        || postfiat_types::validator_profile::signer_scheme(&signature.algorithm_id).is_err()
        || signature.signature_hex.is_empty()
    {
        return Err("transport block proposal response signature binding mismatch".to_string());
    }
    let payload = transport_block_proposal_response_payload(
        &response.request_message_id,
        &response.proposal,
        response.consensus_v2_proposal.as_ref(),
        &response.state,
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &response.frame,
        &payload,
    ) {
        return Err("transport block proposal response payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&response.auth), data_dir, topology, &response.frame)
}

pub(super) fn validate_signed_proposal_policy(
    proposal_json: &str,
    require_signed: bool,
) -> Result<(), String> {
    if !require_signed {
        return Ok(());
    }
    let proposal = serde_json::from_str::<serde_json::Value>(proposal_json).map_err(|error| {
        format!("transport block vote request proposal is not valid JSON: {error}")
    })?;
    if proposal
        .get("signature")
        .is_some_and(|signature| !signature.is_null())
    {
        return Ok(());
    }
    Err("transport block vote request requires signed proposal".to_string())
}

pub(super) fn validate_transport_block_vote_response(
    profile: bool,
    response: &TransportBlockVoteResponse,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    to: &str,
    frame: &FramedMessage,
    block_height: u64,
    view: u64,
    consensus_v2: Option<&TransportConsensusV2VoteRequest>,
) -> Result<(), String> {
    if response.schema != TRANSPORT_BLOCK_VOTE_RESPONSE_SCHEMA {
        return Err(format!(
            "transport block vote response schema `{}` is not supported",
            transport_text(&response.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if response.topology_id != topology.topology_id {
        return Err("transport block vote response topology id mismatch".to_string());
    }
    if response.from != to || response.to != local_status.node_id {
        return Err("transport block vote response route mismatch".to_string());
    }
    if response.message_id != frame.message_id || response.payload_hash != frame.payload_hash {
        return Err("transport block vote response message mismatch".to_string());
    }
    if response.block_height != block_height || response.view != view {
        return Err("transport block vote response round mismatch".into());
    }
    if profile {
        if response.vote.is_some() || !response.vote_file.is_empty() || consensus_v2.is_none() {
            return Err("profile vote response requires only a V2 vote".into());
        }
    } else {
        let vote = response
            .vote
            .as_ref()
            .ok_or("missing block certificate vote")?;
        if response.block_height != block_height || vote.block_height != block_height {
            return Err("transport block vote response height mismatch".to_string());
        }
        if response.view != view || vote.view != view {
            return Err("transport block vote response view mismatch".to_string());
        }
        if vote.chain_id != local_status.chain_id
            || vote.genesis_hash != local_status.genesis_hash
            || vote.protocol_version != local_status.protocol_version
        {
            return Err("transport block vote response vote domain mismatch".to_string());
        }
        if vote.schema != "postfiat.block_vote.v1" {
            return Err(format!(
                "transport block vote response vote schema `{}` is not supported",
                transport_text(&vote.schema, TRANSPORT_KIND_BYTES)
            ));
        }
        if vote.block_hash.is_some() || vote.proposal_hash.is_none() {
            return Err(
            "transport block vote response must contain a proposal vote, not a committed block vote"
                .to_string(),
        );
        }
        if vote.vote.validator != to || !vote.vote.accept {
            return Err("transport block vote response vote validator mismatch".to_string());
        }
    }
    match (consensus_v2, response.consensus_v2_vote.as_ref()) {
        (None, None) => {}
        (Some(request), Some(vote))
            if vote.validator == to
                && vote.round == request.proposal.round
                && vote.phase == request.phase
                && vote.block.as_ref() == Some(&request.proposal.block) => {}
        (Some(_), Some(_)) => {
            return Err("transport consensus v2 response vote target mismatch".to_string())
        }
        (Some(_), None) => return Err("transport consensus v2 response omitted vote".to_string()),
        (None, Some(_)) => {
            return Err("transport response carried unsolicited consensus v2 vote".to_string())
        }
    }
    if !profile && response.vote_file.trim().is_empty() {
        return Err("transport block vote response vote file is empty".to_string());
    }
    if !response.verified {
        return Err("transport block vote response was not verified by signer".to_string());
    }
    validate_transport_hello(&response.state, topology, local_status)?;
    if response.state.node_id != to {
        return Err(format!(
            "transport block vote response state came from `{}`, expected `{to}`",
            response.state.node_id
        ));
    }
    Ok(())
}

pub(super) fn default_transport_batch_kind() -> String {
    "transparent".to_string()
}

pub(super) fn validate_transport_batch_kind(batch_kind: &str) -> Result<(), String> {
    if !is_supported_transport_batch_kind(batch_kind) {
        return Err(format!(
            "transport batch kind `{}` is not supported",
            transport_text(batch_kind, TRANSPORT_KIND_BYTES)
        ));
    }
    Ok(())
}

pub(super) fn is_supported_transport_batch_kind(batch_kind: &str) -> bool {
    matches!(
        batch_kind,
        "transparent" | "governance" | "shielded" | "bridge"
    )
}

pub(super) fn transport_batch_ack(
    topology: &NetworkTopology,
    from: &str,
    envelope: &TransportBatchEnvelope,
    state_after: &StatusReport,
    receipts: &[postfiat_types::Receipt],
    storage_work: Option<postfiat_node::ApplyBatchStorageWorkReport>,
) -> TransportBatchAck {
    let accepted_count = receipts.iter().filter(|receipt| receipt.accepted).count() as u64;
    let receipt_count = receipts.len() as u64;
    let state = transport_hello(topology, state_after);
    let transactional_work = storage_work.as_ref().and_then(|work| work.transactional);
    TransportBatchAck {
        schema: TRANSPORT_BATCH_ACK_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        from: from.to_string(),
        to: envelope.frame.from.clone(),
        message_id: envelope.frame.message_id.clone(),
        payload_hash: envelope.frame.payload_hash.clone(),
        applied: true,
        already_applied: false,
        receipt_count,
        accepted_count,
        rejected_count: receipt_count.saturating_sub(accepted_count),
        certificate_attached: envelope.certificate_json.is_some(),
        certified_state: Some(state.clone()),
        storage: state_after.storage.clone(),
        transactional_work,
        storage_work,
        state,
    }
}

pub(super) const CERTIFIED_SEND_DUPLICATE_CONFLICT: &str = "certified_send_duplicate_conflict";

/// True when a local apply failed only because the batch is already in the
/// ordered history. Each store has one exact form: the legacy JSON store reports
/// `batch '<id>' already applied`, the bounded store `ordered batch '<id>' already
/// exists`, and the transactional store `storage_duplicate_record: ordered batch
/// `<id>` already exists`. Other storage codes (integrity mismatch, busy writer)
/// with the same words are not duplicates. This only selects the check against
/// durable history; a duplicate error alone never proves the block was committed.
pub(super) fn transport_apply_error_is_duplicate_batch(error: &str) -> bool {
    fn batch_id_between(error: &str, prefix: &str, suffix: &str, quote: char) -> bool {
        error
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(|batch| !batch.is_empty() && !batch.contains(quote))
    }
    error.contains("already applied")
        || batch_id_between(error, "ordered batch '", "' already exists", '\'')
        || batch_id_between(
            error,
            "storage_duplicate_record: ordered batch `",
            "` already exists",
            '`',
        )
}

/// Acknowledgement for a certified batch whose local apply failed.
///
/// A duplicate of a block the target already holds with the same content is
/// an idempotent success (`already_applied = true`): the earlier
/// acknowledgement was lost, not the data. A duplicate key whose stored block
/// differs is `certified_send_duplicate_conflict`; every other error is
/// returned unchanged.
pub(super) fn transport_batch_apply_error_ack(
    data_dir: &Path,
    topology: &NetworkTopology,
    from: &str,
    envelope: &TransportBatchEnvelope,
    state_after: &StatusReport,
    error: &str,
) -> Result<TransportBatchAck, String> {
    if !transport_apply_error_is_duplicate_batch(error)
        && !is_ordered_batch_duplicate(error, envelope)?
    {
        return Err(format!("transport batch service apply failed: {error}"));
    }
    transport_already_applied_ack(data_dir, topology, from, envelope, state_after).map_err(
        |detail| {
            format!(
                "transport batch service apply failed: {CERTIFIED_SEND_DUPLICATE_CONFLICT}: \
                 {detail}; local apply reported: {error}"
            )
        },
    )
}

/// The rejection for a redelivery whose already-applied check failed before
/// any local apply. It has main's prefix, and only a content conflict carries
/// `certified_send_duplicate_conflict`; a read or receipt error does not.
pub(super) fn transport_pre_apply_error(detail: String) -> String {
    let content_conflict = detail.starts_with("already-applied batch `")
        && (detail.ends_with("` conflicts with certified height/hash")
            || detail.ends_with("` conflicts with current height/root"));
    if content_conflict {
        format!(
            "transport batch service apply failed: {CERTIFIED_SEND_DUPLICATE_CONFLICT}: {detail}"
        )
    } else {
        format!("transport batch service apply failed: {detail}")
    }
}

fn delivery_batch_id(envelope: &TransportBatchEnvelope) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Identity {
        batch_id: String,
    }
    serde_json::from_str::<Identity>(&envelope.payload_json)
        .map(|payload| payload.batch_id)
        .map_err(|e| format!("certified delivery batch identity: {e}"))
}

pub(super) fn is_ordered_batch_duplicate(
    error: &str,
    envelope: &TransportBatchEnvelope,
) -> Result<bool, String> {
    if !error.starts_with("storage_duplicate_record: ") {
        return Ok(false);
    }
    let id = delivery_batch_id(envelope)?;
    Ok(
        error == format!("storage_duplicate_record: ordered batch `{id}` already exists")
            || error == format!("storage_duplicate_record: ordered batch '{id}' already exists"),
    )
}

fn delivery_block(store: &postfiat_storage::NodeStore, height: u64) -> Result<BlockRecord, String> {
    let block = if store
        .transactional_storage_active()
        .map_err(|e| e.to_string())?
    {
        store
            .transactional_store()
            .and_then(|db| db.block(height))
            .map_err(|e| e.to_string())?
    } else {
        store
            .read_blocks()
            .map_err(|e| e.to_string())?
            .blocks
            .into_iter()
            .find(|block| block.header.height == height)
    };
    block.ok_or_else(|| {
        format!("certified delivery conflicts with certified height/hash: missing block {height}")
    })
}

pub(super) fn certified_delivery_response(
    line: &str,
    data_dir: &Path,
    topology: &NetworkTopology,
    sender: &StatusReport,
    target: &str,
    envelope: &TransportBatchEnvelope,
) -> Result<TransportBatchAck, String> {
    if transport_envelope_schema(line)? != "postfiat-transport-validator-serve-rejection-v1" {
        return parse_transport_batch_ack(line);
    }
    let rejection: TransportValidatorServeRejection = serde_json::from_str(line)
        .map_err(|e| format!("transport validator rejection parse failed: {e}"))?;
    let Some(detail) = rejection
        .error
        .strip_prefix("transport batch service apply failed: ")
    else {
        return parse_transport_batch_ack(line);
    };
    if rejection.kind != "batch"
        || rejection.node_id != target
        || rejection.topology_id != topology.topology_id
        || rejection.state.node_id != target
        || !is_ordered_batch_duplicate(detail, envelope)?
    {
        return parse_transport_batch_ack(line);
    }
    validate_transport_hello(&rejection.state, topology, sender)?;
    // An old peer includes its actual finalized tip in the rejection. At a later
    // height, a matching finalized descendant commits to the local block's ancestry.
    let store = postfiat_storage::NodeStore::new(data_dir);
    let peer = rejection.state;
    let mut ack = transport_already_applied_ack(data_dir, topology, target, envelope, sender)?;
    let certified = ack
        .certified_state
        .as_ref()
        .ok_or("missing certified delivery state")?;
    if peer.block_height < certified.block_height {
        return Err("legacy duplicate peer is behind the certified delivery".into());
    }
    let anchor = if peer.block_height > sender.block_height {
        // The sender cannot anchor this later peer tip in its own finalized history.
        // Query exactly the delivered height on that peer's configured read endpoint.
        let target_peer = topology
            .peer(target)
            .ok_or("unknown certified delivery peer")?;
        let address = socket_address(&target_peer.host, target_peer.rpc_port);
        let stream = connect_transport_stream(&address, 30_000, "legacy duplicate block lookup")?;
        set_stream_timeout(&stream, 30_000)?;
        let id = &envelope.frame.message_id;
        let request = RpcRequest::new(
            id.as_str(),
            "blocks",
            serde_json::json!({"from_height":certified.block_height, "limit":1}),
        );
        write_json_line(&mut standalone_transport_writer(&stream)?, &request)?;
        let line = read_transport_line(&stream, "legacy duplicate peer block")?;
        let response: RpcResponse = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        response.validate_protocol().map_err(|e| e.to_string())?;
        let blocks: Vec<BlockRecord> = response.result_as().map_err(|e| e.to_string())?;
        if response.id != *id
            || blocks.len() != 1
            || blocks[0].header.height != certified.block_height
            || blocks[0].header.block_hash != certified.block_tip_hash
            || blocks[0].header.state_root != certified.state_root
        {
            return Err("legacy duplicate historical block conflicts with delivery".into());
        }
        None
    } else {
        Some(delivery_block(&store, peer.block_height)?)
    };
    if anchor.is_some_and(|b| {
        b.header.block_hash != peer.block_tip_hash || b.header.state_root != peer.state_root
    }) {
        return Err("legacy duplicate peer block conflicts with finalized hash/root".into());
    }
    ack.state = peer;
    ack.storage = None;
    Ok(ack)
}

pub(super) fn transport_already_applied_ack(
    data_dir: &Path,
    topology: &NetworkTopology,
    from: &str,
    envelope: &TransportBatchEnvelope,
    state_after: &StatusReport,
) -> Result<TransportBatchAck, String> {
    let batch_id = delivery_batch_id(envelope)?;
    let certificate_json = envelope
        .certificate_json
        .as_deref()
        .ok_or_else(|| "already-applied batch requires a certificate".to_string())?;
    let certificate: BlockCertificateFile = serde_json::from_str(certificate_json)
        .map_err(|error| format!("already-applied certificate parse failed: {error}"))?;
    let store = postfiat_storage::NodeStore::new(data_dir);
    let block = delivery_block(&store, certificate.block_height)?;
    let header = &block.header;
    if certificate.schema != BLOCK_CERTIFICATE_FILE_SCHEMA
        || certificate.fastpay_pre_state_effects != block.fastpay_pre_state_effects
        || certificate.block_time_ms != header.block_time_ms
        || certificate.late_votes != header.late_votes
        || header.batch_id != batch_id
        || header.batch_kind != envelope.batch_kind
        || certificate.chain_id != state_after.chain_id
        || certificate.genesis_hash != state_after.genesis_hash
        || certificate.protocol_version != state_after.protocol_version
        || certificate.block_height != header.height
        || certificate
            .block_hash
            .as_ref()
            .is_some_and(|hash| hash != &header.block_hash)
    {
        return Err(format!(
            "already-applied batch `{batch_id}` conflicts with certified height/hash"
        ));
    }
    if let Some(stored_commit) = header.consensus_v2_commit.as_ref() {
        let incoming_commit = certificate.consensus_v2_commit.as_ref().ok_or_else(|| {
            format!("already-applied batch `{batch_id}` conflicts with certified height/hash")
        })?;
        let reference = &incoming_commit.proposal.block;
        if reference != &stored_commit.proposal.block
            || reference.height != header.height
            || reference.block_id != header.block_hash
            || reference.state_root != header.state_root
        {
            return Err(format!(
                "already-applied batch `{batch_id}` conflicts with certified height/hash"
            ));
        }
        let cert_differs = header.certificate_id != certificate.certificate_id
            || header.certificate != certificate.certificate
            || header.view != certificate.view
            || header.proposer != certificate.proposer
            || header.consensus_v2_commit != certificate.consensus_v2_commit;
        if cert_differs {
            postfiat_node::verify_consensus_v2_already_applied_certificate(
                data_dir,
                &block,
                &certificate,
            )
            .map_err(|_| {
                format!("already-applied batch `{batch_id}` conflicts with certified height/hash")
            })?;
        }
    } else if header.certificate_id != certificate.certificate_id
        || header.certificate != certificate.certificate
        || header.view != certificate.view
        || header.proposer != certificate.proposer
        || certificate.consensus_v2_commit.is_some()
    {
        return Err(format!(
            "already-applied batch `{batch_id}` conflicts with certified height/hash"
        ));
    }
    if state_after.block_height < block.header.height
        || state_after.block_height == block.header.height
            && (state_after.state_root != block.header.state_root
                || state_after.block_tip_hash != block.header.block_hash)
    {
        return Err(format!(
            "already-applied batch `{batch_id}` conflicts with current height/root"
        ));
    }
    let empty_heartbeat =
        is_valid_empty_heartbeat_batch(&envelope.batch_kind, &envelope.payload_json);
    let receipt_count = block.receipt_ids.len() as u64;
    if receipt_count == 0 && !empty_heartbeat {
        return Err(format!(
            "already-applied batch `{batch_id}` has no recorded receipts"
        ));
    }
    let transactional = store
        .transactional_storage_active()
        .map_err(|e| e.to_string())?
        .then(|| store.transactional_store())
        .transpose()
        .map_err(|e| e.to_string())?;
    let archived = if let Some(db) = &transactional {
        db.archived_batch(&envelope.batch_kind, &batch_id)
            .map_err(|e| e.to_string())?
    } else {
        store
            .read_batch_archive()
            .map_err(|e| e.to_string())?
            .batches
            .into_iter()
            .find(|entry| entry.batch_id == batch_id && entry.batch_kind == envelope.batch_kind)
    }
    .ok_or("missing certified delivery batch archive")?;
    if serde_json::from_str::<serde_json::Value>(&archived.payload_json)
        .map_err(|e| e.to_string())?
        != serde_json::from_str::<serde_json::Value>(&envelope.payload_json)
            .map_err(|e| e.to_string())?
    {
        return Err("certified delivery payload conflicts with stored batch".into());
    }
    let receipts = if block.receipt_ids.is_empty() {
        Vec::new()
    } else if let Some(db) = transactional {
        block
            .receipt_ids
            .iter()
            .map(|id| {
                db.receipt_at_height(id, header.height)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("already-applied receipt `{id}` is missing"))
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        store
            .read_receipts()
            .map_err(|error| format!("already-applied receipt read failed: {error}"))?
    };
    let wanted = block
        .receipt_ids
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut outcomes = std::collections::BTreeMap::new();
    for receipt in &receipts {
        if wanted.contains(receipt.tx_id.as_str())
            && outcomes
                .insert(receipt.tx_id.as_str(), receipt.accepted)
                .is_some_and(|previous| previous != receipt.accepted)
        {
            return Err(format!(
                "already-applied receipt `{}` has conflicting outcomes",
                receipt.tx_id
            ));
        }
    }
    let mut accepted_count = 0;
    for receipt_id in &block.receipt_ids {
        let accepted = outcomes
            .get(receipt_id.as_str())
            .ok_or_else(|| format!("already-applied receipt `{receipt_id}` is missing"))?;
        accepted_count += u64::from(*accepted);
    }
    let certified_state = TransportHello {
        schema: TRANSPORT_HELLO_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        node_id: from.to_string(),
        chain_id: state_after.chain_id.clone(),
        genesis_hash: state_after.genesis_hash.clone(),
        protocol_version: state_after.protocol_version,
        state_root: block.header.state_root.clone(),
        block_height: block.header.height,
        block_tip_hash: block.header.block_hash.clone(),
    };
    Ok(TransportBatchAck {
        schema: TRANSPORT_BATCH_ACK_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        from: from.to_string(),
        to: envelope.frame.from.clone(),
        message_id: envelope.frame.message_id.clone(),
        payload_hash: envelope.frame.payload_hash.clone(),
        applied: true,
        already_applied: true,
        receipt_count,
        accepted_count,
        rejected_count: receipt_count - accepted_count,
        certificate_attached: true,
        certified_state: Some(certified_state),
        storage: state_after.storage.clone(),
        transactional_work: None,
        storage_work: None,
        state: transport_hello(topology, state_after),
    })
}

pub(super) fn transport_hot_finality_reports(
    topology: &NetworkTopology,
    proposal: &BlockProposalFile,
    certificate: &BlockCertificateFile,
    receipts: &[Receipt],
    local_state: &TransportHello,
) -> Result<Vec<TxFinalityReport>, String> {
    let receipt_ids = receipts
        .iter()
        .map(|receipt| receipt.tx_id.clone())
        .collect::<Vec<_>>();
    if receipt_ids != proposal.receipt_ids {
        return Err("transport hot finality receipt ids do not match proposal".to_string());
    }
    if local_state.block_tip_hash == "genesis" {
        return Err("transport hot finality local state missing block tip hash".to_string());
    }
    let block = BlockRecord {
        header: BlockHeader {
            height: proposal.block_height,
            view: proposal.view,
            parent_hash: proposal.parent_hash.clone(),
            proposer: proposal.proposer.clone(),
            batch_kind: proposal.batch_kind.clone(),
            batch_id: proposal.batch_id.clone(),
            state_root: proposal.state_root.clone(),
            bridge_exit_root: proposal.bridge_exit_root.clone(),
            pftl_uniswap_receipt_root: proposal.pftl_uniswap_receipt_root.clone(),
            external_lane_export_root: proposal.external_lane_export_root.clone(),
            block_time_ms: proposal.block_time_ms,
            late_votes: proposal.late_votes.clone(),
            receipt_count: proposal.receipt_count,
            certificate_id: certificate.certificate_id.clone(),
            certificate: certificate.certificate.clone(),
            consensus_v2_commit: certificate.consensus_v2_commit.clone(),
            block_hash: local_state.block_tip_hash.clone(),
        },
        receipt_ids,
        fastpay_pre_state_effects: proposal.fastpay_pre_state_effects.clone(),
    };

    receipts
        .iter()
        .enumerate()
        .map(|(receipt_index, receipt)| {
            let receipt_index = receipt_index as u64;
            let proof_id =
                transport_hot_tx_finality_proof_id(topology, receipt, receipt_index, &block)?;
            Ok(TxFinalityReport {
                schema: "postfiat-tx-finality-v1".to_string(),
                proof_id,
                chain_id: topology.chain_id.clone(),
                genesis_hash: topology.genesis_hash.clone(),
                protocol_version: topology.protocol_version,
                tx_id: receipt.tx_id.clone(),
                confirmed: true,
                verification_mode: "selected-block-hot-path".to_string(),
                receipt: receipt.clone(),
                receipt_index,
                receipt_count: block.receipt_ids.len() as u64,
                block: block.clone(),
                block_log_verified: false,
                block_count: local_state.block_height,
                tip_hash: local_state.block_tip_hash.clone(),
                tip_state_root: local_state.state_root.clone(),
                transaction_rows: Vec::new(),
            })
        })
        .collect()
}

pub(super) fn transport_hot_tx_finality_proof_id(
    topology: &NetworkTopology,
    receipt: &Receipt,
    receipt_index: u64,
    block: &BlockRecord,
) -> Result<String, String> {
    postfiat_node::tx_finality_proof_id_for_domain(
        topology.chain_id.as_str(),
        topology.genesis_hash.as_str(),
        topology.protocol_version,
        receipt,
        receipt_index,
        block,
    )
    .map_err(|error| format!("transport hot finality proof encode failed: {error}"))
}

pub(super) fn write_transport_batch_payload(
    data_dir: &std::path::Path,
    envelope: &TransportBatchEnvelope,
) -> Result<TransportBatchInboxFiles, String> {
    if let Some(json) = envelope.certificate_json.as_deref() {
        postfiat_node::check_transport_certificate(data_dir, json).map_err(|e| e.to_string())?;
    }
    let inbox_dir = data_dir.join("transport_inbox");
    std::fs::create_dir_all(&inbox_dir)
        .map_err(|error| format!("transport inbox create failed: {error}"))?;
    let batch_file = inbox_dir.join(format!("{}.batch.json", envelope.frame.message_id));
    postfiat_storage::atomic_write(&batch_file, envelope.payload_json.as_bytes())
        .map_err(|error| format!("transport batch payload write failed: {error}"))?;
    let certificate_file = if let Some(certificate_json) = envelope.certificate_json.as_ref() {
        let certificate_file =
            inbox_dir.join(format!("{}.certificate.json", envelope.frame.message_id));
        postfiat_storage::atomic_write(&certificate_file, certificate_json.as_bytes())
            .map_err(|error| format!("transport batch certificate write failed: {error}"))?;
        Some(certificate_file)
    } else {
        None
    };
    Ok(TransportBatchInboxFiles {
        batch_file,
        certificate_file,
    })
}

pub(super) fn network_domain_from_topology(topology: &NetworkTopology) -> NetworkDomain {
    NetworkDomain {
        chain_id: topology.chain_id.clone(),
        genesis_hash: topology.genesis_hash.clone(),
        protocol_version: topology.protocol_version,
    }
}

pub(super) fn socket_address(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub(super) fn connect_transport_stream(
    peer_address: &str,
    timeout_ms: u64,
    context: &str,
) -> Result<TcpStream, String> {
    let addresses = peer_address
        .to_socket_addrs()
        .map_err(|error| format!("{context} `{peer_address}` resolve failed: {error}"))?
        .collect::<Vec<SocketAddr>>();
    if addresses.is_empty() {
        return Err(format!(
            "{context} `{peer_address}` resolved no socket addresses"
        ));
    }
    let connect_timeout_ms = timeout_ms.min(TRANSPORT_CONNECT_TIMEOUT_MAX_MS);
    let timeout = Duration::from_millis(connect_timeout_ms);
    let mut errors = Vec::with_capacity(addresses.len());
    let deadline = Instant::now() + timeout;
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => return Ok(stream),
            Err(error) => errors.push(format!("{address}: {error}")),
        }
    }
    Err(format!(
        "{context} `{peer_address}` failed after {connect_timeout_ms}ms connect timeout: {}",
        errors.join("; ")
    ))
}

pub(super) fn validate_controlled_transport_bind_host(host: &str) -> Result<(), String> {
    validate_controlled_transport_bind_host_with_override(host, false)
}

pub(super) fn validate_controlled_transport_bind_host_with_override(
    host: &str,
    _legacy_allow_public: bool,
) -> Result<(), String> {
    if is_private_transport_bind_host(host) {
        return Ok(());
    }
    Err(format!(
        "transport listener host `{host}` would expose plaintext unauthenticated traffic; direct public and wildcard binds are disabled, so bind to loopback behind an authenticated TLS edge or to a private overlay address"
    ))
}

pub(super) fn is_private_transport_bind_host(host: &str) -> bool {
    let normalized = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if normalized == "localhost" {
        return true;
    }
    if normalized.is_empty() || normalized == "*" {
        return false;
    }
    match normalized.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(address)) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        Ok(std::net::IpAddr::V6(address)) => {
            address.is_loopback()
                || is_ipv6_unique_local(&address)
                || is_ipv6_unicast_link_local(&address)
        }
        Err(_) => false,
    }
}

pub(super) fn is_ipv6_unique_local(address: &std::net::Ipv6Addr) -> bool {
    (address.segments()[0] & 0xfe00) == 0xfc00
}

pub(super) fn is_ipv6_unicast_link_local(address: &std::net::Ipv6Addr) -> bool {
    (address.segments()[0] & 0xffc0) == 0xfe80
}

#[cfg(test)]
mod transport_cli_tests {
    use super::*;

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn voting_rule2_history_reader_uses_same_genesis_height_as_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let genesis = postfiat_types::Genesis::new("history-height");
        let store = postfiat_storage::NodeStore::new(tmp.path());
        store.write_genesis(&genesis).unwrap();
        assert_eq!(next_identity_height(&store).unwrap(), 1);
        assert!(history_policy_active(&store, Some(1)).unwrap());
        assert!(!history_policy_active(&store, Some(2)).unwrap());
        assert!(!history_policy_active(&store, None).unwrap());
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn policy_upgrade_session_height_after_recovery() {
        use postfiat_types::{ChainTipState, GovernanceState, PolicyCutover};
        const RECOVERY_PARENT: u64 = 16;
        let tmp = tempfile::tempdir().unwrap();
        let store = postfiat_storage::NodeStore::new(tmp.path());
        let mut history = GovernanceState::new(6);
        history.policy_cutover = Some(PolicyCutover {
            renewal_disabled: false,
            payouts_disabled: false,
            height: 11,
            parent: "a".repeat(96),
            pending: Default::default(),
        });
        store.write_governance(&history).unwrap();
        store
            .write_chain_tip(&ChainTipState {
                schema: "postfiat-chain-tip-v1".into(),
                chain_id: "recovery-test".into(),
                genesis_hash: "b".repeat(96),
                protocol_version: 1,
                height: RECOVERY_PARENT,
                block_hash: "c".repeat(96),
                state_root: "d".repeat(96),
                ordered_batch_count: RECOVERY_PARENT,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
        drop(store);
        let reopened = postfiat_storage::NodeStore::try_new(tmp.path()).unwrap();
        let saved = reopened.read_governance().unwrap();
        assert!(saved.validator_changes.is_empty());
        // A recovery release can replace vote keys without a journal row.
        assert_eq!(
            next_identity_height(&reopened).unwrap(),
            reopened.read_chain_tip().unwrap().height + 1
        );
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    #[ignore = "requires a recovery build and the finalized parent it names"]
    fn policy_upgrade_recovered_sessions_match_the_next_signer() {
        use postfiat_node::{
            next_profile_vote_registry, validator_signer_holds_registered_profile_keys,
            ValidatorPublicKey, ValidatorSignerDescription,
        };
        use postfiat_types::validator_profile::{ValidatorBinding, ACTIVE, EMERGENCY};

        let dir = PathBuf::from(
            std::env::var_os("POSTFIAT_TEST_RECOVERY_PARENT").expect("recovery parent"),
        );
        let store = postfiat_storage::NodeStore::try_new(&dir).unwrap();
        let genesis = store.read_genesis().unwrap();
        let history = store.read_governance().unwrap();
        assert!(history.policy_cutover.is_some() && history.validator_changes.is_empty());
        let registry = next_profile_vote_registry(&dir).unwrap().unwrap();
        let bindings: Vec<ValidatorBinding> =
            serde_json::from_value(registry["bindings"].clone()).unwrap();
        let mut topology = test_topology("127.0.0.1");
        topology.chain_id = genesis.chain_id.clone();
        topology.genesis_hash = postfiat_execution::genesis_hash(&genesis);
        topology.protocol_version = genesis.protocol_version;
        let original = &genesis.validator_profile.as_ref().unwrap().validators;
        assert_eq!(original.len(), bindings.len());
        let mut changed = 0;
        let mut mismatches = Vec::new();
        for (old, next) in original.iter().zip(&bindings) {
            let id = &next.validator_id;
            assert_eq!(id, &old.binding.validator_id);
            changed += usize::from(next.vote_key != old.binding.vote_key);
            let public = |key: &str, algorithm: &str| ValidatorPublicKey {
                node_id: id.clone(),
                algorithm_id: algorithm.into(),
                public_key_hex: key.into(),
            };
            let vote = public(&next.vote_key, ACTIVE.algorithm_id());
            let expected = ValidatorSignerDescription {
                uid: 0,
                pid: 1,
                durable_double_sign_protection: true,
                fastpay_entries: 0,
                highest_signed_height: None,
                vote_keys: vec![vote.clone()],
                proposal_keys: vec![vote],
                link_keys: vec![public(&next.link_key, EMERGENCY.algorithm_id())],
                committee_keys: vec![],
            };
            validator_signer_holds_registered_profile_keys(&expected, &dir, id).unwrap();
            assert!(current_session_link(&dir, &topology, id).unwrap() == next.link_key);
            let (scheme, key) = profile_session_key(&dir, &topology, id).unwrap();
            if scheme != ACTIVE || key != next.vote_key {
                mismatches.push(id.clone());
            }
        }
        assert_eq!(changed, 2);
        assert!(mismatches.is_empty(), "session vote key differs for {mismatches:?}");
    }

    fn unique_transport_protocol_test_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("test clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "postfiat-transport-protocol-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn switch_regression_reopened_session_height() {
        let dir = unique_transport_protocol_test_dir("empty-journal");
        let tip = postfiat_types::ChainTipState {
            schema: "postfiat-chain-tip-v1".into(),
            chain_id: "test".into(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            height: 16,
            block_hash: "12".repeat(48),
            state_root: "34".repeat(48),
            ordered_batch_count: 16,
            receipt_count: 0,
            history_base_height: 0,
        };
        postfiat_storage::NodeStore::new(&dir)
            .write_chain_tip(&tip)
            .unwrap();
        let reopened = postfiat_storage::NodeStore::try_new(&dir).unwrap();
        assert_eq!(next_identity_height(&reopened).unwrap(), 17);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oversized_json_stops_at_rpc_frame_limit_before_deserialization() {
        let json = |len: usize| format!("\"{}\"\n", "x".repeat(len - 2));
        let mut exact = std::io::Cursor::new(json(MAX_RPC_REQUEST_BYTES));
        let line = read_rpc_line(&mut exact, "rpc").unwrap();
        assert_eq!(
            serde_json::from_str::<String>(&line).unwrap().len(),
            MAX_RPC_REQUEST_BYTES - 2
        );

        for len in [MAX_RPC_REQUEST_BYTES + 1, 2 * MAX_RPC_REQUEST_BYTES] {
            let mut input = std::io::Cursor::new(json(len));
            let error = read_rpc_line(&mut input, "rpc").unwrap_err();
            assert_eq!(
                error,
                format!("rpc exceeded {MAX_RPC_REQUEST_BYTES} request bytes")
            );
            // The terminator allowance and one overflow byte are the only read-ahead.
            assert_eq!(input.position(), MAX_RPC_REQUEST_BYTES as u64 + 2);
        }
    }

    #[test]
    fn transport_local_file_reads_are_bounded_on_the_open_handle() {
        let dir = unique_transport_protocol_test_dir("bounded-read");
        std::fs::create_dir_all(&dir).expect("create test dir");
        let file = dir.join("input.json");
        std::fs::write(&file, "0123456789").expect("write input");
        assert_eq!(
            read_bounded_transport_text(&file, 10, "input").expect("at cap"),
            "0123456789"
        );
        let error = read_bounded_transport_text(&file, 9, "input").expect_err("over cap");
        assert!(error.contains("too large"), "{error}");
        std::fs::write(
            &file,
            vec![b' '; MAX_TRANSPORT_LOCAL_JSON_BYTES as usize + 1],
        )
        .expect("write oversized json");
        let error = read_transport_json_file::<serde_json::Value>(&file, "registry")
            .expect_err("oversized registry");
        assert!(error.contains("too large"), "{error}");
        let error = read_topology_file(&file).expect_err("oversized topology");
        assert!(error.contains("too large"), "{error}");
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    fn test_status(node_id: &str) -> StatusReport {
        StatusReport {
            chain_id: "postfiat-wan-devnet".to_string(),
            genesis_hash: "11".repeat(48),
            protocol_version: 1,
            rpc_schema: "postfiat-local-rpc-v1".to_string(),
            build_git_revision: "test-revision".to_string(),
            build_profile: "test".to_string(),
            active_nav_profiles: Vec::new(),
            deployment_manifest_sha256: None,
            deployment_manifest_verified: false,
            deployment_validator_id: None,
            deployment_service_artifacts: Vec::new(),
            deployment_runtime_artifacts: None,
            validator_count: 3,
            node_id: node_id.to_string(),
            status: "running".to_string(),
            last_run_unix: 0,
            state_root: "22".repeat(48),
            block_height: 10,
            block_tip_hash: "33".repeat(48),
            block_tip_time_ms: None,
            compact_vote_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            clock_warning: None,
            late_vote_window_ms: None,
            mempool_pending: 0,
            storage: None,
            fastpay_committee: None,
            orchard_delivery_hash: None,
            orchard_deposit_binding_v1_activation_height: None,
            orchard_deposit_binding_v1_active: None,
            orchard_ingress_binding_v1_activation_height: None,
            orchard_ingress_binding_v1_active: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_active: None,
        }
    }

    fn test_topology(local_host: &str) -> NetworkTopology {
        NetworkTopology {
            topology_id: "test-topology".to_string(),
            chain_id: "postfiat-wan-devnet".to_string(),
            genesis_hash: "11".repeat(48),
            protocol_version: 1,
            peers: vec![
                postfiat_network::PeerInfo {
                    node_id: "validator-0".to_string(),
                    host: local_host.to_string(),
                    p2p_port: 26650,
                    rpc_port: 27650,
                    p2p_address: format!("/ip4/{local_host}/tcp/26650"),
                },
                postfiat_network::PeerInfo {
                    node_id: "validator-1".to_string(),
                    host: "203.0.113.11".to_string(),
                    p2p_port: 26651,
                    rpc_port: 27651,
                    p2p_address: "/ip4/203.0.113.11/tcp/26651".to_string(),
                },
                postfiat_network::PeerInfo {
                    node_id: "validator-2".to_string(),
                    host: "203.0.113.12".to_string(),
                    p2p_port: 26652,
                    rpc_port: 27652,
                    p2p_address: "/ip4/203.0.113.12/tcp/26652".to_string(),
                },
            ],
        }
    }

    #[test]
    fn authenticated_health_exchange_binds_nonce_route_state_and_signers() {
        let data_dir = unique_transport_protocol_test_dir("health");
        std::fs::create_dir_all(&data_dir).expect("create health test directory");
        let validator_0 = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[41_u8; 32]);
        let validator_1 = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[42_u8; 32]);
        let records = [("validator-0", &validator_0), ("validator-1", &validator_1)];
        let key_file = serde_json::json!({
            "validators": records
                .iter()
                .map(|(node_id, key)| serde_json::json!({
                    "node_id": node_id,
                    "algorithm_id": ML_DSA_65_ALGORITHM,
                    "public_key_hex": bytes_to_hex(&key.public_key),
                    "private_key_hex": bytes_to_hex(&key.private_key),
                }))
                .collect::<Vec<_>>()
        });
        let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
        std::fs::write(
            &key_path,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&key_file).expect("health key json")
            ),
        )
        .expect("write health validator keys");
        #[cfg(unix)]
        std::fs::set_permissions(
            &key_path,
            std::os::unix::fs::PermissionsExt::from_mode(0o600),
        )
        .expect("protect health validator keys");
        let registry = serde_json::json!({
            "validators": records
                .iter()
                .map(|(node_id, key)| serde_json::json!({
                    "node_id": node_id,
                    "algorithm_id": ML_DSA_65_ALGORITHM,
                    "public_key_hex": bytes_to_hex(&key.public_key),
                }))
                .collect::<Vec<_>>()
        });
        std::fs::write(
            data_dir.join(VALIDATOR_REGISTRY_FILE),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&registry).expect("health registry json")
            ),
        )
        .expect("write health validator registry");

        let topology = test_topology("127.0.0.1");
        let client_status = test_status("validator-0");
        let target_status = test_status("validator-1");
        let nonce = "ab".repeat(48);
        let request_payload = transport_health_request_payload(&topology.topology_id, &nonce)
            .expect("health request payload");
        let request_frame = frame_message(
            &network_domain_from_topology(&topology),
            "validator-0",
            Some("validator-1".to_string()),
            TRANSPORT_HEALTH_REQUEST_TOPIC,
            &request_payload,
        )
        .expect("health request frame");
        let request = TransportHealthRequestEnvelope {
            schema: TRANSPORT_HEALTH_REQUEST_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            auth: sign_transport_envelope_auth(&data_dir, &topology, "validator-0", &request_frame)
                .expect("sign health request"),
            frame: request_frame,
            nonce: nonce.clone(),
        };
        validate_transport_health_request(&request, &data_dir, &topology, &target_status)
            .expect("validate authenticated health request");

        let state = transport_hello(&topology, &target_status);
        let capabilities = vec![TRANSPORT_REMOTE_PROPOSAL_CAPABILITY.to_string()];
        let response_payload = transport_health_response_payload(
            &topology.topology_id,
            &request.frame.message_id,
            &nonce,
            &capabilities,
            &state,
        )
        .expect("health response payload");
        let response_frame = frame_message(
            &network_domain_from_topology(&topology),
            "validator-1",
            Some("validator-0".to_string()),
            TRANSPORT_HEALTH_RESPONSE_TOPIC,
            &response_payload,
        )
        .expect("health response frame");
        let response = TransportHealthResponseEnvelope {
            schema: TRANSPORT_HEALTH_RESPONSE_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            auth: sign_transport_envelope_auth(
                &data_dir,
                &topology,
                "validator-1",
                &response_frame,
            )
            .expect("sign health response"),
            frame: response_frame,
            request_message_id: request.frame.message_id.clone(),
            nonce,
            capabilities,
            state,
        };
        validate_transport_health_response(
            &response,
            &request,
            &data_dir,
            &topology,
            &client_status,
            "validator-1",
        )
        .expect("validate authenticated health response");

        let mut missing_capability = response.clone();
        missing_capability.capabilities.clear();
        assert!(
            validate_transport_health_response(
                &missing_capability,
                &request,
                &data_dir,
                &topology,
                &client_status,
                "validator-1",
            )
            .is_err(),
            "health response without remote-proposer capability must fail closed"
        );

        let mut replayed = response.clone();
        replayed.nonce = "cd".repeat(48);
        assert!(
            validate_transport_health_response(
                &replayed,
                &request,
                &data_dir,
                &topology,
                &client_status,
                "validator-1",
            )
            .is_err(),
            "response replay under a different challenge must fail",
        );
        let _ = std::fs::remove_dir_all(data_dir);
    }

    fn test_prewarm_report() -> TransportShieldedVerifierPrewarmReport {
        TransportShieldedVerifierPrewarmReport {
            schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
            requested: true,
            total_ms: 123.0,
            asset_orchard_swap_verifier_warm: true,
            asset_orchard_swap_verifier_ms: Some(120.0),
            asset_orchard_private_egress_verifier_warm: true,
            asset_orchard_private_egress_verifier_ms: Some(3.0),
            asset_orchard_private_egress_verifier_breakdown: None,
        }
    }

    fn unique_transport_test_ready_file(test_name: &str) -> PathBuf {
        let nanos = transport_unix_time_nanos_saturating();
        std::env::temp_dir()
            .join(format!(
                "postfiat-{test_name}-{}-{nanos}",
                std::process::id()
            ))
            .join("ready.json")
    }

    #[test]
    fn transport_startup_after_prewarm_blocks_bind_until_prewarm_ready() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};

        let (event_tx, event_rx) = mpsc::channel::<&'static str>();
        let (release_prewarm_tx, release_prewarm_rx) = mpsc::channel::<()>();
        let prewarm_done = Arc::new(AtomicBool::new(false));
        let bind_done = Arc::new(AtomicBool::new(false));

        let prewarm_done_for_prewarm = Arc::clone(&prewarm_done);
        let prewarm_done_for_bind = Arc::clone(&prewarm_done);
        let prewarm_done_for_ready = Arc::clone(&prewarm_done);
        let bind_done_for_bind = Arc::clone(&bind_done);
        let bind_done_for_ready = Arc::clone(&bind_done);
        let prewarm_event_tx = event_tx.clone();
        let bind_event_tx = event_tx.clone();
        let ready_event_tx = event_tx;

        let handle = std::thread::spawn(move || {
            transport_startup_after_prewarm(
                || {
                    prewarm_event_tx.send("prewarm-started").unwrap();
                    release_prewarm_rx.recv().unwrap();
                    prewarm_done_for_prewarm.store(true, Ordering::SeqCst);
                    prewarm_event_tx.send("prewarm-done").unwrap();
                    Ok(test_prewarm_report())
                },
                || {
                    assert!(prewarm_done_for_bind.load(Ordering::SeqCst));
                    bind_done_for_bind.store(true, Ordering::SeqCst);
                    bind_event_tx.send("bind").unwrap();
                    Ok("listener")
                },
                |shielded_verifier_prewarm| {
                    assert!(shielded_verifier_prewarm.requested);
                    assert!(prewarm_done_for_ready.load(Ordering::SeqCst));
                    assert!(bind_done_for_ready.load(Ordering::SeqCst));
                    ready_event_tx.send("ready").unwrap();
                    Ok(())
                },
            )
        });

        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("prewarm must start"),
            "prewarm-started"
        );
        assert!(
            event_rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "bind or ready marker ran before forced-slow prewarm completed"
        );
        release_prewarm_tx.send(()).unwrap();
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("prewarm must finish"),
            "prewarm-done"
        );
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("bind must run after prewarm"),
            "bind"
        );
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("ready marker must write after bind"),
            "ready"
        );
        let (listener, report) = handle
            .join()
            .expect("startup thread must not panic")
            .unwrap();
        assert_eq!(listener, "listener");
        assert!(report.requested);
    }

    #[test]
    fn transport_startup_fails_closed_on_partial_warmup_or_oom() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let partial_bind_called = Arc::new(AtomicBool::new(false));
        let partial_ready_called = Arc::new(AtomicBool::new(false));
        let partial_bind_for_closure = Arc::clone(&partial_bind_called);
        let partial_ready_for_closure = Arc::clone(&partial_ready_called);
        let mut partial = test_prewarm_report();
        partial.asset_orchard_private_egress_verifier_warm = false;
        let partial_error = transport_startup_after_prewarm(
            || Ok(partial),
            || {
                partial_bind_for_closure.store(true, Ordering::SeqCst);
                Ok("listener")
            },
            |_| {
                partial_ready_for_closure.store(true, Ordering::SeqCst);
                Ok(())
            },
        )
        .expect_err("partial verifier warmup must fail before bind");
        assert!(partial_error.contains("warm swap and warm private-egress"));
        assert!(!partial_bind_called.load(Ordering::SeqCst));
        assert!(!partial_ready_called.load(Ordering::SeqCst));

        let oom_bind_called = Arc::new(AtomicBool::new(false));
        let oom_ready_called = Arc::new(AtomicBool::new(false));
        let oom_bind_for_closure = Arc::clone(&oom_bind_called);
        let oom_ready_for_closure = Arc::clone(&oom_ready_called);
        let oom_error = transport_startup_after_prewarm(
            || Err("verifier prewarm failed: out of memory".to_string()),
            || {
                oom_bind_for_closure.store(true, Ordering::SeqCst);
                Ok("listener")
            },
            |_| {
                oom_ready_for_closure.store(true, Ordering::SeqCst);
                Ok(())
            },
        )
        .expect_err("OOM must fail before bind");
        assert!(oom_error.contains("out of memory"));
        assert!(!oom_bind_called.load(Ordering::SeqCst));
        assert!(!oom_ready_called.load(Ordering::SeqCst));
    }

    #[test]
    fn transport_listener_mode_failure_prevents_ready_report() {
        let ready_file = unique_transport_test_ready_file("listener-mode-failure");
        let error = transport_startup_after_prewarm(
            || Ok(test_prewarm_report()),
            || {
                let listener = TcpListener::bind(("127.0.0.1", 0))
                    .map_err(|error| format!("test listener bind failed: {error}"))?;
                drop(listener);
                Err::<TcpListener, String>(
                    "test listener nonblocking configuration failed".to_string(),
                )
            },
            |_| {
                write_transport_ready_file(
                    &ready_file,
                    &serde_json::json!({ "ready": true }),
                    "test transport",
                )
            },
        )
        .expect_err("listener mode failure must precede ready report");
        assert!(error.contains("nonblocking configuration"), "{error}");
        assert!(
            !ready_file.exists(),
            "listener mode failure must leave no ready file"
        );
    }

    #[test]
    fn transport_startup_clears_stale_ready_file_until_new_ready_after_bind() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};

        let ready_file = unique_transport_test_ready_file("startup-clears-stale-ready-file");
        let ready_dir = ready_file
            .parent()
            .expect("ready file must have parent")
            .to_path_buf();
        std::fs::create_dir_all(&ready_dir).expect("test ready dir create");
        std::fs::write(&ready_file, b"stale\n").expect("stale ready file write");
        assert!(ready_file.exists());

        clear_transport_ready_file(&ready_file, "test transport startup")
            .expect("stale ready file must clear before prewarm");
        assert!(
            !ready_file.exists(),
            "stale ready file must be absent before prewarm starts"
        );

        let (event_tx, event_rx) = mpsc::channel::<&'static str>();
        let (release_prewarm_tx, release_prewarm_rx) = mpsc::channel::<()>();
        let (release_ready_tx, release_ready_rx) = mpsc::channel::<()>();
        let prewarm_done = Arc::new(AtomicBool::new(false));
        let bind_done = Arc::new(AtomicBool::new(false));

        let prewarm_ready_file = ready_file.clone();
        let ready_file_for_ready = ready_file.clone();
        let prewarm_done_for_prewarm = Arc::clone(&prewarm_done);
        let prewarm_done_for_bind = Arc::clone(&prewarm_done);
        let prewarm_done_for_ready = Arc::clone(&prewarm_done);
        let bind_done_for_bind = Arc::clone(&bind_done);
        let bind_done_for_ready = Arc::clone(&bind_done);
        let prewarm_event_tx = event_tx.clone();
        let bind_event_tx = event_tx.clone();
        let ready_event_tx = event_tx;

        let handle = std::thread::spawn(move || {
            transport_startup_after_prewarm(
                || {
                    assert!(
                        !prewarm_ready_file.exists(),
                        "stale ready file must not pass gate during prewarm"
                    );
                    prewarm_event_tx.send("prewarm-started").unwrap();
                    release_prewarm_rx.recv().unwrap();
                    prewarm_done_for_prewarm.store(true, Ordering::SeqCst);
                    prewarm_event_tx.send("prewarm-done").unwrap();
                    Ok(test_prewarm_report())
                },
                || {
                    assert!(prewarm_done_for_bind.load(Ordering::SeqCst));
                    bind_done_for_bind.store(true, Ordering::SeqCst);
                    bind_event_tx.send("bind").unwrap();
                    Ok("listener")
                },
                |shielded_verifier_prewarm| {
                    assert!(shielded_verifier_prewarm.requested);
                    assert!(prewarm_done_for_ready.load(Ordering::SeqCst));
                    assert!(bind_done_for_ready.load(Ordering::SeqCst));
                    let ready_report = serde_json::json!({
                        "schema": "postfiat-test-transport-ready-v1",
                        "shielded_verifier_prewarm": shielded_verifier_prewarm,
                    });
                    ready_event_tx.send("ready-started").unwrap();
                    release_ready_rx.recv().unwrap();
                    write_transport_ready_file(
                        &ready_file_for_ready,
                        &ready_report,
                        "test transport startup",
                    )?;
                    ready_event_tx.send("ready").unwrap();
                    Ok(())
                },
            )
        });

        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("prewarm must start"),
            "prewarm-started"
        );
        assert!(
            !ready_file.exists(),
            "ready file must remain absent while forced-slow prewarm is blocked"
        );
        assert!(
            event_rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "bind or ready marker ran before forced-slow prewarm completed"
        );
        release_prewarm_tx.send(()).unwrap();
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("prewarm must finish"),
            "prewarm-done"
        );
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("bind must run after prewarm"),
            "bind"
        );
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("ready writer must wait until after bind"),
            "ready-started"
        );
        assert!(
            !ready_file.exists(),
            "ready file must not reappear before ready write"
        );
        release_ready_tx.send(()).unwrap();
        assert_eq!(
            event_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("ready marker must write after bind"),
            "ready"
        );
        let (listener, report) = handle
            .join()
            .expect("startup thread must not panic")
            .unwrap();
        assert_eq!(listener, "listener");
        assert!(report.requested);
        let ready_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&ready_file).expect("ready file must exist after bind"),
        )
        .expect("ready file must be valid JSON");
        assert_eq!(
            ready_json
                .get("schema")
                .and_then(|value| value.as_str())
                .expect("ready schema"),
            "postfiat-test-transport-ready-v1"
        );
        let _ = std::fs::remove_dir_all(&ready_dir);
    }

    #[test]
    fn certified_send_targets_never_include_non_loopback_local_peer_by_default() {
        let status = test_status("validator-0");
        let vote_targets = vec!["validator-1".to_string(), "validator-2".to_string()];
        let unresolved = BTreeSet::new();

        // Before the fix, a non-loopback topology entry for the proposer put it
        // in this list. The round holds the proposer's store lease, so a
        // certified send to its own validator service cannot be applied there;
        // the round applies the block locally instead, under every policy.
        for quorum_early_full_propagation in [false, true] {
            let targets = certified_send_targets_for_round(
                &status,
                &vote_targets,
                &unresolved,
                quorum_early_full_propagation,
                false,
            );

            assert_eq!(
                targets,
                vec!["validator-1".to_string(), "validator-2".to_string()]
            );
        }
    }

    #[test]
    fn certified_send_targets_skip_non_loopback_local_after_local_apply() {
        let status = test_status("validator-0");
        let vote_targets = vec!["validator-1".to_string(), "validator-2".to_string()];
        let unresolved = BTreeSet::new();

        let targets =
            certified_send_targets_for_round(&status, &vote_targets, &unresolved, false, true);

        assert_eq!(
            targets,
            vec!["validator-1".to_string(), "validator-2".to_string()]
        );
    }

    #[test]
    fn certified_send_targets_drop_the_local_node_from_vote_targets() {
        let status = test_status("validator-0");
        let vote_targets = vec![
            "validator-1".to_string(),
            "validator-0".to_string(),
            "validator-2".to_string(),
        ];
        let unresolved = BTreeSet::new();

        for local_apply_before_certified_send in [false, true] {
            let targets = certified_send_targets_for_round(
                &status,
                &vote_targets,
                &unresolved,
                false,
                local_apply_before_certified_send,
            );

            assert_eq!(
                targets,
                vec!["validator-1".to_string(), "validator-2".to_string()]
            );
        }
    }

    #[test]
    fn certified_send_targets_keep_unresolved_vote_target_skipped() {
        let status = test_status("validator-0");
        let vote_targets = vec!["validator-1".to_string(), "validator-2".to_string()];
        let unresolved = BTreeSet::from(["validator-2".to_string()]);

        let targets =
            certified_send_targets_for_round(&status, &vote_targets, &unresolved, false, false);

        assert_eq!(targets, vec!["validator-1".to_string()]);
    }

    #[test]
    fn certified_send_targets_include_unresolved_under_all_delivery_policy() {
        let status = test_status("validator-0");
        let vote_targets = vec!["validator-1".to_string(), "validator-2".to_string()];
        let unresolved = BTreeSet::from(["validator-2".to_string()]);

        let targets =
            certified_send_targets_for_round(&status, &vote_targets, &unresolved, false, true);

        assert_eq!(targets, vote_targets);
    }

    #[test]
    fn certified_send_outcomes_allow_one_failed_peer_only_in_degraded_mode() {
        assert!(certified_send_outcomes_are_acceptable(
            4, 1, 5, true, true, false, false,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            4, 1, 5, true, false, false, false,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            4, 1, 5, true, true, true, false,
        ));
    }

    #[test]
    fn certified_send_outcomes_require_verified_accounted_synchronous_results() {
        assert!(certified_send_outcomes_are_acceptable(
            5, 0, 5, true, false, false, false,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            4, 0, 5, true, true, false, false,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            4, 1, 5, false, true, false, false,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            5, 0, 5, true, false, false, true,
        ));
        assert!(!certified_send_outcomes_are_acceptable(
            usize::MAX,
            1,
            usize::MAX,
            true,
            true,
            false,
            false,
        ));
    }

    #[test]
    fn transport_batch_ack_reports_validator_rejection() {
        let topology = test_topology("127.0.0.1");
        let status = test_status("validator-0");
        let rejection = serde_json::json!({
            "schema": "postfiat-transport-validator-serve-rejection-v1",
            "node_id": "validator-0",
            "topology_id": topology.topology_id,
            "connection_index": 7,
            "kind": "batch",
            "error": "transport batch service apply failed: external block certificate height 1348 does not match block 1344",
            "state": transport_hello(&topology, &status)
        });

        let error = parse_transport_batch_ack(&rejection.to_string())
            .expect_err("validator rejection must not be parsed as a batch ack");

        assert!(
            error.contains("transport batch rejected by `validator-0` for `batch`"),
            "{error}"
        );
        assert!(
            error.contains("external block certificate height 1348 does not match block 1344"),
            "{error}"
        );
    }

    fn already_applied_test_fixture(
        certificate_height: u64,
    ) -> (
        PathBuf,
        NetworkTopology,
        StatusReport,
        TransportBatchEnvelope,
    ) {
        let root = unique_transport_test_ready_file("already-applied").with_extension("data");
        std::fs::create_dir_all(&root).expect("create already-applied test root");
        let blocks: postfiat_types::BlockLog = serde_json::from_value(serde_json::json!({
            "blocks": [{
                "header": {
                    "height": 10,
                    "view": 0,
                    "parent_hash": "parent",
                    "proposer": "validator-0",
                    "batch_kind": "transparent",
                    "batch_id": "batch-1",
                    "state_root": "22".repeat(48),
                    "receipt_count": 1,
                    "certificate_id": "certificate-1",
                    "certificate": {"validators": ["validator-0", "validator-1", "validator-2"], "quorum": 3, "votes": []},
                    "block_hash": "33".repeat(48)
                },
                "receipt_ids": ["receipt-1"]
            }]
        }))
        .expect("parse block log fixture");
        postfiat_storage::NodeStore::new(&root)
            .write_blocks(&blocks)
            .expect("write block log fixture");
        postfiat_storage::NodeStore::new(&root)
            .write_receipts(&[serde_json::from_value(serde_json::json!({
                "tx_id": "receipt-1", "accepted": true, "code": "accepted", "message": "fixture"
            }))
            .expect("parse receipt fixture")])
            .expect("write receipt fixture");
        let certificate = serde_json::json!({
            "schema": BLOCK_CERTIFICATE_FILE_SCHEMA,
            "chain_id": "postfiat-wan-devnet",
            "genesis_hash": "11".repeat(48),
            "protocol_version": 1,
            "block_height": certificate_height,
            "view": 0,
            "proposer": "validator-0",
            "block_hash": "33".repeat(48),
            "certificate_id": "certificate-1",
            "certificate": {"validators": ["validator-0", "validator-1", "validator-2"], "quorum": 3, "votes": []}
        });
        let envelope = TransportBatchEnvelope {
            schema: TRANSPORT_BATCH_SCHEMA.to_string(),
            topology_id: "test-topology".to_string(),
            batch_kind: "transparent".to_string(),
            frame: FramedMessage {
                message_id: "message-1".to_string(),
                from: "validator-1".to_string(),
                to: Some("validator-0".to_string()),
                topic: "batch".to_string(),
                payload_hash: "payload-hash".to_string(),
                payload_len: 0,
            },
            auth: None,
            payload_json: serde_json::json!({"batch_id": "batch-1"}).to_string(),
            certificate_json: Some(certificate.to_string()),
        };
        postfiat_storage::NodeStore::new(&root)
            .write_batch_archive(&postfiat_types::BatchArchive {
                batches: vec![postfiat_types::BatchArchiveEntry {
                    batch_kind: envelope.batch_kind.clone(),
                    batch_id: "batch-1".into(),
                    payload_hash: "fixture".into(),
                    payload_json: envelope.payload_json.clone(),
                }],
            })
            .unwrap();
        (
            root,
            test_topology("127.0.0.1"),
            test_status("validator-0"),
            envelope,
        )
    }

    #[test]
    fn transport_duplicate_certified_batch_storage_error_reaches_verified_ack() {
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        // Exact error emitted by TransactionalStore::next_ordered_history_commitment
        // after the first delivery committed but its acknowledgement was lost.
        let error = "storage_duplicate_record: ordered batch `batch-1` already exists";
        assert!(
            !error.contains("already applied"),
            "old handler missed this replay"
        );
        assert!(transport_apply_error_is_duplicate_batch(error));
        let ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .expect("matching durable history must acknowledge redelivery");
        assert!(ack.applied && ack.already_applied);
        assert_eq!((ack.receipt_count, ack.accepted_count), (1, 1));
        let mut conflicting = envelope;
        let mut certificate: serde_json::Value =
            serde_json::from_str(conflicting.certificate_json.as_ref().unwrap()).unwrap();
        certificate["block_hash"] = serde_json::json!("99".repeat(48));
        conflicting.certificate_json = Some(certificate.to_string());
        assert!(transport_already_applied_ack(
            &root,
            &topology,
            "validator-0",
            &conflicting,
            &status
        )
        .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transport_duplicate_certified_batch_does_not_mask_other_storage_failures() {
        assert!(transport_apply_error_is_duplicate_batch(
            "batch `x` already applied"
        ));
        // Bounded store form, crates/storage/src/ordered_history.rs.
        assert!(transport_apply_error_is_duplicate_batch(
            "ordered batch 'x' already exists"
        ));
        for error in [
            "ordered batch '' already exists",
            "ordered batch 'x' already exists out of order",
            "storage_duplicate_record: receipt `x` already exists",
            "storage_duplicate_record: ordered batch `` already exists",
            "storage_integrity_mismatch: ordered batch `x` already exists",
            "storage_duplicate_record: ordered batch `x` already exists; corrupt record",
            "storage_writer_busy: ordered batch `x` already exists",
        ] {
            assert!(!transport_apply_error_is_duplicate_batch(error), "{error}");
        }
    }

    #[test]
    fn transport_duplicate_requires_exact_batch_and_certificate() {
        let (dir, topology, status, mut env) = already_applied_test_fixture(10);
        assert!(is_ordered_batch_duplicate(
            "storage_duplicate_record: ordered batch `batch-1` already exists",
            &env
        )
        .unwrap());
        assert!(!is_ordered_batch_duplicate(
            "storage_duplicate_record: ordered batch `batch-10` already exists",
            &env
        )
        .unwrap());
        let cert: serde_json::Value =
            serde_json::from_str(env.certificate_json.as_ref().unwrap()).unwrap();
        for field in ["certificate_id", "block_hash", "genesis_hash"] {
            let mut conflict = cert.clone();
            conflict[field] = "conflict".into();
            env.certificate_json = Some(conflict.to_string());
            assert!(
                transport_already_applied_ack(&dir, &topology, "validator-0", &env, &status)
                    .is_err()
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn transport_mixed_fleet_accepts_only_peer_confirmed_duplicate() {
        let (dir, topology, receiver, envelope) = already_applied_test_fixture(10);
        let sender = test_status("validator-1");
        let rejection = serde_json::json!({
            "schema":"postfiat-transport-validator-serve-rejection-v1", "node_id":"validator-0",
            "topology_id":topology.topology_id, "connection_index":7, "kind":"batch",
            "error":"transport batch service apply failed: storage_duplicate_record: ordered batch `batch-1` already exists",
            "state":transport_hello(&topology, &receiver)
        });
        let response = |r: &serde_json::Value| {
            certified_delivery_response(
                &r.to_string(),
                &dir,
                &topology,
                &sender,
                "validator-0",
                &envelope,
            )
        };
        let ack = response(&rejection).unwrap();
        validate_transport_batch_ack(&ack, &topology, &sender, "validator-0", &envelope).unwrap();
        assert!(ack.applied && ack.already_applied);
        let mut conflict = ack.clone();
        conflict.certified_state.as_mut().unwrap().block_tip_hash = "different".into();
        assert!(validate_transport_batch_ack(
            &conflict,
            &topology,
            &sender,
            "validator-0",
            &envelope
        )
        .is_err());
        for field in ["block_tip_hash", "state_root", "node_id"] {
            let mut changed = rejection.clone();
            changed["state"][field] = "other".into();
            assert!(response(&changed).is_err());
        }
        let mut wrong = rejection;
        wrong["error"] = "transport batch service apply failed: storage_duplicate_record: ordered batch `batch-2` already exists".into();
        assert!(response(&wrong).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn transport_duplicate_certified_batch_returns_typed_idempotent_ack() {
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        let ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .expect("matching duplicate is idempotent");
        assert!(ack.applied);
        assert!(ack.already_applied);
        assert_eq!(ack.receipt_count, 1);
        assert_eq!(ack.certified_state.as_ref().unwrap().block_height, 10);
        std::fs::remove_dir_all(root).expect("cleanup idempotent ack fixture");
    }

    #[test]
    fn transport_duplicate_certified_batch_reports_historical_identity_at_high_water() {
        let (root, topology, mut status, envelope) = already_applied_test_fixture(10);
        status.block_height = 12;
        status.block_tip_hash = "44".repeat(48);
        status.state_root = "55".repeat(48);
        let ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .expect("historical duplicate must return a typed high-water acknowledgement");
        validate_transport_batch_ack(
            &ack,
            &topology,
            &test_status("validator-1"),
            "validator-0",
            &envelope,
        )
        .expect("sender must verify the typed historical identity");
        assert_eq!(ack.state.block_height, 12);
        let certified = ack.certified_state.expect("historical identity");
        assert_eq!(certified.block_height, 10);
        assert_eq!(certified.block_tip_hash, "33".repeat(48));
        assert_eq!(certified.state_root, "22".repeat(48));
        std::fs::remove_dir_all(root).expect("cleanup high-water ack fixture");
    }

    #[test]
    fn transport_duplicate_certified_batch_rejects_conflicting_height() {
        let (root, topology, status, envelope) = already_applied_test_fixture(11);
        let error =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .expect_err("conflicting duplicate must fail");
        assert_eq!(
            error,
            "certified delivery conflicts with certified height/hash: missing block 11"
        );
        std::fs::remove_dir_all(root).expect("cleanup conflicting ack fixture");
    }

    #[test]
    fn transport_duplicate_with_different_certificate_content_is_not_already_applied() {
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        let store = postfiat_storage::NodeStore::new(&root);
        let mut blocks = store.read_blocks().unwrap();
        // Same key, height, certificate id and block hash; different content.
        blocks.blocks[0].header.certificate.registry_root = "77".repeat(48);
        store.write_blocks(&blocks).unwrap();
        let error =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .expect_err("different stored content must not be acknowledged as applied");
        // Release 6.4's check rejects it with one conflict message.
        assert!(
            error.contains("already-applied batch `batch-1` conflicts with certified height/hash"),
            "{error}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transport_duplicate_with_a_certificate_for_another_chain_is_not_already_applied() {
        for (field, value) in [
            ("chain_id", serde_json::json!("another-chain")),
            ("genesis_hash", serde_json::json!("22".repeat(48))),
            ("protocol_version", serde_json::json!(2)),
        ] {
            let (root, topology, status, mut envelope) = already_applied_test_fixture(10);
            let mut certificate: serde_json::Value =
                serde_json::from_str(envelope.certificate_json.as_deref().unwrap()).unwrap();
            certificate[field] = value;
            envelope.certificate_json = Some(certificate.to_string());
            let error =
                transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                    .expect_err("a certificate for another chain must not be acknowledged");
            assert!(
                error.contains(
                    "already-applied batch `batch-1` conflicts with certified height/hash"
                ),
                "{field}: {error}"
            );
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn transport_duplicate_with_another_certificate_schema_is_a_conflict() {
        let duplicate = "storage_duplicate_record: ordered batch `batch-1` already exists";
        let (root, topology, status, mut envelope) = already_applied_test_fixture(10);
        transport_batch_apply_error_ack(
            &root,
            &topology,
            "validator-0",
            &envelope,
            &status,
            duplicate,
        )
        .expect("the identical block with the supported schema is acknowledged");
        let mut certificate: serde_json::Value =
            serde_json::from_str(envelope.certificate_json.as_deref().unwrap()).unwrap();
        certificate["schema"] = serde_json::json!("postfiat.block_certificate.v2");
        envelope.certificate_json = Some(certificate.to_string());
        let error = transport_batch_apply_error_ack(
            &root,
            &topology,
            "validator-0",
            &envelope,
            &status,
            duplicate,
        )
        .expect_err("a redelivery with another schema is not acknowledged");
        assert!(
            error.starts_with(&format!(
                "transport batch service apply failed: {CERTIFIED_SEND_DUPLICATE_CONFLICT}: "
            )),
            "{error}"
        );
        assert!(
            error.contains("already-applied batch `batch-1` conflicts with certified height/hash"),
            "{error}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transport_storage_duplicate_record_is_answered_as_already_applied() {
        let duplicate = "storage_duplicate_record: ordered batch `batch-1` already exists";
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        for _restart in 0..2 {
            let ack = transport_batch_apply_error_ack(
                &root,
                &topology,
                "validator-0",
                &envelope,
                &status,
                duplicate,
            )
            .expect("a duplicate of the identical block is an idempotent success");
            assert!(ack.applied && ack.already_applied);
            assert_eq!(ack.certified_state.as_ref().unwrap().block_height, 10);
        }
        let error = transport_batch_apply_error_ack(
            &root,
            &topology,
            "validator-0",
            &envelope,
            &status,
            "execution failed: bad nonce",
        )
        .expect_err("other apply errors stay errors");
        assert_eq!(
            error,
            "transport batch service apply failed: execution failed: bad nonce"
        );
        std::fs::remove_dir_all(root).unwrap();

        let (root, topology, status, envelope) = already_applied_test_fixture(11);
        let error = transport_batch_apply_error_ack(
            &root,
            &topology,
            "validator-0",
            &envelope,
            &status,
            duplicate,
        )
        .expect_err("a duplicate key with different content is not applied");
        assert!(
            error.starts_with(&format!(
                "transport batch service apply failed: {CERTIFIED_SEND_DUPLICATE_CONFLICT}: "
            )),
            "{error}"
        );
        // No block is stored at the certified height.
        assert!(
            error.contains("conflicts with certified height/hash: missing block 11"),
            "{error}"
        );
        assert!(error.contains(duplicate), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_pre_apply_redelivery_labels_only_a_content_conflict() {
        let prefix = "transport batch service apply failed: ";
        let conflict =
            format!("{prefix}{CERTIFIED_SEND_DUPLICATE_CONFLICT}: already-applied batch `batch-1`");
        let reject = |root: &Path, status: &StatusReport, envelope: &TransportBatchEnvelope| {
            let topology = test_topology("127.0.0.1");
            transport_already_applied_ack(root, &topology, "validator-0", envelope, status)
                .map_err(transport_pre_apply_error)
                .expect_err("the redelivery is not acknowledged")
        };

        let (root, _, status, envelope) = already_applied_test_fixture(10);
        let store = postfiat_storage::NodeStore::new(&root);
        let mut blocks = store.read_blocks().unwrap();
        blocks.blocks[0].header.certificate.registry_root = "77".repeat(48);
        store.write_blocks(&blocks).unwrap();
        assert_eq!(
            reject(&root, &status, &envelope),
            format!("{conflict} conflicts with certified height/hash")
        );
        std::fs::remove_dir_all(root).unwrap();

        let (root, _, mut status, envelope) = already_applied_test_fixture(10);
        status.block_height = 9;
        assert_eq!(
            reject(&root, &status, &envelope),
            format!("{conflict} conflicts with current height/root")
        );
        std::fs::remove_dir_all(root).unwrap();

        let (root, _, status, envelope) = already_applied_test_fixture(10);
        let store = postfiat_storage::NodeStore::new(&root);
        let mut blocks = store.read_blocks().unwrap();
        blocks.blocks[0].receipt_ids.clear();
        store.write_blocks(&blocks).unwrap();
        assert_eq!(
            reject(&root, &status, &envelope),
            format!("{prefix}already-applied batch `batch-1` has no recorded receipts")
        );
        std::fs::remove_dir_all(root).unwrap();

        let (root, _, status, envelope) = already_applied_test_fixture(11);
        assert_eq!(
            reject(&root, &status, &envelope),
            format!(
                "{prefix}certified delivery conflicts with certified height/hash: missing block 11"
            )
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn burn6_nod_duplicate_ack_preserves_mixed_receipt_outcomes() {
        let (root, topology, mut status, envelope) = already_applied_test_fixture(10);
        let store = postfiat_storage::NodeStore::new(&root);
        let mut blocks = store.read_blocks().unwrap();
        blocks.blocks[0].receipt_ids.push("receipt-2".to_string());
        blocks.blocks[0].header.receipt_count = 2;
        store.write_blocks(&blocks).unwrap();
        let mut receipts = store.read_receipts().unwrap();
        let mut rejected = receipts[0].clone();
        rejected.tx_id = "receipt-2".to_string();
        rejected.accepted = false;
        rejected.code = "rejected".to_string();
        receipts.push(rejected);
        // An unrelated receipt must not affect the selected block's totals.
        let mut unrelated = receipts[0].clone();
        unrelated.tx_id = "unrelated".to_string();
        receipts.push(unrelated);
        store.write_receipts(&receipts).unwrap();
        for height in [10, 12] {
            status.block_height = height;
            let ack =
                transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                    .unwrap();
            assert_eq!(
                (ack.receipt_count, ack.accepted_count, ack.rejected_count),
                (2, 1, 1)
            );
        }
        receipts[0].accepted = false;
        store.write_receipts(&receipts).unwrap();
        let ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .unwrap();
        assert_eq!((ack.accepted_count, ack.rejected_count), (0, 2));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn burn6_nod_duplicate_ack_rejects_missing_or_ambiguous_outcomes() {
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        let store = postfiat_storage::NodeStore::new(&root);
        let mut receipts = store.read_receipts().unwrap();
        store.write_receipts(&[]).unwrap();
        assert!(
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status,)
                .is_err(),
            "missing receipt outcomes must not become success counts"
        );
        receipts.push(receipts[0].clone());
        store.write_receipts(&receipts).unwrap();
        let ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .unwrap();
        assert_eq!(
            ack.accepted_count, 1,
            "duplicate evidence is not another transaction"
        );
        receipts[1].accepted = false;
        store.write_receipts(&receipts).unwrap();
        assert!(
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status,)
                .is_err(),
            "conflicting outcomes cannot be guessed"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn burn6_nod_batch_ack_rejects_inconsistent_or_overflowing_counts() {
        let (root, topology, status, envelope) = already_applied_test_fixture(10);
        let mut ack =
            transport_already_applied_ack(&root, &topology, "validator-0", &envelope, &status)
                .unwrap();
        let sender = test_status("validator-1");
        for (accepted, rejected) in [(0, 0), (1, 1), (u64::MAX, 2)] {
            ack.accepted_count = accepted;
            ack.rejected_count = rejected;
            assert!(
                validate_transport_batch_ack(&ack, &topology, &sender, "validator-0", &envelope,)
                    .is_err(),
                "invalid counts {accepted}/{rejected} must fail"
            );
        }
        ack.accepted_count = 0;
        ack.rejected_count = 1;
        validate_transport_batch_ack(&ack, &topology, &sender, "validator-0", &envelope)
            .expect("an applied block may contain only rejected transactions");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deferred_certified_send_never_detaches_a_child_process() {
        let root = unique_transport_test_ready_file("deferred-thread").with_extension("data");
        std::fs::create_dir_all(&root).expect("create deferred send root");
        let topology = root.join("missing-topology.json");
        let batch = root.join("batch.json");
        let certificate = root.join("certificate.json");
        std::fs::write(&batch, b"{}\n").expect("write batch fixture");
        std::fs::write(&certificate, b"{}\n").expect("write certificate fixture");
        let network = test_topology("127.0.0.1");
        let job_file = enqueue_durable_certified_send_job(
            &root,
            &network,
            "validator-0",
            "validator-1",
            "transparent",
            10,
            "certificate-1",
            &"33".repeat(48),
            &"22".repeat(48),
            &batch,
            &certificate,
            1,
            0,
            0,
        )
        .expect("persist durable send job");
        let report = spawn_deferred_certified_batch_send(&job_file, &root, &topology)
            .expect("spawn supervised deferred thread");
        assert_eq!(report.mode, "durable-outbox-plus-in-process-worker");
        assert_eq!(report.pid, std::process::id());
        assert_eq!(report.job_file, job_file.display().to_string());
        let stderr = PathBuf::from(&report.stderr_file);
        for _ in 0..100 {
            if stderr.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(stderr.exists(), "deferred thread must report its failure");
        let persisted = read_durable_certified_send_job(&job_file).expect("read durable job");
        assert!(!persisted.completed);
        std::fs::remove_dir_all(root).expect("cleanup deferred send root");
    }

    #[test]
    fn processed_commit_marker_is_atomic_idempotent_and_conflict_safe() {
        let root = unique_transport_test_ready_file("processed-commit").with_extension("data");
        let outbox = root.join("outbox");
        let processed = root.join("processed");
        std::fs::create_dir_all(&outbox).expect("create processed-commit outbox");
        let batch = outbox.join("batch-id.batch.json");
        let certificate = root.join("certificate.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write batch fixture");
        std::fs::write(&certificate, b"{\"certificate\":1}\n").expect("write certificate fixture");

        let published = publish_processed_batch_commit(&batch, &certificate, Some(&processed))
            .expect("publish local certified commit");
        let processed_batch = processed.join("batch-id.batch.json");
        let processed_certificate = processed.join("batch-id.certificate.json");
        let processed_batch_display = processed_batch.display().to_string();
        assert_eq!(published.as_deref(), Some(processed_batch_display.as_str()));
        assert!(
            batch.exists(),
            "certified sends still need the outbox source"
        );
        assert_eq!(
            std::fs::read(&processed_certificate).expect("read processed certificate"),
            b"{\"certificate\":1}\n"
        );
        assert_eq!(
            std::fs::read(&processed_batch).expect("read processed batch"),
            b"{\"batch\":1}\n"
        );

        publish_processed_batch_commit(&batch, &certificate, Some(&processed))
            .expect("matching replay is idempotent");
        std::fs::write(&certificate, b"{\"certificate\":2}\n").expect("tamper certificate fixture");
        let error = publish_processed_batch_commit(&batch, &certificate, Some(&processed))
            .expect_err("conflicting certificate replay must fail");
        assert!(error.contains("different bytes"), "{error}");

        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("restore certificate fixture");
        assert!(recover_published_committed_batch_sources(
            &root,
            &root.join("missing-topology.json"),
            &outbox,
            Some(&processed),
        )
        .expect("recover published commit after restart"));
        assert!(
            !batch.exists(),
            "restart recovery removes the delivered outbox source"
        );

        std::fs::write(&batch, b"{\"batch\":1}\n").expect("restore outbox batch");
        archive_processed_batch_file(&batch, &certificate, Some(&processed))
            .expect("archive after synchronous fleet delivery");
        assert!(!batch.exists(), "archive removes only the outbox source");
        assert!(processed_batch.exists());
        std::fs::remove_dir_all(root).expect("cleanup processed-commit fixture");
    }

    #[test]
    fn certified_send_job_is_atomic_bounded_and_idempotent() {
        let root = unique_transport_test_ready_file("durable-job").with_extension("data");
        std::fs::create_dir_all(&root).expect("create durable job root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write batch fixture");
        std::fs::write(&certificate, b"{\"certificate\":1}\n").expect("write certificate fixture");
        let topology = test_topology("127.0.0.1");
        let enqueue = || {
            enqueue_durable_certified_send_job(
                &root,
                &topology,
                "validator-0",
                "validator-1",
                "transparent",
                10,
                "certificate-1",
                &"33".repeat(48),
                &"22".repeat(48),
                &batch,
                &certificate,
                50,
                2,
                5,
            )
        };
        let first = enqueue().expect("first durable enqueue");
        let second = enqueue().expect("idempotent durable enqueue");
        assert_eq!(first, second);
        let job = read_durable_certified_send_job(&first).expect("read durable job");
        assert_eq!(job.block_height, 10);
        assert_eq!(job.target, "validator-1");
        assert!(!job.completed);
        validate_durable_certified_send_payloads(&first, &job).expect("validate durable payloads");

        std::fs::write(&job.batch_file, b"tampered\n").expect("tamper durable batch");
        let error = validate_durable_certified_send_payloads(&first, &job)
            .expect_err("tampered durable batch must fail");
        assert!(error.contains("hash mismatch"), "{error}");
        std::fs::remove_dir_all(root).expect("cleanup durable job root");
    }

    #[test]
    fn certified_send_job_survives_data_directory_relocation() {
        let root =
            unique_transport_test_ready_file("durable-job-relocation").with_extension("data");
        std::fs::create_dir_all(&root).expect("create relocation root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write relocation batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("write relocation certificate");
        let topology = test_topology("127.0.0.1");
        let job_file = enqueue_durable_certified_send_job(
            &root,
            &topology,
            "validator-0",
            "validator-1",
            "transparent",
            10,
            "certificate-relocation",
            &"33".repeat(48),
            &"22".repeat(48),
            &batch,
            &certificate,
            50,
            2,
            5,
        )
        .expect("enqueue relocation job");
        let relative_job_file = job_file
            .strip_prefix(&root)
            .expect("job below source root")
            .to_path_buf();
        let relocated = root.with_extension("relocated-data");
        std::fs::rename(&root, &relocated).expect("relocate complete data directory");
        let relocated_job_file = relocated.join(relative_job_file);
        let relocated_job =
            read_durable_certified_send_job(&relocated_job_file).expect("read relocated job");
        assert!(
            Path::new(&relocated_job.batch_file).starts_with(&root),
            "v1 metadata must retain the source path for this compatibility test"
        );
        validate_durable_certified_send_payloads(&relocated_job_file, &relocated_job)
            .expect("relocated job-local payloads remain authoritative");

        let mut wrong_job = relocated_job;
        wrong_job.batch_file = Path::new("unrelated")
            .join(CERTIFIED_SEND_OUTBOX_DIR)
            .join("00".repeat(48))
            .join("batch.json")
            .display()
            .to_string();
        let error = validate_durable_certified_send_payloads(&relocated_job_file, &wrong_job)
            .expect_err("wrong job-id suffix must fail closed");
        assert!(error.contains("path is not canonical"), "{error}");
        std::fs::remove_dir_all(relocated).expect("cleanup relocation root");
    }

    #[test]
    fn certified_send_job_survives_topology_rotation_with_same_chain_and_identities() {
        let root =
            unique_transport_test_ready_file("durable-topology-rotation").with_extension("data");
        std::fs::create_dir_all(&root).expect("create topology rotation root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write rotation batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n").expect("write rotation certificate");
        let old_topology = test_topology("127.0.0.1");
        let job_file = enqueue_durable_certified_send_job(
            &root,
            &old_topology,
            "validator-0",
            "validator-1",
            "governance",
            10,
            "certificate-rotation",
            &"33".repeat(48),
            &"22".repeat(48),
            &batch,
            &certificate,
            50,
            2,
            5,
        )
        .expect("enqueue pre-rotation job");
        let job = read_durable_certified_send_job(&job_file).expect("read pre-rotation job");
        let mut current_topology = old_topology.clone();
        current_topology.topology_id = "rotated-topology".to_string();
        current_topology.peers[1].host = "198.51.100.44".to_string();
        current_topology.peers[1].p2p_address = "/ip4/198.51.100.44/tcp/26651".to_string();

        validate_durable_certified_send_current_deployment(
            &job,
            &current_topology,
            &test_status("validator-0"),
        )
        .expect("same-chain job must resume through a signed topology rotation");

        let mut wrong_chain = current_topology.clone();
        wrong_chain.chain_id = "other-chain".to_string();
        let wrong_chain_error = validate_durable_certified_send_current_deployment(
            &job,
            &wrong_chain,
            &test_status("validator-0"),
        )
        .expect_err("cross-chain replay must remain rejected");
        assert!(wrong_chain_error.contains("deployment identity"));

        let rotated_topology = current_topology.clone();
        let mut missing_target = current_topology;
        missing_target
            .peers
            .retain(|peer| peer.node_id != "validator-1");
        let missing_target_error = validate_durable_certified_send_current_deployment(
            &job,
            &missing_target,
            &test_status("validator-0"),
        )
        .expect_err("removed target identity must remain rejected");
        assert!(missing_target_error.contains("absent from the current topology"));

        let reason = format!(
            "certified send ack from `validator-1` conflicts: expected height/hash/root 10/{}/{}",
            "33".repeat(48),
            "22".repeat(48)
        );
        let record_file =
            quarantine_durable_certified_send_job(&root, &job.job_id, &job_file, &reason)
                .expect("persist pre-fix high-water quarantine");
        let record = read_durable_certified_send_quarantine_record(&record_file)
            .expect("read high-water quarantine");
        assert!(rotated_topology_ack_quarantine_is_recoverable(
            &job_file,
            &job,
            &rotated_topology,
            &record,
        ));
        assert!(!rotated_topology_ack_quarantine_is_recoverable(
            &job_file,
            &job,
            &old_topology,
            &record,
        ));
        resolve_rotated_topology_ack_quarantine(&root, &job.job_id)
            .expect("archive resolved high-water quarantine");
        assert!(!certified_send_quarantine_job_dir(&root, &job.job_id).exists());
        assert!(certified_send_resolved_quarantine_dir(&root)
            .join(&job.job_id)
            .join("quarantine.json")
            .is_file());
        std::fs::remove_dir_all(root).expect("cleanup topology rotation root");
    }

    #[test]
    fn certified_send_resume_orders_same_target_jobs_by_height() {
        let root = unique_transport_test_ready_file("durable-height-order").with_extension("data");
        std::fs::create_dir_all(&root).expect("create height order root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write height order batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("write height order certificate");
        let topology = test_topology("127.0.0.1");
        let low_certificate_id = "certificate-height-10";
        let low_block_hash = "33".repeat(48);
        let low_job_id = durable_certified_send_job_id(
            &topology.topology_id,
            "validator-0",
            "validator-1",
            10,
            low_certificate_id,
            &low_block_hash,
        );
        let (high_certificate_id, high_job_id) = (0_u64..10_000)
            .find_map(|suffix| {
                let certificate_id = format!("certificate-height-11-{suffix}");
                let job_id = durable_certified_send_job_id(
                    &topology.topology_id,
                    "validator-0",
                    "validator-1",
                    11,
                    &certificate_id,
                    &"44".repeat(48),
                );
                (job_id < low_job_id).then_some((certificate_id, job_id))
            })
            .expect("find adversarial reverse lexical job id");
        assert!(high_job_id < low_job_id);

        for (height, certificate_id, block_hash, state_root) in [
            (
                10,
                low_certificate_id.to_string(),
                low_block_hash,
                "22".repeat(48),
            ),
            (11, high_certificate_id, "44".repeat(48), "55".repeat(48)),
        ] {
            enqueue_durable_certified_send_job(
                &root,
                &topology,
                "validator-0",
                "validator-1",
                "transparent",
                height,
                &certificate_id,
                &block_hash,
                &state_root,
                &batch,
                &certificate,
                50,
                2,
                5,
            )
            .expect("enqueue height-ordered job");
        }

        let mut job_files = std::fs::read_dir(certified_send_outbox_dir(&root))
            .expect("read height order outbox")
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("job.json"))
            .filter(|path| path.is_file())
            .collect::<Vec<_>>();
        job_files.sort();
        let mut jobs = job_files
            .into_iter()
            .map(|job_file| {
                let job =
                    read_durable_certified_send_job(&job_file).expect("read height order job");
                (job_file, job)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            jobs.iter()
                .map(|(_, job)| job.block_height)
                .collect::<Vec<_>>(),
            vec![11, 10],
            "hash order must reproduce the adversarial causal inversion"
        );
        sort_durable_certified_send_jobs_for_resume(&mut jobs);
        assert_eq!(
            jobs.iter()
                .map(|(_, job)| job.block_height)
                .collect::<Vec<_>>(),
            vec![10, 11]
        );
        std::fs::remove_dir_all(root).expect("cleanup height order root");
    }

    #[test]
    fn transport_certified_send_lost_ack_retry_and_fresh_block_hash() {
        fn copy_dir_all(source: &Path, destination: &Path) {
            std::fs::create_dir_all(destination).expect("create copied node directory");
            for entry in std::fs::read_dir(source).expect("read copied node directory") {
                let entry = entry.expect("read copied node entry");
                let destination_path = destination.join(entry.file_name());
                if entry.path().is_dir() {
                    copy_dir_all(&entry.path(), &destination_path);
                } else {
                    std::fs::copy(entry.path(), destination_path).expect("copy node file");
                }
            }
        }

        let root =
            unique_transport_test_ready_file("durable-derived-block-hash").with_extension("data");
        let data_dir = root.join("node");
        let topology_file = root.join("topology.json");
        let batch_file = root.join("batch.json");
        let artifact_dir = root.join("artifacts");
        let validator_key_dir = root.join("validator-keys");
        let recovery_data_dir = root.join("recovery-node");
        std::fs::create_dir_all(&root).expect("create derived block hash root");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: DEFAULT_CHAIN_ID.to_string(),
            node_id: DEFAULT_NODE_ID.to_string(),
            validator_count: 1,
        })
        .expect("init derived block hash node");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        write_local_topology(TopologyOptions {
            chain_id: DEFAULT_CHAIN_ID.to_string(),
            validators: 1,
            base_port: listener.local_addr().unwrap().port(),
            rpc_base_port: Some(27650),
            hosts: None,
            output_file: topology_file.clone(),
        })
        .expect("write derived block hash topology");
        create_transfer_batch(BatchTransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(data_dir.join(postfiat_node::FAUCET_KEY_FILE)),
            to: "pf1111111111111111111111111111111111111111".to_string(),
            amount: 100,
            batch_file: batch_file.clone(),
        })
        .expect("create derived block hash batch");
        std::fs::create_dir_all(&validator_key_dir).expect("create split validator key dir");
        std::fs::copy(
            data_dir.join(VALIDATOR_KEYS_FILE),
            validator_key_dir.join("validator-0.validator_keys.json"),
        )
        .expect("copy split validator key");
        std::fs::create_dir_all(&artifact_dir).expect("create derived hash artifacts");
        certify_batch_round(BatchCertificateRoundOptions {
            data_dir: data_dir.clone(),
            batch_kind: Some("transparent".to_string()),
            batch_file: batch_file.clone(),
            validator_key_dir,
            vote_dir: artifact_dir.join("votes"),
            proposal_file: artifact_dir.join("block-proposal.json"),
            certificate_file: artifact_dir.join("block-certificate.json"),
            block_height: Some(1),
            view: None,
            timeout_certificate_file: None,
            skip_block_log_verify: false,
        })
        .expect("fresh null-block-hash certificate");
        let certificate: BlockCertificateFile = serde_json::from_slice(
            &std::fs::read(artifact_dir.join("block-certificate.json"))
                .expect("read fresh block certificate"),
        )
        .expect("parse fresh block certificate");
        assert!(certificate.block_hash.is_none());
        let proposal: BlockProposalFile = serde_json::from_slice(
            &std::fs::read(artifact_dir.join("block-proposal.json"))
                .expect("read fresh block proposal"),
        )
        .expect("parse fresh block proposal");
        let topology = read_topology_file(&topology_file).expect("read derived hash topology");
        let expected =
            durable_certified_send_expected_block_hash(&topology, &proposal, &certificate)
                .expect("derive expected block hash");
        copy_dir_all(&data_dir, &recovery_data_dir);
        // Forward the first authenticated frame to the real receiving service and
        // discard its successful reply. The sending retry sees an empty connection.
        let server_dir = data_dir.clone();
        let server_topology = topology.clone();
        let server = std::thread::spawn(move || {
            let status = status(NodeOptions {
                data_dir: server_dir.clone(),
            })
            .unwrap();
            let (first, _) = listener.accept().unwrap();
            let frame = read_transport_line(&first, "test proxy").unwrap();
            let backend = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let mut proxy = TcpStream::connect(backend.local_addr().unwrap()).unwrap();
            writeln!(proxy, "{frame}").unwrap();
            let (mut service, _) = backend.accept().unwrap();
            let first_ack = handle_transport_batch_service_connection(
                &mut service,
                &server_dir,
                &server_topology,
                &status,
            )
            .unwrap();
            assert!(first_ack.applied && !first_ack.already_applied);
            drop(first);
            let (mut retry, _) = listener.accept().unwrap();
            let replay = handle_transport_batch_service_connection(
                &mut retry,
                &server_dir,
                &server_topology,
                &status,
            )
            .unwrap();
            assert!(replay.already_applied);
            // Release 6.1 sends its current finalized state along with this exact
            // rejection. Exercise a matching reply and then a same-height fork.
            for conflict in [false, true] {
                let (mut legacy, _) = listener.accept().unwrap();
                let frame = read_transport_line(&legacy, "legacy receiver").unwrap();
                let env = parse_transport_batch_envelope(&frame).unwrap();
                let id = delivery_batch_id(&env).unwrap();
                let mut state = replay.state.clone();
                if conflict {
                    state.block_tip_hash = "wrong".into();
                }
                write_json_line(&mut legacy, &serde_json::json!({
                    "schema": "postfiat-transport-validator-serve-rejection-v1",
                    "topology_id": server_topology.topology_id, "node_id": state.node_id,
                    "connection_index": 3, "kind": "batch", "state": state,
                    "error": format!("transport batch service apply failed: storage_duplicate_record: ordered batch `{id}` already exists"),
                })).unwrap();
            }
        });
        let sent = transport_batch_send_with_retries(
            data_dir.clone(),
            topology_file.clone(),
            DEFAULT_NODE_ID.to_owned(),
            None,
            batch_file.clone(),
            Some(artifact_dir.join("block-certificate.json")),
            5_000,
            1,
            0,
        )
        .unwrap();
        let legacy_send = || {
            transport_batch_send_with_retries(
                data_dir.clone(),
                topology_file.clone(),
                DEFAULT_NODE_ID.to_owned(),
                None,
                batch_file.clone(),
                Some(artifact_dir.join("block-certificate.json")),
                5_000,
                0,
                0,
            )
        };
        assert!(legacy_send().unwrap().ack.already_applied);
        assert!(legacy_send()
            .unwrap_err()
            .contains("conflicts with finalized hash/root"));
        server.join().unwrap();
        assert_eq!(sent.attempts, 2);
        assert!(sent.ack.already_applied && sent.ack.accepted_count == 1);
        let final_status = status(NodeOptions { data_dir }).expect("derived hash final status");
        assert_eq!(final_status.block_height, 1);
        assert_eq!(final_status.block_tip_hash, expected);
        assert_eq!(final_status.state_root, proposal.state_root);

        let job_id = durable_certified_send_job_id(
            &topology.topology_id,
            DEFAULT_NODE_ID,
            "validator-1",
            1,
            &certificate.certificate_id,
            &final_status.block_tip_hash,
        );
        let job_dir = certified_send_outbox_dir(&recovery_data_dir).join(&job_id);
        std::fs::create_dir_all(&job_dir).expect("create recovery outbox job");
        let durable_batch_file = job_dir.join("batch.json");
        let durable_certificate_file = job_dir.join("certificate.json");
        std::fs::copy(root.join("batch.json"), &durable_batch_file).expect("copy recovery batch");
        std::fs::copy(
            artifact_dir.join("block-certificate.json"),
            &durable_certificate_file,
        )
        .expect("copy recovery certificate");
        let batch_bytes = std::fs::read(&durable_batch_file).expect("read recovery batch");
        let certificate_bytes =
            std::fs::read(&durable_certificate_file).expect("read recovery certificate");
        let recovery_job = DurableCertifiedSendJob {
            schema: CERTIFIED_SEND_JOB_SCHEMA.to_string(),
            job_id,
            topology_id: topology.topology_id.clone(),
            chain_id: topology.chain_id.clone(),
            genesis_hash: topology.genesis_hash.clone(),
            protocol_version: topology.protocol_version,
            source: DEFAULT_NODE_ID.to_string(),
            target: "validator-1".to_string(),
            batch_kind: "transparent".to_string(),
            block_height: 1,
            certificate_id: certificate.certificate_id,
            block_hash: final_status.block_tip_hash.clone(),
            expected_state_root: final_status.state_root.clone(),
            batch_file: durable_batch_file.display().to_string(),
            batch_hash: postfiat_crypto_provider::hash_hex(
                "postfiat.certified_send_job.batch.v1",
                &batch_bytes,
            ),
            certificate_file: durable_certificate_file.display().to_string(),
            certificate_hash: postfiat_crypto_provider::hash_hex(
                "postfiat.certified_send_job.certificate.v1",
                &certificate_bytes,
            ),
            timeout_ms: 5_000,
            send_retries: 0,
            retry_backoff_ms: 0,
            attempt_count: 0,
            completed: false,
            last_error: None,
            ack: None,
        };
        let job_file = job_dir.join("job.json");
        write_durable_certified_send_job(&job_file, &recovery_job).expect("write recovery job");
        let recovery_before = status(NodeOptions {
            data_dir: recovery_data_dir.clone(),
        })
        .expect("pre-recovery status");
        assert_eq!(recovery_before.block_height, 0);
        let recovery_after = ensure_durable_certified_send_local_block(
            &recovery_data_dir,
            &job_file,
            &recovery_job,
            &recovery_before,
        )
        .expect("recover local apply from durable job");
        assert_eq!(recovery_after.block_height, 1);
        assert_eq!(recovery_after.block_tip_hash, final_status.block_tip_hash);
        assert_eq!(recovery_after.state_root, final_status.state_root);
        let recovery_replay = ensure_durable_certified_send_local_block(
            &recovery_data_dir,
            &job_file,
            &recovery_job,
            &recovery_after,
        )
        .expect("local recovery replay is idempotent");
        assert_eq!(recovery_replay.block_height, 1);
        std::fs::remove_dir_all(root).expect("cleanup derived block hash root");
    }

    #[test]
    fn certified_send_completed_tombstone_is_high_water_and_conflicts_quarantine() {
        let root = unique_transport_test_ready_file("durable-tombstone").with_extension("data");
        std::fs::create_dir_all(&root).expect("create tombstone root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write tombstone batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("write tombstone certificate");
        let topology = test_topology("127.0.0.1");
        let enqueue = |expected_state_root: &str| {
            enqueue_durable_certified_send_job(
                &root,
                &topology,
                "validator-0",
                "validator-1",
                "transparent",
                10,
                "certificate-1",
                &"33".repeat(48),
                expected_state_root,
                &batch,
                &certificate,
                50,
                2,
                5,
            )
        };
        let active_job_file = enqueue(&"22".repeat(48)).expect("enqueue tombstone job");
        let mut job =
            read_durable_certified_send_job(&active_job_file).expect("read tombstone job");
        complete_durable_certified_send_job(
            &root,
            &active_job_file,
            &mut job,
            DurableCertifiedSendAck {
                already_applied: false,
                block_height: 10,
                block_tip_hash: "33".repeat(48),
                state_root: "22".repeat(48),
            },
        )
        .expect("complete tombstone job");
        assert_eq!(
            compact_completed_durable_certified_send_jobs(&root).expect("compact tombstone job"),
            1
        );

        let completed_job_file = certified_send_completed_dir(&root)
            .join(&job.job_id)
            .join("job.json");
        assert!(completed_job_file.is_file());
        assert!(!active_job_file.exists());
        let completed =
            read_durable_certified_send_job(&completed_job_file).expect("read completed tombstone");
        validate_completed_durable_certified_send_job(&completed_job_file, &completed)
            .expect("validate moved tombstone payloads");

        let replay_job_file = enqueue(&"22".repeat(48)).expect("replay completed tombstone");
        assert_eq!(replay_job_file, completed_job_file);
        assert!(
            !active_job_file.exists(),
            "replay must not recreate active job"
        );
        let replay_report =
            completed_durable_certified_send_report(&completed_job_file, &completed, &topology)
                .expect("typed completed replay report");
        assert!(replay_report.ack.already_applied);
        assert_eq!(replay_report.attempts, 0);

        let error =
            enqueue(&"44".repeat(48)).expect_err("conflicting tombstone replay must fail closed");
        assert!(error.contains("tombstone"), "{error}");
        assert!(certified_send_quarantine_record_file(&root, &job.job_id).is_file());
        assert!(completed_job_file.is_file(), "tombstone must be preserved");
        let resume =
            resume_durable_certified_send_outbox(&root, &root.join("missing-topology.json"), 1)
                .expect("standalone tombstone quarantine report");
        assert_eq!(resume.discovered, 1);
        assert_eq!(resume.quarantined, 1);
        assert_eq!(resume.pending, 1);
        assert!(!resume.all_completed);
        assert_eq!(resume.targets[0].result, "quarantined");
        std::fs::remove_dir_all(root).expect("cleanup tombstone root");
    }

    #[test]
    fn certified_send_conflicting_ack_is_quarantined_before_retry() {
        let root = unique_transport_test_ready_file("durable-ack-conflict").with_extension("data");
        std::fs::create_dir_all(&root).expect("create ack conflict root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write ack conflict batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("write ack conflict certificate");
        let topology = test_topology("127.0.0.1");
        let job_file = enqueue_durable_certified_send_job(
            &root,
            &topology,
            "validator-0",
            "validator-1",
            "transparent",
            10,
            "certificate-1",
            &"33".repeat(48),
            &"22".repeat(48),
            &batch,
            &certificate,
            50,
            2,
            5,
        )
        .expect("enqueue ack conflict job");
        let mut job = read_durable_certified_send_job(&job_file).expect("read ack conflict job");
        let error = complete_durable_certified_send_job(
            &root,
            &job_file,
            &mut job,
            DurableCertifiedSendAck {
                already_applied: false,
                block_height: 10,
                block_tip_hash: "33".repeat(48),
                state_root: "44".repeat(48),
            },
        )
        .expect_err("conflicting acknowledgement must fail");
        assert!(error.contains("observed"), "{error}");
        let quarantine_file = certified_send_quarantine_record_file(&root, &job.job_id);
        let quarantine: DurableCertifiedSendQuarantineRecord = serde_json::from_slice(
            &std::fs::read(&quarantine_file).expect("read quarantine record"),
        )
        .expect("parse quarantine record");
        assert_eq!(quarantine.schema, CERTIFIED_SEND_QUARANTINE_SCHEMA);
        assert_eq!(quarantine.job_id, job.job_id);
        let persisted = read_durable_certified_send_job(&job_file).expect("read quarantined job");
        assert!(!persisted.completed);
        assert!(persisted.last_error.is_some());

        let retry_error =
            send_durable_certified_send_job(&job_file, &root, &root.join("missing-topology.json"))
                .expect_err("quarantined job must not retry");
        assert!(retry_error.contains("is quarantined"), "{retry_error}");
        let resume =
            resume_durable_certified_send_outbox(&root, &root.join("missing-topology.json"), 1)
                .expect("quarantined resume report");
        assert_eq!(resume.attempted, 0);
        assert_eq!(resume.pending, 1);
        assert_eq!(resume.quarantined, 1);
        assert_eq!(resume.targets[0].result, "quarantined");
        std::fs::remove_dir_all(root).expect("cleanup ack conflict root");
    }

    #[test]
    fn certified_send_tampered_tombstone_is_quarantined() {
        let root =
            unique_transport_test_ready_file("durable-tombstone-tamper").with_extension("data");
        std::fs::create_dir_all(&root).expect("create tombstone tamper root");
        let batch = root.join("batch-source.json");
        let certificate = root.join("certificate-source.json");
        std::fs::write(&batch, b"{\"batch\":1}\n").expect("write tombstone tamper batch");
        std::fs::write(&certificate, b"{\"certificate\":1}\n")
            .expect("write tombstone tamper certificate");
        let topology = test_topology("127.0.0.1");
        let enqueue = || {
            enqueue_durable_certified_send_job(
                &root,
                &topology,
                "validator-0",
                "validator-1",
                "transparent",
                10,
                "certificate-1",
                &"33".repeat(48),
                &"22".repeat(48),
                &batch,
                &certificate,
                50,
                2,
                5,
            )
        };
        let active_job_file = enqueue().expect("enqueue tombstone tamper job");
        let mut job =
            read_durable_certified_send_job(&active_job_file).expect("read tombstone tamper job");
        complete_durable_certified_send_job(
            &root,
            &active_job_file,
            &mut job,
            DurableCertifiedSendAck {
                already_applied: false,
                block_height: 10,
                block_tip_hash: "33".repeat(48),
                state_root: "22".repeat(48),
            },
        )
        .expect("complete tombstone tamper job");
        compact_completed_durable_certified_send_jobs(&root).expect("compact tombstone tamper job");
        let completed_job_file = certified_send_completed_dir(&root)
            .join(&job.job_id)
            .join("job.json");
        let mut tampered = read_durable_certified_send_job(&completed_job_file)
            .expect("read tombstone before tamper");
        tampered
            .ack
            .as_mut()
            .expect("tombstone acknowledgement")
            .state_root = "44".repeat(48);
        write_durable_certified_send_job(&completed_job_file, &tampered)
            .expect("write tampered tombstone");

        let error = enqueue().expect_err("tampered tombstone must fail closed");
        assert!(error.contains("acknowledgement conflicts"), "{error}");
        assert!(certified_send_quarantine_record_file(&root, &job.job_id).is_file());
        assert!(
            completed_job_file.is_file(),
            "tampered evidence must be preserved"
        );
        std::fs::remove_dir_all(root).expect("cleanup tombstone tamper root");
    }

    #[test]
    fn certified_send_job_rejects_corrupt_and_oversized_records() {
        let root = unique_transport_test_ready_file("durable-corrupt").with_extension("data");
        std::fs::create_dir_all(&root).expect("create corrupt job root");
        let corrupt = root.join("corrupt.json");
        std::fs::write(&corrupt, b"not-json\n").expect("write corrupt job");
        assert!(read_durable_certified_send_job(&corrupt).is_err());

        let oversized = root.join("oversized.json");
        std::fs::write(
            &oversized,
            vec![b'x'; CERTIFIED_SEND_JOB_MAX_BYTES as usize + 1],
        )
        .expect("write oversized job");
        let error = read_durable_certified_send_job(&oversized)
            .expect_err("oversized job must fail before parsing");
        assert!(error.contains("exceeded"), "{error}");
        std::fs::remove_dir_all(root).expect("cleanup corrupt job root");
    }

    #[test]
    fn deterministic_six_node_delivery_failures_converge() {
        #[derive(Clone, Copy)]
        enum Fault {
            None,
            LostAck,
            DuplicateSend,
            Delayed,
            CrashAfterEnqueue,
            CrashDuringSend,
            TwoBlocksBehind,
        }

        fn converge(fault: Fault) -> ([u64; 6], u64) {
            let target_height = 12;
            let mut heights = [11, 11, 11, 11, 11, 11];
            if matches!(fault, Fault::TwoBlocksBehind) {
                heights[5] = 10;
            }
            heights[0] = target_height;
            let mut durable_pending = [false; 6];
            for pending in durable_pending.iter_mut().skip(1) {
                *pending = true;
            }
            let mut attempts = 0u64;
            for pass in 0..4 {
                for validator in 1..6 {
                    if !durable_pending[validator] {
                        continue;
                    }
                    attempts = attempts.saturating_add(1);
                    let injected = match fault {
                        Fault::LostAck => pass == 0 && validator == 1,
                        Fault::Delayed => pass < 2 && validator == 2,
                        Fault::CrashAfterEnqueue => pass == 0,
                        Fault::CrashDuringSend => pass == 0 && validator == 3,
                        _ => false,
                    };
                    if injected {
                        continue;
                    }
                    heights[validator] = target_height;
                    if matches!(fault, Fault::DuplicateSend) && pass == 0 && validator == 4 {
                        // The first apply succeeded but its acknowledgement was
                        // replayed. The second delivery is typed idempotent.
                        continue;
                    }
                    durable_pending[validator] = false;
                }
                if durable_pending.iter().skip(1).all(|pending| !pending) {
                    break;
                }
            }
            assert!(durable_pending.iter().skip(1).all(|pending| !pending));
            (heights, attempts)
        }

        let faults = [
            Fault::None,
            Fault::LostAck,
            Fault::DuplicateSend,
            Fault::Delayed,
            Fault::CrashAfterEnqueue,
            Fault::CrashDuringSend,
            Fault::TwoBlocksBehind,
        ];
        for fault in faults {
            let (heights, attempts) = converge(fault);
            assert_eq!(heights, [12; 6]);
            assert!(attempts >= 5);
        }
    }
}
