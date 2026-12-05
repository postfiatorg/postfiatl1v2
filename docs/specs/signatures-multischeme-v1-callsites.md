# Multi-Scheme Signatures v1: Remaining Hard-Coded Call Sites

Checked inventory of every remaining production call site in `postfiatl1v2` that hard-codes `ML-DSA-65`, an ML-DSA-65 key or signature length, or a transfer/FastPay size cap. Line numbers are checked directly against this branch (`sig/scheme-registry`).

## Scope and what is already converted

- **Converted in this slice (not counted below):**
  - `crates/execution/src/entrypoints.rs`: `execute_transfer_checked` (dispatches through `AllowedSchemes::parse` and `signature::verify` with `TX_SIGNATURE_CONTEXT`; exposed via `execute_transfer_with_allowed_schemes`, with `execute_transfer` and `execute_transfer_with_compatibility` using `AllowedSchemes::default()`).
  - `crates/types/src/transactions_mempool_receipts.rs`: `SignedTransfer::validate` / `SignedTransfer::validate_with_allowed_schemes` (uses `transfer_public_key_hex_cap` and `transfer_signature_hex_cap` in `crates/types/src/core_chain.rs`).
- **Excluded from counts:**
  - `crates/crypto_provider/src/{lib.rs,signature.rs,address.rs}` (the registry and legacy ML-DSA-65 functions kept for unconverted callers).
  - Test modules (`#[cfg(test)]`, `*_tests.rs`, `tests/`, `test_*.py`, `test_*.js`, `*.test.js`, `*_test.go`), fuzz/benchmark/simulation harnesses (`crates/bench_harness/`, `crates/fuzz_harness/`, `crates/fastpay-prototype/`, `crates/cobalt_e2_harness/`, `crates/cobalt_e3_harness/`, `crates/node/src/bin/`, `ops/withdraw/`, `benchmarks/`), generated WASM bundles (`wallet-web/src/wasm/`, `wallet-extension/wasm/`), `third_party/`, `docs/`, `formal/`, and non-ML-DSA cryptography (RedPallas, secp256k1, Ed25519, Nitro).
  - Comments, docstrings, imports, and standalone error-message continuation lines.

## Summary by area

| Area | Remaining sites | Files | Breakdown (scheme / length / hex cap / frame cap) |
| --- | ---: | ---: | --- |
| accounts | 63 | 12 | 27 scheme, 21 length, 15 hex cap |
| consensus votes | 135 | 28 | 117 scheme, 18 length |
| governance | 68 | 11 | 66 scheme, 2 length |
| fast payments | 86 | 20 | 56 scheme, 19 length, 4 hex cap, 7 frame cap |
| proof guests | 73 | 14 | 29 scheme, 44 length |
| wallet | 200 | 19 | 168 scheme, 32 length |
| python | 42 | 14 | 29 scheme, 13 length |
| **Total** | **667** | **113** | — |

