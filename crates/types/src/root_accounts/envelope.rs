use super::*;
use postfiat_crypto_provider::signature::{self, SignatureKeyPair};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    pub chain_id: String,
    pub genesis: [u8; 48],
    pub protocol_version: u32,
}
impl Domain {
    pub fn validate(&self) -> Result<()> {
        check_chain(self.chain_id.as_bytes())
    }
}
fn check_chain(bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() || bytes.len() > 64 || bytes.iter().any(u8::is_ascii_control) {
        return Err("invalid chain ID");
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum Operation {
    Appoint(Vec<u8>),
    Replace(Vec<u8>),
    /// Canonical BV2 op_fields from the corresponding transaction codec.
    /// Authenticating these bytes does not validate the inner operation or other authorities.
    Business {
        tag: u8,
        fields: Vec<u8>,
    },
}
fn authority(kind: u8) -> Result<(u8, SignatureScheme)> {
    match kind {
        4 | 5 => Ok((1, ROOT)),
        1..=3 | 6..=19 => Ok((0, EVERYDAY)),
        _ => Err("unassigned or unsupported account tag"),
    }
}
impl Operation {
    fn tag(&self) -> u8 {
        match self {
            Self::Appoint(_) => 4,
            Self::Replace(_) => 5,
            Self::Business { tag, .. } => *tag,
        }
    }
    fn fields(&self, out: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Appoint(pk) | Self::Replace(pk) => {
                signature::validate_public_key(EVERYDAY, pk).map_err(|_| "invalid everyday key")?;
                field(out, EVERYDAY.algorithm_id().as_bytes())?;
                field(out, pk)?;
                if matches!(self, Self::Appoint(_)) {
                    out.push(0)
                }
            }
            Self::Business { tag, fields } => {
                if authority(*tag)?.0 != 0 {
                    return Err("root control requires typed fields");
                }
                out.extend(fields);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Intent {
    pub sender: RootAddress,
    pub sequence: u64,
    pub epoch: u64,
    pub fee: u64,
}
pub fn sign(
    domain: &Domain,
    intent: Intent,
    op: &Operation,
    key: &SignatureKeyPair,
) -> Result<Vec<u8>> {
    domain.validate()?;
    let kind = op.tag();
    let (mode, scheme) = authority(kind)?;
    if key.scheme != scheme {
        return Err("incorrect signing role");
    }
    let mut u = vec![2, kind];
    field(&mut u, domain.chain_id.as_bytes())?;
    u.extend(domain.genesis);
    u.extend(domain.protocol_version.to_be_bytes());
    field(&mut u, scheme.algorithm_id().as_bytes())?;
    u.push(0);
    u.extend(intent.sender.0);
    u.extend(intent.sequence.to_be_bytes());
    u.extend(intent.fee.to_be_bytes());
    u.push(mode);
    u.extend(intent.epoch.to_be_bytes());
    op.fields(&mut u)?;
    let signature = signature::sign(scheme, &key.private_key, CONTEXT, &slot_zero(&u))
        .map_err(|_| "signature generation failed")?;
    let mut wire = vec![2];
    field(&mut wire, &u)?;
    field(&mut wire, scheme.algorithm_id().as_bytes())?;
    field(&mut wire, &key.public_key)?;
    field(&mut wire, &signature)?;
    wire.push(0);
    Ok(wire)
}
fn slot_zero(unsigned: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(1 + unsigned.len());
    msg.push(0);
    msg.extend(unsigned);
    msg
}

#[derive(Debug)]
pub struct Envelope<'a> {
    unsigned: &'a [u8],
    scheme: SignatureScheme,
    primary: &'a [u8],
    signature: &'a [u8],
    chain: &'a str,
    genesis: [u8; 48],
    version: u32,
    intent: Intent,
    kind: u8,
    fields: &'a [u8],
    proposed_key: Option<&'a [u8]>,
}
impl<'a> Envelope<'a> {
    /// All variable fields borrow bounded input. Check both witness lengths and the
    /// complete frame before importing a key or decoding operation-specific data.
    pub fn decode(data: &'a [u8], max_bytes: usize) -> Result<Self> {
        if data.len() > max_bytes {
            return Err("transaction byte budget exceeded");
        }
        let mut wire = Reader(data);
        wire.expect(2)?;
        let unsigned = wire.field()?;
        let mut u = Reader(unsigned);
        u.expect(2)?;
        let kind = u.byte()?;
        let (mode, scheme) = authority(kind)?;
        let chain = u.field()?;
        check_chain(chain)?;
        let chain = std::str::from_utf8(chain).map_err(|_| "invalid chain ID")?;
        let genesis = u.fixed()?;
        let version = u32::from_be_bytes(u.fixed()?);
        u.scheme(scheme)?;
        u.expect(0)?;
        let sender = RootAddress(u.fixed()?);
        let sequence = u.u64()?;
        let fee = u.u64()?;
        u.expect(mode)?;
        let epoch = u.u64()?;
        let fields = u.0;
        wire.scheme(scheme)?;
        let primary = wire.exact(scheme.public_key_len())?;
        let signature = wire.exact(scheme.signature_len())?;
        wire.expect(0)?;
        wire.end()?;
        let proposed_key = if mode == 1 {
            u.scheme(EVERYDAY)?;
            let pk = u.exact(EVERYDAY.public_key_len())?;
            if kind == 4 {
                u.expect(0)?
            }
            u.end()?;
            Some(pk)
        } else {
            None
        };
        Ok(Self {
            unsigned,
            scheme,
            primary,
            signature,
            chain,
            genesis,
            version,
            intent: Intent {
                sender,
                sequence,
                fee,
                epoch,
            },
            kind,
            fields,
            proposed_key,
        })
    }
    pub fn kind(&self) -> u8 {
        self.kind
    }
    pub fn intent(&self) -> Intent {
        self.intent
    }
    pub fn fields(&self) -> &'a [u8] {
        self.fields
    }
    pub fn id(&self, hash: ChainHash) -> [u8; 48] {
        hash.digest(&[
            b"\x09postfiat.tx-intent.v2",
            &(self.unsigned.len() as u32).to_be_bytes(),
            self.unsigned,
        ])
    }
    fn check_domain(
        &self,
        row: &Account,
        id: RootAddress,
        domain: &Domain,
        last_seq: u64,
    ) -> Result<()> {
        if self.chain != domain.chain_id
            || self.genesis != domain.genesis
            || self.version != domain.protocol_version
            || self.intent.sender != id
        {
            return Err("wrong signing domain or sender");
        }
        if self.intent.epoch != row.key_epoch
            || Some(self.intent.sequence) != last_seq.checked_add(1)
        {
            return Err("stale epoch or sequence");
        }
        Ok(())
    }
    fn verify(&self) -> Result<()> {
        signature::verify(
            self.scheme,
            self.primary,
            CONTEXT,
            &slot_zero(self.unsigned),
            self.signature,
        )
        .map_err(|_| "invalid account signature")
    }
    /// Returns a proposed row. Admission must enforce fees, block capacity and protective-edit policy before committing.
    pub fn verify_root_control(
        &self,
        row: &Account,
        id: RootAddress,
        domain: &Domain,
        hash: ChainHash,
    ) -> Result<Account> {
        let pk = self.proposed_key.ok_or("expected root control")?;
        self.check_domain(row, id, domain, row.root_seq)?;
        let root = self
            .primary
            .try_into()
            .map_err(|_| "invalid root key length")?;
        if RootAddress::derive(hash, &root) != id {
            return Err("root does not own address");
        }
        match (self.kind, row.root_key()) {
            (4, None) => (),
            (5, Some(old)) if old == &root && row.everyday_key() != Some(pk) => (),
            _ => return Err("invalid root control transition"),
        }
        if row.key_epoch == u64::MAX {
            return Err("epoch exhausted");
        }
        signature::validate_public_key(EVERYDAY, pk).map_err(|_| "invalid everyday key")?;
        self.verify()?;
        row.next_control_state(root, pk, self.intent.sequence)
    }
    /// Verify only the outer fee payer. The typed business executor is responsible
    /// for its codec, effects, other principals, fees and atomic spend sequence update.
    pub fn verify_everyday(&self, row: &Account, id: RootAddress, domain: &Domain) -> Result<()> {
        if self.scheme != EVERYDAY || row.everyday_key() != Some(self.primary) {
            return Err("unbound or incorrect everyday key");
        }
        self.check_domain(row, id, domain, row.spend_seq)?;
        self.verify()
    }
}

impl Envelope<'_> {
    pub fn native_payment(&self) -> Result<(RootAddress, u64, usize)> {
        if !matches!(self.kind, 1 | 2) {
            return Err("expected native payment");
        }
        let mut r = Reader(self.fields);
        let to = RootAddress(r.fixed()?);
        let amount = r.u64()?;
        if amount == 0 {
            return Err("zero payment");
        }
        let count = if self.kind == 2 {
            usize::from(r.byte()?)
        } else {
            0
        };
        if count > crate::MAX_PAYMENT_MEMOS {
            return Err("too many memos");
        }
        let mut total = 0;
        for _ in 0..count {
            let mut size = 0;
            for limit in [
                crate::MAX_PAYMENT_MEMO_TYPE_BYTES,
                crate::MAX_PAYMENT_MEMO_FORMAT_BYTES,
                crate::MAX_PAYMENT_MEMO_DATA_BYTES,
            ] {
                let len = r.field()?.len();
                if len > limit {
                    return Err("oversize memo field");
                }
                size += len;
            }
            if size == 0 {
                return Err("empty memo");
            }
            total += size;
        }
        if total > crate::MAX_PAYMENT_MEMO_TOTAL_BYTES {
            return Err("oversize memo list");
        }
        r.end()?;
        Ok((to, amount, count))
    }
    pub fn account_flags(&self) -> Result<(u32, u32)> {
        if self.kind != 3 {
            return Err("expected account set");
        }
        let mut r = Reader(self.fields);
        let set = u32::from_be_bytes(r.fixed()?);
        let clear = u32::from_be_bytes(r.fixed()?);
        r.end()?;
        if (set | clear) == 0
            || (set | clear) & !crate::ACCOUNT_ALLOWED_FLAGS != 0
            || set & clear != 0
        {
            return Err("invalid account flag masks");
        }
        Ok((set, clear))
    }
}
