//! Deterministic, bounded PFSH03 proof verification. Ledger rules run in the caller.
use pft_binius_shielded::{binius_pcs, field, wire::ShieldedTx};
pub use pft_binius_shielded::{
    circuit::PaymentStatement, shake256::MerkleTree24, wire::W1_ARCHIVAL_BUDGET_BYTES,
};

pub enum VerificationContext {
    StandaloneFixture,
}

#[derive(Debug, PartialEq, Eq)]
pub enum VerifyError {
    Encoding,
    InvalidPublicFlow,
    InvalidProof,
}

/// Warm the immutable field tables before validating the fixture chain.
pub fn initialize() {
    field::k_tables();
    binius_pcs::verifier_row_layout();
}

pub fn verify_payment(
    bytes: &[u8],
    context: VerificationContext,
) -> Result<PaymentStatement, VerifyError> {
    let tx = ShieldedTx::from_bytes(bytes).map_err(|_| VerifyError::Encoding)?;
    tx.check_public_flows()
        .map_err(|_| VerifyError::InvalidPublicFlow)?;
    let statement = match context {
        VerificationContext::StandaloneFixture => tx.statement(),
    };
    if tx.v_mint > 0 {
        let Some(auth) = tx.mint_auth.as_ref() else {
            return Err(VerifyError::InvalidProof);
        };
        if !auth.verify(&statement.tx_ctx) {
            return Err(VerifyError::InvalidProof);
        }
    }
    tx.verify_spend_auth(&statement.tx_ctx)
        .map_err(|_| VerifyError::InvalidProof)?;
    binius_pcs::verify(&statement, &tx.proof).map_err(|_| VerifyError::InvalidProof)?;
    Ok(statement)
}

/// Public inputs of an L1 payment, parsed without checking its signature or proof.
/// The fields used for ledger checks equal those `verify_l1` returns.
pub fn l1_public_statement(
    payment: &postfiat_types::pq_payment::PqPayment,
) -> Result<PaymentStatement, VerifyError> {
    let (_, _, inner) = payment.parts().map_err(|_| VerifyError::Encoding)?;
    let tx = ShieldedTx::from_l1_inner(inner).map_err(|_| VerifyError::Encoding)?;
    Ok(tx.statement())
}

/// Verify the settled-domain transcript, per-input external ML-DSA-65 spend authorization,
/// and the public deposit authorization, if present.
/// Stateful eligibility, sequence and debits are checked at settlement.
pub fn verify_l1(
    payment: &postfiat_types::pq_payment::PqPayment,
    chain: postfiat_types::pq_payment::Chain,
) -> Result<PaymentStatement, VerifyError> {
    verify_l1_abortable_classified(payment, chain, None).map_err(lossy_error)
}

/// Fail-fast L1 verifier with optional cooperative cancellation (`abort`) for
/// parallel multi-proof block validation.
#[deprecated(note = "lossy abort classification; use verify_l1_abortable_classified")]
pub fn verify_l1_abortable(
    payment: &postfiat_types::pq_payment::PqPayment,
    chain: postfiat_types::pq_payment::Chain,
    abort: Option<&std::sync::atomic::AtomicBool>,
) -> Result<PaymentStatement, VerifyError> {
    verify_l1_abortable_classified(payment, chain, abort).map_err(lossy_error)
}

