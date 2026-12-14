//! PFNET/1 dark services. Use Gateway for signed local admission and bounded
//! dispatch. The low-level Noise handshake alone assumes an authorized peer.
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use snow::{Builder, HandshakeState, TransportState};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use zeroize::Zeroizing;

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
pub struct CookieKey(Zeroizing<Key>);
impl CookieKey {
    pub fn new(secret: Key) -> Self {
        Self(Zeroizing::new(secret))
    }

    fn mac(&self, peer: SocketAddr, slot: u64, a: &Admission) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(&self.0[..]).expect("fixed HMAC key");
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
impl Drop for Channel {
    fn drop(&mut self) {
        // Replace both live cipher keys before releasing Snow's state.
        self.stream.rekey_manually(Some(&[0; 32]), Some(&[0; 32]));
    }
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

/// Domain for ML-DSA-65 signatures over Roster::signing_bytes().
pub const ROSTER_CONTEXT: &[u8] = b"PFNET/1/roster";
const MAX_GRANTS: usize = 256;
const MAX_OVERLAP_SECS: u64 = 300;
const HANDSHAKE_SECS: u64 = 10;
const MAX_BODY: usize = 4096;
const STREAMS: u8 = 16;
const HEADER: usize = 1 + 32;
const TAG: usize = 16;

#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct Grant {
    pub initiator: Key,
    pub source: IpAddr,
    pub service: Key,
    pub capability_hash: Key,
    pub epoch: u64,
    pub starts: u64,
    pub expires: u64,
    pub psk_hash: Key,
}

type Route = (Key, Key, u64);
impl Grant {
    fn route(&self) -> Route {
        (self.initiator, self.service, self.epoch)
    }
}

/// Full replacement. An empty, newer signed list revokes all access.
#[derive(serde::Serialize)]
pub struct Roster {
    pub chain: Key,
    pub responder: Key,
    pub revision: u64,
    pub grants: Vec<Grant>,
}

impl Roster {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, Refused> {
        if self.grants.len() > MAX_GRANTS {
            return Err(Refused);
        }
        serde_json::to_vec(self).map_err(|_| Refused)
    }
}

/// Local quotas. The rates count challenge and responder attempts together.
#[derive(Clone, Copy)]
pub struct Limits {
    pub per_second: usize,
    pub per_service: usize,
    pub per_ip: usize,
    pub unverified: usize,
    pub pending: usize,
    pub sessions: usize,
    pub requests: usize,
    pub session_secs: u64,
    /// Exclusive limit on either Snow nonce, including confirmation.
    pub nonce_limit: u64,
    pub admissions_per_grant: usize,
}

#[derive(Default)]
struct Rates {
    total: usize,
    sources: BTreeMap<IpAddr, usize>,
    services: BTreeMap<Key, usize>,
}

impl Rates {
    fn charge(&mut self, limits: Limits, source: IpAddr, service: Key) -> Result<(), Refused> {
        if self.total >= limits.per_second
            || self.sources.get(&source).copied().unwrap_or(0) >= limits.per_ip
            || self.services.get(&service).copied().unwrap_or(0) >= limits.per_service
        {
            return Err(Refused);
        }
        self.total += 1;
        *self.sources.entry(source).or_default() += 1;
        *self.services.entry(service).or_default() += 1;
        Ok(())
    }
}

struct Provisioned {
    grant: Grant,
    psk: Zeroizing<Key>,
    used: BTreeSet<Key>,
}

pub struct Hello {
    pub peer: SocketAddr,
    pub admission: Admission,
    pub cookie: Key,
    pub first: [u8; 96],
}

struct Connection<T> {
    peer: SocketAddr,
    route: Route,
    deadline: u64,
    state: T,
}

struct Request {
    binding: Key,
    stream: u8,
    clear: Zeroizing<Vec<u8>>,
}

/// The service supplies its own identity and current credential policy.
/// Only handle() receives application bytes.
pub trait Service {
    fn id(&self) -> Key;
    fn authorize(&self, initiator: Key, credential: &Key) -> bool;
    fn handle(&mut self, initiator: Key, stream: u8, body: &[u8]) -> Result<Vec<u8>, Refused>;
}

/// One local responder. All timestamps are trusted, nondecreasing seconds.
/// The embedding listener owns framing, time acquisition and periodic tick().
pub struct Gateway {
    chain: Key,
    responder: Key,
    private: Zeroizing<Key>,
    cookies: CookieKey,
    authority: Vec<u8>,
    revision: u64,
    now: u64,
    limits: Limits,
    rates: Rates,
    roster: BTreeMap<Route, Provisioned>,
    hellos: VecDeque<Hello>,
    pending: BTreeMap<Key, Connection<(Pending, Key)>>,
    sessions: BTreeMap<Key, Connection<Channel>>,
    requests: VecDeque<Request>,
}

impl Gateway {
    pub fn new(
        chain: Key,
        private: Zeroizing<Key>,
        cookie_secret: Key,
        authority: Vec<u8>,
        revision_floor: u64,
        limits: Limits,
    ) -> Result<Self, Refused> {
        use snow::resolvers::{CryptoResolver, DefaultResolver};
        if chain == [0; 32]
            || *private == [0; 32]
            || cookie_secret == [0; 32]
            || limits.nonce_limit < 2
            || limits.session_secs == 0
            || postfiat_crypto_provider::ml_dsa_65_validate_public_key(&authority).is_err()
        {
            return Err(Refused);
        }
        let mut dh = DefaultResolver
            .resolve_dh(&snow::params::DHChoice::Curve25519)
            .ok_or(Refused)?;
        dh.set(&private[..]);
        Ok(Self {
            chain,
            responder: dh.pubkey().try_into().map_err(|_| Refused)?,
            private,
            cookies: CookieKey::new(cookie_secret),
            authority,
            revision: revision_floor,
            now: 0,
            limits,
            rates: Rates::default(),
            roster: BTreeMap::new(),
            hellos: VecDeque::new(),
            pending: BTreeMap::new(),
            sessions: BTreeMap::new(),
            requests: VecDeque::new(),
        })
    }

