fn run_cli_group_04(command: &str, flags: &[String]) -> Result<(), String> {
    match command {
        "governance-amendment-replay-verify" => {
            let bundle_file = flag_value(flags, "--bundle-file").ok_or("missing --bundle-file")?;
            let report =
                verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
                    bundle_file: PathBuf::from(bundle_file),
                })
                .map_err(|error| format!("governance-amendment-replay-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance amendment replay verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-replay-build" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let genesis_bundle_file = flag_value(flags, "--genesis-bundle-file").map(PathBuf::from);
            let previous_registry_file = flag_value(flags, "--previous-registry-file")
                .ok_or("missing --previous-registry-file")?;
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let new_registry_file =
                flag_value(flags, "--new-registry-file").ok_or("missing --new-registry-file")?;
            let amendment_replay_bundle_file =
                flag_value(flags, "--amendment-replay-bundle-file").map(PathBuf::from);
            let governance_batch_file =
                flag_value(flags, "--governance-batch-file").map(PathBuf::from);
            let post_change_block_file =
                flag_value(flags, "--post-change-block-file").map(PathBuf::from);
            let post_change_batch_file =
                flag_value(flags, "--post-change-batch-file").map(PathBuf::from);
            let post_change_certificate_file =
                flag_value(flags, "--post-change-certificate-file").map(PathBuf::from);
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let package = create_governance_replay_package(GovernanceReplayBuildOptions {
                data_dir: PathBuf::from(data_dir),
                genesis_bundle_file,
                previous_registry_file: PathBuf::from(previous_registry_file),
                update_file: PathBuf::from(update_file),
                new_registry_file: PathBuf::from(new_registry_file),
                amendment_replay_bundle_file,
                governance_batch_file,
                post_change_block_file,
                post_change_batch_file,
                post_change_certificate_file,
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-replay-build failed: {error}"))?;
            let json = serde_json::to_string_pretty(&package).map_err(|error| {
                format!("governance replay package serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "validator-receipt-make" | "validator-receipt-check" => {
            let result = postfiat_node::validator_receipt::run_cli(command, flags)
                .map_err(|reason| format!("{command} refused: {reason}"))?;
            println!("{result}");
            Ok(())
        }
        "operator-onboarding-keygen" => {
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let master_key_file =
                flag_value(flags, "--master-key-file").ok_or("missing --master-key-file")?;
            let validator_key_file =
                flag_value(flags, "--validator-key-file").ok_or("missing --validator-key-file")?;
            let report = create_operator_onboarding_keys(OperatorOnboardingKeygenOptions {
                validator_id: validator_id.to_string(),
                master_key_file: PathBuf::from(master_key_file),
                validator_key_file: PathBuf::from(validator_key_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("operator-onboarding-keygen failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("operator onboarding serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "operator-manifest-create" => {
            let master_key_file =
                flag_value(flags, "--master-key-file").ok_or("missing --master-key-file")?;
            let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
            let network = flag_value(flags, "--network").ok_or("missing --network")?;
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let hot_public_key_hex =
                flag_value(flags, "--hot-public-key-hex").ok_or("missing --hot-public-key-hex")?;
            let operator = flag_value(flags, "--operator").ok_or("missing --operator")?;
            let contact = flag_value(flags, "--contact").ok_or("missing --contact")?;
            let provider_group =
                flag_value(flags, "--provider-group").ok_or("missing --provider-group")?;
            let region_group =
                flag_value(flags, "--region-group").ok_or("missing --region-group")?;
            let jurisdiction_group =
                flag_value(flags, "--jurisdiction-group").ok_or("missing --jurisdiction-group")?;
            let legal_domain_group =
                flag_value(flags, "--legal-domain-group").ok_or("missing --legal-domain-group")?;
            let funding_domain_group = flag_value(flags, "--funding-domain-group")
                .ok_or("missing --funding-domain-group")?;
            let rotation_state = flag_value(flags, "--rotation-state").unwrap_or("active");
            let effective_height = flag_value(flags, "--effective-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--effective-height must be a u64".to_string())?;
            let trust_graph_root = flag_value(flags, "--trust-graph-root").map(str::to_string);
            let trust_graph_version = flag_value(flags, "--trust-graph-version")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--trust-graph-version must be a u64".to_string())
                })
                .transpose()?;
            let trust_view_id = flag_value(flags, "--trust-view-id").map(str::to_string);
            let trust_view_version = flag_value(flags, "--trust-view-version")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--trust-view-version must be a u64".to_string())
                })
                .transpose()?;
            let independence_values = [
                flag_value(flags, "--section2-packet-root"),
                flag_value(flags, "--source-commit"),
                flag_value(flags, "--release-binary-sha256"),
                flag_value(flags, "--onboarding-challenge-id"),
                flag_value(flags, "--provider-account-fingerprint"),
                flag_value(flags, "--host-admin-fingerprint"),
                flag_value(flags, "--key-custody-fingerprint"),
                flag_value(flags, "--provider-attestation-hash"),
                flag_value(flags, "--host-control-attestation-hash"),
                flag_value(flags, "--custody-attestation-hash"),
            ];
            let independence_evidence = if independence_values.iter().any(Option::is_some) {
                Some(OperatorIndependenceEvidence {
                    section2_packet_root: independence_values[0]
                        .ok_or("operator independence evidence requires --section2-packet-root")?
                        .to_string(),
                    source_commit: independence_values[1]
                        .ok_or("operator independence evidence requires --source-commit")?
                        .to_string(),
                    release_binary_sha256: independence_values[2]
                        .ok_or("operator independence evidence requires --release-binary-sha256")?
                        .to_string(),
                    onboarding_challenge_id: independence_values[3]
                        .ok_or("operator independence evidence requires --onboarding-challenge-id")?
                        .to_string(),
                    provider_account_fingerprint: independence_values[4]
                        .ok_or(
                            "operator independence evidence requires --provider-account-fingerprint",
                        )?
                        .to_string(),
                    host_admin_fingerprint: independence_values[5]
                        .ok_or("operator independence evidence requires --host-admin-fingerprint")?
                        .to_string(),
                    key_custody_fingerprint: independence_values[6]
                        .ok_or("operator independence evidence requires --key-custody-fingerprint")?
                        .to_string(),
                    provider_attestation_hash: independence_values[7]
                        .ok_or("operator independence evidence requires --provider-attestation-hash")?
                        .to_string(),
                    host_control_attestation_hash: independence_values[8]
                        .ok_or(
                            "operator independence evidence requires --host-control-attestation-hash",
                        )?
                        .to_string(),
                    custody_attestation_hash: independence_values[9]
                        .ok_or(
                            "operator independence evidence requires --custody-attestation-hash",
                        )?
                        .to_string(),
                })
            } else {
                None
            };
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let manifest = create_operator_manifest(OperatorManifestCreateOptions {
                master_key_file: PathBuf::from(master_key_file),
                chain_id: chain_id.to_string(),
                network: network.to_string(),
                validator_id: validator_id.to_string(),
                hot_public_key_hex: hot_public_key_hex.to_string(),
                operator: operator.to_string(),
                contact: contact.to_string(),
                provider_group: provider_group.to_string(),
                region_group: region_group.to_string(),
                jurisdiction_group: jurisdiction_group.to_string(),
                legal_domain_group: legal_domain_group.to_string(),
                funding_domain_group: funding_domain_group.to_string(),
                rotation_state: rotation_state.to_string(),
                effective_height,
                trust_graph_root,
                trust_graph_version,
                trust_view_id,
                trust_view_version,
                independence_evidence,
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("operator-manifest-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("operator manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "operator-manifest-verify" => {
            let manifest_file =
                flag_value(flags, "--manifest-file").ok_or("missing --manifest-file")?;
            let report = verify_operator_manifest(OperatorManifestVerifyOptions {
                manifest_file: PathBuf::from(manifest_file),
            })
            .map_err(|error| format!("operator-manifest-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("operator manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "operator-attestation-create" => {
            let master_key_file =
                flag_value(flags, "--master-key-file").ok_or("missing --master-key-file")?;
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let onboarding_challenge_id = flag_value(flags, "--onboarding-challenge-id")
                .ok_or("missing --onboarding-challenge-id")?;
            let operator = flag_value(flags, "--operator").ok_or("missing --operator")?;
            let observed_at =
                flag_value(flags, "--observed-at").ok_or("missing --observed-at")?;
            let kind = flag_value(flags, "--kind").ok_or("missing --kind")?;
            let body = match kind {
                "provider" => OperatorControlAttestationBody::Provider {
                    provider_name: flag_value(flags, "--provider-name")
                        .ok_or("provider attestation requires --provider-name")?
                        .to_string(),
                    provider_account_fingerprint: flag_value(
                        flags,
                        "--provider-account-fingerprint",
                    )
                    .ok_or("provider attestation requires --provider-account-fingerprint")?
                    .to_string(),
                    instance_id: flag_value(flags, "--instance-id")
                        .ok_or("provider attestation requires --instance-id")?
                        .to_string(),
                    region: flag_value(flags, "--region")
                        .ok_or("provider attestation requires --region")?
                        .to_string(),
                    exclusive_control: true,
                },
                "host" => OperatorControlAttestationBody::Host {
                    host_fingerprint: flag_value(flags, "--host-fingerprint")
                        .ok_or("host attestation requires --host-fingerprint")?
                        .to_string(),
                    host_admin_fingerprint: flag_value(flags, "--host-admin-fingerprint")
                        .ok_or("host attestation requires --host-admin-fingerprint")?
                        .to_string(),
                    exclusive_control: true,
                },
                "custody" => OperatorControlAttestationBody::Custody {
                    key_custody_fingerprint: flag_value(flags, "--key-custody-fingerprint")
                        .ok_or("custody attestation requires --key-custody-fingerprint")?
                        .to_string(),
                    storage_boundary: flag_value(flags, "--storage-boundary")
                        .ok_or("custody attestation requires --storage-boundary")?
                        .to_string(),
                    backup_boundary: flag_value(flags, "--backup-boundary")
                        .ok_or("custody attestation requires --backup-boundary")?
                        .to_string(),
                    exclusive_control: true,
                },
                _ => return Err("--kind must be provider, host, or custody".to_string()),
            };
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let attestation =
                create_operator_control_attestation(OperatorControlAttestationCreateOptions {
                    master_key_file: PathBuf::from(master_key_file),
                    validator_id: validator_id.to_string(),
                    onboarding_challenge_id: onboarding_challenge_id.to_string(),
                    operator: operator.to_string(),
                    observed_at: observed_at.to_string(),
                    body,
                    output_file: PathBuf::from(output_file),
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| format!("operator-attestation-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&attestation)
                .map_err(|error| format!("operator attestation serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "operator-attestation-verify" => {
            let attestation_file =
                flag_value(flags, "--attestation-file").ok_or("missing --attestation-file")?;
            let report =
                verify_operator_control_attestation(OperatorControlAttestationVerifyOptions {
                    attestation_file: PathBuf::from(attestation_file),
                })
                .map_err(|error| format!("operator-attestation-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("operator attestation serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "operator-independence-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let manifest_dir =
                flag_value(flags, "--manifest-dir").ok_or("missing --manifest-dir")?;
            let attestation_dir =
                flag_value(flags, "--attestation-dir").ok_or("missing --attestation-dir")?;
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let quorum = flag_value(flags, "--quorum")
                .ok_or("missing --quorum")?
                .parse::<usize>()
                .map_err(|_| "--quorum must be a usize".to_string())?;
            let network = flag_value(flags, "--network").ok_or("missing --network")?;
            let expected_section2_packet_root = flag_value(flags, "--section2-packet-root")
                .ok_or("missing --section2-packet-root")?;
            let expected_source_commit =
                flag_value(flags, "--source-commit").ok_or("missing --source-commit")?;
            let expected_release_binary_sha256 = flag_value(flags, "--release-binary-sha256")
                .ok_or("missing --release-binary-sha256")?;
            let min_operator_groups = flag_value(flags, "--min-operator-groups")
                .unwrap_or("3")
                .parse::<usize>()
                .map_err(|_| "--min-operator-groups must be a usize".to_string())?;
            let min_infrastructure_domains =
                flag_value(flags, "--min-infrastructure-domains")
                    .unwrap_or("3")
                    .parse::<usize>()
                    .map_err(|_| "--min-infrastructure-domains must be a usize".to_string())?;
            let report = verify_operator_independence(OperatorIndependenceVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                manifest_dir: PathBuf::from(manifest_dir),
                attestation_dir: PathBuf::from(attestation_dir),
                validators,
                quorum,
                network: network.to_string(),
                expected_section2_packet_root: expected_section2_packet_root.to_string(),
                expected_source_commit: expected_source_commit.to_string(),
                expected_release_binary_sha256: expected_release_binary_sha256.to_string(),
                min_operator_groups,
                min_infrastructure_domains,
            })
            .map_err(|error| format!("operator-independence-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("operator independence serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "governance-genesis-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let manifest_dir =
                flag_value(flags, "--manifest-dir").ok_or("missing --manifest-dir")?;
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let quorum = flag_value(flags, "--quorum")
                .ok_or("missing --quorum")?
                .parse::<usize>()
                .map_err(|_| "--quorum must be a usize".to_string())?;
            let network = flag_value(flags, "--network")
                .ok_or("missing --network")?
                .to_string();
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let bundle = create_governance_genesis_bundle(GovernanceGenesisBundleOptions {
                data_dir: PathBuf::from(data_dir),
                manifest_dir: PathBuf::from(manifest_dir),
                validators,
                quorum,
                network,
                output_file: PathBuf::from(output_file),
            })
            .map_err(|error| format!("governance-genesis-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bundle).map_err(|error| {
                format!("governance genesis bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-genesis-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let bundle_file = flag_value(flags, "--bundle-file").ok_or("missing --bundle-file")?;
            let report = verify_governance_genesis_bundle(GovernanceGenesisVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                bundle_file: PathBuf::from(bundle_file),
            })
            .map_err(|error| format!("governance-genesis-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance genesis verify serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate1-5" => {
            let agent_dir =
                flag_value(flags, "--agent-dir").unwrap_or(DEFAULT_GOVERNANCE_AGENT_DIR);
            let output_file =
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_1_5_REPORT);
            let report = governance_agent_gate_1_5(GovernanceAgentGateOptions {
                agent_dir: PathBuf::from(agent_dir),
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate1-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 1.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-model-request" => {
            let agent_dir =
                flag_value(flags, "--agent-dir").unwrap_or(DEFAULT_GOVERNANCE_AGENT_DIR);
            let output_file = flag_value(flags, "--output")
                .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE);
            let round_seed_input = governance_agent_round_seed_input_from_optional_parts(
                flag_value(flags, "--cobalt-certificate-hash").map(str::to_string),
                flag_value(flags, "--round-id").map(str::to_string),
                flag_value(flags, "--round-domain").map(str::to_string),
            )
            .map_err(|error| format!("governance-agent-model-request seed failed: {error}"))?;
            let request = governance_agent_model_request(GovernanceAgentModelRequestOptions {
                agent_dir: PathBuf::from(agent_dir),
                output_file: PathBuf::from(output_file),
                round_seed_input,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-model-request failed: {error}"))?;
            let json = serde_json::to_string_pretty(&request).map_err(|error| {
                format!("governance agent model request serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate3-5" => {
            let model_request_file = flag_value(flags, "--model-request")
                .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE);
            let outputs_dir = flag_value(flags, "--outputs-dir").ok_or("missing --outputs-dir")?;
            let output_file =
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_3_5_REPORT);
            let expected_count = flag_value(flags, "--expected-count")
                .unwrap_or("50")
                .parse::<usize>()
                .map_err(|_| "--expected-count must be a usize".to_string())?;
            let round_seed_input = governance_agent_round_seed_input_from_optional_parts(
                flag_value(flags, "--cobalt-certificate-hash").map(str::to_string),
                flag_value(flags, "--round-id").map(str::to_string),
                flag_value(flags, "--round-domain").map(str::to_string),
            )
            .map_err(|error| format!("governance-agent-gate3-5 seed failed: {error}"))?;
            let report = governance_agent_gate_3_5(GovernanceAgentGate3_5Options {
                model_request_file: PathBuf::from(model_request_file),
                outputs_dir: PathBuf::from(outputs_dir),
                output_file: PathBuf::from(output_file),
                expected_count,
                round_seed_input,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate3-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 3.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate3-6" => {
            let agent_dir =
                flag_value(flags, "--agent-dir").unwrap_or(DEFAULT_GOVERNANCE_AGENT_DIR);
            let output_file =
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_3_6_REPORT);
            let round_seed_input = governance_agent_round_seed_input_from_optional_parts(
                flag_value(flags, "--cobalt-certificate-hash").map(str::to_string),
                flag_value(flags, "--round-id").map(str::to_string),
                flag_value(flags, "--round-domain").map(str::to_string),
            )
            .map_err(|error| format!("governance-agent-gate3-6 seed failed: {error}"))?;
            let report = governance_agent_gate_3_6(GovernanceAgentGate3_6Options {
                agent_dir: PathBuf::from(agent_dir),
                output_file: PathBuf::from(output_file),
                round_seed_input,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate3-6 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 3.6 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate7-5" => {
            let ruleset_file = flag_value(flags, "--ruleset")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(DEFAULT_GOVERNANCE_AGENT_DIR).join("fixtures/valid_ruleset.json")
                });
            let evidence_file =
                flag_value(flags, "--evidence").unwrap_or(DEFAULT_GOVERNANCE_AGENT_EVIDENCE_FILE);
            let output_file =
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_7_5_REPORT);
            let report = governance_agent_gate_7_5(GovernanceAgentGate7_5Options {
                ruleset_file,
                evidence_file: PathBuf::from(evidence_file),
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate7-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 7.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate7-6" => {
            let ruleset_file = flag_value(flags, "--ruleset")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(DEFAULT_GOVERNANCE_AGENT_DIR).join("fixtures/valid_ruleset.json")
                });
            let comparison_dir = flag_value(flags, "--comparison-dir")
                .unwrap_or(DEFAULT_GOVERNANCE_AGENT_COMPARISON_DIR);
            let output_file =
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_7_6_REPORT);
            let report = governance_agent_gate_7_6(GovernanceAgentGate7_6Options {
                ruleset_file,
                comparison_dir: PathBuf::from(comparison_dir),
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate7-6 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 7.6 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate8-5" => {
            let agent_dir = PathBuf::from(
                flag_value(flags, "--agent-dir").unwrap_or(DEFAULT_GOVERNANCE_AGENT_DIR),
            );
            let ruleset_file = flag_value(flags, "--ruleset")
                .map(PathBuf::from)
                .unwrap_or_else(|| agent_dir.join("fixtures/valid_ruleset.json"));
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_EVIDENCE_FILE),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_8_5_REPORT),
            );
            let replay_bundle_file = PathBuf::from(
                flag_value(flags, "--replay-bundle-output")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_8_5_REPLAY_BUNDLE),
            );
            let report = governance_agent_gate_8_5(GovernanceAgentGate8_5Options {
                agent_dir,
                ruleset_file,
                evidence_file,
                output_file,
                replay_bundle_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate8-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 8.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate9-5" => {
            let agent_dir = PathBuf::from(
                flag_value(flags, "--agent-dir").unwrap_or(DEFAULT_GOVERNANCE_AGENT_DIR),
            );
            let ruleset_file = PathBuf::from(
                flag_value(flags, "--ruleset")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE),
            );
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence").unwrap_or(DEFAULT_GOVERNANCE_AGENT_EVIDENCE_FILE),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT),
            );
            let report = governance_agent_gate_9_5(GovernanceAgentGate9_5Options {
                agent_dir,
                ruleset_file,
                evidence_file,
                output_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate9-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 9.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate10-1" => {
            let model_request_file = PathBuf::from(
                flag_value(flags, "--model-request")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE),
            );
            let ruleset_file = PathBuf::from(
                flag_value(flags, "--ruleset")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE),
            );
            let gate_9_5_report_file = PathBuf::from(
                flag_value(flags, "--gate-9_5-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_1_REPORT),
            );
            let report = governance_agent_gate_10_1(GovernanceAgentGate10_1Options {
                model_request_file,
                ruleset_file,
                gate_9_5_report_file,
                output_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate10-1 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 10.1 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate10-5" => {
            let model_request_file = PathBuf::from(
                flag_value(flags, "--model-request")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE),
            );
            let ruleset_file = PathBuf::from(
                flag_value(flags, "--ruleset")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE),
            );
            let gate_9_5_report_file = PathBuf::from(
                flag_value(flags, "--gate-9_5-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_5_REPORT),
            );
            let report = governance_agent_gate_10_5(GovernanceAgentGate10_5Options {
                model_request_file,
                ruleset_file,
                gate_9_5_report_file,
                output_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate10-5 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 10.5 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate14" => {
            let model_request_file = PathBuf::from(
                flag_value(flags, "--model-request")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE),
            );
            let ruleset_file = PathBuf::from(
                flag_value(flags, "--ruleset")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE),
            );
            let gate_9_5_report_file = PathBuf::from(
                flag_value(flags, "--gate-9_5-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT),
            );
            let receipt_report_file = PathBuf::from(
                flag_value(flags, "--receipt-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_5_REPORT),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_14_REPORT),
            );
            let report = governance_agent_gate_14(GovernanceAgentGate14Options {
                model_request_file,
                ruleset_file,
                gate_9_5_report_file,
                receipt_report_file,
                output_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate14 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 14 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-gate15" => {
            let model_request_file = PathBuf::from(
                flag_value(flags, "--model-request")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE),
            );
            let ruleset_file = PathBuf::from(
                flag_value(flags, "--ruleset")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE),
            );
            let gate_9_5_report_file = PathBuf::from(
                flag_value(flags, "--gate-9_5-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT),
            );
            let receipt_report_file = PathBuf::from(
                flag_value(flags, "--receipt-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_5_REPORT),
            );
            let gate_14_report_file = PathBuf::from(
                flag_value(flags, "--gate-14-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_14_REPORT),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output").unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_15_REPORT),
            );
            let report = governance_agent_gate_15(GovernanceAgentGate15Options {
                model_request_file,
                ruleset_file,
                gate_9_5_report_file,
                receipt_report_file,
                gate_14_report_file,
                output_file,
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("governance-agent-gate15 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent Gate 15 report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-agent-evidence-lineage-audit" => {
            let model_request_file = PathBuf::from(
                flag_value(flags, "--model-request")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE),
            );
            let gate_3_5_report_file = PathBuf::from(
                flag_value(flags, "--gate-3_5-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_3_5_REPORT),
            );
            let gate_3_6_report_file = PathBuf::from(
                flag_value(flags, "--gate-3_6-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_3_6_REPORT),
            );
            let gate_10_1_report_file = PathBuf::from(
                flag_value(flags, "--gate-10_1-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_1_REPORT),
            );
            let receipt_report_file = PathBuf::from(
                flag_value(flags, "--gate-10_5-report")
                    .or_else(|| flag_value(flags, "--receipt-report"))
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_10_5_REPORT),
            );
            let gate_14_report_file = PathBuf::from(
                flag_value(flags, "--gate-14-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_14_REPORT),
            );
            let gate_15_report_file = PathBuf::from(
                flag_value(flags, "--gate-15-report")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_GATE_15_REPORT),
            );
            let report = governance_agent_evidence_lineage_audit(
                GovernanceAgentEvidenceLineageAuditOptions {
                    model_request_file,
                    gate_3_5_report_file,
                    gate_3_6_report_file,
                    gate_10_1_report_file,
                    receipt_report_file,
                    gate_14_report_file,
                    gate_15_report_file,
                },
            )
            .map_err(|error| format!("governance-agent-evidence-lineage-audit failed: {error}"))?;
            let verified = report.verified;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance agent evidence lineage audit serialization failed: {error}")
            })?;
            println!("{json}");
            if !verified {
                return Err(
                    "governance-agent-evidence-lineage-audit found lineage drift".to_string(),
                );
            }
            Ok(())
        }
        "governance-agent-implementation-execution" => {
            let work_item_file = PathBuf::from(
                flag_value(flags, "--work-item")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_IMPLEMENTATION_WORK_ITEM_FILE),
            );
            let output_file = PathBuf::from(
                flag_value(flags, "--output")
                    .unwrap_or(DEFAULT_GOVERNANCE_AGENT_IMPLEMENTATION_EXECUTION_REPORT),
            );
            let report = governance_agent_implementation_execution(
                GovernanceAgentImplementationExecutionOptions {
                    work_item_file,
                    output_file,
                    overwrite: flag_present(flags, "--overwrite"),
                },
            )
            .map_err(|error| {
                format!("governance-agent-implementation-execution failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!(
                    "governance agent implementation execution report serialization failed: {error}"
                )
            })?;
            println!("{json}");
            Ok(())
        }
        "cobalt-authority-transition-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let activation_height = flag_value(flags, "--activation-height")
                .ok_or("missing --activation-height")?
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let transition_file =
                flag_value(flags, "--transition-file").ok_or("missing --transition-file")?;
            let transition =
                create_cobalt_authority_transition(CobaltAuthorityTransitionCreateOptions {
                    data_dir: PathBuf::from(data_dir),
                    activation_height,
                    cobalt_lock_hash: flag_value(flags, "--cobalt-lock-hash").map(str::to_string),
                    trust_graph_root: flag_value(flags, "--trust-graph-root").map(str::to_string),
                    transition_file: PathBuf::from(transition_file),
                })
                .map_err(|error| format!("cobalt-authority-transition-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&transition)
                .map_err(|error| format!("Cobalt transition serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "cobalt-authority-transition-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let transition_file =
                flag_value(flags, "--transition-file").ok_or("missing --transition-file")?;
            let validator = flag_value(flags, "--validator").ok_or("missing --validator")?;
            let validator_key_file =
                flag_value(flags, "--validator-key-file").ok_or("missing --validator-key-file")?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let approval_file =
                flag_value(flags, "--approval-file").ok_or("missing --approval-file")?;
            let approval = sign_cobalt_authority_transition(
                CobaltAuthorityTransitionSignOptions {
                    data_dir: PathBuf::from(data_dir),
                    transition_file: PathBuf::from(transition_file),
                    validator: validator.to_string(),
                    validator_key_file: PathBuf::from(validator_key_file),
                    expires_at_height,
                    approval_file: PathBuf::from(approval_file),
                },
            )
            .map_err(|error| format!("cobalt-authority-transition-sign failed: {error}"))?;
            let json = serde_json::to_string_pretty(&approval)
                .map_err(|error| format!("Cobalt approval serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "cobalt-authority-transition-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let transition_file =
                flag_value(flags, "--transition-file").ok_or("missing --transition-file")?;
            let approval_files = split_csv(
                flag_value(flags, "--approval-files").ok_or("missing --approval-files")?,
            )
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
            let output_file = flag_value(flags, "--output-file").ok_or("missing --output-file")?;
            let transition = assemble_cobalt_authority_transition(
                CobaltAuthorityTransitionAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    transition_file: PathBuf::from(transition_file),
                    approval_files,
                    output_file: PathBuf::from(output_file),
                },
            )
            .map_err(|error| format!("cobalt-authority-transition-assemble failed: {error}"))?;
            let json = serde_json::to_string_pretty(&transition)
                .map_err(|error| format!("Cobalt transition serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "cobalt-authority-transition-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let transition_file =
                flag_value(flags, "--transition-file").ok_or("missing --transition-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_cobalt_authority_transition_batch(
                CobaltAuthorityTransitionBatchOptions {
                    data_dir: PathBuf::from(data_dir),
                    transition_file: PathBuf::from(transition_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| format!("cobalt-authority-transition-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("Cobalt governance batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "apply-amendment" => {
            require_direct_state_enabled("apply-amendment")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = apply_amendment(ApplyAmendmentOptions {
                data_dir: PathBuf::from(data_dir),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("apply-amendment failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "governance-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let amendment_file = flag_value(flags, "--amendment-file").map(PathBuf::from);
            let registry_update_file =
                flag_value(flags, "--registry-update-file").map(PathBuf::from);
            if amendment_file.is_none() && registry_update_file.is_none() {
                return Err("missing --amendment-file or --registry-update-file".to_string());
            }
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_governance_batch(GovernanceBatchOptions {
                data_dir: PathBuf::from(data_dir),
                amendment_file,
                registry_update_file,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("governance-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "fastswap-governance-bootstrap" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let activation_height = flag_value(flags, "--governance-activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--governance-activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let payload_file =
                flag_value(flags, "--payload-file").ok_or("missing --payload-file")?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_fastswap_governance_bootstrap(
                FastSwapGovernanceBootstrapOptions {
                    data_dir: PathBuf::from(data_dir),
                    validators,
                    support,
                    activation_height,
                    veto_until_height,
                    paused: flag_present(flags, "--paused"),
                    payload_file: PathBuf::from(payload_file),
                    amendment_file: PathBuf::from(amendment_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| format!("fastswap-governance-bootstrap failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("FastSwap bootstrap serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "fastswap-governance-bootstrap-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let payload_file =
                flag_value(flags, "--payload-file").ok_or("missing --payload-file")?;
            let signed_amendment_file = flag_value(flags, "--signed-amendment-file")
                .ok_or("missing --signed-amendment-file")?;
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = assemble_signed_fastswap_governance_bootstrap(
                SignedFastSwapGovernanceBootstrapOptions {
                    data_dir: PathBuf::from(data_dir),
                    payload_file: PathBuf::from(payload_file),
                    signed_amendment_file: PathBuf::from(signed_amendment_file),
                    proposal_slot,
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("fastswap-governance-bootstrap-assemble failed: {error}")
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&batch).map_err(|error| {
                    format!("FastSwap bootstrap serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "fastpay-recovery-governance-bootstrap" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let payload_file =
                flag_value(flags, "--payload-file").ok_or("missing --payload-file")?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_fastpay_recovery_governance_bootstrap(
                FastPayRecoveryGovernanceBootstrapOptions {
                    data_dir: PathBuf::from(data_dir),
                    validators,
                    support,
                    veto_until_height,
                    payload_file: PathBuf::from(payload_file),
                    amendment_file: PathBuf::from(amendment_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("fastpay-recovery-governance-bootstrap failed: {error}")
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&batch).map_err(|error| {
                    format!("FastPay recovery bootstrap serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "fastpay-recovery-governance-bootstrap-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let payload_file =
                flag_value(flags, "--payload-file").ok_or("missing --payload-file")?;
            let signed_amendment_file = flag_value(flags, "--signed-amendment-file")
                .ok_or("missing --signed-amendment-file")?;
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = assemble_signed_fastpay_recovery_governance_bootstrap(
                SignedFastPayRecoveryGovernanceBootstrapOptions {
                    data_dir: PathBuf::from(data_dir),
                    payload_file: PathBuf::from(payload_file),
                    signed_amendment_file: PathBuf::from(signed_amendment_file),
                    proposal_slot,
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("fastpay-recovery-governance-bootstrap-assemble failed: {error}")
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&batch).map_err(|error| {
                    format!("FastPay recovery bootstrap serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "fastpay-committee-prepare" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let optional_height = |flag: &str| {
                flag_value(flags, flag)
                    .map(|value| value.parse::<u64>())
                    .transpose()
                    .map_err(|_| format!("{flag} must be a u64"))
            };
            let prepared =
                postfiat_node::fastpay_committee_prepare(postfiat_node::FastPayCommitteePrepareOptions {
                    data_dir: PathBuf::from(data_dir),
                    registry_file: flag_value(flags, "--registry-file").map(PathBuf::from),
                    valid_from_height: optional_height("--valid-from")?,
                    new_orders_through_height: optional_height("--new-orders-through")?,
                    verify_batch_file: flag_value(flags, "--verify-batch").map(PathBuf::from),
                    proposal_slot: optional_height("--proposal-slot")?,
                    min_window_blocks: optional_height("--min-window-blocks")?,
                    commitment_version: flag_value(flags, "--commitment-version")
                        .map(|value| value.parse::<u32>())
                        .transpose()
                        .map_err(|_| "--commitment-version must be 1 or 2".to_string())?,
                })
                .map_err(|error| format!("fastpay-committee-prepare refused: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&prepared).map_err(|error| {
                    format!("FastPay committee preparation serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "fastpay-committee-check" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let health = postfiat_node::fastpay_committee_check(Path::new(data_dir))
                .map_err(|error| format!("fastpay-committee-check failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&health).map_err(|error| {
                    format!("FastPay committee health serialization failed: {error}")
                })?
            );
            if health.state != postfiat_types::FASTPAY_COMMITTEE_HEALTH_OK {
                return Err(format!(
                    "FastPay committee {}: {}",
                    health.state,
                    health.warning.unwrap_or_default()
                ));
            }
            Ok(())
        }
        "fastpay-admission-export" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let out = flag_value(flags, "--out").ok_or("missing --out")?;
            let admission = postfiat_node::fastpay_admission_export(Path::new(data_dir))
                .map_err(|error| format!("fastpay-admission-export refused: {error}"))?;
            let json = serde_json::to_string_pretty(&admission)
                .map_err(|error| format!("FastPay admission serialization failed: {error}"))?;
            std::fs::write(out, format!("{json}\n"))
                .map_err(|error| format!("write --out `{out}` failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "out": out,
                    "committee_epoch": admission.committee.committee_epoch,
                    "registry_root": admission.committee.registry_root,
                    "validator_count": admission.committee.validators.len(),
                    "quorum": admission.committee.quorum,
                    "valid_from_height": admission.committee.valid_from_height,
                    "new_orders_through_height": admission.committee.new_orders_through_height,
                })
            );
            Ok(())
        }
        "fastswap-signer-export" => {
            // Offline only, with the validator's units stopped: the FastSwap
            // state the validator signer imports at initialization
            // (`validator-signer-serve --initialize-state --import-fastswap-state`).
            let data_dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let output = flag_value(flags, "--output").ok_or("missing --output")?;
            let export =
                crate::fastswap_service::fastswap_signer_export(Path::new(data_dir), validator_id)
                    .map_err(|error| format!("fastswap-signer-export failed: {error}"))?;
            let json = serde_json::to_vec_pretty(&export)
                .map_err(|error| format!("FastSwap export serialization failed: {error}"))?;
            std::fs::write(output, json)
                .map_err(|error| format!("write `{output}` failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "validator_id": export.validator_id,
                    "committee_epoch": export.committee_epoch,
                    "swaps": export.swaps.len(),
                    "exits": export.exits.len(),
                    "checkpoint_floor": export.checkpoint_floor,
                    "reservations": export.reservations.len(),
                    "controls": export.controls.len(),
                    "output": output,
                })
            );
            Ok(())
        }
        "consensus-signer-export" => {
            // Offline, with the validator's units stopped: the consensus
            // rounds the node recorded signing, which the validator signer
            // imports (`validator-signer-serve --import-consensus-marks`).
            let data_dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let output = flag_value(flags, "--output").ok_or("missing --output")?;
            let export = postfiat_node::consensus_signer_export(Path::new(data_dir), validator_id)
                .map_err(|error| format!("consensus-signer-export failed: {error}"))?;
            let json = serde_json::to_vec_pretty(&export)
                .map_err(|error| format!("consensus export serialization failed: {error}"))?;
            std::fs::write(output, json)
                .map_err(|error| format!("write `{output}` failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "validator_id": export.validator_id,
                    "committed_height": export.committed_height,
                    "marks": export.marks,
                    "output": output,
                })
            );
            Ok(())
        }
        "fastswap-store-migrate" => {
            // Offline only: both validator units must be stopped first (the
            // store lock check below cannot see a unit that has not opened it).
            let data_dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
            let options = postfiat_storage::fastswap_store::FastSwapStoreMigrationOptions {
                dry_run: flag_present(flags, "--dry-run"),
                backup_directory: flag_value(flags, "--backup-dir").map(PathBuf::from),
            };
            let report = postfiat_storage::fastswap_store::migrate_legacy_fastswap_store(
                &Path::new(data_dir).join("fastswap-v1"),
                &options,
            )
            .map_err(|error| format!("fastswap-store-migrate refused: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|error| {
                    format!("FastSwap migration report serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "fastswap-committee-migrate" => {
            // Offline only: both validator units must be stopped first.
            let data_dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
            let options = crate::fastswap_service::FastSwapCommitteeMigrationOptions {
                data_dir: PathBuf::from(data_dir),
                committee_file: PathBuf::from(
                    flag_value(flags, "--committee-file").ok_or("missing --committee-file")?,
                ),
                anchor_file: PathBuf::from(
                    flag_value(flags, "--anchor-file").ok_or("missing --anchor-file")?,
                ),
                backup_directory: flag_value(flags, "--backup-dir").map(PathBuf::from),
                validator_id: flag_value(flags, "--validator-id").map(str::to_owned),
                dry_run: flag_present(flags, "--dry-run"),
            };
            let report = crate::fastswap_service::fastswap_committee_migrate(&options)
                .map_err(|error| format!("fastswap-committee-migrate refused: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|error| {
                    format!("FastSwap committee migration report serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "vault-bridge-route-profile-governance" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let profile_file =
                flag_value(flags, "--profile-file").ok_or("missing --profile-file")?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_vault_bridge_route_profile_governance(
                VaultBridgeRouteProfileGovernanceOptions {
                    data_dir: PathBuf::from(data_dir),
                    validators,
                    support,
                    veto_until_height,
                    profile_file: PathBuf::from(profile_file),
                    tier4_finality_bootstrap_file: flag_value(
                        flags,
                        "--tier4-finality-bootstrap-file",
                    )
                    .map(PathBuf::from),
                    amendment_file: PathBuf::from(amendment_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("vault-bridge-route-profile-governance failed: {error}")
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&batch)
                    .map_err(|error| format!("route batch serialization failed: {error}"))?
            );
            Ok(())
        }
        "vault-bridge-route-profile-governance-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let profile_file =
                flag_value(flags, "--profile-file").ok_or("missing --profile-file")?;
            let signed_amendment_file = flag_value(flags, "--signed-amendment-file")
                .ok_or("missing --signed-amendment-file")?;
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = assemble_signed_vault_bridge_route_profile_governance(
                SignedVaultBridgeRouteProfileGovernanceOptions {
                    data_dir: PathBuf::from(data_dir),
                    profile_file: PathBuf::from(profile_file),
                    tier4_finality_bootstrap_file: flag_value(
                        flags,
                        "--tier4-finality-bootstrap-file",
                    )
                    .map(PathBuf::from),
                    signed_amendment_file: PathBuf::from(signed_amendment_file),
                    proposal_slot,
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("vault-bridge-route-profile-governance-assemble failed: {error}")
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&batch)
                    .map_err(|error| format!("signed route batch serialization failed: {error}"))?
            );
            Ok(())
        }
        "apply-governance-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let certificate_file = flag_value(flags, "--certificate-file").map(PathBuf::from);
            let receipts = apply_governance_batch(ApplyBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                certificate_file,
            })
            .map_err(|error| format!("apply-governance-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipts)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let address = flag_value(flags, "--address").ok_or("missing --address")?;
            let account = account(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                address,
            )
            .map_err(|error| format!("account failed: {error}"))?;
            let json = serde_json::to_string_pretty(&account)
                .map_err(|error| format!("account serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-tx" | "account_tx" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let address = flag_value(flags, "--address").ok_or("missing --address")?;
            let from_height = parse_optional_u64_flag(flags, "--from-height")?;
            let to_height = parse_optional_u64_flag(flags, "--to-height")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_tx(AccountTxQueryOptions {
                data_dir: PathBuf::from(data_dir),
                address: address.to_string(),
                from_height,
                to_height,
                limit,
            })
            .map_err(|error| format!("account-tx failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account_tx serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-tx-index-build" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = rebuild_account_tx_index(AccountTxIndexOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("account-tx-index-build failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account tx index build serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-tx-index-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = account_tx_index_status(AccountTxIndexOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("account-tx-index-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("account tx index status serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "transfer-fee-quote" | "transfer_fee_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let from = flag_value(flags, "--from").ok_or("missing --from")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let sequence = parse_optional_u64_flag(flags, "--sequence")?;
            let report = transfer_fee_quote(TransferFeeQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                from: from.to_string(),
                to: to.to_string(),
                amount,
                sequence,
                memo_type: flag_value(flags, "--memo-type").map(ToString::to_string),
                memo_format: flag_value(flags, "--memo-format").map(ToString::to_string),
                memo_data: flag_value(flags, "--memo-data").map(ToString::to_string),
            })
            .map_err(|error| format!("transfer-fee-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("transfer fee quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "asset-fee-quote" | "asset_fee_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            let sequence = parse_optional_u64_flag(flags, "--sequence")?;
            let report = asset_fee_quote(AssetFeeQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                source: source.to_string(),
                operation_json: operation_json.to_string(),
                sequence,
            })
            .map_err(|error| format!("asset-fee-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("asset fee quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "escrow-fee-quote" | "escrow_fee_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            let sequence = parse_optional_u64_flag(flags, "--sequence")?;
            let report = escrow_fee_quote(EscrowFeeQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                source: source.to_string(),
                operation_json: operation_json.to_string(),
                sequence,
            })
            .map_err(|error| format!("escrow-fee-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("escrow fee quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "nft-fee-quote" | "nft_fee_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            let sequence = parse_optional_u64_flag(flags, "--sequence")?;
            let report = nft_fee_quote(NftFeeQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                source: source.to_string(),
                operation_json: operation_json.to_string(),
                sequence,
            })
            .map_err(|error| format!("nft-fee-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("nft fee quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "offer-fee-quote" | "offer_fee_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            let sequence = parse_optional_u64_flag(flags, "--sequence")?;
            let report = offer_fee_quote(OfferFeeQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                source: source.to_string(),
                operation_json: operation_json.to_string(),
                sequence,
            })
            .map_err(|error| format!("offer-fee-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("offer fee quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "offer-info" | "offer_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let offer_id = flag_value(flags, "--offer-id").ok_or("missing --offer-id")?;
            let report = offer_info(OfferInfoOptions {
                data_dir: PathBuf::from(data_dir),
                offer_id: offer_id.to_string(),
            })
            .map_err(|error| format!("offer-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("offer info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-offers" | "account_offers" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_offers(AccountOffersOptions {
                data_dir: PathBuf::from(data_dir),
                account: account.to_string(),
                state: flag_value(flags, "--state").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("account-offers failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account offers serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "book-offers" | "book_offers" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let taker_gets_asset_id = flag_value(flags, "--taker-gets-asset-id")
                .ok_or("missing --taker-gets-asset-id")?;
            let taker_pays_asset_id = flag_value(flags, "--taker-pays-asset-id")
                .ok_or("missing --taker-pays-asset-id")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = book_offers(BookOffersOptions {
                data_dir: PathBuf::from(data_dir),
                taker_gets_asset_id: taker_gets_asset_id.to_string(),
                taker_pays_asset_id: taker_pays_asset_id.to_string(),
                limit,
            })
            .map_err(|error| format!("book-offers failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("book offers serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "atomic-settlement-template" | "atomic_settlement_template" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = atomic_settlement_template(AtomicSettlementTemplateOptions {
                data_dir: PathBuf::from(data_dir),
                left_owner: flag_value(flags, "--left-owner")
                    .ok_or("missing --left-owner")?
                    .to_string(),
                left_recipient: flag_value(flags, "--left-recipient")
                    .ok_or("missing --left-recipient")?
                    .to_string(),
                left_asset_id: flag_value(flags, "--left-asset-id")
                    .ok_or("missing --left-asset-id")?
                    .to_string(),
                left_amount: parse_u64_flag(flags, "--left-amount")?,
                right_owner: flag_value(flags, "--right-owner")
                    .ok_or("missing --right-owner")?
                    .to_string(),
                right_recipient: flag_value(flags, "--right-recipient")
                    .ok_or("missing --right-recipient")?
                    .to_string(),
                right_asset_id: flag_value(flags, "--right-asset-id")
                    .ok_or("missing --right-asset-id")?
                    .to_string(),
                right_amount: parse_u64_flag(flags, "--right-amount")?,
                condition: flag_value(flags, "--condition")
                    .ok_or("missing --condition")?
                    .to_string(),
                finish_after: parse_optional_u64_flag(flags, "--finish-after")?.unwrap_or(0),
                cancel_after: parse_u64_flag(flags, "--cancel-after")?,
                left_sequence: parse_optional_u64_flag(flags, "--left-sequence")?,
                right_sequence: parse_optional_u64_flag(flags, "--right-sequence")?,
            })
            .map_err(|error| format!("atomic-settlement-template failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("atomic settlement template serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-info" | "asset_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let report = asset_info(AssetInfoOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
            })
            .map_err(|error| format!("asset-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("asset info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "fx-fix-list" | "fx_fix_list" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = fx_fix_list(FxFixListOptions {
                data_dir: PathBuf::from(data_dir),
                base_asset_id: flag_value(flags, "--base-asset-id").map(ToString::to_string),
                quote_asset_id: flag_value(flags, "--quote-asset-id").map(ToString::to_string),
                active_only: flag_present(flags, "--active-only"),
                limit,
            })
            .map_err(|error| format!("fx-fix-list failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("fx fix list serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "external-lane-info" | "external_lane_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = external_lane_info(ExternalLaneInfoOptions {
                data_dir: PathBuf::from(data_dir),
                lane_id: flag_value(flags, "--lane-id").map(str::to_string),
                release_cursor: flag_value(flags, "--release-cursor")
                    .map(|value| {
                        value
                            .parse::<u64>()
                            .map_err(|_| "--release-cursor must be a u64".to_string())
                    })
                    .transpose()?,
                release_limit: flag_value(flags, "--release-limit")
                    .map(|value| {
                        value
                            .parse::<usize>()
                            .map_err(|_| "--release-limit must be a usize".to_string())
                    })
                    .transpose()?,
                export_cursor: flag_value(flags, "--export-cursor")
                    .map(|value| {
                        value
                            .parse::<u64>()
                            .map_err(|_| "--export-cursor must be a u64".to_string())
                    })
                    .transpose()?,
                export_limit: flag_value(flags, "--export-limit")
                    .map(|value| {
                        value
                            .parse::<usize>()
                            .map_err(|_| "--export-limit must be a usize".to_string())
                    })
                    .transpose()?,
            })
            .map_err(|error| format!("external-lane-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("external lane info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "external-lane-export-proof-input" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let input = external_lane_export_proof_input(ExternalLaneExportProofInputOptions {
                data_dir: PathBuf::from(data_dir),
                lane_id: flag_value(flags, "--lane-id").ok_or("missing --lane-id")?.to_string(),
                export_nonce: flag_value(flags, "--export-nonce")
                    .map(|value| {
                        value
                            .parse::<u64>()
                            .map_err(|_| "--export-nonce must be a u64".to_string())
                    })
                    .transpose()?,
                tx_id: flag_value(flags, "--tx-id").map(str::to_string),
                prior_checkpoint_block_id: flag_value(flags, "--prior-checkpoint")
                    .ok_or("missing --prior-checkpoint")?
                    .to_string(),
            })
            .map_err(|error| format!("external-lane-export-proof-input failed: {error}"))?;
            let output_dir = flag_value(flags, "--output-dir").ok_or("missing --output-dir")?;
            write_external_lane_export_proof_input(&input, Path::new(output_dir))
                .map_err(|error| format!("external-lane-export-proof-input failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "input": format!("{output_dir}/input.cbor"),
                    "expected_public_values": format!("{output_dir}/expected-public-values.json"),
                    "export_nonce": input.witness.packet.export_nonce,
                    "block_height": input.witness.block.header.height,
                    "rebuilt_from_archive": input.rebuilt_from_archive,
                })
            );
            Ok(())
        }
        "fx-fix-info" | "fx_fix_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let fix_packet_hash =
                flag_value(flags, "--fix-packet-hash").ok_or("missing --fix-packet-hash")?;
            let report = fx_fix_info(FxFixInfoOptions {
                data_dir: PathBuf::from(data_dir),
                fix_packet_hash: fix_packet_hash.to_string(),
            })
            .map_err(|error| format!("fx-fix-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("fx fix info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "fx-fix-reservation-info" | "fx_fix_reservation_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let reservation_id =
                flag_value(flags, "--reservation-id").ok_or("missing --reservation-id")?;
            let report = fx_fix_reservation_info(FxFixReservationInfoOptions {
                data_dir: PathBuf::from(data_dir),
                reservation_id: reservation_id.to_string(),
            })
            .map_err(|error| format!("fx-fix-reservation-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("fx fix reservation info serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-action-status" | "asset_orchard_action_status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let required = |flag: &str| {
                flag_value(flags, flag).ok_or_else(|| format!("missing {flag}"))
            };
            let report = asset_orchard_action_status(AssetOrchardActionStatusOptions {
                data_dir: PathBuf::from(data_dir),
                nullifiers: [
                    required("--nullifier-1")?.to_string(),
                    required("--nullifier-2")?.to_string(),
                ],
                output_commitments: [
                    required("--output-commitment-1")?.to_string(),
                    required("--output-commitment-2")?.to_string(),
                ],
            })
            .map_err(|error| format!("asset-orchard-action-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Asset-Orchard action status serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "fx-fix-quote" | "fx_fix_quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let fix_packet_hash =
                flag_value(flags, "--fix-packet-hash").ok_or("missing --fix-packet-hash")?;
            let report = fx_fix_quote(FxFixQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                fix_packet_hash: fix_packet_hash.to_string(),
                base_atoms: parse_u64_flag(flags, "--base-atoms")?,
            })
            .map_err(|error| format!("fx-fix-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("fx fix quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-lines" | "account_lines" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_lines(AccountLinesOptions {
                data_dir: PathBuf::from(data_dir),
                account: account.to_string(),
                issuer: flag_value(flags, "--issuer").map(ToString::to_string),
                asset_id: flag_value(flags, "--asset-id").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("account-lines failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account lines serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-assets" | "account_assets" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_assets(AccountAssetsOptions {
                data_dir: PathBuf::from(data_dir),
                account: account.to_string(),
                asset_id: flag_value(flags, "--asset-id").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("account-assets failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account assets serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "owned-objects" | "owned_objects" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let owner_public_key_hex = flag_value(flags, "--owner-public-key-hex")
                .ok_or("missing --owner-public-key-hex")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = owned_objects(OwnedObjectsOptions {
                data_dir: PathBuf::from(data_dir),
                owner_public_key_hex: owner_public_key_hex.to_string(),
                asset: flag_value(flags, "--asset").map(ToString::to_string),
                limit,
                cursor: flag_value(flags, "--cursor").map(ToString::to_string),
                omit_owner_keys: flags.iter().any(|flag| flag == "--omit-owner-keys"),
                include_inventory_revision: flags
                    .iter()
                    .any(|flag| flag == "--include-inventory-revision"),
                max_page_bytes: None,
            })
            .map_err(|error| format!("owned-objects failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("owned objects serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "issuer-assets" | "issuer_assets" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let issuer = flag_value(flags, "--issuer").ok_or("missing --issuer")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = issuer_assets(IssuerAssetsOptions {
                data_dir: PathBuf::from(data_dir),
                issuer: issuer.to_string(),
                limit,
            })
            .map_err(|error| format!("issuer-assets failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("issuer assets serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "escrow-info" | "escrow_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let escrow_id = flag_value(flags, "--escrow-id").ok_or("missing --escrow-id")?;
            let report = escrow_info(EscrowInfoOptions {
                data_dir: PathBuf::from(data_dir),
                escrow_id: escrow_id.to_string(),
            })
            .map_err(|error| format!("escrow-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("escrow info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-escrows" | "account_escrows" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_escrows(AccountEscrowsOptions {
                data_dir: PathBuf::from(data_dir),
                account: account.to_string(),
                role: flag_value(flags, "--role").map(ToString::to_string),
                state: flag_value(flags, "--state").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("account-escrows failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account escrows serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "nft-info" | "nft_info" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let nft_id = flag_value(flags, "--nft-id").ok_or("missing --nft-id")?;
            let report = nft_info(NftInfoOptions {
                data_dir: PathBuf::from(data_dir),
                nft_id: nft_id.to_string(),
            })
            .map_err(|error| format!("nft-info failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("nft info serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "account-nfts" | "account_nfts" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = account_nfts(AccountNftsOptions {
                data_dir: PathBuf::from(data_dir),
                account: account.to_string(),
                include_burned: flag_present(flags, "--include-burned"),
                cursor: flag_value(flags, "--cursor").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("account-nfts failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("account nfts serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "issuer-nfts" | "issuer_nfts" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let issuer = flag_value(flags, "--issuer").ok_or("missing --issuer")?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let report = issuer_nfts(IssuerNftsOptions {
                data_dir: PathBuf::from(data_dir),
                issuer: issuer.to_string(),
                collection_id: flag_value(flags, "--collection-id").map(ToString::to_string),
                include_burned: flag_present(flags, "--include-burned"),
                cursor: flag_value(flags, "--cursor").map(ToString::to_string),
                limit,
            })
            .map_err(|error| format!("issuer-nfts failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("issuer nfts serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "receipts" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let tx_id = flag_value(flags, "--tx-id").map(str::to_string);
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let receipt_log = receipts(ReceiptQueryOptions {
                data_dir: PathBuf::from(data_dir),
                tx_id,
                limit,
            })
            .map_err(|error| format!("receipts failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipt_log)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-attendance" => {
            // Per height and validator, from blocks alone: in the block's
            // certificate, carried later as a signed late vote, or absent.
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let from_height = flag_value(flags, "--from-height")
                .ok_or("missing --from-height")?
                .parse::<u64>()
                .map_err(|_| "--from-height must be a u64".to_string())?;
            let to_height = flag_value(flags, "--to-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--to-height must be a u64".to_string())
                })
                .transpose()?;
            let report = postfiat_node::block_clock::block_attendance(
                Path::new(data_dir),
                from_height,
                to_height,
            )
            .map_err(|error| format!("block attendance failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("block attendance serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "blocks" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let from_height = flag_value(flags, "--from-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--from-height must be a u64".to_string())
                })
                .transpose()?;
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let block_log = blocks(BlockQueryOptions {
                data_dir: PathBuf::from(data_dir),
                from_height,
                limit,
            })
            .map_err(|error| format!("blocks failed: {error}"))?;
            let json = serde_json::to_string_pretty(&block_log)
                .map_err(|error| format!("block serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "pfusdc-egress-witness" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let withdrawal_id = flag_value(flags, "--withdrawal-id")
                .ok_or("missing --withdrawal-id")?;
            let witness = pfusdc_egress_witness(PfUsdcEgressWitnessOptions {
                data_dir: PathBuf::from(data_dir),
                withdrawal_id: withdrawal_id.to_string(),
                prior_checkpoint_block_id: flag_value(flags, "--prior-checkpoint").map(str::to_string),
            })
            .map_err(|error| format!("pfusdc-egress-witness failed: {error}"))?;
            let json = serde_json::to_string_pretty(&witness)
                .map_err(|error| format!("pfUSDC egress witness serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "pfusdc-refund-witness" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let prior_checkpoint_block_id =
                flag_value(flags, "--prior-checkpoint").ok_or("missing --prior-checkpoint")?;
            let target_block_id =
                flag_value(flags, "--target-block").ok_or("missing --target-block")?;
            let witness = pfusdc_refund_witness(PfUsdcCheckpointWitnessOptions {
                data_dir: PathBuf::from(data_dir),
                prior_checkpoint_block_id: prior_checkpoint_block_id.to_string(),
                target_block_id: target_block_id.to_string(),
            }, flag_value(flags, "--deposit-id").ok_or("missing --deposit-id")?)
            .map_err(|error| format!("pfusdc-refund-witness failed: {error}"))?;
            let json = serde_json::to_string_pretty(&witness).map_err(|error| {
                format!("pfUSDC checkpoint witness serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "pfusdc-checkpoint-witness" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let prior_checkpoint_block_id =
                flag_value(flags, "--prior-checkpoint").ok_or("missing --prior-checkpoint")?;
            let target_block_id =
                flag_value(flags, "--target-block").ok_or("missing --target-block")?;
            let witness = pfusdc_checkpoint_witness(PfUsdcCheckpointWitnessOptions {
                data_dir: PathBuf::from(data_dir),
                prior_checkpoint_block_id: prior_checkpoint_block_id.to_string(),
                target_block_id: target_block_id.to_string(),
            })
            .map_err(|error| format!("pfusdc-checkpoint-witness failed: {error}"))?;
            let json = serde_json::to_string_pretty(&witness).map_err(|error| {
                format!("pfUSDC checkpoint witness serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "pftl-uniswap-receipt-witness" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let packet_hash = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
            let prior_checkpoint_block_id =
                flag_value(flags, "--prior-checkpoint").ok_or("missing --prior-checkpoint")?;
            let witness = pftl_uniswap_receipt_witness(PftlUniswapReceiptWitnessOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: flag_value(flags, "--route-id").map(str::to_string),
                packet_hash: packet_hash.to_string(),
                prior_checkpoint_block_id: prior_checkpoint_block_id.to_string(),
            })
            .map_err(|error| format!("pftl-uniswap-receipt-witness failed: {error}"))?;
            let json = serde_json::to_string_pretty(&witness).map_err(|error| {
                format!("PFTL-Uniswap receipt witness serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "pftl-uniswap-export-proof-input" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let prior_checkpoint_block_id = flag_value(flags, "--prior-checkpoint")
                .ok_or("missing --prior-checkpoint")?
                .to_string();
            let input = match (
                flag_value(flags, "--packet-hash"),
                flag_value(flags, "--target-block"),
            ) {
                (Some(packet_hash), None) => {
                    pftl_uniswap_export_proof_input(PftlUniswapExportProofInputOptions {
                        data_dir,
                        route_id: flag_value(flags, "--route-id").map(str::to_string),
                        packet_hash: packet_hash.to_string(),
                        prior_checkpoint_block_id,
                        base_route_config_digest: flag_value(flags, "--base-route-config")
                            .ok_or("missing --base-route-config")?
                            .to_string(),
                    })
                }
                (None, Some(target_block_id)) => {
                    pftl_uniswap_checkpoint_witness_v2(PfUsdcCheckpointWitnessOptions {
                        data_dir,
                        prior_checkpoint_block_id,
                        target_block_id: target_block_id.to_string(),
                    })
                }
                _ => return Err("name exactly one of --packet-hash and --target-block".to_string()),
            }
            .map_err(|error| format!("pftl-uniswap-export-proof-input failed: {error}"))?;
            let json = serde_json::to_string_pretty(&input)
                .map_err(|error| format!("export proof input serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "pftl-uniswap-mint-packet-digest" => {
            let packet_file =
                flag_value(flags, "--packet-file").ok_or("missing --packet-file")?;
            let packet_bytes = fs::read(packet_file)
                .map_err(|error| format!("mint packet read failed: {error}"))?;
            let packet: PftlUniswapMintPacketV2 = serde_json::from_slice(&packet_bytes)
                .map_err(|error| format!("mint packet decode failed: {error}"))?;
            packet
                .validate()
                .map_err(|error| format!("mint packet validation failed: {error}"))?;
            let packet_digest = packet
                .evm_digest()
                .map_err(|error| format!("mint packet digest failed: {error}"))?;
            let report = serde_json::json!({
                "schema": "postfiat-pftl-uniswap-mint-packet-digest-v1",
                "packet_file": packet_file,
                "packet_digest": packet_digest,
                "packet": packet,
            });
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("mint packet digest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-vote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let key_file = flag_value(flags, "--key-file")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(data_dir).join(VALIDATOR_KEYS_FILE));
            let validator_id = flag_value(flags, "--validator").map(str::to_string);
            let batch_file = flag_value(flags, "--batch-file").map(PathBuf::from);
            let proposal_file = flag_value(flags, "--proposal-file").map(PathBuf::from);
            let timeout_certificate_file =
                flag_value(flags, "--timeout-certificate-file").map(PathBuf::from);
            let block_height = flag_value(flags, "--height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--height must be a u64".to_string())
                })
                .transpose()?;
            let vote_file =
                PathBuf::from(flag_value(flags, "--vote-file").ok_or("missing --vote-file")?);
            let vote = create_block_vote(BlockVoteOptions {
                data_dir: PathBuf::from(data_dir),
                verify_block_log: !flags.contains(&"--skip-block-log-verify".to_string()),
                key_file,
                validator_id,
                batch_file,
                proposal_file,
                timeout_certificate_file,
                block_height,
                vote_file,
            })
            .map_err(|error| format!("block-vote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&vote)
                .map_err(|error| format!("block vote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-vote-equivocation" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let first_proposal_file = PathBuf::from(
                flag_value(flags, "--first-proposal-file")
                    .ok_or("missing --first-proposal-file")?,
            );
            let second_proposal_file = PathBuf::from(
                flag_value(flags, "--second-proposal-file")
                    .ok_or("missing --second-proposal-file")?,
            );
            let first_vote_file = PathBuf::from(
                flag_value(flags, "--first-vote-file").ok_or("missing --first-vote-file")?,
            );
            let second_vote_file = PathBuf::from(
                flag_value(flags, "--second-vote-file").ok_or("missing --second-vote-file")?,
            );
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence-file").ok_or("missing --evidence-file")?,
            );
            let evidence = detect_block_vote_equivocation(BlockVoteEquivocationOptions {
                data_dir: PathBuf::from(data_dir),
                first_proposal_file,
                second_proposal_file,
                first_vote_file,
                second_vote_file,
                evidence_file,
            })
            .map_err(|error| format!("block-vote-equivocation failed: {error}"))?;
            let json = serde_json::to_string_pretty(&evidence).map_err(|error| {
                format!("block vote equivocation serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "block-vote-equivocation-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let first_proposal_file = PathBuf::from(
                flag_value(flags, "--first-proposal-file")
                    .ok_or("missing --first-proposal-file")?,
            );
            let second_proposal_file = PathBuf::from(
                flag_value(flags, "--second-proposal-file")
                    .ok_or("missing --second-proposal-file")?,
            );
            let first_vote_file = PathBuf::from(
                flag_value(flags, "--first-vote-file").ok_or("missing --first-vote-file")?,
            );
            let second_vote_file = PathBuf::from(
                flag_value(flags, "--second-vote-file").ok_or("missing --second-vote-file")?,
            );
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence-file").ok_or("missing --evidence-file")?,
            );
            let evidence = verify_block_vote_equivocation(BlockVoteEquivocationOptions {
                data_dir: PathBuf::from(data_dir),
                first_proposal_file,
                second_proposal_file,
                first_vote_file,
                second_vote_file,
                evidence_file,
            })
            .map_err(|error| format!("block-vote-equivocation-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&evidence).map_err(|error| {
                format!("block vote equivocation verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "block-proposal-equivocation" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let first_proposal_file = PathBuf::from(
                flag_value(flags, "--first-proposal-file")
                    .ok_or("missing --first-proposal-file")?,
            );
            let second_proposal_file = PathBuf::from(
                flag_value(flags, "--second-proposal-file")
                    .ok_or("missing --second-proposal-file")?,
            );
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence-file").ok_or("missing --evidence-file")?,
            );
            let evidence = detect_block_proposal_equivocation(BlockProposalEquivocationOptions {
                data_dir: PathBuf::from(data_dir),
                first_proposal_file,
                second_proposal_file,
                evidence_file,
            })
            .map_err(|error| format!("block-proposal-equivocation failed: {error}"))?;
            let json = serde_json::to_string_pretty(&evidence).map_err(|error| {
                format!("block proposal equivocation serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "block-proposal-equivocation-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let first_proposal_file = PathBuf::from(
                flag_value(flags, "--first-proposal-file")
                    .ok_or("missing --first-proposal-file")?,
            );
            let second_proposal_file = PathBuf::from(
                flag_value(flags, "--second-proposal-file")
                    .ok_or("missing --second-proposal-file")?,
            );
            let evidence_file = PathBuf::from(
                flag_value(flags, "--evidence-file").ok_or("missing --evidence-file")?,
            );
            let evidence = verify_block_proposal_equivocation(BlockProposalEquivocationOptions {
                data_dir: PathBuf::from(data_dir),
                first_proposal_file,
                second_proposal_file,
                evidence_file,
            })
            .map_err(|error| format!("block-proposal-equivocation-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&evidence).map_err(|error| {
                format!("block proposal equivocation verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "block-certificate" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").map(PathBuf::from);
            let proposal_file = flag_value(flags, "--proposal-file").map(PathBuf::from);
            let timeout_certificate_file =
                flag_value(flags, "--timeout-certificate-file").map(PathBuf::from);
            let block_height = flag_value(flags, "--height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--height must be a u64".to_string())
                })
                .transpose()?;
            let vote_files =
                parse_csv_values(flag_value(flags, "--vote-files").ok_or("missing --vote-files")?)?
                    .into_iter()
                    .map(PathBuf::from)
                    .collect();
            let certificate_file = PathBuf::from(
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?,
            );
            let certificate = aggregate_block_certificate(BlockCertificateOptions {
                data_dir: PathBuf::from(data_dir),
                verify_block_log: !flags.contains(&"--skip-block-log-verify".to_string()),
                batch_file,
                proposal_file,
                timeout_certificate_file,
                block_height,
                vote_files,
                certificate_file,
            })
            .map_err(|error| format!("block-certificate failed: {error}"))?;
            let json = serde_json::to_string_pretty(&certificate)
                .map_err(|error| format!("block certificate serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-certificate-from-archive" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let block_file =
                PathBuf::from(flag_value(flags, "--block-file").ok_or("missing --block-file")?);
            let batch_file =
                PathBuf::from(flag_value(flags, "--batch-file").ok_or("missing --batch-file")?);
            let certificate_file = PathBuf::from(
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?,
            );
            let certificate = postfiat_node::reconstruct_block_certificate_from_archive(
                BlockCertificateFromArchiveOptions {
                    data_dir: PathBuf::from(data_dir),
                    block_file,
                    batch_file,
                    certificate_file,
                },
            )
            .map_err(|error| format!("block-certificate-from-archive failed: {error}"))?;
            let json = serde_json::to_string_pretty(&certificate).map_err(|error| {
                format!("block certificate from archive serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "rpc-catch-up" | "rpc-catch-up-certified-delta" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let source_host = flag_value(flags, "--source-host")
                .ok_or("missing --source-host")?
                .to_string();
            let source_rpc_port = flag_value(flags, "--source-rpc-port")
                .ok_or("missing --source-rpc-port")?
                .parse::<u16>()
                .map_err(|_| "--source-rpc-port must be a u16".to_string())?;
            let max_blocks = flag_value(flags, "--max-blocks")
                .unwrap_or("64")
                .parse::<usize>()
                .map_err(|_| "--max-blocks must be a usize".to_string())?;
            if max_blocks == 0 || max_blocks > DEFAULT_RPC_CATCH_UP_MAX_BLOCKS {
                return Err(format!(
                    "--max-blocks must be between 1 and {DEFAULT_RPC_CATCH_UP_MAX_BLOCKS}"
                ));
            }
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let work_dir = flag_value(flags, "--work-dir")
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("rpc_catchup"));
            // A full state audit holds the store for minutes. The follower
            // does not queue behind it: it leaves, the source tip record is
            // not renewed, and the replica refuses reads until the audit is over.
            if flag_present(flags, "--follow")
                && rpc_replica_audit_refusal(&data_dir, unix_now_secs()).is_some_and(|r| r.running)
            {
                println!(
                    "{}",
                    serde_json::json!({"schema": "postfiat-rpc-catch-up-v1", "status": "audit_running", "applied_count": 0})
                );
                return Ok(());
            }
            let options = RpcCatchUpOptions {
                data_dir,
                source_host,
                source_rpc_port,
                work_dir,
                max_blocks,
                timeout_ms,
                transport_source: None,
            };
            let report = if command == "rpc-catch-up-certified-delta" {
                let expected_height = flag_value(flags, "--expected-height")
                    .ok_or("missing --expected-height")?
                    .parse::<u64>()
                    .map_err(|_| "--expected-height must be a u64".to_string())?;
                let expected_block_hash = flag_value(flags, "--expected-block-hash")
                    .ok_or("missing --expected-block-hash")?
                    .to_string();
                let expected_state_root = flag_value(flags, "--expected-state-root")
                    .ok_or("missing --expected-state-root")?
                    .to_string();
                rpc_catch_up_certified_delta(
                    options,
                    expected_height,
                    expected_block_hash,
                    expected_state_root,
                )?
            } else if flag_present(flags, "--follow") {
                rpc_catch_up_follow(options)?
            } else {
                rpc_catch_up(options)?
            };
            // A replica's `rpc-serve` reads this record to know how far behind it is.
            if let Some(tip_file) = flag_value(flags, "--source-tip-file") {
                let source_height = report["source_height"]
                    .as_u64()
                    .ok_or("rpc catch-up report has no source_height")?;
                let local_height = report["local_height_after"]
                    .as_u64()
                    .ok_or("rpc catch-up report has no local_height_after")?;
                write_rpc_replica_source_tip(Path::new(tip_file), source_height, local_height)?;
            }
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("rpc catch-up serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "rpc-replica-audit" => {
            // The full state audit of a read replica, as its own job. While
            // it runs, and after it failed, the replica refuses reads.
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let report = run_rpc_replica_audit(&data_dir, |dir| {
                rpc_catch_up_verify_completed_state(dir).map(|_| ())
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|error| format!("rpc replica audit serialization failed: {error}"))?
            );
            if report.status == "passed" {
                Ok(())
            } else {
                Err(format!(
                    "rpc replica audit failed: {}",
                    report.reason.unwrap_or_default()
                ))
            }
        }
        "block-timeout-vote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let key_file = flag_value(flags, "--key-file")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(data_dir).join(VALIDATOR_KEYS_FILE));
            let validator_id = flag_value(flags, "--validator").map(str::to_string);
            let block_height = flag_value(flags, "--height")
                .ok_or("missing --height")?
                .parse::<u64>()
                .map_err(|_| "--height must be a u64".to_string())?;
            let view = flag_value(flags, "--view")
                .ok_or("missing --view")?
                .parse::<u64>()
                .map_err(|_| "--view must be a u64".to_string())?;
            let high_qc_id = flag_value(flags, "--high-qc").ok_or("missing --high-qc")?;
            let vote_file =
                PathBuf::from(flag_value(flags, "--vote-file").ok_or("missing --vote-file")?);
            let vote = create_block_timeout_vote(BlockTimeoutVoteOptions {
                data_dir: PathBuf::from(data_dir),
                verify_block_log: !flag_present(flags, "--skip-block-log-verify"),
                key_file,
                validator_id,
                block_height,
                view,
                high_qc_id: high_qc_id.to_string(),
                vote_file,
            })
            .map_err(|error| format!("block-timeout-vote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&vote)
                .map_err(|error| format!("block timeout vote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-timeout-certificate" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let block_height = flag_value(flags, "--height")
                .ok_or("missing --height")?
                .parse::<u64>()
                .map_err(|_| "--height must be a u64".to_string())?;
            let view = flag_value(flags, "--view")
                .ok_or("missing --view")?
                .parse::<u64>()
                .map_err(|_| "--view must be a u64".to_string())?;
            let vote_files =
                parse_csv_values(flag_value(flags, "--vote-files").ok_or("missing --vote-files")?)?
                    .into_iter()
                    .map(PathBuf::from)
                    .collect();
            let certificate_file = PathBuf::from(
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?,
            );
            let certificate = aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
                data_dir: PathBuf::from(data_dir),
                verify_block_log: !flag_present(flags, "--skip-block-log-verify"),
                block_height,
                view,
                vote_files,
                certificate_file,
            })
            .map_err(|error| format!("block-timeout-certificate failed: {error}"))?;
            let json = serde_json::to_string_pretty(&certificate).map_err(|error| {
                format!("block timeout certificate serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "block-timeout-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let certificate_file = PathBuf::from(
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?,
            );
            let certificate =
                verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
                    data_dir: PathBuf::from(data_dir),
                    verify_block_log: !flag_present(flags, "--skip-block-log-verify"),
                    certificate_file,
                })
                .map_err(|error| format!("block-timeout-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&certificate).map_err(|error| {
                format!("block timeout verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "certify-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_kind = flag_value(flags, "--batch-kind").map(str::to_string);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let validator_key_dir =
                flag_value(flags, "--validator-key-dir").ok_or("missing --validator-key-dir")?;
            let proposal_file =
                flag_value(flags, "--proposal-file").ok_or("missing --proposal-file")?;
            let vote_dir = flag_value(flags, "--vote-dir").ok_or("missing --vote-dir")?;
            let certificate_file =
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?;
            let block_height = flag_value(flags, "--height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--height must be a u64".to_string())
                })
                .transpose()?;
            let view = flag_value(flags, "--view")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--view must be a u64".to_string())
                })
                .transpose()?;
            let timeout_certificate_file =
                flag_value(flags, "--timeout-certificate-file").map(PathBuf::from);
            let report = certify_batch_round(BatchCertificateRoundOptions {
                data_dir: PathBuf::from(data_dir),
                batch_kind,
                batch_file: PathBuf::from(batch_file),
                validator_key_dir: PathBuf::from(validator_key_dir),
                vote_dir: PathBuf::from(vote_dir),
                proposal_file: PathBuf::from(proposal_file),
                certificate_file: PathBuf::from(certificate_file),
                block_height,
                view,
                timeout_certificate_file,
                skip_block_log_verify: flags.contains(&"--skip-block-log-verify".to_string()),
            })
            .map_err(|error| format!("certify-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("certify-batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "batch-archive" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_kind = flag_value(flags, "--batch-kind").map(str::to_string);
            let batch_id = flag_value(flags, "--batch-id").map(str::to_string);
            let limit = flag_value(flags, "--limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "--limit must be a usize".to_string())
                })
                .transpose()?;
            let archive = batch_archive(BatchArchiveQueryOptions {
                data_dir: PathBuf::from(data_dir),
                batch_kind,
                batch_id,
                limit,
            })
            .map_err(|error| format!("batch-archive failed: {error}"))?;
            let json = serde_json::to_string_pretty(&archive)
                .map_err(|error| format!("batch archive serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "export-envelope-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let epoch = flag_value(flags, "--epoch")
                .ok_or("missing --epoch")?
                .parse::<u64>()
                .map_err(|_| "--epoch must be a u64".to_string())?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let bundle = export_market_ops_replay_bundle(MarketOpsReplayBundleExportOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                epoch,
                bundle_dir: PathBuf::from(bundle_dir),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("export-envelope-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bundle).map_err(|error| {
                format!("market ops replay bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "replay-envelope" => {
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let report = replay_market_ops_bundle(MarketOpsReplayBundleVerifyOptions {
                bundle_dir: PathBuf::from(bundle_dir),
            })
            .map_err(|error| format!("replay-envelope failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("market ops replay report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        _ => unreachable!("run_cli_group_04 dispatch mismatch"),
    }
}