fn lossy_error(err: VerifyL1Error) -> VerifyError {
    match err {
        VerifyL1Error::Aborted | VerifyL1Error::InvalidProof => VerifyError::InvalidProof,
        VerifyL1Error::Encoding => VerifyError::Encoding,
        VerifyL1Error::InvalidPublicFlow => VerifyError::InvalidPublicFlow,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyL1Error {
    Encoding,
    InvalidPublicFlow,
    InvalidProof,
    Aborted,
}

/// Cancellation conveys no independent verdict about the payment.
pub fn verify_l1_abortable_classified(
    payment: &postfiat_types::pq_payment::PqPayment,
    chain: postfiat_types::pq_payment::Chain,
    abort: Option<&std::sync::atomic::AtomicBool>,
) -> Result<PaymentStatement, VerifyL1Error> {
    use std::sync::atomic::Ordering;
    if abort.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err(VerifyL1Error::Aborted);
    }
    let (terms, signature, inner) = payment.parts().map_err(|_| VerifyL1Error::Encoding)?;
    let tx = ShieldedTx::from_l1_inner(inner).map_err(|_| VerifyL1Error::Encoding)?;
    let mut statement = tx.statement();
    if let (Some(a), Some(sig)) = (&terms.account, signature) {
        let address = postfiat_crypto_provider::address_from_public_key(a.public_key.as_ref());
        if address != format!("pf{}", postfiat_crypto_provider::bytes_to_hex(&a.id))
            || !postfiat_crypto_provider::ml_dsa_65_verify(
                a.public_key.as_ref(),
                &terms
                    .signing_message(chain, statement.tx_ctx)
                    .ok_or(VerifyL1Error::Encoding)?,
                sig,
            )
        {
            return Err(VerifyL1Error::InvalidPublicFlow);
        }
    }
    statement.tx_ctx = terms.statement_context(chain, statement.tx_ctx);
    if abort.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err(VerifyL1Error::Aborted);
    }
    tx.verify_spend_auth(&statement.tx_ctx)
        .map_err(|_| VerifyL1Error::InvalidProof)?;
    if abort.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err(VerifyL1Error::Aborted);
    }
    binius_pcs::verify_binius_proof_abortable_typed(&statement, &tx.proof, abort)
        .map_err(classify_pcs_error)?;
    Ok(statement)
}

fn classify_pcs_error(err: binius_pcs::PcsVerifyError) -> VerifyL1Error {
    match err {
        binius_pcs::PcsVerifyError::Aborted => VerifyL1Error::Aborted,
        binius_pcs::PcsVerifyError::Invalid(_) => VerifyL1Error::InvalidProof,
    }
}

/// Local input to shield authorization. The signer retains the blinders and
/// the ciphertexts it sealed for the two intended recipients.
pub struct ShieldOutputIntent<'a> {
    pub owner: &'a [u8; 48],
    pub value: u64,
    pub blinder: &'a [u8; 78],
    pub envelope: &'a [u8; postfiat_types::pq_payment::ENVELOPE_BYTES],
}

