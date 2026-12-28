#[cfg(test)]
mod validator_set_change_tests {
    //! Validator set changes on a running local network with consensus v2
    //! from block 2 (block 1 is a legacy certified round, as in the consensus
    //! v2 transport fleet) and the real transport: remove a validator, admit a new
    //! one, suspend and restore one, rotate a key. Each change is a signed
    //! governance block; rounds continue across the boundary, and every active
    //! node derives the same consensus v2 validator set at every height.

    use super::*;
    use postfiat_node::{
        active_validator_ids_for_block, active_validator_ids_for_node,
        assemble_signed_validator_registry_update, create_validator_registry_update,
        live_consensus_v2_context, sign_validator_registry_update_authorization,
        validator_registry_root_report, ValidatorRegistryAuthorizationSignOptions,
        ValidatorRegistryRootOptions, ValidatorRegistryUpdateAssembleOptions,
        ValidatorRegistryUpdateOptions,
    };
    use postfiat_types::ValidatorRegistryEntry;
    use std::io;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    const CHAIN_ID: &str = "postfiat-validator-set-change-test";
    /// A voter's service serves until its round has finished. How many
    /// connections a round opens depends on timing: the proposer dials a new
    /// one whenever a pooled stream has gone stale or slow.
    const ROUND_CONNECTION_BUDGET: usize = 100_000;

    struct Net {
        root: PathBuf,
        /// validator-0 to validator-6; validator-6 starts outside the set.
        dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        /// The topology with validator-6's address, written at admission.
        full_topology: postfiat_network::NetworkTopology,
        listeners: Vec<TcpListener>,
        /// Current private key of each validator, by index.
        keys: Vec<ValidatorKeyRecord>,
    }

    impl Drop for Net {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn reserve_ports(count: usize) -> (u16, Vec<TcpListener>) {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .subsec_nanos() as u16;
        for offset in 0..512u16 {
            let base = 30_000u16 + ((seed.wrapping_add(offset * 11)) % 20_000);
            let listeners = (0..count)
                .map(|index| TcpListener::bind(("127.0.0.1", base + index as u16 * 2)))
                .collect::<io::Result<Vec<_>>>();
            if let Ok(listeners) = listeners {
                return (base, listeners);
            }
        }
        panic!("could not reserve {count} transport ports");
    }

    fn write_private_json<T: serde::Serialize>(path: &Path, value: &T) {
        std::fs::write(path, serde_json::to_vec_pretty(value).expect("json")).expect("write");
        #[cfg(unix)]
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("mode");
    }

    fn net() -> Net {
        net_with_compact(None)
    }

    fn net_with_compact(compact: Option<u64>) -> Net {
        let root = std::env::temp_dir().join(format!(
            "postfiat-validator-set-change-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let dirs = (0..7)
            .map(|index| root.join(format!("validator-{index}")))
            .collect::<Vec<_>>();
        std::fs::create_dir_all(&root).unwrap();
        let genesis_file = root.join("genesis-fixture.json");
        let mut genesis = postfiat_types::Genesis::new_with_validator_count(CHAIN_ID, 6);
        genesis.consensus_v2_activation_height = Some(2);
        genesis.compact_vote_activation_height = compact;
        std::fs::write(&genesis_file, genesis.to_json().unwrap()).unwrap();
        for (index, dir) in dirs.iter().enumerate().take(6) {
            postfiat_node::init_from_genesis_file(postfiat_node::InitFromGenesisFileOptions {
                data_dir: dir.clone(),
                node_id: format!("validator-{index}"),
                genesis_file: genesis_file.clone(),
            })
            .expect("init validator");
        }
        let all: ValidatorKeyFile = serde_json::from_slice(
            &std::fs::read(dirs[0].join(VALIDATOR_KEYS_FILE)).expect("keys"),
        )
        .expect("keys json");
        let registry = std::fs::read(dirs[0].join(VALIDATOR_REGISTRY_FILE)).expect("registry");
        let mut keys = all.validators.clone();
        // validator-6: a key of its own, not yet registered.
        let seventh = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[77; 32]);
        let mut record = keys[0].clone();
        record.node_id = "validator-6".to_string();
        record.public_key_hex = bytes_to_hex(&seventh.public_key);
        record.private_key_hex = bytes_to_hex(&seventh.private_key);
        keys.push(record);
        // One common initial state, as the consensus v2 transport fleet
        // builds it: validator-0's genesis state exported and imported by the
        // other five.
        let snapshot = root.join("bootstrap-snapshot");
        export_snapshot(SnapshotExportOptions {
            data_dir: dirs[0].clone(),
            snapshot_dir: snapshot.clone(),
        })
        .expect("export common state");
        for (index, dir) in dirs.iter().enumerate().take(6).skip(1) {
            std::fs::remove_dir_all(dir).expect("clear replica");
            import_snapshot(SnapshotImportOptions {
                data_dir: dir.clone(),
                snapshot_dir: snapshot.clone(),
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import common state");
        }
        for (index, dir) in dirs.iter().enumerate().take(6) {
            std::fs::write(dir.join(VALIDATOR_REGISTRY_FILE), &registry).expect("registry");
            write_private_json(
                &dir.join(VALIDATOR_KEYS_FILE),
                &ValidatorKeyFile {
                    validators: vec![keys[index].clone()],
                },
            );
        }
        let topology_file = root.join("topology.json");
        let (base_port, listeners) = reserve_ports(7);
        prewarm_shielded_verifier_cache("validator set change test").expect("prewarm verifier");
        let topology = postfiat_node::write_topology_from_genesis_file(
            postfiat_node::TopologyFromGenesisFileOptions {
                genesis_file,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); 6]),
                output_file: topology_file.clone(),
            },
        )
        .expect("topology");
        // Admission changes the peer list and its authenticated topology ID,
        // while the genesis domain stays the same.
        let full_topology = postfiat_network::remote_topology(
            crate::transport_protocol::network_domain_from_topology(&topology),
            &vec!["127.0.0.1".to_string(); 7],
            base_port,
            base_port + 100,
        )
        .expect("seven-peer topology");
        assert_ne!(topology.topology_id, full_topology.topology_id);
        Net {
            root,
            dirs,
            topology_file,
            full_topology,
            listeners,
            keys,
        }
    }

