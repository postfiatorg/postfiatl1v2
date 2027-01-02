//! KEY-4 through KEY-7. No network, wallet or consensus entry point selects this format.
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_types::{
    root_accounts::{ChainHash, EverydayIntent, RootAddress, EVERYDAY, ROOT},
    *,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub mod batch;
pub mod ledger;
mod unique;

type Result<T> = std::result::Result<T, &'static str>;
pub const FRAME: usize = 4724;
const WITHDRAW: &str = "withdraw_everyday_key_v1";

#[derive(Clone)]
pub struct Chain {
    pub name: String,
    pub genesis: [u8; 48],
    pub protocol: u32,
    pub hash: ChainHash,
}

impl Chain {
    fn validate(&self) -> Result<()> {
        if !(1..=64).contains(&self.name.len())
            || !self.name.bytes().all(|b| (32..=126).contains(&b))
            || self.protocol == 0
        {
            return Err("invalid chain");
        }
        Ok(())
    }
    fn bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let n = u8::try_from(self.name.len()).map_err(|_| "long chain")?;
        Ok([
            &[n][..],
            self.name.as_bytes(),
            &self.genesis,
            &self.protocol.to_be_bytes(),
        ]
        .concat())
    }
}

pub fn eligible(t: &SignedTransfer) -> bool {
    let u = &t.unsigned;
    u.orchard_deposit_binding.is_none()
        && RootAddress::is_canonical(&u.from)
        && RootAddress::is_canonical(&u.to)
        && (t.algorithm_id == EVERYDAY.algorithm_id()
            || u.signature_algorithm_id == EVERYDAY.algorithm_id())
}

fn hex<const N: usize>(s: &str) -> Result<[u8; N]> {
    if s.len() != 2 * N || s.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err("noncanonical hex");
    }
    hex_to_bytes(s)
        .map_err(|_| "invalid hex")?
        .try_into()
        .map_err(|_| "width")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Payment {
    pub sender: RootAddress,
    pub version: u64,
    pub recipient: RootAddress,
    pub amount: u64,
    pub fee: u64,
    pub sequence: u64,
    pub signature: Box<[u8; 4627]>,
}

fn open_key(l: &LedgerState, sender: &str, version: u64, h: u64) -> Result<[u8; 2592]> {
    let account = l.account(sender).ok_or("missing sender")?;
    let a = account.root_authority.as_ref().ok_or("missing authority")?;
    let row = a.epochs.last().ok_or("missing key")?;
    if version == 0
        || row.epoch != version
        || a.epoch != version
        || !row.contains(h)
        || row.superseded_at_height.is_some()
        || a.everyday_scheme != EVERYDAY.algorithm_id()
        || row.everyday_scheme != a.everyday_scheme
        || !l.allows_appointment(EVERYDAY, h)
        || account.public_key_hex.as_ref() != Some(&row.public_key_hex)
    {
        return Err("closed or wrong key");
    }
    hex(&row.public_key_hex)
}

