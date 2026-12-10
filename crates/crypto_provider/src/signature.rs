//! Signature scheme registry.
//!
//! One place that knows every signature scheme this build can name: its
//! algorithm identifier, its exact lengths, its NIST security category, and
//! whether it is on the CNSA 2.0 list. [`verify`], [`sign`] and [`keygen`]
//! take the scheme as an argument. [`AllowedSchemes`] is the set a chain
//! permits; built by default it holds ML-DSA-65 alone, which is what every
//! existing chain accepts.
//!
//! ML-DSA is used in pure mode with a context string (FIPS 204, Algorithms 2
//! and 3). The pre-hash mode, HashML-DSA, is not reachable from this module.
//!
//! Both SLH-DSA-256s candidates are available for offline evaluation with
//! `experimental-slh`. The opt-in devnet account profile builds SHA2-256s alone. Building a primitive
//! does not add it to the chain's default allowlist.

#[cfg(feature = "slh-sha2")]
mod slh;
#[cfg(feature = "slh-sha2")]
use fips205::slh_dsa_sha2_256s as sha2_256s;
#[cfg(feature = "experimental-slh")]
use fips205::slh_dsa_shake_256s as shake_256s;

use fips204::traits::{KeyGen, SerDes, Signer, Verifier};
use fips204::{ml_dsa_65, ml_dsa_87};
use zeroize::Zeroizing;

use crate::{ml_dsa_65_verify_with_context, ML_DSA_65_ALGORITHM};

/// Algorithm identifier of ML-DSA-87 (FIPS 204), as carried in transactions.
pub const ML_DSA_87_ALGORITHM: &str = "ML-DSA-87";
pub const ML_DSA_87_PUBLIC_KEY_BYTES: usize = ml_dsa_87::PK_LEN;
pub const ML_DSA_87_SIGNATURE_BYTES: usize = ml_dsa_87::SIG_LEN;
pub const ML_DSA_87_PRIVATE_KEY_BYTES: usize = ml_dsa_87::SK_LEN;
pub const ML_DSA_65_PRIVATE_KEY_BYTES: usize = ml_dsa_65::SK_LEN;

/// FIPS 205 names of the two category 5 "small" parameter sets. Which of the
/// two the new chain uses is a genesis policy decision.
pub const SLH_DSA_SHA2_256S_ALGORITHM: &str = "SLH-DSA-SHA2-256s";
pub const SLH_DSA_SHAKE_256S_ALGORITHM: &str = "SLH-DSA-SHAKE-256s";
/// FIPS 205, Table 2: both 256s sets have the same lengths.
pub const SLH_DSA_256S_PUBLIC_KEY_BYTES: usize = 64;
pub const SLH_DSA_256S_SIGNATURE_BYTES: usize = 29_792;
pub const SLH_DSA_256S_PRIVATE_KEY_BYTES: usize = 128;

/// The longest context string FIPS 204 and FIPS 205 allow.
pub const MAX_SIGNATURE_CONTEXT_BYTES: usize = 255;

/// Receipt code for a transaction that names a scheme the chain does not allow.
pub const UNSUPPORTED_SIGNATURE_ALGORITHM_CODE: &str = "unsupported_signature_algorithm";

/// The mathematical family a scheme rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SignatureFamily {
    /// Module lattices (ML-DSA, FIPS 204).
    ModuleLattice,
    /// Hash functions alone (SLH-DSA, FIPS 205).
    HashBased,
}

/// Every signature scheme this build can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SignatureScheme {
    MlDsa65,
    MlDsa87,
    SlhDsaSha2_256s,
    SlhDsaShake256s,
}

impl SignatureScheme {
    /// Every scheme, in a fixed order.
    pub const ALL: [Self; 4] = [
        Self::MlDsa65,
        Self::MlDsa87,
        Self::SlhDsaSha2_256s,
        Self::SlhDsaShake256s,
    ];

