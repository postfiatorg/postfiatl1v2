//! Local measurements with ephemeral in-memory keys. No network or chain writes.
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use fips203::{
    ml_kem_1024 as ml,
    traits::{Decaps, Encaps, SerDes},
};
use hmac::{Hmac, Mac};
use hpke::{kem::X25519HkdfSha256 as X, Deserializable, Kem as DhKem, Serializable};
use hqc_kem::hqc256 as hqc;
use oqs::kem::{Algorithm, Kem, PublicKey, SecretKey};
use pft_binius_shielded::{
    payment::{seal_stealth_envelope, ShieldedWallet},
    shake256::coin_commit,
    wire::{ENV_BYTES, HEADER_OVERHEAD_BYTES, KEM_CT_BYTES},
};
use rand::{rngs::OsRng, RngCore};
use sha2::Sha384;
use sha3::{Digest, Sha3_256};
use std::{hint::black_box, time::Instant};

use getrandom::{rand_core::UnwrapErr, SysRng};

#[derive(Clone, Copy)]
enum Third {
    Oqs(Algorithm),
    Hqc,
    FrodoAes,
}

enum ExtraKeys {
    Oqs(Kem, PublicKey, SecretKey),
    Hqc(Box<(hqc::EncapsulationKey, hqc::DecapsulationKey)>),
    FrodoAes(frodo_kem::EncryptionKey, frodo_kem::DecryptionKey),
}

impl ExtraKeys {
    fn generate(kind: Third) -> Self {
        match kind {
            Third::Hqc => Self::Hqc(Box::new(hqc::generate_key(&mut UnwrapErr(SysRng)))),
            Third::Oqs(a) => {
                let kem = Kem::new(a).unwrap();
                let (pk, sk) = kem.keypair().unwrap();
                Self::Oqs(kem, pk, sk)
            }
            Third::FrodoAes => {
                let (pk, sk) =
                    frodo_kem::Algorithm::FrodoKem1344Aes.generate_keypair(&mut UnwrapErr(SysRng));
                Self::FrodoAes(pk, sk)
            }
        }
    }
    fn public(&self) -> &[u8] {
        match self {
            Self::Hqc(keys) => keys.0.as_ref(),
            Self::Oqs(_, pk, _) => pk.as_ref(),
            Self::FrodoAes(pk, _) => pk.value(),
        }
    }
    fn ct_len(&self) -> usize {
        match self {
            Self::Hqc(_) => hqc::CIPHERTEXT_SIZE,
            Self::Oqs(k, _, _) => k.length_ciphertext(),
            Self::FrodoAes(pk, _) => pk.algorithm().params().ciphertext_length,
        }
    }
    fn append_encapsulation(&self, ct: &mut Vec<u8>, secrets: &mut Vec<u8>) {
        match self {
            Self::Hqc(keys) => {
                let (enc, ss) = keys.0.encapsulate(&mut UnwrapErr(SysRng));
                ct.extend_from_slice(enc.as_ref());
                secrets.extend_from_slice(ss.as_ref());
            }
            Self::Oqs(k, pk, _) => {
                let (enc, ss) = k.encapsulate(pk).unwrap();
                ct.extend_from_slice(enc.as_ref());
                secrets.extend_from_slice(ss.as_ref());
            }
            Self::FrodoAes(pk, _) => {
                let (enc, ss) = pk.encapsulate_with_rng(&mut UnwrapErr(SysRng)).unwrap();
                ct.extend_from_slice(enc.value());
                secrets.extend_from_slice(ss.value());
            }
        }
    }
    fn append_decapsulation(&self, ct: &[u8], secrets: &mut Vec<u8>) -> Option<()> {
        match self {
            Self::Hqc(keys) => {
                let enc = hqc::Ciphertext::try_from(ct).ok()?;
                secrets.extend_from_slice(keys.1.decapsulate(&enc).as_ref());
            }
            Self::Oqs(k, _, sk) => {
                secrets.extend_from_slice(
                    k.decapsulate(sk, k.ciphertext_from_bytes(ct)?)
                        .ok()?
                        .as_ref(),
                );
            }
            Self::FrodoAes(_, sk) => {
                let enc = sk.algorithm().ciphertext_from_bytes(ct).ok()?;
                let (ss, _) = sk.algorithm().decapsulate(sk, &enc).ok()?;
                secrets.extend_from_slice(ss.value());
            }
        }
        Some(())
    }
}

