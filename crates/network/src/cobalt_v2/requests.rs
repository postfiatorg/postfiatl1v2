//! Associate replies only with requests fully written on this socket.
use super::*;
use postfiat_consensus_cobalt::v2::{
    sync::OpenPortion,
    wire::{Message, ValidatorId as Id},
};

pub(super) fn kind(frame: &[u8], chain: &[u8]) -> Option<u8> {
    frame.get(PREFIX..)?.strip_prefix(chain)?.get(40).copied()
}

pub(super) enum Request {
    Single(u8),
    Messages(Box<OpenPortion>),
}

#[derive(Default)]
pub(super) struct Requests {
    portion: Option<OpenPortion>,
    queued: bool,
    singles: VecDeque<u8>,
}

impl Requests {
    pub fn queue(
        &mut self,
        frame: &[u8],
        local: &Identity<'_>,
        peer: ValidatorId,
    ) -> io::Result<Option<Request>> {
        let Some(header) = frame[PREFIX..].strip_prefix(local.chain.as_slice()) else {
            return Ok(None);
        };
        if header.get(..32) != Some(local.id.as_slice()) || header.get(32..40) != Some(&[0; 8]) {
            return Ok(None);
        }
        match header.get(40) {
            Some(24) => {
                if self.queued || self.portion.is_some() {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let request = Message::decode(frame, Some(&local.signer.public_key), &|_| false)
                    .map_err(invalid)?;
                let open = OpenPortion::new(request, Id(peer)).map_err(invalid)?;
                self.queued = true;
                Ok(Some(Request::Messages(Box::new(open))))
            }
            Some(&kind @ (20 | 22 | 26)) => Ok(Some(Request::Single(kind))),
            _ => Ok(None),
        }
    }

    pub fn sent(&mut self, request: Request) {
        match request {
            Request::Messages(open) => {
                self.queued = false;
                self.portion = Some(*open);
            }
            Request::Single(kind) => {
                if self.singles.len() >= 64 {
                    self.singles.pop_front();
                }
                self.singles.push_back(kind);
            }
        }
    }

    pub fn consume(
        &mut self,
        frame: &[u8],
        local: &Identity<'_>,
        peer: ValidatorId,
        peer_key: &PublicKey,
        keys: &BTreeMap<ValidatorId, Box<PublicKey>>,
    ) -> io::Result<(bool, Option<Message>)> {
        let code = kind(frame, &local.chain);
        if code == Some(31) || self.portion.as_ref().is_some_and(|p| !p.awaiting_header()) {
            let open = self.portion.as_mut().ok_or(ErrorKind::InvalidData)?;
            // Authenticate the original envelope here. The agreement engine
            // applies its own coin group checks before using a point.
            open.receive(
                frame,
                peer_key,
                |id| keys.get(&id.0).map(Box::as_ref),
                &|_| true,
            )
            .map_err(invalid)?;
            let next = if open.complete() {
                let next = open.next_request();
                self.portion = None;
                next
            } else {
                None
            };
            return Ok((true, next));
        }
        if matches!(code, Some(21 | 23 | 25 | 27)) {
            let header = frame[PREFIX..]
                .strip_prefix(local.chain.as_slice())
                .ok_or(ErrorKind::InvalidData)?;
            if header.get(..32) != Some(peer.as_slice()) || header.get(32..40) != Some(&[0; 8]) {
                return Err(ErrorKind::InvalidData.into());
            }
            let kind = match code {
                Some(k @ (21 | 23 | 27)) => k - 1,
                Some(25) => header.get(41).copied().ok_or(ErrorKind::InvalidData)?,
                _ => unreachable!(),
            };
            let pos = self
                .singles
                .iter()
                .position(|&k| k == kind)
                .ok_or(ErrorKind::InvalidData)?;
            match code {
                Some(21) => {
                    let owner: ValidatorId = header
                        .get(41 + local.chain.len()..41 + local.chain.len() + 32)
                        .and_then(|b| b.try_into().ok())
                        .ok_or(ErrorKind::InvalidData)?;
                    let owner_key = if owner == peer {
                        Some(peer_key.as_slice())
                    } else {
                        keys.get(&owner).map(|k| k.as_slice())
                    };
                    Message::decode_with_view_key(frame, Some(peer_key), owner_key, &|_| true)
                        .map_err(invalid)?;
                }
                Some(23 | 25) => {
                    Message::decode(frame, Some(peer_key), &|_| true).map_err(invalid)?;
                }
                Some(27) => {
                    Message::decode(frame, None, &|_| true).map_err(invalid)?;
                }
                _ => unreachable!(),
            }
            self.singles.remove(pos);
            return Ok((true, None));
        }
        Ok((false, None))
    }
}
