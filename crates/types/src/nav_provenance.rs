//! Genesis-governed source authentication, outside the fixed SP1 public ABI.
use crate::{validate_fixed_lower_hex, Genesis, NAV_RESERVE_MAX_SOURCES_V1};
use postfiat_crypto_provider::{
    hash_bytes, hash_hex, ML_DSA_65_PUBLIC_KEY_BYTES, ML_DSA_65_SIGNATURE_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_SIGNERS: usize = 16;
pub const NAV_SOURCE_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/nav-source/v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavReserveRouteV1 {
    pub asset_id: String,
    pub proof_profile: String,
    pub max_age_blocks: u64,
    pub sources: Vec<NavSourcePolicyV1>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavSourcePolicyV1 {
    /// Stable custodian account digest, independent of issuer, key and epoch.
    pub account_commitment: String,
    pub tls_server_name: String,
    pub query_template_hash: String,
    pub custodian_keys: Vec<String>,
    pub tls_attestor_keys: Vec<String>,
    pub tls_threshold: u8,
}

fn digest(field: &str, value: &str) -> Result<(), String> {
    validate_fixed_lower_hex(field, value, 48)?;
    if value.bytes().all(|b| b == b'0') {
        return Err(format!("{field} cannot be zero"));
    }
    Ok(())
}

fn valid_server(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl Genesis {
    pub fn nav_reserve_route(&self, asset: &str) -> Option<&NavReserveRouteV1> {
        self.nav_reserve_routes
            .iter()
            .find(|route| route.asset_id == asset)
    }

    /// Reserve each account once across the entire chain, before any issuer
    /// can submit. A challenge, expired price or key change cannot free it.
    pub(crate) fn validate_nav_reserve_routes(&self) -> Result<(), String> {
        let mut assets = BTreeSet::new();
        let mut accounts = BTreeSet::new();
        for route in &self.nav_reserve_routes {
            digest("asset_id", &route.asset_id)?;
            digest("proof_profile", &route.proof_profile)?;
            if !assets.insert(&route.asset_id)
                || route.max_age_blocks == 0
                || !(1..=NAV_RESERVE_MAX_SOURCES_V1 as usize).contains(&route.sources.len())
            {
                return Err("invalid or duplicate NAV reserve route".into());
            }
            for source in &route.sources {
                digest("account_commitment", &source.account_commitment)?;
                if !accounts.insert(&source.account_commitment) {
                    return Err("nav_reserve_double_pledge".into());
                }
                digest("query_template_hash", &source.query_template_hash)?;
                let n = source.tls_attestor_keys.len();
                if !valid_server(&source.tls_server_name)
                    || source.custodian_keys.len() > MAX_SIGNERS
                    || n > MAX_SIGNERS
                    || (n == 0 && (source.tls_threshold != 0 || source.custodian_keys.is_empty()))
                    || (n > 0 && !(2..=n).contains(&usize::from(source.tls_threshold)))
                {
                    return Err("invalid NAV source or threshold".into());
                }
                let mut keys = BTreeSet::new();
                for key in source
                    .custodian_keys
                    .iter()
                    .chain(&source.tls_attestor_keys)
                {
                    let size = if key.len() == 64 {
                        32
                    } else {
                        ML_DSA_65_PUBLIC_KEY_BYTES
                    };
                    validate_fixed_lower_hex("NAV signing key", key, size)?;
                    if !keys.insert(key) || key.bytes().all(|b| b == b'0') {
                        return Err("duplicate or zero NAV signing key".into());
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavSourceSignatureV1 {
    pub key_index: u8,
    /// Present only for a verifier attesting its three-party TLS session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_hash: Option<String>,
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavSourceEvidenceV1 {
    pub tls_server_name: String,
    pub query_template_hash: String,
    pub response_context: String,
    pub timestamp: u64,
    pub reserve_value: u64,
    pub signatures: Vec<NavSourceSignatureV1>,
}

impl NavSourceEvidenceV1 {
    pub fn validate(&self) -> Result<(), String> {
        digest("query_template_hash", &self.query_template_hash)?;
        if !valid_server(&self.tls_server_name)
            || self.response_context.len() > 512
            || !(1..=MAX_SIGNERS).contains(&self.signatures.len())
        {
            return Err("invalid NAV source evidence bounds".into());
        }
        for sig in &self.signatures {
            if let Some(hash) = &sig.transcript_hash {
                digest("transcript_hash", hash)?;
            }
            let size = if sig.signature.len() == 128 {
                64
            } else {
                ML_DSA_65_SIGNATURE_BYTES
            };
            validate_fixed_lower_hex("NAV source signature", &sig.signature, size)?;
        }
        Ok(())
    }

    /// The only two strings interpolated here are validated fixed-width hex.
    /// Equality to this complete document fixes both the grammar and the paths.
    pub fn canonical_response(&self, account: &str, unit: &str) -> String {
        format!(
            r#"{{"account_commitment":"{account}","reserve_value":{},"timestamp":{},"valuation_unit_id":"{unit}"}}"#,
            self.reserve_value, self.timestamp
        )
    }

    /// Sign the exact proof statement, including chain, profile, observation
    /// root and liabilities. A TLS verifier also commits its own transcript.
    pub fn signing_digest(
        &self,
        issuer: &str,
        public_values: &[u8],
        transcript: Option<&str>,
    ) -> Vec<u8> {
        let statement = (
            issuer,
            hash_hex("postfiat.nav_reserve_public_values_hash.v1", public_values),
            &self.tls_server_name,
            &self.query_template_hash,
            hash_hex(
                "postfiat.nav_response_context.v1",
                self.response_context.as_bytes(),
            ),
            self.timestamp,
            self.reserve_value,
            transcript,
        );
        hash_bytes(
            "postfiat.nav_source_statement.v1",
            &serde_json::to_vec(&statement).expect("fixed fields"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NavReserveSubmitOperation;

    #[test]
    fn legacy_nav_json_and_signing_bytes_are_unchanged() {
        let genesis = Genesis::new("legacy");
        let json = genesis.to_json().unwrap();
        assert!(!json.contains("nav_reserve_routes"));
        assert_eq!(Genesis::from_json(&json).unwrap(), genesis);
        let old = serde_json::json!({
            "issuer":"issuer","submitter":"issuer","asset_id":"01".repeat(48),
            "epoch":1,"nav_per_unit":1,"circulating_supply":2,"verified_net_assets":2,
            "proof_profile":"profile","source_root":"02".repeat(48),
            "attestor_root":"03".repeat(48),"reserve_packet_hash":"04".repeat(48),
            "reserve_accounts":[],"sp1_proof_bytes":[171],"sp1_public_values":[205]
        });
        let mut op: NavReserveSubmitOperation = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&op).unwrap(), old);
        let legacy = format!(
            "issuer=issuer\nsubmitter=issuer\nasset_id={}\nepoch=1\nnav_per_unit=1\ncirculating_supply=2\nverified_net_assets=2\nproof_profile=profile\nsource_root={}\nattestor_root={}\nreserve_packet_hash={}\nreserve_accounts=\nsp1_proof_bytes=ab\nsp1_public_values=cd\n",
            op.asset_id, op.source_root, op.attestor_root, op.reserve_packet_hash
        );
        assert_eq!(op.signing_bytes(), legacy.as_bytes());
        op.source_provenance.push(NavSourceEvidenceV1 {
            tls_server_name: "custodian.example".into(),
            query_template_hash: "01".repeat(48),
            response_context: "{}".into(),
            timestamp: 1,
            reserve_value: 2,
            signatures: vec![NavSourceSignatureV1 {
                key_index: 0,
                transcript_hash: None,
                signature: "02".repeat(64),
            }],
        });
        let signed = op.signing_bytes();
        assert_ne!(signed, legacy.as_bytes());
        op.source_provenance[0].signatures[0].signature = "03".repeat(64);
        assert_ne!(signed, op.signing_bytes());
    }
}