    impl Net {
        /// The committee of the next block: the committed set with every
        /// registry update due at that height applied.
        fn active(&self) -> Vec<String> {
            active_validator_ids_for_block(&self.dirs[0], self.height() + 1).expect("active set")
        }

        fn index(id: &str) -> usize {
            id.trim_start_matches("validator-").parse().expect("index")
        }

        fn height(&self) -> u64 {
            status(NodeOptions {
                data_dir: self.dirs[0].clone(),
            })
            .expect("status")
            .block_height
        }

        fn key_file(&self, index: usize) -> PathBuf {
            let path = self.root.join(format!("validator-{index}.key.json"));
            write_private_json(
                &path,
                &ValidatorKeyFile {
                    validators: vec![self.keys[index].clone()],
                },
            );
            path
        }

        /// One certified round among the active validators, proposed by the
        /// leader for the next height. Returns the proposer.
        fn round(&self, kind: &str, batch_file: PathBuf) -> String {
            let active = self.active();
            let height = self.height() + 1;
            let proposer =
                postfiat_ordering_fast::leader_for_view(&active, height, 0).expect("leader");
            let label = format!("h{height}");
            let shutdown = Arc::new(AtomicBool::new(false));
            let mut handles = Vec::new();
            for id in &active {
                if id == &proposer {
                    continue;
                }
                let index = Self::index(id);
                let data_dir = self.dirs[index].clone();
                let topology_file = self.topology_file.clone();
                let vote_dir = data_dir.join(format!("{label}-votes"));
                let key_file = data_dir.join(VALIDATOR_KEYS_FILE);
                let listener = self.listeners[index].try_clone().expect("listener");
                let shutdown = Arc::clone(&shutdown);
                handles.push(std::thread::spawn(move || {
                    crate::transport_runtime::transport_validator_serve_inner(
                        data_dir,
                        topology_file,
                        key_file,
                        vote_dir,
                        Some("127.0.0.1".to_string()),
                        ROUND_CONNECTION_BUDGET,
                        60_000,
                        None,
                        true,
                        Some(TransportShieldedVerifierPrewarmReport {
                            schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                            requested: true,
                            total_ms: 0.0,
                            asset_orchard_swap_verifier_warm: true,
                            asset_orchard_swap_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_warm: true,
                            asset_orchard_private_egress_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_breakdown: None,
                        }),
                        false,
                        &mut Some(listener),
                        &shutdown,
                    )
                }));
            }
            let data_dir = self.dirs[Self::index(&proposer)].clone();
            let topology = read_topology_file(&self.topology_file).expect("topology");
            let local_status = status(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("local status");
            let (authenticated, required) =
                crate::transport_runtime::transport_authenticated_peer_health(
                    &data_dir,
                    &topology,
                    &local_status,
                    60_000,
                )
                .unwrap_or_else(|error| panic!("peer health at {height}: {error}"));
            assert_eq!(authenticated, active.len() - 1);
            assert_eq!(required, active.len() - 1);
            let round =
                transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                    data_dir: data_dir.clone(),
                    topology_file: self.topology_file.clone(),
                    batch_kind: Some(kind.to_string()),
                    batch_file,
                    key_file: data_dir.join(VALIDATOR_KEYS_FILE),
                    proposal_key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
                    require_local_proposer: true,
                    require_signed_proposal: true,
                    allow_peer_failures: false,
                    quorum_early_full_propagation: false,
                    artifact_dir: self.root.join(format!("{label}-artifacts")),
                    block_height: Some(height),
                    view: Some(0),
                    timeout_certificate_file: None,
                    timeout_ms: 60_000,
                    send_retries: 2,
                    retry_backoff_ms: 50,
                    vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                    local_apply_before_certified_send: false,
                    defer_certified_sends: false,
                    commit_processed_dir: None,
                    required_parent: None,
                });
            // The round has finished: close the proposer's pooled streams, then
            // stop the services.
            crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
                &self.topology_file,
            )
            .expect("close vote sessions");
            shutdown.store(true, Ordering::Release);
            round.unwrap_or_else(|error| panic!("round at {height} by {proposer}: {error}"));
            for handle in handles {
                let report = handle.join().expect("thread").expect("validator service");
                assert!(report.rejected.is_empty(), "{:?}", report.rejected);
            }
            self.assert_agreement(height, false);
            proposer
        }

