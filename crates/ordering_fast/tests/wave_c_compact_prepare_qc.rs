use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, ML_DSA_65_ALGORITHM,
};
use postfiat_ordering_fast::{
    certify_consensus_v2_votes, consensus_v2_domain, consensus_v2_vote_signing_bytes,
    verify_consensus_v2_qc, ConsensusV2Validator, ConsensusV2ValidatorSet,
    CONSENSUS_V2_VOTE_CONTEXT,
};
use postfiat_types::{
    CertificateVotes, ConsensusV2Phase, ConsensusV2Round, ConsensusV2Signature, ConsensusV2Vote,
    CONSENSUS_V2_VOTE_SCHEMA,
};

#[test]
#[ignore = "local release timing"]
fn wave_c_compact_prepare_qc() {
    let keys = (1..=4)
        .map(|seed| ml_dsa_65_keygen_from_seed(&[seed; 32]))
        .collect::<Vec<_>>();
    let committee = keys
        .iter()
        .enumerate()
        .map(|(index, key)| ConsensusV2Validator {
            validator_id: format!("validator-{index}"),
            public_key_hex: bytes_to_hex(&key.public_key),
        })
        .collect();
    let mut validators = ConsensusV2ValidatorSet::try_new(committee).unwrap();
    validators.compact_vote_activation_height = Some(1);
    let domain = consensus_v2_domain(
        "postfiat-consensus-v2-test",
        "ab".repeat(48),
        2,
        7,
        &validators,
    );
    let round = ConsensusV2Round { height: 1, view: 0 };
    let phase = ConsensusV2Phase::Prepare;
    let votes = validators
        .validators
        .iter()
        .zip(&keys)
        .take(validators.quorum)
        .map(|(validator, key)| {
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase,
                block: None,
                validator: validator.validator_id.clone(),
                signature: ConsensusV2Signature {
                    algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                    signer: validator.validator_id.clone(),
                    public_key_hex: validator.public_key_hex.clone(),
                    signature_hex: "00".to_string(),
                },
            };
            let message = consensus_v2_vote_signing_bytes(&vote).unwrap();
            vote.signature.signature_hex = bytes_to_hex(
                &ml_dsa_65_sign_with_context(&key.private_key, &message, CONSENSUS_V2_VOTE_CONTEXT)
                    .unwrap(),
            );
            vote
        })
        .collect();
    let qc = certify_consensus_v2_votes(&domain, &validators, round, phase, None, votes).unwrap();
    assert!(matches!(qc.votes, CertificateVotes::Compact { .. }));
    assert_eq!(qc.votes.len(), 3);
    verify_consensus_v2_qc(&domain, &validators, &qc).unwrap();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        verify_consensus_v2_qc(&domain, &validators, std::hint::black_box(&qc)).unwrap();
    }
    eprintln!(
        "compact_prepare_qc n=1000 total_ns={}",
        start.elapsed().as_nanos()
    );
}
