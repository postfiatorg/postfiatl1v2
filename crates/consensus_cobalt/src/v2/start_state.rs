//! BLK-5, BLK-6, COB-21 and Appendix A `cobalt.state` (tag 67 / 0x43).
//! Pure state transitions and canonical BLK-4 JSON / SBK1 row codecs.

use std::collections::{BTreeMap, BTreeSet};

use postfiat_crypto_provider::{
    bytes_to_hex, cobalt_coin as crypto, hash_bytes, hex_to_bytes, sha3_256_bytes, signature,
    SignatureScheme::MlDsa87, ML_DSA_87_SIGNATURE_BYTES,
};
use postfiat_types::pq_proof_quota::{PqBlockQuota, PqQuotaError};
use postfiat_types::root_accounts::ChainHash;
use postfiat_types::{GovernanceAmendment, GovernanceState};

use super::blocks::{AppliedBlockEffects, CobaltBlock, StartBlock};
use super::slots::{
    GenesisConfig, RuleCatalog, CHECK_INTERVAL_MS as STEP, PQ_MAX_PROOFS_SETTING,
    PQ_MAX_VERIFY_UNITS_SETTING,
};
use super::wire::{
    start_coin_tag, validate_block_key, validate_bridge_key, Amendment, AmendmentBody, BridgeKey,
    Chain, CheckCoinKey, CoinKey, Digest, Error, EssentialSubset, ListedAmendment, MessageBody,
    ParsedFrame, PublicKey, SignedTrustView, StartContent, StartValidator, ValidatorId,
    MAX_MEMBERS, START_CONTENT_TAG,
};

pub const COBALT_STATE_TAG: u8 = 0x43;
pub const MAX_START_PARTS: u16 = 171;
pub const START_PART_CHUNK_BYTES: usize = 393_216;
pub const MAX_START_CONTENT_BYTES: usize = 64 * 1024 * 1024;
pub const START_UPLOAD_EXPIRY_BLOCKS: u64 = 1_024;

pub const COBALT_NAME_BATCH_TAG: &str = "postfiat.cobalt.name.batch.v2";
pub const COBALT_START_BATCH_TAG: &str = "postfiat.cobalt.start.batch.v2";
pub const GOVERNANCE_BATCH_SIGN_TAG: &str = "postfiat.governance.batch.v2";
pub const VALIDATOR_GOVERNANCE_CONTEXT: &[u8] = b"postfiat-l1-v2/validator-governance/v2";
pub const ML_DSA_87_SCHEME_TAG: u8 = 0x02;

/// Chain hash selected by `genesis.root_account_hash` (BLK-3 / BLK-5):
/// supports both SHA3-384 and SHA-384.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GovernanceHashAlgorithm {
    Sha3_384,
    Sha384,
}

impl GovernanceHashAlgorithm {
    pub fn digest(self, bytes: &[u8]) -> [u8; 48] {
        match self {
            Self::Sha3_384 => ChainHash::Sha3_384.digest(&[bytes]),
            Self::Sha384 => ChainHash::Sha384.digest(&[bytes]),
        }
    }
}

impl From<ChainHash> for GovernanceHashAlgorithm {
    fn from(hash: ChainHash) -> Self {
        match hash {
            ChainHash::Sha3_384 => Self::Sha3_384,
            ChainHash::Sha384 => Self::Sha384,
        }
    }
}

/// Which pre-Cobalt committee slot a start approval or committee change targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitteeTarget {
    Next,
    Deferred,
}

/// Committee member metadata supplied by the FastPay handover boundary for
/// verifying `cobalt_name`, `cobalt_start`, and `COB-21 (3)-(4)` matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GovernanceMember {
    pub former_id: [u8; 32],
    pub ledger_name: String,
    pub block_key: Box<PublicKey>,
    pub bridge_key: BridgeKey,
}

