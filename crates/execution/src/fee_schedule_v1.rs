//! Integer translation of FeeScheduleV1.Schedule. Inputs are canonical wire
//! lengths and pre-transaction facts, never observed storage deltas.
use postfiat_types::*;
use TxFamily::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SigScheme {
    #[default]
    MlDsa65,
    MlDsa87,
    SlhDsaRoot,
    SlhDsaRootWithEveryday,
}

impl SigScheme {
    pub fn for_algorithm(algorithm: &str, approval: bool) -> Self {
        use postfiat_types::root_accounts::{EVERYDAY, ROOT, SUCCESSOR};
        if algorithm == ROOT.algorithm_id() || algorithm == SUCCESSOR.algorithm_id() {
            if approval {
                Self::SlhDsaRootWithEveryday
            } else {
                Self::SlhDsaRoot
            }
        } else if algorithm == EVERYDAY.algorithm_id() {
            Self::MlDsa87
        } else {
            // The envelope's allowed-scheme check rejects unknown algorithms.
            Self::MlDsa65
        }
    }

    pub fn fee(self) -> u64 {
        match self {
            Self::MlDsa65 => FEE_V1_ML_DSA_65_VERIFY_FEE_ATOMS,
            Self::MlDsa87 => FEE_V1_ML_DSA_87_VERIFY_FEE_ATOMS,
            Self::SlhDsaRoot => FEE_V1_SLH_DSA_VERIFY_FEE_ATOMS,
            Self::SlhDsaRootWithEveryday => {
                FEE_V1_SLH_DSA_VERIFY_FEE_ATOMS + FEE_V1_EVERYDAY_APPROVAL_FEE_ATOMS
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TxFamily {
    TransparentTransfer,
    FastPayCert,
    FastPayUnwrap,
    FastPayDeposit,
    FastLaneCertificate,
    FastSwapSettlement,
    Sp1Groth16Asset,
    NavCoinMint,
    OrchardNative,
    AssetOrchardSwap,
    AssetOrchardPrivateEgress,
    AssetOrchardPrivatePrimary,
    PqBiniusShielded,
    NftMint,
    NftOfferAccept,
    GovernanceQuorumBatch,
    GovernanceRelayedBatch,
}

#[derive(Clone, Copy, Debug)]
pub struct TxMetrics {
    pub family: TxFamily,
    pub sig_scheme: SigScheme,
    pub payload_bytes: u64,
    pub creates_new_account: bool,
    pub creation_reserve: u64,
    pub quorum_votes: u64,
    pub input_count: u64,
    pub output_count: u64,
    pub proof_count: u64,
    pub orchard_action_count: u64,
    pub governance_work: u64,
    pub amendment_count: u64,
    pub fastpay_pruning_active: bool,
    pub pq_multiplier_bps: u64,
}

impl TxMetrics {
    pub fn new(family: TxFamily, payload_bytes: u64) -> Self {
        Self {
            family,
            payload_bytes,
            sig_scheme: SigScheme::MlDsa65,
            creates_new_account: false,
            creation_reserve: 0,
            quorum_votes: 0,
            input_count: 0,
            output_count: 0,
            proof_count: 0,
            orchard_action_count: 0,
            governance_work: 0,
            amendment_count: 0,
            fastpay_pruning_active: false,
            pq_multiplier_bps: 10_000,
        }
    }
}

pub fn ceil_div_u64(n: u64, q: u64) -> u64 {
    if q == 0 {
        0
    } else {
        n.div_ceil(q)
    }
}

pub fn canonical_state_bytes(m: &TxMetrics) -> Option<u64> {
    Some(match m.family {
        TransparentTransfer => {
            if m.creates_new_account {
                256
            } else {
                0
            }
        }
        FastPayCert => 49_408,
        FastPayUnwrap => 41_472,
        FastPayDeposit | AssetOrchardPrivateEgress => 256,
        FastLaneCertificate => 0,
        FastSwapSettlement => 9_472,
        Sp1Groth16Asset => m.proof_count.max(1).checked_mul(5_120)?,
        NavCoinMint | AssetOrchardSwap | AssetOrchardPrivatePrimary => 4_096,
        OrchardNative => m.orchard_action_count.max(1).checked_mul(2_048)?,
        PqBiniusShielded => 2_048,
        NftMint => 1_024,
        NftOfferAccept => 0,
        GovernanceQuorumBatch | GovernanceRelayedBatch => {
            m.amendment_count.max(1).checked_mul(23_296)?
        }
    })
}

/// None indicates a consensus arithmetic overflow. All intermediate sums
/// are bounded by a small constant times u64::MAX and fit in u128.
pub fn minimum_fee_v1(m: &TxMetrics) -> Option<u64> {
    let b = u128::from(ceil_div_u64(m.payload_bytes, FEE_V1_PAYLOAD_BYTE_QUANTUM));
    let s = u128::from(ceil_div_u64(
        canonical_state_bytes(m)?,
        FEE_V1_STATE_BYTE_QUANTUM,
    ));
    let v = u128::from(m.sig_scheme.fee());
    let reserve = u128::from(m.creation_reserve);
    let base = u128::from(FEE_V1_BASE_TX_FEE_ATOMS);
    let votes = u128::from(m.quorum_votes) * u128::from(FEE_V1_FASTPAY_VOTE_VERIFY_FEE_ATOMS);
    let fee = match m.family {
        TransparentTransfer => base.max(b + v + s + reserve),
        FastPayCert | FastPayUnwrap => {
            let new = if m.family == FastPayCert {
                m.output_count.saturating_sub(m.input_count)
            } else {
                0
            };
            let state = if m.fastpay_pruning_active {
                u128::from(FEE_V1_FASTPAY_PRUNABLE_STATE_FEE_ATOMS)
            } else {
                s
            };
            u128::from(FEE_V1_FASTPAY_BASE_FEE_ATOMS)
                + b
                + votes
                + state
                + u128::from(m.input_count) * u128::from(FEE_V1_FASTPAY_INPUT_FEE_ATOMS)
                + u128::from(new) * u128::from(FEE_V1_FASTPAY_NEW_OBJECT_FEE_ATOMS)
        }
        FastPayDeposit => u128::from(FEE_V1_FASTPAY_DEPOSIT_MIN_FEE_ATOMS).max(b + v + reserve),
        FastLaneCertificate => base + b + votes + v + reserve,
        FastSwapSettlement => u128::from(FEE_V1_FASTSWAP_SETTLEMENT_MIN_FEE_ATOMS)
            .max(b + votes + u128::from(FEE_V1_FASTSWAP_EXEC_SURCHARGE_ATOMS) + s),
        Sp1Groth16Asset => {
            b + v
                + s
                + reserve
                + u128::from(FEE_V1_SP1_GROTH16_VERIFY_FEE_ATOMS) * u128::from(m.proof_count.max(1))
        }
        NavCoinMint => b + v + s + reserve + u128::from(FEE_V1_NAV_MINT_WORK_FEE_ATOMS),
        OrchardNative => {
            let proof = u128::from(FEE_V1_ORCHARD_ACTION_PROOF_FEE_ATOMS)
                * u128::from(m.orchard_action_count);
            b + s + reserve + proof.max(u128::from(FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS))
        }
        AssetOrchardSwap | AssetOrchardPrivateEgress | AssetOrchardPrivatePrimary => {
            let min = if m.family == AssetOrchardPrivatePrimary {
                2
            } else {
                1
            };
            b + s
                + u128::from(FEE_V1_ASSET_ORCHARD_PROOF_FEE_ATOMS)
                    * u128::from(m.proof_count.max(min))
        }
        PqBiniusShielded => {
            b + s
                + reserve
                + (u128::from(FEE_V1_PQ_BINIUS_PROOF_FEE_ATOMS)
                    * u128::from(m.pq_multiplier_bps.max(10_000)))
                .div_ceil(10_000)
        }
        NftMint => b + v + s + reserve + u128::from(FEE_V1_NFT_MINT_WORK_FEE_ATOMS),
        NftOfferAccept => b + v + s + u128::from(FEE_V1_NFT_OFFER_ACCEPT_WORK_FEE_ATOMS),
        GovernanceQuorumBatch => 0,
        GovernanceRelayedBatch => base.max(b + s + u128::from(m.governance_work)),
    };
    fee.try_into().ok()
}

pub fn tx_proof_units_v1(m: &TxMetrics) -> Option<u64> {
    let (units, count) = match m.family {
        Sp1Groth16Asset => (FEE_V1_SP1_GROTH16_PROOF_UNITS, m.proof_count.max(1)),
        AssetOrchardSwap | AssetOrchardPrivateEgress => {
            (FEE_V1_ASSET_ORCHARD_PROOF_UNITS, m.proof_count.max(1))
        }
        AssetOrchardPrivatePrimary => (FEE_V1_ASSET_ORCHARD_PROOF_UNITS, m.proof_count.max(2)),
        OrchardNative => {
            let units = FEE_V1_ORCHARD_ACTION_PROOF_UNITS.checked_mul(m.orchard_action_count)?;
            return Some(units.max(FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_UNITS));
        }
        PqBiniusShielded => (FEE_V1_PQ_BINIUS_PROOF_UNITS, m.proof_count.max(1)),
        TransparentTransfer
        | FastPayCert
        | FastPayUnwrap
        | FastPayDeposit
        | FastLaneCertificate
        | FastSwapSettlement
        | NavCoinMint
        | NftMint
        | NftOfferAccept
        | GovernanceQuorumBatch
        | GovernanceRelayedBatch => return Some(0),
    };
    units.checked_mul(count)
}

/// Only a fee key whose address matches the funded account may sponsor
/// submissions. Preserve the legacy address even on a root-profile chain.
pub fn fee_payer_witness(
    hash: Option<root_accounts::ChainHash>,
    payer: &Account,
    public_key_hex: &str,
    signature_hex: &str,
) -> Result<(Vec<u8>, Vec<u8>), &'static str> {
    use postfiat_crypto_provider::{
        bytes_to_hex, hex_to_bytes, ML_DSA_65_PUBLIC_KEY_BYTES, ML_DSA_65_SIGNATURE_BYTES,
    };
    let key = hex_to_bytes(public_key_hex).map_err(|_| "bad_public_key")?;
    let signature = hex_to_bytes(signature_hex).map_err(|_| "bad_signature")?;
    if key.len() != ML_DSA_65_PUBLIC_KEY_BYTES
        || signature.len() != ML_DSA_65_SIGNATURE_BYTES
        || bytes_to_hex(&key) != public_key_hex
        || bytes_to_hex(&signature) != signature_hex
        || payer.root_authority.is_some()
        || (fee_payer_address_v1(None, &key) != payer.address
            && fee_payer_address_v1(hash, &key) != payer.address)
        || payer
            .public_key_hex
            .as_ref()
            .is_some_and(|k| k != public_key_hex)
    {
        return Err("sender_mismatch");
    }
    Ok((key, signature))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_surcharges() {
        use postfiat_types::root_accounts::{EVERYDAY, ROOT, SUCCESSOR};
        for (scheme, approval, fee) in [
            ("ML-DSA-65", false, 0),
            (EVERYDAY.algorithm_id(), false, 10),
            (ROOT.algorithm_id(), false, 128),
            (SUCCESSOR.algorithm_id(), false, 128),
            (ROOT.algorithm_id(), true, 129),
        ] {
            let sig_scheme = SigScheme::for_algorithm(scheme, approval);
            assert_eq!(sig_scheme.fee(), fee);
            let m = TxMetrics {
                sig_scheme,
                ..TxMetrics::new(TransparentTransfer, 513)
            };
            assert_eq!(minimum_fee_v1(&m), Some(2 + fee));
        }
    }

    #[test]
    fn calibrated_fixture_floors() {
        for (family, bytes, votes, fee) in [
            (FastPayCert, 66_973, 5, 257),
            (FastPayUnwrap, 61_836, 5, 247),
            (FastPayCert, 178_635, 17, 667),
            (FastPayUnwrap, 173_498, 17, 657),
        ] {
            let m = TxMetrics {
                quorum_votes: votes,
                input_count: 1,
                output_count: u64::from(family == FastPayCert),
                fastpay_pruning_active: true,
                ..TxMetrics::new(family, bytes)
            };
            assert_eq!(minimum_fee_v1(&m), Some(fee));
            assert_eq!(tx_proof_units_v1(&m), Some(0));
        }
        for (actions, bytes, fee, units) in [
            (1, 12_452, 14_033, 325),
            (2, 18_929, 14_053, 325),
            (3, 0, 18_024, 375),
            (8, 57_791, 48_177, 1_000),
        ] {
            let m = TxMetrics {
                orchard_action_count: actions,
                ..TxMetrics::new(OrchardNative, bytes)
            };
            assert_eq!(minimum_fee_v1(&m), Some(fee));
            assert_eq!(tx_proof_units_v1(&m), Some(units));
        }
        for (family, bytes, proofs, fee, units) in [
            (AssetOrchardPrivatePrimary, 35_167, 2, 84_085, 2_100),
            (AssetOrchardPrivatePrimary, 35_159, 2, 84_085, 2_100),
            (AssetOrchardPrivateEgress, 0, 2, 84_001, 2_100),
            (PqBiniusShielded, 199_455, 1, 4_898, 250),
        ] {
            let m = TxMetrics {
                proof_count: proofs,
                ..TxMetrics::new(family, bytes)
            };
            assert_eq!(minimum_fee_v1(&m), Some(fee));
            assert_eq!(tx_proof_units_v1(&m), Some(units));
        }
    }

    #[test]
    fn checked_boundaries() {
        assert_eq!(ceil_div_u64(9, 0), 0);
        assert_eq!(ceil_div_u64(u64::MAX, 2), 1 << 63);
        let mut m = TxMetrics::new(AssetOrchardPrivatePrimary, 0);
        assert_eq!(minimum_fee_v1(&m), Some(84_016));
        assert_eq!(tx_proof_units_v1(&m), Some(2_100));
        m.proof_count = u64::MAX;
        assert_eq!(minimum_fee_v1(&m), None);
        assert_eq!(tx_proof_units_v1(&m), None);
        m.family = OrchardNative;
        m.orchard_action_count = u64::MAX;
        assert_eq!(minimum_fee_v1(&m), None);
        assert_eq!(tx_proof_units_v1(&m), None);
        m.family = Sp1Groth16Asset;
        assert_eq!(canonical_state_bytes(&m), None);
        m.family = GovernanceRelayedBatch;
        m.governance_work = 129;
        assert_eq!(minimum_fee_v1(&m), Some(220));
        m.governance_work = u64::MAX;
        assert_eq!(minimum_fee_v1(&m), None);
    }
}