    /// PSKs arrive separately in grant order. Validate the whole snapshot
    /// before replacing any authorization, even during a planned rotation.
    pub fn install(
        &mut self,
        now: u64,
        roster: Roster,
        signature: &[u8],
        psks: Vec<Zeroizing<Key>>,
    ) -> Result<(), Refused> {
        self.tick(now)?;
        if roster.chain != self.chain
            || roster.responder != self.responder
            || roster.revision <= self.revision
            || psks.len() != roster.grants.len()
            || !postfiat_crypto_provider::ml_dsa_65_verify_with_context(
                &self.authority,
                &roster.signing_bytes()?,
                signature,
                ROSTER_CONTEXT,
            )
        {
            return Err(Refused);
        }
        let mut next: BTreeMap<Route, Provisioned> = BTreeMap::new();
        let mut secrets = BTreeSet::new();
        for (grant, psk) in roster.grants.into_iter().zip(psks) {
            let route = grant.route();
            if grant.epoch == 0
                || grant.starts > now
                || grant.expires <= now
                || grant.initiator == [0; 32]
                || grant.initiator == self.responder
                || grant.source.is_unspecified()
                || grant.service == [0; 32]
                || grant.capability_hash == [0; 32]
                || *psk == [0; 32]
                || grant.psk_hash != Key::from(Sha256::digest(&psk[..]))
                || !secrets.insert(grant.psk_hash)
                || next
                    .last_key_value()
                    .is_some_and(|(last, _)| *last >= route)
            {
                return Err(Refused);
            }
            if let Some(old) = self.roster.get(&route) {
                if old.grant != grant {
                    return Err(Refused);
                }
            }
            // At most two consecutive live epochs per peer/service.
            if let Some((_, prior)) = next.range((route.0, route.1, 0)..route).next_back() {
                if prior.grant.epoch + 1 != grant.epoch
                    || prior.grant.starts > grant.starts
                    || prior.grant.expires > grant.expires
                    || prior.grant.expires - grant.starts > MAX_OVERLAP_SECS
                    || next.range((route.0, route.1, 0)..route).count() > 1
                {
                    return Err(Refused);
                }
            }
            next.insert(
                route,
                Provisioned {
                    grant,
                    psk,
                    used: BTreeSet::new(),
                },
            );
        }
        for (route, entry) in &mut next {
            if let Some(old) = self.roster.get_mut(route) {
                entry.used = std::mem::take(&mut old.used);
            }
        }
        self.revision = roster.revision;
        self.roster = next;
        self.hellos.clear();
        self.pending.clear();
        self.tick(now)
    }

