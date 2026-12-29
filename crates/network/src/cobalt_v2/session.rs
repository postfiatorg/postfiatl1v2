//! Appendix A uses the R7 directional key schedule. The four plaintext
//! length bytes stay visible on the wire and are authenticated as AAD.
use super::*;
use aws_lc_rs::{aead, digest, hkdf};
use postfiat_crypto_provider::bytes_to_hex;

const LABEL: &[u8] = b"postfiat-validator-session-mldsa-v2";
pub(super) const TAG_BYTES: usize = 16;

struct Direction {
    key: aead::LessSafeKey,
    seq: u64,
}

impl Direction {
    fn new(prk: &hkdf::Prk, label: &[u8]) -> io::Result<Self> {
        let info = [LABEL, label];
        let okm = prk.expand(&info, &aead::AES_256_GCM).map_err(invalid)?;
        let key = aead::LessSafeKey::new(aead::UnboundKey::from(okm));
        Ok(Self { key, seq: 0 })
    }

    fn next(&mut self) -> io::Result<aead::Nonce> {
        let seq = self.seq;
        self.seq = seq.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&seq.to_be_bytes());
        Ok(aead::Nonce::assume_unique_for_key(nonce))
    }
}

pub(super) struct Session {
    outgoing: Direction,
    incoming: Direction,
}

impl Session {
    pub fn new(secret: &[u8], reply_digest: &[u8; 48], client: bool) -> io::Result<Self> {
        let reply_hex = bytes_to_hex(reply_digest);
        let salt = digest::digest(&digest::SHA384, reply_hex.as_bytes());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA384, salt.as_ref()).extract(secret);
        let initiator = Direction::new(&prk, b"initiator")?;
        let responder = Direction::new(&prk, b"responder")?;
        let (outgoing, incoming) = if client {
            (initiator, responder)
        } else {
            (responder, initiator)
        };
        Ok(Self { outgoing, incoming })
    }

    pub fn seal(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        let len = frame.get(..PREFIX).ok_or(ErrorKind::InvalidData)?;
        if body_len(len)? != frame.len() - PREFIX {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut wire = Vec::with_capacity(frame.len() + TAG_BYTES);
        wire.extend_from_slice(frame);
        let nonce = self.outgoing.next()?;
        let tag = self
            .outgoing
            .key
            .seal_in_place_separate_tag(
                nonce,
                aead::Aad::from([LABEL, len].concat()),
                &mut wire[PREFIX..],
            )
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
        let nonce = self.incoming.next()?;
        self.incoming
            .key
            .open_in_place(nonce, aead::Aad::from([LABEL, len].concat()), encrypted)
            .map_err(invalid)?;
        wire.truncate(PREFIX + n);
        Ok(wire)
    }

    #[cfg(test)]
    pub fn set_send_counter(&mut self, seq: u64) {
        self.outgoing.seq = seq;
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

    pub fn read(
        &mut self,
        stream: &mut TcpStream,
        session: &mut Session,
        buf: &mut [u8; QUANTUM],
    ) -> io::Result<Option<Vec<u8>>> {
        let target = self.target.max(PREFIX);
        let count = (target - self.bytes.len()).min(QUANTUM);
        let n = read_some(stream, &mut buf[..count])?;
        if n == 0 {
            return Ok(None);
        }
        if self.bytes.capacity() >= COBALT_V2_MAX_FRAME_BYTES / 2
            && self.bytes.len() + n > self.bytes.capacity()
        {
            self.bytes.reserve_exact(target - self.bytes.len());
        }
        self.bytes.extend_from_slice(&buf[..n]);
        if self.bytes.len() < target {
            return Ok(None);
        }
        if target == PREFIX {
            self.target = PREFIX + body_len(&self.bytes)? + TAG_BYTES;
            return Ok(None);
        }
        self.target = 0;
        session.open(std::mem::take(&mut self.bytes)).map(Some)
    }
}