    /// The canonical identifier: the string a transaction, a vote or a
    /// registry record carries.
    pub const fn algorithm_id(self) -> &'static str {
        match self {
            Self::MlDsa65 => ML_DSA_65_ALGORITHM,
            Self::MlDsa87 => ML_DSA_87_ALGORITHM,
            Self::SlhDsaSha2_256s => SLH_DSA_SHA2_256S_ALGORITHM,
            Self::SlhDsaShake256s => SLH_DSA_SHAKE_256S_ALGORITHM,
        }
    }

    /// Exact match on the canonical identifier. No trimming, no case folding.
    pub fn from_algorithm_id(algorithm_id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|scheme| scheme.algorithm_id() == algorithm_id)
    }

    /// Exact public key length in bytes.
    pub const fn public_key_len(self) -> usize {
        match self {
            Self::MlDsa65 => ml_dsa_65::PK_LEN,
            Self::MlDsa87 => ml_dsa_87::PK_LEN,
            Self::SlhDsaSha2_256s | Self::SlhDsaShake256s => SLH_DSA_256S_PUBLIC_KEY_BYTES,
        }
    }

    /// Exact signature length in bytes.
    pub const fn signature_len(self) -> usize {
        match self {
            Self::MlDsa65 => ml_dsa_65::SIG_LEN,
            Self::MlDsa87 => ml_dsa_87::SIG_LEN,
            Self::SlhDsaSha2_256s | Self::SlhDsaShake256s => SLH_DSA_256S_SIGNATURE_BYTES,
        }
    }

    /// Exact private key length in bytes.
    pub const fn private_key_len(self) -> usize {
        match self {
            Self::MlDsa65 => ml_dsa_65::SK_LEN,
            Self::MlDsa87 => ml_dsa_87::SK_LEN,
            Self::SlhDsaSha2_256s | Self::SlhDsaShake256s => SLH_DSA_256S_PRIVATE_KEY_BYTES,
        }
    }

    /// NIST security category (1 to 5).
    pub const fn security_category(self) -> u8 {
        match self {
            Self::MlDsa65 => 3,
            Self::MlDsa87 | Self::SlhDsaSha2_256s | Self::SlhDsaShake256s => 5,
        }
    }

    pub const fn family(self) -> SignatureFamily {
        match self {
            Self::MlDsa65 | Self::MlDsa87 => SignatureFamily::ModuleLattice,
            Self::SlhDsaSha2_256s | Self::SlhDsaShake256s => SignatureFamily::HashBased,
        }
    }

    /// Whether the algorithm and parameter set are on NSA's CNSA 2.0 list for
    /// general signatures. Only ML-DSA-87 is. This says nothing about
    /// validation of the implementation.
    pub const fn in_cnsa_2_0(self) -> bool {
        matches!(self, Self::MlDsa87)
    }

    /// Whether this build can sign and verify with the scheme.
    pub const fn is_built(self) -> bool {
        match self {
            Self::MlDsa65 | Self::MlDsa87 => true,
            Self::SlhDsaSha2_256s => cfg!(feature = "slh-sha2"),
            Self::SlhDsaShake256s => cfg!(feature = "experimental-slh"),
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::MlDsa65 => 1,
            Self::MlDsa87 => 1 << 1,
            Self::SlhDsaSha2_256s => 1 << 2,
            Self::SlhDsaShake256s => 1 << 3,
        }
    }
}

impl std::fmt::Display for SignatureScheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.algorithm_id())
    }
}

