#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrchardSwapPinnedMetadata {
    pub circuit_id: &'static str,
    pub k: u32,
    pub proof_system_id: &'static str,
    pub public_instance_len: usize,
    pub public_instance_layout_hash: String,
    pub params_hash: String,
    pub vk_hash: String,
    pub poseidon_parameter_hash: String,
    pub note_message_layout_hash: String,
    pub merkle_tree_depth: usize,
    pub merkle_parameter_hash: String,
    pub runtime_pinned_vk_fingerprint: String,
}

#[derive(Debug)]
pub struct AssetOrchardSwapVerifyingKey {
    params: Params<vesta::Affine>,
    vk: halo2_proofs::plonk::VerifyingKey<vesta::Affine>,
    metadata: AssetOrchardSwapPinnedMetadata,
}

impl AssetOrchardSwapVerifyingKey {
    pub fn build() -> Result<Self, AssetOrchardError> {
        let total_start = std::time::Instant::now();
        let mut timing = AssetOrchardSwapVkBuildTimingReport {
            schema: "postfiat.asset_orchard_swap.vk_build_timing.v1".to_string(),
            artifact_mode: "rebuild".to_string(),
            total_ms: 0.0,
            params_new_ms: 0.0,
            full_shape_ms: 0.0,
            artifact_read_ms: 0.0,
            artifact_decode_ms: 0.0,
            artifact_vk_reconstruct_ms: 0.0,
            keygen_vk_ms: 0.0,
            metadata_ms: 0.0,
            release_pin_validation_ms: 0.0,
            artifact_write_ms: 0.0,
            result: "unknown".to_string(),
        };

        let stage_start = std::time::Instant::now();
        let params = asset_orchard_k15_params()?.clone();
        timing.params_new_ms = asset_orchard_timing_elapsed_ms(stage_start);

        if !swap_vk_rebuild_requested() {
            let artifact_bytes = if let Some(path) = swap_vk_artifact_load_path() {
                timing.artifact_mode = "load".to_string();
                let stage_start = std::time::Instant::now();
                let bytes = match read_swap_vk_artifact_bytes(&path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        timing.artifact_read_ms = asset_orchard_timing_elapsed_ms(stage_start);
                        record_swap_vk_build_timing_result(
                            timing,
                            total_start,
                            &format!("error:{}", error.code()),
                        );
                        return Err(error);
                    }
                };
                timing.artifact_read_ms = asset_orchard_timing_elapsed_ms(stage_start);
                bytes
            } else {
                timing.artifact_mode = "embedded".to_string();
                ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT.to_vec()
            };

            let stage_start = std::time::Instant::now();
            let pinned_assembly = match decode_swap_vk_artifact(&artifact_bytes) {
                Ok(assembly) => assembly,
                Err(error) => {
                    timing.artifact_decode_ms = asset_orchard_timing_elapsed_ms(stage_start);
                    record_swap_vk_build_timing_result(
                        timing,
                        total_start,
                        &format!("error:{}", error.code()),
                    );
                    return Err(error);
                }
            };
            timing.artifact_decode_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            let vk = match keygen_vk_from_pinned_assembly::<
                vesta::Affine,
                AssetOrchardSwapConservationCircuit,
            >(&params, pinned_assembly)
            {
                Ok(vk) => vk,
                Err(error) => {
                    timing.artifact_vk_reconstruct_ms =
                        asset_orchard_timing_elapsed_ms(stage_start);
                    let error = AssetOrchardError::new(
                        "asset_orchard_swap_vk_artifact_reconstruct_failed",
                        error.to_string(),
                    );
                    record_swap_vk_build_timing_result(
                        timing,
                        total_start,
                        &format!("error:{}", error.code()),
                    );
                    return Err(error);
                }
            };
            timing.artifact_vk_reconstruct_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            let metadata =
                match AssetOrchardSwapPinnedMetadata::from_vk(&vk, ASSET_ORCHARD_SWAP_V1_K) {
                    Ok(metadata) => metadata,
                    Err(error) => {
                        timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);
                        record_swap_vk_build_timing_result(
                            timing,
                            total_start,
                            &format!("error:{}", error.code()),
                        );
                        return Err(error);
                    }
                };
            timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            if let Err(error) = metadata.validate_release_pin() {
                timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);
                record_swap_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
            timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);
            record_swap_vk_build_timing_result(timing, total_start, "ok");
            return Ok(Self {
                params,
                vk,
                metadata,
            });
        }

        let stage_start = std::time::Instant::now();
        let full_shape = AssetOrchardSwapConservationCircuit::full_shape();
        timing.full_shape_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let (vk, pinned_assembly) = match keygen_vk_pinned_assembly(&params, &full_shape) {
            Ok(result) => result,
            Err(error) => {
                timing.keygen_vk_ms = asset_orchard_timing_elapsed_ms(stage_start);
                let error =
                    AssetOrchardError::new("asset_orchard_swap_vk_build_failed", error.to_string());
                record_swap_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
        };
        timing.keygen_vk_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let metadata = AssetOrchardSwapPinnedMetadata::from_vk(&vk, ASSET_ORCHARD_SWAP_V1_K)?;
        timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        metadata.validate_release_pin()?;
        timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);

        if let Some(path) = swap_vk_artifact_write_path() {
            timing.artifact_mode = "rebuild_and_write".to_string();
            let stage_start = std::time::Instant::now();
            write_swap_vk_artifact(&path, &pinned_assembly, &metadata)?;
            timing.artifact_write_ms = asset_orchard_timing_elapsed_ms(stage_start);
        }
        record_swap_vk_build_timing_result(timing, total_start, "ok");
        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    fn build_v4_replay() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let pinned_assembly = decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_V4_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        )?;
        let vk = keygen_vk_from_pinned_assembly::<vesta::Affine, LegacyAssetOrchardSwapV4Circuit>(
            &params,
            pinned_assembly,
        )
        .map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_swap_v4_replay_vk_artifact_reconstruct_failed",
                error.to_string(),
            )
        })?;
        let metadata = AssetOrchardSwapPinnedMetadata::from_vk_for_circuit(
            &vk,
            ASSET_ORCHARD_SWAP_V1_K,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        )?;
        metadata.validate_release_pin()?;
        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    fn build_v3_replay() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let pinned_assembly = decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_V3_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
        )?;
        let vk = keygen_vk_from_pinned_assembly::<vesta::Affine, LegacyAssetOrchardSwapV3Circuit>(
            &params,
            pinned_assembly,
        )
        .map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_swap_v3_replay_vk_artifact_reconstruct_failed",
                error.to_string(),
            )
        })?;
        let metadata = AssetOrchardSwapPinnedMetadata::from_vk_for_circuit(
            &vk,
            ASSET_ORCHARD_SWAP_V1_K,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
        )?;
        metadata.validate_release_pin()?;
        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    pub fn cached() -> Result<&'static Self, AssetOrchardError> {
        let total_start = std::time::Instant::now();
        let cache_was_populated = ASSET_ORCHARD_SWAP_VERIFYING_KEY.get().is_some();
        let mut build_triggered = false;
        let result = ASSET_ORCHARD_SWAP_VERIFYING_KEY.get_or_init(|| {
            build_triggered = true;
            Self::build()
        });
        record_asset_orchard_swap_vk_cached_timing(AssetOrchardSwapVkCachedTimingReport {
            schema: "postfiat.asset_orchard_swap.vk_cached_timing.v1".to_string(),
            total_ms: asset_orchard_timing_elapsed_ms(total_start),
            cache_was_populated,
            build_triggered,
            result: match result {
                Ok(_) => "ok".to_string(),
                Err(error) => format!("error:{}", error.code()),
            },
        });
        match result {
            Ok(key) => Ok(key),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn cached_for_pre_cutover() -> Result<&'static Self, AssetOrchardError> {
        Self::cached_for_archive_replay(crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY)
    }

    pub fn is_cached_for_circuit(circuit_id: &str) -> bool {
        match circuit_id {
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5 => {
                ASSET_ORCHARD_SWAP_VERIFYING_KEY.get().is_some()
            }
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY => {
                ASSET_ORCHARD_SWAP_V4_REPLAY_VERIFYING_KEY.get().is_some()
            }
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY => {
                ASSET_ORCHARD_SWAP_V3_REPLAY_VERIFYING_KEY.get().is_some()
            }
            _ => false,
        }
    }

    pub(crate) fn cached_for_archive_replay(
        circuit_id: &str,
    ) -> Result<&'static Self, AssetOrchardError> {
        match circuit_id {
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5 => Self::cached(),
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY => {
                match ASSET_ORCHARD_SWAP_V4_REPLAY_VERIFYING_KEY.get_or_init(Self::build_v4_replay)
                {
                    Ok(key) => Ok(key),
                    Err(error) => Err(error.clone()),
                }
            }
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY => {
                match ASSET_ORCHARD_SWAP_V3_REPLAY_VERIFYING_KEY.get_or_init(Self::build_v3_replay)
                {
                    Ok(key) => Ok(key),
                    Err(error) => Err(error.clone()),
                }
            }
            _ => Err(AssetOrchardError::new(
                "unsupported_asset_orchard_circuit",
                format!("unsupported asset-orchard circuit `{circuit_id}`"),
            )),
        }
    }

    pub fn metadata(&self) -> &AssetOrchardSwapPinnedMetadata {
        &self.metadata
    }

    pub fn verify_proof(
        &self,
        proof: &[u8],
        public_instance: &[pallas::Base; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN],
    ) -> Result<(), AssetOrchardError> {
        // The cached key is pinned and release-validated during build. Recomputing
        // pinned metadata here debug-walks the full Halo2 VK for every live proof
        // verification, which belongs on the key construction path, not consensus
        // proposal hot path.
        let instance_column = [&public_instance[..]];
        let instances = [&instance_column[..]];
        let strategy = SingleVerifier::new(&self.params);
        let mut transcript = Blake2bRead::<_, vesta::Affine, Challenge255<_>>::init(proof);
        verify_proof(
            &self.params,
            &self.vk,
            strategy,
            &instances,
            &mut transcript,
        )
        .map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_swap_proof_verification_failed",
                error.to_string(),
            )
        })
    }
}

enum PreCutoverProvingKeySlotState<T> {
    Empty,
    Loaded(Arc<T>),
    Retired,
}

/// Independent cache slot for a pre-cutover proving key with a one-way
/// retirement latch.
///
/// - Loading or warming the post-cutover proving key slot never touches this slot.
/// - `retire()` transitions `Empty`/`Loaded` -> `Retired` once, dropping any
///   evicted `Arc<T>` outside the write lock while allowing any in-flight proof
///   holding its own `Arc<T>` to finish safely.
/// - Once `Retired`, `get_or_init()` always refuses without running keygen.
struct PreCutoverProvingKeySlot<T> {
    state: RwLock<PreCutoverProvingKeySlotState<T>>,
    build_lock: Mutex<()>,
}

impl<T> PreCutoverProvingKeySlot<T> {
    const fn new() -> Self {
        Self {
            state: RwLock::new(PreCutoverProvingKeySlotState::Empty),
            build_lock: Mutex::new(()),
        }
    }

    fn get_or_init(
        &self,
        build: impl FnOnce() -> Result<T, AssetOrchardError>,
        retired_code: &'static str,
        retired_message: &'static str,
    ) -> Result<Arc<T>, AssetOrchardError> {
        {
            let guard = self
                .state
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match &*guard {
                PreCutoverProvingKeySlotState::Loaded(key) => return Ok(Arc::clone(key)),
                PreCutoverProvingKeySlotState::Retired => {
                    return Err(AssetOrchardError::new(retired_code, retired_message));
                }
                PreCutoverProvingKeySlotState::Empty => {}
            }
        }
        let _build_guard = self
            .build_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let guard = self
                .state
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match &*guard {
                PreCutoverProvingKeySlotState::Loaded(key) => return Ok(Arc::clone(key)),
                PreCutoverProvingKeySlotState::Retired => {
                    return Err(AssetOrchardError::new(retired_code, retired_message));
                }
                PreCutoverProvingKeySlotState::Empty => {}
            }
        }
        let built = Arc::new(build()?);
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &*guard {
            PreCutoverProvingKeySlotState::Retired => {
                drop(guard);
                drop(built);
                Err(AssetOrchardError::new(retired_code, retired_message))
            }
            PreCutoverProvingKeySlotState::Loaded(existing) => {
                let existing = Arc::clone(existing);
                drop(guard);
                drop(built);
                Ok(existing)
            }
            PreCutoverProvingKeySlotState::Empty => {
                *guard = PreCutoverProvingKeySlotState::Loaded(Arc::clone(&built));
                Ok(built)
            }
        }
    }

    fn retire(&self) -> bool {
        let evicted = {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::replace(&mut *guard, PreCutoverProvingKeySlotState::Retired)
        };
        let was_cached = matches!(evicted, PreCutoverProvingKeySlotState::Loaded(_));
        drop(evicted);
        was_cached
    }

    fn is_cached(&self) -> bool {
        self.state
            .read()
            .map(|guard| matches!(&*guard, PreCutoverProvingKeySlotState::Loaded(_)))
            .unwrap_or(false)
    }

    fn is_retired(&self) -> bool {
        self.state
            .read()
            .map(|guard| matches!(&*guard, PreCutoverProvingKeySlotState::Retired))
            .unwrap_or(false)
    }
}