    pub fn tick(&mut self, now: u64) -> Result<(), Refused> {
        if now < self.now {
            return Err(Refused);
        }
        if now > self.now {
            self.rates = Rates::default();
            self.now = now;
        }
        self.roster.retain(|_, e| now < e.grant.expires);
        self.pending
            .retain(|_, c| now < c.deadline && self.roster.contains_key(&c.route));
        self.sessions
            .retain(|_, c| now < c.deadline && self.roster.contains_key(&c.route));
        self.requests
            .retain(|r| self.sessions.contains_key(&r.binding));
        Ok(())
    }

    fn resolve(&self, peer: SocketAddr, a: &Admission) -> Result<&Provisioned, Refused> {
        let entry = self
            .roster
            .get(&(a.initiator, a.service, a.epoch))
            .ok_or(Refused)?;
        if a.chain != self.chain
            || a.responder != self.responder
            || a.nonce == [0; 32]
            || entry.grant.source != peer.ip()
            || entry.grant.capability_hash != a.capability_hash
            || entry.used.contains(&a.nonce)
            || entry.used.len() >= self.limits.admissions_per_grant
        {
            return Err(Refused);
        }
        Ok(entry)
    }

    pub fn challenge(&mut self, now: u64, peer: SocketAddr, a: &Admission) -> Result<Key, Refused> {
        self.tick(now)?;
        self.rates.charge(self.limits, peer.ip(), a.service)?;
        self.resolve(peer, a)?;
        Ok(self.cookies.challenge(peer, now, a))
    }

    /// Bounded input queue. The socket adapter supplies the actual peer.
    pub fn enqueue(&mut self, hello: Hello) -> Result<(), Refused> {
        if self.hellos.len() >= self.limits.unverified {
            return Err(Refused);
        }
        self.hellos.push_back(hello);
        Ok(())
    }

    /// The binding indexes a separate, bounded control queue awaiting proof.
    pub fn respond_next(&mut self, now: u64) -> Result<(SocketAddr, Key, [u8; 48]), Refused> {
        self.tick(now)?;
        if self.pending.len() >= self.limits.pending {
            return Err(Refused);
        }
        let Hello {
            peer,
            admission: a,
            cookie,
            first,
        } = self.hellos.pop_front().ok_or(Refused)?;
        self.rates.charge(self.limits, peer.ip(), a.service)?;
        let entry = self.resolve(peer, &a)?;
        let (pending, reply) = self.cookies.respond(
            peer,
            now,
            &a,
            cookie,
            Keys {
                local_private: &self.private,
                pair_psk: &entry.psk,
            },
            &first,
        )?;
        let binding = pending.0.binding;
        self.pending.insert(
            binding,
            Connection {
                peer,
                route: entry.grant.route(),
                deadline: now.saturating_add(HANDSHAKE_SECS),
                state: (pending, a.nonce),
            },
        );
        Ok((peer, binding, reply))
    }

    pub fn confirm(
        &mut self,
        now: u64,
        peer: SocketAddr,
        binding: Key,
        proof: &[u8; 48],
    ) -> Result<(), Refused> {
        self.tick(now)?;
        if self.pending.get(&binding).ok_or(Refused)?.peer != peer {
            return Err(Refused);
        }
        let c = self.pending.remove(&binding).ok_or(Refused)?;
        if self.sessions.len() >= self.limits.sessions {
            return Err(Refused);
        }
        let (pending, nonce) = c.state;
        let channel = pending.confirm(proof)?;
        let entry = self.roster.get_mut(&c.route).ok_or(Refused)?;
        if entry.used.len() >= self.limits.admissions_per_grant || !entry.used.insert(nonce) {
            return Err(Refused);
        }
        self.sessions.insert(
            binding,
            Connection {
                peer,
                route: c.route,
                deadline: now.saturating_add(self.limits.session_secs),
                state: channel,
            },
        );
        Ok(())
    }

