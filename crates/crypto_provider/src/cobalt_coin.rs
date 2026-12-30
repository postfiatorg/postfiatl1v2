//! COB-9. Only compressed points and big-endian scalars cross this boundary.
use blst::min_sig::{PublicKey, SecretKey, Signature};
use blst::*;
use std::collections::BTreeSet;
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const COIN_PUBLIC_KEY_BYTES: usize = 96;
pub const COIN_SIGNATURE_BYTES: usize = 48;
pub const COIN_TAG_BYTES: usize = 48;
pub const COIN_HASH_DST: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_NUL_";

type G2 = [u8; COIN_PUBLIC_KEY_BYTES];
type G1 = [u8; COIN_SIGNATURE_BYTES];
type Tag = [u8; COIN_TAG_BYTES];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CobaltCoinError {
    InvalidPublicKey,
    InvalidCommitment,
    InvalidPlace,
    InvalidSignature,
    InvalidShare,
    DuplicatePlace,
    InsufficientShares,
    InvalidSecret,
    CombineFailed,
}
use CobaltCoinError::*;

impl std::fmt::Display for CobaltCoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CobaltCoinError {}

fn infinity<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    bytes[0] = 0xc0;
    bytes
}

fn public_key(bytes: &G2) -> Result<PublicKey, CobaltCoinError> {
    let pk = PublicKey::key_validate(bytes).map_err(|_| InvalidPublicKey)?;
    if pk.compress() != *bytes {
        return Err(InvalidPublicKey);
    }
    Ok(pk)
}

pub fn validate_public_key(bytes: &G2) -> Result<(), CobaltCoinError> {
    public_key(bytes).map(drop)
}

// Zero higher coefficients are legal. Accept only the unique compressed
// identity in that case. The constant term must always be a public key.
fn coefficients(commitment: &[G2]) -> Result<Vec<PublicKey>, CobaltCoinError> {
    if commitment.is_empty() {
        return Err(InvalidCommitment);
    }
    commitment
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            if i != 0 && *bytes == infinity() {
                return Ok(PublicKey::default());
            }
            public_key(bytes).map_err(|_| InvalidCommitment)
        })
        .collect()
}

pub fn validate_commitment(commitment: &[G2]) -> Result<(), CobaltCoinError> {
    coefficients(commitment).map(drop)
}

fn evaluate(points: &[PublicKey], place: u16) -> Result<G2, CobaltCoinError> {
    if place == 0 {
        return Err(InvalidPlace);
    }
    let mut acc = blst_p2::default();
    let mut bytes = [0; 96];
    // SAFETY: points are validated affine G2 points. The multiplier reads
    // exactly 16 bits in little-endian order. Compression writes 96 bytes.
    unsafe {
        for point in points.iter().rev() {
            let mut term = blst_p2::default();
            let mut product = blst_p2::default();
            blst_p2_from_affine(&mut term, &blst_p2_affine::from(*point));
            blst_p2_mult(&mut product, &acc, place.to_le_bytes().as_ptr(), 16);
            blst_p2_add_or_double(&mut acc, &product, &term);
        }
        blst_p2_compress(bytes.as_mut_ptr(), &acc);
    }
    Ok(bytes)
}

pub fn derive_public_share(commitment: &[G2], place: u16) -> Result<G2, CobaltCoinError> {
    evaluate(&coefficients(commitment)?, place)
}

fn signature_point(bytes: &G1) -> Result<Signature, CobaltCoinError> {
    #[cfg(any(test, feature = "admission-work-counts"))]
    G1_CHECKS.set(G1_CHECKS.get() + 1);
    let sig = Signature::sig_validate(bytes, true).map_err(|_| InvalidSignature)?;
    if sig.compress() != *bytes {
        return Err(InvalidSignature);
    }
    Ok(sig)
}

/// Check the canonical, non-identity G1 encoding even without a known tag or key.
pub fn validate_signature_point(bytes: &G1) -> Result<(), CobaltCoinError> {
    signature_point(bytes).map(drop)
}

