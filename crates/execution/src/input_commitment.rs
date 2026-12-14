//! A single signed commitment to ordered FastPay input contents. Use an
//! existing length-delimited memo slot so old lock IDs and fence keys survive.
use crate::{bytes_to_hex, LedgerState, OwnedTransferError};
use postfiat_types::{OwnedObject, OwnedObjectRef, PaymentMemo};

const TAG: &str = "postfiat.fastpay.inputs.v1";

fn text(buf: &mut Vec<u8>, value: &str) {
    buf.extend_from_slice(&(value.len() as u64).to_le_bytes());
    buf.extend_from_slice(value.as_bytes());
}

pub fn fastpay_input_commitment<'a>(
    objects: impl ExactSizeIterator<Item = &'a OwnedObject>,
) -> PaymentMemo {
    let mut bytes = (objects.len() as u64).to_le_bytes().to_vec();
    for o in objects {
        text(&mut bytes, &o.id);
        bytes.extend(o.version.to_le_bytes());
        text(&mut bytes, &o.owner_pubkey_hex);
        bytes.push(u8::from(o.owner_address.is_some()));
        if let Some(owner) = &o.owner_address {
            text(&mut bytes, owner);
        }
        bytes.extend(o.value.to_le_bytes());
        text(&mut bytes, &o.asset);
    }
    PaymentMemo {
        memo_type: bytes_to_hex(TAG.as_bytes()),
        memo_format: String::new(),
        memo_data: postfiat_crypto_provider::hash_hex(TAG, &bytes),
    }
}

pub(super) fn check(
    ledger: &LedgerState,
    inputs: &[OwnedObjectRef],
    memos: &[PaymentMemo],
    required: bool,
) -> Result<(), OwnedTransferError> {
    let tag = bytes_to_hex(TAG.as_bytes());
    let mut found = memos
        .iter()
        .filter(|m| m.memo_type.eq_ignore_ascii_case(&tag));
    let Some(signed) = found.next() else {
        return if !required {
            Ok(())
        } else {
            Err(OwnedTransferError::InvalidDomain)
        };
    };
    if found.next().is_some() {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let objects = inputs
        .iter()
        .map(|r| {
            let o = ledger
                .owned_object(&r.id)
                .ok_or(OwnedTransferError::UnknownInput)?;
            if r.version != o.version {
                return Err(OwnedTransferError::VersionMismatch);
            }
            Ok(o)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if *signed != fastpay_input_commitment(objects.into_iter()) {
        return Err(OwnedTransferError::InvalidDomain);
    }
    Ok(())
}
