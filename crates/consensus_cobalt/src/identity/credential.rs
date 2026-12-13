use super::{timestamp, token, verify, DidRegistry, Error};
use postfiat_crypto_provider::hash_hex;
use serde::{Deserialize, Serialize};

// Serde can also deserialize a struct from a positional array. Require the
// named JSON object form at every level and reject duplicate keys before a
// generic JSON map could silently discard them.
fn decode<T: serde::de::DeserializeOwned + Serialize>(bytes: &[u8]) -> Result<T, Error> {
    let typed: T = serde_json::from_slice(bytes).map_err(|_| Error::InvalidDocument)?;
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| Error::InvalidDocument)?;
    if serde_json::to_value(&typed).map_err(|_| Error::InvalidDocument)? != raw {
        return Err(Error::InvalidDocument);
    }
    Ok(typed)
}

pub const VC_CONTEXT: &[u8] = b"postfiat/identity/credential/v1";
pub const VP_CONTEXT: &[u8] = b"postfiat/identity/presentation/v1";
pub const VC_V2: &str = "https://www.w3.org/ns/credentials/v2";
pub const PROOF_TYPE: &str = "urn:postfiat:ml-dsa-65-proof:v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Proof {
    #[serde(rename = "type")]
    pub kind: String,
    pub verification_method: String,
    pub proof_purpose: String,
    pub proof_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StatusEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status_purpose: String,
    pub status_list_index: String,
    pub status_list_credential: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub id: String,
}

/// Each credential attests one positive topic, encoded by its second type.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Credential {
    #[serde(rename = "@context")]
    pub context: [String; 1],
    pub id: String,
    #[serde(rename = "type")]
    pub types: [String; 2],
    pub issuer: String,
    pub credential_subject: Subject,
    pub valid_from: String,
    pub valid_until: String,
    pub credential_status: StatusEntry,
    pub proof: Proof,
}

impl Credential {
    pub fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        decode(bytes)
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.proof.proof_value.clear();
        serde_json::to_vec(&unsigned).unwrap()
    }

    pub(crate) fn verify_issuer<'a>(
        &'a self,
        dids: &DidRegistry,
        holder: &str,
        now: i64,
    ) -> Result<&'a str, Error> {
        let issuer = dids.resolve(&self.issuer)?;
        let topic = self.types[1]
            .strip_prefix("urn:postfiat:claim:")
            .filter(|s| token(s))
            .ok_or(Error::InvalidDocument)?;
        if self.context[0] != VC_V2
            || self.types[0] != "VerifiableCredential"
            || !self
                .id
                .strip_prefix(&format!("{}#vc-", self.issuer))
                .is_some_and(token)
            || self.credential_subject.id != holder
            || self.issuer == holder
        {
            return Err(Error::InvalidDocument);
        }
        if now < timestamp(&self.valid_from)?
            || now >= timestamp(&self.valid_until)?
            || now < timestamp(&issuer.updated)?
        {
            return Err(Error::OutsideValidity);
        }
        if self.proof.kind != PROOF_TYPE
            || self.proof.proof_purpose != "assertionMethod"
            || self.proof.verification_method != issuer.method("assertionMethod")
        {
            return Err(Error::InvalidProof);
        }
        verify(
            &issuer.keys.assertion_method,
            &self.signing_bytes(),
            VC_CONTEXT,
            &self.proof.proof_value,
        )?;
        Ok(topic)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PresentationProof {
    #[serde(rename = "type")]
    pub kind: String,
    pub verification_method: String,
    pub proof_purpose: String,
    pub domain: String,
    pub challenge: String,
    pub proof_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Presentation {
    #[serde(rename = "@context")]
    pub context: [String; 1],
    pub id: String,
    #[serde(rename = "type")]
    pub types: [String; 1],
    pub holder: String,
    pub verifiable_credential: Vec<Credential>,
    pub proof: PresentationProof,
}

impl Presentation {
    pub fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        decode(bytes)
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.proof.proof_value.clear();
        serde_json::to_vec(&unsigned).unwrap()
    }

    /// The verifier supplies a fresh, action-specific nonce from outside the presentation.
    pub fn challenge(account: &str, nonce: &[u8; 32]) -> String {
        hash_hex(
            "postfiat/identity/challenge/v1",
            &serde_json::to_vec(&(account, nonce)).unwrap(),
        )
    }

    pub(crate) fn verify_holder(
        &self,
        dids: &DidRegistry,
        domain: &str,
        challenge: &str,
        now: i64,
    ) -> Result<(), Error> {
        let holder = dids.resolve(&self.holder)?;
        if self.context[0] != VC_V2
            || self.types[0] != "VerifiablePresentation"
            || !self
                .id
                .strip_prefix(&format!("{}#vp-", self.holder))
                .is_some_and(token)
        {
            return Err(Error::InvalidDocument);
        }
        if now < timestamp(&holder.updated)? {
            return Err(Error::OutsideValidity);
        }
        if self.proof.kind != PROOF_TYPE
            || self.proof.proof_purpose != "authentication"
            || self.proof.verification_method != holder.method("authentication")
            || self.proof.domain != domain
            || self.proof.challenge != challenge
        {
            return Err(Error::InvalidProof);
        }
        verify(
            &holder.keys.authentication,
            &self.signing_bytes(),
            VP_CONTEXT,
            &self.proof.proof_value,
        )
    }
}
