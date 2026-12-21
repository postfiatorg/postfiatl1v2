use super::*;

/// Inputs for `stage_deployment_validator_units` with a six-validator
/// private-overlay topology.
pub(super) fn stage_inputs(root: &Path) -> DeploymentValidatorUnitsStageOptions {
    stage_inputs_for(root, 6)
}

/// `stage_inputs` with `count` validators, peers in the validator set's text
/// order (`validator-0`, `validator-1`, `validator-10`, ...).
pub(super) fn stage_inputs_for(root: &Path, count: u16) -> DeploymentValidatorUnitsStageOptions {
    std::fs::create_dir_all(root).expect("stage test root");
    let topology_file = root.join("topology.json");
    let mut order = (0_u16..count).collect::<Vec<_>>();
    order.sort_by_key(|index| format!("validator-{index}"));
    let peers = order
        .into_iter()
        .map(|index| {
            serde_json::json!({
                "node_id": format!("validator-{index}"),
                "host": format!("10.0.0.{}", index + 1),
                "p2p_port": 26_650_u16 + index * 2,
                "rpc_port": 27_650_u16 + index,
                "p2p_address": format!("/ip4/10.0.0.{}/tcp/{}", index + 1, 26_650_u16 + index * 2),
            })
        })
        .collect::<Vec<_>>();
    atomic_write(
        &topology_file,
        format!(
            "{}\n",
            serde_json::json!({
                "topology_id": "stage-test-topology",
                "chain_id": "postfiat-stage-test",
                "genesis_hash": "11".repeat(48),
                "protocol_version": 1,
                "peers": peers,
            })
        ),
    )
    .expect("topology");
    for (name, bytes) in [
        ("postfiat-node", &b"release-binary"[..]),
        ("swap.metadata.json", b"swap-metadata"),
        ("private-egress.metadata.json", b"private-egress-metadata"),
    ] {
        atomic_write(root.join(name), bytes).expect("stage input");
    }
    DeploymentValidatorUnitsStageOptions {
        release_id: "release-test-1".to_string(),
        topology_file,
        binary_file: root.join("postfiat-node"),
        swap_circuit_metadata_file: root.join("swap.metadata.json"),
        private_egress_circuit_metadata_file: root.join("private-egress.metadata.json"),
        output_dir: root.join("candidate"),
        signer_shape: DeploymentSignerShape::KeyFile,
        key_file_validators: Vec::new(),
    }
}

