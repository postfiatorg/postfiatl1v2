//! The two embedded FastPay certificate fields are independent rows. Metadata
//! tuples follow the order below. Destructuring and construction are exhaustive.
use super::*;
use crate::{FastPayCertificateV1, FastPayRecoveryRevealV1, FastPayVersionFenceV1};

pub(super) trait Certified: Sized {
    fn parts(&self) -> io::Result<(Vec<u8>, Option<&FastPayCertificateV1>)>;
    fn join(metadata: &[u8], certificate: Option<FastPayCertificateV1>) -> io::Result<Self>;
}
impl Certified for FastPayVersionFenceV1 {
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

pub(super) fn all<T: Certified>(rows: &[T], tag: u8, cert: u8, out: &mut Rows) -> io::Result<()> {
    for (i, v) in rows.iter().enumerate() {
        let (metadata, certificate) = v.parts()?;
        out.insert(key(tag, &pos(i)), metadata);
        if let Some(c) = certificate {
            out.insert(key(cert, &pos(i)), encode(c)?);
        }
    }
    Ok(())
}
pub(super) fn restore<T: Certified>(
    dest: &mut LedgerVec<T>,
    suffix: &[u8],
    metadata: &[u8],
    cert: u8,
    rows: &Rows,
) -> io::Result<()> {
    if suffix != pos(dest.len()) {
        return Err(bad("invalid certified ledger slot"));
    }
    dest.push(T::join(
        metadata,
        rows.get(&key(cert, suffix)).map(|v| read(v)).transpose()?,
    )?);
    Ok(())
}
pub(super) fn changes<T: Certified>(
    rows: &LedgerVec<T>,
    tag: u8,
    cert: u8,
    mirror: &Mirror,
    out: &mut Changes,
) -> io::Result<()> {
    if let Some(touched) = rows.touched(&mirror.epoch, tag) {
        for &i in touched {
            let parts = rows.get(i).map(Certified::parts).transpose()?;
            let (meta, certificate) = match parts {
                Some((v, c)) => (Some(v), c),
                None => (None, None),
            };
            mirror.compare(key(tag, &pos(i)), meta, out);
            mirror.compare(
                key(cert, &pos(i)),
                certificate.map(encode).transpose()?,
                out,
            );
        }
    } else {
        let mut current = Rows::new();
        all(rows, tag, cert, &mut current)?;
        mirror.compare_namespace(tag, &current, out);
        mirror.compare_namespace(cert, &current, out);
        for (k, v) in current {
            mirror.compare(k, Some(v), out);
        }
    }
    Ok(())
}