impl GovernanceMember {
    pub fn new(ledger_name: String, block_key: PublicKey, bridge_key: BridgeKey) -> Self {
        let former_id = sha3_256_bytes(ledger_name.as_bytes());
        Self {
            former_id,
            ledger_name,
            block_key: Box::new(block_key),
            bridge_key,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GovernanceSignature {
    /// Zero-based FastPay place in rising former-ID order of the running committee.
    pub position: u16,
    pub signature: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileApproval {
    pub nonce: u64,
    pub inclusion_height: u64,
    pub signatures: Vec<GovernanceSignature>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltNameDecision {
    pub digest: Digest,
    pub payer: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltNameBatch {
    pub decision: CobaltNameDecision,
    pub batch_id: Digest,
    pub profile_approval: ProfileApproval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltStartBatch {
    pub digest: Digest,
    pub batch_id: Digest,
    pub profile_approval: ProfileApproval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPart {
    pub digest: Digest,
    pub index: u16,
    pub count: u16,
    pub chunk: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartShareError {
    InvalidContent(Error),
    InvalidCommitment,
    InsufficientShares {
        coin_key: Box<CoinKey>,
        validator: ValidatorId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartShareSummary {
    /// Verified unique member count per `(coin_key, subset_digest)`.
    pub verified_counts: BTreeMap<(CoinKey, Digest), usize>,
}

/// COB-21 (2): on `postfiat-testnet-1` all six members must provide a start SHARE
/// for every coin key; otherwise at least `2t + 1` members of one subset of each
/// validator's first view must do so.
pub fn require_all_start_shares(chain: &Chain) -> bool {
    chain.chain_id() == "postfiat-testnet-1"
}

/// COB-21 (7): `postfiat-testnet-1` starts with six validators and one subset
/// of all six with `t = 1` and `q = 5`.
pub fn validate_testnet_start_layout(content: &StartContent) -> Result<(), Error> {
    if !require_all_start_shares(&content.chain) {
        return Ok(());
    }
    if content.validators.len() != 6 {
        return Err(Error::InvalidGenesis);
    }
    let all_six: Vec<ValidatorId> = content
        .validators
        .iter()
        .map(StartValidator::validator_id)
        .collect();
    let expected = EssentialSubset::new(all_six, 1, 5)?;
    let expected_digest = expected.digest(&content.chain);
    for v in &content.validators {
        let subsets = v.first_view.view().subsets();
        if subsets.len() != 1 || subsets[0].digest(&content.chain) != expected_digest {
            return Err(Error::InvalidGenesis);
        }
    }
    for key in &content.coin_keys {
        if key.subsets.len() != 1 || key.subsets[0].subset.digest(&content.chain) != expected_digest
        {
            return Err(Error::InvalidGenesis);
        }
    }
    Ok(())
}

/// COB-21 (2) & (7): verify start SHAREs before operators agree to `cobalt_start`.
/// Policy is derived strictly from `content.chain`: on `postfiat-testnet-1`
/// all six validators (single all-six subset, t = 1, q = 5) must prove every key;
/// on other chains at least `2t + 1` members of one subset of every validator's
/// first view must prove every key.
pub fn verify_start_shares(
    content: &StartContent,
    share_frames: &[Vec<u8>],
) -> Result<StartShareSummary, StartShareError> {
    content
        .check_content()
        .map_err(StartShareError::InvalidContent)?;
    validate_testnet_start_layout(content).map_err(StartShareError::InvalidContent)?;
    let require_all_members = require_all_start_shares(&content.chain);
    let chain_bytes = content.chain.encode();
    let expected_frame_len = 4 + chain_bytes.len() + 283 + ML_DSA_87_SIGNATURE_BYTES;
    let mut cobalt_keys = BTreeMap::new();
    for v in &content.validators {
        cobalt_keys.insert(v.validator_id(), v.cobalt_public_key);
    }

    let mut expected_tags: BTreeMap<[u8; 96], Digest> = BTreeMap::new();
    let mut verifiers: BTreeMap<([u8; 96], Digest), (EssentialSubset, crypto::PreparedCoinSubset)> =
        BTreeMap::new();
    for key in &content.coin_keys {
        let pk_bytes = *key.public_key.as_bytes();
        expected_tags.insert(pk_bytes, start_coin_tag(&content.chain, &key.public_key));
        for sharing in &key.subsets {
            let points: Vec<[u8; 96]> = sharing.commitment.iter().map(|p| *p.as_bytes()).collect();
            let prepared = crypto::PreparedCoinSubset::new(&points, sharing.subset.members().len())
                .map_err(|_| StartShareError::InvalidCommitment)?;
            verifiers.insert(
                (pk_bytes, sharing.subset.digest(&content.chain)),
                (sharing.subset.clone(), prepared),
            );
        }
    }

    let mut proven: BTreeMap<([u8; 96], Digest), BTreeSet<ValidatorId>> = BTreeMap::new();
    for frame in share_frames {
        // Cheap raw-header checks BEFORE ParsedFrame::parse (which validates BLS G1 share points),
        // ML-DSA verification, or pairing checks.
        if frame.len() != expected_frame_len {
            continue;
        }
        let declared_len = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        if declared_len != frame.len() - 4 {
            continue;
        }
        let Some(hdr_and_body) = frame[4..].strip_prefix(chain_bytes.as_slice()) else {
            continue;
        };
        let sender = ValidatorId(hdr_and_body[..32].try_into().unwrap());
        let slot = u64::from_be_bytes(hdr_and_body[32..40].try_into().unwrap());
        if slot != 0 || hdr_and_body[40] != 15 {
            continue;
        }
        let tag = Digest(hdr_and_body[41..89].try_into().unwrap());
        let pk_bytes: [u8; 96] = hdr_and_body[89..185].try_into().unwrap();
        let subset_digest = Digest(hdr_and_body[185..233].try_into().unwrap());
        let place = u16::from_be_bytes(hdr_and_body[233..235].try_into().unwrap());

        if expected_tags.get(&pk_bytes) != Some(&tag) {
            continue;
        }
        let Some(cobalt_pk) = cobalt_keys.get(&sender) else {
            continue;
        };
        let Some((subset, verifier)) = verifiers.get(&(pk_bytes, subset_digest)) else {
            continue;
        };
        if place == 0 || subset.members().get(usize::from(place) - 1) != Some(&sender) {
            continue;
        }
        // Skip duplicate shares from an already-verified sender before BLS parse or ML-DSA verify.
        if proven
            .get(&(pk_bytes, subset_digest))
            .is_some_and(|holders| holders.contains(&sender))
        {
            continue;
        }

        let Ok(parsed) = ParsedFrame::parse(frame, &|bytes| bytes == &pk_bytes) else {
            continue;
        };
        let MessageBody::Share { share, .. } = &parsed.message.body else {
            continue;
        };
        if parsed.verify(cobalt_pk).is_err() {
            continue;
        }
        if verifier.verify_share(place, &tag.0, share).is_err() {
            continue;
        }
        proven
            .entry((pk_bytes, subset_digest))
            .or_default()
            .insert(sender);
    }

    for key in &content.coin_keys {
        let pk_bytes = *key.public_key.as_bytes();
        let key_subsets: BTreeMap<Digest, &EssentialSubset> = key
            .subsets
            .iter()
            .map(|s| (s.subset.digest(&content.chain), &s.subset))
            .collect();
        for v in &content.validators {
            let satisfied = v.first_view.view().subsets().iter().any(|vs| {
                let d = vs.digest(&content.chain);
                let Some(sharing_subset) = key_subsets.get(&d) else {
                    return false;
                };
                let needed = if require_all_members {
                    sharing_subset.members().len()
                } else {
                    2 * sharing_subset.t() + 1
                };
                proven
                    .get(&(pk_bytes, d))
                    .is_some_and(|holders| holders.len() >= needed)
            });
            if !satisfied {
                return Err(StartShareError::InsufficientShares {
                    coin_key: Box::new(key.public_key.clone()),
                    validator: v.validator_id(),
                });
            }
        }
    }

    let verified_counts = proven
        .into_iter()
        .filter_map(|((pk_bytes, d), holders)| {
            content
                .coin_keys
                .iter()
                .find(|k| *k.public_key.as_bytes() == pk_bytes)
                .map(|k| ((k.public_key.clone(), d), holders.len()))
        })
        .collect();
    Ok(StartShareSummary { verified_counts })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartLedgerError {
    FastPayNotRunning,
    CobaltAlreadyRunning,
    InvalidBatchId,
    InvalidNonce,
    WrongInclusionHeight,
    InvalidCommittee,
    InsufficientSignatures,
    InvalidSignature,
    AlreadyCompleted,
    NoActiveNaming,
    WrongPayer,
    WrongDigest,
    PartInNamingBlock,
    InvalidPartEncoding,
    InvalidPartCount,
    InvalidPartIndex,
    InvalidChunkLength,
    ContentTooLarge,
    ContentDigestMismatch,
    ContentNotFound,
    InvalidStartContent(Error),
    CommitteeMismatch,
    InvalidTime,
    NotActive,
    PredecessorAlreadySet,
    Encoding(String),
}

impl std::fmt::Display for StartLedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cobalt start ledger: {self:?}")
    }
}

impl std::error::Error for StartLedgerError {}

fn tagged_sha3_384(tag: &str, data: &[u8]) -> Digest {
    Digest(
        hash_bytes(tag, data)
            .try_into()
            .expect("SHA3-384 output width"),
    )
}

pub(super) fn escape_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_hex_json(bytes: &[u8], out: &mut String) {
    out.push('"');
    out.push_str(&bytes_to_hex(bytes));
    out.push('"');
}

/// BLK-5 / BLK-6: canonical decision JSON for `cobalt_name`.
pub fn cobalt_name_decision_json(decision: &CobaltNameDecision) -> String {
    format!(
        "{{\"digest\":\"{}\",\"payer\":\"{}\"}}",
        bytes_to_hex(&decision.digest.0),
        bytes_to_hex(&decision.payer)
    )
}

/// BLK-5 / BLK-6: batch ID for `cobalt_name` under `postfiat.cobalt.name.batch.v2`.
pub fn cobalt_name_batch_id(chain: &Chain, decision: &CobaltNameDecision) -> Digest {
    let mut preimage = String::new();
    preimage.push('[');
    escape_json_str(chain.chain_id(), &mut preimage);
    preimage.push(',');
    push_hex_json(&chain.genesis_hash, &mut preimage);
    preimage.push(',');
    preimage.push_str(&chain.protocol_version.to_string());
    preimage.push_str(",\"governance\",");
    preimage.push_str(&cobalt_name_decision_json(decision));
    preimage.push(']');
    tagged_sha3_384(COBALT_NAME_BATCH_TAG, preimage.as_bytes())
}

/// BLK-5 / BLK-6: unsigned batch JSON for `cobalt_name`.
pub fn cobalt_name_unsigned_batch_json(decision: &CobaltNameDecision, batch_id: Digest) -> String {
    format!(
        "{{\"cobalt_name\":{},\"batch_id\":\"{}\"}}",
        cobalt_name_decision_json(decision),
        bytes_to_hex(&batch_id.0)
    )
}

/// BLK-5 / BLK-6: batch ID for `cobalt_start` under `postfiat.cobalt.start.batch.v2`.
pub fn cobalt_start_batch_id(chain: &Chain, digest: Digest) -> Digest {
    let mut preimage = String::new();
    preimage.push('[');
    escape_json_str(chain.chain_id(), &mut preimage);
    preimage.push(',');
    push_hex_json(&chain.genesis_hash, &mut preimage);
    preimage.push(',');
    preimage.push_str(&chain.protocol_version.to_string());
    preimage.push_str(",\"governance\",");
    push_hex_json(&digest.0, &mut preimage);
    preimage.push(']');
    tagged_sha3_384(COBALT_START_BATCH_TAG, preimage.as_bytes())
}

/// BLK-5 / BLK-6: unsigned batch JSON for `cobalt_start`.
pub fn cobalt_start_unsigned_batch_json(digest: Digest, batch_id: Digest) -> String {
    format!(
        "{{\"cobalt_start\":\"{}\",\"batch_id\":\"{}\"}}",
        bytes_to_hex(&digest.0),
        bytes_to_hex(&batch_id.0)
    )
}

/// BLK-5 / BLK-6 governance approval signing message (no NUL after
/// `postfiat.governance.batch.v2`, scheme tag 0x02 for ML-DSA-87).
pub fn governance_approval_signing_bytes(
    genesis_hash: &[u8; 48],
    next_nonce: u64,
    inclusion_height: u64,
    batch_digest: &[u8; 48],
    registered_name: &str,
) -> Result<Vec<u8>, StartLedgerError> {
    if !registered_name.is_ascii() || registered_name.is_empty() || registered_name.len() > 255 {
        return Err(StartLedgerError::InvalidCommittee);
    }
    let name_len =
        u32::try_from(registered_name.len()).map_err(|_| StartLedgerError::InvalidCommittee)?;
    let mut msg = Vec::with_capacity(
        GOVERNANCE_BATCH_SIGN_TAG.len() + 48 + 8 + 8 + 48 + 4 + registered_name.len() + 1,
    );
    msg.extend_from_slice(GOVERNANCE_BATCH_SIGN_TAG.as_bytes());
    msg.extend_from_slice(genesis_hash);
    msg.extend_from_slice(&next_nonce.to_be_bytes());
    msg.extend_from_slice(&inclusion_height.to_be_bytes());
    msg.extend_from_slice(batch_digest);
    msg.extend_from_slice(&name_len.to_be_bytes());
    msg.extend_from_slice(registered_name.as_bytes());
    msg.push(ML_DSA_87_SCHEME_TAG);
    Ok(msg)
}

fn verify_running_committee_order(running: &[GovernanceMember]) -> Result<(), StartLedgerError> {
    if running.is_empty() || running.len() > 255 {
        return Err(StartLedgerError::InvalidCommittee);
    }
    for m in running {
        if !m.ledger_name.is_ascii()
            || m.ledger_name.is_empty()
            || m.ledger_name.len() > 255
            || m.former_id != sha3_256_bytes(m.ledger_name.as_bytes())
        {
            return Err(StartLedgerError::InvalidCommittee);
        }
        validate_block_key(m.block_key.as_ref()).map_err(|_| StartLedgerError::InvalidCommittee)?;
        validate_bridge_key(&m.bridge_key).map_err(|_| StartLedgerError::InvalidCommittee)?;
    }
    if !running.windows(2).all(|w| w[0].former_id < w[1].former_id) {
        return Err(StartLedgerError::InvalidCommittee);
    }
    Ok(())
}

fn verify_governance_approval(
    chain: &Chain,
    height: u64,
    current_nonce: u64,
    unsigned_batch_json: &str,
    hash_alg: GovernanceHashAlgorithm,
    approval: &ProfileApproval,
    running_committee: &[GovernanceMember],
) -> Result<(), StartLedgerError> {
    verify_running_committee_order(running_committee)?;
    let expected_nonce = current_nonce
        .checked_add(1)
        .ok_or(StartLedgerError::InvalidNonce)?;
    if approval.nonce != expected_nonce {
        return Err(StartLedgerError::InvalidNonce);
    }
    if approval.inclusion_height != height {
        return Err(StartLedgerError::WrongInclusionHeight);
    }
    let quorum = (2 * running_committee.len()) / 3 + 1;
    if approval.signatures.len() < quorum {
        return Err(StartLedgerError::InsufficientSignatures);
    }
    // Check order, bounds and signature lengths for ALL signers before verifying any signature.
    let mut prev_pos: Option<u16> = None;
    let mut resolved = Vec::with_capacity(approval.signatures.len());
    for sig in &approval.signatures {
        if prev_pos.is_some_and(|p| sig.position <= p) {
            return Err(StartLedgerError::InvalidSignature);
        }
        prev_pos = Some(sig.position);
        let member = running_committee
            .get(usize::from(sig.position))
            .ok_or(StartLedgerError::InvalidSignature)?;
        if sig.signature.len() != ML_DSA_87_SIGNATURE_BYTES {
            return Err(StartLedgerError::InvalidSignature);
        }
        resolved.push((member, sig));
    }
    let batch_digest = hash_alg.digest(unsigned_batch_json.as_bytes());
    for (member, sig) in resolved {
        let msg = governance_approval_signing_bytes(
            &chain.genesis_hash,
            expected_nonce,
            height,
            &batch_digest,
            &member.ledger_name,
        )?;
        signature::verify(
            MlDsa87,
            member.block_key.as_ref(),
            VALIDATOR_GOVERNANCE_CONTEXT,
            &msg,
            &sig.signature,
        )
        .map_err(|_| StartLedgerError::InvalidSignature)?;
    }
    Ok(())
}

/// Strict padded standard Base64 encoding (RFC 4648 §4).
pub fn encode_standard_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Strict padded standard Base64 decoding (rejects non-canonical trailing bits,
/// missing padding, or whitespace).
pub fn decode_standard_base64(input: &str) -> Result<Vec<u8>, StartLedgerError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err(StartLedgerError::InvalidPartEncoding);
    }
    let val = |b: u8| -> Result<u32, StartLedgerError> {
        match b {
            b'A'..=b'Z' => Ok(u32::from(b - b'A')),
            b'a'..=b'z' => Ok(u32::from(b - b'a' + 26)),
            b'0'..=b'9' => Ok(u32::from(b - b'0' + 52)),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(StartLedgerError::InvalidPartEncoding),
        }
    };
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let chunks = bytes.chunks_exact(4);
    let total = chunks.len();
    for (idx, q) in chunks.enumerate() {
        let is_last = idx + 1 == total;
        let a = val(q[0])?;
        let b = val(q[1])?;
        if q[2] == b'=' {
            if !is_last || q[3] != b'=' || (b & 0x0f) != 0 {
                return Err(StartLedgerError::InvalidPartEncoding);
            }
            out.push(((a << 2) | (b >> 4)) as u8);
        } else if q[3] == b'=' {
            if !is_last {
                return Err(StartLedgerError::InvalidPartEncoding);
            }
            let c = val(q[2])?;
            if (c & 0x03) != 0 {
                return Err(StartLedgerError::InvalidPartEncoding);
            }
            out.push(((a << 2) | (b >> 4)) as u8);
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
        } else {
            let c = val(q[2])?;
            let d = val(q[3])?;
            out.push(((a << 2) | (b >> 4)) as u8);
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
            out.push((((c & 0x03) << 6) | d) as u8);
        }
    }
    Ok(out)
}

impl StartPart {
    pub fn validate_shape(&self) -> Result<(), StartLedgerError> {
        if self.count == 0 || self.count > MAX_START_PARTS {
            return Err(StartLedgerError::InvalidPartCount);
        }
        if self.index >= self.count {
            return Err(StartLedgerError::InvalidPartIndex);
        }
        let is_last = self.index + 1 == self.count;
        if is_last {
            if self.chunk.is_empty() || self.chunk.len() > START_PART_CHUNK_BYTES {
                return Err(StartLedgerError::InvalidChunkLength);
            }
        } else if self.chunk.len() != START_PART_CHUNK_BYTES {
            return Err(StartLedgerError::InvalidChunkLength);
        }
        Ok(())
    }

    pub fn encode_raw(&self) -> Result<Vec<u8>, StartLedgerError> {
        self.validate_shape()?;
        let mut out = Vec::with_capacity(52 + self.chunk.len());
        out.extend_from_slice(&self.digest.0);
        out.extend_from_slice(&self.index.to_be_bytes());
        out.extend_from_slice(&self.count.to_be_bytes());
        out.extend_from_slice(&self.chunk);
        Ok(out)
    }

    pub fn decode_raw(bytes: &[u8]) -> Result<Self, StartLedgerError> {
        if bytes.len() < 53 || bytes.len() > 52 + START_PART_CHUNK_BYTES {
            return Err(StartLedgerError::InvalidChunkLength);
        }
        let digest = Digest(bytes[..48].try_into().unwrap());
        let index = u16::from_be_bytes(bytes[48..50].try_into().unwrap());
        let count = u16::from_be_bytes(bytes[50..52].try_into().unwrap());
        let part = Self {
            digest,
            index,
            count,
            chunk: bytes[52..].to_vec(),
        };
        part.validate_shape()?;
        Ok(part)
    }

    pub fn encode_base64(&self) -> Result<String, StartLedgerError> {
        Ok(encode_standard_base64(&self.encode_raw()?))
    }

    pub fn decode_base64(encoded: &str) -> Result<Self, StartLedgerError> {
        // Reject oversized Base64 inputs before allocating the decoded buffer.
        const MAX_PART_RAW_BYTES: usize = 52 + START_PART_CHUNK_BYTES;
        const MAX_PART_BASE64_LEN: usize = MAX_PART_RAW_BYTES.div_ceil(3) * 4;
        if encoded.len() > MAX_PART_BASE64_LEN {
            return Err(StartLedgerError::InvalidChunkLength);
        }
        Self::decode_raw(&decode_standard_base64(encoded)?)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltNaming {
    pub digest: Digest,
    pub payer: [u8; 32],
    pub progress_height: u64,
    pub maximum: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltUpload {
    pub first_height: u64,
    pub count: u16,
    pub chunks: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltStateSubset {
    /// Cobalt View subset bytes without Chain or signing tag.
    pub body: Vec<u8>,
    pub points: Vec<[u8; 96]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltStateCoin {
    pub dealer: ValidatorId,
    pub subsets: BTreeMap<Digest, CobaltStateSubset>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltStateValidator {
    pub name: String,
    pub cobalt: Box<PublicKey>,
    pub block: Box<PublicKey>,
    pub bridge: BridgeKey,
    /// Signed initial view bytes (view bytes followed by ML-DSA-87 signature).
    pub view: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CobaltActiveState {
    pub start_height: u64,
    pub first_time: u64,
    pub w_ms: u64,
    pub d_ms: u64,
    pub z_ms: u64,
    pub last_slot: u64,
    pub predecessor: Option<Digest>,
    pub pending: BTreeMap<u64, (u64, Vec<u8>)>,
    pub switches: BTreeMap<String, u8>,
    pub settings: BTreeMap<String, u64>,
    pub coins: BTreeMap<CoinKey, CobaltStateCoin>,
    pub validators: BTreeMap<ValidatorId, CobaltStateValidator>,
}

/// Complete `cobalt.state` row 67 (`0x43`) as specified in `chain-state-v1.md` Appendix A.
/// Fields are private so approved start digests and active state can only enter via
/// checked transitions (`apply_start_decision`, `advance_handover`, ...) or an explicit
/// `LoadedCobaltState::verify_for_chain` promotion step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CobaltState {
    named: Option<CobaltNaming>,
    parts: BTreeMap<([u8; 32], Digest), CobaltUpload>,
    complete: BTreeMap<Digest, Vec<u8>>,
    next: Option<Digest>,
    deferred: Option<Digest>,
    active: Option<CobaltActiveState>,
}

/// Unverified `cobalt.state` read back from SBK1 rows or canonical labelled JSON.
/// Cannot be advanced or turned into a `StartBlock` until promoted via
/// `LoadedCobaltState::verify_for_chain`, which validates every referenced start
/// content and active state field once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedCobaltState(CobaltState);

impl LoadedCobaltState {
    pub fn named(&self) -> Option<&CobaltNaming> {
        self.0.named()
    }

    pub fn parts(&self) -> &BTreeMap<([u8; 32], Digest), CobaltUpload> {
        self.0.parts()
    }

    pub fn complete(&self) -> &BTreeMap<Digest, Vec<u8>> {
        self.0.complete()
    }

    pub fn next(&self) -> Option<Digest> {
        self.0.next()
    }

    pub fn deferred(&self) -> Option<Digest> {
        self.0.deferred()
    }

    pub fn active(&self) -> Option<&CobaltActiveState> {
        self.0.active()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn sbk1_base_is_empty(&self) -> bool {
        self.0.sbk1_base_is_empty()
    }

    pub fn is_cobalt_running(&self) -> bool {
        self.0.is_cobalt_running()
    }

    pub fn to_labelled_json(&self) -> Option<Vec<u8>> {
        self.0.to_labelled_json()
    }

    pub fn to_sbk1_rows(&self) -> BTreeMap<Vec<u8>, Vec<u8>> {
        self.0.to_sbk1_rows()
    }

    /// Promote loaded `cobalt.state` rows into a live `CobaltState` after verifying
    /// their state root: cryptographically checks every `complete` entry referenced
    /// by `next` / `deferred` (via `StartContent::decode` + `check_content`), and
    /// validates every field of `active` when Cobalt is running.
    pub fn verify_for_chain(
        self,
        chain: &Chain,
        check_coin_key: CheckCoinKey<'_>,
    ) -> Result<CobaltState, StartLedgerError> {
        if let Some(active) = &self.0.active {
            if active.start_height == 0 {
                return Err(StartLedgerError::InvalidTime);
            }
            StartContent::check_window_bounds(active.w_ms, active.d_ms)
                .map_err(StartLedgerError::InvalidStartContent)?;
            if active.first_time == 0
                || !active.first_time.is_multiple_of(STEP)
                || !active.z_ms.is_multiple_of(STEP)
            {
                return Err(StartLedgerError::InvalidTime);
            }
            if active.last_slot > 0 && active.predecessor.is_none() {
                return Err(StartLedgerError::Encoding(
                    "active cobalt state with last_slot > 0 must carry predecessor".into(),
                ));
            }
            if active.validators.is_empty() || active.validators.len() > 255 {
                return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
            }
            let ids: BTreeSet<ValidatorId> = active.validators.keys().copied().collect();
            let mut names = BTreeSet::new();
            let mut block_keys = BTreeSet::new();
            let mut bridge_keys = BTreeSet::new();
            let mut view_subset_sets = Vec::with_capacity(active.validators.len());
            for (&vid, v) in &active.validators {
                if v.name.is_empty() || v.name.len() > u8::MAX as usize || !v.name.is_ascii() {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidAscii));
                }
                let derived = ValidatorId::from_public_key(v.cobalt.as_ref())
                    .map_err(StartLedgerError::InvalidStartContent)?;
                if derived != vid {
                    return Err(StartLedgerError::InvalidStartContent(Error::WrongSigner));
                }
                validate_block_key(v.block.as_ref())
                    .map_err(StartLedgerError::InvalidStartContent)?;
                validate_bridge_key(&v.bridge).map_err(StartLedgerError::InvalidStartContent)?;
                if !names.insert(v.name.as_str())
                    || !block_keys.insert(v.block.as_ref())
                    || !bridge_keys.insert(&v.bridge)
                {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
                let signed_view = SignedTrustView::decode(&v.view, v.cobalt.as_ref())
                    .map_err(StartLedgerError::InvalidStartContent)?;
                let view = signed_view.view();
                if view.chain != *chain || view.owner != vid || view.first_slot != 1 {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidView));
                }
                if require_all_start_shares(chain) && view.subsets().len() != 1 {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
                let mut vs_digests = BTreeSet::new();
                for s in view.subsets() {
                    if s.members().iter().any(|m| !ids.contains(m)) {
                        return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                    }
                    vs_digests.insert(s.digest(chain));
                }
                view_subset_sets.push(vs_digests);
            }
            if active.coins.is_empty() {
                return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
            }
            let mut total_members = 0usize;
            let mut required = Vec::with_capacity(active.coins.len());
            for (pk, coin) in &active.coins {
                CoinKey::new(*pk.as_bytes(), check_coin_key)
                    .map_err(StartLedgerError::InvalidStartContent)?;
                if !ids.contains(&coin.dealer) || coin.subsets.is_empty() {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
                let mut key_subsets = BTreeSet::new();
                for (&sd, sub) in &coin.subsets {
                    let subset = EssentialSubset::decode(&sub.body)
                        .map_err(StartLedgerError::InvalidStartContent)?;
                    if subset.digest(chain) != sd {
                        return Err(StartLedgerError::InvalidStartContent(Error::InvalidSubset));
                    }
                    total_members = total_members.saturating_add(subset.members().len());
                    if total_members > MAX_MEMBERS
                        || subset.members().iter().any(|m| !ids.contains(m))
                    {
                        return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                    }
                    if sub.points.len() != subset.t() + 1 || sub.points[0] != *pk.as_bytes() {
                        return Err(StartLedgerError::InvalidStartContent(Error::InvalidKey));
                    }
                    for &pt in &sub.points[1..] {
                        CoinKey::checked_coefficient(pt, check_coin_key)
                            .map_err(StartLedgerError::InvalidStartContent)?;
                    }
                    key_subsets.insert(sd);
                }
                required.push(key_subsets);
            }
            for vs_digests in &view_subset_sets {
                if required.iter().any(|key| key.is_disjoint(vs_digests)) {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
            }
            if require_all_start_shares(chain) {
                if active.validators.len() != 6 {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
                let all_six: Vec<ValidatorId> = ids.iter().copied().collect();
                let expected = EssentialSubset::new(all_six, 1, 5)
                    .map_err(StartLedgerError::InvalidStartContent)?;
                let expected_digest = expected.digest(chain);
                if view_subset_sets
                    .iter()
                    .any(|vs| vs.len() != 1 || !vs.contains(&expected_digest))
                    || required
                        .iter()
                        .any(|ks| ks.len() != 1 || !ks.contains(&expected_digest))
                {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
                }
            }
            for (&slot, (time_ms, bytes)) in &active.pending {
                if slot == 0
                    || slot > active.last_slot
                    || !time_ms.is_multiple_of(STEP)
                    || *time_ms < active.first_time
                    || *time_ms > active.z_ms
                {
                    return Err(StartLedgerError::InvalidTime);
                }
                let amendment = Amendment::decode(bytes, check_coin_key)
                    .map_err(StartLedgerError::InvalidStartContent)?;
                if amendment.chain != *chain || amendment.slot != slot {
                    return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
                }
                if !matches!(
                    amendment.body,
                    AmendmentBody::RuleSwitch { .. } | AmendmentBody::Setting { .. }
                ) {
                    return Err(StartLedgerError::InvalidStartContent(Error::WrongAmendment));
                }
            }
            if active.switches.values().any(|&v| v > 1) {
                return Err(StartLedgerError::Encoding(
                    "active switch values must be 0 or 1".into(),
                ));
            }
            return Ok(self.0);
        }

        for (&digest, raw) in &self.0.complete {
            if raw.len() > MAX_START_CONTENT_BYTES {
                return Err(StartLedgerError::ContentTooLarge);
            }
            if tagged_sha3_384(START_CONTENT_TAG, raw) != digest {
                return Err(StartLedgerError::ContentDigestMismatch);
            }
        }
        for digest in [self.0.next, self.0.deferred].into_iter().flatten() {
            let raw = self
                .0
                .complete
                .get(&digest)
                .ok_or(StartLedgerError::ContentNotFound)?;
            let content = StartContent::decode(raw, check_coin_key)
                .map_err(StartLedgerError::InvalidStartContent)?;
            if content.chain != *chain {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongChain));
            }
            content
                .check_content()
                .map_err(StartLedgerError::InvalidStartContent)?;
            validate_testnet_start_layout(&content)
                .map_err(StartLedgerError::InvalidStartContent)?;
        }
        Ok(self.0)
    }
}

/// Result of `apply_start_decision`: maps each target member's former ID to
/// its assigned Cobalt ID (`COB-21 (4)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartApprovalOutcome {
    pub target: CommitteeTarget,
    pub digest: Digest,
    pub former_to_cobalt: Vec<([u8; 32], ValidatorId)>,
}

/// Installed Cobalt start data at Block C (`COB-21 (5)-(8)`).
/// Private fields with read-only getters prevent external callers from
/// constructing or mutating an installation before `CobaltState::to_start_block`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockCInstallation {
    height: u64,
    x_ms: u64,
    z_ms: u64,
    first_time: u64,
    start_digest: Digest,
    content: StartContent,
    /// Mapping from former ID (`SHA3-256(name)`) to Cobalt ID (`SHA3-256(cobalt_pk)`)
    /// for carrying FPAY-4 quotes across Block C (`COB-21 (5)`).
    former_to_cobalt: Vec<([u8; 32], ValidatorId)>,
}

impl BlockCInstallation {
    pub fn height(&self) -> u64 {
        self.height
    }

    pub fn x_ms(&self) -> u64 {
        self.x_ms
    }

    pub fn z_ms(&self) -> u64 {
        self.z_ms
    }

    pub fn first_time(&self) -> u64 {
        self.first_time
    }

    pub fn start_digest(&self) -> Digest {
        self.start_digest
    }

    pub fn content(&self) -> &StartContent {
        &self.content
    }

    pub fn former_to_cobalt(&self) -> &[([u8; 32], ValidatorId)] {
        &self.former_to_cobalt
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoverStartOutcome {
    NoCobaltStart,
    StartedCobalt(Box<BlockCInstallation>),
}

fn floor_step(x: u64) -> u64 {
    x - x % STEP
}

impl CobaltState {
    pub fn named(&self) -> Option<&CobaltNaming> {
        self.named.as_ref()
    }

    pub fn parts(&self) -> &BTreeMap<([u8; 32], Digest), CobaltUpload> {
        &self.parts
    }

    pub fn complete(&self) -> &BTreeMap<Digest, Vec<u8>> {
        &self.complete
    }

    pub fn next(&self) -> Option<Digest> {
        self.next
    }

    pub fn deferred(&self) -> Option<Digest> {
        self.deferred
    }

    pub fn active(&self) -> Option<&CobaltActiveState> {
        self.active.as_ref()
    }

    #[cfg(test)]
    pub(super) fn active_mut(&mut self) -> Option<&mut CobaltActiveState> {
        self.active.as_mut()
    }

    /// Block C activation height once Cobalt has started, or `None` before Block C.
    pub fn cobalt_start_height(&self) -> Option<u64> {
        self.active.as_ref().map(|a| a.start_height)
    }

    /// Seed `cobalt.state.active.settings` strictly at Block C (before
    /// `set_block_c_predecessor` opens post-C block execution, so `predecessor`
    /// is still `None` and `last_slot == 0`) with the active pre-C PQ block
    /// quota carried over from legacy governance (COB-11).
    pub fn install_pre_c_pq_quota(&mut self, quota: PqBlockQuota) -> Result<(), StartLedgerError> {
        let active = self.active.as_mut().ok_or(StartLedgerError::NotActive)?;
        if active.predecessor.is_some()
            || active.last_slot != 0
            || active.settings.contains_key(PQ_MAX_PROOFS_SETTING)
            || active.settings.contains_key(PQ_MAX_VERIFY_UNITS_SETTING)
        {
            return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
        }
        let validated = PqBlockQuota::new(
            quota.max_pq_proofs_per_block,
            quota.max_pq_verify_units_per_block,
        )
        .map_err(|_| StartLedgerError::InvalidStartContent(Error::InvalidGenesis))?;
        active.settings.insert(
            PQ_MAX_PROOFS_SETTING.to_string(),
            validated.max_pq_proofs_per_block,
        );
        active.settings.insert(
            PQ_MAX_VERIFY_UNITS_SETTING.to_string(),
            validated.max_pq_verify_units_per_block,
        );
        Ok(())
    }

    /// Build the Block C COB-11 built-in `RuleCatalog` from the seeded Block C
    /// carryover in `cobalt.state.active.settings`. Only valid at `last_slot == 0`
    /// (before any post-C Cobalt amendment mutates `active.settings`), so post-C
    /// live values can never be mistaken for Block C genesis values on restart.
    pub fn built_in_rule_catalog(&self) -> Result<RuleCatalog, StartLedgerError> {
        let active = self.active.as_ref().ok_or(StartLedgerError::NotActive)?;
        if active.last_slot != 0 {
            return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
        }
        let proofs = active
            .settings
            .get(PQ_MAX_PROOFS_SETTING)
            .copied()
            .ok_or(StartLedgerError::InvalidStartContent(Error::InvalidGenesis))?;
        let units = active
            .settings
            .get(PQ_MAX_VERIFY_UNITS_SETTING)
            .copied()
            .ok_or(StartLedgerError::InvalidStartContent(Error::InvalidGenesis))?;
        RuleCatalog::built_in_with_pq_quota(proofs, units)
            .map_err(StartLedgerError::InvalidStartContent)
    }

    /// Build Block C's `GenesisConfig` directly from this state's Block C seeded
    /// PQ quota (`last_slot == 0`), preventing divergence between `active.settings`
    /// and the `RuleCatalog` passed to `SlotsEngine`.
    pub fn block_c_genesis_built_in(
        &self,
        start: &StartBlock,
    ) -> Result<GenesisConfig, StartLedgerError> {
        let catalog = self.built_in_rule_catalog()?;
        Ok(start.genesis(catalog))
    }

    /// Single-owner PQ block quota resolution for a height across the Block C
    /// boundary: delegates to legacy `GovernanceState` strictly before Block C
    /// (`height < C`), and from Block C onward (`height >= C`) reads this state's
    /// active Cobalt settings (for historical multi-height post-C resolution, use
    /// `GovernanceState::pq_quota_schedule_with_cobalt` or `BlockReplayState::pq_block_quota`).
    pub fn resolve_pq_block_quota(
        &self,
        governance: &GovernanceState,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
    ) -> Result<PqBlockQuota, PqQuotaError> {
        governance.pq_block_quota_with_cobalt_at(
            chain,
            genesis,
            protocol,
            height,
            self.cobalt_start_height(),
            self.active.as_ref().map(|a| &a.settings),
        )
    }

    /// Single-owner legacy PQ governance subset validator: permits legacy PQ
    /// quota parameter amendments before Block C and refuses them from Block C on.
    #[allow(clippy::too_many_arguments)]
    pub fn validate_legacy_pq_quota_subset(
        &self,
        governance: &GovernanceState,
        chain: &str,
        genesis: &str,
        protocol: u32,
        height: u64,
        active_validators: &[String],
        bft_quorum_active: bool,
        amendments: &[&GovernanceAmendment],
    ) -> Result<(), PqQuotaError> {
        governance.validate_pq_quota_governance_subset_with_cobalt_start(
            chain,
            genesis,
            protocol,
            height,
            active_validators,
            bft_quorum_active,
            self.cobalt_start_height(),
            amendments,
        )
    }

    #[cfg(test)]
    pub(super) fn with_next_for_sbk1_vector(next: Digest) -> Self {
        Self {
            next: Some(next),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.named.is_none()
            && self.parts.is_empty()
            && self.complete.is_empty()
            && self.next.is_none()
            && self.deferred.is_none()
            && self.active.is_none()
    }

    /// True if the unsuffixed tag-67 (`0x43`) record in SBK1 has no fields to store.
    pub fn sbk1_base_is_empty(&self) -> bool {
        self.named.is_none()
            && self.parts.is_empty()
            && self.next.is_none()
            && self.deferred.is_none()
            && self.active.is_none()
    }

    pub fn is_cobalt_running(&self) -> bool {
        self.active.is_some()
    }

    /// BLK-6 Expiry: before processing entries at `progress_height + 1_024`,
    /// discard the naming decision and its staged chunks.
    pub fn expire_upload_before_block(&mut self, height: u64) -> bool {
        let expired = self.named.as_ref().is_some_and(|n| {
            n.progress_height
                .checked_add(START_UPLOAD_EXPIRY_BLOCKS)
                .is_some_and(|deadline| height >= deadline)
        });
        if expired {
            if let Some(old) = self.named.take() {
                self.parts.remove(&(old.payer, old.digest));
            }
            return true;
        }
        false
    }

    /// BLK-6: apply a `cobalt_name` governance batch after F and before C.
    pub fn apply_name_decision(
        &mut self,
        chain: &Chain,
        height: u64,
        current_nonce: u64,
        hash_alg: GovernanceHashAlgorithm,
        batch: &CobaltNameBatch,
        running_committee: &[GovernanceMember],
        fastpay_running: bool,
    ) -> Result<(), StartLedgerError> {
        if !fastpay_running {
            return Err(StartLedgerError::FastPayNotRunning);
        }
        if self.is_cobalt_running() {
            return Err(StartLedgerError::CobaltAlreadyRunning);
        }
        // Cheap checks before verifying governance signatures.
        if self.complete.contains_key(&batch.decision.digest) {
            return Err(StartLedgerError::AlreadyCompleted);
        }
        let expected_id = cobalt_name_batch_id(chain, &batch.decision);
        if batch.batch_id != expected_id {
            return Err(StartLedgerError::InvalidBatchId);
        }
        let unsigned = cobalt_name_unsigned_batch_json(&batch.decision, batch.batch_id);
        verify_governance_approval(
            chain,
            height,
            current_nonce,
            &unsigned,
            hash_alg,
            &batch.profile_approval,
            running_committee,
        )?;
        if let Some(old) = self.named.take() {
            self.parts.remove(&(old.payer, old.digest));
        }
        self.named = Some(CobaltNaming {
            digest: batch.decision.digest,
            payer: batch.decision.payer,
            progress_height: height,
            maximum: 0,
        });
        Ok(())
    }

    /// BLK-6: apply one ordinary start-part transaction strictly after F and before C.
    /// Returns `Ok(true)` when the final part completes the upload, `Ok(false)` otherwise.
    pub fn apply_start_part(
        &mut self,
        height: u64,
        sender_payer: [u8; 32],
        part: StartPart,
        fastpay_running: bool,
    ) -> Result<bool, StartLedgerError> {
        if !fastpay_running {
            return Err(StartLedgerError::FastPayNotRunning);
        }
        if self.is_cobalt_running() {
            return Err(StartLedgerError::CobaltAlreadyRunning);
        }
        // BLK-6 Expiry: enforce the 1,024-block expiry here even if the caller did
        // not call `expire_upload_before_block(height)` separately.
        self.expire_upload_before_block(height);
        part.validate_shape()?;
        let named = self
            .named
            .as_ref()
            .ok_or(StartLedgerError::NoActiveNaming)?;
        if sender_payer != named.payer {
            return Err(StartLedgerError::WrongPayer);
        }
        if part.digest != named.digest {
            return Err(StartLedgerError::WrongDigest);
        }
        if self.complete.contains_key(&part.digest) {
            return Err(StartLedgerError::AlreadyCompleted);
        }
        // Parts are accepted only in blocks strictly after naming, and never at
        // heights earlier than recorded progress.
        if named.maximum == 0 && height <= named.progress_height {
            return Err(StartLedgerError::PartInNamingBlock);
        }
        if height < named.progress_height {
            return Err(StartLedgerError::InvalidTime);
        }

        let key = (named.payer, named.digest);
        let is_last = part.index + 1 == part.count;

        if part.index == 0 {
            if is_last {
                // Validate completion atomically before changing state so a
                // failed restart leaves the existing staged sequence intact.
                if part.chunk.len() > MAX_START_CONTENT_BYTES {
                    return Err(StartLedgerError::ContentTooLarge);
                }
                if tagged_sha3_384(START_CONTENT_TAG, &part.chunk) != part.digest {
                    return Err(StartLedgerError::ContentDigestMismatch);
                }
                self.complete.insert(part.digest, part.chunk);
                self.parts.remove(&key);
                self.named = None;
                return Ok(true);
            }
            let first_height = self
                .parts
                .get(&key)
                .map_or(height, |existing| existing.first_height);
            self.parts.insert(
                key,
                CobaltUpload {
                    first_height,
                    count: part.count,
                    chunks: vec![part.chunk],
                },
            );
            let named = self.named.as_mut().unwrap();
            if 1 > named.maximum {
                named.maximum = 1;
                named.progress_height = height;
            }
            return Ok(false);
        }

        let existing = self
            .parts
            .get(&key)
            .ok_or(StartLedgerError::InvalidPartIndex)?;
        if existing.count != part.count || usize::from(part.index) != existing.chunks.len() {
            return Err(StartLedgerError::InvalidPartIndex);
        }

        if is_last {
            let total_len: usize = existing
                .chunks
                .iter()
                .map(Vec::len)
                .sum::<usize>()
                .saturating_add(part.chunk.len());
            if total_len > MAX_START_CONTENT_BYTES {
                return Err(StartLedgerError::ContentTooLarge);
            }
            let mut assembled = Vec::with_capacity(total_len);
            for c in &existing.chunks {
                assembled.extend_from_slice(c);
            }
            assembled.extend_from_slice(&part.chunk);
            if tagged_sha3_384(START_CONTENT_TAG, &assembled) != part.digest {
                return Err(StartLedgerError::ContentDigestMismatch);
            }
            self.complete.insert(part.digest, assembled);
            self.parts.remove(&key);
            self.named = None;
            return Ok(true);
        }

        let upload = self.parts.get_mut(&key).unwrap();
        upload.chunks.push(part.chunk);
        let new_len = upload.chunks.len() as u16;
        let named = self.named.as_mut().unwrap();
        if new_len > named.maximum {
            named.maximum = new_len;
            named.progress_height = height;
        }
        Ok(false)
    }

    /// BLK-6 + COB-21 (3)-(4): approve `cobalt_start` at inclusion.
    /// Validates the complete content ONCE against `block_time_ms` and the
    /// target committee (names, block keys, and bridge keys).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_start_decision(
        &mut self,
        chain: &Chain,
        height: u64,
        block_time_ms: u64,
        current_nonce: u64,
        hash_alg: GovernanceHashAlgorithm,
        batch: &CobaltStartBatch,
        running_committee: &[GovernanceMember],
        target_committee: &[GovernanceMember],
        target: CommitteeTarget,
        fastpay_running: bool,
        check_coin_key: CheckCoinKey<'_>,
    ) -> Result<StartApprovalOutcome, StartLedgerError> {
        if !fastpay_running {
            return Err(StartLedgerError::FastPayNotRunning);
        }
        if self.is_cobalt_running() {
            return Err(StartLedgerError::CobaltAlreadyRunning);
        }
        // Cheap checks (batch ID, target committee order, completed content presence & size)
        // before verifying governance signatures.
        let expected_id = cobalt_start_batch_id(chain, batch.digest);
        if batch.batch_id != expected_id {
            return Err(StartLedgerError::InvalidBatchId);
        }
        verify_running_committee_order(target_committee)?;
        let raw = self
            .complete
            .get(&batch.digest)
            .ok_or(StartLedgerError::ContentNotFound)?;
        if raw.len() > MAX_START_CONTENT_BYTES {
            return Err(StartLedgerError::ContentTooLarge);
        }
        if tagged_sha3_384(START_CONTENT_TAG, raw) != batch.digest {
            return Err(StartLedgerError::ContentDigestMismatch);
        }
        let unsigned = cobalt_start_unsigned_batch_json(batch.digest, batch.batch_id);
        verify_governance_approval(
            chain,
            height,
            current_nonce,
            &unsigned,
            hash_alg,
            &batch.profile_approval,
            running_committee,
        )?;
        let content = StartContent::decode(raw, check_coin_key)
            .map_err(StartLedgerError::InvalidStartContent)?;
        if content.chain != *chain {
            return Err(StartLedgerError::InvalidStartContent(Error::WrongChain));
        }
        content
            .validate(block_time_ms)
            .map_err(StartLedgerError::InvalidStartContent)?;
        validate_testnet_start_layout(&content).map_err(StartLedgerError::InvalidStartContent)?;

        // COB-21 (3): match names and both committee keys (block + bridge) to target committee.
        if content.validators.len() != target_committee.len() {
            return Err(StartLedgerError::CommitteeMismatch);
        }
        let mut by_former: BTreeMap<[u8; 32], &GovernanceMember> = BTreeMap::new();
        for m in target_committee {
            by_former.insert(m.former_id, m);
        }
        let mut former_to_cobalt = Vec::with_capacity(content.validators.len());
        for v in &content.validators {
            let former_id = v.former_id();
            let Some(member) = by_former.remove(&former_id) else {
                return Err(StartLedgerError::CommitteeMismatch);
            };
            if member.ledger_name != v.ledger_name
                || member.block_key.as_ref() != &v.public_key_for_blocks
                || member.bridge_key != v.bridge_public_key
            {
                return Err(StartLedgerError::CommitteeMismatch);
            }
            former_to_cobalt.push((former_id, v.validator_id()));
        }
        if !by_former.is_empty() {
            return Err(StartLedgerError::CommitteeMismatch);
        }

        match target {
            CommitteeTarget::Next => self.next = Some(batch.digest),
            CommitteeTarget::Deferred => self.deferred = Some(batch.digest),
        }
        Ok(StartApprovalOutcome {
            target,
            digest: batch.digest,
            former_to_cobalt,
        })
    }

    /// COB-21 (4): any membership, block-key, or bridge-key change to the target
    /// committee discards its recorded start digest (caller restores former IDs).
    pub fn discard_start_approval(&mut self, target: CommitteeTarget) -> bool {
        match target {
            CommitteeTarget::Next => self.next.take().is_some(),
            CommitteeTarget::Deferred => self.deferred.take().is_some(),
        }
    }

    /// COB-21 (5)-(8) & BLK-6: process a pre-Cobalt handover block at `(height, x_ms)`.
    /// If `self.next` carries an approved start digest, this block IS Block C:
    /// install the already-approved content WITHOUT repeating inclusion checks,
    /// compute Z and `first_time`, leave `predecessor` null at C, and clear
    /// `named`, `parts`, `complete`, `next`, `deferred` atomically only on success.
    pub fn advance_handover(
        &mut self,
        height: u64,
        x_ms: u64,
    ) -> Result<HandoverStartOutcome, StartLedgerError> {
        if self.is_cobalt_running() {
            return Err(StartLedgerError::CobaltAlreadyRunning);
        }
        if height == 0 {
            return Err(StartLedgerError::InvalidTime);
        }
        let Some(&start_digest) = self.next.as_ref() else {
            // Normal pre-Cobalt handover: deferred committee becomes the new next.
            self.next = self.deferred.take();
            return Ok(HandoverStartOutcome::NoCobaltStart);
        };
        let raw = self
            .complete
            .get(&start_digest)
            .ok_or(StartLedgerError::ContentNotFound)?;
        if raw.len() > MAX_START_CONTENT_BYTES {
            return Err(StartLedgerError::ContentTooLarge);
        }
        if tagged_sha3_384(START_CONTENT_TAG, raw) != start_digest {
            return Err(StartLedgerError::ContentDigestMismatch);
        }
        let content = StartContent::decode_approved_unchecked(raw)
            .map_err(StartLedgerError::InvalidStartContent)?;
        if content
            .w_ms
            .checked_add(content.d_ms)
            .is_none_or(|sum| sum >= x_ms)
        {
            return Err(StartLedgerError::InvalidTime);
        }
        let diff = x_ms
            .checked_sub(content.w_ms)
            .ok_or(StartLedgerError::InvalidTime)?;
        let z_ms = floor_step(diff);
        let first_time = floor_step(x_ms)
            .checked_add(STEP)
            .ok_or(StartLedgerError::InvalidTime)?;

        let mut coins = BTreeMap::new();
        for key in &content.coin_keys {
            let mut subsets = BTreeMap::new();
            for sharing in &key.subsets {
                let d = sharing.subset.digest(&content.chain);
                subsets.insert(
                    d,
                    CobaltStateSubset {
                        body: sharing.subset.encode(),
                        points: sharing.commitment.iter().map(|p| *p.as_bytes()).collect(),
                    },
                );
            }
            coins.insert(
                key.public_key.clone(),
                CobaltStateCoin {
                    dealer: key.dealer,
                    subsets,
                },
            );
        }
        let mut validators = BTreeMap::new();
        let mut former_to_cobalt = Vec::with_capacity(content.validators.len());
        for v in &content.validators {
            let cid = v.validator_id();
            former_to_cobalt.push((v.former_id(), cid));
            validators.insert(
                cid,
                CobaltStateValidator {
                    name: v.ledger_name.clone(),
                    cobalt: Box::new(v.cobalt_public_key),
                    block: Box::new(v.public_key_for_blocks),
                    bridge: v.bridge_public_key,
                    view: v.first_view.encode(),
                },
            );
        }

        // All checks succeeded; commit installation atomically.
        self.next = None;
        self.active = Some(CobaltActiveState {
            start_height: height,
            first_time,
            w_ms: content.w_ms,
            d_ms: content.d_ms,
            z_ms,
            last_slot: 0,
            predecessor: None,
            pending: BTreeMap::new(),
            switches: BTreeMap::new(),
            settings: BTreeMap::new(),
            coins,
            validators,
        });
        // BLK-6: at C clear the naming decision, parts and content after installation.
        self.named = None;
        self.parts.clear();
        self.complete.clear();
        self.deferred = None;

        Ok(HandoverStartOutcome::StartedCobalt(Box::new(
            BlockCInstallation {
                height,
                x_ms,
                z_ms,
                first_time,
                start_digest,
                content,
                former_to_cobalt,
            },
        )))
    }

    /// Appendix A (`cobalt.state`): fill in Block C's ID before executing C + 1.
    pub fn set_block_c_predecessor(&mut self, block_c_id: Digest) -> Result<(), StartLedgerError> {
        let active = self.active.as_mut().ok_or(StartLedgerError::NotActive)?;
        if active.predecessor.is_some() || active.last_slot != 0 {
            return Err(StartLedgerError::PredecessorAlreadySet);
        }
        active.predecessor = Some(block_c_id);
        Ok(())
    }

    /// Update `cobalt.state.active` after applying a post-C `CobaltBlock`.
    pub fn apply_post_c_block(
        &mut self,
        block: &CobaltBlock,
        effects: &AppliedBlockEffects,
        waiting: &[ListedAmendment],
    ) -> Result<(), StartLedgerError> {
        let active = self.active.as_mut().ok_or(StartLedgerError::NotActive)?;
        let expected_pred = active.predecessor.ok_or_else(|| {
            StartLedgerError::Encoding(
                "block C predecessor ID must be set before applying post-C blocks".into(),
            )
        })?;
        if active.validators.is_empty() {
            return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
        }
        let expected_chain = if !block.fields.listed.is_empty() || !waiting.is_empty() {
            Some(
                active
                    .validators
                    .values()
                    .next()
                    .ok_or(StartLedgerError::InvalidStartContent(Error::InvalidGenesis))
                    .and_then(|v| {
                        SignedTrustView::decode_approved_unchecked(&v.view)
                            .map(|sv| sv.view().chain.clone())
                            .map_err(StartLedgerError::InvalidStartContent)
                    })?,
            )
        } else {
            None
        };
        if block.fields.z_ms < active.z_ms || !block.fields.z_ms.is_multiple_of(STEP) {
            return Err(StartLedgerError::InvalidTime);
        }
        // Compute all fallible checks and values before mutating `active` so errors leave state unchanged.
        let mut expected_slot = active
            .last_slot
            .checked_add(1)
            .ok_or(StartLedgerError::InvalidStartContent(Error::WrongSlot))?;
        // Appendix A `cobalt.state.active` does not store the last listed time once
        // `pending` drains (full cross-block monotonicity is checked by `BlockReplayState`),
        // so enforce both `active.first_time` and any still-pending listed time as the floor.
        let mut min_time = active
            .pending
            .values()
            .map(|&(t, _)| t)
            .fold(active.first_time, u64::max);
        let mut running_pred = expected_pred;
        let mut last_update = None;
        let mut removed_coins = BTreeSet::new();
        let mut listed_encoded: BTreeMap<u64, (u64, Vec<u8>)> = BTreeMap::new();
        for entry in &block.fields.listed {
            if Some(&entry.amendment.chain) != expected_chain.as_ref() {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongChain));
            }
            if entry.amendment.slot != expected_slot || entry.amendment.previous != running_pred {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
            }
            if !entry.time_ms.is_multiple_of(STEP)
                || entry.time_ms < min_time
                || entry.time_ms > block.fields.z_ms
            {
                return Err(StartLedgerError::InvalidTime);
            }
            if let AmendmentBody::RemoveCoinKey { dealer, key } = &entry.amendment.body {
                let Some(coin) = active.coins.get(key) else {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidKey));
                };
                if coin.dealer != *dealer
                    || !removed_coins.insert(key)
                    || removed_coins.len() >= active.coins.len()
                {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidKey));
                }
            }
            let bytes = entry
                .amendment
                .encode()
                .map_err(StartLedgerError::InvalidStartContent)?;
            running_pred = entry
                .amendment
                .digest()
                .map_err(StartLedgerError::InvalidStartContent)?;
            listed_encoded.insert(entry.amendment.slot, (entry.time_ms, bytes));
            min_time = entry.time_ms;
            last_update = Some((entry.amendment.slot, running_pred));
            expected_slot = expected_slot
                .checked_add(1)
                .ok_or(StartLedgerError::InvalidStartContent(Error::WrongSlot))?;
        }
        let new_last_slot = last_update.map_or(active.last_slot, |(slot, _)| slot);
        let mut encoded_pending = BTreeMap::new();
        for entry in waiting {
            if Some(&entry.amendment.chain) != expected_chain.as_ref() {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongChain));
            }
            let slot = entry.amendment.slot;
            if slot == 0 || slot > new_last_slot {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
            }
            if !entry.time_ms.is_multiple_of(STEP)
                || entry.time_ms < active.first_time
                || entry.time_ms > block.fields.z_ms
            {
                return Err(StartLedgerError::InvalidTime);
            }
            if !matches!(
                entry.amendment.body,
                AmendmentBody::RuleSwitch { .. } | AmendmentBody::Setting { .. }
            ) {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongAmendment));
            }
            let bytes = entry
                .amendment
                .encode()
                .map_err(StartLedgerError::InvalidStartContent)?;
            let expected = if slot > active.last_slot {
                listed_encoded.get(&slot)
            } else {
                active.pending.get(&slot)
            };
            if expected.is_none_or(|(t, b)| *t != entry.time_ms || *b != bytes) {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
            }
            if encoded_pending
                .insert(slot, (entry.time_ms, bytes))
                .is_some()
            {
                return Err(StartLedgerError::InvalidStartContent(Error::WrongSlot));
            }
        }
        active.z_ms = block.fields.z_ms;
        if let Some((slot, pred)) = last_update {
            active.last_slot = slot;
            active.predecessor = Some(pred);
        }
        for key in removed_coins {
            active.coins.remove(key);
        }
        active.pending = encoded_pending;
        for entry in &effects.rule_switches_at_start {
            if let AmendmentBody::RuleSwitch { name, enabled } = &entry.amendment.body {
                active.switches.insert(name.clone(), u8::from(*enabled));
            }
        }
        for entry in effects
            .settings_at_start
            .iter()
            .chain(&effects.fastpay_settings_at_end)
        {
            if let AmendmentBody::Setting { name, value } = &entry.amendment.body {
                active.settings.insert(name.clone(), *value);
            }
        }
        Ok(())
    }

    /// Build a `StartBlock` from an already-approved Block C installation
    /// without repeating inclusion checks (COB-21 (5)).
    pub fn to_start_block(
        installation: &BlockCInstallation,
        block_c_id: Digest,
    ) -> Result<StartBlock, Error> {
        StartBlock::from_approved(installation.x_ms, block_c_id, installation.content.clone())
    }

    /// Rebuild a `StartBlock` after a restart past Block C from the stored original
    /// start content (whose digest is Block C's `cobalt_digest`) plus Block C's
    /// header time `block_c_x_ms` and `block_c_id`.
    ///
    /// Uses the stored original start content rather than today's `active.coins` so
    /// coin keys removed by post-C `RemoveCoinKey` amendments remain present in the
    /// Block C genesis for replay and `SlotsEngine::from_stored_state`, and validates
    /// the content once with `StartContent::decode` (zero BLS pairings) against `active`.
    pub fn rebuild_start_block(
        &self,
        chain: &Chain,
        block_c_x_ms: u64,
        block_c_id: Digest,
        block_c_start_digest: Digest,
        original_start_content: &[u8],
        check_coin_key: CheckCoinKey<'_>,
    ) -> Result<StartBlock, StartLedgerError> {
        let active = self.active.as_ref().ok_or(StartLedgerError::NotActive)?;
        if original_start_content.len() > MAX_START_CONTENT_BYTES {
            return Err(StartLedgerError::ContentTooLarge);
        }
        if tagged_sha3_384(START_CONTENT_TAG, original_start_content) != block_c_start_digest {
            return Err(StartLedgerError::ContentDigestMismatch);
        }
        if active
            .w_ms
            .checked_add(active.d_ms)
            .is_none_or(|sum| sum >= block_c_x_ms)
        {
            return Err(StartLedgerError::InvalidTime);
        }
        let expected_first_time = floor_step(block_c_x_ms)
            .checked_add(STEP)
            .ok_or(StartLedgerError::InvalidTime)?;
        if active.first_time != expected_first_time {
            return Err(StartLedgerError::InvalidTime);
        }
        let initial_z = floor_step(block_c_x_ms - active.w_ms);
        if active.z_ms < initial_z || !active.z_ms.is_multiple_of(STEP) {
            return Err(StartLedgerError::InvalidTime);
        }
        if active.last_slot == 0 && active.predecessor.is_some_and(|pred| pred != block_c_id) {
            return Err(StartLedgerError::Encoding(
                "block_c_id does not match active predecessor".into(),
            ));
        }

        let content = StartContent::decode(original_start_content, check_coin_key)
            .map_err(StartLedgerError::InvalidStartContent)?;
        if content.chain != *chain {
            return Err(StartLedgerError::InvalidStartContent(Error::WrongChain));
        }
        if content.w_ms != active.w_ms || content.d_ms != active.d_ms {
            return Err(StartLedgerError::InvalidTime);
        }
        content
            .check_content()
            .map_err(StartLedgerError::InvalidStartContent)?;
        validate_testnet_start_layout(&content).map_err(StartLedgerError::InvalidStartContent)?;

        // Verify original start validators match the fixed `active.validators` map.
        if content.validators.len() != active.validators.len() {
            return Err(StartLedgerError::CommitteeMismatch);
        }
        for v in &content.validators {
            let Some(av) = active.validators.get(&v.validator_id()) else {
                return Err(StartLedgerError::CommitteeMismatch);
            };
            if av.name != v.ledger_name
                || av.cobalt.as_ref() != &v.cobalt_public_key
                || av.block.as_ref() != &v.public_key_for_blocks
                || av.bridge != v.bridge_public_key
                || av.view != v.first_view.encode()
            {
                return Err(StartLedgerError::CommitteeMismatch);
            }
        }

        // Every coin key still live in `active.coins` must match the original Block C
        // start content (removed coin keys remain in `content.coin_keys` for replay).
        let orig_coins: BTreeMap<&CoinKey, _> = content
            .coin_keys
            .iter()
            .map(|k| (&k.public_key, k))
            .collect();
        for (pk, active_coin) in &active.coins {
            let Some(orig) = orig_coins.get(pk) else {
                return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
            };
            if orig.dealer != active_coin.dealer || orig.subsets.len() != active_coin.subsets.len()
            {
                return Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis));
            }
            for s in &orig.subsets {
                let sd = s.subset.digest(chain);
                let Some(asub) = active_coin.subsets.get(&sd) else {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidSubset));
                };
                let orig_points: Vec<[u8; 96]> =
                    s.commitment.iter().map(|p| *p.as_bytes()).collect();
                if asub.body != s.subset.encode() || asub.points != orig_points {
                    return Err(StartLedgerError::InvalidStartContent(Error::InvalidKey));
                }
            }
        }

        StartBlock::from_approved(block_c_x_ms, block_c_id, content)
            .map_err(StartLedgerError::InvalidStartContent)
    }

    fn validate_loaded_invariants(&self) -> Result<(), StartLedgerError> {
        if self.active.is_some() {
            if self.named.is_some()
                || !self.parts.is_empty()
                || !self.complete.is_empty()
                || self.next.is_some()
                || self.deferred.is_some()
            {
                return Err(StartLedgerError::Encoding(
                    "pre-Cobalt fields must be empty once active".into(),
                ));
            }
            return Ok(());
        }
        if let Some(d) = self.next {
            if !self.complete.contains_key(&d) {
                return Err(StartLedgerError::Encoding(
                    "next digest missing from complete".into(),
                ));
            }
        }
        if let Some(d) = self.deferred {
            if !self.complete.contains_key(&d) {
                return Err(StartLedgerError::Encoding(
                    "deferred digest missing from complete".into(),
                ));
            }
        }
        if self.parts.len() > 1 {
            return Err(StartLedgerError::Encoding(
                "at most one active upload may hold staged parts".into(),
            ));
        }
        match (&self.named, self.parts.iter().next()) {
            (None, Some(_)) => {
                return Err(StartLedgerError::Encoding(
                    "staged parts present without active naming".into(),
                ));
            }
            (Some(n), Some(((payer, digest), upload))) => {
                if self.complete.contains_key(&n.digest) {
                    return Err(StartLedgerError::Encoding(
                        "named digest already present in complete".into(),
                    ));
                }
                if *payer != n.payer || *digest != n.digest {
                    return Err(StartLedgerError::Encoding(
                        "staged parts key does not match active naming".into(),
                    ));
                }
                if upload.count < 2 || upload.count > MAX_START_PARTS {
                    return Err(StartLedgerError::InvalidPartCount);
                }
                if upload.chunks.is_empty() || upload.chunks.len() >= usize::from(upload.count) {
                    return Err(StartLedgerError::InvalidPartIndex);
                }
                if upload
                    .chunks
                    .iter()
                    .any(|c| c.len() != START_PART_CHUNK_BYTES)
                {
                    return Err(StartLedgerError::InvalidChunkLength);
                }
                // Note: after a restart to a smaller declared `count`, BLK-6 retains the
                // larger previous `maximum`, so `n.maximum` may legitimately be >= `upload.count`
                // while always bounded by `MAX_START_PARTS` and >= `upload.chunks.len()`.
                if n.maximum < upload.chunks.len() as u16
                    || n.maximum > MAX_START_PARTS
                    || upload.first_height > n.progress_height
                {
                    return Err(StartLedgerError::Encoding(
                        "inconsistent naming progress for staged upload".into(),
                    ));
                }
            }
            (Some(n), None) => {
                if self.complete.contains_key(&n.digest) {
                    return Err(StartLedgerError::Encoding(
                        "named digest already present in complete".into(),
                    ));
                }
                if n.maximum != 0 {
                    return Err(StartLedgerError::Encoding(
                        "nonzero naming maximum without staged parts".into(),
                    ));
                }
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// Encode `cobalt.state` in BLK-4 canonical labelled JSON (full chunks & complete inline).
    /// Returns `None` when every field is absent or empty.
    pub fn to_labelled_json(&self) -> Option<Vec<u8>> {
        if self.is_empty() {
            return None;
        }
        Some(self.encode_json_internal(true).into_bytes())
    }

    /// Decode `cobalt.state` from strict BLK-4 canonical labelled JSON.
    /// Returns `LoadedCobaltState`; call `verify_for_chain` before advancing or
    /// turning loaded content into a `StartBlock`.
    pub fn from_labelled_json(bytes: &[u8]) -> Result<LoadedCobaltState, StartLedgerError> {
        let state = parse_cobalt_state_json(bytes)?;
        state.validate_loaded_invariants()?;
        let expected = state
            .to_labelled_json()
            .ok_or_else(|| StartLedgerError::Encoding("empty labelled cobalt.state".into()))?;
        if expected != bytes {
            return Err(StartLedgerError::Encoding(
                "non-canonical cobalt.state JSON".into(),
            ));
        }
        Ok(LoadedCobaltState(state))
    }

    /// Emit all tag-67 (`0x43`) SBK1 rows (`chain-state-v1.md` Appendix A):
    /// - `[0x43]` with empty `Upload.chunks` and empty `complete` (omitted if otherwise empty)
    /// - `[0x43] || digest_hex(96)` -> JSON hex string for each completed content
    /// - `[0x43] || payer_hex(64) || digest_hex(96) || idx_hex(4)` -> JSON hex string for each chunk
    pub fn to_sbk1_rows(&self) -> BTreeMap<Vec<u8>, Vec<u8>> {
        let mut rows = BTreeMap::new();
        if !self.sbk1_base_is_empty() {
            rows.insert(
                vec![COBALT_STATE_TAG],
                self.encode_json_internal(false).into_bytes(),
            );
        }
        for (digest, content) in &self.complete {
            let mut key = Vec::with_capacity(1 + 96);
            key.push(COBALT_STATE_TAG);
            key.extend_from_slice(bytes_to_hex(&digest.0).as_bytes());
            let mut val = String::with_capacity(content.len() * 2 + 2);
            push_hex_json(content, &mut val);
            rows.insert(key, val.into_bytes());
        }
        for ((payer, digest), upload) in &self.parts {
            let payer_hex = bytes_to_hex(payer);
            let digest_hex = bytes_to_hex(&digest.0);
            for (idx, chunk) in upload.chunks.iter().enumerate() {
                let mut key = Vec::with_capacity(1 + 64 + 96 + 4);
                key.push(COBALT_STATE_TAG);
                key.extend_from_slice(payer_hex.as_bytes());
                key.extend_from_slice(digest_hex.as_bytes());
                key.extend_from_slice(format!("{idx:04x}").as_bytes());
                let mut val = String::with_capacity(chunk.len() * 2 + 2);
                push_hex_json(chunk, &mut val);
                rows.insert(key, val.into_bytes());
            }
        }
        rows
    }

    /// Reconstruct `LoadedCobaltState` strictly from tag-67 (`0x43`) SBK1 rows.
    /// Call `verify_for_chain` before advancing or turning loaded content into a `StartBlock`.
    pub fn from_sbk1_rows(
        rows: &BTreeMap<Vec<u8>, Vec<u8>>,
    ) -> Result<LoadedCobaltState, StartLedgerError> {
        let mut state = CobaltState::default();
        let mut staged_chunks: BTreeMap<([u8; 32], Digest), BTreeMap<u16, Vec<u8>>> =
            BTreeMap::new();

        for (key, value) in rows {
            if key.first().copied() != Some(COBALT_STATE_TAG) {
                return Err(StartLedgerError::Encoding("unexpected tag".into()));
            }
            let suffix = &key[1..];
            if suffix.is_empty() {
                let parsed = parse_cobalt_state_json(value)?;
                if !parsed.complete.is_empty()
                    || parsed.parts.values().any(|u| !u.chunks.is_empty())
                {
                    return Err(StartLedgerError::Encoding(
                        "SBK1 base row must leave chunks and complete empty".into(),
                    ));
                }
                if parsed.sbk1_base_is_empty() {
                    return Err(StartLedgerError::Encoding(
                        "empty SBK1 base row must be omitted".into(),
                    ));
                }
                if parsed.encode_json_internal(false).as_bytes() != value.as_slice() {
                    return Err(StartLedgerError::Encoding(
                        "non-canonical SBK1 base row JSON".into(),
                    ));
                }
                state = parsed;
            } else if suffix.len() == 96 {
                let digest = Digest(parse_fixed_hex_ascii::<48>(suffix)?);
                let content = parse_json_hex_bytes(value)?;
                if content.len() > MAX_START_CONTENT_BYTES {
                    return Err(StartLedgerError::ContentTooLarge);
                }
                if tagged_sha3_384(START_CONTENT_TAG, &content) != digest {
                    return Err(StartLedgerError::ContentDigestMismatch);
                }
                if state.complete.insert(digest, content).is_some() {
                    return Err(StartLedgerError::Encoding("duplicate complete row".into()));
                }
            } else if suffix.len() == 64 + 96 + 4 {
                let payer = parse_fixed_hex_ascii::<32>(&suffix[..64])?;
                let digest = Digest(parse_fixed_hex_ascii::<48>(&suffix[64..160])?);
                let idx_bytes = parse_fixed_hex_ascii::<2>(&suffix[160..164])?;
                let idx = u16::from_be_bytes(idx_bytes);
                let chunk = parse_json_hex_bytes(value)?;
                if chunk.len() != START_PART_CHUNK_BYTES {
                    return Err(StartLedgerError::InvalidChunkLength);
                }
                if staged_chunks
                    .entry((payer, digest))
                    .or_default()
                    .insert(idx, chunk)
                    .is_some()
                {
                    return Err(StartLedgerError::Encoding("duplicate chunk row".into()));
                }
            } else {
                return Err(StartLedgerError::Encoding(
                    "invalid tag 67 suffix length".into(),
                ));
            }
        }

        for (k, chunks_by_idx) in staged_chunks {
            let upload = state.parts.get_mut(&k).ok_or_else(|| {
                StartLedgerError::Encoding("orphan staged chunk without upload record".into())
            })?;
            for (expected_idx, (idx, chunk)) in chunks_by_idx.into_iter().enumerate() {
                if usize::from(idx) != expected_idx {
                    return Err(StartLedgerError::Encoding(
                        "non-consecutive staged chunk indices".into(),
                    ));
                }
                upload.chunks.push(chunk);
            }
        }

        state.validate_loaded_invariants()?;

        // Enforce exact round-trip canonicality across all tag 67 SBK1 rows.
        if state.to_sbk1_rows() != *rows {
            return Err(StartLedgerError::Encoding(
                "non-canonical SBK1 tag 67 row set".into(),
            ));
        }

        Ok(LoadedCobaltState(state))
    }

    fn encode_json_internal(&self, include_inline_blobs: bool) -> String {
        let mut out = String::new();
        out.push_str("{\"named\":");
        match &self.named {
            None => out.push_str("null"),
            Some(n) => {
                out.push_str("{\"digest\":");
                push_hex_json(&n.digest.0, &mut out);
                out.push_str(",\"payer\":");
                push_hex_json(&n.payer, &mut out);
                out.push_str(",\"progress_height\":");
                out.push_str(&n.progress_height.to_string());
                out.push_str(",\"maximum\":");
                out.push_str(&n.maximum.to_string());
                out.push('}');
            }
        }
        out.push_str(",\"parts\":[");
        for (i, ((payer, digest), upload)) in self.parts.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("[[");
            push_hex_json(payer, &mut out);
            out.push(',');
            push_hex_json(&digest.0, &mut out);
            out.push_str("],{\"first_height\":");
            out.push_str(&upload.first_height.to_string());
            out.push_str(",\"count\":");
            out.push_str(&upload.count.to_string());
            out.push_str(",\"chunks\":[");
            if include_inline_blobs {
                for (j, chunk) in upload.chunks.iter().enumerate() {
                    if j > 0 {
                        out.push(',');
                    }
                    push_hex_json(chunk, &mut out);
                }
            }
            out.push_str("]}]");
        }
        out.push_str("],\"complete\":[");
        if include_inline_blobs {
            for (i, (digest, content)) in self.complete.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                push_hex_json(&digest.0, &mut out);
                out.push(',');
                push_hex_json(content, &mut out);
                out.push(']');
            }
        }
        out.push_str("],\"next\":");
        match &self.next {
            None => out.push_str("null"),
            Some(d) => push_hex_json(&d.0, &mut out),
        }
        out.push_str(",\"deferred\":");
        match &self.deferred {
            None => out.push_str("null"),
            Some(d) => push_hex_json(&d.0, &mut out),
        }
        out.push_str(",\"active\":");
        match &self.active {
            None => out.push_str("null"),
            Some(a) => encode_active_json(a, &mut out),
        }
        out.push('}');
        out
    }
}

fn encode_active_json(a: &CobaltActiveState, out: &mut String) {
    out.push_str("{\"start_height\":");
    out.push_str(&a.start_height.to_string());
    out.push_str(",\"first_time\":");
    out.push_str(&a.first_time.to_string());
    out.push_str(",\"W\":");
    out.push_str(&a.w_ms.to_string());
    out.push_str(",\"D\":");
    out.push_str(&a.d_ms.to_string());
    out.push_str(",\"Z\":");
    out.push_str(&a.z_ms.to_string());
    out.push_str(",\"last_slot\":");
    out.push_str(&a.last_slot.to_string());
    out.push_str(",\"predecessor\":");
    match &a.predecessor {
        None => out.push_str("null"),
        Some(d) => push_hex_json(&d.0, out),
    }
    out.push_str(",\"pending\":[");
    for (i, (slot, (time_ms, bytes))) in a.pending.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        out.push_str(&slot.to_string());
        out.push_str(",[");
        out.push_str(&time_ms.to_string());
        out.push(',');
        push_hex_json(bytes, out);
        out.push_str("]]");
    }
    out.push_str("],\"switches\":[");
    for (i, (name, flag)) in a.switches.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        escape_json_str(name, out);
        out.push(',');
        out.push_str(&flag.to_string());
        out.push(']');
    }
    out.push_str("],\"settings\":[");
    for (i, (name, value)) in a.settings.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        escape_json_str(name, out);
        out.push(',');
        out.push_str(&value.to_string());
        out.push(']');
    }
    out.push_str("],\"coins\":[");
    for (i, (pk, coin)) in a.coins.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        push_hex_json(pk.as_bytes(), out);
        out.push_str(",{\"dealer\":");
        push_hex_json(&coin.dealer.0, out);
        out.push_str(",\"subsets\":[");
        for (j, (sd, sub)) in coin.subsets.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push('[');
            push_hex_json(&sd.0, out);
            out.push_str(",{\"body\":");
            push_hex_json(&sub.body, out);
            out.push_str(",\"points\":[");
            for (k, pt) in sub.points.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                push_hex_json(pt, out);
            }
            out.push_str("]}]");
        }
        out.push_str("]}]");
    }
    out.push_str("],\"validators\":[");
    for (i, (vid, v)) in a.validators.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        push_hex_json(&vid.0, out);
        out.push_str(",{\"name\":");
        escape_json_str(&v.name, out);
        out.push_str(",\"cobalt\":");
        push_hex_json(v.cobalt.as_ref(), out);
        out.push_str(",\"block\":");
        push_hex_json(v.block.as_ref(), out);
        out.push_str(",\"bridge\":");
        push_hex_json(&v.bridge, out);
        out.push_str(",\"view\":");
        push_hex_json(&v.view, out);
        out.push_str("}]");
    }
    out.push_str("]}");
}

