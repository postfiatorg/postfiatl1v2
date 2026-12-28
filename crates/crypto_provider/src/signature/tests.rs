use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use fips204_reference::ml_dsa_87 as reference_ml_dsa_87;
use fips204_reference::traits::{SerDes as ReferenceSerDes, Verifier as ReferenceVerifier};
use serde_json::Value;

use super::*;
use crate::{
    hex_to_bytes, ml_dsa_65_verify_with_context, ADMISSION_RECEIPT_SIGNATURE_CONTEXT,
    BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, BRIDGE_WITNESS_SIGNATURE_CONTEXT, TX_SIGNATURE_CONTEXT,
};

fn built_schemes() -> [SignatureScheme; 2] {
    [SignatureScheme::MlDsa65, SignatureScheme::MlDsa87]
}

fn slh_candidates() -> [SignatureScheme; 2] {
    [
        SignatureScheme::SlhDsaSha2_256s,
        SignatureScheme::SlhDsaShake256s,
    ]
}

#[test]
fn ml_dsa_import_rejects_out_of_range_secret_coefficients() {
    // ML-DSA-44 is available only via the vendored decoder. The provider
    // imports 65 and 87 private keys as part of signing.
    let (_, key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[42; 32]);
    let bytes = key.into_bytes();
    assert!(fips204::ml_dsa_44::PrivateKey::try_from_bytes(bytes).is_ok());
    for start in [128, 128 + 4 * 96] {
        let mut bad = bytes;
        bad[start] = (bad[start] & !7) | 5;
        assert!(fips204::ml_dsa_44::PrivateKey::try_from_bytes(bad).is_err());
    }

    for (scheme, l, bits, eta) in [
        (SignatureScheme::MlDsa65, 5, 4, 4),
        (SignatureScheme::MlDsa87, 7, 3, 2),
    ] {
        let pair = keygen_from_seed(scheme, &[42; 32]).unwrap();
        let signature = sign(scheme, &pair.private_key, b"ctx", b"message").unwrap();
        verify(scheme, &pair.public_key, b"ctx", b"message", &signature).unwrap();
        for (start, reason) in [
            (128, "Alg 25: s1 out of range"),
            (128 + l * 32 * bits, "Alg 25: s2 out of range"),
        ] {
            let mut bad = pair.private_key.clone();
            // BitUnpack decodes eta minus the packed value.
            bad[start] = (bad[start] & (u8::MAX << bits)) | (2 * eta + 1);
            assert_eq!(
                sign(scheme, &bad, b"ctx", b"message"),
                Err(SignatureError::MalformedKey { scheme, reason })
            );
        }
    }
}

#[test]
fn scheme_metadata_matches_standards_and_cnsa_policy() {
    assert_eq!(SignatureScheme::MlDsa65.algorithm_id(), "ML-DSA-65");
    assert_eq!(SignatureScheme::MlDsa65.public_key_len(), 1_952);
    assert_eq!(SignatureScheme::MlDsa65.signature_len(), 3_309);
    assert_eq!(SignatureScheme::MlDsa65.private_key_len(), 4_032);
    assert_eq!(SignatureScheme::MlDsa65.security_category(), 3);
    assert_eq!(
        SignatureScheme::MlDsa65.family(),
        SignatureFamily::ModuleLattice
    );
    assert!(!SignatureScheme::MlDsa65.in_cnsa_2_0());
    assert!(SignatureScheme::MlDsa65.is_built());

    assert_eq!(SignatureScheme::MlDsa87.algorithm_id(), "ML-DSA-87");
    assert_eq!(SignatureScheme::MlDsa87.public_key_len(), 2_592);
    assert_eq!(SignatureScheme::MlDsa87.signature_len(), 4_627);
    assert_eq!(SignatureScheme::MlDsa87.private_key_len(), 4_896);
    assert_eq!(SignatureScheme::MlDsa87.security_category(), 5);
    assert_eq!(
        SignatureScheme::MlDsa87.family(),
        SignatureFamily::ModuleLattice
    );
    assert!(SignatureScheme::MlDsa87.in_cnsa_2_0());
    assert!(SignatureScheme::MlDsa87.is_built());

    for slh in slh_candidates() {
        assert_eq!(slh.public_key_len(), 64);
        assert_eq!(slh.signature_len(), 29_792);
        assert_eq!(slh.private_key_len(), 128);
        assert_eq!(slh.security_category(), 5);
        assert_eq!(slh.family(), SignatureFamily::HashBased);
        assert!(!slh.in_cnsa_2_0());
        let built = match slh {
            SignatureScheme::SlhDsaSha2_256s => cfg!(feature = "slh-sha2"),
            SignatureScheme::SlhDsaShake256s => cfg!(feature = "experimental-slh"),
            _ => unreachable!(),
        };
        assert_eq!(slh.is_built(), built);
    }
    assert_eq!(
        SignatureScheme::SlhDsaSha2_256s.algorithm_id(),
        "SLH-DSA-SHA2-256s"
    );
    assert_eq!(
        SignatureScheme::SlhDsaShake256s.algorithm_id(),
        "SLH-DSA-SHAKE-256s"
    );

    for scheme in SignatureScheme::ALL {
        assert_eq!(
            SignatureScheme::from_algorithm_id(scheme.algorithm_id()),
            Some(scheme)
        );
        assert_eq!(scheme.to_string(), scheme.algorithm_id());
    }
    for unknown in [
        "",
        "ml-dsa-65",
        "ML-DSA-65 ",
        " ML-DSA-87",
        "ML-DSA-44",
        "Ed25519",
        "SLH-DSA-SHA2-256S",
        "SLH-DSA-SHAKE-256f",
    ] {
        assert_eq!(SignatureScheme::from_algorithm_id(unknown), None);
    }
}

