//! PFNET/1 dark-service handshake. The caller supplies a locally authorized
//! roster entry, a fresh client nonce and an independently installed pair PSK.
//! No service data until both sides have demonstrated possession of the PSK.
use hmac::{Hmac, Mac};
use sha2::Sha256;
use snow::{Builder, HandshakeState, TransportState};
use std::net::SocketAddr;

pub const SUITE: &str = "Noise_IKpsk2_25519_ChaChaPoly_SHA256";
type Key = [u8; 32];

#[derive(Clone)]
pub struct Admission {
    pub chain: Key,
    pub service: Key,
    pub capability_hash: Key,
    pub epoch: u64,
    pub initiator: Key,
    pub responder: Key,
    pub nonce: Key,
}

impl Admission {
    fn context(&self) -> Vec<u8> {
        [
            b"PFNET/1\0".as_slice(),
            SUITE.as_bytes(),
            &self.chain,
            &self.service,
            &self.capability_hash,
            &self.epoch.to_be_bytes(),
            &self.initiator,
            &self.responder,
            &self.nonce,
        ]
        .concat()
    }
}

/// Rotate the secret on restart. The slot comes from the responder clock only.
pub struct CookieKey(Key);
impl CookieKey {
    pub fn new(secret: Key) -> Self {
        Self(secret)
    }

    fn mac(&self, peer: SocketAddr, slot: u64, a: &Admission) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(&self.0).expect("fixed HMAC key");
        mac.update(b"PFNET/1/cookie\0");
        match peer {
            SocketAddr::V4(v) => {
                mac.update(&[4]);
                mac.update(&v.ip().octets());
            }
            SocketAddr::V6(v) => {
                mac.update(&[6]);
                mac.update(&v.ip().octets());
            }
        }
        mac.update(&peer.port().to_be_bytes());
        mac.update(&slot.to_be_bytes());
        mac.update(&a.context());
        mac
    }

    pub fn challenge(&self, peer: SocketAddr, now_secs: u64, a: &Admission) -> Key {
        self.mac(peer, now_secs / 30, a)
            .finalize()
            .into_bytes()
            .into()
    }

    /// Process only exact-size IK messages after path validation. No state
    /// from the challenge is saved and no peer-chosen suite is parsed.
    pub fn respond(
        &self,
        peer: SocketAddr,
        now_secs: u64,
        a: &Admission,
        cookie: Key,
        keys: Keys<'_>,
        first: &[u8; 96],
    ) -> Result<(Pending, [u8; 48]), Refused> {
        self.mac(peer, now_secs / 30, a)
            .verify_slice(&cookie)
            .map_err(|_| Refused)?;
        let mut hs = handshake(a, cookie, keys, false)?;
        hs.read_message(first, &mut [])?;
        if hs.get_remote_static() != Some(&a.initiator[..]) {
            return Err(Refused);
        }
        let mut response = [0; 48];
        hs.write_message(&[], &mut response)?;
        Ok((Pending(channel(hs)?), response))
    }
}

pub struct Keys<'a> {
    pub local_private: &'a Key,
    pub pair_psk: &'a Key,
}

#[derive(Debug)]
pub struct Refused;
impl From<snow::Error> for Refused {
    fn from(_: snow::Error) -> Self {
        Self
    }
}

fn handshake(
    a: &Admission,
    cookie: Key,
    keys: Keys<'_>,
    client: bool,
) -> Result<HandshakeState, Refused> {
    if *keys.pair_psk == [0; 32] {
        return Err(Refused);
    }
    let mut prologue = a.context();
    prologue.extend(cookie);
    let builder = Builder::new(SUITE.parse()?)
        .local_private_key(keys.local_private)?
        .prologue(&prologue)?
        .psk(2, keys.pair_psk)?;
    Ok(if client {
        builder.remote_public_key(&a.responder)?.build_initiator()?
    } else {
        builder.build_responder()?
    })
}

pub struct Initiator(HandshakeState);
pub struct Pending(Channel);
pub struct Channel {
    pub binding: Key,
    pub stream: TransportState,
}
fn channel(hs: HandshakeState) -> Result<Channel, Refused> {
    let binding = hs.get_handshake_hash().try_into().map_err(|_| Refused)?;
    Ok(Channel {
        binding,
        stream: hs.into_transport_mode()?,
    })
}