fn parse_fixed_hex_ascii<const N: usize>(ascii: &[u8]) -> Result<[u8; N], StartLedgerError> {
    if ascii.len() != N * 2 || !ascii.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(StartLedgerError::Encoding("invalid lowercase hex".into()));
    }
    let s = std::str::from_utf8(ascii)
        .map_err(|_| StartLedgerError::Encoding("invalid utf8".into()))?;
    let bytes = hex_to_bytes(s).map_err(|_| StartLedgerError::Encoding("bad hex".into()))?;
    bytes
        .try_into()
        .map_err(|_| StartLedgerError::Encoding("wrong hex width".into()))
}

fn parse_hex_str(s: &str) -> Result<Vec<u8>, StartLedgerError> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(StartLedgerError::Encoding("invalid lowercase hex".into()));
    }
    hex_to_bytes(s).map_err(|_| StartLedgerError::Encoding("bad hex".into()))
}

fn parse_fixed_hex_str<const N: usize>(s: &str) -> Result<[u8; N], StartLedgerError> {
    parse_fixed_hex_ascii::<N>(s.as_bytes())
}

fn parse_json_hex_bytes(raw: &[u8]) -> Result<Vec<u8>, StartLedgerError> {
    let s: String = serde_json::from_slice(raw)
        .map_err(|_| StartLedgerError::Encoding("expected JSON hex string".into()))?;
    let bytes = parse_hex_str(&s)?;
    let mut canon = String::with_capacity(bytes.len() * 2 + 2);
    push_hex_json(&bytes, &mut canon);
    if canon.as_bytes() != raw {
        return Err(StartLedgerError::Encoding(
            "non-canonical JSON hex string".into(),
        ));
    }
    Ok(bytes)
}