    /// One ordered Noise transport multiplexes fixed stream numbers. Any
    /// record error consumes the session. Never resume after a dropped record.
    pub fn receive(
        &mut self,
        now: u64,
        peer: SocketAddr,
        binding: Key,
        record: &[u8],
    ) -> Result<(), Refused> {
        self.tick(now)?;
        if self.sessions.get(&binding).ok_or(Refused)?.peer != peer {
            return Err(Refused);
        }
        let mut c = self.sessions.remove(&binding).ok_or(Refused)?;
        if self.requests.len() >= self.limits.requests
            || !(HEADER + TAG + 1..=HEADER + TAG + MAX_BODY).contains(&record.len())
            || c.state.stream.receiving_nonce() >= self.limits.nonce_limit
            || c.state.stream.sending_nonce() >= self.limits.nonce_limit
        {
            return Err(Refused);
        }
        let mut clear = Zeroizing::new(vec![0; record.len()]);
        let n = c.state.stream.read_message(record, &mut clear)?;
        clear.truncate(n);
        let stream = clear[0];
        let entry = self.roster.get(&c.route).ok_or(Refused)?;
        if stream >= STREAMS
            || Key::from(Sha256::digest(&clear[1..HEADER])) != entry.grant.capability_hash
        {
            return Err(Refused);
        }
        self.requests.push_back(Request {
            binding,
            stream,
            clear,
        });
        self.sessions.insert(binding, c);
        Ok(())
    }

    /// Select only the supplied service's queue entries. Recheck credentials
    /// at the point of use and encrypt the reply on the same stream.
    pub fn dispatch(
        &mut self,
        now: u64,
        service: &mut impl Service,
    ) -> Result<(SocketAddr, Key, Vec<u8>), Refused> {
        self.tick(now)?;
        let id = service.id();
        let index = self
            .requests
            .iter()
            .position(|r| self.sessions[&r.binding].route.1 == id)
            .ok_or(Refused)?;
        let Request {
            binding,
            stream,
            clear,
        } = self.requests.remove(index).ok_or(Refused)?;
        let mut c = self.sessions.remove(&binding).ok_or(Refused)?;
        let initiator = c.route.0;
        if c.state.stream.sending_nonce() >= self.limits.nonce_limit
            || !service.authorize(initiator, clear[1..HEADER].try_into().map_err(|_| Refused)?)
        {
            return Err(Refused);
        }
        let body = Zeroizing::new(service.handle(initiator, stream, &clear[HEADER..])?);
        if body.len() > MAX_BODY {
            return Err(Refused);
        }
        let mut response = Zeroizing::new(vec![stream]);
        response.extend_from_slice(&body);
        let mut encrypted = vec![0; response.len() + TAG];
        c.state.stream.write_message(&response, &mut encrypted)?;
        let peer = c.peer;
        if c.state.stream.sending_nonce() < self.limits.nonce_limit
            && (c.state.stream.receiving_nonce() < self.limits.nonce_limit
                || self.requests.iter().any(|r| r.binding == binding))
        {
            self.sessions.insert(binding, c);
        }
        Ok((peer, binding, encrypted))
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
    use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context};
    const CREDENTIAL: Key = [42; 32];
    const PSK: Key = [7; 32];
    struct Fixture {
        g: Gateway,
        peer: SocketAddr,
        a: Admission,
        grant: Grant,
        psk: Key,
        private: Key,
    }

    impl Fixture {
        fn new() -> Self {
            let limits = Limits {
                per_second: 64,
                per_service: 32,
                per_ip: 24,
                pending: 1,
                unverified: 1,
                requests: 1,
                sessions: 3,
                session_secs: 400,
                nonce_limit: 64,
                admissions_per_grant: 8,
            };
            let keys = Builder::new(SUITE.parse().unwrap())
                .generate_keypair()
                .unwrap();
            let g = Gateway::new(
                [1; 32],
                Zeroizing::new([3; 32]),
                [4; 32],
                ml_dsa_65_keygen_from_seed(&[5; 32]).public_key,
                0,
                limits,
            )
            .unwrap();
            let peer: SocketAddr = "192.0.2.1:9042".parse().unwrap();
            let a = Admission {
                initiator: keys.public.try_into().unwrap(),
                responder: g.responder,
                chain: g.chain,
                service: [2; 32],
                capability_hash: Sha256::digest(CREDENTIAL).into(),
                epoch: 1,
                nonce: [9; 32],
            };
            let grant = Grant {
                initiator: a.initiator,
                service: a.service,
                capability_hash: a.capability_hash,
                epoch: 1,
                source: peer.ip(),
                starts: 10,
                expires: 500,
                psk_hash: Sha256::digest(PSK).into(),
            };
            let mut f = Self {
                g,
                peer,
                a,
                grant,
                psk: PSK,
                private: keys.private.try_into().unwrap(),
            };
            f.install(10, 1, vec![(f.grant.clone(), PSK)]).unwrap();
            f
        }

