//! Typed commitments for an attested YOLO brokerage reserve observation.
//!
//! Brokerage API facts remain `attested`. This module commits the private
//! position/account artifacts without interpreting them as cryptographic
//! custody proofs or exposing licensed market data.

use serde::{Deserialize, Serialize};

use super::{append_bytes, opaque_commitment, validate_hex, validate_identifier};

pub const YOLO_BROKER_ADAPTER_KIND_V1: &str = "yolo-broker-attested-v1";
pub const YOLO_BROKER_DISCLOSURE_SCHEMA_V1: &str = "postfiat.yolo.broker_reserve_disclosure.v1";
const YOLO_QUANTITY_COMMITMENT_LABEL_V1: &str = "yolo-broker-quantity-v1";
const YOLO_VALUATION_COMMITMENT_LABEL_V1: &str = "yolo-broker-valuation-v1";
const YOLO_DISCLOSURE_COMMITMENT_LABEL_V1: &str = "yolo-broker-disclosure-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YoloBrokerReserveDisclosureV1 {
    pub schema: String,
    pub broker_source_id: String,
    pub account_application_identity_sha256: String,
    pub observed_at_unix_millis: u64,
    pub collection_epoch_sha256: String,
    pub basket_decision_sha256: String,
    pub execution_receipts_root_sha256: String,
    pub broker_response_root_sha256: String,
    pub positions_root_sha256: String,
    pub cash_root_sha256: String,
    pub liabilities_root_sha256: String,
    pub open_orders_root_sha256: String,
    pub fills_root_sha256: String,
    pub pending_events_root_sha256: String,
    pub valuation_inputs_root_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoloBrokerEvidenceCommitmentsV1 {
    pub quantity_evidence_commitment: String,
    pub valuation_evidence_commitment: String,
    pub disclosure_commitment: String,
}

impl YoloBrokerReserveDisclosureV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != YOLO_BROKER_DISCLOSURE_SCHEMA_V1 {
            return Err("YOLO broker disclosure schema mismatch".to_string());
        }
        validate_identifier("broker_source_id", &self.broker_source_id)?;
        if self.observed_at_unix_millis == 0 {
            return Err("YOLO broker observed_at_unix_millis must be nonzero".to_string());
        }
        for (field, value) in [
            (
                "account_application_identity_sha256",
                &self.account_application_identity_sha256,
            ),
            ("collection_epoch_sha256", &self.collection_epoch_sha256),
            ("basket_decision_sha256", &self.basket_decision_sha256),
            (
                "execution_receipts_root_sha256",
                &self.execution_receipts_root_sha256,
            ),
            (
                "broker_response_root_sha256",
                &self.broker_response_root_sha256,
            ),
            ("positions_root_sha256", &self.positions_root_sha256),
            ("cash_root_sha256", &self.cash_root_sha256),
            ("liabilities_root_sha256", &self.liabilities_root_sha256),
            ("open_orders_root_sha256", &self.open_orders_root_sha256),
            ("fills_root_sha256", &self.fills_root_sha256),
            (
                "pending_events_root_sha256",
                &self.pending_events_root_sha256,
            ),
            (
                "valuation_inputs_root_sha256",
                &self.valuation_inputs_root_sha256,
            ),
        ] {
            validate_hex(field, value, 32)?;
        }
        Ok(())
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut out = Vec::new();
        append_bytes(&mut out, self.schema.as_bytes())?;
        append_bytes(&mut out, self.broker_source_id.as_bytes())?;
        append_bytes(
            &mut out,
            self.account_application_identity_sha256.as_bytes(),
        )?;
        out.extend_from_slice(&self.observed_at_unix_millis.to_be_bytes());
        for value in [
            &self.collection_epoch_sha256,
            &self.basket_decision_sha256,
            &self.execution_receipts_root_sha256,
            &self.broker_response_root_sha256,
            &self.positions_root_sha256,
            &self.cash_root_sha256,
            &self.liabilities_root_sha256,
            &self.open_orders_root_sha256,
            &self.fills_root_sha256,
            &self.pending_events_root_sha256,
            &self.valuation_inputs_root_sha256,
        ] {
            append_bytes(&mut out, value.as_bytes())?;
        }
        Ok(out)
    }

    pub fn evidence_commitments(
        &self,
        gross_assets: u64,
        total_liabilities: u64,
        valuation_scale: u64,
    ) -> Result<YoloBrokerEvidenceCommitmentsV1, String> {
        if total_liabilities > gross_assets {
            return Err("YOLO broker liabilities exceed gross assets".to_string());
        }
        if valuation_scale == 0 {
            return Err("YOLO broker valuation scale must be nonzero".to_string());
        }
        let canonical = self.canonical_bytes()?;

        let mut quantity = Vec::new();
        append_bytes(
            &mut quantity,
            self.account_application_identity_sha256.as_bytes(),
        )?;
        quantity.extend_from_slice(&self.observed_at_unix_millis.to_be_bytes());
        for value in [
            &self.broker_response_root_sha256,
            &self.positions_root_sha256,
            &self.cash_root_sha256,
            &self.liabilities_root_sha256,
            &self.open_orders_root_sha256,
            &self.fills_root_sha256,
            &self.pending_events_root_sha256,
        ] {
            append_bytes(&mut quantity, value.as_bytes())?;
        }
        let quantity_evidence_commitment =
            opaque_commitment(YOLO_QUANTITY_COMMITMENT_LABEL_V1, &quantity)?;

        let mut valuation = Vec::new();
        append_bytes(&mut valuation, quantity_evidence_commitment.as_bytes())?;
        append_bytes(&mut valuation, self.valuation_inputs_root_sha256.as_bytes())?;
        valuation.extend_from_slice(&gross_assets.to_be_bytes());
        valuation.extend_from_slice(&total_liabilities.to_be_bytes());
        valuation.extend_from_slice(&valuation_scale.to_be_bytes());
        let valuation_evidence_commitment =
            opaque_commitment(YOLO_VALUATION_COMMITMENT_LABEL_V1, &valuation)?;

        let mut disclosure = canonical;
        append_bytes(&mut disclosure, quantity_evidence_commitment.as_bytes())?;
        append_bytes(&mut disclosure, valuation_evidence_commitment.as_bytes())?;
        disclosure.extend_from_slice(&gross_assets.to_be_bytes());
        disclosure.extend_from_slice(&total_liabilities.to_be_bytes());
        disclosure.extend_from_slice(&valuation_scale.to_be_bytes());
        let disclosure_commitment =
            opaque_commitment(YOLO_DISCLOSURE_COMMITMENT_LABEL_V1, &disclosure)?;

        Ok(YoloBrokerEvidenceCommitmentsV1 {
            quantity_evidence_commitment,
            valuation_evidence_commitment,
            disclosure_commitment,
        })
    }
}
