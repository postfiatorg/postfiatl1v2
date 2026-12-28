use super::{timestamp, token, verify, Error};
use postfiat_crypto_provider::{bytes_to_hex, hash_hex, ml_dsa_65_validate_public_key};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const DID_CONTEXT: &[u8] = b"postfiat/identity/did/v1";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Keys {
    pub authentication: Vec<u8>,
    pub assertion_method: Vec<u8>,
    pub capability_invocation: Vec<u8>,
}

impl Keys {
    fn validate(&self) -> Result<(), Error> {
        let keys = [
            &self.authentication,
            &self.assertion_method,
            &self.capability_invocation,
        ];
        for (i, key) in keys.iter().enumerate() {
            if keys[..i].contains(key) || ml_dsa_65_validate_public_key(key).is_err() {
                return Err(Error::InvalidKey);
            }
        }
        Ok(())
    }

    pub fn did(&self, network: &str) -> Result<String, Error> {
        self.validate()?;
        if !token(network) {
            return Err(Error::InvalidDid);
        }
        let hash = hash_hex(
            "postfiat/identity/genesis/v1",
            &serde_json::to_vec(self).unwrap(),
        );
        Ok(format!("did:postfiat:{network}:{hash}"))
    }
}

#[derive(Debug)]
pub struct Document {
    pub id: String,
    pub version: u64,
    pub created: String,
    pub updated: String,
    pub(crate) keys: Keys,
    deactivated: bool,
}

impl Document {
    pub fn method(&self, purpose: &str) -> String {
        format!("{}#{}-{}", self.id, purpose, self.version)
    }

    pub fn did_json(&self) -> Value {
        let mut doc = json!({"id": self.id, "controller": self.id});
        let mut methods = Vec::new();
        for (purpose, key) in [
            ("authentication", &self.keys.authentication),
            ("assertionMethod", &self.keys.assertion_method),
            ("capabilityInvocation", &self.keys.capability_invocation),
        ] {
            let id = self.method(purpose);
            methods.push(json!({"id": id, "type": "PostFiatMlDsa65VerificationKey",
                "controller": self.id, "publicKeyMultibase": format!("f{}", bytes_to_hex(key))}));
            doc[purpose] = json!([id]);
        }
        doc["verificationMethod"] = Value::Array(methods);
        doc
    }
}

/// Version zero creates, a successor replaces all relationships, and null
/// tombstones an existing DID. The current capability key signs the transition.
#[derive(Serialize)]
pub struct DidChange {
    pub id: String,
    pub previous_version: u64,
    pub updated: String,
    pub keys: Option<Keys>,
}

impl DidChange {
    pub fn signing_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
}

pub struct DidRegistry {
    network: String,
    documents: BTreeMap<String, Document>,
}

impl DidRegistry {
    pub fn new(network: &str) -> Result<Self, Error> {
        if !token(network) {
            return Err(Error::InvalidDid);
        }
        Ok(Self {
            network: network.into(),
            documents: BTreeMap::new(),
        })
    }

    pub fn resolve(&self, id: &str) -> Result<&Document, Error> {
        let digest = id
            .strip_prefix(&format!("did:postfiat:{}:", self.network))
            .ok_or(Error::InvalidDid)?;
        if digest.len() != 96
            || !digest
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(Error::InvalidDid);
        }
        let doc = self.documents.get(id).ok_or(Error::NotFound)?;
        if doc.deactivated {
            return Err(Error::Deactivated);
        }
        Ok(doc)
    }

    pub fn resolution(&self, id: &str) -> Value {
        match self.resolve(id) {
            Ok(doc) => json!({"didResolutionMetadata": {}, "didDocument": doc.did_json(),
                "didDocumentMetadata": {"versionId": doc.version.to_string(), "created": doc.created,
                    "updated": doc.updated, "deactivated": false}}),
            Err(error) => {
                let metadata = if error == Error::Deactivated {
                    let doc = &self.documents[id];
                    json!({"deactivated": true, "versionId": doc.version.to_string(),
                        "created": doc.created, "updated": doc.updated})
                } else {
                    json!({})
                };
                json!({"didResolutionMetadata": {"error": if error == Error::InvalidDid {"invalidDid"} else {"notFound"}},
                    "didDocument": null, "didDocumentMetadata": metadata})
            }
        }
    }

    pub fn apply(
        &mut self,
        change: DidChange,
        signature: &str,
        ledger_time: i64,
    ) -> Result<(), Error> {
        if timestamp(&change.updated)? != ledger_time {
            return Err(Error::OutsideValidity);
        }
        let previous = change.previous_version;
        let version = previous.checked_add(1).ok_or(Error::Conflict)?;
        let bytes = change.signing_bytes();
        if previous == 0 {
            let keys = change.keys.ok_or(Error::InvalidKey)?;
            if keys.did(&self.network)? != change.id || self.documents.contains_key(&change.id) {
                return Err(Error::Conflict);
            }
            verify(&keys.capability_invocation, &bytes, DID_CONTEXT, signature)?;
            self.documents.insert(
                change.id.clone(),
                Document {
                    id: change.id,
                    version,
                    created: change.updated.clone(),
                    updated: change.updated,
                    keys,
                    deactivated: false,
                },
            );
        } else {
            let doc = self.resolve(&change.id)?;
            if previous != doc.version || timestamp(&doc.updated)? > ledger_time {
                return Err(Error::Conflict);
            }
            verify(
                &doc.keys.capability_invocation,
                &bytes,
                DID_CONTEXT,
                signature,
            )?;
            let doc = self.documents.get_mut(&change.id).unwrap();
            if let Some(keys) = change.keys {
                keys.validate()?;
                doc.keys = keys;
            } else {
                doc.deactivated = true;
            }
            doc.version = version;
            doc.updated = change.updated;
        }
        Ok(())
    }
}
