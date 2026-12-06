//! The two embedded FastPay certificate fields are independent rows. Metadata
//! tuples follow the order below. Destructuring and construction are exhaustive.
use super::*;
use crate::{FastPayCertificateV1, FastPayRecoveryRevealV1, FastPayVersionFenceV1};

pub(super) trait Certified: Sized {
    fn index_terms(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }
    fn owner_id(&self) -> &str;
    fn body_id(&self) -> Option<&str>;
    fn has_body(&self) -> bool;
    fn parts(&self) -> io::Result<(Vec<u8>, Option<&FastPayCertificateV1>)>;
    fn join(metadata: &[u8], certificate: Option<FastPayCertificateV1>) -> io::Result<Self>;
}
impl Certified for FastPayVersionFenceV1 {
    fn index_terms(&self) -> Vec<Vec<u8>> {
        self.inputs.iter().map(super::fence_key).collect()
    }
    fn has_body(&self) -> bool {
        self.certificate.is_some()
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
    fn has_body(&self) -> bool {
        true
    }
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

    fn keys(&self, tag: u8) -> io::Result<Vec<Vec<u8>>> {
        let mut keys = vec![key(tag, self.owner_id().as_bytes())];
        if self.has_body() {
            let id = self
                .body_id()
                .ok_or_else(|| bad("missing certificate digest"))?;
            keys.push(key(tag + 24, id.as_bytes()));
        }
        Ok(keys)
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
        meta.extend(metadata);
        identity::insert(rows, key(tag, self.owner_id().as_bytes()), meta)?;
        if let (Some(c), Some(id)) = (certificate, reference) {
            identity::insert(rows, key(tag + 24, id.as_bytes()), encode(c)?)?;
        }
        Ok(())
    }
}

pub(super) fn restore<
    T: Certified + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
>(
    dest: &mut LedgerVec<T>,
    suffix: &[u8],
    value: &[u8],
    cert: u8,
    rows: &Rows,
) -> io::Result<()> {
    let (marker, tail) = value
        .split_first()
        .ok_or_else(|| bad("missing certificate metadata"))?;
    let (reference, metadata) = match marker {
        0 => (None, tail),
        1 => {
            let (size, tail) = tail
                .split_first_chunk::<4>()
                .ok_or_else(|| bad("short digest size"))?;
            let (id, rest) = tail
                .split_at_checked(u32::from_be_bytes(*size) as usize)
                .ok_or_else(|| bad("short digest"))?;
            (Some(id), rest)
        }
        _ => return Err(bad("invalid certificate reference marker")),
    };
    let body = reference
        .map(|id| {
            read(
                rows.get(&key(cert, id))
                    .ok_or_else(|| bad("missing certificate body"))?,
            )
        })
        .transpose()?;
    let v = T::join(metadata, body)?;
    if v.owner_id().as_bytes() != suffix
        || reference.is_some_and(|id| Some(id) != v.body_id().map(str::as_bytes))
    {
        return Err(bad("wrong certificate owner or reference"));
    }
    dest.push(v);
    Ok(())
}