fn expect_obj<'a>(
    v: &'a serde_json::Value,
    keys: &[&str],
) -> Result<&'a serde_json::Map<String, serde_json::Value>, StartLedgerError> {
    let map = v
        .as_object()
        .ok_or_else(|| StartLedgerError::Encoding("expected JSON object".into()))?;
    if map.len() != keys.len() || !keys.iter().all(|k| map.contains_key(*k)) {
        return Err(StartLedgerError::Encoding(
            "unexpected or missing JSON object keys".into(),
        ));
    }
    Ok(map)
}

fn expect_u64(v: &serde_json::Value) -> Result<u64, StartLedgerError> {
    v.as_u64()
        .ok_or_else(|| StartLedgerError::Encoding("expected u64".into()))
}

fn expect_u16(v: &serde_json::Value) -> Result<u16, StartLedgerError> {
    u16::try_from(expect_u64(v)?).map_err(|_| StartLedgerError::Encoding("expected u16".into()))
}

fn expect_str(v: &serde_json::Value) -> Result<&str, StartLedgerError> {
    v.as_str()
        .ok_or_else(|| StartLedgerError::Encoding("expected string".into()))
}

fn expect_arr(v: &serde_json::Value) -> Result<&[serde_json::Value], StartLedgerError> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| StartLedgerError::Encoding("expected array".into()))
}

