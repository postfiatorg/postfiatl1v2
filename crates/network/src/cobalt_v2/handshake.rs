use super::*;
use postfiat_crypto_provider::{
    sha3_256_bytes, signature, SignatureScheme::MlDsa87, ML_DSA_87_SIGNATURE_BYTES,
};

const CONTEXT: &[u8] = b"postfiat.cobalt.v2";
const TAG: &[u8] = b"postfiat.cobalt.handshake.v2\0";
const ROLE_CLIENT: u8 = 1;
const ROLE_SERVER: u8 = 2;
const INIT: usize = ML_DSA_87_PUBLIC_KEY_BYTES + 32;

fn transcript(
    chain: &[u8],
    role: u8,
    signer_id: &ValidatorId,
    peer_id: &ValidatorId,
    signer_nonce: &[u8],
    peer_nonce: &[u8],
) -> Vec<u8> {
    [
        TAG,
        chain,
        &[role],
        signer_id,
        peer_id,
        signer_nonce,
        peer_nonce,
    ]
    .concat()
}

pub(super) struct Identity<'a> {
    pub chain: Vec<u8>,
    pub id: ValidatorId,
    signer: &'a SignatureKeyPair,
}

fn invalid(_: impl std::fmt::Debug) -> io::Error {
    ErrorKind::InvalidData.into()
}

impl<'a> Identity<'a> {
    pub fn new(chain: Vec<u8>, signer: &'a SignatureKeyPair) -> io::Result<Self> {
        // Canonical Chain is the length-prefixed ASCII name, genesis
        // digest (48 bytes) and big-endian protocol version (4 bytes).
        let n = usize::from(*chain.first().ok_or(ErrorKind::InvalidInput)?);
        if n > 64
            || chain.len() != n + 53
            || !chain[1..1 + n].is_ascii()
            || signer.scheme != MlDsa87
            || signer.private_key.len() != MlDsa87.private_key_len()
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        signature::validate_public_key(MlDsa87, &signer.public_key).map_err(invalid)?;
        Ok(Self {
            chain,
            id: sha3_256_bytes(&signer.public_key),
            signer,
        })
    }
}

/// Both sides send a fixed 2,624-byte init immediately. After both
/// inits, exchange fixed 4,627-byte signatures without a length prefix.
pub(super) struct Handshake {
    pub stream: TcpStream,
    pub start: Instant,
    pub client: bool,
    read: usize,
    nonce: [u8; 32],
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    written: usize,
    remote: Option<(ValidatorId, Arc<PublicKey>, Vec<u8>)>,
}

impl Handshake {
    pub fn new(
        mut stream: TcpStream,
        start: Instant,
        client: bool,
        local: &Identity<'_>,
    ) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        let mut nonce = [0; 32];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut nonce)?;
        let outgoing = [local.signer.public_key.as_slice(), &nonce].concat();
        let written = write_some(&mut stream, &outgoing)?;
        Ok(Self {
            stream,
            start,
            client,
            read: 0,
            nonce,
            incoming: vec![0; INIT],
            outgoing,
            written,
            remote: None,
        })
    }

    pub fn silent(&self) -> bool {
        self.remote.is_none() && self.read == 0
    }

    fn sign(&mut self, local: &Identity<'_>) -> io::Result<()> {
        let (key, nonce) = self.incoming.split_at(ML_DSA_87_PUBLIC_KEY_BYTES);
        signature::validate_public_key(MlDsa87, key).map_err(invalid)?;
        let id = sha3_256_bytes(key);
        if id == local.id {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let (my_role, peer_role) = if self.client {
            (ROLE_CLIENT, ROLE_SERVER)
        } else {
            (ROLE_SERVER, ROLE_CLIENT)
        };
        let mine = transcript(
            local.chain.as_slice(),
            my_role,
            &local.id,
            &id,
            &self.nonce,
            nonce,
        );
        let theirs = transcript(
            local.chain.as_slice(),
            peer_role,
            &id,
            &local.id,
            nonce,
            &self.nonce,
        );
        self.outgoing =
            signature::sign(MlDsa87, &local.signer.private_key, CONTEXT, &mine).map_err(invalid)?;
        self.remote = Some((id, Arc::new(key.try_into().map_err(invalid)?), theirs));
        self.incoming.resize(ML_DSA_87_SIGNATURE_BYTES, 0);
        self.read = 0;
        self.written = 0;
        Ok(())
    }

    pub fn advance(
        &mut self,
        local: &Identity<'_>,
    ) -> io::Result<Option<(ValidatorId, Arc<PublicKey>)>> {
        if self.written < self.outgoing.len() {
            self.written += write_some(&mut self.stream, &self.outgoing[self.written..])?;
        }
        if self.read < self.incoming.len() {
            self.read += read_some(&mut self.stream, &mut self.incoming[self.read..])?;
        }
        if self.written < self.outgoing.len() || self.read < self.incoming.len() {
            return Ok(None);
        }
        if let Some((id, key, transcript)) = self.remote.take() {
            signature::verify(
                MlDsa87,
                key.as_slice(),
                CONTEXT,
                &transcript,
                &self.incoming,
            )
            .map_err(invalid)?;
            return Ok(Some((id, key)));
        }
        self.sign(local)?;
        Ok(None)
    }
}
