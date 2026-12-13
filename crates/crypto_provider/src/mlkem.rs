//! FIPS 203 §§7.2–7.3 input checks before crossing a provider boundary.
use sha3::{Digest, Sha3_256};

#[derive(Clone, Copy)]
pub enum MlKem {
    Kem768,
    Kem1024,
}

impl MlKem {
    fn polynomial_bytes(self) -> usize {
        match self {
            Self::Kem768 => 1152,
            Self::Kem1024 => 1536,
        }
    }

    pub fn check_public(self, key: &[u8]) -> Result<(), &'static str> {
        let n = self.polynomial_bytes();
        if key.len() != n + 32 {
            return Err("invalid ML-KEM encapsulation key length");
        }
        check_coefficients(&key[..n])
    }

    pub fn check_private(self, key: &[u8]) -> Result<(), &'static str> {
        let n = self.polynomial_bytes();
        if key.len() != 2 * n + 96 {
            return Err("invalid ML-KEM expanded decapsulation key length");
        }
        let public = &key[n..2 * n + 32];
        check_coefficients(&key[..n])?;
        self.check_public(public)?;
        if Sha3_256::digest(public)[..] != key[2 * n + 32..2 * n + 64] {
            return Err("invalid embedded ML-KEM key hash");
        }
        Ok(())
    }

    pub fn check_ciphertext(self, ct: &[u8]) -> Result<(), &'static str> {
        let size = match self {
            Self::Kem768 => 1088,
            Self::Kem1024 => 1568,
        };
        if ct.len() != size {
            return Err("invalid ML-KEM ciphertext length");
        }
        Ok(())
    }
}

fn check_coefficients(bytes: &[u8]) -> Result<(), &'static str> {
    let mut invalid = false;
    for triple in bytes.chunks_exact(3) {
        let a = u16::from_le_bytes([triple[0], triple[1] & 15]);
        let b = u16::from_le_bytes([triple[1], triple[2]]) >> 4;
        invalid |= (a >= 3329) | (b >= 3329);
    }
    if invalid {
        Err("non-canonical ML-KEM coefficient")
    } else {
        Ok(())
    }
}

pub fn check_xwing_public(key: &[u8]) -> Result<(), &'static str> {
    if key.len() != 1216 {
        return Err("invalid X-Wing key length");
    }
    MlKem::Kem768.check_public(&key[..1184])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fips203_lengths_modulus_and_embedded_hash() {
        for suite in [MlKem::Kem768, MlKem::Kem1024] {
            let n = suite.polynomial_bytes();
            let mut dk = vec![0; 2 * n + 96];
            let hash = Sha3_256::digest(&dk[n..2 * n + 32]);
            dk[2 * n + 32..2 * n + 64].copy_from_slice(&hash);
            suite.check_private(&dk).unwrap();
            assert!(suite.check_private(&dk[1..]).is_err());
            dk[2 * n + 32] ^= 1;
            assert!(suite.check_private(&dk).is_err());
            let mut ek = vec![0; n + 32];
            assert!(suite.check_public(&ek[1..]).is_err());
            for (triple, ok) in [
                ([0, 13, 0], true),
                ([1, 13, 0], false),
                ([0, 16, 208], false),
            ] {
                ek[n - 3..n].copy_from_slice(&triple);
                assert_eq!(suite.check_public(&ek).is_ok(), ok);
            }
            assert!(suite.check_ciphertext(&[]).is_err());
        }
    }
}
