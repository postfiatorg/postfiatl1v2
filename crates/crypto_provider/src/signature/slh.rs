//! External, pure FIPS 205 operations for the two experimental 256s candidates.
//! Signing imports the serialized key on each call. fips205 checks its root by
//! recomputing the top XMSS tree (one key generation). Its by-value private
//! key import and WOTS+ intermediates have no explicit upstream wipe.
//! Browser wasm32 builds need getrandom 0.2's `js` feature for WebCrypto;
//! the wallet enables it, standalone provider consumers must enable it too.
use super::*;
use fips205::traits::{KeyGen, SerDes, Signer, Verifier};

type PublicBytes = [u8; SLH_DSA_256S_PUBLIC_KEY_BYTES];
type PrivateBytes = [u8; SLH_DSA_256S_PRIVATE_KEY_BYTES];
type SigBytes = [u8; SLH_DSA_256S_SIGNATURE_BYTES];

#[inline(never)]
pub(super) fn verify<K>(
    scheme: SignatureScheme,
    public_key: &[u8],
    context: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<bool, SignatureError>
where
    K: SerDes<ByteArray = PublicBytes> + Verifier<Signature = SigBytes>,
{
    let public_bytes =
        public_key
            .try_into()
            .map_err(|_| SignatureError::InvalidPublicKeyLength {
                scheme,
                expected: scheme.public_key_len(),
                actual: public_key.len(),
            })?;
    let key = K::try_from_bytes(public_bytes)
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })?;
    let sig = signature
        .try_into()
        .map_err(|_| SignatureError::InvalidSignatureLength {
            scheme,
            expected: scheme.signature_len(),
            actual: signature.len(),
        })?;
    Ok(key.verify(message, sig, context))
}

#[inline(never)]
pub(super) fn sign<K>(
    scheme: SignatureScheme,
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
    seed: Option<&[u8; 32]>,
) -> Result<Vec<u8>, SignatureError>
where
    K: SerDes<ByteArray = PrivateBytes> + Signer<Signature = SigBytes>,
{
    if seed.is_some() {
        return Err(SignatureError::SigningFailed {
            scheme,
            reason: "seeded signing is ML-DSA only",
        });
    }
    let key = import::<K>(scheme, private_key)?;
    sign_imported(scheme, &key, context, message)
}

pub(super) fn import<K>(scheme: SignatureScheme, private_key: &[u8]) -> Result<K, SignatureError>
where
    K: SerDes<ByteArray = PrivateBytes>,
{
    let bytes = Zeroizing::new(private_key.try_into().map_err(|_| {
        SignatureError::InvalidPrivateKeyLength {
            scheme,
            expected: scheme.private_key_len(),
            actual: private_key.len(),
        }
    })?);
    K::try_from_bytes(*bytes).map_err(|reason| SignatureError::MalformedKey { scheme, reason })
}

pub(super) fn sign_imported<K>(
    scheme: SignatureScheme,
    key: &K,
    context: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, SignatureError>
where
    K: Signer<Signature = SigBytes>,
{
    key.try_sign(message, context, true)
        .map(|sig| sig.to_vec())
        .map_err(|reason| SignatureError::SigningFailed { scheme, reason })
}

#[inline(never)]
pub(super) fn keygen<G>(scheme: SignatureScheme) -> Result<SignatureKeyPair, SignatureError>
where
    G: KeyGen,
    G::PublicKey: SerDes<ByteArray = PublicBytes>,
    G::PrivateKey: SerDes<ByteArray = PrivateBytes>,
{
    let (pk, sk) =
        G::try_keygen().map_err(|reason| SignatureError::KeyGenerationFailed { scheme, reason })?;
    let private_bytes = Zeroizing::new(sk.into_bytes());
    Ok(SignatureKeyPair {
        scheme,
        public_key: pk.into_bytes().to_vec(),
        private_key: Zeroizing::new(private_bytes.to_vec()),
    })
}