/// Why a registry call was refused. No variant carries key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    /// The identifier is unknown, or names a scheme the set does not allow.
    UnsupportedAlgorithm {
        algorithm_id: String,
    },
    /// The scheme is named by this build and its code is not compiled in.
    SchemeNotBuilt {
        scheme: SignatureScheme,
    },
    InvalidPublicKeyLength {
        scheme: SignatureScheme,
        expected: usize,
        actual: usize,
    },
    InvalidSignatureLength {
        scheme: SignatureScheme,
        expected: usize,
        actual: usize,
    },
    InvalidPrivateKeyLength {
        scheme: SignatureScheme,
        expected: usize,
        actual: usize,
    },
    /// The key has the right length and does not decode as a key of the scheme.
    MalformedKey {
        scheme: SignatureScheme,
        reason: &'static str,
    },
    ContextTooLong {
        actual: usize,
    },
    /// Lengths and encoding were right; the signature does not verify.
    VerificationFailed {
        scheme: SignatureScheme,
    },
    SigningFailed {
        scheme: SignatureScheme,
        reason: &'static str,
    },
    KeyGenerationFailed {
        scheme: SignatureScheme,
        reason: &'static str,
    },
}

impl SignatureError {
    /// A stable snake_case code. `UnsupportedAlgorithm` maps to the receipt
    /// code the executor already uses.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedAlgorithm { .. } => UNSUPPORTED_SIGNATURE_ALGORITHM_CODE,
            Self::SchemeNotBuilt { .. } => "signature_scheme_not_built",
            Self::InvalidPublicKeyLength { .. } => "invalid_public_key_length",
            Self::InvalidSignatureLength { .. } => "invalid_signature_length",
            Self::InvalidPrivateKeyLength { .. } => "invalid_private_key_length",
            Self::MalformedKey { .. } => "malformed_key",
            Self::ContextTooLong { .. } => "signature_context_too_long",
            Self::VerificationFailed { .. } => "signature_verification_failed",
            Self::SigningFailed { .. } => "signing_failed",
            Self::KeyGenerationFailed { .. } => "key_generation_failed",
        }
    }
}

impl std::fmt::Display for SignatureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedAlgorithm { algorithm_id } => {
                write!(f, "unsupported algorithm `{algorithm_id}`")
            }
            Self::SchemeNotBuilt { scheme } => {
                write!(f, "signature scheme {scheme} is not built")
            }
            Self::InvalidPublicKeyLength {
                scheme,
                expected,
                actual,
            } => write!(
                f,
                "invalid {scheme} public key length: expected {expected} bytes, got {actual}"
            ),
            Self::InvalidSignatureLength {
                scheme,
                expected,
                actual,
            } => write!(
                f,
                "invalid {scheme} signature length: expected {expected} bytes, got {actual}"
            ),
            Self::InvalidPrivateKeyLength {
                scheme,
                expected,
                actual,
            } => write!(
                f,
                "invalid {scheme} private key length: expected {expected} bytes, got {actual}"
            ),
            Self::MalformedKey { scheme, reason } => {
                write!(f, "malformed {scheme} key: {reason}")
            }
            Self::ContextTooLong { actual } => write!(
                f,
                "signature context is {actual} bytes; the limit is {MAX_SIGNATURE_CONTEXT_BYTES}"
            ),
            Self::VerificationFailed { scheme } => {
                write!(f, "{scheme} signature verification failed")
            }
            Self::SigningFailed { scheme, reason } => {
                write!(f, "{scheme} signing failed: {reason}")
            }
            Self::KeyGenerationFailed { scheme, reason } => {
                write!(f, "{scheme} key generation failed: {reason}")
            }
        }
    }
}

impl std::error::Error for SignatureError {}

/// A key pair of one scheme. The private key is wiped when dropped and
/// redacted from `Debug` output.
pub struct SignatureKeyPair {
    pub scheme: SignatureScheme,
    pub public_key: Vec<u8>,
    pub private_key: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for SignatureKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignatureKeyPair")
            .field("scheme", &self.scheme)
            .field("public_key_len", &self.public_key.len())
            .field(
                "private_key",
                &format_args!("<redacted ({} bytes)>", self.private_key.len()),
            )
            .finish()
    }
}

/// The set of schemes a chain permits for one purpose, with one default.
///
/// `AllowedSchemes::default()` is exactly `{ML-DSA-65}` with ML-DSA-65 as the
/// default: the set of every existing chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AllowedSchemes {
    mask: u8,
    default_scheme: SignatureScheme,
}

