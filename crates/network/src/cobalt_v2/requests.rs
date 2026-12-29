//! Associate replies only with requests fully written on this socket.
use super::*;
use postfiat_consensus_cobalt::v2::{
    sync::OpenPortion,
    wire::{DontHaveRequest, Message, ValidatorId as Id},
};

pub(super) fn kind(frame: &[u8], chain: &[u8]) -> Option<u8> {
    frame.get(PREFIX..)?.strip_prefix(chain)?.get(40).copied()
}

pub(super) fn validate_confirmation(
    frame: &[u8],
    chain: &[u8],
    peer: ValidatorId,
    key: &PublicKey,
) -> io::Result<()> {
    if !matches!(kind(frame, chain), Some(20 | 22 | 24 | 26)) {
        return Err(ErrorKind::InvalidData.into());
    }
    let msg = Message::decode(frame, Some(key), &|_| true).map_err(invalid)?;
    if msg.chain.encode() != chain
        || msg.sender.0 != peer
        || msg.slot != 0
        || !matches!(
            msg.body,
            MessageBody::GetView(_)
                | MessageBody::GetAmendment(_)
                | MessageBody::GetMessages { .. }
                | MessageBody::GetKey(_)
        )
    {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

/// Appendix A cursor: two u64s, u16 sender count, IDs, Start, Mark, signature.
/// Inspect the same request cheaply for every frame of a multi-frame answer.
pub(super) fn is_portion_resume(frame: &[u8], chain: &[u8]) -> bool {
    if kind(frame, chain) != Some(24) {
        return false;
    }
    let body = &frame[PREFIX + chain.len() + 41..];
    let Some(&[hi, lo]) = body.get(16..18) else {
        return false;
    };
    let start = 18 + 32 * usize::from(u16::from_be_bytes([hi, lo]));
    body.len() == start + 1 + 48 + postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        && matches!(body[start], 1 | 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SingleTarget {
    View(ValidatorId),
    Amendment([u8; 48]),
    Key(ValidatorId),
}

pub(super) enum Request {
    Single(SingleTarget),
    Messages(Box<OpenPortion>),
}

#[derive(Default)]
pub(super) struct Requests {
    portion: Option<OpenPortion>,
    queued: bool,
    singles: VecDeque<SingleTarget>,
    queued_singles: usize,
}

impl Requests {
    pub fn has_open_portion(&self) -> bool {
        self.queued || self.portion.is_some()
    }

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
                if self.has_open_portion() {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let request = Message::decode(frame, Some(&local.signer.public_key), &|_| false)
                    .map_err(invalid)?;
                let open = OpenPortion::new(request, Id(peer)).map_err(invalid)?;
                self.queued = true;
                Ok(Some(Request::Messages(Box::new(open))))
            }
            Some(&kind @ (20 | 22 | 26)) => {
                if self.singles.len() + self.queued_singles >= 64 {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let request = Message::decode(
                    frame,
                    (kind != 26).then_some(local.signer.public_key.as_slice()),
                    &|_| true,
                )
                .map_err(invalid)?;
                let target = match request.body {
                    MessageBody::GetView(id) => SingleTarget::View(id.0),
                    MessageBody::GetAmendment(d) => SingleTarget::Amendment(d.0),
                    MessageBody::GetKey(id) => SingleTarget::Key(id.0),
                    _ => return Err(ErrorKind::InvalidData.into()),
                };
                self.queued_singles += 1;
                Ok(Some(Request::Single(target)))
            }
            _ => Ok(None),
        }
    }

    pub fn sent(&mut self, request: Request) {
        match request {
            Request::Messages(open) => {
                self.queued = false;
                self.portion = Some(*open);
            }
            Request::Single(target) => {
                self.queued_singles -= 1;
                self.singles.push_back(target);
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
            let answer = if code == Some(21) {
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
            } else {
                Message::decode(frame, Some(peer_key), &|_| true)
            }
            .map_err(invalid)?;
            let target = match answer.body {
                MessageBody::View(v) => SingleTarget::View(v.view().owner.0),
                MessageBody::Amendment(a) => {
                    SingleTarget::Amendment(a.digest().map_err(invalid)?.0)
                }
                MessageBody::Key(pk) => {
                    SingleTarget::Key(Id::from_public_key(pk.as_ref()).map_err(invalid)?.0)
                }
                MessageBody::DontHave(DontHaveRequest::GetView(id)) => SingleTarget::View(id.0),
                MessageBody::DontHave(DontHaveRequest::GetAmendment(d)) => {
                    SingleTarget::Amendment(d.0)
                }
                MessageBody::DontHave(DontHaveRequest::GetKey(id)) => SingleTarget::Key(id.0),
                _ => return Err(ErrorKind::InvalidData.into()),
            };
            let pos = self
                .singles
                .iter()
                .position(|&t| t == target)
                .ok_or(ErrorKind::InvalidData)?;
            self.singles.remove(pos);
            return Ok((true, None));
        }
        Ok((false, None))
    }
}
