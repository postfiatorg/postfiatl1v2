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