## accounts (63)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/execution/src/entrypoints.rs:606` | `execute_payment_v2_checked` | scheme | `if payment.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:664` | `execute_payment_v2_checked` | scheme | `if !ml_dsa_65_verify(&public_key, &payment.unsigned.signing_bytes(), &signature) {` |
| `crates/execution/src/entrypoints.rs:1078` | `execute_asset_transaction_with_checked_preimage` | scheme | `if transaction.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:1115` | `execute_asset_transaction_with_checked_preimage` | scheme | `if !ml_dsa_65_verify(&public_key, signing_bytes, &signature) {` |
| `crates/execution/src/entrypoints.rs:1409` | `execute_atomic_swap_transaction_with_compatibility` | scheme | `if transaction.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:1560` | `prepare_atomic_swap_owner` | scheme | `if authorization.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:1576` | `prepare_atomic_swap_owner` | scheme | `if !ml_dsa_65_verify(&public_key, signing_bytes, &signature) {` |
| `crates/execution/src/entrypoints.rs:1838` | `execute_escrow_transaction_inner` | scheme | `if transaction.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:1875` | `execute_escrow_transaction_inner` | scheme | `if !ml_dsa_65_verify(` |
| `crates/execution/src/entrypoints.rs:2085` | `execute_nft_transaction_inner` | scheme | `if transaction.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:2122` | `execute_nft_transaction_inner` | scheme | `if !ml_dsa_65_verify(` |
| `crates/execution/src/entrypoints.rs:2345` | `execute_offer_transaction_with_compatibility` | scheme | `if transaction.unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/execution/src/entrypoints.rs:2382` | `execute_offer_transaction_with_compatibility` | scheme | `if !ml_dsa_65_verify(` |
| `crates/execution/src/nav_vault_asset_execution.rs:1857` | `verify_vault_bridge_withdrawal_attestation_signature` | scheme | `if !ml_dsa_65_verify(` |
| `crates/execution/src/rejected_fee_claim.rs:116` | `single_signer_fee_claim_debit` | scheme | `\|\| claim.signature_algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/execution/src/rejected_fee_claim.rs:124` | `single_signer_fee_claim_debit` | scheme | `\|\| !ml_dsa_65_verify(&public_key, claim.signing_bytes, &signature)` |
| `crates/execution/src/rejected_fee_claim.rs:492` | `claim_rejected_atomic_swap_fee` | scheme | `\|\| unsigned.signature_algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/atomic_swap_rpc.rs:107` | `atomic_swap_quote_placeholder` | length | `let placeholder_public_key = "00".repeat(ML_DSA_65_PUBLIC_KEY_BYTES);` |
| `crates/node/src/atomic_swap_rpc.rs:108` | `atomic_swap_quote_placeholder` | length | `let placeholder_signature = "00".repeat(ML_DSA_65_SIGNATURE_BYTES);` |
| `crates/node/src/atomic_swap_rpc.rs:112` | `atomic_swap_quote_placeholder` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/atomic_swap_rpc.rs:118` | `atomic_swap_quote_placeholder` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/atomic_swap_rpc.rs:248` | `atomic_swap_fee_quote` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/privacy_binius/src/lib.rs:85` | `verify_l1_abortable` | scheme | `\|\| !postfiat_crypto_provider::ml_dsa_65_verify(` |
| `crates/privacy_binius/src/lib.rs:144` | `sign_l1_shield` | scheme | `let signature = postfiat_crypto_provider::ml_dsa_65_sign(private_key, &msg)` |
| `crates/types/src/account_owned_asset_types.rs:2823` | `VaultBridgeWithdrawalExecutionAttestation::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/core_chain.rs:281` | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN` | hex cap | `pub const MAX_TRANSFER_PUBLIC_KEY_HEX_LEN: usize = 4096;` |
| `crates/types/src/core_chain.rs:282` | `MAX_TRANSFER_SIGNATURE_HEX_LEN` | hex cap | `pub const MAX_TRANSFER_SIGNATURE_HEX_LEN: usize = 8192;` |
| `crates/types/src/genesis_registry.rs:61` | `GENESIS_MLDSA65_PUBLIC_KEY_LEN` | length | `pub const GENESIS_MLDSA65_PUBLIC_KEY_LEN: usize = 1952;` |
| `crates/types/src/genesis_registry.rs:664` | `ProposedGenesisEntryV1::validate` | length | `if self.mldsa_public_key.len() != GENESIS_MLDSA65_PUBLIC_KEY_LEN {` |
| `crates/types/src/genesis_registry.rs:721` | `ProposedGenesisEntryV1::decode_from` | length | `if raw.len() != GENESIS_MLDSA65_PUBLIC_KEY_LEN {` |
| `crates/types/src/genesis_registry.rs:912` | `GenesisIdentityReceiptBodyV1::validate` | length | `if self.mldsa_public_key.len() != GENESIS_MLDSA65_PUBLIC_KEY_LEN {` |
| `crates/types/src/genesis_registry.rs:975` | `GenesisIdentityReceiptBodyV1::decode_canonical` | length | `if raw.len() != GENESIS_MLDSA65_PUBLIC_KEY_LEN {` |
| `crates/types/src/pq_payment.rs:12` | `UNSIGNED_HEADER_LEN` | length | `pub const UNSIGNED_HEADER_LEN: usize = ENVELOPES_END + 2 * PUBLIC_KEY_BYTES; // 7,548` |
| `crates/types/src/pq_payment.rs:13` | `INNER_PREFIX` | length | `pub const INNER_PREFIX: usize = UNSIGNED_HEADER_LEN + 2 * SIGNATURE_BYTES + 4; // 14,170` |
| `crates/types/src/pq_payment.rs:15` | `PUBLIC_KEY_BYTES` | length | `pub const PUBLIC_KEY_BYTES: usize = 1952;` |
| `crates/types/src/pq_payment.rs:16` | `SIGNATURE_BYTES` | length | `pub const SIGNATURE_BYTES: usize = 3309;` |
| `crates/types/src/pq_payment.rs:18` | `ACCOUNT_FIELDS` | length | `const ACCOUNT_FIELDS: usize = 20 + 8 + PUBLIC_KEY_BYTES;` |
| `crates/types/src/pq_payment.rs:66` | `Account` | length | `pub public_key: Box<[u8; PUBLIC_KEY_BYTES]>,` |
| `crates/types/src/pq_payment.rs:128` | `PqPayment::encode` | length | `signature: Option<&[u8; SIGNATURE_BYTES]>,` |
| `crates/types/src/pq_payment.rs:157` | `PqPayment::parts` | length | `pub fn parts(&self) -> Result<(Terms, Option<&[u8; SIGNATURE_BYTES]>, &[u8]), &'static str> {` |
| `crates/types/src/pq_payment.rs:184` | `PqPayment::parts` | length | `if rest.len() < ACCOUNT_FIELDS + SIGNATURE_BYTES {` |
| `crates/types/src/pq_payment.rs:193` | `PqPayment::parts` | length | `let signature = rest[ACCOUNT_FIELDS..ACCOUNT_FIELDS + SIGNATURE_BYTES]` |
| `crates/types/src/pq_payment.rs:196` | `PqPayment::parts` | length | `rest = &rest[ACCOUNT_FIELDS + SIGNATURE_BYTES..];` |
| `crates/types/src/pq_payment.rs:208` | `PqPayment::parts` | length | `if !(INNER_PREFIX..=INNER_LIMIT).contains(&rest.len()) \|\| &rest[..8] != b"PFSH03\0\0" {` |
| `crates/types/src/pq_payment.rs:230` | `PqPayment::parts` | length | `u32::from_le_bytes(rest[INNER_PREFIX - 4..INNER_PREFIX].try_into().unwrap()) as usize;` |
| `crates/types/src/pq_payment.rs:231` | `PqPayment::parts` | length | `if proof_len != rest.len() - INNER_PREFIX \|\| proof_len == 0 {` |
| `crates/types/src/transactions_mempool_receipts.rs:240` | `SignedPaymentV2::validate` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:245` | `SignedPaymentV2::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:4688` | `SignedAssetTransaction::validate_with_legacy_vault_bridge_consume_supply_operator` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:4693` | `SignedAssetTransaction::validate_with_legacy_vault_bridge_consume_supply_operator` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:4850` | `AtomicSwapAuthorization::validate` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:4855` | `AtomicSwapAuthorization::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5156` | `SignedEscrowTransaction::validate` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5161` | `SignedEscrowTransaction::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5454` | `SignedNftTransaction::validate` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5459` | `SignedNftTransaction::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5709` | `SignedOfferTransaction::validate` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/transactions_mempool_receipts.rs:5714` | `SignedOfferTransaction::validate` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `proto/postfiat/message/v1/message.proto:90` | `SignatureAlgorithm` | scheme | `SIGNATURE_ALGORITHM_ML_DSA_65 = 1;` |
| `tools/b23-nav-canary/src/bin/b24-ready-native-copy.rs:48` | `main` | scheme | `let key = ml_dsa_65_keygen()?;` |
| `tools/b23-nav-canary/src/bin/b24-ready-native-copy.rs:104` | `main` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.into(), source: test_owner.clone(), fee: 1000,` |
| `tools/b23-nav-canary/src/bin/b24-ready-native-copy.rs:109` | `main` | scheme | `signature_hex: bytes_to_hex(&ml_dsa_65_sign(&key.private_key, &unsigned.signing_bytes())?),` |
| `tools/b23-nav-canary/src/bin/b24-ready-native-copy.rs:110` | `main` | scheme | `public_key_hex: bytes_to_hex(&key.public_key), algorithm_id: ML_DSA_65_ALGORITHM.into(), unsigned,` |

## consensus votes (135)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/bridge/src/ethereum_checkpoint.rs:48` | `verify_ethereum_checkpoint_certificate` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/bridge/src/lib.rs:984` | `validate_witness_attestation` | scheme | `if attestation.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/bridge/src/lib.rs:1032` | `validate_witness_attestation` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/consensus_cobalt/src/core_types.rs:440` | `CobaltSignatureCommittee::uniform_from_trust_view` | scheme | `ml_dsa_65_validate_key_bytes("Cobalt committee public key", public_key)?;` |
| `crates/consensus_cobalt/src/core_types.rs:463` | `CobaltSignatureCommittee::insert` | scheme | `ml_dsa_65_validate_key_bytes("Cobalt committee public key", public_key)?;` |
| `crates/consensus_cobalt/src/core_types.rs:490` | `CobaltSignatureCommittee::from_registry_entries` | scheme | `if entry.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/consensus_cobalt/src/core_types.rs:519` | `ml_dsa_65_validate_key_bytes` | scheme | `postfiat_crypto_provider::ml_dsa_65_validate_public_key(public_key)` |
| `crates/consensus_cobalt/src/core_types.rs:540` | `verify_cobalt_message_signature` | scheme | `if !ml_dsa_65_verify_with_context(public_key, payload, &signature, context) {` |
| `crates/consensus_cobalt/src/rbc_abba_mvba.rs:222` | `sign_cobalt_payload` | scheme | `postfiat_crypto_provider::ml_dsa_65_sign_with_context(private_key, payload, context)` |
| `crates/node/src/batch_snapshot.rs:1461` | `build_bridge_witness_attestation` | scheme | `let signature = ml_dsa_65_sign_with_context_seed(` |
| `crates/node/src/block_clock.rs:327` | `check_attendance_vote` | scheme | `ml_dsa_65_verify_with_context(` |
| `crates/node/src/block_finality.rs:5462` | `verify_block_proposal_signature_if_present` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/cobalt_e5_live_drill.rs:308` | `<top-level>` | scheme | `let attacker_key = ml_dsa_65_keygen_from_seed(&[0xE5; 32]);` |
| `crates/node/src/cobalt_e5_live_drill.rs:311` | `<top-level>` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_e5_live_drill.rs:380` | `<top-level>` | scheme | `if key.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_e5_live_drill.rs:396` | `<top-level>` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_e5_live_drill.rs:403` | `<top-level>` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_e5_live_drill.rs:443` | `<top-level>` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_e5_live_drill.rs:447` | `<top-level>` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_handoff.rs:258` | `verify_cobalt_authority_transition` | scheme | `\|\| approval.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_handoff.rs:557` | `verify_cobalt_validator_trust_update` | scheme | `\|\| authorization.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_handoff.rs:964` | `verify_registry_signature` | scheme | `let public_key = decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/cobalt_handoff.rs:968` | `verify_registry_signature` | scheme | `let signature = decode_ml_dsa_65_signature_hex(&format!("{label} signature"), signature_hex)?;` |
| `crates/node/src/cobalt_handoff.rs:969` | `verify_registry_signature` | scheme | `if !ml_dsa_65_verify_with_context(&public_key, message, &signature, context) {` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:324` | `sign_transition` | scheme | `if key.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:335` | `sign_transition` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:342` | `sign_transition` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:622` | `negative_probe_report` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:623` | `negative_probe_report` | length | `signature_hex: "00".repeat(3309),` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:744` | `prepare_update` | scheme | `let key = ml_dsa_65_keygen_from_seed(&[0xC0; 32]);` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:747` | `prepare_update` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:754` | `prepare_update` | scheme | `\|\| replacement.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:1097` | `sign_update` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_handoff_rehearsal.rs:1104` | `sign_update` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_shadow.rs:619` | `CobaltShadowService::initialize` | scheme | `let key_pair = ml_dsa_65_keygen().map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:624` | `CobaltShadowService::initialize` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_shadow.rs:638` | `CobaltShadowService::initialize` | scheme | `signer_algorithm: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/cobalt_shadow.rs:902` | `create_validator_binding` | scheme | `if key_record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/cobalt_shadow.rs:924` | `create_validator_binding` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_shadow.rs:1319` | `validate_peer_registry` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:1808` | `signed_history_range` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_shadow.rs:2689` | `sign_bytes` | scheme | `ml_dsa_65_sign_with_context(&private_key, bytes, context)` |
| `crates/node/src/cobalt_shadow.rs:2736` | `validate_loaded` | scheme | `\|\| self.private.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_shadow.rs:2737` | `validate_loaded` | scheme | `\|\| self.state.signer_algorithm != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_shadow.rs:2785` | `validate_loaded` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:2787` | `validate_loaded` | scheme | `let proof = ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_shadow.rs:2793` | `validate_loaded` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/cobalt_shadow.rs:2808` | `validate_loaded` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/cobalt_shadow.rs:3680` | `validate_validator_binding` | scheme | `if binding.validator_algorithm != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/cobalt_shadow.rs:3684` | `validate_validator_binding` | scheme | `ml_dsa_65_validate_public_key(&cobalt_public_key).map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:3687` | `validate_validator_binding` | scheme | `ml_dsa_65_validate_public_key(&validator_public_key).map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:3693` | `validate_validator_binding` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/cobalt_shadow.rs:3856` | `verify_peer_signature` | length | `if signature.len() != ML_DSA_65_SIGNATURE_BYTES` |
| `crates/node/src/cobalt_shadow.rs:3857` | `verify_peer_signature` | scheme | `\|\| !ml_dsa_65_verify_with_context(&public_key, payload, &signature, context)` |
| `crates/node/src/cobalt_shadow.rs:4027` | `validate_v2_state` | scheme | `\|\| private.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_shadow.rs:4028` | `validate_v2_state` | scheme | `\|\| state.signer_algorithm != ML_DSA_65_ALGORITHM` |
| `crates/node/src/cobalt_shadow.rs:4038` | `validate_v2_state` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(crypto_error)?;` |
| `crates/node/src/cobalt_shadow.rs:4046` | `validate_v2_state` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/cobalt_shadow.rs:4056` | `validate_v2_state` | scheme | `let proof = ml_dsa_65_sign_with_context(` |
| `crates/node/src/cobalt_shadow.rs:4062` | `validate_v2_state` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:388` | `block_certificate` | scheme | `let signature = ml_dsa_65_sign_with_context_seed(` |
| `crates/node/src/consensus_artifacts.rs:877` | `verify_block_certificate_vote_for_evidence` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:951` | `verify_block_timeout_vote_for_target` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:4719` | `decode_ml_dsa_65_public_key_hex` | length | `validate_hex_string(label, value, Some(ML_DSA_65_PUBLIC_KEY_BYTES * 2))?;` |
| `crates/node/src/consensus_artifacts.rs:4726` | `decode_ml_dsa_65_public_key_hex` | scheme | `ml_dsa_65_validate_public_key(&bytes).map_err(\|error\| {` |
| `crates/node/src/consensus_artifacts.rs:4736` | `decode_ml_dsa_65_signature_hex` | length | `validate_hex_string(label, value, Some(ML_DSA_65_SIGNATURE_BYTES * 2))?;` |
| `crates/node/src/consensus_v2_finality.rs:541` | `signature_shell` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/ethereum_checkpoint_signing.rs:225` | `sign_ethereum_checkpoint_vote` | scheme | `if key_record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/ethereum_checkpoint_signing.rs:266` | `sign_ethereum_checkpoint_vote` | scheme | `vote.signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/ethereum_checkpoint_signing.rs:471` | `validate_checkpoint_signing_state` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/external_lane_checkpoint_source.rs:485` | `sign_external_lane_checkpoint_vote` | scheme | `if key_record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/external_lane_checkpoint_source.rs:584` | `verified_vote_signature` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/external_lane_checkpoint_source.rs:590` | `verified_vote_signature` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/external_lane_checkpoint_source.rs:642` | `assemble_external_lane_checkpoint_certificate` | scheme | `ml_dsa_65_verify_with_context(` |
| `crates/node/src/pfusdc_tier4.rs:584` | `pfusdc_consensus_committee` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/storage_commit.rs:139` | `create_validator_key_record` | scheme | `let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;` |
| `crates/node/src/storage_commit.rs:142` | `create_validator_key_record` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:252` | `validate_validator_key_file` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/storage_commit.rs:276` | `validate_validator_key_file` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/storage_commit.rs:302` | `validate_validator_key_file` | scheme | `let self_check_signature = ml_dsa_65_sign_with_context_seed(` |
| `crates/node/src/storage_commit.rs:317` | `validate_validator_key_file` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/storage_commit.rs:452` | `validate_validator_registry` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/storage_commit.rs:479` | `validate_validator_registry` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/transport_protocol.rs:88` | `sign_transport_envelope_auth` | scheme | `if key_record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/transport_protocol.rs:100` | `sign_transport_envelope_auth` | scheme | `let signature = ml_dsa_65_sign_with_context(&private_key, &message, TRANSPORT_AUTH_CONTEXT)` |
| `crates/node/src/transport_protocol.rs:162` | `validate_transport_envelope_auth` | scheme | `if auth.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/transport_protocol.rs:181` | `validate_transport_envelope_auth` | length | `Some(ML_DSA_65_PUBLIC_KEY_BYTES),` |
| `crates/node/src/transport_protocol.rs:186` | `validate_transport_envelope_auth` | length | `Some(ML_DSA_65_SIGNATURE_BYTES),` |
| `crates/node/src/transport_protocol.rs:189` | `validate_transport_envelope_auth` | scheme | `if !ml_dsa_65_verify_with_context(&public_key, &message, &signature, TRANSPORT_AUTH_CONTEXT) {` |
| `crates/node/src/transport_protocol.rs:457` | `validate_transport_validator_key_file` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/transport_protocol.rs:469` | `validate_transport_validator_key_file` | length | `if public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES {` |
| `crates/node/src/transport_protocol.rs:1513` | `validate_transport_block_proposal_response` | scheme | `\|\| signature.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/validator_receipt.rs:170` | `Body::identity_body` | length | `ML_DSA_65_PUBLIC_KEY_BYTES,` |
| `crates/node/src/validator_receipt.rs:281` | `check` | length | `if receipt.new_signature_hex.len() != ML_DSA_65_SIGNATURE_BYTES * 2 {` |
| `crates/node/src/validator_receipt.rs:286` | `check` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/validator_receipt.rs:363` | `sign_new` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/validator_receipt.rs:371` | `sign_new` | scheme | `let signature = ml_dsa_65_sign_with_context(&private, message, CONTEXT)` |
| `crates/node/src/validator_receipt.rs:375` | `sign_new` | length | `ML_DSA_65_PUBLIC_KEY_BYTES,` |
| `crates/node/src/validator_receipt.rs:378` | `sign_new` | scheme | `if !ml_dsa_65_verify_with_context(&public, message, &signature, CONTEXT) {` |
| `crates/node/src/validator_signer.rs:221` | `sign_for_context` | scheme | `Some(seed) => ml_dsa_65_sign_with_context_seed(&private_key, message, context, &seed),` |
| `crates/node/src/validator_signer.rs:222` | `sign_for_context` | scheme | `None => ml_dsa_65_sign_with_context(&private_key, message, context),` |
| `crates/node/src/validator_signer.rs:1218` | `tasknode_binding_proof_from_key_file` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/validator_signer.rs:1224` | `tasknode_binding_proof_from_key_file` | scheme | `let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(` |
| `crates/node/src/validator_signer.rs:1230` | `tasknode_binding_proof_from_key_file` | scheme | `if !postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/node/src/validator_signer.rs:1351` | `SocketSigner::sign_with_payload` | scheme | `if !ml_dsa_65_verify_with_context(&public_key, message, &signature, context) {` |
| `crates/node/src/validator_signer_guard.rs:1226` | `decode_slot` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.into(),` |
| `crates/node/src/validator_uptime.rs:335` | `create_observer_key_file` | scheme | `let keypair = ml_dsa_65_keygen()` |
| `crates/node/src/validator_uptime.rs:336` | `create_observer_key_file` | scheme | `.map_err(\|error\| io::Error::other(format!("ML-DSA-65 keygen failed: {error}")))?;` |
| `crates/node/src/validator_uptime.rs:347` | `create_observer_key_file` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/validator_uptime.rs:626` | `check_claim` | length | `if !is_lowercase_hex_len(&claim.ml_dsa_public_key, ML_DSA_65_PUBLIC_KEY_BYTES * 2) {` |
| `crates/node/src/validator_uptime.rs:781` | `check_policy_and_window` | scheme | `\|\| quorum_policy.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/validator_uptime.rs:828` | `validate_observer_keyset` | scheme | `\|\| keyset.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/validator_uptime.rs:852` | `validate_observer_keyset` | length | `if !is_lowercase_hex_len(&entry.public_key_hex, ML_DSA_65_PUBLIC_KEY_BYTES * 2) {` |
| `crates/node/src/validator_uptime.rs:865` | `validate_observer_keyset` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/validator_uptime.rs:965` | `check_attestation_itself` | scheme | `if attestation.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/validator_uptime.rs:966` | `check_attestation_itself` | length | `\|\| !is_lowercase_hex_len(&attestation.signature_hex, ML_DSA_65_SIGNATURE_BYTES * 2)` |
| `crates/node/src/validator_uptime.rs:976` | `check_attestation_itself` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/validator_uptime.rs:1404` | `sign_observer_attestation` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/validator_uptime.rs:1417` | `sign_observer_attestation` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/validator_uptime.rs:1422` | `sign_observer_attestation` | scheme | `.map_err(\|error\| format!("observer ML-DSA-65 sign failed: {error}"))?;` |
| `crates/ordering_fast/src/consensus_v2.rs:68` | `ConsensusV2ValidatorSet::try_new` | length | `validate_hex_len("validator public key", &validator.public_key_hex, 1952)?;` |
| `crates/ordering_fast/src/consensus_v2.rs:1283` | `validate_signature_shape` | scheme | `if signature.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/ordering_fast/src/consensus_v2.rs:1292` | `validate_signature_shape` | length | `1952,` |
| `crates/ordering_fast/src/consensus_v2.rs:1323` | `verify_signature` | scheme | `if !ml_dsa_65_verify_with_context(&public_key, message, &signature_bytes, context) {` |
| `crates/ordering_fast/src/lib.rs:1865` | `canonical_admission_receipts` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `tools/tasknode-validator-binding/l1-validator.sh:94` | `embedded python check` | length | `for field, size in [('ml_dsa_public_key',3904),('signature',6618)]:` |
| `tools/tasknode-validator-binding/src/bin/vectors.rs:8` | `main` | scheme | `let key = ml_dsa_65_keygen_from_seed(&[i; 32]);` |
| `tools/tasknode-validator-binding/src/bin/vectors.rs:10` | `main` | scheme | `let signature = ml_dsa_65_sign_with_context_seed(` |
| `tools/tasknode-validator-binding/src/bin/vectors.rs:19` | `main` | scheme | `let wrong_context_key = ml_dsa_65_keygen_from_seed(&[1; 32]);` |
| `tools/tasknode-validator-binding/src/bin/vectors.rs:20` | `main` | scheme | `let wrong_context_signature = ml_dsa_65_sign_with_context_seed(` |
| `tools/tasknode-validator-binding/src/bin/vectors.rs:54` | `main` | length | `println!("{}",serde_json::to_string_pretty(&serde_json::json!({"schema":"postfiat-tasknode-l1-vec...` |
| `tools/tasknode-validator-binding/src/lib.rs:66` | `sign_bytes` | scheme | `if record.algorithm_id != "ML-DSA-65" {` |
| `tools/tasknode-validator-binding/src/lib.rs:72` | `sign_bytes` | scheme | `let signature = ml_dsa_65_sign_with_context(&private, challenge.as_bytes(), CONTEXT)` |
| `tools/tasknode-validator-binding/src/lib.rs:74` | `sign_bytes` | scheme | `if !ml_dsa_65_verify_with_context(&public, challenge.as_bytes(), &signature, CONTEXT) {` |
| `tools/tasknode-validator-binding/verify-vectors.mjs:10` | `verify` | length | `return ml_dsa65.verify(hex(signature, 3309), new TextEncoder().encode(message), hex(publicKey, 19...` |

## governance (68)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/execution/src/fastswap_asset_control.rs:44` | `validate_fast_asset_control` | scheme | `if signed.algorithm_id != FASTSWAP_ML_DSA_65` |
| `crates/execution/src/fastswap_asset_control.rs:45` | `validate_fast_asset_control` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_control.rs:125` | `verify_fastlane_control_certificate` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/batch_snapshot.rs:1916` | `verify_signed_snapshot_manifest` | scheme | `if signed.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/batch_snapshot.rs:1936` | `verify_signed_snapshot_manifest` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/batch_snapshot.rs:2008` | `export_signed_snapshot_with_basis` | scheme | `ml_dsa_65_sign_with_context(&private_key, &payload, SNAPSHOT_MANIFEST_SIGNATURE_CONTEXT)` |
| `crates/node/src/batch_snapshot.rs:2252` | `validate_deployment_publisher_private_key` | scheme | `\|\| key.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/batch_snapshot.rs:2260` | `validate_deployment_publisher_private_key` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(invalid_data)?;` |
| `crates/node/src/batch_snapshot.rs:2268` | `validate_deployment_publisher_private_key` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/batch_snapshot.rs:2274` | `validate_deployment_publisher_private_key` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/batch_snapshot.rs:2357` | `create_deployment_publisher_private_key` | scheme | `let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;` |
| `crates/node/src/batch_snapshot.rs:2362` | `create_deployment_publisher_private_key` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/batch_snapshot.rs:3108` | `verify_deployment_manifest_record` | scheme | `if manifest.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/batch_snapshot.rs:3163` | `verify_deployment_manifest_record` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/batch_snapshot.rs:3270` | `create_deployment_manifest` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/consensus_artifacts.rs:3384` | `verify_signed_governance_authorization_set` | scheme | `\|\| authorization.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/consensus_artifacts.rs:3398` | `verify_signed_governance_authorization_set` | scheme | `let public_key = decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/consensus_artifacts.rs:3402` | `verify_signed_governance_authorization_set` | scheme | `let signature = decode_ml_dsa_65_signature_hex(` |
| `crates/node/src/consensus_artifacts.rs:3407` | `verify_signed_governance_authorization_set` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:4161` | `verify_operator_manifest_record` | scheme | `let signer_public_key = decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/consensus_artifacts.rs:4166` | `verify_operator_manifest_record` | scheme | `decode_ml_dsa_65_signature_hex("operator manifest signature", &manifest.signature_hex)?;` |
| `crates/node/src/consensus_artifacts.rs:4169` | `verify_operator_manifest_record` | scheme | `let signature_verified = ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:4212` | `validate_operator_manifest_fields` | scheme | `decode_ml_dsa_65_signature_hex("operator manifest signature", &manifest.signature_hex)?;` |
| `crates/node/src/consensus_artifacts.rs:4265` | `validate_operator_manifest_fields_for_signing` | scheme | `if manifest.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/consensus_artifacts.rs:4289` | `validate_operator_manifest_fields_for_signing` | scheme | `decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/consensus_artifacts.rs:4293` | `validate_operator_manifest_fields_for_signing` | scheme | `decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/consensus_artifacts.rs:4297` | `validate_operator_manifest_fields_for_signing` | scheme | `decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/fastswap_committee_migration.rs:451` | `resolve_validator_id` | scheme | `ml_dsa_65_sign_with_context(` |
| `crates/node/src/fastswap_committee_migration.rs:457` | `resolve_validator_id` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/node/src/fastswap_control_signing.rs:316` | `Key` | scheme | `if key_record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/fastswap_control_signing.rs:421` | `Key` | scheme | `ml_dsa_65_sign_with_context(&private_key, &signing_bytes, FASTLANE_CONTROL_CONTEXT_V1)` |
| `crates/node/src/fastswap_control_signing.rs:422` | `Key` | scheme | `.map_err(\|_\| refused("ML-DSA-65 signing failed"))?` |
| `crates/node/src/fastswap_control_signing.rs:499` | `verify_control_vote` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/governance.rs:286` | `sign_governance_amendment_authorization` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/governance.rs:293` | `sign_governance_amendment_authorization` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/governance.rs:413` | `sign_cobalt_authority_transition` | scheme | `\|\| key_record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/governance.rs:426` | `sign_cobalt_authority_transition` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/governance.rs:436` | `sign_cobalt_authority_transition` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/governance.rs:1075` | `sign_validator_registry_update_authorization` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/governance.rs:1082` | `sign_validator_registry_update_authorization` | scheme | `&ml_dsa_65_sign_with_context(` |
| `crates/node/src/governance.rs:2501` | `create_operator_onboarding_keys` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/governance.rs:2516` | `create_operator_manifest` | scheme | `decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/governance.rs:2534` | `create_operator_manifest` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/governance.rs:2556` | `create_operator_manifest` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/governance_agent_parts/implementation_guarded_apply.rs:1602` | `governance_agent_gate_9_5_validator_record` | scheme | `let key_pair = ml_dsa_65_keygen_from_seed(&seed);` |
| `crates/node/src/governance_agent_parts/implementation_guarded_apply.rs:1605` | `governance_agent_gate_9_5_validator_record` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/lifecycle_checkpoint.rs:227` | `verify_lifecycle_checkpoint_manifest` | scheme | `if manifest.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/lifecycle_checkpoint.rs:238` | `verify_lifecycle_checkpoint_manifest` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/lifecycle_checkpoint.rs:343` | `create_lifecycle_checkpoint` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/operator_attestations.rs:241` | `validate_attestation_for_signing` | scheme | `decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/operator_attestations.rs:311` | `verify_operator_control_attestation_record` | scheme | `let public_key = decode_ml_dsa_65_public_key_hex(` |
| `crates/node/src/operator_attestations.rs:315` | `verify_operator_control_attestation_record` | scheme | `let signature = decode_ml_dsa_65_signature_hex(` |
| `crates/node/src/operator_attestations.rs:320` | `verify_operator_control_attestation_record` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/operator_attestations.rs:409` | `create_operator_control_attestation` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/release_upgrade.rs:740` | `sign_release_keyset_rotation` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/node/src/release_upgrade.rs:745` | `sign_release_keyset_rotation` | scheme | `.map_err(\|error\| format!("release keyset rotation ML-DSA-65 sign failed: {error}"))?;` |
| `crates/node/src/release_upgrade.rs:748` | `sign_release_keyset_rotation` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/release_upgrade.rs:799` | `verify_release_keyset_rotation` | scheme | `if signature.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/release_upgrade.rs:800` | `verify_release_keyset_rotation` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/release_upgrade.rs:1037` | `sign_release_manifest_v3` | scheme | `let sig = ml_dsa_65_sign_with_context(` |
| `crates/node/src/release_upgrade.rs:1042` | `sign_release_manifest_v3` | scheme | `.map_err(\|error\| format!("release manifest ML-DSA-65 sign failed: {error}"))?;` |
| `crates/node/src/release_upgrade.rs:1046` | `sign_release_manifest_v3` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/release_upgrade.rs:1063` | `validate_release_keyset_v1` | scheme | `if keyset.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/release_upgrade.rs:1091` | `validate_release_keyset_v1` | length | `if !is_lowercase_hex_len(&signer.public_key_hex, ML_DSA_65_PUBLIC_KEY_BYTES * 2) {` |
| `crates/node/src/release_upgrade.rs:1105` | `validate_release_keyset_v1` | scheme | `ml_dsa_65_validate_public_key(&pk_bytes).map_err(\|error\| {` |
| `crates/node/src/release_upgrade.rs:1255` | `verify_release_manifest_v3` | scheme | `if sig.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/release_upgrade.rs:1264` | `verify_release_manifest_v3` | length | `if !is_lowercase_hex_len(&sig.signature_hex, ML_DSA_65_SIGNATURE_BYTES * 2) {` |
| `crates/node/src/release_upgrade.rs:1274` | `<top-level>` | scheme | `if !ml_dsa_65_verify_with_context(` |

## fast payments (86)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/execution/src/fastswap.rs:389` | `validate_authorization` | scheme | `\|\| authorization.algorithm_id != FASTSWAP_ML_DSA_65` |
| `crates/execution/src/fastswap.rs:398` | `validate_authorization` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_bridge.rs:131` | `validate_fastlane_exit_authorization` | scheme | `if signed.algorithm_id != FASTSWAP_ML_DSA_65` |
| `crates/execution/src/fastswap_bridge.rs:133` | `validate_fastlane_exit_authorization` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_bridge.rs:241` | `verify_fastlane_exit_certificate` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_bridge.rs:396` | `execute_fastlane_deposit_with_compatibility` | scheme | `if signed.algorithm_id != FASTSWAP_ML_DSA_65` |
| `crates/execution/src/fastswap_bridge.rs:397` | `execute_fastlane_deposit_with_compatibility` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_checkpoint.rs:176` | `verify_fastlane_checkpoint_certificate` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_decision.rs:128` | `verify_fastswap_new_round_vote` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/fastswap_decision.rs:152` | `verify_fastswap_vote` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer.rs:273` | `verify_owned_certificate` | scheme | `if !postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer.rs:296` | `verify_owned_certificate` | scheme | `if postfiat_crypto_provider::ml_dsa_65_verify_with_context(&pk, &bytes, &sig, OWNED_TRANSFER_CONT...` |
| `crates/execution/src/owned_transfer.rs:316` | `verify_owned_unwrap_certificate` | scheme | `if !postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer.rs:339` | `verify_owned_unwrap_certificate` | scheme | `if postfiat_crypto_provider::ml_dsa_65_verify_with_context(&pk, &bytes, &sig, OWNED_UNWRAP_CONTEX...` |
| `crates/execution/src/owned_transfer.rs:402` | `verify_owned_owner_authorization` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer.rs:897` | `apply_owned_deposit` | scheme | `if signed.algorithm_id != postfiat_crypto_provider::ML_DSA_65_ALGORITHM` |
| `crates/execution/src/owned_transfer.rs:898` | `apply_owned_deposit` | scheme | `\|\| !postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer.rs:912` | `apply_owned_deposit` | length | `!= postfiat_crypto_provider::ML_DSA_65_PUBLIC_KEY_BYTES` |
| `crates/execution/src/owned_transfer_recovery.rs:90` | `verify_fastpay_apply_ack_v1` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer_recovery.rs:120` | `verify_fastpay_fence_status_signature_v2` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer_recovery.rs:215` | `verify_fastpay_owner_v3` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer_recovery.rs:252` | `verify_fastpay_votes_v3` | scheme | `if postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/execution/src/owned_transfer_recovery.rs:1224` | `verify_fastpay_cancel_attestation_v1` | scheme | `postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/node/src/consensus_artifacts.rs:3586` | `verify_fastpay_committee_rules_v1_with_min_window` | scheme | `\|\| record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/consensus_artifacts.rs:5330` | `sign_owned_lane_message` | scheme | `postfiat_crypto_provider::ml_dsa_65_sign_with_context(&secret_key, message, context)` |
| `crates/node/src/fastpay_committee_prepare.rs:461` | `fastpay_committee_prepare` | scheme | `if record.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/fastpay_recovery_node.rs:2089` | `sign_for_fastpay_committee` | scheme | `let signature = ml_dsa_65_sign_with_context(&secret_key, message, context)` |
| `crates/node/src/fastpay_recovery_node.rs:2093` | `sign_for_fastpay_committee` | scheme | `if !ml_dsa_65_verify_with_context(&public_key, message, &signature, context) {` |
| `crates/node/src/fastpay_rpc_v2.rs:32` | `MAX_FASTPAY_V2_FRAME_BYTES` | frame cap | `pub const MAX_FASTPAY_V2_FRAME_BYTES: usize = 65_536;` |
| `crates/node/src/fastpay_rpc_v2.rs:49` | `ML_DSA_65_PUBKEY_BYTES` | length | `const ML_DSA_65_PUBKEY_BYTES: usize = 1952;` |
| `crates/node/src/fastpay_rpc_v2.rs:50` | `ML_DSA_65_SIG_BYTES` | length | `const ML_DSA_65_SIG_BYTES: usize = 3309;` |
| `crates/node/src/fastpay_rpc_v2.rs:425` | `decode_signed_order` | length | `if raw.len() != ML_DSA_65_PUBKEY_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:435` | `decode_signed_order` | length | `if raw.len() != ML_DSA_65_SIG_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:472` | `decode_signed_order` | length | `if raw.len() != ML_DSA_65_PUBKEY_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:561` | `decode_vote` | length | `if raw.len() != ML_DSA_65_SIG_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:646` | `encode_fastpay_rpc_v2_request_frame` | frame cap | `if body.len() > MAX_FASTPAY_V2_FRAME_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:674` | `decode_fastpay_rpc_v2_frame` | frame cap | `if len == 0 \|\| len > MAX_FASTPAY_V2_FRAME_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:689` | `decode_fastpay_rpc_v2_body` | frame cap | `if body.is_empty() \|\| body.len() > MAX_FASTPAY_V2_FRAME_BYTES {` |
| `crates/node/src/fastpay_rpc_v2.rs:1106` | `handle_framed_stream` | frame cap | `if frame_len == 0 \|\| frame_len > MAX_FASTPAY_V2_FRAME_BYTES {` |
| `crates/node/src/fastswap_service.rs:120` | `FastSwapValidatorServiceV1::open_with` | scheme | `let self_check = postfiat_crypto_provider::ml_dsa_65_sign_with_context(` |
| `crates/node/src/fastswap_service.rs:128` | `FastSwapValidatorServiceV1::open_with` | scheme | `if !postfiat_crypto_provider::ml_dsa_65_verify_with_context(` |
| `crates/node/src/fastswap_service.rs:1593` | `sign_message` | scheme | `ml_dsa_65_sign_with_context(secret_key, message, context)` |
| `crates/node/src/lifecycle_queries.rs:4104` | `owned_objects` | scheme | `ml_dsa_65_validate_public_key(&owner_public_key).map_err(\|error\| {` |
| `crates/node/src/lifecycle_queries.rs:5372` | `validate_owner_public_key_hex` | length | `let expected_len = ML_DSA_65_PUBLIC_KEY_BYTES * 2;` |
| `crates/node/src/pftl_swap_service.rs:245` | `SignedPftlSwapIntentV1::verify` | scheme | `\|\| self.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/node/src/pftl_swap_service.rs:264` | `SignedPftlSwapIntentV1::verify` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/pftl_swap_service.rs:271` | `SignedPftlSwapIntentV1::verify` | scheme | `\|\| !ml_dsa_65_verify_with_context(` |
| `crates/node/src/pftl_swap_service.rs:317` | `sign_pftl_swap_intent_with_key_file` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/types/src/fastpay_recovery_types.rs:169` | `FastPayRecoveryCommitteeV1::from_public_keys` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_string(),` |
| `crates/types/src/fastpay_recovery_types.rs:237` | `FastPayRecoveryCommitteeV1::root_preimage` | scheme | `\|\| validator.algorithm_id != FASTSWAP_ML_DSA_65` |
| `crates/types/src/fastpay_recovery_types.rs:245` | `FastPayRecoveryCommitteeV1::root_preimage` | hex cap | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,` |
| `crates/types/src/fastpay_recovery_types.rs:1258` | `FastPayCancelAttestationV1::validate_shape` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/fastpay_recovery_types.rs:1414` | `FastPayApplyAckV1::validate_shape` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/fastpay_recovery_types.rs:1848` | `FastPayFenceStatusV2::validate_shape` | hex cap | `MAX_TRANSFER_SIGNATURE_HEX_LEN,` |
| `crates/types/src/fastswap_types.rs:19` | `FASTSWAP_ML_DSA_65` | scheme | `pub const FASTSWAP_ML_DSA_65: &str = "ML-DSA-65";` |
| `tools/x402-facilitator/chain-adapter.js:606` | `settleFastPayAuthenticated` | length | `if (sigBuf.length !== mp.ML_DSA_65_SIGNATURE_BYTES) {` |
| `tools/x402-facilitator/chain-adapter.js:610` | `settleFastPayAuthenticated` | scheme | `if (!mlDsa65.verify(sigBuf, ownerCheck.signingBytes, pk, { context: nativeChain.OWNED_TRANSFER_CO...` |
| `tools/x402-facilitator/facilitator.js:146` | `signFastPayOrder` | scheme | `const signature = Buffer.from(mlDsa65.sign(preimage, secretKey));` |
| `tools/x402-facilitator/facilitator.js:161` | `signConsensusTransfer` | scheme | `const signature = Buffer.from(mlDsa65.sign(preimage, secretKey));` |
| `tools/x402-facilitator/facilitator.js:180` | `signFastPayValidatorVote` | scheme | `const signature = Buffer.from(mlDsa65.sign(msg, secretKey));` |
| `tools/x402-facilitator/facilitator.js:460` | `sameBytes` | length | `if (pk.length !== mp.ML_DSA_65_PUBKEY_BYTES) {` |
| `tools/x402-facilitator/facilitator.js:541` | `sameBytes` | length | `if (sig.length === mp.ML_DSA_65_SIGNATURE_BYTES && mlDsa65.verify(sig, msg, pk)) {` |
| `tools/x402-facilitator/facilitator.js:777` | `verifyPaymentLocally` | length | `if (pkBuf.length !== mp.ML_DSA_65_PUBKEY_BYTES) {` |
| `tools/x402-facilitator/facilitator.js:916` | `<top-level>` | length | `payerPubkeyBuf.length !== mp.ML_DSA_65_PUBKEY_BYTES \|\|` |
| `tools/x402-facilitator/facilitator.js:917` | `<top-level>` | length | `sigBuf.length !== mp.ML_DSA_65_SIGNATURE_BYTES` |
| `tools/x402-facilitator/facilitator.js:959` | `<top-level>` | scheme | `const sigOk = mlDsa65.verify(sigBuf, preimage, payerPubkeyBuf);` |
| `tools/x402-facilitator/facilitator.js:1016` | `<top-level>` | scheme | `const sigOk = mlDsa65.verify(sigBuf, preimage, payerPubkeyBuf);` |
| `tools/x402-facilitator/fastpay-rpc-v2.js:14` | `<top-level>` | frame cap | `const MAX_FASTPAY_V2_FRAME_BYTES = 65_536;` |
| `tools/x402-facilitator/fastpay-rpc-v2.js:241` | `wrapV2Frame` | frame cap | `if (body.length === 0 \|\| body.length > MAX_FASTPAY_V2_FRAME_BYTES) {` |
| `tools/x402-facilitator/mcp-client.js:273` | `<top-level>` | length | `const estBytes = mp.canonicalJsonBytes(baseOrder).length + (mp.ML_DSA_65_PUBKEY_BYTES + mp.ML_DSA...` |
| `tools/x402-facilitator/native-chain.js:16` | `<top-level>` | scheme | `const ML_DSA_65_ALGORITHM = 'ML-DSA-65';` |
| `tools/x402-facilitator/native-chain.js:81` | `buildUnsignedPaymentV2` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM,` |
| `tools/x402-facilitator/native-chain.js:153` | `signNativePaymentV2` | scheme | `const sig = Buffer.from(mlDsa65.sign(signingBytes, Uint8Array.from(secretKey), { context: TX_SIGN...` |
| `tools/x402-facilitator/native-chain.js:156` | `signNativePaymentV2` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM,` |
| `tools/x402-facilitator/native-chain.js:174` | `verifyNativePaymentV2` | scheme | `if (signed.algorithm_id !== ML_DSA_65_ALGORITHM \|\| signed.unsigned.signature_algorithm_id !== M...` |
| `tools/x402-facilitator/native-chain.js:179` | `verifyNativePaymentV2` | length | `if (pubkeyBuf.length !== mp.ML_DSA_65_PUBKEY_BYTES \|\| sigBuf.length !== mp.ML_DSA_65_SIGNATURE_...` |
| `tools/x402-facilitator/native-chain.js:193` | `verifyNativePaymentV2` | scheme | `if (!mlDsa65.verify(sigBuf, signingBytes, pubkeyBuf, { context: TX_SIGNATURE_CONTEXT })) {` |
| `tools/x402-facilitator/native-chain.js:287` | `signNativeOwnedTransferOrderV3` | scheme | `mlDsa65.sign(signingBytes, Uint8Array.from(secretKey), { context: OWNED_TRANSFER_CONTEXT_V3 })` |
| `tools/x402-facilitator/native-chain.js:320` | `verifyNativeOwnedTransferOrderV3` | length | `if (pubkeyBuf.length !== mp.ML_DSA_65_PUBKEY_BYTES \|\| sigBuf.length !== mp.ML_DSA_65_SIGNATURE_...` |
| `tools/x402-facilitator/native-chain.js:325` | `verifyNativeOwnedTransferOrderV3` | scheme | `if (!mlDsa65.verify(sigBuf, signingBytes, pubkeyBuf, { context: OWNED_TRANSFER_CONTEXT_V3 })) {` |
| `tools/x402-facilitator/native-chain.js:344` | `signNativeOwnedTransferVoteV3` | scheme | `mlDsa65.sign(signingBytes, Uint8Array.from(secretKey), { context: OWNED_TRANSFER_CONTEXT_V3 })` |
| `tools/x402-facilitator/native-chain.js:425` | `verifyNativeOwnedTransferCertificateV3` | length | `if (sigBuf.length !== mp.ML_DSA_65_SIGNATURE_BYTES) continue;` |
| `tools/x402-facilitator/native-chain.js:426` | `verifyNativeOwnedTransferCertificateV3` | scheme | `if (mlDsa65.verify(sigBuf, ownerCheck.signingBytes, pk, { context: OWNED_TRANSFER_CONTEXT_V3 })) {` |
| `tools/x402-facilitator/native-chain.js:472` | `signNativeFastPayApplyAckV1` | scheme | `mlDsa65.sign(bytes, Uint8Array.from(secretKey), { context: FASTPAY_APPLY_ACK_CONTEXT_V1 })` |
| `tools/x402-facilitator/native-chain.js:485` | `verifyNativeFastPayApplyAckV1` | length | `if (sigBuf.length !== mp.ML_DSA_65_SIGNATURE_BYTES \|\| !Buffer.isBuffer(validatorPubkeyBuf)) {` |
| `tools/x402-facilitator/native-chain.js:490` | `verifyNativeFastPayApplyAckV1` | scheme | `return mlDsa65.verify(sigBuf, bytes, validatorPubkeyBuf, { context: FASTPAY_APPLY_ACK_CONTEXT_V1 });` |

## proof guests (73)

In addition to the direct sites below, three SP1 RISC-V guest binaries invoke `verify_pftl_finality_segment_v1` / `verify_checkpoint_witness_v1` from `crates/pfusdc_proofs/src/lib.rs` and enable `mldsa-guest-acceleration` in their manifests: `programs/pfusdc-egress/src/main.rs:21` (`programs/pfusdc-egress/Cargo.toml:9`), `programs/pft-lane-export/src/main.rs` via `crates/pft_lane_proofs/src/lib.rs:37` (`programs/pft-lane-export/Cargo.toml:9`), and `programs/pftl-uniswap-receipt/src/main.rs` via `crates/pftl_uniswap_proofs/src/lib.rs:177,216` (`programs/pftl-uniswap-receipt/Cargo.toml:9`). Changing their verifier changes each guest ELF and SP1 verifying key.

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/pfusdc_proofs/src/lib.rs:381` | `consensus_committee` | scheme | `\|\| record.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/pfusdc_proofs/src/lib.rs:609` | `verify_registry_update_authorizations` | scheme | `\|\| authorization.algorithm_id != ML_DSA_65_ALGORITHM` |
| `crates/pfusdc_proofs/src/lib.rs:621` | `verify_registry_update_authorizations` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/checkpoint_signing.rs:143` | `maybe_sign_reproduced_checkpoint` | scheme | `key.algorithm_id == ML_DSA_65_ALGORITHM,` |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/checkpoint_signing.rs:171` | `maybe_sign_reproduced_checkpoint` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/checkpoint_signing.rs:182` | `maybe_sign_reproduced_checkpoint` | scheme | `ml_dsa_65_verify_with_context(` |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/checkpoint_signing.rs:257` | `validate_state` | scheme | `&& ml_dsa_65_verify_with_context(` |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/source_checkpoint.rs:134` | `build_committee` | scheme | `validator.algorithm_id == "ML-DSA-65",` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/bft_checkpoint.rs:92` | `BftCheckpointCommitteeV1::validate` | length | `if validator.public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES {` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/bft_checkpoint.rs:188` | `BftSourceCheckpointCertificateV1::verify` | length | `if vote.signature.len() != ML_DSA_65_SIGNATURE_BYTES {` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/bft_checkpoint.rs:204` | `BftSourceCheckpointCertificateV1::verify` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_checkpoint.rs:119` | `EvmCheckpointCommitteeV1::validate` | length | `if validator.public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES {` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_checkpoint.rs:215` | `EvmStateCheckpointCertificateV1::verify` | length | `if vote.signature.len() != ML_DSA_65_SIGNATURE_BYTES {` |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_checkpoint.rs:233` | `EvmStateCheckpointCertificateV1::verify` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `tools/pft-binius-shielded-pq/go-verifier/cmd/delivery/main.go:108` | `main` | scheme | `pkDsa, _ := mldsa65.NewKeyFromSeed(&dsaSeed)` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:43` | `verifyL1` | length | `end += 20 + 8 + mldsa65.PublicKeySize` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:44` | `verifyL1` | length | `if len(b) < end+mldsa65.SignatureSize \|\| binary.LittleEndian.Uint64(b[92:100]) == 0 \|\| bytes....` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:48` | `verifyL1` | length | `copy(auth.Signature[:], b[end:end+mldsa65.SignatureSize])` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:52` | `verifyL1` | length | `inner = b[end+mldsa65.SignatureSize:]` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:88` | `verifyL1` | scheme | `var pk mldsa65.PublicKey` |
| `tools/pft-binius-shielded-pq/go-verifier/l1_profile.go:90` | `verifyL1` | scheme | `if !mldsa65.Verify(&pk, msg, []byte("postfiat-l1-v2/tx/v1"), auth.Signature[:]) {` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:25` | `<top-level>` | length | `UnsignedHeaderBytes = EnvelopesEndBytes + 2*mldsa65.PublicKeySize                                ...` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:26` | `<top-level>` | length | `HeaderBytes         = UnsignedHeaderBytes + 2*mldsa65.SignatureSize + 4                          ...` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:142` | `parseProfileInner` | length | `b, _ = take(mldsa65.PublicKeySize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:144` | `parseProfileInner` | length | `b, _ = take(mldsa65.PublicKeySize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:146` | `parseProfileInner` | length | `b, _ = take(mldsa65.SignatureSize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:148` | `parseProfileInner` | length | `b, _ = take(mldsa65.SignatureSize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:157` | `parseProfileInner` | length | `rawKey, err := take(mldsa65.PublicKeySize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:161` | `parseProfileInner` | length | `signature, err := take(mldsa65.SignatureSize)` |
| `tools/pft-binius-shielded-pq/go-verifier/main.go:165` | `parseProfileInner` | length | `tx.MintAuth = &MintAuth{PublicKey: [mldsa65.PublicKeySize]byte(rawKey), Signature: [mldsa65.Signa...` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:12` | `<top-level>` | length | `PublicKey [mldsa65.PublicKeySize]byte` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:13` | `<top-level>` | length | `Signature [mldsa65.SignatureSize]byte` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:17` | `<top-level>` | length | `PublicKey [mldsa65.PublicKeySize]byte` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:18` | `<top-level>` | length | `Signature [mldsa65.SignatureSize]byte` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:41` | `verify` | scheme | `var pk mldsa65.PublicKey` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:43` | `verify` | scheme | `return mldsa65.Verify(&pk, h.Sum(nil), []byte("postfiat-l1-v2/tx/v1"), a.Signature[:])` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:58` | `verify` | scheme | `var pk mldsa65.PublicKey` |
| `tools/pft-binius-shielded-pq/go-verifier/mint_auth.go:60` | `verify` | scheme | `return mldsa65.Verify(&pk, h.Sum(nil), []byte("postfiat-l1-v2/tx/v1"), a.Signature[:])` |
| `tools/pft-binius-shielded-pq/rust-prover/src/full_tree.rs:15` | `run` | scheme | `let (_, depositor) = ml_dsa_65::KG::keygen_from_seed(&[0x64; 32]);` |
| `tools/pft-binius-shielded-pq/rust-prover/src/main.rs:125` | `cmd_generate` | scheme | `let (_, depositor) = ml_dsa_65::KG::keygen_from_seed(&[0x64; 32]);` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:23` | `MintAuth::sign` | scheme | `pub fn sign(key: &ml_dsa_65::PrivateKey, tx_ctx: &[u8; 48]) -> Result<Self, String> {` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:36` | `MintAuth::verify` | scheme | `ml_dsa_65::PublicKey::try_from_bytes(self.public_key)` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:48` | `SpendAuth::sign` | scheme | `key: &ml_dsa_65::PrivateKey,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:66` | `SpendAuth::verify` | scheme | `ml_dsa_65::PublicKey::try_from_bytes(self.public_key)` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:76` | `spend_keypair_from_secret` | scheme | `ml_dsa_65::PublicKey,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:77` | `spend_keypair_from_secret` | scheme | `ml_dsa_65::PrivateKey,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:82` | `spend_keypair_from_secret` | scheme | `let (pk, sk) = ml_dsa_65::KG::keygen_from_seed(&seed);` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:108` | `source` | length | `fn source(pk: &[u8; ml_dsa_65::PK_LEN]) -> String {` |
| `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:116` | `digest` | length | `fn digest(pk: &[u8; ml_dsa_65::PK_LEN], tx_ctx: &[u8; 48]) -> [u8; 48] {` |
| `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:204` | `create_shielded_tx` | scheme | `depositor: Option<&ml_dsa_65::PrivateKey>,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:259` | `create_profiled_tx` | scheme | `depositor: Option<&ml_dsa_65::PrivateKey>,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:288` | `create_profiled_tx` | scheme | `ml_dsa_65::PrivateKey,` |
| `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:289` | `create_profiled_tx` | length | `[u8; ml_dsa_65::PK_LEN],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:11` | `ML_DSA_65_PK_BYTES` | length | `pub const ML_DSA_65_PK_BYTES: usize = 1952;` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:12` | `ML_DSA_65_SIG_BYTES` | length | `pub const ML_DSA_65_SIG_BYTES: usize = 3309;` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:16` | `MintAuth` | length | `pub public_key: [u8; ML_DSA_65_PK_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:17` | `MintAuth` | length | `pub signature: [u8; ML_DSA_65_SIG_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:22` | `SpendAuth` | length | `pub public_key: [u8; ML_DSA_65_PK_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:23` | `SpendAuth` | length | `pub signature: [u8; ML_DSA_65_SIG_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:41` | `UNSIGNED_HEADER_BYTES` | length | `pub const UNSIGNED_HEADER_BYTES: usize = ENVELOPES_END_BYTES + 2 * ML_DSA_65_PK_BYTES; // 7,548 B` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:42` | `HEADER_OVERHEAD_BYTES` | length | `pub const HEADER_OVERHEAD_BYTES: usize = UNSIGNED_HEADER_BYTES + 2 * ML_DSA_65_SIG_BYTES + 4; // ...` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:98` | `ShieldedTx::compute_tx_ctx` | length | `pk_in0: &[u8; ML_DSA_65_PK_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:99` | `ShieldedTx::compute_tx_ctx` | length | `pk_in1: &[u8; ML_DSA_65_PK_BYTES],` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:220` | `ShieldedTx::parse` | length | `let pk_in0: [u8; ML_DSA_65_PK_BYTES] =` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:221` | `ShieldedTx::parse` | length | `take(&mut pos, ML_DSA_65_PK_BYTES)?.try_into().unwrap();` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:222` | `ShieldedTx::parse` | length | `let pk_in1: [u8; ML_DSA_65_PK_BYTES] =` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:223` | `ShieldedTx::parse` | length | `take(&mut pos, ML_DSA_65_PK_BYTES)?.try_into().unwrap();` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:224` | `ShieldedTx::parse` | length | `let sig_in0: [u8; ML_DSA_65_SIG_BYTES] =` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:225` | `parse` | length | `take(&mut pos, ML_DSA_65_SIG_BYTES)?.try_into().unwrap();` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:226` | `parse` | length | `let sig_in1: [u8; ML_DSA_65_SIG_BYTES] =` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:227` | `parse` | length | `take(&mut pos, ML_DSA_65_SIG_BYTES)?.try_into().unwrap();` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:232` | `parse` | length | `public_key: take(&mut pos, ML_DSA_65_PK_BYTES)?.try_into().unwrap(),` |
| `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:233` | `parse` | length | `signature: take(&mut pos, ML_DSA_65_SIG_BYTES)?.try_into().unwrap(),` |

## wallet (200)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `crates/node/src/block_replay_wallet.rs:1284` | `verified_legacy_wan_asset_transaction_signing_bytes` | scheme | `.find(\|signing_bytes\| ml_dsa_65_verify(&public_key, signing_bytes, &signature))` |
| `crates/node/src/block_replay_wallet.rs:3682` | `wallet_keygen` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3748` | `wallet_sign_transfer` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3759` | `wallet_sign_transfer` | scheme | `ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;` |
| `crates/node/src/block_replay_wallet.rs:3762` | `wallet_sign_transfer` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3771` | `wallet_sign_transfer` | scheme | `if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {` |
| `crates/node/src/block_replay_wallet.rs:3820` | `wallet_sign_asset_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3830` | `wallet_sign_asset_transaction` | scheme | `ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;` |
| `crates/node/src/block_replay_wallet.rs:3833` | `wallet_sign_asset_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3842` | `wallet_sign_asset_transaction` | scheme | `if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {` |
| `crates/node/src/block_replay_wallet.rs:3891` | `wallet_sign_escrow_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3901` | `wallet_sign_escrow_transaction` | scheme | `ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;` |
| `crates/node/src/block_replay_wallet.rs:3904` | `wallet_sign_escrow_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3913` | `wallet_sign_escrow_transaction` | scheme | `if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {` |
| `crates/node/src/block_replay_wallet.rs:3962` | `wallet_sign_offer_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3972` | `wallet_sign_offer_transaction` | scheme | `ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;` |
| `crates/node/src/block_replay_wallet.rs:3975` | `wallet_sign_offer_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:3984` | `wallet_sign_offer_transaction` | scheme | `if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {` |
| `crates/node/src/block_replay_wallet.rs:4006` | `wallet_test_vector` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:4029` | `wallet_test_vector` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:4039` | `wallet_test_vector` | scheme | `let signature = ml_dsa_65_sign_with_context_seed(` |
| `crates/node/src/block_replay_wallet.rs:4048` | `wallet_test_vector` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/block_replay_wallet.rs:4074` | `wallet_test_vector` | scheme | `let signature_verified = ml_dsa_65_verify(&public_key, &signing_bytes, &signature);` |
| `crates/node/src/block_replay_wallet.rs:4090` | `wallet_test_vector` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/lifecycle_queries.rs:780` | `read_public_faucet_account_file` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3390` | `<top-level>` | scheme | `let keypair = postfiat_crypto_provider::ml_dsa_65_keygen()` |
| `crates/node/src/main_parts/cli_dispatch_parts/group_05.rs:3399` | `<top-level>` | scheme | `"algorithm_id": postfiat_crypto_provider::ML_DSA_65_ALGORITHM,` |
| `crates/node/src/storage_commit.rs:30` | `create_dev_key_file` | scheme | `let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;` |
| `crates/node/src/storage_commit.rs:33` | `create_dev_key_file` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:43` | `derive_wallet_dev_key_file` | scheme | `let key_pair = ml_dsa_65_keygen_from_seed(&seed);` |
| `crates/node/src/storage_commit.rs:46` | `derive_wallet_dev_key_file` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:913` | `build_signed_transfer_for_key` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:924` | `build_signed_transfer_for_key` | scheme | `ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;` |
| `crates/node/src/storage_commit.rs:927` | `build_signed_transfer_for_key` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:957` | `quote_signed_transfer` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:969` | `quote_signed_transfer` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:970` | `quote_signed_transfer` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:971` | `quote_signed_transfer` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1006` | `quote_signed_payment_v2` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1019` | `quote_signed_payment_v2` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1020` | `quote_signed_payment_v2` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1021` | `quote_signed_payment_v2` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1039` | `quote_signed_asset_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1050` | `quote_signed_asset_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1051` | `quote_signed_asset_transaction` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1052` | `quote_signed_asset_transaction` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1070` | `quote_signed_escrow_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1081` | `quote_signed_escrow_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1082` | `quote_signed_escrow_transaction` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1083` | `quote_signed_escrow_transaction` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1101` | `quote_signed_nft_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1112` | `quote_signed_nft_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1113` | `quote_signed_nft_transaction` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1114` | `quote_signed_nft_transaction` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1132` | `quote_signed_offer_transaction` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1143` | `quote_signed_offer_transaction` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/node/src/storage_commit.rs:1144` | `quote_signed_offer_transaction` | length | `public_key_hex: "0".repeat(ML_DSA_65_PUBLIC_KEY_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1145` | `quote_signed_offer_transaction` | length | `signature_hex: "0".repeat(ML_DSA_65_SIGNATURE_BYTES.saturating_mul(2)),` |
| `crates/node/src/storage_commit.rs:1379` | `validate_wallet_backup_file` | scheme | `if backup.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/storage_commit.rs:1539` | `validate_dev_key_file` | scheme | `if key_file.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/node/src/storage_commit.rs:1566` | `validate_dev_key_file` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/node/src/storage_commit.rs:1592` | `validate_dev_key_file` | scheme | `let self_check_signature = ml_dsa_65_sign_with_context_seed(` |
| `crates/node/src/storage_commit.rs:1604` | `validate_dev_key_file` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/node/src/storage_commit.rs:1679` | `validate_faucet_account` | scheme | `ml_dsa_65_validate_public_key(&public_key).map_err(\|error\| {` |
| `crates/rpc_sdk/src/atomic_swap_response_validation.rs:541` | `validate_signed_atomic_swap_transaction_fields` | scheme | `expect_string_eq(authorization, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:39` | `wallet_sign_atomic_swap_from_quote` | scheme | `let signature_0 = ml_dsa_65_sign(&key_0.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:41` | `wallet_sign_atomic_swap_from_quote` | scheme | `let signature_1 = ml_dsa_65_sign(&key_1.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:43` | `wallet_sign_atomic_swap_from_quote` | scheme | `if !ml_dsa_65_verify(&key_0.public_key, &signing_bytes, &signature_0)` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:44` | `wallet_sign_atomic_swap_from_quote` | scheme | `\|\| !ml_dsa_65_verify(&key_1.public_key, &signing_bytes, &signature_1)` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:53` | `wallet_sign_atomic_swap_from_quote` | scheme | `algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/atomic_swap_wallet.rs:59` | `wallet_sign_atomic_swap_from_quote` | scheme | `algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/fastswap_signing.rs:35` | `wallet_sign_fastlane_deposit` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:41` | `wallet_sign_fastlane_deposit` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:53` | `wallet_sign_fastlane_deposit` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),` |
| `crates/rpc_sdk/src/fastswap_signing.rs:81` | `wallet_sign_owned_deposit` | scheme | `ml_dsa_65_sign_with_context(&key.private_key, &signing_bytes, OWNED_DEPOSIT_CONTEXT_V1)` |
| `crates/rpc_sdk/src/fastswap_signing.rs:83` | `wallet_sign_owned_deposit` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:97` | `wallet_sign_owned_deposit` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),` |
| `crates/rpc_sdk/src/fastswap_signing.rs:127` | `wallet_sign_fast_asset_control_command` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:133` | `wallet_sign_fast_asset_control_command` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:145` | `wallet_sign_fast_asset_control_command` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),` |
| `crates/rpc_sdk/src/fastswap_signing.rs:189` | `wallet_dual_sign_fastswap_intent` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:195` | `wallet_dual_sign_fastswap_intent` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/fastswap_signing.rs:221` | `wallet_dual_sign_fastswap_intent` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),` |
| `crates/rpc_sdk/src/fastswap_signing.rs:227` | `wallet_dual_sign_fastswap_intent` | scheme | `algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),` |
| `crates/rpc_sdk/src/protocol_requests.rs:249` | `OWNED_OWNER_PUBLIC_KEY_HEX_LEN` | length | `pub const OWNED_OWNER_PUBLIC_KEY_HEX_LEN: usize = 3904;` |
| `crates/rpc_sdk/src/protocol_requests.rs:266` | `ML_DSA_65_ALGORITHM` | scheme | `const ML_DSA_65_ALGORITHM: &str = "ML-DSA-65";` |
| `crates/rpc_sdk/src/protocol_requests.rs:4518` | `validate_owned_objects_request_params` | length | `if owner_public_key_hex.len() != OWNED_OWNER_PUBLIC_KEY_HEX_LEN` |
| `crates/rpc_sdk/src/response_validation.rs:2570` | `validate_validators_result` | scheme | `expect_string_eq(validator, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:2971` | `validate_block_certificate_fields` | scheme | `expect_string_eq(vote, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3581` | `validate_signed_transfer_fields` | scheme | `expect_string_eq(transfer, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3593` | `validate_unsigned_transfer_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3604` | `validate_signed_payment_v2_fields` | scheme | `expect_string_eq(payment, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3616` | `validate_unsigned_payment_v2_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3657` | `validate_signed_asset_transaction_fields` | scheme | `expect_string_eq(transaction, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3677` | `validate_unsigned_asset_transaction_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3689` | `validate_signed_escrow_transaction_fields` | scheme | `expect_string_eq(transaction, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3709` | `validate_unsigned_escrow_transaction_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3721` | `validate_signed_nft_transaction_fields` | scheme | `expect_string_eq(transaction, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3741` | `validate_unsigned_nft_transaction_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3753` | `validate_signed_offer_transaction_fields` | scheme | `expect_string_eq(transaction, "algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:3773` | `validate_unsigned_offer_transaction_fields` | scheme | `expect_string_eq(unsigned, "signature_algorithm_id", ML_DSA_65_ALGORITHM)?;` |
| `crates/rpc_sdk/src/response_validation.rs:5544` | `validate_bridge_witness_attestation` | scheme | `expect_string_eq(attestation, "algorithm_id", "ML-DSA-65")?;` |
| `crates/rpc_sdk/src/response_validation.rs:6263` | `validate_owned_objects_result` | length | `OWNED_OWNER_PUBLIC_KEY_HEX_LEN,` |
| `crates/rpc_sdk/src/wallet_sdk.rs:13` | `wallet_backup_from_master_seed` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:179` | `wallet_sign_transfer_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:188` | `wallet_sign_transfer_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:190` | `wallet_sign_transfer_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:197` | `wallet_sign_transfer_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:238` | `wallet_sign_payment_v2_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:248` | `wallet_sign_payment_v2_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:250` | `wallet_sign_payment_v2_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:257` | `wallet_sign_payment_v2_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:342` | `wallet_sign_asset_transaction_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:350` | `wallet_sign_asset_transaction_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:352` | `wallet_sign_asset_transaction_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:359` | `wallet_sign_asset_transaction_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:447` | `wallet_sign_escrow_transaction_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:455` | `wallet_sign_escrow_transaction_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:457` | `wallet_sign_escrow_transaction_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:464` | `wallet_sign_escrow_transaction_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:552` | `wallet_sign_nft_transaction_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:560` | `wallet_sign_nft_transaction_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:562` | `wallet_sign_nft_transaction_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:569` | `wallet_sign_nft_transaction_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:657` | `wallet_sign_offer_transaction_from_fields` | scheme | `signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:665` | `wallet_sign_offer_transaction_from_fields` | scheme | `let signature = ml_dsa_65_sign(&key_pair.private_key, &signing_bytes)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:667` | `wallet_sign_offer_transaction_from_fields` | scheme | `if !ml_dsa_65_verify(&key_pair.public_key, &signing_bytes, &signature) {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:674` | `wallet_sign_offer_transaction_from_fields` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/rpc_sdk/src/wallet_sdk.rs:706` | `wallet_sign_owned_transfer_order` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:712` | `wallet_sign_owned_transfer_order` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:761` | `wallet_sign_owned_unwrap_order` | scheme | `ml_dsa_65_sign_with_context(&key_pair.private_key, &signing_bytes, OWNED_UNWRAP_CONTEXT)` |
| `crates/rpc_sdk/src/wallet_sdk.rs:763` | `wallet_sign_owned_unwrap_order` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:801` | `wallet_sign_owned_transfer_order_v3` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:807` | `wallet_sign_owned_transfer_order_v3` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:844` | `wallet_sign_owned_unwrap_order_v3` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:850` | `wallet_sign_owned_unwrap_order_v3` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/rpc_sdk/src/wallet_sdk.rs:1066` | `validate_wallet_backup_file` | scheme | `if backup.algorithm_id != ML_DSA_65_ALGORITHM {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:1108` | `derive_wallet_key_pair` | scheme | `) -> Result<postfiat_crypto_provider::MlDsa65KeyPair, WalletSdkError> {` |
| `crates/rpc_sdk/src/wallet_sdk.rs:1110` | `derive_wallet_key_pair` | scheme | `Ok(ml_dsa_65_keygen_from_seed(&seed))` |
| `crates/wallet_wasm/src/identity_signing.rs:676` | `sign_dual_key_bundle` | scheme | `let ml_dsa_sig = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:681` | `sign_dual_key_bundle` | scheme | `.map_err(\|e\| format!("ML-DSA-65 identity binding sign failed: {e}"))?;` |
| `crates/wallet_wasm/src/identity_signing.rs:682` | `sign_dual_key_bundle` | scheme | `if !ml_dsa_65_verify_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:699` | `sign_dual_key_bundle` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/identity_signing.rs:852` | `verify_signed_identity_set_bundle` | scheme | `let ml_dsa_ok = ml_dsa_65_verify_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:890` | `sign_identity_rotate_account_cosig` | scheme | `let sig = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:899` | `sign_identity_rotate_account_cosig` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/identity_signing.rs:923` | `sign_identity_controller_link_proof` | scheme | `let sig = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:932` | `sign_identity_controller_link_proof` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/identity_signing.rs:949` | `sign_identity_self_unlink_proof` | scheme | `let sig = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/identity_signing.rs:958` | `sign_identity_self_unlink_proof` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/lib.rs:332` | `wallet_sign_pftl_swap_intent` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/lib.rs:341` | `wallet_sign_pftl_swap_intent` | scheme | `"algorithm_id": ML_DSA_65_ALGORITHM,` |
| `crates/wallet_wasm/src/lib.rs:607` | `OWNED_TRANSFER_CONTEXT` | scheme | `let signature = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/lib.rs:655` | `OWNED_UNWRAP_CONTEXT` | scheme | `ml_dsa_65_sign_with_context(&key_pair.private_key, &signing_bytes, OWNED_UNWRAP_CONTEXT)` |
| `crates/wallet_wasm/src/nft_signing.rs:40` | `SIGNATURE_ALGORITHM_ML_DSA_65` | scheme | `pub const SIGNATURE_ALGORITHM_ML_DSA_65: u32 = 1;` |
| `crates/wallet_wasm/src/nft_signing.rs:728` | `sign_nft_metadata_envelope` | scheme | `let signature = ml_dsa_65_sign_with_context(&kp.private_key, &preimage, DOMAIN_ENVELOPE_SIGN)` |
| `crates/wallet_wasm/src/nft_signing.rs:729` | `sign_nft_metadata_envelope` | scheme | `.map_err(\|e\| format!("ML-DSA-65 envelope sign failed: {e}"))?;` |
| `crates/wallet_wasm/src/nft_signing.rs:730` | `sign_nft_metadata_envelope` | scheme | `if !ml_dsa_65_verify_with_context(&kp.public_key, &preimage, &signature, DOMAIN_ENVELOPE_SIGN) {` |
| `crates/wallet_wasm/src/nft_signing.rs:738` | `sign_nft_metadata_envelope` | scheme | `SIGNATURE_ALGORITHM_ML_DSA_65,` |
| `crates/wallet_wasm/src/nft_signing.rs:754` | `sign_nft_metadata_envelope` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/nft_signing.rs:798` | `sign_nft_claim_envelope` | scheme | `let signature = ml_dsa_65_sign_with_context(&kp.private_key, &preimage, DOMAIN_ENVELOPE_SIGN)` |
| `crates/wallet_wasm/src/nft_signing.rs:799` | `sign_nft_claim_envelope` | scheme | `.map_err(\|e\| format!("ML-DSA-65 claim sign failed: {e}"))?;` |
| `crates/wallet_wasm/src/nft_signing.rs:800` | `sign_nft_claim_envelope` | scheme | `if !ml_dsa_65_verify_with_context(&kp.public_key, &preimage, &signature, DOMAIN_ENVELOPE_SIGN) {` |
| `crates/wallet_wasm/src/nft_signing.rs:808` | `sign_nft_claim_envelope` | scheme | `SIGNATURE_ALGORITHM_ML_DSA_65,` |
| `crates/wallet_wasm/src/nft_signing.rs:820` | `sign_nft_claim_envelope` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/nft_signing.rs:883` | `verify_signed_public_nft_envelope` | scheme | `if sig_alg != SIGNATURE_ALGORITHM_ML_DSA_65 {` |
| `crates/wallet_wasm/src/nft_signing.rs:893` | `verify_signed_public_nft_envelope` | scheme | `if !ml_dsa_65_verify_with_context(sender_pubkey, &preimage, signature, DOMAIN_ENVELOPE_SIGN) {` |
| `crates/wallet_wasm/src/pillar78_builders.rs:656` | `sign_delegated_credential_accept` | scheme | `let sig = ml_dsa_65_sign_with_context(` |
| `crates/wallet_wasm/src/pillar78_builders.rs:665` | `sign_delegated_credential_accept` | scheme | `algorithm_id: ML_DSA_65_ALGORITHM.to_string(),` |
| `crates/wallet_wasm/src/pillar78_builders.rs:686` | `verify_delegated_credential_accept` | scheme | `Ok(ml_dsa_65_verify_with_context(` |
| `wallet-proxy/message-protocol.js:25` | `<top-level>` | length | `const ML_DSA_65_PUBKEY_BYTES = 1952;` |
| `wallet-proxy/message-protocol.js:26` | `<top-level>` | length | `const ML_DSA_65_SIGNATURE_BYTES = 3309;` |
| `wallet-proxy/message-protocol.js:132` | `<top-level>` | scheme | `ML_DSA_65: 1,` |
| `wallet-proxy/message-protocol.js:171` | `loadPqModules` | scheme | `mlDsa65: dsa.ml_dsa65,` |
| `wallet-proxy/message-protocol.js:560` | `deriveAccountAddress` | length | `if (pubkey.length !== ML_DSA_65_PUBKEY_BYTES) {` |
| `wallet-proxy/message-protocol.js:1391` | `signMessageKeyBinding` | scheme | `const signature = Buffer.from(mlDsa65.sign(preimage, asBuf(account_secret_key)));` |
| `wallet-proxy/message-protocol.js:1399` | `signMessageKeyBinding` | scheme | `signature_algorithm: SignatureAlgorithm.ML_DSA_65,` |
| `wallet-proxy/message-protocol.js:1475` | `verifyMessageKeyBinding` | scheme | `if (binding.signature_algorithm !== SignatureAlgorithm.ML_DSA_65) {` |
| `wallet-proxy/message-protocol.js:1504` | `verifyMessageKeyBinding` | scheme | `const valid = mlDsa65.verify(asBuf(binding.signature), preimage, asBuf(binding.account_pubkey));` |
| `wallet-proxy/message-protocol.js:1607` | `sealEnvelope` | scheme | `: Buffer.from(mlDsa65.sign(preimage, asBuf(senderSecretKey)));` |
| `wallet-proxy/message-protocol.js:1614` | `sealEnvelope` | scheme | `signature_algorithm: SignatureAlgorithm.ML_DSA_65,` |
| `wallet-proxy/message-protocol.js:1663` | `openEnvelope` | scheme | `if (envelope.signature_algorithm !== SignatureAlgorithm.ML_DSA_65) {` |
| `wallet-proxy/message-protocol.js:1675` | `openEnvelope` | scheme | `: mlDsa65.verify(envelope.signature, preimage, envelope.sender_pubkey);` |
| `wallet-proxy/native-session.js:30` | `<top-level>` | scheme | `const ALGORITHM_ID = 'ML-DSA-65';` |
| `wallet-proxy/native-session.js:31` | `<top-level>` | length | `const PUBLIC_KEY_HEX_LENGTH = 3_904;` |
| `wallet-proxy/native-session.js:32` | `<top-level>` | length | `const SIGNATURE_HEX_LENGTH = 6_618;` |
| `wallet-proxy/native-session.js:54` | `mlDsa65` | scheme | `mlDsa65Promise \|\|= import('@noble/post-quantum/ml-dsa.js').then((module) => module.ml_dsa65);` |
| `wallet-proxy/pftl-private-swap.js:11` | `<top-level>` | length | `const ML_DSA_65_PUBLIC_KEY_HEX_LENGTH = 3_904;` |
| `wallet-proxy/pftl-private-swap.js:12` | `<top-level>` | length | `const ML_DSA_65_SIGNATURE_HEX_LENGTH = 6_618;` |
| `wallet-proxy/pftl-private-swap.js:84` | `validateSignedIntent` | scheme | `if (signed?.schema !== SIGNED_INTENT_SCHEMA \|\| signed?.algorithm_id !== 'ML-DSA-65'` |
| `wallet-proxy/pftl-private-swap.js:86` | `validateSignedIntent` | length | `\|\| !new RegExp('^[0-9a-f]{${ML_DSA_65_PUBLIC_KEY_HEX_LENGTH}}$').test(String(signed?.public_key...` |
| `wallet-proxy/pftl-private-swap.js:87` | `validateSignedIntent` | length | `\|\| !new RegExp('^[0-9a-f]{${ML_DSA_65_SIGNATURE_HEX_LENGTH}}$').test(String(signed?.signature_h...` |
| `wallet-proxy/private-actions.js:173` | `parsePublicAction` | length | `const prefix = 72 + (wire[71] ? 20 + 8 + 1952 : 0);` |
| `wallet-proxy/private-actions.js:174` | `parsePublicAction` | length | `const inner = prefix + (wire[71] ? 3309 : 0);` |
| `wallet-proxy/private-actions.js:175` | `parsePublicAction` | length | `if (wire.length - inner > 150998 \|\| wire.length <= inner + 14170 \|\| !wire.subarray(inner, inn...` |
| `wallet-proxy/private-actions.js:176` | `parsePublicAction` | length | `\|\| wire.readUInt32LE(inner + 14166) !== wire.length - inner - 14170) throw refusal(400, 'privat...` |
| `wallet-proxy/private-actions.js:192` | `parsePublicAction` | length | `.update(wire.subarray(inner, inner + 7548)).digest('hex');` |
| `wallet-proxy/private-actions.js:200` | `parsePublicAction` | length | `.update(wire.subarray(inner, inner + 7548)).digest();` |
| `wallet-web/src/lib/tx-builder.js:666` | `<top-level>` | length | `source_pubkey: strictHexToBytes(sourcePubkeyHex, 1952, 'wallet public key'),` |
| `wallet-web/src/lib/tx-builder.js:669` | `<top-level>` | length | `destination_owner_pubkey: strictHexToBytes(sourcePubkeyHex, 1952, 'FastPay owner public key'),` |

## python (42)

| Location | Enclosing item | Kind | Code |
| --- | --- | --- | --- |
| `ops/sol-live/exit_canary.py:65` | `expected_unsigned` | scheme | `signature_algorithm_id="ML-DSA-65",` |
| `ops/sol-live/verify_canary_envelope.py:13` | `verified_id` | scheme | `signed["algorithm_id"] == u["signature_algorithm_id"] == "ML-DSA-65"` |
| `ops/sol-live/verify_canary_envelope.py:45` | `verified_id` | scheme | `MLDSA65PublicKey.from_public_bytes(public).verify(` |
| `ops/sol-live/verify_canary_envelope.py:48` | `verified_id` | scheme | `body += f"algorithm=ML-DSA-65\npublic_key={signed['public_key_hex']}\nsignature={signed['signatur...` |
| `python/postfiat_rpc/fastpay_fence_status.py:41` | `<top-level>` | scheme | `ML_DSA_65 = "ML-DSA-65"` |
| `python/postfiat_rpc/fastpay_fence_status.py:152` | `committee_root` | scheme | `if not isinstance(validator_id, str) or not validator_id or member["algorithm_id"] != ML_DSA_65:` |
| `python/postfiat_rpc/fastpay_fence_status.py:158` | `committee_root` | scheme | `out += _text(validator_id) + _text(ML_DSA_65) + _text(key)` |
| `python/postfiat_rpc/genesis_registry.py:41` | `<top-level>` | length | `MLDSA65_PUBLIC_KEY_LEN = 1952` |
| `python/postfiat_rpc/genesis_registry.py:285` | `validate_registry` | length | `if len(bytes.fromhex(entry["mldsa_public_key_hex"])) != MLDSA65_PUBLIC_KEY_LEN:` |
| `python/postfiat_rpc/genesis_registry.py:417` | `field` | length | `if len(raw) != MLDSA65_PUBLIC_KEY_LEN:` |
| `python/postfiat_rpc/genesis_registry.py:471` | `encode_receipt_body` | length | `if len(mldsa) != MLDSA65_PUBLIC_KEY_LEN:` |
| `python/postfiat_rpc/message_protocol.py:46` | `<top-level>` | length | `ML_DSA_65_PUBKEY_BYTES = 1952` |
| `python/postfiat_rpc/message_protocol.py:47` | `<top-level>` | length | `ML_DSA_65_SIGNATURE_BYTES = 3309` |
| `python/postfiat_rpc/message_protocol.py:95` | `derive_account_address` | length | `if len(account_pubkey) != ML_DSA_65_PUBKEY_BYTES:` |
| `python/postfiat_rpc/message_protocol.py:188` | `SignatureAlgorithm` | scheme | `ML_DSA_65 = 1` |
| `python/postfiat_rpc/message_protocol.py:951` | `MessageKeyBinding` | scheme | `signature_algorithm: SignatureAlgorithm = SignatureAlgorithm.ML_DSA_65` |
| `python/postfiat_rpc/message_protocol.py:1492` | `Envelope` | scheme | `signature_algorithm: SignatureAlgorithm = SignatureAlgorithm.ML_DSA_65` |
| `python/postfiat_rpc/message_protocol.py:1917` | `create_message_key_binding` | scheme | `signature_algorithm=SignatureAlgorithm.ML_DSA_65,` |
| `python/postfiat_rpc/message_protocol.py:1966` | `verify_message_key_binding` | scheme | `if binding.signature_algorithm != SignatureAlgorithm.ML_DSA_65:` |
| `python/postfiat_rpc/message_protocol.py:2107` | `seal_envelope` | scheme | `signature_algorithm=SignatureAlgorithm.ML_DSA_65,` |
| `python/postfiat_rpc/message_protocol.py:2165` | `open_envelope` | scheme | `if envelope.signature_algorithm != SignatureAlgorithm.ML_DSA_65:` |
| `python/postfiat_rpc/proto/postfiat/message/v1/message.proto:90` | `SignatureAlgorithm` | scheme | `SIGNATURE_ALGORITHM_ML_DSA_65 = 1;` |
| `python/postfiat_rpc/storage_scaling.py:2190` | `_verify_performance_lane` | scheme | `identity.get("algorithm_id") != "ML-DSA-65"` |
| `python/postfiat_rpc/wallet.py:1186` | `wrap_fastpay` | length | `if len(genesis_bytes) != 48 or len(public_key_bytes) != 1952:` |
| `python/postfiat_rpc/wallet.py:4937` | `_parse_fastpay_recovery_committee_report` | scheme | `or algorithm_id != "ML-DSA-65"` |
| `scripts/generate-validator-receipt-vectors.py:57` | `main` | scheme | `new_public, new_secret = ML_DSA_65.keygen()` |
| `scripts/generate-validator-receipt-vectors.py:58` | `main` | scheme | `other_public, other_secret = ML_DSA_65.keygen()` |
| `scripts/generate-validator-receipt-vectors.py:68` | `main` | scheme | `old_signature_hex=old_sign(old,msg).hex().upper(), new_signature_hex=ML_DSA_65.sign(new_secret,ms...` |
| `scripts/generate-validator-receipt-vectors.py:92` | `mutate` | scheme | `add("wrong_new_signer","invalid_new_signature",lambda v:v["receipt"].update(new_signature_hex=ML_...` |
| `scripts/generate-validator-receipt-vectors.py:104` | `mutate` | scheme | `empty["receipt"]["new_signature_hex"]=ML_DSA_65.sign(new_secret,msg,ctx=CONTEXT).hex()` |
| `scripts/generate-validator-receipt-vectors.py:159` | `mutate` | scheme | `v["receipt"]["new_signature_hex"] = ML_DSA_65.sign(new_secret, msg, ctx=CONTEXT).hex()` |
| `scripts/generate-validator-receipt-vectors.py:164` | `mutate` | scheme | `lambda v: v["receipt"].update(new_signature_hex=ML_DSA_65.sign(` |
| `scripts/validator-uptime-observer.py:84` | `<top-level>` | scheme | `"algorithm_id": "ML-DSA-65",` |
| `scripts/validator_uptime_contract.py:307` | `check_row` | scheme | `ALGORITHM_ID = "ML-DSA-65"` |
| `scripts/validator_uptime_contract.py:308` | `check_row` | length | `_PUBLIC_KEY_HEX = re.compile(r"[0-9a-f]{3904}")` |
| `scripts/verify-release:43` | `<top-level>` | scheme | `ALGORITHM = "ML-DSA-65"` |
| `scripts/verify-release:163` | `main` | scheme | `manifest, keyset, lambda key, message, signature: ML_DSA_65.verify(key, message, signature, ctx=S...` |
| `tools/pft-binius-shielded-pq/check_math.py:492` | `ext_at` | length | `header_bytes = 14170  # PFSH03: 3,644 B base+envelopes + 2x5,261 B ML-DSA-65 spend auth + 4 B pro...` |
| `tools/pft-binius-shielded-pq/check_math.py:496` | `ext_at` | length | `mint_auth_bytes = 1952 + 3309  # FIPS 204 ML-DSA-65 public key and signature` |
| `tools/tasknode-validator-binding/registry.py:57` | `registry_rows` | scheme | `if record['algorithm_id'] != 'ML-DSA-65' or not re.fullmatch(r'[A-Za-z0-9_-]{1,128}', node):` |
| `tools/tasknode-validator-binding/registry.py:59` | `registry_rows` | length | `if not re.fullmatch('[0-9a-f]{3904}', key) or node in ids or key in keys:` |
| `tools/tasknode-validator-binding/registry.py:88` | `block_summary` | length | `if signature['algorithm_id'] != 'ML-DSA-65' or not re.fullmatch('[0-9a-f]{6618}', signature['sign...` |