impl Payment {
    fn form(&self) -> Result<()> {
        if self.amount == 0 || self.version == 0 {
            return Err("zero amount or key version");
        }
        Ok(())
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        let b: &[u8; FRAME] = b.try_into().map_err(|_| "frame length")?;
        if b[0] != 1 {
            return Err("payment mark");
        }
        let mut input = &b[1..];
        let sender = RootAddress(take(&mut input)?);
        let version = u64::from_be_bytes(take(&mut input)?);
        let recipient = RootAddress(take(&mut input)?);
        let amount = u64::from_be_bytes(take(&mut input)?);
        if amount == 0 || version == 0 {
            return Err("zero amount or key version");
        }
        Ok(Self {
            sender,
            version,
            recipient,
            amount,
            fee: u64::from_be_bytes(take(&mut input)?),
            sequence: u64::from_be_bytes(take(&mut input)?),
            signature: Box::new(take(&mut input)?),
        })
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.form()?;
        let mut out = Vec::with_capacity(FRAME);
        out.push(1);
        out.extend(self.sender.0);
        out.extend(self.version.to_be_bytes());
        out.extend(self.recipient.0);
        for n in [self.amount, self.fee, self.sequence] {
            out.extend(n.to_be_bytes())
        }
        out.extend_from_slice(&*self.signature);
        Ok(out)
    }
    fn unsigned(&self, c: &Chain) -> UnsignedTransfer {
        UnsignedTransfer {
            everyday_intent: Some(EverydayIntent {
                chain_hash: c.hash,
                epoch: self.version,
            }),
            chain_id: c.name.clone(),
            genesis_hash: bytes_to_hex(&c.genesis),
            protocol_version: c.protocol,
            address_namespace: ADDRESS_NAMESPACE.into(),
            transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
            signature_algorithm_id: EVERYDAY.algorithm_id().into(),
            from: self.sender.to_string(),
            to: self.recipient.to_string(),
            amount: self.amount,
            fee: self.fee,
            sequence: self.sequence,
            orchard_deposit_binding: None,
        }
    }
    pub fn id(&self, c: &Chain) -> Result<String> {
        c.validate()?;
        self.form()?;
        let u = self.unsigned(c);
        let id = u
            .everyday_intent
            .ok_or("intent")?
            .id(&u.from, &u.signature_algorithm_id, &u.signing_bytes())
            .ok_or("bad intent")?;
        Ok(bytes_to_hex(&id))
    }
    pub fn expand(&self, c: &Chain, appointed: &[u8; 2592]) -> Result<SignedTransfer> {
        c.validate()?;
        self.form()?;
        Ok(SignedTransfer {
            unsigned: self.unsigned(c),
            algorithm_id: EVERYDAY.algorithm_id().into(),
            public_key_hex: bytes_to_hex(appointed),
            signature_hex: bytes_to_hex(&*self.signature),
        })
    }
    /// Admit a queued legacy payment against the ledger after preceding edits.
    pub fn from_wallet(t: &SignedTransfer, c: &Chain, l: &LedgerState, h: u64) -> Result<Self> {
        c.validate()?;
        let u = &t.unsigned;
        let version = u.everyday_intent.unwrap_or_default().epoch;
        let key = open_key(l, &u.from, version, h)?;
        if hex::<2592>(&t.public_key_hex)? != key {
            return Err("wrong appointed key");
        }
        crate::verification::verify(
            EVERYDAY,
            &key,
            &root_accounts::everyday_context(version),
            &u.signing_bytes(),
            &hex::<4627>(&t.signature_hex)?,
        )
        .map_err(|_| "bad signature")?;
        Self::compact_form(t, c, &key)
    }

    /// Form conversion only. Never use as an authorization decision.
    fn compact_form(t: &SignedTransfer, c: &Chain, appointed: &[u8; 2592]) -> Result<Self> {
        c.validate()?;
        let u = &t.unsigned;
        if !eligible(t)
            || t.algorithm_id != EVERYDAY.algorithm_id()
            || &hex::<2592>(&t.public_key_hex)? != appointed
        {
            return Err("ineligible transfer or wrong key");
        }
        let intent = u.everyday_intent.unwrap_or_default();
        let p = Self {
            sender: u.from.parse()?,
            version: intent.epoch,
            recipient: u.to.parse()?,
            amount: u.amount,
            fee: u.fee,
            sequence: u.sequence,
            signature: Box::new(hex(&t.signature_hex)?),
        };
        if intent.chain_hash != c.hash
            || p.unsigned(c).signing_bytes() != u.signing_bytes()
            || p.id(c)? != crate::transfer_tx_id(t)
        {
            return Err("changed intent");
        }
        Ok(p)
    }
}

