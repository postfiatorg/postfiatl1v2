use super::*;

pub(super) fn bridge_witness_chain_domain_error(
    action: &BridgeTransferAction,
    genesis: &Genesis,
) -> Option<(&'static str, String)> {
    let attestation = action.witness_attestation.as_ref()?;
    let expected_genesis_hash = genesis_hash(genesis);
    if attestation.chain_id != genesis.chain_id
        || attestation.genesis_hash != expected_genesis_hash
        || attestation.protocol_version != genesis.protocol_version
    {
        return Some((
            "bad_witness_chain_domain",
            format!(
                "bridge witness attestation domain {}:{}:{} does not match chain {}:{}:{}",
                attestation.chain_id,
                attestation.genesis_hash,
                attestation.protocol_version,
                genesis.chain_id,
                expected_genesis_hash,
                genesis.protocol_version
            ),
        ));
    }
    None
}

pub(super) fn create_dev_key_file() -> io::Result<DevKeyFile> {
    let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;
    let public_key_hex = bytes_to_hex(&key_pair.public_key);
    Ok(DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: address_from_public_key(&key_pair.public_key),
        public_key_hex,
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    })
}

pub(super) fn derive_wallet_dev_key_file(backup: &WalletBackupFile) -> io::Result<DevKeyFile> {
    validate_wallet_backup_file(backup)?;
    let key_pair = postfiat_rpc_sdk::derive_wallet_key_pair(backup).map_err(invalid_data)?;
    let public_key_hex = bytes_to_hex(&key_pair.public_key);
    let key_file = DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: address_from_public_key(&key_pair.public_key),
        public_key_hex,
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    };
    validate_dev_key_file(&key_file)?;
    Ok(key_file)
}

pub(super) fn wallet_master_seed_bytes(seed_hex: &str) -> io::Result<[u8; 32]> {
    let bytes = hex_to_bytes(seed_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wallet master seed hex is invalid: {error}"),
        )
    })?;
    let seed: [u8; 32] = bytes.try_into().map_err(|bytes: Vec<u8>| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "wallet master seed hex must decode to 32 bytes, got {}",
                bytes.len()
            ),
        )
    })?;
    Ok(seed)
}

pub(super) fn wallet_test_vector_signature_seed_bytes(seed_hex: &str) -> io::Result<[u8; 32]> {
    let bytes = hex_to_bytes(seed_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wallet test-vector signature seed hex is invalid: {error}"),
        )
    })?;
    let seed: [u8; 32] = bytes.try_into().map_err(|bytes: Vec<u8>| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "wallet test-vector signature seed hex must decode to 32 bytes, got {}",
                bytes.len()
            ),
        )
    })?;
    Ok(seed)
}

pub(super) fn fixed_32_byte_hex(label: &str, value: &str) -> io::Result<[u8; 32]> {
    let bytes = hex_to_bytes(value).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} hex is invalid: {error}"),
        )
    })?;
    bytes.try_into().map_err(|bytes: Vec<u8>| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} hex must decode to 32 bytes, got {}", bytes.len()),
        )
    })
}

pub(super) fn mutate_first_hex_nibble(value: &str) -> String {
    let mut mutated = value.to_string();
    if let Some(first) = mutated.get(0..1) {
        let replacement = if first == "0" { "1" } else { "0" };
        mutated.replace_range(0..1, replacement);
    }
    mutated
}

pub(super) fn create_validator_key_record(node_id: String) -> io::Result<ValidatorKeyRecord> {
    let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;
    Ok(ValidatorKeyRecord {
        node_id,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: bytes_to_hex(&key_pair.public_key),
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    })
}

pub(super) fn ensure_validator_keys(
    store: &NodeStore,
    validator_count: u32,
) -> io::Result<ValidatorKeyFile> {
    let validators = local_validator_ids(validator_count)?;
    ensure_validator_keys_for_validators(store, &validators)
}

pub(super) fn ensure_validator_keys_for_validators(
    store: &NodeStore,
    validators: &[String],
) -> io::Result<ValidatorKeyFile> {
    validate_active_validator_ids(validators, "required validator keys")?;
    let path = store.data_dir().join(VALIDATOR_KEYS_FILE);
    // A local certificate signs with every validator key in the data
    // directory; with a validator signer socket no key file is read.
    crate::validator_signer::refuse_key_file_in_socket_mode(&path)?;
    let registry_path = store.data_dir().join(VALIDATOR_REGISTRY_FILE);
    let registry_exists = registry_path.exists();
    let existing_registry = if registry_exists {
        Some(read_validator_registry_file(&registry_path)?)
    } else {
        None
    };
    let mut key_file = match read_validator_key_file(&path) {
        Ok(key_file) => key_file,
        Err(error) if error.kind() == io::ErrorKind::NotFound && registry_exists => {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "validator private keys are missing for existing registry `{}`",
                    registry_path.display()
                ),
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => ValidatorKeyFile {
            validators: Vec::new(),
        },
        Err(error) => return Err(error),
    };
    validate_validator_key_file(&key_file)?;

    let needs_generation = validators
        .iter()
        .any(|id| !key_file.validators.iter().any(|key| key.node_id == *id));
    if (!registry_exists || needs_generation) && store.data_dir().join(GENESIS_FILE).try_exists()? {
        // Bootstrap runs before the first commit. After that point only a
        // certified transition or ordered recovery may install the registry.
        let has_history = match store.read_chain_tip() {
            Ok(tip) => tip.height > 0,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                !store.read_blocks()?.blocks.is_empty()
            }
            Err(error) => return Err(error),
        };
        if has_history {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "local key generation cannot install or extend a committed validator registry",
            ));
        }
    }
    let mut changed = false;
    for node_id in validators {
        if key_file
            .validators
            .iter()
            .any(|record| record.node_id == *node_id)
        {
            continue;
        }
        if existing_registry
            .as_ref()
            .is_some_and(|registry| validator_registry_record(registry, node_id).is_ok())
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("validator private key `{node_id}` is missing for existing registry"),
            ));
        }
        key_file
            .validators
            .push(create_validator_key_record(node_id.clone())?);
        changed = true;
    }
    if changed {
        sort_validator_key_records(&mut key_file.validators);
        write_validator_key_file(&path, &key_file)?;
    } else {
        set_private_file_permissions(&path)?;
    }
    ensure_validator_registry_for_validators(store, &key_file, validators, changed)?;
    Ok(key_file)
}

pub(super) fn validate_validator_key_file(key_file: &ValidatorKeyFile) -> io::Result<()> {
    let mut seen = HashSet::new();
    for record in &key_file.validators {
        if !seen.insert(record.node_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate validator key `{}`", record.node_id),
            ));
        }
        #[cfg(feature = "new-devnet-accounts")]
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            let scheme = postfiat_types::validator_profile::signer_scheme(&record.algorithm_id)
                .map_err(invalid_data)?;
            let public = hex_to_bytes(&record.public_key_hex).map_err(invalid_data)?;
            let private =
                Zeroizing::new(hex_to_bytes(&record.private_key_hex).map_err(invalid_data)?);
            let message = validator_key_self_check_message(record)?;
            let sig = postfiat_crypto_provider::signature::sign(
                scheme,
                &private,
                VALIDATOR_KEY_SELF_CHECK_CONTEXT,
                &message,
            )
            .map_err(invalid_data)?;
            postfiat_crypto_provider::signature::verify(
                scheme,
                &public,
                VALIDATOR_KEY_SELF_CHECK_CONTEXT,
                &message,
                &sig,
            )
            .map_err(invalid_data)?;
            continue;
        }
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator key `{}` uses unsupported algorithm `{}`",
                    record.node_id, record.algorithm_id
                ),
            ));
        }
        if record.public_key_hex.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("validator key `{}` has empty public key", record.node_id),
            ));
        }
        let public_key = hex_to_bytes(&record.public_key_hex).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator key `{}` has invalid public key hex: {error}",
                    record.node_id
                ),
            )
        })?;
        ml_dsa_65_validate_public_key(&public_key).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator key `{}` has invalid ML-DSA-65 public key: {error}",
                    record.node_id
                ),
            )
        })?;
        if record.private_key_hex.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("validator key `{}` has empty private key", record.node_id),
            ));
        }
        let private_key =
            Zeroizing::new(hex_to_bytes(&record.private_key_hex).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "validator key `{}` has invalid private key hex: {error}",
                        record.node_id
                    ),
                )
            })?);
        let self_check_message = validator_key_self_check_message(record)?;
        let self_check_signature = ml_dsa_65_sign_with_context_seed(
            &private_key,
            &self_check_message,
            VALIDATOR_KEY_SELF_CHECK_CONTEXT,
            &VALIDATOR_KEY_SELF_CHECK_SEED,
        )
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator key `{}` has invalid ML-DSA-65 private key: {error}",
                    record.node_id
                ),
            )
        })?;
        if !ml_dsa_65_verify_with_context(
            &public_key,
            &self_check_message,
            &self_check_signature,
            VALIDATOR_KEY_SELF_CHECK_CONTEXT,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator key `{}` public/private key mismatch",
                    record.node_id
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validator_key_self_check_message(record: &ValidatorKeyRecord) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        "postfiat.validator_key.self_check.v1",
        record.node_id.as_str(),
        record.algorithm_id.as_str(),
        record.public_key_hex.as_str(),
    ))
    .map_err(invalid_data)
}

pub(super) fn validator_key_record<'a>(
    key_file: &'a ValidatorKeyFile,
    node_id: &str,
) -> io::Result<&'a ValidatorKeyRecord> {
    key_file
        .validators
        .iter()
        .find(|record| record.node_id == node_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("missing validator key `{node_id}`"),
            )
        })
}

pub(super) fn ensure_validator_registry_for_validators(
    store: &NodeStore,
    key_file: &ValidatorKeyFile,
    validators: &[String],
    allow_update: bool,
) -> io::Result<ValidatorRegistry> {
    let path = store.data_dir().join(VALIDATOR_REGISTRY_FILE);
    let registry = validator_registry_from_keys_for_validators(key_file, validators)?;
    validate_validator_registry(&registry)?;
    if path.exists() && !allow_update {
        let existing = read_validator_registry_file(&path)?;
        validate_validator_registry(&existing)?;
        let existing_subset = validator_registry_subset_for_validators(&existing, validators)?;
        if existing_subset != registry {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "validator registry does not match local validator private keys",
            ));
        }
    } else {
        write_validator_registry_file(&path, &registry)?;
    }
    Ok(registry)
}

pub(super) fn ensure_validator_registry_genesis(
    store: &NodeStore,
) -> io::Result<ValidatorRegistry> {
    let path = store.data_dir().join(VALIDATOR_REGISTRY_GENESIS_FILE);
    if path.exists() {
        let registry = read_validator_registry_file(&path)?;
        validate_validator_registry(&registry)?;
        return Ok(registry);
    }
    let registry = read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    write_validator_registry_file(&path, &registry)?;
    Ok(registry)
}

pub(super) fn read_validator_registry_replay_base(
    store: &NodeStore,
) -> io::Result<ValidatorRegistry> {
    match read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_GENESIS_FILE)) {
        Ok(registry) => Ok(registry),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))
        }
        Err(error) => Err(error),
    }
}

pub(super) fn validator_registry_from_keys_for_validators(
    key_file: &ValidatorKeyFile,
    validators: &[String],
) -> io::Result<ValidatorRegistry> {
    let mut records = Vec::with_capacity(validators.len());
    for validator in validators {
        let record = validator_key_record(key_file, validator)?;
        records.push(ValidatorRegistryRecord {
            node_id: record.node_id.clone(),
            algorithm_id: record.algorithm_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
        });
    }
    Ok(ValidatorRegistry {
        validators: records,
    })
}

pub(super) fn validator_registry_subset_for_validators(
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<ValidatorRegistry> {
    let mut records = Vec::with_capacity(validators.len());
    for validator in validators {
        records.push(validator_registry_record(registry, validator)?.clone());
    }
    Ok(ValidatorRegistry {
        validators: records,
    })
}

pub(super) fn validate_validator_registry(registry: &ValidatorRegistry) -> io::Result<()> {
    let mut seen = HashSet::new();
    for record in &registry.validators {
        if !seen.insert(record.node_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate validator registry key `{}`", record.node_id),
            ));
        }
        #[cfg(feature = "new-devnet-accounts")]
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            let scheme = postfiat_types::validator_profile::signer_scheme(&record.algorithm_id)
                .map_err(invalid_data)?;
            let public = hex_to_bytes(&record.public_key_hex).map_err(invalid_data)?;
            postfiat_crypto_provider::signature::validate_public_key(scheme, &public)
                .map_err(invalid_data)?;
            continue;
        }
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry key `{}` uses unsupported algorithm `{}`",
                    record.node_id, record.algorithm_id
                ),
            ));
        }
        if record.public_key_hex.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry key `{}` has empty public key",
                    record.node_id
                ),
            ));
        }
        let public_key = hex_to_bytes(&record.public_key_hex).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry key `{}` has invalid public key hex: {error}",
                    record.node_id
                ),
            )
        })?;
        ml_dsa_65_validate_public_key(&public_key).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry key `{}` has invalid ML-DSA-65 public key: {error}",
                    record.node_id
                ),
            )
        })?;
    }
    Ok(())
}

pub(super) fn validate_validator_registry_for_count(
    registry: &ValidatorRegistry,
    validator_count: u32,
) -> io::Result<()> {
    validate_validator_registry(registry)?;
    if registry.validators.len() < validator_count as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator registry has {} keys, expected at least {}",
                registry.validators.len(),
                validator_count
            ),
        ));
    }
    for node_id in local_validator_ids(validator_count)? {
        validator_registry_record(registry, &node_id)?;
    }
    Ok(())
}

/// The registry is well formed and holds a record for every validator in
/// `validators` (the governed active set). Unlike
/// `validate_validator_registry_for_count`, it does not assume the active
/// validators are the genesis names `validator-0..n-1`, so it holds after a
/// validator is removed, suspended or admitted.
pub(super) fn validate_validator_registry_for_validators(
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<()> {
    validate_validator_registry(registry)?;
    if registry.validators.len() < validators.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator registry has {} keys, expected at least {}",
                registry.validators.len(),
                validators.len()
            ),
        ));
    }
    for node_id in validators {
        validator_registry_record(registry, node_id)?;
    }
    Ok(())
}

pub(super) fn validator_registry_record<'a>(
    registry: &'a ValidatorRegistry,
    node_id: &str,
) -> io::Result<&'a ValidatorRegistryRecord> {
    registry
        .validators
        .iter()
        .find(|record| record.node_id == node_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("missing validator registry key `{node_id}`"),
            )
        })
}

