//! Compact binary form of a FastPay recovery filing (primary tags 9 and 10).
//!
//! The compact form only changes how a filing is carried. Decoding gives back
//! the same `FastPayCertificateV1` or `FastPayRecoveryDecisionRequestV1` that
//! tags 6 and 7 carry, so every signed byte string is unchanged. The
//! transaction id is not: it is the hash of the compact bytes, so a compact
//! filing and the tag 6/7 filing it expands to have different ids.
//!
//! The form exists only on the root-key profile (orders with an owner key
//! epoch), from `fastpay_compact_recovery_activation_height`; which form a
//! chain accepts at a height is
//! `FastLanePrimaryTransactionV1::check_fastpay_filing_form`. The codec checks
//! the root-key profile bounds of `FastPayProfileRules::COMPACT` (25 voters
//! or attestations, 64 inputs) while reading, before any per-item
//! allocation, and its shape rules do not depend on the build feature.
//!
//! Every text field that is
//! normally hex is carried as raw bytes only when it is lower-case hex of even
//! length; any other value is carried as text behind a flag. Values rebuilt
//! from the order (lock id, attestation domain, epoch, lock id, inputs) carry
//! a flag too, so any value round-trips. Every value has exactly one encoding:
//! the decoder refuses every form the encoder would not write.

use crate::{
    fastpay_transfer_lock_id_v1, fastpay_unwrap_lock_id_v1, validator_profile::ACTIVE,
    FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1, FastPayCancelAttestationV1,
    FastPayCertificateV1, FastPayOrderRecoveryV1, FastPayProfileRules,
    FastPayRecoveryDecisionRequestV1, FastPaySignedOrderV1, FastSwapCodecError,
    OwnedCertificateDomain, OwnedObjectRef, OwnedOutputSpec, OwnedTransferCertificateV3,
    OwnedTransferOrderV3, OwnedTransferVote, OwnedUnwrapCertificateV3, OwnedUnwrapOrderV3,
    OwnedUnwrapVote, PaymentMemo, SignedOwnedTransferOrderV3, SignedOwnedUnwrapOrderV3,
    FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1, FASTPAY_ORDER_RECOVERY_SCHEMA_V1,
    FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1, FASTSWAP_MAX_INTENT_BYTES,
    MAX_OWNED_OUTPUTS_PER_TRANSFER, MAX_PAYMENT_MEMOS, OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3,
};

/// Voters of a compact reveal and attestations of a compact cancel.
const MAX_ITEMS: usize = crate::FASTPAY_COMPACT_COMMITTEE_CAP;
/// Inputs of a compact order (and of each explicit attestation).
const MAX_INPUTS: usize = crate::FASTPAY_COMPACT_INPUT_CAP;
/// The fewest bytes one encoded vote or attestation can take (flag or id
/// length, one id byte, a signature form and its shortest body).
const MIN_ITEM_BYTES: usize = 4;

/// Refuses a filing outside the root-key profile or above its bounds.
fn check_compact_bounds(order: &FastPaySignedOrderV1, items: usize) -> Result<()> {
    if order.recovery().owner_key_epoch.is_none() {
        return Err(bad("compact filing outside the root-key profile"));
    }
    if order.inputs().len() > MAX_INPUTS {
        return Err(bad("compact input count"));
    }
    if items > MAX_ITEMS {
        return Err(bad("compact item count"));
    }
    Ok(())
}

/// Primary operation tag of a compact reveal (expands to tag 6).
pub const FASTLANE_PRIMARY_COMPACT_REVEAL_TAG: u8 = 9;
/// Primary operation tag of a compact cancel (expands to tag 7).
pub const FASTLANE_PRIMARY_COMPACT_DECISION_TAG: u8 = 10;
const MAGIC: &[u8] = b"PFFASTLANEPRIMARY";

// Raw byte lengths that need no length prefix.
const HASH_BYTES: usize = 48;
const fn key_bytes() -> usize {
    ACTIVE.public_key_len()
}
const fn signature_bytes() -> usize {
    ACTIVE.signature_len()
}

const HEX_EXPECTED: u8 = 0;
const HEX_PACKED: u8 = 1;
const HEX_TEXT: u8 = 2;
const KIND_TRANSFER: u8 = 1;
const KIND_UNWRAP: u8 = 2;

