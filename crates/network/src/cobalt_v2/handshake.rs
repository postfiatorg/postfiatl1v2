use super::*;
use crate::validator_session::{
    decapsulate_ml_kem_1024, encapsulate_ml_kem_1024, generate_ml_kem_1024,
};
use aws_lc_rs::{
    kem,
    rand::{SecureRandom, SystemRandom},
};
use postfiat_crypto_provider::{
    sha3_256_bytes, sha3_384_bytes, signature, SignatureScheme::MlDsa87, ML_DSA_87_SIGNATURE_BYTES,
};

const CONTEXT: &[u8] = b"postfiat.cobalt.v2";
const TAG: &[u8] = b"postfiat.cobalt.handshake.v2\0";
const KEY: usize = ML_DSA_87_PUBLIC_KEY_BYTES;
const MATERIAL: usize = KEY + 32;
const SIGNATURE: usize = MATERIAL + 1568;
pub(super) const HANDSHAKE_BYTES: usize = SIGNATURE + ML_DSA_87_SIGNATURE_BYTES;

fn transcript(
    chain: &[u8],
    id: &ValidatorId,
    random: &[u8],
    parent: Option<&[u8; 48]>,
    material: &[u8],
) -> Vec<u8> {
    let role = u8::from(parent.is_some());
    [
        TAG,
        chain,
        &[role],
        id,
        random,
        parent.map_or(&[][..], |d| d.as_slice()),
        material,
    ]
    .concat()
}

pub(super) struct Identity<'a> {
    pub chain: Vec<u8>,
    pub id: ValidatorId,
    pub signer: &'a SignatureKeyPair,
}

impl<'a> Identity<'a> {
    pub fn new(chain: Vec<u8>, signer: &'a SignatureKeyPair) -> io::Result<Self> {
        postfiat_consensus_cobalt::v2::wire::Chain::decode(&chain)
            .map_err(|_| ErrorKind::InvalidInput)?;
        if signer.scheme != MlDsa87 || signer.private_key.len() != MlDsa87.private_key_len() {
            return Err(ErrorKind::InvalidInput.into());
        }
        signature::validate_public_key(MlDsa87, &signer.public_key).map_err(invalid)?;
        Ok(Self {
            chain,
            id: sha3_256_bytes(&signer.public_key),
            signer,
        })
    }

    fn signed(
        &self,
        parent: Option<&[u8; 48]>,
        material: &[u8],
    ) -> io::Result<(Vec<u8>, [u8; 48])> {
        let mut random = [0; 32];
        SystemRandom::new().fill(&mut random).map_err(invalid)?;
        let bytes = transcript(&self.chain, &self.id, &random, parent, material);
        let sig =
            signature::sign(MlDsa87, &self.signer.private_key, CONTEXT, &bytes).map_err(invalid)?;
        let record = [self.signer.public_key.as_slice(), &random, material, &sig].concat();
        Ok((record, sha3_384_bytes(&bytes)))
    }
}

pub(super) struct Authenticated {
    pub id: ValidatorId,
    pub key: Arc<PublicKey>,
    pub session: Session,
    pub first: Option<Vec<u8>>,
}

pub(super) struct Handshake {
    pub stream: TcpStream,
    pub start: Instant,
    pub client: bool,
    pub(super) expected: Option<ValidatorId>,
    ephemeral: Option<(kem::DecapsulationKey, [u8; 48])>,
    incoming: Vec<u8>,
    read: usize,
    pub(super) remote_id: Option<ValidatorId>,
    outgoing: Vec<u8>,
    written: usize,
    waiting: Option<Authenticated>,
    confirm_started: Option<Instant>,
    last_activity: Instant,
    first: FrameReader,
}