pub(super) fn validator_registry_root(
    registry: &ValidatorRegistry,
    expected_validators: &[String],
) -> io::Result<String> {
    validate_validator_registry(registry)?;
    let records = expected_validators
        .iter()
        .map(|node_id| {
            let record = validator_registry_record(registry, node_id)?;
            Ok((
                record.node_id.as_str(),
                record.algorithm_id.as_str(),
                record.public_key_hex.as_str(),
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let encoded = serde_json::to_vec(&records).map_err(invalid_data)?;
    Ok(hash_hex("postfiat.validator_registry.root.v1", &encoded))
}

pub(super) fn validator_registry_update_previous_validators(
    update: &ValidatorRegistryUpdateRecord,
) -> Vec<String> {
    if update.previous_validators.is_empty() {
        update.validators.clone()
    } else {
        update.previous_validators.clone()
    }
}

pub(super) fn validator_registry_update_new_validators(
    update: &ValidatorRegistryUpdateRecord,
) -> Vec<String> {
    if update.new_validators.is_empty() {
        update.validators.clone()
    } else {
        update.new_validators.clone()
    }
}

pub(super) fn apply_verified_validator_registry_update_to_registry(
    genesis: &Genesis,
    registry: &mut ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    current_height: u64,
    context: &str,
) -> io::Result<Vec<String>> {
    let domain = cobalt_domain(genesis);
    apply_verified_validator_registry_update_to_registry_for_domain(
        &domain,
        registry,
        update,
        current_height,
        context,
    )
}

pub(super) fn apply_historical_validator_registry_update_to_registry(
    genesis: &Genesis,
    registry: &mut ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    current_height: u64,
    context: &str,
) -> io::Result<Vec<String>> {
    verify_historical_cobalt_validator_registry_update(genesis, update)?;
    apply_verified_validator_registry_update_to_registry_inner(
        registry,
        update,
        current_height,
        context,
    )
}

pub(super) fn apply_verified_validator_registry_update_to_registry_for_domain(
    domain: &CobaltDomain,
    registry: &mut ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    current_height: u64,
    context: &str,
) -> io::Result<Vec<String>> {
    verify_cobalt_validator_registry_update(domain, update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    apply_verified_validator_registry_update_to_registry_inner(
        registry,
        update,
        current_height,
        context,
    )
}

pub(super) fn apply_verified_validator_registry_update_to_registry_inner(
    registry: &mut ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    current_height: u64,
    context: &str,
) -> io::Result<Vec<String>> {
    if current_height < update.activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{context} validator registry update activation height not reached"),
        ));
    }
    let previous_validators = validator_registry_update_previous_validators(update);
    let new_validators = validator_registry_update_new_validators(update);
    let previous_root = validator_registry_root(registry, &previous_validators)?;
    if previous_root != update.previous_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} previous validator registry root mismatch"),
        ));
    }
    apply_validator_registry_update_to_registry(registry, update)?;
    sort_validator_registry_records(&mut registry.validators);
    validate_validator_registry(registry)?;
    let new_root = validator_registry_root(registry, &new_validators)?;
    if new_root != update.new_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} new validator registry root mismatch"),
        ));
    }
    Ok(new_validators)
}

pub(super) fn verify_historical_cobalt_validator_registry_update(
    genesis: &Genesis,
    update: &ValidatorRegistryUpdateRecord,
) -> io::Result<()> {
    let canonical_domain = cobalt_domain(genesis);
    match verify_cobalt_validator_registry_update(&canonical_domain, update) {
        Ok(()) => return Ok(()),
        Err(error) if error == "validator registry update domain mismatch" => {}
        Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidData, error)),
    }
    let embedded_domain = cobalt_domain_from_validator_registry_update(update);
    if embedded_domain.chain_id != genesis.chain_id
        || embedded_domain.protocol_version != genesis.protocol_version
        || embedded_domain.genesis_hash == canonical_domain.genesis_hash
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "historical validator registry update domain mismatch",
        ));
    }
    verify_cobalt_validator_registry_update(&embedded_domain, update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(super) fn cobalt_domain_from_validator_registry_update(
    update: &ValidatorRegistryUpdateRecord,
) -> CobaltDomain {
    CobaltDomain {
        chain_id: update.chain_id.clone(),
        genesis_hash: update.genesis_hash.clone(),
        protocol_version: update.protocol_version,
    }
}

pub(super) fn apply_validator_registry_update_to_registry(
    registry: &mut ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
) -> io::Result<()> {
    match update.operation.as_str() {
        VALIDATOR_REGISTRY_OP_ADMIT | VALIDATOR_REGISTRY_OP_REACTIVATE => {
            if registry
                .validators
                .iter()
                .any(|record| record.node_id == update.subject_node_id)
            {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "validator registry update subject already active",
                ));
            }
            let new_record = update.new_record.as_ref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry update missing new record",
                )
            })?;
            if !new_record.active {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry update new record is not active",
                ));
            }
            registry
                .validators
                .push(validator_registry_record_from_entry(new_record));
        }
        VALIDATOR_REGISTRY_OP_REMOVE | VALIDATOR_REGISTRY_OP_SUSPEND => {
            let previous_record = update.previous_record.as_ref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry update missing previous record",
                )
            })?;
            let index = registry_validator_index(registry, &update.subject_node_id)?;
            ensure_registry_record_matches_entry(
                &registry.validators[index],
                previous_record,
                "previous",
            )?;
            registry.validators.remove(index);
        }
        VALIDATOR_REGISTRY_OP_ROTATE_KEY => {
            let previous_record = update.previous_record.as_ref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry update missing previous record",
                )
            })?;
            let new_record = update.new_record.as_ref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry update missing new record",
                )
            })?;
            let index = registry_validator_index(registry, &update.subject_node_id)?;
            ensure_registry_record_matches_entry(
                &registry.validators[index],
                previous_record,
                "previous",
            )?;
            if !new_record.active {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry key rotation new record is not active",
                ));
            }
            registry.validators[index] = validator_registry_record_from_entry(new_record);
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported validator registry update operation `{other}`"),
            ));
        }
    }
    Ok(())
}

pub(super) fn registry_validator_index(
    registry: &ValidatorRegistry,
    node_id: &str,
) -> io::Result<usize> {
    registry
        .validators
        .iter()
        .position(|record| record.node_id == node_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("validator registry update subject `{node_id}` is not active"),
            )
        })
}

pub(super) fn validator_registry_record_from_entry(
    entry: &ValidatorRegistryEntry,
) -> ValidatorRegistryRecord {
    ValidatorRegistryRecord {
        node_id: entry.node_id.clone(),
        algorithm_id: entry.algorithm_id.clone(),
        public_key_hex: entry.public_key_hex.clone(),
    }
}

pub(super) fn ensure_registry_record_matches_entry(
    record: &ValidatorRegistryRecord,
    entry: &ValidatorRegistryEntry,
    label: &str,
) -> io::Result<()> {
    if !entry.active
        || record.node_id != entry.node_id
        || record.algorithm_id != entry.algorithm_id
        || record.public_key_hex != entry.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("validator registry update {label} record mismatch"),
        ));
    }
    Ok(())
}

pub(super) fn sort_validator_registry_records(records: &mut [ValidatorRegistryRecord]) {
    records.sort_by(|left, right| {
        validator_index(&left.node_id)
            .cmp(&validator_index(&right.node_id))
            .then_with(|| left.node_id.cmp(&right.node_id))
    });
}

pub(super) fn sort_validator_key_records(records: &mut [ValidatorKeyRecord]) {
    records.sort_by(|left, right| {
        validator_index(&left.node_id)
            .cmp(&validator_index(&right.node_id))
            .then_with(|| left.node_id.cmp(&right.node_id))
    });
}

pub(super) fn validator_index(node_id: &str) -> Option<u32> {
    node_id.strip_prefix("validator-")?.parse().ok()
}

pub(super) fn build_signed_transfer(
    genesis: &Genesis,
    ledger: &LedgerState,
    data_dir: &Path,
    key_file: Option<PathBuf>,
    to: String,
    amount: u64,
) -> io::Result<SignedTransfer> {
    let store = NodeStore::new(data_dir);
    let height = next_block_height_from_chain_tip(&store, genesis)?;
    let active = fee_schedule_v1::active(genesis, &store.read_governance()?, height);
    build_signed_transfer_at_tip(
        genesis, ledger, data_dir, key_file, to, amount, None, active,
    )
}

/// `build_signed_transfer` whose signature also covers `orchard_deposit_binding`.
pub(super) fn build_signed_transfer_with_orchard_deposit_binding(
    genesis: &Genesis,
    ledger: &LedgerState,
    data_dir: &Path,
    key_file: Option<PathBuf>,
    to: String,
    amount: u64,
    orchard_deposit_binding: Option<String>,
) -> io::Result<SignedTransfer> {
    // Funding uses execute_orchard_deposit_funding_transfer. The separate
    // deposit envelope carries the height-dependent Orchard fee.
    build_signed_transfer_at_tip(
        genesis,
        ledger,
        data_dir,
        key_file,
        to,
        amount,
        orchard_deposit_binding,
        false,
    )
}

fn build_signed_transfer_at_tip(
    genesis: &Genesis,
    ledger: &LedgerState,
    data_dir: &Path,
    key_file: Option<PathBuf>,
    to: String,
    amount: u64,
    orchard_deposit_binding: Option<String>,
    v1: bool,
) -> io::Result<SignedTransfer> {
    let key_file = read_transfer_key_file(data_dir, key_file)?;
    let sender = ledger.account(&key_file.address).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("sender account `{}` not found", key_file.address),
        )
    })?;
    let sequence = sender.sequence.checked_add(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "sender account `{}` sequence is exhausted",
                key_file.address
            ),
        )
    })?;
    build_transfer_at_schedule(
        genesis,
        ledger,
        &key_file,
        to,
        amount,
        sequence,
        orchard_deposit_binding,
        v1,
    )
}

#[cfg(test)]
pub(super) fn build_signed_transfer_for_key(
    genesis: &Genesis,
    ledger: &LedgerState,
    key_file: &DevKeyFile,
    to: String,
    amount: u64,
    sequence: u64,
) -> io::Result<SignedTransfer> {
    build_transfer_at_schedule(
        genesis,
        ledger,
        key_file,
        to,
        amount,
        sequence,
        None,
        fee_schedule_v1::active(genesis, &genesis.initial_governance(), 1),
    )
}

pub(super) fn build_transfer_at_schedule(
    genesis: &Genesis,
    ledger: &LedgerState,
    key_file: &DevKeyFile,
    to: String,
    amount: u64,
    sequence: u64,
    orchard_deposit_binding: Option<String>,
    v1: bool,
) -> io::Result<SignedTransfer> {
    let _sender = ledger.account(&key_file.address).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("sender account `{}` not found", key_file.address),
        )
    })?;

    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let mut fee = postfiat_execution::MIN_TRANSFER_FEE;
    for _ in 0..8 {
        let unsigned = UnsignedTransfer {
            everyday_intent: None,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: key_file.address.clone(),
            to: to.clone(),
            amount,
            fee,
            sequence,
            orchard_deposit_binding: orchard_deposit_binding.clone(),
        };
        unsigned
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let signature =
            ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;
        let signed = SignedTransfer {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: key_file.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        };
        let minimum_fee = if v1 {
            let reserve = postfiat_execution::transfer_state_expansion_fee(ledger, &signed);
            postfiat_execution::signed_fee_v1(
                serde_json::to_vec(&signed),
                postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
                &signed.algorithm_id,
                false,
                reserve,
                reserve > 0,
            )
            .ok_or_else(|| invalid_data("fee_overflow"))?
        } else {
            minimum_transfer_fee_for_ledger(ledger, &signed)
        };
        if fee >= minimum_fee {
            return Ok(signed);
        }
        fee = minimum_fee;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "minimum transfer fee did not converge",
    ))
}

