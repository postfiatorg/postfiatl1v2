use super::*;
#[cfg(unix)]
use std::os::unix::fs::{symlink, PermissionsExt};

#[test]
fn init_chain_none_refuses_before_creating_data_dir() {
    let work_dir = unique_test_dir("postfiat-init-faucet-none");
    std::fs::create_dir_all(&work_dir).expect("create work_dir");
    let data_dir = work_dir.join("validator-0");

    let err = init_chain(
        InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-e2-none".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 2,
        },
        GenesisFaucetKeyTarget::None,
    )
    .expect_err("init_chain with GenesisFaucetKeyTarget::None must fail");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(
        !data_dir.exists(),
        "init_chain must not create data_dir when GenesisFaucetKeyTarget::None is refused"
    );

    let cv2_dir = work_dir.join("validator-cv2");
    let cv2_err = init_chain_consensus_v2(
        InitConsensusV2Options {
            data_dir: cv2_dir.clone(),
            chain_id: "postfiat-e2-cv2".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1,
            storage_activation_height: None,
        },
        GenesisFaucetKeyTarget::None,
    )
    .expect_err("init_chain_consensus_v2 with GenesisFaucetKeyTarget::None must fail");
    assert_eq!(cv2_err.kind(), io::ErrorKind::InvalidInput);
    assert!(
        !cv2_dir.exists(),
        "init_chain_consensus_v2 must not create data_dir on refusal"
    );

    let genesis_path = work_dir.join("genesis-input.json");
    let genesis = Genesis::try_new_with_validator_count("postfiat-e2-file", 1)
        .expect("construct genesis");
    std::fs::write(
        &genesis_path,
        serde_json::to_string_pretty(&genesis).expect("serialize genesis"),
    )
    .expect("write genesis file");
    let from_file_dir = work_dir.join("validator-from-file");
    let from_file_err = init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: from_file_dir.clone(),
            node_id: "validator-0".to_string(),
            genesis_file: genesis_path,
        },
        GenesisFaucetKeyTarget::None,
    )
    .expect_err("init_chain_from_genesis_file with GenesisFaucetKeyTarget::None must fail");
    assert_eq!(from_file_err.kind(), io::ErrorKind::InvalidInput);
    assert!(
        !from_file_dir.exists(),
        "init_chain_from_genesis_file must not create data_dir on refusal"
    );

    let _ = std::fs::remove_dir_all(&work_dir);
}

#[test]
fn init_chain_write_outside_data_dir_writes_0600_key_outside_and_not_inside() {
    let work_dir = unique_test_dir("postfiat-init-faucet-outside");
    let data_dir = work_dir.join("validator-0");
    let faucet_key_path = work_dir.join("private").join("faucet_key.json");

    init_chain(
        InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-e2-outside".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 2,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(faucet_key_path.clone()),
    )
    .expect("init_chain with WriteOutsideDataDir");

    assert!(
        std::fs::symlink_metadata(data_dir.join(FAUCET_KEY_FILE)).is_err(),
        "validator data_dir must not contain faucet_key.json"
    );
    let faucet_key = read_key_file(&faucet_key_path).expect("read outside faucet_key.json");
    let faucet_account =
        read_faucet_account_file(&data_dir.join(FAUCET_ACCOUNT_FILE)).expect("faucet_account.json");
    assert_eq!(faucet_key.address, faucet_account.address);
    assert_eq!(
        Some(faucet_key.public_key_hex),
        faucet_account.public_key_hex
    );
    let key_report = validate_local_keys(ValidatorKeysOptions {
        data_dir,
        validators: 2,
        local_only: false,
    })
    .expect("validate_local_keys without faucet_key.json");
    assert!(!key_report.faucet_key_present);
    assert!(!key_report.faucet_key_valid);
    assert!(!key_report.faucet_key_permissions_valid);
    assert_eq!(key_report.faucet_address, faucet_account.address);
    assert!(key_report.validator_keys_valid);
    assert!(key_report.validator_key_permissions_valid);
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(&faucet_key_path)
            .expect("stat faucet_key.json")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "faucet_key.json must have mode 0600");
    }

    let _ = std::fs::remove_dir_all(&work_dir);
}

