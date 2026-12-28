use crate::quorum::{
    self, BridgeAttestationCommittee, BridgeChainDomain, BridgeQuorumError, BridgeQuorumPolicy,
};
use postfiat_types::{
    BridgeCodecError, BridgeOpaqueHash48, EthereumCheckpointCertificateV1,
    EthereumFinalizedCheckpointV1, FastSwapCommitteeV1, ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EthereumCheckpointVerificationError {
    Codec(BridgeCodecError),
    CommitteeMismatch,
    BelowQuorum,
    UnknownValidator,
    InvalidVoteSignature,
}

impl From<BridgeCodecError> for EthereumCheckpointVerificationError {
    fn from(value: BridgeCodecError) -> Self {
        Self::Codec(value)
    }
}

pub fn verify_ethereum_checkpoint_certificate<'a>(
    committee: &FastSwapCommitteeV1,
    certificate: &'a EthereumCheckpointCertificateV1,
) -> Result<
    (&'a EthereumFinalizedCheckpointV1, BridgeOpaqueHash48),
    EthereumCheckpointVerificationError,
> {
    committee.validate()?;
    verify_native(
        &committee.into(),
        &committee.domain.chain,
        committee.domain.committee_epoch,
        certificate,
    )
}

impl From<BridgeQuorumError> for EthereumCheckpointVerificationError {
    fn from(error: BridgeQuorumError) -> Self {
        use BridgeQuorumError as E;
        match error {
            E::InvalidPolicy | E::InvalidRoster | E::ConcentrationExceeded => {
                Self::Codec(BridgeCodecError::NonCanonical("bridge committee"))
            }
            E::RootMismatch => Self::CommitteeMismatch,
            E::DuplicateSigner => Self::Codec(BridgeCodecError::NonCanonical(
                "ethereum checkpoint vote order",
            )),
            E::UnknownSigner => Self::UnknownValidator,
            E::InvalidSignature => Self::InvalidVoteSignature,
            E::PowerOverflow => {
                Self::Codec(BridgeCodecError::NonCanonical("bridge power overflow"))
            }
            E::BelowQuorum => Self::BelowQuorum,
        }
    }
}

pub fn verify_weighted_ethereum_checkpoint_certificate<'a>(
    committee: &BridgeAttestationCommittee<'_>,
    domain: &BridgeChainDomain,
    epoch: u64,
    certificate: &'a EthereumCheckpointCertificateV1,
) -> Result<
    (&'a EthereumFinalizedCheckpointV1, BridgeOpaqueHash48),
    EthereumCheckpointVerificationError,
> {
    if committee.schema_version != 2 || committee.quorum_policy != BridgeQuorumPolicy::ETHEREUM {
        return Err(BridgeQuorumError::InvalidPolicy.into());
    }
    verify_native(committee, domain, epoch, certificate)
}

fn verify_native<'a>(
    committee: &BridgeAttestationCommittee<'_>,
    domain: &BridgeChainDomain,
    epoch: u64,
    certificate: &'a EthereumCheckpointCertificateV1,
) -> Result<
    (&'a EthereumFinalizedCheckpointV1, BridgeOpaqueHash48),
    EthereumCheckpointVerificationError,
> {
    let scheme = quorum::ethereum_scheme(committee.signature_scheme_tag)?;
    certificate.validate_canonical_order()?;
    let checkpoint = &certificate.checkpoint;
    if &checkpoint.pftl_domain != domain || checkpoint.authority_epoch != epoch {
        return Err(EthereumCheckpointVerificationError::CommitteeMismatch);
    }
    quorum::verify_bridge_checkpoint_certificate(
        committee,
        checkpoint.committee_root,
        &certificate.votes,
        |vote| vote.validator_id.as_bytes(),
        |vote, key| {
            vote.signing_bytes(checkpoint).is_ok_and(|bytes| {
                postfiat_crypto_provider::signature::verify(
                    scheme,
                    key,
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &bytes,
                    &vote.signature,
                )
                .is_ok()
            })
        },
    )?;
    Ok((checkpoint, checkpoint.digest()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{
        ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context_seed, MlDsa65KeyPair,
    };
    use postfiat_types::{
        EthereumCheckpointVoteV1, FastSwapChainDomainV1, FastSwapCommitteeDomainV1,
        FastSwapCommitteeRootV1, FastSwapValidatorV1, FASTSWAP_SCHEMA_VERSION_V1,
    };

    fn committee() -> (FastSwapCommitteeV1, Vec<MlDsa65KeyPair>) {
        let keys = (0_u8..4)
            .map(|index| ml_dsa_65_keygen_from_seed(&[index + 1; 32]))
            .collect::<Vec<_>>();
        let validators = keys
            .iter()
            .enumerate()
            .map(|(index, key)| FastSwapValidatorV1 {
                validator_id: format!("validator-{index}"),
                public_key: key.public_key.clone(),
            })
            .collect::<Vec<_>>();
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: "postfiat-checkpoint-test".to_string(),
                    genesis_hash: BridgeOpaqueHash48([0x11; 48]),
                    protocol_version: 1,
                },
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 7,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: 4,
                quorum: 3,
            },
            validators,
        };
        committee.domain.committee_root = committee.computed_root().expect("committee root");
        (committee, keys)
    }

    fn checkpoint(committee: &FastSwapCommitteeV1) -> EthereumFinalizedCheckpointV1 {
        EthereumFinalizedCheckpointV1 {
            schema_version: postfiat_types::ETHEREUM_CHECKPOINT_SCHEMA_V1,
            pftl_domain: committee.domain.chain.clone(),
            route_id: "pftl-uniswap-a651".to_string(),
            route_config_digest: BridgeOpaqueHash48([0x22; 48]),
            ethereum_chain_id: 1,
            block_number: 100,
            block_hash: [0x33; 32],
            receipts_root: [0x44; 32],
            observed_head_number: 112,
            minimum_confirmations: 12,
            authority_epoch: committee.domain.committee_epoch,
            committee_root: committee.domain.committee_root,
            handoff_controller: [0x55; 20],
            wrapped_navcoin_token: [0x66; 20],
            handoff_controller_code_hash: [0x77; 32],
            wrapped_navcoin_code_hash: [0x88; 32],
        }
    }

    fn signed_certificate(
        committee: &FastSwapCommitteeV1,
        keys: &[MlDsa65KeyPair],
        signer_count: usize,
    ) -> EthereumCheckpointCertificateV1 {
        signed_certificate_for_checkpoint(keys, checkpoint(committee), signer_count)
    }

    fn signed_certificate_for_checkpoint(
        keys: &[MlDsa65KeyPair],
        checkpoint: EthereumFinalizedCheckpointV1,
        signer_count: usize,
    ) -> EthereumCheckpointCertificateV1 {
        let votes = keys
            .iter()
            .enumerate()
            .take(signer_count)
            .map(|(index, key)| {
                let mut vote = EthereumCheckpointVoteV1 {
                    validator_id: format!("validator-{index}"),
                    signature: vec![1],
                };
                vote.signature = ml_dsa_65_sign_with_context_seed(
                    &key.private_key,
                    &vote.signing_bytes(&checkpoint).expect("vote bytes"),
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &[0x90 + u8::try_from(index).expect("test index"); 32],
                )
                .expect("checkpoint vote");
                vote
            })
            .collect();
        EthereumCheckpointCertificateV1 { checkpoint, votes }
    }

    #[test]
    fn verifies_distinct_exact_committee_quorum_and_field_binding() {
        let (committee, keys) = committee();
        let certificate = signed_certificate(&committee, &keys, 3);

        let (verified, digest) =
            verify_ethereum_checkpoint_certificate(&committee, &certificate).expect("certificate");

        assert_eq!(verified, &certificate.checkpoint);
        assert_eq!(digest, certificate.checkpoint.digest().expect("digest"));

        let under_quorum = signed_certificate(&committee, &keys, 2);
        assert_eq!(
            verify_ethereum_checkpoint_certificate(&committee, &under_quorum),
            Err(EthereumCheckpointVerificationError::BelowQuorum)
        );

        let mut duplicate = certificate.clone();
        duplicate.votes[1].validator_id = duplicate.votes[0].validator_id.clone();
        assert!(matches!(
            verify_ethereum_checkpoint_certificate(&committee, &duplicate),
            Err(EthereumCheckpointVerificationError::Codec(
                BridgeCodecError::NonCanonical("ethereum checkpoint vote order")
            ))
        ));

        let mut altered = certificate.clone();
        altered.checkpoint.receipts_root[0] ^= 1;
        assert_eq!(
            verify_ethereum_checkpoint_certificate(&committee, &altered),
            Err(EthereumCheckpointVerificationError::InvalidVoteSignature)
        );

        let mut wrong_epoch = certificate;
        wrong_epoch.checkpoint.authority_epoch += 1;
        assert_eq!(
            verify_ethereum_checkpoint_certificate(&committee, &wrong_epoch),
            Err(EthereumCheckpointVerificationError::CommitteeMismatch)
        );
    }

    #[test]
    fn rejects_partitioned_alternate_checkpoint_and_unvoted_reorg() {
        let (committee, keys) = committee();
        let canonical = checkpoint(&committee);

        let mut partitioned_alternate = canonical.clone();
        partitioned_alternate.block_hash[0] ^= 1;
        partitioned_alternate.receipts_root[0] ^= 1;
        let minority_certificate =
            signed_certificate_for_checkpoint(&keys, partitioned_alternate, 2);
        assert_eq!(
            verify_ethereum_checkpoint_certificate(&committee, &minority_certificate),
            Err(EthereumCheckpointVerificationError::BelowQuorum)
        );

        let mut unvoted_reorg = signed_certificate_for_checkpoint(&keys, canonical, 3);
        unvoted_reorg.checkpoint.block_hash[0] ^= 1;
        unvoted_reorg.checkpoint.receipts_root[0] ^= 1;
        assert_eq!(
            verify_ethereum_checkpoint_certificate(&committee, &unvoted_reorg),
            Err(EthereumCheckpointVerificationError::InvalidVoteSignature)
        );
    }
    // Frozen V1 vote checks after committee admission, independent of the shared verifier.
    fn legacy_verify_votes<'a>(
        committee: &FastSwapCommitteeV1,
        certificate: &'a EthereumCheckpointCertificateV1,
    ) -> Result<
        (&'a EthereumFinalizedCheckpointV1, BridgeOpaqueHash48),
        EthereumCheckpointVerificationError,
    > {
        certificate.validate_canonical_order()?;
        let checkpoint = &certificate.checkpoint;
        if checkpoint.pftl_domain != committee.domain.chain
            || checkpoint.authority_epoch != committee.domain.committee_epoch
            || checkpoint.committee_root != committee.domain.committee_root
        {
            return Err(EthereumCheckpointVerificationError::CommitteeMismatch);
        }
        if certificate.votes.len() < usize::from(committee.domain.quorum) {
            return Err(EthereumCheckpointVerificationError::BelowQuorum);
        }
        for vote in &certificate.votes {
            let validator = committee
                .validators
                .iter()
                .find(|validator| validator.validator_id == vote.validator_id)
                .ok_or(EthereumCheckpointVerificationError::UnknownValidator)?;
            if !committee.verify_member_signature(
                &validator.public_key,
                &vote.signing_bytes(checkpoint)?,
                &vote.signature,
                ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
            ) {
                return Err(EthereumCheckpointVerificationError::InvalidVoteSignature);
            }
        }
        Ok((checkpoint, checkpoint.digest()?))
    }

    #[test]
    fn q01_v1_differential_all_sizes_and_vote_counts() {
        use EthereumCheckpointVerificationError as E;
        let keys = (1..=64)
            .map(|i| ml_dsa_65_keygen_from_seed(&[i; 32]))
            .collect::<Vec<_>>();
        std::thread::scope(|scope| {
            for shard in 0..8 {
                let keys = &keys;
                scope.spawn(move || {
                    let (mut source, _) = committee();
                    for n in (4 + shard..=64).step_by(8) {
                        source.validators = keys[..n]
                            .iter()
                            .enumerate()
                            .map(|(i, key)| FastSwapValidatorV1 {
                                validator_id: format!("validator-{i:02}"),
                                public_key: key.public_key.clone(),
                            })
                            .collect();
                        source.domain.validator_count = n as u16;
                        let threshold = 2 * n / 3 + 1;
                        source.domain.quorum = threshold as u16;
                        source.domain.committee_root = source.computed_root().unwrap();
                        let checkpoint = checkpoint(&source);
                        let digest = checkpoint.digest().unwrap();
                        let mut cert = EthereumCheckpointCertificateV1 {
                            checkpoint,
                            votes: vec![],
                        };
                        let bridge = BridgeAttestationCommittee::from(&source);
                        let verify = |cert: &EthereumCheckpointCertificateV1| {
                            let public = verify_ethereum_checkpoint_certificate(&source, cert);
                            // FastSwap now caps compact committees at 25. The shared
                            // bridge verifier still covers every V1 roster through 64.
                            let actual = if n > postfiat_types::FASTSWAP_MAX_VALIDATORS {
                                assert_eq!(
                                    public,
                                    Err(E::Codec(BridgeCodecError::NonCanonical(
                                        "committee quorum"
                                    ))),
                                    "n={n} k={}",
                                    cert.votes.len()
                                );
                                verify_native(
                                    &bridge,
                                    &source.domain.chain,
                                    source.domain.committee_epoch,
                                    cert,
                                )
                            } else {
                                source.validate().unwrap();
                                public
                            };
                            assert_eq!(
                                actual,
                                legacy_verify_votes(&source, cert),
                                "n={n} k={}",
                                cert.votes.len()
                            );
                            actual.map(|(_, d)| d)
                        };
                        assert_eq!(
                            verify(&cert),
                            Err(E::Codec(BridgeCodecError::LengthExceeded(
                                "ethereum checkpoint votes"
                            )))
                        );
                        for (i, key) in keys[..n].iter().enumerate() {
                            let mut vote = EthereumCheckpointVoteV1 {
                                validator_id: source.validators[i].validator_id.clone(),
                                signature: vec![],
                            };
                            vote.signature = ml_dsa_65_sign_with_context_seed(
                                &key.private_key,
                                &vote.signing_bytes(&cert.checkpoint).unwrap(),
                                ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                                &[42; 32],
                            )
                            .unwrap();
                            cert.votes.push(vote);
                            let expected = if i + 1 < threshold {
                                Err(E::BelowQuorum)
                            } else {
                                Ok(digest)
                            };
                            assert_eq!(verify(&cert), expected, "n={n} k={}", i + 1);
                        }
                        let order = Err(E::Codec(BridgeCodecError::NonCanonical(
                            "ethereum checkpoint vote order",
                        )));
                        cert.votes.swap(0, 1);
                        assert_eq!(verify(&cert), order);
                        cert.votes.swap(0, 1);
                        cert.votes[n - 1].signature[0] ^= 1;
                        assert_eq!(verify(&cert), Err(E::InvalidVoteSignature));
                        cert.votes[n - 1].validator_id = "zzz".into();
                        assert_eq!(verify(&cert), Err(E::UnknownValidator));
                        cert.votes[1] = cert.votes[0].clone();
                        assert_eq!(verify(&cert), order);
                        cert.votes.truncate(1);
                        cert.votes[0].validator_id = "unknown".into();
                        assert_eq!(verify(&cert), Err(E::BelowQuorum));
                    }
                });
            }
        });
    }
}