        fn install(
            &mut self,
            now: u64,
            revision: u64,
            entries: Vec<(Grant, Key)>,
        ) -> Result<(), Refused> {
            let (grants, psks) = entries
                .into_iter()
                .map(|(g, k)| (g, Zeroizing::new(k)))
                .unzip();
            let roster = Roster {
                chain: self.g.chain,
                responder: self.g.responder,
                revision,
                grants,
            };
            let signature = ml_dsa_65_sign_with_context(
                &ml_dsa_65_keygen_from_seed(&[5; 32]).private_key,
                &roster.signing_bytes()?,
                ROSTER_CONTEXT,
            )
            .unwrap();
            self.g.install(now, roster, &signature, psks)
        }

        fn hello(&mut self, now: u64, nonce: u8) -> (Initiator, Hello) {
            self.a.nonce = [nonce; 32];
            let cookie = self.g.challenge(now, self.peer, &self.a).unwrap();
            let (client, first) = Initiator::start(
                &self.a,
                cookie,
                Keys {
                    local_private: &self.private,
                    pair_psk: &self.psk,
                },
            )
            .unwrap();
            (
                client,
                Hello {
                    peer: self.peer,
                    admission: self.a.clone(),
                    cookie,
                    first,
                },
            )
        }

        fn begin(&mut self, now: u64, nonce: u8) -> (Channel, [u8; 48]) {
            let (client, hello) = self.hello(now, nonce);
            self.g.enqueue(hello).unwrap();
            let (peer, binding, reply) = self.g.respond_next(now).unwrap();
            let (c, proof) = client.finish(&reply).unwrap();
            assert_eq!((peer, binding), (self.peer, c.binding));
            (c, proof)
        }

        fn connect(&mut self, now: u64, nonce: u8) -> Channel {
            let (c, p) = self.begin(now, nonce);
            self.g.confirm(now, self.peer, c.binding, &p).unwrap();
            c
        }
    }

    fn record(c: &mut Channel, stream: u8, credential: Key) -> Vec<u8> {
        let mut buf = vec![0; 80];
        let data = [&[stream][..], &credential, b"hello"].concat();
        let n = c.stream.write_message(&data, &mut buf).unwrap();
        buf.truncate(n);
        buf
    }

    #[derive(Default)]
    struct Echo {
        other_service: bool,
        denied: bool,
        calls: usize,
    }
    impl Service for Echo {
        fn id(&self) -> Key {
            if self.other_service {
                [3; 32]
            } else {
                [2; 32]
            }
        }
        fn authorize(&self, _: Key, credential: &Key) -> bool {
            !self.denied && credential == &CREDENTIAL
        }
        fn handle(&mut self, _: Key, _: u8, body: &[u8]) -> Result<Vec<u8>, Refused> {
            self.calls += 1;
            Ok(body.to_vec())
        }
    }

    #[test]
    fn signed_roster_checks_identity_time_audience_and_replacement() {
        let mut f = Fixture::new();
        let roster = Roster {
            chain: f.g.chain,
            responder: f.g.responder,
            revision: 2,
            grants: vec![],
        };
        assert!(f.g.install(10, roster, &[], vec![]).is_err());
        assert!(f.install(10, 1, vec![]).is_err());
        assert!(f.install(10, 2, vec![(f.grant.clone(), [1; 32])]).is_err());
        let mut duplicate = f.grant.clone();
        duplicate.psk_hash = Sha256::digest([8; 32]).into();
        assert!(f
            .install(10, 2, vec![(f.grant.clone(), PSK), (duplicate, [8; 32])])
            .is_err());
        assert!(f.g.challenge(9, f.peer, &f.a).is_err());
        for field in 0..6 {
            let mut a = f.a.clone();
            match field {
                0 => a.chain[0] ^= 1,
                1 => a.service[0] ^= 1,
                2 => a.capability_hash[0] ^= 1,
                3 => a.epoch += 1,
                4 => a.initiator[0] ^= 1,
                _ => a.responder[0] ^= 1,
            }
            assert!(f.g.challenge(10, f.peer, &a).is_err());
        }
        assert!(f
            .g
            .challenge(10, "192.0.2.2:9042".parse().unwrap(), &f.a)
            .is_err());
        f.g.challenge(10, f.peer, &f.a).unwrap();
        assert!(f.g.challenge(500, f.peer, &f.a).is_err());
        assert!(f.g.roster.is_empty());
    }