fn take<const N: usize>(b: &mut &[u8]) -> Result<[u8; N]> {
    let (a, tail) = b.split_at_checked(N).ok_or("truncated")?;
    *b = tail;
    a.try_into().map_err(|_| "width")
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Withdrawal {
    pub unsigned: WithdrawalFields,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawalFields {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub source: String,
    pub fee: u64,
    pub sequence: u64,
    pub operation: String,
    pub account: String,
    pub epoch: u64,
}

impl Withdrawal {
    pub fn signing_bytes(&self, c: &Chain) -> Result<Vec<u8>> {
        let u = &self.unsigned;
        c.validate()?;
        if u.chain_id.is_empty()
            || u.chain_id.len() > 64
            || !u.chain_id.bytes().all(|b| (32..=126).contains(&b))
            || hex::<48>(&u.genesis_hash).is_err()
            || u.address_namespace != ADDRESS_NAMESPACE
            || u.transaction_kind != WITHDRAW
            || u.operation != WITHDRAW
            || u.signature_algorithm_id != ROOT.algorithm_id()
            || self.algorithm_id != u.signature_algorithm_id
            || u.source != u.account
            || !RootAddress::is_canonical(&u.account)
        {
            return Err("withdrawal domain");
        }
        let mut m=format!("postfiat.asset_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\noperation={}\n",
            u.chain_id,u.genesis_hash,u.protocol_version,u.address_namespace,u.transaction_kind,u.signature_algorithm_id,u.source,u.fee,u.sequence,u.operation).into_bytes();
        m.extend(json(&(&u.account, u.epoch))?);
        Ok(m)
    }
    pub fn id(&self, c: &Chain) -> Result<String> {
        c.validate()?;
        hex::<64>(&self.public_key_hex)?;
        if self.signature_hex.len() != 2 * ROOT.signature_len()
            || !self
                .signature_hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("root signature form");
        }
        let msg = self.signing_bytes(c)?;
        Ok(bytes_to_hex(
            &c.hash.intent_digest(&msg).ok_or("root intent")?,
        ))
    }
}

fn json<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|_| "serialization")
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrapper {
    Transactions(SignedTransfer),
    PaymentsV2(SignedPaymentV2),
    AssetTransactions(SignedAssetTransaction),
    AtomicSwapTransactions(SignedAtomicSwapTransaction),
    FastlanePrimaryTransactions(FastLanePrimaryTransactionV1),
    EscrowTransactions(SignedEscrowTransaction),
    NftTransactions(SignedNftTransaction),
    OfferTransactions(SignedOfferTransaction),
}