const SUITES: &[(&str, bool, Option<Third>)] = &[
    ("ml", false, None),
    ("ml-x", true, None),
    ("ml-hqc", false, Some(Third::Hqc)),
    (
        "ml-frodo",
        false,
        Some(Third::Oqs(Algorithm::FrodoKem1344Shake)),
    ),
    (
        "ml-mce",
        false,
        Some(Third::Oqs(Algorithm::ClassicMcEliece8192128f)),
    ),
    ("ml-x-hqc", true, Some(Third::Hqc)),
    (
        "ml-x-frodo",
        true,
        Some(Third::Oqs(Algorithm::FrodoKem1344Shake)),
    ),
    (
        "ml-x-mce",
        true,
        Some(Third::Oqs(Algorithm::ClassicMcEliece8192128f)),
    ),
    ("ml-frodo-aes", false, Some(Third::FrodoAes)),
    ("ml-x-frodo-aes", true, Some(Third::FrodoAes)),
];
type XKeys = (<X as DhKem>::PrivateKey, <X as DhKem>::PublicKey);
type Key = [u8; 32];
type Coin = [u8; 48];
const TAG_BYTES: usize = 3;

struct Recipient {
    suite: usize,
    wallet: ShieldedWallet,
    x: Option<XKeys>,
    extra: Option<ExtraKeys>,
    public: Vec<u8>,
}

impl Recipient {
    fn new(suite: usize) -> Self {
        let (_, use_x, algorithm) = SUITES[suite];
        let wallet = ShieldedWallet::from_seed(&mut OsRng);
        let mut public = wallet.ek_bytes.to_vec();
        let x = use_x.then(|| {
            let keys = X::gen_keypair(&mut OsRng);
            public.extend_from_slice(&keys.1.to_bytes());
            keys
        });
        let extra = algorithm.map(ExtraKeys::generate);
        if let Some(keys) = &extra {
            public.extend_from_slice(keys.public());
        }
        Self {
            suite,
            wallet,
            x,
            extra,
            public,
        }
    }

    fn tag(&self) -> [u8; TAG_BYTES] {
        [1, self.suite as u8, 1] // experimental envelope version, suite, note version
    }

    fn ct_len(&self) -> usize {
        KEM_CT_BYTES
            + 32 * usize::from(self.x.is_some())
            + self.extra.as_ref().map_or(0, ExtraKeys::ct_len)
    }

    // SP 800-227 Eq. 15, extended in suite order. Each field has a fixed width
    // in its suite. Hash all public key bytes, including the full McEliece key.
    fn combine(&self, secrets: Vec<u8>, ct: &[u8]) -> Key {
        if self.suite == 0 {
            return secrets.try_into().unwrap();
        }
        Sha3_256::new()
            .chain_update(&secrets)
            .chain_update(ct)
            .chain_update(&self.public)
            .chain_update(b"PFT-ENVELOPE-BENCH-SHA3-256-HMAC384-AES256GCM")
            .chain_update(self.tag())
            .finalize()
            .into()
    }