fn parse_opt_digest(v: &serde_json::Value) -> Result<Option<Digest>, StartLedgerError> {
    if v.is_null() {
        Ok(None)
    } else {
        Ok(Some(Digest(parse_fixed_hex_str::<48>(expect_str(v)?)?)))
    }
}

fn parse_cobalt_state_json(bytes: &[u8]) -> Result<CobaltState, StartLedgerError> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| StartLedgerError::Encoding(e.to_string()))?;
    let root = expect_obj(
        &val,
        &["named", "parts", "complete", "next", "deferred", "active"],
    )?;

    let named = if root["named"].is_null() {
        None
    } else {
        let obj = expect_obj(
            &root["named"],
            &["digest", "payer", "progress_height", "maximum"],
        )?;
        Some(CobaltNaming {
            digest: Digest(parse_fixed_hex_str::<48>(expect_str(&obj["digest"])?)?),
            payer: parse_fixed_hex_str::<32>(expect_str(&obj["payer"])?)?,
            progress_height: expect_u64(&obj["progress_height"])?,
            maximum: expect_u16(&obj["maximum"])?,
        })
    };

    let mut parts = BTreeMap::new();
    for entry in expect_arr(&root["parts"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad parts entry".into()));
        }
        let key_pair = expect_arr(&pair[0])?;
        if key_pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad parts key".into()));
        }
        let payer = parse_fixed_hex_str::<32>(expect_str(&key_pair[0])?)?;
        let digest = Digest(parse_fixed_hex_str::<48>(expect_str(&key_pair[1])?)?);
        let up = expect_obj(&pair[1], &["first_height", "count", "chunks"])?;
        let mut chunks = Vec::new();
        for c in expect_arr(&up["chunks"])? {
            chunks.push(parse_hex_str(expect_str(c)?)?);
        }
        if parts
            .insert(
                (payer, digest),
                CobaltUpload {
                    first_height: expect_u64(&up["first_height"])?,
                    count: expect_u16(&up["count"])?,
                    chunks,
                },
            )
            .is_some()
        {
            return Err(StartLedgerError::Encoding("duplicate parts key".into()));
        }
    }

    let mut complete = BTreeMap::new();
    for entry in expect_arr(&root["complete"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad complete entry".into()));
        }
        let digest = Digest(parse_fixed_hex_str::<48>(expect_str(&pair[0])?)?);
        let raw = parse_hex_str(expect_str(&pair[1])?)?;
        if raw.len() > MAX_START_CONTENT_BYTES {
            return Err(StartLedgerError::ContentTooLarge);
        }
        if tagged_sha3_384(START_CONTENT_TAG, &raw) != digest {
            return Err(StartLedgerError::ContentDigestMismatch);
        }
        if complete.insert(digest, raw).is_some() {
            return Err(StartLedgerError::Encoding("duplicate complete key".into()));
        }
    }

    let next = parse_opt_digest(&root["next"])?;
    let deferred = parse_opt_digest(&root["deferred"])?;
    let active = if root["active"].is_null() {
        None
    } else {
        Some(parse_active_json(&root["active"])?)
    };

    Ok(CobaltState {
        named,
        parts,
        complete,
        next,
        deferred,
        active,
    })
}

