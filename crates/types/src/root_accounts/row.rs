use super::*;
use postfiat_crypto_provider::signature::validate_public_key;

/// Canonical guard-off account row. Keep bound rows even when balance reaches zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub balance: u64,
    pub flags: u32,
    root: Option<[u8; 64]>,
    everyday: Option<Vec<u8>>,
    pub key_epoch: u64,
    pub root_seq: u64,
    pub spend_seq: u64,
    pub window: u64,
    pub used: u128,
}
impl Account {
    pub fn funded(balance: u64) -> Self {
        Self {
            balance,
            flags: 0,
            root: None,
            everyday: None,
            key_epoch: 0,
            root_seq: 0,
            spend_seq: 0,
            window: 0,
            used: 0,
        }
    }
    pub fn root_key(&self) -> Option<&[u8; 64]> {
        self.root.as_ref()
    }
    pub fn everyday_key(&self) -> Option<&[u8]> {
        self.everyday.as_deref()
    }
    pub(super) fn unbound(&self) -> bool {
        self.root.is_none()
            && self.everyday.is_none()
            && self.key_epoch == 0
            && self.root_seq == 0
            && self.spend_seq == 0
            && self.window == 0
            && self.used == 0
    }
    fn check(&self) -> Result<()> {
        if self.flags & !crate::ACCOUNT_ALLOWED_FLAGS != 0 {
            return Err("unknown account flag");
        }
        if self.root.is_none() && !self.unbound() {
            return Err("invalid unbound row");
        }
        if self.root.is_some() && (self.key_epoch == 0 || self.root_seq < self.key_epoch) {
            return Err("invalid bound counters");
        }
        if let Some(pk) = self.everyday_key() {
            validate_public_key(EVERYDAY, pk).map_err(|_| "invalid everyday key")?;
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.check()?;
        let mut out = vec![2];
        out.extend(self.balance.to_be_bytes());
        out.extend(self.flags.to_be_bytes());
        out.push(u8::from(self.root.is_some()));
        if let Some(pk) = self.root {
            out.extend(pk)
        }
        out.push(u8::from(self.everyday.is_some()));
        if let Some(pk) = self.everyday_key() {
            field(&mut out, EVERYDAY.algorithm_id().as_bytes())?;
            field(&mut out, pk)?;
        }
        for counter in [self.key_epoch, self.root_seq, self.spend_seq] {
            out.extend(counter.to_be_bytes());
        }
        out.push(0);
        out.extend(self.window.to_be_bytes());
        out.extend(self.used.to_be_bytes());
        Ok(out)
    }
    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut r = Reader(data);
        r.expect(2)?;
        let balance = r.u64()?;
        let flags = u32::from_be_bytes(r.fixed()?);
        let root = match r.byte()? {
            0 => None,
            1 => Some(r.fixed()?),
            _ => return Err("invalid root option"),
        };
        let everyday = match r.byte()? {
            0 => None,
            1 => {
                r.scheme(EVERYDAY)?;
                Some(r.exact(EVERYDAY.public_key_len())?.to_vec())
            }
            _ => return Err("invalid everyday option"),
        };
        let (key_epoch, root_seq, spend_seq) = (r.u64()?, r.u64()?, r.u64()?);
        r.expect(0)?;
        let window = r.u64()?;
        let used = u128::from_be_bytes(r.fixed()?);
        r.end()?;
        let row = Self {
            balance,
            flags,
            root,
            everyday,
            key_epoch,
            root_seq,
            spend_seq,
            window,
            used,
        };
        row.check()?;
        Ok(row)
    }
    pub(super) fn next_control_state(&self, root: [u8; 64], pk: &[u8], seq: u64) -> Result<Self> {
        let mut next = self.clone();
        next.root = Some(root);
        next.everyday = Some(pk.to_vec());
        next.root_seq = seq;
        next.key_epoch = self.key_epoch.checked_add(1).ok_or("epoch exhausted")?;
        Ok(next)
    }
}
