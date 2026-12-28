#[path = "../../../benchmarks/fee-sizing/measure.rs"]
mod fee_measure;

#[test]
#[ignore = "opt-in fee sizing"]
fn empirical_fee_fastswap() {
    use postfiat_crypto_provider::ml_dsa_65_sign_with_context_seed as sign;

    let mut f = fixture();
    // These signatures are JSON byte arrays. Pin randomness so even decimal
    // digit counts and the two certificate digests are reproducible.
    let message = f.signed.intent.canonical_bytes().unwrap();
    for (auth, key) in [
        (&mut f.signed.authorization_0, &f.owner_0_private_key),
        (&mut f.signed.authorization_1, &f.owner_1_private_key),
    ] {
        auth.signature = sign(key, &message, FASTSWAP_INTENT_CONTEXT_V1, &[1; 32]).unwrap();
    }
    let prepared = validate_fastswap_admission(&f.base, &f.signed, 110).unwrap();
    let certificate = |phase, justification_digest| {
        let votes = (0..5).map(|i| {
            let mut vote = FastSwapVoteV1 {
                domain: f.committee.domain.clone(),
                swap_id: prepared.swap_id,
                phase,
                round: 0,
                decision: Some(FastSwapDecisionV1::Confirm),
                justification_digest,
                effects_digest: prepared.effects.digest().unwrap(),
                receipt_digest: None,
                validator_id: format!("validator-{i}"),
                signature: Vec::new(),
            };
            vote.signature = sign(
                &f.validator_keys[i],
                &vote.signing_bytes().unwrap(),
                FASTSWAP_VOTE_CONTEXT_V1,
                &[2; 32],
            )
            .unwrap();
            vote
        });
        aggregate_fastswap_votes(&f.committee, votes, phase).unwrap()
    };
    let lock = certificate(FastSwapPhaseV1::Precommit, None);
    let decision = certificate(FastSwapPhaseV1::Commit, Some(lock.digest().unwrap()));
    let dir = tempfile::tempdir().unwrap();
    // validate_party_inputs requires a positive integer burn from each party.
    assert_eq!(prepared.effects.fee_burns[0].amount_atoms, 2);
    fee_measure::measure(
        "fastswap",
        serde_json::to_vec(&(&f.signed, &lock, &decision))
            .unwrap()
            .len(),
        2,
        |i| {
            FastSwapValidatorServiceV1::from_parts(
                &dir.path().join(i.to_string()),
                f.base.clone(),
                f.committee.clone(),
                "validator-5".into(),
                f.validator_keys[5].clone(),
                110,
            )
            .unwrap()
        },
        |validator| {
            let vote = validator
                .catch_up_confirm(&lock, &decision, &f.signed)
                .unwrap();
            assert_eq!(vote.phase, FastSwapPhaseV1::Effects);
            assert_eq!(
                validator.state.swaps[&prepared.swap_id].status,
                FastSwapLocalStatusV1::Applied
            );
        },
        // FastLane state has structured map keys, which JSON cannot encode.
        |validator| serde_cbor::to_vec(&validator.state).unwrap().len(),
    );
}