        /// Every node of the committee that certified `height` (and, with
        /// `include_next`, every node of the next block's committee) is at
        /// `height` with one tip and state root, and derives the same next
        /// committee, consensus v2 domain and validator set. An admitted or
        /// restored node joins the check once it has the chain state.
        fn assert_agreement(&self, height: u64, include_next: bool) {
            let active = self.active();
            let mut members = active_validator_ids_for_node(NodeOptions {
                data_dir: self.dirs[0].clone(),
            })
            .expect("committed set");
            if include_next {
                members.extend(active.iter().cloned());
                members.sort();
                members.dedup();
            }
            let mut seen = None;
            for id in &members {
                let dir = &self.dirs[Self::index(id)];
                let report = status(NodeOptions {
                    data_dir: dir.clone(),
                })
                .expect("status");
                assert_eq!(report.block_height, height, "{id} height");
                let (domain, validators) = live_consensus_v2_context(dir).expect("context");
                let next_committee =
                    active_validator_ids_for_block(dir, height + 1).expect("next committee");
                let view = (
                    next_committee,
                    report.block_tip_hash,
                    report.state_root,
                    serde_json::to_string(&domain).unwrap(),
                    validators.validator_ids(),
                    validators.quorum,
                );
                match &seen {
                    None => seen = Some(view),
                    Some(first) => assert_eq!(first, &view, "{id} disagrees at {height}"),
                }
            }
            let (_, _, _, _, ids, quorum) = seen.unwrap();
            assert_eq!(ids, active, "consensus v2 set is the governed active set");
            assert_eq!(
                quorum,
                postfiat_ordering_fast::bft_quorum_threshold(active.len()).unwrap()
            );
        }

        fn transfer_round(&self) -> String {
            let height = self.height() + 1;
            let proposer =
                postfiat_ordering_fast::leader_for_view(&self.active(), height, 0).expect("leader");
            let batch = self.root.join(format!("h{height}-transfer.batch.json"));
            create_transfer_batch(BatchTransferOptions {
                data_dir: self.dirs[Self::index(&proposer)].clone(),
                key_file: Some(self.dirs[0].join("faucet_key.json")),
                to: format!("pf{}", "a".repeat(40)),
                amount: 1,
                batch_file: batch.clone(),
            })
            .expect("transfer batch");
            self.round("transparent", batch)
        }

        /// A signed registry update applied by a round: `op` on `subject`,
        /// with the record before and after. Signed by every active validator.
        fn registry_round(
            &self,
            op: &str,
            subject: &str,
            previous: Option<ValidatorRegistryEntry>,
            new: Option<ValidatorRegistryEntry>,
            new_validators: Vec<String>,
        ) -> String {
            self.registry_round_at(
                op,
                subject,
                previous,
                new,
                new_validators,
                self.height() + 1,
            )
        }

