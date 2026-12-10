use super::*;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

fn vectors() -> Vec<Value> {
    serde_json::from_str::<Value>(include_str!(
        "../../../docs/specs/vectors/validator-two-key-receipt-v1.json"
    ))
    .unwrap()["vectors"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn validator_receipt_shared_vectors() {
    for vector in vectors() {
        let receipt_json = vector["receipt_json"]
            .as_str()
            .map(|raw| raw.as_bytes().to_vec())
            .unwrap_or_else(|| serde_json::to_vec(&vector["receipt"]).unwrap());
        let result = check_json(
            &receipt_json,
            vector["expected_chain_id"].as_str().unwrap(),
            vector["expected_old_public_key"].as_str().unwrap(),
            vector["expected_genesis_round_id"].as_str().unwrap(),
            vector["deadline_close_time"].as_u64(),
        );
        let actual = match result {
            Ok(report) => {
                assert!(report.accepted);
                let receipt: Receipt = serde_json::from_slice(&receipt_json).unwrap();
                assert_eq!(
                    receipt.body.signing_message().unwrap(),
                    vector["signing_message"].as_str().unwrap()
                );
                assert_eq!(
                    report.identity_receipt_digest,
                    vector["identity_receipt_digest"].as_str().unwrap()
                );
                "accepted".to_string()
            }
            Err(reason) => reason,
        };
        assert_eq!(
            actual,
            vector["expected"].as_str().unwrap(),
            "{}",
            vector["name"]
        );
    }
}

#[test]
fn validator_receipt_rejects_duplicate_fields_trailing_json_and_oversize() {
    let vector = &vectors()[0];
    let text = serde_json::to_string(&vector["receipt"]).unwrap();
    let chain = vector["expected_chain_id"].as_str().unwrap();
    let old = vector["expected_old_public_key"].as_str().unwrap();
    for bad in [
        text.replacen("{", "{\"schema\":\"duplicate\",", 1),
        format!("{text} {{}}"),
        " ".repeat(MAX_RECEIPT_BYTES + 1),
    ] {
        assert!(check_json(bad.as_bytes(), chain, old, "test-round-1", None).is_err());
    }
}

#[test]
fn validator_receipt_old_key_decoder_rejects_token_checksum_and_weak_points() {
    let old = vectors()[0]["expected_old_public_key"]
        .as_str()
        .unwrap()
        .to_owned();
    let raw = decode_old_master(&old).unwrap();
    let mut payload = vec![0]; // XRPL account token, not node-public
    payload.extend(raw);
    assert!(decode_old_master(&encode_token(&payload)).is_err());
    let mut invalid = old.into_bytes();
    let last = invalid.last_mut().unwrap();
    *last = if *last == b'r' { b'p' } else { b'r' };
    assert!(decode_old_master(std::str::from_utf8(&invalid).unwrap()).is_err());
    let mut weak = vec![28, 0xed];
    weak.extend([0; 32]);
    assert!(decode_old_master(&encode_token(&weak)).is_err());
}

fn encode_token(payload: &[u8]) -> String {
    let mut bytes = payload.to_vec();
    bytes.extend(&Sha256::digest(Sha256::digest(payload))[..4]);
    bs58::encode(bytes)
        .with_alphabet(bs58::Alphabet::RIPPLE)
        .into_string()
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "validator-receipt-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validator_receipt_make_check_with_fresh_keys_and_no_clobber() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    let key = postfiat_crypto_provider::ml_dsa_65_keygen().unwrap();
    let old = SigningKey::from_bytes(&rand::random());
    let mut raw = vec![28, 0xed];
    raw.extend(old.verifying_key().to_bytes());
    let mut body: Body = serde_json::from_value(vectors()[0]["receipt"]["body"].clone()).unwrap();
    body.old_master_public_key = encode_token(&raw);
    body.new_mldsa_public_key_hex = bytes_to_hex(&key.public_key);
    let body_path = dir.path("body.json");
    let key_path = dir.path("new-key.json");
    let sig_path = dir.path("old-signature.txt");
    let out_path = dir.path("receipt.json");
    std::fs::write(&body_path, serde_json::to_vec(&body).unwrap()).unwrap();
    let mut key_json = zeroize::Zeroizing::new(serde_json::to_vec(&json!({"validators":[{
        "node_id":"test-validator", "algorithm_id":"ML-DSA-65",
        "public_key_hex":bytes_to_hex(&key.public_key), "private_key_hex":bytes_to_hex(&key.private_key)
    }]})).unwrap());
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&key_path)
        .unwrap();
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .unwrap();
    file.write_all(&key_json).unwrap();
    key_json.zeroize();
    let args = |items: &[&str]| items.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    let message = run_cli(
        "validator-receipt-make",
        &args(&["--body-file", &body_path, "--print-signing-message"]),
    )
    .unwrap();
    std::fs::write(
        &sig_path,
        format!(
            "{}\n\n",
            bytes_to_hex(&old.sign(message.as_bytes()).to_bytes()).to_uppercase()
        ),
    )
    .unwrap();
    let make = args(&[
        "--body-file",
        &body_path,
        "--new-key-file",
        &key_path,
        "--validator-id",
        "test-validator",
        "--old-signature-file",
        &sig_path,
        "--out",
        &out_path,
    ]);
    run_cli("validator-receipt-make", &make).unwrap();
    let check = args(&[
        "--receipt-file",
        &out_path,
        "--expected-chain-id",
        &body.chain_id,
        "--expected-old-public-key",
        &body.old_master_public_key,
        "--expected-genesis-round-id",
        &body.genesis_round_id,
    ]);
    let report: Value =
        serde_json::from_str(&run_cli("validator-receipt-check", &check).unwrap()).unwrap();
    assert_eq!(report["accepted"], true);
    let original = std::fs::read(&out_path).unwrap();
    assert!(run_cli("validator-receipt-make", &make)
        .unwrap_err()
        .contains("output_exists"));
    assert_eq!(std::fs::read(&out_path).unwrap(), original);
    std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        run_cli("validator-receipt-make", &make).unwrap_err(),
        "new_key_file_not_private"
    );
    std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::rename(&key_path, dir.path("actual-key.json")).unwrap();
    std::os::unix::fs::symlink(dir.path("actual-key.json"), &key_path).unwrap();
    assert_eq!(
        run_cli("validator-receipt-make", &make).unwrap_err(),
        "new_key_file_unreadable"
    );
    std::fs::write(&sig_path, "00".repeat(64)).unwrap();
    std::fs::remove_file(&key_path).unwrap();
    assert_eq!(
        run_cli("validator-receipt-make", &make).unwrap_err(),
        "invalid_old_signature"
    );
}

