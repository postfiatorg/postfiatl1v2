//! 24-word recovery phrases. One phrase derives both backups, byte for byte as
//! the browser wallet does (`docs/specs/wallet-v1.md` section 3.4).
use super::*;
use bip39::{Error, Language, Mnemonic};
use sha2::{Digest, Sha512};
use unicode_normalization::UnicodeNormalization;

const WORDS: usize = 24;
const MAX_PASSPHRASE_BYTES: usize = 4096;
const SALT: &[u8] = b"postfiat/unified-bip39-kdf/v1/hkdf-salt";
const ROOT_ROLE: &[u8] = b"postfiat/SLH-DSA-root/hardened/v2";
const EVERYDAY_ROLE: &[u8] = b"postfiat/ML-DSA-87/hardened/v2";
const HARDENED: u32 = 1 << 31;

pub type Secret = Zeroizing<[u8; 32]>;

pub fn generate() -> Result<Zeroizing<String>> {
    let entropy = random_entropy()?;
    let mnemonic = Mnemonic::from_entropy_in(Language::English, entropy.as_slice())
        .map_err(|_| "cannot encode recovery phrase")?;
    // No English word is longer than eight letters, so this never reallocates.
    let mut phrase = Zeroizing::new(String::with_capacity(WORDS * 9));
    for word in mnemonic.words() {
        if !phrase.is_empty() {
            phrase.push(' ');
        }
        phrase.push_str(word);
    }
    Ok(phrase)
}

pub fn backups(
    domain: &Domain,
    phrase: &str,
    passphrase: &str,
    account_index: u32,
) -> std::result::Result<(RootBackup, EverydayBackup), String> {
    domain.validate()?;
    let (root, everyday) = inputs(phrase, passphrase, &domain.chain_id, account_index)?;
    Ok((
        RootBackup::from_entropy(domain, &root)?,
        EverydayBackup::from_seed(&everyday)?,
    ))
}

/// The root entropy and everyday seed, each with its own role and hardened
/// index. Errors name at most the position of a word, never the word.
pub fn inputs(
    phrase: &str,
    passphrase: &str,
    chain_id: &str,
    account_index: u32,
) -> std::result::Result<(Secret, Secret), String> {
    if chain_id.is_empty() {
        return Err("missing chain ID".into());
    }
    if account_index >= HARDENED {
        return Err("account index exceeds 31 bits".into());
    }
    let seed = seed(phrase, passphrase)?;
    let child = |role| child_key(&seed, role, chain_id, account_index);
    Ok((child(ROOT_ROLE), child(EVERYDAY_ROLE)))
}

fn seed(phrase: &str, passphrase: &str) -> std::result::Result<Zeroizing<[u8; 64]>, String> {
    let (phrase, passphrase) = (nfkd(phrase), nfkd(passphrase));
    let words: Vec<&str> = phrase.split_whitespace().collect();
    if words.len() != WORDS {
        return Err(format!("expected {WORDS} words, found {}", words.len()));
    }
    if passphrase.len() > MAX_PASSPHRASE_BYTES {
        return Err("passphrase is too long".into());
    }
    let mut words = Zeroizing::new(words.join(" "));
    words.make_ascii_lowercase();
    Mnemonic::parse_in_normalized(Language::English, &words).map_err(|e| match e {
        Error::UnknownWord(i) => format!("word {} is not in the English word list", i + 1),
        _ => "the words fail their checksum, check each word and the order".into(),
    })?;
    Ok(stretch(&words, &passphrase))
}

/// BIP-39's PBKDF2-HMAC-SHA-512, one block. The `bip39` crate has the same
/// function but leaves the HMAC key, which is enough to spend, in memory.
fn stretch(words: &str, passphrase: &str) -> Zeroizing<[u8; 64]> {
    let mut key = Zeroizing::new([0u8; 128]);
    if words.len() > key.len() {
        let digest = Zeroizing::new(<[u8; 64]>::from(Sha512::digest(words)));
        key[..64].copy_from_slice(digest.as_slice());
    } else {
        key[..words.len()].copy_from_slice(words.as_bytes());
    }
    let keyed = |pad: u8| {
        let mut block = Zeroizing::new([pad; 128]);
        block.iter_mut().zip(key.iter()).for_each(|(b, k)| *b ^= k);
        Sha512::new_with_prefix(block.as_slice())
    };
    let (inner, outer) = (keyed(0x36), keyed(0x5c));
    let hmac = |parts: &[&[u8]]| {
        let mut hash = inner.clone();
        parts.iter().for_each(|part| hash.update(part));
        let digest = Zeroizing::new(<[u8; 64]>::from(hash.finalize()));
        let hash = outer.clone().chain_update(digest.as_slice());
        Zeroizing::new(<[u8; 64]>::from(hash.finalize()))
    };
    let mut block = hmac(&[b"mnemonic", passphrase.as_bytes(), &1u32.to_be_bytes()]);
    let mut seed = block.clone();
    for _ in 1..2048 {
        block = hmac(&[block.as_slice()]);
        seed.iter_mut().zip(block.iter()).for_each(|(s, b)| *s ^= b);
    }
    seed
}

fn nfkd(text: &str) -> Zeroizing<String> {
    // Counted first, because growing the string would leave copies of it
    // behind. One character can become eleven times its size (U+FDFA).
    let bytes = text.nfkd().map(char::len_utf8).sum();
    let mut out = Zeroizing::new(String::with_capacity(bytes));
    for c in text.nfkd() {
        out.push(c);
    }
    out
}

#[test]
fn normalized_text_never_outgrows_its_buffer() {
    for (text, bytes) in [("\u{fdfa}".repeat(100), 3300), ("e\u{301}\u{e9}".into(), 6)] {
        let out = nfkd(&text);
        assert_eq!(out.len(), bytes);
        assert_eq!(out.capacity(), String::with_capacity(bytes).capacity());
    }
}

fn child_key(seed: &[u8; 64], role: &[u8], chain_id: &str, account_index: u32) -> Secret {
    let mut info = Vec::new();
    for part in [
        role,
        b"chain-bound",
        chain_id.as_bytes(),
        &(account_index | HARDENED).to_be_bytes(),
        &HARDENED.to_be_bytes(),
    ] {
        info.extend_from_slice(&(part.len() as u32).to_be_bytes());
        info.extend_from_slice(part);
    }
    let mut key = Zeroizing::new([0; 32]);
    let (mut prk, hkdf) = Hkdf::<Sha384>::extract(Some(SALT), seed);
    prk.as_mut_slice().zeroize();
    hkdf.expand(&info, key.as_mut())
        .expect("valid HKDF output length");
    key
}
