//! Authenticated inputs for the funded private exit. Validators do not call
//! a mutable venue API during replay.
use ed25519_dalek::{Signature, VerifyingKey};
use postfiat_types::{
    AssetOrchardPrivateEgressActionPayload, AssociationProof, Genesis, ShieldedFundingPolicy,
    VaultBridgeBurnToRedeemOperation,
};

fn policy<'a>(
    genesis: &'a Genesis,
    code: &str,
    asset: &str,
) -> Result<Option<&'a ShieldedFundingPolicy>, &'static str> {
    match &genesis.shielded_funding {
        Some(p) if p.asset_id == asset => {
            if p.venue_key == p.association_key {
                return Err("venue and association signers must differ");
            }
            Ok(Some(p))
        }
        _ if code.eq_ignore_ascii_case("pfeth") => Err("pfETH funding not configured"),
        _ => Ok(None),
    }
}

fn authenticate(key: &[u8; 32], signature: &[u8], message: &[u8]) -> Result<(), &'static str> {
    let key = VerifyingKey::from_bytes(key).map_err(|_| "bad observer")?;
    let signature = Signature::from_slice(signature).map_err(|_| "bad observer signature")?;
    key.verify_strict(message, &signature)
        .map_err(|_| "stale or invalid observation")
}

pub fn association_message(genesis: &Genesis, height: u64, root: &str) -> Vec<u8> {
    serde_json::to_vec(&(
        "postfiat.funding.association.v1",
        crate::genesis_hash(genesis),
        height,
        root,
    ))
    .unwrap()
}

pub fn approved_tree<'a>(
    genesis: &Genesis,
    code: &str,
    exit: &'a AssetOrchardPrivateEgressActionPayload,
    height: u64,
) -> Result<Option<&'a AssociationProof>, &'static str> {
    let Some(p) = policy(genesis, code, &exit.asset_id)? else {
        return if exit.association.is_none() && exit.policy_id != "shielded-funding.v1" {
            Ok(None)
        } else {
            Err("unknown funding route")
        };
    };
    let proof = exit
        .association
        .as_ref()
        .ok_or("missing association proof")?;
    if exit.policy_id != "shielded-funding.v1"
        || proof.root.len() != 64
        || proof.proof.is_empty()
        || proof.proof.len() != exit.proof.len()
    {
        return Err("invalid association witness");
    }
    authenticate(
        &p.association_key,
        &proof.root_signature,
        &association_message(genesis, height, &proof.root),
    )?;
    Ok(Some(proof))
}

pub fn venue_message(
    genesis: &Genesis,
    height: u64,
    burn: &VaultBridgeBurnToRedeemOperation,
) -> Vec<u8> {
    let mut unsigned = burn.clone();
    if let Some(v) = &mut unsigned.venue {
        v.signature.clear();
    }
    serde_json::to_vec(&(
        "postfiat.funding.venue.v1",
        crate::genesis_hash(genesis),
        height,
        unsigned,
    ))
    .unwrap()
}

pub fn check_burn(
    genesis: &Genesis,
    code: &str,
    burn: &VaultBridgeBurnToRedeemOperation,
    height: u64,
) -> Result<(), &'static str> {
    let Some(p) = policy(genesis, code, &burn.asset_id)? else {
        return if burn.venue.is_some() {
            Err("unknown venue route")
        } else {
            Ok(())
        };
    };
    let v = burn.venue.as_ref().ok_or("missing venue admission")?;
    if p.dex.is_empty()
        || p.market.is_empty()
        || v.dex != p.dex
        || v.market != p.market
        || v.halt_trading
        || !v.available
        || v.dex_index == 0
        || v.market_index >= 10_000
        || v.dex_index
            .checked_mul(10_000)
            .and_then(|i| i.checked_add(100_000 + v.market_index))
            != Some(v.asset_id)
    {
        return Err("venue halted, unavailable or mismatched HIP-3 asset");
    }
    authenticate(
        &p.venue_key,
        &v.signature,
        &venue_message(genesis, height, burn),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use postfiat_types::VenueAdmission;

    #[test]
    fn signed_live_market_required_before_burn() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let mut g = Genesis::new("test");
        let mut burn = VaultBridgeBurnToRedeemOperation {
            owner: "alice".into(),
            issuer: "vault".into(),
            asset_id: "11".repeat(48),
            bucket_id: "22".repeat(48),
            amount_atoms: 9,
            epoch: 3,
            reserve_packet_hash: "33".repeat(48),
            destination_ref: "eth:recipient".into(),
            venue: None,
        };
        assert!(check_burn(&g, "pfETH", &burn, 7).is_err());
        g.shielded_funding = Some(ShieldedFundingPolicy {
            asset_id: burn.asset_id.clone(),
            association_key: [4; 32],
            venue_key: key.verifying_key().to_bytes(),
            dex: "test".into(),
            market: "ABC".into(),
        });
        assert!(check_burn(&g, "pfETH", &burn, 7).is_err());
        for (halt_trading, available, asset_id, ok) in [
            (true, true, 110003, false),
            (false, false, 110003, false),
            (false, true, 110002, false),
            (false, true, 110003, true),
        ] {
            burn.venue = Some(VenueAdmission {
                dex: "test".into(),
                market: "ABC".into(),
                dex_index: 1,
                market_index: 3,
                asset_id,
                halt_trading,
                available,
                signature: vec![],
            });
            let sig = key.sign(&venue_message(&g, 7, &burn));
            burn.venue.as_mut().unwrap().signature = sig.to_bytes().to_vec();
            assert_eq!(check_burn(&g, "pfETH", &burn, 7).is_ok(), ok);
            assert!(check_burn(&g, "pfETH", &burn, 8).is_err());
        }
        burn.venue.as_mut().unwrap().market = "OTHER".into();
        let sig = key.sign(&venue_message(&g, 7, &burn));
        burn.venue.as_mut().unwrap().signature = sig.to_bytes().to_vec();
        assert!(check_burn(&g, "pfETH", &burn, 7).is_err());
        burn.venue.as_mut().unwrap().market = "ABC".into();
        let sig = key.sign(&venue_message(&g, 7, &burn));
        burn.venue.as_mut().unwrap().signature = sig.to_bytes().to_vec();
        burn.amount_atoms += 1;
        assert!(check_burn(&g, "pfETH", &burn, 7).is_err());
    }
}