type Result<T> = std::result::Result<T, FastSwapCodecError>;

fn bad(what: &'static str) -> FastSwapCodecError {
    FastSwapCodecError::NonCanonical(what)
}

fn is_lower_hex(value: &str) -> bool {
    value.len().is_multiple_of(2)
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn lower_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 15)] as char);
    }
    out
}

fn unhex(value: &str) -> Vec<u8> {
    let digit = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|p| (digit(p[0]) << 4) | digit(p[1]))
        .collect()
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }
    fn u16(&mut self, value: usize) -> Result<()> {
        let value =
            u16::try_from(value).map_err(|_| FastSwapCodecError::LengthExceeded("count"))?;
        self.0.extend_from_slice(&value.to_be_bytes());
        Ok(())
    }
    fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }
    fn len_bytes(&mut self, value: &[u8]) -> Result<()> {
        self.u32(
            u32::try_from(value.len()).map_err(|_| FastSwapCodecError::LengthExceeded("bytes"))?,
        );
        self.0.extend_from_slice(value);
        Ok(())
    }
    fn text(&mut self, value: &str) -> Result<()> {
        self.len_bytes(value.as_bytes())
    }
    /// Lower-case even-length hex is packed (without a length when it has the
    /// expected size); any other text is carried as it is.
    fn hex(&mut self, value: &str, expected: Option<usize>) -> Result<()> {
        if !is_lower_hex(value) {
            self.u8(HEX_TEXT);
            return self.text(value);
        }
        let raw = unhex(value);
        if Some(raw.len()) == expected {
            self.u8(HEX_EXPECTED);
            self.0.extend_from_slice(&raw);
            Ok(())
        } else {
            self.u8(HEX_PACKED);
            self.len_bytes(&raw)
        }
    }
    /// Constant or text: 0 means the constant.
    fn constant(&mut self, value: &str, constant: &str) -> Result<()> {
        if value == constant {
            self.u8(0);
            Ok(())
        } else {
            self.u8(1);
            self.text(value)
        }
    }
    /// One length byte for 1..=255 bytes; 0 then a u32 length otherwise.
    fn validator_id(&mut self, value: &str) -> Result<()> {
        match u8::try_from(value.len()) {
            Ok(length) if length > 0 => {
                self.u8(length);
                self.0.extend_from_slice(value.as_bytes());
                Ok(())
            }
            _ => {
                self.u8(0);
                self.text(value)
            }
        }
    }
    fn domain(&mut self, domain: &OwnedCertificateDomain) -> Result<()> {
        self.constant(&domain.schema, OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3)?;
        self.text(&domain.chain_id)?;
        self.hex(&domain.genesis_hash, Some(HASH_BYTES))?;
        self.u32(domain.protocol_version);
        self.hex(&domain.registry_id, Some(HASH_BYTES))
    }
    fn inputs(&mut self, inputs: &[OwnedObjectRef]) -> Result<()> {
        self.u16(inputs.len())?;
        for input in inputs {
            self.hex(&input.id, Some(HASH_BYTES))?;
            self.u64(input.version);
        }
        Ok(())
    }
    fn recovery(
        &mut self,
        recovery: &FastPayOrderRecoveryV1,
        computed_lock_id: &str,
    ) -> Result<()> {
        match recovery.owner_key_epoch {
            Some(epoch) => {
                self.u8(1);
                self.u64(epoch);
            }
            None => self.u8(0),
        }
        self.constant(&recovery.schema, FASTPAY_ORDER_RECOVERY_SCHEMA_V1)?;
        self.u64(recovery.committee_epoch);
        if recovery.lock_id == computed_lock_id {
            self.u8(0);
        } else {
            self.u8(1);
            self.hex(&recovery.lock_id, Some(HASH_BYTES))?;
        }
        self.u64(recovery.valid_from_height);
        self.u64(recovery.expires_at_height);
        self.u64(recovery.recovery_closes_at_height);
        Ok(())
    }
    fn memos(&mut self, memos: &[PaymentMemo]) -> Result<()> {
        self.u16(memos.len())?;
        for memo in memos {
            self.hex(&memo.memo_type, None)?;
            self.hex(&memo.memo_format, None)?;
            self.hex(&memo.memo_data, None)?;
        }
        Ok(())
    }
    fn signed_order(&mut self, signed: &FastPaySignedOrderV1) -> Result<()> {
        match signed {
            FastPaySignedOrderV1::Transfer(signed) => {
                self.u8(KIND_TRANSFER);
                let order = &signed.order;
                self.domain(&order.domain)?;
                self.recovery(&order.recovery, &fastpay_transfer_lock_id_v1(order))?;
                self.inputs(&order.inputs)?;
                self.u16(order.outputs.len())?;
                for output in &order.outputs {
                    self.hex(&output.owner_pubkey_hex, Some(key_bytes()))?;
                    self.u64(output.value);
                    self.text(&output.asset)?;
                }
                self.u64(order.fee);
                self.u64(order.nonce);
                self.memos(&order.memos)?;
                self.hex(&signed.owner_pubkey_hex, Some(key_bytes()))?;
                self.hex(&signed.owner_signature_hex, Some(signature_bytes()))
            }
            FastPaySignedOrderV1::Unwrap(signed) => {
                self.u8(KIND_UNWRAP);
                let order = &signed.order;
                self.domain(&order.domain)?;
                self.recovery(&order.recovery, &fastpay_unwrap_lock_id_v1(order))?;
                self.inputs(&order.inputs)?;
                self.text(&order.to_address)?;
                self.u64(order.amount);
                self.text(&order.asset)?;
                self.u64(order.fee);
                self.u64(order.nonce);
                self.memos(&order.memos)?;
                self.hex(&signed.owner_pubkey_hex, Some(key_bytes()))?;
                self.hex(&signed.owner_signature_hex, Some(signature_bytes()))
            }
        }
    }
    fn votes<'a>(
        &mut self,
        votes: impl ExactSizeIterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        self.u16(votes.len())?;
        for (validator_id, signature_hex) in votes {
            self.validator_id(validator_id)?;
            self.hex(signature_hex, Some(signature_bytes()))?;
        }
        Ok(())
    }
    fn attestations(&mut self, request: &FastPayRecoveryDecisionRequestV1) -> Result<()> {
        let attestations = &request.cancel_attestations;
        self.u16(attestations.len())?;
        let Some(first) = attestations.first() else {
            return Ok(());
        };
        let order_domain = request.signed_order.domain();
        let order_epoch = request.signed_order.recovery().committee_epoch;
        // Shared header: the first attestation's domain and epoch.
        if &first.domain == order_domain {
            self.u8(0);
        } else {
            self.u8(1);
            self.domain(&first.domain)?;
        }
        if first.committee_epoch == order_epoch {
            self.u8(0);
        } else {
            self.u8(1);
            self.u64(first.committee_epoch);
        }
        for attestation in attestations {
            if attestation_is_compact(attestation, first, &request.signed_order) {
                self.u8(0);
            } else {
                self.u8(1);
                self.domain(&attestation.domain)?;
                self.u64(attestation.committee_epoch);
                self.hex(&attestation.lock_id, Some(HASH_BYTES))?;
                self.inputs(&attestation.inputs)?;
            }
            self.validator_id(&attestation.validator_id)?;
            self.hex(&attestation.signature_hex, Some(signature_bytes()))?;
        }
        Ok(())
    }
}