#[derive(Debug)]
pub struct AssetOrchardSwapProvingKey {
    params: Params<vesta::Affine>,
    pk: halo2_proofs::plonk::ProvingKey<vesta::Affine>,
    metadata: AssetOrchardSwapPinnedMetadata,
}

impl AssetOrchardSwapProvingKey {
    pub fn build() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let full_shape = AssetOrchardSwapConservationCircuit::full_shape();
        let verifying_key = AssetOrchardSwapVerifyingKey::cached()?;
        let vk = verifying_key.vk.clone();
        let metadata = verifying_key.metadata.clone();
        let pk = keygen_pk(&params, vk, &full_shape).map_err(|error| {
            AssetOrchardError::new("asset_orchard_swap_pk_build_failed", error.to_string())
        })?;
        Ok(Self {
            params,
            pk,
            metadata,
        })
    }

    pub fn cached() -> Result<&'static Self, AssetOrchardError> {
        match ASSET_ORCHARD_SWAP_PROVING_KEY.get_or_init(|| Self::build().map(Arc::new)) {
            Ok(key) => Ok(key.as_ref()),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn cached_arc() -> Result<Arc<Self>, AssetOrchardError> {
        match ASSET_ORCHARD_SWAP_PROVING_KEY.get_or_init(|| Self::build().map(Arc::new)) {
            Ok(key) => Ok(Arc::clone(key)),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn is_sound_v1_cached() -> bool {
        matches!(ASSET_ORCHARD_SWAP_PROVING_KEY.get(), Some(Ok(_)))
    }

    fn build_pre_cutover_v4() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let full_shape = PreCutoverAssetOrchardSwapV4Circuit::full_shape();
        let verifying_key = AssetOrchardSwapVerifyingKey::cached_for_pre_cutover()?;
        let vk = verifying_key.vk.clone();
        let metadata = verifying_key.metadata.clone();
        let pk = keygen_pk(&params, vk, &full_shape).map_err(|error| {
            AssetOrchardError::new("asset_orchard_swap_v4_pk_build_failed", error.to_string())
        })?;
        Ok(Self {
            params,
            pk,
            metadata,
        })
    }

    pub fn cached_for_pre_cutover() -> Result<Arc<Self>, AssetOrchardError> {
        ASSET_ORCHARD_SWAP_V4_PRE_CUTOVER_PROVING_KEY.get_or_init(
            Self::build_pre_cutover_v4,
            "asset_orchard_swap_v4_pre_cutover_retired",
            "pre-cutover asset-orchard swap v4 proving key has been retired after sound-circuits activation",
        )
    }

    /// Permanently retires and evicts the cached pre-cutover `v4` proving key once
    /// `asset_orchard_sound_circuits_v1` is active. Returns `true` if a cached key
    /// was evicted; subsequent calls are no-ops and later pre-cutover requests are
    /// refused without re-running keygen. The evicted key is dropped outside the
    /// write lock and any in-flight proof holding an `Arc` finishes safely.
    pub fn evict_pre_cutover() -> bool {
        ASSET_ORCHARD_SWAP_V4_PRE_CUTOVER_PROVING_KEY.retire()
    }

    pub fn is_pre_cutover_cached() -> bool {
        ASSET_ORCHARD_SWAP_V4_PRE_CUTOVER_PROVING_KEY.is_cached()
    }

    pub fn is_pre_cutover_retired() -> bool {
        ASSET_ORCHARD_SWAP_V4_PRE_CUTOVER_PROVING_KEY.is_retired()
    }

    pub fn cached_for_cutover(sound_circuits_active: bool) -> Result<Arc<Self>, AssetOrchardError> {
        if sound_circuits_active {
            Self::cached_arc()
        } else {
            Self::cached_for_pre_cutover()
        }
    }

    pub fn metadata(&self) -> &AssetOrchardSwapPinnedMetadata {
        &self.metadata
    }

    pub fn create_proof(
        &self,
        circuit: &AssetOrchardSwapConservationCircuit,
        mut rng: impl RngCore + CryptoRng,
    ) -> Result<Vec<u8>, AssetOrchardError> {
        circuit.require_full_note_witnesses()?;
        let public_instance = circuit.public_instance.ok_or_else(|| {
            AssetOrchardError::new(
                "missing_public_instance",
                "asset-orchard swap proof requires a public instance",
            )
        })?;
        let instance_column = [&public_instance[..]];
        let instances = [&instance_column[..]];
        let mut transcript = Blake2bWrite::<_, vesta::Affine, Challenge255<_>>::init(vec![]);
        if self.metadata.circuit_id == crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY {
            let legacy_circuit = PreCutoverAssetOrchardSwapV4Circuit(circuit.clone());
            create_proof(
                &self.params,
                &self.pk,
                std::slice::from_ref(&legacy_circuit),
                &instances,
                &mut rng,
                &mut transcript,
            )
            .map_err(|error| {
                AssetOrchardError::new("asset_orchard_swap_proof_create_failed", error.to_string())
            })?;
        } else {
            create_proof(
                &self.params,
                &self.pk,
                std::slice::from_ref(circuit),
                &instances,
                &mut rng,
                &mut transcript,
            )
            .map_err(|error| {
                AssetOrchardError::new("asset_orchard_swap_proof_create_failed", error.to_string())
            })?;
        }
        Ok(transcript.finalize())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrchardPrivateEgressPinnedMetadata {
    pub circuit_id: &'static str,
    pub k: u32,
    pub proof_system_id: &'static str,
    pub public_instance_len: usize,
    pub public_instance_layout_hash: String,
    pub params_hash: String,
    pub vk_hash: String,
    pub poseidon_parameter_hash: String,
    pub note_message_layout_hash: String,
    pub merkle_tree_depth: usize,
    pub merkle_parameter_hash: String,
    pub runtime_pinned_vk_fingerprint: String,
}

#[derive(Debug)]
pub struct AssetOrchardPrivateEgressVerifyingKey {
    params: Params<vesta::Affine>,
    vk: halo2_proofs::plonk::VerifyingKey<vesta::Affine>,
    metadata: AssetOrchardPrivateEgressPinnedMetadata,
}

impl AssetOrchardPrivateEgressVerifyingKey {
    pub fn build() -> Result<Self, AssetOrchardError> {
        let total_start = std::time::Instant::now();
        let mut timing = AssetOrchardPrivateEgressVkBuildTimingReport {
            schema: "postfiat.asset_orchard_private_egress.vk_build_timing.v1".to_string(),
            artifact_mode: "rebuild".to_string(),
            total_ms: 0.0,
            params_new_ms: 0.0,
            full_shape_ms: 0.0,
            artifact_read_ms: 0.0,
            artifact_decode_ms: 0.0,
            artifact_vk_reconstruct_ms: 0.0,
            keygen_vk_ms: 0.0,
            metadata_ms: 0.0,
            release_pin_validation_ms: 0.0,
            artifact_write_ms: 0.0,
            result: "unknown".to_string(),
        };

        let stage_start = std::time::Instant::now();
        let params = asset_orchard_k15_params()?.clone();
        timing.params_new_ms = asset_orchard_timing_elapsed_ms(stage_start);

        if !private_egress_vk_rebuild_requested() {
            let artifact_bytes = if let Some(path) = private_egress_vk_artifact_load_path() {
                timing.artifact_mode = "load".to_string();

                let stage_start = std::time::Instant::now();
                let artifact_bytes = match read_private_egress_vk_artifact_bytes(&path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        timing.artifact_read_ms = asset_orchard_timing_elapsed_ms(stage_start);
                        record_private_egress_vk_build_timing_result(
                            timing,
                            total_start,
                            &format!("error:{}", error.code()),
                        );
                        return Err(error);
                    }
                };
                timing.artifact_read_ms = asset_orchard_timing_elapsed_ms(stage_start);
                artifact_bytes
            } else {
                timing.artifact_mode = "embedded".to_string();
                ASSET_ORCHARD_PRIVATE_EGRESS_VK_EMBEDDED_ARTIFACT.to_vec()
            };

            let stage_start = std::time::Instant::now();
            let pinned_assembly = match decode_private_egress_vk_artifact(&artifact_bytes) {
                Ok(assembly) => assembly,
                Err(error) => {
                    timing.artifact_decode_ms = asset_orchard_timing_elapsed_ms(stage_start);
                    record_private_egress_vk_build_timing_result(
                        timing,
                        total_start,
                        &format!("error:{}", error.code()),
                    );
                    return Err(error);
                }
            };
            timing.artifact_decode_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            let vk = match keygen_vk_from_pinned_assembly::<
                vesta::Affine,
                AssetOrchardPrivateEgressCircuit,
            >(&params, pinned_assembly)
            {
                Ok(vk) => vk,
                Err(error) => {
                    timing.artifact_vk_reconstruct_ms =
                        asset_orchard_timing_elapsed_ms(stage_start);
                    let error = AssetOrchardError::new(
                        "asset_orchard_private_egress_vk_artifact_reconstruct_failed",
                        error.to_string(),
                    );
                    record_private_egress_vk_build_timing_result(
                        timing,
                        total_start,
                        &format!("error:{}", error.code()),
                    );
                    return Err(error);
                }
            };
            timing.artifact_vk_reconstruct_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            let metadata = match AssetOrchardPrivateEgressPinnedMetadata::from_vk(
                &vk,
                ASSET_ORCHARD_PRIVATE_EGRESS_V1_K,
            ) {
                Ok(metadata) => metadata,
                Err(error) => {
                    timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);
                    record_private_egress_vk_build_timing_result(
                        timing,
                        total_start,
                        &format!("error:{}", error.code()),
                    );
                    return Err(error);
                }
            };
            timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);

            let stage_start = std::time::Instant::now();
            if let Err(error) = metadata.validate_release_pin() {
                timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);
                record_private_egress_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
            timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);
            record_private_egress_vk_build_timing_result(timing, total_start, "ok");

            return Ok(Self {
                params,
                vk,
                metadata,
            });
        }

        let stage_start = std::time::Instant::now();
        let full_shape = AssetOrchardPrivateEgressCircuit::full_shape();
        timing.full_shape_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let (vk, pinned_assembly) = match keygen_vk_pinned_assembly(&params, &full_shape) {
            Ok(result) => result,
            Err(error) => {
                timing.keygen_vk_ms = asset_orchard_timing_elapsed_ms(stage_start);
                let error = AssetOrchardError::new(
                    "asset_orchard_private_egress_vk_build_failed",
                    error.to_string(),
                );
                record_private_egress_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
        };
        timing.keygen_vk_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let metadata = match AssetOrchardPrivateEgressPinnedMetadata::from_vk(
            &vk,
            ASSET_ORCHARD_PRIVATE_EGRESS_V1_K,
        ) {
            Ok(metadata) => metadata,
            Err(error) => {
                timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);
                record_private_egress_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
        };
        timing.metadata_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        if let Err(error) = metadata.validate_release_pin() {
            timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);
            record_private_egress_vk_build_timing_result(
                timing,
                total_start,
                &format!("error:{}", error.code()),
            );
            return Err(error);
        }
        timing.release_pin_validation_ms = asset_orchard_timing_elapsed_ms(stage_start);

        if let Some(path) = private_egress_vk_artifact_write_path() {
            timing.artifact_mode = "rebuild_and_write".to_string();
            let stage_start = std::time::Instant::now();
            if let Err(error) = write_private_egress_vk_artifact(&path, &pinned_assembly, &metadata)
            {
                timing.artifact_write_ms = asset_orchard_timing_elapsed_ms(stage_start);
                record_private_egress_vk_build_timing_result(
                    timing,
                    total_start,
                    &format!("error:{}", error.code()),
                );
                return Err(error);
            }
            timing.artifact_write_ms = asset_orchard_timing_elapsed_ms(stage_start);
        }

        record_private_egress_vk_build_timing_result(timing, total_start, "ok");

        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    fn build_v2_replay() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let pinned_assembly = decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        )?;
        let vk = keygen_vk_from_pinned_assembly::<
            vesta::Affine,
            LegacyAssetOrchardPrivateEgressV2Circuit,
        >(&params, pinned_assembly)
        .map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_private_egress_v2_replay_vk_artifact_reconstruct_failed",
                error.to_string(),
            )
        })?;
        let metadata = AssetOrchardPrivateEgressPinnedMetadata::from_vk_for_circuit(
            &vk,
            ASSET_ORCHARD_PRIVATE_EGRESS_V1_K,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        )?;
        metadata.validate_release_pin()?;
        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    fn build_v1_replay() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let pinned_assembly = decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
        )?;
        let vk = keygen_vk_from_pinned_assembly::<
            vesta::Affine,
            LegacyAssetOrchardPrivateEgressV1Circuit,
        >(&params, pinned_assembly)
        .map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_private_egress_v1_replay_vk_artifact_reconstruct_failed",
                error.to_string(),
            )
        })?;
        let metadata = AssetOrchardPrivateEgressPinnedMetadata::from_vk_for_circuit(
            &vk,
            ASSET_ORCHARD_PRIVATE_EGRESS_V1_K,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
        )?;
        metadata.validate_release_pin()?;
        Ok(Self {
            params,
            vk,
            metadata,
        })
    }

    pub fn cached() -> Result<&'static Self, AssetOrchardError> {
        let total_start = std::time::Instant::now();
        let cache_was_populated = ASSET_ORCHARD_PRIVATE_EGRESS_VERIFYING_KEY.get().is_some();
        let mut build_triggered = false;
        let result = ASSET_ORCHARD_PRIVATE_EGRESS_VERIFYING_KEY.get_or_init(|| {
            build_triggered = true;
            Self::build()
        });
        let timing = AssetOrchardPrivateEgressVkCachedTimingReport {
            schema: "postfiat.asset_orchard_private_egress.vk_cached_timing.v1".to_string(),
            total_ms: asset_orchard_timing_elapsed_ms(total_start),
            cache_was_populated,
            build_triggered,
            result: match result {
                Ok(_) => "ok".to_string(),
                Err(error) => format!("error:{}", error.code()),
            },
        };
        record_asset_orchard_private_egress_vk_cached_timing(timing);
        match result {
            Ok(key) => Ok(key),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn cached_for_pre_cutover() -> Result<&'static Self, AssetOrchardError> {
        Self::cached_for_archive_replay(
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        )
    }

    pub fn is_cached_for_circuit(circuit_id: &str) -> bool {
        match circuit_id {
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3 => {
                ASSET_ORCHARD_PRIVATE_EGRESS_VERIFYING_KEY.get().is_some()
            }
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY => {
                ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VERIFYING_KEY
                    .get()
                    .is_some()
            }
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY => {
                ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VERIFYING_KEY
                    .get()
                    .is_some()
            }
            _ => false,
        }
    }

    pub(crate) fn cached_for_archive_replay(
        circuit_id: &str,
    ) -> Result<&'static Self, AssetOrchardError> {
        match circuit_id {
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3 => Self::cached(),
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY => {
                match ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VERIFYING_KEY
                    .get_or_init(Self::build_v2_replay)
                {
                    Ok(key) => Ok(key),
                    Err(error) => Err(error.clone()),
                }
            }
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY => {
                match ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VERIFYING_KEY
                    .get_or_init(Self::build_v1_replay)
                {
                    Ok(key) => Ok(key),
                    Err(error) => Err(error.clone()),
                }
            }
            _ => Err(AssetOrchardError::new(
                "unsupported_asset_orchard_private_egress_circuit",
                format!("unsupported asset-orchard private egress circuit `{circuit_id}`"),
            )),
        }
    }

    pub fn metadata(&self) -> &AssetOrchardPrivateEgressPinnedMetadata {
        &self.metadata
    }

    pub fn verify_proof(
        &self,
        proof: &[u8],
        public_instance: &[pallas::Base; ASSET_ORCHARD_PRIVATE_EGRESS_PUBLIC_INSTANCE_LEN],
    ) -> Result<(), AssetOrchardError> {
        let total_start = std::time::Instant::now();
        let mut timing = AssetOrchardPrivateEgressProofVerifyTimingReport {
            schema: "postfiat.asset_orchard_private_egress.proof_verify_timing.v1".to_string(),
            total_ms: 0.0,
            vk_metadata_recompute_ms: 0.0,
            instance_setup_ms: 0.0,
            verifier_strategy_ms: 0.0,
            transcript_init_ms: 0.0,
            halo2_verify_proof_ms: 0.0,
            result: "unknown".to_string(),
        };

        // The cached key is pinned and release-validated during build (matching
        // `AssetOrchardSwapVerifyingKey::verify_proof`); keep the timing field at
        // 0.0 instead of debug-walking the full Halo2 VK on every proof verification.
        let stage_start = std::time::Instant::now();
        let instance_column = [&public_instance[..]];
        let instances = [&instance_column[..]];
        timing.instance_setup_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let strategy = SingleVerifier::new(&self.params);
        timing.verifier_strategy_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let mut transcript = Blake2bRead::<_, vesta::Affine, Challenge255<_>>::init(proof);
        timing.transcript_init_ms = asset_orchard_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let result = verify_proof(
            &self.params,
            &self.vk,
            strategy,
            &instances,
            &mut transcript,
        );
        timing.halo2_verify_proof_ms = asset_orchard_timing_elapsed_ms(stage_start);
        timing.total_ms = asset_orchard_timing_elapsed_ms(total_start);
        match result {
            Ok(()) => {
                timing.result = "ok".to_string();
                record_asset_orchard_private_egress_proof_verify_timing(timing);
                Ok(())
            }
            Err(error) => {
                let error = AssetOrchardError::new(
                    "asset_orchard_private_egress_proof_verification_failed",
                    error.to_string(),
                );
                timing.result = format!("error:{}", error.code());
                record_asset_orchard_private_egress_proof_verify_timing(timing);
                Err(error)
            }
        }
    }
}