    fn encapsulate(&self) -> (Vec<u8>, Key) {
        let ek = ml::EncapsKey::try_from_bytes(self.wallet.ek_bytes).unwrap();
        let (ml_ss, ml_ct) = ek.try_encaps_with_rng(&mut OsRng).unwrap();
        let mut ct = ml_ct.into_bytes().to_vec();
        let mut secrets = ml_ss.into_bytes().to_vec();
        if let Some((_, pk)) = &self.x {
            let (ss, enc) = X::encap(pk, None, &mut OsRng).unwrap();
            ct.extend_from_slice(&enc.to_bytes());
            secrets.extend_from_slice(&ss.0);
        }
        if let Some(keys) = &self.extra {
            keys.append_encapsulation(&mut ct, &mut secrets);
        }
        let key = self.combine(secrets, &ct);
        (ct, key)
    }

    fn decapsulate(&self, ct: &[u8]) -> Option<Key> {
        if ct.len() != self.ct_len() {
            return None;
        }
        let dk = ml::DecapsKey::try_from_bytes(self.wallet.dk_bytes).ok()?;
        let (ml_ct, mut rest) = ct.split_at(KEM_CT_BYTES);
        let enc = ml::CipherText::try_from_bytes(ml_ct.try_into().ok()?).ok()?;
        let mut secrets = dk.try_decaps(&enc).ok()?.into_bytes().to_vec();
        if let Some((sk, _)) = &self.x {
            let (enc, tail) = rest.split_at(32);
            let enc = <X as DhKem>::EncappedKey::from_bytes(enc).ok()?;
            secrets.extend_from_slice(&X::decap(sk, None, &enc).ok()?.0);
            rest = tail;
        }
        if let Some(keys) = &self.extra {
            keys.append_decapsulation(rest, &mut secrets)?;
        }
        Some(self.combine(secrets, ct))
    }

    fn seal(&self, coin: &Coin, value: u64, blind: &[u8; 78]) -> Vec<u8> {
        if self.suite == 0 {
            return seal_stealth_envelope(&self.wallet.ek_bytes, coin, value, blind, &mut OsRng)
                .unwrap()
                .to_vec();
        }
        let (ct, key) = self.encapsulate();
        let (cipher, nonce) = dem(&key, &self.tag(), coin);
        let mut pt = value.to_le_bytes().to_vec();
        pt.extend_from_slice(blind);
        let mut env = self.tag().to_vec();
        env.extend(ct);
        env.extend(
            cipher
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload {
                        msg: &pt,
                        aad: coin,
                    },
                )
                .unwrap(),
        );
        env
    }

    fn scan(&self, coin: &Coin, env: &[u8]) -> Option<(u64, [u8; 78])> {
        if self.suite == 0 {
            return self.wallet.try_scan_output(coin, env.try_into().ok()?);
        }
        let rest = env.strip_prefix(self.tag().as_slice())?;
        if rest.len() != self.ct_len() + 102 {
            return None;
        }
        let (ct, body) = rest.split_at(self.ct_len());
        let key = self.decapsulate(ct)?;
        let (cipher, nonce) = dem(&key, &self.tag(), coin);
        let pt = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: body,
                    aad: coin,
                },
            )
            .ok()?;
        let value = u64::from_le_bytes(pt[..8].try_into().ok()?);
        let blind = pt[8..].try_into().ok()?;
        (coin_commit(&self.wallet.addr, value, &blind) == *coin).then_some((value, blind))
    }
}

fn dem(key: &Key, tag: &[u8], coin: &Coin) -> (Aes256Gcm, [u8; 12]) {
    let derive = |label: &[u8]| {
        let mut mac = <Hmac<Sha384> as Mac>::new_from_slice(key).unwrap();
        mac.update(label);
        mac.update(tag);
        mac.update(coin);
        mac.finalize().into_bytes()
    };
    let key = derive(b"PFT-ENV-BENCH-KEY");
    let nonce = derive(b"PFT-ENV-BENCH-NONCE");
    (
        Aes256Gcm::new_from_slice(&key[..32]).unwrap(),
        nonce[..12].try_into().unwrap(),
    )
}

