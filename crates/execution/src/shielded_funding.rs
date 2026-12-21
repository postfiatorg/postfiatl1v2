//! Authenticated inputs for the funded private exit. Validators do not call
//! a mutable venue API during replay.
use ed25519_dalek::{Signature, VerifyingKey};
use postfiat_types::{
    AssetOrchardPrivateEgressActionPayload, AssociationProof, Genesis, ShieldedFundingPolicy,
    VaultBridgeBurnToRedeemOperation,
};

// The signed devnet-2 prefix predates funding observers. Pin its entire
// genesis domain, not just the reusable chain name or unrelated Orchard flags.
const DEVNET2_GENESIS_HASH: &str =
    "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9";
const DEVNET2_LAST_PRE_FUNDING_HEIGHT: u64 = 2259;

fn policy<'a>(
    genesis: &'a Genesis,
    code: &str,
    asset: &str,
    height: u64,
) -> Result<Option<&'a ShieldedFundingPolicy>, &'static str> {
    match &genesis.shielded_funding {
        Some(p) if p.asset_id == asset => {
            if p.venue_key == p.association_key {
                return Err("venue and association signers must differ");
            }
            if p.dex.is_empty() || p.market.is_empty() {
                return Err("missing funding venue");
            }
            Ok(Some(p))
        }
        _ if !code.eq_ignore_ascii_case("pfeth") => Ok(None),
        None if (1..=DEVNET2_LAST_PRE_FUNDING_HEIGHT).contains(&height)
            && crate::genesis_hash(genesis) == DEVNET2_GENESIS_HASH =>
        {
            Ok(None)
        }
        _ => Err("pfETH funding not configured"),
    }
}

/// A correctly encoded observation may have been signed for a different
/// height or root. Verification alone cannot distinguish that from forgery.
pub const STALE_OR_INVALID_OBSERVATION: &str = "stale or invalid observation";

fn authenticate(key: &[u8; 32], signature: &[u8], message: &[u8]) -> Result<(), &'static str> {
    let key = VerifyingKey::from_bytes(key).map_err(|_| "bad observer")?;
    let signature = Signature::from_slice(signature).map_err(|_| "bad observer signature")?;
    key.verify_strict(message, &signature)
        .map_err(|_| STALE_OR_INVALID_OBSERVATION)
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
    let Some(p) = policy(genesis, code, &exit.asset_id, height)? else {
        return if genesis.shielded_funding.is_none()
            && exit.association.is_none()
            && exit.policy_id != "shielded-funding.v1"
        {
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
    let Some(p) = policy(genesis, code, &burn.asset_id, height)? else {
        return if burn.venue.is_some() {
            Err("unknown venue route")
        } else {
            Ok(())
        };
    };
    let v = burn.venue.as_ref().ok_or("missing venue admission")?;
    if v.dex != p.dex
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
        let mut archived = Genesis::new_with_validator_count("postfiat-wan-devnet-2", 6);
        archived.consensus_v2_activation_height = Some(1);
        let new = Genesis::for_new_chain(&archived.chain_id, 6);
        for height in [972, 989, 990, 2259] {
            assert_eq!(check_burn(&archived, "PFETH", &burn, height), Ok(()));
            assert!(check_burn(&new, "PFETH", &burn, height).is_err());
        }
        assert!(check_burn(&archived, "pfETH", &burn, 2260).is_err());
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
            assert_eq!(
                check_burn(&archived, "PFETH", &burn, 972),
                Err("unknown venue route")
            );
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