#[derive(Debug)]
pub struct AssetOrchardPrivateEgressProvingKey {
    params: Params<vesta::Affine>,
    pk: halo2_proofs::plonk::ProvingKey<vesta::Affine>,
    metadata: AssetOrchardPrivateEgressPinnedMetadata,
}

impl AssetOrchardPrivateEgressProvingKey {
    pub fn build() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let full_shape = AssetOrchardPrivateEgressCircuit::full_shape();
        let verifying_key = AssetOrchardPrivateEgressVerifyingKey::cached()?;
        let vk = verifying_key.vk.clone();
        let metadata = verifying_key.metadata.clone();
        let pk = keygen_pk(&params, vk, &full_shape).map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_private_egress_pk_build_failed",
                error.to_string(),
            )
        })?;
        Ok(Self {
            params,
            pk,
            metadata,
        })
    }

    pub fn cached() -> Result<&'static Self, AssetOrchardError> {
        match ASSET_ORCHARD_PRIVATE_EGRESS_PROVING_KEY.get_or_init(|| Self::build().map(Arc::new)) {
            Ok(key) => Ok(key.as_ref()),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn cached_arc() -> Result<Arc<Self>, AssetOrchardError> {
        match ASSET_ORCHARD_PRIVATE_EGRESS_PROVING_KEY.get_or_init(|| Self::build().map(Arc::new)) {
            Ok(key) => Ok(Arc::clone(key)),
            Err(error) => Err(error.clone()),
        }
    }

    pub fn is_sound_v1_cached() -> bool {
        matches!(ASSET_ORCHARD_PRIVATE_EGRESS_PROVING_KEY.get(), Some(Ok(_)))
    }

    fn build_pre_cutover_v2() -> Result<Self, AssetOrchardError> {
        let params = asset_orchard_k15_params()?.clone();
        let full_shape = PreCutoverAssetOrchardPrivateEgressV2Circuit::full_shape();
        let verifying_key = AssetOrchardPrivateEgressVerifyingKey::cached_for_pre_cutover()?;
        let vk = verifying_key.vk.clone();
        let metadata = verifying_key.metadata.clone();
        let pk = keygen_pk(&params, vk, &full_shape).map_err(|error| {
            AssetOrchardError::new(
                "asset_orchard_private_egress_v2_pk_build_failed",
                error.to_string(),
            )
        })?;
        Ok(Self {
            params,
            pk,
            metadata,
        })
    }

    pub fn cached_for_pre_cutover() -> Result<Arc<Self>, AssetOrchardError> {
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_PRE_CUTOVER_PROVING_KEY.get_or_init(
            Self::build_pre_cutover_v2,
            "asset_orchard_private_egress_v2_pre_cutover_retired",
            "pre-cutover asset-orchard private-egress v2 proving key has been retired after sound-circuits activation",
        )
    }

    /// Permanently retires and evicts the cached pre-cutover `v2` proving key once
    /// `asset_orchard_sound_circuits_v1` is active. Returns `true` if a cached key
    /// was evicted; subsequent calls are no-ops and later pre-cutover requests are
    /// refused without re-running keygen. The evicted key is dropped outside the
    /// write lock and any in-flight proof holding an `Arc` finishes safely.
    pub fn evict_pre_cutover() -> bool {
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_PRE_CUTOVER_PROVING_KEY.retire()
    }

    pub fn is_pre_cutover_cached() -> bool {
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_PRE_CUTOVER_PROVING_KEY.is_cached()
    }

    pub fn is_pre_cutover_retired() -> bool {
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_PRE_CUTOVER_PROVING_KEY.is_retired()
    }

    pub fn cached_for_cutover(sound_circuits_active: bool) -> Result<Arc<Self>, AssetOrchardError> {
        if sound_circuits_active {
            Self::cached_arc()
        } else {
            Self::cached_for_pre_cutover()
        }
    }

    pub fn metadata(&self) -> &AssetOrchardPrivateEgressPinnedMetadata {
        &self.metadata
    }

    pub fn create_proof(
        &self,
        circuit: &AssetOrchardPrivateEgressCircuit,
        mut rng: impl RngCore + CryptoRng,
    ) -> Result<Vec<u8>, AssetOrchardError> {
        circuit.require_full_note_witness()?;
        let public_instance = circuit.public_instance.ok_or_else(|| {
            AssetOrchardError::new(
                "missing_public_instance",
                "asset-orchard private egress proof requires a public instance",
            )
        })?;
        let instance_column = [&public_instance[..]];
        let instances = [&instance_column[..]];
        let mut transcript = Blake2bWrite::<_, vesta::Affine, Challenge255<_>>::init(vec![]);
        if self.metadata.circuit_id
            == crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
        {
            let legacy_circuit = PreCutoverAssetOrchardPrivateEgressV2Circuit(circuit.clone());
            create_proof(
                &self.params,
                &self.pk,
                std::slice::from_ref(&legacy_circuit),
                &instances,
                &mut rng,
                &mut transcript,
            )
            .map_err(|error| {
                AssetOrchardError::new(
                    "asset_orchard_private_egress_proof_create_failed",
                    error.to_string(),
                )
            })?;
        } else {
            create_proof(
                &self.params,
                &self.pk,
                std::slice::from_ref(circuit),
                &instances,
                &mut rng,
                &mut transcript,
            )
            .map_err(|error| {
                AssetOrchardError::new(
                    "asset_orchard_private_egress_proof_create_failed",
                    error.to_string(),
                )
            })?;
        }
        Ok(transcript.finalize())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrchardSwapBuildResult {
    pub action: AssetOrchardSwapAction,
    pub output_notes: [AssetOrchardWalletNote; ASSET_ORCHARD_LEG_COUNT],
    pub anchor: AssetOrchardFieldElement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrchardPrivateEgressBuildResult {
    pub action: AssetOrchardPrivateEgressAction,
    pub anchor: AssetOrchardFieldElement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrchardPrivatePrimaryIssueBuildResult {
    pub action: AssetOrchardPrivatePrimaryIssueAction,
    pub output_note: AssetOrchardWalletNote,
    pub anchor: AssetOrchardFieldElement,
    pub proof_timing: AssetOrchardPrivatePrimaryProofTimingV1,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AssetOrchardPrivatePrimaryProofTimingV1 {
    pub schema: String,
    pub witness_preparation_ns: u64,
    pub output_validity_proof_action_ns: u64,
    pub binding_and_outer_circuit_ns: u64,
    pub outer_proving_key_ns: u64,
    pub outer_proof_generation_ns: u64,
    pub action_assembly_and_authorization_ns: u64,
    pub total_ns: u64,
}

fn private_primary_elapsed_ns(start: std::time::Instant) -> u64 {
    start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX)
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_egress_action(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    to: &str,
    asset_id: &str,
    amount: u64,
    fee: u64,
    policy_id: &str,
    disclosure_hash: &str,
    pool_output_commitments: &[String],
) -> Result<AssetOrchardPrivateEgressBuildResult, AssetOrchardError> {
    build_asset_orchard_private_egress_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        to,
        asset_id,
        amount,
        fee,
        policy_id,
        disclosure_hash,
        pool_output_commitments,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_egress_action_with_cutover(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    to: &str,
    asset_id: &str,
    amount: u64,
    fee: u64,
    policy_id: &str,
    disclosure_hash: &str,
    pool_output_commitments: &[String],
    sound_circuits_active: bool,
) -> Result<AssetOrchardPrivateEgressBuildResult, AssetOrchardError> {
    let total_start = std::time::Instant::now();
    let mut timing = AssetOrchardPrivateEgressActionBuildTimingReport::default();

    let stage_start = std::time::Instant::now();
    let pool_domain =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    validate_wallet_note_for_swap(&input_note, pool_domain)?;
    if input_note.asset_id != asset_id {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_egress_asset_id_mismatch",
            "private egress asset_id must match the shielded input note asset_id",
        ));
    }
    if input_note.value != amount {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_egress_amount_mismatch",
            "private egress v1 requires amount to equal the full shielded note value",
        ));
    }
    if fee != 0 {
        return Err(AssetOrchardError::new(
            "unsupported_asset_orchard_private_egress_fee",
            "asset-orchard private egress v1 requires fee 0",
        ));
    }
    let expected_tag = AssetTag::derive(asset_id)?;
    if input_note.note.asset_tag_lo != expected_tag.lo
        || input_note.note.asset_tag_hi != expected_tag.hi
    {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_egress_asset_tag_mismatch",
            "private egress wallet note asset tag does not match asset_id",
        ));
    }
    timing.validation_domain_ms = asset_orchard_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let (anchor, merkle_witness) = asset_orchard_merkle_witness_from_commitments(
        pool_output_commitments,
        input_note.output_commitment.as_hex(),
    )?;
    timing.merkle_witness_ms = asset_orchard_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let signing_key = asset_orchard_spend_signing_key(&input_note)?;
    let alpha = private_egress_spend_randomizer();
    let input_witness = wallet_note_to_swap_witness(
        pool_domain,
        &input_note,
        Some(merkle_witness),
        Some(spend_authority_from_wallet_note_with_alpha(
            &input_note,
            &signing_key,
            alpha.clone(),
        )?),
    )?;
    timing.signing_witness_prep_ms = asset_orchard_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let nullifier = asset_derive_nullifier(
        pool_domain,
        *input_witness.nk,
        *input_witness.note.rho,
        *input_witness.note.psi,
        input_witness.cmx,
    )?;
    let rk_point = randomized_verification_key_point(&input_witness)?;
    let rk = RandomizedVerificationKeyFields::from_affine(rk_point)?;
    timing.nullifier_rvk_ms = asset_orchard_timing_elapsed_ms(stage_start);

    let circuit_id =
        crate::asset_orchard::active_asset_orchard_private_egress_circuit_id(sound_circuits_active);
    let stage_start = std::time::Instant::now();
    let exit_binding_hash = asset_orchard_private_egress_exit_binding_hash(
        &AssetOrchardPrivateEgressExitBindingPreimage {
            chain_id,
            genesis_hash,
            protocol_version,
            pool_id: ASSET_ORCHARD_POOL_ID_V1,
            circuit_id,
            pool_domain,
            to,
            asset_id,
            amount,
            fee,
            policy_id,
            disclosure_hash,
        },
    )?;
    let public_fields = AssetOrchardPrivateEgressPublicFields {
        pool_domain,
        anchor: anchor.to_field()?,
        nullifier,
        randomized_verification_key: rk,
        asset_tag: expected_tag,
        amount,
        fee,
        exit_binding_hash,
    };
    let circuit =
        AssetOrchardPrivateEgressCircuit::new_with_note_witness(input_witness, &public_fields)?;
    timing.exit_binding_public_fields_circuit_ms = asset_orchard_timing_elapsed_ms(stage_start);
    timing.pre_key_ms = timing.validation_domain_ms
        + timing.merkle_witness_ms
        + timing.signing_witness_prep_ms
        + timing.nullifier_rvk_ms
        + timing.exit_binding_public_fields_circuit_ms;

    let stage_start = std::time::Instant::now();
    let proof_key = AssetOrchardPrivateEgressProvingKey::cached_for_cutover(sound_circuits_active)?;
    timing.proving_key_cached_ms = asset_orchard_timing_elapsed_ms(stage_start);
    timing.key_build_ms = timing.proving_key_cached_ms;

    let stage_start = std::time::Instant::now();
    let proof = proof_key.create_proof(&circuit, OsRng)?;
    timing.proof_generation_ms = asset_orchard_timing_elapsed_ms(stage_start);
    timing.proof_gen_ms = timing.proof_generation_ms;

    let stage_start = std::time::Instant::now();
    let placeholder =
        AssetOrchardSpendAuthSignature::from_orchard(&signing_key.sign(OsRng, b"placeholder"));
    let mut action = AssetOrchardPrivateEgressAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain),
        anchor: anchor.clone(),
        nullifier: AssetOrchardFieldElement::from_field(nullifier),
        randomized_verification_key: AssetOrchardPoint::from_affine(rk_point)?,
        asset_tag_lo: expected_tag.lo,
        asset_tag_hi: expected_tag.hi,
        amount,
        fee,
        exit_binding_hash: AssetOrchardSwapBindingHash::from_bytes(&exit_binding_hash),
        proof: AssetOrchardProofBytes::from_bytes(&proof)?,
        spend_authorization_signature: placeholder,
    };
    let sighash = action.sighash(
        chain_id,
        genesis_hash,
        protocol_version,
        to,
        asset_id,
        policy_id,
        disclosure_hash,
    )?;
    action.spend_authorization_signature = AssetOrchardSpendAuthSignature::from_orchard(
        &signing_key.randomize(&alpha).sign(OsRng, &sighash),
    );
    action.validate_for_sound_circuits(sound_circuits_active)?;
    timing.action_assembly_sighash_signature_ms = asset_orchard_timing_elapsed_ms(stage_start);
    timing.post_proof_ms = timing.action_assembly_sighash_signature_ms;
    timing.total_ms = asset_orchard_timing_elapsed_ms(total_start);
    timing.result = "ok".to_string();
    record_asset_orchard_private_egress_action_build_timing(timing);
    Ok(AssetOrchardPrivateEgressBuildResult { action, anchor })
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_primary_issue_action(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    output_note_seed_hex: &str,
    route_id: &str,
    subscriber: &str,
    ethereum_recipient: &str,
    reservation_id: &str,
    subscription_nonce: &str,
    route_epoch: u64,
    policy_epoch: u64,
    policy_hash: &str,
    pricing_nav_epoch: u64,
    pricing_reserve_packet_hash: &str,
    mint_amount_atoms: u64,
    settlement_value_atoms: u64,
    expires_at_height: u64,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    pool_output_commitments: &[String],
) -> Result<AssetOrchardPrivatePrimaryIssueBuildResult, AssetOrchardError> {
    build_asset_orchard_private_primary_issue_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        output_note_seed_hex,
        route_id,
        subscriber,
        ethereum_recipient,
        reservation_id,
        subscription_nonce,
        route_epoch,
        policy_epoch,
        policy_hash,
        pricing_nav_epoch,
        pricing_reserve_packet_hash,
        mint_amount_atoms,
        settlement_value_atoms,
        expires_at_height,
        settlement_asset_id,
        native_nav_asset_id,
        pool_output_commitments,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_primary_issue_action_with_cutover(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    output_note_seed_hex: &str,
    route_id: &str,
    subscriber: &str,
    ethereum_recipient: &str,
    reservation_id: &str,
    subscription_nonce: &str,
    route_epoch: u64,
    policy_epoch: u64,
    policy_hash: &str,
    pricing_nav_epoch: u64,
    pricing_reserve_packet_hash: &str,
    mint_amount_atoms: u64,
    settlement_value_atoms: u64,
    expires_at_height: u64,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    pool_output_commitments: &[String],
    sound_circuits_active: bool,
) -> Result<AssetOrchardPrivatePrimaryIssueBuildResult, AssetOrchardError> {
    build_asset_orchard_private_primary_action(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        output_note_seed_hex,
        route_id,
        subscriber,
        ethereum_recipient,
        reservation_id,
        subscription_nonce,
        route_epoch,
        policy_epoch,
        policy_hash,
        pricing_nav_epoch,
        pricing_reserve_packet_hash,
        mint_amount_atoms,
        settlement_value_atoms,
        expires_at_height,
        settlement_asset_id,
        native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
        pool_output_commitments,
        sound_circuits_active,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_primary_redeem_action(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    output_note_seed_hex: &str,
    route_id: &str,
    owner: &str,
    settlement_recipient: &str,
    redemption_id: &str,
    redemption_nonce: &str,
    route_epoch: u64,
    policy_epoch: u64,
    policy_hash: &str,
    pricing_nav_epoch: u64,
    pricing_reserve_packet_hash: &str,
    nav_amount_atoms: u64,
    settlement_output_atoms: u64,
    expires_at_height: u64,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    pool_output_commitments: &[String],
) -> Result<AssetOrchardPrivatePrimaryIssueBuildResult, AssetOrchardError> {
    build_asset_orchard_private_primary_redeem_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        output_note_seed_hex,
        route_id,
        owner,
        settlement_recipient,
        redemption_id,
        redemption_nonce,
        route_epoch,
        policy_epoch,
        policy_hash,
        pricing_nav_epoch,
        pricing_reserve_packet_hash,
        nav_amount_atoms,
        settlement_output_atoms,
        expires_at_height,
        settlement_asset_id,
        native_nav_asset_id,
        pool_output_commitments,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_private_primary_redeem_action_with_cutover(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    output_note_seed_hex: &str,
    route_id: &str,
    owner: &str,
    settlement_recipient: &str,
    redemption_id: &str,
    redemption_nonce: &str,
    route_epoch: u64,
    policy_epoch: u64,
    policy_hash: &str,
    pricing_nav_epoch: u64,
    pricing_reserve_packet_hash: &str,
    nav_amount_atoms: u64,
    settlement_output_atoms: u64,
    expires_at_height: u64,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    pool_output_commitments: &[String],
    sound_circuits_active: bool,
) -> Result<AssetOrchardPrivatePrimaryIssueBuildResult, AssetOrchardError> {
    build_asset_orchard_private_primary_action(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        output_note_seed_hex,
        route_id,
        owner,
        settlement_recipient,
        redemption_id,
        redemption_nonce,
        route_epoch,
        policy_epoch,
        policy_hash,
        pricing_nav_epoch,
        pricing_reserve_packet_hash,
        nav_amount_atoms,
        settlement_output_atoms,
        expires_at_height,
        settlement_asset_id,
        native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
        pool_output_commitments,
        sound_circuits_active,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_asset_orchard_private_primary_action(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_note: AssetOrchardWalletNote,
    output_note_seed_hex: &str,
    route_id: &str,
    subscriber: &str,
    ethereum_recipient: &str,
    reservation_id: &str,
    subscription_nonce: &str,
    route_epoch: u64,
    policy_epoch: u64,
    policy_hash: &str,
    pricing_nav_epoch: u64,
    pricing_reserve_packet_hash: &str,
    mint_amount_atoms: u64,
    settlement_value_atoms: u64,
    expires_at_height: u64,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    schema: &str,
    pool_output_commitments: &[String],
    sound_circuits_active: bool,
) -> Result<AssetOrchardPrivatePrimaryIssueBuildResult, AssetOrchardError> {
    let total_start = std::time::Instant::now();
    let witness_start = std::time::Instant::now();
    let is_redeem = schema == ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1;
    if !is_redeem && schema != ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1 {
        return Err(AssetOrchardError::new(
            "unsupported_asset_orchard_private_primary_schema",
            format!("unsupported private-primary action schema `{schema}`"),
        ));
    }
    let pool_domain =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    validate_wallet_note_for_swap(&input_note, pool_domain)?;
    let input_asset_id = if is_redeem {
        native_nav_asset_id
    } else {
        settlement_asset_id
    };
    let input_value = if is_redeem {
        mint_amount_atoms
    } else {
        settlement_value_atoms
    };
    if input_note.asset_id != input_asset_id {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_primary_issue_asset_id_mismatch",
            "private-primary input note does not contain the governed input asset",
        ));
    }
    if input_note.value != input_value {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_primary_issue_amount_mismatch",
            "private-primary input value must equal the full shielded input-note value",
        ));
    }
    let settlement_tag = AssetTag::derive(settlement_asset_id)?;
    let native_nav_tag = AssetTag::derive(native_nav_asset_id)?;
    let input_tag = if is_redeem {
        native_nav_tag
    } else {
        settlement_tag
    };
    if input_note.note.asset_tag_lo != input_tag.lo || input_note.note.asset_tag_hi != input_tag.hi
    {
        return Err(AssetOrchardError::new(
            "asset_orchard_private_primary_issue_settlement_tag_mismatch",
            "private-primary input-note tag does not match the governed input asset",
        ));
    }

    let (anchor, merkle_witness) = asset_orchard_merkle_witness_from_commitments(
        pool_output_commitments,
        input_note.output_commitment.as_hex(),
    )?;
    let signing_key = asset_orchard_spend_signing_key(&input_note)?;
    let alpha = private_egress_spend_randomizer();
    let input_witness = wallet_note_to_swap_witness(
        pool_domain,
        &input_note,
        Some(merkle_witness),
        Some(spend_authority_from_wallet_note_with_alpha(
            &input_note,
            &signing_key,
            alpha.clone(),
        )?),
    )?;
    let nullifier = asset_derive_nullifier(
        pool_domain,
        *input_witness.nk,
        *input_witness.note.rho,
        *input_witness.note.psi,
        input_witness.cmx,
    )?;
    let rk_point = randomized_verification_key_point(&input_witness)?;
    let rk = RandomizedVerificationKeyFields::from_affine(rk_point)?;

    let output_asset_id = if is_redeem {
        settlement_asset_id
    } else {
        native_nav_asset_id
    };
    let output_value = if is_redeem {
        settlement_value_atoms
    } else {
        mint_amount_atoms
    };
    let output_note = build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        output_asset_id,
        output_value,
        output_note_seed_hex,
    )?;
    if pool_output_commitments
        .iter()
        .any(|existing| existing == output_note.output_commitment.as_hex())
    {
        return Err(AssetOrchardError::new(
            "asset_orchard_output_already_exists",
            "private-primary output commitment already exists in the pool",
        ));
    }
    let encrypted_output =
        crate::asset_orchard_note_encryption::encrypt_asset_orchard_wallet_note_with_rng(
            chain_id,
            genesis_hash,
            protocol_version,
            &output_note,
            &crate::asset_orchard_note_encryption::outgoing_key(&input_note),
            &mut OsRng,
        )?;
    let witness_preparation_ns = private_primary_elapsed_ns(witness_start);
    // Prove the newly encrypted NAV output in a synthetic singleton tree.
    // Validators independently derive this tree's anchor from the public
    // output commitment, so this pinned proof establishes the commitment's
    // asset tag and exact value without revealing the note opening.
    let circuit_id =
        crate::asset_orchard::active_asset_orchard_private_egress_circuit_id(sound_circuits_active);
    let output_validity_start = std::time::Instant::now();
    let output_validity = build_asset_orchard_private_egress_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        output_note.clone(),
        output_note.output_commitment.as_hex(),
        output_asset_id,
        output_value,
        0,
        if is_redeem {
            ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_OUTPUT_VALIDITY_POLICY_V1
        } else {
            ASSET_ORCHARD_PRIVATE_PRIMARY_OUTPUT_VALIDITY_POLICY_V1
        },
        route_id,
        &[output_note.output_commitment.as_hex().to_string()],
        sound_circuits_active,
    )?;
    let output_validity_proof_action_ns = private_primary_elapsed_ns(output_validity_start);
    let binding_start = std::time::Instant::now();
    let primary_binding_hash = asset_orchard_private_primary_issue_binding_hash(
        &AssetOrchardPrivatePrimaryIssueBindingPreimage {
            chain_id,
            genesis_hash,
            protocol_version,
            schema,
            pool_id: ASSET_ORCHARD_POOL_ID_V1,
            circuit_id,
            pool_domain,
            route_id,
            settlement_asset_id,
            native_nav_asset_id,
            subscriber,
            ethereum_recipient,
            reservation_id,
            subscription_nonce,
            route_epoch,
            policy_epoch,
            policy_hash,
            pricing_nav_epoch,
            pricing_reserve_packet_hash,
            mint_amount_atoms,
            settlement_value_atoms,
            expires_at_height,
            output_commitment: output_note.output_commitment.to_field()?,
            encrypted_output: &encrypted_output,
            output_validity_action: &output_validity.action,
            settlement_asset_tag: settlement_tag,
            native_nav_asset_tag: native_nav_tag,
        },
    )?;
    let public_fields = AssetOrchardPrivateEgressPublicFields {
        pool_domain,
        anchor: anchor.to_field()?,
        nullifier,
        randomized_verification_key: rk,
        asset_tag: input_tag,
        amount: input_value,
        fee: 0,
        exit_binding_hash: primary_binding_hash,
    };
    let circuit =
        AssetOrchardPrivateEgressCircuit::new_with_note_witness(input_witness, &public_fields)?;
    let binding_and_outer_circuit_ns = private_primary_elapsed_ns(binding_start);
    let proving_key_start = std::time::Instant::now();
    let proving_key =
        AssetOrchardPrivateEgressProvingKey::cached_for_cutover(sound_circuits_active)?;
    let outer_proving_key_ns = private_primary_elapsed_ns(proving_key_start);
    let proof_start = std::time::Instant::now();
    let proof = proving_key.create_proof(&circuit, OsRng)?;
    let outer_proof_generation_ns = private_primary_elapsed_ns(proof_start);

    let assembly_start = std::time::Instant::now();
    let placeholder =
        AssetOrchardSpendAuthSignature::from_orchard(&signing_key.sign(OsRng, b"placeholder"));
    let mut action = AssetOrchardPrivatePrimaryIssueAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: schema.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        route_id: route_id.to_string(),
        subscriber: subscriber.to_string(),
        ethereum_recipient: ethereum_recipient.to_string(),
        reservation_id: reservation_id.to_string(),
        subscription_nonce: subscription_nonce.to_string(),
        route_epoch,
        policy_epoch,
        policy_hash: policy_hash.to_string(),
        pricing_nav_epoch,
        pricing_reserve_packet_hash: pricing_reserve_packet_hash.to_string(),
        mint_amount_atoms,
        settlement_value_atoms,
        expires_at_height,
        output_commitment: output_note.output_commitment.clone(),
        encrypted_output,
        output_validity_action: Box::new(output_validity.action),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain),
        anchor: anchor.clone(),
        nullifier: AssetOrchardFieldElement::from_field(nullifier),
        randomized_verification_key: AssetOrchardPoint::from_affine(rk_point)?,
        settlement_asset_tag_lo: settlement_tag.lo,
        settlement_asset_tag_hi: settlement_tag.hi,
        native_nav_asset_tag_lo: native_nav_tag.lo,
        native_nav_asset_tag_hi: native_nav_tag.hi,
        primary_binding_hash: AssetOrchardSwapBindingHash::from_bytes(&primary_binding_hash),
        proof: AssetOrchardProofBytes::from_bytes(&proof)?,
        spend_authorization_signature: placeholder,
    };
    let sighash = action.sighash_for_sound_circuits(
        chain_id,
        genesis_hash,
        protocol_version,
        settlement_asset_id,
        native_nav_asset_id,
        sound_circuits_active,
    )?;
    action.spend_authorization_signature = AssetOrchardSpendAuthSignature::from_orchard(
        &signing_key.randomize(&alpha).sign(OsRng, &sighash),
    );
    action.validate_for_sound_circuits(sound_circuits_active)?;
    action.verify_spend_authorization_for_sound_circuits(
        chain_id,
        genesis_hash,
        protocol_version,
        settlement_asset_id,
        native_nav_asset_id,
        sound_circuits_active,
    )?;
    let action_assembly_and_authorization_ns = private_primary_elapsed_ns(assembly_start);
    Ok(AssetOrchardPrivatePrimaryIssueBuildResult {
        action,
        output_note,
        anchor,
        proof_timing: AssetOrchardPrivatePrimaryProofTimingV1 {
            schema: "postfiat.asset_orchard.private_primary_proof_timing.v1".to_string(),
            witness_preparation_ns,
            output_validity_proof_action_ns,
            binding_and_outer_circuit_ns,
            outer_proving_key_ns,
            outer_proof_generation_ns,
            action_assembly_and_authorization_ns,
            total_ns: private_primary_elapsed_ns(total_start),
        },
    })
}

