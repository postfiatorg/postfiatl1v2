//! Lossless mapping between compact authenticated JSON envelopes and PQ frame
//! segments. Callers must authenticate the restored envelope before dispatch.
use crate::{BlockCertificateFile, BlockProposalFile};
use postfiat_types::{pq_proof_quota::*, FastPayVersionFenceV1, ShieldedActionBatch};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use PqQuotaError::TransportInvalid;

type Result<T> = std::result::Result<T, PqQuotaError>;

/// Preserve field order and the exact typed encodings of unrelated fields.
/// A Value map would sort keys, changing the authenticated bytes.
struct Fields(Vec<(String, Box<RawValue>)>);
impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a transport envelope")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Fields, M::Error> {
                let mut fields = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.len() >= 16 || fields.iter().any(|(k, _)| k == &key) {
                        return Err(serde::de::Error::custom("duplicate or excess field"));
                    }
                    fields.push((key, map.next_value()?));
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}
impl Serialize for Fields {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(k, v)| (k, v)))
    }
}
fn compact<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|_| TransportInvalid)
}
fn parse<T: serde::de::DeserializeOwned + Serialize>(raw: &str) -> Result<T> {
    let value = serde_json::from_str(raw).map_err(|_| TransportInvalid)?;
    if compact(&value)? != raw {
        return Err(TransportInvalid);
    }
    Ok(value)
}
impl Fields {
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(k, _)| k == name)
    }
    fn field(&mut self, name: &str) -> Result<&mut Box<RawValue>> {
        self.0
            .iter_mut()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
            .ok_or(TransportInvalid)
    }
    fn layout(&mut self) -> Result<(&'static str, &'static str)> {
        for required in ["schema", "topology_id", "auth", "frame"] {
            if self.field(required)?.get() == "null" {
                return Err(TransportInvalid);
            }
        }
        if self.field("batch_kind")?.get() != r#""shielded""#
            || self.has("fastpay_pre_state_effects")
        {
            return Err(TransportInvalid);
        }
        match (
            self.has("certificate_json"),
            self.has("expected_proposal"),
            self.has("proposal_json"),
        ) {
            (true, false, false) if !self.has("batch_json") => {
                Ok(("payload_json", "certificate_json"))
            }
            (false, true, false) if !self.has("payload_json") && self.has("required_parent") => {
                Ok(("batch_json", "expected_proposal"))
            }
            (false, false, true) if !self.has("payload_json") => {
                Ok(("batch_json", "proposal_json"))
            }
            _ => Err(TransportInvalid),
        }
    }
    fn effects(
        &mut self,
        container: &str,
        domain: (&str, &str, u32),
        batch_id: &str,
        mut restore: Option<Vec<FastPayVersionFenceV1>>,
    ) -> Result<Vec<FastPayVersionFenceV1>> {
        let target = if container == "certificate_json" {
            None
        } else {
            Some((
                parse::<u64>(self.field("block_height")?.get())?,
                parse::<u64>(self.field("view")?.get())?,
            ))
        };
        let slot = self.field(container)?;
        let embedded = container != "expected_proposal";
        let text = if embedded {
            parse::<String>(slot.get())?
        } else {
            slot.get().to_owned()
        };
        let mut exchange = |effects: &mut Vec<FastPayVersionFenceV1>| {
            if restore.is_some() && !effects.is_empty() {
                return Err(TransportInvalid);
            }
            Ok(std::mem::replace(
                effects,
                restore.take().unwrap_or_default(),
            ))
        };
        let (effects, new) = if container == "certificate_json" {
            let mut c: BlockCertificateFile = parse(&text)?;
            if (
                c.chain_id.as_str(),
                c.genesis_hash.as_str(),
                c.protocol_version,
            ) != domain
            {
                return Err(TransportInvalid);
            }
            (exchange(&mut c.fastpay_pre_state_effects)?, compact(&c)?)
        } else {
            let mut p: BlockProposalFile = parse(&text)?;
            if (
                p.chain_id.as_str(),
                p.genesis_hash.as_str(),
                p.protocol_version,
            ) != domain
                || p.batch_id != batch_id
                || p.batch_kind != "shielded"
                || target != Some((p.block_height, p.view))
            {
                return Err(TransportInvalid);
            }
            (exchange(&mut p.fastpay_pre_state_effects)?, compact(&p)?)
        };
        *slot = RawValue::from_string(if embedded { compact(&new)? } else { new })
            .map_err(|_| TransportInvalid)?;
        Ok(effects)
    }
}