impl AllowedSchemes {
    /// `{ML-DSA-65}`, default ML-DSA-65.
    pub const fn ml_dsa_65_only() -> Self {
        Self {
            mask: SignatureScheme::MlDsa65.bit(),
            default_scheme: SignatureScheme::MlDsa65,
        }
    }

    /// A set holding `default_scheme` and every scheme in `others`.
    /// Duplicates are ignored. A scheme this build cannot verify is refused
    /// with [`SignatureError::SchemeNotBuilt`], so a node cannot start on a
    /// set it would be unable to check.
    pub fn new(
        default_scheme: SignatureScheme,
        others: &[SignatureScheme],
    ) -> Result<Self, SignatureError> {
        let mut mask = 0u8;
        for scheme in std::iter::once(default_scheme).chain(others.iter().copied()) {
            if !scheme.is_built() {
                return Err(SignatureError::SchemeNotBuilt { scheme });
            }
            mask |= scheme.bit();
        }
        Ok(Self {
            mask,
            default_scheme,
        })
    }

    pub const fn default_scheme(&self) -> SignatureScheme {
        self.default_scheme
    }

    pub const fn contains(&self, scheme: SignatureScheme) -> bool {
        self.mask & scheme.bit() != 0
    }

    /// The allowed schemes, in the order of [`SignatureScheme::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = SignatureScheme> + '_ {
        SignatureScheme::ALL
            .into_iter()
            .filter(|scheme| self.contains(*scheme))
    }

    pub const fn len(&self) -> usize {
        self.mask.count_ones() as usize
    }

    /// Always false: a set holds at least its default.
    pub const fn is_empty(&self) -> bool {
        self.mask == 0
    }

    /// The scheme an identifier names, if this set allows it. An unknown
    /// identifier and a known scheme outside the set get the same error,
    /// whose code is `unsupported_signature_algorithm`.
    pub fn parse(&self, algorithm_id: &str) -> Result<SignatureScheme, SignatureError> {
        match SignatureScheme::from_algorithm_id(algorithm_id) {
            Some(scheme) if self.contains(scheme) => Ok(scheme),
            _ => Err(SignatureError::UnsupportedAlgorithm {
                algorithm_id: algorithm_id.to_string(),
            }),
        }
    }

    /// The longest public key of any allowed scheme, in bytes.
    pub fn max_public_key_len(&self) -> usize {
        self.iter()
            .map(SignatureScheme::public_key_len)
            .max()
            .unwrap_or(0)
    }

    /// The longest signature of any allowed scheme, in bytes.
    pub fn max_signature_len(&self) -> usize {
        self.iter()
            .map(SignatureScheme::signature_len)
            .max()
            .unwrap_or(0)
    }
}

impl Default for AllowedSchemes {
    fn default() -> Self {
        Self::ml_dsa_65_only()
    }
}

fn check_public_key_len(scheme: SignatureScheme, public_key: &[u8]) -> Result<(), SignatureError> {
    if public_key.len() != scheme.public_key_len() {
        return Err(SignatureError::InvalidPublicKeyLength {
            scheme,
            expected: scheme.public_key_len(),
            actual: public_key.len(),
        });
    }
    Ok(())
}

fn check_signature_len(scheme: SignatureScheme, signature: &[u8]) -> Result<(), SignatureError> {
    if signature.len() != scheme.signature_len() {
        return Err(SignatureError::InvalidSignatureLength {
            scheme,
            expected: scheme.signature_len(),
            actual: signature.len(),
        });
    }
    Ok(())
}

fn check_private_key_len(
    scheme: SignatureScheme,
    private_key: &[u8],
) -> Result<(), SignatureError> {
    if private_key.len() != scheme.private_key_len() {
        return Err(SignatureError::InvalidPrivateKeyLength {
            scheme,
            expected: scheme.private_key_len(),
            actual: private_key.len(),
        });
    }
    Ok(())
}