pub fn build_asset_orchard_swap_action(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_notes: [AssetOrchardWalletNote; ASSET_ORCHARD_LEG_COUNT],
    // Borrowed so the caller's owner (e.g. `Zeroizing<String>`) is the only copy; issue #181.
    output_note_seed_hexes: [&str; ASSET_ORCHARD_LEG_COUNT],
    pool_output_commitments: &[String],
    pricing_claim: crate::asset_orchard::AssetOrchardPricingClaim,
) -> Result<AssetOrchardSwapBuildResult, AssetOrchardError> {
    build_asset_orchard_swap_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        input_notes,
        output_note_seed_hexes,
        pool_output_commitments,
        pricing_claim,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_asset_orchard_swap_action_with_cutover(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    input_notes: [AssetOrchardWalletNote; ASSET_ORCHARD_LEG_COUNT],
    // Borrowed so the caller's owner (e.g. `Zeroizing<String>`) is the only copy; issue #181.
    output_note_seed_hexes: [&str; ASSET_ORCHARD_LEG_COUNT],
    pool_output_commitments: &[String],
    pricing_claim: crate::asset_orchard::AssetOrchardPricingClaim,
    sound_circuits_active: bool,
) -> Result<AssetOrchardSwapBuildResult, AssetOrchardError> {
    if input_notes[0].output_commitment == input_notes[1].output_commitment {
        return Err(AssetOrchardError::new(
            "duplicate_asset_orchard_input_note",
            "asset-orchard swap inputs must be distinct notes",
        ));
    }
    // Convenience adapter for a wallet that owns both notes. Counterparties
    // exchange only the contributions below and authorize on separate hosts.
    let leg = |i: usize| {
        let other = &input_notes[1 - i];
        AssetOrchardSwapLeg::prepare_local(
            chain_id,
            genesis_hash,
            protocol_version,
            &input_notes[i],
            &other.asset_id,
            other.value,
            output_note_seed_hexes[i],
        )
    };
    let legs = [leg(0)?, leg(1)?];
    let proposal = prove_asset_orchard_swap(
        chain_id,
        genesis_hash,
        protocol_version,
        &legs,
        pool_output_commitments,
        pricing_claim.clone(),
        sound_circuits_active,
    )?;
    let sign = |i: usize| {
        legs[i].authorize(
            chain_id,
            genesis_hash,
            protocol_version,
            i,
            &input_notes[i],
            output_note_seed_hexes[i],
            &pricing_claim,
            &proposal,
            sound_circuits_active,
        )
    };
    let [(sig0, out0), (sig1, out1)] = [sign(0)?, sign(1)?];
    let action = assemble_asset_orchard_swap(
        chain_id,
        genesis_hash,
        protocol_version,
        proposal,
        [sig0, sig1],
    )?;
    Ok(AssetOrchardSwapBuildResult {
        anchor: action.anchor.clone(),
        action,
        output_notes: [out0, out1],
    })
}

/// Local-only witness owner. Only SplitInput, SplitOutput and proofs are wire objects.
pub struct AssetOrchardSwapLeg {
    input: crate::AssetOrchardPublicNoteOpening,
    ak: AssetOrchardPoint,
    alpha: crate::asset_orchard::AssetOrchardSecret<String>,
    nk: crate::asset_orchard::AssetOrchardSecret<AssetOrchardFieldElement>,
    rivk: crate::asset_orchard::AssetOrchardSecret<String>,
    ovk: crate::asset_orchard::AssetOrchardSecret<[u8; 32]>,
    transmission: AssetOrchardPoint,
    receipt: crate::AssetOrchardViewedNote,
}

impl AssetOrchardSwapLeg {
    /// Authenticate the original ciphertext locally. Use a fresh receipt seed.
    pub fn prepare(
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        input: &AssetOrchardWalletNote,
        input_ciphertext: &[u8],
        receive_asset: &str,
        receive_amount: u64,
        receive_seed: &str,
    ) -> Result<Self, AssetOrchardError> {
        let recovered = crate::AssetOrchardViewingKey::from_wallet_note(input)?.incoming(
            chain,
            genesis,
            version,
            input.output_commitment.as_hex(),
            input_ciphertext,
        )?;
        if recovered.as_ref() != Some(&crate::AssetOrchardViewedNote::from(input)) {
            return Err(AssetOrchardError::new(
                "asset_orchard_swap_requires_v2_input",
                "split custody requires the matching on-chain v2 input ciphertext",
            ));
        }
        Self::prepare_local(
            chain,
            genesis,
            version,
            input,
            receive_asset,
            receive_amount,
            receive_seed,
        )
    }

    fn prepare_local(
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        input: &AssetOrchardWalletNote,
        receive_asset: &str,
        receive_amount: u64,
        receive_seed: &str,
    ) -> Result<Self, AssetOrchardError> {
        validate_wallet_note_for_swap(
            input,
            AssetOrchardSwapAction::expected_pool_domain(chain, genesis, version)?,
        )?;
        let authority =
            spend_authority_from_wallet_note(input, &asset_orchard_spend_signing_key(input)?)?;
        let receipt = build_asset_orchard_wallet_note(
            chain,
            genesis,
            version,
            receive_asset,
            receive_amount,
            receive_seed,
        )?;
        Ok(Self {
            input: input.note.clone(),
            ak: AssetOrchardPoint::from_affine(*authority.ak)?,
            alpha: crate::asset_orchard::AssetOrchardSecret::new(bytes_to_hex(&*Zeroizing::new(
                authority.alpha.to_repr(),
            ))),
            nk: input.nk.clone(),
            rivk: input.rivk.clone(),
            ovk: crate::asset_orchard_note_encryption::outgoing_key(input),
            transmission: crate::asset_orchard_note_encryption::transmission_key(&receipt)?,
            receipt: (&receipt).into(),
        })
    }

    fn witness(
        &self,
        pool: pallas::Base,
        path: AssetOrchardMerkleWitness,
    ) -> Result<AssetOrchardSwapNoteWitness, AssetOrchardError> {
        Ok(AssetOrchardSwapNoteWitness::from_note_with_nk(
            pool,
            self.input.to_note_opening()?,
            self.nk.to_field()?.into(),
        )?
        .with_merkle_witness(path)
        .with_spend_authority(AssetOrchardSpendAuthorityWitness {
            ak: self.ak.to_affine()?.into(),
            alpha: scalar_from_hex("swap_alpha", &self.alpha)?.into(),
            rivk: scalar_from_hex("swap_rivk", &self.rivk)?.into(),
        }))
    }

    fn output(
        &self,
        rho: pallas::Base,
    ) -> Result<crate::AssetOrchardViewedNote, AssetOrchardError> {
        let mut out = self.receipt.clone();
        let rseed = crate::asset_orchard::fixed_lower_hex_array::<32>("swap_rseed", &out.rseed)?;
        let mut opening = out.note.to_note_opening()?;
        opening.rho = rho.into();
        opening.psi = crate::orchard_psi(&rseed, rho)?.into();
        opening.rcm = crate::orchard_rcm(&rseed, rho)?.into();
        out.note = crate::AssetOrchardPublicNoteOpening::from_note(&opening)?;
        Ok(out)
    }

    /// Run on the owner's host using the locally retained contribution.
    /// Check the exact price, debit and recoverable receipt before signing.
    /// Only the signature leaves this host. Keep the returned wallet note local.
    pub fn authorize(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        index: usize,
        input: &AssetOrchardWalletNote,
        receive_seed: &str,
        price: &crate::AssetOrchardPricingClaim,
        proposal: &AssetOrchardSwapAction,
        sound: bool,
    ) -> Result<(AssetOrchardSpendAuthSignature, AssetOrchardWalletNote), AssetOrchardError> {
        let mismatch = || {
            AssetOrchardError::new(
                "asset_orchard_swap_leg_mismatch",
                "proposal differs from local swap terms",
            )
        };
        proposal.validate_domain_binding(chain, genesis, version)?;
        proposal.validate_for_sound_circuits(sound)?;
        if index >= ASSET_ORCHARD_LEG_COUNT
            || &proposal.pricing_claim != price
            || (proposal.circuit_id != SPLIT_ID
                && proposal.circuit_id != crate::active_asset_orchard_swap_circuit_id(sound))
            || self.input != input.note
            || proposal.nullifiers[index]
                != crate::asset_orchard_wallet_note_nullifier(chain, genesis, version, input)?
        {
            return Err(mismatch());
        }
        let output = crate::decrypt_asset_orchard_wallet_note(
            chain,
            genesis,
            version,
            receive_seed,
            proposal.output_commitments[index].as_hex(),
            &proposal.encrypted_outputs[index].to_bytes()?,
        )?
        .ok_or_else(mismatch)?;
        if output.value != self.receipt.note.value
            || output.asset_id != self.receipt.asset_id
            || output.note.pk_d != self.receipt.note.pk_d
        {
            return Err(mismatch());
        }
        if proposal.circuit_id == SPLIT_ID {
            verify_split_proof(&proposal.proof.to_bytes()?, &proposal.public_instance()?)?;
        } else {
            let paid = 1 - index;
            let outgoing = crate::AssetOrchardViewingKey::from_wallet_note(input)?
                .outgoing(
                    chain,
                    genesis,
                    version,
                    proposal.output_commitments[paid].as_hex(),
                    &proposal.encrypted_outputs[paid].to_bytes()?,
                )?
                .ok_or_else(mismatch)?;
            if outgoing.asset_id != input.asset_id || outgoing.note.value != input.value {
                return Err(mismatch());
            }
        }
        let key = asset_orchard_spend_signing_key(input)?
            .randomize(&scalar_from_hex("swap_alpha", &self.alpha)?);
        let rk = spend_auth_verification_key_affine(&VerificationKey::from(&key))?;
        if proposal.randomized_verification_keys[index].to_affine()? != rk {
            return Err(mismatch());
        }
        let digest = proposal.sighash(chain, genesis, version)?;
        Ok((
            AssetOrchardSpendAuthSignature::from_orchard(&key.sign(OsRng, &digest)),
            output,
        ))
    }
}

/// Verify both authorizations against the same chain-bound proposal.
pub fn assemble_asset_orchard_swap(
    chain: &str,
    genesis: [u8; 32],
    version: u32,
    mut proposal: AssetOrchardSwapAction,
    signatures: [AssetOrchardSpendAuthSignature; 2],
) -> Result<AssetOrchardSwapAction, AssetOrchardError> {
    proposal.spend_authorization_signatures = Vec::from(signatures);
    proposal.verify_spend_authorizations(chain, genesis, version)?;
    Ok(proposal)
}

/// Single-wallet compatibility path only. Never accept another party’s witness.
pub fn prove_asset_orchard_swap(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    legs: &[AssetOrchardSwapLeg; 2],
    pool_output_commitments: &[String],
    pricing_claim: crate::AssetOrchardPricingClaim,
    sound_circuits_active: bool,
) -> Result<AssetOrchardSwapAction, AssetOrchardError> {
    prepare_swap_proposal(
        chain_id,
        genesis_hash,
        protocol_version,
        legs,
        pool_output_commitments,
        pricing_claim,
        sound_circuits_active,
        |circuit| {
            AssetOrchardSwapProvingKey::cached_for_cutover(sound_circuits_active)?
                .create_proof(circuit, OsRng)
        },
    )
}

fn prepare_swap_proposal(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    legs: &[AssetOrchardSwapLeg; 2],
    pool_output_commitments: &[String],
    pricing_claim: crate::AssetOrchardPricingClaim,
    sound_circuits_active: bool,
    prove: impl FnOnce(&AssetOrchardSwapConservationCircuit) -> Result<Vec<u8>, AssetOrchardError>,
) -> Result<AssetOrchardSwapAction, AssetOrchardError> {
    let pool_domain =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    let (anchor, paths) = asset_orchard_merkle_witnesses_from_commitments(
        pool_output_commitments,
        [
            legs[0].input.cmx(pool_domain)?.as_hex(),
            legs[1].input.cmx(pool_domain)?.as_hex(),
        ],
    )?;
    let [left, right] = paths;
    let input_witnesses = [
        legs[0].witness(pool_domain, left)?,
        legs[1].witness(pool_domain, right)?,
    ];
    let anchor_field = anchor.to_field()?;
    let input_nullifiers = asset_orchard_input_nullifiers(pool_domain, &input_witnesses)?;
    let randomized_keys = note_swap_randomized_verification_keys(&input_witnesses)?;
    let output_rhos = [
        asset_output_rho(
            pool_domain,
            anchor_field,
            input_nullifiers,
            randomized_keys,
            0,
        )?,
        asset_output_rho(
            pool_domain,
            anchor_field,
            input_nullifiers,
            randomized_keys,
            1,
        )?,
    ];
    let outputs = [
        legs[0].output(output_rhos[0])?,
        legs[1].output(output_rhos[1])?,
    ];
    let output_witnesses = [
        AssetOrchardSwapNoteWitness::from_note(pool_domain, outputs[0].note.to_note_opening()?)?,
        AssetOrchardSwapNoteWitness::from_note(pool_domain, outputs[1].note.to_note_opening()?)?,
    ];
    if output_witnesses[0].cmx == output_witnesses[1].cmx {
        return Err(AssetOrchardError::new(
            "duplicate_asset_orchard_output_note",
            "asset-orchard swap outputs must be distinct notes",
        ));
    }
    for output in &output_witnesses {
        if pool_output_commitments.contains(
            &AssetOrchardFieldElement::from_field(output.cmx)
                .as_hex()
                .to_string(),
        ) {
            return Err(AssetOrchardError::new(
                "asset_orchard_output_already_exists",
                "asset-orchard swap output commitment already exists in the pool",
            ));
        }
    }
    let encrypt = |i: usize| {
        crate::asset_orchard_note_encryption::encrypt_view(
            chain_id,
            genesis_hash,
            protocol_version,
            &outputs[i],
            &legs[i].transmission,
            &legs[1 - i].ovk,
            &mut OsRng,
        )
    };
    let encrypted_outputs = [encrypt(0)?, encrypt(1)?];
    let fields = asset_orchard_public_fields_from_witnesses(
        pool_domain,
        anchor_field,
        &input_witnesses,
        &output_witnesses,
        &encrypted_outputs,
        &pricing_claim,
    )?;
    let circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        input_witnesses.clone(),
        output_witnesses,
        true,
        &fields,
    )?;
    let proof = prove(&circuit)?;
    let circuit_id =
        crate::asset_orchard::active_asset_orchard_swap_circuit_id(sound_circuits_active);
    let rk_points = [
        randomized_verification_key_point(&input_witnesses[0])?,
        randomized_verification_key_point(&input_witnesses[1])?,
    ];
    let binding = AssetOrchardSwapBindingHash::from_bytes(&swap_binding_hash(&fields)?);
    let (accounting_inputs, accounting_outputs) =
        crate::asset_orchard::swap_accounting_from_openings(
            pool_domain,
            legs.each_ref().map(|leg| &leg.input),
            outputs.each_ref().map(|out| &out.note),
        )?;
    let placeholder = AssetOrchardSpendAuthSignature::parse_hex("00".repeat(64))?;
    let action = AssetOrchardSwapAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(fields.pool_domain),
        anchor: AssetOrchardFieldElement::from_field(fields.anchor),
        nullifiers: fields
            .nullifiers
            .into_iter()
            .map(AssetOrchardFieldElement::from_field)
            .collect(),
        randomized_verification_keys: rk_points
            .into_iter()
            .map(AssetOrchardPoint::from_affine)
            .collect::<Result<Vec<_>, _>>()?,
        output_commitments: fields
            .output_commitments
            .into_iter()
            .map(AssetOrchardFieldElement::from_field)
            .collect(),
        encrypted_outputs: encrypted_outputs.to_vec(),
        accounting_inputs,
        accounting_outputs,
        pricing_claim,
        swap_binding_hash: binding,
        fee: 0,
        proof: AssetOrchardProofBytes::from_bytes(&proof)?,
        spend_authorization_signatures: vec![placeholder.clone(), placeholder],
    };
    action.validate_for_sound_circuits(sound_circuits_active)?;
    Ok(action)
}