    #[test]
    fn quotas_precede_cookie_and_responder_allocation() {
        let mut f = Fixture::new();
        let limits = f.g.limits;
        for (now, rates) in [
            (
                10,
                Limits {
                    per_second: 1,
                    ..limits
                },
            ),
            (
                11,
                Limits {
                    per_service: 1,
                    ..limits
                },
            ),
            (
                12,
                Limits {
                    per_ip: 1,
                    ..limits
                },
            ),
        ] {
            f.g.limits = rates;
            let (_, hello) = f.hello(now, 1);
            assert!(f.g.challenge(now, f.peer, &f.a).is_err());
            f.g.enqueue(hello).unwrap();
            assert!(f.g.respond_next(now).is_err());
            assert!(f.g.pending.is_empty());
        }
        f.g.limits = limits;
        f.connect(13, 1);
    }

    #[test]
    fn separate_queues_keep_control_and_dispatch_available() {
        let mut f = Fixture::new();
        let mut first = f.connect(10, 1);
        let (mut second, proof) = f.begin(10, 2);
        let (_, hello) = f.hello(10, 3);
        f.g.enqueue(hello).unwrap();
        let (_, overflow) = f.hello(10, 4);
        assert!(f.g.enqueue(overflow).is_err());
        assert!(f.g.respond_next(10).is_err());
        f.g.receive(
            10,
            f.peer,
            first.binding,
            &record(&mut first, 0, CREDENTIAL),
        )
        .unwrap();
        f.g.confirm(10, f.peer, second.binding, &proof).unwrap();
        assert!(f.g.confirm(10, f.peer, second.binding, &proof).is_err());
        f.g.respond_next(10).unwrap();
        assert!(f
            .g
            .receive(
                10,
                f.peer,
                second.binding,
                &record(&mut second, 0, CREDENTIAL)
            )
            .is_err());
        f.g.dispatch(10, &mut Echo::default()).unwrap();
        f.g.tick(20).unwrap();
        assert!(f.g.pending.is_empty());
        assert_eq!(f.g.sessions.len(), 1);
    }

    #[test]
    fn authenticated_streams_require_live_credentials_and_reject_replay() {
        let mut f = Fixture::new();
        let mut c = f.connect(10, 1);
        let mut echo = Echo::default();
        assert_eq!(
            (c.stream.sending_nonce(), c.stream.receiving_nonce()),
            (1, 0)
        );
        for id in [0, 15] {
            let data = record(&mut c, id, CREDENTIAL);
            f.g.receive(10, f.peer, c.binding, &data).unwrap();
            let (_, binding, reply) = f.g.dispatch(10, &mut echo).unwrap();
            assert_eq!(binding, c.binding);
            let mut out = [0; 32];
            let n = c.stream.read_message(&reply, &mut out).unwrap();
            assert_eq!(&out[..n], &[&[id][..], b"hello"].concat());
            if id == 15 {
                assert!(f.g.receive(10, f.peer, c.binding, &data).is_err());
            }
        }
        for (n, id, cred) in [(2, STREAMS, CREDENTIAL), (3, 0, [1; 32])] {
            let mut c = f.connect(10, n);
            assert!(f
                .g
                .receive(10, f.peer, c.binding, &record(&mut c, id, cred))
                .is_err());
        }
        let mut c = f.connect(10, 4);
        f.g.receive(10, f.peer, c.binding, &record(&mut c, 1, CREDENTIAL))
            .unwrap();
        echo.denied = true;
        assert!(f.g.dispatch(10, &mut echo).is_err());
        assert_eq!(echo.calls, 2);
        assert!(f.g.sessions.is_empty());
    }

