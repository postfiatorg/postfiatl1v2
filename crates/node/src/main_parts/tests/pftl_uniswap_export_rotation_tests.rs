#[cfg(test)]
mod pftl_uniswap_export_rotation_tests {
    //! Committee rotations on a running local consensus v2 network, exported
    //! for the V2 export guest by the node's own exporter.
    //!
    //! Every signature here is made by the chain's own code. Each round runs
    //! the real transport path. Each registry update is created, authorized,
    //! assembled and checked by the node's governance commands
    //! (`create_validator_registry_update`,
    //! `sign_validator_registry_update_authorization`,
    //! `assemble_signed_validator_registry_update`). The test reads the chain's
    //! two committee numbers back from what it signed and checks that the
    //! guest accepts it. A change to either number in the chain, or to the
    //! guest's rule for it, fails here.
    //!
    //! With `PFTL_EXPORT_V2_FIXTURE_DIR` set, the exported inputs are also
    //! written there. Those files are the rotation fixtures of
    //! `crates/pftl_uniswap_proofs`, so each one is a recorded chain run.

    use super::*;
    use postfiat_node::{
        active_validator_ids_for_block, assemble_signed_validator_registry_update,
        create_validator_registry_update, init_from_genesis_file, live_consensus_v2_context,
        pftl_uniswap_checkpoint_proof_input_v2, pftl_uniswap_checkpoint_witness_v2,
        sign_validator_registry_update_authorization, validator_registry_root_report,
        write_topology_from_genesis_file, PfUsdcCheckpointWitnessOptions,
        TopologyFromGenesisFileOptions, ValidatorRegistryAuthorizationSignOptions,
        ValidatorRegistryRootOptions, ValidatorRegistryUpdateAssembleOptions,
        ValidatorRegistryUpdateOptions,
    };
    use postfiat_pftl_uniswap_proofs::{v2::ExportProofInput, PftlUniswapCheckpointProofWitnessV1};
    use postfiat_types::{BlockRecord, Genesis, GovernanceActionBatch, PfUsdcEgressFinalityStepV1};
    use std::collections::{BTreeMap, BTreeSet};
    use std::io;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub(super) const CHAIN_ID: &str = "postfiat-pftl-export-rotation-test";
    /// Key rotations before the crossing one. Its block is then signed at
    /// consensus-v2 domain epoch 7 and its authorizations carry 6.
    const PRIOR_ROTATIONS: u64 = 6;
    /// The crossing rotation's block height. Consensus v2 starts at block 2,
    /// the prior rotations take blocks 3 to 8, and one transfer block at 9
    /// separates them from it.
    const CROSSING_HEIGHT: u64 = 3 + PRIOR_ROTATIONS + 1;
    pub(super) const GOVERNANCE: &str = "governance";
    pub(super) const TRANSPARENT: &str = "transparent";

    /// A rotated key, installed on its node once the chain certifies the block
    /// from which the new key signs.
    struct UpcomingKey {
        subject: usize,
        activation_height: u64,
        public_key_hex: String,
        private_key_hex: String,
    }

    pub(super) struct Net {
        pub(super) root: PathBuf,
        pub(super) dirs: Vec<PathBuf>,
        topology_file: PathBuf,
        listeners: Vec<TcpListener>,
        /// Current key of each validator, by index.
        pub(super) keys: Vec<ValidatorKeyRecord>,
        upcoming: Vec<UpcomingKey>,
        /// The consensus-v2 domain epoch the chain derived for each block it
        /// then certified, by height: `live_consensus_v2_context` before the
        /// round.
        chain_epoch_of_block: BTreeMap<u64, u64>,
        /// The committee epoch the chain put on the old committee's
        /// authorizations of a registry update, by proposal slot.
        chain_authorization_epoch: BTreeMap<u64, u64>,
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
            let base = 30_000u16 + ((seed.wrapping_add(offset * 13)) % 20_000);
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