        fn registry_round_at(
            &self,
            op: &str,
            subject: &str,
            previous: Option<ValidatorRegistryEntry>,
            new: Option<ValidatorRegistryEntry>,
            new_validators: Vec<String>,
            activation_height: u64,
        ) -> String {
            let active = self.active();
            let height = self.height() + 1;
            let registry_path = self.dirs[0].join(VALIDATOR_REGISTRY_FILE);
            let registry: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&registry_path).unwrap()).unwrap();
            let mut after = registry.clone();
            let records = after["validators"].as_array_mut().unwrap();
            match op {
                "remove" | "suspend" => records.retain(|r| r["node_id"] != subject),
                // Both `remove` and `suspend` drop the subject's record from
                // `validator_registry.json`; `admit` and `reactivate` add it
                // back unless the record is already present.
                "admit" | "reactivate" if records.iter().any(|r| r["node_id"] == subject) => {}
                "admit" | "reactivate" => {
                    let entry = new.clone().unwrap();
                    records.push(serde_json::json!({
                        "node_id": entry.node_id,
                        "algorithm_id": entry.algorithm_id,
                        "public_key_hex": entry.public_key_hex,
                    }))
                }
                "rotate_key" => {
                    let record = records
                        .iter_mut()
                        .find(|r| r["node_id"] == subject)
                        .unwrap();
                    record["public_key_hex"] =
                        serde_json::json!(new.clone().unwrap().public_key_hex);
                }
                _ => unreachable!(),
            }
            let after_file = self.root.join(format!("h{height}-registry-after.json"));
            std::fs::write(&after_file, serde_json::to_vec(&after).unwrap()).unwrap();
            let root_of = |file: Option<PathBuf>, validators: &[String]| {
                validator_registry_root_report(ValidatorRegistryRootOptions {
                    data_dir: self.dirs[0].clone(),
                    registry_file: file,
                    validators: validators.to_vec(),
                })
                .expect("registry root")
                .registry_root
            };
            let previous_root = root_of(None, &active);
            let new_root = root_of(Some(after_file), &new_validators);
            let tag = format!("h{height}-{op}-{subject}");
            let write_entry = |name: &str, entry: &Option<ValidatorRegistryEntry>| {
                entry.as_ref().map(|entry| {
                    let path = self.root.join(format!("{tag}-{name}.json"));
                    std::fs::write(&path, serde_json::to_vec(entry).unwrap()).unwrap();
                    path
                })
            };
            let update_file = self.root.join(format!("{tag}.update.json"));
            create_validator_registry_update(ValidatorRegistryUpdateOptions {
                data_dir: self.dirs[0].clone(),
                validators: active.clone(),
                support: active.clone(),
                activation_height,
                previous_registry_root: previous_root,
                new_registry_root: new_root,
                previous_validators: active.clone(),
                new_validators,
                operation: op.to_string(),
                subject_node_id: subject.to_string(),
                previous_record_file: write_entry("previous", &previous),
                new_record_file: write_entry("new", &new),
                update_file: update_file.clone(),
            })
            .expect("registry update");
            let authorizations = active
                .iter()
                .map(|id| {
                    let file = self.root.join(format!("{tag}-{id}.auth.json"));
                    sign_validator_registry_update_authorization(
                        ValidatorRegistryAuthorizationSignOptions {
                            data_dir: self.dirs[0].clone(),
                            update_file: update_file.clone(),
                            validator: id.clone(),
                            validator_key_file: self.key_file(Self::index(id)),
                            proposal_slot: height,
                            expires_at_height: height + 6,
                            authorization_file: file.clone(),
                        },
                    )
                    .expect("sign registry update");
                    file
                })
                .collect();
            let signed = self.root.join(format!("{tag}.signed.json"));
            assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
                data_dir: self.dirs[0].clone(),
                update_file,
                authorization_files: authorizations,
                proposal_slot: height,
                output_file: signed.clone(),
            })
            .expect("assemble registry update");
            let batch = self.root.join(format!("{tag}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: self.dirs[0].clone(),
                amendment_file: None,
                registry_update_file: Some(signed),
                batch_file: batch.clone(),
            })
            .expect("governance batch");
            self.round("governance", batch)
        }

        fn entry(&self, index: usize, active: bool) -> ValidatorRegistryEntry {
            let key = &self.keys[index];
            ValidatorRegistryEntry {
                node_id: key.node_id.clone(),
                algorithm_id: key.algorithm_id.clone(),
                public_key_hex: key.public_key_hex.clone(),
                active,
            }
        }

        /// Brings `index` to validator-0's state (a node that was outside the
        /// set has no blocks to vote on), with its own key.
        fn sync_from_primary(&self, index: usize) {
            let snapshot = self.root.join(format!("sync-{index}-{}", self.height()));
            export_snapshot(SnapshotExportOptions {
                data_dir: self.dirs[0].clone(),
                snapshot_dir: snapshot.clone(),
            })
            .expect("export");
            let _ = std::fs::remove_dir_all(&self.dirs[index]);
            import_snapshot(SnapshotImportOptions {
                data_dir: self.dirs[index].clone(),
                snapshot_dir: snapshot,
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import");
            std::fs::copy(
                self.dirs[0].join(VALIDATOR_REGISTRY_FILE),
                self.dirs[index].join(VALIDATOR_REGISTRY_FILE),
            )
            .expect("registry");
            write_private_json(
                &self.dirs[index].join(VALIDATOR_KEYS_FILE),
                &ValidatorKeyFile {
                    validators: vec![self.keys[index].clone()],
                },
            );
        }

        /// A copy of `index`'s state now, to rewind it to later.
        fn snapshot(&self, index: usize, tag: &str) -> PathBuf {
            let snapshot = self.root.join(format!("{tag}-validator-{index}"));
            export_snapshot(SnapshotExportOptions {
                data_dir: self.dirs[index].clone(),
                snapshot_dir: snapshot.clone(),
            })
            .expect("export snapshot");
            snapshot
        }

        /// Rewinds `index` to `snapshot`, as a validator that was switched off
        /// there, and pulls one default 64-block window from validator-0 over
        /// the validator link, as its catch-up worker does.
        fn pull_one_window(&self, index: usize, snapshot: PathBuf) -> Result<u64, String> {
            std::fs::remove_dir_all(&self.dirs[index]).expect("rewind");
            import_snapshot(SnapshotImportOptions {
                data_dir: self.dirs[index].clone(),
                snapshot_dir: snapshot,
                node_id: Some(format!("validator-{index}")),
            })
            .expect("restore the earlier state");
            write_private_json(
                &self.dirs[index].join(VALIDATOR_KEYS_FILE),
                &ValidatorKeyFile {
                    validators: vec![self.keys[index].clone()],
                },
            );
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let server = {
                let stop = Arc::clone(&stop);
                let data_dir = self.dirs[0].clone();
                let topology_file = self.topology_file.clone();
                let listener = self.listeners[0].try_clone().expect("listener");
                std::thread::spawn(move || {
                    crate::transport_runtime::transport_validator_serve_inner(
                        data_dir.clone(),
                        topology_file,
                        data_dir.join(VALIDATOR_KEYS_FILE),
                        data_dir.join("catch-up-source-votes"),
                        Some("127.0.0.1".to_string()),
                        100,
                        5_000,
                        None,
                        true,
                        Some(TransportShieldedVerifierPrewarmReport {
                            schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                            requested: true,
                            total_ms: 0.0,
                            asset_orchard_swap_verifier_warm: true,
                            asset_orchard_swap_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_warm: true,
                            asset_orchard_private_egress_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_breakdown: None,
                        }),
                        false,
                        &mut Some(listener),
                        &stop,
                    )
                })
            };
            let topology = read_topology_file(&self.topology_file).expect("topology");
            let port = topology.peer("validator-0").expect("source").p2p_port;
            let session = TransportCatchUpSession::new(
                topology,
                format!("validator-{index}"),
                "validator-0".to_string(),
                status(NodeOptions {
                    data_dir: self.dirs[index].clone(),
                })
                .expect("returning status"),
                Default::default(),
            );
            let pulled = rpc_catch_up_follow(RpcCatchUpOptions {
                data_dir: self.dirs[index].clone(),
                source_host: "127.0.0.1".to_string(),
                source_rpc_port: port,
                work_dir: self.root.join(format!("catch-up-validator-{index}")),
                max_blocks: 64,
                timeout_ms: 5_000,
                transport_source: Some(Arc::clone(&session)),
            });
            stop.store(true, Ordering::Release);
            drop(session);
            server
                .join()
                .expect("source thread")
                .expect("source service");
            pulled.map(|_| {
                status(NodeOptions {
                    data_dir: self.dirs[index].clone(),
                })
                .expect("status after the pull")
                .block_height
            })
        }

        /// `index` holds validator-0's tip and state.
        fn assert_same_tip(&self, index: usize) {
            let tip = |dir: &PathBuf| {
                let report = status(NodeOptions {
                    data_dir: dir.clone(),
                })
                .expect("status");
                (
                    report.block_height,
                    report.block_tip_hash,
                    report.state_root,
                )
            };
            assert_eq!(tip(&self.dirs[index]), tip(&self.dirs[0]));
        }
    }

    fn ids(list: &[usize]) -> Vec<String> {
        let mut ids: Vec<String> = list.iter().map(|i| format!("validator-{i}")).collect();
        ids.sort();
        ids
    }

    #[test]
    fn compact_precommit_requires_matching_prepare_target() {
        let net = net_with_compact(Some(2));
        net.transfer_round();
        let parent = net.snapshot(0, "parent");
        let proposer = net.transfer_round();
        let file: BlockCertificateFile = serde_json::from_slice(
            &std::fs::read(net.root.join("h2-artifacts/block-certificate.json")).unwrap(),
        )
        .unwrap();
        let commit = file.consensus_v2_commit.unwrap();
        let mut request = TransportConsensusV2VoteRequest {
            prior_qcs: Vec::new(),
            phase: postfiat_types::ConsensusV2Phase::Precommit,
            proposal: commit.proposal,
            prepare_qc: Some(commit.prepare_qc),
            timeout_certificate: None,
        };
        let check = |r: &TransportConsensusV2VoteRequest| {
            crate::transport_runtime::check_request_vote_sets(&net.dirs[0], 2, 0, None, Some(r))
        };
        check(&request).unwrap();
        request.prepare_qc.as_mut().unwrap().round.view += 1;
        assert!(check(&request).is_err());
        request.prepare_qc.as_mut().unwrap().round = request.proposal.round;

        // Keep the valid QC intact. A different signed proposal at the
        // same round must fail the pair check even if each verifies alone.
        let fixture = net.root.join("proposal-fixture");
        restore(&parent, &fixture, &proposer);
        let mut block: BlockProposalFile = serde_json::from_slice(
            &std::fs::read(net.root.join("h2-artifacts/block-proposal.json")).unwrap(),
        )
        .unwrap();
        block.state_root = "00".repeat(48);
        request.proposal = postfiat_node::create_consensus_v2_proposal_for_block(
            &fixture,
            &block,
            None,
            &net.key_file(Net::index(&proposer)),
        )
        .unwrap();
        assert_ne!(
            request.prepare_qc.as_ref().unwrap().block.as_ref(),
            Some(&request.proposal.block)
        );
        assert_eq!(
            check(&request).unwrap_err(),
            "wrong forwarded prepare QC block"
        );
    }

    /// Four ordinary governance histories share a genesis and differ by one
    /// scheduled change. Each produces its own signed evidence for block 6.
    #[test]
    #[ignore = "four local six-validator governance histories"]
    fn compact_artifacts_use_the_scheduled_committee_at_their_height() {
        const R: u64 = 5;
        const H: u64 = R + 1;
        let mut net = net_with_compact(Some(2));
        assert_eq!(
            status(NodeOptions {
                data_dir: net.dirs[0].clone()
            })
            .unwrap()
            .compact_vote_activation_height,
            Some(2)
        );
        net.transfer_round();
        let seed_snapshot = net.snapshot(0, "common");
        let initial_keys = net.keys.clone();
        let faucet = net.dirs[0].join("faucet_key.json");
        let root = net.root.clone();
        let topology = std::fs::read(&net.topology_file).unwrap();
        let mut histories = Vec::new();
        for (label, operation, subject) in [
            ("rotation", "rotate_key", 1),
            ("removal", "remove", 1),
            ("admission", "admit", 6),
            ("control", "rotate_key", 2),
        ] {
            net.root = root.join(label);
            std::fs::create_dir(&net.root).unwrap();
            net.keys.clone_from(&initial_keys);
            std::fs::write(&net.topology_file, &topology).unwrap();
            net.dirs = (0..7)
                .map(|i| net.root.join(format!("validator-{i}")))
                .collect();
            for (i, dir) in net.dirs.iter().take(6).enumerate() {
                restore(&seed_snapshot, dir, &format!("validator-{i}"));
                write_private_json(
                    &dir.join(VALIDATOR_KEYS_FILE),
                    &ValidatorKeyFile {
                        validators: vec![net.keys[i].clone()],
                    },
                );
            }
            std::fs::copy(&faucet, net.dirs[0].join("faucet_key.json")).unwrap();
            let id = format!("validator-{subject}");
            let mut replacement = net.keys[subject].clone();
            if operation == "rotate_key" {
                let key = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[113; 32]);
                replacement.public_key_hex = bytes_to_hex(&key.public_key);
                replacement.private_key_hex = bytes_to_hex(&key.private_key);
            }
            let mut next_record = net.entry(subject, true);
            next_record
                .public_key_hex
                .clone_from(&replacement.public_key_hex);
            let mut members = net.active();
            if operation == "remove" {
                members.retain(|name| name != &id);
            }
            if operation == "admit" {
                members.push(id.clone());
            }
            net.registry_round_at(
                operation,
                &id,
                (operation != "admit").then(|| net.entry(subject, true)),
                (operation != "remove").then_some(next_record),
                members.clone(),
                R,
            );
            let lagging = net.root.join("receiver-h2");
            restore(&net.snapshot(0, "scheduled"), &lagging, "validator-0");
            let before = postfiat_node::consensus_v2_context_for_height(&lagging, R).unwrap();
            assert_eq!(before.0.committee_epoch, 1);
            assert_eq!(
                before.1.validators[1].public_key_hex,
                initial_keys[1].public_key_hex
            );
            for _ in 3..=R {
                net.transfer_round();
            }
            net.keys[subject] = replacement;
            if operation == "admit" {
                std::fs::write(
                    &net.topology_file,
                    serde_json::to_vec(&net.full_topology).unwrap(),
                )
                .unwrap();
                net.sync_from_primary(subject);
            } else if operation == "rotate_key" {
                write_private_json(
                    &net.dirs[subject].join(VALIDATOR_KEYS_FILE),
                    &ValidatorKeyFile {
                        validators: vec![net.keys[subject].clone()],
                    },
                );
            }
            let at_boundary = net.root.join("receiver-h5");
            restore(&net.snapshot(0, "boundary"), &at_boundary, "validator-0");
            net.transfer_round();
            let file = net
                .root
                .join(format!("h{H}-artifacts/block-certificate.json"));
            let json = std::fs::read_to_string(file).unwrap();
            let file: BlockCertificateFile = serde_json::from_str(&json).unwrap();
            let commit = file.consensus_v2_commit.as_ref().unwrap();
            let mut timeout_votes = Vec::new();
            let mut vote_files = Vec::new();
            let mut prepares = Vec::new();
            for member in &members {
                let key_file = net.key_file(Net::index(member));
                let vote_file = net.root.join(format!("{member}-timeout.json"));
                // Each validator records its own timeout on its own copy.
                let voter = net.root.join(format!("{member}-timeout-store"));
                restore(&net.root.join("boundary-validator-0"), &voter, member);
                prepares.push(
                    postfiat_node::create_consensus_v2_prepare_vote(
                        &voter,
                        &commit.proposal,
                        None,
                        &key_file,
                        member,
                    )
                    .unwrap(),
                );
                timeout_votes.push(
                    postfiat_node::create_block_timeout_vote(BlockTimeoutVoteOptions {
                        data_dir: voter,
                        verify_block_log: false,
                        key_file,
                        validator_id: Some(member.clone()),
                        block_height: H,
                        view: 1,
                        high_qc_id: "genesis".into(),
                        vote_file: vote_file.clone(),
                    })
                    .unwrap(),
                );
                vote_files.push(vote_file);
            }
            let tc = postfiat_node::aggregate_block_timeout_certificate(
                BlockTimeoutCertificateOptions {
                    data_dir: at_boundary.clone(),
                    verify_block_log: false,
                    block_height: H,
                    view: 1,
                    vote_files,
                    certificate_file: net.root.join("timeout.json"),
                },
            )
            .unwrap();
            let caught_up = net.dirs[0].clone();
            // Every source has both durable sidecars, including replicas that
            // received the commit without collecting the individual QCs.
            for qc in [&commit.prepare_qc, &commit.precommit_qc] {
                postfiat_node::persist_consensus_v2_qc(&caught_up, qc).unwrap();
            }
            let expected = postfiat_node::consensus_v2_context_for_height(&caught_up, H).unwrap();
            assert_eq!(expected.0.committee_epoch, 2);
            assert_eq!(expected.1.validator_ids(), members);
            if operation != "remove" {
                assert_eq!(
                    expected
                        .1
                        .validators
                        .iter()
                        .find(|v| v.validator_id == id)
                        .unwrap()
                        .public_key_hex,
                    net.keys[subject].public_key_hex
                );
            }
            for receiver in [&lagging, &at_boundary, &caught_up] {
                assert_eq!(
                    postfiat_node::consensus_v2_context_for_height(receiver, H).unwrap(),
                    expected
                );
                assert_eq!(
                    postfiat_node::consensus_v2_context_for_height(receiver, R).unwrap(),
                    before
                );
            }
            histories.push((
                [lagging, at_boundary, caught_up],
                json,
                commit.clone(),
                prepares,
                timeout_votes,
                tc,
            ));
        }
        for (i, (receivers, ..)) in histories.iter().enumerate() {
            for receiver in receivers {
                let (domain, set) =
                    postfiat_node::consensus_v2_context_for_height(receiver, H).unwrap();
                for (j, (source, json, commit, prepares, timeouts, tc)) in
                    histories.iter().enumerate()
                {
                    let agrees = i == j;
                    let artifacts = source[2].parent().unwrap().join(format!("h{H}-artifacts"));
                    let proposal: BlockProposalFile = serde_json::from_slice(
                        &std::fs::read(artifacts.join("block-proposal.json")).unwrap(),
                    )
                    .unwrap();
                    for id in &commit.prepare_qc.validators {
                        let path = artifacts
                            .join("votes")
                            .join(format!("{id}.block_vote.json"));
                        assert_eq!(
                            postfiat_node::read_block_vote_for_verified_proposal(
                                receiver, &proposal, &path
                            )
                            .is_ok(),
                            agrees
                        );
                    }
                    for vote in prepares {
                        assert_eq!(
                            postfiat_ordering_fast::verify_consensus_v2_vote(&domain, &set, vote)
                                .is_ok(),
                            agrees
                        );
                    }
                    assert_eq!(
                        postfiat_node::check_transport_certificate(receiver, json).is_ok(),
                        agrees
                    );
                    for vote in timeouts {
                        assert_eq!(
                            postfiat_node::verify_block_timeout_vote_file(receiver, vote).is_ok(),
                            agrees
                        );
                    }
                    assert_eq!(
                        postfiat_node::verify_block_timeout_certificate(receiver, tc).is_ok(),
                        agrees
                    );
                    let request = TransportConsensusV2VoteRequest {
                        prior_qcs: Vec::new(),
                        phase: postfiat_types::ConsensusV2Phase::Precommit,
                        proposal: commit.proposal.clone(),
                        prepare_qc: Some(commit.prepare_qc.clone()),
                        timeout_certificate: None,
                    };
                    assert_eq!(
                        crate::transport_runtime::check_request_vote_sets(
                            receiver,
                            H,
                            0,
                            None,
                            Some(&request)
                        )
                        .is_ok(),
                        agrees
                    );
                    for qc in [&commit.prepare_qc, &commit.precommit_qc] {
                        let result = postfiat_node::persist_consensus_v2_qc(receiver, qc);
                        assert_eq!(result.is_ok(), agrees);
                        let reference = postfiat_ordering_fast::consensus_v2_qc_ref(qc).unwrap();
                        let mut copied = None;
                        if !agrees {
                            let filename = std::fs::read_dir(
                                source[2].join(postfiat_node::CONSENSUS_V2_QC_DIR),
                            )
                            .unwrap()
                            .map(|entry| entry.unwrap().file_name())
                            .find(|name| {
                                name.to_string_lossy()
                                    .ends_with(&format!("{}.json", qc.certificate_id))
                            })
                            .unwrap();
                            let target = receiver.join(postfiat_node::CONSENSUS_V2_QC_DIR);
                            std::fs::create_dir_all(&target).unwrap();
                            let path = target.join(&filename);
                            std::fs::copy(
                                source[2]
                                    .join(postfiat_node::CONSENSUS_V2_QC_DIR)
                                    .join(&filename),
                                &path,
                            )
                            .unwrap();
                            copied = Some(path);
                        }
                        let stored = postfiat_node::read_stored_consensus_v2_qc(
                            receiver, &qc.domain, &reference,
                        );
                        if agrees {
                            assert_eq!(stored.unwrap().as_ref(), Some(qc));
                        } else {
                            assert!(stored.is_err());
                            std::fs::remove_file(copied.unwrap()).unwrap();
                        }
                    }
                }
            }
        }
        net.root = root;
    }

    fn restore(snapshot: &Path, directory: &Path, node_id: &str) {
        import_snapshot(SnapshotImportOptions {
            data_dir: directory.to_owned(),
            snapshot_dir: snapshot.to_owned(),
            node_id: Some(node_id.to_owned()),
        })
        .expect("restore test replica");
    }

    /// A validator switched off before a key rotation pulls the rotation and
    /// the next block, certified under the new key, in one window: each block
    /// is checked against the registry in force at its height.
    #[test]
    #[ignore = "a real-transport network; CI runs it alone (rust-ci.yml)"]
    fn a_returning_validator_pulls_one_window_across_a_key_rotation() {
        rotation_window(None);
    }

    #[test]
    #[ignore = "six loopback peers across a registry rotation"]
    fn compact_rotation_window_checks_delayed_evidence() {
        rotation_window(Some(3));
    }

    fn rotation_window(compact: Option<u64>) {
        let mut net = net_with_compact(compact);
        net.transfer_round();
        net.transfer_round();
        let before = net.snapshot(5, "before-rotation");
        let previous = net.entry(1, true);
        let replacement = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[113; 32]);
        let mut rotated = previous.clone();
        rotated.public_key_hex = bytes_to_hex(&replacement.public_key);
        net.registry_round(
            "rotate_key",
            "validator-1",
            Some(previous),
            Some(rotated),
            ids(&[0, 1, 2, 3, 4, 5]),
        );
        net.keys[1].public_key_hex = bytes_to_hex(&replacement.public_key);
        net.keys[1].private_key_hex = bytes_to_hex(&replacement.private_key);
        write_private_json(
            &net.dirs[1].join(VALIDATOR_KEYS_FILE),
            &ValidatorKeyFile {
                validators: vec![net.keys[1].clone()],
            },
        );
        net.transfer_round();
        assert_eq!(net.height(), 4);

        let height = net
            .pull_one_window(5, before)
            .unwrap_or_else(|error| panic!("pull across the key rotation: {error}"));
        assert_eq!(height, 4);
        if compact.is_some() {
            let old = postfiat_node::compact_vote_registry_at(&net.dirs[5], 3).unwrap();
            let new = postfiat_node::compact_vote_registry_at(&net.dirs[5], 4).unwrap();
            assert_ne!(old["registry_root"], new["registry_root"]);
            assert_ne!(old["committee_root"], new["committee_root"]);
            for h in [3u64, 4] {
                let block = NodeStore::new(&net.dirs[5]).read_blocks().unwrap().blocks
                    [(h - 1) as usize]
                    .clone();
                let (domain, set) =
                    postfiat_node::consensus_v2_context_for_height(&net.dirs[5], h).unwrap();
                let commit = block.header.consensus_v2_commit.unwrap();
                assert!(commit.precommit_qc.votes.legacy().is_none());
                postfiat_ordering_fast::verify_consensus_v2_commit(
                    &domain,
                    &set,
                    &commit,
                    &Default::default(),
                    None,
                )
                .unwrap();
            }
        }
        net.assert_same_tip(5);
    }

    /// The same across a removal: the block after it is certified by the
    /// five remaining validators. (The registry before the removal holds
    /// their keys too, so this window also verified before blocks were
    /// checked one by one.)
    #[test]
    #[ignore = "a real-transport network; CI runs it alone (rust-ci.yml)"]
    fn a_returning_validator_pulls_one_window_across_a_removal() {
        let net = net();
        net.transfer_round();
        net.transfer_round();
        let before = net.snapshot(5, "before-removal");
        net.registry_round(
            "remove",
            "validator-4",
            Some(net.entry(4, true)),
            None,
            ids(&[0, 1, 2, 3, 5]),
        );
        net.transfer_round();
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 5]));
        assert_eq!(net.height(), 4);

        let height = net
            .pull_one_window(5, before)
            .unwrap_or_else(|error| panic!("pull across the removal: {error}"));
        assert_eq!(height, 4);
        net.assert_same_tip(5);
    }

    /// The same across an admission: the block after it is certified by
    /// seven validators, one of them unknown to the registry before it.
    #[test]
    #[ignore = "a real-transport network; CI runs it alone (rust-ci.yml)"]
    fn a_returning_validator_pulls_one_window_across_an_admission() {
        let net = net();
        net.transfer_round();
        net.transfer_round();
        let before = net.snapshot(5, "before-admission");
        std::fs::write(
            &net.topology_file,
            serde_json::to_vec_pretty(&net.full_topology).unwrap(),
        )
        .unwrap();
        net.registry_round(
            "admit",
            "validator-6",
            None,
            Some(net.entry(6, true)),
            ids(&[0, 1, 2, 3, 4, 5, 6]),
        );
        net.sync_from_primary(6);
        net.transfer_round();
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 4, 5, 6]));
        assert_eq!(net.height(), 4);

        let height = net
            .pull_one_window(5, before)
            .unwrap_or_else(|error| panic!("pull across the admission: {error}"));
        assert_eq!(height, 4);
        net.assert_same_tip(5);
    }

    #[test]
    #[ignore = "a real-transport network for about 20 minutes; CI runs it alone (rust-ci.yml)"]
    fn validator_set_changes_on_a_running_consensus_v2_network() {
        let started = std::time::Instant::now();
        let mut net = net();
        net.transfer_round();
        net.transfer_round();
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 4, 5]));

        // Remove validator-5: from the next block five validators, quorum 4.
        let previous = net.entry(5, true);
        net.registry_round(
            "remove",
            "validator-5",
            Some(previous),
            None,
            ids(&[0, 1, 2, 3, 4]),
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: net.dirs[0].clone(),
            })
            .expect("verify blocks right after remove")
            .verified
        );
        let at = net.height();
        let mut proposers = Vec::new();
        for _ in 0..5 {
            proposers.push(net.transfer_round());
        }
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 4]));
        assert!(!proposers.contains(&"validator-5".to_string()));
        eprintln!(
            "set-change | removed validator-5 at {at}; next 5 blocks by {proposers:?}, quorum 4"
        );

        // Admit validator-6: it gets the chain state, then votes and proposes.
        let admitted = net.entry(6, true);
        // Its address goes into every node's topology before the admission
        // block, as an operator would distribute the new peer list.
        std::fs::write(
            &net.topology_file,
            serde_json::to_vec_pretty(&net.full_topology).unwrap(),
        )
        .unwrap();
        net.registry_round(
            "admit",
            "validator-6",
            None,
            Some(admitted),
            ids(&[0, 1, 2, 3, 4, 6]),
        );
        let at = net.height();
        net.sync_from_primary(6);
        net.assert_agreement(at, true);
        let mut proposers = Vec::new();
        for _ in 0..6 {
            proposers.push(net.transfer_round());
        }
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 4, 6]));
        assert!(
            proposers.contains(&"validator-6".to_string()),
            "{proposers:?}"
        );
        eprintln!(
            "set-change | admitted validator-6 at {at}; next 6 blocks by {proposers:?}, quorum 5"
        );

        // Suspend validator-2, then restore it.
        let previous = net.entry(2, true);
        let suspended = ValidatorRegistryEntry {
            active: false,
            ..previous.clone()
        };
        net.registry_round(
            "suspend",
            "validator-2",
            Some(previous),
            Some(suspended.clone()),
            ids(&[0, 1, 3, 4, 6]),
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: net.dirs[0].clone(),
            })
            .expect("verify blocks right after suspend")
            .verified
        );
        let suspended_at = net.height();
        net.transfer_round();
        net.transfer_round();
        assert_eq!(net.active(), ids(&[0, 1, 3, 4, 6]));
        let restored = net.entry(2, true);
        net.registry_round(
            "reactivate",
            "validator-2",
            Some(suspended),
            Some(restored),
            ids(&[0, 1, 2, 3, 4, 6]),
        );
        let restored_at = net.height();
        net.sync_from_primary(2);
        net.assert_agreement(restored_at, true);
        for _ in 0..6 {
            net.transfer_round();
        }
        assert_eq!(net.active(), ids(&[0, 1, 2, 3, 4, 6]));
        eprintln!("set-change | suspended validator-2 at {suspended_at}, restored at {restored_at}; chain continued");

        // Rotate validator-1's key; it votes with the new key afterwards.
        let previous = net.entry(1, true);
        let replacement = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[111; 32]);
        let mut rotated = previous.clone();
        rotated.public_key_hex = bytes_to_hex(&replacement.public_key);
        net.registry_round(
            "rotate_key",
            "validator-1",
            Some(previous),
            Some(rotated.clone()),
            ids(&[0, 1, 2, 3, 4, 6]),
        );
        let rotated_at = net.height();
        net.keys[1].public_key_hex = bytes_to_hex(&replacement.public_key);
        net.keys[1].private_key_hex = bytes_to_hex(&replacement.private_key);
        write_private_json(
            &net.dirs[1].join(VALIDATOR_KEYS_FILE),
            &ValidatorKeyFile {
                validators: vec![net.keys[1].clone()],
            },
        );
        let mut proposers = Vec::new();
        for _ in 0..6 {
            proposers.push(net.transfer_round());
        }
        let (_, validators) = live_consensus_v2_context(&net.dirs[0]).unwrap();
        let key = validators
            .validators
            .iter()
            .find(|v| v.validator_id == "validator-1")
            .unwrap()
            .public_key_hex
            .clone();
        assert_eq!(key, rotated.public_key_hex);
        assert!(
            proposers.contains(&"validator-1".to_string()),
            "{proposers:?}"
        );
        eprintln!("set-change | rotated validator-1's key at {rotated_at}; it proposed again under the new key");

        // Every block replays from genesis.
        let verified = verify_blocks(NodeOptions {
            data_dir: net.dirs[0].clone(),
        })
        .expect("verify blocks");
        assert!(verified.verified);
        eprintln!(
            "set-change | {} blocks, verify-blocks ok, {} ms",
            verified.block_count,
            started.elapsed().as_millis()
        );
    }
}
