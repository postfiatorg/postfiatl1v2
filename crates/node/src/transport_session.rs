//! A profile vote connection authenticates its ephemeral ML-KEM exchange:
//! v1 with the registered SLH link keys, v2 with the key that signs the
//! validator's votes. Prepare and Precommit share that session.
use super::*;
use aws_lc_rs::{aead, digest, hkdf, kem};
use base64::engine::general_purpose::STANDARD;
use postfiat_crypto_provider::mlkem::MlKem;
use zeroize::Zeroizing;

pub(super) const HELLO: &str = "postfiat-validator-session-mlkem1024-v1";
const REPLY: &str = "postfiat-validator-session-accept-v1";
pub(super) const HELLO_V2: &str = "postfiat-validator-session-mldsa-v2";
const REPLY_V2: &str = "postfiat-validator-session-accept-v2";
/// `v1` (default): send v1, accept both; `v2`: send v2, accept both;
/// `v2-only`: send v2, refuse v1.
pub(super) const HELLO_ENV: &str = "POSTFIAT_VALIDATOR_SESSION_HELLO";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Version {
    V1,
    V2,
}

impl Version {
    fn of(schema: &str) -> Option<Self> {
        match schema {
            HELLO => Some(Self::V1),
            HELLO_V2 => Some(Self::V2),
            _ => None,
        }
    }
    pub(super) fn hello(self) -> &'static str {
        match self {
            Self::V1 => HELLO,
            Self::V2 => HELLO_V2,
        }
    }
    fn reply(self) -> &'static str {
        match self {
            Self::V1 => REPLY,
            Self::V2 => REPLY_V2,
        }
    }
    /// What a session pins: v1 the link key, v2 the vote scheme and key.
    fn identity(
        self,
        dir: &Path,
        topology: &NetworkTopology,
        peer: &str,
    ) -> Result<String, String> {
        match self {
            Self::V1 => super::transport_protocol::current_session_link(dir, topology, peer),
            Self::V2 => super::transport_protocol::profile_session_key(dir, topology, peer)
                .map(pinned_vote_key),
        }
    }
    fn sign(
        self,
        dir: &Path,
        topology: &NetworkTopology,
        from: &str,
        frame: &FramedMessage,
    ) -> Result<TransportEnvelopeAuth, String> {
        match self {
            Self::V1 => sign_transport_envelope_auth(dir, topology, from, frame),
            Self::V2 => super::transport_protocol::sign_session_auth(dir, topology, from, frame),
        }
    }
    /// Checks a hello or reply and returns the identity it checked, which the
    /// session pins: one lookup per handshake.
    pub(super) fn verify(
        self,
        auth: &TransportEnvelopeAuth,
        dir: &Path,
        topology: &NetworkTopology,
        frame: &FramedMessage,
    ) -> Result<String, String> {
        match self {
            Self::V1 => {
                super::transport_protocol::validate_session_link_auth(auth, dir, topology, frame)
            }
            Self::V2 => {
                super::transport_protocol::validate_session_auth(auth, dir, topology, frame)
                    .map(pinned_vote_key)
            }
        }
    }
}

fn pinned_vote_key((scheme, key): (postfiat_crypto_provider::SignatureScheme, String)) -> String {
    format!("{}:{key}", scheme.algorithm_id())
}