// Median of nine batch means. Rotate among genuine envelopes in memory.
fn timed(n: usize, mut f: impl FnMut(usize)) -> f64 {
    let mut times = [0.0; 9];
    for t in &mut times {
        let start = Instant::now();
        for i in 0..n {
            f(i);
        }
        *t = start.elapsed().as_secs_f64() * 1e6 / n as f64;
    }
    times.sort_by(f64::total_cmp);
    times[4]
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let name = args.get(1).expect("expected suite name (see README)");
    let scan_count: usize = args.get(2).map_or(100_000, |s| s.parse().unwrap());
    assert!(scan_count > 0);
    let suite = SUITES
        .iter()
        .position(|s| s.0 == name)
        .expect("unknown suite");
    let recipient = Recipient::new(suite);
    let observer = Recipient::new(suite);
    let mut corpus = Vec::new();
    for value in 1..=32 {
        let mut blind = [0; 78];
        OsRng.fill_bytes(&mut blind);
        let coin = coin_commit(&recipient.wallet.addr, value, &blind);
        let env = recipient.seal(&coin, value, &blind);
        assert_eq!(recipient.scan(&coin, &env), Some((value, blind)));
        assert_eq!(observer.scan(&coin, &env), None);
        corpus.push((coin, env));
    }
    let (coin, env) = &corpus[0];
    let mut offsets = vec![env.len() - 1, if suite == 0 { 0 } else { TAG_BYTES }];
    if suite > 0 {
        offsets.extend([0, 1, 2]);
    }
    if recipient.x.is_some() {
        offsets.push(TAG_BYTES + KEM_CT_BYTES);
    }
    if recipient.extra.is_some() {
        offsets.push(TAG_BYTES + recipient.ct_len() - 1);
    }
    for pos in offsets {
        let mut corrupt = env.clone();
        corrupt[pos] ^= 1;
        assert!(recipient.scan(coin, &corrupt).is_none());
    }
    assert!(recipient.scan(&[0; 48], env).is_none());
    assert!(recipient.scan(coin, &env[1..]).is_none());
    let wrong_opening = recipient.seal(coin, 1, &[1; 78]);
    assert!(recipient.scan(coin, &wrong_opening).is_none());
    let seal_coin = coin_commit(&recipient.wallet.addr, 1, &[1; 78]);
    let (ct, key) = recipient.encapsulate();
    assert_eq!(Some(key), recipient.decapsulate(&ct));
    let enc = timed(8, |_| {
        black_box(recipient.encapsulate());
    });
    let dec = timed(8, |_| {
        black_box(recipient.decapsulate(black_box(&ct)).unwrap());
    });
    let seal = timed(8, |_| {
        black_box(recipient.seal(&seal_coin, 1, &[1; 78]));
    });
    let hits = timed(32, |i| {
        let (c, e) = &corpus[i];
        black_box(recipient.scan(c, e).unwrap());
    });
    let start = Instant::now();
    for i in 0..scan_count {
        let (c, e) = &corpus[i % corpus.len()];
        assert!(black_box(observer.scan(c, e)).is_none());
    }
    let seconds = start.elapsed().as_secs_f64();
    let fixture = include_bytes!("../../../tools/pft-binius-shielded-pq/l1-vectors/pft-pay.bin");
    let prefix = 72;
    let off = prefix + HEADER_OVERHEAD_BYTES;
    let proof = u32::from_le_bytes(fixture[off - 4..off].try_into().unwrap()) as usize;
    assert_eq!(&fixture[prefix..prefix + 8], b"PFSH03\0\0");
    assert_eq!(fixture.len(), proof + off);
    let modeled = fixture.len() + 2 * (env.len() - ENV_BYTES);
    println!("{name},{},{},{},{},{proof},{modeled},{enc:.3},{dec:.3},{seal:.3},{hits:.3},{:.3},{scan_count},{seconds:.6}",
        recipient.public.len(), ct.len(), env.len(), 2*env.len(), seconds*1e6/scan_count as f64);
}