pub fn sign_l1_shield(
    chain: postfiat_types::pq_payment::Chain,
    terms: &postfiat_types::pq_payment::Terms,
    inner: &[u8],
    mint: u64,
    inner_fee: u64,
    outputs: [ShieldOutputIntent<'_>; 2],
    private_key: &[u8],
) -> Result<postfiat_types::pq_payment::PqPayment, &'static str> {
    use postfiat_types::pq_payment::{Mode, PqPayment};
    let tx = ShieldedTx::from_l1_inner(inner).map_err(|_| "invalid shield header")?;
    if terms.mode != Mode::Shield
        || mint == 0
        || tx.v_mint != mint
        || tx.v_unshield != 0
        || tx.fee != inner_fee
    {
        return Err("shield debit differs from intent");
    }
    for (output, (coin, envelope)) in outputs
        .iter()
        .zip([(&tx.coin_out0, &tx.env0), (&tx.coin_out1, &tx.env1)])
    {
        if pft_binius_shielded::shake256::coin_commit(output.owner, output.value, output.blinder)
            != *coin
            || output.envelope != envelope
        {
            return Err("shield output differs from intent");
        }
    }
    let msg = terms
        .signing_message(chain, tx.statement().tx_ctx)
        .ok_or("missing shield source")?;
    let signature = postfiat_crypto_provider::ml_dsa_65_sign(private_key, &msg)
        .map_err(|_| "shield signing failed")?
        .try_into()
        .map_err(|_| "bad signature length")?;
    PqPayment::encode(terms, Some(&signature), inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(test)]
    mod pq_quota_v1 {
        use super::*;
        use postfiat_types::pq_payment::{Chain, PqPayment};
        use std::sync::atomic::{AtomicBool, Ordering};

        #[test]
        fn l1_faults_and_abort() {
            let chain = Chain {
                id: postfiat_types::PQ_REHEARSAL_CHAIN_ID,
                genesis: postfiat_crypto_provider::hex_to_bytes(
                    postfiat_types::PQ_REHEARSAL_GENESIS_HASH,
                )
                .unwrap()
                .try_into()
                .unwrap(),
                protocol: 1,
            };
            let pay =
                include_bytes!("../../../tools/pft-binius-shielded-pq/l1-vectors/pft-pay.bin");
            let mut shield =
                include_bytes!("../../../tools/pft-binius-shielded-pq/l1-vectors/pft-shield.bin")
                    .to_vec();
            let valid = PqPayment::from_bytes(pay.to_vec()).unwrap();
            let mutated = |offset: usize| {
                let mut bytes = pay.to_vec();
                bytes[72 + offset] ^= 1;
                PqPayment::from_bytes(bytes).unwrap()
            };
            for offset in [7_548, 74_030, pay.len() - 73] {
                assert_eq!(
                    verify_l1_abortable_classified(&mutated(offset), chain, None).err(),
                    Some(VerifyL1Error::InvalidProof)
                );
            }
            shield[72 + 28 + 1952] ^= 1;
            assert_eq!(
                verify_l1_abortable_classified(
                    &PqPayment::from_bytes(shield).unwrap(),
                    chain,
                    None
                )
                .err(),
                Some(VerifyL1Error::InvalidPublicFlow)
            );
            let mut malformed = pay.to_vec();
            malformed[72 + 14_170..].fill(0);
            malformed.truncate(72 + 14_171);
            malformed[72 + 14_166..72 + 14_170].copy_from_slice(&1u32.to_le_bytes());
            assert_eq!(
                verify_l1_abortable_classified(
                    &PqPayment::from_bytes(malformed).unwrap(),
                    chain,
                    None
                )
                .err(),
                Some(VerifyL1Error::Encoding)
            );
            let abort = AtomicBool::new(true);
            assert_eq!(
                verify_l1_abortable_classified(&valid, chain, Some(&abort)).err(),
                Some(VerifyL1Error::Aborted)
            );
            abort.store(false, Ordering::Release);
            // Corrupt a proof byte after both signatures. A sibling can signal
            // cancellation between the PCS verdict and its L1 classification.
            let bad = mutated(pay.len() - 73);
            let stmt = verify_l1(&valid, chain).unwrap();
            let tx = ShieldedTx::from_l1_inner(bad.parts().unwrap().2).unwrap();
            let failure =
                binius_pcs::verify_binius_proof_abortable_typed(&stmt, &tx.proof, Some(&abort))
                    .unwrap_err();
            abort.store(true, Ordering::Release);
            assert_eq!(classify_pcs_error(failure), VerifyL1Error::InvalidProof);
            abort.store(false, Ordering::Release);
            std::thread::scope(|s| {
                let sibling =
                    s.spawn(|| verify_l1_abortable_classified(&valid, chain, Some(&abort)));
                let failure = verify_l1_abortable_classified(&bad, chain, Some(&abort)).err();
                abort.store(true, Ordering::Release);
                assert_eq!(failure, Some(VerifyL1Error::InvalidProof));
                assert!(matches!(
                    sibling.join().unwrap(),
                    Ok(_) | Err(VerifyL1Error::Aborted)
                ));
            });
            assert!(verify_l1_abortable_classified(&valid, chain, None).is_ok());
        }
    }

    #[test]
    fn published_statements_verify_on_this_arithmetic_backend() {
        for vector in [
            &include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_mint.bin")[..],
            include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_hop1.bin"),
            include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_dummy_1in.bin"),
            include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_hop2.bin"),
        ] {
            verify_payment(vector, VerificationContext::StandaloneFixture).unwrap();
            let mut changed = vector.to_vec();
            // Deposit authorization is outside the proof. Change the envelope, which every proof binds.
            changed[500] ^= 1;
            assert_eq!(
                verify_payment(&changed, VerificationContext::StandaloneFixture).unwrap_err(),
                VerifyError::InvalidProof
            );
        }
    }

    #[test]
    fn malformed_public_outflow_is_rejected_before_circuit_evaluation() {
        let mut bytes =
            include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_hop1.bin").to_vec();
        bytes[64..72].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            verify_payment(&bytes, VerificationContext::StandaloneFixture).unwrap_err(),
            VerifyError::InvalidPublicFlow
        );
    }

    #[test]
    fn fail_fast_dos_rejects_bad_sig_bad_pow_and_aborts_siblings() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Instant;
        initialize();

        let valid = include_bytes!("../../../tools/pft-binius-shielded-pq/payments/tx_hop1.bin");
        // 1. Bad ML-DSA-65 spend signature (offset 7548 = first byte of sig_in0)
        let mut bad_sig = valid.to_vec();
        bad_sig[7548] ^= 0x01;
        // 2. Valid ML-DSA-65 spend signatures + corrupted Binius proof byte (breaks PoW / transcript)
        let mut bad_pow = valid.to_vec();
        let proof_start = 14_170;
        bad_pow[proof_start + 59_860] ^= 0x01; // flips pow_nonce inside fixed proof header
                                               // 3. Valid ML-DSA-65 sigs + valid PoW + corrupted final Merkle sibling (worst-case DoS)
        let mut bad_merkle = valid.to_vec();
        let last = bad_merkle.len() - 1;
        bad_merkle[last] ^= 0x01;

        let measure = |buf: &[u8]| -> f64 {
            let mut times = Vec::with_capacity(20);
            for _ in 0..20 {
                let t0 = Instant::now();
                assert_eq!(
                    verify_payment(buf, VerificationContext::StandaloneFixture).unwrap_err(),
                    VerifyError::InvalidProof
                );
                times.push(t0.elapsed().as_secs_f64() * 1e3);
            }
            times.sort_by(f64::total_cmp);
            times[10]
        };

        let ms_bad_sig = measure(&bad_sig);
        let ms_bad_pow = measure(&bad_pow);
        let ms_bad_merkle = measure(&bad_merkle);
        println!(
            "DOS_FAIL_FAST med_ms: bad_sig={ms_bad_sig:.3} bad_pow={ms_bad_pow:.3} bad_last_merkle={ms_bad_merkle:.3}"
        );
        assert!(ms_bad_sig < 5.0, "bad_sig took {ms_bad_sig:.3} ms");
        assert!(ms_bad_pow < 5.0, "bad_pow took {ms_bad_pow:.3} ms");

        // 4. Cooperative early-abort stops immediately when sibling sets abort=true
        let flag = AtomicBool::new(true);
        let tx = ShieldedTx::from_bytes(valid).unwrap();
        let stmt = tx.statement();
        let t0 = Instant::now();
        assert!(binius_pcs::verify_abortable(&stmt, &tx.proof, Some(&flag)).is_err());
        let ms_abort = t0.elapsed().as_secs_f64() * 1e3;
        println!("DOS_COOP_ABORT ms={ms_abort:.4}");
        assert!(ms_abort < 1.0);
        assert!(flag.load(Ordering::Relaxed));
    }
}