#[cfg(any(test, feature = "admission-work-counts"))]
std::thread_local! {
    static PAIRINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static G1_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Return and reset the number of BLS verification calls on this test thread.
#[cfg(any(test, feature = "admission-work-counts"))]
pub fn take_coin_pairings() -> usize {
    PAIRINGS.replace(0)
}

/// Return and reset the number of BLS G1 point validation calls on this test thread.
#[cfg(any(test, feature = "admission-work-counts"))]
pub fn take_coin_g1_checks() -> usize {
    G1_CHECKS.replace(0)
}

fn verify(pk: &PublicKey, message: &[u8], bytes: &G1) -> Result<Signature, CobaltCoinError> {
    let sig = signature_point(bytes)?;
    #[cfg(any(test, feature = "admission-work-counts"))]
    PAIRINGS.set(PAIRINGS.get() + 1);
    if sig.verify(false, message, COIN_HASH_DST, &[], pk, false) != BLST_ERROR::BLST_SUCCESS {
        return Err(InvalidSignature);
    }
    Ok(sig)
}

pub fn verify_coin(pk: &G2, tag: &Tag, signature: &G1) -> Result<(), CobaltCoinError> {
    verify(&public_key(pk)?, tag, signature).map(drop)
}

/// A validated constant term and the evaluated public key for each holder.
/// A zero evaluation is legal, but can never supply a verified share.
pub struct PreparedCoinSubset {
    constant: PublicKey,
    threshold: usize,
    places: Vec<Option<PublicKey>>,
}

impl PreparedCoinSubset {
    pub fn new(commitment: &[G2], members: usize) -> Result<Self, CobaltCoinError> {
        let members = u16::try_from(members).map_err(|_| InvalidPlace)?;
        let points = coefficients(commitment)?;
        let mut places = Vec::with_capacity(usize::from(members));
        for place in 1..=members {
            let bytes = evaluate(&points, place)?;
            places.push(if bytes == infinity() {
                None
            } else {
                Some(public_key(&bytes)?)
            });
        }
        Ok(Self {
            constant: points[0],
            threshold: points.len(),
            places,
        })
    }

    pub fn verify_coin(&self, tag: &Tag, signature: &G1) -> Result<(), CobaltCoinError> {
        verify(&self.constant, tag, signature).map(drop)
    }

    pub fn verify_share(
        &self,
        place: u16,
        tag: &Tag,
        share: &G1,
    ) -> Result<VerifiedShare, CobaltCoinError> {
        let index = place.checked_sub(1).ok_or(InvalidPlace)?;
        let pk = self
            .places
            .get(usize::from(index))
            .ok_or(InvalidPlace)?
            .as_ref()
            .ok_or(InvalidShare)?;
        let point = verify(pk, tag, share).map_err(|_| InvalidShare)?;
        Ok(VerifiedShare { place, point })
    }

    pub fn combine_verified_shares(
        &self,
        tag: &Tag,
        shares: &[VerifiedShare],
    ) -> Result<G1, CobaltCoinError> {
        let places = distinct_places(self.threshold, shares.iter().map(|s| s.place))?;
        interpolate(&self.constant, tag, shares, &places)
    }
}

/// A validated share retains its place and G1 point for interpolation.
/// Only the provider can construct one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedShare {
    place: u16,
    point: Signature,
}

impl VerifiedShare {
    pub fn to_bytes(&self) -> G1 {
        self.point.compress()
    }
}

fn checked_share(
    points: &[PublicKey],
    place: u16,
    tag: &Tag,
    share: &G1,
) -> Result<VerifiedShare, CobaltCoinError> {
    let pk = evaluate(points, place)?;
    let pk = public_key(&pk).map_err(|_| InvalidShare)?;
    let point = verify(&pk, tag, share).map_err(|_| InvalidShare)?;
    Ok(VerifiedShare { place, point })
}

pub fn verify_share(
    commitment: &[G2],
    place: u16,
    tag: &Tag,
    share: &G1,
) -> Result<VerifiedShare, CobaltCoinError> {
    checked_share(&coefficients(commitment)?, place, tag, share)
}

fn fr(place: u16) -> blst_fr {
    let mut out = blst_fr::default();
    // SAFETY: the input is a four-limb integer, least significant limb first.
    unsafe { blst_fr_from_uint64(&mut out, [u64::from(place), 0, 0, 0].as_ptr()) };
    out
}

