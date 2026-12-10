//! Public PFSH02 receive-address encoding, shared by the native wallet and WASM.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha384};

/// ML-KEM-1024 field modulus q = 3329 (FIPS 203 §7.2).
const ML_KEM_Q: u16 = 3329;
/// Byte length of the encoded polynomial vector t_hat in an ML-KEM-1024 encapsulation key
/// (384 * k bytes for k = 4 -> 512 3-byte chunks -> 1024 12-bit coefficients).
/// The remaining 32 bytes (`ek[1536..1568]`) are the random seed `rho`.
const ML_KEM_1024_POLY_VEC_BYTES: usize = 1536;

/// FIPS 203 §7.2 encapsulation key modulus check for ML-KEM-1024:
/// every 12-bit coefficient decoded from `ek[..1536]` must be strictly less than `q = 3329`.
pub fn validate_ml_kem_1024_ek(kem: &[u8; 1568]) -> Result<(), &'static str> {
    for chunk in kem[..ML_KEM_1024_POLY_VEC_BYTES].chunks_exact(3) {
        let c0 = u16::from(chunk[0]) | (u16::from(chunk[1] & 0x0f) << 8);
        let c1 = (u16::from(chunk[1]) >> 4) | (u16::from(chunk[2]) << 4);
        if c0 >= ML_KEM_Q || c1 >= ML_KEM_Q {
            return Err("invalid ML-KEM-1024 encapsulation key");
        }
    }
    Ok(())
}

pub fn network_frame(chain: &str, genesis: &[u8; 48]) -> Result<Vec<u8>, &'static str> {
    if chain.is_empty() || chain.len() > 255 {
        return Err("invalid network");
    }
    let mut frame = Vec::new();
    for field in [chain.as_bytes(), genesis] {
        frame.extend((field.len() as u32).to_be_bytes());
        frame.extend(field);
    }
    Ok(frame)
}

pub fn encode(
    network: &[u8],
    owner: &[u8; 48],
    kem: &[u8; 1568],
) -> Result<String, &'static str> {
    validate_ml_kem_1024_ek(kem)?;
    let mut raw = vec![1];
    raw.extend(Sha384::digest(network));
    raw.extend(owner);
    raw.extend(kem);
    raw.extend_from_slice(&Sha384::digest(&raw)[..12]);
    Ok(format!("pfpq1{}", URL_SAFE_NO_PAD.encode(raw)))
}

pub fn decode(network: &[u8], text: &str) -> Result<([u8; 48], [u8; 1568]), &'static str> {
    if text.len() != 2241 {
        return Err("invalid receive address");
    }
    let raw = text
        .strip_prefix("pfpq1")
        .and_then(|s| URL_SAFE_NO_PAD.decode(s).ok())
        .ok_or("invalid receive address")?;
    if raw.len() != 1677
        || raw[0] != 1
        || raw[1..49] != Sha384::digest(network)[..]
        || raw[1665..] != Sha384::digest(&raw[..1665])[..12]
    {
        return Err("address checksum or network mismatch");
    }
    let owner: [u8; 48] = raw[49..97].try_into().unwrap();
    let kem: [u8; 1568] = raw[97..1665].try_into().unwrap();
    validate_ml_kem_1024_ek(&kem)?;
    Ok((owner, kem))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_pair(c0: u16, c1: u16) -> [u8; 3] {
        [
            (c0 & 0xff) as u8,
            (((c0 >> 8) & 0x0f) | ((c1 & 0x0f) << 4)) as u8,
            ((c1 >> 4) & 0xff) as u8,
        ]
    }

    fn encode_unchecked_for_test(network: &[u8], owner: &[u8; 48], kem: &[u8; 1568]) -> String {
        let mut raw = vec![1];
        raw.extend(Sha384::digest(network));
        raw.extend(owner);
        raw.extend(kem);
        raw.extend_from_slice(&Sha384::digest(&raw)[..12]);
        format!("pfpq1{}", URL_SAFE_NO_PAD.encode(raw))
    }

    fn test_network() -> Vec<u8> {
        network_frame("postfiat-test", &[0x42; 48]).unwrap()
    }

    #[test]
    fn accepts_valid_ml_kem_1024_keys_including_boundary_3328_and_unconstrained_rho() {
        let network = test_network();
        let owner = [0x11; 48];

        // All-zero key.
        let zero_ek = [0u8; 1568];
        let encoded = encode(&network, &owner, &zero_ek).expect("all-zero ek must encode");
        assert_eq!(decode(&network, &encoded).unwrap(), (owner, zero_ek));

        // Every 12-bit coefficient at max valid value q - 1 = 3328, with rho = 0xff..ff.
        let mut boundary_ek = [0xffu8; 1568];
        let max_pair = pack_pair(3328, 3328);
        for chunk in boundary_ek[..1536].chunks_exact_mut(3) {
            chunk.copy_from_slice(&max_pair);
        }
        let encoded =
            encode(&network, &owner, &boundary_ek).expect("boundary 3328 ek with 0xff rho");
        assert_eq!(decode(&network, &encoded).unwrap(), (owner, boundary_ek));

        // Mixed boundary values (0 and 3328 in alternating positions).
        let mut mixed_ek = [0u8; 1568];
        for (i, chunk) in mixed_ek[..1536].chunks_exact_mut(3).enumerate() {
            let pair = if i % 2 == 0 {
                pack_pair(3328, 0)
            } else {
                pack_pair(0, 3328)
            };
            chunk.copy_from_slice(&pair);
        }
        let encoded = encode(&network, &owner, &mixed_ek).expect("mixed boundary ek");
        assert_eq!(decode(&network, &encoded).unwrap(), (owner, mixed_ek));
    }

    #[test]
    fn rejects_non_canonical_ml_kem_1024_coefficients_at_start_middle_and_end() {
        let network = test_network();
        let owner = [0x22; 48];

        // Start (chunk 0), middle (chunk 256), and end (chunk 511) of ek[..1536].
        for chunk_index in [0usize, 256, 511] {
            for (c0, c1) in [
                (3329u16, 0u16),
                (0, 3329),
                (3329, 3329),
                (4095, 0),
                (0, 4095),
                (4095, 4095),
                (0x0f00, 0), // non-canonical upper nibble in c0 (3840)
                (0, 0x0f00), // non-canonical upper nibble in c1 (3840)
            ] {
                let mut ek = [0u8; 1568];
                let offset = chunk_index * 3;
                ek[offset..offset + 3].copy_from_slice(&pack_pair(c0, c1));

                assert_eq!(
                    encode(&network, &owner, &ek),
                    Err("invalid ML-KEM-1024 encapsulation key"),
                    "encode must reject chunk={chunk_index} c0={c0} c1={c1}"
                );

                // Also verify decode independently rejects a checksum-valid address
                // carrying the non-canonical encapsulation key.
                let forged = encode_unchecked_for_test(&network, &owner, &ek);
                assert_eq!(
                    decode(&network, &forged),
                    Err("invalid ML-KEM-1024 encapsulation key"),
                    "decode must reject chunk={chunk_index} c0={c0} c1={c1}"
                );
            }
        }

        // All-0xff encapsulation key fails in both encode and decode.
        let all_ff = [0xffu8; 1568];
        assert_eq!(
            encode(&network, &owner, &all_ff),
            Err("invalid ML-KEM-1024 encapsulation key")
        );
        let forged_ff = encode_unchecked_for_test(&network, &owner, &all_ff);
        assert_eq!(
            decode(&network, &forged_ff),
            Err("invalid ML-KEM-1024 encapsulation key")
        );
    }
}