#[test]
fn round34_matches_pfsh02_proximity() {
    use pft_binius_shielded::binius_pcs::*;
    use sha2::{Digest, Sha512};
    assert_eq!(
        (N_CODE, DEG_BOUND, NUM_QUERIES, POW_BITS, POW_MAX_ATTEMPTS),
        (1 << 21, 565, 52, 20, 1 << 27)
    );
    assert_eq!(N_CODE - DEG_BOUND + 1, 2096588);
    let mut nonce = [0; 48];
    nonce[..8].copy_from_slice(&701663u64.to_le_bytes());
    let (ok, draws) = eval_h_c4(&[0; 64], &nonce);
    assert!(ok);
    let bits: Vec<_> = (0u8..3)
        .flat_map(|i| {
            Sha512::new()
                .chain_update([i])
                .chain_update(b"PFS-C4  ")
                .chain_update([0; 64])
                .chain_update(nonce)
                .finalize()
        })
        .flat_map(|v| (0..8).map(move |b| (v >> b) & 1))
        .collect();
    assert!(bits[..20].iter().all(|b| *b == 0));
    for (index, chunk) in draws.iter().zip(bits[24..1116].chunks_exact(21)) {
        assert_eq!(
            *index,
            chunk
                .iter()
                .rev()
                .fold(0usize, |n, b| 2 * n + usize::from(*b))
        );
    }
    nonce[47] ^= 1;
    assert!(!eval_h_c4(&[0; 64], &nonce).0);
}