pub(super) fn quote_signed_transfer(
    genesis: &Genesis,
    scheme: postfiat_crypto_provider::signature::SignatureScheme,
    from: String,
    to: String,
    amount: u64,
    fee: u64,
    sequence: u64,
) -> io::Result<SignedTransfer> {
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        from,
        to,
        amount,
        fee,
        sequence,
        orchard_deposit_binding: None,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedTransfer {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn payment_v2_quote_memos(
    options: &TransferFeeQuoteOptions,
) -> io::Result<Vec<PaymentMemo>> {
    if options.memo_type.is_none() && options.memo_format.is_none() && options.memo_data.is_none() {
        return Ok(Vec::new());
    }
    let memo = PaymentMemo {
        memo_type: options.memo_type.clone().unwrap_or_default(),
        memo_format: options.memo_format.clone().unwrap_or_default(),
        memo_data: options.memo_data.clone().unwrap_or_default(),
    };
    memo.validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(vec![memo])
}

#[allow(clippy::too_many_arguments)]
pub(super) fn quote_signed_payment_v2(
    genesis: &Genesis,
    scheme: postfiat_crypto_provider::signature::SignatureScheme,
    from: String,
    to: String,
    amount: u64,
    fee: u64,
    sequence: u64,
    memos: Vec<PaymentMemo>,
) -> io::Result<SignedPaymentV2> {
    let unsigned = UnsignedPaymentV2 {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        from,
        to,
        amount,
        fee,
        sequence,
        memos,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedPaymentV2 {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn quote_signed_asset_transaction(
    genesis: &Genesis,
    source: String,
    fee: u64,
    sequence: u64,
    operation: AssetTransactionOperation,
) -> io::Result<SignedAssetTransaction> {
    let scheme = genesis.account_signature_scheme(operation.is_root_control());
    quote_asset_for_scheme(genesis, scheme, source, fee, sequence, operation)
}

pub(super) fn quote_asset_for_scheme(
    genesis: &Genesis,
    scheme: postfiat_crypto_provider::signature::SignatureScheme,
    source: String,
    fee: u64,
    sequence: u64,
    operation: AssetTransactionOperation,
) -> io::Result<SignedAssetTransaction> {
    let transaction_kind = operation.transaction_kind().to_string();
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind,
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        source,
        fee,
        sequence,
        operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedAssetTransaction {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn quote_signed_escrow_transaction(
    genesis: &Genesis,
    source: String,
    fee: u64,
    sequence: u64,
    operation: EscrowTransactionOperation,
) -> io::Result<SignedEscrowTransaction> {
    let scheme = genesis.account_signature_scheme(false);
    let transaction_kind = operation.transaction_kind().to_string();
    let unsigned = UnsignedEscrowTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind,
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        source,
        fee,
        sequence,
        operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedEscrowTransaction {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn quote_signed_nft_transaction(
    genesis: &Genesis,
    source: String,
    fee: u64,
    sequence: u64,
    operation: NftTransactionOperation,
) -> io::Result<SignedNftTransaction> {
    let scheme = genesis.account_signature_scheme(false);
    let transaction_kind = operation.transaction_kind().to_string();
    let unsigned = UnsignedNftTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind,
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        source,
        fee,
        sequence,
        operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedNftTransaction {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn quote_signed_offer_transaction(
    genesis: &Genesis,
    source: String,
    fee: u64,
    sequence: u64,
    operation: OfferTransactionOperation,
) -> io::Result<SignedOfferTransaction> {
    let scheme = genesis.account_signature_scheme(false);
    let transaction_kind = operation.transaction_kind().to_string();
    let unsigned = UnsignedOfferTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind,
        signature_algorithm_id: scheme.algorithm_id().to_string(),
        source,
        fee,
        sequence,
        operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(SignedOfferTransaction {
        unsigned,
        algorithm_id: scheme.algorithm_id().to_string(),
        public_key_hex: "0".repeat(scheme.public_key_len() * 2),
        signature_hex: "0".repeat(scheme.signature_len() * 2),
    })
}

pub(super) fn read_transfer_key_file(
    data_dir: &Path,
    key_file: Option<PathBuf>,
) -> io::Result<DevKeyFile> {
    #[cfg(all(not(debug_assertions), not(test)))]
    let key_path = {
        let _ = data_dir;
        key_file.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "explicit key_file is required in release builds; falling back to <data-dir>/faucet_key.json is disabled",
            )
        })?
    };
    #[cfg(any(debug_assertions, test))]
    let key_path = key_file.unwrap_or_else(|| data_dir.join(FAUCET_KEY_FILE));
    read_key_file(&key_path)
}

pub(super) fn next_pending_sender_sequence(
    mempool: &MempoolState,
    sender: &str,
    ledger_sequence: u64,
) -> io::Result<u64> {
    let pending_sequence = mempool
        .pending
        .iter()
        .filter_map(|entry| {
            (entry.transfer.unsigned.from == sender).then_some(entry.transfer.unsigned.sequence)
        })
        .chain(mempool.pending_payment_v2.iter().filter_map(|entry| {
            (entry.payment.unsigned.from == sender).then_some(entry.payment.unsigned.sequence)
        }))
        .chain(
            mempool
                .pending_asset_transactions
                .iter()
                .filter_map(|entry| {
                    (!entry.transaction.unsigned.uses_root_authority()
                        && entry.transaction.unsigned.source == sender)
                        .then_some(entry.transaction.unsigned.sequence)
                }),
        )
        .chain(mempool.pending_atomic_swaps.iter().flat_map(|entry| {
            [
                &entry.transaction.unsigned.leg_0,
                &entry.transaction.unsigned.leg_1,
            ]
            .into_iter()
            .filter_map(|leg| (leg.owner == sender).then_some(leg.sequence))
        }))
        .chain(mempool.pending_fastlane_primary.iter().filter_map(|entry| {
            match &entry.transaction.operation {
                postfiat_types::FastLanePrimaryOperationV1::Deposit { signed }
                    if signed.deposit.source_address == sender =>
                {
                    Some(signed.deposit.sequence)
                }
                postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed }
                    if signed.deposit.source_address == sender =>
                {
                    Some(signed.deposit.sequence)
                }
                op => op
                    .submission_fee()
                    .filter(|f| f.fee_payer == sender)
                    .map(|f| f.sequence),
            }
        }))
        .chain(
            mempool
                .pending_escrow_transactions
                .iter()
                .filter_map(|entry| {
                    (entry.transaction.unsigned.source == sender)
                        .then_some(entry.transaction.unsigned.sequence)
                }),
        )
        .chain(mempool.pending_nft_transactions.iter().filter_map(|entry| {
            (entry.transaction.unsigned.source == sender)
                .then_some(entry.transaction.unsigned.sequence)
        }))
        .chain(
            mempool
                .pending_offer_transactions
                .iter()
                .filter_map(|entry| {
                    (entry.transaction.unsigned.source == sender)
                        .then_some(entry.transaction.unsigned.sequence)
                }),
        )
        .max()
        .unwrap_or(ledger_sequence);
    pending_sequence.checked_add(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("sender `{sender}` sequence is exhausted"),
        )
    })
}

pub(super) fn atomic_write_private_key_bytes(path: &Path, contents: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    if let Some(parent) = path.parent().filter(|value| !value.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid key file path"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0u128, |duration| duration.as_nanos());
    let mut temporary = None;
    let mut file = None;
    for attempt in 0..64u32 {
        let candidate = parent.join(format!(
            ".{file_name}.{}.{nonce}.{attempt}.tmp",
            std::process::id()
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&candidate) {
            Ok(opened) => {
                temporary = Some(candidate);
                file = Some(opened);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let (temporary, mut file) = match (temporary, file) {
        (Some(temporary), Some(file)) => (temporary, file),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "failed to create unique temporary key file",
            ));
        }
    };
    if let Err(error) = file.write_all(contents).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    #[cfg(unix)]
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
    set_private_file_permissions(path)
}

pub(super) fn write_key_file(path: &Path, key_file: &DevKeyFile) -> io::Result<()> {
    validate_dev_key_file(key_file)?;
    let mut bytes = Zeroizing::new(serde_json::to_vec_pretty(key_file).map_err(invalid_data)?);
    bytes.push(b'\n');
    atomic_write_private_key_bytes(path, &bytes)
}

pub(super) fn read_key_file(path: &Path) -> io::Result<DevKeyFile> {
    validate_private_file_permissions(path, "development key")?;
    let key_file = read_json_file(path, "development key")?;
    validate_dev_key_file(&key_file)?;
    Ok(key_file)
}

pub(super) fn write_wallet_backup_file(path: &Path, backup: &WalletBackupFile) -> io::Result<()> {
    validate_wallet_backup_file(backup)?;
    let mut json = Zeroizing::new(serde_json::to_string_pretty(backup).map_err(invalid_data)?);
    json.push('\n');
    atomic_write(path, json.as_bytes())?;
    set_private_file_permissions(path)
}

pub(super) fn read_wallet_backup_file(path: &Path) -> io::Result<WalletBackupFile> {
    validate_private_file_permissions(path, "wallet backup")?;
    let json = Zeroizing::new(std::fs::read(path)?);
    let backup = serde_json::from_slice(&json).map_err(invalid_data)?;
    validate_wallet_backup_file(&backup)?;
    Ok(backup)
}

pub(super) fn write_orchard_wallet_key_file(
    path: &Path,
    key_file: &OrchardWalletKeyFile,
) -> io::Result<()> {
    validate_orchard_wallet_key_file(key_file)?;
    let json = serde_json::to_string_pretty(key_file).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))?;
    set_private_file_permissions(path)
}

pub(super) fn read_orchard_wallet_key_file(path: &Path) -> io::Result<OrchardWalletKeyFile> {
    validate_private_file_permissions(path, "Orchard wallet key file")?;
    let key_file = read_json_file(path, "Orchard wallet key")?;
    validate_orchard_wallet_key_file(&key_file)?;
    Ok(key_file)
}

pub(super) fn write_orchard_view_key_file(
    path: &Path,
    view_key: &OrchardViewKeyFile,
) -> io::Result<()> {
    validate_orchard_view_key_file(view_key)?;
    let json = serde_json::to_string_pretty(view_key).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))?;
    set_private_file_permissions(path)
}

pub(super) fn read_orchard_view_key_file(path: &Path) -> io::Result<OrchardViewKeyFile> {
    validate_private_file_permissions(path, "Orchard view key file")?;
    let view_key = read_json_file(path, "Orchard view key")?;
    validate_orchard_view_key_file(&view_key)?;
    Ok(view_key)
}

pub(super) fn validate_wallet_backup_file(backup: &WalletBackupFile) -> io::Result<()> {
    postfiat_rpc_sdk::validate_wallet_backup_file(backup).map_err(invalid_data)
}

pub(super) fn validate_orchard_wallet_key_file(key_file: &OrchardWalletKeyFile) -> io::Result<()> {
    if key_file.schema != ORCHARD_WALLET_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Orchard wallet key uses unsupported schema `{}`",
                key_file.schema
            ),
        ));
    }
    if key_file.kdf != ORCHARD_WALLET_DERIVATION_KDF {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Orchard wallet key uses unsupported KDF `{}`", key_file.kdf),
        ));
    }
    if key_file.derivation_domain != ORCHARD_WALLET_DERIVATION_DOMAIN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Orchard wallet key uses unsupported derivation domain `{}`",
                key_file.derivation_domain
            ),
        ));
    }
    let spending_key = orchard_spending_key_bytes(&key_file.spending_key_hex)?;
    let expected_address =
        orchard_default_address_from_spending_key(spending_key).map_err(invalid_data)?;
    if key_file.address_raw_hex != expected_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Orchard wallet key address does not match spending key",
        ));
    }
    Ok(())
}

pub(super) fn validate_orchard_view_key_file(view_key: &OrchardViewKeyFile) -> io::Result<()> {
    if view_key.schema != ORCHARD_VIEW_KEY_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Orchard view key uses unsupported schema `{}`",
                view_key.schema
            ),
        ));
    }
    if view_key.source_schema != ORCHARD_WALLET_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Orchard view key uses unsupported source schema `{}`",
                view_key.source_schema
            ),
        ));
    }
    let full_viewing_key = orchard_full_viewing_key_bytes(&view_key.full_viewing_key_hex)?;
    let expected_address =
        orchard_default_address_from_full_viewing_key(full_viewing_key).map_err(invalid_data)?;
    if view_key.address_raw_hex != expected_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Orchard view key address does not match full viewing key",
        ));
    }
    Ok(())
}

pub(super) fn wallet_key_report(
    operation: &str,
    backup: &WalletBackupFile,
    key_file: &DevKeyFile,
    key_file_path: &Path,
    backup_file_path: Option<&Path>,
) -> WalletKeyReport {
    WalletKeyReport {
        schema: WALLET_KEY_REPORT_SCHEMA.to_string(),
        operation: operation.to_string(),
        algorithm_id: key_file.algorithm_id.clone(),
        kdf: backup.kdf.clone(),
        derivation_domain: backup.derivation_domain.clone(),
        chain_id: backup.chain_id.clone(),
        account_index: backup.account_index,
        key_role: backup.key_role.clone(),
        address: key_file.address.clone(),
        address_checksummed: postfiat_crypto_provider::display_address(&key_file.address),
        public_key_hex: key_file.public_key_hex.clone(),
        key_file: key_file_path.display().to_string(),
        backup_file: backup_file_path.map(|path| path.display().to_string()),
        private_key_material_redacted: true,
    }
}

pub(super) fn ensure_output_can_be_written(
    path: &Path,
    overwrite: bool,
    label: &str,
) -> io::Result<()> {
    if path.exists() && !overwrite {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{label} `{}` already exists; pass --overwrite",
                path.display()
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_dev_key_file(key_file: &DevKeyFile) -> io::Result<()> {
    if key_file.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "development key uses unsupported algorithm `{}`",
                key_file.algorithm_id
            ),
        ));
    }
    if key_file.address.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "development key address is empty",
        ));
    }
    if key_file.public_key_hex.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "development key public key is empty",
        ));
    }
    let public_key = hex_to_bytes(&key_file.public_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("development key public key has invalid hex: {error}"),
        )
    })?;
    ml_dsa_65_validate_public_key(&public_key).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("development key public key is invalid ML-DSA-65: {error}"),
        )
    })?;
    let expected_address = address_from_public_key(&public_key);
    if key_file.address != expected_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "development key address does not match public key",
        ));
    }
    if key_file.private_key_hex.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "development key private key is empty",
        ));
    }
    let private_key = Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("development key private key has invalid hex: {error}"),
        )
    })?);
    let self_check_message = dev_key_self_check_message(key_file)?;
    let self_check_signature = ml_dsa_65_sign_with_context_seed(
        &private_key,
        &self_check_message,
        DEV_KEY_SELF_CHECK_CONTEXT,
        &DEV_KEY_SELF_CHECK_SEED,
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("development key private key is invalid ML-DSA-65: {error}"),
        )
    })?;
    if !ml_dsa_65_verify_with_context(
        &public_key,
        &self_check_message,
        &self_check_signature,
        DEV_KEY_SELF_CHECK_CONTEXT,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "development key public/private key mismatch",
        ));
    }
    Ok(())
}

pub(super) fn dev_key_self_check_message(key_file: &DevKeyFile) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        "postfiat.dev_key.self_check.v1",
        key_file.algorithm_id.as_str(),
        key_file.address.as_str(),
        key_file.public_key_hex.as_str(),
    ))
    .map_err(invalid_data)
}

pub(super) fn write_faucet_account_file(path: &Path, account: &Account) -> io::Result<()> {
    validate_faucet_account(account)?;
    let json = serde_json::to_string_pretty(account).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_faucet_account_file(path: &Path) -> io::Result<Account> {
    let account = read_json_file(path, "faucet account")?;
    validate_faucet_account(&account)?;
    Ok(account)
}

pub(super) fn validate_faucet_account(account: &Account) -> io::Result<()> {
    if account.address.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "faucet account address is empty",
        ));
    }
    // Without the genesis only positivity is known here; callers that have
    // the genesis use `read_genesis_faucet_account_file` for the exact
    // balance (native supply minus genesis external lanes), and height-zero
    // replay checks it again.
    if account.balance == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "genesis faucet balance must be positive",
        ));
    }
    if account.sequence != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "faucet account sequence must start at zero",
        ));
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(root) = &account.root_authority {
        use postfiat_types::root_accounts::ChainHash;
        let key = hex_to_bytes(&root.root_public_key_hex).map_err(invalid_data)?;
        for hash in [ChainHash::Sha384, ChainHash::Sha3_384] {
            if crate::lifecycle_queries::root_faucet_account(hash, &key, account.balance)?
                == *account
            {
                return Ok(());
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid genesis root faucet account",
        ));
    }
    let Some(public_key_hex) = account
        .public_key_hex
        .as_ref()
        .filter(|public_key| !public_key.is_empty())
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "faucet account public key is empty",
        ));
    };
    let public_key = hex_to_bytes(public_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("faucet account public key has invalid hex: {error}"),
        )
    })?;
    ml_dsa_65_validate_public_key(&public_key).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("faucet account public key is invalid ML-DSA-65: {error}"),
        )
    })?;
    let expected_address = address_from_public_key(&public_key);
    if account.address != expected_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "faucet account address does not match public key",
        ));
    }
    Ok(())
}