fn validate_wallet_note_for_swap(
    note: &AssetOrchardWalletNote,
    pool_domain: pallas::Base,
) -> Result<(), AssetOrchardError> {
    if note.pool_id != ASSET_ORCHARD_POOL_ID_V1 {
        return Err(AssetOrchardError::new(
            "unsupported_asset_orchard_wallet_note_pool",
            format!(
                "unsupported asset-orchard wallet note pool `{}`",
                note.pool_id
            ),
        ));
    }
    if note.pool_domain.to_field()? != pool_domain {
        return Err(AssetOrchardError::new(
            "asset_orchard_wallet_note_pool_domain_mismatch",
            "asset-orchard wallet note pool domain does not match chain/genesis/protocol",
        ));
    }
    note.note.validate_for_asset(&note.asset_id, note.value)?;
    let expected_cmx = note.note.cmx(pool_domain)?;
    if expected_cmx != note.output_commitment {
        return Err(AssetOrchardError::new(
            "asset_orchard_wallet_note_cmx_mismatch",
            "asset-orchard wallet note commitment does not match note opening",
        ));
    }
    Ok(())
}

// Issue #181 point 3: secret ownership from wallet note to circuit witness.
//
// - Wallet note `nk`, `rivk`, `spend_auth_signing_key`, `rseed` and the note opening are
//   `AssetOrchardSecret`/zeroizing owners already (548d4918).
// - `AssetNoteOpening` (from `to_note_opening`), the witness `nk` and every
//   `AssetOrchardSpendAuthorityWitness` field (`ak`, `alpha`, `rivk`) are now
//   `AssetOrchardSecretValue` owners: they and their clones wipe on drop, on success and on every
//   `?` exit, and their `Debug` is redacted. The pasta values themselves are `Copy` with no
//   `Zeroize`; reads (`*value`), moves and arithmetic make copies this crate cannot wipe.
// - Hex-decoded key and scalar bytes (`fixed_hex_array`, `fixed_lower_hex_array`,
//   `scalar_from_hex`, `parse_pallas_*`) are returned in `Zeroizing` owners; `parse_lower_hex`
//   validates the digits without decoding a second copy.
// - Wallet-note derivation (`build_asset_orchard_wallet_note_inner`,
//   `asset_orchard_incoming_viewing_key_from_seed`), `from_note`'s `rcm` hex, the nullifier and the
//   disclosed-egress check hold the seed, `rseed`, diversifier, `nk`, `rivk`, the spend scalar and
//   its bytes, `ivk` and the ivk scalar in owners. On the validator path the disclosed-egress
//   `nk`/`rivk` come from the public payload (node orchard_policy_actions.rs:3423); on the wallet
//   path they are the wallet's own keys, so they are wiped either way.
// - `SigningKey<SpendAuth>` (orchard 0.14 redpallas over reddsa 0.5.1) is `Clone + Debug` with
//   no `Drop`, and `try_from` takes its `[u8; 32]` by value; that upstream owner is not wiped
//   and must not be formatted.
// - `AssetOrchardMerkleWitness` and `cmx` are public tree data and stay plain.
// - halo2 `Value<T>` witnesses and the prover's buffers copy these values during proving; they
//   have no zeroize support (halo2_proofs 0.3).
//
// Plain copies that remain, and why:
// - `SigningKey<SpendAuth>` locals and their `randomize(&alpha)` results: asset_orchard.rs:654,
//   :719 (wallet-note `spend_key`), :3527 and :3552 (disclosed egress), and
//   asset_orchard_action_builders.rs:1016, :1382, :2049. The upstream type has no `Zeroize` or
//   `Drop` (see above); wiping it here would need `unsafe`.
// - By-value arguments to public functions: `scalar_enc` (asset_orchard.rs:3889),
//   `orchard_commit_ivk` (:663, :726, :3611), `asset_derive_nullifier` (:3437, :3596) and the
//   pasta `to_repr`/`from_repr` round trip of `ivk` (:665, :727, :3617). The callee owns its
//   argument copy; borrowing would change public signatures used by node, fuzz and wallets.
// - verify.rs:2681 `orchard_full_viewing_key_from_spending_key`, :2695
//   `orchard_scan_encrypted_outputs_with_spending_key` and :2708 `..._report_with_spending_key`
//   take the spending key as a public by-value `[u8; 32]`, so callers copy it out of the
//   `Zeroizing` result of `orchard_spending_key_from_zip32_seed`; the `SpendingKey` they build is
//   `Copy` upstream (point 5). The private `orchard_spending_key_from_bytes` now borrows.
fn wallet_note_to_swap_witness(
    pool_domain: pallas::Base,
    note: &AssetOrchardWalletNote,
    merkle_witness: Option<AssetOrchardMerkleWitness>,
    spend_authority: Option<AssetOrchardSpendAuthorityWitness>,
) -> Result<AssetOrchardSwapNoteWitness, AssetOrchardError> {
    validate_wallet_note_for_swap(note, pool_domain)?;
    let mut witness = AssetOrchardSwapNoteWitness::from_note_with_nk(
        pool_domain,
        note.note.to_note_opening()?,
        AssetOrchardSecretValue::new(note.nk.to_field()?),
    )?;
    // Set in place rather than through the by-value `with_*` builders, which move the witness.
    witness.merkle_witness = merkle_witness;
    witness.spend_authority = spend_authority;
    Ok(witness)
}