pub fn split_pq_envelope(
    json: &str,
    quota: PqBlockQuota,
    chain: &str,
    hash: &str,
    protocol: u32,
) -> Result<PqFrame> {
    let mut envelope: Fields = parse(json)?;
    let (body, container) = envelope.layout()?;
    let slot = envelope.field(body)?;
    let text: String = parse(slot.get())?;
    let b: ShieldedActionBatch = parse(&text)?;
    if b.batch_id != atomic_batch_id(chain, hash, protocol, &b.actions)? {
        return Err(TransportInvalid);
    }
    let batch = encode_binary_batch(&b, quota).map_err(|_| TransportInvalid)?;
    *slot = serde_json::value::to_raw_value(&()).map_err(|_| TransportInvalid)?;
    let effects = envelope.effects(container, (chain, hash, protocol), &b.batch_id, None)?;
    Ok(PqFrame {
        batch,
        effects: if effects.is_empty() {
            vec![]
        } else {
            compact(&effects)?.into_bytes()
        },
        metadata: compact(&envelope)?.into_bytes(),
    })
}

pub fn restore_pq_envelope(
    frame: &PqFrame,
    quota: PqBlockQuota,
    chain: &str,
    hash: &str,
    protocol: u32,
) -> Result<String> {
    let mut envelope: Fields =
        parse(std::str::from_utf8(&frame.metadata).map_err(|_| TransportInvalid)?)?;
    let (body, container) = envelope.layout()?;
    let slot = envelope.field(body)?;
    if slot.get() != "null" {
        return Err(TransportInvalid);
    }
    let b = decode_binary_batch(&frame.batch, quota, chain, hash, protocol, None)
        .map_err(|_| TransportInvalid)?;
    *slot = serde_json::value::to_raw_value(&compact(&b)?).map_err(|_| TransportInvalid)?;
    let effects = if frame.effects.is_empty() {
        vec![]
    } else {
        parse(std::str::from_utf8(&frame.effects).map_err(|_| TransportInvalid)?)?
    };
    envelope.effects(
        container,
        (chain, hash, protocol),
        &b.batch_id,
        Some(effects),
    )?;
    let json = compact(&envelope)?;
    if &split_pq_envelope(&json, quota, chain, hash, protocol)? != frame {
        return Err(TransportInvalid);
    }
    Ok(json)
}

/// Local producer selection, before binding the batch ID. Inputs are already
/// eligible in priority order. Never truncate a signed or supplied proposal.
/// An empty selection leaves the complete effect vector for a non-PQ block.
pub fn pack_mandatory_effects_first<'a>(
    effects: &'a [u8],
    validators: u64,
    quota: PqBlockQuota,
    eligible: &'a [postfiat_types::pq_payment::PqPayment],
) -> Result<(&'a [u8], Vec<&'a postfiat_types::pq_payment::PqPayment>)> {
    let effects_len = u64::try_from(effects.len()).map_err(|_| PqQuotaError::MeterOverflow)?;
    let mut bytes = 8u64;
    let mut selected = Vec::new();
    for payment in eligible {
        if selected.len() as u64 >= quota.max_pq_proofs_per_block {
            break;
        }
        let next = bytes
            .checked_add(4)
            .and_then(|v| v.checked_add(payment.bytes().len() as u64))
            .ok_or(PqQuotaError::MeterOverflow)?;
        match check_transport_budget(next, effects_len, validators) {
            Ok(_) => {
                selected.push(payment);
                bytes = next;
            }
            Err(PqQuotaError::TransportBudget) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok((effects, selected))
}