fn check_context(context: &[u8]) -> Result<(), SignatureError> {
    if context.len() > MAX_SIGNATURE_CONTEXT_BYTES {
        return Err(SignatureError::ContextTooLong {
            actual: context.len(),
        });
    }
    Ok(())
}

/// Verifies `signature` over `message` under `context` with `public_key`.
///
/// `Ok(())` means the signature is valid. Every other outcome is an error:
/// a scheme that is not built, a key or signature that is not exactly the
/// scheme's length, a context over 255 bytes, a key that does not decode, or
/// a signature that does not verify. No input panics.
///
/// For ML-DSA-65 the result is `Ok` exactly when
/// [`crate::ml_dsa_65_verify_with_context`] returns `true`; that function
/// does the verification, so the prepared-key path of the SP1 guests is kept.
pub fn verify(
    scheme: SignatureScheme,
    public_key: &[u8],
    context: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<(), SignatureError> {
    if !scheme.is_built() {
        return Err(SignatureError::SchemeNotBuilt { scheme });
    }
    check_public_key_len(scheme, public_key)?;
    check_signature_len(scheme, signature)?;
    check_context(context)?;
    let verified = match scheme {
        SignatureScheme::MlDsa65 => {
            ml_dsa_65_verify_with_context(public_key, message, signature, context)
        }
        SignatureScheme::MlDsa87 => ml_dsa_87_verify(public_key, message, signature, context)?,
        #[cfg(feature = "slh-sha2")]
        SignatureScheme::SlhDsaSha2_256s => {
            slh::verify::<sha2_256s::PublicKey>(scheme, public_key, context, message, signature)?
        }
        #[cfg(feature = "experimental-slh")]
        SignatureScheme::SlhDsaShake256s => {
            slh::verify::<shake_256s::PublicKey>(scheme, public_key, context, message, signature)?
        }
        #[cfg(not(feature = "experimental-slh"))]
        _ => {
            return Err(SignatureError::SchemeNotBuilt { scheme });
        }
    };
    if verified {
        Ok(())
    } else {
        Err(SignatureError::VerificationFailed { scheme })
    }
}

#[inline(never)]
fn ml_dsa_87_verify(
    public_key: &[u8],
    message: &[u8],
    signature: &[u8],
    context: &[u8],
) -> Result<bool, SignatureError> {
    let scheme = SignatureScheme::MlDsa87;
    let public_key_bytes: [u8; ml_dsa_87::PK_LEN] =
        public_key
            .try_into()
            .map_err(|_| SignatureError::InvalidPublicKeyLength {
                scheme,
                expected: ml_dsa_87::PK_LEN,
                actual: public_key.len(),
            })?;
    let signature_bytes: [u8; ml_dsa_87::SIG_LEN] =
        signature
            .try_into()
            .map_err(|_| SignatureError::InvalidSignatureLength {
                scheme,
                expected: ml_dsa_87::SIG_LEN,
                actual: signature.len(),
            })?;
    let public_key = ml_dsa_87::PublicKey::try_from_bytes(public_key_bytes)
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })?;
    Ok(public_key.verify(message, &signature_bytes, context))
}

#[inline(never)]
fn ml_dsa_65_validate_public_key_inner(public_key: &[u8]) -> Result<(), SignatureError> {
    let scheme = SignatureScheme::MlDsa65;
    let bytes: [u8; ml_dsa_65::PK_LEN] =
        public_key
            .try_into()
            .map_err(|_| SignatureError::InvalidPublicKeyLength {
                scheme,
                expected: ml_dsa_65::PK_LEN,
                actual: public_key.len(),
            })?;
    ml_dsa_65::PublicKey::try_from_bytes(bytes)
        .map(|_| ())
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })
}