    /// Six validators with one common initial state, consensus v2 from block 2.
    fn net() -> Net {
        net_with(|_| {})
    }

    /// [`net`] on a genesis changed by `edit` before the first block.
    pub(super) fn net_with(edit: impl FnOnce(&mut Genesis)) -> Net {
        let root = std::env::temp_dir().join(format!(
            "postfiat-pftl-export-rotation-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let dirs = (0..6)
            .map(|index| root.join(format!("validator-{index}")))
            .collect::<Vec<_>>();
        for (index, dir) in dirs.iter().enumerate() {
            init_consensus_v2(InitConsensusV2Options {
                data_dir: dir.clone(),
                chain_id: CHAIN_ID.to_string(),
                node_id: format!("validator-{index}"),
                validator_count: 6,
                activation_height: 2,
                storage_activation_height: None,
            })
            .expect("init validator");
        }
        let mut genesis = NodeStore::new(&dirs[0]).read_genesis().expect("genesis");
        edit(&mut genesis);
        let genesis_file = root.join("genesis.json");
        std::fs::write(&genesis_file, genesis.to_json().expect("genesis")).expect("write genesis");
        std::fs::remove_dir_all(&dirs[0]).expect("clear validator-0");
        init_from_genesis_file(InitFromGenesisFileOptions {
            data_dir: dirs[0].clone(),
            node_id: "validator-0".to_string(),
            genesis_file: genesis_file.clone(),
        })
        .expect("init validator-0 on the edited genesis");
        let keys: ValidatorKeyFile = serde_json::from_slice(
            &std::fs::read(dirs[0].join(VALIDATOR_KEYS_FILE)).expect("keys"),
        )
        .expect("keys json");
        let registry = std::fs::read(dirs[0].join(VALIDATOR_REGISTRY_FILE)).expect("registry");
        let keys = keys.validators.clone();
        let snapshot = root.join("bootstrap-snapshot");
        export_snapshot(SnapshotExportOptions {
            data_dir: dirs[0].clone(),
            snapshot_dir: snapshot.clone(),
        })
        .expect("export common state");
        for (index, dir) in dirs.iter().enumerate().skip(1) {
            std::fs::remove_dir_all(dir).expect("clear replica");
            import_snapshot(SnapshotImportOptions {
                data_dir: dir.clone(),
                snapshot_dir: snapshot.clone(),
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import common state");
        }
        for (index, dir) in dirs.iter().enumerate() {
            std::fs::write(dir.join(VALIDATOR_REGISTRY_FILE), &registry).expect("registry");
            write_private_json(
                &dir.join(VALIDATOR_KEYS_FILE),
                &ValidatorKeyFile {
                    validators: vec![keys[index].clone()],
                },
            );
        }
        let topology_file = root.join("topology.json");
        let (base_port, listeners) = reserve_ports(6);
        prewarm_shielded_verifier_cache("pftl export rotation test").expect("prewarm verifier");
        write_topology_from_genesis_file(TopologyFromGenesisFileOptions {
            genesis_file: genesis_file.clone(),
            base_port,
            rpc_base_port: Some(base_port.saturating_add(100)),
            hosts: Some(vec!["127.0.0.1".to_string(); 6]),
            output_file: topology_file.clone(),
        })
        .expect("topology");
        Net {
            root,
            dirs,
            topology_file,
            listeners,
            keys,
            upcoming: Vec::new(),
            chain_epoch_of_block: BTreeMap::new(),
            chain_authorization_epoch: BTreeMap::new(),
        }
    }

    impl Net {
        pub(super) fn height(&self) -> u64 {
            status(NodeOptions {
                data_dir: self.dirs[0].clone(),
            })
            .expect("status")
            .block_height
        }

        /// The committee of the next block: the committed set with every
        /// registry update due at that height applied.
        pub(super) fn active(&self) -> Vec<String> {
            active_validator_ids_for_block(&self.dirs[0], self.height() + 1).expect("active set")
        }

        pub(super) fn block(&self, height: u64) -> BlockRecord {
            NodeStore::new(&self.dirs[0])
                .read_blocks()
                .expect("blocks")
                .blocks
                .into_iter()
                .find(|block| block.header.height == height)
                .expect("block at height")
        }

        pub(super) fn key_file(&self, index: usize) -> PathBuf {
            let path = self.root.join(format!("validator-{index}.key.json"));
            write_private_json(
                &path,
                &ValidatorKeyFile {
                    validators: vec![self.keys[index].clone()],
                },
            );
            path
        }

        fn install_key(&mut self, index: usize, public_key_hex: String, private_key_hex: String) {
            self.keys[index].public_key_hex = public_key_hex;
            self.keys[index].private_key_hex = private_key_hex;
            write_private_json(
                &self.dirs[index].join(VALIDATOR_KEYS_FILE),
                &ValidatorKeyFile {
                    validators: vec![self.keys[index].clone()],
                },
            );
        }

        pub(super) fn index(id: &str) -> usize {
            id.trim_start_matches("validator-").parse().expect("index")
        }

        /// One certified round among the active validators, proposed by the
        /// leader. Before it runs, every node states the consensus-v2 domain
        /// of the block to come. After it, all hold the same block, and a key
        /// whose update activated in that block is installed.
        pub(super) fn round(&mut self, kind: &str, batch_file: PathBuf) {
            let active = self.active();
            let height = self.height() + 1;
            let proposer =
                postfiat_ordering_fast::leader_for_view(&active, height, 0).expect("leader");
            let mut stated = BTreeSet::new();
            for dir in &self.dirs {
                let (domain, validators) = live_consensus_v2_context(dir).expect("context");
                assert_eq!(
                    validators.validator_ids(),
                    active,
                    "consensus v2 set at {height}"
                );
                stated.insert(serde_json::to_string(&domain).expect("domain"));
            }
            assert_eq!(
                stated.len(),
                1,
                "one consensus-v2 domain for block {height}"
            );
            let chain_epoch = live_consensus_v2_context(&self.dirs[0])
                .expect("context")
                .0
                .committee_epoch;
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
                        100_000,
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
            let tips = self
                .dirs
                .iter()
                .map(|dir| {
                    let report = status(NodeOptions {
                        data_dir: dir.clone(),
                    })
                    .expect("status");
                    (
                        report.block_height,
                        report.block_tip_hash,
                        report.state_root,
                    )
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(tips.len(), 1, "one tip after block {height}");
            assert_eq!(tips.first().expect("tip").0, height);
            self.chain_epoch_of_block.insert(height, chain_epoch);
            let due: Vec<usize> = self
                .upcoming
                .iter()
                .enumerate()
                .filter(|(_, key)| key.activation_height == height)
                .map(|(index, _)| index)
                .collect();
            for index in due.into_iter().rev() {
                let key = self.upcoming.remove(index);
                self.install_key(key.subject, key.public_key_hex, key.private_key_hex);
            }
        }

        fn transfer_round(&mut self) {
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
            self.round(TRANSPARENT, batch);
        }

        /// One certified round with a signed key rotation of `subject`, made by
        /// the chain's governance commands. The new key certifies from the
        /// block after `activation_height`. Returns the committee epoch the
        /// chain put on the old committee's authorizations.
        pub(super) fn rotate_key(&mut self, subject: usize, activation_height: u64) -> u64 {
            let active = self.active();
            let height = self.height() + 1;
            assert!(
                activation_height >= height,
                "a registry update cannot activate before its block"
            );
            let subject_id = format!("validator-{subject}");
            let replacement =
                postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[height as u8; 32]);
            let mut rotated = self.registry_entry(subject);
            rotated.public_key_hex = bytes_to_hex(&replacement.public_key);

            // The registry after the rotation, as the chain's registry-root
            // report reads a proposed registry file.
            let mut registry: serde_json::Value = serde_json::from_slice(
                &std::fs::read(self.dirs[0].join(VALIDATOR_REGISTRY_FILE)).expect("registry"),
            )
            .expect("registry json");
            let record = registry["validators"]
                .as_array_mut()
                .expect("registry validators")
                .iter_mut()
                .find(|record| record["node_id"] == subject_id)
                .expect("rotation subject");
            record["public_key_hex"] = serde_json::json!(rotated.public_key_hex);
            let after_file = self.root.join(format!("h{height}-registry-after.json"));
            std::fs::write(
                &after_file,
                serde_json::to_vec(&registry).expect("registry"),
            )
            .expect("write proposed registry");
            let root_of = |file: Option<PathBuf>| {
                validator_registry_root_report(ValidatorRegistryRootOptions {
                    data_dir: self.dirs[0].clone(),
                    registry_file: file,
                    validators: active.clone(),
                })
                .expect("registry root")
                .registry_root
            };
            let previous_root = root_of(None);
            let new_root = root_of(Some(after_file));
            assert_ne!(previous_root, new_root);

            let tag = format!("h{height}-rotate-{subject_id}");
            let previous_entry = self.root.join(format!("{tag}-previous.json"));
            let new_entry = self.root.join(format!("{tag}-new.json"));
            let previous = self.registry_entry(subject);
            std::fs::write(
                &previous_entry,
                serde_json::to_vec(&previous).expect("entry"),
            )
            .expect("write entry");
            std::fs::write(&new_entry, serde_json::to_vec(&rotated).expect("entry"))
                .expect("write entry");
            let update_file = self.root.join(format!("{tag}.update.json"));
            create_validator_registry_update(ValidatorRegistryUpdateOptions {
                data_dir: self.dirs[0].clone(),
                validators: active.clone(),
                support: active.clone(),
                activation_height,
                previous_registry_root: previous_root,
                new_registry_root: new_root,
                previous_validators: active.clone(),
                new_validators: active.clone(),
                operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
                subject_node_id: subject_id,
                previous_record_file: Some(previous_entry),
                new_record_file: Some(new_entry),
                update_file: update_file.clone(),
            })
            .expect("create registry update");
            let mut authorization_epochs = BTreeSet::new();
            let authorizations = active
                .iter()
                .map(|id| {
                    let file = self.root.join(format!("{tag}-{id}.authorization.json"));
                    let authorization = sign_validator_registry_update_authorization(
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
                    authorization_epochs.insert(authorization.committee_epoch);
                    file
                })
                .collect::<Vec<_>>();
            assert_eq!(authorization_epochs.len(), 1, "one authorization epoch");
            let authorization_epoch = authorization_epochs.first().copied().expect("epoch");
            self.chain_authorization_epoch
                .insert(height, authorization_epoch);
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
            self.upcoming.push(UpcomingKey {
                subject,
                activation_height,
                public_key_hex: bytes_to_hex(&replacement.public_key),
                private_key_hex: bytes_to_hex(&replacement.private_key),
            });
            self.round(GOVERNANCE, batch);
            authorization_epoch
        }

        /// One certified round with a signed governance amendment and no
        /// registry update, made by the chain's amendment commands.
        fn amend_round(&mut self) {
            let active = self.active();
            let height = self.height() + 1;
            let tag = format!("h{height}-amendment");
            let unsigned = self.root.join(format!("{tag}.unsigned.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: self.dirs[0].clone(),
                validators: active.clone(),
                support: active.clone(),
                kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
                value: 2,
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                amendment_file: unsigned.clone(),
            })
            .expect("create the amendment proposal");
            let authorizations = active
                .iter()
                .map(|id| {
                    let file = self.root.join(format!("{tag}-{id}.authorization.json"));
                    sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                        data_dir: self.dirs[0].clone(),
                        amendment_file: unsigned.clone(),
                        validator: id.clone(),
                        validator_key_file: self.key_file(Self::index(id)),
                        proposal_slot: height,
                        expires_at_height: height + 6,
                        authorization_file: file.clone(),
                    })
                    .expect("sign the amendment authorization");
                    file
                })
                .collect::<Vec<_>>();
            let signed = self.root.join(format!("{tag}.signed.json"));
            assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
                data_dir: self.dirs[0].clone(),
                amendment_file: unsigned,
                authorization_files: authorizations,
                proposal_slot: height,
                output_file: signed.clone(),
            })
            .expect("assemble the amendment");
            let batch = self.root.join(format!("{tag}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: self.dirs[0].clone(),
                amendment_file: Some(signed),
                registry_update_file: None,
                batch_file: batch.clone(),
            })
            .expect("governance batch");
            self.round(GOVERNANCE, batch);
        }

        /// The node's key record of `index` as a registry entry.
        fn registry_entry(&self, index: usize) -> ValidatorRegistryEntry {
            let key = &self.keys[index];
            ValidatorRegistryEntry {
                node_id: key.node_id.clone(),
                algorithm_id: key.algorithm_id.clone(),
                public_key_hex: key.public_key_hex.clone(),
                active: true,
            }
        }

        /// The node's export options for the checkpoint whose prior checkpoint
        /// is the block at `prior_height` and which ends at the block at
        /// `target_height`.
        fn options(&self, prior_height: u64, target_height: u64) -> PfUsdcCheckpointWitnessOptions {
            PfUsdcCheckpointWitnessOptions {
                data_dir: self.dirs[0].clone(),
                prior_checkpoint_block_id: self.block(prior_height).header.block_hash,
                target_block_id: self.block(target_height).header.block_hash,
            }
        }

        /// The node's V2 export input for that checkpoint, not verified.
        fn export(&self, prior_height: u64, target_height: u64) -> io::Result<ExportProofInput> {
            pftl_uniswap_checkpoint_proof_input_v2(self.options(prior_height, target_height))
        }
    }

    /// The consensus-v2 domain epoch a block's precommit quorum signed under,
    /// with its quorum and vote count.
    fn signed_epochs(block: &BlockRecord) -> (u64, usize, usize) {
        let precommit = &block
            .header
            .consensus_v2_commit
            .as_ref()
            .expect("consensus v2 commit")
            .precommit_qc;
        (
            precommit.domain.committee_epoch,
            precommit.quorum,
            precommit.votes.len(),
        )
    }

    fn governance_batch(step: &PfUsdcEgressFinalityStepV1) -> GovernanceActionBatch {
        assert_eq!(step.block.header.batch_kind, GOVERNANCE);
        serde_json::from_str(&step.governance_payload_json).expect("governance batch")
    }

    fn checkpoint(input: &ExportProofInput) -> &PftlUniswapCheckpointProofWitnessV1 {
        let ExportProofInput::Checkpoint { witness, .. } = input else {
            panic!("a checkpoint input");
        };
        witness
    }

    fn checkpoint_mut(input: &mut ExportProofInput) -> &mut PftlUniswapCheckpointProofWitnessV1 {
        let ExportProofInput::Checkpoint { witness, .. } = input else {
            panic!("a checkpoint input");
        };
        witness
    }

    #[test]
    #[ignore = "a real-transport network; CI runs it alone (rust-ci.yml)"]
    fn chain_signed_rotations_verify_in_the_export_guest() {
        let started = std::time::Instant::now();
        let mut net = net();
        net.transfer_round();
        net.transfer_round();

        // Six rotations, each effective in the next block.
        for index in 0..PRIOR_ROTATIONS as usize {
            net.rotate_key(index, net.height() + 1);
        }
        // A transfer block, then the crossing rotation of validator-0's key.
        net.transfer_round();
        assert_eq!(net.height() + 1, CROSSING_HEIGHT);
        let crossing_authorization_epoch = net.rotate_key(0, CROSSING_HEIGHT);
        let child_height = CROSSING_HEIGHT + 1;
        net.transfer_round();
        let next_height = child_height + 1;
        net.transfer_round();
        assert_eq!(net.height(), next_height);

        // The chain replays every block, with both numbers.
        assert!(
            verify_blocks(NodeOptions {
                data_dir: net.dirs[0].clone(),
            })
            .expect("verify blocks")
            .verified
        );

        // What the chain signed for the crossing rotation. Its quorum is the
        // BFT quorum of six, and a round collects every validator's vote.
        let (crossing_block_epoch, quorum, votes) = signed_epochs(&net.block(CROSSING_HEIGHT));
        assert_eq!(quorum, 5);
        assert!(votes >= quorum, "{votes} votes certify the rotation block");
        assert_eq!(
            crossing_block_epoch, 7,
            "the chain signs the seventh rotation's block at domain epoch 7"
        );
        assert_eq!(
            crossing_authorization_epoch, 6,
            "the chain numbers its authorizations one below the block"
        );
        let (child_epoch, child_quorum, child_votes) = signed_epochs(&net.block(child_height));
        assert_eq!((child_epoch, child_quorum), (8, 5));
        assert!(child_votes >= child_quorum);
        // Every rotation the chain made relates its two numbers the same way,
        // and each block carries the domain its round started from.
        assert_eq!(net.chain_authorization_epoch.len(), 7);
        for (height, authorization_epoch) in &net.chain_authorization_epoch {
            let (block_epoch, _, _) = signed_epochs(&net.block(*height));
            assert_eq!(
                authorization_epoch + 1,
                block_epoch,
                "authorization epoch against block epoch at {height}"
            );
            assert_eq!(
                net.chain_epoch_of_block[height], block_epoch,
                "the chain stated block {height}'s domain before certifying it"
            );
        }

        // The crossing: a transfer block, the rotation, and the child that the
        // new committee certifies.
        let crossing = net
            .export(CROSSING_HEIGHT - 2, child_height)
            .expect("export the crossing");
        let witness = checkpoint(&crossing);
        let steps = &witness.finality_ancestry;
        assert_eq!(steps.len(), 2);
        let (transfer, rotation) = (&steps[0], &steps[1]);
        assert_eq!(transfer.block.header.height, CROSSING_HEIGHT - 1);
        assert_eq!(transfer.block.header.batch_kind, TRANSPARENT);
        assert!(transfer.next_committee.is_empty());
        assert!(!transfer.governance_payload_json.is_empty());
        assert_eq!(rotation.block.header.height, CROSSING_HEIGHT);
        assert_eq!(rotation.block.header.batch_kind, GOVERNANCE);
        assert_eq!(
            (rotation.committee_epoch, rotation.next_committee_epoch),
            (7, 8)
        );
        let update = &governance_batch(rotation).validator_registry_updates[0];
        assert_eq!(update.activation_height, CROSSING_HEIGHT);
        assert_eq!(update.signed_authorizations.len(), 6);
        for authorization in &update.signed_authorizations {
            assert_eq!(authorization.committee_epoch, 6);
            assert_eq!(authorization.proposal_slot, CROSSING_HEIGHT);
        }
        assert_eq!(
            (rotation.committee.len(), rotation.next_committee.len()),
            (6, 6)
        );
        assert_ne!(rotation.committee, rotation.next_committee);
        assert_eq!(witness.committee_epoch, 8);
        assert_eq!(witness.committee, rotation.next_committee);
        let crossing_values = crossing.verify().expect("the guest accepts the crossing");
        assert_eq!(crossing_values.len(), 12 * 32);

        // The child, from the crossing's result. The node's export command
        // checks it with the guest's own statement before returning it.
        let child = pftl_uniswap_checkpoint_witness_v2(net.options(child_height, next_height))
            .expect("the node exports and verifies the child");
        assert!(checkpoint(&child).finality_ancestry.is_empty());
        let child_values = child.verify().expect("the guest accepts the child");
        assert_eq!(
            &crossing_values[10 * 32..11 * 32],
            &child_values[9 * 32..10 * 32],
            "the child starts from the crossing's authority"
        );
        assert_eq!(
            &child_values[9 * 32..10 * 32],
            &child_values[10 * 32..11 * 32],
            "the child's committee does not change"
        );

        // Seven rotations in one segment, with a transfer block between the
        // sixth and the seventh.
        let many = net.export(2, child_height).expect("export seven rotations");
        assert_eq!(checkpoint(&many).finality_ancestry.len(), 8);
        let many_values = many.verify().expect("the guest accepts seven rotations");
        assert_eq!(
            &many_values[10 * 32..11 * 32],
            &crossing_values[10 * 32..11 * 32],
            "both end at the same authority"
        );
        assert_ne!(
            &many_values[9 * 32..10 * 32],
            &crossing_values[9 * 32..10 * 32],
            "they start at different authorities"
        );

        // An interior transfer block's archived text is what its quorum signed.
        // Other text does not open the hash, and neither does another batch
        // kind in the header. In that segment the transfer block is the seventh
        // of the eight interior blocks.
        let transfer_step = 6;
        assert_eq!(
            checkpoint(&many).finality_ancestry[transfer_step]
                .block
                .header
                .batch_kind,
            TRANSPARENT
        );
        let mut other_text = net.export(2, child_height).expect("export seven rotations");
        let ExportProofInput::Checkpoint {
            witness,
            target_payload_json,
        } = &mut other_text
        else {
            panic!("a checkpoint input");
        };
        let step = &mut witness.finality_ancestry[transfer_step];
        assert_ne!(step.governance_payload_json, *target_payload_json);
        step.governance_payload_json = target_payload_json.clone();
        assert_eq!(
            other_text.verify().unwrap_err(),
            "archive payload differs from signed block"
        );
        let mut relabelled = net.export(2, child_height).expect("export seven rotations");
        checkpoint_mut(&mut relabelled).finality_ancestry[transfer_step]
            .block
            .header
            .batch_kind = GOVERNANCE.to_string();
        assert_eq!(
            relabelled.verify().unwrap_err(),
            "archive payload differs from signed block"
        );

        // A delayed update: proposed at `delayed_height` and effective from the
        // block after `activation`. The old committee certifies both blocks.
        let delayed_height = next_height + 1;
        let activation = delayed_height + 1;
        let delayed_authorization_epoch = net.rotate_key(1, activation);
        net.transfer_round();
        assert_eq!(net.height(), activation);
        let (activation_epoch, _, _) = signed_epochs(&net.block(activation));
        assert_eq!(
            activation_epoch, 8,
            "the old committee certifies the activation block"
        );
        net.transfer_round();
        let after_activation = activation + 1;
        assert_eq!(net.height(), after_activation);
        let (after_epoch, _, _) = signed_epochs(&net.block(after_activation));
        assert_eq!(after_epoch, 9, "the new committee certifies from there on");
        let (delayed_block_epoch, _, _) = signed_epochs(&net.block(delayed_height));
        assert_eq!(delayed_authorization_epoch + 1, delayed_block_epoch);
        let governance = NodeStore::new(&net.dirs[0])
            .read_governance()
            .expect("governance");
        assert_eq!(governance.validator_registry_updates.len(), 8);
        assert!(
            verify_blocks(NodeOptions {
                data_dir: net.dirs[0].clone(),
            })
            .expect("verify blocks")
            .verified
        );

        // The node's exporter cannot carry a committee change that has no
        // governance block to explain it.
        assert_eq!(
            net.export(next_height, after_activation)
                .unwrap_err()
                .to_string(),
            "committee changes without a finalized governance block"
        );
        // Up to the activation block the segment holds the delayed update as an
        // interior governance block with no transition. The guest stops there.
        let delayed = net
            .export(next_height, activation)
            .expect("export the delayed update");
        let delayed_witness = checkpoint(&delayed);
        assert_eq!(delayed_witness.finality_ancestry.len(), 1);
        let delayed_step = &delayed_witness.finality_ancestry[0];
        assert_eq!(delayed_step.block.header.height, delayed_height);
        assert!(delayed_step.next_committee.is_empty());
        let delayed_update = &governance_batch(delayed_step).validator_registry_updates[0];
        assert_eq!(delayed_update.activation_height, activation);
        assert_eq!(
            delayed.verify().unwrap_err(),
            "registry update requires a verified committee transition"
        );
        // The first block of the new committee, from the activation block.
        let after = pftl_uniswap_checkpoint_witness_v2(net.options(activation, after_activation))
            .expect("the node exports and verifies the block after activation");
        let after_values = after
            .verify()
            .expect("the guest accepts the block after activation");
        assert_eq!(after_values.len(), 12 * 32);
        assert_eq!(checkpoint(&after).committee_epoch, 9);

        if let Ok(dir) = std::env::var("PFTL_EXPORT_V2_FIXTURE_DIR") {
            let dir = PathBuf::from(dir);
            std::fs::create_dir_all(&dir).expect("fixture directory");
            for (name, input) in [
                ("rotation.json", &crossing),
                ("rotation-child.json", &child),
                ("delayed-update.json", &delayed),
                ("delayed-update-after.json", &after),
            ] {
                std::fs::write(
                    dir.join(name),
                    serde_json::to_vec_pretty(input).expect("serialize fixture"),
                )
                .expect("write fixture");
            }
        }

        // Marking the delayed update as the transition applies it one block
        // early, and the guest refuses that too.
        let mut early = delayed;
        let ExportProofInput::Checkpoint { witness, .. } = &mut early else {
            panic!("a checkpoint input");
        };
        let step = &mut witness.finality_ancestry[0];
        step.next_committee = checkpoint(&after).committee.clone();
        step.next_committee_epoch = checkpoint(&after).committee_epoch;
        assert_eq!(
            early.verify().unwrap_err(),
            "committee registry update does not bind old/new committees"
        );

        // A governance block with an amendment and no registry update is an
        // ordinary interior block. Another batch kind in its header is not.
        let amendment_height = after_activation + 1;
        net.amend_round();
        assert_eq!(net.height(), amendment_height);
        let after_amendment = amendment_height + 1;
        net.transfer_round();
        let amended = net
            .export(after_activation, after_amendment)
            .expect("export the amendment");
        let amended_step = &checkpoint(&amended).finality_ancestry[0];
        assert_eq!(amended_step.block.header.batch_kind, GOVERNANCE);
        assert!(amended_step.next_committee.is_empty());
        let amended_batch = governance_batch(amended_step);
        assert!(amended_batch.validator_registry_updates.is_empty());
        assert!(!amended_batch.amendments.is_empty());
        amended
            .verify()
            .expect("the guest accepts an interior amendment block");
        let mut relabelled = net
            .export(after_activation, after_amendment)
            .expect("export the amendment");
        checkpoint_mut(&mut relabelled).finality_ancestry[0]
            .block
            .header
            .batch_kind = TRANSPARENT.to_string();
        assert_eq!(
            relabelled.verify().unwrap_err(),
            "archive payload differs from signed block"
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: net.dirs[0].clone(),
            })
            .expect("verify blocks")
            .verified
        );

        eprintln!(
            "export rotation | {} blocks in {} ms; crossing block epoch {crossing_block_epoch}, \
             authorization epoch {crossing_authorization_epoch}, child epoch {child_epoch}; \
             activation epoch {activation_epoch}, after {after_epoch}; guest accepted the \
             crossing, the child, seven rotations, the block after activation and an interior \
             amendment block",
            net.height(),
            started.elapsed().as_millis()
        );
    }
}
