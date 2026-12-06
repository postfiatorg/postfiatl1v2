//! Offline holder authorizations for signed escrow, offer and NFT transactions.
use super::*;
use postfiat_types::{
    RootBusinessAuthorization, SignedEscrowTransaction, SignedNftTransaction,
    SignedOfferTransaction, UnsignedEscrowTransaction, UnsignedNftTransaction,
    UnsignedOfferTransaction,
};

pub enum Signer<'a> {
    Approve(&'a EverydayBackup, u64),
    Cosign(&'a RootBackup),
    Recover(&'a RootBackup, u64),
}

pub fn sign(
    family: &str,
    input: &[u8],
    signer: Signer<'_>,
) -> std::result::Result<Vec<u8>, String> {
    macro_rules! sign_typed {
        ($unsigned:ty, $signed:ident) => {{
            let mut tx: $unsigned = serde_json::from_slice(input).map_err(|e| e.to_string())?;
            let root = match signer {
                Signer::Approve(day, epoch) => {
                    if epoch == 0 || tx.root_business.is_some() {
                        return Err(
                            "expected an unsigned operation and an appointed everyday key".into(),
                        );
                    }
                    tx.signature_algorithm_id = ROOT.algorithm_id().into();
                    let body = RootBusinessAuthorization::approval_bytes(
                        tx.business_signing_bytes(),
                        epoch,
                    );
                    let witness = signature::sign(
                        EVERYDAY,
                        &day.restore()?.private_key,
                        b"postfiat.account.business.approval.v1",
                        &body,
                    )
                    .map_err(|e| e.to_string())?;
                    tx.root_business = Some(RootBusinessAuthorization {
                        epoch,
                        everyday_approval: Some(bytes_to_hex(&witness)),
                    });
                    tx.validate()?;
                    return serde_json::to_vec(&tx).map_err(|e| e.to_string());
                }
                Signer::Cosign(root) => {
                    if tx
                        .root_business
                        .as_ref()
                        .is_none_or(|a| a.everyday_approval.is_none())
                    {
                        return Err("expected an everyday approval".into());
                    }
                    root
                }
                Signer::Recover(root, epoch) => {
                    if tx.root_business.is_some() {
                        return Err("expected an unsigned recovery operation".into());
                    }
                    tx.signature_algorithm_id = ROOT.algorithm_id().into();
                    tx.root_business = Some(RootBusinessAuthorization {
                        epoch,
                        everyday_approval: None,
                    });
                    root
                }
            };
            tx.validate()?;
            if tx.source != root.address.to_string() {
                return Err("unexpected signing account".into());
            }
            let domain = Domain {
                chain_id: tx.chain_id.clone(),
                protocol_version: tx.protocol_version,
                chain_hash: root.chain_hash(),
                genesis: postfiat_crypto_provider::hex_to_bytes(&tx.genesis_hash)
                    .map_err(|e| e.to_string())?
                    .try_into()
                    .map_err(|_| "expected a genesis digest")?,
            };
            let key = root.restore(&domain)?;
            let signature = sign_hash_witness(
                &key.private_key,
                postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
                &tx.signing_bytes(),
            )
            .map_err(|e| e.to_string())?;
            serde_json::to_vec(&$signed {
                unsigned: tx,
                algorithm_id: ROOT.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                signature_hex: bytes_to_hex(&signature),
            })
            .map_err(|e| e.to_string())
        }};
    }
    match family {
        "escrow" => sign_typed!(UnsignedEscrowTransaction, SignedEscrowTransaction),
        "offer" => sign_typed!(UnsignedOfferTransaction, SignedOfferTransaction),
        "nft" => sign_typed!(UnsignedNftTransaction, SignedNftTransaction),
        _ => Err("expected escrow, offer or nft".into()),
    }
}