#[inline(never)]
fn ml_dsa_87_validate_public_key_inner(public_key: &[u8]) -> Result<(), SignatureError> {
    let scheme = SignatureScheme::MlDsa87;
    let bytes: [u8; ml_dsa_87::PK_LEN] =
        public_key
            .try_into()
            .map_err(|_| SignatureError::InvalidPublicKeyLength {
                scheme,
                expected: ml_dsa_87::PK_LEN,
                actual: public_key.len(),
            })?;
    ml_dsa_87::PublicKey::try_from_bytes(bytes)
        .map(|_| ())
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })
}

/// Checks that `public_key` has the scheme's exact length and decodes.
pub fn validate_public_key(
    scheme: SignatureScheme,
    public_key: &[u8],
) -> Result<(), SignatureError> {
    if !scheme.is_built() {
        return Err(SignatureError::SchemeNotBuilt { scheme });
    }
    check_public_key_len(scheme, public_key)?;
    match scheme {
        SignatureScheme::MlDsa65 => ml_dsa_65_validate_public_key_inner(public_key),
        SignatureScheme::MlDsa87 => ml_dsa_87_validate_public_key_inner(public_key),
        // FIPS 205 PK.seed || PK.root has no restrictions beyond its exact length.
        SignatureScheme::SlhDsaSha2_256s | SignatureScheme::SlhDsaShake256s => Ok(()),
    }
}

/// Signs `message` under `context`, with fresh randomness from the operating
/// system (the hedged variant of FIPS 204). Pure mode: the message is not
/// pre-hashed.
pub fn sign(
    scheme: SignatureScheme,
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, SignatureError> {
    sign_inner(scheme, private_key, context, message, None)
}

/// ML-DSA only. Signs with the caller's 32-byte randomness, so the same inputs give the
/// same signature. An all-zero seed is the deterministic variant of FIPS 204.
pub fn sign_with_seed(
    scheme: SignatureScheme,
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
    seed: &[u8; 32],
) -> Result<Vec<u8>, SignatureError> {
    sign_inner(scheme, private_key, context, message, Some(seed))
}

#[inline(never)]
fn ml_dsa_65_sign_inner(
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
    seed: Option<&[u8; 32]>,
) -> Result<Vec<u8>, SignatureError> {
    let scheme = SignatureScheme::MlDsa65;
    let bytes: Zeroizing<[u8; ml_dsa_65::SK_LEN]> =
        Zeroizing::new(private_key.try_into().map_err(|_| {
            SignatureError::InvalidPrivateKeyLength {
                scheme,
                expected: ml_dsa_65::SK_LEN,
                actual: private_key.len(),
            }
        })?);
    let key = ml_dsa_65::PrivateKey::try_from_bytes(*bytes)
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })?;
    let signature = match seed {
        Some(seed) => key.try_sign_with_seed(seed, message, context),
        None => key.try_sign(message, context),
    }
    .map_err(|reason| SignatureError::SigningFailed { scheme, reason })?;
    Ok(signature.to_vec())
}

#[inline(never)]
fn ml_dsa_87_sign_inner(
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
    seed: Option<&[u8; 32]>,
) -> Result<Vec<u8>, SignatureError> {
    let scheme = SignatureScheme::MlDsa87;
    let bytes: Zeroizing<[u8; ml_dsa_87::SK_LEN]> =
        Zeroizing::new(private_key.try_into().map_err(|_| {
            SignatureError::InvalidPrivateKeyLength {
                scheme,
                expected: ml_dsa_87::SK_LEN,
                actual: private_key.len(),
            }
        })?);
    let key = ml_dsa_87::PrivateKey::try_from_bytes(*bytes)
        .map_err(|reason| SignatureError::MalformedKey { scheme, reason })?;
    let signature = match seed {
        Some(seed) => key.try_sign_with_seed(seed, message, context),
        None => key.try_sign(message, context),
    }
    .map_err(|reason| SignatureError::SigningFailed { scheme, reason })?;
    Ok(signature.to_vec())
}