pub(super) fn write_validator_key_file(path: &Path, key_file: &ValidatorKeyFile) -> io::Result<()> {
    validate_validator_key_file(key_file)?;
    let json = serde_json::to_string_pretty(key_file).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))?;
    set_private_file_permissions(path)
}

pub(super) fn read_validator_key_file(path: &Path) -> io::Result<ValidatorKeyFile> {
    // No code path of a process in signer (socket) mode reads a key file.
    crate::validator_signer::refuse_key_file_in_socket_mode(path)?;
    validate_private_file_permissions(path, "validator key file")?;
    let key_file = read_json_file(path, "validator key file")?;
    validate_validator_key_file(&key_file)?;
    Ok(key_file)
}

pub(super) fn write_block_proposal_file(
    path: &Path,
    proposal: &BlockProposalFile,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(proposal).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

/// A stored proposal or block record. The limit comes from the trusted
/// genesis before the file is read: with `Genesis::large_block_files` (a
/// profile chain with the compact recovery activation height) the profile
/// block limit (64 MiB; 64 of the largest FastPay effects at 25 validators
/// and 64 inputs are about 16.5 MB pretty), whatever suite signed the file;
/// elsewhere the 8 MiB local limit.
pub(super) fn read_block_proposal_file(
    path: &Path,
    profile_chain: bool,
) -> io::Result<BlockProposalFile> {
    read_chain_sized_json(path, "block proposal", profile_chain)
}

pub(super) fn read_block_record_file(
    path: &Path,
    label: &str,
    profile_chain: bool,
) -> io::Result<BlockRecord> {
    read_chain_sized_json(path, label, profile_chain)
}

fn read_chain_sized_json<T: DeserializeOwned>(
    path: &Path,
    label: &str,
    profile_chain: bool,
) -> io::Result<T> {
    if !profile_chain {
        return read_json_file(path, label);
    }
    read_certificate_json(path, label, |_: &T| true)
}

#[allow(dead_code)]
pub(super) fn write_block_vote_file(path: &Path, vote: &BlockVoteFile) -> io::Result<()> {
    let json = serde_json::to_string_pretty(vote).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_block_vote_file(path: &Path) -> io::Result<BlockVoteFile> {
    read_json_file(path, "block vote")
}

pub(super) fn write_block_certificate_file(
    path: &Path,
    certificate: &BlockCertificateFile,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(certificate).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

/// Size the two standalone certificate formats by their on-disk representation.
fn read_certificate_json<T: DeserializeOwned>(
    path: &Path,
    label: &str,
    is_profile: impl FnOnce(&T) -> bool,
) -> io::Result<T> {
    if !cfg!(feature = "new-devnet-accounts")
        || !std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOCAL_JSON_FILE_BYTES)
    {
        return read_json_file(path, label);
    }
    let limit = postfiat_types::validator_profile::MAX_PROFILE_BLOCK_BYTES as u64;
    let mut raw = Vec::new();
    use std::io::Read as _;
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 > limit {
        return Err(invalid_data("profile certificate exceeds its size limit"));
    }
    let file = serde_json::from_slice(&raw).map_err(invalid_data)?;
    if !is_profile(&file) {
        return Err(invalid_data(
            "certificate exceeds the non-profile size limit",
        ));
    }
    Ok(file)
}

pub(super) fn read_block_certificate_file(path: &Path) -> io::Result<BlockCertificateFile> {
    read_certificate_json(path, "block certificate", |file: &BlockCertificateFile| {
        matches!(
            file.certificate.votes,
            postfiat_types::CertificateVotes::Precommit { .. }
        )
    })
}

pub(super) fn write_block_timeout_vote_file(
    path: &Path,
    vote: &BlockTimeoutVoteFile,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(vote).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_block_timeout_vote_file(path: &Path) -> io::Result<BlockTimeoutVoteFile> {
    read_json_file(path, "block timeout vote")
}

pub(super) fn write_block_timeout_certificate_file(
    path: &Path,
    certificate: &BlockTimeoutCertificateFile,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(certificate).map_err(invalid_data)?;
    let bytes = format!("{json}\n");
    #[cfg(all(debug_assertions, target_os = "linux"))]
    {
        // Data directory is four levels above `validator-loop/timeouts/hH/vV/certificate.json`.
        let marker_dir = path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .and_then(Path::parent)
            .and_then(Path::parent)
            .unwrap_or_else(|| path.parent().unwrap_or(path));
        let temp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
        if crate::crash_injection::split_local_timeout_cert(
            marker_dir,
            certificate.block_height,
            certificate.view,
            &temp_path,
            bytes.as_bytes(),
        )? {
            return Ok(());
        }
    }
    atomic_write(path, bytes)
}

pub(super) fn read_block_timeout_certificate_file(
    path: &Path,
) -> io::Result<BlockTimeoutCertificateFile> {
    read_certificate_json(
        path,
        "block timeout certificate",
        |file: &BlockTimeoutCertificateFile| {
            file.certificate.votes.is_empty() && file.consensus_v2_certificate.is_some()
        },
    )
}

pub(super) fn write_block_equivocation_evidence_file(
    path: &Path,
    evidence: &BlockEquivocationEvidenceFile,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(evidence).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub fn read_block_equivocation_evidence_file(
    path: &Path,
) -> io::Result<BlockEquivocationEvidenceFile> {
    read_json_file(path, "block equivocation evidence")
}

pub(super) struct CommitCertificateMaterial {
    pub(super) validator_keys: Option<ValidatorKeyFile>,
    pub(super) external_certificate: Option<BlockCertificateFile>,
    pub(super) external_validator_registry: Option<ValidatorRegistry>,
    pub(super) external_certificate_preverified: bool,
}

pub(super) fn read_commit_certificate_material(
    store: &NodeStore,
    validators: &[String],
    certificate_file: Option<&Path>,
    verified_certificate: Option<&VerifiedBlockCertificateFile>,
) -> io::Result<CommitCertificateMaterial> {
    if let Some(verified_certificate) = verified_certificate {
        let external_certificate = verified_certificate.as_block_certificate_file().clone();
        if let Some(certificate_file) = certificate_file {
            let disk_certificate = read_block_certificate_file(certificate_file)?;
            if disk_certificate != external_certificate {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "verified block certificate does not match certificate file",
                ));
            }
        }
        let external_validator_registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
        return Ok(CommitCertificateMaterial {
            validator_keys: None,
            external_certificate: Some(external_certificate),
            external_validator_registry: Some(external_validator_registry),
            external_certificate_preverified: true,
        });
    }
    let external_certificate = certificate_file
        .map(read_block_certificate_file)
        .transpose()?;
    if external_certificate.is_some() {
        let external_validator_registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
        return Ok(CommitCertificateMaterial {
            validator_keys: None,
            external_certificate,
            external_validator_registry: Some(external_validator_registry),
            external_certificate_preverified: false,
        });
    }
    Ok(CommitCertificateMaterial {
        validator_keys: Some(ensure_validator_keys_for_validators(store, validators)?),
        external_certificate: None,
        external_validator_registry: None,
        external_certificate_preverified: false,
    })
}

pub(super) fn write_validator_registry_file(
    path: &Path,
    registry: &ValidatorRegistry,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(registry).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_validator_registry_file(path: &Path) -> io::Result<ValidatorRegistry> {
    read_json_file(path, "validator registry")
}

pub(super) struct HistoricalBlockReplay {
    pub(super) block: BlockRecord,
    pub(super) view: u64,
    pub(super) proposer: String,
    pub(super) parent_hash: String,
    pub(super) state_root: String,
    pub(super) bridge_exit_root: Option<String>,
    pub(super) pftl_uniswap_receipt_root: Option<String>,
    pub(super) external_lane_export_root: Option<String>,
    pub(super) receipt_ids: Vec<String>,
}

pub(crate) fn historical_block_replay_from_file(
    path: &Path,
    profile_chain: bool,
) -> io::Result<HistoricalBlockReplay> {
    let block = read_block_record_file(path, "historical replay block record", profile_chain)?;
    Ok(HistoricalBlockReplay {
        block: block.clone(),
        view: block.header.view,
        proposer: block.header.proposer,
        parent_hash: block.header.parent_hash,
        state_root: block.header.state_root,
        bridge_exit_root: block.header.bridge_exit_root,
        pftl_uniswap_receipt_root: block.header.pftl_uniswap_receipt_root,
        external_lane_export_root: block.header.external_lane_export_root,
        receipt_ids: block.receipt_ids,
    })
}

pub(super) fn historical_replay_commit_inputs(
    certificate_material: &CommitCertificateMaterial,
    replay_block_file: Option<&Path>,
    batch_file: &Path,
    profile_chain: bool,
) -> io::Result<(Option<HistoricalBlockReplay>, Option<Box<str>>)> {
    let historical_replay = if certificate_material.external_certificate.is_some() {
        replay_block_file
            .map(|path| historical_block_replay_from_file(path, profile_chain))
            .transpose()?
    } else {
        None
    };
    let archived_payload_json = if historical_replay.is_some() {
        Some(read_bounded_json_text_file(batch_file, "archived batch payload")?.into_boxed_str())
    } else {
        None
    };
    Ok((historical_replay, archived_payload_json))
}

pub(super) struct OrderedCommitPlan<'a, T> {
    pub(super) genesis: &'a Genesis,
    pub(super) governance: &'a GovernanceState,
    pub(super) ledger: &'a LedgerState,
    pub(super) ordered_batches: &'a [String],
    pub(super) ordered_history: Option<&'a postfiat_storage::OrderedHistoryCommitment>,
    pub(super) shielded: &'a ShieldedState,
    pub(super) bridge: &'a BridgeState,
    pub(super) block_height: u64,
    pub(super) parent_hash: String,
    pub(super) batch_kind: &'a str,
    pub(super) batch_id: &'a str,
    pub(super) payload: &'a T,
    pub(super) batch_receipts: &'a [Receipt],
    pub(super) archived_payload_json: Option<&'a str>,
    pub(super) validator_keys: Option<&'a ValidatorKeyFile>,
    pub(super) external_certificate: Option<&'a BlockCertificateFile>,
    pub(super) external_validator_registry: Option<&'a ValidatorRegistry>,
    pub(super) external_certificate_preverified: bool,
    pub(super) historical_replay: Option<HistoricalBlockReplay>,
    pub(super) certificate_validators: &'a [String],
    pub(super) fastpay_pre_state_effects: &'a [postfiat_types::FastPayVersionFenceV1],
}

pub(super) struct OrderedCommitArtifacts {
    pub(super) height: u64,
    pub(super) receipt_delta: Vec<Receipt>,
    pub(super) ordered_batch_id: String,
    pub(super) archive_entry: BatchArchiveEntry,
    pub(super) block: BlockRecord,
}

pub(super) struct OrderedCommitWithTimings {
    pub(super) artifacts: OrderedCommitArtifacts,
    pub(super) timings: ApplyBatchPrepareTimingReport,
}

pub(super) struct OrderedCommitWrite {
    pub(super) ledger: Option<LedgerState>,
    pub(super) governance: Option<GovernanceState>,
    pub(super) shielded: Option<ShieldedState>,
    pub(super) bridge: Option<BridgeState>,
    pub(super) commit: OrderedCommitArtifacts,
    pub(super) validator_registry: Option<ValidatorRegistry>,
}

pub(super) const CHAIN_TIP_SCHEMA: &str = "postfiat-chain-tip-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OrderedCommitJournal {
    pub(super) schema: String,
    pub(super) height: u64,
    pub(super) ledger: Option<LedgerState>,
    pub(super) governance: Option<GovernanceState>,
    pub(super) shielded: Option<ShieldedState>,
    pub(super) bridge: Option<BridgeState>,
    pub(super) receipts: Vec<Receipt>,
    pub(super) ordered_batches: Vec<String>,
    pub(super) archive: BatchArchive,
    pub(super) blocks: BlockLog,
    pub(super) validator_registry: Option<ValidatorRegistry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OrderedCommitDeltaJournal {
    pub(super) schema: String,
    pub(super) height: u64,
    pub(super) ledger: Option<LedgerState>,
    pub(super) governance: Option<GovernanceState>,
    pub(super) shielded: Option<ShieldedState>,
    pub(super) bridge: Option<BridgeState>,
    pub(super) receipt_delta: Vec<Receipt>,
    pub(super) ordered_batch_id: String,
    pub(super) archive_entry: BatchArchiveEntry,
    pub(super) block: BlockRecord,
    pub(super) validator_registry: Option<ValidatorRegistry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StoredOrderedCommitJournal {
    Delta(OrderedCommitDeltaJournal),
    Full(OrderedCommitJournal),
}

#[derive(Deserialize)]
struct StoredOrderedCommitJournalSchema {
    schema: String,
}

pub(super) fn empty_apply_batch_prepare_timing_report() -> ApplyBatchPrepareTimingReport {
    ApplyBatchPrepareTimingReport {
        schema: "postfiat-ordered-commit-prepare-timings-v1".to_string(),
        total_ms: 0.0,
        ordered_batches_ms: 0.0,
        state_root_ms: 0.0,
        receipts_ms: 0.0,
        archive_clone_ms: 0.0,
        payload_json_ms: 0.0,
        payload_hash_ms: 0.0,
        archive_update_ms: 0.0,
        blocks_clone_ms: 0.0,
        proposer_selection_ms: 0.0,
        receipt_ids_ms: 0.0,
        proposal_hash_ms: 0.0,
        certificate_ms: 0.0,
        certificate_structural_ms: 0.0,
        certificate_vote_set_ms: 0.0,
        certificate_registry_root_ms: 0.0,
        certificate_vote_signature_ms: 0.0,
        certificate_id_ms: 0.0,
        certificate_block_hash_ms: 0.0,
        certificate_clone_ms: 0.0,
        certificate_local_signing_ms: 0.0,
        block_hash_ms: 0.0,
        block_push_ms: 0.0,
    }
}

pub(super) fn prepare_ordered_commit<T: Serialize>(
    plan: OrderedCommitPlan<'_, T>,
) -> io::Result<OrderedCommitArtifacts> {
    prepare_ordered_commit_timed(plan).map(|report| report.artifacts)
}

fn historical_replay_state_root_matches(
    plan: &OrderedCommitPlan<'_, impl Serialize>,
    replay: &HistoricalBlockReplay,
    ordered_batches: &[String],
    current_root: &str,
) -> io::Result<bool> {
    if replay.state_root == current_root {
        return Ok(true);
    }
    if plan.genesis.ledger_engine_activation_height.is_some() {
        return Ok(false);
    }
    let archived_root = replay.state_root.as_str();
    let block = &replay.block;
    if legacy_nav_incomplete_replicated_state_root(
        plan.genesis,
        plan.governance,
        plan.ledger,
        ordered_batches,
        plan.shielded,
        plan.bridge,
    )? == archived_root
    {
        return Ok(true);
    }
    if archived_wan_devnet_legacy_nav_profile_id_allowed(plan.genesis, block)
        && legacy_nav_profile_sp1_uncommitted_replicated_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            ordered_batches,
            plan.shielded,
            plan.bridge,
        )? == archived_root
    {
        return Ok(true);
    }
    if archived_wan_devnet_legacy_nav_asset_commitment_allowed(plan.genesis, block)
        && legacy_nav_asset_uncommitted_replicated_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            ordered_batches,
            plan.shielded,
            plan.bridge,
        )? == archived_root
    {
        return Ok(true);
    }
    if archived_wan_devnet_legacy_nav_profile_id_allowed(plan.genesis, block)
        && legacy_vault_bridge_domainless_withdrawal_replicated_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            ordered_batches,
            plan.shielded,
            plan.bridge,
        )? == archived_root
    {
        return Ok(true);
    }
    if bridge_verification_legacy_replay_allowed(plan.governance, block.header.height)
        && legacy_vault_bridge_deposit_attestation_replicated_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            ordered_batches,
            plan.shielded,
            plan.bridge,
        )? == archived_root
    {
        return Ok(true);
    }
    Ok(legacy_json_replicated_state_root(
        plan.genesis,
        plan.governance,
        plan.ledger,
        ordered_batches,
        plan.shielded,
        plan.bridge,
    )? == archived_root)
}

