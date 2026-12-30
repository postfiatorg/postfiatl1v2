//! Appendix A. All readers consume exactly one object. Message lengths cover
//! the payload and signature, never the length itself.

use postfiat_crypto_provider::{
    hash_bytes, sha3_256_bytes, sha3_384_bytes, signature, SignatureError, SignatureKeyPair,
    SignatureScheme::MlDsa87, ML_DSA_87_PUBLIC_KEY_BYTES, ML_DSA_87_SIGNATURE_BYTES,
    SLH_DSA_256S_PUBLIC_KEY_BYTES,
};

use super::binary::BitSet;

pub const COBALT_SIGNATURE_CONTEXT: &[u8] = b"postfiat.cobalt.v2";
pub const VIEW_TAG: &str = "postfiat.cobalt.view.v2";
pub const SUBSET_TAG: &str = "postfiat.cobalt.subset.v2";
pub const AMENDMENT_TAG: &str = "postfiat.cobalt.amendment.v2";
pub const AMENDMENT_LIST_TAG: &str = "postfiat.cobalt.amendments.v2";
pub const COIN_TAG: &str = "postfiat.cobalt.coin.v2";
pub const COIN_VALUE_TAG: &str = "postfiat.cobalt.coin-value.v2";
pub const START_COIN_TAG: &str = "postfiat.cobalt.start.v2";
pub const START_CONTENT_TAG: &str = "postfiat.cobalt.start-content.v2";
pub const MESSAGE_TAG: &str = "postfiat.cobalt.message.v2";
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
/// COB-20 (4): with the longest chain ID (64 ASCII bytes), 4,795 + 56 * 65,535.
pub const MAX_CHECK_BYTES: usize = 4_795 + 56 * (u16::MAX as usize);
/// COB-17 (6): largest validator amendment with the longest chain ID (64 ASCII bytes).
pub const MAX_AMENDMENT_BYTES: usize = 2_863;
const MAX_MEMBERS: usize = 1_000;
pub type PublicKey = [u8; ML_DSA_87_PUBLIC_KEY_BYTES];
pub type BridgeKey = [u8; SLH_DSA_256S_PUBLIC_KEY_BYTES];

pub fn validate_block_key(key: &[u8]) -> Result<(), Error> {
    if key.len() != ML_DSA_87_PUBLIC_KEY_BYTES || key.iter().all(|&b| b == 0) {
        return Err(Error::InvalidKey);
    }
    signature::validate_public_key(MlDsa87, key)?;
    Ok(())
}

pub fn validate_bridge_key(key: &BridgeKey) -> Result<(), Error> {
    if *key == [0u8; SLH_DSA_256S_PUBLIC_KEY_BYTES] {
        return Err(Error::InvalidKey);
    }
    Ok(())
}

/// Block (ML-DSA-87) and bridge (SLH-DSA-SHA2-256s) keys for a validator (COB-11, COB-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorKeys {
    pub block_key: Box<PublicKey>,
    pub bridge_key: BridgeKey,
}

impl ValidatorKeys {
    pub fn new(block_key: PublicKey, bridge_key: BridgeKey) -> Self {
        Self {
            block_key: Box::new(block_key),
            bridge_key,
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        validate_block_key(self.block_key.as_ref())?;
        validate_bridge_key(&self.bridge_key)
    }
}

/// The signer and peer directory are shared across all fixed-view runs.
pub(super) type Keyring = std::sync::Arc<std::collections::BTreeMap<ValidatorId, Box<PublicKey>>>;

pub(super) fn keyring(
    owner: ValidatorId,
    signer: &SignatureKeyPair,
    known_keys: &[PublicKey],
) -> Result<Keyring, Error> {
    use std::collections::BTreeMap;
    if signer.scheme != MlDsa87 || ValidatorId::from_public_key(&signer.public_key)? != owner {
        return Err(Error::WrongSigner);
    }
    if signer.private_key.len() != signer.scheme.private_key_len() {
        return Err(Error::InvalidKey);
    }
    let mut keys = BTreeMap::new();
    keys.insert(
        owner,
        Box::new(
            signer
                .public_key
                .as_slice()
                .try_into()
                .map_err(|_| Error::InvalidKey)?,
        ),
    );
    for key in known_keys {
        keys.insert(ValidatorId::from_public_key(key)?, Box::new(*key));
    }
    Ok(keys.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Length,
    MessageTooLarge,
    TrailingBytes,
    InvalidAscii,
    InvalidSubset,
    InvalidView,
    InvalidAction,
    InvalidBit,
    InvalidBitSet,
    InvalidValueSet,
    InvalidTime,
    InvalidGenesis,
    InvalidRound,
    UnexpectedCoin,
    Duplicate,
    ConflictingInput,
    InvalidKey,
    InvalidSignature,
    WrongChain,
    WrongSlot,
    WrongSigner,
    WrongAmendment,
    UnsupportedType(u8),
    Signature(SignatureError),
    ConflictingProposal,
    InconsistentLog,
}

impl From<SignatureError> for Error {
    fn from(err: SignatureError) -> Self {
        Self::Signature(err)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cobalt v2 {self:?}")
    }
}

impl std::error::Error for Error {}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bounded(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(Error::MessageTooLarge);
        }
        Ok(Self(bytes))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (bytes, rest) = self.0.split_at_checked(len).ok_or(Error::Length)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.take(N)?.try_into().map_err(|_| Error::Length)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn name(&mut self) -> Result<String, Error> {
        let len = self.byte()?;
        let bytes = self.take(len.into())?;
        if !bytes.is_ascii() {
            return Err(Error::InvalidAscii);
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::InvalidAscii)
    }

    fn finish(self) -> Result<(), Error> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::TrailingBytes)
        }
    }
}