fn attestation_is_compact(
    attestation: &FastPayCancelAttestationV1,
    header: &FastPayCancelAttestationV1,
    order: &FastPaySignedOrderV1,
) -> bool {
    attestation.domain == header.domain
        && attestation.committee_epoch == header.committee_epoch
        && attestation.lock_id == order.recovery().lock_id
        && attestation.inputs == order.inputs()
}

/// Encodes a tag 6 or tag 7 filing in its compact form (tag 9 or 10). Refuses
/// every filing whose tag 6/7 inner canonical bytes do not exist, and every
/// compact form above `FASTSWAP_MAX_INTENT_BYTES`.
pub fn encode_compact_fastpay_filing(
    transaction: &FastLanePrimaryTransactionV1,
) -> Result<Vec<u8>> {
    let mut writer = Writer::default();
    writer.0.extend_from_slice(MAGIC);
    match &transaction.operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            certificate
                .canonical_bytes_for(FastPayProfileRules::COMPACT)
                .map_err(|_| bad("FastPay recovery certificate"))?;
            let order = match certificate {
                FastPayCertificateV1::Transfer(c) => {
                    (c.order.recovery.owner_key_epoch, c.order.inputs.len())
                }
                FastPayCertificateV1::Unwrap(c) => {
                    (c.order.recovery.owner_key_epoch, c.order.inputs.len())
                }
            };
            if order.0.is_none() {
                return Err(bad("compact filing outside the root-key profile"));
            }
            if order.1 > MAX_INPUTS {
                return Err(bad("compact input count"));
            }
            writer.u8(FASTLANE_PRIMARY_COMPACT_REVEAL_TAG);
            match certificate {
                FastPayCertificateV1::Transfer(c) => {
                    writer.signed_order(&FastPaySignedOrderV1::Transfer(
                        SignedOwnedTransferOrderV3 {
                            order: c.order.clone(),
                            owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                            owner_signature_hex: c.owner_signature_hex.clone(),
                        },
                    ))?;
                    writer.votes(
                        c.votes
                            .iter()
                            .map(|v| (v.validator_id.as_str(), v.signature_hex.as_str())),
                    )?;
                }
                FastPayCertificateV1::Unwrap(c) => {
                    writer.signed_order(&FastPaySignedOrderV1::Unwrap(
                        SignedOwnedUnwrapOrderV3 {
                            order: c.order.clone(),
                            owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                            owner_signature_hex: c.owner_signature_hex.clone(),
                        },
                    ))?;
                    writer.votes(
                        c.votes
                            .iter()
                            .map(|v| (v.validator_id.as_str(), v.signature_hex.as_str())),
                    )?;
                }
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            request
                .canonical_bytes_compact()
                .map_err(|_| bad("FastPay recovery decision"))?;
            check_compact_bounds(&request.signed_order, request.cancel_attestations.len())?;
            if request
                .cancel_attestations
                .iter()
                .any(|a| a.inputs.len() > MAX_INPUTS)
            {
                return Err(bad("compact input count"));
            }
            writer.u8(FASTLANE_PRIMARY_COMPACT_DECISION_TAG);
            writer.u64(request.submitted_at_height);
            writer.signed_order(&request.signed_order)?;
            writer.attestations(request)?;
        }
        _ => return Err(bad("not a FastPay recovery filing")),
    }
    if writer.0.len() > FASTSWAP_MAX_INTENT_BYTES {
        return Err(FastSwapCodecError::LengthExceeded("canonical bytes"));
    }
    // Only bytes the reader accepts (its bounds on outputs and memos too)
    // are written.
    decode_compact_fastpay_filing(&writer.0)?;
    Ok(writer.0)
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or(FastSwapCodecError::UnexpectedEnd)?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(FastSwapCodecError::UnexpectedEnd)?;
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn flag(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(bad("compact flag")),
        }
    }
    /// A count read before its items, refused above `max` and above what
    /// the remaining bytes could hold, so nothing is allocated for it.
    fn count(&mut self, max: usize, min_item_bytes: usize, what: &'static str) -> Result<usize> {
        let count = self.u16()?;
        let remaining = self.bytes.len() - self.offset;
        if count > max || count.saturating_mul(min_item_bytes) > remaining {
            return Err(bad(what));
        }
        Ok(count)
    }
    fn u16(&mut self) -> Result<usize> {
        Ok(usize::from(u16::from_be_bytes(
            self.take(2)?.try_into().expect("two bytes"),
        )))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().expect("four bytes"),
        ))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(
            self.take(8)?.try_into().expect("eight bytes"),
        ))
    }
    fn len_bytes(&mut self) -> Result<&'a [u8]> {
        let length = usize::try_from(self.u32()?)
            .map_err(|_| FastSwapCodecError::LengthExceeded("bytes"))?;
        self.take(length)
    }
    fn utf8(bytes: &[u8]) -> Result<String> {
        String::from_utf8(bytes.to_vec()).map_err(|_| bad("compact text"))
    }
    fn text(&mut self) -> Result<String> {
        Self::utf8(self.len_bytes()?)
    }
    fn hex(&mut self, expected: Option<usize>) -> Result<String> {
        match self.u8()? {
            HEX_EXPECTED => {
                let length = expected.ok_or(bad("compact hex form"))?;
                Ok(lower_hex(self.take(length)?))
            }
            HEX_PACKED => {
                let raw = self.len_bytes()?;
                if Some(raw.len()) == expected {
                    return Err(bad("compact hex length"));
                }
                Ok(lower_hex(raw))
            }
            HEX_TEXT => {
                let value = self.text()?;
                if is_lower_hex(&value) {
                    return Err(bad("compact hex text"));
                }
                Ok(value)
            }
            _ => Err(bad("compact hex form")),
        }
    }
    fn constant(&mut self, constant: &str) -> Result<String> {
        if !self.flag()? {
            return Ok(constant.to_string());
        }
        let value = self.text()?;
        if value == constant {
            return Err(bad("compact constant"));
        }
        Ok(value)
    }
    fn validator_id(&mut self) -> Result<String> {
        match self.u8()? {
            0 => {
                let value = self.text()?;
                if (1..=255).contains(&value.len()) {
                    return Err(bad("compact validator id length"));
                }
                Ok(value)
            }
            length => Self::utf8(self.take(usize::from(length))?),
        }
    }
    fn domain(&mut self) -> Result<OwnedCertificateDomain> {
        Ok(OwnedCertificateDomain {
            schema: self.constant(OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3)?,
            chain_id: self.text()?,
            genesis_hash: self.hex(Some(HASH_BYTES))?,
            protocol_version: self.u32()?,
            registry_id: self.hex(Some(HASH_BYTES))?,
        })
    }
    fn inputs(&mut self) -> Result<Vec<OwnedObjectRef>> {
        // One hex form byte and eight version bytes at the least.
        (0..self.count(MAX_INPUTS, 9, "compact input count")?)
            .map(|_| {
                Ok(OwnedObjectRef {
                    id: self.hex(Some(HASH_BYTES))?,
                    version: self.u64()?,
                })
            })
            .collect()
    }
    /// Returns the recovery block and the explicit lock id, if any.
    fn recovery(&mut self) -> Result<(FastPayOrderRecoveryV1, Option<String>)> {
        // The compact form exists only on the root-key profile.
        if !self.flag()? {
            return Err(bad("compact filing outside the root-key profile"));
        }
        let owner_key_epoch = Some(self.u64()?);
        let schema = self.constant(FASTPAY_ORDER_RECOVERY_SCHEMA_V1)?;
        let committee_epoch = self.u64()?;
        let lock_id = if self.flag()? {
            Some(self.hex(Some(HASH_BYTES))?)
        } else {
            None
        };
        Ok((
            FastPayOrderRecoveryV1 {
                owner_key_epoch,
                schema,
                committee_epoch,
                lock_id: String::new(),
                valid_from_height: self.u64()?,
                expires_at_height: self.u64()?,
                recovery_closes_at_height: self.u64()?,
            },
            lock_id,
        ))
    }
    fn memos(&mut self) -> Result<Vec<PaymentMemo>> {
        (0..self.count(MAX_PAYMENT_MEMOS, 3, "compact memo count")?)
            .map(|_| {
                Ok(PaymentMemo {
                    memo_type: self.hex(None)?,
                    memo_format: self.hex(None)?,
                    memo_data: self.hex(None)?,
                })
            })
            .collect()
    }
    fn signed_order(&mut self) -> Result<FastPaySignedOrderV1> {
        let kind = self.u8()?;
        if kind != KIND_TRANSFER && kind != KIND_UNWRAP {
            return Err(bad("compact order kind"));
        }
        let domain = self.domain()?;
        let (recovery, explicit_lock_id) = self.recovery()?;
        let inputs = self.inputs()?;
        let resolve =
            |recovery: &mut FastPayOrderRecoveryV1, computed: String| match explicit_lock_id {
                Some(explicit) if explicit == computed => Err(bad("compact lock id")),
                Some(explicit) => {
                    recovery.lock_id = explicit;
                    Ok(())
                }
                None => {
                    recovery.lock_id = computed;
                    Ok(())
                }
            };
        if kind == KIND_TRANSFER {
            let outputs =
                (0..self.count(MAX_OWNED_OUTPUTS_PER_TRANSFER, 10, "compact output count")?)
                    .map(|_| {
                        Ok(OwnedOutputSpec {
                            owner_pubkey_hex: self.hex(Some(key_bytes()))?,
                            value: self.u64()?,
                            asset: self.text()?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
            let mut order = OwnedTransferOrderV3 {
                domain,
                recovery,
                inputs,
                outputs,
                fee: self.u64()?,
                nonce: self.u64()?,
                memos: self.memos()?,
            };
            let computed = fastpay_transfer_lock_id_v1(&order);
            resolve(&mut order.recovery, computed)?;
            Ok(FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                order,
                owner_pubkey_hex: self.hex(Some(key_bytes()))?,
                owner_signature_hex: self.hex(Some(signature_bytes()))?,
            }))
        } else {
            let mut order = OwnedUnwrapOrderV3 {
                domain,
                recovery,
                inputs,
                to_address: self.text()?,
                amount: self.u64()?,
                asset: self.text()?,
                fee: self.u64()?,
                nonce: self.u64()?,
                memos: self.memos()?,
            };
            let computed = fastpay_unwrap_lock_id_v1(&order);
            resolve(&mut order.recovery, computed)?;
            Ok(FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                order,
                owner_pubkey_hex: self.hex(Some(key_bytes()))?,
                owner_signature_hex: self.hex(Some(signature_bytes()))?,
            }))
        }
    }
    fn votes(&mut self) -> Result<Vec<(String, String)>> {
        (0..self.count(MAX_ITEMS, MIN_ITEM_BYTES, "compact vote count")?)
            .map(|_| Ok((self.validator_id()?, self.hex(Some(signature_bytes()))?)))
            .collect()
    }
    fn attestations(
        &mut self,
        order: &FastPaySignedOrderV1,
    ) -> Result<Vec<FastPayCancelAttestationV1>> {
        let count = self.count(MAX_ITEMS, MIN_ITEM_BYTES, "compact attestation count")?;
        if count == 0 {
            return Ok(Vec::new());
        }
        // Every bound the copies below depend on (the order's inputs, the
        // attestation count) is checked before anything is allocated.
        check_compact_bounds(order, count)?;
        let header_domain = if self.flag()? {
            let domain = self.domain()?;
            if &domain == order.domain() {
                return Err(bad("compact attestation domain"));
            }
            domain
        } else {
            order.domain().clone()
        };
        let header_epoch = if self.flag()? {
            let epoch = self.u64()?;
            if epoch == order.recovery().committee_epoch {
                return Err(bad("compact attestation epoch"));
            }
            epoch
        } else {
            order.recovery().committee_epoch
        };
        let header = FastPayCancelAttestationV1 {
            schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
            domain: header_domain,
            committee_epoch: header_epoch,
            lock_id: order.recovery().lock_id.clone(),
            inputs: order.inputs().to_vec(),
            validator_id: String::new(),
            signature_hex: String::new(),
        };
        // The shared fields are checked once, before they are copied into
        // each attestation; the counts above bound the copies.
        FastPayCancelAttestationV1 {
            validator_id: "header".into(),
            ..header.clone()
        }
        .validate_signing_shape()
        .map_err(|_| bad("compact attestation header"))?;
        let mut attestations = Vec::with_capacity(count);
        for index in 0..count {
            let mut attestation = header.clone();
            if self.flag()? {
                attestation.domain = self.domain()?;
                attestation.committee_epoch = self.u64()?;
                attestation.lock_id = self.hex(Some(HASH_BYTES))?;
                // A stated narrowing: an explicit attestation takes the
                // compact input cap (64) too, even an extra one the decision
                // does not use, whose text form (tag 7, before the activation
                // height) carried more. It keeps this decoder bounded; no
                // wallet builds such a filing.
                attestation.inputs = self.inputs()?;
                // The header is the first attestation's; an explicit form must
                // be one the compact form cannot express.
                if (index == 0
                    && (attestation.domain != header.domain
                        || attestation.committee_epoch != header.committee_epoch))
                    || attestation_is_compact(&attestation, &header, order)
                {
                    return Err(bad("compact attestation form"));
                }
            }
            attestation.validator_id = self.validator_id()?;
            attestation.signature_hex = self.hex(Some(signature_bytes()))?;
            attestations.push(attestation);
        }
        Ok(attestations)
    }
}