#[test]
fn validator_receipt_old_signature_encoding_is_strict() {
    let receipt: Receipt = serde_json::from_value(vectors()[1]["receipt"].clone()).unwrap();
    let message = receipt.body.signing_message().unwrap();
    let bytes = hex_to_bytes(&receipt.old_signature_hex).unwrap();
    let sig = EcdsaSignature::from_der(&bytes).unwrap();
    let high_s = EcdsaSignature::from_scalars(sig.r().to_bytes(), (-*sig.s()).to_bytes()).unwrap();
    for bad in [
        format!("{}00", receipt.old_signature_hex),
        format!("0x{}", receipt.old_signature_hex),
        bytes_to_hex(high_s.to_der().as_bytes()),
        String::new(),
    ] {
        assert_eq!(
            verify_old(&receipt.body, message.as_bytes(), &bad).unwrap_err(),
            "invalid_old_signature"
        );
    }
    // Case of hex output is not signed content.
    verify_old(
        &receipt.body,
        message.as_bytes(),
        &receipt.old_signature_hex.to_lowercase(),
    )
    .unwrap();
}

fn check_flags(dir: &Temp) -> Vec<String> {
    let vector = &vectors()[0];
    let path = dir.path("receipt.json");
    std::fs::write(&path, serde_json::to_vec(&vector["receipt"]).unwrap()).unwrap();
    vec![
        "--receipt-file".into(),
        path,
        "--expected-chain-id".into(),
        vector["expected_chain_id"].as_str().unwrap().into(),
        "--expected-old-public-key".into(),
        vector["expected_old_public_key"].as_str().unwrap().into(),
    ]
}

#[test]
fn validator_receipt_check_requires_round() {
    let dir = Temp::new();
    assert_eq!(
        run_cli("validator-receipt-check", &check_flags(&dir)).unwrap_err(),
        "missing --expected-genesis-round-id"
    );
}

#[test]
fn validator_receipt_check_round_and_deadline_policy() {
    let dir = Temp::new();
    let mut flags = check_flags(&dir);
    flags.extend(["--expected-genesis-round-id".into(), "another-round".into()]);
    assert_eq!(
        run_cli("validator-receipt-check", &flags).unwrap_err(),
        "genesis_round_id_mismatch"
    );
    *flags.last_mut().unwrap() = "test-round-1".into();
    assert!(run_cli("validator-receipt-check", &flags).is_ok());
    let expiry = vectors()[0]["receipt"]["body"]["expiry_close_time"]
        .as_u64()
        .unwrap();
    for (deadline, expected) in [
        ((expiry - 1).to_string(), None),
        (expiry.to_string(), Some("receipt_expired")),
        ((expiry + 1).to_string(), Some("receipt_expired")),
        ("18446744073709551615".into(), Some("receipt_expired")),
        ("1.0".into(), Some("invalid_deadline_close_time")),
        ("-1".into(), Some("invalid_deadline_close_time")),
        ("+1".into(), Some("invalid_deadline_close_time")),
    ] {
        let mut args = flags.clone();
        args.extend(["--deadline-close-time".into(), deadline]);
        let result = run_cli("validator-receipt-check", &args);
        match expected {
            Some(reason) => assert_eq!(result.unwrap_err(), reason),
            None => assert!(result.is_ok()),
        }
    }
}

#[test]
fn validator_receipt_report_contains_every_signed_field() {
    let dir = Temp::new();
    let mut flags = check_flags(&dir);
    flags.extend(["--expected-genesis-round-id".into(), "test-round-1".into()]);
    let report: Value =
        serde_json::from_str(&run_cli("validator-receipt-check", &flags).unwrap()).unwrap();
    for (field, value) in vectors()[0]["receipt"]["body"].as_object().unwrap() {
        assert_eq!(&report[field], value, "{field}");
    }
}

#[test]
fn validator_receipt_cli_flags_are_closed() {
    for flags in [
        vec!["--unknown"],
        vec!["--body-file", "a", "--body-file", "b"],
        vec!["--body-file"],
    ] {
        assert!(run_cli(
            "validator-receipt-make",
            &flags.into_iter().map(str::to_owned).collect::<Vec<_>>()
        )
        .is_err());
    }
}