pub(super) fn is_hello(schema: &str) -> bool {
    Version::of(schema).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HelloMode {
    V1,
    V2,
    V2Only,
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_HELLO_MODE: std::cell::Cell<Option<HelloMode>> =
        const { std::cell::Cell::new(None) };
}

impl HelloMode {
    pub(super) fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None | Some("v1") => Ok(Self::V1),
            Some("v2") => Ok(Self::V2),
            Some("v2-only") => Ok(Self::V2Only),
            Some(other) => Err(format!(
                "{HELLO_ENV} must be `v1`, `v2` or `v2-only`, not `{}`",
                other.escape_debug()
            )),
        }
    }
    /// The node setting; an unset variable is `v1`, any other value is an error.
    pub(super) fn from_env() -> Result<Self, String> {
        #[cfg(test)]
        if let Some(mode) = TEST_HELLO_MODE.with(|m| m.get()) {
            return Ok(mode);
        }
        match std::env::var(HELLO_ENV) {
            Ok(value) => Self::parse(Some(&value)),
            Err(std::env::VarError::NotPresent) => Self::parse(None),
            Err(std::env::VarError::NotUnicode(_)) => Err(format!("{HELLO_ENV} is not UTF-8")),
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
            Self::V2Only => "v2-only",
        }
    }
    pub(super) fn sends(self) -> Version {
        match self {
            Self::V1 => Version::V1,
            Self::V2 | Self::V2Only => Version::V2,
        }
    }
    pub(super) fn accepts(self, version: Version) -> bool {
        self != Self::V2Only || version == Version::V2
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Handshake {
    schema: String,
    from: String,
    material: String,
    auth: TransportEnvelopeAuth,
}

fn handshake_frame(
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    topic: &str,
    parent: &str,
    material: &str,
) -> Result<FramedMessage, String> {
    let payload = serde_json::to_vec(&(topic, &topology.topology_id, parent, material))
        .map_err(|e| e.to_string())?;
    frame_message(
        &network_domain_from_topology(topology),
        from,
        Some(to.to_owned()),
        topic,
        &payload,
    )
    .map_err(|e| e.to_string())
}

fn signed(
    version: Version,
    dir: &Path,
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    topic: &str,
    parent: &str,
    bytes: &[u8],
) -> Result<(Handshake, String), String> {
    let material = STANDARD.encode(bytes);
    let frame = handshake_frame(topology, from, to, topic, parent, &material)?;
    let auth = version.sign(dir, topology, from, &frame)?;
    Ok((
        Handshake {
            schema: topic.into(),
            from: from.into(),
            material,
            auth,
        },
        frame.message_id,
    ))
}

struct Direction {
    key: aead::LessSafeKey,
    seq: u64,
}

impl Direction {
    fn new(prk: &hkdf::Prk, hello: &str, label: &[u8]) -> Result<Self, String> {
        let info = [hello.as_bytes(), label];
        let okm = prk
            .expand(&info, &aead::AES_256_GCM)
            .map_err(|e| e.to_string())?;
        let key = aead::UnboundKey::from(okm);
        Ok(Self {
            key: aead::LessSafeKey::new(key),
            seq: 0,
        })
    }
    fn next(&mut self) -> Result<aead::Nonce, String> {
        let seq = self.seq;
        self.seq = seq.checked_add(1).ok_or("validator session exhausted")?;
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&seq.to_be_bytes());
        Ok(aead::Nonce::assume_unique_for_key(nonce))
    }
}

pub(super) struct Session {
    pub(super) peer: String,
    version: Version,
    link: String,
    outgoing: Direction,
    incoming: Direction,
}

