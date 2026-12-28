//! A reveal and a fence may reference the same digest-keyed body. Metadata
//! tuples follow the order below. Destructuring and construction are exhaustive.
use super::*;
use crate::{FastPayCertificateV1, FastPayRecoveryRevealV1, FastPayVersionFenceV1};

pub(super) const BODY: u8 = 55;

pub(super) trait Certified: Sized {
    fn index_terms(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }
    fn owner_id(&self) -> &str;
    fn body_id(&self) -> Option<&str>;
    fn parts(&self) -> io::Result<(Vec<u8>, Option<&FastPayCertificateV1>)>;
    fn join(metadata: &[u8], certificate: Option<FastPayCertificateV1>) -> io::Result<Self>;
}
impl Certified for FastPayVersionFenceV1 {
    fn index_terms(&self) -> Vec<Vec<u8>> {
        self.inputs.iter().map(super::fence_key).collect()
    }
    fn owner_id(&self) -> &str {
        &self.lock_id
    }
    fn body_id(&self) -> Option<&str> {
        match &self.decision {
            crate::FastPayRecoveryDecisionV1::Confirmed {
                certificate_digest, ..
            } => Some(certificate_digest),
            crate::FastPayRecoveryDecisionV1::Cancelled => None,
        }
    }
    fn parts(&self) -> io::Result<(Vec<u8>, Option<&FastPayCertificateV1>)> {
        let Self {
            schema,
            operation,
            origin,
            committee_epoch,
            registry_root,
            lock_id,
            inputs,
            decision,
            decided_at_height,
            next_versions,
            certificate,
        } = self;
        Ok((
            encode(&(
                schema,
                operation,
                origin,
                committee_epoch,
                registry_root,
                lock_id,
                inputs,
                decision,
                decided_at_height,
                next_versions,
            ))?,
            certificate.as_ref(),
        ))
    }
    fn join(metadata: &[u8], certificate: Option<FastPayCertificateV1>) -> io::Result<Self> {
        let (
            schema,
            operation,
            origin,
            committee_epoch,
            registry_root,
            lock_id,
            inputs,
            decision,
            decided_at_height,
            next_versions,
        ) = read(metadata)?;
        Ok(Self {
            schema,
            operation,
            origin,
            committee_epoch,
            registry_root,
            lock_id,
            inputs,
            decision,
            decided_at_height,
            next_versions,
            certificate,
        })
    }
}
impl Certified for FastPayRecoveryRevealV1 {
    fn owner_id(&self) -> &str {
        &self.certificate_digest
    }
    fn body_id(&self) -> Option<&str> {
        Some(&self.certificate_digest)
    }
    fn parts(&self) -> io::Result<(Vec<u8>, Option<&FastPayCertificateV1>)> {
        let Self {
            schema,
            lock_id,
            order_digest,
            certificate_digest,
            revealed_at_height,
            certificate,
        } = self;
        Ok((
            encode(&(
                schema,
                lock_id,
                order_digest,
                certificate_digest,
                revealed_at_height,
            ))?,
            Some(certificate),
        ))
    }
    fn join(metadata: &[u8], certificate: Option<FastPayCertificateV1>) -> io::Result<Self> {
        let (schema, lock_id, order_digest, certificate_digest, revealed_at_height) =
            read(metadata)?;
        Ok(Self {
            schema,
            lock_id,
            order_digest,
            certificate_digest,
            revealed_at_height,
            certificate: certificate.ok_or_else(|| bad("missing reveal certificate"))?,
        })
    }
}

impl<T: Certified + Clone + Serialize + DeserializeOwned + Send + Sync + 'static> LedgerRecord
    for T
{
    fn index_terms(&self) -> Vec<Vec<u8>> {
        Certified::index_terms(self)
    }
    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(self.owner_id().as_bytes().to_vec())
    }

    fn write_rows(&self, tag: u8, rows: &mut Rows) -> io::Result<()> {
        let (metadata, certificate) = self.parts()?;
        let reference = certificate
            .map(|_| {
                self.body_id()
                    .ok_or_else(|| bad("certificate without digest"))
            })
            .transpose()?;
        // The explicit reference distinguishes a confirmed fence without a body.
        let mut meta = vec![u8::from(reference.is_some())];
        if let Some(id) = reference {
            let n = u32::try_from(id.len()).map_err(|_| bad("certificate digest too long"))?;
            meta.extend(n.to_be_bytes());
            meta.extend(id.as_bytes());
        }
        if let (Some(c), Some(id)) = (certificate, reference) {
            let (body, permutation) = canonical_body(c)?;
            if !permutation.is_empty() {
                meta[0] = 2;
                meta.extend((permutation.len() as u32).to_be_bytes());
                for position in permutation {
                    meta.extend(position.to_be_bytes());
                }
            }
            let k = key(BODY, id.as_bytes());
            if let Some(previous) = rows.get(&k) {
                if *previous != body {
                    return Err(bad("conflicting certificate bodies for digest"));
                }
            } else {
                rows.insert(k, body);
            }
        }
        meta.extend(metadata);
        identity::insert(rows, key(tag, self.owner_id().as_bytes()), meta)
    }
}