/// An SLH-DSA-SHA2-256s private key imported once. Importing recomputes the
/// top XMSS tree, so a signer that signs repeatedly keeps this value instead
/// of the serialized key. Signing is the same as [`sign`] with the same bytes.
#[cfg(feature = "slh-sha2")]
pub struct SlhDsaSha2_256sSigningKey(sha2_256s::PrivateKey);

#[cfg(feature = "slh-sha2")]
impl SlhDsaSha2_256sSigningKey {
    pub fn from_bytes(private_key: &[u8]) -> Result<Self, SignatureError> {
        let scheme = SignatureScheme::SlhDsaSha2_256s;
        check_private_key_len(scheme, private_key)?;
        slh::import::<sha2_256s::PrivateKey>(scheme, private_key).map(Self)
    }

    pub fn sign(&self, context: &[u8], message: &[u8]) -> Result<Vec<u8>, SignatureError> {
        check_context(context)?;
        slh::sign_imported(SignatureScheme::SlhDsaSha2_256s, &self.0, context, message)
    }
}

fn sign_inner(
    scheme: SignatureScheme,
    private_key: &[u8],
    context: &[u8],
    message: &[u8],
    seed: Option<&[u8; 32]>,
) -> Result<Vec<u8>, SignatureError> {
    if !scheme.is_built() {
        return Err(SignatureError::SchemeNotBuilt { scheme });
    }
    check_private_key_len(scheme, private_key)?;
    check_context(context)?;
    match scheme {
        SignatureScheme::MlDsa65 => ml_dsa_65_sign_inner(private_key, context, message, seed),
        SignatureScheme::MlDsa87 => ml_dsa_87_sign_inner(private_key, context, message, seed),
        #[cfg(feature = "slh-sha2")]
        SignatureScheme::SlhDsaSha2_256s => {
            slh::sign::<sha2_256s::PrivateKey>(scheme, private_key, context, message, seed)
        }
        #[cfg(feature = "experimental-slh")]
        SignatureScheme::SlhDsaShake256s => {
            slh::sign::<shake_256s::PrivateKey>(scheme, private_key, context, message, seed)
        }
        #[cfg(not(feature = "experimental-slh"))]
        _ => Err(SignatureError::SchemeNotBuilt { scheme }),
    }
}

#[inline(never)]
fn ml_dsa_65_keygen_inner() -> Result<SignatureKeyPair, SignatureError> {
    let scheme = SignatureScheme::MlDsa65;
    let (public_key, private_key) = ml_dsa_65::KG::try_keygen()
        .map_err(|reason| SignatureError::KeyGenerationFailed { scheme, reason })?;
    Ok(SignatureKeyPair {
        scheme,
        public_key: public_key.into_bytes().to_vec(),
        private_key: Zeroizing::new(Zeroizing::new(private_key.into_bytes()).to_vec()),
    })
}

#[inline(never)]
fn ml_dsa_87_keygen_inner() -> Result<SignatureKeyPair, SignatureError> {
    let scheme = SignatureScheme::MlDsa87;
    let (public_key, private_key) = ml_dsa_87::KG::try_keygen()
        .map_err(|reason| SignatureError::KeyGenerationFailed { scheme, reason })?;
    Ok(SignatureKeyPair {
        scheme,
        public_key: public_key.into_bytes().to_vec(),
        private_key: Zeroizing::new(Zeroizing::new(private_key.into_bytes()).to_vec()),
    })
}

/// Generates a key pair with randomness from the operating system.
pub fn keygen(scheme: SignatureScheme) -> Result<SignatureKeyPair, SignatureError> {
    match scheme {
        SignatureScheme::MlDsa65 => ml_dsa_65_keygen_inner(),
        SignatureScheme::MlDsa87 => ml_dsa_87_keygen_inner(),
        #[cfg(feature = "slh-sha2")]
        SignatureScheme::SlhDsaSha2_256s => slh::keygen::<sha2_256s::KG>(scheme),
        #[cfg(feature = "experimental-slh")]
        SignatureScheme::SlhDsaShake256s => slh::keygen::<shake_256s::KG>(scheme),
        #[cfg(not(feature = "experimental-slh"))]
        _ => Err(SignatureError::SchemeNotBuilt { scheme }),
    }
}