    #[test]
    fn confirmation_race_and_full_nonce_history_fail_closed() {
        let mut f = Fixture::new();
        f.g.limits.pending = 2;
        f.g.limits.admissions_per_grant = 2;
        let (first, proof) = f.begin(10, 1);
        let (second, replay) = f.begin(10, 1);
        assert_ne!(first.binding, second.binding);
        f.g.confirm(10, f.peer, first.binding, &proof).unwrap();
        assert!(f.g.confirm(10, f.peer, second.binding, &replay).is_err());
        f.connect(10, 2);
        f.a.nonce = [3; 32];
        assert!(f.g.challenge(10, f.peer, &f.a).is_err());
        assert_eq!(f.g.sessions.len(), 2);
    }

    #[test]
    fn reconnect_requires_fresh_admission_after_deadline_and_nonce_limit() {
        let mut f = Fixture::new();
        f.g.limits.session_secs = 5;
        f.g.limits.nonce_limit = 2;
        let mut c = f.connect(10, 1);
        f.g.receive(10, f.peer, c.binding, &record(&mut c, 0, CREDENTIAL))
            .unwrap();
        f.g.dispatch(10, &mut Echo::default()).unwrap();
        assert!(f.g.sessions.is_empty());
        assert!(f.g.challenge(10, f.peer, &f.a).is_err());
        let mut d = f.connect(10, 2);
        assert_ne!(d.binding, c.binding);
        assert!(f
            .g
            .receive(15, f.peer, d.binding, &record(&mut d, 0, CREDENTIAL))
            .is_err());
        assert!(f.g.challenge(15, f.peer, &f.a).is_err());
        let e = f.connect(15, 3);
        assert_ne!(e.binding, d.binding);
    }

    #[test]
    fn wrong_service_cannot_consume_work_and_revocation_closes_live_sessions() {
        let mut f = Fixture::new();
        let mut c = f.connect(10, 1);
        f.g.receive(10, f.peer, c.binding, &record(&mut c, 1, CREDENTIAL))
            .unwrap();
        let mut echo = Echo {
            other_service: true,
            ..Echo::default()
        };
        assert!(f.g.dispatch(10, &mut echo).is_err());
        assert_eq!(f.g.requests.len(), 1);
        let (other, proof) = f.begin(10, 2);
        f.install(11, 2, vec![]).unwrap();
        assert!(f.g.requests.is_empty() && f.g.sessions.is_empty());
        assert!(f.g.confirm(11, f.peer, other.binding, &proof).is_err());
        echo.other_service = false;
        assert!(f.g.dispatch(11, &mut echo).is_err());
        assert_eq!(echo.calls, 0);
        assert!(f.g.challenge(11, f.peer, &f.a).is_err());
        assert!(f.install(11, 1, vec![(f.grant.clone(), PSK)]).is_err());
    }

    #[test]
    fn rotation_bounds_overlap_and_expires_old_keys() {
        let mut f = Fixture::new();
        let mut new = Grant {
            epoch: 2,
            starts: 100,
            expires: 800,
            psk_hash: Sha256::digest([8; 32]).into(),
            ..f.grant.clone()
        };
        let old = (f.grant.clone(), PSK);
        assert!(f
            .install(100, 2, vec![old.clone(), (new.clone(), [8; 32])])
            .is_err());
        new.starts = 200;
        let mut c = f.connect(200, 1);
        f.install(200, 2, vec![old, (new, [8; 32])]).unwrap();
        assert_eq!(f.g.roster.len(), 2);
        assert!(f.g.challenge(200, f.peer, &f.a).is_err());
        f.psk = [8; 32];
        f.a.epoch = 2;
        let mut fresh = f.connect(201, 2);
        f.g.receive(499, f.peer, c.binding, &record(&mut c, 1, CREDENTIAL))
            .unwrap();
        assert!(f.g.dispatch(500, &mut Echo::default()).is_err());
        assert_eq!(f.g.roster.len(), 1);
        assert!(!f.g.roster.contains_key(&f.grant.route()));
        f.g.receive(
            500,
            f.peer,
            fresh.binding,
            &record(&mut fresh, 0, CREDENTIAL),
        )
        .unwrap();
        f.g.dispatch(500, &mut Echo::default()).unwrap();
        f.install(500, 3, vec![]).unwrap();
        assert!(f.g.sessions.is_empty());
        assert!(f.g.roster.is_empty());
    }
}
