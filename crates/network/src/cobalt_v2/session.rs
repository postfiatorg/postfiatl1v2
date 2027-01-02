//! Appendix A uses the R7 directional key schedule. The four plaintext
//! length bytes stay visible on the wire and are authenticated as AAD.
use super::*;
use crate::validator_session::{DirectionalSession, HELLO_V2};
use postfiat_crypto_provider::bytes_to_hex;

const LABEL: &[u8] = HELLO_V2.as_bytes();
pub(super) const TAG_BYTES: usize = 16;

pub(super) struct Session(DirectionalSession);

impl Session {
    pub fn new(secret: &[u8], reply_digest: &[u8; 48], client: bool) -> io::Result<Self> {
        DirectionalSession::new(HELLO_V2, secret, &bytes_to_hex(reply_digest), client)
            .map(Self)
            .map_err(invalid)
    }

    pub fn seal(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        let len = frame.get(..PREFIX).ok_or(ErrorKind::InvalidData)?;
        if body_len(len)? != frame.len() - PREFIX {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut wire = Vec::with_capacity(frame.len() + TAG_BYTES);
        wire.extend_from_slice(frame);
        let tag = self
            .0
            .seal_in_place_separate_tag(&[LABEL, len].concat(), &mut wire[PREFIX..])
            .map_err(invalid)?;
        wire.extend_from_slice(tag.as_ref());
        Ok(wire)
    }

    pub fn open(&mut self, mut wire: Vec<u8>) -> io::Result<Vec<u8>> {
        let (len, encrypted) = wire
            .split_at_mut_checked(PREFIX)
            .ok_or(ErrorKind::InvalidData)?;
        let n = body_len(len)?;
        if encrypted.len() != n + TAG_BYTES {
            return Err(ErrorKind::InvalidData.into());
        }
        self.0
            .open_in_place(&[LABEL, len].concat(), encrypted)
            .map_err(invalid)?;
        wire.truncate(PREFIX + n);
        Ok(wire)
    }

    #[cfg(test)]
    pub fn set_send_counter(&mut self, seq: u64) {
        self.0.set_send_counter(seq);
    }
}

/// Read at most one quantum per poll. A length alone never causes a
/// payload-sized allocation. This also reads the confirmation frame.
#[derive(Default)]
pub(super) struct FrameReader {
    bytes: Vec<u8>,
    target: usize,
}

impl FrameReader {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn declared_len(&self) -> Option<usize> {
        (self.target > 0).then(|| self.target.saturating_sub(PREFIX + TAG_BYTES))
    }

    pub fn read_with_limit(
        &mut self,
        stream: &mut TcpStream,
        session: &mut Session,
        buf: &mut [u8; QUANTUM],
        max_frame_bytes: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut budget = QUANTUM;
        self.read_with_budget(stream, session, buf, max_frame_bytes, &mut budget)
    }

    pub fn read_with_budget(
        &mut self,
        stream: &mut TcpStream,
        session: &mut Session,
        buf: &mut [u8],
        max_frame_bytes: usize,
        read_budget: &mut usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let cap = (*read_budget).min(buf.len());
        if cap == 0 {
            return Ok(None);
        }
        let target = self.target.max(PREFIX);
        let count = (target - self.bytes.len()).min(cap);
        let n = read_some(stream, &mut buf[..count])?;
        if n == 0 {
            return Ok(None);
        }
        *read_budget -= n;
        if self.bytes.capacity() >= max_frame_bytes / 2
            && self.bytes.len() + n > self.bytes.capacity()
        {
            self.bytes.reserve_exact(target - self.bytes.len());
        }
        self.bytes.extend_from_slice(&buf[..n]);
        if self.bytes.len() < target {
            return Ok(None);
        }
        if target == PREFIX {
            let body = body_len(&self.bytes)?;
            if body > max_frame_bytes {
                return Err(ErrorKind::InvalidData.into());
            }
            self.target = PREFIX + body + TAG_BYTES;
            return Ok(None);
        }
        self.target = 0;
        let frame = session.open(std::mem::take(&mut self.bytes))?;
        Ok(Some(frame))
    }
}