// L_i(0) = product over j != i of j / (j - i). One inversion per point.
fn lagrange(i: u16, places: &BTreeSet<u16>) -> blst_scalar {
    let mut numerator = fr(1);
    let mut denominator = fr(1);
    let x = fr(i);
    let mut scalar = blst_scalar::default();
    // SAFETY: all inputs are initialized field elements. Distinct positive
    // u16 places remain distinct modulo r, so the denominator is nonzero.
    unsafe {
        for &j in places {
            if j == i {
                continue;
            }
            let y = fr(j);
            let mut difference = blst_fr::default();
            blst_fr_sub(&mut difference, &y, &x);
            blst_fr_mul(&mut numerator, &numerator, &y);
            blst_fr_mul(&mut denominator, &denominator, &difference);
        }
        let mut inverse = blst_fr::default();
        let mut coefficient = blst_fr::default();
        blst_fr_inverse(&mut inverse, &denominator);
        blst_fr_mul(&mut coefficient, &numerator, &inverse);
        blst_scalar_from_fr(&mut scalar, &coefficient);
    }
    scalar
}

pub fn combine_shares(
    commitment: &[G2],
    tag: &Tag,
    shares: &[(u16, G1)],
) -> Result<G1, CobaltCoinError> {
    let points = coefficients(commitment)?;
    let places = distinct_places(points.len(), shares.iter().map(|s| s.0))?;
    let checked = shares
        .iter()
        .map(|(i, share)| checked_share(&points, *i, tag, share))
        .collect::<Result<Vec<_>, _>>()?;
    interpolate(&points[0], tag, &checked, &places)
}

fn distinct_places(
    threshold: usize,
    indices: impl ExactSizeIterator<Item = u16>,
) -> Result<BTreeSet<u16>, CobaltCoinError> {
    if threshold == 0 {
        return Err(InvalidCommitment);
    }
    if indices.len() < threshold {
        return Err(InsufficientShares);
    }
    let mut places = BTreeSet::new();
    for place in indices {
        if place == 0 {
            return Err(InvalidPlace);
        }
        if !places.insert(place) {
            return Err(DuplicatePlace);
        }
    }
    Ok(places)
}

/// Combine shares already checked against the same commitment and tag.
/// Always verify the result against the constant term before releasing it.
pub fn combine_verified_shares(
    commitment: &[G2],
    tag: &Tag,
    shares: &[VerifiedShare],
) -> Result<G1, CobaltCoinError> {
    let places = distinct_places(commitment.len(), shares.iter().map(|s| s.place))?;
    let pk = public_key(&commitment[0]).map_err(|_| CombineFailed)?;
    interpolate(&pk, tag, shares, &places)
}

fn interpolate(
    public_key: &PublicKey,
    tag: &Tag,
    shares: &[VerifiedShare],
    places: &BTreeSet<u16>,
) -> Result<G1, CobaltCoinError> {
    let mut sum = blst_p1::default();
    for share in shares {
        let sig = share.point;
        let lambda = lagrange(share.place, places);
        let mut point = blst_p1::default();
        let mut term = blst_p1::default();
        // SAFETY: sig is a validated G1 point and the scalar has 32 bytes
        // in the native little-endian format required by p1_mult.
        unsafe {
            blst_p1_from_affine(&mut point, &blst_p1_affine::from(sig));
            blst_p1_mult(&mut term, &point, lambda.b.as_ptr(), 255);
            blst_p1_add_or_double(&mut sum, &sum, &term);
        }
    }
    let mut signature = [0; 48];
    // SAFETY: a compressed G1 point occupies exactly 48 bytes.
    unsafe { blst_p1_compress(signature.as_mut_ptr(), &sum) };
    verify(public_key, tag, &signature).map_err(|_| CombineFailed)?;
    Ok(signature)
}

/// A nonzero canonical signing scalar. An identity share cannot count.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct CoinSecretShare([u8; 32]);