#[inline(never)]
fn ml_dsa_65_keygen_from_seed_inner(seed: &[u8; 32]) -> SignatureKeyPair {
    let (public_key, private_key) = ml_dsa_65::KG::keygen_from_seed(seed);
    SignatureKeyPair {
        scheme: SignatureScheme::MlDsa65,
        public_key: public_key.into_bytes().to_vec(),
        private_key: Zeroizing::new(Zeroizing::new(private_key.into_bytes()).to_vec()),
    }
}

#[inline(never)]
fn ml_dsa_87_keygen_from_seed_inner(seed: &[u8; 32]) -> SignatureKeyPair {
    let (public_key, private_key) = ml_dsa_87::KG::keygen_from_seed(seed);
    SignatureKeyPair {
        scheme: SignatureScheme::MlDsa87,
        public_key: public_key.into_bytes().to_vec(),
        private_key: Zeroizing::new(Zeroizing::new(private_key.into_bytes()).to_vec()),
    }
}

/// ML-DSA only. Derives a key pair from a 32-byte seed (FIPS 204, `ML-DSA.KeyGen_internal`).
/// The same seed gives unrelated keys under different schemes.
pub fn keygen_from_seed(
    scheme: SignatureScheme,
    seed: &[u8; 32],
) -> Result<SignatureKeyPair, SignatureError> {
    match scheme {
        SignatureScheme::MlDsa65 => Ok(ml_dsa_65_keygen_from_seed_inner(seed)),
        SignatureScheme::MlDsa87 => Ok(ml_dsa_87_keygen_from_seed_inner(seed)),
        _ if !scheme.is_built() => Err(SignatureError::SchemeNotBuilt { scheme }),
        SignatureScheme::SlhDsaSha2_256s | SignatureScheme::SlhDsaShake256s => {
            Err(SignatureError::KeyGenerationFailed {
                scheme,
                reason: "SLH-DSA key generation needs three 32-byte seed inputs",
            })
        }
    }
}

/// Restore a SHA2-256s account root from the three FIPS 205 inputs in order.
#[cfg(feature = "slh-sha2")]
#[inline(never)]
pub fn root_key_from_seeds(seeds: &[u8; 96]) -> SignatureKeyPair {
    use fips205::traits::{KeyGen, SerDes};
    let (pk, sk) = sha2_256s::KG::keygen_from_seed::<32>(
        seeds[..32].try_into().expect("SK.seed"),
        seeds[32..64].try_into().expect("SK.prf"),
        seeds[64..].try_into().expect("PK.seed"),
    );
    let secret = Zeroizing::new(sk.into_bytes());
    SignatureKeyPair {
        scheme: SignatureScheme::SlhDsaSha2_256s,
        public_key: pk.into_bytes().to_vec(),
        private_key: Zeroizing::new(secret.to_vec()),
    }
}
/// Restore a SHAKE-256s account key from the three FIPS 205 inputs in order.
#[cfg(feature = "experimental-slh")]
#[inline(never)]
pub fn successor_key_from_seeds(seeds: &[u8; 96]) -> SignatureKeyPair {
    use fips205::traits::{KeyGen, SerDes};
    let (pk, sk) = shake_256s::KG::keygen_from_seed::<32>(
        seeds[..32].try_into().expect("SK.seed"),
        seeds[32..64].try_into().expect("SK.prf"),
        seeds[64..].try_into().expect("PK.seed"),
    );
    let secret = Zeroizing::new(sk.into_bytes());
    SignatureKeyPair {
        scheme: SignatureScheme::SlhDsaShake256s,
        public_key: pk.into_bytes().to_vec(),
        private_key: Zeroizing::new(secret.to_vec()),
    }
}

#[cfg(test)]
mod tests;