pub(super) fn prepare_ordered_commit_timed<T: Serialize>(
    plan: OrderedCommitPlan<'_, T>,
) -> io::Result<OrderedCommitWithTimings> {
    let total_start = std::time::Instant::now();
    let mut timings = empty_apply_batch_prepare_timing_report();

    let stage_start = std::time::Instant::now();
    let mut ordered_batches = plan.ordered_batches.to_vec();
    ordered_batches.push(plan.batch_id.to_string());
    timings.ordered_batches_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let simulated_state_root = crate::block_state_work::commit_root(&plan, &ordered_batches)?;
    timings.state_root_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let receipt_delta = plan.batch_receipts.to_vec();
    timings.receipts_ms = apply_batch_elapsed_ms(stage_start);

    if let Some(replay) = plan.historical_replay.as_ref() {
        if replay.block.fastpay_pre_state_effects != plan.fastpay_pre_state_effects {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "historical replay FastPay pre-state evidence mismatch",
            ));
        }
        if replay.parent_hash != plan.parent_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "historical replay parent mismatch: archived {}, current {}",
                    replay.parent_hash, plan.parent_hash
                ),
            ));
        }
        if !historical_replay_state_root_matches(
            &plan,
            replay,
            &ordered_batches,
            &simulated_state_root,
        )? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "historical replay state root mismatch: archived {}, recomputed {}",
                    replay.state_root, simulated_state_root
                ),
            ));
        }
        let recomputed_receipt_ids = plan
            .batch_receipts
            .iter()
            .map(|receipt| receipt.tx_id.as_str())
            .collect::<Vec<_>>();
        let archived_receipt_ids = replay
            .receipt_ids
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        if archived_receipt_ids != recomputed_receipt_ids {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "historical replay receipt ids do not match recomputed receipts",
            ));
        }
    }

    timings.archive_clone_ms = 0.0;

    let stage_start = std::time::Instant::now();
    let payload_json = if let Some(raw) = plan.archived_payload_json {
        raw.to_string()
    } else {
        serde_json::to_string(plan.payload).map_err(invalid_data)?
    };
    timings.payload_json_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let payload_hash =
        batch_archive_payload_hash(plan.genesis, plan.batch_kind, plan.batch_id, &payload_json)?;
    timings.payload_hash_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let archive_entry = BatchArchiveEntry {
        batch_kind: plan.batch_kind.to_string(),
        batch_id: plan.batch_id.to_string(),
        payload_hash: payload_hash.clone(),
        payload_json,
    };
    timings.archive_update_ms = apply_batch_elapsed_ms(stage_start);

    timings.blocks_clone_ms = 0.0;

    let height = plan.block_height;
    let historical_replay = plan.historical_replay.as_ref();
    let view = historical_replay
        .map(|replay| replay.view)
        .or_else(|| {
            plan.external_certificate
                .map(|certificate| certificate.view)
        })
        .unwrap_or(0);
    let stage_start = std::time::Instant::now();
    let proposer = if let Some(replay) = historical_replay {
        replay.proposer.clone()
    } else {
        leader_for_view(plan.certificate_validators, height, view).map_err(invalid_data)?
    };
    let parent_hash = historical_replay
        .map(|replay| replay.parent_hash.clone())
        .unwrap_or_else(|| plan.parent_hash.clone());
    timings.proposer_selection_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let receipt_ids = if let Some(replay) = historical_replay {
        replay.receipt_ids.clone()
    } else {
        plan.batch_receipts
            .iter()
            .map(|receipt| receipt.tx_id.clone())
            .collect::<Vec<_>>()
    };
    timings.receipt_ids_ms = apply_batch_elapsed_ms(stage_start);

    let evidence_state_root = historical_replay
        .map(|replay| replay.state_root.clone())
        .unwrap_or(simulated_state_root);
    let recomputed_bridge_exit_root = bridge_exit_root_for_block(
        plan.genesis,
        plan.governance,
        plan.ledger,
        plan.batch_receipts,
        height,
    )?;
    let evidence_bridge_exit_root = historical_replay
        .map(|replay| replay.bridge_exit_root.clone())
        .unwrap_or_else(|| recomputed_bridge_exit_root.clone());
    if historical_replay.is_some() && evidence_bridge_exit_root != recomputed_bridge_exit_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "historical replay bridge exit root does not match recomputed exits",
        ));
    }
    let recomputed_pftl_uniswap_receipt_root = plan
        .ledger
        .block_pftl_receipt_root()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let evidence_pftl_uniswap_receipt_root = historical_replay
        .map(|replay| replay.pftl_uniswap_receipt_root.clone())
        .unwrap_or_else(|| recomputed_pftl_uniswap_receipt_root.clone());
    if historical_replay.is_some()
        && evidence_pftl_uniswap_receipt_root != recomputed_pftl_uniswap_receipt_root
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "historical replay PFTL-Uniswap receipt root does not match recomputed receipts",
        ));
    }

    let recomputed_external_lane_export_root = external_lane_export_root_for_block(
        plan.genesis,
        plan.governance,
        plan.ledger,
        plan.batch_receipts,
        height,
    )?;
    let evidence_external_lane_export_root = historical_replay
        .map(|replay| replay.external_lane_export_root.clone())
        .unwrap_or_else(|| recomputed_external_lane_export_root.clone());
    if historical_replay.is_some()
        && evidence_external_lane_export_root != recomputed_external_lane_export_root
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "historical replay external lane export root does not match recomputed exports",
        ));
    }

    // The block time and late votes are the proposer's choice: a replayed
    // block carries them in its header, a certified block in its certificate
    // file (signed through the certificate's votes), and a block this node
    // certifies alone takes its own clock and carries no late votes.
    let (block_time_ms, late_votes) = if let Some(replay) = historical_replay {
        (
            replay.block.header.block_time_ms,
            replay.block.header.late_votes.clone(),
        )
    } else if let Some(certificate) = plan.external_certificate {
        (certificate.block_time_ms, certificate.late_votes.clone())
    } else if postfiat_types::block_clock_active_at(plan.genesis, height) {
        (Some(crate::block_clock::unix_now_ms()), Vec::new())
    } else {
        (None, Vec::new())
    };
    crate::block_clock::validate_block_clock_presence(
        plan.genesis,
        height,
        block_time_ms,
        &late_votes,
    )?;
    let block_evidence = BlockEvidence {
        height,
        view,
        parent_hash: &parent_hash,
        proposer: &proposer,
        batch_kind: plan.batch_kind,
        batch_id: plan.batch_id,
        state_root: evidence_state_root.as_str(),
        bridge_exit_root: evidence_bridge_exit_root.as_deref(),
        pftl_uniswap_receipt_root: evidence_pftl_uniswap_receipt_root.as_deref(),
        external_lane_export_root: evidence_external_lane_export_root.as_deref(),
        time_and_late_votes_root: optional_time_and_late_votes_root(block_time_ms, &late_votes),
        receipt_ids: &receipt_ids,
        fastpay_pre_state_effects: plan.fastpay_pre_state_effects,
    };
    let stage_start = std::time::Instant::now();
    let expected_proposal_hash =
        block_proposal_hash_from_evidence(plan.genesis, &block_evidence, &payload_hash)?;
    timings.proposal_hash_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let (certificate_id, certificate) =
        if let Some(external_certificate) = plan.external_certificate {
            let registry = plan.external_validator_registry.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "external block certificate requires validator registry",
                )
            })?;
            let compact_committee;
            let (validators, registry) = if plan.genesis.compact_votes_at(height) {
                compact_committee = consensus_artifacts::vote_registry_at(
                    plan.genesis,
                    plan.governance,
                    registry,
                    height,
                )?;
                (compact_committee.0.as_slice(), &compact_committee.1)
            } else {
                (plan.certificate_validators, registry)
            };
            if plan.external_certificate_preverified {
                verify_preverified_external_block_certificate_timed(
                    plan.genesis,
                    &block_evidence,
                    external_certificate,
                    Some(&expected_proposal_hash),
                    registry,
                    validators,
                    Some(&mut timings),
                )?
            } else {
                verify_external_block_certificate_timed(
                    plan.genesis,
                    &block_evidence,
                    external_certificate,
                    Some(&expected_proposal_hash),
                    registry,
                    validators,
                    Some(&mut timings),
                )?
            }
        } else {
            let validator_keys = plan.validator_keys.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "local block certificate signing requires validator keys",
                )
            })?;
            let local_signing_start = std::time::Instant::now();
            let certificate = block_certificate(
                plan.genesis,
                &block_evidence,
                validator_keys,
                plan.certificate_validators,
            )?;
            timings.certificate_local_signing_ms = apply_batch_elapsed_ms(local_signing_start);
            certificate
        };
    timings.certificate_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let consensus_v2_commit = plan
        .external_certificate
        .and_then(|certificate| certificate.consensus_v2_commit.clone());
    let block_hash = if consensus_v2_active_at(plan.genesis, height) {
        let commit = consensus_v2_commit.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 activation requires committed precommit QC in block header",
            )
        })?;
        let expected_parent = if height == 1 && parent_hash == "genesis" {
            consensus_v2_genesis_parent_id(&commit.proposal.domain).map_err(invalid_data)?
        } else {
            parent_hash.clone()
        };
        if commit.proposal.round.height != height
            || commit.proposal.round.view != view
            || commit.proposal.proposer != proposer
            || commit.proposal.block.parent_block_id != expected_parent
            || commit.proposal.block.payload_hash
                != crate::consensus_v2_finality::finality_payload_commitment(
                    plan.genesis,
                    &payload_hash,
                    block_evidence.receipt_ids,
                    block_evidence.fastpay_pre_state_effects,
                )?
            || commit.proposal.block.state_root != evidence_state_root
            || commit.proposal.block.bridge_exit_root != evidence_bridge_exit_root
            || commit.proposal.block.pftl_uniswap_receipt_root != evidence_pftl_uniswap_receipt_root
            || commit.proposal.block.external_lane_export_root != evidence_external_lane_export_root
            || commit.proposal.block.time_and_late_votes_root
                != block_evidence.time_and_late_votes_root
            || commit.precommit_qc.phase != postfiat_types::ConsensusV2Phase::Precommit
            || commit.precommit_qc.block.as_ref() != Some(&commit.proposal.block)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 commit does not match prepared block",
            ));
        }
        commit.proposal.block.block_id.clone()
    } else {
        if consensus_v2_commit.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 commit present before activation",
            ));
        }
        block_hash(plan.genesis, &block_evidence, &certificate_id)?
    };
    timings.block_hash_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let block = BlockRecord {
        header: BlockHeader {
            height,
            view,
            parent_hash,
            proposer,
            batch_kind: plan.batch_kind.to_string(),
            batch_id: plan.batch_id.to_string(),
            state_root: evidence_state_root,
            bridge_exit_root: evidence_bridge_exit_root,
            pftl_uniswap_receipt_root: evidence_pftl_uniswap_receipt_root,
            external_lane_export_root: evidence_external_lane_export_root,
            block_time_ms,
            late_votes,
            receipt_count: receipt_ids.len() as u64,
            certificate_id,
            certificate,
            consensus_v2_commit,
            block_hash,
        },
        receipt_ids,
        fastpay_pre_state_effects: plan.fastpay_pre_state_effects.to_vec(),
    };
    timings.block_push_ms = apply_batch_elapsed_ms(stage_start);
    timings.total_ms = apply_batch_elapsed_ms(total_start);

    Ok(OrderedCommitWithTimings {
        artifacts: OrderedCommitArtifacts {
            height,
            receipt_delta,
            ordered_batch_id: plan.batch_id.to_string(),
            archive_entry,
            block,
        },
        timings,
    })
}

pub(super) fn write_ordered_commit_with_journal_locked(
    store: &NodeStore,
    commit_lock: &StorageMutationLock,
    write: OrderedCommitWrite,
) -> io::Result<()> {
    write_ordered_commit_with_journal_timed_locked(store, commit_lock, write).map(|_| ())
}