impl Handshake {
    pub fn new(
        stream: TcpStream,
        start: Instant,
        client: bool,
        expected: Option<ValidatorId>,
        local: &Identity<'_>,
    ) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        let mut outgoing = Vec::new();
        let mut ephemeral = None;
        if client {
            let (dk, ek) = generate_ml_kem_1024().map_err(invalid)?;
            let (hello, parent) = local.signed(None, ek.as_ref())?;
            outgoing = hello;
            ephemeral = Some((dk, parent));
        }
        Ok(Self {
            stream,
            start,
            client,
            expected,
            ephemeral,
            incoming: vec![0; HANDSHAKE_BYTES],
            read: 0,
            remote_id: None,
            outgoing,
            written: 0,
            waiting: None,
            confirm_started: None,
            last_activity: start,
            first: FrameReader::default(),
        })
    }

    pub fn progress_stage(&self) -> u8 {
        if self.waiting.is_some() {
            2
        } else {
            u8::from(self.remote_id.is_some())
        }
    }

    pub fn expired(&self, now: Instant, timeout: Duration) -> bool {
        let Some(started) = self.confirm_started else {
            return now.duration_since(self.start) >= timeout;
        };
        now.duration_since(self.last_activity) >= timeout
            || now.duration_since(started)
                >= frame_total_timeout(timeout, self.first.declared_len().unwrap_or(0))
    }

    fn authenticate(&mut self, local: &Identity<'_>) -> io::Result<Authenticated> {
        let id = self.remote_id.ok_or(ErrorKind::InvalidData)?;
        let key = &self.incoming[..KEY];
        let random = &self.incoming[KEY..MATERIAL];
        let material = &self.incoming[MATERIAL..SIGNATURE];
        let bytes = transcript(
            &local.chain,
            &id,
            random,
            self.ephemeral.as_ref().map(|(_, d)| d),
            material,
        );
        signature::verify(MlDsa87, key, CONTEXT, &bytes, &self.incoming[SIGNATURE..])
            .map_err(invalid)?;
        let digest = sha3_384_bytes(&bytes);
        let session = if let Some((dk, _)) = self.ephemeral.take() {
            let secret = decapsulate_ml_kem_1024(&dk, material).map_err(invalid)?;
            Session::new(secret.as_ref(), &digest, true)?
        } else {
            let (ct, secret) = encapsulate_ml_kem_1024(material).map_err(invalid)?;
            let (reply, reply_digest) = local.signed(Some(&digest), ct.as_ref())?;
            self.outgoing = reply;
            Session::new(secret.as_ref(), &reply_digest, false)?
        };
        Ok(Authenticated {
            id,
            key: Arc::new(key.try_into().map_err(invalid)?),
            session,
            first: None,
        })
    }

    pub fn advance(
        &mut self,
        local: &Identity<'_>,
        buf: &mut [u8; QUANTUM],
        now: Instant,
    ) -> io::Result<Option<Authenticated>> {
        if self.written < self.outgoing.len() {
            self.written += write_some(&mut self.stream, &self.outgoing[self.written..])?;
            if self.written < self.outgoing.len() {
                return Ok(None);
            }
        }
        if let Some(peer) = &mut self.waiting {
            // The dialer can send its protected request only after our reply.
            if self.confirm_started.is_none() {
                self.confirm_started = Some(now);
                self.last_activity = now;
            }
            let before = self.first.len();
            if let Some(frame) = self.first.read_with_limit(
                &mut self.stream,
                &mut peer.session,
                buf,
                COBALT_V2_MAX_CONFIRM_FRAME_BYTES,
            )? {
                requests::validate_confirmation(&frame, &local.chain, peer.id, &peer.key)?;
                peer.first = Some(frame);
                return Ok(self.waiting.take());
            }
            if self.first.len() != before {
                self.last_activity = now;
            }
            return Ok(None);
        }
        // Reject self and an unexpected identity as soon as its key arrives.
        let target = if self.remote_id.is_none() {
            KEY
        } else {
            HANDSHAKE_BYTES
        };
        self.read += read_some(&mut self.stream, &mut self.incoming[self.read..target])?;
        if self.read < target {
            return Ok(None);
        }
        if target == KEY {
            let key = &self.incoming[..KEY];
            signature::validate_public_key(MlDsa87, key).map_err(invalid)?;
            let id = sha3_256_bytes(key);
            if id == local.id || self.expected.is_some_and(|expected| expected != id) {
                return Err(ErrorKind::PermissionDenied.into());
            }
            self.remote_id = Some(id);
            return Ok(None);
        }
        let peer = self.authenticate(local)?;
        if self.client {
            return Ok(Some(peer));
        }
        self.waiting = Some(peer);
        Ok(None)
    }
}