fn write_name(out: &mut Vec<u8>, name: &str) -> Result<(), Error> {
    if !name.is_ascii() {
        return Err(Error::InvalidAscii);
    }
    out.push(name.len().try_into().map_err(|_| Error::Length)?);
    out.extend_from_slice(name.as_bytes());
    Ok(())
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct ValidatorId(pub [u8; 32]);

impl From<ValidatorId> for [u8; 32] {
    fn from(id: ValidatorId) -> Self {
        id.0
    }
}

impl ValidatorId {
    pub fn from_public_key(key: &[u8]) -> Result<Self, Error> {
        validate_block_key(key)?;
        Ok(Self(sha3_256_bytes(key)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(pub [u8; 48]);

impl Digest {
    pub fn coin_tag(chain: &Chain, slot: u64, round: u32, binary: Option<u32>) -> Self {
        let mut bytes = chain.encode();
        bytes.extend(slot.to_be_bytes());
        bytes.extend(round.to_be_bytes());
        bytes.extend(binary.unwrap_or(u32::MAX).to_be_bytes());
        Self::tagged(COIN_TAG, &bytes)
    }

    pub fn start_tag(chain: &Chain, key: &CoinKey) -> Self {
        let mut bytes = chain.encode();
        bytes.extend(key.as_bytes());
        Self::tagged(START_COIN_TAG, &bytes)
    }

    fn tagged(tag: &str, bytes: &[u8]) -> Self {
        Self(
            hash_bytes(tag, bytes)
                .try_into()
                .expect("SHA3-384 output width"),
        )
    }
}

/// Appendix A. Derived order is the lexicographic order of the 56 wire bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Value {
    pub amendment_digest: Digest,
    pub time: u64,
}

impl Value {
    const WIDTH: usize = 56;

    pub fn encode(&self) -> [u8; Self::WIDTH] {
        let mut bytes = [0; Self::WIDTH];
        bytes[..48].copy_from_slice(&self.amendment_digest.0);
        bytes[48..].copy_from_slice(&self.time.to_be_bytes());
        bytes
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(Self {
            amendment_digest: Digest(r.array()?),
            time: r.u64()?,
        })
    }

    /// COB-10 uses an untagged digest, compared most significant byte first.
    pub fn rank(&self, coin: &[u8; 48]) -> [u8; 48] {
        let mut bytes = [0; Self::WIDTH + 48];
        bytes[..Self::WIDTH].copy_from_slice(&self.encode());
        bytes[Self::WIDTH..].copy_from_slice(coin);
        sha3_384_bytes(&bytes)
    }

    pub(super) fn check_cont(chain: &Chain, values: &[Self]) -> Result<(), Error> {
        // Bound the entire signed message before allocating its payload.
        let fixed = chain.encode().len() + 32 + 8 + 1 + 4 + 4 + ML_DSA_87_SIGNATURE_BYTES;
        if values.len() > (MAX_MESSAGE_BYTES - fixed) / Self::WIDTH {
            return Err(Error::MessageTooLarge);
        }
        if !values.windows(2).all(|w| w[0] < w[1]) {
            return Err(Error::InvalidValueSet);
        }
        Ok(())
    }
}

fn signed_bytes(tag: &str, payload: &[u8]) -> Vec<u8> {
    [tag.as_bytes(), &[0], payload].concat()
}

fn verify(id: ValidatorId, key: &[u8], tag: &str, payload: &[u8], sig: &[u8]) -> Result<(), Error> {
    if ValidatorId::from_public_key(key)? != id {
        return Err(Error::WrongSigner);
    }
    signature::verify(
        MlDsa87,
        key,
        COBALT_SIGNATURE_CONTEXT,
        &signed_bytes(tag, payload),
        sig,
    )?;
    Ok(())
}

fn sign(
    id: ValidatorId,
    keys: &SignatureKeyPair,
    tag: &str,
    payload: &[u8],
) -> Result<Vec<u8>, Error> {
    if keys.scheme != MlDsa87 {
        return Err(Error::InvalidKey);
    }
    let sig = signature::sign(
        MlDsa87,
        &keys.private_key,
        COBALT_SIGNATURE_CONTEXT,
        &signed_bytes(tag, payload),
    )?;
    verify(id, &keys.public_key, tag, payload, &sig)?;
    Ok(sig)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    chain_id: String,
    pub genesis_hash: [u8; 48],
    pub protocol_version: u32,
}

impl From<Chain> for Vec<u8> {
    fn from(chain: Chain) -> Self {
        chain.encode()
    }
}

impl Chain {
    pub fn new(
        chain_id: impl Into<String>,
        genesis_hash: [u8; 48],
        protocol_version: u32,
    ) -> Result<Self, Error> {
        let chain_id = chain_id.into();
        if chain_id.len() > 64 {
            return Err(Error::Length);
        }
        if !chain_id.is_ascii() {
            return Err(Error::InvalidAscii);
        }
        Ok(Self {
            chain_id,
            genesis_hash,
            protocol_version,
        })
    }

    pub fn chain_id(&self) -> &str {
        &self.chain_id
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![self.chain_id.len() as u8];
        out.extend_from_slice(self.chain_id.as_bytes());
        out.extend_from_slice(&self.genesis_hash);
        out.extend_from_slice(&self.protocol_version.to_be_bytes());
        out
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        Self::new(r.name()?, r.array()?, u32::from_be_bytes(r.array()?))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader(bytes);
        let chain = Self::read(&mut r)?;
        r.finish()?;
        Ok(chain)
    }
}

/// Constructed only with the sound numbers of COB-2 and canonical membership.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EssentialSubset {
    members: Vec<ValidatorId>,
    t: u16,
    q: u16,
}

impl<'de> serde::Deserialize<'de> for EssentialSubset {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Fields {
            members: Vec<ValidatorId>,
            t: u16,
            q: u16,
        }
        let fields = Fields::deserialize(d)?;
        Self::new(fields.members, fields.t, fields.q).map_err(serde::de::Error::custom)
    }
}

impl EssentialSubset {
    pub fn new(members: Vec<ValidatorId>, t: u16, q: u16) -> Result<Self, Error> {
        let n = members.len();
        if n > MAX_MEMBERS || !Self::sound(n, t, q) || !members.windows(2).all(|w| w[0] < w[1]) {
            return Err(Error::InvalidSubset);
        }
        Ok(Self { members, t, q })
    }

    pub fn sound(n: usize, t: u16, q: u16) -> bool {
        let (t, q) = (usize::from(t), usize::from(q));
        t <= n && q <= n && n.saturating_add(t) < 2 * q && 2 * t < q
    }

    pub fn members(&self) -> &[ValidatorId] {
        &self.members
    }
    pub fn t(&self) -> usize {
        self.t.into()
    }
    pub fn q(&self) -> usize {
        self.q.into()
    }

    /// The subset as it appears in a view, without the chain prefix.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(6 + 32 * self.members.len());
        self.write(&mut bytes);
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader(bytes);
        let mut remaining = MAX_MEMBERS;
        let subset = Self::read(&mut r, &mut remaining)?;
        r.finish()?;
        Ok(subset)
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.members.len() as u16).to_be_bytes());
        out.extend_from_slice(&self.t.to_be_bytes());
        out.extend_from_slice(&self.q.to_be_bytes());
        for member in &self.members {
            out.extend_from_slice(&member.0);
        }
    }

    fn read(r: &mut Reader<'_>, remaining: &mut usize) -> Result<Self, Error> {
        let n = usize::from(r.u16()?);
        *remaining = remaining.checked_sub(n).ok_or(Error::InvalidView)?;
        let (t, q) = (r.u16()?, r.u16()?);
        let mut members = Vec::with_capacity(n);
        for _ in 0..n {
            members.push(ValidatorId(r.array()?));
        }
        Self::new(members, t, q)
    }

    pub fn digest(&self, chain: &Chain) -> Digest {
        let mut bytes = chain.encode();
        self.write(&mut bytes);
        Digest::tagged(SUBSET_TAG, &bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustView {
    pub chain: Chain,
    pub owner: ValidatorId,
    pub number: u64,
    pub first_slot: u64,
    subsets: Vec<EssentialSubset>,
}

impl TrustView {
    pub fn new(
        chain: Chain,
        owner: ValidatorId,
        number: u64,
        first_slot: u64,
        subsets: Vec<EssentialSubset>,
    ) -> Result<Self, Error> {
        if first_slot == 0
            || subsets.is_empty()
            || subsets.iter().map(|s| s.members.len()).sum::<usize>() > MAX_MEMBERS
        {
            return Err(Error::InvalidView);
        }
        Ok(Self {
            chain,
            owner,
            number,
            first_slot,
            subsets,
        })
    }

    pub fn subsets(&self) -> &[EssentialSubset] {
        &self.subsets
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.chain.encode();
        out.extend_from_slice(&self.owner.0);
        out.extend_from_slice(&self.number.to_be_bytes());
        out.extend_from_slice(&self.first_slot.to_be_bytes());
        out.extend_from_slice(&(self.subsets.len() as u16).to_be_bytes());
        for subset in &self.subsets {
            subset.write(&mut out);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader(bytes);
        let view = Self::read(&mut r)?;
        r.finish()?;
        Ok(view)
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        let chain = Chain::read(r)?;
        let owner = ValidatorId(r.array()?);
        let (number, first_slot) = (r.u64()?, r.u64()?);
        let count = usize::from(r.u16()?);
        if !(1..=MAX_MEMBERS).contains(&count) {
            return Err(Error::InvalidView);
        }
        let mut remaining = MAX_MEMBERS;
        let mut subsets = Vec::with_capacity(count);
        for _ in 0..count {
            subsets.push(EssentialSubset::read(r, &mut remaining)?);
        }
        Self::new(chain, owner, number, first_slot, subsets)
    }

    pub fn digest(&self) -> Digest {
        Digest::tagged(VIEW_TAG, &self.encode())
    }

    pub fn sign(self, keys: &SignatureKeyPair) -> Result<SignedTrustView, Error> {
        let signature = sign(self.owner, keys, VIEW_TAG, &self.encode())?;
        Ok(SignedTrustView {
            view: self,
            signature,
            verified: true,
        })
    }
}

#[derive(Debug, Clone, Eq)]
pub struct SignedTrustView {
    view: TrustView,
    signature: Vec<u8>,
    // Private and immutable together with the exact signed bytes. A parsed
    // envelope can still be awaiting verification of its owner's signature.
    verified: bool,
}

impl PartialEq for SignedTrustView {
    fn eq(&self, other: &Self) -> bool {
        self.view == other.view && self.signature == other.signature
    }
}

impl SignedTrustView {
    pub fn view(&self) -> &TrustView {
        &self.view
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = self.view.encode();
        bytes.extend_from_slice(&self.signature);
        bytes
    }

    pub fn decode(bytes: &[u8], key: &[u8]) -> Result<Self, Error> {
        let (payload, sig) = split_signature(bytes)?;
        let view = TrustView::decode(payload)?;
        verify(view.owner, key, VIEW_TAG, payload, sig)?;
        Ok(Self {
            view,
            signature: sig.to_vec(),
            verified: true,
        })
    }

    /// Structural decode of an already-approved start view from state without
    /// repeating ML-DSA verification (COB-21 (5)). Keeps `verified = false` so
    /// `StartContent::validate` will never treat it as freshly verified.
    pub(super) fn decode_approved_unchecked(bytes: &[u8]) -> Result<Self, Error> {
        let (payload, sig) = split_signature(bytes)?;
        let view = TrustView::decode(payload)?;
        Ok(Self {
            view,
            signature: sig.to_vec(),
            verified: false,
        })
    }
}

fn split_signature(bytes: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let len = bytes
        .len()
        .checked_sub(ML_DSA_87_SIGNATURE_BYTES)
        .ok_or(Error::Length)?;
    Ok(bytes.split_at(len))
}

pub fn coin_tag(
    chain: &Chain,
    slot: u64,
    cob10_round: u32,
    cob8_round: Option<u32>,
) -> Result<Digest, Error> {
    if slot == 0 {
        return Err(Error::WrongSlot);
    }
    if cob8_round == Some(u32::MAX) {
        return Err(Error::InvalidRound);
    }
    Ok(Digest::coin_tag(chain, slot, cob10_round, cob8_round))
}

pub fn start_coin_tag(chain: &Chain, pk: &CoinKey) -> Digest {
    Digest::start_tag(chain, pk)
}

/// Signatures must be in ascending public-key order.
pub fn coin_value(tag: Digest, signatures: &[[u8; 48]]) -> Result<Digest, Error> {
    let n = u16::try_from(signatures.len()).map_err(|_| Error::Length)?;
    if n == 0 {
        return Err(Error::InvalidKey);
    }
    let mut bytes = tag.0.to_vec();
    bytes.extend(n.to_be_bytes());
    for sig in signatures {
        bytes.extend(sig);
    }
    Ok(Digest::tagged(COIN_VALUE_TAG, &bytes))
}

pub fn coin_bit(coin: Digest) -> bool {
    coin.0[47] & 1 != 0
}

pub fn check_cobalt_coin_key(bytes: &[u8; 96]) -> bool {
    postfiat_crypto_provider::cobalt_coin::validate_public_key(bytes).is_ok()
}

fn check_cobalt_coin_point(bytes: &[u8; 48]) -> bool {
    postfiat_crypto_provider::cobalt_coin::validate_signature_point(bytes).is_ok()
}

pub type CheckCoinKey<'a> = &'a dyn Fn(&[u8; 96]) -> bool;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CoinKey([u8; 96]);

impl std::borrow::Borrow<[u8; 96]> for CoinKey {
    fn borrow(&self) -> &[u8; 96] {
        self.as_bytes()
    }
}

impl CoinKey {
    pub fn new(bytes: [u8; 96], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        if (bytes[0] & 0x80) == 0 || (bytes[0] & 0x40) != 0 || !check(&bytes) {
            return Err(Error::InvalidKey);
        }
        Ok(Self(bytes))
    }

    /// Structural check on G2 header bits for already-approved coin points
    /// stored in `cobalt.state.active` without re-running BLS subgroup checks.
    pub(super) fn from_approved_bytes(
        bytes: [u8; 96],
        allow_identity: bool,
    ) -> Result<Self, Error> {
        let is_identity = bytes[0] == 0xc0 && bytes[1..].iter().all(|&b| b == 0);
        if is_identity {
            return if allow_identity {
                Ok(Self(bytes))
            } else {
                Err(Error::InvalidKey)
            };
        }
        if (bytes[0] & 0x80) == 0 || (bytes[0] & 0x40) != 0 {
            return Err(Error::InvalidKey);
        }
        Ok(Self(bytes))
    }

    /// Higher coefficients, unlike keys, may be the identity.
    pub fn coefficient(bytes: [u8; 96]) -> Result<Self, Error> {
        Self::checked_coefficient(bytes, &check_cobalt_coin_key)
    }

    fn checked_coefficient(bytes: [u8; 96], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        if bytes[0] == 0xc0 && bytes[1..].iter().all(|b| *b == 0) {
            return Ok(Self(bytes));
        }
        Self::new(bytes, check)
    }

    pub fn is_identity(&self) -> bool {
        self.0[0] & 0x40 != 0
    }

    pub fn as_bytes(&self) -> &[u8; 96] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatorAction {
    Add {
        block_key: Box<PublicKey>,
        bridge_key: BridgeKey,
    },
    Replace {
        block_key: Box<PublicKey>,
        bridge_key: BridgeKey,
    },
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmendmentBody {
    Validator {
        id: ValidatorId,
        action: ValidatorAction,
    },
    RuleSwitch {
        name: String,
        enabled: bool,
    },
    Setting {
        name: String,
        value: u64,
    },
    RemoveCoinKey {
        dealer: ValidatorId,
        key: CoinKey,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Amendment {
    pub chain: Chain,
    pub slot: u64,
    pub previous: Digest,
    pub body: AmendmentBody,
}

impl Amendment {
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        if self.slot == 0 {
            return Err(Error::WrongSlot);
        }
        let mut out = self.chain.encode();
        out.extend_from_slice(&self.slot.to_be_bytes());
        out.extend_from_slice(&self.previous.0);
        match &self.body {
            AmendmentBody::Validator { id, action } => {
                let (action, block_key, bridge_key): (u8, &PublicKey, &BridgeKey) = match action {
                    ValidatorAction::Add {
                        block_key,
                        bridge_key,
                    } => (1, block_key, bridge_key),
                    ValidatorAction::Replace {
                        block_key,
                        bridge_key,
                    } => (2, block_key, bridge_key),
                    ValidatorAction::Remove => (
                        3,
                        &[0; ML_DSA_87_PUBLIC_KEY_BYTES],
                        &[0; SLH_DSA_256S_PUBLIC_KEY_BYTES],
                    ),
                };
                if action != 3 {
                    validate_block_key(block_key)?;
                    validate_bridge_key(bridge_key)?;
                }
                out.extend_from_slice(&[1, action]);
                out.extend_from_slice(&id.0);
                out.extend_from_slice(block_key);
                out.extend_from_slice(bridge_key);
            }
            AmendmentBody::RuleSwitch { name, enabled } => {
                out.push(2);
                write_name(&mut out, name)?;
                out.push(u8::from(*enabled));
            }
            AmendmentBody::Setting { name, value } => {
                out.push(3);
                write_name(&mut out, name)?;
                out.extend_from_slice(&value.to_be_bytes());
            }
            AmendmentBody::RemoveCoinKey { dealer, key } => {
                if key.0[0] & 0x40 != 0 {
                    return Err(Error::InvalidKey);
                }
                out.extend_from_slice(&[4, 2]);
                out.extend_from_slice(&dealer.0);
                out.extend_from_slice(key.as_bytes());
            }
        }
        Ok(out)
    }

    pub fn decode(bytes: &[u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        let mut r = Reader(bytes);
        let amendment = Self::read(&mut r, check)?;
        r.finish()?;
        Ok(amendment)
    }

    fn read(r: &mut Reader<'_>, check: CheckCoinKey<'_>) -> Result<Self, Error> {
        let chain = Chain::read(r)?;
        let slot = r.u64()?;
        if slot == 0 {
            return Err(Error::WrongSlot);
        }
        let previous = Digest(r.array()?);
        let body = match r.byte()? {
            1 => {
                let action = r.byte()?;
                let id = ValidatorId(r.array()?);
                let block_key: PublicKey = r.array()?;
                let bridge_key: BridgeKey = r.array()?;
                let action = match action {
                    1 | 2 => {
                        validate_block_key(&block_key)?;
                        validate_bridge_key(&bridge_key)?;
                        if action == 1 {
                            ValidatorAction::Add {
                                block_key: Box::new(block_key),
                                bridge_key,
                            }
                        } else {
                            ValidatorAction::Replace {
                                block_key: Box::new(block_key),
                                bridge_key,
                            }
                        }
                    }
                    3 if block_key == [0; ML_DSA_87_PUBLIC_KEY_BYTES]
                        && bridge_key == [0; SLH_DSA_256S_PUBLIC_KEY_BYTES] =>
                    {
                        ValidatorAction::Remove
                    }
                    _ => return Err(Error::InvalidAction),
                };
                AmendmentBody::Validator { id, action }
            }
            2 => AmendmentBody::RuleSwitch {
                name: r.name()?,
                enabled: match r.byte()? {
                    0 => false,
                    1 => true,
                    _ => return Err(Error::InvalidAction),
                },
            },
            3 => AmendmentBody::Setting {
                name: r.name()?,
                value: r.u64()?,
            },
            4 if r.byte()? == 2 => AmendmentBody::RemoveCoinKey {
                dealer: ValidatorId(r.array()?),
                key: CoinKey::new(r.array()?, check)?,
            },
            _ => return Err(Error::InvalidAction),
        };
        Ok(Self {
            chain,
            slot,
            previous,
            body,
        })
    }

    pub fn digest(&self) -> Result<Digest, Error> {
        Ok(Digest::tagged(AMENDMENT_TAG, &self.encode()?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartValidator {
    pub cobalt_public_key: PublicKey,
    pub public_key_for_blocks: PublicKey,
    pub bridge_public_key: BridgeKey,
    pub ledger_name: String,
    pub first_view: SignedTrustView,
}

impl StartValidator {
    pub fn validator_id(&self) -> ValidatorId {
        ValidatorId(sha3_256_bytes(&self.cobalt_public_key))
    }

    pub fn former_id(&self) -> [u8; 32] {
        sha3_256_bytes(self.ledger_name.as_bytes())
    }

    pub fn committee_keys(&self) -> ValidatorKeys {
        ValidatorKeys::new(self.public_key_for_blocks, self.bridge_public_key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCoinSubset {
    pub subset: EssentialSubset,
    pub commitment: Vec<CoinKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCoinKey {
    pub dealer: ValidatorId,
    pub public_key: CoinKey,
    pub subsets: Vec<StartCoinSubset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartContent {
    pub chain: Chain,
    pub validators: Vec<StartValidator>,
    pub coin_keys: Vec<StartCoinKey>,
    pub w_ms: u64,
    pub d_ms: u64,
}

fn count16(len: usize) -> Result<[u8; 2], Error> {
    Ok(u16::try_from(len).map_err(|_| Error::Length)?.to_be_bytes())
}

fn nonempty_ordered<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> Result<(), Error> {
    count16(items.len())?;
    if items.is_empty() || !items.iter().map(key).is_sorted_by(|a, b| a < b) {
        return Err(Error::InvalidGenesis);
    }
    Ok(())
}

impl StartContent {
    // COB-21 (3) limits the validator list even though its wire count is u16.
    fn check_validator_count(count: usize) -> Result<(), Error> {
        if !(1..=255).contains(&count) {
            return Err(Error::InvalidGenesis);
        }
        Ok(())
    }

    pub(super) fn check_window_bounds(w_ms: u64, d_ms: u64) -> Result<(), Error> {
        use super::slots::CHECK_INTERVAL_MS;
        if [w_ms, d_ms]
            .iter()
            .any(|&v| v < CHECK_INTERVAL_MS || !v.is_multiple_of(CHECK_INTERVAL_MS))
            || w_ms.checked_add(d_ms).is_none()
        {
            return Err(Error::InvalidTime);
        }
        Ok(())
    }

    fn check_validators_layout(validators: &[StartValidator]) -> Result<(), Error> {
        Self::check_validator_count(validators.len())?;
        nonempty_ordered(validators, StartValidator::validator_id)?;
        let mut signing_keys = std::collections::BTreeSet::new();
        let mut bridge_keys = std::collections::BTreeSet::new();
        let mut ledger_names = std::collections::BTreeSet::new();
        for validator in validators {
            if !signing_keys.insert(&validator.public_key_for_blocks) {
                return Err(Error::InvalidGenesis);
            }
            validate_bridge_key(&validator.bridge_public_key)?;
            if !bridge_keys.insert(&validator.bridge_public_key) {
                return Err(Error::InvalidGenesis);
            }
            if !validator.ledger_name.is_ascii() {
                return Err(Error::InvalidAscii);
            }
            if !(1..=usize::from(u8::MAX)).contains(&validator.ledger_name.len()) {
                return Err(Error::Length);
            }
            if !ledger_names.insert(validator.ledger_name.as_str()) {
                return Err(Error::InvalidGenesis);
            }
        }
        Ok(())
    }

    fn check_validator_identities(
        chain: &Chain,
        validators: &[StartValidator],
    ) -> Result<std::collections::BTreeSet<ValidatorId>, Error> {
        let mut ids = std::collections::BTreeSet::new();
        for v in validators {
            let view = v.first_view.view();
            if view.chain != *chain {
                return Err(Error::WrongChain);
            }
            if view.first_slot != 1 {
                return Err(Error::InvalidView);
            }
            ValidatorId::from_public_key(&v.public_key_for_blocks)?;
            // A caller can freely reassemble the public validator list, so
            // always bind the immutable signed view to this validator's key.
            if ValidatorId::from_public_key(&v.cobalt_public_key)? != view.owner {
                return Err(Error::WrongSigner);
            }
            ids.insert(view.owner);
        }
        Ok(ids)
    }

    fn check_views_cover_coin_subsets(
        chain: &Chain,
        validators: &[StartValidator],
        ids: &std::collections::BTreeSet<ValidatorId>,
        required: &[std::collections::BTreeSet<Digest>],
    ) -> Result<(), Error> {
        for v in validators {
            let mut view_subsets = std::collections::BTreeSet::new();
            for s in &v.first_view.view().subsets {
                if s.members.iter().any(|m| !ids.contains(m)) {
                    return Err(Error::InvalidGenesis);
                }
                view_subsets.insert(s.digest(chain));
            }
            if required.iter().any(|key| key.is_disjoint(&view_subsets)) {
                return Err(Error::InvalidGenesis);
            }
        }
        Ok(())
    }

    // EssentialSubset, TrustView and CoinKey have private, checked constructors.
    // The commitment has no independent count on the wire.
    pub(super) fn check_layout(&self) -> Result<(), Error> {
        Self::check_validators_layout(&self.validators)?;
        nonempty_ordered(&self.coin_keys, |k| *k.public_key.as_bytes())?;
        let mut total_members = 0usize;
        for key in &self.coin_keys {
            if key.public_key.is_identity() {
                return Err(Error::InvalidKey);
            }
            nonempty_ordered(&key.subsets, |s| s.subset.digest(&self.chain))?;
            for s in &key.subsets {
                // COB-21 (3): at most 1,000 member occurrences across all subsets of all keys.
                total_members = total_members.saturating_add(s.subset.members.len());
                if total_members > MAX_MEMBERS {
                    return Err(Error::InvalidGenesis);
                }
                if s.commitment.len() != s.subset.t() + 1
                    || s.commitment.first() != Some(&key.public_key)
                {
                    return Err(Error::InvalidKey);
                }
            }
        }
        Ok(())
    }

    fn check_content(&self) -> Result<(), Error> {
        Self::check_window_bounds(self.w_ms, self.d_ms)?;
        self.check_layout()?;
        let ids = Self::check_validator_identities(&self.chain, &self.validators)?;
        // COB-21 (3): every dealer and every member of a coin subset or first
        // view must be a start validator, and each first view must contain a
        // subset of each coin key. Check these cheaply before ML-DSA verifies.
        let mut required = Vec::with_capacity(self.coin_keys.len());
        for k in &self.coin_keys {
            if !ids.contains(&k.dealer) {
                return Err(Error::InvalidGenesis);
            }
            let mut key_subsets = std::collections::BTreeSet::new();
            for s in &k.subsets {
                if s.subset.members.iter().any(|m| !ids.contains(m)) {
                    return Err(Error::InvalidGenesis);
                }
                key_subsets.insert(s.subset.digest(&self.chain));
            }
            required.push(key_subsets);
        }
        Self::check_views_cover_coin_subsets(&self.chain, &self.validators, &ids, &required)?;
        for v in &self.validators {
            if !v.first_view.verified {
                let view = v.first_view.view();
                verify(
                    view.owner,
                    &v.cobalt_public_key,
                    VIEW_TAG,
                    &view.encode(),
                    &v.first_view.signature,
                )?;
            }
        }
        Ok(())
    }

    /// COB-21 (3), excluding the ledger and running-committee checks.
    pub fn validate(&self, start_x_ms: u64) -> Result<(), Error> {
        Self::check_window_bounds(self.w_ms, self.d_ms)?;
        if self.w_ms + self.d_ms >= start_x_ms {
            return Err(Error::InvalidTime);
        }
        self.check_content()
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.check_layout()?;
        let mut out = self.chain.encode();
        out.extend(count16(self.validators.len())?);
        for v in &self.validators {
            out.extend_from_slice(&v.cobalt_public_key);
            out.extend_from_slice(&v.public_key_for_blocks);
            out.extend_from_slice(&v.bridge_public_key);
            write_name(&mut out, &v.ledger_name)?;
            out.extend(v.first_view.encode());
        }
        out.extend(count16(self.coin_keys.len())?);
        for k in &self.coin_keys {
            out.extend(k.dealer.0);
            out.extend_from_slice(k.public_key.as_bytes());
            out.extend(count16(k.subsets.len())?);
            for s in &k.subsets {
                s.subset.write(&mut out);
                for point in &s.commitment {
                    out.extend_from_slice(point.as_bytes());
                }
            }
        }
        out.extend(self.w_ms.to_be_bytes());
        out.extend(self.d_ms.to_be_bytes());
        Ok(out)
    }

    pub fn decode(bytes: &[u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        struct RawCoinSubset {
            subset: EssentialSubset,
            commitment: Vec<[u8; 96]>,
        }
        struct RawCoinKey {
            dealer: ValidatorId,
            public_key: [u8; 96],
            subsets: Vec<RawCoinSubset>,
        }

        let mut r = Reader::bounded(bytes)?;
        let chain = Chain::read(&mut r)?;
        let count = usize::from(r.u16()?);
        Self::check_validator_count(count)?;
        let mut validators = Vec::with_capacity(count);
        for _ in 0..count {
            validators.push(StartValidator {
                cobalt_public_key: r.array()?,
                public_key_for_blocks: r.array()?,
                bridge_public_key: r.array()?,
                ledger_name: r.name()?,
                first_view: SignedTrustView {
                    view: TrustView::read(&mut r)?,
                    signature: r.take(ML_DSA_87_SIGNATURE_BYTES)?.to_vec(),
                    verified: false,
                },
            });
        }
        let mut raw_coin_keys = Vec::new();
        // COB-21 (3): at most 1,000 member occurrences across all subsets of all keys.
        let mut remaining_members = MAX_MEMBERS;
        for _ in 0..r.u16()? {
            let dealer = ValidatorId(r.array()?);
            let public_key = r.array()?;
            let mut subsets = Vec::new();
            for _ in 0..r.u16()? {
                let subset =
                    EssentialSubset::read(&mut r, &mut remaining_members).map_err(|e| match e {
                        Error::InvalidView => Error::InvalidGenesis,
                        other => other,
                    })?;
                let commitment = (0..=subset.t())
                    .map(|_| r.array())
                    .collect::<Result<Vec<_>, _>>()?;
                subsets.push(RawCoinSubset { subset, commitment });
            }
            raw_coin_keys.push(RawCoinKey {
                dealer,
                public_key,
                subsets,
            });
        }
        let total_members: usize = raw_coin_keys
            .iter()
            .flat_map(|k| &k.subsets)
            .map(|s| s.subset.members.len())
            .sum();
        if total_members > MAX_MEMBERS {
            return Err(Error::InvalidGenesis);
        }
        let w_ms = r.u64()?;
        let d_ms = r.u64()?;
        r.finish()?;

        // Check layout, trailing bytes, first slot, W/D, membership, subset
        // coverage and ALL G2 header bits (including higher coefficients)
        // before any BLS point check or ML-DSA verify.
        Self::check_window_bounds(w_ms, d_ms)?;
        Self::check_validators_layout(&validators)?;
        nonempty_ordered(&raw_coin_keys, |k| k.public_key)?;
        let ids = Self::check_validator_identities(&chain, &validators)?;
        let mut required = Vec::with_capacity(raw_coin_keys.len());
        let is_canonical_identity =
            |bytes: &[u8; 96]| bytes[0] == 0xc0 && bytes[1..].iter().all(|&b| b == 0);
        let valid_header_bits = |bytes: &[u8; 96], allow_identity: bool| {
            if is_canonical_identity(bytes) {
                allow_identity
            } else {
                (bytes[0] & 0x80) != 0 && (bytes[0] & 0x40) == 0
            }
        };
        for key in &raw_coin_keys {
            if !valid_header_bits(&key.public_key, false) {
                return Err(Error::InvalidKey);
            }
            if !ids.contains(&key.dealer) {
                return Err(Error::InvalidGenesis);
            }
            nonempty_ordered(&key.subsets, |s| s.subset.digest(&chain))?;
            let mut key_subsets = std::collections::BTreeSet::new();
            for s in &key.subsets {
                if s.commitment.len() != s.subset.t() + 1
                    || s.commitment.first() != Some(&key.public_key)
                {
                    return Err(Error::InvalidKey);
                }
                for (i, point) in s.commitment.iter().enumerate() {
                    if !valid_header_bits(point, i != 0) {
                        return Err(Error::InvalidKey);
                    }
                }
                if s.subset.members.iter().any(|m| !ids.contains(m)) {
                    return Err(Error::InvalidGenesis);
                }
                key_subsets.insert(s.subset.digest(&chain));
            }
            required.push(key_subsets);
        }
        Self::check_views_cover_coin_subsets(&chain, &validators, &ids, &required)?;

        // Check each distinct non-identity G2 point once.
        let mut checked_points = std::collections::BTreeSet::new();
        let mut validate_point = |bytes: [u8; 96], allow_identity: bool| {
            if is_canonical_identity(&bytes) {
                return if allow_identity {
                    Ok(CoinKey(bytes))
                } else {
                    Err(Error::InvalidKey)
                };
            }
            if checked_points.insert(bytes) && !check(&bytes) {
                return Err(Error::InvalidKey);
            }
            Ok(CoinKey(bytes))
        };
        let mut coin_keys = Vec::with_capacity(raw_coin_keys.len());
        for key in raw_coin_keys {
            let public_key = validate_point(key.public_key, false)?;
            let mut subsets = Vec::with_capacity(key.subsets.len());
            for s in key.subsets {
                let commitment = s
                    .commitment
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| validate_point(p, i != 0))
                    .collect::<Result<Vec<_>, _>>()?;
                subsets.push(StartCoinSubset {
                    subset: s.subset,
                    commitment,
                });
            }
            coin_keys.push(StartCoinKey {
                dealer: key.dealer,
                public_key,
                subsets,
            });
        }

        // Verify ML-DSA signatures last.
        for validator in &mut validators {
            let view = validator.first_view.view();
            verify(
                view.owner,
                &validator.cobalt_public_key,
                VIEW_TAG,
                &view.encode(),
                &validator.first_view.signature,
            )?;
            validator.first_view.verified = true;
        }
        Ok(Self {
            chain,
            validators,
            coin_keys,
            w_ms,
            d_ms,
        })
    }

    /// Construct `StartContent` from already-approved parts stored in
    /// `cobalt.state.active` (COB-21 (5)), checking structural invariants
    /// without repeating BLS point checks or ML-DSA view verifications.
    pub(super) fn from_approved_parts(
        chain: Chain,
        validators: Vec<StartValidator>,
        coin_keys: Vec<StartCoinKey>,
        w_ms: u64,
        d_ms: u64,
    ) -> Result<Self, Error> {
        Self::check_window_bounds(w_ms, d_ms)?;
        let content = Self {
            chain,
            validators,
            coin_keys,
            w_ms,
            d_ms,
        };
        content.check_layout()?;
        let ids = Self::check_validator_identities(&content.chain, &content.validators)?;
        let mut required = Vec::with_capacity(content.coin_keys.len());
        for k in &content.coin_keys {
            if !ids.contains(&k.dealer) {
                return Err(Error::InvalidGenesis);
            }
            let mut key_subsets = std::collections::BTreeSet::new();
            for s in &k.subsets {
                if s.subset.members.iter().any(|m| !ids.contains(m)) {
                    return Err(Error::InvalidGenesis);
                }
                key_subsets.insert(s.subset.digest(&content.chain));
            }
            required.push(key_subsets);
        }
        Self::check_views_cover_coin_subsets(&content.chain, &content.validators, &ids, &required)?;
        Ok(content)
    }

    /// Structural decode of already-approved start content at Block C (COB-21 (5))
    /// without repeating BLS point checks or ML-DSA view signature verifications.
    /// Keeps `first_view.verified = false` so `StartContent::validate` never
    /// treats decoded bytes as freshly verified.
    pub(super) fn decode_approved_unchecked(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::bounded(bytes)?;
        let chain = Chain::read(&mut r)?;
        let count = usize::from(r.u16()?);
        Self::check_validator_count(count)?;
        let mut validators = Vec::with_capacity(count);
        for _ in 0..count {
            validators.push(StartValidator {
                cobalt_public_key: r.array()?,
                public_key_for_blocks: r.array()?,
                bridge_public_key: r.array()?,
                ledger_name: r.name()?,
                first_view: SignedTrustView {
                    view: TrustView::read(&mut r)?,
                    signature: r.take(ML_DSA_87_SIGNATURE_BYTES)?.to_vec(),
                    verified: false,
                },
            });
        }
        let mut coin_keys = Vec::new();
        let mut remaining_members = MAX_MEMBERS;
        for _ in 0..r.u16()? {
            let dealer = ValidatorId(r.array()?);
            let public_key = CoinKey(r.array()?);
            let mut subsets = Vec::new();
            for _ in 0..r.u16()? {
                let subset =
                    EssentialSubset::read(&mut r, &mut remaining_members).map_err(|e| match e {
                        Error::InvalidView => Error::InvalidGenesis,
                        other => other,
                    })?;
                let commitment = (0..=subset.t())
                    .map(|_| Ok(CoinKey(r.array()?)))
                    .collect::<Result<Vec<_>, Error>>()?;
                subsets.push(StartCoinSubset { subset, commitment });
            }
            coin_keys.push(StartCoinKey {
                dealer,
                public_key,
                subsets,
            });
        }
        let w_ms = r.u64()?;
        let d_ms = r.u64()?;
        r.finish()?;
        Self::from_approved_parts(chain, validators, coin_keys, w_ms, d_ms)
    }

    /// Digest of a canonical start content. Validate locally constructed content first.
    pub fn digest(&self) -> Digest {
        Digest::tagged(
            START_CONTENT_TAG,
            &self.encode().expect("canonical start content"),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedAmendment {
    pub time_ms: u64,
    pub amendment: Amendment,
}

fn check_list_order(entries: &[ListedAmendment]) -> Result<(), Error> {
    if !entries.is_sorted_by(|a, b| a.amendment.slot < b.amendment.slot) {
        return Err(Error::WrongSlot);
    }
    Ok(())
}

fn visit_amendments(
    entries: &[ListedAmendment],
    header_bytes: usize,
    mut visit: impl FnMut(&ListedAmendment, Vec<u8>),
) -> Result<(), Error> {
    count16(entries.len())?;
    check_list_order(entries)?;
    let mut len = header_bytes + 2;
    for entry in entries {
        let amendment = entry.amendment.encode()?;
        len += 8 + amendment.len();
        if len > MAX_MESSAGE_BYTES {
            return Err(Error::MessageTooLarge);
        }
        visit(entry, amendment);
    }
    Ok(())
}

fn write_amendment_list(out: &mut Vec<u8>, entries: &[ListedAmendment]) -> Result<(), Error> {
    let header_bytes = out.len();
    out.extend(count16(entries.len())?);
    visit_amendments(entries, header_bytes, |entry, amendment| {
        out.extend(entry.time_ms.to_be_bytes());
        out.extend(amendment);
    })
}

/// COB-17 (6). The voted list starts with its count. Z has its own header field.
pub fn encode_amendment_list(entries: &[ListedAmendment]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    write_amendment_list(&mut out, entries)?;
    Ok(out)
}

pub fn decode_amendment_list(
    bytes: &[u8],
    check: CheckCoinKey<'_>,
) -> Result<Vec<ListedAmendment>, Error> {
    let mut r = Reader::bounded(bytes)?;
    let mut entries = Vec::new();
    for _ in 0..r.u16()? {
        entries.push(ListedAmendment {
            time_ms: r.u64()?,
            amendment: Amendment::read(&mut r, check)?,
        });
    }
    r.finish()?;
    check_list_order(&entries)?;
    Ok(entries)
}

pub fn amendment_list_digest(entries: &[ListedAmendment]) -> Result<Digest, Error> {
    Ok(Digest::tagged(
        AMENDMENT_LIST_TAG,
        &encode_amendment_list(entries)?,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CobaltBlockFields {
    pub z_ms: u64,
    pub listed: Vec<ListedAmendment>,
}

impl CobaltBlockFields {
    /// Validate the canonical encodings and size without buffering a second
    /// copy of the list. Replay also needs each original ratification value.
    pub(super) fn checked_values(&self) -> Result<Vec<(u64, Value)>, Error> {
        let mut values = Vec::new();
        visit_amendments(&self.listed, 8, |entry, bytes| {
            values.push((
                entry.amendment.slot,
                Value {
                    amendment_digest: Digest::tagged(AMENDMENT_TAG, &bytes),
                    time: entry.time_ms,
                },
            ));
        })?;
        Ok(values)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut out = self.z_ms.to_be_bytes().to_vec();
        write_amendment_list(&mut out, &self.listed)?;
        Ok(out)
    }

    pub fn decode(bytes: &[u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        let mut r = Reader::bounded(bytes)?;
        let z_ms = r.u64()?;
        let listed = decode_amendment_list(r.0, check)?;
        Ok(Self { z_ms, listed })
    }
}

/// Type 25 echoes the exact request, including its type byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DontHaveRequest {
    GetView(ValidatorId),
    GetAmendment(Digest),
    GetMessages {
        first_slot: u64,
        first_time: u64,
        senders: Vec<ValidatorId>,
        start: u8,
        mark: Digest,
    },
    GetKey(ValidatorId),
}

// The same cursor is used in a request and its DONT-HAVE echo.
fn check_cursor(
    slot: u64,
    time: u64,
    ids: &[ValidatorId],
    start: u8,
    mark: Digest,
) -> Result<(), Error> {
    if slot == 0 {
        return Err(Error::WrongSlot);
    }
    if !time.is_multiple_of(super::slots::CHECK_INTERVAL_MS) {
        return Err(Error::InvalidTime);
    }
    if ids.len() > usize::from(u16::MAX) {
        return Err(Error::Length);
    }
    if !ids.windows(2).all(|w| w[0] < w[1]) || start > 2 || (start == 0 && mark != Digest([0; 48]))
    {
        return Err(Error::InvalidValueSet);
    }
    Ok(())
}

fn write_cursor(
    out: &mut Vec<u8>,
    slot: u64,
    time: u64,
    ids: &[ValidatorId],
    start: u8,
    mark: Digest,
) -> Result<(), Error> {
    check_cursor(slot, time, ids, start, mark)?;
    out.extend_from_slice(&slot.to_be_bytes());
    out.extend_from_slice(&time.to_be_bytes());
    out.extend_from_slice(&(ids.len() as u16).to_be_bytes());
    for id in ids {
        out.extend_from_slice(&id.0);
    }
    out.push(start);
    out.extend_from_slice(&mark.0);
    Ok(())
}

impl DontHaveRequest {
    fn read(kind: u8, r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(match kind {
            20 => Self::GetView(ValidatorId(r.array()?)),
            22 => Self::GetAmendment(Digest(r.array()?)),
            24 => {
                let first_slot = r.u64()?;
                let first_time = r.u64()?;
                let count = usize::from(r.u16()?);
                if count * 32 + 49 > r.0.len() {
                    return Err(Error::Length);
                }
                let mut senders = Vec::with_capacity(count);
                for _ in 0..count {
                    senders.push(ValidatorId(r.array()?));
                }
                let start = r.byte()?;
                let mark = Digest(r.array()?);
                check_cursor(first_slot, first_time, &senders, start, mark)?;
                Self::GetMessages {
                    first_slot,
                    first_time,
                    senders,
                    start,
                    mark,
                }
            }
            26 => Self::GetKey(ValidatorId(r.array()?)),
            _ => return Err(Error::UnsupportedType(kind)),
        })
    }

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        match self {
            Self::GetView(id) => {
                out.push(20);
                out.extend_from_slice(&id.0);
            }
            Self::GetAmendment(d) => {
                out.push(22);
                out.extend_from_slice(&d.0);
            }
            Self::GetMessages {
                first_slot,
                first_time,
                senders,
                start,
                mark,
            } => {
                out.push(24);
                write_cursor(out, *first_slot, *first_time, senders, *start, *mark)?;
            }
            Self::GetKey(id) => {
                out.push(26);
                out.extend_from_slice(&id.0);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageBody {
    /// The sender is the proposer. There is no second ID in an INIT.
    Init(Amendment),
    Echo {
        proposer: ValidatorId,
        amendment_digest: Digest,
    },
    Ready {
        proposer: ValidatorId,
        amendment_digest: Digest,
    },
    Check {
        time: u64,
        pairs: Vec<(u64, Digest)>,
    },
    Accept {
        amendment_digest: Digest,
        time: u64,
    },
    ValueInit {
        round: u32,
        value: Value,
    },
    ValueElect {
        round: u32,
        value: Value,
    },
    ValueFinish {
        round: u32,
        value: Value,
    },
    ValueCont {
        round: u32,
        values: Vec<Value>,
    },
    BinaryInit {
        cob10_round: u32,
        round: u32,
        bit: bool,
    },
    BinaryAux {
        cob10_round: u32,
        round: u32,
        bit: bool,
    },
    BinaryFinish {
        cob10_round: u32,
        round: u32,
        bit: bool,
    },
    BinaryConf {
        cob10_round: u32,
        round: u32,
        set: BitSet,
    },
    Share {
        tag: Digest,
        public_key: CoinKey,
        subset_digest: Digest,
        place: u16,
        share: [u8; 48],
    },
    Coin {
        tag: Digest,
        public_key: CoinKey,
        signature: [u8; 48],
    },
    Portion {
        request_digest: Digest,
        count: u32,
        more: u8,
    },
    GetView(ValidatorId),
    View(SignedTrustView),
    GetAmendment(Digest),
    Amendment(Amendment),
    GetMessages {
        first_slot: u64,
        first_time: u64,
        senders: Vec<ValidatorId>,
        start: u8,
        mark: Digest,
    },
    DontHave(DontHaveRequest),
    GetKey(ValidatorId),
    Key(Box<PublicKey>),
}

impl MessageBody {
    pub fn type_code(&self) -> u8 {
        match self {
            Self::Init(_) => 1,
            Self::Echo { .. } => 2,
            Self::Ready { .. } => 3,
            Self::Check { .. } => 4,
            Self::Accept { .. } => 5,
            Self::ValueInit { .. } => 6,
            Self::ValueElect { .. } => 7,
            Self::ValueFinish { .. } => 8,
            Self::ValueCont { .. } => 9,
            Self::BinaryInit { .. } => 10,
            Self::BinaryAux { .. } => 11,
            Self::BinaryFinish { .. } => 12,
            Self::BinaryConf { .. } => 13,
            Self::Share { .. } => 15,
            Self::Coin { .. } => 16,
            Self::Portion { .. } => 31,
            Self::GetView(_) => 20,
            Self::View(_) => 21,
            Self::GetAmendment(_) => 22,
            Self::Amendment(_) => 23,
            Self::GetMessages { .. } => 24,
            Self::DontHave(_) => 25,
            Self::GetKey(_) => 26,
            Self::Key(_) => 27,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub chain: Chain,
    pub sender: ValidatorId,
    pub slot: u64,
    pub body: MessageBody,
}

impl Message {
    fn validate(&self) -> Result<(), Error> {
        use MessageBody::*;
        match &self.body {
            Init(a) | Amendment(a) if a.chain != self.chain => Err(Error::WrongChain),
            Init(a) if a.slot != self.slot => Err(Error::WrongSlot),
            Check { time, .. } | Accept { time, .. }
                if *time == 0 || !time.is_multiple_of(super::slots::CHECK_INTERVAL_MS) =>
            {
                Err(Error::InvalidTime)
            }
            Check { pairs, .. } if self.slot == 0 => {
                if pairs.len() > u16::MAX as usize {
                    return Err(Error::Length);
                }
                if pairs.iter().any(|(k, _)| *k == 0) {
                    return Err(Error::WrongSlot);
                }
                if !pairs.windows(2).all(|w| w[0] < w[1]) {
                    return Err(Error::InvalidValueSet);
                }
                // COB-14 (1) / COB-20 (4): at most 9 open slot numbers in the sender's window.
                if let (Some(&(lo, _)), Some(&(hi, _))) = (pairs.first(), pairs.last()) {
                    if hi - lo > super::slots::MAX_FUTURE_SLOTS {
                        return Err(Error::WrongSlot);
                    }
                }
                Ok(())
            }
            Share { place: 0, .. } => Err(Error::InvalidSubset),
            Share { public_key, .. } | Coin { public_key, .. } if public_key.0[0] & 0x40 != 0 => {
                Err(Error::InvalidKey)
            }
            Share { .. } => Ok(()),
            ValueInit { round: 0, .. } => Err(Error::InvalidRound),
            ValueCont { values, .. } if self.slot > 0 => Value::check_cont(&self.chain, values),
            BinaryFinish { round, .. } if *round != 0 => Err(Error::InvalidRound),
            BinaryInit { round, .. } | BinaryAux { round, .. } | BinaryConf { round, .. }
                if *round == u32::MAX =>
            {
                Err(Error::InvalidRound)
            }
            Init(_)
            | Echo { .. }
            | Ready { .. }
            | Accept { .. }
            | ValueInit { .. }
            | ValueElect { .. }
            | ValueFinish { .. }
            | BinaryInit { .. }
            | BinaryAux { .. }
            | BinaryFinish { .. }
            | BinaryConf { .. }
            | Coin { .. }
                if self.slot > 0 =>
            {
                Ok(())
            }
            View(v) if v.view().chain != self.chain => Err(Error::WrongChain),
            Key(pk) if self.slot == 0 => validate_block_key(pk.as_ref()),
            Portion { count, more, .. } if *more > 1 || (*count == 0 && *more == 1) => {
                Err(Error::InvalidValueSet)
            }
            Portion { .. }
            | GetView(_)
            | View(_)
            | GetAmendment(_)
            | Amendment(_)
            | GetMessages { .. }
            | DontHave(_)
            | GetKey(_)
                if self.slot == 0 =>
            {
                Ok(())
            }
            _ => Err(Error::WrongSlot),
        }
    }

    pub fn payload(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let mut out = self.chain.encode();
        out.extend_from_slice(&self.sender.0);
        out.extend_from_slice(&self.slot.to_be_bytes());
        out.push(self.body.type_code());
        match &self.body {
            MessageBody::Init(a) | MessageBody::Amendment(a) => out.extend(a.encode()?),
            MessageBody::Echo {
                proposer,
                amendment_digest,
            }
            | MessageBody::Ready {
                proposer,
                amendment_digest,
            } => {
                out.extend_from_slice(&proposer.0);
                out.extend_from_slice(&amendment_digest.0);
            }
            MessageBody::Check { time, pairs } => {
                out.extend_from_slice(&time.to_be_bytes());
                out.extend_from_slice(&(pairs.len() as u16).to_be_bytes());
                for (slot, digest) in pairs {
                    out.extend_from_slice(&slot.to_be_bytes());
                    out.extend_from_slice(&digest.0);
                }
            }
            MessageBody::Accept {
                amendment_digest,
                time,
            } => {
                out.extend_from_slice(&amendment_digest.0);
                out.extend_from_slice(&time.to_be_bytes());
            }
            MessageBody::ValueInit { round, value }
            | MessageBody::ValueElect { round, value }
            | MessageBody::ValueFinish { round, value } => {
                out.extend_from_slice(&round.to_be_bytes());
                out.extend_from_slice(&value.encode());
            }
            MessageBody::ValueCont { round, values } => {
                out.extend_from_slice(&round.to_be_bytes());
                out.extend_from_slice(&(values.len() as u32).to_be_bytes());
                for value in values {
                    out.extend_from_slice(&value.encode());
                }
            }
            MessageBody::BinaryInit {
                cob10_round,
                round,
                bit,
            }
            | MessageBody::BinaryAux {
                cob10_round,
                round,
                bit,
            }
            | MessageBody::BinaryFinish {
                cob10_round,
                round,
                bit,
            } => {
                out.extend_from_slice(&cob10_round.to_be_bytes());
                out.extend_from_slice(&round.to_be_bytes());
                out.push(u8::from(*bit));
            }
            MessageBody::BinaryConf {
                cob10_round,
                round,
                set,
            } => {
                out.extend_from_slice(&cob10_round.to_be_bytes());
                out.extend_from_slice(&round.to_be_bytes());
                out.push(*set as u8);
            }
            MessageBody::Share {
                tag,
                public_key,
                subset_digest,
                place,
                share,
            } => {
                out.extend(tag.0);
                out.extend(public_key.as_bytes());
                out.extend(subset_digest.0);
                out.extend(place.to_be_bytes());
                out.extend(share);
            }
            MessageBody::Coin {
                tag,
                public_key,
                signature,
            } => {
                out.extend(tag.0);
                out.extend(public_key.as_bytes());
                out.extend(signature);
            }
            MessageBody::Portion {
                request_digest,
                count,
                more,
            } => {
                out.extend(request_digest.0);
                out.extend(count.to_be_bytes());
                out.push(*more);
            }
            MessageBody::GetView(id) | MessageBody::GetKey(id) => out.extend_from_slice(&id.0),
            MessageBody::View(v) => out.extend(v.encode()),
            MessageBody::GetAmendment(d) => out.extend_from_slice(&d.0),
            MessageBody::GetMessages {
                first_slot,
                first_time,
                senders,
                start,
                mark,
            } => write_cursor(&mut out, *first_slot, *first_time, senders, *start, *mark)?,
            MessageBody::DontHave(request) => request.write(&mut out)?,
            MessageBody::Key(pk) => out.extend_from_slice(pk.as_ref()),
        }
        Ok(out)
    }

    pub fn digest(&self) -> Result<Digest, Error> {
        Ok(Digest::tagged(MESSAGE_TAG, &self.payload()?))
    }

    pub fn encode(&self, keys: Option<&SignatureKeyPair>) -> Result<Vec<u8>, Error> {
        let mut bytes = self.payload()?;
        let is_signed = !matches!(self.body, MessageBody::GetKey(_) | MessageBody::Key(_));
        let signed_len = if is_signed {
            bytes.len() + ML_DSA_87_SIGNATURE_BYTES
        } else {
            bytes.len()
        };
        if matches!(self.body, MessageBody::Check { .. }) && signed_len > MAX_CHECK_BYTES {
            return Err(Error::MessageTooLarge);
        }
        if signed_len > MAX_MESSAGE_BYTES {
            return Err(Error::Length);
        }
        if is_signed {
            let keys = keys.ok_or(Error::WrongSigner)?;
            bytes.extend(sign(self.sender, keys, MESSAGE_TAG, &bytes)?);
        }
        let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
        frame.extend(bytes);
        Ok(frame)
    }

    pub fn decode(
        frame: &[u8],
        key: Option<&[u8]>,
        check: CheckCoinKey<'_>,
    ) -> Result<Self, Error> {
        Self::decode_with_view_key(frame, key, key, check)
    }

    /// A peer can return another validator's signed view. The two keys
    /// then authenticate different signatures and different identities.
    pub fn decode_with_view_key(
        frame: &[u8],
        key: Option<&[u8]>,
        owner_key: Option<&[u8]>,
        check: CheckCoinKey<'_>,
    ) -> Result<Self, Error> {
        let parsed = ParsedFrame::parse(frame, check)?;
        if !matches!(
            parsed.message.body,
            MessageBody::GetKey(_) | MessageBody::Key(_)
        ) {
            parsed.verify_with_view_key(key.ok_or(Error::WrongSigner)?, owner_key)?;
        }
        Ok(parsed.message)
    }
}

/// Carry transport checks across the queue without trusting a caller's
/// flag or letting a different frame inherit a verified signature.
#[derive(Debug)]
pub struct CheckedFrame {
    message: Message,
    digest: [u8; 32],
    authenticated: bool,
}

impl CheckedFrame {
    /// Gossip still needs the engine's sender and ML-DSA checks.
    pub fn coin(frame: &[u8]) -> Result<Self, Error> {
        Self::coin_with_check(frame, &check_cobalt_coin_key)
    }

    pub(super) fn coin_with_check(frame: &[u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        let message = ParsedFrame::parse(frame, check)?.message;
        if !matches!(
            message.body,
            MessageBody::Share { .. } | MessageBody::Coin { .. }
        ) {
            return Err(Error::UnexpectedCoin);
        }
        Ok(Self {
            message,
            digest: sha3_256_bytes(frame),
            authenticated: false,
        })
    }

    pub fn reply(frame: &[u8], peer: &[u8], owner: Option<&[u8]>) -> Result<Self, Error> {
        let message =
            Message::decode_with_view_key(frame, Some(peer), owner, &check_cobalt_coin_key)?;
        if !matches!(message.body.type_code(), 21 | 23 | 25 | 27) {
            return Err(Error::UnsupportedType(message.body.type_code()));
        }
        Ok(Self::verified(frame, message))
    }

    pub(super) fn verified(frame: &[u8], message: Message) -> Self {
        Self {
            message,
            digest: sha3_256_bytes(frame),
            authenticated: true,
        }
    }

    pub fn message(&self) -> &Message {
        &self.message
    }

    pub(super) fn bind(self, frame: &[u8]) -> Result<ParsedFrame<'_>, Error> {
        if sha3_256_bytes(frame) != self.digest {
            return Err(Error::InconsistentLog);
        }
        let pending = if self.authenticated {
            None
        } else {
            Some(split_signature(&frame[4..])?)
        };
        Ok(ParsedFrame {
            message: self.message,
            pending,
        })
    }
}

/// The engine checks the sender against its view before verification.
/// The parsed message must never affect a run until authenticated.
pub(super) struct ParsedFrame<'a> {
    pub message: Message,
    // None only after successful verification of the exact same bytes.
    pending: Option<(&'a [u8], &'a [u8])>,
}

/// Inspect a CONT without allocating its potentially 64 MiB value table.
/// Only used to decline storage. Admitted messages still go through the
/// complete canonical parser and signature checks below.
pub(super) struct ContRef<'a> {
    pub sender: ValidatorId,
    pub slot: u64,
    pub round: u32,
    values: &'a [u8],
}

impl<'a> ContRef<'a> {
    pub fn read(frame: &'a [u8], chain: &Chain) -> Option<Self> {
        let mut r = Reader(frame);
        let len = r.u32().ok()? as usize;
        if len != r.0.len() || len > MAX_MESSAGE_BYTES {
            return None;
        }
        let mut fields = Reader(r.0.strip_prefix(chain.encode().as_slice())?);
        let sender = ValidatorId(fields.array().ok()?);
        let slot = fields.u64().ok()?;
        if fields.byte().ok()? != 9 || slot == 0 {
            return None;
        }
        let round = fields.u32().ok()?;
        let count = fields.u32().ok()? as usize;
        let (values, _) = split_signature(fields.0).ok()?;
        (count.checked_mul(Value::WIDTH)? == values.len()).then_some(Self {
            sender,
            slot,
            round,
            values,
        })
    }

    pub fn values(&self) -> impl Iterator<Item = Value> + '_ {
        self.values
            .chunks_exact(Value::WIDTH)
            .map(|bytes| Value::read(&mut Reader(bytes)).expect("fixed-width value"))
    }
}

impl<'a> ParsedFrame<'a> {
    pub fn parse(frame: &'a [u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        Self::read(frame, check, &check_cobalt_coin_point, false)
    }

    pub fn parse_run(frame: &'a [u8], check: CheckCoinKey<'_>) -> Result<Self, Error> {
        Self::read(frame, check, &check_cobalt_coin_point, true)
    }

    fn read(
        frame: &'a [u8],
        check: CheckCoinKey<'_>,
        check_point: &dyn Fn(&[u8; 48]) -> bool,
        fixed: bool,
    ) -> Result<Self, Error> {
        let point = |bytes| {
            check_point(&bytes)
                .then_some(bytes)
                .ok_or(Error::InvalidSignature)
        };
        let mut r = Reader(frame);
        let len = u32::from_be_bytes(r.array()?) as usize;
        if len > MAX_MESSAGE_BYTES || len != r.0.len() {
            return Err(Error::Length);
        }
        let bytes = r.0;
        let chain = Chain::read(&mut r)?;
        let sender = ValidatorId(r.array()?);
        let slot = r.u64()?;
        let kind = r.byte()?;
        if !matches!(kind, 1..=13 | 15 | 16 | 20..=27 | 31)
            || (fixed && matches!(kind, 20 | 21 | 24..=27 | 31))
        {
            return Err(Error::UnsupportedType(kind));
        }
        let (payload, signature) = if matches!(kind, 26 | 27) {
            (bytes, &bytes[bytes.len()..])
        } else {
            split_signature(bytes)?
        };
        let header_len = bytes.len() - r.0.len();
        let mut fields = Reader(payload.get(header_len..).ok_or(Error::Length)?);
        let body = match kind {
            1 | 23 => {
                let amendment = Amendment::read(&mut fields, check)?;
                if kind == 1 {
                    MessageBody::Init(amendment)
                } else {
                    MessageBody::Amendment(amendment)
                }
            }
            2 | 3 => {
                let proposer = ValidatorId(fields.array()?);
                let amendment_digest = Digest(fields.array()?);
                if kind == 2 {
                    MessageBody::Echo {
                        proposer,
                        amendment_digest,
                    }
                } else {
                    MessageBody::Ready {
                        proposer,
                        amendment_digest,
                    }
                }
            }
            4 => {
                if bytes.len() > MAX_CHECK_BYTES {
                    return Err(Error::MessageTooLarge);
                }
                let time = fields.u64()?;
                let count = usize::from(fields.u16()?);
                if count > fields.0.len() / (8 + 48) {
                    return Err(Error::Length);
                }
                let mut pairs = Vec::with_capacity(count);
                for _ in 0..count {
                    pairs.push((fields.u64()?, Digest(fields.array()?)));
                }
                MessageBody::Check { time, pairs }
            }
            5 => MessageBody::Accept {
                amendment_digest: Digest(fields.array()?),
                time: fields.u64()?,
            },
            6..=8 => {
                let round = fields.u32()?;
                let value = Value::read(&mut fields)?;
                match kind {
                    6 => MessageBody::ValueInit { round, value },
                    7 => MessageBody::ValueElect { round, value },
                    _ => MessageBody::ValueFinish { round, value },
                }
            }
            9 => {
                let round = fields.u32()?;
                let count = fields.u32()? as usize;
                if count > fields.0.len() / Value::WIDTH {
                    return Err(Error::Length);
                }
                let mut values = Vec::with_capacity(count);
                for _ in 0..count {
                    values.push(Value::read(&mut fields)?);
                }
                MessageBody::ValueCont { round, values }
            }
            10..=12 => {
                let cob10_round = fields.u32()?;
                let round = fields.u32()?;
                let bit = match fields.byte()? {
                    0 => false,
                    1 => true,
                    _ => return Err(Error::InvalidBit),
                };
                match kind {
                    10 => MessageBody::BinaryInit {
                        cob10_round,
                        round,
                        bit,
                    },
                    11 => MessageBody::BinaryAux {
                        cob10_round,
                        round,
                        bit,
                    },
                    _ => MessageBody::BinaryFinish {
                        cob10_round,
                        round,
                        bit,
                    },
                }
            }
            13 => MessageBody::BinaryConf {
                cob10_round: fields.u32()?,
                round: fields.u32()?,
                set: BitSet::try_from(fields.byte()?)?,
            },
            15 => MessageBody::Share {
                tag: Digest(fields.array()?),
                public_key: CoinKey::new(fields.array()?, check)?,
                subset_digest: Digest(fields.array()?),
                place: fields.u16()?,
                share: point(fields.array()?)?,
            },
            16 => MessageBody::Coin {
                tag: Digest(fields.array()?),
                public_key: CoinKey::new(fields.array()?, check)?,
                signature: point(fields.array()?)?,
            },
            31 => MessageBody::Portion {
                request_digest: Digest(fields.array()?),
                count: fields.u32()?,
                more: fields.byte()?,
            },
            20 | 22 | 24 | 26 => match DontHaveRequest::read(kind, &mut fields)? {
                DontHaveRequest::GetView(id) => MessageBody::GetView(id),
                DontHaveRequest::GetAmendment(d) => MessageBody::GetAmendment(d),
                DontHaveRequest::GetMessages {
                    first_slot,
                    first_time,
                    senders,
                    start,
                    mark,
                } => MessageBody::GetMessages {
                    first_slot,
                    first_time,
                    senders,
                    start,
                    mark,
                },
                DontHaveRequest::GetKey(id) => MessageBody::GetKey(id),
            },
            21 => {
                let (view, sig) = split_signature(fields.take(fields.0.len())?)?;
                MessageBody::View(SignedTrustView {
                    view: TrustView::decode(view)?,
                    signature: sig.to_vec(),
                    verified: false,
                })
            }
            25 => MessageBody::DontHave(DontHaveRequest::read(fields.byte()?, &mut fields)?),
            27 => MessageBody::Key(Box::new(fields.array()?)),
            _ => return Err(Error::UnsupportedType(kind)),
        };
        fields.finish()?;
        let message = Message {
            chain,
            sender,
            slot,
            body,
        };
        message.validate()?;
        Ok(Self {
            message,
            pending: Some((payload, signature)),
        })
    }

    pub fn verify(&self, key: &[u8]) -> Result<(), Error> {
        self.verify_with_view_key(key, Some(key))
    }

    pub fn verify_with_view_key(&self, key: &[u8], owner_key: Option<&[u8]>) -> Result<(), Error> {
        let Some((payload, signature)) = self.pending else {
            return Ok(());
        };
        verify(self.message.sender, key, MESSAGE_TAG, payload, signature)?;
        if let MessageBody::View(v) = &self.message.body {
            verify(
                v.view.owner,
                owner_key.ok_or(Error::WrongSigner)?,
                VIEW_TAG,
                &v.view.encode(),
                &v.signature,
            )?;
        }
        Ok(())
    }
}