impl Initiator {
    pub fn start(a: &Admission, cookie: Key, keys: Keys<'_>) -> Result<(Self, [u8; 96]), Refused> {
        let mut hs = handshake(a, cookie, keys, true)?;
        let mut first = [0; 96];
        hs.write_message(&[], &mut first)?;
        Ok((Self(hs), first))
    }

    pub fn finish(mut self, response: &[u8; 48]) -> Result<(Channel, [u8; 48]), Refused> {
        self.0.read_message(response, &mut [])?;
        let mut c = channel(self.0)?;
        let mut confirm = [0; 48];
        c.stream.write_message(&c.binding, &mut confirm)?;
        Ok((c, confirm))
    }
}

impl Pending {
    pub fn confirm(mut self, record: &[u8; 48]) -> Result<Channel, Refused> {
        let mut binding = [0; 32];
        self.0.stream.read_message(record, &mut binding)?;
        if binding != self.0.binding {
            return Err(Refused);
        }
        Ok(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cookie_roster_prologue_and_key_confirmation() {
        let generate = || {
            Builder::new(SUITE.parse().unwrap())
                .generate_keypair()
                .unwrap()
        };
        let (i, r) = (generate(), generate());
        let a = Admission {
            chain: [1; 32],
            service: [2; 32],
            capability_hash: [3; 32],
            epoch: 4,
            initiator: i.public.try_into().unwrap(),
            responder: r.public.try_into().unwrap(),
            nonce: [5; 32],
        };
        let client = || Keys {
            local_private: i.private.as_slice().try_into().unwrap(),
            pair_psk: &[7; 32],
        };
        let server = || Keys {
            local_private: r.private.as_slice().try_into().unwrap(),
            pair_psk: &[7; 32],
        };
        let peer = "127.0.0.1:1212".parse().unwrap();
        let cookies = CookieKey::new([6; 32]);
        let cookie = cookies.challenge(peer, 41, &a);
        let (wrong_psk, hello) = Initiator::start(
            &a,
            cookie,
            Keys {
                pair_psk: &[8; 32],
                ..client()
            },
        )
        .unwrap();
        let (_, reply) = cookies
            .respond(peer, 41, &a, cookie, server(), &hello)
            .unwrap();
        assert!(wrong_psk.finish(&reply).is_err());
        let (init, first) = Initiator::start(&a, cookie, client()).unwrap();
        assert!(cookies
            .respond(peer, 60, &a, cookie, server(), &first)
            .is_err());
        assert!(cookies
            .respond(
                "127.0.0.1:1213".parse().unwrap(),
                41,
                &a,
                cookie,
                server(),
                &first
            )
            .is_err());
        let mut other = a.clone();
        other.capability_hash[1] ^= 1;
        let (_, wrong) = Initiator::start(&other, cookie, client()).unwrap();
        assert!(cookies
            .respond(peer, 41, &a, cookie, server(), &wrong)
            .is_err());
        other.initiator = [9; 32];
        let c = cookies.challenge(peer, 41, &other);
        let (_, wrong) = Initiator::start(&other, c, client()).unwrap();
        assert!(cookies
            .respond(peer, 41, &other, c, server(), &wrong)
            .is_err());
        let (pending, response) = cookies
            .respond(peer, 41, &a, cookie, server(), &first)
            .unwrap();
        let (replay, _) = cookies
            .respond(peer, 41, &a, cookie, server(), &first)
            .unwrap();
        let (mut tx, proof) = init.finish(&response).unwrap();
        assert!(replay.confirm(&proof).is_err());
        let mut rx = pending.confirm(&proof).unwrap();
        assert_eq!(tx.binding, rx.binding);
        let mut buf = [0; 32];
        let n = tx.stream.write_message(b"data", &mut buf).unwrap();
        let mut out = [0; 4];
        rx.stream.read_message(&buf[..n], &mut out).unwrap();
        assert_eq!(&out, b"data");
        assert!(rx.stream.read_message(&buf[..n], &mut out).is_err());
    }
}