impl Session {
    fn new(
        version: Version,
        secret: &[u8],
        transcript: &str,
        peer: String,
        link: String,
        client: bool,
    ) -> Result<Self, String> {
        let salt = digest::digest(&digest::SHA384, transcript.as_bytes());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA384, salt.as_ref()).extract(secret);
        let client_key = Direction::new(&prk, version.hello(), b"initiator")?;
        let server_key = Direction::new(&prk, version.hello(), b"responder")?;
        let (outgoing, incoming) = if client {
            (client_key, server_key)
        } else {
            (server_key, client_key)
        };
        Ok(Self {
            peer,
            version,
            link,
            outgoing,
            incoming,
        })
    }

    /// Whether the session was set up with a v2 hello, signed with the
    /// validators' vote keys. Only such a session carries a payment copy.
    pub(super) fn is_v2(&self) -> bool {
        self.version == Version::V2
    }

    #[cfg(test)]
    pub(super) fn pinned(&self) -> &str {
        &self.link
    }

    pub(super) fn check_peer(&self, dir: &Path, topology: &NetworkTopology) -> Result<(), String> {
        if self.version.identity(dir, topology, &self.peer)? != self.link {
            return Err("peer link changed since session establishment".into());
        }
        Ok(())
    }

    pub(super) fn seal(&mut self, plaintext: &[u8], limit: u64) -> Result<String, String> {
        if plaintext.len() as u64 > limit {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.outgoing.next()?;
        let mut record = Zeroizing::new(plaintext.to_vec());
        self.outgoing
            .key
            .seal_in_place_append_tag(
                nonce,
                aead::Aad::from(self.version.hello().as_bytes()),
                &mut *record,
            )
            .map_err(|_| "validator session seal failed")?;
        Ok(STANDARD.encode(&*record))
    }
    pub(super) fn open(&mut self, line: &str, limit: u64) -> Result<String, String> {
        let mut record = Zeroizing::new(
            STANDARD
                .decode(line.trim_end())
                .map_err(|_| "invalid validator session record")?,
        );
        if record.len() as u64 > limit.saturating_add(16) {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.incoming.next()?;
        let plaintext = self
            .incoming
            .key
            .open_in_place(
                nonce,
                aead::Aad::from(self.version.hello().as_bytes()),
                &mut *record,
            )
            .map_err(|_| "validator session authentication failed")?;
        String::from_utf8(plaintext.to_vec())
            .map_err(|_| "invalid validator session plaintext".into())
    }
}

pub(super) fn wire_limit(limit: u64) -> u64 {
    limit.saturating_add(16).div_ceil(3).saturating_mul(4) + 2
}

pub(super) fn accept(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    line: &str,
    mode: HelloMode,
) -> Result<(Handshake, Session), String> {
    if line.len() > 96 * 1024 {
        return Err("validator session hello exceeds limit".into());
    }
    let hello: Handshake = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let version = Version::of(&hello.schema)
        .filter(|v| mode.accepts(*v) && hello.from != local)
        .ok_or("invalid validator session hello")?;
    let frame = handshake_frame(
        topology,
        &hello.from,
        local,
        version.hello(),
        "",
        &hello.material,
    )?;
    let link = version.verify(&hello.auth, dir, topology, &frame)?;
    let material = STANDARD
        .decode(&hello.material)
        .map_err(|e| e.to_string())?;
    MlKem::Kem1024.check_public(&material)?;
    let key =
        kem::EncapsulationKey::new(&kem::ML_KEM_1024, &material).map_err(|e| e.to_string())?;
    let (ciphertext, secret) = key.encapsulate().map_err(|e| e.to_string())?;
    let (reply, transcript) = signed(
        version,
        dir,
        topology,
        local,
        &hello.from,
        version.reply(),
        &frame.message_id,
        ciphertext.as_ref(),
    )?;
    Ok((
        reply,
        Session::new(
            version,
            secret.as_ref(),
            &transcript,
            hello.from,
            link,
            false,
        )?,
    ))
}

pub(super) fn initiate(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    mode: HelloMode,
    exchange: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Session, String> {
    let version = mode.sends();
    // A non-member peer is refused at reply verification, after the hello is sent.
    let private = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).map_err(|e| e.to_string())?;
    // AWS-LC generates the ephemeral key with its system-seeded CTR_DRBG.
    // The provider owns and clears the private key and SharedSecret on drop.
    MlKem::Kem1024.check_private(private.key_bytes().map_err(|e| e.to_string())?.as_ref())?;
    let public = private
        .encapsulation_key()
        .and_then(|k| k.key_bytes())
        .map_err(|e| e.to_string())?;
    let (hello, parent) = signed(
        version,
        dir,
        topology,
        local,
        peer,
        version.hello(),
        "",
        public.as_ref(),
    )?;
    let answer = exchange(&serde_json::to_string(&hello).map_err(|e| e.to_string())?)?;
    let reply: Handshake = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    if reply.from != peer || reply.schema != version.reply() {
        return Err("unexpected validator session responder".into());
    }
    let frame = handshake_frame(
        topology,
        peer,
        local,
        version.reply(),
        &parent,
        &reply.material,
    )?;
    let link = version.verify(&reply.auth, dir, topology, &frame)?;
    let ciphertext = STANDARD
        .decode(&reply.material)
        .map_err(|e| e.to_string())?;
    MlKem::Kem1024.check_ciphertext(&ciphertext)?;
    let secret = private
        .decapsulate(ciphertext.as_slice().into())
        .map_err(|e| e.to_string())?;
    Session::new(
        version,
        secret.as_ref(),
        &frame.message_id,
        peer.into(),
        link,
        true,
    )
}

/// The existing handlers produce newline-delimited JSON. Seal each complete
/// answer, including typed rejections, under the connection's response key.
pub(super) struct Answer<'a, W> {
    pub(super) writer: W,
    pub(super) channel: Option<&'a mut Session>,
    pub(super) pending: Vec<u8>,
    pub(super) limit: u64,
    /// The writer's failure flag: an answer cut short here is a failed reply,
    /// and the session must not read the next request.
    pub(super) failed: Option<&'a std::cell::Cell<bool>>,
}
impl<W: std::io::Write> Answer<'_, W> {
    fn seal_parts(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let Some(channel) = self.channel.as_mut() else {
            return Ok(());
        };
        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            let message = part.strip_suffix(b"\n").unwrap_or(part);
            if self.pending.len().saturating_add(message.len()) as u64 > self.limit {
                return Err(std::io::Error::other(
                    "validator session answer exceeds limit",
                ));
            }
            self.pending.extend_from_slice(message);
            if part.ends_with(b"\n") {
                let encoded = channel
                    .seal(&self.pending, self.limit)
                    .map_err(std::io::Error::other)?;
                self.pending.clear();
                writeln!(self.writer, "{encoded}")?;
            }
        }
        Ok(())
    }
}
impl<W: std::io::Write> std::io::Write for Answer<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.channel.is_none() {
            return self.writer.write(bytes);
        }
        if let Err(error) = self.seal_parts(bytes) {
            // Bytes of a broken answer must never prefix a later frame.
            self.pending.clear();
            if let Some(flag) = self.failed {
                flag.set(true);
            }
            return Err(error);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

/// A hello from `from` whose authentication `sign` makes over the hello frame.
#[cfg(test)]
pub(super) fn hello_signed_by(
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    version: Version,
    sign: impl FnOnce(&FramedMessage) -> TransportEnvelopeAuth,
) -> String {
    let private = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).unwrap();
    let public = private.encapsulation_key().unwrap().key_bytes().unwrap();
    let material = STANDARD.encode(public.as_ref());
    let frame = handshake_frame(topology, from, to, version.hello(), "", &material).unwrap();
    serde_json::to_string(&Handshake {
        schema: version.hello().into(),
        from: from.into(),
        material,
        auth: sign(&frame),
    })
    .unwrap()
}

