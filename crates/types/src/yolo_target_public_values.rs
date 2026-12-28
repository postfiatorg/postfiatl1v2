pub const YOLO_TARGET_PUBLIC_VALUES_SCHEMA_V1: &str = "postfiat.yolo.target_public_values.v1";
pub const YOLO_TARGET_PUBLIC_VALUES_MAGIC_V1: &[u8; 8] = b"PFTYTGT1";
pub const YOLO_TARGET_PUBLIC_VALUES_VERSION_V1: u32 = 1;
pub const YOLO_TARGET_PUBLIC_VALUES_V1_BYTES: usize = 408;
pub const YOLO_TARGET_MAX_SNAPSHOTS_V1: u32 = 64;
pub const YOLO_TARGET_MAX_SELECTED_CONTRACTS_V1: u32 = 64;

/// Methodology result encoded in the target proof's consensus public values.
///
/// Codes are append-only. A different meaning requires a new ABI version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum YoloTargetStatusV1 {
    TargetComputed,
    NoReconstitution,
    NoEligibleSuccessor,
    HaltedInstrument,
    UnresolvedCapitalPolicy,
}

impl YoloTargetStatusV1 {
    pub fn code(self) -> u32 {
        match self {
            Self::TargetComputed => 1,
            Self::NoReconstitution => 2,
            Self::NoEligibleSuccessor => 3,
            Self::HaltedInstrument => 4,
            Self::UnresolvedCapitalPolicy => 5,
        }
    }

    pub fn from_code(code: u32) -> Result<Self, String> {
        match code {
            1 => Ok(Self::TargetComputed),
            2 => Ok(Self::NoReconstitution),
            3 => Ok(Self::NoEligibleSuccessor),
            4 => Ok(Self::HaltedInstrument),
            5 => Ok(Self::UnresolvedCapitalPolicy),
            _ => Err("unknown YOLO target status code".to_string()),
        }
    }
}

/// Fixed-width, disclosure-safe output of the YOLO target SP1 program.
///
/// This payload commits to a calculated target and its provenance. It has no
/// transaction semantics and cannot authorize broker orders, reserve claims,
/// issuance, redemption, or capital movement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YoloTargetPublicValuesV1 {
    pub schema: String,
    pub program_sha256: String,
    pub methodology_sha256: String,
    pub parameter_manifest_sha256: String,
    pub collection_manifest_sha256: String,
    pub series_id_sha256: String,
    pub underlier_id_sha256: String,
    pub epoch_sha256: String,
    pub collection_sha256: String,
    pub aggregate_attestation_sha256: String,
    pub prior_state_sha256: String,
    pub selected_expiration_sha256: String,
    pub target_sha256: String,
    pub status: YoloTargetStatusV1,
    pub snapshot_count: u32,
    pub selected_contract_count: u32,
}

