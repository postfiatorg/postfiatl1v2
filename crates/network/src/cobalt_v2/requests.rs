//! Account only for traffic we actually solicited on this connection.
//! This reads the Appendix A envelope for metering. The node must still
//! verify the complete frame and charge malformed data and bad signatures.
use super::*;
use postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES;

struct Header<'a> {
    sender: ValidatorId,
    slot: u64,
    kind: u8,
    fields: &'a [u8],
}

impl<'a> Header<'a> {
    fn read(frame: &'a [u8], chain: &[u8]) -> Option<Self> {
        let bytes = frame.get(PREFIX..)?.strip_prefix(chain)?;
        let sender = bytes.get(..32)?.try_into().ok()?;
        let slot = u64::from_be_bytes(bytes.get(32..40)?.try_into().ok()?);
        let kind = *bytes.get(40)?;
        let end = if matches!(kind, 26 | 27) {
            bytes.len()
        } else {
            bytes.len().checked_sub(ML_DSA_87_SIGNATURE_BYTES)?
        };
        Some(Self {
            sender,
            slot,
            kind,
            fields: bytes.get(41..end)?,
        })
    }
}

struct Portion {
    slot: u64,
    time: u64,
    masks: BTreeMap<ValidatorId, u16>,
    remaining: usize,
}

impl Portion {
    fn read(bytes: &[u8], peer: ValidatorId) -> Option<Self> {
        let slot = u64::from_be_bytes(bytes.get(..8)?.try_into().ok()?);
        let time = u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?);
        let n = usize::from(u16::from_be_bytes(bytes.get(16..18)?.try_into().ok()?));
        if bytes.len() != 20 + 34 * n {
            return None;
        }
        let (ids, have) = bytes[18..].split_at(n * 32);
        let mut masks = BTreeMap::new();
        for (id, mask) in ids.chunks_exact(32).zip(have.chunks_exact(2)) {
            masks.insert(
                ValidatorId::try_from(id).ok()?,
                u16::from_be_bytes(mask.try_into().ok()?),
            );
        }
        *masks.entry(peer).or_default() |= u16::from_be_bytes(have[n * 2..].try_into().ok()?);
        Some(Self {
            slot,
            time,
            masks,
            remaining: 32,
        })
    }

    fn matches(&self, h: &Header<'_>) -> bool {
        let Some(mask) = self.masks.get(&h.sender) else {
            return false;
        };
        match h.kind {
            4 => {
                h.slot == 0
                    && h.fields
                        .first_chunk::<8>()
                        .is_some_and(|t| u64::from_be_bytes(*t) >= self.time)
            }
            1..=3 | 5..=13 => {
                h.slot > self.slot || (h.slot == self.slot && mask & (1 << (h.kind - 1)) == 0)
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Requests {
    portion: Option<Portion>,
    singles: VecDeque<u8>,
}

impl Requests {
    pub fn sent(&mut self, frame: &[u8], local: &Identity<'_>, peer: ValidatorId) {
        let Some(h) = Header::read(frame, &local.chain) else {
            return;
        };
        if h.sender != local.id || h.slot != 0 {
            return;
        }
        match h.kind {
            24 => self.portion = Portion::read(h.fields, peer),
            20 | 22 | 26 => {
                if self.singles.len() >= 64 {
                    self.singles.pop_front();
                }
                self.singles.push_back(h.kind);
            }
            _ => {}
        }
    }

    pub fn consume(&mut self, frame: &[u8], local: &Identity<'_>, peer: ValidatorId) -> bool {
        let Some(h) = Header::read(frame, &local.chain) else {
            return false;
        };
        if let Some(p) = &mut self.portion {
            if p.remaining > 0 && p.matches(&h) {
                p.remaining -= 1;
                return true;
            }
        }
        if h.sender != peer || h.slot != 0 {
            return false;
        }
        let kind = match h.kind {
            21 | 23 | 27 => h.kind - 1,
            25 => h.fields.first().copied().unwrap_or_default(),
            _ => return false,
        };
        if let Some(i) = self.singles.iter().position(|&k| k == kind) {
            self.singles.remove(i);
            return true;
        }
        false
    }
}