/// Expands a compact filing (tag 9 or 10) to the tag 6 or tag 7 filing it
/// stands for. Refuses trailing bytes, short buffers, unknown flags and every
/// non-minimal form, and every result whose tag 6/7 inner canonical bytes do
/// not exist.
pub fn decode_compact_fastpay_filing(bytes: &[u8]) -> Result<FastLanePrimaryTransactionV1> {
    if bytes.len() > FASTSWAP_MAX_INTENT_BYTES {
        return Err(FastSwapCodecError::LengthExceeded("canonical bytes"));
    }
    let mut reader = Reader { bytes, offset: 0 };
    if reader.take(MAGIC.len())? != MAGIC {
        return Err(bad("domain tag"));
    }
    let operation = match reader.u8()? {
        FASTLANE_PRIMARY_COMPACT_REVEAL_TAG => {
            let certificate = match reader.signed_order()? {
                FastPaySignedOrderV1::Transfer(signed) => {
                    FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                        order: signed.order,
                        owner_pubkey_hex: signed.owner_pubkey_hex,
                        owner_signature_hex: signed.owner_signature_hex,
                        votes: reader
                            .votes()?
                            .into_iter()
                            .map(|(validator_id, signature_hex)| OwnedTransferVote {
                                validator_id,
                                signature_hex,
                            })
                            .collect(),
                    })
                }
                FastPaySignedOrderV1::Unwrap(signed) => {
                    FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
                        order: signed.order,
                        owner_pubkey_hex: signed.owner_pubkey_hex,
                        owner_signature_hex: signed.owner_signature_hex,
                        votes: reader
                            .votes()?
                            .into_iter()
                            .map(|(validator_id, signature_hex)| OwnedUnwrapVote {
                                validator_id,
                                signature_hex,
                            })
                            .collect(),
                    })
                }
            };
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate }
        }
        FASTLANE_PRIMARY_COMPACT_DECISION_TAG => {
            let submitted_at_height = reader.u64()?;
            let signed_order = reader.signed_order()?;
            let cancel_attestations = reader.attestations(&signed_order)?;
            let request = FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
                submitted_at_height,
                signed_order,
                cancel_attestations,
            };
            check_compact_bounds(&request.signed_order, request.cancel_attestations.len())?;
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request }
        }
        _ => return Err(bad("compact primary tag")),
    };
    // Trailing bytes are refused before the tag 6/7 canonical bytes are
    // expanded.
    if reader.offset != bytes.len() {
        return Err(bad("trailing bytes"));
    }
    #[cfg(test)]
    tests::EXPANSIONS.with(|count| count.set(count.get() + 1));
    match &operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => certificate
            .canonical_bytes_for(FastPayProfileRules::COMPACT)
            .map(drop)
            .map_err(|_| bad("FastPay recovery certificate"))?,
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => request
            .canonical_bytes_compact()
            .map(drop)
            .map_err(|_| bad("FastPay recovery decision"))?,
        _ => unreachable!("the match above builds only the two filings"),
    }
    Ok(FastLanePrimaryTransactionV1 { operation })
}