pub(super) fn verify_storage_commitment_action_readiness(
    store: &NodeStore,
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    chain_tip: &ChainTipState,
) -> io::Result<()> {
    let Some(activation) = batch.storage_commitment_activations.first() else {
        return Ok(());
    };
    if activation.pre_activation_finalized_height != chain_tip.height
        || activation.pre_activation_block_hash != chain_tip.block_hash
        || activation.pre_activation_state_root != chain_tip.state_root
        || activation.pre_activation_ordered_count != chain_tip.ordered_batch_count
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_frozen_prefix_mismatch: activation record does not bind the current certified tip",
        ));
    }
    let ordered_batches = store.read_ordered_batches()?;
    if ordered_batches.len() as u64 != chain_tip.ordered_batch_count {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_legacy_ordered_count_mismatch: legacy ordered history does not match the certified tip",
        ));
    }
    let mut legacy_commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
        &genesis.chain_id,
        &genesis_hash(genesis),
        genesis.protocol_version,
    )?;
    for batch_id in &ordered_batches {
        legacy_commitment = legacy_commitment.append(batch_id)?;
    }
    if legacy_commitment.count != activation.pre_activation_ordered_count
        || legacy_commitment.accumulator != activation.pre_activation_ordered_accumulator
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_legacy_accumulator_mismatch: frozen ordered accumulator does not match legacy history",
        ));
    }
    if !store.transactional_storage_configured()? {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "storage_activation_store_missing: migrated transactional store is not configured",
        ));
    }
    let expected_retained_receipt_count = store.read_blocks()?.blocks.iter().try_fold(
        0_u64,
        |count, block| {
            count
                .checked_add(block.receipt_ids.len() as u64)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "storage_activation_receipt_count_overflow: retained receipt occurrences overflow u64",
                    )
                })
        },
    )?;
    let meta = store.transactional_store()?.meta()?;
    if meta.chain_id != chain_tip.chain_id
        || meta.genesis_hash != chain_tip.genesis_hash
        || meta.protocol_version != chain_tip.protocol_version
        || meta.finalized_height != chain_tip.height
        || meta.finalized_block_hash != chain_tip.block_hash
        || meta.finalized_state_root != chain_tip.state_root
        || meta.ordered_batch_count != chain_tip.ordered_batch_count
        || meta.receipt_count != expected_retained_receipt_count
        || meta.history_base_height != chain_tip.history_base_height
        || meta.ordered_history_commitment() != legacy_commitment
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_migrated_tip_mismatch: transactional store does not exactly match the frozen legacy tip",
        ));
    }
    if meta.scheduled_activation_height.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_schedule_conflict: transactional store already has an activation schedule",
        ));
    }
    if meta.last_full_verification_height != Some(chain_tip.height)
        || meta.migration_packet_root.as_deref() != Some(activation.migration_packet_root.as_str())
        || meta.verifier_version.as_deref() != Some(activation.required_verifier_version.as_str())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_activation_unverified_migration: transactional store lacks the exact full-verification and packet binding",
        ));
    }
    Ok(())
}

pub(super) fn empty_apply_batch_write_timing_report() -> ApplyBatchWriteTimingReport {
    ApplyBatchWriteTimingReport {
        schema: "postfiat-ordered-commit-write-timings-v1".to_string(),
        total_ms: 0.0,
        write_journal_ms: 0.0,
        write_ledger_ms: 0.0,
        write_governance_ms: 0.0,
        write_shielded_ms: 0.0,
        write_bridge_ms: 0.0,
        write_receipts_ms: 0.0,
        write_ordered_batches_ms: 0.0,
        write_batch_archive_ms: 0.0,
        write_blocks_ms: 0.0,
        write_validator_registry_ms: 0.0,
        refresh_account_tx_index_ms: 0.0,
        remove_journal_ms: 0.0,
    }
}

pub(super) fn write_ordered_commit_with_journal_timed_locked(
    store: &NodeStore,
    _commit_lock: &StorageMutationLock,
    write: OrderedCommitWrite,
) -> io::Result<ApplyBatchWriteTimingReport> {
    let total_start = std::time::Instant::now();
    let mut timings = empty_apply_batch_write_timing_report();
    let journal = ordered_commit_delta_journal(write)?;
    if let Some(state) = &journal.shielded {
        postfiat_storage::pq_pool::persist_pending(store.data_dir(), state)?;
    }

    let genesis = store.read_genesis()?;
    let backend_mode = store.storage_backend_mode()?;
    let scheduled_activation_height =
        scheduled_storage_activation_after_journal(store, &genesis, &journal)?;
    if backend_mode.is_transactional()
        && scheduled_activation_height
            .is_some_and(|activation_height| journal.height >= activation_height)
    {
        if !store.transactional_storage_configured()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "storage commitment activation requires a verified transactional store",
            ));
        }
        let stage_start = std::time::Instant::now();
        let (_, committed_tip) = apply_transactional_ordered_commit_delta(
            store,
            &genesis,
            &journal,
            scheduled_activation_height,
        )?;
        timings.write_blocks_ms = apply_batch_elapsed_ms(stage_start);
        if let Some(registry) = journal
            .validator_registry
            .as_ref()
            .filter(|_| genesis.ledger_engine_activation_height.is_none())
        {
            // This file is a compatibility mirror for legacy operator
            // commands. The authenticated transactional value committed above
            // is the durable authority after activation.
            let stage_start = std::time::Instant::now();
            write_validator_registry_file(
                &store.data_dir().join(VALIDATOR_REGISTRY_FILE),
                registry,
            )?;
            timings.write_validator_registry_ms = apply_batch_elapsed_ms(stage_start);
        }
        let stage_start = std::time::Instant::now();
        crate::prune_kept_votes(store.data_dir(), journal.height, &genesis);
        append_account_tx_index_after_durable_commit(store, &genesis, &journal);
        super::private_pool_snapshot_points::record_snapshot_point_after_durable_commit(
            store,
            &genesis,
            &journal,
            Some(&committed_tip),
        );
        timings.refresh_account_tx_index_ms = apply_batch_elapsed_ms(stage_start);
        timings.total_ms = apply_batch_elapsed_ms(total_start);
        return Ok(timings);
    }

    let stage_start = std::time::Instant::now();
    store.write_ordered_commit_journal(&journal)?;
    crate::crash_injection::cut("C6b-journal", store.data_dir(), Some(journal.height), None);
    timings.write_journal_ms = apply_batch_elapsed_ms(stage_start);

    apply_ordered_commit_delta_journal_timed(store, &journal, &mut timings, false)?;

    if backend_mode.is_transactional() && store.transactional_storage_configured()? {
        let stage_start = std::time::Instant::now();
        apply_transactional_ordered_commit_delta(
            store,
            &genesis,
            &journal,
            scheduled_activation_height,
        )?;
        timings.write_blocks_ms += apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    store.remove_ordered_commit_journal()?;
    timings.remove_journal_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    crate::prune_kept_votes(store.data_dir(), journal.height, &genesis);
    append_account_tx_index_after_durable_commit(store, &genesis, &journal);
    super::private_pool_snapshot_points::record_snapshot_point_after_durable_commit(
        store, &genesis, &journal, None,
    );
    timings.refresh_account_tx_index_ms = apply_batch_elapsed_ms(stage_start);
    timings.total_ms = apply_batch_elapsed_ms(total_start);
    Ok(timings)
}

/// The account history index follows the chain: after the block, its archive
/// entry and its receipts are durable, its `account_tx` rows are appended to
/// the disk index. The index is a rebuildable operator cache, never consensus
/// state, so a failed append never fails the commit; it leaves the index
/// behind, which `account_tx_index_status` reports and `account_tx` answers
/// with the archive scan until `account-tx-index-build` catches it up.
fn append_account_tx_index_after_durable_commit(
    store: &NodeStore,
    genesis: &Genesis,
    journal: &OrderedCommitDeltaJournal,
) {
    if let Err(error) = append_account_tx_index_after_commit(
        store,
        genesis,
        &journal.block,
        &journal.archive_entry,
        &journal.receipt_delta,
    ) {
        eprintln!(
            "account_tx index left behind at height {}: {error}",
            journal.height
        );
    }
}

fn scheduled_storage_activation_after_journal(
    store: &NodeStore,
    genesis: &Genesis,
    journal: &OrderedCommitDeltaJournal,
) -> io::Result<Option<u64>> {
    if let Some(height) = genesis.ordered_history_v2_activation_height {
        return Ok(Some(height));
    }
    match journal.governance.as_ref() {
        Some(governance) => Ok(governance.storage_commitment_activation_height()),
        None => Ok(store
            .read_governance()?
            .storage_commitment_activation_height()),
    }
}

pub(super) fn apply_transactional_ordered_commit_delta(
    store: &NodeStore,
    genesis: &Genesis,
    journal: &OrderedCommitDeltaJournal,
    scheduled_activation_height: Option<u64>,
) -> io::Result<(postfiat_storage::CommitOutcome, ChainTipState)> {
    let transactional = store.transactional_store()?;
    let meta = transactional.meta()?;
    let expected_tip = meta.chain_tip(CHAIN_TIP_SCHEMA);
    let new_tip = chain_tip_after_delta(&expected_tip, journal)?;
    let ordered_history = meta
        .ordered_history_commitment()
        .append(&journal.ordered_batch_id)?;
    let registry_bytes = journal
        .validator_registry
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()
        .map_err(invalid_data)?;
    let additional = registry_bytes
        .map(
            |canonical_bytes| postfiat_storage::transactional::NamedStateValue {
                domain: "validator_registry".to_owned(),
                canonical_bytes,
            },
        )
        .into_iter()
        .collect::<Vec<_>>();
    // No read summary while the tip moves: readers fall back to the store
    // until this commit's summary and tip sidecar are both written. A summary
    // that cannot be removed would stay matched with the old tip sidecar and
    // be answered for the old tip, so the transactional database commit does
    // not start (on the journal path the block is already journaled and in
    // the legacy store).
    crate::rpc_read_summary::remove_rpc_read_summary(store.data_dir()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("the transactional database commit did not start: {error}"),
        )
    })?;
    crate::crash_injection::cut("C6a-pre", store.data_dir(), Some(journal.height), None);
    #[cfg(all(test, feature = "keyed-ledger"))]
    if genesis.ledger_engine_activation_height.is_some() {
        crate::keyed_ledger::runtime::crash_boundary();
    }
    #[cfg(feature = "keyed-ledger")]
    let redo = if genesis.ledger_engine_activation_height.is_some() {
        crate::keyed_ledger::runtime::prepare_commit(store, genesis, journal)?
    } else {
        Vec::new()
    };
    #[cfg(not(feature = "keyed-ledger"))]
    let redo = Vec::new();
    let (outcome, encoded_ledger) = crate::block_state_work::with_prepared_ledger(|prepared| {
        let commit = postfiat_storage::CommitFinalizedBlock {
            expected_tip: &expected_tip,
            new_tip: &new_tip,
            block: &journal.block,
            receipts: &journal.receipt_delta,
            archive_entry: &journal.archive_entry,
            batch_id: &journal.ordered_batch_id,
            ordered_history: &ordered_history,
            current_state: postfiat_storage::CurrentStateUpdate {
                ledger: journal
                    .ledger
                    .as_ref()
                    .filter(|_| genesis.ledger_engine_activation_height.is_none()),
                governance: journal.governance.as_ref(),
                shielded: journal.shielded.as_ref(),
                bridge: journal.bridge.as_ref(),
                node_state: None,
                additional: &additional,
            },
            scheduled_activation_height,
            allow_legacy_receipt_id_mismatch: false,
        };
        if genesis.ledger_engine_activation_height.is_some() {
            transactional
                .commit_engine_domains(commit, &redo)
                .map(|outcome| (outcome, None))
        } else {
            // Exercise a process death with the block and receipt staged in
            // redb, immediately before the transaction's atomic commit.
            #[cfg(all(debug_assertions, target_os = "linux"))]
            if std::env::var("POSTFIAT_CRASH_CASE").as_deref() == Ok("A2-staged") {
                return transactional
                    .commit_finalized_block_with_precommit_hook(commit, || {
                        crate::crash_injection::cut(
                            "A2-staged",
                            store.data_dir(),
                            Some(journal.height),
                            None,
                        );
                        Ok(())
                    })
                    .map(|outcome| (outcome, None));
            }
            transactional.commit_with_encoded_ledger(commit, prepared)
        }
    })
    .map_err(io::Error::from)?;
    #[cfg(target_os = "linux")]
    transactional.notify_after_commit_close(store.data_dir());
    crate::crash_injection::cut("C6a-post", store.data_dir(), Some(journal.height), None);
    crate::crash_injection::cut(
        "C6a-post-missing",
        store.data_dir(),
        Some(journal.height),
        None,
    );
    #[cfg(feature = "keyed-ledger")]
    if genesis.ledger_engine_activation_height.is_some() {
        #[cfg(test)]
        crate::keyed_ledger::runtime::crash_boundary();
        #[cfg(test)]
        crate::keyed_ledger::runtime::checkpoint_race_test::after_domains(store)?;
        let ledger = crate::keyed_ledger::runtime::commit_parent(store, genesis)?;
        #[cfg(test)]
        crate::keyed_ledger::runtime::crash_boundary();
        let meta = transactional.meta()?;
        crate::fastpay_recovery_node::prune_fastpay_speculative_wal_after_block_commit(
            store.data_dir(),
            &transactional,
            meta.finalized_height,
            &ledger,
        )?;
        let db_path = transactional.database_path().to_path_buf();
        drop(transactional);
        let _ = crate::fastpay_recovery_node::write_chain_tip_generation_sidecar(
            store.data_dir(),
            &meta,
            &db_path,
        );
        crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
        return Ok((outcome, new_tip));
    }
    if let Ok(updated_meta) = transactional.meta() {
        let snapshot_ledger = match journal.ledger.as_ref() {
            Some(ledger) => Some(std::borrow::Cow::Borrowed(ledger)),
            None => transactional
                .shared_ledger()
                .ok()
                .flatten()
                .map(|ledger| std::borrow::Cow::Owned(std::sync::Arc::unwrap_or_clone(ledger))),
        };
        if let Some(ledger) = snapshot_ledger {
            let _ = crate::fastpay_recovery_node::prune_fastpay_speculative_wal_after_block_commit(
                store.data_dir(),
                &transactional,
                updated_meta.finalized_height,
                ledger.as_ref(),
            );
            let base_pending_unanchored_count =
                fastpay_pre_state_effects_for_next_block(store, ledger.as_ref())
                    .map(|effects| effects.len())
                    .unwrap_or(0);
            let sidecar_encoding = encoded_ledger.or_else(|| {
                crate::block_state_work::with_prepared_ledger(|prepared| {
                    prepared.and_then(|p| p.encoding_for(ledger.as_ref()))
                })
            });
            use crate::fastpay_recovery_node::SidecarLedger;
            let sidecar_ledger = match sidecar_encoding.as_deref() {
                Some(raw) => SidecarLedger::Encoded(raw),
                None => SidecarLedger::Decoded(ledger.as_ref()),
            };
            let governance = match journal.governance.as_ref() {
                Some(governance) => Some(std::borrow::Cow::Borrowed(governance)),
                None => transactional
                    .governance()
                    .ok()
                    .flatten()
                    .map(std::borrow::Cow::Owned),
            };
            if let Some(governance) = governance {
                let _ = crate::fastpay_recovery_node::write_fastpay_ledger_snapshot_sidecar(
                    store.data_dir(),
                    &updated_meta,
                    sidecar_ledger,
                    genesis,
                    governance.as_ref(),
                    base_pending_unanchored_count,
                );
                crate::rpc_read_summary::write_rpc_read_summary(
                    store,
                    genesis,
                    &updated_meta,
                    transactional.database_path(),
                    journal.block.header.block_time_ms,
                    ledger.as_ref(),
                    governance.as_ref(),
                    journal.validator_registry.as_ref(),
                );
            }
        }
        let db_path = transactional.database_path().to_path_buf();
        drop(transactional);
        let _ = crate::fastpay_recovery_node::write_chain_tip_generation_sidecar(
            store.data_dir(),
            &updated_meta,
            &db_path,
        );
        crate::crash_injection::cut("A2-tip", store.data_dir(), Some(journal.height), None);
        // Debug-only contention fixture for the four-validator receipt benchmark.
        crate::crash_injection::barrier("receipt_lease");
    }
    crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
    Ok((outcome, new_tip))
}