/// A correctly signed reply of `version` to `hello_line`, whatever its version.
#[cfg(test)]
pub(super) fn reply_as(
    version: Version,
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    hello_line: &str,
) -> String {
    let hello: Handshake = serde_json::from_str(hello_line).unwrap();
    let frame = handshake_frame(
        topology,
        &hello.from,
        local,
        &hello.schema,
        "",
        &hello.material,
    )
    .unwrap();
    let material = STANDARD.decode(&hello.material).unwrap();
    let key = kem::EncapsulationKey::new(&kem::ML_KEM_1024, &material).unwrap();
    let (ciphertext, _) = key.encapsulate().unwrap();
    let (reply, _) = signed(
        version,
        dir,
        topology,
        local,
        &hello.from,
        version.reply(),
        &frame.message_id,
        ciphertext.as_ref(),
    )
    .unwrap();
    serde_json::to_string(&reply).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wc1_fips203_provider_roundtrip() {
        let private = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).unwrap();
        MlKem::Kem1024
            .check_private(private.key_bytes().unwrap().as_ref())
            .unwrap();
        let public = private.encapsulation_key().unwrap();
        MlKem::Kem1024
            .check_public(public.key_bytes().unwrap().as_ref())
            .unwrap();
        let (ct, secret) = public.encapsulate().unwrap();
        MlKem::Kem1024.check_ciphertext(ct.as_ref()).unwrap();
        let opened = private.decapsulate(ct).unwrap();
        assert_eq!(secret.as_ref(), opened.as_ref());
    }

    #[test]
    fn directional_records_bind_sequence_and_transcript() {
        let make = |client, t| {
            Session::new(
                Version::V1,
                &[3; 32],
                t,
                "peer".into(),
                "public".into(),
                client,
            )
            .unwrap()
        };
        let mut a = make(true, "transcript");
        let first = a.seal(b"Prepare", 100).unwrap();
        let second = a.seal(b"Precommit", 100).unwrap();
        let mut b = make(false, "transcript");
        assert_eq!(b.open(&first, 100).unwrap(), "Prepare");
        assert_eq!(b.open(&second, 100).unwrap(), "Precommit");
        assert!(b.open(&first, 100).is_err());
        assert!(make(true, "transcript").open(&first, 100).is_err());
        assert!(make(false, "different").open(&first, 100).is_err());
        assert!(make(false, "transcript").open(&second, 100).is_err());
    }
}