impl Wrapper {
    fn id(&self) -> Result<String> {
        Ok(match self {
            Self::Transactions(t) if eligible(t) => return Err("wrapped eligible payment"),
            Self::Transactions(t) => crate::transfer_tx_id(t),
            Self::PaymentsV2(t) => crate::payment_v2_tx_id(t),
            Self::AssetTransactions(t) => crate::asset_transaction_tx_id(t),
            Self::AtomicSwapTransactions(t) => crate::atomic_swap_transaction_tx_id(t),
            Self::FastlanePrimaryTransactions(t) => {
                bytes_to_hex(&t.tx_id().map_err(|_| "lane id")?.0)
            }
            Self::EscrowTransactions(t) => crate::escrow_transaction_tx_id(t),
            Self::NftTransactions(t) => crate::nft_transaction_tx_id(t),
            Self::OfferTransactions(t) => crate::offer_transaction_tx_id(t),
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrappedWithdrawal {
    asset_transactions: Withdrawal,
}

#[derive(Clone)]
pub enum Entry {
    Payment(Payment),
    Withdrawal(Box<Withdrawal>),
    Wrapped(Box<Wrapper>),
}

impl Entry {
    pub fn id(&self, c: &Chain) -> Result<String> {
        c.validate()?;
        match self {
            Self::Payment(p) => p.id(c),
            Self::Withdrawal(w) => w.id(c),
            Self::Wrapped(w) => w.id(),
        }
    }
    fn wrapped(&self) -> Result<Vec<u8>> {
        match self {
            Self::Withdrawal(w) => json(&WrappedWithdrawal {
                asset_transactions: (**w).clone(),
            }),
            Self::Wrapped(w) => json(w),
            _ => Err("not wrapped"),
        }
    }
    fn from_json(b: &[u8]) -> Result<Self> {
        unique::check(b)?;
        // A byte-for-byte round trip also rejects repeated map keys, extra names,
        // omitted defaults, alternate escapes, order changes and whitespace.
        let e = if let Ok(w) = serde_json::from_slice::<WrappedWithdrawal>(b) {
            Self::Withdrawal(Box::new(w.asset_transactions))
        } else {
            Self::Wrapped(Box::new(serde_json::from_slice(b).map_err(|_| "wrapper")?))
        };
        if e.wrapped()? != b {
            return Err("noncanonical wrapper");
        }
        Ok(e)
    }
}

fn next<'a>(b: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = match b.first() {
        Some(1) => FRAME,
        Some(0) => {
            take::<1>(b)?;
            u32::from_be_bytes(take(b)?) as usize
        }
        _ => return Err("entry mark"),
    };
    let (frame, tail) = b.split_at_checked(n).ok_or("entry length")?;
    *b = tail;
    Ok(frame)
}

fn check_ids(entries: &[Entry], c: &Chain) -> Result<()> {
    let mut ids = BTreeSet::new();
    for entry in entries {
        if !ids.insert(entry.id(c)?) {
            return Err("duplicate id");
        }
    }
    Ok(())
}

pub fn encode(entries: &[Entry], c: &Chain) -> Result<Vec<u8>> {
    c.bytes()?;
    if !entries.iter().any(|e| matches!(e, Entry::Payment(_))) {
        return Err("no reference");
    }
    check_ids(entries, c)?;
    let mut out = b"KRB1".to_vec();
    out.extend(
        u32::try_from(entries.len())
            .map_err(|_| "entry count")?
            .to_be_bytes(),
    );
    for e in entries {
        if let Entry::Payment(p) = e {
            out.extend(p.encode()?)
        } else {
            let b = e.wrapped()?;
            out.push(0);
            out.extend(
                u32::try_from(b.len())
                    .map_err(|_| "entry length")?
                    .to_be_bytes(),
            );
            out.extend(b);
        }
    }
    Ok(out)
}

pub fn decode(bytes: &[u8], c: &Chain) -> Result<Vec<Entry>> {
    let mut b = bytes.strip_prefix(b"KRB1").ok_or("batch magic")?;
    let n = u32::from_be_bytes(take(&mut b)?) as usize;
    // Never reserve from an untrusted count. Check every frame before decoding any.
    let mut scan = b;
    let mut reference = false;
    for _ in 0..n {
        reference |= scan.first() == Some(&1);
        next(&mut scan)?;
    }
    if !reference || !scan.is_empty() {
        return Err("missing payment or trailing bytes");
    }
    let mut entries = Vec::new();
    for _ in 0..n {
        let payment = b.first() == Some(&1);
        let frame = next(&mut b)?;
        entries.push(if payment {
            Entry::Payment(Payment::decode(frame)?)
        } else {
            Entry::from_json(frame)?
        });
    }
    c.bytes()?;
    check_ids(&entries, c)?;
    Ok(entries)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Commitment {
    pub payload_hash: String,
    pub batch_id: String,
    pub transaction_count: u64,
    pub archive_hash: String,
}

impl Commitment {
    pub fn checked(bytes: &[u8], c: &Chain) -> Result<(Self, Vec<Entry>)> {
        let entries = decode(bytes, c)?;
        let domain = c.bytes()?;
        let digest = |tag: &[u8], a: &[u8], b: &[u8]| {
            ChainHash::Sha3_384.digest(&[tag, &[0], &domain, a, b])
        };
        let count = u32::try_from(entries.len()).map_err(|_| "count")?;
        let payload = digest(b"postfiat.key.payload.v1", bytes, &[]);
        let batch = digest(b"postfiat.key.batch.v1", &payload, &count.to_be_bytes());
        let archive = digest(b"postfiat.key.archive.v1", &batch, bytes);
        Ok((
            Self {
                payload_hash: bytes_to_hex(&payload),
                batch_id: bytes_to_hex(&batch),
                transaction_count: count.into(),
                archive_hash: bytes_to_hex(&archive),
            },
            entries,
        ))
    }
    pub fn other_transactions(&self, c: &Chain, receipt_ids: &[String]) -> Result<String> {
        c.validate()?;
        if receipt_ids.len() as u64 != self.transaction_count {
            return Err("receipt count");
        }
        let input = json(&(&self.archive_hash, receipt_ids, [] as [u8; 0]))?;
        Ok(bytes_to_hex(
            &c.hash.digest(&[b"postfiat.finality.payload.v1", &input]),
        ))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ledger_tests;