#[test]
fn key_pair_debug_redacts_private_key() {
    let kp = keygen_from_seed(SignatureScheme::MlDsa87, &[0x42; 32]).expect("keygen");
    let rendered = format!("{kp:?}");
    assert!(rendered.contains("MlDsa87"));
    assert!(rendered.contains("<redacted (4896 bytes)>"));
    let prefix = format!("{:?}", &kp.private_key[..8]);
    assert!(!rendered.contains(&prefix));
}

#[cfg(not(feature = "experimental-slh"))]
#[test]
fn slh_dsa_variants_return_scheme_not_built_without_panicking() {
    for scheme in slh_candidates().into_iter().filter(|s| !s.is_built()) {
        let err = keygen(scheme).expect_err("keygen not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });
        assert_eq!(err.code(), "signature_scheme_not_built");

        let err = keygen_from_seed(scheme, &[0u8; 32]).expect_err("keygen_from_seed not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });

        let err = validate_public_key(scheme, &[]).expect_err("validate_public_key not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });

        let err = sign(scheme, &[], TX_SIGNATURE_CONTEXT, b"msg").expect_err("sign not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });

        let err = sign_with_seed(scheme, &[], TX_SIGNATURE_CONTEXT, b"msg", &[0u8; 32])
            .expect_err("sign_with_seed not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });

        let err =
            verify(scheme, &[], TX_SIGNATURE_CONTEXT, b"msg", &[]).expect_err("verify not built");
        assert_eq!(err, SignatureError::SchemeNotBuilt { scheme });
    }
}

#[test]
fn allowed_schemes_default_is_ml_dsa_65_only_and_refuses_others() {
    let default_set = AllowedSchemes::default();
    assert_eq!(default_set, AllowedSchemes::ml_dsa_65_only());
    assert_eq!(default_set.default_scheme(), SignatureScheme::MlDsa65);
    assert_eq!(default_set.len(), 1);
    assert!(!default_set.is_empty());
    assert!(default_set.contains(SignatureScheme::MlDsa65));
    assert!(!default_set.contains(SignatureScheme::MlDsa87));
    assert!(!default_set.contains(SignatureScheme::SlhDsaSha2_256s));
    assert!(!default_set.contains(SignatureScheme::SlhDsaShake256s));
    assert_eq!(
        default_set.iter().collect::<Vec<_>>(),
        vec![SignatureScheme::MlDsa65]
    );
    assert_eq!(default_set.max_public_key_len(), 1_952);
    assert_eq!(default_set.max_signature_len(), 3_309);

    assert_eq!(default_set.parse("ML-DSA-65"), Ok(SignatureScheme::MlDsa65));

    for rejected in [
        "ML-DSA-87",
        "SLH-DSA-SHA2-256s",
        "SLH-DSA-SHAKE-256s",
        "Ed25519",
        "ml-dsa-65",
        "",
    ] {
        let err = default_set
            .parse(rejected)
            .expect_err("default set must refuse non-ML-DSA-65 scheme");
        assert_eq!(err.code(), UNSUPPORTED_SIGNATURE_ALGORITHM_CODE);
        assert_eq!(err.code(), "unsupported_signature_algorithm");
        assert_eq!(
            err,
            SignatureError::UnsupportedAlgorithm {
                algorithm_id: rejected.to_string(),
            }
        );
        assert_eq!(
            err.to_string(),
            format!("unsupported algorithm `{rejected}`")
        );
    }
}

#[test]
fn allowed_schemes_custom_sets_and_unbuilt_rejection() {
    let only_87 = AllowedSchemes::new(SignatureScheme::MlDsa87, &[]).expect("87-only set");
    assert_eq!(only_87.default_scheme(), SignatureScheme::MlDsa87);
    assert_eq!(only_87.len(), 1);
    assert_eq!(only_87.parse("ML-DSA-87"), Ok(SignatureScheme::MlDsa87));
    let err = only_87.parse("ML-DSA-65").expect_err("65 not in 87-only");
    assert_eq!(err.code(), UNSUPPORTED_SIGNATURE_ALGORITHM_CODE);
    assert_eq!(only_87.max_public_key_len(), 2_592);
    assert_eq!(only_87.max_signature_len(), 4_627);

    let both = AllowedSchemes::new(
        SignatureScheme::MlDsa87,
        &[SignatureScheme::MlDsa65, SignatureScheme::MlDsa87],
    )
    .expect("both set");
    assert_eq!(both.default_scheme(), SignatureScheme::MlDsa87);
    assert_eq!(both.len(), 2);
    assert_eq!(
        both.iter().collect::<Vec<_>>(),
        vec![SignatureScheme::MlDsa65, SignatureScheme::MlDsa87]
    );
    assert_eq!(both.parse("ML-DSA-65"), Ok(SignatureScheme::MlDsa65));
    assert_eq!(both.parse("ML-DSA-87"), Ok(SignatureScheme::MlDsa87));
    assert_eq!(both.max_public_key_len(), 2_592);
    assert_eq!(both.max_signature_len(), 4_627);

    for unbuilt in slh_candidates().into_iter().filter(|s| !s.is_built()) {
        assert_eq!(
            AllowedSchemes::new(unbuilt, &[]),
            Err(SignatureError::SchemeNotBuilt { scheme: unbuilt })
        );
        assert_eq!(
            AllowedSchemes::new(SignatureScheme::MlDsa87, &[unbuilt]),
            Err(SignatureError::SchemeNotBuilt { scheme: unbuilt })
        );
    }
}

#[test]
fn sign_and_verify_round_trip_per_built_scheme() {
    let message = b"postfiat multi-scheme signature round trip";
    let contexts: [&[u8]; 6] = [
        TX_SIGNATURE_CONTEXT,
        BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        BRIDGE_WITNESS_SIGNATURE_CONTEXT,
        ADMISSION_RECEIPT_SIGNATURE_CONTEXT,
        b"",
        &[0x7au8; MAX_SIGNATURE_CONTEXT_BYTES],
    ];

    for scheme in built_schemes() {
        let kp = keygen(scheme).expect("os rng keygen");
        assert_eq!(kp.scheme, scheme);
        assert_eq!(kp.public_key.len(), scheme.public_key_len());
        assert_eq!(kp.private_key.len(), scheme.private_key_len());
        validate_public_key(scheme, &kp.public_key).expect("public key validates");

        for context in contexts {
            let sig = sign(scheme, &kp.private_key, context, message).expect("hedged sign");
            assert_eq!(sig.len(), scheme.signature_len());
            verify(scheme, &kp.public_key, context, message, &sig).expect("hedged verify");
            if scheme == SignatureScheme::MlDsa65 {
                assert!(ml_dsa_65_verify_with_context(
                    &kp.public_key,
                    message,
                    &sig,
                    context
                ));
            }
        }

        let det_kp = keygen_from_seed(scheme, &[0x33u8; 32]).expect("seeded keygen");
        let sig_seed = [0x11u8; 32];
        let sig_a = sign_with_seed(
            scheme,
            &det_kp.private_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig_seed,
        )
        .expect("seeded sign a");
        let sig_b = sign_with_seed(
            scheme,
            &det_kp.private_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig_seed,
        )
        .expect("seeded sign b");
        assert_eq!(sig_a, sig_b);
        verify(
            scheme,
            &det_kp.public_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig_a,
        )
        .expect("seeded verify");

        // Domain separation: wrong context must fail.
        assert_eq!(
            verify(
                scheme,
                &det_kp.public_key,
                BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                message,
                &sig_a,
            ),
            Err(SignatureError::VerificationFailed { scheme })
        );

        // Message tampering must fail.
        assert_eq!(
            verify(
                scheme,
                &det_kp.public_key,
                TX_SIGNATURE_CONTEXT,
                b"tampered message",
                &sig_a,
            ),
            Err(SignatureError::VerificationFailed { scheme })
        );

        // Context exceeding FIPS 204 255-byte limit is rejected without panicking.
        let oversized_ctx = [0x55u8; MAX_SIGNATURE_CONTEXT_BYTES + 1];
        assert_eq!(
            sign(scheme, &det_kp.private_key, &oversized_ctx, message),
            Err(SignatureError::ContextTooLong {
                actual: MAX_SIGNATURE_CONTEXT_BYTES + 1,
            })
        );
        assert_eq!(
            verify(scheme, &det_kp.public_key, &oversized_ctx, message, &sig_a),
            Err(SignatureError::ContextTooLong {
                actual: MAX_SIGNATURE_CONTEXT_BYTES + 1,
            })
        );
    }
}

#[test]
fn wrong_length_keys_and_signatures_refused_without_panicking() {
    let message = b"length boundary test";
    for scheme in built_schemes() {
        let kp = keygen_from_seed(scheme, &[0x22u8; 32]).expect("keygen");
        let sig = sign_with_seed(
            scheme,
            &kp.private_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &[0u8; 32],
        )
        .expect("sign");

        let pk_len = scheme.public_key_len();
        for bad_len in [0usize, 1, 32, pk_len - 1, pk_len + 1, pk_len * 2] {
            let bad_pk = vec![0xabu8; bad_len];
            assert_eq!(
                verify(scheme, &bad_pk, TX_SIGNATURE_CONTEXT, message, &sig),
                Err(SignatureError::InvalidPublicKeyLength {
                    scheme,
                    expected: pk_len,
                    actual: bad_len,
                })
            );
            assert_eq!(
                validate_public_key(scheme, &bad_pk),
                Err(SignatureError::InvalidPublicKeyLength {
                    scheme,
                    expected: pk_len,
                    actual: bad_len,
                })
            );
        }

        let sig_len = scheme.signature_len();
        for bad_len in [0usize, 1, 64, sig_len - 1, sig_len + 1, sig_len * 2] {
            let bad_sig = vec![0xcdu8; bad_len];
            assert_eq!(
                verify(
                    scheme,
                    &kp.public_key,
                    TX_SIGNATURE_CONTEXT,
                    message,
                    &bad_sig
                ),
                Err(SignatureError::InvalidSignatureLength {
                    scheme,
                    expected: sig_len,
                    actual: bad_len,
                })
            );
        }

        let sk_len = scheme.private_key_len();
        for bad_len in [0usize, 1, sk_len - 1, sk_len + 1] {
            let bad_sk = vec![0xefu8; bad_len];
            assert_eq!(
                sign(scheme, &bad_sk, TX_SIGNATURE_CONTEXT, message),
                Err(SignatureError::InvalidPrivateKeyLength {
                    scheme,
                    expected: sk_len,
                    actual: bad_len,
                })
            );
            assert_eq!(
                sign_with_seed(scheme, &bad_sk, TX_SIGNATURE_CONTEXT, message, &[0u8; 32]),
                Err(SignatureError::InvalidPrivateKeyLength {
                    scheme,
                    expected: sk_len,
                    actual: bad_len,
                })
            );
        }

        // Exact-length garbage must never panic.
        for fill in [0x00u8, 0xffu8] {
            let garbage_pk = vec![fill; pk_len];
            let garbage_sig = vec![fill; sig_len];
            assert!(verify(
                scheme,
                &garbage_pk,
                TX_SIGNATURE_CONTEXT,
                message,
                &garbage_sig
            )
            .is_err());
            assert!(verify(
                scheme,
                &kp.public_key,
                TX_SIGNATURE_CONTEXT,
                message,
                &garbage_sig
            )
            .is_err());
        }
    }
}

#[test]
fn cross_scheme_confusion_refused_both_ways() {
    let seed = [0x77u8; 32];
    let message = b"cross-scheme confusion payload";
    let kp65 = keygen_from_seed(SignatureScheme::MlDsa65, &seed).expect("65 keygen");
    let kp87 = keygen_from_seed(SignatureScheme::MlDsa87, &seed).expect("87 keygen");
    let sig65 = sign_with_seed(
        SignatureScheme::MlDsa65,
        &kp65.private_key,
        TX_SIGNATURE_CONTEXT,
        message,
        &[0u8; 32],
    )
    .expect("65 sign");
    let sig87 = sign_with_seed(
        SignatureScheme::MlDsa87,
        &kp87.private_key,
        TX_SIGNATURE_CONTEXT,
        message,
        &[0u8; 32],
    )
    .expect("87 sign");

    // 65 key+sig presented as 87 -> refused.
    assert_eq!(
        verify(
            SignatureScheme::MlDsa87,
            &kp65.public_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig65
        ),
        Err(SignatureError::InvalidPublicKeyLength {
            scheme: SignatureScheme::MlDsa87,
            expected: ML_DSA_87_PUBLIC_KEY_BYTES,
            actual: kp65.public_key.len(),
        })
    );
    // 87 key+sig presented as 65 -> refused.
    assert_eq!(
        verify(
            SignatureScheme::MlDsa65,
            &kp87.public_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig87
        ),
        Err(SignatureError::InvalidPublicKeyLength {
            scheme: SignatureScheme::MlDsa65,
            expected: crate::ML_DSA_65_PUBLIC_KEY_BYTES,
            actual: kp87.public_key.len(),
        })
    );
    // Right-scheme key with wrong-scheme signature -> refused both ways.
    assert_eq!(
        verify(
            SignatureScheme::MlDsa87,
            &kp87.public_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig65
        ),
        Err(SignatureError::InvalidSignatureLength {
            scheme: SignatureScheme::MlDsa87,
            expected: ML_DSA_87_SIGNATURE_BYTES,
            actual: sig65.len(),
        })
    );
    assert_eq!(
        verify(
            SignatureScheme::MlDsa65,
            &kp65.public_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &sig87
        ),
        Err(SignatureError::InvalidSignatureLength {
            scheme: SignatureScheme::MlDsa65,
            expected: crate::ML_DSA_65_SIGNATURE_BYTES,
            actual: sig87.len(),
        })
    );

    // Truncated 87 material to 65 lengths -> verification fails.
    assert_eq!(
        verify(
            SignatureScheme::MlDsa65,
            &kp87.public_key[..SignatureScheme::MlDsa65.public_key_len()],
            TX_SIGNATURE_CONTEXT,
            message,
            &sig87[..SignatureScheme::MlDsa65.signature_len()],
        ),
        Err(SignatureError::VerificationFailed {
            scheme: SignatureScheme::MlDsa65,
        })
    );

    // Zero-padded 65 material to 87 lengths -> verification fails.
    let mut padded_pk65 = kp65.public_key.clone();
    padded_pk65.resize(SignatureScheme::MlDsa87.public_key_len(), 0);
    let mut padded_sig65 = sig65.clone();
    padded_sig65.resize(SignatureScheme::MlDsa87.signature_len(), 0);
    assert_eq!(
        verify(
            SignatureScheme::MlDsa87,
            &padded_pk65,
            TX_SIGNATURE_CONTEXT,
            message,
            &padded_sig65,
        ),
        Err(SignatureError::VerificationFailed {
            scheme: SignatureScheme::MlDsa87,
        })
    );
}

#[test]
fn acvp_keygen_known_answer_vectors_from_vendored_fips204() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../third_party/fips204/tests/nist_vectors/ML-DSA-keyGen-FIPS204/internalProjection.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let json: Value = serde_json::from_str(&raw).expect("parse keyGen ACVP JSON");

    let mut checked_65 = 0usize;
    let mut checked_87 = 0usize;

    for group in json["testGroups"].as_array().expect("testGroups array") {
        let param = group["parameterSet"].as_str().expect("parameterSet");
        let scheme = match param {
            "ML-DSA-65" => SignatureScheme::MlDsa65,
            "ML-DSA-87" => SignatureScheme::MlDsa87,
            _ => continue,
        };
        for tc in group["tests"].as_array().expect("tests array") {
            let seed_vec = hex_to_bytes(tc["seed"].as_str().expect("seed")).expect("seed hex");
            let seed: [u8; 32] = seed_vec.try_into().expect("32-byte seed");
            let pk_expected = hex_to_bytes(tc["pk"].as_str().expect("pk")).expect("pk hex");
            let sk_expected = hex_to_bytes(tc["sk"].as_str().expect("sk")).expect("sk hex");

            let kp = keygen_from_seed(scheme, &seed).expect("ACVP keygen_from_seed");
            assert_eq!(
                kp.public_key, pk_expected,
                "{param} tcId={} pk mismatch",
                tc["tcId"]
            );
            assert_eq!(
                kp.private_key.as_slice(),
                sk_expected.as_slice(),
                "{param} tcId={} sk mismatch",
                tc["tcId"]
            );
            match scheme {
                SignatureScheme::MlDsa65 => checked_65 += 1,
                SignatureScheme::MlDsa87 => checked_87 += 1,
                _ => unreachable!(),
            }
        }
    }

    assert_eq!(checked_65, 25, "expected 25 ML-DSA-65 ACVP keyGen vectors");
    assert_eq!(checked_87, 25, "expected 25 ML-DSA-87 ACVP keyGen vectors");
}

#[test]
fn acvp_external_pure_sigver_and_siggen_known_answer_vectors() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/acvp-ml-dsa-external-pure.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let json: Value = serde_json::from_str(&raw).expect("parse external pure ACVP JSON");

    let mut ver_65 = 0usize;
    let mut ver_87 = 0usize;
    for group in json["sigVer"].as_array().expect("sigVer array") {
        let param = group["parameterSet"].as_str().expect("parameterSet");
        let scheme = SignatureScheme::from_algorithm_id(param).expect("known parameterSet");
        for tc in group["tests"].as_array().expect("sigVer tests") {
            let pk = hex_to_bytes(tc["pk"].as_str().expect("pk")).expect("pk hex");
            let message = hex_to_bytes(tc["message"].as_str().expect("message")).expect("msg hex");
            let context = hex_to_bytes(tc["context"].as_str().expect("context")).expect("ctx hex");
            let signature =
                hex_to_bytes(tc["signature"].as_str().expect("signature")).expect("sig hex");
            let expected_pass = tc["testPassed"].as_bool().expect("testPassed");

            let result = verify(scheme, &pk, &context, &message, &signature);
            assert_eq!(
                result.is_ok(),
                expected_pass,
                "ACVP sigVer {param} tcId={} ({}) mismatch: got {result:?}",
                tc["tcId"],
                tc["reason"]
            );
            if !expected_pass {
                assert_eq!(result, Err(SignatureError::VerificationFailed { scheme }));
            }
            match scheme {
                SignatureScheme::MlDsa65 => ver_65 += 1,
                SignatureScheme::MlDsa87 => ver_87 += 1,
                _ => unreachable!(),
            }
        }
    }
    assert_eq!(
        ver_65, 15,
        "expected 15 ML-DSA-65 external pure sigVer vectors"
    );
    assert_eq!(
        ver_87, 15,
        "expected 15 ML-DSA-87 external pure sigVer vectors"
    );

    let mut gen_87 = 0usize;
    for group in json["sigGen"].as_array().expect("sigGen array") {
        let param = group["parameterSet"].as_str().expect("parameterSet");
        let scheme = SignatureScheme::from_algorithm_id(param).expect("known parameterSet");
        assert!(group["deterministic"].as_bool().unwrap_or(false));
        for tc in group["tests"].as_array().expect("sigGen tests") {
            let pk = hex_to_bytes(tc["pk"].as_str().expect("pk")).expect("pk hex");
            let sk = hex_to_bytes(tc["sk"].as_str().expect("sk")).expect("sk hex");
            let message = hex_to_bytes(tc["message"].as_str().expect("message")).expect("msg hex");
            let context = hex_to_bytes(tc["context"].as_str().expect("context")).expect("ctx hex");
            let expected_sig =
                hex_to_bytes(tc["signature"].as_str().expect("signature")).expect("sig hex");

            let actual_sig = sign_with_seed(scheme, &sk, &context, &message, &[0u8; 32])
                .expect("ACVP deterministic sign");
            assert_eq!(
                actual_sig, expected_sig,
                "ACVP sigGen {param} tcId={} signature mismatch",
                tc["tcId"]
            );
            verify(scheme, &pk, &context, &message, &actual_sig)
                .expect("ACVP sigGen signature verifies");
            if scheme == SignatureScheme::MlDsa87 {
                gen_87 += 1;
            }
        }
    }
    assert_eq!(
        gen_87, 5,
        "expected 5 ML-DSA-87 external pure sigGen vectors"
    );
}

#[test]
fn ml_dsa_matches_0_4_6_bytes_and_cross_verifies_with_registry() {
    use fips204_reference::traits::{KeyGen as _, Signer as _};
    use sha3::{Digest, Sha3_256};

    const MESSAGE: &[u8] = b"ML-DSA compatibility";
    const KEY_SEED: [u8; 32] = [7; 32];
    const SIGN_SEED: [u8; 32] = [9; 32];

    // Pin the fixed-width public key, private key and signature from crates.io
    // 0.4.6 without keeping the old library in the dependency graph.
    macro_rules! check {
        ($module:ident, $scheme:ident, $legacy_digest:literal) => {{
            let scheme = SignatureScheme::$scheme;
            let pair = keygen_from_seed(scheme, &KEY_SEED).expect("provider keygen");
            let signature = sign_with_seed(
                scheme,
                &pair.private_key,
                TX_SIGNATURE_CONTEXT,
                MESSAGE,
                &SIGN_SEED,
            )
            .expect("provider sign");
            let digest = Sha3_256::new()
                .chain_update(&pair.public_key)
                .chain_update(pair.private_key.as_slice())
                .chain_update(&signature)
                .finalize();
            assert_eq!(crate::bytes_to_hex(&digest), $legacy_digest);

            let (pk, sk) = fips204_reference::$module::KG::keygen_from_seed(&KEY_SEED);
            let reference = sk
                .try_sign_with_seed(&SIGN_SEED, MESSAGE, TX_SIGNATURE_CONTEXT)
                .expect("registry sign");
            assert!(pk.verify(
                MESSAGE,
                signature.as_slice().try_into().expect("signature length"),
                TX_SIGNATURE_CONTEXT
            ));
            let public_key = pk.into_bytes();
            verify(
                scheme,
                &public_key,
                TX_SIGNATURE_CONTEXT,
                MESSAGE,
                &reference,
            )
            .expect("provider verifies registry signature");
            assert_eq!(pair.public_key, public_key);
            assert!(pair.private_key.as_slice() == sk.into_bytes());
            assert_eq!(signature, reference);
        }};
    }

    check!(
        ml_dsa_65,
        MlDsa65,
        "fdce03ccf77a4e7b44f1bb5c684c01e893b8e4333c445b224b5505bb7c39576b"
    );
    check!(
        ml_dsa_87,
        MlDsa87,
        "b55aeadb64fbcb368637d419f17aac772c3253513d6db7986eb9bad8d6c2c9c5"
    );
}

#[test]
fn ml_dsa_87_verify_matches_upstream_fips204_reference() {
    fn reference_verify_87(pk: &[u8], msg: &[u8], sig: &[u8], ctx: &[u8]) -> bool {
        let Ok(pk): Result<[u8; reference_ml_dsa_87::PK_LEN], _> = pk.try_into() else {
            return false;
        };
        let Ok(sig): Result<[u8; reference_ml_dsa_87::SIG_LEN], _> = sig.try_into() else {
            return false;
        };
        let Ok(pk) = reference_ml_dsa_87::PublicKey::try_from_bytes(pk) else {
            return false;
        };
        pk.verify(msg, &sig, ctx)
    }

    for case in 0u8..8 {
        let mut seed = [0u8; 32];
        for (i, byte) in seed.iter_mut().enumerate() {
            *byte = case.wrapping_mul(31).wrapping_add(i as u8);
        }
        let kp = keygen_from_seed(SignatureScheme::MlDsa87, &seed).expect("keygen");
        let message = vec![case.wrapping_mul(13); (case as usize) * 23 + 5];
        let context = TX_SIGNATURE_CONTEXT;
        let sig = sign_with_seed(
            SignatureScheme::MlDsa87,
            &kp.private_key,
            context,
            &message,
            &[case; 32],
        )
        .expect("sign");

        assert!(reference_verify_87(&kp.public_key, &message, &sig, context));
        assert!(verify(
            SignatureScheme::MlDsa87,
            &kp.public_key,
            context,
            &message,
            &sig
        )
        .is_ok());

        let mut mutated = sig.clone();
        for idx in [0, 31, 63, 64, 1024, ML_DSA_87_SIGNATURE_BYTES - 1] {
            mutated[idx] ^= 1u8 << (case % 8);
            let oracle = reference_verify_87(&kp.public_key, &message, &mutated, context);
            let actual = verify(
                SignatureScheme::MlDsa87,
                &kp.public_key,
                context,
                &message,
                &mutated,
            )
            .is_ok();
            assert_eq!(actual, oracle, "case {case} idx {idx} mismatch");
            mutated[idx] ^= 1u8 << (case % 8);
        }
    }
}

#[test]
fn ml_dsa_65_and_87_median_verify_time() {
    const WARMUP: usize = 10;
    const RUNS: usize = 201;

    let message = b"postfiat-l1-v2 transfer verify benchmark payload (representative 417-byte transfer signing text padded to typical length for steady timing measurements across ML-DSA-65 and ML-DSA-87 verification paths)";

    let measure = |scheme: SignatureScheme| -> (Duration, Duration, Duration) {
        let kp = keygen_from_seed(scheme, &[0x5au8; 32]).expect("keygen");
        let sig = sign_with_seed(
            scheme,
            &kp.private_key,
            TX_SIGNATURE_CONTEXT,
            message,
            &[0xa5u8; 32],
        )
        .expect("sign");

        for _ in 0..WARMUP {
            let ok = verify(
                scheme,
                black_box(&kp.public_key),
                black_box(TX_SIGNATURE_CONTEXT),
                black_box(message),
                black_box(&sig),
            );
            assert!(ok.is_ok());
        }

        let mut samples = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let start = Instant::now();
            let ok = verify(
                scheme,
                black_box(&kp.public_key),
                black_box(TX_SIGNATURE_CONTEXT),
                black_box(message),
                black_box(&sig),
            );
            let elapsed = start.elapsed();
            assert!(ok.is_ok());
            samples.push(elapsed);
        }
        samples.sort_unstable();
        (samples[0], samples[RUNS / 2], samples[(RUNS * 95) / 100])
    };

    let (min65, med65, p95_65) = measure(SignatureScheme::MlDsa65);
    let (min87, med87, p95_87) = measure(SignatureScheme::MlDsa87);
    let ratio = med87.as_secs_f64() / med65.as_secs_f64();

    println!(
        "verify_bench runs={RUNS} warmup={WARMUP} \
         ML-DSA-65: median={:.1}us min={:.1}us p95={:.1}us | \
         ML-DSA-87: median={:.1}us min={:.1}us p95={:.1}us | \
         ratio(87/65)={ratio:.2}x",
        med65.as_secs_f64() * 1e6,
        min65.as_secs_f64() * 1e6,
        p95_65.as_secs_f64() * 1e6,
        med87.as_secs_f64() * 1e6,
        min87.as_secs_f64() * 1e6,
        p95_87.as_secs_f64() * 1e6,
    );
}

#[cfg(feature = "slh-sha2")]
fn acvp_slh_vectors() -> Value {
    serde_json::from_str(include_str!(
        "../../tests/fixtures/acvp-slh-dsa-external-pure.json"
    ))
    .unwrap()
}

#[cfg(feature = "slh-sha2")]
#[test]
fn slh_pure_verification_matches_all_nist_external_256s_cases() {
    let vectors = acvp_slh_vectors();
    let cases = vectors["cases"].as_array().unwrap();
    for scheme in slh_candidates().into_iter().filter(|s| s.is_built()) {
        let group: Vec<_> = cases
            .iter()
            .filter(|c| c["scheme"] == scheme.algorithm_id())
            .collect();
        assert_eq!(group.len(), 14);
        for case in group {
            let bytes = |field: &str| hex_to_bytes(case[field].as_str().unwrap()).unwrap();
            let sig = bytes("signature");
            let expected = if case["testPassed"].as_bool().unwrap() {
                Ok(())
            } else if sig.len() != scheme.signature_len() {
                Err(SignatureError::InvalidSignatureLength {
                    scheme,
                    expected: scheme.signature_len(),
                    actual: sig.len(),
                })
            } else {
                Err(SignatureError::VerificationFailed { scheme })
            };
            assert_eq!(
                verify(
                    scheme,
                    &bytes("pk"),
                    &bytes("context"),
                    &bytes("message"),
                    &sig
                ),
                expected,
                "tcId {}",
                case["tcId"]
            );
        }
    }
}

#[cfg(feature = "slh-sha2")]
#[test]
fn slh_keygen_matches_all_nist_256s_cases() {
    let vectors = acvp_slh_vectors();
    let cases = vectors["keyGenCases"].as_array().expect("keyGen vectors");
    for scheme in slh_candidates().into_iter().filter(|s| s.is_built()) {
        let group: Vec<_> = cases
            .iter()
            .filter(|c| c["scheme"] == scheme.algorithm_id())
            .collect();
        assert_eq!(group.len(), 10);
        for case in group {
            let bytes = |field: &str| hex_to_bytes(case[field].as_str().unwrap()).unwrap();
            let seed = |field: &str| <[u8; 32]>::try_from(bytes(field)).unwrap();
            let (a, b, c) = (seed("skSeed"), seed("skPrf"), seed("pkSeed"));
            let (pk, sk) = match scheme {
                SignatureScheme::SlhDsaSha2_256s => {
                    let mut seeds = [0; 96];
                    seeds[..32].copy_from_slice(&a);
                    seeds[32..64].copy_from_slice(&b);
                    seeds[64..].copy_from_slice(&c);
                    let key = root_key_from_seeds(&seeds);
                    (key.public_key, key.private_key.to_vec())
                }
                #[cfg(feature = "experimental-slh")]
                SignatureScheme::SlhDsaShake256s => {
                    use fips205::traits::{KeyGen, SerDes};
                    let (pk, sk) = fips205::slh_dsa_shake_256s::KG::keygen_from_seed(&a, &b, &c);
                    (pk.into_bytes().to_vec(), sk.into_bytes().to_vec())
                }
                _ => unreachable!(),
            };
            assert_eq!(pk.as_slice(), bytes("pk"), "tcId {}", case["tcId"]);
            assert_eq!(sk.as_slice(), bytes("sk"), "tcId {}", case["tcId"]);
        }
    }
}

#[cfg(feature = "slh-sha2")]
#[test]
fn slh_hedged_signatures_bind_message_context_and_scheme() {
    let message = b"synthetic transfer";
    for scheme in slh_candidates().into_iter().filter(|s| s.is_built()) {
        assert_eq!(
            AllowedSchemes::default().parse(scheme.algorithm_id()),
            Err(SignatureError::UnsupportedAlgorithm {
                algorithm_id: scheme.algorithm_id().into()
            })
        );
        let allowed = AllowedSchemes::new(SignatureScheme::MlDsa87, &[scheme]).unwrap();
        assert_eq!(allowed.parse(scheme.algorithm_id()), Ok(scheme));
        let pair = keygen(scheme).unwrap();
        assert!(
            matches!(keygen_from_seed(scheme, &[0; 32]), Err(SignatureError::KeyGenerationFailed { scheme: s, .. }) if s == scheme)
        );
        assert_eq!(
            sign_with_seed(
                scheme,
                &pair.private_key,
                TX_SIGNATURE_CONTEXT,
                message,
                &[0; 32]
            ),
            Err(SignatureError::SigningFailed {
                scheme,
                reason: "seeded signing is ML-DSA only"
            })
        );
        validate_public_key(scheme, &pair.public_key).unwrap();
        let first = sign(scheme, &pair.private_key, TX_SIGNATURE_CONTEXT, message).unwrap();
        let second = sign(scheme, &pair.private_key, TX_SIGNATURE_CONTEXT, message).unwrap();
        assert_ne!(first, second);
        for sig in [&first, &second] {
            assert_eq!(sig.len(), 29_792);
            verify(scheme, &pair.public_key, TX_SIGNATURE_CONTEXT, message, sig).unwrap();
        }
        for (ctx, msg) in [
            (BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, message.as_slice()),
            (TX_SIGNATURE_CONTEXT, b"other".as_slice()),
        ] {
            assert_eq!(
                verify(scheme, &pair.public_key, ctx, msg, &first),
                Err(SignatureError::VerificationFailed { scheme })
            );
        }
        for other in slh_candidates()
            .into_iter()
            .filter(|s| *s != scheme && s.is_built())
        {
            assert_eq!(
                verify(
                    other,
                    &pair.public_key,
                    TX_SIGNATURE_CONTEXT,
                    message,
                    &first
                ),
                Err(SignatureError::VerificationFailed { scheme: other })
            );
        }
        assert_eq!(
            sign(scheme, &pair.private_key, &[1; 256], message),
            Err(SignatureError::ContextTooLong { actual: 256 })
        );
        assert_eq!(
            verify(scheme, &pair.public_key, &[1; 256], message, &first),
            Err(SignatureError::ContextTooLong { actual: 256 })
        );

        // Preserve the original bytes for the trailing-byte cases.
        for actual in [0, 63, 65] {
            let mut pk = pair.public_key.clone();
            pk.resize(actual, 0);
            let expected = SignatureError::InvalidPublicKeyLength {
                scheme,
                expected: 64,
                actual,
            };
            assert_eq!(validate_public_key(scheme, &pk), Err(expected.clone()));
            assert_eq!(
                verify(scheme, &pk, TX_SIGNATURE_CONTEXT, message, &first),
                Err(expected)
            );
        }
        for actual in [0, 29_791, 29_793] {
            let mut sig = first.clone();
            sig.resize(actual, 0);
            assert_eq!(
                verify(
                    scheme,
                    &pair.public_key,
                    TX_SIGNATURE_CONTEXT,
                    message,
                    &sig
                ),
                Err(SignatureError::InvalidSignatureLength {
                    scheme,
                    expected: 29_792,
                    actual
                })
            );
        }
        for actual in [0, 127, 129] {
            let mut sk = pair.private_key.clone();
            sk.resize(actual, 0);
            assert_eq!(
                sign(scheme, &sk, TX_SIGNATURE_CONTEXT, message),
                Err(SignatureError::InvalidPrivateKeyLength {
                    scheme,
                    expected: 128,
                    actual
                })
            );
        }
    }
}