/// Decodes the note's spend authorization key. The decoded bytes are wiped; the returned
/// `SigningKey` is an upstream owner without zeroize (see the point 3 notes above), so callers
/// keep it scoped to the builder and never format it.
fn asset_orchard_spend_signing_key(
    note: &AssetOrchardWalletNote,
) -> Result<SigningKey<SpendAuth>, AssetOrchardError> {
    let bytes = fixed_hex_array::<32>(
        "asset_orchard_spend_auth_signing_key",
        note.spend_auth_signing_key.as_str(),
    )?;
    SigningKey::<SpendAuth>::try_from(*bytes).map_err(|_| {
        AssetOrchardError::new(
            "invalid_asset_orchard_spend_auth_signing_key",
            "asset-orchard wallet note spend authorization key is invalid",
        )
    })
}

fn spend_authority_from_wallet_note(
    note: &AssetOrchardWalletNote,
    signing_key: &SigningKey<SpendAuth>,
) -> Result<AssetOrchardSpendAuthorityWitness, AssetOrchardError> {
    let alpha = AssetOrchardSecretValue::new(random_pallas_scalar_nonzero());
    spend_authority_from_wallet_note_with_alpha(note, signing_key, alpha)
}

fn spend_authority_from_wallet_note_with_alpha(
    note: &AssetOrchardWalletNote,
    signing_key: &SigningKey<SpendAuth>,
    alpha: AssetOrchardSecretValue<pallas::Scalar>,
) -> Result<AssetOrchardSpendAuthorityWitness, AssetOrchardError> {
    let verification_key = VerificationKey::from(signing_key);
    let ak = AssetOrchardSecretValue::new(spend_auth_verification_key_affine(&verification_key)?);
    let rivk = AssetOrchardSecretValue::new(scalar_from_hex(
        "asset_orchard_wallet_note_rivk",
        note.rivk.as_str(),
    )?);
    Ok(AssetOrchardSpendAuthorityWitness { ak, alpha, rivk })
}