// The execution digest sorts signers. Preserve the exact order of each
// authenticated witness while storing the expensive signatures only once.
fn canonical_body(c: &FastPayCertificateV1) -> io::Result<(Vec<u8>, Vec<u32>)> {
    fn order<T>(votes: &[T], id: impl Fn(&T) -> &str) -> io::Result<Vec<u32>> {
        if votes.windows(2).all(|w| id(&w[0]) <= id(&w[1])) {
            return Ok(Vec::new());
        }
        let len = u32::try_from(votes.len()).map_err(|_| bad("too many votes"))?;
        let mut positions: Vec<_> = (0..len).collect();
        positions.sort_by_key(|&i| id(&votes[i as usize]));
        Ok(positions)
    }
    let positions = match c {
        FastPayCertificateV1::Transfer(c) => order(&c.votes, |v| &v.validator_id)?,
        FastPayCertificateV1::Unwrap(c) => order(&c.votes, |v| &v.validator_id)?,
    };
    if positions.is_empty() {
        return Ok((encode(c)?, positions));
    }
    let mut sorted = c.clone();
    match &mut sorted {
        FastPayCertificateV1::Transfer(c) => {
            c.votes.sort_by(|a, b| a.validator_id.cmp(&b.validator_id))
        }
        FastPayCertificateV1::Unwrap(c) => {
            c.votes.sort_by(|a, b| a.validator_id.cmp(&b.validator_id))
        }
    }
    Ok((encode(&sorted)?, positions))
}

fn split_reference(value: &[u8]) -> io::Result<(Option<&[u8]>, &[u8])> {
    match value.split_first() {
        Some((0, tail)) => Ok((None, tail)),
        Some((1 | 2, tail)) => {
            let (size, tail) = tail
                .split_first_chunk::<4>()
                .ok_or_else(|| bad("short digest size"))?;
            let (id, tail) = tail
                .split_at_checked(u32::from_be_bytes(*size) as usize)
                .ok_or_else(|| bad("short digest"))?;
            Ok((Some(id), tail))
        }
        _ => Err(bad("invalid certificate reference marker")),
    }
}

// Normal settlement only adds references. A rollback or collection replacement
// can drop the last owner. Inspect the survivors once only in that case.
pub(super) fn remove_unreferenced(
    ledger: &LedgerState,
    mirror: &Mirror,
    delta: &mut Changes,
) -> io::Result<()> {
    let mut removed = std::collections::BTreeSet::new();
    for (k, new) in delta.range(vec![30]..vec![32]) {
        if let Some(old) = mirror.rows.get(k) {
            if let Some(id) = split_reference(old)?.0 {
                if new
                    .as_deref()
                    .map(split_reference)
                    .transpose()?
                    .and_then(|r| r.0)
                    != Some(id)
                {
                    removed.insert(id);
                }
            }
        }
    }
    if !removed.is_empty() {
        for reveal in &ledger.fastpay_recovery_reveals {
            removed.remove(reveal.certificate_digest.as_bytes());
        }
        for fence in &ledger.fastpay_version_fences {
            if let Some(id) = fence.body_id().filter(|_| fence.certificate.is_some()) {
                removed.remove(id.as_bytes());
            }
        }
        for id in removed {
            delta.insert(key(BODY, id), None);
        }
    }
    Ok(())
}

pub(super) fn restore<
    T: Certified + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
>(
    dest: &mut LedgerVec<T>,
    suffix: &[u8],
    value: &[u8],
    rows: &Rows,
) -> io::Result<()> {
    let (reference, mut metadata) = split_reference(value)?;
    let mut body: Option<FastPayCertificateV1> = reference
        .map(|id| {
            read(
                rows.get(&key(BODY, id))
                    .ok_or_else(|| bad("missing certificate body"))?,
            )
        })
        .transpose()?;
    if value[0] == 2 {
        let (count, rest) = metadata
            .split_first_chunk::<4>()
            .ok_or_else(|| bad("short vote order"))?;
        let count = u32::from_be_bytes(*count) as usize;
        let (raw, tail) = rest
            .split_at_checked(
                count
                    .checked_mul(4)
                    .ok_or_else(|| bad("vote count overflow"))?,
            )
            .ok_or_else(|| bad("short vote order"))?;
        fn reorder<T>(votes: &mut Vec<T>, raw: &[u8]) -> io::Result<()> {
            if raw.len() / 4 != votes.len() {
                return Err(bad("incorrect vote count"));
            }
            let mut ordered: Vec<_> = raw
                .chunks_exact(4)
                .zip(votes.drain(..))
                .map(|(b, v)| (u32::from_be_bytes(b.try_into().unwrap()), v))
                .collect();
            ordered.sort_by_key(|(i, _)| *i);
            for (i, (position, v)) in ordered.into_iter().enumerate() {
                if position as usize != i {
                    return Err(bad("invalid vote order"));
                }
                votes.push(v);
            }
            Ok(())
        }
        match body.as_mut().ok_or_else(|| bad("missing ordered body"))? {
            FastPayCertificateV1::Transfer(c) => reorder(&mut c.votes, raw)?,
            FastPayCertificateV1::Unwrap(c) => reorder(&mut c.votes, raw)?,
        }
        metadata = tail;
    }
    let v = T::join(metadata, body)?;
    if v.owner_id().as_bytes() != suffix
        || reference.is_some_and(|id| Some(id) != v.body_id().map(str::as_bytes))
    {
        return Err(bad("wrong certificate owner or reference"));
    }
    dest.push(v);
    Ok(())
}