impl CoinSecretShare {
    pub fn from_bytes(bytes: &[u8; 32]) -> Result<Self, CobaltCoinError> {
        SecretKey::from_bytes(bytes).map_err(|_| InvalidSecret)?;
        Ok(Self(*bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn public_key(&self) -> Result<G2, CobaltCoinError> {
        Ok(SecretKey::from_bytes(&self.0)
            .map_err(|_| InvalidSecret)?
            .sk_to_pk()
            .compress())
    }

    pub fn sign_tag(&self, tag: &Tag) -> Result<G1, CobaltCoinError> {
        Ok(SecretKey::from_bytes(&self.0)
            .map_err(|_| InvalidSecret)?
            .sign(tag, COIN_HASH_DST, &[])
            .compress())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex<const N: usize>(s: &str) -> [u8; N] {
        assert_eq!(s.len(), 2 * N);
        std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
    }

    fn secret(x: u64) -> CoinSecretShare {
        let mut bytes = [0; 32];
        bytes[24..].copy_from_slice(&x.to_be_bytes());
        CoinSecretShare::from_bytes(&bytes).unwrap()
    }

    // Small coefficients and places chosen to fit in u64.
    type Fixture = (CoinSecretShare, G2, Vec<G2>, Vec<(u16, CoinSecretShare)>);
    fn dealer(coefficients: &[u64], n: u16) -> Fixture {
        let commitment: Vec<_> = coefficients
            .iter()
            .map(|&x| secret(x).public_key().unwrap())
            .collect();
        let shares = (1..=n)
            .map(|i| {
                let x = coefficients
                    .iter()
                    .rev()
                    .fold(0, |a, c| a * u64::from(i) + c);
                (i, secret(x))
            })
            .collect();
        (secret(coefficients[0]), commitment[0], commitment, shares)
    }

    #[test]
    fn published_basic_min_sig_vectors() {
        // draft-irtf-cfrg-bls-signature-07 §4.2.1 (Appendix B is TBA).
        // Independent G1 NUL signatures from https://api.drand.sh/v2/beacons/quicknet/
        // info and rounds/{1,2}. Messages are SHA-256(u64be(round)).
        let pk = hex(concat!("83cf0f2896adee7eb8b5f01fcad3912212c437e0073e911fb90022d3e760183c8c4b450b6a0a6c3ac6a5776a2d106451",
        "0d1fec758c921cc22b0e17e63aaf4bcb5ed66304de9cf809bd274ca73bab4af5a6e9c76a4bc09e76eae8991ef5ece45a"));
        for (msg, sig) in [
            ("cd2662154e6d76b2b2b92e70c0cac3ccf534f9b74eb5b89819ec509083d00a50",
            "b55e7cb2d5c613ee0b2e28d6750aabbb78c39dcc96bd9d38c2c2e12198df95571de8e8e402a0cc48871c7089a2b3af4b"),
            ("cd04a4754498e06db5a13c5f371f1f04ff6d2470f24aa9bd886540e5dce77f70",
            "b6b6a585449b66eb12e875b64fcbab3799861a00e4dbf092d99e969a5eac57dd3f798acf61e705fe4f093db926626807")
        ] {
            verify(&public_key(&pk).unwrap(), &hex::<32>(msg), &hex(sig)).unwrap();
        }
        // RFC 9380 J.9.1, first vector. Signing as scalar one returns H(msg).
        let one = SecretKey::from_bytes(secret(1).as_bytes()).unwrap();
        let point = one.sign(
            b"",
            b"QUUX-V01-CS02-with-BLS12381G1_XMD:SHA-256_SSWU_RO_",
            &[],
        );
        assert_eq!(point.compress(), hex("852926add2207b76ca4fa57a8734416c8dc95e24501772c814278700eed6d1e4e8cf62d9c09db0fac349612b759e79a1"));
    }

    #[test]
    fn identities_and_scalar_boundaries() {
        let r = hex("73eda753299d7d483339d80809a1d80553bda402fffe5bfeffffffff00000001");
        assert!(matches!(
            CoinSecretShare::from_bytes(&r),
            Err(InvalidSecret)
        ));
        assert!(CoinSecretShare::from_bytes(&[255; 32]).is_err());
        let mut minus_one = r;
        minus_one[31] -= 1;
        let neg = CoinSecretShare::from_bytes(&minus_one).unwrap();
        let pk = secret(1).public_key().unwrap();
        let tag = [9; 48];
        let sig = secret(1).sign_tag(&tag).unwrap();
        assert!(validate_public_key(&infinity()).is_err());
        assert!(validate_commitment(&[]).is_err());
        assert!(validate_commitment(&[infinity(), pk]).is_err());
        assert!(verify_coin(&infinity(), &tag, &infinity()).is_err());
        assert!(verify_coin(&pk, &tag, &infinity()).is_err());
        let c = [pk, neg.public_key().unwrap(), infinity()];
        assert_eq!(derive_public_share(&c, 1), Ok(infinity()));
        let prepared = PreparedCoinSubset::new(&c, 3).unwrap();
        assert_eq!(prepared.verify_share(1, &tag, &sig), Err(InvalidShare));
        assert_eq!(
            prepared.verify_share(1, &tag, &infinity()),
            Err(InvalidShare)
        );
        assert!(CoinSecretShare::from_bytes(&[0; 32]).is_err());
        let zero = infinity();
        assert_eq!(verify_share(&c, 1, &tag, &zero), Err(InvalidShare));
        assert!(verify_share(&c, 1, &tag, &sig).is_err());
        assert!(verify_share(&c, 2, &tag, &zero).is_err());
        let shares = [
            (1, zero),
            (2, neg.sign_tag(&tag).unwrap()),
            (3, {
                minus_one[27] -= 1;
                minus_one[28..].fill(255);
                CoinSecretShare::from_bytes(&minus_one)
                    .unwrap()
                    .sign_tag(&tag)
                    .unwrap()
            }),
        ];
        assert_eq!(combine_shares(&c, &tag, &shares), Err(InvalidShare));
    }

    fn rejects(bad_pk: G2, bad_sig: G1) {
        let pk = secret(2).public_key().unwrap();
        let tag = [1; 48];
        assert!(validate_public_key(&bad_pk).is_err());
        assert_eq!(validate_signature_point(&bad_sig), Err(InvalidSignature));
        assert!(validate_commitment(&[bad_pk]).is_err());
        assert!(validate_commitment(&[pk, bad_pk]).is_err());
        assert_eq!(verify_coin(&bad_pk, &tag, &bad_sig), Err(InvalidPublicKey));
        assert_eq!(verify_coin(&pk, &tag, &bad_sig), Err(InvalidSignature));
        assert_eq!(verify_share(&[pk], 1, &tag, &bad_sig), Err(InvalidShare));
        assert_eq!(
            combine_shares(&[pk], &tag, &[(1, bad_sig)]),
            Err(InvalidShare)
        );
        assert_eq!(
            combine_shares(&[bad_pk], &tag, &[(1, bad_sig)]),
            Err(InvalidCommitment)
        );
    }

    #[test]
    fn rejects_curve_points_outside_subgroups() {
        // Decompress independently before the subgroup check, to ensure both
        // examples really are on-curve and canonically encoded.
        let mut g1 = [0; 48];
        let mut g2 = [0; 96];
        g1[0] = 0x80;
        g2[0] = 0x80;
        for x in 1..=255 {
            g1[47] = x;
            if Signature::uncompress(&g1).is_ok_and(|s| !s.subgroup_check()) {
                break;
            }
        }
        for x in 1..=255 {
            g2[95] = x;
            if PublicKey::uncompress(&g2)
                .is_ok_and(|p| p.validate() == Err(BLST_ERROR::BLST_POINT_NOT_IN_GROUP))
            {
                break;
            }
        }
        let s = Signature::uncompress(&g1).unwrap();
        let p = PublicKey::uncompress(&g2).unwrap();
        assert_eq!(s.compress(), g1);
        assert_eq!(p.compress(), g2);
        assert!(!s.subgroup_check());
        assert_eq!(p.validate(), Err(BLST_ERROR::BLST_POINT_NOT_IN_GROUP));
        rejects(g2, g1);
    }

    #[test]
    fn rejects_noncanonical_flags_coordinates_and_non_curve_x() {
        rejects([0; 96], [0; 48]);
        rejects([0xe0; 96], [0xe0; 48]);
        let mut p = hex::<48>("1a0111ea397fe69a4b1ba7b6434bacd764774b84f38512bf6730d2a0f6b0f6241eabfffeb153ffffb9feffffffffaaab");
        let mut g2 = [0; 96];
        g2[0] = 0x80;
        g2[48..].copy_from_slice(&p);
        p[0] |= 0x80;
        rejects(g2, p);
        g2[48..].fill(0);
        let mut g1 = [0; 48];
        g1[0] = 0x80;
        g1[47] = 1;
        assert_eq!(
            Signature::uncompress(&g1).unwrap_err(),
            BLST_ERROR::BLST_POINT_NOT_ON_CURVE
        );
        assert_eq!(
            PublicKey::uncompress(&g2).unwrap_err(),
            BLST_ERROR::BLST_POINT_NOT_ON_CURVE
        );
        rejects(g2, g1);
    }

    #[test]
    fn prepared_subset_matches_uncached_shares_and_whole_coins() {
        let (dealer, pk, c, shares) = dealer(&[11, 3], 3);
        let prepared = PreparedCoinSubset::new(&c, shares.len()).unwrap();
        let tag = [7; 48];
        let whole = dealer.sign_tag(&tag).unwrap();
        let share = shares[0].1.sign_tag(&tag).unwrap();
        for (place, signature) in [
            (1, share),
            (2, share),
            (0, share),
            (1, whole),
            (1, infinity()),
            (1, [0; 48]),
        ] {
            assert_eq!(
                prepared.verify_share(place, &tag, &signature),
                verify_share(&c, place, &tag, &signature)
            );
        }
        assert_eq!(prepared.verify_share(4, &tag, &share), Err(InvalidPlace));
        for signature in [
            whole,
            share,
            infinity(),
            [0; 48],
            dealer.sign_tag(&[9; 48]).unwrap(),
        ] {
            assert_eq!(
                prepared.verify_coin(&tag, &signature),
                verify_coin(&pk, &tag, &signature)
            );
        }
        let checked: Vec<_> = shares
            .iter()
            .map(|(place, secret)| {
                prepared
                    .verify_share(*place, &tag, &secret.sign_tag(&tag).unwrap())
                    .unwrap()
            })
            .collect();
        assert_eq!(prepared.combine_verified_shares(&tag, &checked), Ok(whole));
        assert!(PreparedCoinSubset::new(&[infinity(), pk], 3).is_err());
        assert!(PreparedCoinSubset::new(&[pk, [0; 96]], 3).is_err());
    }

    #[test]
    fn combine_matches_zkcrypto_interpolation_and_pairing() {
        use bls12_381::{pairing, G1Affine, G1Projective, G2Affine, G2Projective, Scalar};

        // Share only the hash-to-curve input (signing with 1). Build the
        // polynomial, commitments, shares and interpolation with zkcrypto.
        let tag = [0x57; 48];
        let hash = G1Affine::from_compressed(&secret(1).sign_tag(&tag).unwrap()).unwrap();
        let coefficients = [17, 23, 41].map(Scalar::from);
        let commitment =
            coefficients.map(|c| G2Affine::from(G2Projective::generator() * c).to_compressed());
        let public = G2Affine::from_compressed(&commitment[0]).unwrap();
        for places in [[1u16, 2, 3], [6, 2, 5], [19, 257, u16::MAX]] {
            let shares = places.map(|i| {
                let x = Scalar::from(u64::from(i));
                let y = coefficients
                    .iter()
                    .rev()
                    .fold(Scalar::zero(), |v, c| v * x + c);
                (i, G1Affine::from(hash * y).to_compressed())
            });
            let mut expected = G1Projective::identity();
            for (i, bytes) in shares {
                let x = Scalar::from(u64::from(i));
                let mut weight = Scalar::one();
                for j in places.into_iter().filter(|&j| j != i) {
                    let y = Scalar::from(u64::from(j));
                    weight *= y * (y - x).invert().unwrap();
                }
                expected += G1Affine::from_compressed(&bytes).unwrap() * weight;
            }
            let actual = combine_shares(&commitment, &tag, &shares).unwrap();
            assert_eq!(actual, G1Affine::from(expected).to_compressed());
            let signature = G1Affine::from_compressed(&actual).unwrap();
            assert_eq!(
                pairing(&signature, &G2Affine::generator()),
                pairing(&hash, &public)
            );
        }
    }

    #[test]
    fn all_threshold_subsets_are_unique_and_every_share_is_checked() {
        let (dealer, pk, c, shares) = dealer(&[101, 23, 5], 6);
        let tag = [42; 48];
        let sig = dealer.sign_tag(&tag).unwrap();
        verify_coin(&pk, &tag, &sig).unwrap();
        assert!(verify_coin(&pk, &[43; 48], &sig).is_err());
        let mut signed: Vec<_> = shares
            .iter()
            .map(|(i, s)| {
                assert_eq!(derive_public_share(&c, *i), s.public_key());
                (*i, s.sign_tag(&tag).unwrap())
            })
            .collect();
        for i in 0..6 {
            for j in 0..i {
                for k in 0..j {
                    assert_eq!(
                        combine_shares(&c, &tag, &[signed[i], signed[j], signed[k]]),
                        Ok(sig)
                    );
                }
            }
        }
        assert_eq!(combine_shares(&c, &tag, &signed), Ok(sig));
        assert_eq!(
            combine_shares(&c, &tag, &signed[..2]),
            Err(InsufficientShares)
        );
        assert_eq!(derive_public_share(&c, 0), Err(InvalidPlace));
        signed[5].1[2] ^= 1;
        assert_eq!(combine_shares(&c, &tag, &signed), Err(InvalidShare));
        signed[5].0 = 0;
        assert_eq!(combine_shares(&c, &tag, &signed), Err(InvalidPlace));
        signed[5].0 = 1;
        assert_eq!(combine_shares(&c, &tag, &signed), Err(DuplicatePlace));
    }
}
