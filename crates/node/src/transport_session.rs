//! A profile vote connection authenticates its ephemeral ML-KEM exchange
//! with the registered SLH link keys. Prepare and Precommit share that session.
use super::*;
use aws_lc_rs::{aead, digest, hkdf, kem};
use base64::engine::general_purpose::STANDARD;

pub(super) const HELLO: &str = "postfiat-validator-session-mlkem1024-v1";
const REPLY: &str = "postfiat-validator-session-accept-v1";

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
    let auth = sign_transport_envelope_auth(dir, topology, from, &frame)?;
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
    fn new(prk: &hkdf::Prk, label: &[u8]) -> Result<Self, String> {
        let info = [HELLO.as_bytes(), label];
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
    link: String,
    outgoing: Direction,
    incoming: Direction,
}

impl Session {
    fn new(
        secret: &[u8],
        transcript: &str,
        peer: String,
        link: String,
        client: bool,
    ) -> Result<Self, String> {
        let salt = digest::digest(&digest::SHA384, transcript.as_bytes());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA384, salt.as_ref()).extract(secret);
        let client_key = Direction::new(&prk, b"initiator")?;
        let server_key = Direction::new(&prk, b"responder")?;
        let (outgoing, incoming) = if client {
            (client_key, server_key)
        } else {
            (server_key, client_key)
        };
        Ok(Self {
            peer,
            link,
            outgoing,
            incoming,
        })
    }

    pub(super) fn check_peer(&self, dir: &Path, topology: &NetworkTopology) -> Result<(), String> {
        if super::transport_protocol::current_session_link(dir, topology, &self.peer)? != self.link
        {
            return Err("peer link changed since session establishment".into());
        }
        Ok(())
    }

    pub(super) fn seal(&mut self, plaintext: &[u8], limit: u64) -> Result<String, String> {
        if plaintext.len() as u64 > limit {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.outgoing.next()?;
        let mut record = plaintext.to_vec();
        self.outgoing
            .key
            .seal_in_place_append_tag(nonce, aead::Aad::from(HELLO.as_bytes()), &mut record)
            .map_err(|_| "validator session seal failed")?;
        Ok(STANDARD.encode(record))
    }
    pub(super) fn open(&mut self, line: &str, limit: u64) -> Result<String, String> {
        let mut record = STANDARD
            .decode(line.trim_end())
            .map_err(|_| "invalid validator session record")?;
        if record.len() as u64 > limit.saturating_add(16) {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.incoming.next()?;
        let plaintext = self
            .incoming
            .key
            .open_in_place(nonce, aead::Aad::from(HELLO.as_bytes()), &mut record)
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
) -> Result<(Handshake, Session), String> {
    if line.len() > 96 * 1024 {
        return Err("validator session hello exceeds limit".into());
    }
    let hello: Handshake = serde_json::from_str(line).map_err(|e| e.to_string())?;
    if hello.schema != HELLO || hello.from == local {
        return Err("invalid validator session hello".into());
    }
    let frame = handshake_frame(topology, &hello.from, local, HELLO, "", &hello.material)?;
    let link = super::transport_protocol::current_session_link(dir, topology, &hello.from)?;
    validate_transport_envelope_auth(Some(&hello.auth), dir, topology, &frame)?;
    let material = STANDARD
        .decode(&hello.material)
        .map_err(|e| e.to_string())?;
    let key =
        kem::EncapsulationKey::new(&kem::ML_KEM_1024, &material).map_err(|e| e.to_string())?;
    let (ciphertext, secret) = key.encapsulate().map_err(|e| e.to_string())?;
    let (reply, transcript) = signed(
        dir,
        topology,
        local,
        &hello.from,
        REPLY,
        &frame.message_id,
        ciphertext.as_ref(),
    )?;
    Ok((
        reply,
        Session::new(secret.as_ref(), &transcript, hello.from, link, false)?,
    ))
}

pub(super) fn initiate(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    exchange: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Session, String> {
    let link = super::transport_protocol::current_session_link(dir, topology, peer)?;
    let private = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).map_err(|e| e.to_string())?;
    let public = private
        .encapsulation_key()
        .and_then(|k| k.key_bytes())
        .map_err(|e| e.to_string())?;
    let (hello, parent) = signed(dir, topology, local, peer, HELLO, "", public.as_ref())?;
    let answer = exchange(&serde_json::to_string(&hello).map_err(|e| e.to_string())?)?;
    let reply: Handshake = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    if reply.from != peer || reply.schema != REPLY {
        return Err("unexpected validator session responder".into());
    }
    let frame = handshake_frame(topology, peer, local, REPLY, &parent, &reply.material)?;
    validate_transport_envelope_auth(Some(&reply.auth), dir, topology, &frame)?;
    let ciphertext = STANDARD
        .decode(&reply.material)
        .map_err(|e| e.to_string())?;
    let secret = private
        .decapsulate(ciphertext.as_slice().into())
        .map_err(|e| e.to_string())?;
    Session::new(secret.as_ref(), &frame.message_id, peer.into(), link, true)
}

/// The existing handlers produce newline-delimited JSON. Seal each complete
/// answer, including typed rejections, under the connection's response key.
pub(super) struct Answer<'a, W> {
    pub(super) writer: W,
    pub(super) channel: Option<&'a mut Session>,
    pub(super) pending: Vec<u8>,
    pub(super) limit: u64,
}
impl<W: std::io::Write> std::io::Write for Answer<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let Some(channel) = self.channel.as_mut() else {
            return self.writer.write(bytes);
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
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directional_records_bind_sequence_and_transcript() {
        let make =
            |client, t| Session::new(&[3; 32], t, "peer".into(), "public".into(), client).unwrap();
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