/// Serde form of compact bytes: standard padded base64, the same engine as
/// the compact consensus vote sets. Refuses any text that is not exactly the
/// encoding of its bytes, and anything above the filing byte limit.
pub mod base64_bytes {
    use base64::{engine::general_purpose::STANDARD, Engine};

    pub fn serialize<S: serde::Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        use serde::de::Error;
        let text = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
        if text.len() > crate::FASTSWAP_MAX_INTENT_BYTES.div_ceil(3) * 4 {
            return Err(D::Error::custom(
                "compact FastPay filing exceeds the byte limit",
            ));
        }
        let bytes = STANDARD.decode(text.as_bytes()).map_err(|_| {
            D::Error::custom("compact FastPay filing is not standard padded base64")
        })?;
        // The decoded length too: the text bound admits up to two more bytes.
        if bytes.len() > crate::FASTSWAP_MAX_INTENT_BYTES {
            return Err(D::Error::custom(
                "compact FastPay filing exceeds the byte limit",
            ));
        }
        if STANDARD.encode(&bytes) != text {
            return Err(D::Error::custom(
                "compact FastPay filing is not standard padded base64",
            ));
        }
        Ok(bytes)
    }
}

#[cfg(test)]
#[path = "fastpay_compact_filing_tests.rs"]
mod tests;