fn spend_auth_verification_key_affine(
    key: &VerificationKey<SpendAuth>,
) -> Result<pallas::Affine, AssetOrchardError> {
    let bytes = <[u8; 32]>::from(key);
    let point =
        Option::<pallas::Affine>::from(pallas::Affine::from_bytes(&bytes)).ok_or_else(|| {
            AssetOrchardError::new(
                "invalid_asset_orchard_spend_verification_key",
                "asset-orchard spend verification key is not a canonical Pallas point",
            )
        })?;
    if bool::from(point.is_identity()) {
        return Err(AssetOrchardError::new(
            "invalid_asset_orchard_spend_verification_key",
            "asset-orchard spend verification key is identity",
        ));
    }
    Ok(point)
}

fn private_egress_spend_randomizer() -> AssetOrchardSecretValue<pallas::Scalar> {
    AssetOrchardSecretValue::new(random_pallas_scalar_nonzero())
}

fn asset_orchard_merkle_witnesses_from_commitments(
    commitments: &[String],
    input_commitments: [&str; ASSET_ORCHARD_LEG_COUNT],
) -> Result<
    (
        AssetOrchardFieldElement,
        [AssetOrchardMerkleWitness; ASSET_ORCHARD_LEG_COUNT],
    ),
    AssetOrchardError,