impl YoloTargetPublicValuesV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != YOLO_TARGET_PUBLIC_VALUES_SCHEMA_V1 {
            return Err("YOLO target public-values schema mismatch".to_string());
        }
        for (field, value) in [
            ("program_sha256", &self.program_sha256),
            ("methodology_sha256", &self.methodology_sha256),
            ("parameter_manifest_sha256", &self.parameter_manifest_sha256),
            (
                "collection_manifest_sha256",
                &self.collection_manifest_sha256,
            ),
            ("series_id_sha256", &self.series_id_sha256),
            ("underlier_id_sha256", &self.underlier_id_sha256),
            ("epoch_sha256", &self.epoch_sha256),
            ("collection_sha256", &self.collection_sha256),
            (
                "aggregate_attestation_sha256",
                &self.aggregate_attestation_sha256,
            ),
            ("prior_state_sha256", &self.prior_state_sha256),
            (
                "selected_expiration_sha256",
                &self.selected_expiration_sha256,
            ),
            ("target_sha256", &self.target_sha256),
        ] {
            yolo_validate_lower_hex(field, value, 32)?;
        }
        if self.snapshot_count == 0 || self.snapshot_count > YOLO_TARGET_MAX_SNAPSHOTS_V1 {
            return Err(format!(
                "snapshot_count must be in 1..={YOLO_TARGET_MAX_SNAPSHOTS_V1}"
            ));
        }
        if self.selected_contract_count > YOLO_TARGET_MAX_SELECTED_CONTRACTS_V1 {
            return Err(format!(
                "selected_contract_count must be in 0..={YOLO_TARGET_MAX_SELECTED_CONTRACTS_V1}"
            ));
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut output = Vec::with_capacity(YOLO_TARGET_PUBLIC_VALUES_V1_BYTES);
        output.extend_from_slice(YOLO_TARGET_PUBLIC_VALUES_MAGIC_V1);
        output.extend_from_slice(&YOLO_TARGET_PUBLIC_VALUES_VERSION_V1.to_be_bytes());
        for value in [
            &self.program_sha256,
            &self.methodology_sha256,
            &self.parameter_manifest_sha256,
            &self.collection_manifest_sha256,
            &self.series_id_sha256,
            &self.underlier_id_sha256,
            &self.epoch_sha256,
            &self.collection_sha256,
            &self.aggregate_attestation_sha256,
            &self.prior_state_sha256,
            &self.selected_expiration_sha256,
            &self.target_sha256,
        ] {
            yolo_append_hex(&mut output, value)?;
        }
        output.extend_from_slice(&self.status.code().to_be_bytes());
        output.extend_from_slice(&self.snapshot_count.to_be_bytes());
        output.extend_from_slice(&self.selected_contract_count.to_be_bytes());
        if output.len() != YOLO_TARGET_PUBLIC_VALUES_V1_BYTES {
            return Err("YOLO target public-values length invariant failed".to_string());
        }
        Ok(output)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != YOLO_TARGET_PUBLIC_VALUES_V1_BYTES {
            return Err(format!(
                "YOLO target public values must be exactly {YOLO_TARGET_PUBLIC_VALUES_V1_BYTES} bytes"
            ));
        }
        let mut offset = 0usize;
        let magic = yolo_take(bytes, &mut offset, 8)?;
        if magic != YOLO_TARGET_PUBLIC_VALUES_MAGIC_V1 {
            return Err("YOLO target public-values magic mismatch".to_string());
        }
        let version = u32::from_be_bytes(
            yolo_take(bytes, &mut offset, 4)?
                .try_into()
                .map_err(|_| "YOLO target version is truncated".to_string())?,
        );
        if version != YOLO_TARGET_PUBLIC_VALUES_VERSION_V1 {
            return Err("YOLO target public-values version mismatch".to_string());
        }
        let mut next_hex = || -> Result<String, String> {
            Ok(yolo_encode_hex(yolo_take(bytes, &mut offset, 32)?))
        };
        let value = Self {
            schema: YOLO_TARGET_PUBLIC_VALUES_SCHEMA_V1.to_string(),
            program_sha256: next_hex()?,
            methodology_sha256: next_hex()?,
            parameter_manifest_sha256: next_hex()?,
            collection_manifest_sha256: next_hex()?,
            series_id_sha256: next_hex()?,
            underlier_id_sha256: next_hex()?,
            epoch_sha256: next_hex()?,
            collection_sha256: next_hex()?,
            aggregate_attestation_sha256: next_hex()?,
            prior_state_sha256: next_hex()?,
            selected_expiration_sha256: next_hex()?,
            target_sha256: next_hex()?,
            status: YoloTargetStatusV1::from_code(u32::from_be_bytes(
                yolo_take(bytes, &mut offset, 4)?
                    .try_into()
                    .map_err(|_| "YOLO target status is truncated".to_string())?,
            ))?,
            snapshot_count: u32::from_be_bytes(
                yolo_take(bytes, &mut offset, 4)?
                    .try_into()
                    .map_err(|_| "YOLO target snapshot count is truncated".to_string())?,
            ),
            selected_contract_count: u32::from_be_bytes(
                yolo_take(bytes, &mut offset, 4)?
                    .try_into()
                    .map_err(|_| "YOLO target selected count is truncated".to_string())?,
            ),
        };
        if offset != bytes.len() {
            return Err("YOLO target public values have trailing bytes".to_string());
        }
        value.validate()?;
        Ok(value)
    }
}