#[test]
fn init_chain_write_outside_data_dir_refuses_inside_traversal_symlink_and_existing() {
    let work_dir = unique_test_dir("postfiat-init-faucet-refusals");
    std::fs::create_dir_all(&work_dir).expect("create work_dir");

    // 1. Direct path inside data_dir.
    let direct_data_dir = work_dir.join("node-direct");
    let direct_err = init_chain(
        InitOptions {
            data_dir: direct_data_dir.clone(),
            chain_id: "postfiat-e2-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(direct_data_dir.join(FAUCET_KEY_FILE)),
    )
    .expect_err("key path inside data_dir must be refused");
    assert_eq!(direct_err.kind(), io::ErrorKind::InvalidInput);
    assert!(
        !direct_data_dir.exists(),
        "data_dir must not be created on preflight refusal"
    );

    // 2. Path equal to data_dir.
    let equal_data_dir = work_dir.join("node-equal");
    let equal_err = init_chain(
        InitOptions {
            data_dir: equal_data_dir.clone(),
            chain_id: "postfiat-e2-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(equal_data_dir.clone()),
    )
    .expect_err("key path equal to data_dir must be refused");
    assert_eq!(equal_err.kind(), io::ErrorKind::InvalidInput);
    assert!(!equal_data_dir.exists());

    // 3. Traversal path ending inside data_dir.
    let traversal_data_dir = work_dir.join("node-traversal");
    let traversal_err = init_chain(
        InitOptions {
            data_dir: traversal_data_dir.clone(),
            chain_id: "postfiat-e2-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(
            traversal_data_dir
                .join("nested")
                .join("..")
                .join(FAUCET_KEY_FILE),
        ),
    )
    .expect_err("traversal path into data_dir must be refused");
    assert_eq!(traversal_err.kind(), io::ErrorKind::InvalidInput);
    assert!(!traversal_data_dir.exists());

    // 4. Symlink pointing into data_dir.
    #[cfg(unix)]
    {
        let symlink_data_dir = work_dir.join("node-symlink");
        std::fs::create_dir_all(&symlink_data_dir).expect("create empty symlink target dir");
        let symlink_alias = work_dir.join("link-to-data-dir");
        symlink(&symlink_data_dir, &symlink_alias).expect("create symlink to data_dir");
        let symlink_err = init_chain(
            InitOptions {
                data_dir: symlink_data_dir.clone(),
                chain_id: "postfiat-e2-refuse".to_string(),
                node_id: "validator-0".to_string(),
                validator_count: 1,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(symlink_alias.join(FAUCET_KEY_FILE)),
        )
        .expect_err("symlinked path resolving inside data_dir must be refused");
        assert_eq!(symlink_err.kind(), io::ErrorKind::InvalidInput);
        assert!(
            !symlink_data_dir.join(GENESIS_FILE).exists(),
            "store must not be initialized when symlinked key path lands in data_dir"
        );

        // 4b. Dangling symlink pointing to non-existent data_dir must also be refused.
        let dangling_data_dir = work_dir.join("node-dangling-target");
        let dangling_alias = work_dir.join("dangling-link-to-data-dir");
        symlink(&dangling_data_dir, &dangling_alias)
            .expect("create dangling symlink to non-existent data_dir");
        let dangling_err = init_chain(
            InitOptions {
                data_dir: dangling_data_dir.clone(),
                chain_id: "postfiat-e2-refuse".to_string(),
                node_id: "validator-0".to_string(),
                validator_count: 1,
            },
            GenesisFaucetKeyTarget::WriteOutsideDataDir(dangling_alias.join(FAUCET_KEY_FILE)),
        )
        .expect_err("dangling symlink ancestor resolving inside data_dir must be refused");
        assert_eq!(dangling_err.kind(), io::ErrorKind::InvalidInput);
        assert!(
            !dangling_data_dir.exists(),
            "data_dir must not be created when key path traverses a dangling symlink"
        );
    }

    // 4c. Non-existent ancestor of data_dir as key_path must be refused before creating data_dir.
    let ancestor_parent = work_dir.join("node-ancestor-parent");
    let ancestor_data_dir = ancestor_parent.join("validator-0");
    let ancestor_err = init_chain(
        InitOptions {
            data_dir: ancestor_data_dir.clone(),
            chain_id: "postfiat-e2-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(ancestor_parent.clone()),
    )
    .expect_err("key path that is an ancestor of data_dir must be refused");
    assert_eq!(ancestor_err.kind(), io::ErrorKind::InvalidInput);
    assert!(!ancestor_parent.exists());

    // 5. Existing output file outside data_dir.
    let existing_data_dir = work_dir.join("node-existing");
    let existing_key = work_dir.join("already-exists.json");
    std::fs::write(&existing_key, "{}\n").expect("create existing file");
    let existing_err = init_chain(
        InitOptions {
            data_dir: existing_data_dir.clone(),
            chain_id: "postfiat-e2-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(existing_key),
    )
    .expect_err("existing faucet key output must be refused");
    assert_eq!(existing_err.kind(), io::ErrorKind::AlreadyExists);
    assert!(!existing_data_dir.exists());

    let _ = std::fs::remove_dir_all(&work_dir);
}

#[test]
fn init_chain_public_account_file_accepts_public_only_and_refuses_private_or_mismatched() {
    let work_dir = unique_test_dir("postfiat-init-faucet-public-account");
    std::fs::create_dir_all(&work_dir).expect("create work_dir");
    let keypair = create_dev_key_file().expect("create keypair");

    // 1. Public-only account file with matching address succeeds.
    let public_with_addr = work_dir.join("public-with-addr.json");
    std::fs::write(
        &public_with_addr,
        serde_json::to_string_pretty(&serde_json::json!({
            "address": keypair.address,
            "public_key_hex": keypair.public_key_hex,
        }))
        .expect("serialize public account"),
    )
    .expect("write public account file");
    let data_dir = work_dir.join("node-public-addr");
    init_chain(
        InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-e2-public".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::PublicAccountFile(public_with_addr),
    )
    .expect("init_chain with public account file");
    assert!(std::fs::symlink_metadata(data_dir.join(FAUCET_KEY_FILE)).is_err());
    let faucet_account =
        read_faucet_account_file(&data_dir.join(FAUCET_ACCOUNT_FILE)).expect("faucet_account.json");
    assert_eq!(faucet_account.address, keypair.address);
    assert_eq!(
        faucet_account.public_key_hex.as_deref(),
        Some(keypair.public_key_hex.as_str())
    );

    // 2. Public-only file omitting address (with uppercase hex) derives exact address and normalizes lowercase.
    let public_only_pk = work_dir.join("public-only-pk.json");
    std::fs::write(
        &public_only_pk,
        serde_json::to_string_pretty(&serde_json::json!({
            "public_key_hex": keypair.public_key_hex.to_ascii_uppercase(),
        }))
        .expect("serialize public key only"),
    )
    .expect("write public key file");
    let derived_dir = work_dir.join("node-public-derived");
    init_chain(
        InitOptions {
            data_dir: derived_dir.clone(),
            chain_id: "postfiat-e2-public-derived".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::PublicAccountFile(public_only_pk),
    )
    .expect("init_chain with public_key_hex only");
    let derived_account = read_faucet_account_file(&derived_dir.join(FAUCET_ACCOUNT_FILE))
        .expect("derived faucet_account.json");
    assert_eq!(derived_account.address, keypair.address);
    assert_eq!(
        derived_account.public_key_hex.as_deref(),
        Some(keypair.public_key_hex.as_str())
    );

    // 3. File containing private_key_hex is refused before data_dir creation.
    let private_file = work_dir.join("has-private-key.json");
    std::fs::write(
        &private_file,
        serde_json::to_string_pretty(&keypair).expect("serialize private key file"),
    )
    .expect("write private key file");
    let refused_private_dir = work_dir.join("node-refused-private");
    let private_err = init_chain(
        InitOptions {
            data_dir: refused_private_dir.clone(),
            chain_id: "postfiat-e2-public-refuse".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::PublicAccountFile(private_file),
    )
    .expect_err("public account file with private_key_hex must be refused");
    assert_eq!(private_err.kind(), io::ErrorKind::InvalidInput);
    assert!(!refused_private_dir.exists());

    // 4. File with mismatched address is refused before data_dir creation.
    let mismatched_file = work_dir.join("mismatched-address.json");
    std::fs::write(
        &mismatched_file,
        serde_json::to_string_pretty(&serde_json::json!({
            "address": "pf0000000000000000000000000000000000000000",
            "public_key_hex": keypair.public_key_hex,
        }))
        .expect("serialize mismatched account"),
    )
    .expect("write mismatched account file");
    let refused_mismatch_dir = work_dir.join("node-refused-mismatch");
    let mismatch_err = init_chain(
        InitOptions {
            data_dir: refused_mismatch_dir.clone(),
            chain_id: "postfiat-e2-public-mismatch".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        },
        GenesisFaucetKeyTarget::PublicAccountFile(mismatched_file),
    )
    .expect_err("mismatched address must be refused");
    assert_eq!(mismatch_err.kind(), io::ErrorKind::InvalidInput);
    assert!(!refused_mismatch_dir.exists());

    let _ = std::fs::remove_dir_all(&work_dir);
}

#[test]
fn validate_local_keys_reports_faucet_key_present_when_fixture_key_exists() {
    let work_dir = unique_test_dir("postfiat-validate-local-keys-present");
    let data_dir = work_dir.join("validator-0");

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-e2-fixture".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("fixture init");
    let faucet_key =
        read_key_file(&data_dir.join(FAUCET_KEY_FILE)).expect("fixture faucet_key.json");
    let report = validate_local_keys(ValidatorKeysOptions {
        data_dir,
        validators: 1,
        local_only: false,
    })
    .expect("validate_local_keys with faucet_key.json present");
    assert!(report.faucet_key_present);
    assert!(report.faucet_key_valid);
    assert!(report.faucet_key_permissions_valid);
    assert_eq!(report.faucet_address, faucet_key.address);
    assert!(report.validator_keys_valid);
    assert!(report.validator_key_permissions_valid);

    let _ = std::fs::remove_dir_all(&work_dir);
}

#[test]
fn validate_transfer_key_file_outside_data_dir_refuses_inside_and_accepts_outside() {
    let work_dir = unique_test_dir("postfiat-transfer-key-outside");
    let data_dir = work_dir.join("validator-0");
    std::fs::create_dir_all(&data_dir).expect("create data_dir");

    let outside_key = work_dir.join("faucet_key.json");
    validate_transfer_key_file_outside_data_dir(&data_dir, &outside_key)
        .expect("outside key path must be accepted");

    let inside_err =
        validate_transfer_key_file_outside_data_dir(&data_dir, &data_dir.join(FAUCET_KEY_FILE))
            .expect_err("inside key path must be refused");
    assert_eq!(inside_err.kind(), io::ErrorKind::InvalidInput);

    let traversal_err = validate_transfer_key_file_outside_data_dir(
        &data_dir,
        &data_dir.join("sub").join("..").join(FAUCET_KEY_FILE),
    )
    .expect_err("traversal into data_dir must be refused");
    assert_eq!(traversal_err.kind(), io::ErrorKind::InvalidInput);

    #[cfg(unix)]
    {
        let alias = work_dir.join("data-link");
        symlink(&data_dir, &alias).expect("symlink to data_dir");
        let symlink_err =
            validate_transfer_key_file_outside_data_dir(&data_dir, &alias.join(FAUCET_KEY_FILE))
                .expect_err("symlink resolving inside data_dir must be refused");
        assert_eq!(symlink_err.kind(), io::ErrorKind::InvalidInput);
    }

    let _ = std::fs::remove_dir_all(&work_dir);
}
