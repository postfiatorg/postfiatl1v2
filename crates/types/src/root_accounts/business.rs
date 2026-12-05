use super::*;

/// Body projection for the numbered account operations in BV2. Wider operations
/// (including clawbacks of specified locked rights) need additional wire definitions.
#[derive(Clone, Copy, Debug)]
pub enum BusinessFields<'a> {
    NativePayment {
        to: RootAddress,
        amount: u64,
        memos: &'a [u8],
        memo_count: usize,
    },
    Flags {
        set: u32,
        clear: u32,
    },
    CreateAsset {
        code: &'a str,
        version: u32,
        precision: u8,
        name: &'a str,
        cap: Option<u128>,
        flags: u32,
    },
    TrustSet {
        account: RootAddress,
        issuer: RootAddress,
        asset: [u8; 48],
        limit: u64,
        reserve: u64,
        flags: u32,
    },
    IssuedPayment {
        to: RootAddress,
        asset: [u8; 48],
        amount: u64,
        memos: &'a [u8],
        memo_count: usize,
    },
    Burn {
        asset: [u8; 48],
        amount: u64,
    },
    Clawback {
        holder: RootAddress,
        asset: [u8; 48],
        amount: u64,
    },
    CreateEscrow {
        recipient: RootAddress,
        asset: Option<[u8; 48]>,
        amount: u64,
        condition: &'a [u8],
        finish: u64,
        cancel: u64,
    },
    FinishEscrow {
        id: [u8; 48],
        owner: RootAddress,
        recipient: RootAddress,
        fulfillment: &'a [u8],
    },
    CancelEscrow {
        id: [u8; 48],
        owner: RootAddress,
    },
}
impl<'a> Reader<'a> {
    fn amount(&mut self) -> Result<u64> {
        let n = self.u64()?;
        if n == 0 {
            return Err("zero amount");
        }
        Ok(n)
    }
    fn flags(&mut self, allowed: u32) -> Result<u32> {
        let flags = u32::from_be_bytes(self.fixed()?);
        if flags & !allowed != 0 {
            return Err("unknown flag");
        }
        Ok(flags)
    }
    fn bounded(&mut self, limit: usize) -> Result<&'a [u8]> {
        let len = self.len()?;
        if len > limit {
            return Err("oversize operation field");
        }
        self.take(len)
    }
    fn text(&mut self, limit: usize) -> Result<&'a str> {
        std::str::from_utf8(self.bounded(limit)?).map_err(|_| "invalid UTF-8")
    }
    fn memos(&mut self, enabled: bool) -> Result<(&'a [u8], usize)> {
        if !enabled {
            return Ok((&[], 0));
        }
        let raw = self.0;
        let count = usize::from(self.byte()?);
        if count > crate::MAX_PAYMENT_MEMOS {
            return Err("too many memos");
        }
        let mut total = 0;
        for _ in 0..count {
            let size = self.bounded(crate::MAX_PAYMENT_MEMO_TYPE_BYTES)?.len()
                + self.bounded(crate::MAX_PAYMENT_MEMO_FORMAT_BYTES)?.len()
                + self.bounded(crate::MAX_PAYMENT_MEMO_DATA_BYTES)?.len();
            if size == 0 {
                return Err("empty memo");
            }
            total += size;
        }
        if total > crate::MAX_PAYMENT_MEMO_TOTAL_BYTES {
            return Err("oversize memo list");
        }
        Ok((raw, count))
    }
}
impl<'a> BusinessFields<'a> {
    pub(super) fn parse(tag: u8, fields: &'a [u8]) -> Result<Option<Self>> {
        let mut r = Reader(fields);
        let op = match tag {
            1 | 2 => {
                let to = RootAddress(r.fixed()?);
                let amount = r.amount()?;
                let (memos, memo_count) = r.memos(tag == 2)?;
                Self::NativePayment {
                    to,
                    amount,
                    memos,
                    memo_count,
                }
            }
            3 => {
                let set = r.flags(crate::ACCOUNT_ALLOWED_FLAGS)?;
                let clear = r.flags(crate::ACCOUNT_ALLOWED_FLAGS)?;
                if set & clear != 0 || set | clear == 0 {
                    return Err("invalid account flag masks");
                }
                Self::Flags { set, clear }
            }
            6 => {
                let code = r.text(crate::MAX_ISSUED_ASSET_CODE_BYTES)?;
                crate::validate_issued_asset_code(code).map_err(|_| "invalid asset code")?;
                let version = u32::from_be_bytes(r.fixed()?);
                let precision = r.byte()?;
                if version == 0 || precision > crate::MAX_ISSUED_ASSET_PRECISION {
                    return Err("invalid asset version or precision");
                }
                let name = r.text(crate::MAX_ISSUED_ASSET_DISPLAY_NAME_BYTES)?;
                crate::validate_optional_text_field(
                    "display name",
                    name,
                    crate::MAX_ISSUED_ASSET_DISPLAY_NAME_BYTES,
                )
                .map_err(|_| "invalid asset display name")?;
                let cap = match r.byte()? {
                    0 => None,
                    1 => Some(u128::from_be_bytes(r.fixed()?)),
                    _ => return Err("invalid supply cap option"),
                };
                if cap == Some(0) {
                    return Err("zero supply cap");
                }
                Self::CreateAsset {
                    code,
                    version,
                    precision,
                    name,
                    cap,
                    flags: r.flags(7)?,
                }
            }
            7 => Self::TrustSet {
                account: RootAddress(r.fixed()?),
                issuer: RootAddress(r.fixed()?),
                asset: r.fixed()?,
                limit: r.u64()?,
                reserve: r.u64()?,
                flags: r.flags(3)?,
            },
            8 | 9 => {
                let to = RootAddress(r.fixed()?);
                let asset = r.fixed()?;
                let amount = r.amount()?;
                let (memos, memo_count) = r.memos(tag == 9)?;
                Self::IssuedPayment {
                    to,
                    asset,
                    amount,
                    memos,
                    memo_count,
                }
            }
            10 => Self::Burn {
                asset: r.fixed()?,
                amount: r.amount()?,
            },
            11 => Self::Clawback {
                holder: RootAddress(r.fixed()?),
                asset: r.fixed()?,
                amount: r.amount()?,
            },
            12 => {
                let recipient = RootAddress(r.fixed()?);
                let asset = match r.byte()? {
                    0 => None,
                    1 => Some(r.fixed()?),
                    _ => return Err("unknown escrow asset class"),
                };
                let amount = r.amount()?;
                let condition = r.bounded(128)?;
                let finish = r.u64()?;
                let cancel = r.u64()?;
                if (condition.is_empty() && finish == 0 && cancel == 0)
                    || (finish > 0 && cancel > 0 && finish >= cancel)
                {
                    return Err("invalid escrow condition or deadlines");
                }
                Self::CreateEscrow {
                    recipient,
                    asset,
                    amount,
                    condition,
                    finish,
                    cancel,
                }
            }
            13 => Self::FinishEscrow {
                id: r.fixed()?,
                owner: RootAddress(r.fixed()?),
                recipient: RootAddress(r.fixed()?),
                fulfillment: r.bounded(128)?,
            },
            14 => Self::CancelEscrow {
                id: r.fixed()?,
                owner: RootAddress(r.fixed()?),
            },
            // Controls have their own codec. The remaining tags carry independent
            // object or governance authority and are opaque to the account verifier.
            _ => return Ok(None),
        };
        r.end()?;
        Ok(Some(op))
    }
}