fn sha256_file(path: &Path) -> String {
    Sha256::digest(std::fs::read(path).expect("read staged file"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Pin the staged r12 key-file units and their signed environments.
#[test]
fn key_file_stage_matches_r12_artifacts() {
    let root = unique_test_dir("postfiat-two-user-default");
    let report = stage_deployment_validator_units(stage_inputs(&root)).expect("stage");
    let row = &report.validators[0];
    let digests = [
        sha256_file(&row.rpc_unit_file),
        sha256_file(&row.rpc_environment_file),
        sha256_file(&row.transport_unit_file),
        sha256_file(&row.transport_environment_file),
        sha256_file(&row.runtime_bindings_file),
    ];
    assert_eq!(
        digests,
        [
            "dc93f0c8fb8adb580c7debfd078bc1555c461441eac9922627369ac9821e999f",
            "3f010ff03c5430bff047d0e443ab00ec9991480d57af9ac2fa81066c14b32698",
            PINNED_DEFAULT_TRANSPORT_UNITS[0],
            "2a1e14fd4ce2be516522c5eeaaa8aa8590a82f6cb2dcf28666ef40d7e2f3fc00",
            "579174bdbeb27cbcac0d804750add15da014d23e30c8f69c6e5ff86ae32dc3f9",
        ]
    );
    std::fs::remove_dir_all(root).expect("cleanup");
}

/// Cover every validator's host, port and path substitutions.
#[test]
fn key_file_stage_matches_each_r12_transport_unit() {
    let root = unique_test_dir("postfiat-two-user-default-transport");
    let report = stage_deployment_validator_units(stage_inputs(&root)).expect("stage");
    let digests = report
        .validators
        .iter()
        .map(|row| {
            assert!(row.signer_unit_file.is_none());
            sha256_file(&row.transport_unit_file)
        })
        .collect::<Vec<_>>();
    assert_eq!(digests, PINNED_DEFAULT_TRANSPORT_UNITS);
    std::fs::remove_dir_all(root).expect("cleanup");
}

const PINNED_DEFAULT_TRANSPORT_UNITS: [&str; 6] = [
    "741d1d1cb3bbfc421149f94edb01ded7b96021f0c2dc4aaf07612ea35d0d6021",
    "d1eb70796b48a885661e370b48ba16abd5a53ebfeab7f48e2d620ced5d032393",
    "1d3295af4e145b286a99bf09ca7164905e350f31ded7ba220aef937bc0453f61",
    "ae9531b576d3417f823b71e44049fbde82e7f74d12a377da492cef48bc9ef9fb",
    "ada7c0e95070c6df917aa65615690b10ae1256d736100fb64ba56d0c4d515fb2",
    "4e8bd30252c6e177c4bd7f221cc67923cd1852364951cf369d4ef26a1f69d0ca",
];

#[test]
fn two_user_stage_writes_a_signer_unit_and_an_rpc_unit_without_key_files() {
    let root = unique_test_dir("postfiat-two-user-units");
    let mut options = stage_inputs(&root);
    options.signer_shape = DeploymentSignerShape::TwoUser;
    let report = stage_deployment_validator_units(options).expect("stage");
    let row = &report.validators[0];
    let signer_file = row.signer_unit_file.as_ref().expect("signer unit");
    assert!(signer_file.ends_with("etc/systemd/system/postfiat-validator-0-signer.service"));
    let signer = std::fs::read_to_string(signer_file).expect("signer unit");
    let transport = std::fs::read_to_string(&row.transport_unit_file).unwrap();
    let env = std::fs::read_to_string(&row.transport_environment_file).unwrap();
    assert!(transport.contains(" transport-validator-node "));
    assert!(transport.contains(" --timeout-ms 90000 --heartbeat-ms 60000 --view-timeout-ms 120000 --max-view-timeout-ms 300000 --poll-ms 250 --round-timeout-ms 60000 "));
    assert!(env
        .lines()
        .any(|l| l == "POSTFIAT_VALIDATOR_SESSION_HELLO=v2"));
    assert!(env
        .lines()
        .any(|l| l == "POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session"));
    assert!(signer.contains(
        " --link-key-file /var/lib/postfiat-signer/validator-0/validator_link_keys.json "
    ));
    let rpc = std::fs::read_to_string(&row.rpc_unit_file).expect("rpc unit");
    let release = "/etc/postfiat/releases/release-test-1";
    let binary = "/opt/postfiat/releases/release-test-1/postfiat-node";
    let verify = format!("{binary} deployment-manifest-verify --manifest-file {release}/deployment-manifest.json --trusted-publisher-key-file {release}/deployment.public.json --validator-id validator-0 --validator-bindings-file {release}/validator-0.bindings.json --runtime-binary-file {binary} --runtime-topology-file {release}/topology.json --runtime-swap-circuit-metadata-file {release}/swap.metadata.json --runtime-private-egress-circuit-metadata-file {release}/private-egress.metadata.json");
    let hardening = "NoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nProtectHome=true\nProtectControlGroups=true\nProtectKernelTunables=true\nProtectKernelModules=true\nProtectKernelLogs=true\nRestrictSUIDSGID=true\nLockPersonality=true\nRestrictRealtime=true\nSystemCallArchitectures=native\nCapabilityBoundingSet=\nAmbientCapabilities=\n";
    assert_eq!(
        signer,
        format!(
            "[Unit]\nDescription=PostFiat L1 validator signer validator-0\nBefore=postfiat-validator-0.service postfiat-validator-0-rpc.service\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\nType=notify\nNotifyAccess=main\nUser=postfiat-signer\nGroup=postfiat-signer-clients\nEnvironmentFile={release}/validator-0.signer.env\nEnvironmentFile=/etc/postfiat/signer/validator-0.env\nExecStartPre={verify}\nExecStart={binary} validator-signer-serve --key-file /var/lib/postfiat-signer/validator-0/validator_keys.json --link-key-file /var/lib/postfiat-signer/validator-0/validator_link_keys.json --state-dir /var/lib/postfiat-signer/validator-0/guard --chain-id postfiat-stage-test --genesis-hash {genesis} --socket /run/postfiat-signer/validator-0/signer.sock --socket-group postfiat-signer-clients --allow-peer-uid ${{POSTFIAT_SIGNER_ALLOW_PEER_UID}}\nRuntimeDirectory=postfiat-signer/validator-0\nRuntimeDirectoryMode=0750\nStateDirectory=postfiat-signer/validator-0\nStateDirectoryMode=0700\n{hardening}PrivateNetwork=true\nUMask=0077\nLimitCORE=0\nTasksMax=64\nKillMode=control-group\nRestart=on-failure\nRestartSec=5\nTimeoutStopSec=30\n\n[Install]\nWantedBy=multi-user.target\n",
            genesis = "11".repeat(48),
        )
    );
    assert!(rpc.contains(
        "\nAfter=network-online.target postfiat-validator-0.service postfiat-validator-0-signer.service\nRequires=postfiat-validator-0-signer.service\n"
    ));
    assert!(rpc.contains(
        "\nUser=postfiat\nGroup=postfiat\nSupplementaryGroups=postfiat-signer-clients\n"
    ));
    assert!(rpc.contains(" --finality-signer-socket /run/postfiat-signer/validator-0/signer.sock "));
    assert!(rpc.contains(hardening));
    for unit in [&signer, &rpc] {
        assert!(!unit.contains("--finality-key-file"));
        assert!(!unit.contains("--finality-proposal-key-file"));
        assert!(!unit.contains("/var/lib/postfiat/validator-0/validator_keys.json"));
        assert!(!unit.contains("CAP_"));
        assert!(!unit.contains("--initialize-state"));
        assert!(!unit.contains("--min-height"));
    }
    // Everything else the packet signs is as in the default shape.
    let default_root = unique_test_dir("postfiat-two-user-units-default");
    let default = stage_deployment_validator_units(stage_inputs(&default_root)).expect("stage");
    let default_row = &default.validators[0];
    assert!(default_row.signer_unit_file.is_none());
    let rewritten = std::fs::read_to_string(&default_row.rpc_unit_file)
        .unwrap()
        .replace(
            "postfiat-validator-0.service\n",
            "postfiat-validator-0.service postfiat-validator-0-signer.service\nRequires=postfiat-validator-0-signer.service\n",
        )
        .replace("Group=postfiat\n", "Group=postfiat\nSupplementaryGroups=postfiat-signer-clients\n")
        .replace(" --unsafe-devnet-json-storage", "")
        .replace(
            "--finality-key-file /var/lib/postfiat/validator-0/validator_keys.json --finality-proposal-key-file /var/lib/postfiat/validator-0/validator_keys.json",
            "--finality-signer-socket /run/postfiat-signer/validator-0/signer.sock",
        );
    assert_eq!(rpc, rewritten);
    // The transport unit signs through the same socket: no key file and no
    // file-signer acknowledgement, the socket's group, the signer first.
    let transport = std::fs::read_to_string(&row.transport_unit_file).expect("transport unit");
    let rewritten = std::fs::read_to_string(&default_row.transport_unit_file)
        .unwrap()
        .replace(
            "\nAfter=network-online.target\n",
            "\nAfter=network-online.target postfiat-validator-0-signer.service\nRequires=postfiat-validator-0-signer.service\n",
        )
        .replace("Group=postfiat\n", "Group=postfiat\nSupplementaryGroups=postfiat-signer-clients\n")
        .replace(" --unsafe-devnet-file-signer", "")
        .replace(" --unsafe-devnet-json-storage", "")
        .replace(
            "--key-file /var/lib/postfiat/validator-0/validator_keys.json",
            "--finality-signer-socket /run/postfiat-signer/validator-0/signer.sock",
        );
    assert_eq!(transport, rewritten);
    assert!(transport
        .contains(" --finality-signer-socket /run/postfiat-signer/validator-0/signer.sock "));
    assert!(!transport.contains("--key-file"));
    assert!(!transport.contains("--unsafe-devnet-file-signer"));
    assert!(!transport.contains("validator_keys.json"));
    // Neither "unsafe devnet" switch is left in a two-user validator unit.
    for unit in [&signer, &rpc, &transport] {
        assert!(!unit.contains("--unsafe-devnet"), "{unit}");
    }
    for (two_user, single) in [
        (&row.rpc_environment_file, &default_row.rpc_environment_file),
        (
            &row.transport_environment_file,
            &default_row.transport_environment_file,
        ),
    ] {
        assert_eq!(
            std::fs::read(two_user).unwrap(),
            std::fs::read(single).unwrap()
        );
    }
    // The manifest binds the signer unit and its staged environment too.
    let services = |file: &std::path::Path| {
        let bindings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        bindings["validators"][0]["services"]
            .as_array()
            .unwrap()
            .iter()
            .map(|service| {
                (
                    service["service_id"].as_str().unwrap().to_string(),
                    service["service_unit_file"].as_str().unwrap().to_string(),
                    service["environment_file"].as_str().unwrap().to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    let two_user_services = services(&row.runtime_bindings_file);
    assert_eq!(
        two_user_services[1],
        (
            "signer".to_string(),
            "/etc/systemd/system/postfiat-validator-0-signer.service".to_string(),
            format!("{release}/validator-0.signer.env"),
        )
    );
    assert_eq!(
        two_user_services
            .iter()
            .map(|(id, _, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["rpc", "signer", "transport"]
    );
    assert_eq!(
        services(&default_row.runtime_bindings_file)
            .iter()
            .map(|(id, _, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["rpc", "transport"]
    );
    std::fs::remove_dir_all(root).expect("cleanup");
    std::fs::remove_dir_all(default_root).expect("cleanup");
}

/// Decision 10 of the network-scaling milestone: the separate signer is the
/// default shape; the key file is asked for by name.
#[test]
fn the_separate_signer_is_the_default_shape() {
    assert_eq!(
        DeploymentSignerShape::default(),
        DeploymentSignerShape::TwoUser
    );
}

/// Moving one validator at a time: `--key-file-validators` keeps the named
/// validators' units byte for byte in the key-file shape while the rest get
/// the signer.
#[test]
fn key_file_validators_keep_their_units_while_the_others_move() {
    let root = unique_test_dir("postfiat-two-user-mixed");
    let mut options = stage_inputs(&root);
    options.signer_shape = DeploymentSignerShape::TwoUser;
    options.key_file_validators = (0..5).map(|index| format!("validator-{index}")).collect();
    let report = stage_deployment_validator_units(options).expect("stage");
    for (index, row) in report.validators.iter().enumerate() {
        let transport = std::fs::read_to_string(&row.transport_unit_file).expect("unit");
        if index < 5 {
            assert!(row.signer_unit_file.is_none(), "{}", row.validator_id);
            assert_eq!(
                sha256_file(&row.transport_unit_file),
                PINNED_DEFAULT_TRANSPORT_UNITS[index]
            );
        } else {
            assert!(row.signer_unit_file.is_some());
            assert!(transport
                .contains("--finality-signer-socket /run/postfiat-signer/validator-5/signer.sock"));
            assert!(!transport.contains("--unsafe-devnet"));
        }
    }
    std::fs::remove_dir_all(&root).expect("cleanup");

    let root = unique_test_dir("postfiat-two-user-mixed-unknown");
    let mut options = stage_inputs(&root);
    options.signer_shape = DeploymentSignerShape::TwoUser;
    options.key_file_validators = vec!["validator-9".to_string()];
    let error = stage_deployment_validator_units(options).expect_err("unknown validator");
    assert!(error.to_string().contains("validator-9"), "{error}");
    assert!(!root.join("candidate").exists());
    std::fs::remove_dir_all(&root).expect("cleanup");
}

/// The packet stage takes any validator set from four up (it took exactly
/// six before). Every validator gets its own signer, rpc and transport
/// units, in the topology's text order.
#[test]
fn stage_writes_units_for_any_validator_count_from_four() {
    for count in [4_u16, 11, 16, 25] {
        let root = unique_test_dir(&format!("postfiat-stage-{count}"));
        let mut options = stage_inputs_for(&root, count);
        options.signer_shape = DeploymentSignerShape::TwoUser;
        let report = stage_deployment_validator_units(options)
            .unwrap_or_else(|error| panic!("stage {count}: {error}"));
        let mut expected = (0..count)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        expected.sort();
        let ids = report
            .validators
            .iter()
            .map(|row| row.validator_id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected, "{count}");
        let mut ports = std::collections::BTreeSet::new();
        for row in &report.validators {
            let id = &row.validator_id;
            let signer = std::fs::read_to_string(row.signer_unit_file.as_ref().expect("signer"))
                .expect("signer unit");
            let rpc = std::fs::read_to_string(&row.rpc_unit_file).expect("rpc unit");
            let transport = std::fs::read_to_string(&row.transport_unit_file).expect("unit");
            assert!(signer.contains(&format!("/run/postfiat-signer/{id}/signer.sock")));
            assert!(transport.contains(&format!("--data-dir /var/lib/postfiat/{id} ")));
            assert!(!rpc.contains("--unsafe-devnet") && !transport.contains("--unsafe-devnet"));
            let port = rpc
                .split(" --port ")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .expect("rpc port")
                .to_string();
            assert!(ports.insert(port), "{count}: duplicate rpc port");
        }
        std::fs::remove_dir_all(&root).expect("cleanup");
    }
    let root = unique_test_dir("postfiat-stage-3");
    let error =
        stage_deployment_validator_units(stage_inputs_for(&root, 3)).expect_err("three validators");
    assert!(error.to_string().contains("at least four"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

/// The check that a signer-shape unit names no key file and no unsafe flag
/// and requires its signer runs in release builds too: staging fails rather
/// than write a unit that signs from a key file.
#[test]
fn a_signer_shape_unit_with_a_key_file_or_no_signer_is_refused() {
    let signer = "postfiat-validator-0-signer.service";
    let good = format!(
        "[Unit]\nAfter=x {signer}\nRequires={signer}\n[Service]\nExecStart=/bin/node transport-validator-serve --finality-signer-socket /run/s.sock\n"
    );
    crate::batch_snapshot::require_signer_shape_unit(&good, signer, &["--key-file"]).unwrap();
    let keyed = good.replace("--finality-signer-socket /run/s.sock", "--key-file /k.json");
    assert!(
        crate::batch_snapshot::require_signer_shape_unit(&keyed, signer, &["--key-file"]).is_err()
    );
    let unsafe_flag = format!("{good} --unsafe-devnet-json-storage");
    assert!(crate::batch_snapshot::require_signer_shape_unit(
        &unsafe_flag,
        signer,
        &["--unsafe-devnet-json-storage"]
    )
    .is_err());
    let unrequired = good.replace(&format!("Requires={signer}\n"), "");
    assert!(crate::batch_snapshot::require_signer_shape_unit(&unrequired, signer, &[]).is_err());
}