fn parse_active_json(v: &serde_json::Value) -> Result<CobaltActiveState, StartLedgerError> {
    let obj = expect_obj(
        v,
        &[
            "start_height",
            "first_time",
            "W",
            "D",
            "Z",
            "last_slot",
            "predecessor",
            "pending",
            "switches",
            "settings",
            "coins",
            "validators",
        ],
    )?;

    let mut pending = BTreeMap::new();
    for entry in expect_arr(&obj["pending"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad pending entry".into()));
        }
        let slot = expect_u64(&pair[0])?;
        let val_pair = expect_arr(&pair[1])?;
        if val_pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad pending value".into()));
        }
        let time_ms = expect_u64(&val_pair[0])?;
        let bytes = parse_hex_str(expect_str(&val_pair[1])?)?;
        if pending.insert(slot, (time_ms, bytes)).is_some() {
            return Err(StartLedgerError::Encoding("duplicate pending slot".into()));
        }
    }

    let mut switches = BTreeMap::new();
    for entry in expect_arr(&obj["switches"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad switch entry".into()));
        }
        let name = expect_str(&pair[0])?.to_owned();
        let flag = u8::try_from(expect_u64(&pair[1])?)
            .map_err(|_| StartLedgerError::Encoding("bad switch flag".into()))?;
        if flag > 1 || switches.insert(name, flag).is_some() {
            return Err(StartLedgerError::Encoding("invalid switch entry".into()));
        }
    }

    let mut settings = BTreeMap::new();
    for entry in expect_arr(&obj["settings"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad setting entry".into()));
        }
        let name = expect_str(&pair[0])?.to_owned();
        let value = expect_u64(&pair[1])?;
        if settings.insert(name, value).is_some() {
            return Err(StartLedgerError::Encoding("duplicate setting".into()));
        }
    }

    let mut coins = BTreeMap::new();
    for entry in expect_arr(&obj["coins"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad coin entry".into()));
        }
        let pk_bytes = parse_fixed_hex_str::<96>(expect_str(&pair[0])?)?;
        let pk =
            CoinKey::new(pk_bytes, &|_| true).map_err(StartLedgerError::InvalidStartContent)?;
        let coin_obj = expect_obj(&pair[1], &["dealer", "subsets"])?;
        let dealer = ValidatorId(parse_fixed_hex_str::<32>(expect_str(&coin_obj["dealer"])?)?);
        let mut subsets = BTreeMap::new();
        for sub_entry in expect_arr(&coin_obj["subsets"])? {
            let sp = expect_arr(sub_entry)?;
            if sp.len() != 2 {
                return Err(StartLedgerError::Encoding("bad coin subset entry".into()));
            }
            let sd = Digest(parse_fixed_hex_str::<48>(expect_str(&sp[0])?)?);
            let sub_obj = expect_obj(&sp[1], &["body", "points"])?;
            let body = parse_hex_str(expect_str(&sub_obj["body"])?)?;
            let mut points = Vec::new();
            for p in expect_arr(&sub_obj["points"])? {
                points.push(parse_fixed_hex_str::<96>(expect_str(p)?)?);
            }
            if subsets
                .insert(sd, CobaltStateSubset { body, points })
                .is_some()
            {
                return Err(StartLedgerError::Encoding("duplicate coin subset".into()));
            }
        }
        if coins
            .insert(pk, CobaltStateCoin { dealer, subsets })
            .is_some()
        {
            return Err(StartLedgerError::Encoding("duplicate coin key".into()));
        }
    }

    let mut validators = BTreeMap::new();
    for entry in expect_arr(&obj["validators"])? {
        let pair = expect_arr(entry)?;
        if pair.len() != 2 {
            return Err(StartLedgerError::Encoding("bad validator entry".into()));
        }
        let vid = ValidatorId(parse_fixed_hex_str::<32>(expect_str(&pair[0])?)?);
        let v_obj = expect_obj(&pair[1], &["name", "cobalt", "block", "bridge", "view"])?;
        let name = expect_str(&v_obj["name"])?.to_owned();
        let cobalt = Box::new(parse_fixed_hex_str::<2592>(expect_str(&v_obj["cobalt"])?)?);
        let block = Box::new(parse_fixed_hex_str::<2592>(expect_str(&v_obj["block"])?)?);
        let bridge = parse_fixed_hex_str::<64>(expect_str(&v_obj["bridge"])?)?;
        let view = parse_hex_str(expect_str(&v_obj["view"])?)?;
        if validators
            .insert(
                vid,
                CobaltStateValidator {
                    name,
                    cobalt,
                    block,
                    bridge,
                    view,
                },
            )
            .is_some()
        {
            return Err(StartLedgerError::Encoding("duplicate validator".into()));
        }
    }

    Ok(CobaltActiveState {
        start_height: expect_u64(&obj["start_height"])?,
        first_time: expect_u64(&obj["first_time"])?,
        w_ms: expect_u64(&obj["W"])?,
        d_ms: expect_u64(&obj["D"])?,
        z_ms: expect_u64(&obj["Z"])?,
        last_slot: expect_u64(&obj["last_slot"])?,
        predecessor: parse_opt_digest(&obj["predecessor"])?,
        pending,
        switches,
        settings,
        coins,
        validators,
    })
}

/// Re-export `SignedTrustView` and `EssentialSubset` check helper for active-state validation.
pub fn validate_active_subset_body(body: &[u8]) -> Result<EssentialSubset, Error> {
    EssentialSubset::decode(body)
}

pub fn decode_active_signed_view(
    bytes: &[u8],
    cobalt_key: &PublicKey,
) -> Result<SignedTrustView, Error> {
    SignedTrustView::decode(bytes, cobalt_key)
}
