//! Role-separated account witnesses for direct deposit operations.
use super::{Result, EVERYDAY, ROOT};

pub const CONTEXT: &[u8] = b"postfiat-l1-v2/deposit/v2";

pub struct DepositWitness<'a> {
    pub epoch: u64,
    pub root_key: &'a [u8],
    pub everyday: Option<&'a [u8]>,
    pub root: &'a [u8],
}

impl<'a> DepositWitness<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self> {
        let (header, rest) = bytes.split_at_checked(13).ok_or("short deposit witness")?;
        if &header[..4] != b"PFD2" {
            return Err("invalid deposit witness version");
        }
        let epoch = u64::from_be_bytes(header[5..].try_into().map_err(|_| "invalid epoch")?);
        let (root_key, rest) = rest
            .split_at_checked(ROOT.public_key_len())
            .ok_or("short root key")?;
        let (everyday, root) = match header[4] {
            2 => {
                let (day, root) = rest
                    .split_at_checked(EVERYDAY.signature_len())
                    .ok_or("short everyday signature")?;
                (Some(day), root)
            }
            3 => (None, rest),
            _ => return Err("invalid deposit authority mode"),
        };
        if root.len() != ROOT.signature_len() {
            return Err("invalid root signature size");
        }
        Ok(Self {
            epoch,
            root_key,
            everyday,
            root,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = b"PFD2".to_vec();
        out.push(if self.everyday.is_some() { 2 } else { 3 });
        out.extend(self.epoch.to_be_bytes());
        out.extend(self.root_key);
        if let Some(signature) = self.everyday {
            out.extend(signature);
        }
        out.extend(self.root);
        out
    }
}

pub fn signing_bytes(body: &[u8], epoch: u64, dual: bool, slot: u8) -> Vec<u8> {
    let mut out = vec![slot, if dual { 2 } else { 3 }];
    out.extend(epoch.to_be_bytes());
    out.extend((body.len() as u64).to_be_bytes());
    out.extend(body);
    out
}
