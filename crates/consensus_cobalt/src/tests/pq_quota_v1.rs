use super::*;
use postfiat_types::pq_proof_quota::*;
#[test]
fn signed_kind_domain_and_ranges() {
    let cfg = EssentialSubsetConfig::all_of(vec!["v".into()]);
    for (chain, hash) in [
        (
            postfiat_types::PQ_REHEARSAL_CHAIN_ID,
            postfiat_types::PQ_REHEARSAL_GENESIS_HASH,
        ),
        (
            postfiat_types::PQ_DEVNET_CHAIN_ID,
            postfiat_types::PQ_DEVNET_GENESIS_HASH,
        ),
    ] {
        let domain = CobaltDomain {
            chain_id: chain.into(),
            genesis_hash: hash.into(),
            protocol_version: 1,
        };
        for (kind, value, bad) in [
            (GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT, 164, [0, 0]),
            (
                GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT,
                200,
                [0, 0],
            ),
            (GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1, 16, [0, 17]),
            (
                GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1,
                4096,
                [255, 4097],
            ),
        ] {
            let ratify = |d: &CobaltDomain, v| {
                ratify_governance_amendment(d, &cfg, kind, v, cfg.validators.clone())
            };
            let mut a = ratify(&domain, value).unwrap();
            verify_governance_amendment(&domain, &a).unwrap();
            a.paused = true;
            assert_eq!(
                verify_governance_amendment(&domain, &a).unwrap_err(),
                "pq_governance_lifecycle"
            );
            for v in bad {
                assert_eq!(ratify(&domain, v).unwrap_err(), "pq_governance_range");
            }
            let foreign = CobaltDomain {
                genesis_hash: "ab".repeat(48),
                ..domain.clone()
            };
            assert_eq!(ratify(&foreign, value).unwrap_err(), "pq_governance_domain");
        }
    }
}