> {
    let leaves = commitments
        .iter()
        .map(|commitment| {
            AssetOrchardFieldElement::parse_hex(commitment.clone())
                .and_then(|cmx| merkle_hash_from_cmx(cmx.to_field()?))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let positions = input_commitments.map(|commitment| {
        commitments
            .iter()
            .position(|existing| existing == commitment)
            .ok_or_else(|| {
                AssetOrchardError::new(
                    "asset_orchard_input_note_not_in_pool",
                    format!("asset-orchard input note commitment `{commitment}` not found in pool"),
                )
            })
    });
    let positions = [positions[0].clone()?, positions[1].clone()?];
    if positions[0] == positions[1] {
        return Err(AssetOrchardError::new(
            "duplicate_asset_orchard_input_position",
            "asset-orchard swap inputs resolve to the same Merkle position",
        ));
    }
    let root = merkle_root_from_nodes(leaves.clone())?;
    Ok((
        AssetOrchardFieldElement::from_field(base_from_merkle_hash(&root)?),
        [
            merkle_witness_from_nodes(leaves.clone(), positions[0])?,
            merkle_witness_from_nodes(leaves, positions[1])?,
        ],
    ))
}

fn asset_orchard_merkle_witness_from_commitments(
    commitments: &[String],
    input_commitment: &str,
) -> Result<(AssetOrchardFieldElement, AssetOrchardMerkleWitness), AssetOrchardError> {
    let leaves = commitments
        .iter()
        .map(|commitment| {
            AssetOrchardFieldElement::parse_hex(commitment.clone())
                .and_then(|cmx| merkle_hash_from_cmx(cmx.to_field()?))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let position = commitments
        .iter()
        .position(|existing| existing == input_commitment)
        .ok_or_else(|| {
            AssetOrchardError::new(
                "asset_orchard_input_note_not_in_pool",
                format!(
                    "asset-orchard input note commitment `{input_commitment}` not found in pool"
                ),
            )
        })?;
    let root = merkle_root_from_nodes(leaves.clone())?;
    Ok((
        AssetOrchardFieldElement::from_field(base_from_merkle_hash(&root)?),
        merkle_witness_from_nodes(leaves, position)?,
    ))
}

pub fn asset_orchard_single_commitment_anchor(
    output_commitment: &str,
) -> Result<AssetOrchardFieldElement, AssetOrchardError> {
    let commitments = [output_commitment.to_string()];
    asset_orchard_merkle_witness_from_commitments(&commitments, output_commitment)
        .map(|(anchor, _)| anchor)
}

fn merkle_hash_from_cmx(cmx: pallas::Base) -> Result<MerkleHashOrchard, AssetOrchardError> {
    let bytes = cmx.to_repr();
    let extracted =
        Option::<ExtractedNoteCommitment>::from(ExtractedNoteCommitment::from_bytes(&bytes))
            .ok_or_else(|| {
                AssetOrchardError::new(
            "invalid_asset_orchard_output_commitment",
            "asset-orchard output commitment is not a canonical Orchard extracted note commitment",
        )
            })?;
    Ok(MerkleHashOrchard::from_cmx(&extracted))
}

fn base_from_merkle_hash(hash: &MerkleHashOrchard) -> Result<pallas::Base, AssetOrchardError> {
    Option::<pallas::Base>::from(pallas::Base::from_repr(hash.to_bytes())).ok_or_else(|| {
        AssetOrchardError::new(
            "invalid_asset_orchard_merkle_hash",
            "asset-orchard Merkle hash is not a canonical Pallas base field element",
        )
    })
}

fn merkle_root_from_nodes(
    mut level_nodes: Vec<MerkleHashOrchard>,
) -> Result<MerkleHashOrchard, AssetOrchardError> {
    if level_nodes.is_empty() {
        return Ok(MerkleHashOrchard::empty_root(Level::from(
            ASSET_ORCHARD_MERKLE_DEPTH as u8,
        )));
    }
    for level in 0..ASSET_ORCHARD_MERKLE_DEPTH {
        let level = Level::from(level as u8);
        let empty = MerkleHashOrchard::empty_root(level);
        let mut next_level = Vec::with_capacity(level_nodes.len().div_ceil(2));
        for chunk in level_nodes.chunks(2) {
            let left = &chunk[0];
            let right = chunk.get(1).unwrap_or(&empty);
            next_level.push(MerkleHashOrchard::combine(level, left, right));
        }
        level_nodes = next_level;
    }
    level_nodes.into_iter().next().ok_or_else(|| {
        AssetOrchardError::new(
            "asset_orchard_merkle_root_empty",
            "asset-orchard Merkle root computation produced no root",
        )
    })
}

fn merkle_witness_from_nodes(
    mut level_nodes: Vec<MerkleHashOrchard>,
    position: usize,
) -> Result<AssetOrchardMerkleWitness, AssetOrchardError> {
    let mut current_index = position;
    let mut auth_path = Vec::with_capacity(ASSET_ORCHARD_MERKLE_DEPTH);
    for level in 0..ASSET_ORCHARD_MERKLE_DEPTH {
        let level = Level::from(level as u8);
        let empty = MerkleHashOrchard::empty_root(level);
        let sibling_index = if current_index % 2 == 0 {
            current_index + 1
        } else {
            current_index - 1
        };
        let sibling = level_nodes.get(sibling_index).unwrap_or(&empty);
        auth_path.push(base_from_merkle_hash(sibling)?);

        let mut next_level = Vec::with_capacity(level_nodes.len().div_ceil(2));
        for chunk in level_nodes.chunks(2) {
            let left = &chunk[0];
            let right = chunk.get(1).unwrap_or(&empty);
            next_level.push(MerkleHashOrchard::combine(level, left, right));
        }
        level_nodes = next_level;
        current_index /= 2;
    }
    let position = u32::try_from(position).map_err(|_| {
        AssetOrchardError::new(
            "asset_orchard_merkle_position_overflow",
            "asset-orchard Merkle position does not fit u32",
        )
    })?;
    Ok(AssetOrchardMerkleWitness {
        position,
        auth_path: auth_path.try_into().map_err(|_| {
            AssetOrchardError::new(
                "asset_orchard_merkle_witness_depth_mismatch",
                "asset-orchard Merkle witness auth path depth mismatch",
            )
        })?,
    })
}

fn asset_orchard_public_fields_from_witnesses(
    pool_domain: pallas::Base,
    anchor: pallas::Base,
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    outputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    encrypted_outputs: &[AssetOrchardBoundedBytes; ASSET_ORCHARD_LEG_COUNT],
    pricing_claim: &crate::asset_orchard::AssetOrchardPricingClaim,
) -> Result<AssetOrchardActionPublicFields, AssetOrchardError> {
    Ok(AssetOrchardActionPublicFields {
        pool_domain,
        anchor,
        nullifiers: asset_orchard_input_nullifiers(pool_domain, inputs)?,
        randomized_verification_keys: note_swap_randomized_verification_keys(inputs)?,
        output_commitments: [outputs[0].cmx, outputs[1].cmx],
        encrypted_output_hashes: [
            encrypted_output_hash(0, &encrypted_outputs[0].to_bytes()?)?,
            encrypted_output_hash(1, &encrypted_outputs[1].to_bytes()?)?,
        ],
        pricing: crate::asset_orchard::AssetOrchardPricingPublicFields {
            base_asset_tag: AssetTag {
                lo: pricing_claim.base_asset_tag_lo,
                hi: pricing_claim.base_asset_tag_hi,
            },
            quote_asset_tag: AssetTag {
                lo: pricing_claim.quote_asset_tag_lo,
                hi: pricing_claim.quote_asset_tag_hi,
            },
            ratio_numerator: pricing_claim.ratio_numerator,
            ratio_denominator: pricing_claim.ratio_denominator,
            commitment: pricing_claim.commitment_fields()?,
        },
        fee: 0,
    })
}

fn asset_orchard_input_nullifiers(
    pool_domain: pallas::Base,
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
) -> Result<[pallas::Base; ASSET_ORCHARD_LEG_COUNT], AssetOrchardError> {
    Ok([
        asset_derive_nullifier(
            pool_domain,
            *inputs[0].nk,
            *inputs[0].note.rho,
            *inputs[0].note.psi,
            inputs[0].cmx,
        )?,
        asset_derive_nullifier(
            pool_domain,
            *inputs[1].nk,
            *inputs[1].note.rho,
            *inputs[1].note.psi,
            inputs[1].cmx,
        )?,
    ])
}

fn note_swap_randomized_verification_keys(
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
) -> Result<[RandomizedVerificationKeyFields; ASSET_ORCHARD_LEG_COUNT], AssetOrchardError> {
    Ok([
        RandomizedVerificationKeyFields::from_affine(randomized_verification_key_point(
            &inputs[0],
        )?)?,
        RandomizedVerificationKeyFields::from_affine(randomized_verification_key_point(
            &inputs[1],
        )?)?,
    ])
}

fn randomized_verification_key_point(
    input: &AssetOrchardSwapNoteWitness,
) -> Result<pallas::Affine, AssetOrchardError> {
    let authority = input.spend_authority.as_ref().ok_or_else(|| {
        AssetOrchardError::new(
            "missing_asset_orchard_spend_authority",
            "asset-orchard input witness is missing spend authority",
        )
    })?;
    Ok((pallas::Point::from(*authority.ak) + asset_spend_auth_g() * *authority.alpha).to_affine())
}

#[cfg(test)]
mod secret_lifetime_tests {
    use super::*;
    use crate::asset_orchard::{
        build_asset_orchard_wallet_note, field_enc, scalar_enc, AssetOrchardPricingClaim,
        AssetOrchardSecret,
    };
    use postfiat_crypto_provider::bytes_to_hex;
    use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

    const CHAIN_ID: &str = "postfiat-swap-seed-test";
    const GENESIS_HASH: [u8; 32] = [5u8; 32];
    const PROTOCOL_VERSION: u32 = 1;

    fn input_note(asset_id: &str, value: u64, seed: u8) -> AssetOrchardWalletNote {
        build_asset_orchard_wallet_note(
            CHAIN_ID,
            GENESIS_HASH,
            PROTOCOL_VERSION,
            asset_id,
            value,
            &bytes_to_hex(&[seed; 32]),
        )
        .expect("input note")
    }

    fn pricing_claim() -> AssetOrchardPricingClaim {
        AssetOrchardPricingClaim {
            nav_epoch: 1,
            reserve_packet_hash: "00".repeat(32),
            ratio_numerator: 1,
            ratio_denominator: 1,
            mode: "exact".to_string(),
            band_bps: 0,
            base_asset_tag_lo: 0,
            base_asset_tag_hi: 0,
            quote_asset_tag_lo: 0,
            quote_asset_tag_hi: 0,
        }
    }

    fn swap_with_seeds(
        inputs: [AssetOrchardWalletNote; ASSET_ORCHARD_LEG_COUNT],
        seeds: &[Zeroizing<String>; ASSET_ORCHARD_LEG_COUNT],
    ) -> AssetOrchardError {
        let commitments = inputs
            .iter()
            .map(|note| note.output_commitment.as_hex().to_string())
            .collect::<Vec<_>>();
        build_asset_orchard_swap_action(
            CHAIN_ID,
            GENESIS_HASH,
            PROTOCOL_VERSION,
            inputs,
            [seeds[0].as_str(), seeds[1].as_str()],
            &commitments,
            pricing_claim(),
        )
        .expect_err("swap must fail before proving")
    }

    #[test]
    fn swap_builder_borrows_zeroizing_output_seeds_and_keeps_error_codes() {
        let valid = Zeroizing::new(bytes_to_hex(&[41u8; 32]));
        let bad_hex = Zeroizing::new("zz".repeat(32));
        let short = Zeroizing::new("ab".repeat(31));

        let duplicate = swap_with_seeds(
            [input_note("asset-a", 10, 31), input_note("asset-a", 10, 31)],
            &[valid.clone(), valid.clone()],
        );
        assert_eq!(duplicate.code(), "duplicate_asset_orchard_input_note");

        for (seeds, code) in [
            ([bad_hex.clone(), valid.clone()], "invalid_hex"),
            ([valid.clone(), bad_hex.clone()], "invalid_hex"),
            ([short.clone(), valid.clone()], "undersized_hex"),
            ([valid.clone(), short.clone()], "undersized_hex"),
        ] {
            let bad_seed = if seeds[0] == valid {
                &seeds[1]
            } else {
                &seeds[0]
            };
            let direct = build_asset_orchard_wallet_note(
                CHAIN_ID,
                GENESIS_HASH,
                PROTOCOL_VERSION,
                "asset-a",
                10,
                bad_seed,
            )
            .expect_err("direct builder rejects seed");
            let error = swap_with_seeds(
                [input_note("asset-a", 10, 31), input_note("asset-b", 20, 32)],
                &seeds,
            );
            assert_eq!(error.code(), code);
            assert_eq!(error.to_string(), direct.to_string());
        }
    }

    fn pool() -> pallas::Base {
        AssetOrchardSwapAction::expected_pool_domain(CHAIN_ID, GENESIS_HASH, PROTOCOL_VERSION)
            .expect("pool domain")
    }

    fn input_witness(
        note: &AssetOrchardWalletNote,
    ) -> Result<AssetOrchardSwapNoteWitness, AssetOrchardError> {
        let signing_key = asset_orchard_spend_signing_key(note)?;
        let authority = spend_authority_from_wallet_note(note, &signing_key)?;
        wallet_note_to_swap_witness(pool(), note, None, Some(authority))
    }

    #[test]
    fn secret_value_wipes_curve_values_per_owner_and_redacts_debug() {
        let mut scalar = AssetOrchardSecretValue::new(pallas::Scalar::from(42u64));
        let mut base = AssetOrchardSecretValue::new(pallas::Base::from(7u64));
        let mut point = AssetOrchardSecretValue::new(pallas::Affine::generator());
        let kept = scalar.clone();
        for render in [
            format!("{scalar:?}"),
            format!("{base:#?}"),
            format!("{point:?}"),
        ] {
            assert_eq!(render, "AssetOrchardSecretValue([redacted])");
        }
        scalar.zeroize();
        base.zeroize();
        point.zeroize();
        assert_eq!(*scalar, pallas::Scalar::ZERO);
        assert_eq!(*base, pallas::Base::ZERO);
        assert!(bool::from(point.is_identity()));
        // A clone is its own owner: wiping the original leaves it intact until its own drop.
        assert_eq!(*kept, pallas::Scalar::from(42u64));
    }

    #[test]
    fn swap_witness_holds_unchanged_values_in_self_wiping_owners() {
        let note = input_note("asset-a", 10, 31);
        let opening = note.note.to_note_opening().expect("opening");
        let witness = input_witness(&note).expect("witness");
        assert_eq!(*witness.nk, note.nk.to_field().expect("nk"));
        assert_eq!(witness.cmx, note.output_commitment.to_field().expect("cmx"));
        assert_eq!(*witness.note.rcm, *opening.rcm);
        assert_eq!(*witness.note.rho, *opening.rho);
        assert_eq!(*witness.note.psi, *opening.psi);
        assert_eq!(*witness.note.g_d, *opening.g_d);
        assert_eq!(*witness.note.pk_d, *opening.pk_d);
        assert_eq!(witness.note.value, 10);
        assert!(witness.merkle_witness.is_none());
        let authority = witness.spend_authority.as_ref().expect("authority");
        let signing_key = asset_orchard_spend_signing_key(&note).expect("signing key");
        assert_eq!(
            *authority.ak,
            spend_auth_verification_key_affine(&VerificationKey::from(&signing_key)).expect("ak")
        );
        assert_eq!(
            *authority.rivk,
            scalar_from_hex("rivk", note.rivk.as_str()).expect("rivk")
        );
        assert!(!bool::from(authority.alpha.is_zero()));

        let mut wiped = witness.clone();
        wiped.nk.zeroize();
        wiped.note.zeroize();
        let wiped_authority = wiped.spend_authority.as_mut().expect("authority");
        wiped_authority.ak.zeroize();
        wiped_authority.alpha.zeroize();
        wiped_authority.rivk.zeroize();
        assert_eq!(*wiped.nk, pallas::Base::ZERO);
        assert_eq!(*wiped_authority.alpha, pallas::Scalar::ZERO);
        assert_eq!(*wiped_authority.rivk, pallas::Scalar::ZERO);
        assert!(bool::from(wiped_authority.ak.is_identity()));
        // The original is untouched by wiping its clone.
        assert_eq!(*witness.nk, note.nk.to_field().expect("nk"));
        assert!(!bool::from(authority.rivk.is_zero()));
    }

    thread_local! {
        static PROBE_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A `Copy` payload whose `Default` counts calls. The `DefaultIsZeroes` wipe writes
    /// `T::default()`, so each wipe of an owner holding it is counted without reading the
    /// dropped value. The counter is per thread, so parallel tests do not disturb it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct WipeProbe(u64);

    impl crate::asset_orchard::secret_value_payload::Sealed for WipeProbe {}
    impl crate::asset_orchard::AssetOrchardSecretValuePayload for WipeProbe {}

    impl Default for WipeProbe {
        fn default() -> Self {
            PROBE_WIPES.with(|wipes| wipes.set(wipes.get() + 1));
            Self(0)
        }
    }

    fn probe_wipes() -> usize {
        PROBE_WIPES.with(std::cell::Cell::get)
    }

    /// `T: Drop` holds only for a type with its own `Drop` impl (field drop glue does not count),
    /// so this stops compiling if either wipe-on-drop impl is removed.
    #[allow(drop_bounds)]
    fn assert_own_wiping_drop<T: Drop + Zeroize + ZeroizeOnDrop>() {}

    #[test]
    fn secret_value_and_note_opening_have_their_own_wiping_drop() {
        assert_own_wiping_drop::<AssetNoteOpening>();
        assert_own_wiping_drop::<AssetOrchardSecretValue<pallas::Scalar>>();
        // The payloads are `Copy`, so only the owner's own `Drop` impl gives drop glue.
        assert!(std::mem::needs_drop::<
            AssetOrchardSecretValue<pallas::Scalar>,
        >());
        assert!(std::mem::needs_drop::<AssetOrchardSecretValue<pallas::Base>>());
        assert!(std::mem::needs_drop::<
            AssetOrchardSecretValue<pallas::Affine>,
        >());
    }

    #[test]
    fn secret_value_wipes_each_owner_on_drop_and_error_exit() {
        let start = probe_wipes();
        let owner = AssetOrchardSecretValue::new(WipeProbe(7));
        let clone = owner.clone();
        assert_eq!(probe_wipes(), start);
        drop(owner);
        assert_eq!(probe_wipes(), start + 1);
        assert_eq!(*clone, WipeProbe(7));

        fn fails_after_taking(
            owner: AssetOrchardSecretValue<WipeProbe>,
        ) -> Result<WipeProbe, AssetOrchardError> {
            let held = owner;
            Err(AssetOrchardError::new("probe", "early exit"))?;
            Ok(*held)
        }
        assert!(fails_after_taking(clone).is_err());
        assert_eq!(probe_wipes(), start + 2);
    }

    #[test]
    fn note_opening_zeroize_clears_every_field_and_spares_clones() {
        let note = input_note("asset-a", 10, 31);
        let mut opening = note.note.to_note_opening().expect("opening");
        let kept = opening.clone();
        opening.zeroize();
        assert_eq!(
            opening.diversifier,
            [0u8; crate::asset_orchard::ASSET_ORCHARD_DIVERSIFIER_BYTES]
        );
        assert_eq!(
            (opening.asset_tag.lo, opening.asset_tag.hi, opening.value),
            (0, 0, 0)
        );
        assert_eq!(*opening.rho, pallas::Base::ZERO);
        assert_eq!(*opening.psi, pallas::Base::ZERO);
        assert_eq!(*opening.rcm, pallas::Scalar::ZERO);
        assert!(bool::from(opening.g_d.is_identity()));
        assert!(bool::from(opening.pk_d.is_identity()));
        assert_eq!(kept.value, 10);
        kept.validate().expect("clone still valid");
    }

    #[test]
    fn swap_witness_and_spend_authority_debug_redact_secrets() {
        let note = input_note("asset-secret-debug", 4_242_424_242, 33);
        let witness = input_witness(&note).expect("witness");
        let authority = witness.spend_authority.as_ref().expect("authority");
        let opening = &witness.note;
        let forbidden = [
            format!("{:?}", *witness.nk),
            format!("{:?}", *opening.rho),
            format!("{:?}", *opening.psi),
            format!("{:?}", *opening.rcm),
            format!("{:?}", *opening.g_d),
            format!("{:?}", *opening.pk_d),
            format!("{:?}", *authority.ak),
            format!("{:?}", *authority.alpha),
            format!("{:?}", *authority.rivk),
            bytes_to_hex(&field_enc(*witness.nk)),
            bytes_to_hex(&scalar_enc(*authority.alpha)),
            bytes_to_hex(&scalar_enc(*authority.rivk)),
            note.rivk.as_str().to_string(),
            note.nk.as_hex().to_string(),
            "4242424242".to_string(),
        ];
        let renders = [
            format!("{witness:?}"),
            format!("{witness:#?}"),
            format!("{authority:?}"),
            format!("{opening:?}"),
        ];
        for render in &renders {
            for value in &forbidden {
                assert!(
                    !render.contains(value.as_str()),
                    "Debug leaked {value}: {render}"
                );
            }
            assert!(render.contains("redacted"));
        }
        // The public commitment is still printed.
        assert!(renders[0].contains(&format!("{:?}", witness.cmx)));
    }

    #[test]
    fn spend_key_and_rivk_parse_errors_keep_codes_on_every_exit() {
        let note = input_note("asset-a", 10, 31);
        let signing_key = asset_orchard_spend_signing_key(&note).expect("signing key");
        for (rivk, code) in [
            ("zz".repeat(32), "invalid_asset_orchard_hex"),
            ("ab".repeat(31), "invalid_asset_orchard_hex_len"),
            ("ff".repeat(32), "invalid_asset_orchard_scalar"),
        ] {
            let mut bad = note.clone();
            bad.rivk = AssetOrchardSecret::new(rivk);
            let error = spend_authority_from_wallet_note(&bad, &signing_key).expect_err("rivk");
            assert_eq!(error.code(), code);
            assert_eq!(input_witness(&bad).expect_err("witness").code(), code);
        }
        for (key, code) in [
            ("zz".repeat(32), "invalid_asset_orchard_hex"),
            ("ab".repeat(33), "invalid_asset_orchard_hex_len"),
            (
                "ff".repeat(32),
                "invalid_asset_orchard_spend_auth_signing_key",
            ),
        ] {
            let mut bad = note.clone();
            bad.spend_auth_signing_key = AssetOrchardSecret::new(key);
            let error = asset_orchard_spend_signing_key(&bad).expect_err("signing key");
            assert_eq!(error.code(), code);
        }
    }
}