pub(super) fn ordered_commit_delta_journal(
    write: OrderedCommitWrite,
) -> io::Result<OrderedCommitDeltaJournal> {
    let block = write.commit.block;
    if block.header.batch_id.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "committed block has empty batch id",
        ));
    }
    if write.commit.ordered_batch_id != block.header.batch_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ordered batch tail does not match committed block batch `{}`",
                block.header.batch_id
            ),
        ));
    }
    if write.commit.archive_entry.batch_kind != block.header.batch_kind
        || write.commit.archive_entry.batch_id != block.header.batch_id
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "commit archive entry does not match committed block",
        ));
    }
    let receipt_delta = receipts_for_block(&write.commit.receipt_delta, &block.receipt_ids)?;
    Ok(OrderedCommitDeltaJournal {
        schema: "postfiat-ordered-commit-delta-journal-v1".to_string(),
        height: write.commit.height,
        ledger: write.ledger,
        governance: write.governance,
        shielded: write.shielded,
        bridge: write.bridge,
        receipt_delta,
        ordered_batch_id: write.commit.ordered_batch_id,
        archive_entry: write.commit.archive_entry,
        block,
        validator_registry: write.validator_registry,
    })
}

pub(super) fn receipts_for_block(
    receipts: &[Receipt],
    receipt_ids: &[String],
) -> io::Result<Vec<Receipt>> {
    let mut seen = BTreeSet::new();
    let mut receipt_delta = Vec::with_capacity(receipt_ids.len());
    for receipt_id in receipt_ids {
        if !seen.insert(receipt_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("committed block has duplicate receipt id `{receipt_id}`"),
            ));
        }
        let receipt = receipts
            .iter()
            .rev()
            .find(|receipt| &receipt.tx_id == receipt_id)
            .cloned()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("missing receipt `{receipt_id}` for committed block"),
                )
            })?;
        receipt_delta.push(receipt);
    }
    Ok(receipt_delta)
}

pub(super) fn recover_ordered_commit_journal(store: &NodeStore) -> io::Result<()> {
    // Without a journal there is nothing to replay, so do not open the redb writer.
    // The locked function re-reads the journal under the commit lock.
    let Some(raw) = store.read_ordered_commit_journal_raw()? else {
        return Ok(());
    };
    // A malformed journal fails here with its own error, before any open.
    let schema: StoredOrderedCommitJournalSchema =
        serde_json::from_str(&raw).map_err(invalid_data)?;
    // Redb before commit lock, where the locked function opens it: the lease
    // in a transactional mode, and for a delta journal the store that
    // `transactional_storage_configured` opens in any mode, where the lease is
    // `None`. Released after the lock.
    let _store_lease = match store.transactional_store_lease()? {
        Some(lease) => Some(lease),
        None if schema.schema == "postfiat-ordered-commit-delta-journal-v1" => {
            store.configured_transactional_store()?
        }
        None => None,
    };
    let commit_lock = store.lock_ordered_commit()?;
    recover_ordered_commit_journal_locked(store, &commit_lock)
}

pub(super) fn recover_ordered_commit_journal_locked(
    store: &NodeStore,
    _commit_lock: &StorageMutationLock,
) -> io::Result<()> {
    let Some(raw) = store.read_ordered_commit_journal_raw()? else {
        return Ok(());
    };
    let schema: StoredOrderedCommitJournalSchema =
        serde_json::from_str(&raw).map_err(invalid_data)?;
    let journal = match schema.schema.as_str() {
        "postfiat-ordered-commit-delta-journal-v1" => {
            StoredOrderedCommitJournal::Delta(serde_json::from_str(&raw).map_err(invalid_data)?)
        }
        "postfiat-ordered-commit-journal-v1" => {
            StoredOrderedCommitJournal::Full(serde_json::from_str(&raw).map_err(invalid_data)?)
        }
        unsupported => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported ordered commit journal schema `{unsupported}`"),
            ));
        }
    };
    match &journal {
        StoredOrderedCommitJournal::Delta(journal) => {
            let genesis = store.read_genesis()?;
            let backend_mode = store.storage_backend_mode()?;
            let scheduled_activation_height =
                scheduled_storage_activation_after_journal(store, &genesis, journal)?;
            let transactional_configured = store.transactional_storage_configured()?;
            let storage_commitment_active = scheduled_activation_height
                .is_some_and(|activation_height| journal.height >= activation_height);

            if storage_commitment_active && backend_mode.is_transactional() {
                if !transactional_configured {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "storage commitment activation requires a verified transactional store",
                    ));
                }
            } else {
                apply_ordered_commit_delta_journal(store, journal)?;
            }

            if backend_mode.is_transactional() && transactional_configured {
                let genesis = store.read_genesis()?;
                apply_transactional_ordered_commit_delta(
                    store,
                    &genesis,
                    journal,
                    scheduled_activation_height,
                )?;
            }
        }
        StoredOrderedCommitJournal::Full(journal) => {
            if store.storage_backend_mode()?.is_transactional()
                && store.transactional_storage_configured()?
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "legacy full ordered commit journal cannot be recovered while transactional storage is configured",
                ));
            }
            apply_ordered_commit_journal(store, journal)?;
        }
    }
    store.remove_ordered_commit_journal()?;
    if let StoredOrderedCommitJournal::Full(full) = &journal {
        crate::prune_kept_votes(store.data_dir(), full.height, &store.read_genesis()?);
    }
    if let StoredOrderedCommitJournal::Delta(journal) = &journal {
        // The recovered block is durable now; the append is a no-op when the
        // index already ends at it.
        let genesis = store.read_genesis()?;
        crate::prune_kept_votes(store.data_dir(), journal.height, &genesis);
        append_account_tx_index_after_durable_commit(store, &genesis, journal);
        super::private_pool_snapshot_points::record_snapshot_point_after_durable_commit(
            store, &genesis, journal, None,
        );
    }
    Ok(())
}

pub(super) fn apply_ordered_commit_journal(
    store: &NodeStore,
    journal: &OrderedCommitJournal,
) -> io::Result<()> {
    let mut timings = empty_apply_batch_write_timing_report();
    apply_ordered_commit_journal_timed(store, journal, &mut timings)
}

pub(super) fn apply_ordered_commit_journal_timed(
    store: &NodeStore,
    journal: &OrderedCommitJournal,
    timings: &mut ApplyBatchWriteTimingReport,
) -> io::Result<()> {
    if journal.schema != "postfiat-ordered-commit-journal-v1" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported ordered commit journal schema `{}`",
                journal.schema
            ),
        ));
    }
    if let Some(ledger) = journal.ledger.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_ledger(ledger)?;
        crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
        timings.write_ledger_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(governance) = journal.governance.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_governance(governance)?;
        timings.write_governance_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(shielded) = journal.shielded.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_shielded(shielded)?;
        timings.write_shielded_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(bridge) = journal.bridge.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_bridge(bridge)?;
        timings.write_bridge_ms = apply_batch_elapsed_ms(stage_start);
    }
    let stage_start = std::time::Instant::now();
    store.write_receipts(&journal.receipts)?;
    timings.write_receipts_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    store.write_ordered_batches(&journal.ordered_batches)?;
    timings.write_ordered_batches_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    store.write_batch_archive(&journal.archive)?;
    timings.write_batch_archive_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    store.write_blocks(&journal.blocks)?;
    timings.write_blocks_ms = apply_batch_elapsed_ms(stage_start);

    if let Some(registry) = journal.validator_registry.as_ref() {
        let stage_start = std::time::Instant::now();
        write_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE), registry)?;
        timings.write_validator_registry_ms = apply_batch_elapsed_ms(stage_start);
    }
    // The account history index is a rebuildable operator cache, not consensus
    // state. It is not touched while the journal is applied; the caller appends
    // the block to the disk index once the commit is durable.
    timings.refresh_account_tx_index_ms = 0.0;
    Ok(())
}

pub(super) fn apply_ordered_commit_delta_journal(
    store: &NodeStore,
    journal: &OrderedCommitDeltaJournal,
) -> io::Result<()> {
    let mut timings = empty_apply_batch_write_timing_report();
    apply_ordered_commit_delta_journal_timed(store, journal, &mut timings, true)
}

// Only recovery can encounter durable history ahead of the published tip.
// Check every log before writing anything so a conflict leaves the prefix intact.
#[derive(Default)]
struct ExistingSuffix<'a> {
    receipts: HashSet<&'a str>,
    ordered_batch: bool,
    archive: bool,
    block: bool,
}

fn existing_commit_suffix<'a>(
    store: &NodeStore,
    journal: &'a OrderedCommitDeltaJournal,
) -> io::Result<ExistingSuffix<'a>> {
    // Repair any crash suffix (synced record ahead of `.head` or torn tail)
    // before authenticated reads inspect the logs.
    store.repair_jsonl_crash_tails()?;
    let mut suffix = ExistingSuffix::default();
    let receipts = store.read_receipts()?;
    let blocks = store.read_blocks()?.blocks;
    let by_id: HashMap<_, _> = receipts.iter().map(|r| (&r.tx_id, r)).collect();
    // If the same tx_id appears twice in one journal (e.g. rejected-then-accepted),
    // compare against its final receipt so an already-accepted row is recognized as
    // complete rather than conflicting with the earlier rejected entry.
    let mut final_by_id: HashMap<&str, &Receipt> = HashMap::new();
    for receipt in &journal.receipt_delta {
        final_by_id.insert(receipt.tx_id.as_str(), receipt);
    }
    for (tx_id, final_receipt) in final_by_id {
        if let Some(&existing) = by_id.get(&tx_id.to_string()) {
            // Each independently signed duplicate has the same ID and result.
            // Match the occurrence for this block, even after a crash between
            // appending its receipt and advancing the tip.
            if final_receipt.code == "duplicate_amendment" {
                let mut count = 0usize;
                let mut has_accepted = false;
                for receipt in receipts.iter().filter(|r| r.tx_id == tx_id) {
                    count += 1;
                    has_accepted |=
                        postfiat_storage::rejected_amendment_replay(receipt, final_receipt);
                }
                if has_accepted {
                    let prior = blocks
                        .iter()
                        .filter(|b| b.header.height < journal.height)
                        .flat_map(|b| &b.receipt_ids)
                        .filter(|id| *id == tx_id)
                        .count();
                    if count == prior {
                        continue;
                    }
                }
            }
            if existing == final_receipt {
                suffix.receipts.insert(tx_id);
            } else if existing.accepted || !final_receipt.accepted {
                return Err(invalid_data(format!("conflicting journal receipt {tx_id}")));
            }
        }
    }
    let batches = store.read_ordered_batches()?;
    suffix.ordered_batch = batches.last() == Some(&journal.ordered_batch_id);
    if !suffix.ordered_batch && batches.contains(&journal.ordered_batch_id) {
        return Err(invalid_data("journal batch already present out of order"));
    }
    let archive = store.read_batch_archive()?;
    let entry = &journal.archive_entry;
    if let Some(existing) = archive.find(&entry.batch_kind, &entry.batch_id) {
        if existing != entry {
            return Err(invalid_data("conflicting journal archive entry"));
        }
        suffix.archive = true;
    }
    for block in blocks {
        if block.header.height == journal.height {
            if block != journal.block {
                return Err(invalid_data("conflicting journal block at same height"));
            }
            suffix.block = true;
        } else if block.header.height > journal.height {
            return Err(invalid_data(
                "existing block log is ahead of commit journal",
            ));
        }
    }
    Ok(suffix)
}

pub(super) fn apply_ordered_commit_delta_journal_timed(
    store: &NodeStore,
    journal: &OrderedCommitDeltaJournal,
    timings: &mut ApplyBatchWriteTimingReport,
    check_existing_suffix: bool,
) -> io::Result<()> {
    if journal.schema != "postfiat-ordered-commit-delta-journal-v1" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported ordered commit delta journal schema `{}`",
                journal.schema
            ),
        ));
    }
    if journal.height != journal.block.header.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ordered commit delta journal height {} does not match block height {}",
                journal.height, journal.block.header.height
            ),
        ));
    }
    if journal.ordered_batch_id != journal.block.header.batch_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ordered commit delta journal batch `{}` does not match block batch `{}`",
                journal.ordered_batch_id, journal.block.header.batch_id
            ),
        ));
    }
    if journal.archive_entry.batch_kind != journal.block.header.batch_kind
        || journal.archive_entry.batch_id != journal.block.header.batch_id
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ordered commit delta journal archive entry does not match block batch",
        ));
    }
    if journal.receipt_delta.len() != journal.block.receipt_ids.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ordered commit delta journal receipt count does not match block receipt ids",
        ));
    }
    for (receipt, receipt_id) in journal.receipt_delta.iter().zip(&journal.block.receipt_ids) {
        if &receipt.tx_id != receipt_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "ordered commit delta journal receipt `{}` does not match block receipt `{receipt_id}`",
                    receipt.tx_id
                ),
            ));
        }
    }

    let genesis = store.read_genesis()?;
    let backend_mode = store.storage_backend_mode()?;
    let bounded_index_active = backend_mode == postfiat_storage::StorageBackendMode::BoundedJsonl
        && scheduled_storage_activation_after_journal(store, &genesis, journal)?
            .is_some_and(|activation_height| journal.height >= activation_height);
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
    let already_committed = journal.block.header.height == chain_tip.height
        && journal.block.header.block_hash == chain_tip.block_hash;
    if journal.block.header.height <= chain_tip.height && !already_committed {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ordered commit delta block height {} conflicts with local tip height {}",
                journal.block.header.height, chain_tip.height
            ),
        ));
    }
    if !already_committed {
        let expected_height = chain_tip
            .height
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
        if journal.block.header.height != expected_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "ordered commit delta block height {} does not extend local tip {}",
                    journal.block.header.height, chain_tip.height
                ),
            ));
        }
        if journal.block.header.parent_hash != chain_tip.block_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "ordered commit delta parent hash `{}` does not match local tip `{}`",
                    journal.block.header.parent_hash, chain_tip.block_hash
                ),
            ));
        }
    }

    let suffix = (check_existing_suffix && !already_committed)
        .then(|| existing_commit_suffix(store, journal))
        .transpose()?;

    if let Some(ledger) = journal.ledger.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_ledger(ledger)?;
        crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
        if !check_existing_suffix {
            crate::crash_injection::cut("C6b-state", store.data_dir(), Some(journal.height), None);
        }
        timings.write_ledger_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(governance) = journal.governance.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_governance(governance)?;
        timings.write_governance_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(shielded) = journal.shielded.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_shielded(shielded)?;
        timings.write_shielded_ms = apply_batch_elapsed_ms(stage_start);
    }
    if let Some(bridge) = journal.bridge.as_ref() {
        let stage_start = std::time::Instant::now();
        store.write_bridge(bridge)?;
        timings.write_bridge_ms = apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    if !already_committed {
        for receipt in &journal.receipt_delta {
            if !suffix
                .as_ref()
                .is_some_and(|s| s.receipts.contains(receipt.tx_id.as_str()))
            {
                store.append_receipt_record(receipt)?;
            }
        }
    }
    timings.write_receipts_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    if !already_committed {
        if !suffix.as_ref().is_some_and(|s| s.ordered_batch) {
            store.append_ordered_batch_record(&journal.ordered_batch_id)?;
        }
        if bounded_index_active {
            let commitment =
                store.append_ordered_history_index_record(&journal.ordered_batch_id)?;
            let expected_count = chain_tip
                .ordered_batch_count
                .checked_add(1)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "ordered batch count overflow")
                })?;
            if commitment.count != expected_count {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ordered-history index count does not match the commit journal",
                ));
            }
        }
    }
    timings.write_ordered_batches_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    if !already_committed && !suffix.as_ref().is_some_and(|s| s.archive) {
        store.append_batch_archive_entry(journal.archive_entry.clone())?;
        if !check_existing_suffix {
            crate::crash_injection::cut(
                "C6b-history",
                store.data_dir(),
                Some(journal.height),
                None,
            );
        }
    }
    timings.write_batch_archive_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let committed_tip = if !already_committed {
        if !suffix.as_ref().is_some_and(|s| s.block) {
            store.append_block_record(&journal.block)?;
        }
        let next_tip = chain_tip_after_delta(&chain_tip, journal)?;
        store.write_chain_tip(&next_tip)?;
        if !check_existing_suffix {
            crate::crash_injection::cut("C6b-tip", store.data_dir(), Some(journal.height), None);
        }
        next_tip
    } else {
        chain_tip.clone()
    };
    store.bind_jsonl_checkpoints_to_chain_tip(&committed_tip, &journal.block.header.parent_hash)?;
    if bounded_index_active {
        store.bind_ordered_history_index_to_chain_tip(
            &committed_tip,
            &journal.block.header.parent_hash,
        )?;
    }
    timings.write_blocks_ms = apply_batch_elapsed_ms(stage_start);

    if let Some(registry) = journal.validator_registry.as_ref() {
        let stage_start = std::time::Instant::now();
        write_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE), registry)?;
        timings.write_validator_registry_ms = apply_batch_elapsed_ms(stage_start);
    }
    // The account history index is a rebuildable operator cache, not consensus
    // state. It is not touched while the journal is applied; the caller appends
    // the block to the disk index once the commit is durable
    // (`append_account_tx_index_after_durable_commit`).
    timings.refresh_account_tx_index_ms = 0.0;
    Ok(())
}

pub(super) fn read_chain_tip_or_reconstruct_for_genesis(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<ChainTipState> {
    read_chain_tip_or_reconstruct_for_genesis_with_repair(store, genesis, true)
}

pub(super) fn read_chain_tip_or_reconstruct_for_genesis_read_only(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<ChainTipState> {
    read_chain_tip_or_reconstruct_for_genesis_with_repair(store, genesis, false)
}

fn read_chain_tip_or_reconstruct_for_genesis_with_repair(
    store: &NodeStore,
    genesis: &Genesis,
    repair: bool,
) -> io::Result<ChainTipState> {
    match store.read_chain_tip() {
        Ok(tip) => {
            validate_chain_tip_domain(&tip, genesis)?;
            let history_base_height = read_history_checkpoint_state_optional(store)?
                .map(|checkpoint| checkpoint.pruned_up_to_height)
                .unwrap_or(0);
            if tip.history_base_height == history_base_height {
                return Ok(tip);
            }
            let reconstructed = reconstruct_chain_tip_for_genesis(store, genesis)?;
            if tip.height != reconstructed.height
                || tip.block_hash != reconstructed.block_hash
                || tip.state_root != reconstructed.state_root
                || tip.ordered_batch_count != reconstructed.ordered_batch_count
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "recorded chain tip conflicts with authenticated retained history",
                ));
            }
            if repair {
                store.write_chain_tip(&reconstructed)?;
            }
            Ok(reconstructed)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let tip = reconstruct_chain_tip_for_genesis(store, genesis)?;
            if repair {
                store.write_chain_tip(&tip)?;
            }
            Ok(tip)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn validate_chain_tip_domain(tip: &ChainTipState, genesis: &Genesis) -> io::Result<()> {
    if tip.schema != CHAIN_TIP_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported chain tip schema `{}`", tip.schema),
        ));
    }
    if tip.chain_id != genesis.chain_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chain tip chain_id does not match local genesis",
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if tip.genesis_hash != expected_genesis_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chain tip genesis_hash does not match local genesis",
        ));
    }
    if tip.protocol_version != genesis.protocol_version {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chain tip protocol_version does not match local genesis",
        ));
    }
    if tip.height < tip.history_base_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chain tip height is below history base height",
        ));
    }
    Ok(())
}

pub(super) fn reconstruct_chain_tip_for_genesis(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<ChainTipState> {
    let checkpoint = read_history_checkpoint_state_optional(store)?;
    let history_base_height = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.pruned_up_to_height)
        .unwrap_or(0);
    let blocks = store.read_blocks()?;
    let ordered_batches = store.read_ordered_batches()?;
    let receipt_count = blocks.blocks.iter().try_fold(0_u64, |count, block| {
        count
            .checked_add(block.receipt_ids.len() as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "receipt count overflow"))
    })?;
    let height = history_base_height
        .checked_add(blocks.blocks.len() as u64)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "chain tip height overflow"))?;
    let block_hash = blocks
        .blocks
        .last()
        .map(|block| block.header.block_hash.clone())
        .or_else(|| {
            checkpoint
                .as_ref()
                .map(|checkpoint| checkpoint.checkpoint_block_hash.clone())
        })
        .unwrap_or_else(|| "genesis".to_string());
    let state_root = if let Some(block) = blocks.blocks.last() {
        block.header.state_root.clone()
    } else if let Some(checkpoint) = checkpoint.as_ref() {
        checkpoint.checkpoint_state_root.clone()
    } else {
        current_replicated_state_root(store, genesis)?
    };
    Ok(ChainTipState {
        schema: CHAIN_TIP_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        height,
        block_hash,
        state_root,
        ordered_batch_count: ordered_batches.len() as u64,
        receipt_count,
        history_base_height,
    })
}

pub(super) fn chain_tip_after_delta(
    previous: &ChainTipState,
    journal: &OrderedCommitDeltaJournal,
) -> io::Result<ChainTipState> {
    let receipt_count = previous
        .receipt_count
        .checked_add(journal.receipt_delta.len() as u64)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "receipt count overflow"))?;
    let ordered_batch_count = previous.ordered_batch_count.checked_add(1).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "ordered batch count overflow")
    })?;
    Ok(ChainTipState {
        schema: previous.schema.clone(),
        chain_id: previous.chain_id.clone(),
        genesis_hash: previous.genesis_hash.clone(),
        protocol_version: previous.protocol_version,
        height: journal.block.header.height,
        block_hash: journal.block.header.block_hash.clone(),
        state_root: journal.block.header.state_root.clone(),
        ordered_batch_count,
        receipt_count,
        history_base_height: previous.history_base_height,
    })
}

pub fn batch_archive_payload_hash(
    genesis: &Genesis,
    batch_kind: &str,
    batch_id: &str,
    payload_json: &str,
) -> io::Result<String> {
    // The certified batch and existing historical RPC hash both cover canonical
    // transport bytes one-to-one with the binary body. Check archive framing
    // before signing, using the fixed width of the final payload hash.
    if BatchArchiveEntry::may_contain_pq(batch_kind, payload_json) {
        let entry = BatchArchiveEntry {
            batch_kind: batch_kind.into(),
            batch_id: batch_id.into(),
            payload_hash: "0".repeat(96),
            payload_json: payload_json.into(),
        };
        entry
            .compact_pq()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    let encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        batch_kind,
        batch_id,
        payload_json,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.batch_archive_payload.v1", &encoded))
}

pub(super) struct BlockEvidence<'a> {
    pub(super) height: u64,
    pub(super) view: u64,
    pub(super) parent_hash: &'a str,
    pub(super) proposer: &'a str,
    pub(super) batch_kind: &'a str,
    pub(super) batch_id: &'a str,
    pub(super) state_root: &'a str,
    pub(super) bridge_exit_root: Option<&'a str>,
    pub(super) pftl_uniswap_receipt_root: Option<&'a str>,
    pub(super) external_lane_export_root: Option<&'a str>,
    /// `block_time_and_late_votes_root` from the block clock activation height
    /// on. Every hash and signed message below binds it when present.
    pub(super) time_and_late_votes_root: Option<String>,
    pub(super) receipt_ids: &'a [String],
    pub(super) fastpay_pre_state_effects: &'a [postfiat_types::FastPayVersionFenceV1],
}

/// The root over a block's time and late votes, or `None` for a block without
/// a time (before the block clock activation height).
pub(super) fn optional_time_and_late_votes_root(
    block_time_ms: Option<u64>,
    late_votes: &[postfiat_types::LateBlockVote],
) -> Option<String> {
    postfiat_types::block_time_and_late_votes_root_for(block_time_ms, late_votes)
}

impl<'a> BlockEvidence<'a> {
    pub(super) fn from_block(block: &'a BlockRecord) -> Self {
        Self {
            height: block.header.height,
            view: block.header.view,
            parent_hash: &block.header.parent_hash,
            proposer: &block.header.proposer,
            batch_kind: &block.header.batch_kind,
            batch_id: &block.header.batch_id,
            state_root: &block.header.state_root,
            bridge_exit_root: block.header.bridge_exit_root.as_deref(),
            pftl_uniswap_receipt_root: block.header.pftl_uniswap_receipt_root.as_deref(),
            external_lane_export_root: block.header.external_lane_export_root.as_deref(),
            time_and_late_votes_root: optional_time_and_late_votes_root(
                block.header.block_time_ms,
                &block.header.late_votes,
            ),
            receipt_ids: &block.receipt_ids,
            fastpay_pre_state_effects: &block.fastpay_pre_state_effects,
        }
    }
}

pub(super) struct OwnedBlockEvidence {
    pub(super) height: u64,
    pub(super) view: u64,
    pub(super) parent_hash: String,
    pub(super) proposer: String,
    pub(super) batch_kind: String,
    pub(super) batch_id: String,
    pub(super) state_root: String,
    pub(super) bridge_exit_root: Option<String>,
    pub(super) pftl_uniswap_receipt_root: Option<String>,
    pub(super) external_lane_export_root: Option<String>,
    pub(super) block_time_ms: Option<u64>,
    pub(super) late_votes: Vec<postfiat_types::LateBlockVote>,
    pub(super) time_and_late_votes_root: Option<String>,
    pub(super) receipt_ids: Vec<String>,
    pub(super) fastpay_pre_state_effects: Vec<postfiat_types::FastPayVersionFenceV1>,
}

#[cfg(test)]
mod profile_reader_tests {
    use super::*;

    /// Read2 F5: a proposal above 8 MiB is read with the profile limit only
    /// on a profile chain, whatever suite signed it (here the emergency
    /// suite, as after a roster switch); elsewhere the 8 MiB local file
    /// limit refuses it.
    #[test]
    fn large_profile_proposal_needs_a_profile_genesis() {
        let dir =
            std::env::temp_dir().join(format!("postfiat-proposal-reader-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("proposal.json");
        let receipt_ids = vec!["ab".repeat(48); 9 * 1024 * 1024 / 96];
        let proposal = serde_json::json!({
            "schema": "postfiat-block-proposal-v1",
            "chain_id": "c",
            "genesis_hash": "00",
            "protocol_version": 1,
            "block_height": 1,
            "parent_hash": "00",
            "batch_kind": "transparent",
            "batch_id": "b",
            "payload_hash": "00",
            "state_root": "00",
            "receipt_count": receipt_ids.len(),
            "receipt_ids": receipt_ids,
            "signature": {
                "signer": "v",
                "algorithm_id": postfiat_types::validator_profile::EMERGENCY.algorithm_id(),
                "public_key_hex": "00",
                "signature_hex": "00",
            },
        });
        std::fs::write(&path, serde_json::to_vec(&proposal).unwrap()).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > MAX_LOCAL_JSON_FILE_BYTES);
        assert!(read_block_proposal_file(&path, false).is_err());
        assert_eq!(
            read_block_proposal_file(&path, true).is_ok(),
            cfg!(feature = "new-devnet-accounts")
        );
        // A profile genesis without the compact recovery activation height
        // keeps the 8 MiB limit; with it, the profile limit.
        let mut genesis = Genesis::new("reader");
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        genesis.validator_profile = Some(postfiat_types::validator_profile::ValidatorGenesis {
            nonce_hex: String::new(),
            validators: Vec::new(),
            governance: Vec::new(),
            governance_threshold: 0,
        });
        assert!(!genesis.large_block_files());
        assert!(read_block_proposal_file(&path, genesis.large_block_files()).is_err());
        genesis.fastpay_compact_recovery_activation_height = Some(10);
        assert!(genesis.large_block_files());
        assert_eq!(
            read_block_proposal_file(&path, genesis.large_block_files()).is_ok(),
            cfg!(feature = "new-devnet-accounts")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
